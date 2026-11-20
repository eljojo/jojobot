//! **A restore and the claim that records it are one act.** The caller says why
//! it restores, on which day and in which zone; the claim's words are made here,
//! from what the restore cleared, so the wording lives where the rule does and
//! the store only has to write it in the same transaction as the restore.

use jiff::civil::Date;
use jiff::tz::TimeZone;

use super::{Archived, EntityId, NewFact, Provenance, capacity};
use crate::clock::Clock;

/// **What a restore says about itself.** `day` and `zone` are the caller's frame:
/// the restore day and the zone the archive day is read in sit in one sentence of
/// one claim.
#[derive(Debug, Clone)]
pub struct RestoreHistory {
    /// Why the entity comes back, in the caller's words.
    pub reason: String,
    /// The day of the restore.
    pub day: Date,
    /// The zone the day of the archive is told in.
    pub zone: TimeZone,
    /// The clock the day of the archive is read on.
    pub clock: Clock,
}

impl RestoreHistory {
    /// **The claim that records a restore**, an ordinary claim on the entity,
    /// worked out by the restorer rather than said by the operator, that names both
    /// acts. It takes no slot: the record of an act jojobot did is an engine
    /// record, so a thread that holds its number is restored and the record lands.
    pub fn claim(&self, entity: &EntityId, was: &Archived, session: Option<&str>) -> NewFact {
        let archived_on = self.clock.day_of(was.at, &self.zone);
        let content = format!(
            "Restored from the archive on {}, because: {}. It was archived on {archived_on}, \
             because: {}.",
            self.day,
            self.reason.trim(),
            was.reason,
        );
        NewFact {
            provenance: Provenance::Inference,
            session: session.map(str::to_string),
            fields: [(capacity::ENGINE_RECORD.to_string(), "restore".to_string())].into(),
            ..NewFact::about(entity.clone(), content, self.day)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn history() -> RestoreHistory {
        RestoreHistory {
            reason: "  it was real ".into(),
            day: jiff::civil::date(2026, 3, 9),
            zone: TimeZone::UTC,
            clock: Clock::Real,
        }
    }

    /// **The claim names both acts, in the caller's frame**, and is an engine
    /// record that takes no slot.
    #[test]
    fn the_claim_names_the_restore_and_the_archive_it_undid() {
        let was = Archived {
            reason: "listed twice".into(),
            at: "2026-03-01T23:30:00Z".parse().expect("a moment"),
        };
        let claim = history().claim(&EntityId("person:milhouse".into()), &was, Some("run-a"));
        assert_eq!(
            claim.content,
            "Restored from the archive on 2026-03-09, because: it was real. It was archived on \
             2026-03-01, because: listed twice."
        );
        assert_eq!(claim.subject, EntityId("person:milhouse".into()));
        assert_eq!(claim.session.as_deref(), Some("run-a"));
        assert_eq!(
            claim
                .fields
                .get(capacity::ENGINE_RECORD)
                .map(String::as_str),
            Some("restore")
        );
    }

    /// **The day of the archive is read in the zone the caller names.**
    #[test]
    fn the_archive_day_is_told_in_the_callers_zone() {
        let was = Archived {
            reason: "listed twice".into(),
            at: "2026-03-01T23:30:00Z".parse().expect("a moment"),
        };
        let toronto = RestoreHistory {
            zone: TimeZone::get("America/Toronto").expect("a zone"),
            ..history()
        };
        let claim = toronto.claim(&EntityId("person:milhouse".into()), &was, None);
        assert!(
            claim.content.contains("archived on 2026-03-01"),
            "{}",
            claim.content
        );
        let tokyo = RestoreHistory {
            zone: TimeZone::get("Asia/Tokyo").expect("a zone"),
            ..history()
        };
        let claim = tokyo.claim(&EntityId("person:milhouse".into()), &was, None);
        assert!(
            claim.content.contains("archived on 2026-03-02"),
            "{}",
            claim.content
        );
    }
}
