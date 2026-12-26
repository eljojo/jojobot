//! Mail in search, over the real writer and the State it applies.

use super::*;
use crate::testing::log_harness::LogHarness;
use jojobot_domain::log::mail::Mail;
use jojobot_domain::mailbox::{
    Acting, MailboxName, Message, MessageId, MessageState, NewMessage, TakenBy,
};
use jojobot_domain::memory::{NewEntity, Override};
use jojobot_domain::testing::*;
use std::sync::atomic::Ordering;

struct Board {
    world: LogHarness,
    memory: Arc<IndexedMemory>,
    mail: Arc<Mail>,
    search: Retrieval,
}

impl Board {
    async fn new() -> Self {
        let world = LogHarness::boot(&Default::default(), &[]).await;
        for (handle, name) in [
            ("bot:alpha", "Alpha"),
            ("bot:beta", "Beta"),
            ("person:milhouse", "Milhouse"),
        ] {
            added(&world, handle, name).await;
        }
        let mail = world.mail.clone();
        for name in ["alpha", "beta"] {
            mail.create_mailbox(
                &MailboxName(name.into()),
                &EntityId(format!("bot:{name}")),
                None,
            )
            .await
            .unwrap()
            .written()
            .unwrap();
        }
        let memory = Arc::new(
            IndexedMemory::over_reads_that_can_go_blind(world.reads.clone(), world.writer())
                .expect("the index opens"),
        );
        memory.rebuild().await.expect("the index fills");
        let search = Retrieval::new(memory.index(), vec![memory.clone()]);
        Self {
            world,
            memory,
            mail,
            search,
        }
    }
    async fn post(&self, body: &str) -> Message {
        self.post_to("alpha", body).await
    }
    async fn post_to(&self, to: &str, body: &str) -> Message {
        self.mail
            .post_message(new_message(to, body, None))
            .await
            .unwrap()
            .written()
            .unwrap()
    }
    async fn asked(&self, word: &str) -> Result<Vec<Message>, MemoryError> {
        Ok(self
            .search
            .search(&mail_fixtures::asking_everywhere(word))
            .await?
            .into_iter()
            .filter_map(|hit| match hit {
                Hit::Message { message, .. } => Some(message),
                _ => None,
            })
            .collect())
    }
    async fn hits(&self, word: &str) -> Vec<Message> {
        self.asked(word).await.expect("the search answers")
    }
    /// How many documents the index has written.
    fn written(&self) -> usize {
        self.memory.index().documents_written.load(Ordering::SeqCst)
    }
}

async fn added(world: &LogHarness, handle: &str, name: &str) {
    world
        .writes
        .add_entity(NewEntity::new(EntityId(handle.into()), name, "fixture"))
        .await
        .unwrap()
        .written()
        .unwrap();
}

fn new_message(to: &str, body: &str, supersedes: Option<MessageId>) -> NewMessage {
    build_new_message(
        MailboxName(to.into()),
        body,
        "jojobot",
        jiff::Timestamp::UNIX_EPOCH,
    )
    .with_supersedes(supersedes)
}

fn acting() -> Acting<'static> {
    Acting::anyone_anytime()
}

#[tokio::test]
async fn mail_search_sorts_only_candidates_that_can_enter_the_page() {
    let board = Board::new().await;
    let mut posted = Vec::new();
    for _ in 0..160 {
        posted.push(board.post("gizmo report built owed").await.id);
    }
    let query = SearchQuery {
        asked_by: Some(EntityId("bot:alpha".into())),
        limit: 2,
        ..mail_fixtures::asking_everywhere("gizmo report built owed")
    };
    // Fill the index before observing the collector's work.
    board.search.search_page(&query).await.unwrap();
    distinct::SORTED.with(|count| count.set(0));
    let page = board.search.search_page(&query).await.unwrap();
    let sorted = distinct::SORTED.with(std::cell::Cell::get);
    let ids: Vec<_> = page
        .hits
        .iter()
        .filter_map(|hit| match hit {
            Hit::Message { message, .. } => Some(message.id.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(ids, posted[..2]);
    assert_eq!(page.total, 160);
    assert!(sorted > 0, "the collector was measured");
    assert!(
        sorted <= candidate_depth(2) * 2,
        "sorted {sorted} candidates"
    );
}

/// **Among messages of one rank the older leads**, by the instant its sender declared,
/// whichever was filed first.
#[tokio::test]
async fn tied_mail_is_served_oldest_first_by_its_instant() {
    let board = Board::new().await;
    let body = "gizmo report built owed";
    let query = SearchQuery {
        asked_by: Some(EntityId("bot:alpha".into())),
        ..mail_fixtures::asking_everywhere(body)
    };
    let mut posted = Vec::new();
    for second in [200, 100] {
        let message = build_new_message(
            MailboxName("alpha".into()),
            body,
            "jojobot",
            jiff::Timestamp::from_second(second).expect("an instant"),
        );
        let posting = board.mail.post_message(message).await.unwrap();
        posted.push(posting.written().unwrap().id);
        // Indexed as it arrives, so the index holds the newer message first.
        board.search.search_page(&query).await.unwrap();
    }
    let found: Vec<_> = board
        .search
        .search_page(&query)
        .await
        .unwrap()
        .hits
        .iter()
        .filter_map(|hit| match hit {
            Hit::Message { message, .. } => Some(message.id.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(found, [posted[1].clone(), posted[0].clone()]);
}

/// **A post writes no document, the next search writes one, and a search after it none.** A
/// delivery and a retirement write none either: the hit carries the state the State holds.
#[tokio::test]
async fn the_next_search_reads_a_post_once_and_a_hit_follows_the_state_of_its_message() {
    let board = Board::new().await;
    board.post("the kiln is relined").await;
    assert_eq!(board.hits("kiln").await.len(), 1);

    let (before, reads) = (board.written(), board.world.log().reads());
    let posted = board.post("the damper is hand-cut").await;
    assert_eq!(board.written(), before, "a post waits for no index");
    assert_eq!(board.hits("damper").await[0].state, MessageState::New);
    assert_eq!(board.written() - before, 1);

    board
        .mail
        .read_mailbox(&posted.mailbox, TakenBy::Reading, acting())
        .await
        .unwrap()
        .written()
        .unwrap();
    assert_eq!(board.hits("damper").await[0].state, MessageState::Read);
    board
        .mail
        .mark_processed(&posted.id, &posted.mailbox, Some("filed"), acting())
        .await
        .unwrap();
    assert_eq!(board.hits("damper").await[0].state, MessageState::Processed);
    assert_eq!(board.written() - before, 1);
    assert_eq!(board.world.log().reads(), reads, "no search reads the log");
}

/// **A post is answered while a search is still reading the mail into the index**, and the
/// next search finds it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_post_does_not_wait_for_a_search_that_reads_the_mail() {
    let board = Board::new().await;
    board.post("the kiln is relined").await;

    // The index writer is taken, so a reading stops where it would write.
    let (index, (taken, is_taken), (release, released)) = (
        board.memory.index(),
        std::sync::mpsc::channel(),
        std::sync::mpsc::channel::<()>(),
    );
    let holder = std::thread::spawn({
        let index = index.clone();
        move || {
            let _writer = index.writer.write().unwrap();
            taken.send(()).unwrap();
            let _ = released.recv();
        }
    });
    is_taken.recv().unwrap();
    let reading = std::thread::spawn({
        let index = index.clone();
        move || index.read_words()
    });
    while index.reading_words.try_lock().is_ok() {
        std::thread::yield_now();
    }

    let mail = board.mail.clone();
    let post = tokio::spawn(async move {
        mail.post_message(new_message("alpha", "the damper is hand-cut", None))
            .await
    });
    let answered = tokio::time::timeout(std::time::Duration::from_secs(5), post).await;
    release.send(()).unwrap();
    holder.join().unwrap();
    reading.join().unwrap().expect("the mail reads");

    assert!(answered.is_ok(), "the post waited for the search");
    assert_eq!(board.hits("kiln").await.len(), 1);
    assert_eq!(board.hits("damper").await.len(), 1);
}

/// **A search whose index write fails refuses, and the next one makes it up.** The post it
/// missed landed, and a later post does not hide it.
#[tokio::test]
async fn a_search_refuses_when_the_mail_cannot_be_indexed_and_the_next_one_makes_it_up() {
    let board = Board::new().await;
    board.post("the kiln is relined").await;
    assert_eq!(board.hits("kiln").await.len(), 1);

    board.post("the anvil is forged").await;
    board.memory.index().fail_next_commit();
    let refused = board.asked("kiln").await;
    assert!(
        refused.is_err(),
        "a part of the mail is no answer: {refused:?}"
    );
    board.post("the glaze is mixed").await;
    for word in ["kiln", "anvil", "glaze"] {
        assert_eq!(board.hits(word).await.len(), 1, "{word}");
    }
}

/// **A search refuses while the State cannot be read**, when a write is owed to the index.
/// The write landed, and the search finds it once the State answers.
#[tokio::test]
async fn a_search_refuses_while_the_state_cannot_answer_for_a_post() {
    let board = Board::new().await;
    let posted = board.post("the damper is hand-cut").await;
    board.memory.blind_reads(true);
    assert!(board.asked("damper").await.is_err());
    assert!(
        board
            .mail
            .message_by_id(&posted.id)
            .await
            .unwrap()
            .is_some()
    );
    board.memory.blind_reads(false);
    assert_eq!(board.hits("damper").await.len(), 1);
}

#[tokio::test]
async fn a_replacement_shows_on_the_original_and_setting_it_aside_restores_the_original() {
    let board = Board::new().await;
    let before = board.memory.index().reader.searcher().num_docs();
    let original = board.post("the flue is forged").await;
    let replacement = board
        .mail
        .post_message(new_message(
            "alpha",
            "the chimney is pressed",
            Some(original.id.clone()),
        ))
        .await
        .unwrap()
        .written()
        .unwrap();
    assert_eq!(
        board.hits("forged").await[0].superseded_by,
        Some(replacement.id.clone())
    );
    assert_eq!(board.hits("pressed").await.len(), 1);
    board
        .mail
        .quarantine(&replacement.id, &replacement.mailbox, "set aside", acting())
        .await
        .unwrap();
    assert!(board.hits("pressed").await.is_empty());
    assert_eq!(
        board.memory.index().reader.searcher().num_docs(),
        before + 1,
        "the message set aside left the index, and is not only hidden"
    );
    let restored = board.hits("forged").await;
    assert_eq!(restored.len(), 1);
    assert_eq!(restored[0].state, MessageState::New);
    assert!(restored[0].superseded_by.is_none());
}

/// **No text of a person's box is in the index**, posted there or moved there with its box.
/// Paired with a bot's mail, which the same searches find.
#[tokio::test]
async fn mail_in_a_persons_box_never_enters_the_index() {
    let board = Board::new().await;
    let (person, bot) = (
        EntityId("person:milhouse".into()),
        EntityId("bot:alpha".into()),
    );
    board.post_to("beta", "the kiln is relined").await;
    board.post("the zebra is hidden").await;
    assert_eq!(board.hits("zebra").await.len(), 1);

    board.mail.repoint_owner(&bot, &person).await.unwrap();
    board
        .post_to("person-milhouse", "the giraffe is hidden")
        .await;
    for word in ["zebra", "giraffe"] {
        assert!(board.hits(word).await.is_empty(), "{word}");
    }
    assert_eq!(board.hits("kiln").await.len(), 1);

    board.mail.repoint_owner(&person, &bot).await.unwrap();
    assert_eq!(board.hits("zebra").await.len(), 1);
    assert_eq!(board.hits("kiln").await.len(), 1);
}

#[tokio::test]
async fn a_search_leaves_every_message_state_as_it_found_it() {
    let board = Board::new().await;
    board.post("the kiln is relined").await;
    board.post("the damper is hand-cut").await;
    let before = board.mail.list_mailboxes().await.unwrap();
    assert_eq!(board.hits("kiln").await.len(), 1);
    assert_eq!(board.mail.list_mailboxes().await.unwrap(), before);
}

/// **A refused post is in no index**, beside one that landed.
#[tokio::test]
async fn a_blocked_post_indexes_nothing() {
    let board = Board::new().await;
    board.post("the one that started").await;
    let blocked = board
        .mail
        .post_message(new_message("delta", "blockedneedle", None))
        .await
        .unwrap();
    assert!(matches!(
        blocked,
        jojobot_domain::mailbox::Guarded::Blocked { .. }
    ));
    assert!(board.hits("blockedneedle").await.is_empty());
    assert_eq!(board.hits("started").await.len(), 1);
}

/// **A handle in a message reads as it stands now**: one that named nothing at the post
/// resolves once the thing is there, and a rename is found by the new name and not by the old.
#[tokio::test]
async fn a_message_that_names_a_thing_follows_the_thing() {
    let board = Board::new().await;
    board.post("the kiln is for @thing:kettle").await;
    let named_nothing = board.hits("kiln").await[0].body.clone();
    assert!(named_nothing.contains("no such handle"), "{named_nothing}");

    added(&board.world, "thing:kettle", "Kettle").await;
    assert_eq!(
        board.hits("kiln").await[0].body,
        "the kiln is for @thing:kettle"
    );

    board.post("the glaze is for @thing:kettle").await;
    assert_eq!(board.hits("glaze").await.len(), 1);
    board
        .world
        .writes
        .rename_entity(
            &EntityId("thing:kettle".into()),
            &EntityId("thing:teapot".into()),
            None,
            jiff::civil::date(2026, 7, 2),
            Override::none(),
            None,
        )
        .await
        .expect("the rename lands");
    assert_eq!(
        board.hits("teapot").await[0].body,
        "the glaze is for @thing:teapot"
    );
    assert!(
        board
            .hits("kettle")
            .await
            .iter()
            .all(|hit| !hit.body.contains("glaze"))
    );
}

async fn renamed(board: &Board, from: &str, to: &str) {
    board
        .world
        .writes
        .rename_entity(
            &EntityId(from.into()),
            &EntityId(to.into()),
            None,
            jiff::civil::date(2026, 7, 2),
            Override::none(),
            None,
        )
        .await
        .expect("the rename lands")
        .written()
        .expect("not blocked");
}

/// **A rename that gives a thing the handle a message named as unknown** serves the mention
/// as known, with no write to mail.
#[tokio::test]
async fn a_rename_onto_a_handle_mail_names_as_unknown_serves_it_as_known() {
    let board = Board::new().await;
    added(&board.world, "person:wiggum", "Wiggum").await;
    board.post("the kiln is for @person:edna-krabappel").await;
    let premise = board.hits("kiln").await[0].body.clone();
    assert!(premise.contains("no such handle"), "{premise}");
    renamed(&board, "person:wiggum", "person:edna-krabappel").await;
    let state = board.mail.scan_messages().await.unwrap();
    assert_ne!(state[0].body, premise, "the rename moves the State");
    assert_eq!(board.hits("kiln").await[0].body, state[0].body);
}

/// A collection rename rereads missing numbered mentions in both State and search.
/// Found members use their own handles; missing numbers keep one unresolved marker.
#[tokio::test]
async fn a_rename_of_a_collection_rereads_mail_naming_a_number_it_lacks() {
    let board = numbered_mail_board().await;
    board
        .post("the lid is on @topic:widgets/7 and @topic:widgets/32")
        .await;
    for (from, to) in [
        ("topic:widgets", "topic:gamma"),
        ("topic:gamma", "topic:delta"),
    ] {
        renamed(&board, from, to).await;
        for _ in 0..3 {
            let state = board.mail.scan_messages().await.unwrap();
            let expected = format!("the lid is on @{to}/7 (no such handle) and @thing:kettle");
            assert_eq!(state[0].body, expected);
            assert_eq!(board.hits("lid").await[0].body, state[0].body);
        }
    }
}

/// **A message that named a missing thing keeps the words that called it unknown in the index
/// after the thing is made**, until a handle moves or the index is filled again. What it
/// serves no longer says them.
#[tokio::test]
async fn a_message_that_named_a_missing_thing_keeps_its_unknown_words_in_the_index() {
    let board = Board::new().await;
    board.post("the kiln is for @thing:teapot").await;
    // The search makes the index read the message while the thing is missing.
    assert_eq!(board.hits("handle").await.len(), 1);
    added(&board.world, "thing:teapot", "Teapot").await;
    // A message posted after the thing is there never held those words.
    board.post("the glaze is for @thing:teapot").await;

    let found = board.hits("handle").await;
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].body, "the kiln is for @thing:teapot");
    assert_eq!(board.hits("teapot").await.len(), 2);
    let unreadable = SearchQuery {
        mail_visibility: Default::default(),
        ..mail_fixtures::asking_everywhere("handle")
    };
    let hidden = board.search.search(&unreadable).await.unwrap();
    assert!(
        !hidden.iter().any(|hit| matches!(hit, Hit::Message { .. })),
        "{hidden:?}"
    );

    added(&board.world, "person:wiggum", "Wiggum").await;
    renamed(&board, "person:wiggum", "person:edna-krabappel").await;
    assert!(board.hits("handle").await.is_empty());
    assert_eq!(board.hits("teapot").await.len(), 2);
}

/// An index filled from the State after the thing is made holds no unknown words.
#[tokio::test]
async fn an_index_filled_after_the_thing_is_made_holds_no_unknown_words() {
    let board = Board::new().await;
    board.post("the kiln is for @thing:teapot").await;
    assert_eq!(board.hits("handle").await.len(), 1);
    added(&board.world, "thing:teapot", "Teapot").await;
    assert_eq!(board.hits("handle").await.len(), 1);

    let cold = Arc::new(
        IndexedMemory::over_reads_that_can_go_blind(
            board.world.reads.clone(),
            board.world.writer(),
        )
        .expect("the index opens"),
    );
    cold.rebuild().await.expect("the index fills");
    let search = Retrieval::new(cold.index(), vec![cold.clone()]);
    let asked = async |word: &str| {
        search
            .search(&mail_fixtures::asking_everywhere(word))
            .await
            .expect("the search answers")
            .into_iter()
            .filter(|hit| matches!(hit, Hit::Message { .. }))
            .count()
    };
    assert_eq!(asked("handle").await, 0);
    assert_eq!(asked("teapot").await, 1);
}

async fn numbered_mail_board() -> Board {
    let board = Board::new().await;
    let collection = EntityId("topic:widgets".into());
    let member = EntityId("thing:kettle".into());
    let writes = &board.world.writes;
    for (handle, name, parent) in [
        (&collection, "Widgets", None),
        (&member, "Kettle", Some(collection.clone())),
    ] {
        writes
            .add_entity(NewEntity {
                parent,
                ..NewEntity::new(handle.clone(), name, "fixture")
            })
            .await
            .unwrap()
            .written()
            .unwrap();
    }
    for (subject, key, value) in [
        (&collection, "numbers_by", "number"),
        (&member, "number", "32"),
    ] {
        let mut fact = build_new_fact(subject.clone(), "numbered", jiff::civil::date(2026, 7, 1));
        fact.fields = [(key.to_string(), value.to_string())].into();
        fact.sets = [key.to_string()].into();
        writes.capture(fact).await.unwrap().written().unwrap();
    }
    board
}

#[tokio::test]
async fn mail_numbered_reader_keeps_one_marker_after_two_renames() {
    let board = numbered_mail_board().await;
    let posted = board
        .post("see @topic:widgets/32 and @topic:widgets/7")
        .await;
    for (from, to) in [
        ("topic:widgets", "topic:gamma"),
        ("topic:gamma", "topic:delta"),
    ] {
        renamed(&board, from, to).await;
        for _ in 0..3 {
            let read = board.mail.message_by_id(&posted.id).await.unwrap().unwrap();
            assert_eq!(
                read.body,
                format!("see @thing:kettle and @{to}/7 (no such handle)")
            );
        }
    }
}

#[tokio::test]
async fn mail_numbered_reader_keeps_a_merged_collection_spelling() {
    let board = Board::new().await;
    let writes = &board.world.writes;
    for (handle, name, parent) in [
        ("topic:gamma", "Gamma", None),
        ("topic:epsilon", "Epsilon", None),
        (
            "thing:kettle",
            "Kettle",
            Some(EntityId("topic:epsilon".into())),
        ),
    ] {
        writes
            .add_entity(NewEntity {
                parent,
                ..NewEntity::new(EntityId(handle.into()), name, "fixture")
            })
            .await
            .unwrap()
            .written()
            .unwrap();
    }
    for (handle, key, value) in [
        ("topic:gamma", "numbers_by", "number"),
        ("topic:epsilon", "numbers_by", "number"),
        ("thing:kettle", "number", "1"),
    ] {
        let mut fact = build_new_fact(
            EntityId(handle.into()),
            "numbered",
            jiff::civil::date(2026, 7, 1),
        );
        fact.fields = [(key.to_string(), value.to_string())].into();
        fact.sets = [key.to_string()].into();
        writes.capture(fact).await.unwrap().written().unwrap();
    }
    let posted = board.post("see @topic:gamma/1 and @topic:gamma/99").await;
    writes
        .merge(
            &EntityId("topic:gamma".into()),
            &EntityId("topic:epsilon".into()),
            None,
            jiff::civil::date(2026, 7, 2),
            &EntityId("bot:alpha".into()),
            None,
        )
        .await
        .unwrap();
    for _ in 0..3 {
        let read = board.mail.message_by_id(&posted.id).await.unwrap().unwrap();
        assert_eq!(read.body, "see @topic:gamma/1 and @topic:gamma/99");
        assert_eq!(board.hits("see").await[0].body, read.body);
    }
}

/// **A rename whose outcome the store could not say reaches the mail** once a later write has
/// recovered it, though the rename itself was answered as an error. A claim recovered the same
/// way is a search hit.
#[tokio::test]
async fn a_recovered_rename_reaches_the_message_that_names_the_thing() {
    use jojobot_domain::log::testing::{Fault, FaultLog};
    let board = Board::new().await;
    added(&board.world, "thing:kettle", "Kettle").await;
    board.post("the glaze is for @thing:kettle").await;
    assert_eq!(board.hits("kettle").await.len(), 1);

    board.world.log().inject(Fault::LandedWithNoFence).await;
    board
        .world
        .writes
        .rename_entity(
            &EntityId("thing:kettle".into()),
            &EntityId("thing:teapot".into()),
            None,
            jiff::civil::date(2026, 7, 2),
            Override::none(),
            None,
        )
        .await
        .expect_err("the store cannot say what became of the rename");
    board.post("the damper is hand-cut").await;

    assert_eq!(
        board.hits("teapot").await[0].body,
        "the glaze is for @thing:teapot"
    );

    board.world.log().inject(Fault::LandedWithNoFence).await;
    board
        .world
        .writes
        .capture(build_new_fact(
            EntityId("thing:teapot".into()),
            "carries a zeppelin",
            jiff::civil::date(2026, 7, 2),
        ))
        .await
        .expect_err("the store cannot say what became of the claim");
    let found = board
        .search
        .search(&mail_fixtures::asking_everywhere("zeppelin"))
        .await
        .unwrap();
    assert!(
        found.iter().any(|hit| matches!(hit, Hit::Fact { .. })),
        "{found:?}"
    );
}

/// **A capture leaves the mail alone**: one document is written, for the claim.
#[tokio::test]
async fn a_capture_reads_no_mail() {
    let board = Board::new().await;
    board.post("the kiln is relined").await;
    board.post("the damper is hand-cut").await;
    assert_eq!(board.hits("kiln").await.len(), 1);
    let before = board.written();
    board
        .world
        .writes
        .capture(build_new_fact(
            EntityId("person:milhouse".into()),
            "keeps a zeppelin",
            jiff::civil::date(2026, 7, 1),
        ))
        .await
        .unwrap()
        .written()
        .unwrap();
    assert_eq!(board.hits("damper").await.len(), 1);
    assert_eq!(board.written() - before, 1);
}
