use std::collections::BTreeSet;
use std::sync::Arc;

use jiff::Timestamp;
use jojobot_domain::log::testing::InMemoryLog;
use jojobot_domain::log::{Append, BatchId, LogStore, Position, RunId, SealedBatch};
use jojobot_domain::teaching::testing::Lessons;

use super::*;
use crate::ledger_log::REPRESENTATION_VERSION;
use crate::testing::log_harness::LogHarness;

fn at(second: i64) -> Timestamp {
    Timestamp::from_second(1_700_000_000 + second).expect("a moment")
}

fn recorded(run: &str, lesson: &str) -> TeachingEvent {
    TeachingEvent::Recorded {
        run: RunId(run.into()),
        domain: lesson.into(),
        taught_at: at(3),
    }
}

/// A memory booted over the log, and its lessons.
async fn over(log: &InMemoryLog) -> (LogHarness, Lessons) {
    let world = LogHarness::boot_over(log.clone(), &Default::default(), &[]).await;
    let lessons = world.lessons.clone();
    (world, lessons)
}

/// The batches appended after `from`, and the position behind them.
async fn since(log: &InMemoryLog, from: Position) -> (usize, Position) {
    let batches = log.read_from(from, 1000).await.expect("the log reads");
    let head = batches.last().map_or(from, |batch| batch.range().last);
    (batches.len(), head)
}

fn set(lessons: &[&str]) -> BTreeSet<String> {
    lessons.iter().map(|lesson| lesson.to_string()).collect()
}

/// **An unknown kind or version is refused**, never skipped.
#[test]
fn an_event_this_build_does_not_know_is_refused() {
    let bytes = encode(&recorded("homer", "claims"));
    assert_eq!(decode(&bytes).unwrap(), recorded("homer", "claims"));
    for (key, value) in [
        ("meaning_version", serde_json::json!(2)),
        ("event_kind", serde_json::json!("TeachingForgotten")),
    ] {
        let mut event: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        event[key] = value;
        assert!(decode(&serde_json::to_vec(&event).unwrap()).is_err());
    }
}

/// **The lessons one answer tells are one commit, and each is told once a run.** Lessons of which
/// one was told and a run that has none to forget append nothing. A run that forgot is told
/// again, and another run keeps its own.
#[tokio::test]
async fn lessons_append_only_what_changes_and_one_answer_is_one_batch() {
    let log = InMemoryLog::default();
    let (_world, lessons) = over(&log).await;
    let (_, booted) = since(&log, Position::default()).await;

    let told = lessons.tell("homer", &["claims"]).await.unwrap();
    assert_eq!(told, set(&["claims"]));
    let told = lessons.tell("homer", &["alpha", "beta"]).await;
    assert_eq!(told.unwrap(), set(&["alpha", "beta"]));
    lessons.tell("marge", &["claims"]).await.unwrap();
    let (batches, head) = since(&log, booted).await;
    assert_eq!(batches, 3);

    let again = lessons.tell("homer", &["claims", "gamma"]).await.unwrap();
    assert!(again.is_empty(), "{again:?}");
    assert!(!lessons.told("homer", "gamma").unwrap());
    lessons.forget("lisa").await.unwrap();
    assert_eq!(since(&log, head).await.0, 0, "nothing appended");

    lessons.forget("homer").await.unwrap();
    assert!(!lessons.told("homer", "claims").unwrap());
    assert!(lessons.told("marge", "claims").unwrap());
    let told = lessons.tell("homer", &["claims"]).await.unwrap();
    assert_eq!(told, set(&["claims"]));
}

/// **Two answers that compete for one lesson tell it once.**
#[tokio::test]
async fn competing_answers_tell_a_lesson_once() {
    let log = InMemoryLog::default();
    let (_world, lessons) = over(&log).await;
    let (_, booted) = since(&log, Position::default()).await;
    let (one, other) = tokio::join!(
        lessons.tell("homer", &["claims"]),
        lessons.tell("homer", &["claims"])
    );
    assert_eq!(one.unwrap().len() + other.unwrap().len(), 1);
    assert_eq!(since(&log, booted).await.0, 1);
}

/// **A lesson and the write after it read nothing of the log**: they are decided over the one
/// State that every family is decided over.
#[tokio::test]
async fn a_lesson_and_the_write_after_it_read_nothing_of_the_log() {
    use jojobot_domain::memory::{EntityId, NewEntity};
    let log = InMemoryLog::default();
    let (world, lessons) = over(&log).await;
    let before = log.reads();
    lessons.tell("homer", &["claims"]).await.unwrap();
    let homer = NewEntity::new(EntityId("person:homer".into()), "Homer", "fixture");
    let made = world.writes.add_entity(homer).await.unwrap();
    made.written().unwrap();
    assert_eq!(log.reads(), before);
}

/// **A restart replays the log to the same lessons.**
#[tokio::test]
async fn a_restart_replays_to_the_same_lessons() {
    let log = InMemoryLog::default();
    let (_world, first) = over(&log).await;
    first.tell("homer", &["claims"]).await.unwrap();
    first.tell("marge", &["mail"]).await.unwrap();
    first.forget("marge").await.unwrap();
    let (_world, second) = over(&log).await;
    assert_eq!(second.all().unwrap(), first.all().unwrap());
    assert!(second.told("homer", "claims").unwrap());
}

/// A member another family emits: the envelope of the first event the claims
/// import makes for one entity row, so it carries no run and the family's own
/// kind. The claims payload has no encoder yet, so the payload is a stand-in
/// object; teaching can pass the member only by reading the family before the
/// rest.
fn foreign_member() -> Vec<u8> {
    use jojobot_domain::log::ObjectId;
    use jojobot_domain::log::claims::import::{EntityRow, Rows, import};
    let rows = Rows {
        entities: vec![EntityRow {
            key: ObjectId("alpha".into()),
            handle: "person:alpha".into(),
            kind: "person".into(),
            name: "Alpha".into(),
            source: "fixture".into(),
            boot: None,
            parent: None,
            aliases: Vec::new(),
            crm: None,
            prose: String::new(),
            badge: None,
            archived: None,
            merged_into: None,
            taken_in: None,
        }],
        ..Rows::default()
    };
    let made = import(&rows).expect("one entity row imports").remove(0);
    let envelope = jojobot_domain::log::Event {
        event_kind: made.event_kind,
        meaning_version: made.meaning_version,
        actor: made.actor,
        run: made.run,
        session_card: made.session_card,
        request: made.request,
        occurred_at: made.occurred_at,
        written_at: made.written_at,
        imported_source_time: made.imported_source_time,
        payload: serde_json::json!({ "ObjectCreated": {} }),
    };
    serde_json::to_vec(&envelope).unwrap()
}

/// One batch of these members, appended at the log's head.
async fn append_members(log: &InMemoryLog, members: Vec<Vec<u8>>) {
    let (_, head) = since(log, Position::default()).await;
    let id = BatchId(format!("mixed:{}", head.0));
    let batch = SealedBatch::seal(id, head, at(9), REPRESENTATION_VERSION, members).unwrap();
    let appended = log.append(head, &batch).await.unwrap();
    assert!(matches!(appended, Append::Committed(_)));
}

/// **A lesson that shares a batch with another family's member is applied, in either order**, and
/// a write after the batch lands behind it.
#[tokio::test]
async fn a_lesson_in_a_batch_of_two_families_is_applied() {
    for foreign_first in [true, false] {
        let log = InMemoryLog::default();
        over(&log).await;
        let mut members = vec![encode(&recorded("marge", "mail")), foreign_member()];
        if foreign_first {
            members.reverse();
        }
        append_members(&log, members).await;
        let (_, behind) = since(&log, Position::default()).await;
        let (_world, lessons) = over(&log).await;
        assert!(lessons.told("marge", "mail").unwrap(), "{foreign_first}");
        lessons.tell("homer", &["claims"]).await.unwrap();
        assert_eq!(since(&log, behind).await.0, 1);
    }
}

/// **An unknown kind of the lessons' own family fails the replay**, and names the kind.
#[tokio::test]
async fn an_unknown_kind_of_the_lessons_own_family_fails_the_replay() {
    let log = InMemoryLog::default();
    let mut event: serde_json::Value =
        serde_json::from_slice(&encode(&recorded("homer", "claims"))).unwrap();
    event["event_kind"] = "TeachingForgotten".into();
    append_members(&log, vec![serde_json::to_vec(&event).unwrap()]).await;
    let opened = crate::ledger_seam::Seam::over(Arc::new(log)).await;
    let why = opened.err().expect("the replay fails").to_string();
    assert!(why.contains("TeachingForgotten"), "{why}");
}

/// **The whole stored bytes of both events are pinned, byte for byte**, so a refactor of the
/// code that writes them cannot move what a later build reads. Reading a literal and writing
/// it again gives the same bytes.
#[test]
fn the_stored_bytes_of_both_events_are_pinned_byte_for_byte() {
    let events = [
        TeachingEvent::Cleared {
            run: RunId("homer".into()),
        },
        TeachingEvent::Recorded {
            run: RunId("homer".into()),
            domain: "claims".into(),
            taught_at: at(0),
        },
    ];
    let pinned = [
        r##"{"event_kind":"TeachingCleared","meaning_version":1,"actor":null,"run":"homer","session_card":null,"request":null,"occurred_at":null,"written_at":null,"imported_source_time":null,"payload":{}}"##,
        r##"{"event_kind":"TeachingRecorded","meaning_version":1,"actor":null,"run":"homer","session_card":null,"request":null,"occurred_at":"2023-11-14T22:13:20Z","written_at":null,"imported_source_time":null,"payload":{"domain":"claims","taught_at":"2023-11-14T22:13:20Z"}}"##,
    ];
    for (event, pinned) in events.into_iter().zip(pinned) {
        assert_eq!(String::from_utf8(encode(&event)).unwrap(), pinned);
        let read = decode(pinned.as_bytes()).expect("a pinned event reads");
        assert_eq!(read, event, "{pinned}");
        assert_eq!(encode(&read), pinned.as_bytes());
        // The build before wrote a part beside the request id. A log holds those bytes.
        let before = pinned.replace(r#""occurred_at""#, r#""part":null,"occurred_at""#);
        assert_ne!(before, pinned);
        assert_eq!(decode(before.as_bytes()).expect("older bytes read"), read);
    }
}
