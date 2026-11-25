//! **The test harness: `Writes` and `Reads` over one seam over an in-memory log**,
//! booted as a store boots. A test that needs a served stack builds it here, and the
//! double is the log: every write decides over the State the seam holds and commits as
//! one append, and every read answers from that State.
//!
//! **The boot is the real boot's reconcile**, over the log and nothing else: the
//! completed claims import, the kinds this build ships, the declarations of the kinds
//! and types it ships, and the records it supplies. A test that wants a thing in the
//! log writes it through [`LogHarness::writes`], as a caller does.
//!
//! **The layers that follow the log are told as the served stack tells them**: a write
//! that landed publishes what it touched into the harness's writer, so an index built
//! by [`LogHarness::indexed`] reads a moved thing again.

use std::sync::Arc;

use jojobot_domain::clock::Clock;
use jojobot_domain::log::claims::import::{
    import_completed, reconcile_kinds, reconcile_shipped_declarations,
};
use jojobot_domain::log::claims::{
    AfterAppend, ClaimEvent, ClaimsLender, Landed, Reads, State, WritePort, Writes, supplied,
};
use jojobot_domain::log::testing::InMemoryLog;
use jojobot_domain::log::{BatchId, Event, LogStore, Position, SealedBatch};
use jojobot_domain::memory::MemoryError;
use jojobot_domain::memory::kinds;
use jojobot_domain::memory::owned::Provisions;
use jojobot_domain::memory::types::DeclaredType;

use crate::ledger_log::REPRESENTATION_VERSION;
use crate::ledger_seam::{Seam, SeamPort};
use crate::writer::Writer;

/// **The layer that follows the log**, as the served stack's fold is: a landed write
/// publishes the things it touched into the writer the index subscribes to.
struct PublishesWhatLanded(Writer);

#[async_trait::async_trait]
impl AfterAppend for PublishesWhatLanded {
    async fn landed(&self, landed: &Landed) {
        self.0.publish(crate::writer::publish::Change::Things {
            touched: landed.touched.clone(),
            names_changed: landed.names_changed,
            generation: None,
        });
    }
}

/// `Writes` and `Reads` over one seam over an in-memory log.
pub struct LogHarness {
    seam: Arc<Seam>,
    log: InMemoryLog,
    writer: Writer,
    clock: Clock,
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
        Self::boot_at(Clock::Real, supplied, shipped).await
    }

    /// [`LogHarness::boot`] on a stated clock: the day a write reads and the moment
    /// each batch is sealed at are the clock's.
    pub async fn boot_at(
        clock: Clock,
        supplied: &Provisions,
        shipped: &[DeclaredType],
    ) -> LogHarness {
        Self::boot_over_at(clock, InMemoryLog::default(), supplied, shipped).await
    }

    /// [`LogHarness::boot`] over a log the caller keeps, so a case can read it back or
    /// boot a second harness over what the first wrote.
    pub async fn boot_over(
        log: InMemoryLog,
        supplied: &Provisions,
        shipped: &[DeclaredType],
    ) -> LogHarness {
        Self::boot_over_at(Clock::Real, log, supplied, shipped).await
    }

    /// [`LogHarness::boot_over`] on a stated clock.
    pub async fn boot_over_at(
        clock: Clock,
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
        let at = clock.now();
        let day = at.to_zoned(jiff::tz::TimeZone::UTC).date();

        // The kinds come first: an entity is admitted against the kinds the State holds.
        let kind_events = seam.read_claims(|state| reconcile_kinds(state, &kinds::SHIPPED, &[]));
        commit(&seam, kind_events, at).await;
        let declared = seam.read_claims(|state| reconcile_shipped_declarations(state, shipped, at));
        commit(&seam, declared, at).await;
        let records = seam.read_claims(|state| supplied::reconcile(state, supplied, day));
        commit(&seam, records, at).await;

        let writer = Writer::default();
        let writes = Writes::over_log(Arc::new(SeamPort(seam.clone())), clock)
            .serialised_by(writer.serial())
            .with_after_append(Arc::new(PublishesWhatLanded(writer.clone())));
        let reads = Reads::new(
            seam.clone() as Arc<dyn ClaimsLender>,
            Arc::new(|| Ok::<(), MemoryError>(())),
        );
        LogHarness {
            seam,
            log,
            writer,
            clock,
            writes,
            reads,
        }
    }

    /// **A search index over this harness's State.** The write verbs publish what they
    /// touch into the writer the index subscribes to, so a thing written through
    /// [`LogHarness::writes`] is found by the index. It is filled from the State as it
    /// stands now.
    pub async fn indexed(&self) -> crate::search::IndexedMemory {
        let indexed =
            crate::search::IndexedMemory::over_reads(self.reads.clone(), self.writer.clone())
                .expect("the index opens");
        indexed.rebuild().await.expect("the index fills");
        indexed
    }

    /// The writer the write verbs run in and publish into.
    pub fn writer(&self) -> Writer {
        self.writer.clone()
    }

    /// **Append events the verbs would not write**, as one batch at the head of the log,
    /// and apply them to the State: a merge chain that loops, a state the guard refuses.
    /// The batch is sealed at the harness's clock.
    pub async fn submit_events(&self, events: Vec<Event<ClaimEvent>>) {
        self.seam
            .submit(Vec::new(), events, self.clock.now())
            .await
            .expect("the events commit");
    }

    /// The log under the seam, for a case that reads it back.
    pub fn log(&self) -> &InMemoryLog {
        &self.log
    }

    /// **The port the write verbs commit through**, so a case can wrap it, as a port that
    /// gives way or fails is, and build its own `Writes::over_log(wrapper(port), clock)`
    /// over the State this harness's `reads` answer from.
    pub fn port(&self) -> Arc<dyn WritePort> {
        Arc::new(SeamPort(self.seam.clone()))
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

    /// **A thing written through the harness is found by the index it builds.** The write
    /// verbs publish what they touched into the writer the index subscribes to, so the
    /// index reads the thing again without a refresh of its own.
    #[tokio::test]
    async fn a_write_through_the_harness_reaches_the_index_it_builds() {
        use jojobot_domain::memory::search::{Hit, Search, SearchQuery};
        let harness = LogHarness::boot(&Provisions::default(), &[]).await;
        let indexed = harness.indexed().await;
        let retrieval = crate::search::Retrieval::new(indexed.index(), Vec::new());
        let found = |hits: &[Hit]| {
            hits.iter()
                .any(|hit| matches!(hit, Hit::Entity { entity, .. } if entity.id.as_str() == "person:krusty"))
        };
        assert!(
            !found(
                &retrieval
                    .search(&SearchQuery::text("Krusty"))
                    .await
                    .expect("search ok")
            ),
            "the index starts without the thing"
        );

        harness
            .writes
            .add_entity(NewEntity::new(
                EntityId("person:krusty".into()),
                "Krusty",
                "fixture",
            ))
            .await
            .expect("the entity is added")
            .written()
            .expect("the entity is not blocked");

        // The publication reaches the index in the writer's task; the index is read
        // again before the next search answers.
        let mut hits = Vec::new();
        for _ in 0..50 {
            hits = retrieval
                .search(&SearchQuery::text("Krusty"))
                .await
                .expect("search ok");
            if found(&hits) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        assert!(found(&hits), "the write reached the index: {hits:?}");
    }

    /// **The harness takes a stated clock and a batch the verbs would not write.** A
    /// stated day is the day a write reads, and raw events are one batch at the head of
    /// the log.
    #[tokio::test]
    async fn the_harness_runs_on_a_stated_clock_and_takes_raw_events() {
        let day = jiff::civil::date(2026, 8, 1);
        let clock = Clock::Stated {
            day,
            began: jiff::Timestamp::now(),
        };
        let harness = LogHarness::boot_at(clock, &Provisions::default(), &[]).await;
        let batches_before = harness
            .log()
            .read_from(Position(0), 100)
            .await
            .expect("the log reads")
            .len();
        let marker = jojobot_domain::log::claims::import::import_completed(0);
        harness.submit_events(vec![marker]).await;
        let batches_after = harness
            .log()
            .read_from(Position(0), 100)
            .await
            .expect("the log reads")
            .len();
        assert_eq!(
            batches_after,
            batches_before + 1,
            "raw events are one batch at the head"
        );
        let sealed = harness
            .log()
            .read_from(Position(0), 100)
            .await
            .expect("the log reads");
        let last = sealed.last().expect("the log holds batches");
        assert_eq!(
            last.header()
                .append_time_utc
                .to_zoned(jiff::tz::TimeZone::UTC)
                .date(),
            day,
            "a batch is sealed at the stated clock"
        );
    }

    /// **A case wraps the harness's port and builds its own `Writes`.** The wrapper sees
    /// every commit, the write lands in the State the harness's `reads` answer from, and a
    /// fault injected on the log the caller kept is the log's own.
    #[tokio::test]
    async fn a_case_wraps_the_port_and_keeps_the_harness_reads() {
        use jojobot_domain::log::claims::ClaimsLender;
        use jojobot_domain::log::testing::{Fault, FaultLog};
        use jojobot_domain::request::Reservation;
        use jojobot_domain::request::events::LedgerEvent;
        use std::sync::atomic::{AtomicUsize, Ordering};

        struct Counts(Arc<dyn WritePort>, Arc<AtomicUsize>);
        impl ClaimsLender for Counts {
            fn lend(&self, read: &mut dyn FnMut(&State)) -> bool {
                self.0.lend(read)
            }
        }
        #[async_trait::async_trait]
        impl WritePort for Counts {
            async fn settle(&self) -> Result<(), MemoryError> {
                self.0.settle().await
            }
            async fn submit(
                &self,
                receipt: Option<(Reservation, String)>,
                ledger: Vec<LedgerEvent>,
                claims: Vec<jojobot_domain::log::Event<ClaimEvent>>,
                at: jiff::Timestamp,
            ) -> Result<(), MemoryError> {
                self.1.fetch_add(1, Ordering::SeqCst);
                self.0.submit(receipt, ledger, claims, at).await
            }

            fn app_attempt(
                &self,
                key: &jojobot_domain::request::events::AppKey,
            ) -> Result<Option<(String, jojobot_domain::app::AppReceipt)>, MemoryError>
            {
                self.0.app_attempt(key)
            }
        }

        let log = InMemoryLog::default();
        let harness = LogHarness::boot_over(log.clone(), &Provisions::default(), &[]).await;
        let commits = Arc::new(AtomicUsize::new(0));
        let writes = Writes::over_log(
            Arc::new(Counts(harness.port(), commits.clone())),
            Clock::Real,
        );
        let marge = EntityId("person:marge".into());
        writes
            .add_entity(NewEntity::new(marge.clone(), "Marge", "fixture"))
            .await
            .expect("the entity is added")
            .written()
            .expect("the entity is not blocked");
        assert_eq!(
            commits.load(Ordering::SeqCst),
            1,
            "the wrapper saw the commit"
        );
        assert!(
            harness
                .reads
                .list_entities(None)
                .await
                .expect("the list answers")
                .iter()
                .any(|entity| entity.id == marge),
            "the harness's reads see what the wrapped writes landed"
        );

        // The log the caller kept is the log under the seam: a fault injected on it is felt.
        log.inject(Fault::LostAcknowledgement).await;
        let lost = writes
            .add_entity(NewEntity::new(
                EntityId("person:lisa".into()),
                "Lisa",
                "fixture",
            ))
            .await;
        assert!(
            matches!(lost, Err(MemoryError::Indeterminate)),
            "a lost acknowledgement is an indeterminate commit: {lost:?}"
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
