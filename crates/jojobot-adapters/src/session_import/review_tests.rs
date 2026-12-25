use super::legacy_rows::{LegacyRows, LegacyRun};
use super::*;
use jiff::Timestamp;
use jojobot_domain::log::sessions as family;
use jojobot_domain::memory::{Entity, EntityId, NewEntity};
use jojobot_domain::session::{NewEntry, SessionState, WrapWindow};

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
    world.reads.list_entities(None).unwrap()
}

fn begun() -> Timestamp {
    "2026-01-01T00:00:00Z".parse().unwrap()
}

fn new_run(sid: &str) -> LegacyRun<'_> {
    LegacyRun {
        sid,
        bot: "bot:alpha",
        focus: "working",
        started_at: begun(),
        timezone: Some("UTC"),
        started_on: None,
        key_hash: None,
    }
}

#[tokio::test]
async fn session_import_keeps_wrapped_agent_order_without_a_closing_entry() {
    let pool = crate::testing::legacy_import_database("session_import_wrap_order")
        .await
        .unwrap();
    let legacy = LegacyRows::new(&pool, begun());
    legacy.run("first1", new_run("k3f9")).await;
    legacy.agent("first1", "gamma").await;
    let first_beat: Timestamp = "2026-01-01T10:00:00Z".parse().unwrap();
    legacy
        .entry(
            "first1",
            "alpha1",
            NewEntry::manual("first", first_beat, None),
        )
        .await;
    // The first run is closed on a later day than the second run is.
    legacy
        .at("2026-01-02T00:00:00Z".parse().unwrap())
        .close("first1", SessionState::Wrapped)
        .await;
    legacy.run("second", new_run("cd34")).await;
    legacy.agent("second", "gamma").await;
    let second_beat: Timestamp = "2026-01-01T20:00:00Z".parse().unwrap();
    legacy
        .entry(
            "second",
            "beta12",
            NewEntry::manual("second", second_beat, None),
        )
        .await;
    legacy.close("second", SessionState::Wrapped).await;
    let mut tx = pool.begin().await.unwrap();
    let rows = read_rows(&mut tx).await.unwrap();
    tx.rollback().await.unwrap();
    let state = family::State::replay(&map_rows(&rows, &known().await, &[]).unwrap()).unwrap();
    let actual = family::wrapped_by_agent(&state, "gamma").unwrap().unwrap();
    assert_eq!(actual.id.0, "second");
    assert!(actual.closing_entry().is_none());
    assert_eq!(actual.wrapped_at(), second_beat);
    agent_order_with_tied_times(true).await;
}

async fn agent_order_with_tied_times(wrapped: bool) {
    let database = if wrapped {
        "session_import_wrap_ties"
    } else {
        "session_import_live_ties"
    };
    let pool = crate::testing::legacy_import_database(database)
        .await
        .unwrap();
    let legacy = LegacyRows::new(&pool, begun());
    for (card, sid, hash) in [("aaaaaa", "zzzz", 'a'), ("zzzzzz", "aaaa", 'b')] {
        let mut input = new_run(sid);
        input.key_hash = Some(hash.to_string().repeat(64));
        legacy.run(card, input).await;
        legacy.agent(card, "gamma").await;
        if wrapped {
            legacy.close(card, SessionState::Wrapped).await;
        }
    }
    let mut tx = pool.begin().await.unwrap();
    let rows = read_rows(&mut tx).await.unwrap();
    tx.rollback().await.unwrap();
    let state = family::State::replay(&map_rows(&rows, &known().await, &[]).unwrap()).unwrap();
    let actual = if wrapped {
        family::wrapped_by_agent(&state, "gamma").unwrap().unwrap()
    } else {
        family::live_by_agent(&state, "gamma", jiff::Timestamp::UNIX_EPOCH)
            .unwrap()
            .unwrap()
    };
    // Start times tie; the run under the later card is the one named.
    assert_eq!(actual.id.0, "zzzzzz");
    assert_eq!(actual.run.0, "aaaa");
    assert!(actual.entries.is_empty());
}

#[tokio::test]
async fn session_import_keeps_live_agent_order_when_start_times_tie() {
    agent_order_with_tied_times(false).await;
}

#[tokio::test]
async fn session_import_closes_a_wrapped_open_window_that_holds_no_key() {
    let pool = crate::testing::legacy_import_database("session_import_open_key")
        .await
        .unwrap();
    let legacy = LegacyRows::new(&pool, begun());
    legacy.run("abc123", new_run("k3f9")).await;
    legacy.close("abc123", SessionState::Wrapped).await;
    legacy
        .window("abc123", Some(WrapWindow::Open("wc-alpha".into())))
        .await;
    let mut tx = pool.begin().await.unwrap();
    let rows = read_rows(&mut tx).await.unwrap();
    tx.rollback().await.unwrap();
    // The run is wrapped with its window open, which is a run that takes writes.
    assert_eq!(rows.sessions[0]["state"].as_deref(), Some("wrapped"));
    assert_eq!(
        rows.sessions[0]["wrap_window"].as_deref(),
        Some(WrapWindow::Open("wc-alpha".into()).to_stored().as_str())
    );
    let known = known().await;
    let keyless = imported_run(&rows, &known).await;
    assert_eq!(keyless.state, SessionState::Wrapped);
    assert!(!keyless.takes_writes());
    let mut with_key = rows.clone();
    with_key.sessions[0].insert("key_hash".into(), Some("a".repeat(64)));
    assert!(imported_run(&with_key, &known).await.takes_writes());
    let mut offered = rows;
    offered.sessions[0].insert("wrap_window".into(), Some("offered wc-alpha".into()));
    assert!(map_rows(&offered, &known, &[]).is_ok());
}

#[tokio::test]
async fn session_import_keeps_a_wrapped_void_key_and_its_retired_trail() {
    use jojobot_domain::session::{KEY_VOID, KeyTrail, RetiredBy, RetiredKey};
    let pool = crate::testing::legacy_import_database("session_import_void_key")
        .await
        .unwrap();
    let legacy = LegacyRows::new(&pool, begun());
    let mut input = new_run("k3f9");
    input.key_hash = Some("a".repeat(64));
    legacy.run("abc123", input).await;
    legacy.close("abc123", SessionState::Wrapped).await;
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
    legacy.key_trail("abc123", KEY_VOID, &trail).await;
    let mut tx = pool.begin().await.unwrap();
    let rows = read_rows(&mut tx).await.unwrap();
    tx.rollback().await.unwrap();
    assert_eq!(rows.sessions[0]["key_hash"].as_deref(), Some("void"));
    let known = known().await;
    let state = family::State::replay(&map_rows(&rows, &known, &[]).unwrap()).unwrap();
    let imported =
        family::session_by_card(&state, &jojobot_domain::log::SessionCardId("abc123".into()))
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
        .window("abc123", Some(WrapWindow::Open("wc-alpha".into())))
        .await;
    let mut tx = pool.begin().await.unwrap();
    let open = read_rows(&mut tx).await.unwrap();
    tx.rollback().await.unwrap();
    // Void is not a current key, so the window it would write through closes.
    assert!(!imported_run(&open, &known).await.takes_writes());
}

/// The run held under `abc123` once `rows` are imported and the import completed.
async fn imported_run(rows: &Rows, known: &[jojobot_domain::memory::Entity]) -> family::Run {
    let state = family::State::replay(&map_rows(rows, known, &[]).unwrap()).unwrap();
    assert!(state.import_completed());
    family::session_by_card(&state, &jojobot_domain::log::SessionCardId("abc123".into())).unwrap()
}

#[tokio::test]
async fn session_import_abandons_a_live_run_that_holds_no_key() {
    let pool = crate::testing::legacy_import_database("session_import_keyless_live")
        .await
        .unwrap();
    let legacy = LegacyRows::new(&pool, begun());
    legacy.run("abc123", new_run("k3f9")).await;
    let mut tx = pool.begin().await.unwrap();
    let rows = read_rows(&mut tx).await.unwrap();
    tx.rollback().await.unwrap();
    assert_eq!(rows.sessions[0]["state"].as_deref(), Some("active"));
    assert_eq!(rows.sessions[0]["key_hash"], None);
    let known = known().await;
    assert_eq!(
        imported_run(&rows, &known).await.state,
        SessionState::Abandoned
    );
    // A refusal that remains names the run it stopped on.
    let mut unreadable = rows;
    unreadable.sessions[0].insert("started_at".into(), Some("invalid".into()));
    let refusal = map_rows(&unreadable, &known, &[]).unwrap_err().to_string();
    assert!(refusal.contains("abc123"), "{refusal}");
}
