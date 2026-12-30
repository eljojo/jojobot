//! **The freeze proofs that only a store of the deployed build can give.** The recorder keeps
//! them in `proofs_dump.sql` and `proofs.json`.
use super::super::*;
use crate::upgrade_sweep;
use jojobot_adapters::dolt_log::DoltLog;
use jojobot_domain::log::{Append, LogStore, Position, SealedBatch};

const PART: &str = "LedgerRequestPartCommitted";

/// The query that lists the requests that a former build left in parts. It is run on the live
/// store before the upgrade, so it is held here to rows that the deployed build wrote.
const LEFT_IN_PARTS: &str = r#"
WITH said AS (
  SELECT first_position AS batch,
         m.member ->> '$.event_kind' AS kind,
         COALESCE(m.member -> '$.payload.request.key', m.member -> '$.payload.commit.request.key',
                  m.member -> '$.payload.key') AS request,
         m.member ->> '$.payload.request.verb' AS verb,
         m.member ->> '$.payload.name' AS part,
         m.member ->> '$.payload.expires_at' AS expires_at
  FROM event_log,
       JSON_TABLE(CONVERT(payload USING utf8mb4), '$[5][*]' COLUMNS (member JSON PATH '$')) AS m
  WHERE CONVERT(payload USING utf8mb4) LIKE '%LedgerRequest%'
)
SELECT CAST(request ->> '$.id' AS CHAR) AS request_id,
       CAST(GROUP_CONCAT(part ORDER BY batch) AS CHAR) AS parts_that_landed
FROM said
WHERE kind LIKE 'LedgerRequest%'
GROUP BY request
HAVING SUM(kind = 'LedgerRequestPartCommitted') > 0
   AND SUM(kind IN ('LedgerRequestCommitted', 'LedgerRequestCompleted', 'LedgerRequestExpired')) = 0
"#;

fn proofs() -> serde_json::Value {
    let path = std::path::PathBuf::from(fixture_dir()).join("proofs.json");
    serde_json::from_slice(
        &std::fs::read(&path)
            .unwrap_or_else(|error| panic!("the recorded proofs {}: {error}", path.display())),
    )
    .expect("the recorded proofs are JSON")
}

/// The store of the proofs, restored with none of this build's code run over it.
async fn restored(label: &str) -> (jojobot_adapters::testing::Scratch, u16, String) {
    let directory = std::path::PathBuf::from(fixture_dir());
    let git_ref = std::fs::read_to_string(directory.join("ref.txt")).expect("the recorded ref");
    let (scratch, port) = upgrade_sweep::restore(&directory.join("proofs_dump.sql"), label).await;
    (scratch, port, git_ref.trim().to_string())
}

async fn said(surface: &Surface, verb: &str, args: serde_json::Value) -> serde_json::Value {
    let text = surface.call(verb, args).await;
    serde_json::from_str(&text).unwrap_or_else(|error| panic!("{verb}: {error}: {text}"))
}

fn member_of(batch: &SealedBatch, kind: &str, part: &str) -> Option<usize> {
    batch.members().iter().position(|member| {
        serde_json::from_slice::<serde_json::Value>(member)
            .is_ok_and(|event| event["event_kind"] == kind && event["payload"]["name"] == part)
    })
}

/// **Cut the log between the two parts of the recorded request**, and give the part that
/// stays a life of three days from now, because a recording is older than an id lives.
async fn leave_the_request_in_parts(pool: &sqlx::MySqlPool) {
    let log = DoltLog::open(pool.clone())
        .await
        .expect("the event log opens to be cut");
    let batches = log
        .read_from(Position(0), 100_000)
        .await
        .expect("the log reads");
    let holds = |part: &str| {
        batches
            .iter()
            .rposition(|batch| member_of(batch, PART, part).is_some())
            .unwrap_or_else(|| panic!("the deployed build wrote no part {part}"))
    };
    let (first, second) = (holds("entry"), holds("focus"));
    assert!(first < second, "the two parts are saved apart");
    let expires = jiff::Timestamp::now()
        .checked_add(jiff::SignedDuration::from_hours(72))
        .expect("a moment in range")
        .to_string();
    let kept: Vec<SealedBatch> = batches[first..second]
        .iter()
        .map(|batch| {
            let mut members = batch.members().to_vec();
            if let Some(at) = member_of(batch, PART, "entry") {
                let text = String::from_utf8(members[at].clone()).expect("an event is text");
                let event: serde_json::Value = serde_json::from_str(&text).expect("JSON");
                let was = event["payload"]["expires_at"]
                    .as_str()
                    .expect("a part says when its id ends");
                members[at] = text.replace(was, &expires).into_bytes();
            }
            let header = batch.header();
            SealedBatch::seal(
                header.batch_id.clone(),
                header.expected_previous_position,
                header.append_time_utc,
                header.representation_version,
                members,
            )
            .expect("a batch seals again")
        })
        .collect();
    drop(log);
    sqlx::query("DELETE FROM event_log WHERE first_position >= ?")
        .bind(batches[first].range().first.0)
        .execute(pool)
        .await
        .expect("the log is cut");
    sqlx::query("DELETE FROM log_snapshot")
        .execute(pool)
        .await
        .expect("a snapshot past the cut goes");
    let log = DoltLog::open(pool.clone())
        .await
        .expect("the cut log opens");
    for batch in &kept {
        let landed = log
            .append(batch.header().expected_previous_position, batch)
            .await
            .expect("a kept batch is appended");
        assert!(matches!(landed, Append::Committed(_)), "{landed:?}");
    }
    jojobot_adapters::log_snapshot::take_snapshot(&log, jiff::Timestamp::now())
        .await
        .expect("the cut log is covered by a snapshot");
}

/// **A request that the deployed build left in parts is listed before the upgrade, and
/// refused after it.** The refusal names the part that landed, and nothing more is written.
#[tokio::test]
async fn a_request_left_in_parts_is_listed_and_then_refused() {
    let halved = proofs()["halved"].clone();
    let (scratch, port, git_ref) = restored("halved").await;
    let mut store = open_the_store(&scratch.0, port).await;
    leave_the_request_in_parts(store.pool()).await;
    let listed: Vec<(String, String)> = sqlx::query_as(LEFT_IN_PARTS)
        .fetch_all(store.pool())
        .await
        .expect("the query runs on the deployed rows");
    store.stop().await;
    assert_eq!(
        listed,
        [("upgrade-fixture-halved".to_string(), "entry".to_string())],
        "recorded at {git_ref}"
    );

    let booted = boot_current(&scratch.0, port, &git_ref).await;
    let surface = Surface::connect(&format!("http://127.0.0.1:{}/mcp", booted.http_port))
        .await
        .expect("connecting to the current binary");
    let answer = said(&surface, "journal", halved).await;
    surface.finish().await;
    booted.stop().await;
    assert_eq!(answer["status"], "blocked", "{answer}");
    assert_eq!(answer["wrote"], false, "{answer}");
    assert!(answer.to_string().contains("entry"), "{answer}");
}

/// **Mail that waits for a folded bot reaches the bot that survives it.**
#[tokio::test]
async fn mail_that_waits_for_a_folded_bot_reaches_the_survivor() {
    let proofs = proofs();
    let (scratch, port, git_ref) = restored("folded").await;
    let booted = boot_current(&scratch.0, port, &git_ref).await;
    let surface = Surface::connect(&format!("http://127.0.0.1:{}/mcp", booted.http_port))
        .await
        .expect("connecting to the current binary");
    let started = said(
        &surface,
        "start_here",
        json!({"bot": proofs["survivor"], "brief": true, "resume": "new"}),
    )
    .await;
    let delivered = said(
        &surface,
        "read_mailbox",
        json!({"sid": started["session"]["sid"]}),
    )
    .await;
    surface.finish().await;
    booted.stop().await;
    let ids: Vec<&serde_json::Value> = delivered["messages"]
        .as_array()
        .unwrap_or_else(|| panic!("a delivery lists messages: {delivered}"))
        .iter()
        .map(|message| &message["id"])
        .collect();
    assert!(
        proofs["message_id"].is_string() && ids.contains(&&proofs["message_id"]),
        "recorded at {git_ref}: the survivor was not handed {}: {delivered}",
        proofs["message_id"]
    );
}
