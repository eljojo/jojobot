//! **The commands: what each call decides, from a State.** Every guard of a mail write
//! runs here and nowhere else; [`super::State::apply`] only interprets what these make.
//! A command is pure: no store, no clock (the caller hands the moment in), nothing
//! emitted, and the State it reads is not changed. What a call needs that lives outside
//! mail (whether an owner exists, a minted id) comes in as an argument, read by the writer
//! job in the same step.

use jiff::Timestamp;

use super::handles::{Handles, Party, label};
use super::{BoxId, Cause, MailEvent, Posted, PushEnd, PushOutcome, Sender, State, To, Transition};
use crate::mailbox::guard::{self, Decision};
use crate::mailbox::{
    Delivered, Delivery, Guarded, Mailbox, MailboxError, MailboxName, Message, MessageId,
    MessageState, NewMessage, OwnerLookup, Quarantined, StateCounts, SupersedeRefusal, TakenBy,
    normalize_body, normalize_notes, normalize_subject, refuse_quarantine_of, validate_body,
    validate_mailbox_name, validate_message_id, validate_notes, validate_sender, validate_subject,
};
use crate::memory::{EntityId, kinds::KindSet};
use crate::push::Policy;

/// What a call decided: the events to append, possibly none, and its answer.
pub type Prepared<T> = crate::log::command::Prepared<MailEvent, T>;

/// A box as the port reads it, from the State.
pub fn mailbox_view(state: &State, handles: &dyn Handles, id: &BoxId) -> Option<Mailbox> {
    let (name, owner) = state.box_of(id)?;
    let counts = state.counts(id)?;
    let mut quarantined: Vec<_> = state.set_aside_in(id).cloned().collect();
    quarantined.extend(state.unreadable_in(id).map(|card| card.card.clone()));
    Some(Mailbox {
        name: name.clone(),
        owner: handles
            .own_handle_of(owner)
            .unwrap_or_else(|| EntityId(owner.0.clone())),
        counts: StateCounts {
            new: counts.new,
            read: counts.read,
            processed: counts.processed,
            superseded: counts.superseded,
        },
        quarantined,
    })
}

/// **Open a box for its owner.** The name is judged first, then the owner, which must
/// resolve (a handle that names nothing comes back with the handles it might have meant),
/// then the name against the boxes that exist: a near name is blocked with its candidates,
/// and the token that refusal minted lifts it. An exact name is never lifted.
pub fn prepare_create(
    state: &State,
    kinds: &KindSet,
    name: &MailboxName,
    owner: &Party,
    owner_lookup: &OwnerLookup,
    override_token: Option<&str>,
    box_id: BoxId,
) -> Result<Prepared<Guarded<Mailbox>>, MailboxError> {
    validate_mailbox_name(name)?;
    crate::memory::validate_subject_in(kinds, &owner.handle)
        .map_err(|e| MailboxError::InvalidName(e.to_string()))?;
    if let OwnerLookup::Unknown(candidates) = owner_lookup {
        return Ok(Prepared::nothing(Guarded::UnknownOwner {
            attempted: owner.handle.clone(),
            candidates: candidates.clone(),
        }));
    }
    let existing: Vec<MailboxName> = state.boxes().map(|(_, name, ..)| name.clone()).collect();
    if let Decision::Block(candidates) =
        guard::decide_create_for(name, Some(owner.handle.slug()), &existing, override_token)
    {
        return Ok(Prepared::nothing(Guarded::Blocked {
            attempted: name.clone(),
            candidates,
        }));
    }
    Ok(Prepared {
        events: vec![MailEvent::MailboxCreated {
            box_id,
            name: name.clone(),
            owner: owner.id.clone(),
        }],
        answer: Guarded::Written(Mailbox {
            name: name.clone(),
            owner: owner.handle.clone(),
            counts: StateCounts::default(),
            quarantined: Vec::new(),
        }),
    })
}

/// **Move a box to another owner**, as the rename of its owner does: the box takes the
/// name its new owner's handle gives, and its messages stay in it. An owner with no box
/// changes nothing; an owner with more than one is refused rather than guessed at; a
/// different owner already wearing the new name is refused before anything moves.
pub fn prepare_repoint(
    state: &State,
    handles: &dyn Handles,
    from: &Party,
    to: &Party,
) -> Result<Prepared<Option<Mailbox>>, MailboxError> {
    let held: Vec<(&BoxId, &MailboxName)> = state
        .boxes()
        .filter(|(_, _, owner, _)| **owner == from.id)
        .map(|(id, name, ..)| (id, name))
        .collect();
    let (box_id, old_name) = match held.as_slice() {
        [] => return Ok(Prepared::nothing(None)),
        [one] => *one,
        many => {
            return Err(MailboxError::OwnerHasMultipleBoxes {
                owner: from.handle.to_string(),
                names: many
                    .iter()
                    .map(|(_, name)| name.as_str().to_string())
                    .collect(),
            });
        }
    };
    let new_name = MailboxName::named_for(&to.handle);
    if *old_name != new_name
        && let Some((_, _, owner, _)) = state
            .boxes()
            .find(|(_, name, owner, _)| **name == new_name && **owner != from.id)
    {
        return Err(MailboxError::NameTaken {
            attempted: new_name.as_str().to_string(),
            held_by: label(handles, owner),
        });
    }
    let id = box_id.clone();
    let mut view = mailbox_view(state, handles, &id).expect("a held box reads");
    view.name = new_name.clone();
    view.owner = to.handle.clone();
    Ok(Prepared {
        events: vec![MailEvent::MailboxRepointed {
            box_id: id,
            from_owner: from.id.clone(),
            to_owner: to.id.clone(),
            name_after: new_name,
        }],
        answer: Some(view),
    })
}

// ── post ──────────────────────────────────────────────────────────────────────────

/// What a post needs besides the message: the id the writer minted, the poster's own box
/// when it has one, and the moment of the call.
pub struct Post<'a> {
    pub message: &'a NewMessage,
    pub id: MessageId,
    /// The box the poster owns. A reply to a message in it closes that message, and the
    /// post takes delivery of what waits in it.
    pub caller_box: Option<&'a BoxId>,
    /// The sender, resolved from the declared handle or the system identity.
    pub sender: &'a Sender,
    /// The names of the objects mail points at, for the person-or-not guard.
    pub handles: &'a dyn Handles,
    /// The vocabulary of the same claims State that resolved the owner.
    pub kinds: &'a KindSet,
    /// The caller's moment, used for state transitions.
    pub at: Timestamp,
    /// The wall-clock due time when a notifier is configured.
    pub push_at: Option<Timestamp>,
    pub open_for: Option<(&'a Party, BoxId)>,
}

/// What a post made, besides the message.
#[derive(Debug, Clone, PartialEq)]
pub struct Posting {
    pub posted: Message,
    /// The message the post answered, when the post closed it.
    pub answered: Option<MessageId>,
    /// The sender's older messages on the thread that the post closed.
    pub older: Vec<MessageId>,
    /// The message the post answered, when it cannot be closed, and why.
    pub not_closed: Option<(MessageId, NotClosed)>,
    /// The mail the same call took delivery of, in the order a delivery hands it over.
    pub delivered: Vec<MessageId>,
    pub transitions: Vec<Transition>,
    pub delivery: Option<Delivery>,
}

/// Why a reply cannot close the message it answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotClosed {
    Unreadable,
    SetAside,
}

/// The refusal every verb that addresses a message by id owes: a message set aside, or an
/// unreadable card, is on the board and cannot be acted on, which is not "no such message".
pub fn refuse_if_set_aside(state: &State, id: &MessageId) -> Result<(), MailboxError> {
    if let Some(aside) = state.set_aside(id) {
        return Err(MailboxError::QuarantinedOnPurpose {
            attempted: id.to_string(),
            by: aside.by.clone(),
            reason: aside.reason.clone(),
        });
    }
    if let Some(card) = state.unreadable().find(|card| &card.card == id) {
        return Err(MailboxError::Quarantined {
            attempted: id.to_string(),
            reason: card.why.clone(),
        });
    }
    Ok(())
}

/// **Leave a message in a box.** The guards run in the order they are told: the box name,
/// the sender, the body and the subject are well formed; the box exists (a name that does
/// not is blocked with what it may have meant, and nothing is created); a message it
/// answers exists; a message it replaces is the sender's own, in this box, not set aside
/// and not yet replaced.
///
/// **One batch holds everything the call settles**: the message, the close of what it
/// answers when that sits in the poster's own box, the close of the sender's older read
/// messages on the thread (never in a person's box), the push a person's box is owed, and
/// the delivery of the poster's own waiting mail.
pub fn prepare_post(
    state: &State,
    post: Post<'_>,
) -> Result<Prepared<Guarded<Posting>>, MailboxError> {
    let message = post.message;
    validate_mailbox_name(&message.mailbox)?;
    validate_sender(&message.sender)?;
    validate_body(&message.body)?;
    validate_subject(message.subject.as_deref())?;

    let mut opening = Vec::new();
    let (box_id, recipient, destination) = if let Some((owner, new_id)) = &post.open_for {
        let held: Vec<_> = state
            .boxes()
            .filter(|(_, _, id, _)| **id == owner.id)
            .collect();
        match held.as_slice() {
            [(id, name, recipient, _)] => ((*id).clone(), (*recipient).clone(), (*name).clone()),
            [] => {
                let name = MailboxName::named_for(&owner.handle);
                let mut created = prepare_create(
                    state,
                    post.kinds,
                    &name,
                    owner,
                    &OwnerLookup::Known,
                    None,
                    new_id.clone(),
                )?;
                if let Guarded::Blocked {
                    attempted,
                    candidates,
                } = &created.answer
                    && candidates
                        .iter()
                        .all(|candidate| candidate.reason != guard::MatchReason::Exact)
                {
                    let token = guard::override_token(attempted, candidates);
                    created = prepare_create(
                        state,
                        post.kinds,
                        &name,
                        owner,
                        &OwnerLookup::Known,
                        Some(&token),
                        new_id.clone(),
                    )?;
                }
                match created.answer {
                    Guarded::Written(_) => {
                        opening = created.events;
                        (new_id.clone(), owner.id.clone(), name)
                    }
                    Guarded::Blocked {
                        attempted,
                        candidates,
                    } => {
                        return Ok(Prepared::nothing(Guarded::Blocked {
                            attempted,
                            candidates,
                        }));
                    }
                    Guarded::UnknownOwner {
                        attempted,
                        candidates,
                    } => {
                        return Ok(Prepared::nothing(Guarded::UnknownOwner {
                            attempted,
                            candidates,
                        }));
                    }
                }
            }
            many => {
                return Err(MailboxError::OwnerHasMultipleBoxes {
                    owner: owner.handle.to_string(),
                    names: many
                        .iter()
                        .map(|(_, name, ..)| name.as_str().to_string())
                        .collect(),
                });
            }
        }
    } else {
        let existing: Vec<MailboxName> = state.boxes().map(|(_, name, ..)| name.clone()).collect();
        if let Decision::Block(candidates) = guard::decide_existing(&message.mailbox, &existing) {
            return Ok(Prepared::nothing(Guarded::Blocked {
                attempted: message.mailbox.clone(),
                candidates,
            }));
        }
        let id = state
            .box_named(&message.mailbox)
            .expect("an existing name has a box")
            .clone();
        let recipient = state.box_of(&id).expect("the box is held").1.clone();
        (id, recipient, message.mailbox.clone())
    };
    let sender = message.sender.trim().to_string();

    if let Some(answered) = &message.in_reply_to {
        validate_message_id(answered)?;
        // **A message jojobot cannot read, or one set aside, is still there to be answered**:
        // only an id no row ever held is unknown. The reply closes nothing it cannot read.
        if !state.holds(answered) {
            return Err(MailboxError::UnknownMessage {
                attempted: answered.to_string(),
            });
        }
    }
    if let Some(target) = &message.supersedes {
        validate_message_id(target)?;
        refuse_if_set_aside(state, target)?;
        let old = state
            .posted(target)
            .ok_or_else(|| MailboxError::UnknownMessage {
                attempted: target.to_string(),
            })?;
        let attempted = target.to_string();
        if old.sender != *post.sender {
            return Err(MailboxError::CannotSupersede(
                SupersedeRefusal::OtherSender { attempted },
            ));
        }
        if old.box_id != box_id {
            let sits_in = state
                .box_of(&old.box_id)
                .map(|(name, _)| name.as_str().to_string())
                .unwrap_or_default();
            return Err(MailboxError::CannotSupersede(SupersedeRefusal::OtherBox {
                attempted,
                sits_in,
                posting_into: message.mailbox.as_str().to_string(),
            }));
        }
        if let Some(by) = state.replaced_by(target) {
            return Err(MailboxError::CannotSupersede(
                SupersedeRefusal::AlreadySuperseded {
                    attempted,
                    by: by.to_string(),
                },
            ));
        }
    }

    let thread_root = message
        .in_reply_to
        .as_ref()
        .and_then(|parent| state.posted(parent))
        .map_or_else(|| post.id.clone(), |parent| parent.thread_root.clone());
    let posted = Posted {
        message: post.id.clone(),
        box_id: box_id.clone(),
        sender: post.sender.clone(),
        recipient: recipient.clone(),
        subject: normalize_subject(message.subject.as_deref()),
        body: normalize_body(&message.body),
        in_reply_to: message.in_reply_to.clone(),
        thread_root: thread_root.clone(),
        supersedes: message.supersedes.clone(),
        sent_at: message.sent_at,
        sender_mail_waiting_at_send: message.sender_mail_waiting_at_send,
        posted_by_session: message.posted_by_session.clone(),
    };
    let view = Message {
        id: post.id.clone(),
        mailbox: destination,
        body: posted.body.clone(),
        subject: posted.subject.clone(),
        sender: sender.clone(),
        sent_at: message.sent_at,
        state: MessageState::New,
        notes: None,
        in_reply_to: message.in_reply_to.clone(),
        supersedes: message.supersedes.clone(),
        superseded_by: None,
        taken_by: None,
        sender_mail_waiting_at_send: message.sender_mail_waiting_at_send,
        posted_by_session: message.posted_by_session.clone(),
    };
    opening.push(MailEvent::MessagePosted(Box::new(posted.clone())));
    let prepared = post_effects(
        state,
        &posted,
        post.handles,
        post.caller_box,
        (post.at, post.push_at),
        view,
        opening,
    );
    Ok(Prepared {
        events: prepared.events,
        answer: Guarded::Written(prepared.answer),
    })
}

/// Finish a post committed by the previous implementation, without admitting or posting it again.
pub fn prepare_finish_post(
    state: &State,
    handles: &dyn Handles,
    id: &MessageId,
    caller_box: Option<&BoxId>,
    already_delivered: Option<&[MessageId]>,
    at: Timestamp,
) -> Result<Prepared<Posting>, MailboxError> {
    let caller_box = caller_box.filter(|id| is_bot_box(state, handles, id));
    validate_message_id(id)?;
    refuse_if_set_aside(state, id)?;
    let view = message_view(state, handles, id).ok_or_else(|| MailboxError::UnknownMessage {
        attempted: id.to_string(),
    })?;
    let posted = state.posted(id).expect("the viewed message is held");
    let mut prepared = post_effects(
        state,
        posted,
        handles,
        caller_box,
        (at, None),
        view,
        Vec::new(),
    );
    if let Some(delivered) = already_delivered.filter(|_| caller_box.is_some()) {
        prepared.events.retain(|event| !matches!(event,
            MailEvent::MessageTransitioned(step) if step.to == To::Read && step.taker == Some(TakenBy::Posting)
        ));
        prepared.answer.delivered = delivered.to_vec();
        prepared
            .answer
            .transitions
            .retain(|step| step.to != To::Read);
        prepared.answer.delivery = caller_box.and_then(|mine| {
            let mailbox = state.box_of(mine)?.0.clone();
            let messages = delivered
                .iter()
                .filter_map(|id| message_view(state, handles, id))
                .map(|message| Delivered {
                    message,
                    seen_before: false,
                })
                .collect();
            Some(Delivery { mailbox, messages })
        });
    }
    Ok(prepared)
}

pub(super) fn is_bot_box(state: &State, handles: &dyn Handles, id: &BoxId) -> bool {
    state
        .box_of(id)
        .and_then(|(_, owner)| handles.own_handle_of(owner))
        .is_some_and(|owner| owner.kind() == Some(crate::memory::EntityKind::BOT))
}

fn post_effects(
    state: &State,
    posted: &Posted,
    handles: &dyn Handles,
    caller_box: Option<&BoxId>,
    (at, push_at): (Timestamp, Option<Timestamp>),
    view: Message,
    mut events: Vec<MailEvent>,
) -> Prepared<Posting> {
    // Posting never grants access to a person's box, even for a damaged caller binding.
    let caller_box = caller_box.filter(|id| is_bot_box(state, handles, id));
    let box_id = posted.box_id.clone();
    let thread_root = posted.thread_root.clone();
    let to_a_person = handles
        .own_handle_of(&posted.recipient)
        .is_some_and(|handle| handle.kind() == Some(crate::memory::EntityKind::PERSON));
    let new_post = !events.is_empty();
    let mut closed: Vec<MessageId> = Vec::new();
    let mut answered_closed = None;
    let mut older_closed = Vec::new();
    let close =
        |events: &mut Vec<MailEvent>, id: &MessageId, by: &BoxId, note: String, cause: Cause| {
            let from = match state.served_state(id) {
                Some(MessageState::Read) => MessageState::Read,
                _ => MessageState::New,
            };
            events.push(MailEvent::MessageTransitioned(Transition {
                message: id.clone(),
                from,
                to: To::Processed,
                by_box: Some(by.clone()),
                taker: None,
                notes: Some(note),
                reason: None,
                at,
                cause,
            }));
        };

    // A reply closes what it answers, when that sits in the poster's own box.
    if let (Some(answered), Some(mine)) = (&view.in_reply_to, caller_box)
        && let Some(held) = state.posted(answered)
        && &held.box_id == mine
        && matches!(
            state.served_state(answered),
            Some(MessageState::New | MessageState::Read)
        )
    {
        close(
            &mut events,
            answered,
            mine,
            format!("answered by {}", posted.message),
            Cause::ClosedByReply,
        );
        closed.push(answered.clone());
        answered_closed = Some(answered.clone());
    }
    // A sender's newer word on a thread closes its older read ones: never in a person's
    // box, which only that person moves.
    if view.in_reply_to.is_some() && !to_a_person {
        let older: Vec<MessageId> = state
            .sent_by(&posted.sender)
            .filter(|id| {
                let Some(held) = state.posted(id) else {
                    return false;
                };
                held.box_id == box_id
                    && **id != posted.message
                    && held.sent_at <= view.sent_at
                    && held.thread_root == thread_root
                    && state.served_state(id) == Some(MessageState::Read)
                    && !closed.contains(id)
            })
            .cloned()
            .collect();
        for id in older {
            close(
                &mut events,
                &id,
                &box_id,
                format!(
                    "closed by a newer message from the same sender on this thread: {}",
                    posted.message
                ),
                Cause::ClosedByThread,
            );
            closed.push(id.clone());
            older_closed.push(id);
        }
    }
    let not_closed = view.in_reply_to.as_ref().and_then(|answered| {
        let why = if state.set_aside(answered).is_some() {
            NotClosed::SetAside
        } else if state.holds(answered) && state.posted(answered).is_none() {
            NotClosed::Unreadable
        } else {
            return None;
        };
        Some((answered.clone(), why))
    });
    // The intent to push is written with the message, for a box a person owns.
    if let Some(due_at) = push_at
        && to_a_person
        && new_post
    {
        events.push(MailEvent::PushQueued {
            message: posted.message.clone(),
            due_at,
        });
    }
    // Posting takes delivery of the poster's own waiting mail: what was never handed over,
    // less what this call closed, the message it replaces and the message itself.
    let mut delivered = Vec::new();
    let mut delivery = None;
    if let Some(mine) = caller_box
        && mine != &box_id
    {
        let mut messages = Vec::new();
        for id in state.unprocessed(mine) {
            if closed.contains(id) || view.supersedes.as_ref() == Some(id) {
                continue;
            }
            let Some(mut message) = message_view(state, handles, id) else {
                continue;
            };
            let seen_before = message.state == MessageState::Read;
            if message.state == MessageState::New {
                events.push(MailEvent::MessageTransitioned(Transition {
                    message: id.clone(),
                    from: MessageState::New,
                    to: To::Read,
                    by_box: Some(mine.clone()),
                    taker: Some(TakenBy::Posting),
                    notes: None,
                    reason: None,
                    at,
                    cause: Cause::Explicit,
                }));
                delivered.push(id.clone());
                message.state = MessageState::Read;
                message.taken_by = Some(TakenBy::Posting);
            }
            messages.push(Delivered {
                message,
                seen_before,
            });
        }
        let mailbox = state
            .box_of(mine)
            .expect("the caller's box is held")
            .0
            .clone();
        delivery = Some(Delivery { mailbox, messages });
    }
    let transitions = events
        .iter()
        .filter_map(|event| match event {
            MailEvent::MessageTransitioned(step) => Some(step.clone()),
            _ => None,
        })
        .collect();
    Prepared {
        events,
        answer: Posting {
            posted: view,
            answered: answered_closed,
            older: older_closed,
            not_closed,
            delivered,
            transitions,
            delivery,
        },
    }
}

// ── reading, closing, setting aside ───────────────────────────────────────────────

/// The name a message's sender is served under. A bot keeps the handle it holds itself:
/// a fold leaves its mail under its own name.
pub(super) fn sender_name(handles: &dyn Handles, sender: &Sender) -> String {
    match sender {
        Sender::Object(id) => handles
            .own_handle_of(id)
            .map_or_else(|| id.0.clone(), |handle| handle.to_string()),
        Sender::App(id) => format!("app/{id}"),
        Sender::Jojobot => "jojobot".into(),
    }
}

#[cfg(any(test, feature = "testing"))]
pub mod testing {
    thread_local! { pub(super) static MESSAGES_BUILT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }

    /// Take the count of messages built for a reader on this thread since the last take.
    pub fn take_messages_built() -> usize {
        MESSAGES_BUILT.with(|built| built.replace(0))
    }
}

/// **A message as the port reads it**, from the State: its state is the one it is served
/// in (`superseded` while its replacement stands), and the message that replaced it is
/// named. `None` for a message the State does not hold or one that was set aside.
pub fn message_view(state: &State, handles: &dyn Handles, id: &MessageId) -> Option<Message> {
    let posted = state.posted(id)?;
    let served = state.served_state(id)?;
    let (name, _) = state.box_of(&posted.box_id)?;
    #[cfg(any(test, feature = "testing"))]
    testing::MESSAGES_BUILT.with(|built| built.set(built.get() + 1));
    Some(Message {
        id: id.clone(),
        mailbox: name.clone(),
        body: posted.body.clone(),
        subject: posted.subject.clone(),
        sender: sender_name(handles, &posted.sender),
        sent_at: posted.sent_at,
        state: served,
        notes: state.notes(id).map(str::to_string),
        in_reply_to: posted.in_reply_to.clone(),
        supersedes: posted.supersedes.clone(),
        superseded_by: state.replaced_by(id).cloned(),
        taken_by: state.taken_by(id),
        sender_mail_waiting_at_send: posted.sender_mail_waiting_at_send,
        posted_by_session: posted.posted_by_session.clone(),
    })
}

fn took(id: &MessageId, box_id: &BoxId, taker: TakenBy, at: Timestamp) -> MailEvent {
    MailEvent::MessageTransitioned(Transition {
        message: id.clone(),
        from: MessageState::New,
        to: To::Read,
        by_box: Some(box_id.clone()),
        taker: Some(taker),
        notes: None,
        reason: None,
        at,
        cause: Cause::Explicit,
    })
}

/// **Take delivery of a box.** Every message the box owes is handed over, oldest first: the
/// new ones leave `new` for `read` and are recorded as taken the way the caller says, and
/// the ones a previous read already handed over come again, flagged. A message its sender
/// replaced before anybody took it is not handed over. A box with nothing new appends
/// nothing, so a read that finds an empty box costs nothing and owes nothing.
pub fn prepare_read_box(
    state: &State,
    handles: &dyn Handles,
    name: &MailboxName,
    taken_by: TakenBy,
    at: Timestamp,
) -> Result<Prepared<Guarded<Delivery>>, MailboxError> {
    validate_mailbox_name(name)?;
    let existing: Vec<MailboxName> = state.boxes().map(|(_, held, ..)| held.clone()).collect();
    if let Decision::Block(candidates) = guard::decide_existing(name, &existing) {
        return Ok(Prepared::nothing(Guarded::Blocked {
            attempted: name.clone(),
            candidates,
        }));
    }
    let box_id = state
        .box_named(name)
        .expect("a name that exists names a box");
    let mut events = Vec::new();
    let mut messages = Vec::new();
    for id in state.unprocessed(box_id) {
        let Some(mut view) = message_view(state, handles, id) else {
            continue;
        };
        let seen_before = view.state == MessageState::Read;
        if view.state == MessageState::New {
            events.push(took(id, box_id, taken_by, at));
            view.state = MessageState::Read;
        }
        // A legacy leftover can lack a delivery row. The receipt names this
        // reader without inventing a first taker in the stored history.
        view.taken_by = view.taken_by.or(Some(taken_by));
        messages.push(Delivered {
            message: view,
            seen_before,
        });
    }
    Ok(Prepared {
        events,
        answer: Guarded::Written(Delivery {
            mailbox: name.clone(),
            messages,
        }),
    })
}

/// **Take one message by its id.** Only a message nobody has taken moves, and it is
/// recorded as read by somebody looking. Anything else comes back as it is, flagged as seen.
pub fn prepare_read_message(
    state: &State,
    handles: &dyn Handles,
    id: &MessageId,
    at: Timestamp,
) -> Result<Prepared<Delivered>, MailboxError> {
    validate_message_id(id)?;
    refuse_if_set_aside(state, id)?;
    let mut view =
        message_view(state, handles, id).ok_or_else(|| MailboxError::UnknownMessage {
            attempted: id.to_string(),
        })?;
    let seen_before = view.state != MessageState::New;
    let mut events = Vec::new();
    if !seen_before {
        let posted = state.posted(id).expect("a viewed message is held");
        events.push(took(id, &posted.box_id, TakenBy::Reading, at));
        view.state = MessageState::Read;
        view.taken_by = Some(TakenBy::Reading);
    }
    Ok(Prepared {
        events,
        answer: Delivered {
            message: view,
            seen_before,
        },
    })
}

/// **Close messages, all or none.** Each id is judged in the order it is given: it is well
/// formed, it is not set aside, it exists, and it sits in the box the caller speaks for. One
/// that fails refuses the whole call and closes none. A message already processed, or one
/// replaced before it was taken, is left exactly as it is: no event and its notes stay.
pub fn prepare_process(
    state: &State,
    handles: &dyn Handles,
    ids: &[MessageId],
    by: &MailboxName,
    notes: Option<&str>,
    at: Timestamp,
) -> Result<Prepared<Vec<Message>>, MailboxError> {
    validate_notes(notes)?;
    let given = normalize_notes(notes);
    let mut events = Vec::new();
    let mut answered = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for id in ids {
        validate_message_id(id)?;
        refuse_if_set_aside(state, id)?;
        let view =
            message_view(state, handles, id).ok_or_else(|| MailboxError::UnknownMessage {
                attempted: id.to_string(),
            })?;
        if &view.mailbox != by {
            return Err(MailboxError::NotYourMessage {
                attempted: id.to_string(),
                mailbox: view.mailbox.as_str().to_string(),
                by: by.as_str().to_string(),
            });
        }
        if !seen.insert(id.clone()) {
            continue;
        }
        if matches!(
            view.state,
            MessageState::Processed | MessageState::Superseded
        ) {
            answered.push(view);
            continue;
        }
        let posted = state.posted(id).expect("a viewed message is held");
        events.push(MailEvent::MessageTransitioned(Transition {
            message: id.clone(),
            from: view.state,
            to: To::Processed,
            by_box: Some(posted.box_id.clone()),
            taker: None,
            notes: given.clone(),
            reason: None,
            at,
            cause: Cause::Explicit,
        }));
        let mut after = view;
        after.state = MessageState::Processed;
        if let Some(text) = &given {
            after.notes = Some(text.clone());
        }
        answered.push(after);
    }
    Ok(Prepared {
        events,
        answer: answered,
    })
}

/// **Set a message aside on purpose.** The caller speaks for the box it sits in; a message
/// already processed or replaced is refused, because setting one aside would make a
/// finished record unreadable for good. No verb lifts it.
pub fn prepare_quarantine(
    state: &State,
    handles: &dyn Handles,
    id: &MessageId,
    by: &MailboxName,
    reason: &str,
    at: Timestamp,
) -> Result<Prepared<Quarantined>, MailboxError> {
    validate_message_id(id)?;
    refuse_if_set_aside(state, id)?;
    let view = message_view(state, handles, id).ok_or_else(|| MailboxError::UnknownMessage {
        attempted: id.to_string(),
    })?;
    if &view.mailbox != by {
        return Err(MailboxError::NotYourMessage {
            attempted: id.to_string(),
            mailbox: view.mailbox.as_str().to_string(),
            by: by.as_str().to_string(),
        });
    }
    refuse_quarantine_of(id, view.state)?;
    let reason = reason.trim().to_string();
    let posted = state.posted(id).expect("a viewed message is held");
    Ok(Prepared {
        events: vec![MailEvent::MessageTransitioned(Transition {
            message: id.clone(),
            from: view.state,
            to: To::Quarantined,
            by_box: Some(posted.box_id.clone()),
            taker: None,
            notes: None,
            reason: Some(reason.clone()),
            at,
            cause: Cause::Explicit,
        })],
        answer: Quarantined {
            id: id.clone(),
            mailbox: view.mailbox,
            by: by.as_str().to_string(),
            reason,
            at,
        },
    })
}

// ── pushes ────────────────────────────────────────────────────────────────────────

/// What a due push should do before it is tried.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Due {
    /// Try to send it.
    Send,
    /// It is over without being sent: finished, replaced, or past its window.
    Over(PushEnd),
}

/// **Decide whether a due push is still owed.** One whose message was finished or replaced
/// is withdrawn; one found past its window is given up on, not sent late. Either ends the
/// push with one event; otherwise nothing is appended and the caller sends.
pub fn prepare_push_start(
    state: &State,
    message: &MessageId,
    at: Timestamp,
    policy: &Policy,
) -> Option<Prepared<Due>> {
    let push = state.push_of(message)?;
    if push.ended.is_some() {
        return None;
    }
    let deadline = push
        .first_due
        .checked_add(policy.window)
        .unwrap_or(Timestamp::MAX);
    let end = if at > deadline {
        Some(PushEnd::Abandoned)
    } else {
        match state.served_state(message) {
            Some(MessageState::Processed | MessageState::Superseded) | None => {
                Some(PushEnd::Withdrawn)
            }
            _ => None,
        }
    };
    Some(match end {
        Some(outcome) => Prepared {
            events: vec![MailEvent::PushFinished {
                message: message.clone(),
                outcome,
                at,
            }],
            answer: Due::Over(outcome),
        },
        None => Prepared::nothing(Due::Send),
    })
}

/// **Record how one attempt to send went.** A send that went out ends the push. A failure
/// is tried again after the policy's wait, never past the end of the window, and ends the
/// push as abandoned when the window has run out.
pub fn prepare_push_result(
    state: &State,
    message: &MessageId,
    sent: bool,
    at: Timestamp,
    policy: &Policy,
) -> Option<Prepared<Option<Timestamp>>> {
    let push = state.push_of(message)?;
    if push.ended.is_some() {
        return None;
    }
    let attempt = push.attempts + 1;
    let deadline = push
        .first_due
        .checked_add(policy.window)
        .unwrap_or(Timestamp::MAX);
    let attempted = |outcome, next_due| MailEvent::PushAttempted {
        message: message.clone(),
        attempt,
        outcome,
        at,
        next_due,
    };
    let finished = |outcome| MailEvent::PushFinished {
        message: message.clone(),
        outcome,
        at,
    };
    if sent {
        return Some(Prepared {
            events: vec![attempted(PushOutcome::Sent, None), finished(PushEnd::Sent)],
            answer: None,
        });
    }
    if at >= deadline {
        return Some(Prepared {
            events: vec![
                attempted(PushOutcome::Failed, None),
                finished(PushEnd::Abandoned),
            ],
            answer: None,
        });
    }
    let next = at
        .checked_add(policy.delay_after(attempt))
        .unwrap_or(deadline)
        .min(deadline);
    Some(Prepared {
        events: vec![attempted(PushOutcome::Failed, Some(next))],
        answer: Some(next),
    })
}
