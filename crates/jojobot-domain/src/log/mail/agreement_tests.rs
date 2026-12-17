//! **One long script through the commands, checked after every step.** Each command is
//! prepared against the State, its events are applied, and then three things must hold:
//! the State built step by step is the State a replay of all the events gives, a
//! serialized State reads back equal, and every box's counts and delivery order are what
//! the board says (a count that disagreed with a scan of the messages would be a lie).

use super::tests::{TestHandles, at, obj, party};
use super::*;
use crate::mailbox::{
    Guarded, MailboxName, Message, MessageId, MessageState, NewMessage, OwnerLookup, TakenBy,
};
use crate::memory::kinds::KindSet;
use crate::push::Policy;

struct Scene {
    events: Vec<MailEvent>,
    state: State,
    clock: i64,
    minted: u32,
}

impl Scene {
    fn new() -> Scene {
        crate::memory::kinds::intern_declared(crate::memory::kinds::SHIPPED);
        Scene {
            events: Vec::new(),
            state: State::default(),
            clock: 0,
            minted: 0,
        }
    }

    fn now(&mut self) -> jiff::Timestamp {
        self.clock += 10;
        at(self.clock)
    }

    fn mint(&mut self) -> MessageId {
        self.minted += 1;
        MessageId(format!("m{}", self.minted))
    }

    /// Apply what a command made, then check the three things that must hold.
    fn keep<T>(&mut self, prepared: Prepared<T>) -> T {
        for event in &prepared.events {
            self.state.apply(event).expect("a prepared event applies");
            self.events.push(event.clone());
        }
        self.check();
        prepared.answer
    }

    fn check(&self) {
        let replayed = State::replay(&self.events).expect("the events replay");
        assert_eq!(replayed, self.state, "stepwise and replayed agree");
        let bytes = serde_json::to_vec(&self.state).expect("serializes");
        let back: State = serde_json::from_slice(&bytes).expect("reads back");
        assert_eq!(back, self.state, "a serialized State reads back equal");

        let board = scan_messages(&self.state, &TestHandles);
        for held in list_mailboxes(&self.state, &TestHandles) {
            let count = |wanted: MessageState| {
                board
                    .iter()
                    .filter(|m| m.mailbox == held.name && m.state == wanted)
                    .count()
            };
            assert_eq!(held.counts.new, count(MessageState::New), "{}", held.name);
            assert_eq!(held.counts.read, count(MessageState::Read));
            assert_eq!(held.counts.processed, count(MessageState::Processed));
            assert_eq!(held.counts.superseded, count(MessageState::Superseded));
            let box_id = self.state.box_named(&held.name).expect("a box");
            let oldest_new = board
                .iter()
                .filter(|m| m.mailbox == held.name && m.state == MessageState::New)
                .map(|m| m.sent_at)
                .min();
            assert_eq!(
                self.state.oldest_new_sent_at(box_id),
                oldest_new,
                "the waiting index names the board's oldest new message: {}",
                held.name
            );
            let owed: Vec<MessageId> = self.state.unprocessed(box_id).cloned().collect();
            let by_board: Vec<MessageId> = board
                .iter()
                .filter(|m| {
                    m.mailbox == held.name
                        && matches!(m.state, MessageState::New | MessageState::Read)
                })
                .map(|m| m.id.clone())
                .collect();
            assert_eq!(owed, by_board, "the box owes what its board says, in order");
        }
    }

    fn open(&mut self, name: &str, owner: &str) {
        let prepared = prepare_create(
            &self.state,
            &KindSet::shipped(),
            &MailboxName(name.into()),
            &party(owner),
            &OwnerLookup::Known,
            None,
            BoxId(format!("box-{name}")),
        )
        .expect("a box opens");
        self.keep(prepared);
    }

    fn send(
        &mut self,
        from: &str,
        to: &str,
        reply: Option<&str>,
        replaces: Option<&str>,
    ) -> MessageId {
        let id = self.mint();
        let sent = NewMessage {
            mailbox: MailboxName(to.into()),
            body: format!("body of {id}"),
            subject: None,
            sender: from.into(),
            sent_at: self.now(),
            in_reply_to: reply.map(|r| MessageId(r.into())),
            supersedes: replaces.map(|r| MessageId(r.into())),
            sender_mail_waiting_at_send: Some(0),
            posted_by_session: None,
        };
        let own = from
            .strip_prefix("bot:")
            .map(|slug| BoxId(format!("box-{slug}")))
            .filter(|id| self.state.box_of(id).is_some());
        let at_call = self.now();
        let prepared = prepare_post(
            &self.state,
            Post {
                message: &sent,
                id: id.clone(),
                caller_box: own.as_ref(),
                sender: &Sender::Object(obj(from)),
                handles: &TestHandles,
                kinds: &KindSet::shipped(),
                at: at_call,
                push_at: Some(at_call),
                open_for: None,
            },
        )
        .expect("a post");
        assert!(matches!(prepared.answer, Guarded::Written(_)));
        self.keep(prepared);
        id
    }

    fn read_box(&mut self, name: &str) -> Vec<(String, bool)> {
        let at_call = self.now();
        let prepared = prepare_read_box(
            &self.state,
            &TestHandles,
            &MailboxName(name.into()),
            TakenBy::Reading,
            at_call,
        )
        .expect("a read");
        let Guarded::Written(delivery) = self.keep(prepared) else {
            panic!("a box is read");
        };
        delivery
            .messages
            .iter()
            .map(|held| (held.message.id.to_string(), held.seen_before))
            .collect()
    }

    fn process(&mut self, ids: &[&MessageId], by: &str) -> Vec<Message> {
        let at_call = self.now();
        let ids: Vec<MessageId> = ids.iter().map(|id| (*id).clone()).collect();
        let prepared = prepare_process(
            &self.state,
            &TestHandles,
            &ids,
            &MailboxName(by.into()),
            Some("done"),
            at_call,
        )
        .expect("a close");
        self.keep(prepared)
    }

    fn set_aside(&mut self, id: &MessageId, by: &str) {
        let at_call = self.now();
        let prepared = prepare_quarantine(
            &self.state,
            &TestHandles,
            id,
            &MailboxName(by.into()),
            "set aside",
            at_call,
        )
        .expect("set aside");
        self.keep(prepared);
    }
}

#[test]
fn a_long_script_keeps_every_step_in_agreement_with_a_replay_and_the_board() {
    let mut scene = Scene::new();
    scene.open("alpha", "bot:alpha");
    scene.open("beta", "bot:beta");
    scene.open("homer", "person:homer");

    // Mail in both directions, a reply that closes what it answers, and delivery by a post.
    let m1 = scene.send("bot:beta", "alpha", None, None);
    let m2 = scene.send("bot:beta", "alpha", None, None);
    let m3 = scene.send("bot:alpha", "beta", None, None);
    // Alpha's post just now took delivery of alpha's own waiting mail, so these are leftovers.
    assert_eq!(
        scene.read_box("alpha"),
        [(m1.to_string(), true), (m2.to_string(), true)]
    );
    let m4 = scene.send("bot:beta", "alpha", Some(m3.as_str()), None);
    assert_eq!(
        scene.state.served_state(&m3),
        Some(MessageState::Processed),
        "the reply closed what it answered"
    );
    // A leftover comes again, flagged; a replacement hides its unread original.
    assert_eq!(
        scene.read_box("alpha"),
        [
            (m1.to_string(), true),
            (m2.to_string(), true),
            (m4.to_string(), false)
        ]
    );
    let m5 = scene.send("bot:beta", "alpha", None, None);
    let m6 = scene.send("bot:beta", "alpha", None, Some(m5.as_str()));
    assert_eq!(
        scene.state.served_state(&m5),
        Some(MessageState::Superseded)
    );
    // Setting the replacement aside gives the original back.
    scene.set_aside(&m6, "alpha");
    assert_eq!(scene.state.served_state(&m5), Some(MessageState::New));
    assert_eq!(
        scene.read_box("alpha").last(),
        Some(&(m5.to_string(), false))
    );

    // Closing many at once, and a finished message left as it is.
    let closed = scene.process(&[&m1, &m2, &m1], "alpha");
    assert!(closed.iter().all(|m| m.state == MessageState::Processed));
    let again = scene.process(&[&m1], "alpha");
    assert_eq!(again[0].notes.as_deref(), Some("done"));

    // A post to a person queues a push, which fails once, then goes out.
    let m7 = scene.send("bot:beta", "homer", None, None);
    let policy = Policy::default();
    let at_call = scene.now();
    let start = prepare_push_start(&scene.state, &m7, at_call, &policy).expect("a push is held");
    assert_eq!(scene.keep(start), Due::Send);
    let at_call = scene.now();
    let failed = prepare_push_result(&scene.state, &m7, false, at_call, &policy).expect("a push");
    assert!(scene.keep(failed).is_some());
    let at_call = scene.now();
    let sent = prepare_push_result(&scene.state, &m7, true, at_call, &policy).expect("a push");
    assert_eq!(scene.keep(sent), None);
    assert!(scene.state.push_of(&m7).expect("a row").ended.is_some());

    // A box moves to a new owner and keeps its mail.
    let moved = prepare_repoint(
        &scene.state,
        &TestHandles,
        &party("bot:alpha"),
        &party("bot:gamma"),
    )
    .expect("a repoint");
    scene.keep(moved);
    assert!(
        scene.read_box("gamma").iter().all(|(_, seen)| *seen),
        "what the box owed is handed over again, flagged, under its new name"
    );
    assert!(
        message_by_id(&scene.state, &TestHandles, &m5)
            .is_some_and(|held| held.mailbox == MailboxName("gamma".into())),
        "the messages stay in the box under its new name"
    );
    assert_eq!(
        message_history(&scene.state, &m1).expect("a history").len(),
        2
    );
}
