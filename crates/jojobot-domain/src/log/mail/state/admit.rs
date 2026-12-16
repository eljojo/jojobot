//! Structural mail rules: what a replay and the admission of a batch both refuse.
use super::*;

impl State {
    fn require_box(&self, id: &BoxId) -> Result<(), ApplyError> {
        self.boxes
            .contains_key(id)
            .then_some(())
            .ok_or_else(|| ApplyError::UnknownBox(id.clone()))
    }

    fn require_message(&self, id: &MessageId) -> Result<&Row, ApplyError> {
        self.messages
            .get(id)
            .ok_or_else(|| ApplyError::UnknownMessage(id.clone()))
    }

    fn admit_post(&self, posted: &Posted) -> Result<(), ApplyError> {
        self.require_box(&posted.box_id)?;
        if self.messages.contains_key(&posted.message) {
            return Err(ApplyError::MessageHeld(posted.message.clone()));
        }
        Ok(())
    }

    /// Refuse an event this State cannot apply.
    pub(super) fn admit(&self, event: &MailEvent) -> Result<(), ApplyError> {
        match event {
            MailEvent::MailboxCreated { box_id, name, .. } => {
                if self.boxes.contains_key(box_id) {
                    return Err(ApplyError::BoxHeld(box_id.clone()));
                }
                if self.names.contains_key(name) {
                    return Err(ApplyError::NameHeld(name.clone()));
                }
            }
            MailEvent::MailboxRepointed { box_id, .. } => self.require_box(box_id)?,
            MailEvent::MessagePosted(posted) => self.admit_post(posted)?,
            MailEvent::MessageImported(imported) => self.admit_post(&imported.posted)?,
            MailEvent::MessageTransitioned(t) => {
                let held = self.require_message(&t.message)?.state;
                let wrong = |held| ApplyError::WrongState {
                    message: t.message.clone(),
                    held,
                };
                let expected = Stored::of(t.from)
                    .ok_or_else(|| wrong("a state no message is stored in".into()))?;
                if held != expected {
                    return Err(wrong(format!("{held:?}")));
                }
            }
            MailEvent::UnreadableImported(card) => {
                if self.messages.contains_key(&card.card)
                    || self.unreadable.contains_key(&card.card)
                {
                    return Err(ApplyError::MessageHeld(card.card.clone()));
                }
                if let Some(id) = &card.box_id {
                    self.require_box(id)?;
                }
            }
            MailEvent::PushQueued { message, .. } => {
                self.require_message(message)?;
            }
            MailEvent::PushAttempted { message, .. } | MailEvent::PushFinished { message, .. } => {
                if !self.outbox.contains_key(message) {
                    return Err(ApplyError::UnknownMessage(message.clone()));
                }
            }
            MailEvent::MailImportCompleted => {}
        }
        Ok(())
    }
}
