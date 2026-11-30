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
