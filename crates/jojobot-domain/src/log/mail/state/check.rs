//! The batch's structural overlay. Bodies, histories and derived indexes stay borrowed.

use super::admit::{Keys, admit};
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
            let change = admit(&check, event)?;
            if let Some((id, name)) = change.box_name {
                check.boxes.insert(id, name);
            }
            for (name, held) in change.names {
                check.names.insert(name, held);
            }
            if let Some((id, state)) = change.message {
                check.messages.insert(id, state);
            }
            if let Some(id) = change.unreadable {
                check.unreadable.insert(id);
            }
            if let Some(id) = change.outbox {
                check.outbox.insert(id);
            }
        }
        Ok(())
    }
}

struct Check<'a> {
    base: &'a State,
    boxes: BTreeMap<BoxId, MailboxName>,
    names: BTreeMap<MailboxName, bool>,
    messages: BTreeMap<MessageId, Stored>,
    unreadable: BTreeSet<MessageId>,
    outbox: BTreeSet<MessageId>,
}

impl Keys for Check<'_> {
    fn box_name(&self, id: &BoxId) -> Option<&MailboxName> {
        self.boxes
            .get(id)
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

    fn unreadable_held(&self, id: &MessageId) -> bool {
        self.unreadable.contains(id) || self.base.unreadable.contains_key(id)
    }
    fn outbox_held(&self, id: &MessageId) -> bool {
        self.outbox.contains(id) || self.base.outbox.contains_key(id)
    }
}
