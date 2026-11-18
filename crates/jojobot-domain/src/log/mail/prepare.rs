//! **The commands: what each call decides, from a State.** Every guard of a mail write
//! runs here and nowhere else; [`super::State::apply`] only interprets what these make.
//! A command is pure: no store, no clock (the caller hands the moment in), nothing
//! emitted, and the State it reads is not changed. What a call needs that lives outside
//! mail (whether an owner exists, a minted id) comes in as an argument, read by the writer
//! job in the same step.

use jiff::Timestamp;

use super::{BoxId, Cause, MailEvent, Posted, State, To, Transition};
use crate::mailbox::guard::{self, Decision};
use crate::mailbox::{
    Guarded, Mailbox, MailboxError, MailboxName, Message, MessageId, MessageState, NewMessage,
    OwnerLookup, StateCounts, SupersedeRefusal, TakenBy, normalize_body, normalize_subject,
    validate_body, validate_mailbox_name, validate_message_id, validate_sender, validate_subject,
};
use crate::memory::EntityId;

/// What a call decided: the events to append, possibly none, and its answer.
#[derive(Debug, Clone, PartialEq)]
pub struct Prepared<T> {
    pub events: Vec<MailEvent>,
    pub answer: T,
}

impl<T> Prepared<T> {
    fn nothing(answer: T) -> Self {
        Prepared {
            events: Vec::new(),
            answer,
        }
    }
}

/// A box as the port reads it, from the State.
pub fn mailbox_view(state: &State, id: &BoxId) -> Option<Mailbox> {
    let (name, owner) = state.box_of(id)?;
    let counts = state.counts(id)?;
    let mut quarantined: Vec<_> = state.set_aside_in(id).cloned().collect();
    quarantined.extend(state.unreadable_in(id).map(|card| card.card.clone()));
    Some(Mailbox {
        name: name.clone(),
        owner: owner.clone(),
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
    name: &MailboxName,
    owner: &EntityId,
    owner_lookup: &OwnerLookup,
    override_token: Option<&str>,
    box_id: BoxId,
) -> Result<Prepared<Guarded<Mailbox>>, MailboxError> {
    validate_mailbox_name(name)?;
    crate::memory::validate_subject(owner).map_err(|e| MailboxError::InvalidName(e.to_string()))?;
    if let OwnerLookup::Unknown(candidates) = owner_lookup {
        return Ok(Prepared::nothing(Guarded::UnknownOwner {
            attempted: owner.clone(),
            candidates: candidates.clone(),
        }));
    }
    let existing: Vec<MailboxName> = state.boxes().map(|(_, name, ..)| name.clone()).collect();
    if let Decision::Block(candidates) =
        guard::decide_create_for(name, Some(owner.slug()), &existing, override_token)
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
            owner: owner.clone(),
        }],
        answer: Guarded::Written(Mailbox {
            name: name.clone(),
            owner: owner.clone(),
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
    from: &EntityId,
    to: &EntityId,
) -> Result<Prepared<Option<Mailbox>>, MailboxError> {
    let held: Vec<(&BoxId, &MailboxName)> = state
        .boxes()
        .filter(|(_, _, owner, _)| *owner == from)
        .map(|(id, name, ..)| (id, name))
        .collect();
    let (box_id, old_name) = match held.as_slice() {
        [] => return Ok(Prepared::nothing(None)),
        [one] => *one,
        many => {
            return Err(MailboxError::OwnerHasMultipleBoxes {
                owner: from.to_string(),
                names: many
                    .iter()
                    .map(|(_, name)| name.as_str().to_string())
                    .collect(),
            });
        }
    };
    let new_name = MailboxName::named_for(to);
    if *old_name != new_name
        && let Some((_, _, owner, _)) = state
            .boxes()
            .find(|(_, name, owner, _)| **name == new_name && *owner != from)
    {
        return Err(MailboxError::NameTaken {
            attempted: new_name.as_str().to_string(),
            held_by: owner.to_string(),
        });
    }
    let id = box_id.clone();
    let mut view = mailbox_view(state, &id).expect("a held box reads");
    view.name = new_name.clone();
    view.owner = to.clone();
    Ok(Prepared {
        events: vec![MailEvent::MailboxRepointed {
            box_id: id,
            from_owner: from.clone(),
            to_owner: to.clone(),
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
    /// The moment of the call: when a push is owed from.
    pub at: Timestamp,
}

/// What a post made, besides the message.
#[derive(Debug, Clone, PartialEq)]
pub struct Posting {
    pub posted: Message,
    /// The message the post answered, when the post closed it.
    pub answered: Option<MessageId>,
    /// The sender's older messages on the thread that the post closed.
    pub older: Vec<MessageId>,
    /// The mail the same call took delivery of, in the order a delivery hands it over.
    pub delivered: Vec<MessageId>,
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

    let existing: Vec<MailboxName> = state.boxes().map(|(_, name, ..)| name.clone()).collect();
    if let Decision::Block(candidates) = guard::decide_existing(&message.mailbox, &existing) {
        return Ok(Prepared::nothing(Guarded::Blocked {
            attempted: message.mailbox.clone(),
            candidates,
        }));
    }
    let box_id = state
        .box_named(&message.mailbox)
        .expect("a name that exists names a box")
        .clone();
    let sender = message.sender.trim().to_string();

    if let Some(answered) = &message.in_reply_to {
        validate_message_id(answered)?;
        if state.posted(answered).is_none() {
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
        if old.sender != sender {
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

    let (_, recipient) = state.box_of(&box_id).expect("a held box");
    let to_a_person = recipient.kind() == Some(crate::memory::EntityKind::PERSON);
    let thread_root = message
        .in_reply_to
        .as_ref()
        .and_then(|parent| state.posted(parent))
        .map_or_else(|| post.id.clone(), |parent| parent.thread_root.clone());
    let posted = Posted {
        message: post.id.clone(),
        box_id: box_id.clone(),
        sender: sender.clone(),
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
        mailbox: message.mailbox.clone(),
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
    let mut events = vec![MailEvent::MessagePosted(Box::new(posted))];
    let mut closed: Vec<MessageId> = Vec::new();
    let mut answered_closed = None;
    let mut older_closed = Vec::new();
    let close = |events: &mut Vec<MailEvent>, id: &MessageId, note: String, cause: Cause| {
        let from = match state.served_state(id) {
            Some(MessageState::Read) => MessageState::Read,
            _ => MessageState::New,
        };
        events.push(MailEvent::MessageTransitioned(Transition {
            message: id.clone(),
            from,
            to: To::Processed,
            by_box: post.caller_box.cloned().or_else(|| Some(box_id.clone())),
            taker: None,
            notes: Some(note),
            reason: None,
            at: post.at,
            cause,
        }));
    };

    // A reply closes what it answers, when that sits in the poster's own box.
    if let (Some(answered), Some(mine)) = (&message.in_reply_to, post.caller_box)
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
            format!("answered by {}", post.id),
            Cause::ClosedByReply,
        );
        closed.push(answered.clone());
        answered_closed = Some(answered.clone());
    }
    // A sender's newer word on a thread closes its older read ones: never in a person's
    // box, which only that person moves.
    if message.in_reply_to.is_some() && !to_a_person {
        let older: Vec<MessageId> = state
            .sent_by(&sender)
            .filter(|id| {
                let Some(held) = state.posted(id) else {
                    return false;
                };
                held.box_id == box_id
                    && **id != post.id
                    && held.sent_at <= message.sent_at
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
                format!(
                    "closed by a newer message from the same sender on this thread: {}",
                    post.id
                ),
                Cause::ClosedByThread,
            );
            closed.push(id.clone());
            older_closed.push(id);
        }
    }
    // The intent to push is written with the message, for a box a person owns.
    if to_a_person {
        events.push(MailEvent::PushQueued {
            message: post.id.clone(),
            due_at: post.at,
        });
    }
    // Posting takes delivery of the poster's own waiting mail: what was never handed over,
    // less what this call closed, the message it replaces and the message itself.
    let mut delivered = Vec::new();
    if let Some(mine) = post.caller_box {
        for id in state.unprocessed(mine) {
            if state.served_state(id) != Some(MessageState::New)
                || closed.contains(id)
                || message.supersedes.as_ref() == Some(id)
            {
                continue;
            }
            events.push(MailEvent::MessageTransitioned(Transition {
                message: id.clone(),
                from: MessageState::New,
                to: To::Read,
                by_box: Some(mine.clone()),
                taker: Some(TakenBy::Posting),
                notes: None,
                reason: None,
                at: post.at,
                cause: Cause::Explicit,
            }));
            delivered.push(id.clone());
        }
    }
    Ok(Prepared {
        events,
        answer: Guarded::Written(Posting {
            posted: view,
            answered: answered_closed,
            older: older_closed,
            delivered,
        }),
    })
}
