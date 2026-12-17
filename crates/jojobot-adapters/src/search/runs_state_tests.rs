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

/// The index of a world and the port over it, wired as the binary wires them.
async fn searching(world: &LogHarness) -> (Arc<IndexedMemory>, Retrieval) {
    let memory = Arc::new(world.indexed().await);
    let search = Retrieval::new(memory.index(), vec![memory.clone()]);
    (memory, search)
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

/// The passages a bot finds of its own runs.
async fn passages(search: &Retrieval, bot: &str, word: &str) -> Vec<String> {
    search
        .search(&SearchQuery {
            asked_by: Some(EntityId(bot.into())),
            ..SearchQuery::text(word)
        })
        .await
        .expect("the search answers")
        .into_iter()
        .filter_map(|hit| match hit {
            Hit::Session { bot, snippet, .. } => Some(format!("{bot}: {snippet}")),
            _ => None,
        })
        .collect()
}

/// **The next search finds a beat, a correction of it and a new focus**, under the handle the
/// run's bot wears, and writes what is new of it. Paired: the corrected words are gone.
#[tokio::test]
async fn the_next_search_finds_what_a_run_says_now_and_writes_only_what_is_new() {
    use jojobot_domain::log::sessions::Change;
    use std::sync::atomic::Ordering;

    let world = a_world_with_a_bot("bot:milhouse").await;
    let bot = owner_of(&world, "bot:milhouse");
    let (memory, search) = searching(&world).await;
    append(
        &world,
        vec![started(&bot), beat("e1", 1, "a beat with runword")],
    )
    .await;
    assert_eq!(
        passages(&search, "bot:milhouse", "runword").await,
        ["bot:milhouse: a beat with runword"]
    );
    append(
        &world,
        vec![
            SessionEvent::SessionStarted(Started {
                run: RunId("r2".into()),
                card: SessionCardId("card-2".into()),
                bot: bot.clone(),
                focus: "another focus".into(),
                started_at: at(0),
                timezone: None,
                started_on: None,
            }),
            SessionEvent::JournalEntryWritten {
                run: RunId("r2".into()),
                entry: EntryId("f1".into()),
                ordinal: 1,
                at: at(1),
                on: None,
                text: "the second run".into(),
                beat: None,
                closing: false,
                closing_focus: None,
            },
        ],
    )
    .await;

    let written = || memory.index().documents_written.load(Ordering::SeqCst);
    let before = written();
    assert_eq!(
        passages(&search, "bot:milhouse", "second").await,
        ["bot:milhouse: the second run"]
    );
    append(&world, vec![beat("e2", 2, "a beat with glazeword")]).await;
    assert_eq!(
        passages(&search, "bot:milhouse", "glazeword").await.len(),
        1
    );
    assert_eq!(
        written() - before,
        2,
        "one document for each new beat, and none for the beats beside it"
    );

    append(
        &world,
        vec![
            SessionEvent::JournalEntryRevised {
                run: RunId("r1".into()),
                entry: EntryId("e1".into()),
                wording_ordinal: 2,
                text: "a beat with fixword".into(),
                touched: None,
                at: at(2),
            },
            SessionEvent::SessionChanged {
                run: RunId("r1".into()),
                change: Change::Focus("the kilnword".into()),
                at: at(2),
            },
        ],
    )
    .await;
    assert_eq!(
        passages(&search, "bot:milhouse", "fixword").await,
        ["bot:milhouse: a beat with fixword"]
    );
    assert_eq!(passages(&search, "bot:milhouse", "kilnword").await.len(), 2);
    assert!(
        passages(&search, "bot:milhouse", "runword")
            .await
            .is_empty()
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
    let (memory, search) = searching(&world).await;
    let index = memory.index();
    assert_eq!(passages(&search, "bot:milhouse", "runword").await.len(), 1);

    let before = index.documents_written.load(Ordering::SeqCst);
    capture("zeppelins".into()).await;
    memory.writer().drain().await;

    assert_eq!(
        search
            .search(&SearchQuery::text("zeppelins"))
            .await
            .expect("the search answers")
            .len(),
        1,
        "the new claim is found"
    );
    assert_eq!(
        index.documents_written.load(Ordering::SeqCst) - before,
        1,
        "one new claim is one new document"
    );
}
