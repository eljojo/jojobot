//! **The mail the log holds.** Whose a message is, who sent it and what happened to it is kept;
//! everything else is worked out when it is asked for: a box is the mail of its owner, and its
//! counts are a look at that mail.

use std::collections::BTreeSet;

use jiff::Timestamp;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::events::*;
use crate::log::ObjectId;
use crate::log::shared_map::SharedMap;
use crate::mailbox::{MessageId, MessageState, TakenBy};

/// Why an event cannot apply. No act makes such an event, so a log that holds one is damaged.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ApplyError {
    #[error("the event names a message the State does not hold: {0}")]
    UnknownMessage(MessageId),
    #[error("a message with this id is already held: {0}")]
    MessageHeld(MessageId),
    #[error("message {message} is not in the state the event leaves: it holds {held:?}")]
    WrongState {
        message: MessageId,
        held: Option<To>,
    },
}

/// A message and what happened to it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Letter {
    pub posted: Posted,
    /// Where it went last, or nowhere yet.
    went: Option<To>,
    pub taken_by: Option<TakenBy>,
    pub notes: Option<String>,
    /// Why it was set aside, while it is.
    pub aside: Option<String>,
    pub steps: Vec<Step>,
    pub push: Option<Push>,
}

/// Where a push stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Push {
    pub first_due: Timestamp,
    pub attempts: u32,
    pub last: Option<PushOutcome>,
    pub due: Option<Timestamp>,
    pub ended: Option<(PushEnd, Timestamp)>,
}

/// A message's place among others: by the moment it was sent, then as it was filed.
type Place = (Timestamp, u64, MessageId);

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct State {
    pub(in crate::log) letters: SharedMap<MessageId, Letter>,
    to: SharedMap<ObjectId, BTreeSet<Place>>,
    from: SharedMap<String, BTreeSet<Place>>,
    replaced_by: SharedMap<MessageId, MessageId>,
    due: BTreeSet<(Timestamp, MessageId)>,
    unreadable: SharedMap<MessageId, Unreadable>,
    /// Whose each box was, for the rows that name one.
    boxes: SharedMap<String, ObjectId>,
    imported: bool,
}

impl State {
    /// Keep what one event says. It is refused when it does not fit what is held, and then the
    /// State is as it was.
    pub fn apply_in_run(&mut self, event: &MailEvent, run: Option<&str>) -> Result<(), ApplyError> {
        match event {
            MailEvent::MessagePosted(posted) => self.file(posted.as_ref().clone().into())?,
            MailEvent::MessageTransitioned(change) => self.change(change, run)?,
            MailEvent::PushQueued { message, due_at } => {
                let push = Push {
                    first_due: *due_at,
                    attempts: 0,
                    last: None,
                    due: None,
                    ended: None,
                };
                self.letter_mut(message)?.push = Some(push);
                self.owe(message, Some(*due_at))?;
            }
            MailEvent::PushAttempted {
                message,
                attempt,
                outcome,
                next_due,
                ..
            } => {
                self.owe(message, *next_due)?;
                let push = self
                    .letter_mut(message)?
                    .push
                    .as_mut()
                    .expect("it was owed");
                (push.attempts, push.last) = (*attempt, Some(*outcome));
            }
            MailEvent::PushFinished {
                message,
                outcome,
                at,
            } => {
                self.owe(message, None)?;
                self.letter_mut(message)?
                    .push
                    .as_mut()
                    .expect("it was owed")
                    .ended = Some((*outcome, *at));
            }
            MailEvent::MailboxCreated { box_id, owner } => {
                self.boxes.insert(box_id.clone(), owner.clone());
            }
            MailEvent::MailboxRepointed {
                from_owner,
                to_owner,
            } => {
                let moved = self.to.remove(from_owner).unwrap_or_default();
                for (.., id) in &moved {
                    self.letter_mut(id)?.posted.recipient = to_owner.clone();
                }
                self.to.entry(to_owner.clone()).or_default().extend(moved);
                for (_, owner) in self
                    .boxes
                    .iter_mut()
                    .filter(|(_, owner)| *owner == from_owner)
                {
                    *owner = to_owner.clone();
                }
            }
            MailEvent::MessageImported(imported) => self.file(imported.as_ref().clone().into())?,
            MailEvent::UnreadableImported(row) => {
                self.unheld(&row.card)?;
                self.unreadable
                    .insert(row.card.clone(), row.as_ref().clone());
            }
            MailEvent::MailImportCompleted => self.imported = true,
        }
        Ok(())
    }

    fn unheld(&self, id: &MessageId) -> Result<(), ApplyError> {
        match self.holds(id) {
            true => Err(ApplyError::MessageHeld(id.clone())),
            false => Ok(()),
        }
    }

    fn letter_mut(&mut self, id: &MessageId) -> Result<&mut Letter, ApplyError> {
        self.letters
            .get_mut(id)
            .ok_or_else(|| ApplyError::UnknownMessage(id.clone()))
    }

    fn file(&mut self, letter: Letter) -> Result<(), ApplyError> {
        let posted = &letter.posted;
        self.unheld(&posted.message)?;
        let place = (
            posted.sent_at,
            self.letters.len() as u64,
            posted.message.clone(),
        );
        self.to
            .entry(posted.recipient.clone())
            .or_default()
            .insert(place.clone());
        self.from
            .entry(posted.sender.key())
            .or_default()
            .insert(place);
        if let Some(old) = &posted.supersedes {
            self.replaced_by.insert(old.clone(), posted.message.clone());
        }
        self.letters.insert(posted.message.clone(), letter);
        Ok(())
    }

    fn change(&mut self, change: &Transition, run: Option<&str>) -> Result<(), ApplyError> {
        let letter = self.letter_mut(&change.message)?;
        if letter.went != left(change.from) {
            return Err(ApplyError::WrongState {
                message: change.message.clone(),
                held: letter.went,
            });
        }
        letter.went = Some(change.to);
        match change.to {
            To::Read => letter.taken_by = change.taker,
            To::Processed => letter.notes = change.notes.clone(),
            To::Quarantined => letter.aside = Some(change.reason.clone().unwrap_or_default()),
        }
        letter.steps.push(Step {
            ordinal: None,
            from: Some(change.from),
            to: change.to,
            notes: change.notes.clone(),
            reason: change.reason.clone(),
            session: run.map(str::to_string),
            at: change.at,
        });
        Ok(())
    }

    /// Note when the push of a message is owed next.
    fn owe(&mut self, id: &MessageId, next: Option<Timestamp>) -> Result<(), ApplyError> {
        let push = self.letter_mut(id)?.push.as_mut();
        let was = push.ok_or_else(|| ApplyError::UnknownMessage(id.clone()))?;
        if let Some(was) = std::mem::replace(&mut was.due, next) {
            self.due.remove(&(was, id.clone()));
        }
        self.due.extend(next.map(|at| (at, id.clone())));
        Ok(())
    }

    // ── what is asked of it ─────────────────────────────────────────────────────────────────────

    pub fn letter(&self, id: &MessageId) -> Option<&Letter> {
        self.letters.get(id)
    }

    /// Whether any message, readable or not, ever wore this id.
    pub fn holds(&self, id: &MessageId) -> bool {
        self.letters.contains_key(id) || self.unreadable.contains_key(id)
    }

    pub fn unreadable(&self, id: &MessageId) -> Option<&Unreadable> {
        self.unreadable.get(id)
    }

    /// The rows of an owner's mail that could not be read.
    pub fn unreadable_of<'a>(
        &'a self,
        owner: &'a ObjectId,
    ) -> impl Iterator<Item = &'a Unreadable> {
        self.unreadable
            .values()
            .filter(move |row| self.box_of(row) == Some(owner))
    }

    fn box_of(&self, row: &Unreadable) -> Option<&ObjectId> {
        self.boxes.get(row.box_id.as_ref()?)
    }

    /// Every message that cannot be read, or was set aside.
    pub fn damaged(&self) -> impl Iterator<Item = &MessageId> {
        let aside = self
            .letters
            .values()
            .filter(|letter| letter.aside.is_some());
        self.unreadable
            .keys()
            .chain(aside.map(|letter| &letter.posted.message))
    }

    /// Whom a message was left for, readable or not.
    pub fn left_for(&self, id: &MessageId) -> Option<&ObjectId> {
        let letter = self.letter(id).map(|letter| &letter.posted.recipient);
        letter.or_else(|| self.box_of(self.unreadable(id)?))
    }

    /// The message that replaced this one, unless that one was set aside.
    pub fn replaced_by(&self, id: &MessageId) -> Option<&MessageId> {
        let by = self.replaced_by.get(id)?;
        (self.letter(by)?.went != Some(To::Quarantined)).then_some(by)
    }

    /// **The state a message is served in**, or none for one that was set aside. One replaced
    /// before anybody took it is superseded.
    pub fn state_of(&self, letter: &Letter) -> Option<MessageState> {
        match letter.went {
            None if self.replaced_by(&letter.posted.message).is_some() => {
                Some(MessageState::Superseded)
            }
            None => Some(MessageState::New),
            Some(To::Read) => Some(MessageState::Read),
            Some(To::Processed) => Some(MessageState::Processed),
            Some(To::Quarantined) => None,
        }
    }

    /// The mail of these owners, oldest first.
    pub fn to<'a>(&'a self, owners: impl IntoIterator<Item = &'a ObjectId>) -> Vec<&'a Letter> {
        self.placed(owners.into_iter().filter_map(|owner| self.to.get(owner)))
    }

    /// What these senders sent, oldest first.
    pub fn from<'a, 's>(
        &'a self,
        senders: impl IntoIterator<Item = &'s Sender>,
    ) -> Vec<&'a Letter> {
        self.placed(
            senders
                .into_iter()
                .filter_map(|sender| self.from.get(&sender.key())),
        )
    }

    /// Every message, oldest first.
    pub fn all(&self) -> Vec<&Letter> {
        self.placed(self.to.values())
    }

    fn placed<'a>(&'a self, of: impl Iterator<Item = &'a BTreeSet<Place>>) -> Vec<&'a Letter> {
        let mut places: Vec<_> = of.flatten().collect();
        places.sort();
        places.dedup();
        places
            .into_iter()
            .filter_map(|(.., id)| self.letter(id))
            .collect()
    }

    /// The messages whose push is owed by `now`, the longest owed first.
    pub fn due_pushes(&self, now: Timestamp) -> impl Iterator<Item = &(Timestamp, MessageId)> {
        self.due.iter().take_while(move |(at, _)| *at <= now)
    }

    pub fn import_completed(&self) -> bool {
        self.imported
    }

    /// The newest stamp on `day` or after it.
    pub fn newest_stamp_from(&self, day: jiff::civil::Date) -> Option<Timestamp> {
        let stamps = self.letters.values().flat_map(|letter| {
            std::iter::once(letter.posted.sent_at).chain(letter.steps.iter().map(|step| step.at))
        });
        stamps
            .filter(|at| at.to_zoned(jiff::tz::TimeZone::UTC).date() >= day)
            .max()
    }
}

/// Where a message in this state went last. None is stored as superseded.
fn left(state: MessageState) -> Option<To> {
    match state {
        MessageState::New | MessageState::Superseded => None,
        MessageState::Read => Some(To::Read),
        MessageState::Processed => Some(To::Processed),
    }
}

impl Sender {
    fn key(&self) -> String {
        match self {
            Sender::Object(id) => id.0.clone(),
            Sender::App(id) => format!("app/{id}"),
            Sender::Jojobot => "jojobot".into(),
        }
    }
}

impl From<Posted> for Letter {
    fn from(posted: Posted) -> Self {
        let (steps, push) = (Vec::new(), None);
        Letter {
            posted,
            went: None,
            taken_by: None,
            notes: None,
            aside: None,
            steps,
            push,
        }
    }
}

impl From<Imported> for Letter {
    fn from(imported: Imported) -> Self {
        let Imported {
            posted,
            state,
            taken_by,
            notes,
            history,
        } = imported;
        let (went, aside) = match state {
            ImportedState::New => (None, None),
            ImportedState::Read => (Some(To::Read), None),
            ImportedState::Processed => (Some(To::Processed), None),
            ImportedState::Quarantined { reason, .. } => (Some(To::Quarantined), Some(reason)),
        };
        Letter {
            went,
            taken_by,
            notes,
            aside,
            steps: history,
            ..posted.into()
        }
    }
}
