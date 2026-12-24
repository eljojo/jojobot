//! **The review mark an archive by defrag earns, committed beside the archive.**
//! An archive by defrag is a review: the thing it archived on is marked reviewed
//! in the same append, as a companion of the archive. A thing is marked by ONE
//! standing record, rewritten in place by every later mark, so a mark neither
//! grows the thing nor leaves a trail of them.

use jojobot_domain::log::claims::ReviewMark;
use jojobot_domain::memory::review;

use super::*;

impl Jojobot {
    /// **The mark an archive of `archived` by defrag earns**: a rewrite of the thing's other standing
    /// mark, else a first one. A failed read refuses (rule 130), or a second mark is written.
    pub(crate) async fn review_mark_for(
        &self,
        archived: &FactAddress,
        caller: &EntityId,
        session: &str,
        day: jiff::civil::Date,
    ) -> Result<Option<ReviewMark>, MemoryError> {
        let Some((key, moment)) = self.review_stamp(caller) else {
            return Ok(None);
        };
        let standing = match self.reads.recall(&archived.home) {
            Ok(facts) => facts.into_iter().find(|fact| {
                fact.id != archived.local
                    && fact.status == FactStatus::Active
                    && review::is_review_mark(&fact.fields)
            }),
            Err(MemoryError::UnknownEntity { .. }) => None,
            Err(error) => return Err(error),
        };
        let stamp = [(key, moment)];
        Ok(Some(match standing {
            Some(standing) => ReviewMark::Patch {
                address: standing.address(),
                patch: FactPatch {
                    fields: stamp.iter().cloned().collect(),
                    derived: stamp.iter().map(|(key, _)| key.clone()).collect(),
                    session: Some(session.to_string()),
                    ..Default::default()
                },
                caller: caller.clone(),
            },
            None => {
                let mut fields = review::settings_fields(stamp.iter().cloned().collect());
                fields.insert(review::REVIEW_MARK.to_string(), "true".to_string());
                ReviewMark::First(NewFact {
                    derived: stamp.iter().map(|(key, _)| key.clone()).collect(),
                    verb_labels: [
                        review::SETTINGS_RECORD.to_string(),
                        review::REVIEW_MARK.to_string(),
                    ]
                    .into(),
                    fields,
                    session: Some(session.to_string()),
                    ..NewFact::about(
                        archived.home.clone(),
                        format!("Reviewed @{}.", archived.home.as_str()),
                        day,
                    )
                })
            }
        }))
    }
}

/// **What the receipt says about the mark** an archive by defrag earned.
pub(crate) fn reviewed_layers() -> Vec<crate::answer::compose::Layer> {
    vec![crate::answer::compose::Layer::core("reviewed", true.into())]
}
