//! Gather the current fold and board for the domain's one mail visibility rule.

use super::*;
use jojobot_domain::mailbox::visibility::{VisibleBoxes, visible_boxes};
use jojobot_domain::memory::REPORTS_TO;
use std::collections::BTreeMap;

impl Jojobot {
    pub(crate) async fn mail_visibility(
        &self,
        caller: Option<&EntityId>,
    ) -> Result<VisibleBoxes, McpError> {
        let board = self
            .mailboxes
            .list_mailboxes()
            .await
            .map_err(crate::answer::lane_error)?;
        self.mail_visibility_on(caller, &board).await
    }

    pub(crate) async fn mail_visibility_on(
        &self,
        caller: Option<&EntityId>,
        board: &[mailbox::Mailbox],
    ) -> Result<VisibleBoxes, McpError> {
        // A grading handler is built only by the room harness and has no caller.
        #[cfg(any(test, feature = "testing"))]
        if self.grading {
            return Ok(jojobot_domain::mailbox::visibility::every_bot_box(board));
        }
        let Some(caller) = caller else {
            return Ok(visible_boxes(None, &BTreeMap::new(), board));
        };
        let chart = reports_to_chart(&self.reads)
            .await
            .map_err(crate::answer::lane_error)?;
        Ok(visible_boxes(Some(caller), &chart, board))
    }
}

/// **The current folded `reports_to` of every bot**, which the one visibility
/// rule reads on every call. No cached permission decides mail visibility.
pub(crate) async fn reports_to_chart(
    reads: &jojobot_domain::log::claims::Reads,
) -> Result<BTreeMap<EntityId, String>, MemoryError> {
    let mut chart = BTreeMap::new();
    for bot in reads.list_entities(Some(EntityKind::BOT))? {
        if let Some(manager) = reads.fields(&bot.id)?.get(REPORTS_TO) {
            chart.insert(bot.id, manager.clone());
        }
    }
    Ok(chart)
}
