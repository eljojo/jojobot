//! Compare the imported log with session records the deployed build actually wrote.
use super::*;
use jojobot_adapters::session_import::{ImportOutcome, import_sessions_once, sessions_import_done};
use jojobot_adapters::writer::Writer;
use jojobot_domain::log::sessions as family;
use jojobot_domain::memory::{EntityId, entity_wearing, mention, resolve_handle};
use sqlx::Row;
use std::collections::BTreeMap;

async fn events(pool: &sqlx::MySqlPool) -> Vec<family::SessionEvent> {
    let payloads: Vec<Vec<u8>> = sqlx::query_scalar(
        "SELECT payload FROM event_log WHERE first_position IS NOT NULL ORDER BY first_position",
    )
    .fetch_all(pool)
    .await
    .unwrap();
    payloads
        .iter()
        .flat_map(|payload| jojobot_adapters::testing::stored_members(payload))
        .filter_map(|bytes| {
            jojobot_adapters::family_codec::decode_own::<family::SessionEvent>(&bytes)
                .unwrap()
                .map(|event| event.payload)
        })
        .collect()
}

/// **A run of the deployed store, read straight from its tables**: the oracle the import is held
/// to, written apart from the import's own reader.
struct Old {
    card: String,
    sid: Option<String>,
    bot: String,
    agent: Option<String>,
    focus: String,
    started_at: jiff::Timestamp,
    state: String,
    timezone: Option<String>,
    started_on: Option<jiff::civil::Date>,
    stated_day: Option<jiff::civil::Date>,
    served_chars: u64,
    charter_told_at: Option<jiff::Timestamp>,
    /// Each entry's id, moment, text and whether it closed the run, in order.
    entries: Vec<(String, jiff::Timestamp, String, bool)>,
}

fn cell(row: &sqlx::mysql::MySqlRow, name: &str) -> Option<String> {
    row.try_get::<Option<String>, _>(name).unwrap()
}

fn parsed<T: std::str::FromStr>(raw: Option<String>) -> Option<T>
where
    T::Err: std::fmt::Debug,
{
    raw.filter(|value| !value.is_empty())
        .map(|value| value.parse().unwrap())
}

async fn old_runs(pool: &sqlx::MySqlPool) -> Vec<Old> {
    let mut runs = Vec::new();
    for row in sqlx::query(
        "SELECT id, sid, agent, bot, focus, started_at, state, timezone, started_on, \
         CAST(served_chars AS CHAR) AS served_chars, stated_day, charter_told_at FROM session \
         ORDER BY id",
    )
    .fetch_all(pool)
    .await
    .unwrap()
    {
        let card = cell(&row, "id").unwrap();
        let entries = sqlx::query(
            "SELECT id, at, text, CAST(closing AS CHAR) AS closing FROM journal_entry \
             WHERE session = ? ORDER BY ordinal",
        )
        .bind(&card)
        .fetch_all(pool)
        .await
        .unwrap()
        .iter()
        .map(|entry| {
            (
                cell(entry, "id").unwrap(),
                parsed(cell(entry, "at")).unwrap(),
                cell(entry, "text").unwrap_or_default(),
                cell(entry, "closing").as_deref() == Some("1"),
            )
        })
        .collect();
        runs.push(Old {
            sid: cell(&row, "sid"),
            bot: cell(&row, "bot").unwrap(),
            agent: cell(&row, "agent").filter(|agent| !agent.is_empty()),
            focus: cell(&row, "focus").unwrap_or_default(),
            started_at: parsed(cell(&row, "started_at")).unwrap(),
            state: cell(&row, "state").unwrap(),
            timezone: cell(&row, "timezone").filter(|zone| !zone.is_empty()),
            started_on: parsed(cell(&row, "started_on")),
            stated_day: parsed(cell(&row, "stated_day")),
            served_chars: parsed(cell(&row, "served_chars")).unwrap_or(0),
            charter_told_at: parsed(cell(&row, "charter_told_at")),
            card,
            entries,
        });
    }
    runs
}

/// Every count of calls by bot, day, verb and how the call ended, as the deployed store keeps it.
async fn old_calls(
    pool: &sqlx::MySqlPool,
) -> Vec<(
    String,
    jiff::civil::Date,
    String,
    String,
    String,
    String,
    u64,
)> {
    sqlx::query(
        "SELECT bot_key, day, verb, outcome, fix_by, code, CAST(calls AS CHAR) AS calls \
         FROM tool_call_count",
    )
    .fetch_all(pool)
    .await
    .unwrap()
    .iter()
    .map(|row| {
        (
            cell(row, "bot_key").unwrap_or_default(),
            parsed(cell(row, "day")).unwrap(),
            cell(row, "verb").unwrap(),
            cell(row, "outcome").unwrap(),
            cell(row, "fix_by").unwrap_or_default(),
            cell(row, "code").unwrap_or_default(),
            parsed(cell(row, "calls")).unwrap(),
        )
    })
    .collect()
}

/// What each run served on each day, by its card.
async fn old_served(pool: &sqlx::MySqlPool) -> BTreeMap<(String, jiff::civil::Date), u64> {
    sqlx::query("SELECT session, day, CAST(chars AS CHAR) AS chars FROM served_day")
        .fetch_all(pool)
        .await
        .unwrap()
        .iter()
        .map(|row| {
            (
                (
                    cell(row, "session").unwrap(),
                    parsed(cell(row, "day")).unwrap(),
                ),
                parsed(cell(row, "chars")).unwrap(),
            )
        })
        .collect()
}

#[tokio::test]
async fn session_import_matches_the_last_deployed_store_copy_without_rewriting_rows() {
    let Restored {
        scratch,
        state_dir,
        store_port,
        ..
    } = restore_a_fixture(&fixture_dir(), "session-import-rows").await;
    let mut store = open_the_store(&state_dir, store_port).await;
    let pool = store.pool();
    jojobot_adapters::dolt::migrate::run(pool).await.unwrap();
    jojobot_domain::memory::kinds::intern_declared(jojobot_domain::memory::kinds::SHIPPED);
    let writer = Writer::default();
    jojobot_adapters::testing::open_seam(&writer, pool).await;
    let reads = jojobot_adapters::follower::Follower::over(writer.clone()).reads();
    let known = reads.list_entities(None).await.unwrap();
    let kinds = reads.kind_set().await.unwrap();
    let former = reads.at(|state| state.former_handles()).unwrap();
    let before = old_runs(pool).await;
    assert!(
        !before.is_empty(),
        "the deployed recording must contain sessions"
    );
    let calls = old_calls(pool).await;
    let served = old_served(pool).await;
    let mut raw_tx = pool.begin().await.unwrap();
    let raw_before = jojobot_adapters::session_import::read_rows(&mut raw_tx)
        .await
        .unwrap();
    raw_tx.rollback().await.unwrap();
    assert!(!sessions_import_done(&writer, pool).await.unwrap());
    let outcome = import_sessions_once(&writer, pool, &known, &former, jiff::Timestamp::now())
        .await
        .unwrap();
    let imported_events = events(pool).await;
    assert_eq!(
        outcome,
        ImportOutcome::Done {
            events: imported_events.len()
        }
    );
    assert_eq!(
        imported_events
            .iter()
            .filter(|event| matches!(event, family::SessionEvent::SessionsImportCompleted))
            .count(),
        1
    );
    let state = family::State::replay(&imported_events).unwrap();
    assert_eq!(family::all_sessions(&state).unwrap().len(), before.len());
    let object = |raw: &str| {
        jojobot_domain::log::ObjectId(
            entity_wearing(raw, &known)
                .or_else(|| resolve_handle(&EntityId(raw.into()), &known, &former))
                .unwrap()
                .badge
                .clone()
                .unwrap(),
        )
    };
    for old in &before {
        let new = family::session_by_card(
            &state,
            &jojobot_domain::log::SessionCardId(old.card.clone()),
        )
        .unwrap();
        assert_eq!(new.bot, object(&old.bot));
        assert_eq!(new.state.as_token(), old.state.trim());
        assert_eq!(new.agent, old.agent);
        assert_eq!(
            new.focus,
            mention::resolved(&kinds, old.focus.trim(), &known).unwrap()
        );
        assert_eq!(new.started_at, old.started_at);
        assert_eq!(new.timezone, old.timezone);
        assert_eq!(new.started_on, old.started_on);
        assert_eq!(new.stated_day, old.stated_day);
        assert_eq!(new.served_chars, old.served_chars);
        assert_eq!(new.charter_told_at, old.charter_told_at);
        assert_eq!(family::public_name(&state, &new.run), old.sid.as_deref());
        let entries: Vec<_> = new
            .entries
            .iter()
            .map(|entry| {
                (
                    entry.id.0.clone(),
                    entry.at,
                    entry.text.clone(),
                    entry.closing,
                )
            })
            .collect();
        let expected: Vec<_> = old
            .entries
            .iter()
            .map(|(id, at, text, closing)| {
                (
                    id.clone(),
                    *at,
                    mention::resolved(&kinds, text, &known).unwrap(),
                    *closing,
                )
            })
            .collect();
        assert_eq!(entries, expected);
    }
    let mut expected_calls = BTreeMap::new();
    for (bot, day, verb, outcome, fix_by, code, count) in &calls {
        let key = (
            (!bot.is_empty()).then(|| object(bot)),
            *day,
            verb.clone(),
            jojobot_domain::usage::CallOutcome::from_tokens(outcome, fix_by, code).unwrap(),
        );
        let total = expected_calls.entry(key).or_insert(0u64);
        *total = total.checked_add(*count).unwrap();
    }
    let actual_calls = family::call_counts(&state)
        .unwrap()
        .into_iter()
        .map(|count| {
            (
                (
                    count.key.bot,
                    count.key.day,
                    count.key.verb,
                    jojobot_domain::usage::CallOutcome::from_tokens(
                        &count.key.outcome,
                        count.key.fix_by.as_deref().unwrap_or(""),
                        count.key.code.as_deref().unwrap_or(""),
                    )
                    .unwrap(),
                ),
                count.count,
            )
        })
        .collect::<BTreeMap<_, _>>();
    assert_eq!(actual_calls, expected_calls);
    let actual_served = family::served_days(&state)
        .into_iter()
        .map(|day| ((day.card.0, day.day), day.chars))
        .collect::<BTreeMap<_, _>>();
    assert_eq!(actual_served, served);
    let mut tx = pool.begin().await.unwrap();
    assert_eq!(
        jojobot_adapters::session_import::read_rows(&mut tx)
            .await
            .unwrap(),
        raw_before
    );
    tx.rollback().await.unwrap();
    assert!(sessions_import_done(&writer, pool).await.unwrap());
    assert_eq!(
        import_sessions_once(&writer, pool, &known, &former, jiff::Timestamp::now())
            .await
            .unwrap(),
        ImportOutcome::AlreadyDone
    );
    assert_eq!(events(pool).await, imported_events);
    drop(writer);
    store.stop().await;
    drop(scratch);
}
