//! **The commands: what each call decides, from a State.** Every guard of a mail write
//! runs here and nowhere else; [`super::State::apply`] only interprets what these make.
//! A command is pure: no store, no clock (the caller hands the moment in), nothing
//! emitted, and the State it reads is not changed. What a call needs that lives outside
//! mail (whether an owner exists, a minted id) comes in as an argument, read by the writer
//! job in the same step.

use super::{BoxId, MailEvent, State};
use crate::mailbox::guard::{self, Decision};
use crate::mailbox::{
    Guarded, Mailbox, MailboxError, MailboxName, OwnerLookup, StateCounts, validate_mailbox_name,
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
