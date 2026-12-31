//! **What each act on mail decides**, over one look at everything. Whoever answers for a bot has
//! its mail: there is no box to open, to name or to find missing, and a bot folded into another
//! leaves its mail to that one. Who may read mail goes by the kind of the one it was left for, so
//! a fold between two kinds moves none.

use std::collections::BTreeMap;

use jiff::Timestamp;

use super::events::*;
use super::state::{Letter, State};
use crate::log::ObjectId;
use crate::log::claims::{State as Claims, Written};
use crate::log::command;
use crate::log::projection::Memory;
use crate::mailbox::visibility::{MailReader, MessageVisibility};
use crate::mailbox::{
    Delivered, Delivery, Mailbox, Message, MessageEvent, MessageEventKind, MessageId, MessageState,
    NewMessage, Quarantined, TakenBy, box_name, no_message_to_keep, no_reader, no_such_message,
    normalize_body, normalize_notes, normalize_subject, private_mail, refuse_quarantine_of,
    validate_body, validate_message_id, validate_notes, validate_sender, validate_subject,
};
use crate::memory::{EntityId, EntityKind, MemoryError, Shown, decline, mention};
use crate::push::Policy;

pub type Decided<T> = Result<command::Prepared<MailEvent, T>, MemoryError>;

/// Mail beside the things it names, at one moment.
#[derive(Clone, Copy)]
pub struct Post<'a> {
    pub mail: &'a State,
    pub claims: &'a Claims,
}

impl<'a> From<&'a Memory> for Post<'a> {
    fn from(view: &'a Memory) -> Self {
        Post {
            mail: &view.mail,
            claims: &view.claims,
        }
    }
}

/// What a post made, besides the message.
#[derive(Debug, Clone, PartialEq)]
pub struct Posting {
    pub posted: Message,
    /// The message the post answered, when it stood in the poster's own mail and is closed now.
    pub answered: Option<MessageId>,
    /// The message the post answered, when it cannot be closed, and whether that was decided.
    pub not_closed: Option<(MessageId, NotClosed)>,
    /// What the post closed and what it took delivery of.
    pub changes: Vec<Transition>,
    /// The poster's own waiting mail.
    pub delivery: Option<Delivery>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotClosed {
    Unreadable,
    SetAside,
}

/// Who a caller names, and whose mail that is.
impl<'a> Post<'a> {
    /// **Whose mail a name stands for**: a bot's, or a person's.
    pub fn owner(&self, name: &EntityId) -> Option<&'a ObjectId> {
        let owner = self.claims.resolve(name.as_str())?;
        let kind = self.kind_of(owner);
        matches!(kind, Some(EntityKind::BOT | EntityKind::PERSON)).then_some(owner)
    }

    /// **A bot's box as it stands now**: a key names whoever its bot has become.
    pub fn bot(&self, name: &EntityId) -> Result<&'a ObjectId, MemoryError> {
        let owner = self.owner(name).filter(|one| self.is(one, EntityKind::BOT));
        owner.ok_or_else(|| no_reader(name))
    }

    fn whose(&self, name: &EntityId) -> Result<&'a ObjectId, MemoryError> {
        self.owner(name).ok_or_else(|| no_reader(name))
    }

    /// Whether any mail was ever left for this one.
    pub fn has_mail(&self, name: &EntityId) -> bool {
        self.owner(name)
            .is_some_and(|owner| !self.mail_of(owner).is_empty())
    }

    /// **Whether the name `to` would give what `from` was left other readers.** A bot that
    /// becomes a person counts with mail or without: its run would hold a person's box.
    pub fn changes_readers(&self, from: &EntityId, to: &EntityId) -> bool {
        let now = self.claims.canonical_handle(from.as_str());
        let persons = Some(EntityKind::PERSON);
        now.is_some_and(|now| {
            let made = now.kind() == Some(EntityKind::BOT) && to.kind() == persons;
            now.kind() != to.kind() && (made || self.keeps_anything(&now))
        })
    }

    /// Whether anything is kept for this one, readable or not, of whatever kind it is now.
    fn keeps_anything(&self, name: &EntityId) -> bool {
        self.claims.wearer_of(name.as_str()).is_some_and(|object| {
            let unread = |one| self.mail.unreadable_of(one).next().is_some();
            !self.mail_of(object).is_empty() || self.all_of(object).any(unread)
        })
    }

    /// **Who has the mail that was left for this one**: the one it was folded into when that is
    /// of the same kind, and itself otherwise.
    fn keeper<'l>(&'l self, left_for: &'l ObjectId) -> &'l ObjectId {
        let survivor = self.claims.survivor(left_for);
        let same = self.kind_of(survivor) == self.kind_of(left_for);
        if same { survivor } else { left_for }
    }

    fn all_of(&self, owner: &'a ObjectId) -> impl Iterator<Item = &'a ObjectId> {
        let folded = self.claims.folded_into(owner);
        std::iter::once(owner).chain(folded.filter(move |one| self.keeper(one) == owner))
    }

    fn owner_of<'l>(&'l self, letter: &'l Letter) -> &'l ObjectId {
        self.keeper(&letter.posted.recipient)
    }

    fn kind_of(&self, owner: &ObjectId) -> Option<EntityKind> {
        // A folded bot has no handle of its own once the one that stays takes it. Its own record
        // says its kind, and `State::object` would answer with the one that stays.
        let recorded = || EntityKind::from_token(&self.claims.objects.get(owner)?.kind.0);
        let worn = self.claims.own_handle(owner);
        worn.map_or_else(recorded, |handle| handle.kind())
    }

    fn is(&self, owner: &ObjectId, kind: EntityKind) -> bool {
        self.kind_of(owner) == Some(kind)
    }

    /// The handle an owner or a sender of mail wears now, or the one that has its mail.
    fn worn(&self, one: &ObjectId) -> EntityId {
        let own = |one| self.claims.own_handle(one);
        own(one)
            .or_else(|| own(self.keeper(one)))
            .unwrap_or_else(|| EntityId(one.0.clone()))
    }

    /// The name an answer gives to an owner's mail.
    fn name_of(&self, owner: &ObjectId) -> String {
        box_name(&self.worn(owner))
    }

    /// A bot keeps the name it holds itself: a fold leaves what it sent under its own.
    pub fn sender_name(&self, sender: &Sender) -> String {
        match sender {
            Sender::Object(id) => self.worn(id).to_string(),
            Sender::App(id) => format!("app/{id}"),
            Sender::Jojobot => "jojobot".into(),
        }
    }

    /// Who has a letter's sender now: a merged bot's mail belongs to the bot that stays.
    fn author(&self, letter: &Letter) -> Sender {
        match &letter.posted.sender {
            Sender::Object(id) => Sender::Object(self.keeper(id).clone()),
            other => other.clone(),
        }
    }

    /// What a reader may see of a letter, by whose mail it is and who has its sender.
    pub fn seen_by(&self, reader: &MailReader, letter: &Letter) -> MessageVisibility {
        reader.sees(
            &self.box_of(letter),
            &self.sender_name(&self.author(letter)),
        )
    }

    /// Whose box a letter is in now.
    pub fn box_of(&self, letter: &Letter) -> EntityId {
        self.worn(self.owner_of(letter))
    }

    /// The one a name stands for as a sender, which no fold follows.
    pub fn sender(&self, name: &str) -> Option<Sender> {
        let name = name.trim();
        let app = || {
            Some(Sender::App(
                crate::app::AppId::parse(name.strip_prefix("app/")?).ok()?,
            ))
        };
        let object = self.claims.wearer_of(name).cloned().map(Sender::Object);
        object
            .or_else(app)
            .or_else(|| (name == "jojobot").then_some(Sender::Jojobot))
    }
}

/// What a reader is served.
impl<'a> Post<'a> {
    /// A message as it is served, or none for one that was set aside.
    pub fn message(&self, letter: &Letter) -> Option<Message> {
        let Posted {
            message,
            subject,
            body,
            in_reply_to,
            supersedes,
            sent_at,
            ..
        } = &letter.posted;
        let shown = |text: &String| self.shown(text);
        Some(Message {
            id: message.clone(),
            to: self.worn(self.owner_of(letter)),
            body: shown(body),
            subject: subject.as_ref().map(shown),
            sender: self.sender_name(&letter.posted.sender),
            sent_at: *sent_at,
            state: self.mail.state_of(letter)?,
            notes: letter.notes.as_ref().map(shown),
            in_reply_to: in_reply_to.clone(),
            supersedes: supersedes.clone(),
            superseded_by: self.mail.replaced_by(message).cloned(),
            taken_by: letter.taken_by,
            sender_mail_waiting_at_send: letter.posted.sender_mail_waiting_at_send,
            posted_by_session: letter.posted.posted_by_session.clone(),
        })
    }

    /// An owner's mail, oldest first.
    pub fn mail_of(&self, owner: &'a ObjectId) -> Vec<&'a Letter> {
        self.mail.to(self.all_of(owner))
    }

    /// Everybody who has mail of their own: each bot, and anybody else once something was left.
    pub fn owners(&self) -> Vec<&'a ObjectId> {
        let named = self.claims.listed(None);
        let theirs = named.into_iter().filter_map(|thing| {
            let owner = self.claims.wearer_of(thing.id.as_str())?;
            let bot = thing.kind == EntityKind::BOT && thing.merged_into.is_none();
            let has = bot || self.keeper(owner) == owner && !self.mail_of(owner).is_empty();
            has.then_some(owner)
        });
        theirs.collect()
    }

    /// How much mail an owner has in each state, and what of it no read can show.
    pub fn count(&self, owner: &'a ObjectId) -> Mailbox {
        let (counts, mut quarantined) = self.mail.count(self.all_of(owner));
        quarantined.extend(
            self.all_of(owner)
                .flat_map(|owner| self.mail.unreadable_of(owner).map(|row| row.card.clone())),
        );
        Mailbox {
            owner: self.worn(owner),
            counts,
            quarantined,
        }
    }

    /// What this one sent that can be read, oldest first, each beside whose mail it is. A folded
    /// bot whose handle it took has no list of its own.
    pub fn sent_by(&self, sender: &str) -> Vec<(EntityId, &'a Letter)> {
        let readable = |letter: &&Letter| self.mail.state_of(letter).is_some();
        let sender = self.sender(sender);
        let folded = sender.iter().flat_map(|sender| match sender {
            Sender::Object(id) => (self.claims.folded_into(id))
                .filter(|one| self.keeper(one) == id && self.claims.own_handle(one).is_none())
                .collect(),
            _ => Vec::new(),
        });
        let nameless: Vec<_> = folded.cloned().map(Sender::Object).collect();
        self.mail
            .from(sender.iter().chain(&nameless))
            .into_iter()
            .filter(readable)
            .map(|letter| (self.worn(self.owner_of(letter)), letter))
            .collect()
    }

    /// Every message no read can show, by whose mail it is.
    pub fn damaged(&self) -> BTreeMap<EntityId, Vec<MessageId>> {
        let mut damaged = BTreeMap::<_, Vec<_>>::new();
        for id in self.mail.damaged() {
            if let Some(owner) = self.mail.left_for(id) {
                damaged
                    .entry(self.worn(self.keeper(owner)))
                    .or_default()
                    .push(id.clone());
            }
        }
        damaged
    }

    /// When the longest waiting of an owner's new messages was sent.
    pub fn oldest_new(&self, owner: &'a ObjectId) -> Option<Timestamp> {
        self.mail.oldest_new(self.all_of(owner))
    }

    /// **The message a caller names, for one who reads the whole box it is in.**
    pub fn named(&self, id: &MessageId) -> Result<&'a Letter, MemoryError> {
        let letter = self.kept(id)?;
        self.not_set_aside(letter, true)?;
        Ok(letter)
    }

    /// **The message a caller names**, set aside or not, or the refusal it is owed: one never
    /// readable is there and cannot be acted on, which is not "no such message".
    fn kept(&self, id: &MessageId) -> Result<&'a Letter, MemoryError> {
        validate_message_id(id)?;
        if let Some(row) = self.mail.unreadable(id) {
            let say = format!(
                "jojobot holds '{id}' and cannot read it as a message, so no verb acts on it, and \
                 sending this again will not help. Repairing it takes a person, and it is not \
                 something you can do from here: tell the operator. Until then treat whatever it \
                 was carrying as unhandled, and say so rather than reporting it delivered"
            );
            let refused = decline("Quarantined", id, say);
            return Err(refused
                .showing("why", Shown::Logged(row.why.clone()))
                .into());
        }
        self.mail.letter(id).ok_or_else(|| no_such_message(id))
    }

    /// **Refuse a message that was set aside.** Who decided it, and why, stay inside the box: only
    /// a caller who reads the whole of it is told.
    fn not_set_aside(&self, letter: &Letter, reads_the_box: bool) -> Result<(), MemoryError> {
        let Some(reason) = &letter.aside else {
            return Ok(());
        };
        let id = &letter.posted.message;
        let last = "That is a decision and not damage: sending this again will not help, and no \
                    call lifts it";
        if !reads_the_box {
            let say = format!("'{id}' was quarantined on purpose. {last}");
            return Err(decline("QuarantinedOnPurpose", id, say).into());
        }
        let (by, reason) = (self.name_of(self.owner_of(letter)), self.shown(reason));
        let say = format!("'{by}' quarantined '{id}' on purpose, saying \"{reason}\". {last}");
        let refused = decline("QuarantinedOnPurpose", id, say);
        let refused = refused.showing("quarantined_by", Shown::Word(by));
        Err(refused
            .showing("quarantine_reason", Shown::Word(reason))
            .into())
    }

    /// A message as it is served, or the refusal that one set aside is owed.
    pub fn asked_for(&self, letter: &Letter, reads_the_box: bool) -> Result<Message, MemoryError> {
        self.not_set_aside(letter, reads_the_box)?;
        Ok(self.served(letter))
    }

    fn served(&self, letter: &Letter) -> Message {
        self.message(letter)
            .expect("a message that is not set aside is served")
    }

    /// A stored text as a reader is served it: each mention as the handle its thing wears now.
    fn shown(&self, text: &str) -> String {
        mention::rendered(&self.claims.kind_set(), text, self.claims)
    }

    /// Every change of state a message went through, in order.
    pub fn history(&self, letter: &Letter) -> Vec<MessageEvent> {
        let mailbox = self.name_of(self.owner_of(letter));
        let mut ordinal = 0;
        let mut numbered = |stored: Option<u32>| {
            ordinal = stored.map_or(ordinal + 1, |stored| stored as usize);
            ordinal
        };
        let event = |step: &Step| MessageEvent {
            ordinal: numbered(step.ordinal),
            kind: match step.to {
                To::Read => MessageEventKind::Read,
                To::Processed => MessageEventKind::Processed,
                To::Quarantined => MessageEventKind::Quarantined,
            },
            at: step.at,
            by_session: step.session.clone(),
            by_box: mailbox.clone(),
            prior_state: step.from.unwrap_or(MessageState::New),
            notes: step.notes.clone(),
            reason: step.reason.clone(),
        };
        letter.steps.iter().map(event).collect()
    }

    /// Why a reply cannot close this message, when it cannot.
    fn not_closed(&self, answered: &MessageId) -> Option<(MessageId, NotClosed)> {
        let why = match self.mail.letter(answered) {
            None => NotClosed::Unreadable,
            Some(held) => held.aside.as_ref().map(|_| NotClosed::SetAside)?,
        };
        Some((answered.clone(), why))
    }
}

/// One change of one message, by name.
fn change(id: &MessageId, from: MessageState, to: To, at: Timestamp) -> Transition {
    Transition {
        message: id.clone(),
        from,
        to,
        taker: None,
        notes: None,
        reason: None,
        at,
    }
}

/// What writes.
impl<'a> Post<'a> {
    /// The stored form of a text a caller sent: each mention is a name that does not move.
    /// `beside` is the other text of the same write.
    fn stored(&self, text: &str, beside: Option<&str>) -> Result<String, MemoryError> {
        if let Some(told) = mention::forged_refusal(&[text]) {
            return Err(no_message_to_keep(told));
        }
        let (kinds, known) = (self.claims.kind_set(), Written(self.claims));
        mention::resolved_beside(&kinds, text, beside.as_slice(), &known)
            .map_err(|_| MemoryError::KindsNeverLoaded { attempted: None })
    }

    /// **Leave a message.** The same change closes what it answers and the sender's older words on
    /// the thread, owes a person their push, and takes delivery of the poster's own mail.
    pub fn post(
        &self,
        id: MessageId,
        new: &NewMessage,
        at: Timestamp,
        push_at: Option<Timestamp>,
        delivers: bool,
    ) -> Decided<Posting> {
        let to = self.whose(&new.to)?;
        self.claims.writable(to)?;
        validate_sender(&new.sender)?;
        validate_body(&new.body)?;
        validate_subject(new.subject.as_deref())?;
        let sender = self.sender(&new.sender).ok_or_else(|| {
            no_message_to_keep(format!(
                "the sender {:?} names no object or app",
                new.sender
            ))
        })?;
        let mine = self.bot(&EntityId(new.sender.trim().into())).ok();
        if let Some(answered) = &new.in_reply_to {
            validate_message_id(answered)?;
            if !self.mail.holds(answered) {
                return Err(no_such_message(answered));
            }
        }
        // A note to a person is told to its sender alone: to another it is no message.
        if let Some(answered) = &new.in_reply_to
            && let Some(held) = self.mail.letter(answered)
            && self.is(self.owner_of(held), EntityKind::PERSON)
            && self.author(held) != sender
        {
            return Err(no_such_message(answered));
        }
        new.supersedes
            .as_ref()
            .map(|old| self.replaces(old, to, &sender))
            .transpose()?;

        let answers = new
            .in_reply_to
            .as_ref()
            .and_then(|answered| self.mail.letter(answered));
        let body = normalize_body(&new.body);
        let subject = normalize_subject(new.subject.as_deref());
        let posted = Posted {
            message: id.clone(),
            sender,
            recipient: to.clone(),
            subject: subject
                .as_deref()
                .map(|text| self.stored(text, Some(&body)))
                .transpose()?,
            body: self.stored(&body, subject.as_deref())?,
            in_reply_to: new.in_reply_to.clone(),
            thread_root: answers.map_or_else(|| id.clone(), |held| held.posted.thread_root.clone()),
            supersedes: new.supersedes.clone(),
            sent_at: new.sent_at,
            sender_mail_waiting_at_send: mine.map(|mine| self.count(mine).counts.new),
            posted_by_session: new.posted_by_session.clone(),
        };
        let mine = mine.filter(|_| delivers);
        let mut changes = self.closed_by(&posted, answers, to, mine, at);
        let delivery = mine.filter(|mine| *mine != to).map(|mine| {
            let owed = self.owed(mine).into_iter().filter(|letter| {
                let id = &letter.posted.message;
                new.supersedes.as_ref() != Some(id)
                    && !changes.iter().any(|done| done.message == *id)
            });
            let (taken, messages) = self.taken(owed.collect(), TakenBy::Posting, at);
            changes.extend(taken);
            Delivery {
                to: self.worn(mine),
                messages,
            }
        });
        let own = answers.filter(|held| mine == Some(self.owner_of(held)));
        let own = own.map(|held| held.posted.message.clone());
        let answered = own.filter(|id| {
            changes
                .iter()
                .any(|done| done.message == *id && done.to == To::Processed)
        });
        // Another bot may name a message that it may not read, and learns nothing of it.
        let told = answers.is_none_or(|held| {
            mine == Some(self.owner_of(held)) || self.author(held) == posted.sender
        });
        let not_closed = new.in_reply_to.as_ref().filter(|_| told);
        let not_closed = not_closed.and_then(|answered| self.not_closed(answered));
        let owed = push_at.filter(|_| self.is(to, EntityKind::PERSON));
        let letter = Letter::from(posted.clone());
        let mut events = vec![MailEvent::MessagePosted(Box::new(posted))];
        events.extend(changes.iter().cloned().map(MailEvent::MessageTransitioned));
        events.extend(owed.map(|due_at| MailEvent::PushQueued {
            message: id,
            due_at,
        }));
        let posted = self.message(&letter).expect("a new message is served");
        Ok(command::Prepared {
            events,
            answer: Posting {
                posted,
                answered,
                not_closed,
                changes,
                delivery,
            },
        })
    }

    /// Whether a sender may replace this message with one to the same reader.
    fn replaces(&self, old: &MessageId, to: &ObjectId, sender: &Sender) -> Result<(), MemoryError> {
        let held = self.kept(old)?;
        // A merged bot's message is replaced by the bot that stays only while nobody has read it.
        let unread = self.mail.state_of(held) == Some(MessageState::New);
        let own = held.posted.sender == *sender || self.author(held) == *sender && unread;
        if own {
            self.not_set_aside(held, false)?;
        }
        let say = if !own {
            format!(
                "message '{old}' was sent by somebody else, and only a sender replaces their own \
                 message. To answer it, post a new message with in_reply_to naming it"
            )
        } else if self.owner_of(held) != to {
            let (sits_in, going) = (self.name_of(self.owner_of(held)), self.name_of(to));
            format!(
                "message '{old}' was sent to '{sits_in}' and this post goes to '{going}', and a \
                 message is replaced where it was sent. To replace it, post the new message to \
                 the same bot; to send something elsewhere, drop supersedes"
            )
        } else if let Some(by) = self.mail.replaced_by(old) {
            format!(
                "message '{old}' was already replaced by '{by}', and a second replacement would \
                 leave two. Replace '{by}' instead, which is the newest"
            )
        } else {
            return Ok(());
        };
        Err(decline("CannotSupersede", old, say).into())
    }

    /// **What a post closes**: the message it answers, when that is the poster's own mail, and the
    /// sender's older messages on the thread that were read. Only a person moves a person's mail.
    fn closed_by(
        &self,
        posted: &Posted,
        answers: Option<&'a Letter>,
        to: &'a ObjectId,
        mine: Option<&'a ObjectId>,
        at: Timestamp,
    ) -> Vec<Transition> {
        let Some(answered) = &posted.in_reply_to else {
            return Vec::new();
        };
        let close = |letter: &Letter, from, notes| {
            let closed = change(&letter.posted.message, from, To::Processed, at);
            Transition {
                notes: Some(notes),
                ..closed
            }
        };
        let open = |state: &MessageState| matches!(state, MessageState::New | MessageState::Read);
        let mine = answers.filter(|held| mine == Some(self.owner_of(held)));
        let state = mine.and_then(|held| self.mail.state_of(held)).filter(open);
        let own = mine.zip(state);
        let own =
            own.map(|(held, from)| close(held, from, format!("answered by {}", posted.message)));
        let older = match self.is(to, EntityKind::PERSON) {
            true => Vec::new(),
            false => self.mail.from([&posted.sender]),
        };
        let older = older.into_iter().filter(|held| {
            self.owner_of(held) == to
                && held.posted.thread_root == posted.thread_root
                && held.posted.sent_at <= posted.sent_at
                && self.mail.state_of(held) == Some(MessageState::Read)
                && !(own.is_some() && held.posted.message == *answered)
        });
        let words = "closed by a newer message from the same sender on this thread";
        let older = older.map(|held| {
            close(
                held,
                MessageState::Read,
                format!("{words}: {}", posted.message),
            )
        });
        own.clone().into_iter().chain(older).collect()
    }

    /// What an owner has not finished, oldest first.
    fn owed(&self, owner: &'a ObjectId) -> Vec<&'a Letter> {
        self.mail.owed(self.all_of(owner))
    }

    /// Hand these messages over. The new ones are taken by it, and the others come flagged.
    fn taken(
        &self,
        owed: Vec<&'a Letter>,
        taker: TakenBy,
        at: Timestamp,
    ) -> (Vec<Transition>, Vec<Delivered>) {
        let mut changes = Vec::new();
        let hand_over = |letter| {
            let mut message = self.served(letter);
            let fresh = message.state == MessageState::New;
            if fresh {
                changes.push(Transition {
                    taker: Some(taker),
                    ..change(&message.id, message.state, To::Read, at)
                });
                (message.state, message.taken_by) = (MessageState::Read, None);
            }
            // One read before takers were kept names this reader, and nothing is stored for it.
            message.taken_by.get_or_insert(taker);
            Delivered {
                message,
                seen_before: !fresh,
            }
        };
        let messages = owed.into_iter().map(hand_over).collect();
        (changes, messages)
    }

    /// **Take delivery of all an owner is owed**, oldest first.
    pub fn read_all(&self, owner: &EntityId, taker: TakenBy, at: Timestamp) -> Decided<Delivery> {
        let owner = self.bot(owner)?;
        let (changes, messages) = self.taken(self.owed(owner), taker, at);
        let events = changes
            .into_iter()
            .map(MailEvent::MessageTransitioned)
            .collect();
        Ok(command::Prepared {
            events,
            answer: Delivery {
                to: self.worn(owner),
                messages,
            },
        })
    }

    /// Take one message. Only one that nobody has taken moves.
    pub fn read_one(&self, id: &MessageId, at: Timestamp) -> Decided<Delivered> {
        let letter = self.named(id)?;
        let message = self.served(letter);
        if message.state != MessageState::New {
            return Ok(command::Prepared::nothing(Delivered {
                message,
                seen_before: true,
            }));
        }
        let (changes, mut messages) = self.taken(vec![letter], TakenBy::Reading, at);
        let events = changes
            .into_iter()
            .map(MailEvent::MessageTransitioned)
            .collect();
        Ok(command::Prepared {
            events,
            answer: messages.remove(0),
        })
    }

    /// Whether this is a person's mail, readable or not. No bot is told anything else about it.
    pub fn is_private(&self, id: &MessageId) -> bool {
        self.mail
            .left_for(id)
            .is_some_and(|owner| self.is(owner, EntityKind::PERSON))
    }

    fn own(&self, id: &MessageId, owner: &ObjectId) -> Result<&'a Letter, MemoryError> {
        if self.is_private(id) && !self.is(owner, EntityKind::PERSON) {
            return Err(private_mail(id));
        }
        let letter = self.kept(id)?;
        let sits_in = self.owner_of(letter);
        if sits_in != owner {
            let (mailbox, by) = (self.name_of(sits_in), self.name_of(owner));
            let say = format!(
                "message '{id}' is in '{mailbox}', not '{by}', and only the owner of a box \
                 finishes its messages or sets them aside. To reach that owner, post_message \
                 writes to it without reading its mail"
            );
            let refused = decline("NotYourMessage", id, say);
            return Err(refused.showing("mailbox", Shown::Word(mailbox)).into());
        }
        self.not_set_aside(letter, true)?;
        Ok(letter)
    }

    /// **Finish messages, all or none.** One already finished, or replaced before it was taken, is
    /// left as it is.
    pub fn finish(
        &self,
        ids: &[MessageId],
        owner: &EntityId,
        notes: Option<&str>,
        at: Timestamp,
    ) -> Decided<(Vec<Message>, Vec<Transition>)> {
        let owner = self.whose(owner)?;
        validate_notes(notes)?;
        let notes = normalize_notes(notes)
            .map(|text| self.stored(&text, None))
            .transpose()?;
        let (mut changes, mut messages) = (Vec::<Transition>::new(), Vec::<Message>::new());
        for id in ids {
            let mut message = self.served(self.own(id, owner)?);
            if messages.iter().any(|held| held.id == *id) {
                continue;
            }
            if message.state.is_unprocessed() {
                let notes = notes.clone();
                message.notes = notes.as_deref().map(|text| self.shown(text));
                changes.push(Transition {
                    notes,
                    ..change(id, message.state, To::Processed, at)
                });
                message.state = MessageState::Processed;
            }
            messages.push(message);
        }
        let events = changes
            .iter()
            .cloned()
            .map(MailEvent::MessageTransitioned)
            .collect();
        Ok(command::Prepared {
            events,
            answer: (messages, changes),
        })
    }

    /// **Set a message aside on purpose.** No verb lifts it, so a finished record is refused.
    pub fn set_aside(
        &self,
        id: &MessageId,
        owner: &EntityId,
        reason: &str,
        at: Timestamp,
    ) -> Decided<(Quarantined, MessageState)> {
        let owner = self.whose(owner)?;
        let message = self.served(self.own(id, owner)?);
        refuse_quarantine_of(id, message.state)?;
        let stored = self.stored(reason.trim(), None)?;
        let reason = self.shown(&stored);
        let aside = Transition {
            reason: Some(stored),
            ..change(id, message.state, To::Quarantined, at)
        };
        let answer = Quarantined {
            id: id.clone(),
            owner: message.to,
            reason,
            at,
        };
        Ok(command::Prepared {
            events: vec![MailEvent::MessageTransitioned(aside)],
            answer: (answer, message.state),
        })
    }
}

/// What to do about a push that is owed.
#[derive(Debug, Clone, PartialEq)]
pub enum Due {
    Send(Box<Message>),
    Over(PushEnd),
}

/// Pushes to a person.
impl Post<'_> {
    /// **Whether an owed push is still wanted.** One whose message is finished or gone is
    /// withdrawn, and one found past its window is given up on, not sent late.
    pub fn push_start(
        &self,
        id: &MessageId,
        at: Timestamp,
        policy: &Policy,
    ) -> Decided<Option<Due>> {
        let letter = self.mail.letter(id);
        let push = letter
            .and_then(|letter| letter.push.as_ref())
            .filter(|push| push.ended.is_none());
        let Some((letter, push)) = letter.zip(push) else {
            return Ok(command::Prepared::nothing(None));
        };
        let end = match self
            .message(letter)
            .filter(|message| message.state.is_unprocessed())
        {
            _ if at > policy.deadline(push.first_due) => PushEnd::Abandoned,
            Some(message) => {
                return Ok(command::Prepared::nothing(Some(Due::Send(Box::new(
                    message,
                )))));
            }
            None => PushEnd::Withdrawn,
        };
        let events = vec![MailEvent::PushFinished {
            message: id.clone(),
            outcome: end,
            at,
        }];
        Ok(command::Prepared {
            events,
            answer: Some(Due::Over(end)),
        })
    }

    /// **How one attempt went**, and when the next is owed. A failure is tried again after the
    /// policy's wait, until the window has run out.
    pub fn push_result(
        &self,
        id: &MessageId,
        sent: bool,
        at: Timestamp,
        policy: &Policy,
    ) -> Decided<Option<Timestamp>> {
        let push = self.mail.letter(id).and_then(|letter| letter.push.as_ref());
        let Some(push) = push.filter(|push| push.ended.is_none()) else {
            return Ok(command::Prepared::nothing(None));
        };
        let (attempt, deadline) = (push.attempts + 1, policy.deadline(push.first_due));
        let retry = at
            .checked_add(policy.delay_after(attempt))
            .unwrap_or(deadline)
            .min(deadline);
        let (outcome, next, end) = match sent {
            true => (PushOutcome::Sent, None, Some(PushEnd::Sent)),
            false if at >= deadline => (PushOutcome::Failed, None, Some(PushEnd::Abandoned)),
            false => (PushOutcome::Failed, Some(retry), None),
        };
        let message = id.clone();
        let tried = MailEvent::PushAttempted {
            message: message.clone(),
            attempt,
            outcome,
            at,
            next_due: next,
        };
        let over = end.map(|outcome| MailEvent::PushFinished {
            message,
            outcome,
            at,
        });
        Ok(command::Prepared {
            events: std::iter::once(tried).chain(over).collect(),
            answer: next,
        })
    }
}
