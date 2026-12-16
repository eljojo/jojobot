//! **The unstars a session makes are counted.** A star into full seats is
//! refused by the domain's prepare (rule 591), for a capture, its check and an
//! edit alike, so nothing here asks about seats.

use super::*;
use jojobot_domain::memory::seats;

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
    /// **Count this write if it unstarred a rule, and say whether it did**: a bot's
    /// own claim that was starred and no longer is. `was_starred` is read before the
    /// write; the claim's fields after it say whether the star is still there.
    pub(crate) fn note_unstarred(&self, fact: &Fact, was_starred: bool, sid: &str) -> bool {
        let unstarred = was_starred
            && fact.subject.kind() == Some(EntityKind::BOT)
            && !seats::is_starred(&fact.fields);
        if unstarred {
            self.registry.note_unstar(sid, fact.subject.as_str());
        }
        unstarred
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
            crate::answer::compose::Layer::core(
                "unstars_without_a_summary",
                UNSTARS_WITHOUT_A_SUMMARY.into(),
            )
            .in_slot("teaching"),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{harness::*, memory::testing::*};

    #[tokio::test]
    async fn three_unstars_teach_only_a_record_without_a_summary() {
        let jojobot = handler();
        let sid = writing_as(&jojobot);
        capture_ok(&jojobot, capture_args("bot:gamma", "rule")).await;
        let mut fact = jojobot
            .reads
            .recall(&EntityId("bot:gamma".into()))
            .await
            .unwrap()
            .pop()
            .unwrap();
        for count in 0..=3 {
            if count > 0 {
                jojobot.registry.note_unstar(&sid, "bot:gamma");
            }
            assert_eq!(
                jojobot
                    .unstars_without_a_summary_layers(&fact, false, &sid)
                    .is_empty(),
                count < 3
            );
            assert!(
                jojobot
                    .unstars_without_a_summary_layers(&fact, true, &sid)
                    .is_empty()
            );
        }
        fact.stands_for.push(fact.address());
        assert!(
            jojobot
                .unstars_without_a_summary_layers(&fact, false, &sid)
                .is_empty()
        );
    }
}
