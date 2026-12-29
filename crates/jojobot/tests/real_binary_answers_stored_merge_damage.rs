//! **A store holding a merge loop is served, and says so**, through the binary that serves it.
//!
//! Merge events that lead back to where they began cannot be made by any verb; a hand edit can.
//! This seeds a store with a loop as a previous process would have left it and starts the real
//! binary over it. Each thing of the loop reads as itself with what it holds and a line that says
//! a person must repair it, takes no write, and is named in the log of the start. **Paired**: a
//! read the loop does not touch answers as before.

use jojobot_domain::testing::*;
use std::process::Stdio;

use jiff::civil::date;
use jojobot_adapters::dolt::Dolt;
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::testing::free_port;
use jojobot_domain::memory::{EntityId, NewEntity};
use tokio::io::AsyncBufReadExt;

use jojobot_adapters::testing::Scratch;

/// The handle of a character, built so the roster gate reads the slug and not a
/// literal.
fn person(slug: &str) -> EntityId {
    EntityId::person(format!("person:{slug}"))
}

#[tokio::test]
async fn a_store_that_holds_a_merge_loop_is_served_and_says_so() {
    let state_dir = jojobot_adapters::testing::scratch_path("jojobot-merge-damage");
    std::fs::create_dir_all(&state_dir).expect("a scratch directory");
    let scratch = Scratch(state_dir.clone());
    let db_dir = state_dir.join("db");
    let store_port = free_port();

    // **Seed the store as an earlier process would have left it**: two things, a
    // merge, and then merge events edited by hand into a loop.
    let mut seeding_server = Dolt::start(&db_dir, store_port)
        .await
        .expect("the store comes up");
    migrate::run(seeding_server.pool())
        .await
        .expect("the schema applies");
    let fixture = jojobot_adapters::testing::TestStore::open(seeding_server.pool()).await;
    let (homer, apu) = (person("homer"), person("apu"));
    for (id, name, what) in [
        (&homer, "Homer", "keeps bees"),
        (&apu, "Apu", "runs the store"),
    ] {
        fixture
            .writes
            .add_entity(NewEntity::new(id.clone(), name, "fixture"))
            .await
            .unwrap()
            .written()
            .unwrap();
        fixture
            .writes
            .capture(build_new_fact(id.clone(), what, date(2026, 9, 1)))
            .await
            .unwrap()
            .written()
            .unwrap();
    }
    fixture
        .writes
        .merge(
            &apu,
            &homer,
            Some("filed twice"),
            date(2026, 9, 2),
            &homer,
            None,
        )
        .await
        .unwrap();
    let mut loop_event = jojobot_adapters::testing::claims_events(seeding_server.pool())
        .await
        .into_iter()
        .find(|event| {
            matches!(
                &event.payload,
                jojobot_domain::log::claims::ClaimEvent::ObjectsMerged { .. }
            )
        })
        .unwrap();
    let (homer_key, apu_key) = if let jojobot_domain::log::claims::ClaimEvent::ObjectsMerged {
        folded,
        survivor,
        records,
        writes,
    } = &mut loop_event.payload
    {
        let keys = (survivor.0.clone(), folded.0.clone());
        std::mem::swap(folded, survivor);
        records.clear();
        writes.clear();
        keys
    } else {
        unreachable!()
    };
    // The log takes one writer, so the fixture lets go of it before the merge is planted.
    drop(fixture);
    jojobot_adapters::testing::plant_claim_event(seeding_server.pool(), "merge-loop", &loop_event)
        .await;
    seeding_server.stop().await;

    let binary = jojobot_exercise::room::server_binary().expect("a jojobot binary to run");
    let mut child = tokio::process::Command::new(&binary)
        .env("STATE_DIRECTORY", &state_dir)
        .env("JOJOBOT_STORE_PORT", store_port.to_string())
        .env("JOJOBOT_BIND", "127.0.0.1:0")
        .env("JOJOBOT_ALLOW_NO_AUTH", "1")
        .env_remove("JOJOBOT_ISSUER")
        .env("RUST_LOG", "info")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .expect("the binary runs");
    let stdout = child.stdout.take().expect("stdout was piped");
    let mut lines = tokio::io::BufReader::new(stdout).lines();
    let mut seen = Vec::new();
    let boot_began = std::time::Instant::now();
    let served = tokio::time::timeout(jojobot_exercise::room::READY_TIMEOUT, async {
        loop {
            match lines.next_line().await {
                Ok(Some(line)) => {
                    let hit = line.contains("serving http://");
                    seen.push(line);
                    if hit {
                        return true;
                    }
                }
                Ok(None) | Err(_) => return false,
            }
        }
    })
    .await
    .unwrap_or(false);
    if !served {
        let _ = child.start_kill();
        let _ = child.wait().await;
    }
    assert!(
        served,
        "the server did not serve over a store holding a merge loop after {:?} (a boot is given \
         {:?}):\n{}",
        boot_began.elapsed(),
        jojobot_exercise::room::READY_TIMEOUT,
        seen.join("\n")
    );

    let http_port = seen
        .last()
        .and_then(|line| jojobot_adapters::testing::served_port(line))
        .expect("the serving line names a port");
    let surface =
        jojobot_exercise::surface::Surface::connect(&format!("http://127.0.0.1:{http_port}/mcp"))
            .await
            .expect("connecting to the real binary");
    let read = |subject: &EntityId| serde_json::json!({"subject": subject.as_str(), "facts": true});
    let moved = format!("{apu}#f1");
    let survivor = surface.call("recall", read(&homer)).await;
    let folded = surface.call("recall", read(&apu)).await;
    let history = serde_json::json!({"history_record": moved});
    let history = surface.call("recall", history).await;
    let built_on = serde_json::json!({"built_on": moved});
    let built_on = surface.call("recall", built_on).await;
    let booted = surface
        .call("start_here", serde_json::json!({"bot": "assistant"}))
        .await;
    let booted: serde_json::Value = serde_json::from_str(&booted).expect("the boot answers");
    let sid = booted["session"]["sid"].as_str().expect("a session");
    let write = serde_json::json!({
        "subject": homer.as_str(), "content": "sells honey", "sid": sid,
    });
    let refused = surface.call("capture", write).await;
    let after = surface.call("recall", read(&homer)).await;
    let untouched = surface
        .call("recall", serde_json::json!({"subject": "topic:instance"}))
        .await;
    surface.finish().await;
    let _ = child.start_kill();
    let _ = child.wait().await;

    // **What it holds, and the line.**
    let names_the_loop = |said: &str| said.contains(homer.as_str()) && said.contains(apu.as_str());
    for (thing, answer) in [(&homer, &survivor), (&apu, &folded)] {
        let body: serde_json::Value = serde_json::from_str(answer).expect("an answer");
        let object = &body["objects"][0];
        assert_eq!(object["id"], thing.as_str(), "{answer}");
        let said = object["fields"]["merge_loop"].as_str().unwrap_or_default();
        assert!(names_the_loop(said), "{thing}: {answer}");
        assert!(
            !said.contains(&homer_key) && !said.contains(&apu_key),
            "{thing}: a key the store files them under reached the caller: {said}"
        );
    }
    for held in ["keeps bees", "runs the store"] {
        assert!(survivor.contains(held), "{held}: {survivor}");
    }
    assert!(history.contains("runs the store"), "{history}");
    assert!(built_on.contains("\"objects\""), "{built_on}");

    // **A refused write**, told as damage a person repairs and not as an outage.
    assert!(names_the_loop(&refused), "{refused}");
    assert!(refused.contains("person must repair"), "{refused}");
    assert!(!refused.contains("Try once more"), "{refused}");
    assert!(!after.contains("sells honey"), "{after}");

    // **The start names it in its log.**
    let warned = seen
        .iter()
        .find(|line| line.contains("MERGES THAT NAME EACH OTHER"));
    assert!(warned.is_some_and(|line| names_the_loop(line)), "{seen:?}");

    // **Paired**: a read the loop does not touch is answered as it always was.
    assert!(
        untouched.contains("\"id\":\"topic:instance\"") && !untouched.contains("transport_error"),
        "a read the loop does not touch is refused: {untouched}"
    );
    drop(scratch);
}
