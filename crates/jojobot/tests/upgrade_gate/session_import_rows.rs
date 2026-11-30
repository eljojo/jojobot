//! Compare the imported log with session records the deployed build actually wrote.
use super::*;
use jojobot_adapters::dolt::sessions::DoltSessions;
use jojobot_adapters::session_import::{ImportOutcome, import_sessions_once, sessions_import_done};
use jojobot_adapters::writer::Writer;
use jojobot_domain::log::sessions as family;
use jojobot_domain::memory::{EntityId, entity_wearing, mention, resolve_handle};
use jojobot_domain::session::Sessions;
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
    // The legacy port is an independent oracle, not the mapper or its row reader.
    let legacy = DoltSessions::open(pool.clone());
    let before = legacy.all_sessions().await.unwrap();
    assert!(
        !before.is_empty(),
        "the deployed recording must contain sessions"
    );
    let call_counts = legacy.call_counts().await.unwrap();
    let run_calls = legacy.run_calls(None).await.unwrap();
    let served = legacy.served_days().await.unwrap();
    let mut raw_tx = pool.begin().await.unwrap();
    let raw_before = jojobot_adapters::session_import::read_rows(&mut raw_tx)
        .await
        .unwrap();
    raw_tx.rollback().await.unwrap();
    let mut histories = BTreeMap::new();
    let mut wordings = BTreeMap::new();
    for run in &before {
        histories.insert(
            run.id.clone(),
            legacy.session_history(&run.id).await.unwrap(),
        );
        for entry in &run.entries {
            wordings.insert(
                (run.id.clone(), entry.id.clone()),
                legacy.journal_history(&run.id, &entry.id).await.unwrap(),
            );
        }
    }
    let agents = before
        .iter()
        .filter_map(|run| run.agent.clone())
        .chain(
            histories
                .values()
                .flatten()
                .filter(|change| {
                    change.changed == Some(jojobot_domain::session::history::ChangeKind::Agent)
                })
                .filter_map(|change| change.value.clone()),
        )
        .collect::<std::collections::BTreeSet<_>>();
    let mut wrapped_by_agent = BTreeMap::new();
    for agent in agents {
        wrapped_by_agent.insert(
            agent.clone(),
            legacy.wrapped_by_agent(&agent).await.unwrap(),
        );
    }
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
    for (agent, expected) in wrapped_by_agent {
        let actual = family::wrapped_by_agent(&state, &agent).unwrap();
        assert_eq!(
            actual.as_ref().map(|run| run.id.0.as_str()),
            expected.as_ref().map(|run| run.id.as_str())
        );
        assert_eq!(
            actual.as_ref().map(|run| run.wrapped_at()),
            expected.as_ref().map(|run| run.wrapped_at())
        );
    }
    let actual = family::all_sessions(&state).unwrap();
    assert_eq!(actual.len(), before.len());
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
            &jojobot_domain::log::SessionCardId(old.id.0.clone()),
        )
        .unwrap();
        assert_eq!(new.bot, object(old.bot.as_str()));
        assert_eq!(new.state, old.state);
        assert_eq!(new.agent, old.agent);
        assert_eq!(
            new.focus,
            mention::resolved(&kinds, &old.focus, &known).unwrap()
        );
        assert_eq!(new.started_at, old.started_at);
        assert_eq!(new.timezone, old.timezone);
        assert_eq!(new.started_on, old.started_on);
        assert_eq!(new.stated_day, old.stated_day);
        assert_eq!(new.served_chars, old.served_chars);
        assert_eq!(new.charter_told_at, old.charter_told_at);
        assert_eq!(
            family::public_name(&state, &new.run),
            old.sid.as_ref().map(|sid| sid.as_str())
        );
        let expected_window = old
            .wrap_window
            .as_ref()
            .map(|window| {
                let hash = window
                    .code()
                    .strip_prefix(jojobot_domain::session::WRAP_HASH_PREFIX)
                    .map(str::to_owned)
                    .unwrap_or_else(|| jojobot_domain::session::hash_key(window.code()));
                let verifier = family::Verifier::try_from(hash).unwrap();
                if window.is_open() {
                    family::Window::Open(verifier)
                } else {
                    family::Window::Offered(verifier)
                }
            })
            .unwrap_or(family::Window::Closed);
        assert_eq!(new.window, expected_window);
        assert_eq!(new.key_trail.taken_at, old.key_trail.taken_at);
        assert_eq!(
            new.key_trail
                .displaced_by
                .as_ref()
                .map(|run| run.0.as_str()),
            old.key_trail.displaced_by.as_ref().map(|run| run.as_str())
        );
        assert_eq!(
            new.key_trail
                .retired
                .as_ref()
                .map(|key| (key.verifier.as_str(), key.by, key.at)),
            old.key_trail
                .retired
                .as_ref()
                .map(|key| (key.hash.as_str(), key.by, key.at))
        );
        let mut expected_entries = old.entries.clone();
        for entry in &mut expected_entries {
            entry.text = mention::resolved(&kinds, &entry.text, &known).unwrap();
        }
        assert_eq!(new.entries, expected_entries);
        assert_eq!(
            family::session_history(&state, &new.run).unwrap(),
            histories[&old.id]
        );
        for entry in &old.entries {
            assert_eq!(
                family::journal_history(&state, &new.run, &entry.id).unwrap(),
                wordings[&(old.id.clone(), entry.id.clone())]
            );
        }
        if let Some(hash) = old
            .key_hash
            .as_ref()
            .filter(|hash| hash.as_str() != jojobot_domain::session::KEY_VOID)
        {
            let verifier = family::Verifier::try_from(hash.clone()).unwrap();
            assert_eq!(
                family::resolve_verifier(&state, &verifier, old.started_at),
                Some(&new.run)
            );
        }
    }
    let mut expected_calls = BTreeMap::new();
    for count in &call_counts {
        let key = (
            count.key.bot.as_ref().map(|bot| object(bot.as_str())),
            count.key.day,
            count.key.verb.clone(),
            count.key.outcome.clone(),
        );
        let total = expected_calls.entry(key).or_insert(0u64);
        *total = total.checked_add(count.count).unwrap();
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
    let expected_served = served
        .iter()
        .map(|day| ((day.run.0.clone(), day.day), day.chars))
        .collect::<BTreeMap<_, _>>();
    let actual_served = family::served_days(&state)
        .into_iter()
        .map(|day| ((day.card.0, day.day), day.chars))
        .collect::<BTreeMap<_, _>>();
    assert_eq!(actual_served, expected_served);
    let mut actual_runs = BTreeMap::new();
    for name in run_calls
        .iter()
        .map(|count| count.run.as_str())
        .collect::<std::collections::BTreeSet<_>>()
    {
        for count in family::run_calls(&state, &jojobot_domain::log::RunId(name.into())).unwrap() {
            actual_runs.insert((count.run.0, count.verb, count.outcome), count.count);
        }
    }
    let expected_runs = run_calls
        .iter()
        .map(|count| {
            (
                (count.run.clone(), count.verb.clone(), count.outcome.clone()),
                count.count,
            )
        })
        .collect::<BTreeMap<_, _>>();
    assert_eq!(actual_runs, expected_runs);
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
