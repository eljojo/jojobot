//! Push policy over the concrete Mail handle and the real in-memory log.

use crate::testing::log_harness::LogHarness;
use async_trait::async_trait;
use jiff::Timestamp;
use jojobot_domain::log::mail::{Mail, PushEnd};
use jojobot_domain::log::projection::FamilyPort;
use jojobot_domain::log::testing::{Fault, FaultLog, InMemoryLog};
use jojobot_domain::mailbox::{Acting, Guarded, MailboxName, MessageId, NewMessage};
use jojobot_domain::memory::{EntityId, NewEntity};
use jojobot_domain::push::testing::FakeNotifier;
use jojobot_domain::push::{Drained, Notification, Notifier, Policy, Pushing, Undelivered};
use std::ops::Deref;
use std::sync::Arc;
use std::time::Duration;

struct Boxes {
    world: LogHarness,
    mail: Mail,
}
impl Deref for Boxes {
    type Target = Mail;
    fn deref(&self) -> &Mail {
        &self.mail
    }
}

#[derive(Debug, PartialEq)]
enum Standing {
    Pending,
    Sent,
    Abandoned,
}
#[derive(Debug)]
struct Row {
    push: HeldPush,
    standing: Standing,
}
#[derive(Debug)]
struct HeldPush {
    message: MessageId,
    enqueued_at: Timestamp,
    attempts: u32,
    next_attempt_at: Timestamp,
}
struct Pushes(Arc<dyn FamilyPort>);
impl Boxes {
    fn pushes(&self) -> Pushes {
        Pushes(self.world.writer().family_port())
    }
}
impl Pushes {
    fn rows(&self) -> Vec<Row> {
        let mut rows = Vec::new();
        assert!(self.0.lend(&mut |view| {
            for message in jojobot_domain::log::mail::scan_messages(view.mail, &Names(view.claims))
            {
                if let Some(push) = view.mail.push_of(&message.id) {
                    rows.push(Row {
                        push: HeldPush {
                            message: message.id,
                            enqueued_at: push.first_due,
                            attempts: push.attempts,
                            next_attempt_at: push.due.unwrap_or(push.first_due),
                        },
                        standing: match push.ended {
                            Some((PushEnd::Sent, _)) => Standing::Sent,
                            Some(_) => Standing::Abandoned,
                            None => Standing::Pending,
                        },
                    });
                }
            }
        }));
        rows
    }
}
struct Names<'a>(&'a jojobot_domain::log::claims::State);
impl jojobot_domain::log::mail::Handles for Names<'_> {
    fn handle_of(&self, id: &jojobot_domain::log::ObjectId) -> Option<EntityId> {
        self.0.handle(id)
    }
    fn own_handle_of(&self, id: &jojobot_domain::log::ObjectId) -> Option<EntityId> {
        self.0.own_handle(id)
    }
    fn id_of(&self, handle: &str) -> Option<jojobot_domain::log::ObjectId> {
        self.0.resolve(handle).cloned()
    }
}

const SHORT: Policy = Policy {
    first_delay: Duration::from_secs(10),
    longest_delay: Duration::from_secs(40),
    window: Duration::from_secs(100),
};

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_second(1_800_000_000 + seconds).expect("a moment")
}

/// A store that pushes, holding the one box a person owns and one a bot owns.
async fn store() -> Boxes {
    let world = LogHarness::boot(&Default::default(), &[]).await;
    let mail = (*world.mail).clone().pushing();
    for (handle, name) in [
        ("bot:gamma", "gamma"),
        ("bot:epsilon", "epsilon"),
        ("person:ned-flanders", "Ned Flanders"),
    ] {
        world
            .writes
            .add_entity(NewEntity::new(EntityId(handle.into()), name, "fixture"))
            .await
            .unwrap()
            .written()
            .unwrap();
    }
    for (name, owner) in [
        ("person-ned-flanders", "person:ned-flanders"),
        ("epsilon", "bot:epsilon"),
    ] {
        mail.create_mailbox(&MailboxName(name.into()), &EntityId(owner.into()), None)
            .await
            .unwrap()
            .written()
            .unwrap();
    }
    Boxes { world, mail }
}

async fn post(boxes: &Boxes, to: &str, subject: Option<&str>, body: &str) -> MessageId {
    let posted = boxes
        .post_message(NewMessage {
            mailbox: MailboxName(to.into()),
            body: body.into(),
            subject: subject.map(str::to_string),
            sender: "bot:gamma".into(),
            sent_at: at(0),
            in_reply_to: None,
            sender_mail_waiting_at_send: None,
            posted_by_session: None,
            supersedes: None,
        })
        .await
        .expect("the post lands");
    match posted {
        Guarded::Written(message) => message.id,
        other => panic!("the post did not land: {other:?}"),
    }
}

fn pushing<'a>(_: &Pushes, boxes: &'a Boxes, notifier: &'a FakeNotifier) -> Pushing<'a> {
    Pushing {
        mail: boxes,
        notifier,
        policy: SHORT,
    }
}

struct LostRecord {
    log: InMemoryLog,
    fired: std::sync::atomic::AtomicBool,
}
#[async_trait]
impl Notifier for LostRecord {
    async fn deliver(&self, _: &Notification) -> Result<(), Undelivered> {
        if !self.fired.swap(true, std::sync::atomic::Ordering::SeqCst) {
            self.log.inject(Fault::BetweenMembers).await;
        }
        Ok(())
    }
}

/// **A delivered push the outbox could not mark sent does not starve the
/// pushes behind it.** The pass goes on to the next row and names the one it
/// could not record; the next pass, with the store back, delivers it again
/// and marks it. The positive (the later row is delivered and marked) sits in
/// the same pass as the negative (the earlier row stays pending).
#[tokio::test]
async fn a_push_the_outbox_could_not_mark_sent_does_not_starve_the_ones_behind_it() {
    let boxes = store().await;
    let rows = boxes.pushes();
    let first = post(&boxes, "person-ned-flanders", Some("first"), "one").await;
    let second = post(&boxes, "person-ned-flanders", Some("second"), "two").await;
    let notifier = LostRecord {
        log: boxes.world.log().clone(),
        fired: Default::default(),
    };
    let now = rows.rows()[1].push.enqueued_at;
    let pushing = Pushing {
        mail: &boxes,
        notifier: &notifier,
        policy: SHORT,
    };

    let pass = pushing.drain(now).await.expect("the pass answers");
    assert_eq!(pass.sent, vec![second.clone()], "{pass:?}");
    assert_eq!(pass.unrecorded.len(), 1, "{pass:?}");
    assert_eq!(pass.unrecorded[0].0, first, "{pass:?}");
    let standing = |id: &MessageId| {
        rows.rows()
            .into_iter()
            .find(|r| &r.push.message == id)
            .expect("a row")
            .standing
    };
    assert_eq!(standing(&second), Standing::Sent);
    assert_eq!(standing(&first), Standing::Pending);

    let again = pushing.drain(now).await.expect("the next pass answers");
    assert_eq!(again.sent, vec![first.clone()], "{again:?}");
    assert!(again.unrecorded.is_empty(), "{again:?}");
    assert_eq!(standing(&first), Standing::Sent);
}

/// **A post to the person's box is delivered once, with the subject for the
/// title and the sender and the body under it.** And a second pass over the
/// same outbox delivers nothing, because the row is spent.
#[tokio::test]
async fn a_post_to_a_persons_box_is_delivered_once_with_subject_sender_and_body() {
    let boxes = store().await;
    let outbox = boxes.pushes();
    let notifier = FakeNotifier::new();
    let id = post(
        &boxes,
        "person-ned-flanders",
        Some("the lease"),
        "it is signed",
    )
    .await;
    let now = outbox.rows()[0].push.enqueued_at;

    let first = pushing(&outbox, &boxes, &notifier)
        .drain(now)
        .await
        .unwrap();
    assert_eq!(first.sent, vec![id]);
    assert_eq!(
        notifier.delivered(),
        vec![Notification {
            title: "the lease".into(),
            body: "From bot:gamma\n\nit is signed".into(),
        }],
    );

    let again = pushing(&outbox, &boxes, &notifier)
        .drain(now)
        .await
        .unwrap();
    assert_eq!(again, Drained::default());
    assert_eq!(notifier.delivered().len(), 1, "a spent row goes out once");
}

/// **A post to a bot's box writes no intent**, so nothing is delivered. Beside
/// the case above, which is what stops this passing on a store that never
/// delivers anything.
#[tokio::test]
async fn a_post_to_a_bots_box_is_never_pushed() {
    let boxes = store().await;
    let outbox = boxes.pushes();
    let notifier = FakeNotifier::new();
    post(&boxes, "epsilon", Some("a note"), "for a colleague").await;
    assert!(outbox.rows().is_empty(), "a bot's box writes no intent");
    let drained = pushing(&outbox, &boxes, &notifier)
        .drain(at(0))
        .await
        .unwrap();
    assert_eq!(drained, Drained::default());
    assert!(notifier.delivered().is_empty());
}

/// **A message the sender replaced is not pushed when its retry comes due.**
/// The first try of the original fails, the sender posts a replacement, and
/// the endpoint comes back: the phone is told the replacement and never the
/// original. The original's row ends, so it is not chased again. The
/// replacement going out is the positive the original's silence depends on.
#[tokio::test]
async fn a_replaced_message_is_not_pushed_when_its_retry_comes_due() {
    let boxes = store().await;
    let outbox = boxes.pushes();
    let notifier = FakeNotifier::new();
    notifier.go_down();
    let original = post(&boxes, "person-ned-flanders", Some("original"), "the old").await;
    let start = outbox.rows()[0].push.enqueued_at;
    let down = pushing(&outbox, &boxes, &notifier)
        .drain(start)
        .await
        .unwrap();
    assert!(down.sent.is_empty(), "{down:?}");
    assert_eq!(outbox.rows()[0].push.attempts, 1, "the first try failed");
    let replacement = boxes
        .post_message(NewMessage {
            mailbox: MailboxName("person-ned-flanders".into()),
            body: "the new".into(),
            subject: Some("replacement".into()),
            sender: "bot:gamma".into(),
            sent_at: at(0),
            in_reply_to: None,
            sender_mail_waiting_at_send: None,
            posted_by_session: None,
            supersedes: Some(original.clone()),
        })
        .await
        .expect("the replacement lands");
    let Guarded::Written(replacement) = replacement else {
        panic!("the replacement did not land: {replacement:?}");
    };
    notifier.come_up();

    let due = outbox.rows()[1]
        .push
        .enqueued_at
        .checked_add(Duration::from_secs(10))
        .unwrap();
    let up = pushing(&outbox, &boxes, &notifier)
        .drain(due)
        .await
        .unwrap();

    assert_eq!(up.sent, vec![replacement.id.clone()], "{up:?}");
    assert_eq!(
        notifier
            .delivered()
            .iter()
            .map(|n| n.title.as_str())
            .collect::<Vec<_>>(),
        vec!["replacement"],
        "only the replacement reached the phone"
    );
    assert_eq!(outbox.rows()[0].standing, Standing::Abandoned);
    assert_eq!(outbox.rows()[1].standing, Standing::Sent);
    assert_eq!(
        up.withdrawn.iter().map(|(id, _)| id).collect::<Vec<_>>(),
        vec![&original],
        "the withdrawal is told apart from an abandonment: {up:?}"
    );
    assert!(up.abandoned.is_empty(), "{up:?}");
}

/// **A message the operator already finished is not pushed when its retry
/// comes due.** Two pushes fail their first try; one message is marked
/// processed; the endpoint comes back and only the other goes out.
#[tokio::test]
async fn a_processed_message_is_not_pushed_when_its_retry_comes_due() {
    let boxes = store().await;
    let outbox = boxes.pushes();
    let notifier = FakeNotifier::new();
    notifier.go_down();
    let finished = post(&boxes, "person-ned-flanders", Some("finished"), "done").await;
    let waiting = post(&boxes, "person-ned-flanders", Some("waiting"), "open").await;
    let start = outbox.rows()[1].push.enqueued_at;
    pushing(&outbox, &boxes, &notifier)
        .drain(start)
        .await
        .unwrap();
    boxes
        .mark_processed(
            &finished,
            &MailboxName("person-ned-flanders".into()),
            None,
            Acting::anyone_anytime(),
        )
        .await
        .expect("the operator finishes it");
    notifier.come_up();

    let up = pushing(&outbox, &boxes, &notifier)
        .drain(start.checked_add(Duration::from_secs(10)).unwrap())
        .await
        .unwrap();

    assert_eq!(up.sent, vec![waiting], "{up:?}");
    assert_eq!(notifier.delivered().len(), 1, "only the open one went out");
    assert_eq!(outbox.rows()[0].standing, Standing::Abandoned);
    assert_eq!(
        up.withdrawn.iter().map(|(id, _)| id).collect::<Vec<_>>(),
        vec![&finished],
        "{up:?}"
    );
}

/// **A message with no subject is titled with its sender.**
#[tokio::test]
async fn a_message_with_no_subject_is_titled_with_its_sender() {
    let boxes = store().await;
    let outbox = boxes.pushes();
    let notifier = FakeNotifier::new();
    post(&boxes, "person-ned-flanders", None, "no title on this one").await;
    let now = outbox.rows()[0].push.enqueued_at;
    pushing(&outbox, &boxes, &notifier)
        .drain(now)
        .await
        .unwrap();
    assert_eq!(notifier.delivered()[0].title, "bot:gamma");
}

/// **The endpoint down and then up delivers once, never twice.** The failure
/// leaves the row pending and due after the first delay; a pass before then
/// tries nothing; a pass after it delivers; a later pass delivers nothing.
#[tokio::test]
async fn the_endpoint_down_and_then_up_delivers_once() {
    let boxes = store().await;
    let outbox = boxes.pushes();
    let notifier = FakeNotifier::new();
    notifier.go_down();
    post(
        &boxes,
        "person-ned-flanders",
        Some("the lease"),
        "it is signed",
    )
    .await;
    let start = outbox.rows()[0].push.enqueued_at;

    let down = pushing(&outbox, &boxes, &notifier)
        .drain(start)
        .await
        .unwrap();
    assert!(down.sent.is_empty() && down.abandoned.is_empty());
    let row = &outbox.rows()[0];
    assert_eq!(row.standing, Standing::Pending);
    assert_eq!(row.push.attempts, 1);
    assert_eq!(
        row.push.next_attempt_at,
        start.checked_add(Duration::from_secs(10)).unwrap()
    );
    assert_eq!(down.next_due, Some(row.push.next_attempt_at));

    notifier.come_up();
    let too_soon = pushing(&outbox, &boxes, &notifier)
        .drain(start.checked_add(Duration::from_secs(5)).unwrap())
        .await
        .unwrap();
    assert!(
        too_soon.sent.is_empty(),
        "a retry is not tried before it is due"
    );
    assert!(notifier.delivered().is_empty());

    let due = start.checked_add(Duration::from_secs(10)).unwrap();
    let up = pushing(&outbox, &boxes, &notifier)
        .drain(due)
        .await
        .unwrap();
    assert_eq!(up.sent.len(), 1);
    let later = pushing(&outbox, &boxes, &notifier)
        .drain(due.checked_add(Duration::from_secs(600)).unwrap())
        .await
        .unwrap();
    assert!(later.sent.is_empty());
    assert_eq!(notifier.delivered().len(), 1, "never twice");
    assert_eq!(outbox.rows()[0].standing, Standing::Sent);
}

/// **A push still undelivered when its window ends is abandoned and named**,
/// and the message it told about is still in the box.
#[tokio::test]
async fn a_push_past_its_window_is_abandoned_and_named() {
    let boxes = store().await;
    let outbox = boxes.pushes();
    let notifier = FakeNotifier::new();
    notifier.go_down();
    let id = post(
        &boxes,
        "person-ned-flanders",
        Some("the lease"),
        "it is signed",
    )
    .await;
    let start = outbox.rows()[0].push.enqueued_at;

    // Failures at 0, 10, 30, 70: the last try is scheduled on the deadline.
    let mut now = start;
    let mut last = Drained::default();
    for _ in 0..8 {
        last = pushing(&outbox, &boxes, &notifier)
            .drain(now)
            .await
            .unwrap();
        match last.next_due {
            Some(next) => now = next,
            None => break,
        }
    }
    assert_eq!(last.abandoned.len(), 1, "the window ran out: {last:?}");
    assert_eq!(last.abandoned[0].0, id);
    assert!(
        now <= start.checked_add(SHORT.window).unwrap(),
        "no try after the window"
    );
    assert_eq!(outbox.rows()[0].standing, Standing::Abandoned);
    assert!(notifier.delivered().is_empty());
    assert!(
        boxes.message_by_id(&id).await.unwrap().is_some(),
        "the message is still in the box"
    );
    assert_eq!(last.next_due, None, "nothing is left to wake for");
}

/// **A row found long after its window, as after a restart, is abandoned on
/// the first pass** rather than tried one more time.
#[tokio::test]
async fn a_row_found_past_its_window_is_abandoned_without_a_last_try_going_out() {
    let boxes = store().await;
    let outbox = boxes.pushes();
    let notifier = FakeNotifier::new();
    notifier.go_down();
    post(&boxes, "person-ned-flanders", None, "left for a while").await;
    let start = outbox.rows()[0].push.enqueued_at;
    let drained = pushing(&outbox, &boxes, &notifier)
        .drain(start.checked_add(Duration::from_secs(10_000)).unwrap())
        .await
        .unwrap();
    assert_eq!(drained.abandoned.len(), 1);
    assert_eq!(outbox.rows()[0].standing, Standing::Abandoned);
}

/// **A row found past its window is not sent late, even when the server is
/// up.** The window is how long a push is owed; a message that arrives after
/// it is a surprise and not a notification. The row is abandoned and named.
#[tokio::test]
async fn a_row_found_past_its_window_is_not_delivered_late_when_the_server_is_up() {
    let boxes = store().await;
    let outbox = boxes.pushes();
    let notifier = FakeNotifier::new();
    post(&boxes, "person-ned-flanders", None, "left for a while").await;
    let start = outbox.rows()[0].push.enqueued_at;
    let drained = pushing(&outbox, &boxes, &notifier)
        .drain(start.checked_add(Duration::from_secs(10_000)).unwrap())
        .await
        .unwrap();
    assert!(
        notifier.delivered().is_empty(),
        "nothing is sent past the window"
    );
    assert_eq!(drained.abandoned.len(), 1);
    assert_eq!(outbox.rows()[0].standing, Standing::Abandoned);
}

/// A quarantined message is withdrawn from the push queue without a delivery.
#[tokio::test]
async fn a_quarantined_message_is_withdrawn_without_being_pushed() {
    let boxes = store().await;
    let notifier = FakeNotifier::new();
    let id = post(&boxes, "epsilon", None, "set aside").await;
    // A person's mail can be set aside by the operator's own rail.
    let id = boxes
        .post_message(NewMessage {
            mailbox: MailboxName("person-ned-flanders".into()),
            body: "set aside".into(),
            subject: None,
            sender: "bot:gamma".into(),
            sent_at: at(0),
            in_reply_to: Some(id),
            sender_mail_waiting_at_send: None,
            posted_by_session: None,
            supersedes: None,
        })
        .await
        .unwrap()
        .written()
        .unwrap()
        .id;
    boxes
        .quarantine(
            &id,
            &MailboxName("person-ned-flanders".into()),
            "unreadable",
            Acting::anyone_anytime(),
        )
        .await
        .unwrap();
    let drained = Pushing {
        mail: &boxes,
        notifier: &notifier,
        policy: SHORT,
    }
    .drain(Timestamp::now())
    .await
    .unwrap();
    assert_eq!(
        drained
            .withdrawn
            .iter()
            .map(|(id, _)| id)
            .collect::<Vec<_>>(),
        [&id]
    );
    assert!(notifier.delivered().is_empty());
    assert_eq!(drained.next_due, None);
}
