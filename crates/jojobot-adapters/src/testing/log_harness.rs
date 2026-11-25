//! **The test harness: `Writes` and `Reads` over one seam over an in-memory log**,
//! booted as a store boots. A test that needs a served stack builds it here, and the
//! double is the log: every write decides over the State the seam holds and commits as
//! one append, and every read answers from that State.
//!
//! **The boot is the real boot's reconcile**, over the log and nothing else: the
//! completed claims import, the kinds this build ships, the declarations of the kinds
//! and types it ships, and the records it supplies. A test that wants a thing in the
//! log writes it through [`LogHarness::writes`], as a caller does.

use std::sync::Arc;

use jojobot_domain::clock::Clock;
use jojobot_domain::log::claims::import::{
    import_completed, reconcile_kinds, reconcile_shipped_declarations,
};
use jojobot_domain::log::claims::{ClaimsLender, Reads, State, Writes, supplied};
use jojobot_domain::log::testing::InMemoryLog;
use jojobot_domain::log::{BatchId, LogStore, Position, SealedBatch};
use jojobot_domain::memory::MemoryError;
use jojobot_domain::memory::kinds;
use jojobot_domain::memory::owned::Provisions;
use jojobot_domain::memory::types::DeclaredType;

use crate::ledger_log::REPRESENTATION_VERSION;
use crate::ledger_seam::{Seam, SeamPort};
use crate::writer::Writer;

/// `Writes` and `Reads` over one seam over an in-memory log.
pub struct LogHarness {
    seam: Arc<Seam>,
    log: InMemoryLog,
    /// The write verbs, serialised as the served stack serialises them.
    pub writes: Writes,
    /// The read verbs, answered from the State the seam holds.
    pub reads: Reads,
}

impl LogHarness {
    /// **A log booted as a store boots**: the completed claims import, the shipped kinds,
    /// then `shipped` (the declarations of the kinds and types the build ships, kinds
    /// first) and the records `supplied` names, each in the batch the reconcile makes.
    /// A log that already holds a list appends nothing for it.
    pub async fn boot(supplied: &Provisions, shipped: &[DeclaredType]) -> LogHarness {
        Self::boot_over(InMemoryLog::default(), supplied, shipped).await
    }

    /// [`LogHarness::boot`] over a log the caller keeps, so a case can read it back or
    /// boot a second harness over what the first wrote.
    pub async fn boot_over(
        log: InMemoryLog,
        supplied: &Provisions,
        shipped: &[DeclaredType],
    ) -> LogHarness {
        if log
            .read_from(Position(0), 1)
            .await
            .expect("the log reads")
            .is_empty()
        {
            let marker = SealedBatch::seal(
                BatchId("claims-import:0:0".into()),
                Position(0),
                jiff::Timestamp::UNIX_EPOCH,
                REPRESENTATION_VERSION,
                vec![crate::claims_log::codec::encode(&import_completed(0))],
            )
            .expect("a batch");
            log.append(Position(0), &marker)
                .await
                .expect("the import marker appends");
        }
        // TEMPORARY(9.3.6): a handle is parsed against the process kind set at this base, so
        // the harness fills it as every case did; the interner of the S3 chain holds the
        // shipped kinds and this line goes with the call it makes.
        kinds::load_shipped();
        let seam = Seam::over(Arc::new(log.clone()), &[])
            .await
            .expect("the seam opens over the log");
        let at = jiff::Timestamp::now();
        let day = at.to_zoned(jiff::tz::TimeZone::UTC).date();

        // The kinds come first: an entity is admitted against the kinds the State holds.
        let kind_events = seam.read_claims(|state| reconcile_kinds(state, &kinds::SHIPPED, &[]));
        commit(&seam, kind_events, at).await;
        let declared = seam.read_claims(|state| reconcile_shipped_declarations(state, shipped, at));
        commit(&seam, declared, at).await;
        let records = seam.read_claims(|state| supplied::reconcile(state, supplied, day));
        commit(&seam, records, at).await;

        let writes = Writes::over_log(Arc::new(SeamPort(seam.clone())), Clock::Real)
            .serialised_by(Writer::default().serial());
        let reads = Reads::new(
            seam.clone() as Arc<dyn ClaimsLender>,
            Arc::new(|| Ok::<(), MemoryError>(())),
        );
        LogHarness {
            seam,
            log,
            writes,
            reads,
        }
    }

    /// The log under the seam, for a case that reads it back.
    pub fn log(&self) -> &InMemoryLog {
        &self.log
    }

    /// Read the State the seam holds.
    pub fn read_claims<T>(&self, read: impl FnOnce(&State) -> T) -> T {
        self.seam.read_claims(read)
    }
}

/// Append `events` as one batch, or nothing when there are none.
async fn commit(
    seam: &Arc<Seam>,
    events: Vec<jojobot_domain::log::Event<jojobot_domain::log::claims::ClaimEvent>>,
    at: jiff::Timestamp,
) {
    if events.is_empty() {
        return;
    }
    seam.submit(Vec::new(), events, at)
        .await
        .expect("the boot reconcile commits");
}

#[cfg(test)]
mod tests {
    use jojobot_domain::log::claims::ClaimEvent;
    use jojobot_domain::memory::types::{DeclaredType, Field, ValueType};
    use jojobot_domain::memory::{EntityId, NewEntity, NewFact};

    use super::*;

    /// **A write through the harness is read back through it.** The kinds the boot
    /// declared admit the entity, the claim lands as one append, and the read answers
    /// from the State the write left.
    #[tokio::test]
    async fn a_write_through_the_harness_is_read_back_through_it() {
        let harness = LogHarness::boot(&Provisions::default(), &[]).await;
        let homer = EntityId("person:homer".into());
        harness
            .writes
            .add_entity(NewEntity::new(homer.clone(), "Homer", "fixture"))
            .await
            .expect("the entity is added")
            .written()
            .expect("the entity is not blocked");
        harness
            .writes
            .capture(NewFact::about(
                homer.clone(),
                "likes donuts",
                jiff::civil::date(2026, 11, 25),
            ))
            .await
            .expect("the claim is captured")
            .written()
            .expect("the claim is not blocked");

        let recalled = harness
            .reads
            .recall(&homer)
            .await
            .expect("the read answers");
        assert_eq!(
            recalled
                .iter()
                .map(|fact| fact.content.as_str())
                .collect::<Vec<_>>(),
            ["likes donuts"]
        );
        let listed = harness
            .reads
            .list_entities(None)
            .await
            .expect("the list answers");
        assert!(
            listed.iter().any(|entity| entity.id == homer),
            "the entity added through the harness is listed"
        );
    }

    /// **The boot reconcile is the real one**: the shipped kinds are declared, the
    /// declarations given are in the State, and a second boot over the same log
    /// appends nothing for a list the log already holds.
    #[tokio::test]
    async fn the_boot_declares_the_kinds_and_the_declarations_once() {
        let shipped = [DeclaredType::new(
            "pledge",
            vec![Field::new("witness", ValueType::Text)],
        )];
        let first = LogHarness::boot(&Provisions::default(), &shipped).await;
        assert!(
            first.read_claims(|state| kinds::SHIPPED
                .iter()
                .all(|token| state.declared_kinds().iter().any(|(held, _)| held == token))),
            "every shipped kind is declared"
        );
        assert!(
            first.read_claims(|state| state
                .declared(&jojobot_domain::log::ObjectId("pledge".into()))
                .is_some()),
            "the declaration given is in the State"
        );
        let batches = first
            .log()
            .read_from(Position(0), 100)
            .await
            .expect("the log reads")
            .len();

        let second =
            LogHarness::boot_over(first.log().clone(), &Provisions::default(), &shipped).await;
        let again = second
            .log()
            .read_from(Position(0), 100)
            .await
            .expect("the log reads")
            .len();
        assert_eq!(
            again, batches,
            "a boot over a log that holds the list appends nothing"
        );
        let _: Option<ClaimEvent> = None;
    }
}
