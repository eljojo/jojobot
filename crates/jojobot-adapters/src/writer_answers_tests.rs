//! What a write answers, and what it leaves behind, over the one writer: mail, an app's event
//! and a write that changes nothing.

use jojobot_domain::actor::Actor;
use jojobot_domain::app::{AppEvent, AppOutcome};
use jojobot_domain::log::mail::testing::Mail;
use jojobot_domain::log::{LogStore, Position};
use jojobot_domain::memory::{EntityId, Guarded, MemoryError, NewEntity};
use jojobot_domain::request::{Request, RequestId, Scope, within};
use jojobot_domain::testing::*;

use crate::testing::log_harness::LogHarness;

fn id(handle: &str) -> EntityId {
    EntityId(handle.into())
}

async fn world() -> LogHarness {
    let world = LogHarness::boot(&Default::default(), &[]).await;
    for (handle, name) in [
        ("bot:alpha", "alpha"),
        ("bot:beta", "beta"),
        ("person:homer", "Homer"),
        ("thread:gamma", "gamma"),
    ] {
        add(&world, handle, name).await;
    }
    world
}

async fn add(world: &LogHarness, handle: &str, name: &str) {
    let made = world
        .writes
        .add_entity(NewEntity::new(id(handle), name, "fixture"))
        .await
        .expect("the thing is added");
    assert!(made.written().is_some(), "{handle} is written");
}

async fn batches(world: &LogHarness) -> usize {
    let read = world.log().read_from(Position(0), 1_000).await;
    read.expect("the log reads").len()
}

fn a_message(to: &str, body: &str) -> jojobot_domain::mailbox::NewMessage {
    let at = "2026-11-25T01:00:00Z".parse().expect("a moment");
    build_new_message(id(to), body, "bot:alpha", at)
}

/// **A post to a person queues a push only where a notifier is configured.**
#[tokio::test]
async fn a_post_to_a_person_queues_a_push_only_with_a_configured_notifier() {
    for pushing in [true, false] {
        let world = world().await;
        let writes = world.writes.clone();
        let mail = Mail {
            reads: world.reads.clone(),
            writes: if pushing { writes.pushing() } else { writes },
        };

        let posted = mail.leave(a_message("person:homer", "look")).await;

        let queued = mail.ask(|post| {
            let letter = post.mail.letter(&posted.id).expect("the letter");
            letter.push.is_some()
        });
        assert_eq!(queued, pushing);
    }
}

/// **A body keeps plain newlines and its other bytes**, in the answer of the post and in what
/// its reader is handed.
#[tokio::test]
async fn a_body_with_carriage_returns_is_kept_and_read_with_plain_newlines() {
    let world = world().await;
    let sent = "first\r\r\n\r\ncompare a & b, 1 < 2 > 0, keep &amp;\r\n\r\n```\na loose fence";
    let kept = "first\n\ncompare a & b, 1 < 2 > 0, keep &amp;\n\n```\na loose fence";
    let mut message = a_message("bot:beta", sent);
    message.subject = Some("<alpha> & beta | *gamma*".into());

    let posted = world.mail.leave(message).await;
    let read = world.mail.read(&posted.id).await;

    assert_eq!(posted.body, kept);
    assert_eq!(read.message.body, kept);
    assert_eq!(
        read.message.subject.as_deref(),
        Some("<alpha> & beta | *gamma*")
    );
}

fn an_event(slug: &str, name: &str) -> AppEvent {
    let handle = id(&format!("event:{slug}"));
    let mut entity = NewEntity::new(handle.clone(), name, "app springfield-ci");
    entity.parent = Some(id("thread:gamma"));
    let day = jiff::civil::date(2026, 11, 25);
    AppEvent {
        entity,
        first: build_new_fact(handle, "Deploy event: commit abc1234", day).said(),
        app: "springfield-ci".into(),
        attempt: "one".into(),
        digest: "the-same-body".into(),
    }
}

/// **A name the guard blocks writes nothing and leaves the attempt unspent**, so the same
/// attempt with a name that passes still lands.
#[tokio::test]
async fn a_blocked_app_event_leaves_the_attempt_unspent() {
    let world = world().await;
    let held = batches(&world).await;

    let blocked = world
        .writes
        .record_app_event(an_event("delta", "Homer"))
        .await
        .expect("a block is an answer");
    let AppOutcome::Landed(blocked) = blocked else {
        panic!("{blocked:?}");
    };
    let Guarded::Blocked { candidates, .. } = *blocked else {
        panic!("{blocked:?}");
    };
    let named: Vec<_> = candidates.iter().map(|near| near.handle.as_str()).collect();
    assert_eq!(named, ["person:homer"], "the name is what blocks");
    assert_eq!(batches(&world).await, held, "a block appends nothing");

    let passed = world
        .writes
        .record_app_event(an_event("epsilon", "Krusty"))
        .await
        .expect("the attempt answers");
    assert!(passed.landed().is_some(), "the attempt was free");
}

/// **A new app event is one batch**: the event, its first claim and the spent attempt land
/// together, so no start can read one of them without the others.
#[tokio::test]
async fn a_new_app_event_lands_with_its_claim_and_its_attempt_as_one_batch() {
    let world = world().await;
    let held = batches(&world).await;

    let outcome = world
        .writes
        .record_app_event(an_event("epsilon", "Krusty"))
        .await
        .expect("the attempt answers");

    let (event, claim) = outcome.landed().expect("a new attempt lands");
    assert_eq!(batches(&world).await, held + 1, "one append");
    assert_eq!(world.reads.recall(&event.id).expect("records"), [claim]);
    let again = world
        .writes
        .record_app_event(an_event("epsilon", "Krusty"))
        .await
        .expect("the repeat answers");
    assert!(matches!(again, AppOutcome::Repeat(_)), "{again:?}");
    assert_eq!(batches(&world).await, held + 1);
}

/// **A write that changes nothing leaves its request id free**, so the same id carries the
/// next write.
#[tokio::test]
async fn a_write_that_changes_nothing_spends_no_request_id() {
    let world = world().await;
    let call = || {
        Scope::new(Request {
            bot: id("bot:alpha"),
            id: RequestId::parse("delta").expect("an id"),
            verb: "set_prose".into(),
            digest: "the-same-call".into(),
        })
    };
    let held = batches(&world).await;
    let nothing = call();

    within(
        nothing.clone(),
        world
            .writes
            .decide(Actor::Bot(id("bot:alpha")), None, |_turn| {
                Ok::<_, MemoryError>(((), "{}".to_string()))
            }),
    )
    .await
    .expect("a write that changes nothing answers");

    assert!(
        nothing.spent().is_none(),
        "nothing was written under the id"
    );
    assert_eq!(batches(&world).await, held);
    let next = call();
    within(
        next.clone(),
        world
            .writes
            .set_prose(&id("person:homer"), "Homer bowls.", None),
    )
    .await
    .expect("the id is free for a write");
    assert!(next.spent().is_some(), "the next write spends it");
}
