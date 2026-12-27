//! **Who may read which mail.** It follows the chart as it stands, and is the same in every state
//! of a message.

use std::collections::{BTreeMap, BTreeSet};

use crate::memory::{EntityId, EntityKind, manager_in};

/// Who asks for mail, and who answers to them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MailReader {
    /// No bot: it is shown no mail.
    Nobody,
    Bot {
        caller: EntityId,
        below: BTreeSet<EntityId>,
        above: BTreeSet<EntityId>,
    },
    /// A grader of a rehearsal: it reads every bot's mail.
    EveryBot,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageVisibility {
    Readable,
    /// It may be told that the message is there and what became of it.
    Receipt,
    Withheld,
}

impl MailReader {
    /// `reports_to` says who each bot answers to.
    pub fn of(caller: Option<&EntityId>, reports_to: &BTreeMap<EntityId, String>) -> Self {
        let Some(caller) = caller.filter(|caller| caller.kind() == Some(EntityKind::BOT)) else {
            return MailReader::Nobody;
        };
        let above = managers_of(caller, reports_to);
        // A damaged loop must not turn a manager into a report.
        let below = reports_to.keys().filter(|bot| {
            *bot != caller && !above.contains(*bot) && managers_of(bot, reports_to).contains(caller)
        });
        MailReader::Bot {
            caller: caller.clone(),
            below: below.cloned().collect(),
            above,
        }
    }

    /// **What this reader may see of a message**, by whose mail it is and who sent it. Mail to a
    /// person is read by no bot; its sender is told what became of it.
    pub fn sees(&self, owner: &EntityId, sender: &str) -> MessageVisibility {
        let private = owner.kind() == Some(EntityKind::PERSON);
        match self {
            MailReader::EveryBot if private => MessageVisibility::Receipt,
            MailReader::EveryBot => MessageVisibility::Readable,
            MailReader::Bot { caller, .. } if sender == caller.as_str() && private => {
                MessageVisibility::Receipt
            }
            MailReader::Bot { caller, .. } if sender == caller.as_str() => {
                MessageVisibility::Readable
            }
            _ if private => MessageVisibility::Withheld,
            _ if self.reads_all_of(owner) => MessageVisibility::Readable,
            _ => MessageVisibility::Withheld,
        }
    }

    /// Whether this reader reads all the mail of a bot: its own, and that of the bots below it.
    pub fn reads_all_of(&self, owner: &EntityId) -> bool {
        match self {
            MailReader::Nobody => false,
            MailReader::Bot { caller, below, .. } => owner == caller || below.contains(owner),
            MailReader::EveryBot => owner.kind() != Some(EntityKind::PERSON),
        }
    }

    /// Whether this one is above the reader on the chart.
    pub fn answers_to(&self, owner: &EntityId) -> bool {
        matches!(self, MailReader::Bot { above, .. } if above.contains(owner))
    }
}

fn managers_of(bot: &EntityId, reports_to: &BTreeMap<EntityId, String>) -> BTreeSet<EntityId> {
    let mut above = BTreeSet::new();
    let mut at = bot.clone();
    while let Some(manager) = reports_to.get(&at).and_then(|held| manager_in(held)) {
        if manager.kind() != Some(EntityKind::BOT)
            || manager == *bot
            || !above.insert(manager.clone())
        {
            break;
        }
        at = manager;
    }
    above
}
