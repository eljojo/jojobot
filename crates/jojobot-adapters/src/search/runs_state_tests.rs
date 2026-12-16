//! The session half of the index, fed from the sessions State of a log world.

use super::*;
use crate::testing::log_harness::LogHarness;
use jojobot_domain::log::command::Prepared;
use jojobot_domain::log::projection::Member;
use jojobot_domain::log::sessions::{SessionEvent, Started};
use jojobot_domain::log::{ObjectId, RunId, SessionCardId};
use jojobot_domain::memory::{EntityId, NewEntity};
use jojobot_domain::session::{EntryId, SessionError};

fn at(second: i64) -> jiff::Timestamp {
    jiff::Timestamp::from_second(1_790_000_000 + second).expect("a moment")
}

async fn a_world_with_a_bot(handle: &str) -> LogHarness {
    let world = LogHarness::boot(&Default::default(), &[]).await;
    world
        .writes
        .add_entity(NewEntity::new(EntityId(handle.into()), "A bot", "fixture"))
        .await
        .expect("the bot is created")
        .written()
        .expect("not blocked");
    world
}

async fn append(world: &LogHarness, events: Vec<SessionEvent>) {
    world
        .sessions
        .log()
        .execute(None, at(0), Member::Sessions, move |_| {
            Ok::<_, SessionError>(Prepared {
                events,
                answer: ((), String::new()),
            })
        })
        .await
        .expect("the events land");
}

fn owner_of(world: &LogHarness, handle: &str) -> ObjectId {
    world
        .sessions
        .read(|view| view.claims.resolve(handle).cloned())
        .expect("the State is lent")
        .expect("the bot resolves")
}

fn started(bot: &ObjectId) -> SessionEvent {
    SessionEvent::SessionStarted(Started {
        run: RunId("r1".into()),
        card: SessionCardId("card-1".into()),
        bot: bot.clone(),
        focus: "the focus".into(),
        started_at: at(0),
        timezone: None,
        started_on: None,
    })
}

fn beat(id: &str, ordinal: u64, text: &str) -> SessionEvent {
    SessionEvent::JournalEntryWritten {
        run: RunId("r1".into()),
        entry: EntryId(id.into()),
        ordinal,
        at: at(1),
        on: None,
        text: text.into(),
        beat: None,
        closing: false,
        closing_focus: None,
    }
}

/// **A beat written to the log is held under the handle its bot wears.** A second refresh over
/// the same State changes nothing, and a new beat is one change.
#[tokio::test]
async fn a_beat_in_the_sessions_state_is_held_under_its_bots_handle_and_a_new_beat_is_one_change() {
    let world = a_world_with_a_bot("bot:milhouse").await;
    let bot = owner_of(&world, "bot:milhouse");
    let index = Arc::new(FullTextIndex::open().expect("index opens"));
    let runs = IndexedRuns::new(world.sessions.clone(), index.clone());

    append(
        &world,
        vec![started(&bot), beat("e1", 1, "a beat with runword")],
    )
    .await;
    assert_eq!(runs.rebuild().expect("the runs land"), 1);
    assert_eq!(runs.rebuild().expect("nothing moved"), 0);
    let held = index.sessions.read().expect("the mirror").clone();
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].bot, EntityId("bot:milhouse".into()));
    assert_eq!(held[0].entries[0].text, "a beat with runword");

    append(&world, vec![beat("e2", 2, "a second beat with runword")]).await;
    assert_eq!(runs.rebuild().expect("the new beat lands"), 1);
    assert_eq!(
        index.sessions.read().expect("the mirror")[0].entries.len(),
        2
    );
}

/// **A capture writes the one document its claim is**, however many claims its subject
/// holds, and leaves the mail and the runs alone.
#[tokio::test]
async fn a_capture_on_a_thing_with_a_thousand_claims_writes_one_document() {
    use jojobot_domain::memory::NewFact;
    use std::sync::atomic::Ordering;

    let world = a_world_with_a_bot("bot:milhouse").await;
    let subject = EntityId("bot:milhouse".into());
    let capture = async |content: String| {
        world
            .writes
            .capture(NewFact::about(
                subject.clone(),
                content,
                jiff::civil::date(2026, 7, 1),
            ))
            .await
            .expect("the capture lands")
            .written()
            .expect("nothing blocks it");
    };
    for n in 0..1_000 {
        capture(format!("alpha observation {n}")).await;
    }
    let bot = owner_of(&world, "bot:milhouse");
    append(&world, vec![started(&bot), beat("e1", 1, "runword")]).await;
    let memory = world.indexed().await;
    let index = memory.index();
    let runs = IndexedRuns::new(world.sessions.clone(), index.clone());
    runs.rebuild().expect("the runs read");

    let before = index.documents_written.load(Ordering::SeqCst);
    let beats_before = index.session_entries_written();
    capture("zeppelins".into()).await;
    memory.writer().drain().await;
    runs.rebuild().expect("the runs read again");

    assert_eq!(
        index
            .search(&SearchQuery::text("zeppelins"))
            .expect("the search answers")
            .len(),
        1,
        "the new claim is found"
    );
    assert_eq!(index.session_entries_written(), beats_before);
    assert_eq!(
        index.documents_written.load(Ordering::SeqCst) - before,
        1,
        "one new claim is one new document"
    );
}
