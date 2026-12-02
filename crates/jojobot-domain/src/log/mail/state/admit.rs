//! Structural mail rules shared by admission and replay.
use super::*;

pub(super) trait Keys {
    fn box_name(&self, id: &BoxId) -> Option<&MailboxName>;
    fn name_held(&self, name: &MailboxName) -> bool;
    fn message_state(&self, id: &MessageId) -> Option<Stored>;
    fn unreadable_held(&self, id: &MessageId) -> bool;
    fn outbox_held(&self, id: &MessageId) -> bool;
    fn require_message(&self, id: &MessageId) -> Result<Stored, ApplyError> {
        self.message_state(id)
            .ok_or_else(|| ApplyError::UnknownMessage(id.clone()))
    }
}

impl Keys for State {
    fn box_name(&self, id: &BoxId) -> Option<&MailboxName> {
        self.boxes.get(id).map(|row| &row.name)
    }
    fn name_held(&self, name: &MailboxName) -> bool {
        self.names.contains_key(name)
    }
    fn message_state(&self, id: &MessageId) -> Option<Stored> {
        self.messages.get(id).map(|row| row.state)
    }
    fn unreadable_held(&self, id: &MessageId) -> bool {
        self.unreadable.contains_key(id)
    }
    fn outbox_held(&self, id: &MessageId) -> bool {
        self.outbox.contains_key(id)
    }
}

#[derive(Default)]
pub(super) struct Change {
    pub(super) box_name: Option<(BoxId, MailboxName)>,
    pub(super) names: Vec<(MailboxName, bool)>,
    pub(super) message: Option<(MessageId, Stored)>,
    pub(super) unreadable: Option<MessageId>,
    pub(super) outbox: Option<MessageId>,
}

fn post(
    keys: &impl Keys,
    posted: &Posted,
    state: Stored,
) -> Result<(MessageId, Stored), ApplyError> {
    if keys.box_name(&posted.box_id).is_none() {
        return Err(ApplyError::UnknownBox(posted.box_id.clone()));
    }
    if keys.message_state(&posted.message).is_some() {
        return Err(ApplyError::MessageHeld(posted.message.clone()));
    }
    Ok((posted.message.clone(), state))
}

pub(super) fn admit(keys: &impl Keys, event: &MailEvent) -> Result<Change, ApplyError> {
    let mut change = Change::default();
    match event {
        MailEvent::MailboxCreated { box_id, name, .. } => {
            if keys.box_name(box_id).is_some() {
                return Err(ApplyError::BoxHeld(box_id.clone()));
            }
            if keys.name_held(name) {
                return Err(ApplyError::NameHeld(name.clone()));
            }
            change.box_name = Some((box_id.clone(), name.clone()));
            change.names.push((name.clone(), true));
        }
        MailEvent::MailboxRepointed {
            box_id, name_after, ..
        } => {
            let old = keys
                .box_name(box_id)
                .ok_or_else(|| ApplyError::UnknownBox(box_id.clone()))?;
            // The interpreter removes the old name even when another repoint
            // replaced that name's mapping. Admission must keep the same order.
            change.names.push((old.clone(), false));
            change.box_name = Some((box_id.clone(), name_after.clone()));
            change.names.push((name_after.clone(), true));
        }
        MailEvent::MessagePosted(posted) => change.message = Some(post(keys, posted, Stored::New)?),
        MailEvent::MessageImported(imported) => {
            let state = match imported.state {
                ImportedState::New => Stored::New,
                ImportedState::Read => Stored::Read,
                ImportedState::Processed => Stored::Processed,
                ImportedState::Quarantined { .. } => Stored::Quarantined,
            };
            change.message = Some(post(keys, &imported.posted, state)?);
        }
        MailEvent::MessageTransitioned(t) => {
            let held = keys.require_message(&t.message)?;
            let expected = Stored::of(t.from).ok_or_else(|| ApplyError::WrongState {
                message: t.message.clone(),
                held: "a state no message is stored in".into(),
            })?;
            if held != expected {
                return Err(ApplyError::WrongState {
                    message: t.message.clone(),
                    held: format!("{held:?}"),
                });
            }
            change.message = Some((
                t.message.clone(),
                match t.to {
                    To::Read => Stored::Read,
                    To::Processed => Stored::Processed,
                    To::Quarantined => Stored::Quarantined,
                },
            ));
        }
        MailEvent::UnreadableImported(card) => {
            if keys.message_state(&card.card).is_some() || keys.unreadable_held(&card.card) {
                return Err(ApplyError::MessageHeld(card.card.clone()));
            }
            if let Some(id) = &card.box_id
                && keys.box_name(id).is_none()
            {
                return Err(ApplyError::UnknownBox(id.clone()));
            }
            change.unreadable = Some(card.card.clone());
        }
        MailEvent::PushQueued { message, .. } => {
            keys.require_message(message)?;
            change.outbox = Some(message.clone());
        }
        MailEvent::PushAttempted { message, .. } | MailEvent::PushFinished { message, .. } => {
            if !keys.outbox_held(message) {
                return Err(ApplyError::UnknownMessage(message.clone()));
            }
        }
        MailEvent::MailImportCompleted => {}
    }
    Ok(change)
}
