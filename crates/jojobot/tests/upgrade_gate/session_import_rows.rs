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

/// A recorded change: ordinal, kind, value, moment.
type OldChange = (
    usize,
    Option<String>,
    Option<String>,
    Option<jiff::Timestamp>,
);
/// A recorded wording: revision, text, moment moved, moment recorded.
type OldWording = (usize, String, Option<jiff::Timestamp>, jiff::Timestamp);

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
    /// Each entry as recorded, in order.
    entries: Vec<jojobot_domain::session::JournalEntry>,
    /// The hash of the key the run holds now, when it holds one.
    key_hash: Option<String>,
    /// The stored wrap window: its state word and its code or hash.
    window: Option<String>,
    /// The key the newest one replaced, why and when; when the run was taken; by which run.
    retired: Option<(String, String, jiff::Timestamp)>,
    taken_at: Option<jiff::Timestamp>,
    displaced_by: Option<String>,
    /// Each recorded change: ordinal, kind, value, moment.
    history: Vec<OldChange>,
    /// Each entry's wordings: revision, text, moment moved, moment recorded.
    wordings: BTreeMap<String, Vec<OldWording>>,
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
        "SELECT id, sid, key_hash, agent, bot, focus, started_at, state, timezone, started_on, \
         CAST(served_chars AS CHAR) AS served_chars, stated_day, charter_told_at, wrap_window, \
         retired_key_hash, retired_at, retired_by, taken_at, displaced_by FROM session ORDER BY id",
    )
    .fetch_all(pool)
    .await
    .unwrap()
    {
        let card = cell(&row, "id").unwrap();
        let entries = sqlx::query(
            "SELECT id, at, text, touched, beat, happened_on, closing_focus, \
             CAST(closing AS CHAR) AS closing FROM journal_entry WHERE session = ? ORDER BY ordinal",
        )
        .bind(&card)
        .fetch_all(pool)
        .await
        .unwrap()
        .iter()
        .map(|entry| jojobot_domain::session::JournalEntry {
            id: jojobot_domain::session::EntryId(cell(entry, "id").unwrap()),
            at: parsed(cell(entry, "at")).unwrap(),
            on: parsed(cell(entry, "happened_on")),
            text: cell(entry, "text").unwrap_or_default(),
            touched: parsed(cell(entry, "touched")),
            beat: cell(entry, "beat").filter(|beat| !beat.is_empty()),
            closing_focus: cell(entry, "closing_focus").filter(|focus| !focus.is_empty()),
            closing: cell(entry, "closing").as_deref() == Some("1"),
        })
        .collect();
        let mut history: Vec<OldChange> = sqlx::query(
            "SELECT CAST(ordinal AS CHAR) AS ordinal, written_at, changed, value \
             FROM session_write WHERE session = ? ORDER BY ordinal",
        )
        .bind(&card)
        .fetch_all(pool)
        .await
        .unwrap()
        .iter()
        .map(|change| {
            (
                parsed(cell(change, "ordinal")).unwrap(),
                cell(change, "changed").filter(|kind| !kind.is_empty()),
                cell(change, "value"),
                parsed(cell(change, "written_at")),
            )
        })
        .collect();
        // The ordinal is read as text, so the order is the number's.
        history.sort_by_key(|change| change.0);
        let mut wordings: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for wording in sqlx::query(
            "SELECT entry, CAST(ordinal AS CHAR) AS ordinal, text, touched, written_at \
             FROM journal_entry_write WHERE session = ? ORDER BY entry, ordinal",
        )
        .bind(&card)
        .fetch_all(pool)
        .await
        .unwrap()
        {
            wordings
                .entry(cell(&wording, "entry").unwrap())
                .or_default()
                .push((
                    parsed(cell(&wording, "ordinal")).unwrap(),
                    cell(&wording, "text").unwrap_or_default(),
                    parsed(cell(&wording, "touched")),
                    parsed(cell(&wording, "written_at")).unwrap(),
                ));
        }
        for held in wordings.values_mut() {
            held.sort_by_key(|wording: &OldWording| wording.0);
        }
        let retired = match (
            cell(&row, "retired_key_hash").filter(|hash| !hash.is_empty()),
            cell(&row, "retired_by"),
            parsed(cell(&row, "retired_at")),
        ) {
            (Some(hash), Some(by), Some(at)) => Some((hash, by, at)),
            _ => None,
        };
        runs.push(Old {
            key_hash: cell(&row, "key_hash")
                .filter(|hash| !hash.is_empty() && hash != jojobot_domain::session::KEY_VOID),
            window: cell(&row, "wrap_window").filter(|window| !window.is_empty()),
            retired,
            taken_at: parsed(cell(&row, "taken_at")),
            displaced_by: cell(&row, "displaced_by").filter(|run| !run.is_empty()),
            history,
            wordings,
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

/// Every count of a run's calls by verb and how the call ended, by the run's name.
async fn old_run_calls(
    pool: &sqlx::MySqlPool,
) -> BTreeMap<(String, String, jojobot_domain::usage::CallOutcome), u64> {
    let mut counts = BTreeMap::new();
    for row in sqlx::query(
        "SELECT run, verb, outcome, fix_by, code, CAST(calls AS CHAR) AS calls FROM run_call_count",
    )
    .fetch_all(pool)
    .await
    .unwrap()
    {
        let outcome = jojobot_domain::usage::CallOutcome::from_tokens(
            &cell(&row, "outcome").unwrap(),
            &cell(&row, "fix_by").unwrap_or_default(),
            &cell(&row, "code").unwrap_or_default(),
        )
        .unwrap();
        let total = counts
            .entry((
                cell(&row, "run").unwrap(),
                cell(&row, "verb").unwrap(),
                outcome,
            ))
            .or_insert(0u64);
        *total += parsed::<u64>(cell(&row, "calls")).unwrap();
    }
    counts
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
    } = restore_a_fixture(&rows_fixture_dir(), "session-import-rows").await;
    let mut store = open_the_store(&state_dir, store_port).await;
    let pool = store.pool();
    jojobot_adapters::dolt::migrate::run(pool).await.unwrap();
    jojobot_domain::memory::kinds::intern_declared(jojobot_domain::memory::kinds::SHIPPED);
    let writer = Writer::default();
    jojobot_adapters::testing::open_seam(&writer, pool).await;
    let reads = jojobot_adapters::served_state::ServedState::over(writer.clone()).reads();
    let known = reads.list_entities(None).unwrap();
    let kinds = reads.kind_set();
    let former = reads.at(|state| state.former_handles()).unwrap();
    let before = old_runs(pool).await;
    assert!(
        !before.is_empty(),
        "the deployed recording must contain sessions"
    );
    let calls = old_calls(pool).await;
    let served = old_served(pool).await;
    let run_calls = old_run_calls(pool).await;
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
        let mut expected = old.entries.clone();
        for entry in &mut expected {
            entry.text = mention::resolved(&kinds, &entry.text, &known).unwrap();
        }
        assert_eq!(new.entries, expected, "{}", old.card);
        if let Some(hash) = &old.key_hash {
            let verifier = family::Verifier::try_from(hash.clone()).unwrap();
            assert_eq!(
                family::resolve_verifier(&state, &verifier, old.started_at),
                Some(&new.run),
                "{}",
                old.card
            );
        }
        let window = |window: &family::Window| match window {
            family::Window::Closed => None,
            family::Window::Offered(verifier) => Some(("offered", verifier.as_str().to_string())),
            family::Window::Open(verifier) => Some(("open", verifier.as_str().to_string())),
        };
        let stored_window = old.window.as_deref().map(|stored| {
            let (state, code) = stored.split_once(' ').unwrap();
            let hash = code
                .strip_prefix(jojobot_domain::session::WRAP_HASH_PREFIX)
                .map(str::to_owned)
                .unwrap_or_else(|| jojobot_domain::session::hash_key(code));
            (if state == "open" { "open" } else { "offered" }, hash)
        });
        assert_eq!(window(&new.window), stored_window, "{}", old.card);
        assert_eq!(
            new.key_trail.retired.as_ref().map(|key| (
                key.verifier.as_str().to_string(),
                key.by.as_token().to_string(),
                key.at
            )),
            old.retired.clone(),
            "{}",
            old.card
        );
        assert_eq!(new.key_trail.taken_at, old.taken_at, "{}", old.card);
        assert_eq!(
            new.key_trail.displaced_by.as_ref().map(|run| run.0.clone()),
            old.displaced_by,
            "{}",
            old.card
        );
        let history: Vec<_> = family::session_history(&state, &new.run)
            .unwrap()
            .into_iter()
            .map(|change| {
                (
                    change.ordinal,
                    change.changed.map(|kind| kind.as_token().to_string()),
                    change.value,
                    change.written_at,
                )
            })
            .collect();
        assert_eq!(history, old.history, "{}", old.card);
        for (entry, held) in &old.wordings {
            let wordings: Vec<_> = family::journal_history(
                &state,
                &new.run,
                &jojobot_domain::session::EntryId(entry.clone()),
            )
            .unwrap()
            .into_iter()
            .map(|wording| {
                (
                    wording.revision,
                    wording.text,
                    wording.touched,
                    wording.written_at,
                )
            })
            .collect();
            assert_eq!(&wordings, held, "{} {entry}", old.card);
        }
    }
    // **The newest wrapped run each agent hosted**, read off the recorded runs: an agent
    // hosts a run it is the agent of, now or in a recorded change, and a run wrapped at its
    // closing entry, else at its last beat.
    let mut newest: BTreeMap<String, (jiff::Timestamp, String)> = BTreeMap::new();
    for old in before.iter().filter(|old| old.state.trim() == "wrapped") {
        let closing = old
            .entries
            .iter()
            .rev()
            .find(|entry| entry.closing)
            .or_else(|| {
                old.entries
                    .iter()
                    .rev()
                    .find(|entry| entry.closing_focus.is_some())
            });
        let wrapped = closing.map_or_else(
            || {
                old.entries
                    .iter()
                    .map(|entry| {
                        entry
                            .touched
                            .map_or(entry.at, |touched| touched.max(entry.at))
                    })
                    .max()
                    .unwrap_or(old.started_at)
            },
            |entry| entry.at,
        );
        let hosts = old.agent.iter().cloned().chain(
            old.history
                .iter()
                .filter(|change| change.1.as_deref() == Some("agent"))
                .filter_map(|change| change.2.clone()),
        );
        for agent in hosts {
            let held = newest.entry(agent).or_insert((wrapped, old.card.clone()));
            if (wrapped, &old.card) > (held.0, &held.1) {
                *held = (wrapped, old.card.clone());
            }
        }
    }
    for (agent, (_, card)) in &newest {
        assert_eq!(
            family::wrapped_by_agent(&state, agent)
                .unwrap()
                .map(|run| run.id.0),
            Some(card.clone()),
            "{agent}"
        );
    }
    let mut actual_runs = BTreeMap::new();
    for name in run_calls
        .keys()
        .map(|(run, _, _)| run.clone())
        .collect::<std::collections::BTreeSet<_>>()
    {
        for count in family::run_calls(&state, &jojobot_domain::log::RunId(name)).unwrap() {
            actual_runs.insert((count.run.0, count.verb, count.outcome), count.count);
        }
    }
    assert_eq!(actual_runs, run_calls);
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

/// The deployed build started over these sessions, which take writes and hold no key.
#[tokio::test]
async fn the_next_build_starts_over_sessions_that_hold_no_key() {
    let recorded = std::path::PathBuf::from(rows_fixture_dir());
    let keyless = Scratch::new("upgrade-keyless-recording");
    for (from, to) in [
        ("keyless_dump.sql", "doltdump.sql"),
        ("ref.txt", "ref.txt"),
        ("role_holder.txt", "role_holder.txt"),
        ("served_fields.json", "served_fields.json"),
    ] {
        std::fs::copy(recorded.join(from), keyless.0.join(to))
            .unwrap_or_else(|error| panic!("the recording holds no {from}: {error}"));
    }
    let restored = restore_a_fixture(keyless.0.to_str().unwrap(), "keyless-sessions").await;
    let booted = boot_current(&restored.state_dir, restored.store_port, &restored.git_ref).await;
    let listed = listed_by_the_next_build(&booted, "kf06").await;
    let cards = [
        "keyless-live",
        "keyless-void",
        "keyless-open",
        "keyless-void-open",
    ];
    for card in cards {
        assert!(
            booted
                .log
                .iter()
                .any(|line| line.contains("holds no key") && line.contains(card)),
            "the start did not name {card}: {:?}",
            booted.log
        );
    }
    booted.stop().await;
    let mut store = open_the_store(&restored.state_dir, restored.store_port).await;
    let state = family::State::replay(&events(store.pool()).await).unwrap();
    let run = |card: &str| {
        family::session_by_card(&state, &jojobot_domain::log::SessionCardId(card.into())).unwrap()
    };
    use jojobot_domain::session::SessionState;
    assert_eq!(run(cards[0]).state, SessionState::Abandoned);
    assert_eq!(run(cards[1]).state, SessionState::Abandoned);
    assert_eq!(run(cards[2]).state, SessionState::Wrapped);
    assert_eq!(run(cards[3]).state, SessionState::Wrapped);
    assert_eq!(run("keyless-void-offered").state, SessionState::Wrapped);
    assert!(cards.iter().all(|card| !run(card).takes_writes()));
    assert!(!run("keyless-void-offered").takes_writes());
    store.stop().await;

    // A change row with no kind and no moment: listed as the deployed build lists it.
    let recorded: Vec<serde_json::Value> = serde_json::from_slice(
        &std::fs::read(
            std::path::Path::new(&rows_fixture_dir()).join("unrecorded_change_listing.json"),
        )
        .expect("the recording holds what the deployed build listed"),
    )
    .unwrap();
    println!("the deployed build listed: {recorded:?}");
    println!("this build lists: {listed:?}");
    assert_eq!(recorded.len(), 1, "{recorded:?}");
    assert!(recorded[0].get("unreadable").is_none(), "{recorded:?}");
    assert_eq!(listed.len(), 1, "{listed:?}");
    for key in ["run", "state", "working_on", "started_at", "entry_count"] {
        assert_eq!(listed[0][key], recorded[0][key], "{key}");
    }
    assert!(listed[0].get("unreadable").is_none(), "{listed:?}");
}

/// Every entry `list_runs` of the booted build holds under this run name.
async fn listed_by_the_next_build(booted: &Booted, run: &str) -> Vec<serde_json::Value> {
    let surface = Surface::connect(&format!("http://127.0.0.1:{}/mcp", booted.http_port))
        .await
        .expect("connecting to the next build");
    let answer: serde_json::Value = serde_json::from_str(
        &surface
            .call(
                "start_here",
                serde_json::json!({"bot": "assistant", "brief": true, "resume": "new"}),
            )
            .await,
    )
    .unwrap();
    let sid = answer["session"]["sid"].clone();
    assert!(sid.is_string(), "{answer}");
    let mut found = Vec::new();
    let mut offset = 0;
    loop {
        let page: serde_json::Value = serde_json::from_str(
            &surface
                .call(
                    "list_runs",
                    serde_json::json!({"sid": sid, "limit": 100, "offset": offset}),
                )
                .await,
        )
        .unwrap();
        let runs = page["runs"]
            .as_array()
            .unwrap_or_else(|| panic!("a list of runs: {page}"));
        found.extend(runs.iter().filter(|held| held["run"] == run).cloned());
        offset += runs.len() as u64;
        if runs.is_empty() || offset >= page["runs_total"].as_u64().unwrap() {
            break;
        }
    }
    surface.finish().await;
    found
}
