//! Mail search reads the same State the real writer applies and publishes.

use super::*;
use crate::testing::log_harness::LogHarness;
use crate::writer::publish::{Change, Subscriber};
use jojobot_domain::clock::Clock;
use jojobot_domain::log::LogError;
use jojobot_domain::log::mail::Mail;
use jojobot_domain::log::projection::{FamilyLender, FamilyPort, FamilyView, Member};
use jojobot_domain::mailbox::{
    Acting, MailboxName, Message, MessageId, MessageState, NewMessage, TakenBy,
};
use jojobot_domain::memory::NewEntity;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// Faults are on the shared lender; no mailbox implementation or second State stands in.
struct Reads {
    inner: Arc<dyn FamilyPort>,
    count: AtomicUsize,
    down: AtomicBool,
    after: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}
impl FamilyLender for Reads {
    fn lend(&self, read: &mut dyn FnMut(FamilyView<'_>)) -> bool {
        self.count.fetch_add(1, Ordering::SeqCst);
        if self.down.load(Ordering::SeqCst) {
            return false;
        }
        let lent = self.inner.lend(read);
        let after = self.after.lock().unwrap().take();
        if let Some(after) = after {
            after();
        }
        lent
    }
}
#[async_trait]
impl FamilyPort for Reads {
    async fn settle(&self) -> Result<(), LogError> {
        self.inner.settle().await
    }
    async fn submit(
        &self,
        receipt: Option<(jojobot_domain::request::Reservation, String)>,
        members: Vec<Member>,
        at: jiff::Timestamp,
    ) -> Result<(), LogError> {
        self.inner.submit(receipt, members, at).await
    }
    fn needs_the_writer(&self) -> bool {
        self.inner.needs_the_writer()
    }
}

/// The first publication can wait while another real command queues behind it.
#[derive(Default)]
struct Gate {
    armed: AtomicBool,
    entered: tokio::sync::Notify,
    release: tokio::sync::Notify,
}
#[async_trait]
impl Subscriber for Gate {
    async fn changed(&self, changes: &[Change]) {
        if changes
            .iter()
            .any(|change| matches!(change, Change::Appended(_)))
            && self.armed.swap(false, Ordering::SeqCst)
        {
            self.entered.notify_one();
            self.release.notified().await;
        }
    }
}

struct Board {
    _world: LogHarness,
    _memory: Arc<IndexedMemory>,
    mail: Arc<Mail>,
    reads: Arc<Reads>,
    projection: Arc<IndexedMailboxes>,
    index: Arc<FullTextIndex>,
    gate: Arc<Gate>,
}
impl Board {
    async fn new(subscribe: bool) -> Self {
        let world = LogHarness::boot(&Default::default(), &[]).await;
        for (handle, name) in [
            ("bot:alpha", "Alpha"),
            ("bot:beta", "Beta"),
            ("person:milhouse", "Milhouse"),
            ("person:homer", "Homer"),
        ] {
            world
                .writes
                .add_entity(NewEntity::new(EntityId(handle.into()), name, "fixture"))
                .await
                .unwrap()
                .written()
                .unwrap();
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
        let memory = Arc::new(world.indexed().await);
        let index = memory.index();
        let reads = Arc::new(Reads {
            inner: world.writer().family_port(),
            count: AtomicUsize::new(0),
            down: AtomicBool::new(false),
            after: Mutex::new(None),
        });
        let reader = Arc::new(
            Mail::over_log(reads.clone(), Clock::Real).serialised_by(world.writer().serial()),
        );
        let gate = Arc::new(Gate::default());
        let subscriber: Arc<dyn Subscriber> = gate.clone();
        world
            .writer()
            .subscribe_borrowed(Arc::downgrade(&subscriber));
        let projection = Arc::new(IndexedMailboxes::new(reader, index.clone()));
        if subscribe {
            projection.subscribe();
        }
        projection.rebuild().await.unwrap();
        Self {
            _world: world,
            _memory: memory,
            mail,
            reads,
            projection,
            index,
            gate,
        }
    }
    async fn post(&self, body: &str) -> Message {
        self.mail
            .post_message(new_message("alpha", body, None))
            .await
            .unwrap()
            .written()
            .unwrap()
    }
    fn hits(&self, word: &str) -> Vec<Message> {
        self.index
            .search(&mail_fixtures::asking_everywhere(word))
            .unwrap()
            .into_iter()
            .filter_map(|hit| match hit {
                Hit::Message { message, .. } => Some(message),
                _ => None,
            })
            .collect()
    }
    fn reads(&self) -> usize {
        self.reads.count.load(Ordering::SeqCst)
    }
    fn stale(&self) {
        assert_eq!(self.index.mail_coverage(), Coverage::Partial(Behind::Stale));
    }
    fn loaded(&self) {
        assert_eq!(self.index.mail_coverage(), Coverage::Loaded);
    }
    async fn current(&self) {
        let before = self.reads();
        self.projection.refresh().await.expect("refreshes");
        assert_eq!(self.reads() - before, 0, "the board is already held");
    }
    async fn person_box(&self) {
        self.mail
            .create_mailbox(
                &MailboxName("person-milhouse".into()),
                &EntityId("person:milhouse".into()),
                None,
            )
            .await
            .unwrap()
            .written()
            .unwrap();
    }
}
fn new_message(to: &str, body: &str, supersedes: Option<MessageId>) -> NewMessage {
    NewMessage {
        mailbox: MailboxName(to.into()),
        body: body.into(),
        subject: None,
        sender: "jojobot".into(),
        sent_at: jiff::Timestamp::UNIX_EPOCH,
        in_reply_to: None,
        supersedes,
        sender_mail_waiting_at_send: None,
        posted_by_session: None,
    }
}
fn acting() -> Acting<'static> {
    Acting::anyone_anytime()
}

#[tokio::test]
async fn a_board_read_in_flight_does_not_clear_a_failure_it_predates() {
    let board = Board::new(false).await;
    board.post("the damper is hand-cut").await;
    board.projection.rebuild().await.unwrap();
    board.loaded();
    let index = board.index.clone();
    *board.reads.after.lock().unwrap() = Some(Box::new(move || index.mail_refresh_failed()));
    board.projection.rebuild().await.unwrap();
    board.stale();
}
#[tokio::test]
async fn a_board_read_that_began_after_a_failure_clears_it() {
    let board = Board::new(false).await;
    board.post("the damper is hand-cut").await;
    board.loaded();
    board.reads.down.store(true, Ordering::SeqCst);
    board.index.mail_refresh_failed();
    board.projection.refresh().await.expect("refreshes");
    board.stale();
    board.reads.down.store(false, Ordering::SeqCst);
    board.projection.refresh().await.expect("refreshes");
    board.loaded();
    assert_eq!(board.hits("damper").len(), 1);
}
#[tokio::test]
async fn a_posted_message_is_findable_at_once_and_its_state_follows_it() {
    let board = Board::new(true).await;
    let posted = board.post("the damper is hand-cut").await;
    assert_eq!(board.hits("damper")[0].state, MessageState::New);
    board
        .mail
        .mark_processed(&posted.id, &posted.mailbox, Some("filed"), acting())
        .await
        .unwrap();
    assert_eq!(board.hits("damper")[0].state, MessageState::Processed);
    board.current().await;
}

/// **The index takes a write from what the writer published**, and not from the store.
#[tokio::test]
async fn a_post_reaches_the_index_with_no_read_of_the_store() {
    let board = Board::new(true).await;
    let before = board._world.log().reads();
    board.post("the damper is hand-cut").await;
    assert_eq!(board.hits("damper").len(), 1, "the post is in the index");
    assert_eq!(board._world.log().reads(), before);
}

/// The State write succeeds even when its projection cannot commit.
#[tokio::test]
async fn mail_verbs_that_land_while_the_index_fails_leave_the_index_behind() {
    for operation in ["post", "box", "message", "process"] {
        let board = Board::new(true).await;
        let first = board.post("the damper is hand-cut").await;
        board.loaded();
        board.index.fail_next_commit();
        let expected = match operation {
            "post" => {
                let posted = board.post("the glaze is mixed").await;
                assert!(
                    board
                        .mail
                        .message_by_id(&posted.id)
                        .await
                        .unwrap()
                        .is_some()
                );
                MessageState::New
            }
            "box" => {
                let delivery = board
                    .mail
                    .read_mailbox(&first.mailbox, TakenBy::Reading, acting())
                    .await
                    .unwrap()
                    .written()
                    .unwrap();
                assert_eq!(delivery.messages.len(), 1);
                MessageState::Read
            }
            "message" => {
                board.mail.read_message(&first.id, acting()).await.unwrap();
                MessageState::Read
            }
            _ => {
                board
                    .mail
                    .mark_processed(&first.id, &first.mailbox, Some("filed"), acting())
                    .await
                    .unwrap();
                MessageState::Processed
            }
        };
        assert_eq!(
            board
                .mail
                .message_by_id(&first.id)
                .await
                .unwrap()
                .unwrap()
                .state,
            expected,
            "{operation}"
        );
        board.stale();
        board.projection.refresh().await.expect("refreshes");
        board.loaded();
        assert_eq!(board.hits("damper")[0].state, expected, "{operation}");
    }
}
#[tokio::test]
async fn a_delivery_reads_the_boxes_once_however_many_messages_it_carries() {
    let board = Board::new(true).await;
    for word in ["kiln", "glaze", "anvil", "ledger", "orchard"] {
        board.post(&format!("the {word} is relined")).await;
    }
    let before = board.reads();
    let delivered = board
        .mail
        .read_mailbox(&MailboxName("alpha".into()), TakenBy::Reading, acting())
        .await
        .unwrap()
        .written()
        .unwrap();
    assert_eq!(delivered.messages.len(), 5);
    assert_eq!(board.reads() - before, 2, "one box read and one batch read");
    for word in ["kiln", "glaze", "anvil", "ledger", "orchard"] {
        assert_eq!(board.hits(word)[0].state, MessageState::Read);
    }
    board.current().await;
}
#[tokio::test]
async fn a_delivery_a_read_and_a_retirement_leave_the_next_refresh_nothing_to_read() {
    let board = Board::new(true).await;
    let second = board.post("the glaze is mixed").await;
    board
        .mail
        .read_mailbox(&second.mailbox, TakenBy::Reading, acting())
        .await
        .unwrap()
        .written()
        .unwrap();
    assert_eq!(board.hits("glaze")[0].state, MessageState::Read);
    board.current().await;
    board.mail.read_message(&second.id, acting()).await.unwrap();
    board.current().await;
    board
        .mail
        .mark_processed(&second.id, &second.mailbox, Some("filed"), acting())
        .await
        .unwrap();
    assert_eq!(board.hits("glaze")[0].state, MessageState::Processed);
    board.current().await;
}
#[tokio::test]
async fn a_replacement_updates_the_original_and_quarantine_restores_it_without_a_board_read() {
    let board = Board::new(true).await;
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
        board.hits("forged")[0].superseded_by,
        Some(replacement.id.clone())
    );
    board.current().await;
    board
        .mail
        .quarantine(&replacement.id, &replacement.mailbox, "set aside", acting())
        .await
        .unwrap();
    assert!(board.hits("pressed").is_empty());
    let restored = board.hits("forged");
    assert_eq!(restored.len(), 1);
    assert_eq!(restored[0].state, MessageState::New);
    assert!(restored[0].superseded_by.is_none());
    board.current().await;
}

/// A successful later publication must not vouch for a message its predecessor missed.
#[tokio::test]
async fn a_post_whose_reindex_failed_stays_stale_after_the_next_post_until_a_board_read() {
    let board = Board::new(true).await;
    board.index.fail_next_commit();
    board.post("the anvil is forged").await;
    board.stale();
    board.post("the glaze is mixed").await;
    board.stale();
    assert!(board.hits("anvil").is_empty());
    assert_eq!(board.hits("glaze").len(), 1);
    board.projection.refresh().await.expect("refreshes");
    board.loaded();
    assert_eq!(board.hits("anvil").len(), 1);
    assert_eq!(board.hits("glaze").len(), 1);
}

#[tokio::test]
async fn queued_mail_commands_cannot_publish_an_older_message_over_a_newer_one() {
    let board = Board::new(true).await;
    let posted = board.post("the glaze is mixed").await;
    board.gate.armed.store(true, Ordering::SeqCst);
    let read = tokio::spawn({
        let mail = board.mail.clone();
        let id = posted.id.clone();
        async move { mail.read_message(&id, acting()).await.unwrap() }
    });
    board.gate.entered.notified().await;
    let mut retiring = tokio::spawn({
        let mail = board.mail.clone();
        let posted = posted.clone();
        async move {
            mail.mark_processed(&posted.id, &posted.mailbox, Some("filed"), acting())
                .await
                .unwrap()
        }
    });
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(50), &mut retiring)
            .await
            .is_err(),
        "the next command passed the held publication"
    );
    board.gate.release.notify_one();
    read.await.unwrap();
    retiring.await.unwrap();
    assert_eq!(board.hits("glaze")[0].state, MessageState::Processed);
    board.current().await;
}
#[tokio::test]
async fn a_rebuild_queued_with_two_posts_cannot_erase_either_post() {
    let board = Board::new(true).await;
    board.gate.armed.store(true, Ordering::SeqCst);
    let first = tokio::spawn({
        let mail = board.mail.clone();
        async move {
            mail.post_message(new_message("alpha", "the anvil is forged", None))
                .await
                .unwrap()
        }
    });
    board.gate.entered.notified().await;
    let rebuild = tokio::spawn({
        let projection = board.projection.clone();
        async move { projection.rebuild().await.unwrap() }
    });
    let second = tokio::spawn({
        let mail = board.mail.clone();
        async move {
            mail.post_message(new_message("alpha", "the glaze is mixed", None))
                .await
                .unwrap()
        }
    });
    board.gate.release.notify_one();
    first.await.unwrap();
    rebuild.await.unwrap();
    second.await.unwrap();
    assert_eq!(board.hits("anvil").len(), 1);
    assert_eq!(board.hits("glaze").len(), 1);
    board.current().await;
}
#[tokio::test]
async fn two_subscribers_over_one_index_share_the_writer_order() {
    let board = Board::new(true).await;
    let second = Arc::new(IndexedMailboxes::new(
        board.mail.clone(),
        board.index.clone(),
    ));
    second.subscribe();
    let posted = board.post("the glaze is mixed").await;
    second.rebuild().await.unwrap();
    board
        .mail
        .mark_processed(&posted.id, &posted.mailbox, Some("filed"), acting())
        .await
        .unwrap();
    board.projection.refresh().await.expect("refreshes");
    second.refresh().await.expect("refreshes");
    assert_eq!(board.hits("glaze")[0].state, MessageState::Processed);
}
#[tokio::test]
async fn a_rebuild_evicts_a_quarantined_message_and_keeps_its_neighbour() {
    let board = Board::new(false).await;
    let doomed = board.post("the kiln is relined").await;
    board.post("the damper is hand-cut").await;
    board.projection.rebuild().await.unwrap();
    assert_eq!(board.hits("kiln").len(), 1);
    board
        .mail
        .quarantine(&doomed.id, &doomed.mailbox, "set aside", acting())
        .await
        .unwrap();
    board.projection.rebuild().await.unwrap();
    assert!(board.hits("kiln").is_empty());
    assert_eq!(board.hits("damper").len(), 1);
}
#[tokio::test]
async fn an_unavailable_lender_logs_the_failed_projection_and_keeps_the_write() {
    let logged = crate::log_capture::log_sink();
    let board = Board::new(true).await;
    board.reads.down.store(true, Ordering::SeqCst);
    let posted = board.post("the damper is hand-cut").await;
    assert!(
        board
            .mail
            .message_by_id(&posted.id)
            .await
            .unwrap()
            .is_some()
    );
    board.stale();
    assert!(board.hits("damper").is_empty());
    assert!(logged.text().contains("the mail State is not available"));
    board.reads.down.store(false, Ordering::SeqCst);
    board.projection.refresh().await.expect("refreshes");
    assert_eq!(board.hits("damper").len(), 1);
    board.loaded();
}
#[tokio::test]
async fn mail_in_a_persons_box_never_enters_the_index() {
    let board = Board::new(false).await;
    board.person_box().await;
    board
        .mail
        .post_message(new_message("person-milhouse", "the zebra is hidden", None))
        .await
        .unwrap()
        .written()
        .unwrap();
    board.post("the kiln is relined").await;
    board.projection.rebuild().await.unwrap();
    board.projection.subscribe();
    assert!(board.hits("zebra").is_empty());
    assert_eq!(board.hits("kiln").len(), 1);
    let private = board
        .mail
        .post_message(new_message(
            "person-milhouse",
            "the giraffe is hidden",
            None,
        ))
        .await
        .unwrap()
        .written()
        .unwrap();
    assert!(board.hits("giraffe").is_empty());
    board
        .mail
        .read_message(&private.id, acting())
        .await
        .unwrap();
    assert!(board.hits("giraffe").is_empty());
    board
        .mail
        .mark_processed(&private.id, &private.mailbox, Some("filed"), acting())
        .await
        .unwrap();
    assert!(board.hits("giraffe").is_empty());
    assert!(board.hits("zebra").is_empty());
    assert_eq!(board.hits("kiln").len(), 1);
}
#[tokio::test]
async fn repointing_a_public_box_to_a_person_removes_its_text_and_repointing_back_restores_it() {
    let board = Board::new(true).await;
    board.post("the zebra is hidden").await;
    board
        .mail
        .post_message(new_message("beta", "the kiln is relined", None))
        .await
        .unwrap()
        .written()
        .unwrap();
    assert_eq!(board.hits("zebra").len(), 1);
    board
        .mail
        .repoint_owner(
            &EntityId("bot:alpha".into()),
            &EntityId("person:milhouse".into()),
        )
        .await
        .unwrap();
    assert!(board.hits("zebra").is_empty());
    assert_eq!(board.hits("kiln").len(), 1);
    board
        .mail
        .repoint_owner(
            &EntityId("person:milhouse".into()),
            &EntityId("bot:alpha".into()),
        )
        .await
        .unwrap();
    assert_eq!(board.hits("zebra").len(), 1);
    board.current().await;
}
#[tokio::test]
async fn a_message_indexed_by_a_publication_is_evicted_when_quarantined() {
    let board = Board::new(true).await;
    let doomed = board.post("the glaze is unmixed").await;
    board.post("the shelves are warped").await;
    assert_eq!(board.hits("glaze").len(), 1);
    board
        .mail
        .quarantine(&doomed.id, &doomed.mailbox, "set aside", acting())
        .await
        .unwrap();
    assert!(board.hits("glaze").is_empty());
    assert_eq!(board.hits("warped").len(), 1);
}
#[tokio::test]
async fn a_search_leaves_every_message_state_as_it_found_it() {
    let board = Board::new(true).await;
    board.post("the kiln is relined").await;
    board.post("the damper is hand-cut").await;
    let before = board.mail.list_mailboxes().await.unwrap();
    let search = Retrieval::new(board.index.clone(), vec![board.projection.clone()]);
    assert_eq!(
        search
            .search(&mail_fixtures::asking_everywhere("kiln"))
            .await
            .unwrap()
            .len(),
        1
    );
    assert_eq!(board.mail.list_mailboxes().await.unwrap(), before);
}
#[tokio::test]
async fn a_rebuild_loads_the_board_and_a_blocked_post_indexes_nothing() {
    let board = Board::new(false).await;
    board.post("written before the server started").await;
    assert!(board.hits("started").is_empty());
    assert_eq!(board.projection.rebuild().await.unwrap(), 1);
    board.projection.subscribe();
    assert_eq!(board.hits("started").len(), 1);
    let blocked = board
        .mail
        .post_message(new_message("delta", "blockedneedle", None))
        .await
        .unwrap();
    assert!(matches!(
        blocked,
        jojobot_domain::mailbox::Guarded::Blocked { .. }
    ));
    assert!(board.hits("blockedneedle").is_empty());
    assert_eq!(board.hits("started").len(), 1);
}

/// **A rename re-reads only the messages that mention the renamed thing.** The hit
/// serves the handle the thing wears now, and the next search reads no board.
#[tokio::test]
async fn a_rename_then_a_search_reads_no_whole_board_and_serves_the_new_handle() {
    let board = Board::new(true).await;
    board.post("the kiln is for @person:milhouse").await;
    board.post("the glaze is mixed").await;
    let before_rename = board.reads();
    board
        ._world
        .writes
        .rename_entity(
            &EntityId("person:milhouse".into()),
            &EntityId("person:nelson".into()),
            None,
            jiff::civil::date(2026, 7, 2),
            jojobot_domain::memory::Override::none(),
            None,
        )
        .await
        .unwrap()
        .written()
        .unwrap();
    assert_eq!(
        board.reads() - before_rename,
        2,
        "the rename re-read the message that mentions it: one box read and one batch read"
    );
    let kiln = board.hits("kiln");
    assert_eq!(kiln.len(), 1);
    assert!(kiln[0].body.contains("@person:nelson"), "{}", kiln[0].body);
    assert_eq!(board.hits("glaze").len(), 1);
    let before = board.reads();
    board.projection.refresh().await.expect("refreshes");
    assert_eq!(
        board.reads() - before,
        0,
        "a search after a rename read the board"
    );
    board.loaded();
}

/// **A merge re-reads the mail the folded bot sent**: its sender is served as the
/// survivor, as the mail State serves it, with no write to mail.
#[tokio::test]
async fn a_merge_serves_the_survivor_as_the_sender_of_mail_the_folded_bot_sent() {
    let board = Board::new(true).await;
    let mut sent = new_message("alpha", "the kiln is relined", None);
    sent.sender = "bot:beta".into();
    board
        .mail
        .post_message(sent)
        .await
        .unwrap()
        .written()
        .unwrap();
    assert_eq!(board.hits("kiln")[0].sender, "bot:beta");
    board
        ._world
        .writes
        .merge(
            &EntityId("bot:beta".into()),
            &EntityId("bot:alpha".into()),
            None,
            jiff::civil::date(2026, 7, 2),
            &EntityId("bot:alpha".into()),
            None,
        )
        .await
        .unwrap();
    board.projection.refresh().await.expect("refreshes");
    let state = board.mail.scan_messages().await.unwrap();
    assert_eq!(state[0].sender, "bot:alpha", "the State follows the merge");
    assert_eq!(board.hits("kiln")[0].sender, "bot:alpha");
}

/// **A rename that gives a thing a handle held mail names as unknown re-reads that
/// mail**: the hit serves the handle as the mail State does, with no write to mail.
#[tokio::test]
async fn a_rename_onto_a_handle_mail_names_as_unknown_serves_it_as_known() {
    let board = Board::new(true).await;
    rename(&board, "person:milhouse", "person:nelson").await;
    board.post("the kiln is for @person:milhouse").await;
    assert!(
        board.hits("kiln")[0].body.contains("(no such handle)"),
        "the premise: a given-up handle is served as unknown"
    );
    rename(&board, "person:nelson", "person:milhouse").await;
    board.projection.refresh().await.expect("refreshes");
    let state = board.mail.scan_messages().await.unwrap();
    assert!(
        !state[0].body.contains("(no such handle)"),
        "the State serves the handle as known: {}",
        state[0].body
    );
    assert_eq!(board.hits("kiln")[0].body, state[0].body);
}

/// **A rename of a collection re-reads mail that names it with a number it does
/// not hold**: the hit serves what the mail State serves, with no write to mail.
/// A number it holds is served as the member's own handle, so only a missing
/// number keeps the collection's handle in the text.
#[tokio::test]
async fn a_rename_of_a_collection_rereads_mail_naming_a_number_it_lacks() {
    let board = Board::new(true).await;
    let collection = EntityId("topic:widgets".into());
    let member = EntityId("thing:kettle".into());
    let writes = &board._world.writes;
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
        let mut fact = jojobot_domain::memory::NewFact::about(
            subject.clone(),
            "numbered",
            jiff::civil::date(2026, 7, 1),
        );
        fact.fields = [(key.to_string(), value.to_string())].into();
        fact.sets = [key.to_string()].into();
        writes.capture(fact).await.unwrap().written().unwrap();
    }
    board.post("the lid is on @topic:widgets/7").await;
    let premise = board.hits("lid")[0].body.clone();
    assert!(
        premise.contains("@topic:widgets/7"),
        "the premise: a number the collection does not hold keeps its handle: {premise}"
    );
    rename(&board, "topic:widgets", "topic:gamma").await;
    let state = board.mail.scan_messages().await.unwrap();
    assert_ne!(
        state[0].body, premise,
        "the premise: the rename moves the State"
    );
    assert_eq!(board.hits("lid")[0].body, state[0].body);
}

async fn rename(board: &Board, from: &str, to: &str) {
    board
        ._world
        .writes
        .rename_entity(
            &EntityId(from.into()),
            &EntityId(to.into()),
            None,
            jiff::civil::date(2026, 7, 2),
            jojobot_domain::memory::Override::none(),
            None,
        )
        .await
        .unwrap()
        .written()
        .unwrap();
}
