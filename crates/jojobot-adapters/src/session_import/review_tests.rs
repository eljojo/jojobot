use super::*;
use crate::dolt::sessions::DoltSessions;
use jiff::{Timestamp, civil::date};
use jojobot_domain::clock::Clock;
use jojobot_domain::log::sessions as family;
use jojobot_domain::memory::{Entity, EntityId, NewEntity};
use jojobot_domain::session::{NewEntry, NewSession, SessionState, Sessions, Sid, WrapWindow};

async fn known() -> Vec<Entity> {
    let world = crate::testing::log_harness::LogHarness::boot(&Default::default(), &[]).await;
    world
        .writes
        .add_entity(NewEntity::new(
            EntityId("bot:alpha".into()),
            "bot:alpha".to_string(),
            "fixture",
        ))
        .await
        .unwrap()
        .written()
        .unwrap();
    world.reads.list_entities(None).await.unwrap()
}

fn new_run(sid: &str) -> NewSession {
    NewSession {
        bot: EntityId("bot:alpha".into()),
        sid: Sid(sid.into()),
        focus: "working".into(),
        started_at: "2026-01-01T00:00:00Z".parse().unwrap(),
        timezone: Some("UTC".into()),
        started_on: None,
        id: None,
        key_hash: None,
    }
}

#[tokio::test]
async fn session_import_keeps_wrapped_agent_order_without_a_closing_entry() {
    let pool = crate::testing::shared_database("session_import_wrap_order")
        .await
        .unwrap();
    let legacy = DoltSessions::open(pool.clone()).on_clock(Clock::stating(date(2026, 1, 1)));
    let first = legacy.begin(new_run("k3f9")).await.unwrap();
    legacy.set_agent(&first.id, "gamma").await.unwrap();
    let first_beat: Timestamp = "2026-01-01T10:00:00Z".parse().unwrap();
    legacy
        .append(&first.id, NewEntry::manual("first", first_beat, None))
        .await
        .unwrap();
    let later_close = legacy.clone().on_clock(Clock::stating(date(2026, 1, 2)));
    later_close
        .close(&first.id, SessionState::Wrapped)
        .await
        .unwrap();
    let second = legacy.begin(new_run("cd34")).await.unwrap();
    legacy.set_agent(&second.id, "gamma").await.unwrap();
    let second_beat: Timestamp = "2026-01-01T20:00:00Z".parse().unwrap();
    legacy
        .append(&second.id, NewEntry::manual("second", second_beat, None))
        .await
        .unwrap();
    legacy
        .close(&second.id, SessionState::Wrapped)
        .await
        .unwrap();
    let expected = legacy.wrapped_by_agent("gamma").await.unwrap().unwrap();
    assert_eq!(expected.id, second.id);
    assert!(expected.closing_entry().is_none());
    let mut tx = pool.begin().await.unwrap();
    let rows = read_rows(&mut tx).await.unwrap();
    tx.rollback().await.unwrap();
    let state = family::State::replay(&map_rows(&rows, &known().await, &[]).unwrap()).unwrap();
    let actual = family::wrapped_by_agent(&state, "gamma").unwrap().unwrap();
    assert_eq!(actual.id.0, expected.id.as_str());
    assert_eq!(actual.wrapped_at(), expected.wrapped_at());
    agent_order_with_tied_times(true).await;
}

async fn agent_order_with_tied_times(wrapped: bool) {
    use jojobot_domain::session::SessionId;

    let database = if wrapped {
        "session_import_wrap_ties"
    } else {
        "session_import_live_ties"
    };
    let pool = crate::testing::shared_database(database).await.unwrap();
    let legacy = DoltSessions::open(pool.clone()).on_clock(Clock::stating(date(2026, 1, 1)));
    for (card, sid, hash) in [("aaaaaa", "zzzz", 'a'), ("zzzzzz", "aaaa", 'b')] {
        let mut input = new_run(sid);
        input.id = Some(SessionId(card.into()));
        input.key_hash = Some(hash.to_string().repeat(64));
        let run = legacy.begin(input).await.unwrap();
        assert_eq!(run.id.as_str(), card);
        assert_eq!(run.sid.as_ref().unwrap().as_str(), sid);
        legacy.set_agent(&run.id, "gamma").await.unwrap();
        if wrapped {
            legacy.close(&run.id, SessionState::Wrapped).await.unwrap();
        }
    }
    let expected = if wrapped {
        legacy.wrapped_by_agent("gamma").await.unwrap().unwrap()
    } else {
        legacy.live_by_agent("gamma").await.unwrap().unwrap()
    };
    assert_eq!(expected.id.as_str(), "zzzzzz");
    assert_eq!(expected.sid.as_ref().unwrap().as_str(), "aaaa");
    assert!(expected.entries.is_empty());
    let mut tx = pool.begin().await.unwrap();
    let rows = read_rows(&mut tx).await.unwrap();
    tx.rollback().await.unwrap();
    let state = family::State::replay(&map_rows(&rows, &known().await, &[]).unwrap()).unwrap();
    let actual = if wrapped {
        family::wrapped_by_agent(&state, "gamma").unwrap().unwrap()
    } else {
        family::live_by_agent(&state, "gamma").unwrap().unwrap()
    };
    assert_eq!(actual.id.0, expected.id.as_str());
    assert_eq!(actual.run.0, expected.sid.as_ref().unwrap().as_str());
}

#[tokio::test]
async fn session_import_keeps_live_agent_order_when_start_times_tie() {
    agent_order_with_tied_times(false).await;
}

#[tokio::test]
async fn session_import_requires_a_current_key_for_a_wrapped_open_window() {
    let pool = crate::testing::shared_database("session_import_open_key")
        .await
        .unwrap();
    let legacy = DoltSessions::open(pool.clone());
    let run = legacy.begin(new_run("k3f9")).await.unwrap();
    legacy.close(&run.id, SessionState::Wrapped).await.unwrap();
    legacy
        .set_wrap_window(&run.id, Some(WrapWindow::Open("wc-alpha".into())))
        .await
        .unwrap();
    assert!(legacy.read_session(&run.id).await.unwrap().takes_writes());
    let mut tx = pool.begin().await.unwrap();
    let rows = read_rows(&mut tx).await.unwrap();
    tx.rollback().await.unwrap();
    let known = known().await;
    assert!(
        map_rows(&rows, &known, &[]).is_err(),
        "an open wrapped run without a key cannot complete import"
    );
    let mut with_key = rows.clone();
    with_key.sessions[0].insert("key_hash".into(), Some("a".repeat(64)));
    assert!(map_rows(&with_key, &known, &[]).is_ok());
    let mut offered = rows;
    offered.sessions[0].insert("wrap_window".into(), Some("offered wc-alpha".into()));
    assert!(map_rows(&offered, &known, &[]).is_ok());
}

#[tokio::test]
async fn session_import_keeps_a_wrapped_void_key_and_its_retired_trail() {
    use jojobot_domain::session::{KEY_VOID, KeyTrail, RetiredBy, RetiredKey};
    let pool = crate::testing::shared_database("session_import_void_key")
        .await
        .unwrap();
    let legacy = DoltSessions::open(pool.clone());
    let mut input = new_run("k3f9");
    input.key_hash = Some("a".repeat(64));
    let run = legacy.begin(input).await.unwrap();
    legacy.close(&run.id, SessionState::Wrapped).await.unwrap();
    let retired_at: Timestamp = "2026-01-01T01:00:00Z".parse().unwrap();
    let trail = KeyTrail {
        retired: Some(RetiredKey {
            hash: "a".repeat(64),
            at: retired_at,
            by: RetiredBy::Wrapped,
        }),
        ..Default::default()
    };
    // The served wrap closes the run, then persists the void sentinel and trail.
    legacy
        .set_key_hash(&run.id, KEY_VOID, &trail)
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    let rows = read_rows(&mut tx).await.unwrap();
    tx.rollback().await.unwrap();
    assert_eq!(rows.sessions[0]["key_hash"].as_deref(), Some("void"));
    let known = known().await;
    let state = family::State::replay(&map_rows(&rows, &known, &[]).unwrap()).unwrap();
    let imported = family::session_by_card(
        &state,
        &jojobot_domain::log::SessionCardId(run.id.0.clone()),
    )
    .unwrap();
    assert!(state.import_completed());
    assert!(family::key_verifiers(&state, retired_at).is_empty());
    let retired = imported.key_trail.retired.unwrap();
    assert_eq!(retired.verifier.as_str(), "a".repeat(64));
    assert_eq!(retired.at, retired_at);
    assert_eq!(retired.by, RetiredBy::Wrapped);
    assert!(
        family::resolve_verifier(
            &state,
            &family::Verifier::try_from("a".repeat(64)).unwrap(),
            retired_at
        )
        .is_none()
    );
    let mut invalid = rows;
    invalid.sessions[0].insert("key_hash".into(), Some("invalid".into()));
    assert!(map_rows(&invalid, &known, &[]).is_err());
    legacy
        .set_wrap_window(&run.id, Some(WrapWindow::Open("wc-alpha".into())))
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    let open = read_rows(&mut tx).await.unwrap();
    tx.rollback().await.unwrap();
    assert!(
        map_rows(&open, &known, &[]).is_err(),
        "void is not a current verifier for a writable window"
    );
}
