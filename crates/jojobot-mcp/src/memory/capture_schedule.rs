//! A check-in's arithmetic is a claim of its own, derived from the caller's
//! claim, and commits in the same append.

use super::*;
use jiff::civil::Date;

pub(super) struct Schedule {
    fields: std::collections::BTreeMap<String, String>,
}

impl Schedule {
    pub(super) fn take_from(claim: &mut NewFact) -> Self {
        let fields = std::mem::take(&mut claim.derived)
            .into_iter()
            .filter_map(|key| claim.fields.remove(&key).map(|value| (key, value)))
            .collect::<std::collections::BTreeMap<_, _>>();
        claim.sets.retain(|key| !fields.contains_key(key));
        Self { fields }
    }

    /// **The record of a check-in's arithmetic, built to commit beside the claim
    /// it came from.** It takes no caller slot: it records jojobot's arithmetic,
    /// rather than another sentence the caller must decide whether to keep. The
    /// writer fills `derived_from` with the claim's address.
    pub(super) fn companion(
        &self,
        subject: EntityId,
        recorded_at: Date,
        author: &EntityId,
        by_session: Option<&str>,
    ) -> NewFact {
        let mut fields = self.fields.clone();
        fields.insert(
            jojobot_domain::memory::capacity::ENGINE_RECORD.to_string(),
            "check_in_schedule".to_string(),
        );
        // **Every key of this record is computed**, the engine mark with the rest: the
        // decider refuses a key jojobot writes unless the verb says it computed it.
        let derived = fields.keys().cloned().collect();
        NewFact {
            provenance: Provenance::Inference,
            fields,
            derived,
            session: by_session.map(str::to_string),
            written_by_bot: Some(author.clone()),
            ..NewFact::about(
                subject,
                "The schedule computed from this check-in.",
                recorded_at,
            )
        }
    }
}
