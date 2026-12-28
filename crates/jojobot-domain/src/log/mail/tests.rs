//! **What each act on mail decides**, over a memory of three bots and one person.

use jiff::{SignedDuration, Timestamp};

use super::*;
use crate::log::claims::State as Claims;
use crate::log::claims::tests::{Thing, state_of};
use crate::log::command::Prepared;
use crate::mailbox::{
    MailboxError, MessageId, MessageState, NewMessage, SupersedeRefusal, TakenBy,
};
use crate::memory::EntityId;
use crate::push::Policy;
use crate::testing::build_new_message;

fn at(second: i64) -> Timestamp {
    Timestamp::from_second(second).expect("a moment")
}

fn id(id: &str) -> MessageId {
    MessageId(id.into())
}

fn bot(name: &str) -> EntityId {
    EntityId(format!("bot:{name}"))
}

/// A memory, the mail over it, and the moment of the next act.
struct World {
    claims: Claims,
    mail: State,
    now: i64,
}

impl World {
    fn new() -> Self {
        let things = [
            "bot:alpha",
            "bot:beta",
            "bot:gamma",
            "person:milhouse",
            "thing:kettle",
        ];
        let things = things.map(|handle| Thing {
            handle,
            ..Thing::default()
        });
        World {
            claims: state_of(&things),
            mail: State::default(),
            now: 0,
        }
    }

    /// Decide over the world, and keep what was decided when it was not refused.
    fn act<T>(
        &mut self,
        act: impl FnOnce(Post<'_>, Timestamp) -> Decided<T>,
    ) -> Result<(T, Vec<MailEvent>), MailboxError> {
        self.now += 1;
        let Prepared { events, answer } = act(
            Post {
                mail: &self.mail,
                claims: &self.claims,
            },
            at(self.now),
        )?;
        for event in &events {
            self.mail
                .apply_in_run(event, Some("run1"))
                .expect("what was decided applies");
        }
        Ok((answer, events))
    }

    fn try_post(
        &mut self,
        name: &str,
        from: &str,
        to: &str,
        shape: impl FnOnce(&mut NewMessage),
    ) -> Result<(Posting, Vec<MailEvent>), MailboxError> {
        let mut new = build_new_message(EntityId(to.into()), "a body", from, at(self.now));
        shape(&mut new);
        self.act(|post, now| post.post(id(name), &new, now, Some(now), true))
    }

    fn post(&mut self, name: &str, from: &str, to: &str) -> Posting {
        self.try_post(name, from, to, |_| {})
            .expect("it is posted")
            .0
    }

    fn reply(&mut self, name: &str, from: &str, to: &str, answers: &str) -> Posting {
        let reply = self.try_post(name, from, to, |new| new.in_reply_to = Some(id(answers)));
        reply.expect("it is posted").0
    }

    fn take_all(&mut self, name: &str) -> Vec<(String, bool)> {
        let taken = self.act(|post, now| post.read_all(&bot(name), TakenBy::Reading, now));
        let messages = taken.expect("it is read").0.messages;
        messages
            .into_iter()
            .map(|held| (held.message.id.0, held.seen_before))
            .collect()
    }

    fn state(&self, name: &str) -> Option<MessageState> {
        self.mail
            .state_of(self.mail.letter(&id(name)).expect("it is held"))
    }
}

/// What went where, by name.
fn moved(changes: &[Transition]) -> Vec<(&str, To)> {
    changes
        .iter()
        .map(|change| (change.message.as_str(), change.to))
        .collect()
}

#[test]
fn a_post_is_refused_for_a_reader_a_sender_a_body_or_an_answer_that_is_not_there() {
    let mut world = World::new();
    let to_a_thing = world.try_post("m1", "bot:alpha", "thing:kettle", |_| {});
    assert!(
        matches!(to_a_thing, Err(MailboxError::NoReader(_))),
        "{to_a_thing:?}"
    );
    let to_nobody = world.try_post("m1", "bot:alpha", "bot:omega", |_| {});
    assert!(
        matches!(to_nobody, Err(MailboxError::NoReader(_))),
        "{to_nobody:?}"
    );
    let from_nobody = world.try_post("m1", "bot:omega", "bot:beta", |_| {});
    assert!(
        matches!(from_nobody, Err(MailboxError::InvalidMessage(_))),
        "{from_nobody:?}"
    );
    let empty = world.try_post("m1", "bot:alpha", "bot:beta", |new| new.body = "  ".into());
    assert!(
        matches!(empty, Err(MailboxError::InvalidMessage(_))),
        "{empty:?}"
    );
    let answers = |new: &mut NewMessage| new.in_reply_to = Some(id("m9"));
    let to_nothing = world.try_post("m1", "bot:alpha", "bot:beta", answers);
    assert!(
        matches!(to_nothing, Err(MailboxError::UnknownMessage { .. })),
        "{to_nothing:?}"
    );
    assert!(world.mail.all().is_empty(), "nothing refused was kept");
}

#[test]
fn a_reply_closes_what_it_answers_in_the_posters_own_mail_and_nowhere_else() {
    let mut world = World::new();
    world.post("m1", "bot:alpha", "bot:beta");
    // Gamma answers mail that is beta's: beta still owes it.
    assert_eq!(
        moved(&world.reply("m2", "bot:gamma", "bot:alpha", "m1").changes),
        []
    );
    let own = world.reply("m3", "bot:beta", "bot:alpha", "m1");
    assert_eq!(moved(&own.changes), [("m1", To::Processed)]);
    assert_eq!(own.changes[0].notes.as_deref(), Some("answered by m3"));
    assert_eq!(world.state("m1"), Some(MessageState::Processed));
    // Answered again, it is left as it is.
    assert_eq!(
        moved(&world.reply("m4", "bot:beta", "bot:alpha", "m1").changes),
        []
    );
}

#[test]
fn a_newer_word_on_a_thread_closes_the_senders_older_words_that_were_read() {
    let mut world = World::new();
    world.post("m1", "bot:alpha", "bot:beta");
    world.reply("m2", "bot:alpha", "bot:beta", "m1");
    world.take_all("beta");
    world.reply("m3", "bot:alpha", "bot:beta", "m1");
    world.post("other", "bot:alpha", "bot:beta");
    let newer = world.reply("m4", "bot:alpha", "bot:beta", "m1");
    assert_eq!(
        moved(&newer.changes),
        [],
        "the two that were read were closed by m3"
    );
    assert_eq!(world.state("m2"), Some(MessageState::Processed));
    assert_eq!(
        world.state("m3"),
        Some(MessageState::New),
        "nobody has read it"
    );
    assert_eq!(
        world.state("other"),
        Some(MessageState::New),
        "it is on no thread"
    );
}

#[test]
fn no_post_moves_a_persons_mail_and_each_to_a_person_is_owed_a_push() {
    let mut world = World::new();
    let (_, events) = world
        .try_post("m1", "bot:alpha", "person:milhouse", |_| {})
        .unwrap();
    assert!(matches!(&events[1], MailEvent::PushQueued { message, .. } if *message == id("m1")));
    let answered = world.reply("m2", "bot:alpha", "person:milhouse", "m1");
    assert_eq!(moved(&answered.changes), []);
    let own = world.act(|post, now| post.finish(&[id("m1")], &bot("alpha"), None, now));
    assert!(matches!(own, Err(MailboxError::Private(_))), "{own:?}");
    let person = EntityId("person:milhouse".into());
    world
        .act(|post, now| post.finish(&[id("m1")], &person, None, now))
        .expect("it is theirs");
    let (_, events) = world
        .try_post("m3", "bot:alpha", "bot:beta", |_| {})
        .unwrap();
    assert_eq!(events.len(), 1, "a bot is pushed nothing: {events:?}");
}

#[test]
fn a_post_takes_delivery_of_the_posters_own_mail_except_what_it_settles() {
    let mut world = World::new();
    world.post("m1", "bot:beta", "bot:alpha");
    world.post("m2", "bot:gamma", "bot:alpha");
    let posting = world.reply("m3", "bot:alpha", "bot:beta", "m1");
    let taken = posting.delivery.expect("alpha has mail").messages;
    assert_eq!(
        taken
            .iter()
            .map(|held| held.message.id.as_str())
            .collect::<Vec<_>>(),
        ["m2"]
    );
    assert_eq!(world.state("m2"), Some(MessageState::Read));
    // To themself, a poster is handed nothing: what they left is there for the next one.
    assert!(
        world
            .post("m4", "bot:alpha", "bot:alpha")
            .delivery
            .is_none()
    );
    assert_eq!(world.state("m4"), Some(MessageState::New));
}

#[test]
fn a_replacement_stands_in_for_what_nobody_has_read_and_only_its_sender_makes_one() {
    let mut world = World::new();
    world.post("m1", "bot:alpha", "bot:beta");
    let replaces = |old: &'static str| move |new: &mut NewMessage| new.supersedes = Some(id(old));
    let refusal = |answer: Result<_, MailboxError>| match answer {
        Err(MailboxError::CannotSupersede(refused)) => refused,
        other => panic!("it is refused: {:?}", other.map(|_: (Posting, _)| ())),
    };
    let other = refusal(world.try_post("m2", "bot:gamma", "bot:beta", replaces("m1")));
    assert!(
        matches!(other, SupersedeRefusal::OtherSender { .. }),
        "{other:?}"
    );
    let elsewhere = refusal(world.try_post("m2", "bot:alpha", "bot:gamma", replaces("m1")));
    assert!(
        matches!(elsewhere, SupersedeRefusal::OtherBox { .. }),
        "{elsewhere:?}"
    );
    world
        .try_post("m2", "bot:alpha", "bot:beta", replaces("m1"))
        .expect("it replaces");
    let twice = refusal(world.try_post("m3", "bot:alpha", "bot:beta", replaces("m1")));
    assert!(
        matches!(twice, SupersedeRefusal::AlreadySuperseded { .. }),
        "{twice:?}"
    );

    assert_eq!(world.state("m1"), Some(MessageState::Superseded));
    // The replacement set aside gives the first one back.
    world
        .act(|post, now| post.set_aside(&id("m2"), &bot("beta"), "wrong", now))
        .unwrap();
    assert_eq!(world.take_all("beta"), [("m1".to_string(), false)]);
}

#[test]
fn a_delivery_is_oldest_first_and_flags_what_was_taken_before() {
    let mut world = World::new();
    world.post("m1", "bot:alpha", "bot:beta");
    world
        .act(|post, now| post.read_one(&id("m1"), now))
        .expect("it is taken");
    world.post("m2", "bot:gamma", "bot:beta");
    world.post("m3", "bot:alpha", "bot:beta");
    world
        .act(|post, now| post.finish(&[id("m2")], &bot("beta"), None, now))
        .unwrap();
    assert_eq!(
        world.take_all("beta"),
        [("m1".to_string(), true), ("m3".to_string(), false)]
    );
    // One that is finished is served as it is, and nothing moves.
    let (again, events) = world
        .act(|post, now| post.read_one(&id("m2"), now))
        .unwrap();
    assert!(again.seen_before && events.is_empty());
    assert_eq!(again.message.state, MessageState::Processed);
}

#[test]
fn finishing_is_all_or_none_and_leaves_a_finished_one_as_it_is() {
    let mut world = World::new();
    world.post("m1", "bot:alpha", "bot:beta");
    world.post("m2", "bot:alpha", "bot:beta");
    world.post("m3", "bot:alpha", "bot:gamma");
    let one_is_not_theirs = [id("m1"), id("m3")];
    let refused = world.act(|post, now| post.finish(&one_is_not_theirs, &bot("beta"), None, now));
    assert!(
        matches!(refused, Err(MailboxError::NotYourMessage { .. })),
        "{refused:?}"
    );
    assert_eq!(world.state("m1"), Some(MessageState::New));

    let first = [id("m1")];
    world
        .act(|post, now| post.finish(&first, &bot("beta"), Some("read it"), now))
        .unwrap();
    let both = [id("m1"), id("m2"), id("m2")];
    let finish = world.act(|post, now| post.finish(&both, &bot("beta"), Some("later"), now));
    let ((messages, changes), _) = finish.expect("both are beta's");
    assert_eq!(moved(&changes), [("m2", To::Processed)]);
    let notes: Vec<_> = messages.iter().map(|held| held.notes.as_deref()).collect();
    assert_eq!(notes, [Some("read it"), Some("later")]);
}

#[test]
fn a_message_set_aside_is_named_and_acted_on_by_nobody() {
    let mut world = World::new();
    world.post("m1", "bot:alpha", "bot:beta");
    world.post("m2", "bot:alpha", "bot:beta");
    world
        .act(|post, now| post.finish(&[id("m2")], &bot("beta"), None, now))
        .unwrap();
    let finished = world.act(|post, now| post.set_aside(&id("m2"), &bot("beta"), "why", now));
    assert!(
        finished.is_err(),
        "a finished record stays readable: {finished:?}"
    );
    world
        .act(|post, now| post.set_aside(&id("m1"), &bot("beta"), "not mine", now))
        .unwrap();
    let read = world.act(|post, now| post.read_one(&id("m1"), now));
    assert!(
        matches!(&read, Err(MailboxError::QuarantinedOnPurpose { by, reason, .. })
            if by == "beta" && reason == "not mine"),
        "{read:?}"
    );
    let post = Post {
        mail: &world.mail,
        claims: &world.claims,
    };
    let held = post.count(post.owner(&bot("beta")).expect("beta has mail"));
    assert_eq!(
        (held.quarantined, held.counts.processed),
        (vec![id("m1")], 1)
    );
}

/// **A fold moves mail that was left and keeps the name on mail that was sent.**
#[test]
fn a_folded_bots_mail_is_the_survivors_and_what_it_sent_is_its_own() {
    use crate::log::claims::ClaimEvent;
    let mut world = World::new();
    world.post("m2", "bot:beta", "bot:gamma");
    world.post("m1", "bot:gamma", "bot:beta");
    world.post("m3", "bot:alpha", "bot:gamma");
    let object = |name: &str| crate::log::ObjectId(format!("bot:{name}"));
    let fold = ClaimEvent::ObjectRedirected {
        folded: object("beta"),
        survivor: object("alpha"),
    };
    crate::log::claims::tests::apply(&mut world.claims, &fold);

    let sent = |sender: &str| -> Vec<String> {
        let post = Post {
            mail: &world.mail,
            claims: &world.claims,
        };
        post.sent_by(sender)
            .into_iter()
            .map(|(_, letter)| letter.posted.message.0.clone())
            .collect()
    };
    assert_eq!(
        (sent("bot:beta"), sent("bot:alpha")),
        (vec!["m2".into()], vec!["m3".into()])
    );
    assert_eq!(world.take_all("alpha"), [("m1".to_string(), false)]);
    let (read, _) = world
        .act(|post, now| post.read_one(&id("m2"), now))
        .unwrap();
    assert_eq!(read.message.sender, "bot:beta");
}

/// **A fold between two kinds, which an old log can hold, moves no mail.** What a person was left
/// stays private and theirs, what a bot was left stays that bot's, and the survivor's own mail is
/// as it was. The pair is the fold of two bots above.
#[test]
fn a_fold_between_two_kinds_moves_no_mail() {
    use crate::log::claims::ClaimEvent;
    for (folded, survivor) in [
        ("person:milhouse", "bot:alpha"),
        ("bot:beta", "person:milhouse"),
        ("bot:beta", "thing:kettle"),
    ] {
        let mut world = World::new();
        world.post("m1", "bot:gamma", folded);
        let object = |handle: &str| world.claims.resolve(handle).expect("it is held").clone();
        let fold = ClaimEvent::ObjectRedirected {
            folded: object(folded),
            survivor: object(survivor),
        };
        crate::log::claims::tests::apply(&mut world.claims, &fold);
        let post = Post {
            mail: &world.mail,
            claims: &world.claims,
        };
        let letter = post.mail.letter(&id("m1")).expect("it is held");
        assert_eq!(
            post.message(letter).expect("it reads").to.as_str(),
            folded,
            "into {survivor}"
        );
        assert_eq!(
            post.is_private(&id("m1")),
            folded.starts_with("person:"),
            "{folded}"
        );
        if let Some(survivor) = post.owner(&EntityId(survivor.into())) {
            assert!(
                post.mail_of(survivor).is_empty(),
                "{folded} left its mail to {survivor:?}"
            );
            assert_eq!(post.count(survivor).counts.new, 0);
        }
        let owners = post.owners().into_iter().map(|owner| post.count(owner));
        let holds: Vec<_> = owners
            .filter(|held| held.counts.new == 1)
            .map(|held| held.owner.0)
            .collect();
        assert_eq!(holds, [folded], "somebody still has it, and once");
    }
}

#[test]
fn a_history_names_each_change_with_the_state_before_it_and_the_run() {
    let mut world = World::new();
    world.post("m1", "bot:alpha", "bot:beta");
    world.take_all("beta");
    world
        .act(|post, now| post.finish(&[id("m1")], &bot("beta"), Some("done"), now))
        .unwrap();
    let post = Post {
        mail: &world.mail,
        claims: &world.claims,
    };
    let history = post.history(world.mail.letter(&id("m1")).unwrap());
    let told: Vec<_> = history
        .iter()
        .map(|step| {
            (
                step.ordinal,
                step.prior_state,
                step.notes.as_deref(),
                step.by_session.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        told,
        [
            (1, MessageState::New, None, Some("run1")),
            (2, MessageState::Read, Some("done"), Some("run1")),
        ]
    );
}

#[test]
fn an_owed_push_is_sent_once_tried_again_until_its_window_ends_and_dropped_when_not_wanted() {
    let policy = Policy::default();
    let mut world = World::new();
    world.post("m1", "bot:alpha", "person:milhouse");
    let (due, _) = world
        .act(|post, now| post.push_start(&id("m1"), now, &policy))
        .unwrap();
    assert!(matches!(due, Some(Due::Send(message)) if message.id == id("m1")));
    let (next, _) = world
        .act(|post, now| post.push_result(&id("m1"), false, now, &policy))
        .unwrap();
    let next = next.expect("a failure is tried again");
    assert_eq!(world.mail.due_pushes(next).count(), 1);
    let late = policy.deadline(at(world.now)) + SignedDuration::from_secs(60);
    let post = Post {
        mail: &world.mail,
        claims: &world.claims,
    };
    let given_up = post.push_start(&id("m1"), late, &policy).unwrap().answer;
    assert!(
        matches!(given_up, Some(Due::Over(PushEnd::Abandoned))),
        "{given_up:?}"
    );
    let (none, _) = world
        .act(|post, now| post.push_result(&id("m1"), true, now, &policy))
        .unwrap();
    assert_eq!(
        (none, world.mail.due_pushes(late).count()),
        (None, 0),
        "it went out once"
    );

    world.post("m2", "bot:alpha", "person:milhouse");
    let person = EntityId("person:milhouse".into());
    world
        .act(|post, now| post.finish(&[id("m2")], &person, None, now))
        .unwrap();
    let (due, _) = world
        .act(|post, now| post.push_start(&id("m2"), now, &policy))
        .unwrap();
    assert!(
        matches!(due, Some(Due::Over(PushEnd::Withdrawn))),
        "{due:?}"
    );
}

/// **A log from before this build** opened boxes, moved them and carried rows whole.
#[test]
fn mail_from_before_the_log_is_its_owners_also_after_the_box_moved() {
    let mut world = World::new();
    let object = |name: &str| crate::log::ObjectId(format!("bot:{name}"));
    let posted = Posted {
        message: id("m1"),
        sender: Sender::Object(object("alpha")),
        recipient: object("gamma"),
        subject: None,
        body: "an old word".into(),
        in_reply_to: None,
        thread_root: id("m1"),
        supersedes: None,
        sent_at: at(1),
        sender_mail_waiting_at_send: None,
        posted_by_session: None,
    };
    let row = Unreadable {
        card: id("bad"),
        box_id: Some("b1".into()),
        raw: vec![],
        why: "no body".into(),
    };
    for event in [
        MailEvent::MailboxCreated {
            box_id: "b1".into(),
            owner: object("gamma"),
        },
        MailEvent::MessageImported(Box::new(Imported {
            posted,
            state: ImportedState::Read,
            taken_by: None,
            notes: None,
            history: vec![],
        })),
        MailEvent::UnreadableImported(Box::new(row)),
        MailEvent::MailboxRepointed {
            from_owner: object("gamma"),
            to_owner: object("beta"),
        },
    ] {
        world
            .mail
            .apply_in_run(&event, None)
            .expect("an old event applies");
    }
    assert_eq!(world.take_all("beta"), [("m1".to_string(), true)]);
    assert_eq!(world.take_all("gamma"), []);
    let read = world.act(|post, now| post.read_one(&id("bad"), now));
    assert!(
        matches!(&read, Err(MailboxError::Quarantined { reason, .. }) if reason == "no body"),
        "{read:?}"
    );
    let post = Post {
        mail: &world.mail,
        claims: &world.claims,
    };
    assert_eq!(
        post.count(post.owner(&bot("beta")).unwrap()).quarantined,
        [id("bad")]
    );
}

/// The box of `bot:beta`, as an old log opened it, and a message of `bot:alpha` it holds.
fn old_mail(name: &str, state: ImportedState, history: serde_json::Value) -> MailEvent {
    let object = |name: &str| crate::log::ObjectId(format!("bot:{name}"));
    let posted = Posted {
        message: id(name),
        sender: Sender::Object(object("alpha")),
        recipient: object("beta"),
        subject: None,
        body: "an old word".into(),
        in_reply_to: None,
        thread_root: id(name),
        supersedes: None,
        sent_at: at(1),
        sender_mail_waiting_at_send: None,
        posted_by_session: None,
    };
    let imported = Imported {
        posted,
        state,
        taken_by: None,
        notes: None,
        history: vec![],
    };
    // The history is given as the old log stored it.
    let mut stored = serde_json::to_value(imported).expect("it serializes");
    stored["history"] = history;
    MailEvent::MessageImported(Box::new(
        serde_json::from_value(stored).expect("the old shape reads"),
    ))
}

fn kept(world: &mut World, event: MailEvent) {
    world
        .mail
        .apply_in_run(&event, None)
        .expect("an old event applies");
}

#[test]
fn an_imported_history_keeps_its_stored_numbers_and_counts_on_from_the_highest() {
    let mut world = World::new();
    let history = serde_json::json!([{
        "ordinal": 7, "from": MessageState::New, "to": To::Read, "by_box": "beta",
        "notes": null, "reason": null, "session": "run7", "at": at(2),
    }]);
    kept(&mut world, old_mail("m1", ImportedState::Read, history));
    world
        .act(|post, now| post.finish(&[id("m1")], &bot("beta"), Some("done"), now))
        .unwrap();
    let post = Post {
        mail: &world.mail,
        claims: &world.claims,
    };
    let history = post.history(world.mail.letter(&id("m1")).unwrap());
    let numbers: Vec<_> = history.iter().map(|step| step.ordinal).collect();
    assert_eq!(numbers, [7, 8]);
}

#[test]
fn imported_messages_of_one_moment_are_delivered_in_the_order_they_were_filed() {
    let mut world = World::new();
    for name in ["m9", "m3"] {
        let event = old_mail(name, ImportedState::New, serde_json::json!([]));
        kept(&mut world, event);
    }
    assert_eq!(
        world.take_all("beta"),
        [("m9".to_string(), false), ("m3".to_string(), false)]
    );
}

#[test]
fn an_imported_leftover_keeps_its_unknown_first_taker() {
    let mut world = World::new();
    let event = old_mail("m1", ImportedState::Read, serde_json::json!([]));
    kept(&mut world, event);
    assert_eq!(world.take_all("beta"), [("m1".to_string(), true)]);
    assert_eq!(world.mail.letter(&id("m1")).unwrap().taken_by, None);
}

#[test]
fn an_unreadable_row_is_kept_as_it_was_stored_with_a_box_or_without_one() {
    let mut world = World::new();
    let cell = |column: &str, value: Option<&str>| RawCell {
        column: column.into(),
        value: value.map(str::to_string),
    };
    let row = |name: &str, box_id: Option<&str>| Unreadable {
        card: id(name),
        box_id: box_id.map(str::to_string),
        raw: vec![cell("subject", Some("")), cell("body", None)],
        why: "no body".into(),
    };
    kept(
        &mut world,
        MailEvent::UnreadableImported(Box::new(row("u1", Some("b1")))),
    );
    kept(
        &mut world,
        MailEvent::UnreadableImported(Box::new(row("u2", None))),
    );
    for name in ["u1", "u2"] {
        let held = world.mail.unreadable(&id(name)).expect("it is kept");
        assert_eq!(held.raw, row(name, None).raw, "{name}");
        assert!(world.mail.holds(&id(name)), "{name}");
        assert!(world.mail.letter(&id(name)).is_none(), "{name}");
    }
}

#[test]
fn an_old_change_to_a_message_that_is_not_held_is_refused_and_changes_nothing() {
    let mut world = World::new();
    world.post("m1", "bot:alpha", "bot:beta");
    let before = world.mail.clone();
    let change = |name: &str, from| {
        MailEvent::MessageTransitioned(Transition {
            message: id(name),
            from,
            to: To::Processed,
            notes: None,
            reason: None,
            taker: None,
            at: at(2),
        })
    };
    for event in [
        change("m9", MessageState::New),
        change("m1", MessageState::Read),
    ] {
        assert!(world.mail.apply_in_run(&event, None).is_err(), "{event:?}");
    }
    assert_eq!(world.mail, before);
}
