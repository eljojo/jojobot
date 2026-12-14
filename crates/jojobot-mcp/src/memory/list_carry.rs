//! **What a tick receipt teaches about carrying an entry to the next plan.**
//!
//! A list that covers a day or an ISO week is a plan. Carrying one of its open
//! entries to the next plan starts by making that plan if it does not exist,
//! then capturing the entry there with `derived_from` naming the old entry.
//! The single tick and the batch of ticks both carry this sentence
//! as the receipt's `hint`, the one teaching key a single-write receipt keeps,
//! from here (rule 498), so the two cannot teach it differently. Nothing is stored: the open state is read from the entries
//! after the ticks landed.

use jojobot_domain::memory::entries::{self, Setting};

use super::*;

/// The ledger key of the carry teaching: a session is told it once, by whichever
/// receipt reaches it first, a single tick or a batch of ticks.
pub(crate) const PLAN_CARRY_DOMAIN: &str = "plan-carry";

/// The sentence a tick receipt adds when an entry of a plan is still open. A receipt under
/// the token-saving setting leaves out a layer over its small allowance, so keep it short.
const CARRY_LINE: &str = "To carry an open entry: if no next plan exists, add_entity kind list \
    with sets.covers, then capture it there, derived_from the old entry.";

impl Jojobot {
    /// Prepare the hint without spending it; final selection records its domain.
    pub(crate) async fn pending_carry_teaching_after_ticks(
        &self,
        list: &EntityId,
        caller: &Caller,
    ) -> Option<&'static str> {
        let carry = self.carry_line_after_ticks(list).await?;
        self.untaught(PLAN_CARRY_DOMAIN, caller)
            .await
            .then_some(carry)
    }

    /// **The carry sentence for a list just ticked, or none.** None when the list
    /// covers no day or week, when no entry reads open after the ticks, or when
    /// the list could not be read: the tick landed, so a sentence that cannot be
    /// worked out is left off and logged, never a failure of the write.
    pub(crate) async fn carry_line_after_ticks(&self, list: &EntityId) -> Option<&'static str> {
        let unread = |error: &MemoryError| {
            tracing::warn!(%error, %list, "a tick receipt could not read its plan");
        };
        let fields = self.reads.fields(list).await.inspect_err(unread).ok()?;
        jojobot_domain::memory::types::period_span(fields.get("covers")?.trim())?;
        let held = self.reads.recall(list).await.inspect_err(unread).ok()?;
        let seen = entries::view(&held, Setting::of(&fields));
        seen.states
            .values()
            .any(|state| *state == entries::OPEN)
            .then_some(CARRY_LINE)
    }
}
