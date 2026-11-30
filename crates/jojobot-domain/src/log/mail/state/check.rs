//! The batch's structural overlay. Bodies, histories and derived indexes stay borrowed.

use super::*;

impl State {
    /// Refuse the interpreter's structural errors without copying the projection.
    pub fn check<'a>(
        &'a self,
        events: impl IntoIterator<Item = &'a MailEvent>,
    ) -> Result<(), ApplyError> {
        let mut check = Check {
            base: self,
            boxes: BTreeMap::new(),
            names: BTreeMap::new(),
            messages: BTreeMap::new(),
            unreadable: BTreeSet::new(),
            outbox: BTreeSet::new(),
        };
        for event in events {
            check.apply(event)?;
        }
        Ok(())
    }
}

struct Check<'a> {
    base: &'a State,
    boxes: BTreeMap<&'a BoxId, &'a MailboxName>,
    names: BTreeMap<&'a MailboxName, bool>,
    messages: BTreeMap<&'a MessageId, Stored>,
    unreadable: BTreeSet<&'a MessageId>,
    outbox: BTreeSet<&'a MessageId>,
}

impl<'a> Check<'a> {
    fn box_name(&self, id: &BoxId) -> Option<&'a MailboxName> {
        self.boxes
            .get(id)
            .copied()
            .or_else(|| self.base.boxes.get(id).map(|row| &row.name))
    }

    fn name_held(&self, name: &MailboxName) -> bool {
        self.names
            .get(name)
            .copied()
            .unwrap_or_else(|| self.base.names.contains_key(name))
    }

    fn message_state(&self, id: &MessageId) -> Option<Stored> {
        self.messages
            .get(id)
            .copied()
            .or_else(|| self.base.messages.get(id).map(|row| row.state))
    }

    fn require_message(&self, id: &MessageId) -> Result<Stored, ApplyError> {
        self.message_state(id)
            .ok_or_else(|| ApplyError::UnknownMessage(id.clone()))
    }

    fn post(&mut self, posted: &'a Posted, state: Stored) -> Result<(), ApplyError> {
        if self.box_name(&posted.box_id).is_none() {
            return Err(ApplyError::UnknownBox(posted.box_id.clone()));
        }
        if self.message_state(&posted.message).is_some() {
            return Err(ApplyError::MessageHeld(posted.message.clone()));
        }
        self.messages.insert(&posted.message, state);
        Ok(())
    }

    fn apply(&mut self, event: &'a MailEvent) -> Result<(), ApplyError> {
        match event {
            MailEvent::MailboxCreated { box_id, name, .. } => {
                if self.box_name(box_id).is_some() {
                    return Err(ApplyError::BoxHeld(box_id.clone()));
                }
                if self.name_held(name) {
                    return Err(ApplyError::NameHeld(name.clone()));
                }
                self.boxes.insert(box_id, name);
                self.names.insert(name, true);
            }
            MailEvent::MailboxRepointed {
                box_id, name_after, ..
            } => {
                let old = self
                    .box_name(box_id)
                    .ok_or_else(|| ApplyError::UnknownBox(box_id.clone()))?;
                // The interpreter removes the old name even when another repoint
                // replaced that name's mapping. Admission must keep the same order.
                self.names.insert(old, false);
                self.boxes.insert(box_id, name_after);
                self.names.insert(name_after, true);
            }
            MailEvent::MessagePosted(posted) => self.post(posted, Stored::New)?,
            MailEvent::MessageImported(imported) => {
                let state = match imported.state {
                    ImportedState::New => Stored::New,
                    ImportedState::Read => Stored::Read,
                    ImportedState::Processed => Stored::Processed,
                    ImportedState::Quarantined { .. } => Stored::Quarantined,
                };
                self.post(&imported.posted, state)?;
            }
            MailEvent::MessageTransitioned(t) => {
                let held = self.require_message(&t.message)?;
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
                self.messages.insert(
                    &t.message,
                    match t.to {
                        To::Read => Stored::Read,
                        To::Processed => Stored::Processed,
                        To::Quarantined => Stored::Quarantined,
                    },
                );
            }
            MailEvent::UnreadableImported(card) => {
                if self.message_state(&card.card).is_some()
                    || self.unreadable.contains(&card.card)
                    || self.base.unreadable.contains_key(&card.card)
                {
                    return Err(ApplyError::MessageHeld(card.card.clone()));
                }
                if let Some(id) = &card.box_id
                    && self.box_name(id).is_none()
                {
                    return Err(ApplyError::UnknownBox(id.clone()));
                }
                self.unreadable.insert(&card.card);
            }
            MailEvent::PushQueued { message, .. } => {
                self.require_message(message)?;
                self.outbox.insert(message);
            }
            MailEvent::PushAttempted { message, .. } | MailEvent::PushFinished { message, .. } => {
                if !self.outbox.contains(message) && !self.base.outbox.contains_key(message) {
                    return Err(ApplyError::UnknownMessage(message.clone()));
                }
            }
            MailEvent::MailImportCompleted => {}
        }
        Ok(())
    }
}
