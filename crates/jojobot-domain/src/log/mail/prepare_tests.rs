//! What each command decides: the guards in the order they are told, the events a
//! success makes, and that applying them gives the State a replay gives.

use super::tests::{TestHandles, box_id, created, obj, party, post, state_after};
use super::*;
use crate::mailbox::guard::{self, MatchReason};
use crate::mailbox::{Guarded, Mailbox, MailboxError, MailboxName, OwnerLookup};
use crate::memory::kinds::KindSet;
fn owner(name: &str) -> Party {
    party(&format!("bot:{name}"))
}

fn name(text: &str) -> MailboxName {
    MailboxName(text.to_string())
}

/// **Applying what a command made gives the State a replay of the same events gives.**
fn agrees<T>(prefix: &[MailEvent], prepared: &Prepared<T>) {
    let mut incremental = state_after(prefix);
    for event in &prepared.events {
        incremental.apply(event).expect("a prepared event applies");
    }
    let mut every = prefix.to_vec();
    every.extend(prepared.events.iter().cloned());
    assert_eq!(state_after(&every), incremental);
}

fn create(
    state: &State,
    text: &str,
    token: Option<&str>,
) -> Result<Prepared<Guarded<Mailbox>>, MailboxError> {
    create_for(state, text, text, token)
}

/// A box named `text` for the owner `owned_by`.
fn create_for(
    state: &State,
    text: &str,
    owned_by: &str,
    token: Option<&str>,
) -> Result<Prepared<Guarded<Mailbox>>, MailboxError> {
    crate::memory::kinds::intern_declared(crate::memory::kinds::SHIPPED);
    prepare_create(
        state,
        &KindSet::shipped(),
        &name(text),
        &owner(owned_by),
        &OwnerLookup::Known,
        token,
        box_id(text),
    )
}

#[test]
fn a_box_is_opened_for_an_owner_that_resolves_with_one_event() {
    let state = state_after(&[]);
    let prepared = create(&state, "alpha", None).expect("a valid name");
    assert_eq!(
        prepared.events,
        [MailEvent::MailboxCreated {
            box_id: box_id("alpha"),
            name: name("alpha"),
            owner: owner("alpha").id,
        }]
    );
    let Guarded::Written(view) = &prepared.answer else {
        panic!("a box is written: {:?}", prepared.answer);
    };
    assert_eq!((view.name.as_str(), view.counts.new), ("alpha", 0));
    agrees(&[], &prepared);
}

#[test]
fn a_name_is_judged_before_the_owner_and_the_owner_before_the_boxes_that_exist() {
    crate::memory::kinds::intern_declared(crate::memory::kinds::SHIPPED);
    let state = state_after(&[created("alpha")]);
    // 1. The name is not well formed, whatever else is wrong.
    assert!(matches!(
        prepare_create(
            &state,
            &KindSet::shipped(),
            &name("Not A Name"),
            &owner("zeta"),
            &OwnerLookup::Unknown(Vec::new()),
            None,
            box_id("x"),
        ),
        Err(MailboxError::InvalidName(_))
    ));
    // 2. An owner that names nothing comes back with its candidates and nothing is
    //    written, even though the name also collides with a box that exists.
    let prepared = prepare_create(
        &state,
        &KindSet::shipped(),
        &name("alpha"),
        &owner("alpha"),
        &OwnerLookup::Unknown(Vec::new()),
        None,
        box_id("x"),
    )
    .expect("a refusal is an answer");
    assert!(prepared.events.is_empty());
    assert!(matches!(
        prepared.answer,
        Guarded::UnknownOwner { ref attempted, .. } if attempted == &owner("alpha").handle
    ));
    // 3. The name collides with a box that exists.
    let prepared = create(&state, "alpha", None).expect("a refusal is an answer");
    assert!(prepared.events.is_empty());
    assert!(matches!(prepared.answer, Guarded::Blocked { .. }));
}

#[test]
fn a_near_name_is_blocked_with_its_candidates_and_its_own_token_lifts_it_but_an_exact_name_never() {
    let state = state_after(&[created("alpha")]);
    // A box not named for its owner's handle faces the near-name screen.
    let near = create_for(&state, "alphb", "gamma", None).expect("a refusal is an answer");
    assert!(near.events.is_empty());
    let Guarded::Blocked {
        attempted,
        candidates,
    } = near.answer
    else {
        panic!("a near name is blocked");
    };
    assert_eq!(attempted, name("alphb"));
    assert_eq!(candidates[0].name, name("alpha"));
    assert_ne!(candidates[0].reason, MatchReason::Exact);
    let token = guard::override_token(&attempted, &candidates);
    let lifted = create_for(&state, "alphb", "gamma", Some(&token)).expect("the token lifts it");
    assert_eq!(lifted.events.len(), 1);
    agrees(&[created("alpha")], &lifted);
    // The exact name is the box that exists: no token lifts it.
    let exact = create(&state, "alpha", Some(&token)).expect("a refusal is an answer");
    assert!(exact.events.is_empty());
    assert!(matches!(exact.answer, Guarded::Blocked { .. }));
}

#[test]
fn a_box_named_for_its_owners_handle_is_not_judged_a_near_miss_of_another() {
    // The handle went through the entity screen in the same act, so the box's name is
    // the owner's slug and a near name of another box does not block it.
    let state = state_after(&[created("worker-1")]);
    let prepared = create(&state, "worker-2", None).expect("a valid name");
    assert_eq!(prepared.events.len(), 1);
    assert!(matches!(prepared.answer, Guarded::Written(_)));
}

#[test]
fn a_repoint_moves_the_box_and_leaves_its_messages_and_reads_back_the_new_name() {
    let prefix = [created("alpha"), post("m1", "alpha", 10)];
    let state = state_after(&prefix);
    let prepared =
        prepare_repoint(&state, &TestHandles, &owner("alpha"), &owner("gamma")).expect("a repoint");
    assert_eq!(
        prepared.events,
        [MailEvent::MailboxRepointed {
            box_id: box_id("alpha"),
            from_owner: owner("alpha").id,
            to_owner: owner("gamma").id,
            name_after: name("gamma"),
        }]
    );
    let view = prepared.answer.as_ref().expect("the box reads back");
    assert_eq!(
        (view.name.as_str(), view.owner.as_str()),
        ("gamma", "bot:gamma")
    );
    assert_eq!(view.counts.new, 1, "the message stays in the box");
    agrees(&prefix, &prepared);
}

#[test]
fn a_repoint_of_an_owner_with_no_box_changes_nothing_and_the_refusals_name_the_cause() {
    let state = state_after(&[created("alpha"), created("beta")]);
    let none =
        prepare_repoint(&state, &TestHandles, &owner("zeta"), &owner("gamma")).expect("no box");
    assert!(none.events.is_empty() && none.answer.is_none());
    // A different owner already wears the name the move would take.
    assert!(matches!(
        prepare_repoint(&state, &TestHandles, &owner("alpha"), &owner("beta")),
        Err(MailboxError::NameTaken { .. })
    ));
    // An owner holding two boxes is refused, not guessed at.
    let two = state_after(&[
        created("alpha"),
        MailEvent::MailboxCreated {
            box_id: box_id("alpha-two"),
            name: name("alpha-two"),
            owner: owner("alpha").id,
        },
    ]);
    assert!(matches!(
        prepare_repoint(&two, &TestHandles, &owner("alpha"), &owner("gamma")),
        Err(MailboxError::OwnerHasMultipleBoxes { .. })
    ));
}

// ── post ──────────────────────────────────────────────────────────────────────────

use super::tests::{at, message, moved};
use crate::mailbox::{MessageState, NewMessage, SupersedeRefusal, TakenBy};

fn world() -> Vec<MailEvent> {
    vec![
        created("alpha"),
        created("beta"),
        MailEvent::MailboxCreated {
            box_id: box_id("homer"),
            name: name("homer"),
            owner: obj("person:homer"),
        },
    ]
}

fn new_message(to: &str, sender: &str, second: i64) -> NewMessage {
    NewMessage {
        mailbox: name(to),
        body: "a body".to_string(),
        subject: None,
        sender: sender.to_string(),
        sent_at: at(second),
        in_reply_to: None,
        supersedes: None,
        sender_mail_waiting_at_send: Some(0),
        posted_by_session: None,
    }
}

/// A message already held, sent by `sender` into the box `to`.
fn held(
    id: &str,
    to: &str,
    sender: &str,
    second: i64,
    shape: impl FnOnce(&mut Posted),
) -> MailEvent {
    let mut posted = Posted {
        message: message(id),
        box_id: box_id(to),
        sender: Sender::Object(obj(sender)),
        recipient: owner(to).id,
        subject: None,
        body: format!("body of {id}"),
        in_reply_to: None,
        thread_root: message(id),
        supersedes: None,
        sent_at: at(second),
        sender_mail_waiting_at_send: None,
        posted_by_session: None,
    };
    shape(&mut posted);
    MailEvent::MessagePosted(Box::new(posted))
}

fn post_as(
    state: &State,
    sent: NewMessage,
    id: &str,
    caller_box: Option<&BoxId>,
) -> Result<Prepared<Guarded<Posting>>, MailboxError> {
    let sender = Sender::Object(obj(sent.sender.trim()));
    prepare_post(
        state,
        Post {
            message: &sent,
            id: message(id),
            caller_box,
            sender: &sender,
            handles: &TestHandles,
            kinds: &KindSet::shipped(),
            at: at(1_000),
            push_at: Some(at(1_000)),
            open_for: None,
        },
    )
}

fn transitions(prepared: &Prepared<Guarded<Posting>>) -> Vec<(&str, To, Cause)> {
    prepared
        .events
        .iter()
        .filter_map(|event| match event {
            MailEvent::MessageTransitioned(t) => Some((t.message.as_str(), t.to, t.cause)),
            _ => None,
        })
        .collect()
}

fn written(prepared: &Prepared<Guarded<Posting>>) -> &Posting {
    match &prepared.answer {
        Guarded::Written(posting) => posting,
        other => panic!("the post is written: {other:?}"),
    }
}

#[test]
fn a_post_is_one_event_that_holds_what_it_decided() {
    let prefix = world();
    let state = state_after(&prefix);
    let mut sent = new_message("alpha", " bot:beta ", 50);
    sent.body = "  the body\r\n".to_string();
    sent.subject = Some("  a subject ".to_string());
    let prepared = post_as(&state, sent, "m1", None).expect("a post");
    let [MailEvent::MessagePosted(posted)] = prepared.events.as_slice() else {
        panic!("a post to a bot's box is one event: {:?}", prepared.events);
    };
    assert_eq!(
        posted.sender,
        Sender::Object(obj("bot:beta")),
        "the sender is trimmed"
    );
    assert_eq!(posted.recipient, owner("alpha").id);
    assert_eq!(posted.box_id, box_id("alpha"));
    assert_eq!(posted.thread_root, message("m1"));
    assert_eq!(posted.subject.as_deref(), Some("a subject"));
    assert_eq!(posted.body, "the body");
    let view = &written(&prepared).posted;
    assert_eq!((view.state, view.id.as_str()), (MessageState::New, "m1"));
    agrees(&prefix, &prepared);
}

#[test]
fn a_post_is_refused_by_the_first_guard_it_meets() {
    let mut prefix = world();
    prefix.push(held("m1", "alpha", "bot:beta", 10, |_| {}));
    prefix.push(held("m2", "alpha", "bot:beta", 11, |_| {}));
    prefix.push(held("m3", "beta", "bot:beta", 12, |_| {}));
    prefix.push(held("m4", "alpha", "bot:alpha", 13, |_| {}));
    prefix.push(held("m5", "alpha", "bot:beta", 14, |p| {
        p.supersedes = Some(message("m2"))
    }));
    prefix.push(moved("m1", MessageState::New, To::Quarantined, 15));
    prefix.push(MailEvent::UnreadableImported(Box::new(
        super::events::Unreadable {
            card: message("m6"),
            box_id: Some(box_id("alpha")),
            raw: Vec::new(),
            why: "a cell cannot be read".to_string(),
        },
    )));
    let state = state_after(&prefix);
    let refused = |sent: NewMessage| post_as(&state, sent, "m9", None).map(|_| ());

    assert!(matches!(
        refused(new_message("Bad Name", "bot:beta", 20)),
        Err(MailboxError::InvalidName(_))
    ));
    let mut empty = new_message("alpha", "bot:beta", 20);
    empty.body = "   ".to_string();
    assert!(matches!(
        refused(empty),
        Err(MailboxError::InvalidMessage(_))
    ));
    // A box that does not exist is blocked with what it may have meant; nothing is created.
    let blocked =
        post_as(&state, new_message("alphb", "bot:beta", 20), "m9", None).expect("an answer");
    assert!(blocked.events.is_empty());
    assert!(matches!(
        blocked.answer,
        Guarded::Blocked { ref candidates, .. } if !candidates.is_empty()
    ));
    // A message it answers must exist. Every message the State holds counts: a readable one,
    // one set aside and one held as unreadable. An id no row ever held does not.
    let answering = |parent: &str| {
        let mut reply = new_message("alpha", "bot:beta", 20);
        reply.in_reply_to = Some(message(parent));
        refused(reply)
    };
    for held_message in ["m2", "m1", "m6"] {
        let answered = answering(held_message);
        assert!(answered.is_ok(), "{held_message}: {answered:?}");
    }
    assert!(matches!(
        answering("zz9"),
        Err(MailboxError::UnknownMessage { .. })
    ));
    // What it replaces: set aside, unknown, another sender's, another box's, already replaced.
    let replacing = |target: &str| {
        let mut sent = new_message("alpha", "bot:beta", 20);
        sent.supersedes = Some(message(target));
        refused(sent)
    };
    assert!(matches!(
        replacing("m1"),
        Err(MailboxError::QuarantinedOnPurpose { .. })
    ));
    assert!(matches!(
        replacing("zz9"),
        Err(MailboxError::UnknownMessage { .. })
    ));
    assert!(matches!(
        replacing("m4"),
        Err(MailboxError::CannotSupersede(
            SupersedeRefusal::OtherSender { .. }
        ))
    ));
    assert!(matches!(
        replacing("m3"),
        Err(MailboxError::CannotSupersede(
            SupersedeRefusal::OtherBox { .. }
        ))
    ));
    assert!(matches!(
        replacing("m2"),
        Err(MailboxError::CannotSupersede(
            SupersedeRefusal::AlreadySuperseded { .. }
        ))
    ));
}

#[test]
fn a_reply_closes_what_it_answers_in_the_posters_own_box_and_nowhere_else() {
    let mut prefix = world();
    // m1 sits in beta's box and beta has read it; m2 sits in alpha's box.
    prefix.push(held("m1", "beta", "bot:alpha", 10, |_| {}));
    prefix.push(moved("m1", MessageState::New, To::Read, 11));
    prefix.push(held("m2", "alpha", "bot:beta", 12, |_| {}));
    let state = state_after(&prefix);
    let mine = box_id("beta");

    let mut reply = new_message("alpha", "bot:beta", 30);
    reply.in_reply_to = Some(message("m1"));
    let prepared = post_as(&state, reply, "m3", Some(&mine)).expect("a reply");
    assert_eq!(
        transitions(&prepared),
        [("m1", To::Processed, Cause::ClosedByReply)]
    );
    let MailEvent::MessageTransitioned(closed) = &prepared.events[1] else {
        panic!("the close follows the post: {:?}", prepared.events);
    };
    assert_eq!(closed.notes.as_deref(), Some("answered by m3"));
    assert_eq!(closed.from, MessageState::Read);
    assert_eq!(written(&prepared).answered, Some(message("m1")));
    agrees(&prefix, &prepared);

    // A reply to a message in another box changes nothing there.
    let mut elsewhere = new_message("alpha", "bot:beta", 30);
    elsewhere.in_reply_to = Some(message("m2"));
    let prepared = post_as(&state, elsewhere, "m3", Some(&mine)).expect("a reply");
    assert!(transitions(&prepared).is_empty());
    assert_eq!(written(&prepared).answered, None);
}

fn person_box_with_mail() -> Vec<MailEvent> {
    let mut prefix = world();
    prefix.push(held("m1", "homer", "bot:alpha", 10, |posted| {
        posted.recipient = obj("person:homer");
    }));
    prefix
}

#[test]
fn a_post_never_takes_delivery_from_a_person_box() {
    let prefix = person_box_with_mail();
    let prepared = post_as(
        &state_after(&prefix),
        new_message("alpha", "person:homer", 30),
        "m2",
        Some(&box_id("homer")),
    )
    .expect("a post");
    assert!(written(&prepared).delivery.is_none());
    assert!(written(&prepared).delivered.is_empty());
    assert!(transitions(&prepared).is_empty());
    agrees(&prefix, &prepared);
}

#[test]
fn a_reply_never_closes_mail_in_a_person_box() {
    let prefix = person_box_with_mail();
    let mut reply = new_message("alpha", "person:homer", 30);
    reply.in_reply_to = Some(message("m1"));
    let prepared =
        post_as(&state_after(&prefix), reply, "m2", Some(&box_id("homer"))).expect("a reply");
    assert!(written(&prepared).answered.is_none());
    assert!(transitions(&prepared).is_empty());
    agrees(&prefix, &prepared);
}

fn finish_from_person_box(already_delivered: Option<&[MessageId]>) {
    let mut prefix = person_box_with_mail();
    prefix.push(held("m2", "alpha", "person:homer", 30, |_| {}));
    let prepared = prepare_finish_post(
        &state_after(&prefix),
        &TestHandles,
        &message("m2"),
        Some(&box_id("homer")),
        already_delivered,
        at(40),
    )
    .expect("a committed post resumes");
    assert!(prepared.answer.delivery.is_none());
    assert!(prepared.answer.delivered.is_empty());
    assert!(prepared.events.is_empty());
}

#[test]
fn a_resumed_post_never_takes_delivery_from_a_person_box() {
    finish_from_person_box(None);
}

#[test]
fn a_resumed_post_never_reconstructs_delivery_from_a_person_box() {
    finish_from_person_box(Some(&[message("m1")]));
}

#[test]
fn a_newer_word_on_a_thread_closes_the_senders_older_read_messages_on_it_only() {
    let mut prefix = world();
    // The thread: m1 (root, beta to alpha, read), m2 (alpha's answer to beta).
    prefix.push(held("m1", "alpha", "bot:beta", 10, |_| {}));
    prefix.push(moved("m1", MessageState::New, To::Read, 11));
    prefix.push(held("m2", "beta", "bot:alpha", 12, |p| {
        p.in_reply_to = Some(message("m1"));
        p.thread_root = message("m1");
    }));
    // Beta's other messages in alpha's box: a read one on the thread (m3), a still-new one
    // on the thread (m4), a read one on another thread (m5), and a read one declared later
    // than the new message (m6).
    prefix.push(held("m3", "alpha", "bot:beta", 13, |p| {
        p.in_reply_to = Some(message("m1"));
        p.thread_root = message("m1");
    }));
    prefix.push(moved("m3", MessageState::New, To::Read, 14));
    prefix.push(held("m4", "alpha", "bot:beta", 15, |p| {
        p.in_reply_to = Some(message("m1"));
        p.thread_root = message("m1");
    }));
    prefix.push(held("m5", "alpha", "bot:beta", 16, |_| {}));
    prefix.push(moved("m5", MessageState::New, To::Read, 17));
    prefix.push(held("m6", "alpha", "bot:beta", 900, |p| {
        p.in_reply_to = Some(message("m1"));
        p.thread_root = message("m1");
    }));
    prefix.push(moved("m6", MessageState::New, To::Read, 901));
    let state = state_after(&prefix);

    let mut newer = new_message("alpha", "bot:beta", 40);
    newer.in_reply_to = Some(message("m2"));
    let prepared = post_as(&state, newer, "m7", Some(&box_id("beta"))).expect("a reply");
    let closed: Vec<_> = transitions(&prepared)
        .into_iter()
        .filter(|(_, to, _)| *to == To::Processed)
        .collect();
    assert_eq!(
        closed,
        [
            ("m2", To::Processed, Cause::ClosedByReply),
            ("m1", To::Processed, Cause::ClosedByThread),
            ("m3", To::Processed, Cause::ClosedByThread),
        ],
        "the answer, then the read older ones on the thread: not the new one, not the other \
         thread, not the later one"
    );
    assert_eq!(written(&prepared).older, [message("m1"), message("m3")]);
    agrees(&prefix, &prepared);
}

#[test]
fn a_post_to_a_persons_box_queues_a_push_and_closes_nothing_on_the_thread() {
    let mut prefix = world();
    prefix.push(held("m1", "homer", "bot:beta", 10, |_| {}));
    prefix.push(moved("m1", MessageState::New, To::Read, 11));
    let state = state_after(&prefix);
    let mut reply = new_message("homer", "bot:beta", 30);
    reply.in_reply_to = Some(message("m1"));
    let prepared = post_as(&state, reply, "m2", None).expect("a post");
    assert!(
        transitions(&prepared).is_empty(),
        "a person's mail is moved by that person alone"
    );
    assert!(prepared.events.contains(&MailEvent::PushQueued {
        message: message("m2"),
        due_at: at(1_000),
    }));
    agrees(&prefix, &prepared);

    // A box a bot owns is owed no push.
    let plain = post_as(&state, new_message("alpha", "bot:beta", 30), "m3", None).expect("a post");
    assert!(
        !plain
            .events
            .iter()
            .any(|event| matches!(event, MailEvent::PushQueued { .. }))
    );
}

#[test]
fn a_post_opens_the_first_person_box_in_its_own_batch() {
    let prefix = world();
    let state = state_after(&prefix);
    let owner = party("person:milhouse");
    let sent = new_message("person-milhouse", "bot:beta", 30);
    let sender = Sender::Object(obj("bot:beta"));
    let prepared = prepare_post(
        &state,
        Post {
            message: &sent,
            id: message("m1"),
            caller_box: None,
            sender: &sender,
            handles: &TestHandles,
            kinds: &KindSet::shipped(),
            at: at(1_000),
            push_at: None,
            open_for: Some((&owner, box_id("person-milhouse"))),
        },
    )
    .expect("the post is admitted");
    assert!(
        matches!(prepared.answer, Guarded::Written(_)),
        "{:?}",
        prepared.answer
    );
    assert!(
        matches!(&prepared.events[0], MailEvent::MailboxCreated { owner: held, .. } if held == &owner.id)
    );
    assert!(
        matches!(&prepared.events[1], MailEvent::MessagePosted(posted) if posted.box_id == box_id("person-milhouse"))
    );
    assert_eq!(prepared.events.len(), 2);
    agrees(&prefix, &prepared);
}

#[test]
fn a_post_queues_a_push_only_when_a_notifier_is_configured() {
    let prefix = world();
    let state = state_after(&prefix);
    let sent = new_message("homer", "bot:beta", 30);
    let sender = Sender::Object(obj("bot:beta"));
    for pushing in [true, false] {
        let prepared = prepare_post(
            &state,
            Post {
                message: &sent,
                id: message("m1"),
                caller_box: None,
                sender: &sender,
                handles: &TestHandles,
                kinds: &KindSet::shipped(),
                at: at(1_000),
                push_at: pushing.then_some(at(1_000)),
                open_for: None,
            },
        )
        .expect("a person's box accepts the post");
        assert_eq!(
            prepared
                .events
                .iter()
                .filter(|event| matches!(event, MailEvent::PushQueued { .. }))
                .count(),
            usize::from(pushing),
            "configured notifier: {pushing}"
        );
        assert_eq!(written(&prepared).posted.body, "a body");
        agrees(&prefix, &prepared);
    }
}

#[test]
fn posting_takes_delivery_of_the_posters_own_waiting_mail_except_what_the_call_settles() {
    let mut prefix = world();
    // Beta's own box holds three new messages and one read one.
    prefix.push(held("m1", "beta", "bot:alpha", 10, |_| {}));
    prefix.push(held("m2", "beta", "bot:alpha", 11, |_| {}));
    prefix.push(held("m3", "beta", "bot:alpha", 12, |_| {}));
    prefix.push(held("m4", "beta", "bot:alpha", 13, |_| {}));
    prefix.push(moved("m4", MessageState::New, To::Read, 14));
    let state = state_after(&prefix);
    let mine = box_id("beta");

    // A reply to m2 closes it, so it is not delivered; m4 was already handed over.
    let mut reply = new_message("alpha", "bot:beta", 30);
    reply.in_reply_to = Some(message("m2"));
    let prepared = post_as(&state, reply, "m5", Some(&mine)).expect("a reply");
    assert_eq!(written(&prepared).delivered, [message("m1"), message("m3")]);
    let taken: Vec<_> = prepared
        .events
        .iter()
        .filter_map(|event| match event {
            MailEvent::MessageTransitioned(t) if t.to == To::Read => {
                Some((t.message.as_str(), t.taker))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        taken,
        [
            ("m1", Some(TakenBy::Posting)),
            ("m3", Some(TakenBy::Posting))
        ]
    );
    agrees(&prefix, &prepared);

    // Posting without a box of one's own takes no delivery.
    let none = post_as(&state, new_message("alpha", "bot:beta", 30), "m6", None).expect("a post");
    assert!(written(&none).delivered.is_empty());
}

#[test]
fn a_replacement_posted_into_the_posters_own_box_does_not_deliver_the_message_it_replaces() {
    let mut prefix = world();
    prefix.push(held("m1", "beta", "bot:beta", 10, |_| {}));
    let state = state_after(&prefix);
    let mut replacement = new_message("beta", "bot:beta", 30);
    replacement.supersedes = Some(message("m1"));
    let prepared =
        post_as(&state, replacement, "m2", Some(&box_id("beta"))).expect("a replacement");
    assert!(written(&prepared).delivered.is_empty());
    let mut after = state.clone();
    for event in &prepared.events {
        after.apply(event).expect("applies");
    }
    assert_eq!(
        after.served_state(&message("m1")),
        Some(MessageState::Superseded),
        "the replaced message is never handed over"
    );
}

#[test]
fn a_post_into_the_posters_own_box_leaves_other_waiting_mail_new() {
    let mut prefix = world();
    prefix.push(held("m1", "beta", "bot:alpha", 10, |_| {}));
    let state = state_after(&prefix);
    let mine = box_id("beta");
    let prepared = post_as(
        &state,
        new_message("beta", "bot:beta", 30),
        "m2",
        Some(&mine),
    )
    .expect("a self post");
    assert!(written(&prepared).delivered.is_empty());
    assert!(transitions(&prepared).is_empty());
    assert_eq!(state.served_state(&message("m1")), Some(MessageState::New));
    agrees(&prefix, &prepared);
}

// ── reading, closing, setting aside, pushes ───────────────────────────────────────

use crate::mailbox::{Delivery, MessageId};
use crate::push::Policy;

/// Box alpha holds: m1 new (declared at 20), m2 new (declared at 10), m3 read, and m4 new
/// but replaced by m5 (new). Box beta holds m6.
fn alpha_world() -> Vec<MailEvent> {
    let mut events = world();
    events.push(held("m1", "alpha", "bot:beta", 20, |_| {}));
    events.push(held("m2", "alpha", "bot:beta", 10, |_| {}));
    events.push(held("m3", "alpha", "bot:beta", 5, |_| {}));
    events.push(moved("m3", MessageState::New, To::Read, 6));
    events.push(held("m4", "alpha", "bot:beta", 30, |_| {}));
    events.push(held("m5", "alpha", "bot:beta", 31, |p| {
        p.supersedes = Some(message("m4"))
    }));
    events.push(held("m6", "beta", "bot:alpha", 40, |_| {}));
    events
}

fn ids(delivery: &Delivery) -> Vec<(&str, bool)> {
    delivery
        .messages
        .iter()
        .map(|held| (held.message.id.as_str(), held.seen_before))
        .collect()
}

#[test]
fn a_legacy_leftover_with_no_delivery_row_keeps_its_unknown_first_taker() {
    let state = state_after(&[
        created("alpha"),
        MailEvent::MessageImported(Box::new(Imported {
            posted: super::tests::posted("m1", "alpha", 1),
            state: ImportedState::Read,
            taken_by: None,
            notes: None,
            history: Vec::new(),
        })),
    ]);
    for taker in [TakenBy::Reading, TakenBy::Posting] {
        let prepared = prepare_read_box(&state, &TestHandles, &name("alpha"), taker, at(2))
            .expect("the leftover is delivered");
        let Guarded::Written(delivery) = prepared.answer else {
            panic!("the box is held");
        };
        assert_eq!(delivery.messages.len(), 1);
        assert!(delivery.messages[0].seen_before);
        assert_eq!(delivery.messages[0].message.taken_by, Some(taker));
        assert!(prepared.events.is_empty());
        assert_eq!(state.taken_by(&message("m1")), None);
        assert_eq!(
            message_view(&state, &TestHandles, &message("m1"))
                .unwrap()
                .taken_by,
            None
        );
    }
}

#[test]
fn taking_delivery_of_a_box_hands_over_what_it_owes_oldest_first_and_flags_the_leftovers() {
    let prefix = alpha_world();
    let state = state_after(&prefix);
    let prepared = prepare_read_box(
        &state,
        &TestHandles,
        &name("alpha"),
        TakenBy::Reading,
        at(100),
    )
    .expect("a read");
    let Guarded::Written(delivery) = &prepared.answer else {
        panic!("a box is read: {:?}", prepared.answer);
    };
    assert_eq!(
        ids(delivery),
        [("m3", true), ("m2", false), ("m1", false), ("m5", false)],
        "by the declared instant; the leftover flagged; the replaced m4 not handed over"
    );
    assert!(
        delivery
            .messages
            .iter()
            .all(|held| held.message.state == MessageState::Read)
    );
    assert!(
        delivery
            .messages
            .iter()
            .filter(|held| !held.seen_before)
            .all(|held| held.message.taken_by == Some(TakenBy::Reading))
    );
    let moved_ids: Vec<&str> = prepared
        .events
        .iter()
        .filter_map(|event| match event {
            MailEvent::MessageTransitioned(t) => Some(t.message.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        moved_ids,
        ["m2", "m1", "m5"],
        "only what was never handed over moves"
    );
    agrees(&prefix, &prepared);

    // A box with nothing new appends nothing, and a box that does not exist is blocked.
    let mut after = state.clone();
    for event in &prepared.events {
        after.apply(event).expect("applies");
    }
    let again = prepare_read_box(
        &after,
        &TestHandles,
        &name("alpha"),
        TakenBy::Reading,
        at(101),
    )
    .expect("a read");
    assert!(again.events.is_empty());
    let blocked = prepare_read_box(
        &state,
        &TestHandles,
        &name("alphb"),
        TakenBy::Reading,
        at(100),
    )
    .expect("an answer");
    assert!(blocked.events.is_empty());
    assert!(matches!(blocked.answer, Guarded::Blocked { .. }));
}

#[test]
fn taking_one_message_by_id_moves_only_one_nobody_has_taken() {
    let mut prefix = alpha_world();
    prefix.push(moved("m6", MessageState::New, To::Quarantined, 41));
    let state = state_after(&prefix);
    let read = |id: &str| prepare_read_message(&state, &TestHandles, &message(id), at(100));

    let new = read("m1").expect("a new message");
    assert!(!new.answer.seen_before);
    assert_eq!(new.answer.message.state, MessageState::Read);
    assert_eq!(new.answer.message.taken_by, Some(TakenBy::Reading));
    assert_eq!(new.events.len(), 1);
    agrees(&prefix, &new);

    let leftover = read("m3").expect("a read message");
    assert!(leftover.answer.seen_before && leftover.events.is_empty());
    let replaced = read("m4").expect("a replaced message");
    assert!(replaced.answer.seen_before && replaced.events.is_empty());
    assert_eq!(replaced.answer.message.state, MessageState::Superseded);
    assert!(matches!(
        read("m6"),
        Err(MailboxError::QuarantinedOnPurpose { .. })
    ));
    assert!(matches!(
        read("zz9"),
        Err(MailboxError::UnknownMessage { .. })
    ));
}

#[test]
fn closing_messages_is_all_or_none_and_leaves_a_finished_one_as_it_is() {
    let mut prefix = alpha_world();
    prefix.push(held("m7", "alpha", "bot:beta", 50, |_| {}));
    prefix.push(moved("m7", MessageState::New, To::Processed, 51));
    let state = state_after(&prefix);
    let by = name("alpha");
    let close = |ids: &[&str], notes: Option<&str>| {
        let ids: Vec<MessageId> = ids.iter().map(|id| message(id)).collect();
        prepare_process(&state, &TestHandles, &ids, &by, notes, at(100))
    };

    let prepared = close(&["m1", "m3", "m1", "m7", "m4"], Some("  done  ")).expect("a close");
    let moved_ids: Vec<(&str, MessageState)> = prepared
        .events
        .iter()
        .filter_map(|event| match event {
            MailEvent::MessageTransitioned(t) => Some((t.message.as_str(), t.from)),
            _ => None,
        })
        .collect();
    assert_eq!(
        moved_ids,
        [("m1", MessageState::New), ("m3", MessageState::Read)],
        "a duplicate once; the processed m7 and the replaced m4 are left as they are"
    );
    assert_eq!(prepared.answer.len(), 4);
    assert!(
        prepared
            .answer
            .iter()
            .all(|message| message.state == MessageState::Processed
                || message.state == MessageState::Superseded)
    );
    assert_eq!(prepared.answer[0].notes.as_deref(), Some("done"));
    agrees(&prefix, &prepared);

    // One id that fails refuses the call and closes none.
    assert!(matches!(
        close(&["m1", "zz9"], None),
        Err(MailboxError::UnknownMessage { .. })
    ));
    assert!(matches!(
        close(&["m1", "m6"], None),
        Err(MailboxError::NotYourMessage { .. })
    ));
}

#[test]
fn setting_a_message_aside_is_refused_for_a_finished_or_replaced_one_and_is_final() {
    let mut prefix = alpha_world();
    prefix.push(held("m7", "alpha", "bot:beta", 50, |_| {}));
    prefix.push(moved("m7", MessageState::New, To::Processed, 51));
    let state = state_after(&prefix);
    let by = name("alpha");
    let aside = |id: &str, by: &MailboxName| {
        prepare_quarantine(
            &state,
            &TestHandles,
            &message(id),
            by,
            "  not for me ",
            at(100),
        )
    };

    let prepared = aside("m1", &by).expect("set aside");
    assert_eq!(prepared.answer.reason, "not for me");
    assert_eq!(prepared.answer.by, "alpha");
    agrees(&prefix, &prepared);
    let mut after = state.clone();
    for event in &prepared.events {
        after.apply(event).expect("applies");
    }
    let held = after.set_aside(&message("m1")).expect("it is set aside");
    assert_eq!(
        (held.by.as_str(), held.reason.as_str()),
        ("alpha", "not for me")
    );
    assert!(matches!(
        prepare_quarantine(&after, &TestHandles, &message("m1"), &by, "again", at(101)),
        Err(MailboxError::QuarantinedOnPurpose { .. })
    ));

    assert!(matches!(
        aside("m7", &by),
        Err(MailboxError::AlreadyProcessed { .. })
    ));
    assert!(matches!(
        aside("m4", &by),
        Err(MailboxError::AlreadySuperseded { .. })
    ));
    assert!(matches!(
        aside("m6", &by),
        Err(MailboxError::NotYourMessage { .. })
    ));
    assert!(matches!(
        aside("zz9", &by),
        Err(MailboxError::UnknownMessage { .. })
    ));
}

#[test]
fn setting_the_replacement_aside_gives_the_original_back_to_the_next_delivery() {
    let prefix = alpha_world();
    let state = state_after(&prefix);
    let prepared = prepare_quarantine(
        &state,
        &TestHandles,
        &message("m5"),
        &name("alpha"),
        "wrong",
        at(100),
    )
    .expect("the replacement is set aside");
    let mut after = state.clone();
    for event in &prepared.events {
        after.apply(event).expect("applies");
    }
    let read = prepare_read_box(
        &after,
        &TestHandles,
        &name("alpha"),
        TakenBy::Reading,
        at(101),
    )
    .expect("a read");
    let Guarded::Written(delivery) = &read.answer else {
        panic!("read: {:?}", read.answer);
    };
    assert_eq!(
        ids(delivery),
        [("m3", true), ("m2", false), ("m1", false), ("m4", false)],
        "the replaced message comes back and the set-aside one does not"
    );
}

fn pushing() -> (State, Vec<MailEvent>) {
    let mut prefix = world();
    prefix.push(held("m1", "homer", "bot:beta", 10, |_| {}));
    prefix.push(MailEvent::PushQueued {
        message: message("m1"),
        due_at: at(10),
    });
    (state_after(&prefix), prefix)
}

#[test]
fn a_due_push_is_sent_unless_its_message_was_finished_or_its_window_ran_out() {
    let (state, prefix) = pushing();
    let policy = Policy::default();
    let start = |state: &State, now: i64| {
        prepare_push_start(state, &message("m1"), at(now), &policy).expect("a push is held")
    };
    let send = start(&state, 11);
    assert!(send.events.is_empty() && send.answer == Due::Send);

    let late = start(&state, 10 + 3_601);
    assert_eq!(late.answer, Due::Over(PushEnd::Abandoned));
    agrees(&prefix, &late);

    let mut finished = state.clone();
    finished
        .apply(&moved("m1", MessageState::New, To::Processed, 20))
        .expect("applies");
    let withdrawn = start(&finished, 30);
    assert_eq!(withdrawn.answer, Due::Over(PushEnd::Withdrawn));
    assert!(matches!(
        withdrawn.events.as_slice(),
        [MailEvent::PushFinished {
            outcome: PushEnd::Withdrawn,
            ..
        }]
    ));
    // A message that holds no push has nothing to decide.
    assert!(prepare_push_start(&state, &message("zz9"), at(11), &policy).is_none());
}

#[test]
fn a_failed_send_is_tried_again_by_the_policy_and_never_past_the_window() {
    let (mut state, _) = pushing();
    let policy = Policy::default();
    let fail = |state: &State, now: i64| {
        prepare_push_result(state, &message("m1"), false, at(now), &policy).expect("a push")
    };
    let first = fail(&state, 20);
    assert_eq!(
        first.answer,
        Some(at(30)),
        "ten seconds after the first failure"
    );
    for event in &first.events {
        state.apply(event).expect("applies");
    }
    let second = fail(&state, 30);
    assert_eq!(second.answer, Some(at(50)), "the wait doubles");
    for event in &second.events {
        state.apply(event).expect("applies");
    }
    // The last try lands on the end of the window, and no wait runs past it.
    let near = fail(&state, 10 + 3_600 - 5);
    assert_eq!(near.answer, Some(at(10 + 3_600)));
    // At the end of the window the push is given up on.
    let over = fail(&state, 10 + 3_600);
    assert!(matches!(
        over.events.as_slice(),
        [
            MailEvent::PushAttempted {
                outcome: PushOutcome::Failed,
                next_due: None,
                ..
            },
            MailEvent::PushFinished {
                outcome: PushEnd::Abandoned,
                ..
            }
        ]
    ));
    // A send that went out ends the push.
    let sent = prepare_push_result(&state, &message("m1"), true, at(60), &policy).expect("a push");
    assert!(matches!(
        sent.events.as_slice(),
        [
            MailEvent::PushAttempted {
                outcome: PushOutcome::Sent,
                attempt: 3,
                ..
            },
            MailEvent::PushFinished {
                outcome: PushEnd::Sent,
                ..
            }
        ]
    ));
    let mut ended = state.clone();
    for event in &sent.events {
        ended.apply(event).expect("applies");
    }
    assert!(prepare_push_result(&ended, &message("m1"), true, at(70), &policy).is_none());
}

#[test]
fn a_thread_closure_keeps_the_destination_box_in_its_history() {
    let mut prefix = world();
    prefix.push(held("m1", "alpha", "bot:beta", 10, |_| {}));
    prefix.push(moved("m1", MessageState::New, To::Read, 11));
    prefix.push(held("m2", "beta", "bot:alpha", 12, |posted| {
        posted.in_reply_to = Some(message("m1"));
        posted.thread_root = message("m1");
    }));
    let mut newer = new_message("alpha", "bot:beta", 20);
    newer.in_reply_to = Some(message("m2"));
    let prepared = post_as(&state_after(&prefix), newer, "m3", Some(&box_id("beta"))).unwrap();
    prefix.extend(prepared.events);
    let replay = State::replay(&prefix).unwrap();
    let history = super::message_history(&replay, &message("m1")).unwrap();
    assert_eq!(
        history.last().unwrap().by_box,
        Some(MailboxName("alpha".into()))
    );
    let answered = super::message_history(&replay, &message("m2")).unwrap();
    assert_eq!(
        answered.last().unwrap().by_box,
        Some(MailboxName("beta".into()))
    );
}
