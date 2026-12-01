//! **What the mail events so far say.** One interpreter, [`State::apply`]: it keeps what an
//! event says and checks its structure (a message it names exists, the state it leaves is
//! the state the message holds), and checks nothing against today's policy. Everything a
//! read needs is kept up as events apply, so a count or an order is looked up, not scanned.
//!
//! **A message's class is derived, and each derived set is kept in one place**
//! ([`State::retract`] and [`State::contribute`]): a message is `superseded` exactly
//! while it is still `new` and a replacement that has not been set aside names it, so a
//! change to the replacement moves the original between counts too.

use std::collections::{BTreeMap, BTreeSet};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::events::{
    BoxId, Imported, ImportedState, MailEvent, Posted, PushEnd, PushOutcome, Sender, To,
    Transition, Unreadable,
};
use crate::log::{ObjectId, Position};
use crate::mailbox::{MailboxName, MessageId, MessageState, TakenBy};

mod check;

/// Why an event cannot apply: it names something the State does not hold. Prepare never
/// makes such an event; a log that holds one is damaged.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ApplyError {
    #[error("the event names a box the State does not hold: {0:?}")]
    UnknownBox(BoxId),
    #[error("the event names a message the State does not hold: {0}")]
    UnknownMessage(MessageId),
    #[error("a box with this id is already held: {0:?}")]
    BoxHeld(BoxId),
    #[error("a message with this id is already held: {0}")]
    MessageHeld(MessageId),
    #[error("a box is already named {0}")]
    NameHeld(MailboxName),
    #[error("message {message} is not in the state the event leaves: it holds {held}")]
    WrongState { message: MessageId, held: String },
}

/// The state a message is stored in. A set-aside message is no state a read counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
enum Stored {
    New,
    Read,
    Processed,
    Quarantined,
}

impl Stored {
    fn of(state: MessageState) -> Option<Stored> {
        match state {
            MessageState::New => Some(Stored::New),
            MessageState::Read => Some(Stored::Read),
            MessageState::Processed => Some(Stored::Processed),
            MessageState::Superseded => None,
        }
    }
}

/// Why and by whom a message was set aside.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct SetAside {
    pub by: String,
    pub reason: String,
    pub at: Option<Timestamp>,
}

/// One change in a message's own history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Step {
    pub ordinal: u32,
    /// The member that carries this step. Imported steps share their import's position.
    pub position: Position,
    pub from: Option<MessageState>,
    pub to: To,
    pub by_box: Option<String>,
    pub notes: Option<String>,
    pub reason: Option<String>,
    pub session: Option<String>,
    pub at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
struct Row {
    posted: Posted,
    /// Where the message sits among the messages in the order they were filed.
    seq: u64,
    state: Stored,
    taken_by: Option<TakenBy>,
    notes: Option<String>,
    set_aside: Option<SetAside>,
    history: Vec<Step>,
}

/// How many messages a box holds in each state. A set-aside message is none of them.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
pub struct Counts {
    pub new: usize,
    pub read: usize,
    pub processed: usize,
    pub superseded: usize,
    pub quarantined: usize,
    /// Stored rows the import could not read as messages, kept whole.
    pub unreadable: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
struct BoxRow {
    name: MailboxName,
    owner: ObjectId,
    counts: Counts,
}

/// Where a push stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PushRow {
    pub first_due: Timestamp,
    pub attempts: u32,
    pub last: Option<PushOutcome>,
    pub due: Option<Timestamp>,
    pub ended: Option<(PushEnd, Timestamp)>,
}

/// **The mail State.** Boxes with their counts, messages by id, what each box still owes
/// by order, who replaced whom, the outbox with its due index, and each message's history.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct State {
    boxes: BTreeMap<BoxId, BoxRow>,
    names: BTreeMap<MailboxName, BoxId>,
    messages: BTreeMap<MessageId, Row>,
    /// Per box: the messages a delivery hands over or holds, `new` (not superseded) and
    /// `read`, oldest first by the instant the sender declared, filing order breaking a tie.
    unprocessed: BTreeMap<BoxId, BTreeSet<(Timestamp, u64, MessageId)>>,
    /// Per box: the `new` messages that are not superseded, in the same order.
    waiting: BTreeMap<BoxId, BTreeSet<(Timestamp, u64, MessageId)>>,
    /// Per box: the messages that were set aside.
    quarantined: BTreeMap<BoxId, BTreeSet<MessageId>>,
    by_sender: BTreeMap<ObjectId, BTreeSet<MessageId>>,
    by_app: BTreeMap<crate::app::AppId, BTreeSet<MessageId>>,
    by_jojobot: BTreeSet<MessageId>,
    /// The messages that answer a message.
    children: BTreeMap<MessageId, BTreeSet<MessageId>>,
    /// An original, and the message that replaced it.
    replaced_by: BTreeMap<MessageId, MessageId>,
    /// Rows the import could not read, by card id.
    unreadable: BTreeMap<MessageId, Unreadable>,
    outbox: BTreeMap<MessageId, PushRow>,
    due: BTreeSet<(Timestamp, MessageId)>,
    imported: bool,
    /// The boxes in the order they were opened.
    box_order: Vec<BoxId>,
    next_seq: u64,
}

/// What a message is, for counting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Class {
    New,
    Superseded,
    Read,
    Processed,
    Quarantined,
}

impl State {
    /// **The interpreter.** Structural only. Without a log, history uses position zero.
    pub fn apply(&mut self, event: &MailEvent) -> Result<(), ApplyError> {
        self.apply_in_run(event, None, Position(0))
    }

    /// The interpreter, for an event whose envelope names the run that wrote it: the run
    /// and physical log position are kept on each history step it carries.
    pub fn apply_in_run(
        &mut self,
        event: &MailEvent,
        run: Option<&str>,
        position: Position,
    ) -> Result<(), ApplyError> {
        match event {
            MailEvent::MailboxCreated {
                box_id,
                name,
                owner,
            } => {
                if self.boxes.contains_key(box_id) {
                    return Err(ApplyError::BoxHeld(box_id.clone()));
                }
                if self.names.contains_key(name) {
                    return Err(ApplyError::NameHeld(name.clone()));
                }
                self.names.insert(name.clone(), box_id.clone());
                self.box_order.push(box_id.clone());
                self.boxes.insert(
                    box_id.clone(),
                    BoxRow {
                        name: name.clone(),
                        owner: owner.clone(),
                        counts: Counts::default(),
                    },
                );
            }
            MailEvent::MailboxRepointed {
                box_id,
                to_owner,
                name_after,
                ..
            } => {
                let row = self
                    .boxes
                    .get_mut(box_id)
                    .ok_or_else(|| ApplyError::UnknownBox(box_id.clone()))?;
                self.names.remove(&row.name);
                row.name = name_after.clone();
                row.owner = to_owner.clone();
                self.names.insert(name_after.clone(), box_id.clone());
            }
            MailEvent::MessagePosted(posted) => {
                self.take_in(posted, Stored::New, None, None, None, Vec::new())?
            }
            MailEvent::MessageTransitioned(transition) => {
                self.transition(transition, run, position)?
            }
            MailEvent::PushQueued { message, due_at } => {
                self.held(message)?;
                self.outbox.insert(
                    message.clone(),
                    PushRow {
                        first_due: *due_at,
                        attempts: 0,
                        last: None,
                        due: Some(*due_at),
                        ended: None,
                    },
                );
                self.due.insert((*due_at, message.clone()));
            }
            MailEvent::PushAttempted {
                message,
                attempt,
                outcome,
                next_due,
                ..
            } => {
                let row = self
                    .outbox
                    .get_mut(message)
                    .ok_or_else(|| ApplyError::UnknownMessage(message.clone()))?;
                if let Some(was) = row.due.take() {
                    self.due.remove(&(was, message.clone()));
                }
                row.attempts = *attempt;
                row.last = Some(*outcome);
                row.due = *next_due;
                if let Some(next) = next_due {
                    self.due.insert((*next, message.clone()));
                }
            }
            MailEvent::PushFinished {
                message,
                outcome,
                at,
            } => {
                let row = self
                    .outbox
                    .get_mut(message)
                    .ok_or_else(|| ApplyError::UnknownMessage(message.clone()))?;
                if let Some(was) = row.due.take() {
                    self.due.remove(&(was, message.clone()));
                }
                row.ended = Some((*outcome, *at));
            }
            MailEvent::MessageImported(imported) => self.import(imported, position)?,
            MailEvent::UnreadableImported(card) => {
                if self.holds(&card.card) {
                    return Err(ApplyError::MessageHeld(card.card.clone()));
                }
                if let Some(box_id) = &card.box_id {
                    let row = self
                        .boxes
                        .get_mut(box_id)
                        .ok_or_else(|| ApplyError::UnknownBox(box_id.clone()))?;
                    row.counts.unreadable += 1;
                }
                self.unreadable.insert(card.card.clone(), (**card).clone());
            }
            MailEvent::MailImportCompleted => self.imported = true,
        }
        Ok(())
    }

    /// The State after `events`, from nothing.
    pub fn replay<'a>(events: impl IntoIterator<Item = &'a MailEvent>) -> Result<Self, ApplyError> {
        let mut state = Self::default();
        for event in events {
            state.apply(event)?;
        }
        Ok(state)
    }

    fn held(&self, message: &MessageId) -> Result<&Row, ApplyError> {
        self.messages
            .get(message)
            .ok_or_else(|| ApplyError::UnknownMessage(message.clone()))
    }

    /// Hold a message, in the state it arrives in, and link what it replaces and answers.
    fn take_in(
        &mut self,
        posted: &Posted,
        state: Stored,
        taken_by: Option<TakenBy>,
        notes: Option<String>,
        set_aside: Option<SetAside>,
        history: Vec<Step>,
    ) -> Result<(), ApplyError> {
        if !self.boxes.contains_key(&posted.box_id) {
            return Err(ApplyError::UnknownBox(posted.box_id.clone()));
        }
        if self.messages.contains_key(&posted.message) {
            return Err(ApplyError::MessageHeld(posted.message.clone()));
        }
        let seq = self.next_seq;
        self.next_seq += 1;
        self.messages.insert(
            posted.message.clone(),
            Row {
                posted: posted.clone(),
                seq,
                state,
                taken_by,
                notes,
                set_aside,
                history,
            },
        );
        match &posted.sender {
            Sender::Object(id) => self.by_sender.entry(id.clone()).or_default(),
            Sender::App(id) => self.by_app.entry(id.clone()).or_default(),
            Sender::Jojobot => &mut self.by_jojobot,
        }
        .insert(posted.message.clone());
        if let Some(parent) = &posted.in_reply_to {
            self.children
                .entry(parent.clone())
                .or_default()
                .insert(posted.message.clone());
        }
        self.contribute(&posted.message);
        if let Some(original) = &posted.supersedes {
            let held = self.messages.contains_key(original);
            if held {
                self.retract(original);
            }
            self.replaced_by
                .insert(original.clone(), posted.message.clone());
            if held {
                self.contribute(original);
            }
        }
        Ok(())
    }

    fn import(&mut self, imported: &Imported, position: Position) -> Result<(), ApplyError> {
        let (state, set_aside) = match &imported.state {
            ImportedState::New => (Stored::New, None),
            ImportedState::Read => (Stored::Read, None),
            ImportedState::Processed => (Stored::Processed, None),
            ImportedState::Quarantined { by, reason, at } => (
                Stored::Quarantined,
                Some(SetAside {
                    by: by.clone(),
                    reason: reason.clone(),
                    at: *at,
                }),
            ),
        };
        let history = imported
            .history
            .iter()
            .map(|step| Step {
                ordinal: step.ordinal,
                position,
                from: step.from,
                to: step.to,
                by_box: step.by_box.clone(),
                notes: step.notes.clone(),
                reason: step.reason.clone(),
                session: step.session.clone(),
                at: step.at,
            })
            .collect();
        self.take_in(
            &imported.posted,
            state,
            imported.taken_by,
            imported.notes.clone(),
            set_aside,
            history,
        )
    }

    fn transition(
        &mut self,
        t: &Transition,
        run: Option<&str>,
        position: Position,
    ) -> Result<(), ApplyError> {
        let row = self.held(&t.message)?;
        let expected = Stored::of(t.from).ok_or_else(|| ApplyError::WrongState {
            message: t.message.clone(),
            held: "a state no message is stored in".to_string(),
        })?;
        if row.state != expected {
            return Err(ApplyError::WrongState {
                message: t.message.clone(),
                held: format!("{:?}", row.state),
            });
        }
        // Setting a replacement aside gives its original back, so the original moves too.
        let replaces = match t.to {
            To::Quarantined => row.posted.supersedes.clone(),
            _ => None,
        }
        .filter(|original| self.messages.contains_key(original));
        self.retract(&t.message);
        if let Some(original) = &replaces {
            self.retract(original);
        }
        let by_label = t.by_box.as_ref().map(|held| self.box_label(held));
        let row = self.messages.get_mut(&t.message).expect("held above");
        match t.to {
            To::Read => {
                row.state = Stored::Read;
                row.taken_by = t.taker;
            }
            To::Processed => {
                row.state = Stored::Processed;
                row.notes = t.notes.clone();
            }
            To::Quarantined => {
                row.state = Stored::Quarantined;
                row.set_aside = Some(SetAside {
                    by: by_label.clone().unwrap_or_default(),
                    reason: t.reason.clone().unwrap_or_default(),
                    at: Some(t.at),
                });
            }
        }
        let ordinal = row
            .history
            .iter()
            .map(|step| step.ordinal)
            .max()
            .unwrap_or(0)
            + 1;
        row.history.push(Step {
            ordinal,
            position,
            from: Some(t.from),
            to: t.to,
            by_box: by_label,
            notes: t.notes.clone(),
            reason: t.reason.clone(),
            session: run.map(str::to_string),
            at: t.at,
        });
        self.contribute(&t.message);
        if let Some(original) = &replaces {
            self.contribute(original);
        }
        Ok(())
    }

    /// How a box is named in a history: by its name, as the stored steps name it.
    fn box_label(&self, id: &BoxId) -> String {
        self.boxes
            .get(id)
            .map_or_else(|| id.0.clone(), |row| row.name.as_str().to_string())
    }

    /// What a message counts as now.
    fn class(&self, message: &MessageId) -> Option<Class> {
        let row = self.messages.get(message)?;
        Some(match row.state {
            Stored::Read => Class::Read,
            Stored::Processed => Class::Processed,
            Stored::Quarantined => Class::Quarantined,
            Stored::New => {
                let replaced = self.replaced_by.get(message).is_some_and(|replacement| {
                    self.messages
                        .get(replacement)
                        .is_some_and(|row| row.state != Stored::Quarantined)
                });
                if replaced {
                    Class::Superseded
                } else {
                    Class::New
                }
            }
        })
    }

    /// Take a message out of every count and set its class put it in. Called before a
    /// change that can move its class, and paired with [`Self::contribute`] after.
    fn retract(&mut self, message: &MessageId) {
        let Some(class) = self.class(message) else {
            return;
        };
        let row = &self.messages[message];
        let box_id = row.posted.box_id.clone();
        let key = (row.posted.sent_at, row.seq, message.clone());
        let counts = &mut self.boxes.get_mut(&box_id).expect("a held box").counts;
        match class {
            Class::New => {
                counts.new -= 1;
                remove(&mut self.unprocessed, &box_id, &key);
                remove(&mut self.waiting, &box_id, &key);
            }
            Class::Superseded => counts.superseded -= 1,
            Class::Read => {
                counts.read -= 1;
                remove(&mut self.unprocessed, &box_id, &key);
            }
            Class::Processed => counts.processed -= 1,
            Class::Quarantined => {
                counts.quarantined -= 1;
                if let Some(set) = self.quarantined.get_mut(&box_id) {
                    set.remove(message);
                }
            }
        }
    }

    /// Put a message into the counts and sets its class says.
    fn contribute(&mut self, message: &MessageId) {
        let Some(class) = self.class(message) else {
            return;
        };
        let row = &self.messages[message];
        let box_id = row.posted.box_id.clone();
        let key = (row.posted.sent_at, row.seq, message.clone());
        let counts = &mut self.boxes.get_mut(&box_id).expect("a held box").counts;
        match class {
            Class::New => {
                counts.new += 1;
                self.unprocessed
                    .entry(box_id.clone())
                    .or_default()
                    .insert(key.clone());
                self.waiting.entry(box_id).or_default().insert(key);
            }
            Class::Superseded => counts.superseded += 1,
            Class::Read => {
                counts.read += 1;
                self.unprocessed.entry(box_id).or_default().insert(key);
            }
            Class::Processed => counts.processed += 1,
            Class::Quarantined => {
                counts.quarantined += 1;
                self.quarantined
                    .entry(box_id)
                    .or_default()
                    .insert(message.clone());
            }
        }
    }

    // ── reads ──────────────────────────────────────────────────────────────────────

    /// Mail activity advances a stated clock; wall-clock push scheduling does not.
    pub fn newest_stamp_from(&self, day: jiff::civil::Date) -> Option<Timestamp> {
        self.messages
            .values()
            .flat_map(|row| {
                std::iter::once(row.posted.sent_at).chain(row.history.iter().map(|step| step.at))
            })
            .filter(|at| at.to_zoned(jiff::tz::TimeZone::UTC).date() >= day)
            .max()
    }

    /// The box wearing this name.
    pub fn box_named(&self, name: &MailboxName) -> Option<&BoxId> {
        self.names.get(name)
    }

    /// A box's name and owner.
    pub fn box_of(&self, id: &BoxId) -> Option<(&MailboxName, &ObjectId)> {
        self.boxes.get(id).map(|row| (&row.name, &row.owner))
    }

    /// Every box, by id.
    pub fn boxes(&self) -> impl Iterator<Item = (&BoxId, &MailboxName, &ObjectId, Counts)> {
        self.box_order.iter().filter_map(|id| {
            let row = self.boxes.get(id)?;
            Some((id, &row.name, &row.owner, row.counts))
        })
    }

    /// Every message that was not set aside, by the instant its sender declared, the order
    /// the messages were filed in breaking a tie.
    pub fn filed_in_order(&self) -> Vec<&MessageId> {
        let mut held: Vec<(&MessageId, &Row)> = self
            .messages
            .iter()
            .filter(|(_, row)| row.state != Stored::Quarantined)
            .collect();
        held.sort_by_key(|(_, row)| (row.posted.sent_at, row.seq));
        held.into_iter().map(|(id, _)| id).collect()
    }

    /// Every message that holds a history, by id.
    pub fn with_history(&self) -> impl Iterator<Item = &MessageId> {
        self.messages
            .iter()
            .filter(|(_, row)| !row.history.is_empty())
            .map(|(id, _)| id)
    }

    /// What a box holds in each state.
    pub fn counts(&self, id: &BoxId) -> Option<Counts> {
        self.boxes.get(id).map(|row| row.counts)
    }

    /// When the oldest message still waiting in the box was sent.
    pub fn oldest_new(&self, id: &BoxId) -> Option<Timestamp> {
        self.waiting.get(id)?.iter().next().map(|(at, ..)| *at)
    }

    /// The messages a box owes, oldest first by the instant the sender declared, filing
    /// order breaking a tie: `new` (not superseded) and `read` together.
    pub fn unprocessed(&self, id: &BoxId) -> impl Iterator<Item = &MessageId> {
        self.unprocessed
            .get(id)
            .into_iter()
            .flat_map(|set| set.iter().map(|(_, _, message)| message))
    }

    /// The messages of the box that were set aside.
    pub fn set_aside_in(&self, id: &BoxId) -> impl Iterator<Item = &MessageId> {
        self.quarantined.get(id).into_iter().flatten()
    }

    /// The unreadable rows of a box, by card id.
    pub fn unreadable_in(&self, id: &BoxId) -> impl Iterator<Item = &Unreadable> {
        let id = id.clone();
        self.unreadable
            .values()
            .filter(move |card| card.box_id.as_ref() == Some(&id))
    }

    /// Every unreadable row, placed in a box or not.
    pub fn unreadable(&self) -> impl Iterator<Item = &Unreadable> {
        self.unreadable.values()
    }

    /// **Whether a row of this id was ever held**: a message that reads, one set aside, or one
    /// held as unreadable. An id no row held answers no.
    pub fn holds(&self, message: &MessageId) -> bool {
        self.messages.contains_key(message) || self.unreadable.contains_key(message)
    }

    /// What was posted for a message.
    pub fn posted(&self, message: &MessageId) -> Option<&Posted> {
        self.messages.get(message).map(|row| &row.posted)
    }

    /// The state a message is served in: `superseded` while its replacement stands.
    pub fn served_state(&self, message: &MessageId) -> Option<MessageState> {
        Some(match self.class(message)? {
            Class::New => MessageState::New,
            Class::Superseded => MessageState::Superseded,
            Class::Read => MessageState::Read,
            Class::Processed => MessageState::Processed,
            // A message set aside has no served state: it is reported apart.
            Class::Quarantined => return None,
        })
    }

    /// Why and by whom a message was set aside, when it was.
    pub fn set_aside(&self, message: &MessageId) -> Option<&SetAside> {
        self.messages.get(message)?.set_aside.as_ref()
    }

    /// How a message left `new`, when it has.
    pub fn taken_by(&self, message: &MessageId) -> Option<TakenBy> {
        self.messages.get(message)?.taken_by
    }

    /// The outcome notes recorded when a message was processed.
    pub fn notes(&self, message: &MessageId) -> Option<&str> {
        self.messages.get(message)?.notes.as_deref()
    }

    /// The message that replaced this one, while it stands.
    pub fn replaced_by(&self, message: &MessageId) -> Option<&MessageId> {
        let replacement = self.replaced_by.get(message)?;
        (self.messages.get(replacement)?.state != Stored::Quarantined).then_some(replacement)
    }

    /// A message's own history, in the order it happened.
    pub fn history(&self, message: &MessageId) -> &[Step] {
        self.messages
            .get(message)
            .map(|row| row.history.as_slice())
            .unwrap_or(&[])
    }

    /// The messages a sender sent, by id.
    pub fn sent_by(&self, sender: &Sender) -> impl Iterator<Item = &MessageId> {
        match sender {
            Sender::Object(id) => self.by_sender.get(id),
            Sender::App(id) => self.by_app.get(id),
            Sender::Jojobot => Some(&self.by_jojobot),
        }
        .into_iter()
        .flatten()
    }

    /// The messages that answer a message.
    pub fn answers_to(&self, message: &MessageId) -> impl Iterator<Item = &MessageId> {
        self.children.get(message).into_iter().flatten()
    }

    /// The pushes owed on or before `now`, earliest first.
    pub fn due_pushes(&self, now: Timestamp) -> impl Iterator<Item = (&Timestamp, &MessageId)> {
        self.due
            .iter()
            .take_while(move |(at, _)| *at <= now)
            .map(|(at, message)| (at, message))
    }

    /// Where a message's push stands.
    pub fn push_of(&self, message: &MessageId) -> Option<&PushRow> {
        self.outbox.get(message)
    }

    /// Whether every stored message has been imported.
    pub fn import_completed(&self) -> bool {
        self.imported
    }
}

fn remove(
    sets: &mut BTreeMap<BoxId, BTreeSet<(Timestamp, u64, MessageId)>>,
    box_id: &BoxId,
    key: &(Timestamp, u64, MessageId),
) {
    if let Some(set) = sets.get_mut(box_id) {
        set.remove(key);
    }
}
