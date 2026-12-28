//! **Who asks for mail, by the chart as it stands**, for the domain's one rule on who may read it.

use std::collections::BTreeMap;

use jojobot_domain::log::claims::State;
use jojobot_domain::mailbox::visibility::MailReader;
use jojobot_domain::memory::REPORTS_TO;

use super::*;

impl Jojobot {
    /// The reader one caller is, by the chart of the moment the mail itself is read from. A chart
    /// of another moment could show a caller a letter to a bot that no longer answers to them.
    pub(crate) fn mail_reader(
        &self,
        claims: &State,
        caller: Option<&EntityId>,
    ) -> Result<MailReader, MemoryError> {
        // A grading handler is built only by the room harness and has no caller.
        #[cfg(any(test, feature = "testing"))]
        if self.grading {
            return Ok(MailReader::EveryBot);
        }
        let mut managers = BTreeMap::new();
        for bot in claims.listed(Some(EntityKind::BOT)) {
            if let Some(manager) = claims.fields_of(&bot.id)?.remove(REPORTS_TO) {
                managers.insert(bot.id, manager);
            }
        }
        Ok(MailReader::of(caller, &managers))
    }
}
