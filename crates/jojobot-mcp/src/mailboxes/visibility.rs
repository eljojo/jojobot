//! **Who asks for mail, by the chart as it stands**, for the domain's one rule on who may read it.

use std::collections::BTreeMap;

use jojobot_domain::log::claims::Reads;
use jojobot_domain::mailbox::visibility::MailReader;
use jojobot_domain::memory::REPORTS_TO;

use super::*;

impl Jojobot {
    pub(crate) fn mail_reader(&self, caller: Option<&EntityId>) -> Result<MailReader, McpError> {
        // A grading handler is built only by the room harness and has no caller.
        #[cfg(any(test, feature = "testing"))]
        if self.grading {
            return Ok(MailReader::EveryBot);
        }
        reader_of(&self.reads, caller).map_err(crate::answer::lane_error)
    }
}

/// The reader one caller is.
pub(crate) fn reader_of(
    reads: &Reads,
    caller: Option<&EntityId>,
) -> Result<MailReader, MemoryError> {
    let mut managers = BTreeMap::new();
    for bot in reads.list_entities(Some(EntityKind::BOT))? {
        if let Some(manager) = reads.fields(&bot.id)?.remove(REPORTS_TO) {
            managers.insert(bot.id, manager);
        }
    }
    Ok(MailReader::of(caller, &managers))
}
