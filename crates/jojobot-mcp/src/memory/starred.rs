//! **The unstars a session makes are counted.** A star into full seats is
//! refused by the domain's prepare (rule 591), for a capture, its check and an
//! edit alike, so nothing here asks about seats.

use super::*;

/// **What a record is told when it lands beside three or more unstars and
/// stands for nothing.** An unstarred rule is kept but no longer rides the boot,
/// and nothing leads back to it from a record that does not stand for it; an
/// index rule naming its purpose and moment does (rule 593).
pub(crate) const UNSTARS_WITHOUT_A_SUMMARY: &str = "The rules you unstarred this session are kept but \
    do not ride the boot, and nothing leads to them from this record. File each under a purpose, \
    and keep one starred index rule that names each purpose, the moment it applies and the recall \
    that loads it: start_here skill: organizing shows how.";

/// How many unstars a session makes before a record beside them is taught.
const UNSTARS_BEFORE_TEACHING: usize = 3;

impl Jojobot {
    /// **Count this write if it unstarred a rule**: a bot's own claim that was
    /// starred and no longer is. `was_starred` is read before the write; the
    /// claim's fields after it say whether the star is still there.
    pub(crate) fn note_unstarred(&self, fact: &Fact, was_starred: bool, sid: &str) {
        if was_starred
            && fact.subject.kind() == Some(EntityKind::BOT)
            && fact.fields.get("starred").is_none_or(|v| v != "true")
        {
            self.registry.note_unstar(sid, fact.subject.as_str());
        }
    }

    /// **Teach, on the receipt of a record that is not itself an unstar, that
    /// the rules this session unstarred are not reachable from it.** Only for a
    /// bot's own record that stands for nothing, once the session has unstarred
    /// three or more rules of that bot.
    pub(crate) fn unstars_without_a_summary_layers(
        &self,
        fact: &Fact,
        unstarred_this_write: bool,
        sid: &str,
    ) -> Vec<crate::answer::compose::Layer> {
        if unstarred_this_write
            || fact.subject.kind() != Some(EntityKind::BOT)
            || !fact.stands_for.is_empty()
            || self.registry.unstarred_by(sid, fact.subject.as_str()) < UNSTARS_BEFORE_TEACHING
        {
            return Vec::new();
        }
        vec![
            crate::answer::teaching_layer(
                "unstars_without_a_summary",
                crate::answer::compose::Tier::Medium,
                "recall",
                UNSTARS_WITHOUT_A_SUMMARY,
            )
            .outside_the_budget(),
        ]
    }
}
