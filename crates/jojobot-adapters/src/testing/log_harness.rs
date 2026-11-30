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
    ClaimEvent, ClaimsLender, Reads, State, WritePort, Writes, supplied,
};
use jojobot_domain::log::testing::InMemoryLog;
use jojobot_domain::log::{BatchId, Event, LogStore, Position, SealedBatch};
use jojobot_domain::memory::kinds;
use jojobot_domain::memory::owned::Provisions;
use jojobot_domain::memory::types::DeclaredType;

use crate::follower::Follower;
use crate::ledger_log::REPRESENTATION_VERSION;
use crate::ledger_seam::{Seam, SeamPort};
use crate::writer::Writer;

/// **The heartbeat home of a harness, kept in a map** (rule 743): a renewal of a role's
/// lease is a row replaced in place, so a renewal appends nothing to the log, as it does in
/// production, and a claim or a release clears the row. Without it a renewal is an edit that
/// rewrites every key it carries.
#[derive(Default)]
pub struct MapLeaseHome {
    rows: std::sync::Mutex<std::collections::BTreeMap<String, (String, jiff::Timestamp)>>,
    renewals: std::sync::atomic::AtomicUsize,
}

impl MapLeaseHome {
    /// **The moment the home holds for a role**, or none when no renewal kept one.
    pub fn moment_of(&self, role: &jojobot_domain::memory::EntityId) -> Option<String> {
        self.rows
            .lock()
            .expect("the rows")
            .get(role.as_str())
            .map(|(moment, _)| moment.clone())
    }

    /// **Every row the home holds**, each under the key it is filed under.
    pub fn rows(&self) -> Vec<jojobot_domain::session::LeaseRenewal> {
        self.rows
            .lock()
            .expect("the rows")
            .iter()
            .map(
                |(key, (moment, kept_at))| jojobot_domain::session::LeaseRenewal {
                    key: jojobot_domain::memory::EntityId(key.clone()),
                    moment: moment.clone(),
                    kept_at: *kept_at,
                    changed_at: Some(*kept_at),
                },
            )
            .collect()
    }

    /// **How many renewals that append nothing the home has kept**: the renewals a poll
    /// makes, which no event of the log records.
    pub fn renewals(&self) -> usize {
        self.renewals.load(std::sync::atomic::Ordering::SeqCst)
    }
}

#[async_trait::async_trait]
impl jojobot_domain::log::claims::lease_home::LeaseHome for MapLeaseHome {
    async fn renewal(
        &self,
        role: &jojobot_domain::memory::EntityId,
    ) -> Result<Option<(String, jiff::Timestamp)>, jojobot_domain::memory::MemoryError> {
        Ok(self
            .rows
            .lock()
            .expect("the rows")
            .get(role.as_str())
            .cloned())
    }

    async fn keep(
        &self,
        role: &jojobot_domain::memory::EntityId,
        moment: &str,
    ) -> Result<jiff::Timestamp, jojobot_domain::memory::MemoryError> {
        let kept_at = jiff::Timestamp::now();
        self.rows
            .lock()
            .expect("the rows")
            .insert(role.to_string(), (moment.to_string(), kept_at));
        Ok(kept_at)
    }

    async fn keep_in_place(
        &self,
        role: &jojobot_domain::memory::EntityId,
        _handle: &jojobot_domain::memory::EntityId,
        moment: &str,
        _session: Option<&str>,
    ) -> Result<jiff::Timestamp, jojobot_domain::memory::MemoryError> {
        self.renewals
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.keep(role, moment).await
    }

    async fn clear(
        &self,
        role: &jojobot_domain::memory::EntityId,
    ) -> Result<(), jojobot_domain::memory::MemoryError> {
        self.rows.lock().expect("the rows").remove(role.as_str());
        Ok(())
    }
}

/// `Writes` and `Reads` over one seam over an in-memory log.
pub struct LogHarness {
    seam: Arc<Seam>,
    /// The in-memory log under the seam, when the harness was booted over one.
    log: Option<InMemoryLog>,
    writer: Writer,
    clock: Clock,
    /// The heartbeat home the write verbs keep a role's renewals in.
    lease_home: Arc<MapLeaseHome>,
    /// The layer that follows the log: it counts and publishes each landed write.
    pub follower: Follower,
    /// The write verbs, serialised as the served stack serialises them.
    pub writes: Writes,
    /// The read verbs, answered from the State the seam holds.
    pub reads: Reads,
    pub mail: Arc<jojobot_domain::log::mail::Mail>,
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
        Self::boot_store_at(clock, Arc::new(log.clone()), Some(log), supplied, shipped).await
    }

    /// **[`LogHarness::boot_at`] over whatever the seam wraps.** A case that fails an append,
    /// or delays one, hands a [`LogStore`] of its own that forwards to an in-memory log and
    /// misbehaves where it wants; the seam reads and appends through it, and the boot's own
    /// batches go through it too. The harness holds no in-memory log of its own then, and
    /// [`LogHarness::log`] refuses: the case keeps the log it wrapped.
    pub async fn boot_over_store_at(
        clock: Clock,
        store: Arc<dyn LogStore>,
        supplied: &Provisions,
        shipped: &[DeclaredType],
    ) -> LogHarness {
        Self::boot_store_at(clock, store, None, supplied, shipped).await
    }

    async fn boot_store_at(
        clock: Clock,
        store: Arc<dyn LogStore>,
        log: Option<InMemoryLog>,
        supplied: &Provisions,
        shipped: &[DeclaredType],
    ) -> LogHarness {
        if store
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
            store
                .append(Position(0), &marker)
                .await
                .expect("the import marker appends");
        }
        let seam = Seam::over(store, &[])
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
        writer.hold_seam(seam.clone());
        let mut imported = false;
        assert!(seam.lend_families(&mut |state, _| imported = state.mail.import_completed()));
        if !imported {
            let marker = jojobot_domain::log::projection::Member::Mail(Event {
                event_kind: String::new(),
                meaning_version: 0,
                actor: None,
                run: None,
                session_card: None,
                request: None,
                part: None,
                occurred_at: None,
                written_at: Some(at),
                imported_source_time: None,
                payload: jojobot_domain::log::mail::MailEvent::MailImportCompleted,
            });
            seam.submit_members(None, Vec::new(), Vec::new(), vec![marker], at)
                .await
                .expect("the empty mail import commits");
        }
        let mail = Arc::new(
            jojobot_domain::log::mail::Mail::over_log(writer.family_port(), clock)
                .serialised_by(writer.serial()),
        );
        // **The layer that follows the log is the follower the served stack uses**: a landed
        // write is counted and published to the writer the index subscribes to.
        let follower = Follower::over_lender(writer.clone(), seam.clone() as Arc<dyn ClaimsLender>);
        let lease_home = Arc::new(MapLeaseHome::default());
        let writes = Writes::over_log(Arc::new(SeamPort(seam.clone())), clock)
            .serialised_by(writer.serial())
            .with_lease_home(lease_home.clone())
            .with_after_append(Arc::new(follower.clone()));
        let reads = follower.reads();
        LogHarness {
            seam,
            log,
            writer,
            clock,
            lease_home,
            follower,
            writes,
            reads,
            mail,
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

    /// The heartbeat home the write verbs keep a role's renewals in.
    pub fn lease_home(&self) -> Arc<MapLeaseHome> {
        self.lease_home.clone()
    }

    /// The writer the write verbs run in and publish into.
    pub fn writer(&self) -> Writer {
        self.writer.clone()
    }

    /// Import a damaged legacy row into this log world. The card has the mapper's
    /// output shape; it is not a message a live write can produce.
    pub async fn unreadable_mail(
        &self,
        name: &jojobot_domain::mailbox::MailboxName,
        id: &jojobot_domain::mailbox::MessageId,
        why: &str,
    ) {
        use jojobot_domain::log::mail::{MailEvent, RawCell, Unreadable};
        let mut box_id = None;
        assert!(self.writer.family_port().lend(&mut |view| {
            box_id = view.mail.box_named(name).cloned();
        }));
        let box_id = box_id.expect("the damaged row sits in a held box");
        let raw = [
            ("id", Some(id.as_str())),
            ("mailbox", Some(name.as_str())),
            ("ordinal", Some("1")),
            ("body", Some("damaged row")),
            ("subject", None),
            ("sender", Some("jojobot")),
            ("sent_at", Some("2026-01-01T00:00:00Z")),
            ("state", Some("invalid")),
            ("notes", None),
            ("in_reply_to", None),
            ("supersedes", None),
            ("sender_mail_waiting_at_send", None),
            ("posted_by_session", None),
            ("quarantined_by", None),
            ("quarantined_at", None),
            ("quarantine_reason", None),
            ("taken_by", None),
        ]
        .into_iter()
        .map(|(column, value)| RawCell {
            column: column.into(),
            value: value.map(str::to_string),
        })
        .collect();
        self.submit_mail(vec![MailEvent::UnreadableImported(Box::new(Unreadable {
            card: id.clone(),
            box_id: Some(box_id),
            raw,
            why: why.into(),
        }))])
        .await;
    }

    /// Append decided mail fixtures through the real seam and its publication.
    pub async fn submit_mail(&self, events: Vec<jojobot_domain::log::mail::MailEvent>) {
        let at = self.clock.now();
        let members = events
            .into_iter()
            .map(|payload| {
                jojobot_domain::log::projection::Member::Mail(Event {
                    event_kind: String::new(),
                    meaning_version: 0,
                    actor: Some(jojobot_domain::actor::Actor::System("jojobot".into())),
                    run: None,
                    session_card: None,
                    request: None,
                    part: None,
                    occurred_at: None,
                    written_at: Some(at),
                    imported_source_time: None,
                    payload,
                })
            })
            .collect();
        let seam = self.seam.clone();
        self.writer
            .run(async move {
                seam.submit_members(None, Vec::new(), Vec::new(), members, at)
                    .await
                    .expect("the mail fixtures commit");
            })
            .await;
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

    /// **Declare exactly these kinds, as a store does that loses its set**: each kind named is
    /// declared (or declared again if it was archived) and every other shipped kind is
    /// archived, so a write is judged against `held` alone and an empty list is a store that
    /// holds no kind. Called again with the full list, it is the store with its set back.
    pub async fn declare_only_these_kinds(&self, held: &[&str]) {
        let events = self.read_claims(|state| reconcile_kinds(state, held, &[]));
        self.submit_events(events).await;
    }

    /// **Plant a claim under the key of a thing that was folded into another**, as a raw event
    /// after the merge: the record is homed on the folded object and no merge event lists it.
    /// A write through the verbs cannot make this state, because a write to the folded handle
    /// lands on its survivor; only damage in the log can hold one.
    pub async fn plant_a_claim_under_a_folded_thing(
        &self,
        folded: &jojobot_domain::memory::EntityId,
        content: &str,
    ) {
        use jojobot_domain::log::RecordId;
        use jojobot_domain::log::claims::ClaimBody;
        use jojobot_domain::memory::{FactStatus, Provenance, Standing};

        let home = self
            .read_claims(|state| state.wearer_of(folded.as_str()).cloned())
            .unwrap_or_else(|| panic!("{folded} was worn by an object the State holds"));
        let at = self.clock.now();
        let claim = ClaimBody {
            label: "f100".to_string(),
            home: home.clone(),
            content: content.to_string(),
            details: None,
            provenance: Provenance::Testimony,
            standing: Standing::Settled,
            status: FactStatus::Active,
            recorded_at: self.clock.today_in(&jiff::tz::TimeZone::UTC),
            happened_at: None,
            happened_through: None,
            stale_after: None,
            edge: None,
            derived_from: None,
            refs: Vec::new(),
            stands_for: Vec::new(),
            receipt: None,
            app: None,
            inserted_at: None,
        };
        let record = RecordId(format!("{}/f100", home.0));
        self.submit_events(vec![jojobot_domain::log::claims::import::live(
            ClaimEvent::RecordCreated { record, claim },
            at,
            None,
        )])
        .await;
    }

    /// **Plant a claim that sets one key to a value its kind refuses**, as raw events past the
    /// type check: the claim is created at the thing and one write of `key` follows it,
    /// pointing at `points_at` when the value names a thing. Nothing is decided over the
    /// State, so what the kind refuses to write is held.
    ///
    /// A write through the verbs cannot make this state, because the kind refuses a value
    /// that breaks it; only a store an older build wrote can hold one. A case that needs a
    /// page or a read to answer such a record plants it here.
    pub async fn plant_a_claim_past_the_kind(
        &self,
        subject: &jojobot_domain::memory::EntityId,
        content: &str,
        key: &str,
        value: &str,
        points_at: Option<&jojobot_domain::memory::EntityId>,
    ) {
        use jojobot_domain::log::claims::{ClaimBody, FieldValue, KeyId};
        use jojobot_domain::log::{ObjectId, RecordId};
        use jojobot_domain::memory::{FactStatus, Provenance, Standing, WriteClass};

        let object = |handle: &jojobot_domain::memory::EntityId| -> ObjectId {
            self.read_claims(|state| state.resolve(handle.as_str()).cloned())
                .unwrap_or_else(|| panic!("{handle} is held by the State"))
        };
        let home = object(subject);
        let record = RecordId(format!(
            "planted-{key}-{}",
            self.clock.now().as_nanosecond()
        ));
        let at = self.clock.now();
        let claim = ClaimBody {
            label: format!("planted-{key}"),
            home: home.clone(),
            content: content.to_string(),
            details: None,
            provenance: Provenance::Testimony,
            standing: Standing::Settled,
            status: FactStatus::Active,
            recorded_at: self.clock.today_in(&jiff::tz::TimeZone::UTC),
            happened_at: None,
            happened_through: None,
            stale_after: None,
            edge: None,
            derived_from: None,
            refs: Vec::new(),
            stands_for: Vec::new(),
            receipt: None,
            app: None,
            inserted_at: None,
        };
        let live = |event| jojobot_domain::log::claims::import::live(event, at, None);
        self.submit_events(vec![
            live(ClaimEvent::RecordCreated {
                record: record.clone(),
                claim,
            }),
            live(ClaimEvent::FieldWritten {
                record,
                subject: home,
                key: KeyId(key.to_string()),
                ordinal: 1,
                class: WriteClass::Sets,
                write: FieldValue::Set(value.to_string()),
                targets: points_at.map(object).into_iter().collect(),
            }),
        ])
        .await;
    }

    /// The log under the seam, for a case that reads it back.
    pub fn log(&self) -> &InMemoryLog {
        self.log
            .as_ref()
            .expect("this harness was booted over a store the caller wrapped")
    }

    /// **The port the write verbs commit through**, so a case can wrap it, as a port that
    /// gives way or fails is, and build its own `Writes::over_log(wrapper(port), clock)`
    /// over the State this harness's `reads` answer from.
    pub fn port(&self) -> Arc<dyn WritePort> {
        Arc::new(SeamPort(self.seam.clone()))
    }

    /// **The write verbs of this harness at another clock**: the same seam, writer, lease home
    /// and follower, and a stamp of the clock given. A case that needs writes made on different
    /// days takes one handle for each.
    pub fn writes_at(&self, clock: Clock) -> Writes {
        self.writes_over(self.port(), clock)
    }

    /// **The write verbs of this harness over a port a case wraps**, stamping with `clock`: the
    /// same seam, writer, lease home and follower, and the commits go through the port given, so
    /// a case can fail the ones it names.
    pub fn writes_over(&self, port: Arc<dyn WritePort>, clock: Clock) -> Writes {
        Writes::over_log(port, clock)
            .serialised_by(self.writer.serial())
            .with_lease_home(self.lease_home.clone())
            .with_after_append(Arc::new(self.follower.clone()))
    }

    /// Read the State the seam holds.
    pub fn read_claims<T>(&self, read: impl FnOnce(&State) -> T) -> T {
        self.seam.read_claims(read)
    }

    /// **The ledger of spent request ids over this harness's State**, the port a handler
    /// is built with (`with_requests`) so a call sent again under an id finds the parts and
    /// the spent id the log holds. The write verbs spend ids into the same State.
    pub fn requests(&self) -> Arc<dyn jojobot_domain::request::Requests> {
        self.requests_over(self.port())
    }

    /// The same ledger, with spends passing through the case's faulting port.
    pub fn requests_over(&self, port: Arc<dyn WritePort>) -> Arc<SeamRequests> {
        Arc::new(SeamRequests {
            seam: self.seam.clone(),
            writer: self.writer.clone(),
            clock: self.clock,
            port,
            refusal: std::sync::Mutex::new(None),
            last_fill: std::sync::Mutex::new(None),
        })
    }
}

/// **The request ledger over the State a seam holds**, as production's ledger reads it
/// (`dolt::requests`): a lookup and the parts of an id are answered from the State, and a
/// receipt or a finish is one batch of ledger events appended through the writer. Nothing
/// goes to a store but the log under the seam.
pub struct SeamRequests {
    seam: Arc<Seam>,
    writer: Writer,
    clock: Clock,
    port: Arc<dyn WritePort>,
    /// **One slot shared by every spend on this ledger.** A failed spend writes the
    /// refusal of its rule here and `take_refusal` empties it, so two spends that
    /// fail at once overwrite each other: a case that spends concurrently reads the
    /// refusal of whichever failed last.
    refusal: std::sync::Mutex<Option<String>>,
    last_fill: std::sync::Mutex<Option<jojobot_domain::request::Receipt>>,
}

#[async_trait::async_trait]
impl jojobot_domain::request::testing::SpendRequests for SeamRequests {
    async fn spend(
        &self,
        reservation: jojobot_domain::request::Reservation,
        landed: String,
    ) -> Result<(), jojobot_domain::memory::MemoryError> {
        let (port, at) = (self.port.clone(), self.clock.now());
        let result = self
            .writer
            .run(async move {
                if let Err(error) = port.settle().await {
                    reservation.failed();
                    return Err(error);
                }
                port.submit(Some((reservation, landed)), Vec::new(), Vec::new(), at)
                    .await
            })
            .await;
        *self.refusal.lock().expect("the refusal lock") = match &result {
            Err(jojobot_domain::memory::MemoryError::Refused(words)) => Some(words.clone()),
            _ => None,
        };
        result
    }

    fn take_refusal(&self) -> Option<String> {
        self.refusal.lock().expect("the refusal lock").take()
    }
}

fn ledger_failed(e: crate::ledger_log::LedgerError) -> jojobot_domain::request::RequestError {
    use crate::ledger_log::LedgerError;
    use jojobot_domain::request::RequestError;
    match e {
        LedgerError::Indeterminate => RequestError::Indeterminate,
        other => RequestError::Store(other.to_string()),
    }
}

impl SeamRequests {
    /// The exact generation the served receipt path last filled.
    pub fn last_fill(&self) -> Option<jojobot_domain::request::Receipt> {
        self.last_fill.lock().expect("the receipt lock").clone()
    }

    /// Expire that generation through the log, as retention does.
    pub async fn expire_for_test(&self, receipt: &jojobot_domain::request::Receipt) {
        self.append(vec![
            jojobot_domain::request::events::LedgerEvent::RequestExpired {
                key: receipt
                    .key
                    .clone()
                    .expect("a log receipt carries its generation"),
            },
        ])
        .await
        .expect("the retained request expires");
    }
    /// The identity a handle answers to now, else the newest one that wore it.
    fn actor(
        &self,
        bot: &jojobot_domain::memory::EntityId,
    ) -> Result<Option<jojobot_domain::log::ObjectId>, jojobot_domain::request::RequestError> {
        let mut answered = None;
        let readable = self.seam.read_claims_served(&mut |claims| {
            answered = claims
                .wearer_of(bot.as_str())
                .map(|object| jojobot_domain::log::ObjectId(object.0.clone()));
        });
        if !readable {
            return Err(jojobot_domain::request::RequestError::Store(
                "the claims state is not readable, so a bot's identity cannot be served".into(),
            ));
        }
        Ok(answered)
    }

    /// Append ledger events as a batch of their own, in a job of the writer.
    async fn append(
        &self,
        events: Vec<jojobot_domain::request::events::LedgerEvent>,
    ) -> Result<(), jojobot_domain::request::RequestError> {
        let (seam, now) = (self.seam.clone(), self.clock.now());
        self.writer
            .run(async move {
                seam.settle().await?;
                seam.submit(events, Vec::new(), now).await
            })
            .await
            .map_err(ledger_failed)
    }
}

#[async_trait::async_trait]
impl jojobot_domain::request::Requests for SeamRequests {
    async fn lookup(
        &self,
        bot: &jojobot_domain::memory::EntityId,
        id: &jojobot_domain::request::RequestId,
    ) -> Result<Option<jojobot_domain::request::Stored>, jojobot_domain::request::RequestError>
    {
        let Some(actor) = self.actor(bot)? else {
            return Ok(None);
        };
        let id = jojobot_domain::log::RequestId(id.as_str().to_string());
        let now = self.clock.now();
        Ok(self.seam.read(|state| {
            state
                .lookup(&actor, &id, now)
                .map(|commit| jojobot_domain::request::Stored {
                    verb: commit.request.verb.clone(),
                    digest: commit.request.digest.clone(),
                    landed: commit.landed.clone(),
                    receipt: commit.receipt.clone(),
                })
        }))
    }

    async fn fill(
        &self,
        request: &jojobot_domain::request::Receipt,
        receipt: &str,
    ) -> Result<(), jojobot_domain::request::RequestError> {
        *self.last_fill.lock().expect("the receipt lock") = Some(request.clone());
        let Some(key) = request.key.clone() else {
            return Ok(());
        };
        // Filling an id nobody spent changes nothing, and appends nothing.
        if !self.seam.read(|state| {
            state
                .request(&key)
                .is_some_and(|held| held.committed.is_some())
        }) {
            return Ok(());
        }
        self.append(vec![
            jojobot_domain::request::events::LedgerEvent::RequestReceiptRecorded {
                key,
                receipt: receipt.to_string(),
            },
        ])
        .await
    }

    async fn parts(
        &self,
        bot: &jojobot_domain::memory::EntityId,
        id: &jojobot_domain::request::RequestId,
    ) -> Result<Vec<jojobot_domain::request::PartRow>, jojobot_domain::request::RequestError> {
        let Some(actor) = self.actor(bot)? else {
            return Ok(Vec::new());
        };
        let id = jojobot_domain::log::RequestId(id.as_str().to_string());
        let now = self.clock.now();
        // Oldest first, in the order the parts were written.
        Ok(self.seam.read(|state| {
            state
                .parts(&actor, &id, now)
                .into_iter()
                .map(|part| jojobot_domain::request::PartRow {
                    key: Some(part.request.key.clone()),
                    part: part.name.clone(),
                    verb: part.request.verb.clone(),
                    digest: part.request.digest.clone(),
                    recorded: part.recorded.clone(),
                })
                .collect()
        }))
    }

    async fn finish(
        &self,
        request: &jojobot_domain::request::Receipt,
        receipt: &str,
    ) -> Result<(), jojobot_domain::request::RequestError> {
        use jojobot_domain::request::events::{self, LedgerEvent};
        let Some(key) = request.key.clone() else {
            return Ok(());
        };
        let now = self.clock.now();
        let Some((parts, spent)) = self.seam.read(|state| {
            let held = state.request(&key)?;
            let mut parts: Vec<_> = held
                .parts
                .values()
                .filter(|part| part.expires_at >= now)
                .collect();
            parts.sort_by(|a, b| (a.written_at, &a.name).cmp(&(b.written_at, &b.name)));
            Some((
                parts
                    .into_iter()
                    .map(|part| part.name.clone())
                    .collect::<Vec<_>>(),
                held.committed.is_some(),
            ))
        }) else {
            return Ok(());
        };
        if !spent && parts.is_empty() {
            return Ok(());
        }
        // One row for one id: a second finish keeps the row and takes the newer receipt.
        if spent {
            return self
                .append(vec![LedgerEvent::RequestReceiptRecorded {
                    key,
                    receipt: receipt.to_string(),
                }])
                .await;
        }
        let names = parts
            .iter()
            .map(|name| format!("{name:?}"))
            .collect::<Vec<_>>()
            .join(",");
        self.append(vec![LedgerEvent::RequestCompleted {
            commit: events::Commit {
                request: events::Request {
                    key,
                    verb: request.request.verb.clone(),
                    digest: request.request.digest.clone(),
                },
                landed: format!("{{\"parts\":[{names}]}}"),
                receipt: Some(receipt.to_string()),
                written_at: now,
                expires_at: now + jojobot_domain::request::KEPT_FOR,
            },
            required_parts: parts,
        }])
        .await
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
    use jojobot_domain::memory::MemoryError;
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

    /// **A write made after a read answers lands after the answer.** The hook of a read
    /// runs once the answer is read from the State and before the caller has it, so a
    /// second session's edit falls between a verb's read of a claim and the write that
    /// carries its edit: the answer is the claim as read, and the next read is the claim
    /// as moved.
    #[tokio::test]
    async fn a_write_after_a_read_lands_after_the_answer_it_followed() {
        use jojobot_domain::memory::FactPatch;
        use std::sync::atomic::{AtomicBool, Ordering};

        let harness = LogHarness::boot(&Provisions::default(), &[]).await;
        let homer = EntityId("person:homer".into());
        harness
            .writes
            .add_entity(NewEntity::new(homer.clone(), "Homer", "fixture"))
            .await
            .expect("the entity is added")
            .written()
            .expect("the entity is not blocked");
        let address = harness
            .writes
            .capture(NewFact::about(
                homer.clone(),
                "likes donuts",
                jiff::civil::date(2026, 11, 25),
            ))
            .await
            .expect("the claim is captured")
            .written()
            .expect("the claim is not blocked")
            .address();

        let armed = Arc::new(AtomicBool::new(true));
        let moving = harness.writes.clone();
        let (at, by) = (address.clone(), EntityId("bot:sigma".into()));
        let reads = harness.reads.clone().with_after_read(move |read| {
            let (moving, at, by, armed) = (moving.clone(), at.clone(), by.clone(), armed.clone());
            async move {
                if read == "recall" && armed.swap(false, Ordering::SeqCst) {
                    moving
                        .update_fact(
                            &at,
                            FactPatch {
                                content: Some("likes pretzels".into()),
                                ..Default::default()
                            },
                            &by,
                        )
                        .await
                        .expect("the claim moves");
                }
            }
        });

        let read = reads.recall(&homer).await.expect("the read answers");
        assert_eq!(
            read[0].content, "likes donuts",
            "the answer is the claim as it was read"
        );
        let again = reads.recall(&homer).await.expect("the read answers");
        assert_eq!(
            again[0].content, "likes pretzels",
            "the next read holds the write the hook made"
        );
    }

    /// **A store that loses its set refuses a write as unseeded, and holds it again when the
    /// set is back.** The helper archives every kind not named and declares the ones named, so
    /// an empty list is the store with no kind and the full list is the store as booted.
    #[tokio::test]
    async fn a_store_that_loses_its_kinds_refuses_a_write_and_takes_it_when_they_are_back() {
        let harness = LogHarness::boot(&Provisions::default(), &[]).await;
        let homer = EntityId("person:homer".into());
        harness
            .writes
            .add_entity(NewEntity::new(homer.clone(), "Homer", "fixture"))
            .await
            .expect("the entity is added")
            .written()
            .expect("the entity is not blocked");
        let claim = || {
            NewFact::about(
                homer.clone(),
                "likes donuts",
                jiff::civil::date(2026, 11, 25),
            )
        };

        harness.declare_only_these_kinds(&[]).await;
        let refused = harness.writes.capture(claim()).await;
        assert!(
            matches!(refused, Err(MemoryError::KindsNeverLoaded { .. })),
            "a store that holds no kind refuses the write as unseeded: {refused:?}"
        );

        harness
            .declare_only_these_kinds(&jojobot_domain::memory::kinds::SHIPPED)
            .await;
        harness
            .writes
            .capture(claim())
            .await
            .expect("the capture answers once the set is back")
            .written()
            .expect("the claim is not blocked");
    }

    /// **A claim planted past the kind is held as written, and the verbs still refuse it.**
    /// A write cannot name a bot under `operator` of a topic, because the kind points that
    /// key at a person; only a store an older build wrote holds one. The helper plants it as
    /// raw events, a read serves it, and the same write sent through the verbs is refused as
    /// it always was.
    #[tokio::test]
    async fn a_claim_planted_past_the_kind_is_held_as_written_and_the_verbs_still_refuse_it() {
        use jojobot_domain::memory::Provenance;

        let shipped = jojobot_domain::memory::kinds::shipped_declarations();
        let harness = LogHarness::boot(&Provisions::default(), &shipped).await;
        let instance = EntityId("topic:instance".into());
        let gamma = EntityId("bot:gamma".into());
        for new in [
            NewEntity::new(instance.clone(), "This instance", "fixture"),
            NewEntity::new(gamma.clone(), "Gamma", "fixture"),
            NewEntity::new(EntityId("bot:delta".into()), "Delta", "fixture"),
        ] {
            harness
                .writes
                .add_entity(new)
                .await
                .expect("the entity is added")
                .written()
                .expect("the entity is not blocked");
        }
        let naming = |operator: &str| {
            let mut naming = NewFact::about(
                instance.clone(),
                "who the operator is",
                jiff::civil::date(2026, 3, 4),
            );
            naming.provenance = Provenance::Testimony;
            naming
                .fields
                .insert("operator".to_string(), operator.to_string());
            naming.sets.insert("operator".to_string());
            naming
        };
        let refused = harness.writes.capture(naming("bot:gamma")).await;
        assert!(
            matches!(refused, Err(MemoryError::BreaksType { .. })),
            "the kind refuses a bot as the operator: {refused:?}"
        );

        harness
            .plant_a_claim_past_the_kind(
                &instance,
                "who the operator is",
                "operator",
                "bot:gamma",
                Some(&gamma),
            )
            .await;

        let fields = harness
            .reads
            .fields(&instance)
            .await
            .expect("the reads answer");
        assert_eq!(
            fields.get("operator").map(String::as_str),
            Some("bot:gamma"),
            "the planted claim is what the thing holds: {fields:?}"
        );
        let recalled = harness
            .reads
            .recall(&instance)
            .await
            .expect("the reads answer");
        assert!(
            recalled
                .iter()
                .any(|fact| fact.content == "who the operator is"),
            "the planted claim is served as a claim: {recalled:?}"
        );
        let again = harness.writes.capture(naming("bot:delta")).await;
        assert!(
            matches!(again, Err(MemoryError::BreaksType { .. })),
            "the verbs still refuse it after the plant: {again:?}"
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
            async fn settle(&self) -> Result<(), jojobot_domain::memory::MemoryError> {
                self.0.settle().await
            }
            async fn submit(
                &self,
                receipt: Option<(Reservation, String)>,
                ledger: Vec<LedgerEvent>,
                claims: Vec<jojobot_domain::log::Event<ClaimEvent>>,
                at: jiff::Timestamp,
            ) -> Result<(), jojobot_domain::memory::MemoryError> {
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

    /// **An append the log refuses leaves nothing behind.** The fault is the log's own
    /// definitely-not-committed answer: the write fails, the entity is not listed, and the same
    /// write lands once the fault, which is taken once, is gone.
    #[tokio::test]
    async fn a_refused_append_leaves_nothing_and_the_next_write_lands() {
        use jojobot_domain::log::testing::{Fault, FaultLog};
        let log = InMemoryLog::default();
        let harness = LogHarness::boot_over(log.clone(), &Provisions::default(), &[]).await;
        let marge = EntityId("person:marge".into());
        log.inject(Fault::BetweenMembers).await;
        let refused = harness
            .writes
            .add_entity(NewEntity::new(marge.clone(), "Marge", "fixture"))
            .await;
        assert!(
            matches!(refused, Err(MemoryError::Store(_))),
            "a refused append is a plain store failure: {refused:?}"
        );
        let listed = |harness: &LogHarness| {
            let reads = harness.reads.clone();
            let marge = marge.clone();
            async move {
                reads
                    .list_entities(None)
                    .await
                    .expect("the list answers")
                    .iter()
                    .any(|entity| entity.id == marge)
            }
        };
        assert!(!listed(&harness).await, "the refused write left no entity");
        harness
            .writes
            .add_entity(NewEntity::new(marge.clone(), "Marge", "fixture"))
            .await
            .expect("the entity is added once the fault is gone")
            .written()
            .expect("the entity is not blocked");
        assert!(listed(&harness).await, "the write that followed landed");
    }

    /// **A commit whose answer is delayed is indeterminate to the caller.** The log holds the
    /// batch back and answers neither way; the write says it does not know, and the State has
    /// not seen the entity.
    #[tokio::test]
    async fn a_delayed_commit_is_indeterminate_and_not_yet_in_the_state() {
        use jojobot_domain::log::testing::{Fault, FaultLog};
        let log = InMemoryLog::default();
        let harness = LogHarness::boot_over(log.clone(), &Provisions::default(), &[]).await;
        let marge = EntityId("person:marge".into());
        log.inject(Fault::DelayedCommit).await;
        let delayed = harness
            .writes
            .add_entity(NewEntity::new(marge.clone(), "Marge", "fixture"))
            .await;
        assert!(
            matches!(delayed, Err(MemoryError::Indeterminate)),
            "a delayed commit is indeterminate: {delayed:?}"
        );
        assert!(
            !harness
                .reads
                .list_entities(None)
                .await
                .expect("the list answers")
                .iter()
                .any(|entity| entity.id == marge),
            "the State holds nothing of a commit that has not happened"
        );
    }

    /// **An acknowledgement that never comes leaves the caller waiting, and the batch is in the
    /// log.** The append happens and its answer is cancelled: the write does not return, the
    /// log reports the answer pending, and the batch is held.
    #[tokio::test]
    async fn a_cancelled_acknowledgement_leaves_the_write_waiting_with_the_batch_held() {
        use jojobot_domain::log::testing::{Fault, FaultLog};
        let log = InMemoryLog::default();
        let harness = LogHarness::boot_over(log.clone(), &Provisions::default(), &[]).await;
        let before = log
            .read_from(Position(0), 100)
            .await
            .expect("the log reads")
            .len();
        log.inject(Fault::CancelledAcknowledgement).await;
        let waiting = tokio::time::timeout(
            std::time::Duration::from_millis(300),
            harness.writes.add_entity(NewEntity::new(
                EntityId("person:marge".into()),
                "Marge",
                "fixture",
            )),
        )
        .await;
        assert!(waiting.is_err(), "the write is still waiting: {waiting:?}");
        log.acknowledgement_pending().await;
        assert_eq!(
            log.read_from(Position(0), 100)
                .await
                .expect("the log reads")
                .len(),
            before + 1,
            "the batch whose answer was cancelled is held by the log"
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

    /// **The ledger the harness serves reads the ids its writes spend.** A write under an
    /// id spends it in its own batch; the ledger answers a lookup of the id under the
    /// bot, says what the write landed, takes the receipt a `fill` records and answers a
    /// repeat from it. An id nobody spent is not found.
    #[tokio::test]
    async fn the_ledger_of_the_harness_reads_the_ids_its_writes_spend() {
        use jojobot_domain::request::{self, RequestId};

        let harness = LogHarness::boot(&Provisions::default(), &[]).await;
        let homer_bot = EntityId("bot:gamma".into());
        let homer = EntityId("person:homer".into());
        for (handle, name) in [(&homer_bot, "Gamma"), (&homer, "Homer")] {
            harness
                .writes
                .add_entity(NewEntity::new(handle.clone(), name, "fixture"))
                .await
                .expect("the entity is added")
                .written()
                .expect("the entity is not blocked");
        }
        let ledger = harness.requests();
        let id = RequestId::parse("alpha").expect("a good id");
        assert!(
            ledger
                .lookup(&homer_bot, &id)
                .await
                .expect("the ledger reads")
                .is_none(),
            "an id nobody spent is not found"
        );

        let scope = request::Scope::new(request::Request {
            bot: homer_bot.clone(),
            id: id.clone(),
            verb: "set_prose".into(),
            digest: "digest-alpha".into(),
        });
        request::within(
            scope.clone(),
            request::armed(async {
                harness
                    .writes
                    .set_prose(&homer, "Homer keeps bees.", None)
                    .await
            }),
        )
        .await
        .expect("the page commits");
        assert!(scope.was_spent(), "the write spent its id");

        let stored = ledger
            .lookup(&homer_bot, &id)
            .await
            .expect("the ledger reads")
            .expect("the spent id is found");
        assert_eq!(stored.verb, "set_prose");
        assert_eq!(stored.landed, r#"{"handle":"person:homer"}"#);
        assert!(stored.receipt.is_none(), "no answer is filled yet");

        ledger
            .fill(&scope.receipt(), "the answer")
            .await
            .expect("the receipt is recorded");
        let filled = ledger
            .lookup(&homer_bot, &id)
            .await
            .expect("the ledger reads")
            .expect("the spent id is found");
        assert_eq!(filled.receipt.as_deref(), Some("the answer"));
        assert!(
            ledger
                .parts(&homer_bot, &id)
                .await
                .expect("the ledger reads")
                .is_empty(),
            "a whole write has no parts"
        );
    }

    /// A person with a bot to write as.
    async fn a_person_and_a_writer(harness: &LogHarness, person: &str, name: &str) -> EntityId {
        for (handle, name) in [("bot:gamma", "Gamma"), (person, name)] {
            if harness.reads.fields(&EntityId(handle.into())).await.is_ok() {
                continue;
            }
            harness
                .writes
                .add_entity(NewEntity::new(EntityId(handle.into()), name, "fixture"))
                .await
                .expect("the entity is added")
                .written()
                .expect("the entity is not blocked");
        }
        EntityId(person.into())
    }

    /// **Taking back the newer write of a key brings the older one back.** The key is held by
    /// the newest write of it that still stands, so a retraction of the newest leaves the
    /// older write as what the thing holds.
    #[tokio::test]
    async fn retracting_the_newer_write_of_a_key_brings_the_older_back() {
        let harness = LogHarness::boot(&Provisions::default(), &[]).await;
        let lisa = a_person_and_a_writer(&harness, "person:lisa", "Lisa").await;
        let nickname = |value: &str| NewFact {
            sets: ["nickname".to_string()].into(),
            fields: [("nickname".to_string(), value.to_string())].into(),
            ..NewFact::about(
                lisa.clone(),
                format!("called {value}"),
                jiff::civil::date(2026, 9, 1),
            )
        };
        harness
            .writes
            .capture(nickname("Lis"))
            .await
            .expect("captured")
            .written()
            .expect("not blocked");
        let newer = harness
            .writes
            .capture(nickname("Lise"))
            .await
            .expect("captured")
            .written()
            .expect("not blocked");
        let held = |harness: &LogHarness| {
            let reads = harness.reads.clone();
            let lisa = lisa.clone();
            async move { reads.fields(&lisa).await.expect("the thing reads")["nickname"].clone() }
        };
        assert_eq!(
            held(&harness).await,
            "Lise",
            "the newest write is what the thing holds"
        );

        harness
            .writes
            .retract(
                &newer.address(),
                Some("never said"),
                jiff::civil::date(2026, 9, 2),
                &EntityId("bot:gamma".into()),
                None,
            )
            .await
            .expect("the claim is taken back");
        assert_eq!(
            held(&harness).await,
            "Lis",
            "the older write stands again once the newer is taken back"
        );
    }

    /// **A write whose caller is dropped after the commit is still served and still told to the
    /// index.** The write's work is owned by the writer: a caller that stops waiting once the
    /// batch is on the log cannot cut what follows the commit, and a search finds the write.
    #[tokio::test]
    async fn a_write_whose_caller_was_dropped_after_the_commit_still_reaches_the_index() {
        use jojobot_domain::log::claims::{ClaimsLender, WritePort};
        use jojobot_domain::memory::search::{Hit, Search, SearchQuery};
        use std::sync::atomic::{AtomicUsize, Ordering};

        /// A port that holds every commit after it landed, until the case lets it go.
        struct HoldsAfterTheCommit {
            inner: Arc<dyn WritePort>,
            landed: Arc<AtomicUsize>,
            held: Arc<tokio::sync::Semaphore>,
        }
        impl ClaimsLender for HoldsAfterTheCommit {
            fn lend(&self, read: &mut dyn FnMut(&State)) -> bool {
                self.inner.lend(read)
            }
        }
        #[async_trait::async_trait]
        impl WritePort for HoldsAfterTheCommit {
            async fn settle(&self) -> Result<(), MemoryError> {
                self.inner.settle().await
            }
            fn needs_the_writer(&self) -> bool {
                self.inner.needs_the_writer()
            }
            async fn submit(
                &self,
                receipt: Option<(jojobot_domain::request::Reservation, String)>,
                ledger: Vec<jojobot_domain::request::events::LedgerEvent>,
                claims: Vec<Event<ClaimEvent>>,
                at: jiff::Timestamp,
            ) -> Result<(), MemoryError> {
                self.inner.submit(receipt, ledger, claims, at).await?;
                self.landed.fetch_add(1, Ordering::SeqCst);
                self.held
                    .acquire()
                    .await
                    .expect("the hold is never closed")
                    .forget();
                Ok(())
            }
            fn app_attempt(
                &self,
                key: &jojobot_domain::request::events::AppKey,
            ) -> Result<Option<(String, jojobot_domain::app::AppReceipt)>, MemoryError>
            {
                self.inner.app_attempt(key)
            }
        }

        let harness = LogHarness::boot(&Provisions::default(), &[]).await;
        let indexed = harness.indexed().await;
        let retrieval = crate::search::Retrieval::new(indexed.index(), Vec::new());
        let landed = Arc::new(AtomicUsize::new(0));
        let held = Arc::new(tokio::sync::Semaphore::new(0));
        let hanging = Writes::over_log(
            Arc::new(HoldsAfterTheCommit {
                inner: harness.port(),
                landed: landed.clone(),
                held: held.clone(),
            }),
            Clock::Real,
        )
        .serialised_by(harness.writer().serial())
        .with_after_append(Arc::new(harness.follower.clone()));

        let marge = EntityId("person:marge".into());
        let call = {
            let (hanging, marge) = (hanging.clone(), marge.clone());
            tokio::spawn(async move {
                hanging
                    .add_entity(NewEntity::new(marge, "Marge", "fixture"))
                    .await
            })
        };
        for _ in 0..1000 {
            if landed.load(Ordering::SeqCst) >= 1 {
                break;
            }
            tokio::task::yield_now().await;
        }
        assert_eq!(landed.load(Ordering::SeqCst), 1, "the batch is on the log");
        call.abort();
        let _ = call.await;
        held.add_permits(1);
        harness.writer().run(async {}).await;

        let found = |hits: &[Hit]| {
            hits.iter().any(
                |hit| matches!(hit, Hit::Entity { entity, .. } if entity.id.as_str() == "person:marge"),
            )
        };
        let mut hits = Vec::new();
        for _ in 0..50 {
            hits = retrieval
                .search(&SearchQuery::text("Marge"))
                .await
                .expect("search ok");
            if found(&hits) {
                break;
            }
            tokio::task::yield_now().await;
        }
        assert!(
            found(&hits),
            "the write whose caller was dropped is told to the index: {hits:?}"
        );
        assert!(
            harness.reads.fields(&marge).await.is_ok(),
            "and is served by the reads"
        );
    }

    /// **A rename and a merge publish both things they touch, that a handle moved, and the things
    /// that hold either name.** A subscriber of the writer hears it once the write's job has
    /// finished, with the count of landed writes moving by one.
    #[tokio::test]
    async fn a_rename_and_a_merge_publish_what_they_touched_and_that_a_handle_moved() {
        use crate::writer::publish::{Change, Subscriber};
        #[derive(Default)]
        struct Records(std::sync::Mutex<Vec<Change>>);
        #[async_trait::async_trait]
        impl Subscriber for Records {
            async fn changed(&self, changes: &[Change]) {
                self.0.lock().expect("the list").extend_from_slice(changes);
            }
        }
        // The changes of the things a write touched, in order.
        let things = |records: &Records| {
            records
                .0
                .lock()
                .expect("the list")
                .iter()
                .filter_map(|change| match change {
                    Change::Things {
                        touched,
                        names_changed,
                        generation,
                    } => Some((touched.clone(), *names_changed, *generation)),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };

        let harness = LogHarness::boot(&Provisions::default(), &[]).await;
        let lisa = a_person_and_a_writer(&harness, "person:lisa", "Lisa").await;
        let bart = a_person_and_a_writer(&harness, "person:bart", "Bart").await;
        let ralph = a_person_and_a_writer(&harness, "person:ralph", "Ralph").await;
        // Ralph holds a field whose value is Lisa's handle, so he holds her name.
        harness
            .writes
            .capture(NewFact {
                sets: ["likes".to_string()].into(),
                fields: [("likes".to_string(), lisa.to_string())].into(),
                ..NewFact::about(ralph.clone(), "likes her", jiff::civil::date(2026, 9, 1))
            })
            .await
            .expect("captured")
            .written()
            .expect("not blocked");

        let records = Arc::new(Records::default());
        harness
            .writer()
            .subscribe_borrowed(Arc::downgrade(&records) as std::sync::Weak<dyn Subscriber>);
        let before = things(&records).len();

        harness
            .writes
            .rename_entity(
                &lisa,
                &EntityId("person:milhouse".into()),
                None,
                jiff::civil::date(2026, 9, 2),
                jojobot_domain::memory::Override::none(),
                None,
            )
            .await
            .expect("the rename lands")
            .written()
            .expect("not blocked");
        let renamed = things(&records);
        assert_eq!(renamed.len(), before + 1, "one publication for the rename");
        let (touched, names_changed, generation) = renamed.last().cloned().expect("a change");
        assert!(names_changed, "a rename says a handle moved");
        assert!(
            touched.contains(&EntityId("person:milhouse".into())) && touched.contains(&ralph),
            "the renamed thing and the thing that holds its name are published: {touched:?}"
        );

        harness
            .writes
            .merge(
                &bart,
                &EntityId("person:milhouse".into()),
                Some("filed twice"),
                jiff::civil::date(2026, 9, 3),
                &EntityId("bot:gamma".into()),
                None,
            )
            .await
            .expect("the merge lands");
        let merged = things(&records);
        assert_eq!(
            merged.len(),
            renamed.len() + 1,
            "one publication for the merge"
        );
        let (touched, names_changed, later) = merged.last().cloned().expect("a change");
        assert!(names_changed, "a merge says a handle moved");
        assert!(
            touched.contains(&EntityId("person:milhouse".into())),
            "the survivor of the merge is published: {touched:?}"
        );
        assert!(
            later > generation,
            "the count of landed writes moves with each"
        );
    }

    /// **A declaration that makes a key a counter refreshes the document of each thing that
    /// holds the key.** The key was held by its newest write, and a summing declaration folds
    /// it again to the sum of its writes, so the document the index holds for the thing says
    /// a value the thing no longer holds until the declaration publishes the holders.
    #[tokio::test]
    async fn declaring_a_key_a_counter_refreshes_the_documents_of_its_holders() {
        use jojobot_domain::memory::search::{HeldField, Search, SearchQuery};
        use jojobot_domain::memory::types::{DeclaredType, Field};

        let harness = LogHarness::boot(&Provisions::default(), &[]).await;
        let lisa = a_person_and_a_writer(&harness, "person:lisa", "Lisa").await;
        for (count, said) in [("1", "one donut"), ("2", "two donuts")] {
            harness
                .writes
                .capture(NewFact {
                    sets: ["donuts".to_string()].into(),
                    fields: [("donuts".to_string(), count.to_string())].into(),
                    ..NewFact::about(lisa.clone(), said, jiff::civil::date(2026, 9, 1))
                })
                .await
                .expect("the claim lands");
        }
        let indexed = harness.indexed().await;
        let retrieval = crate::search::Retrieval::new(indexed.index(), Vec::new());
        let holding = |value: &str| SearchQuery {
            holding: vec![HeldField {
                key: "donuts".to_string(),
                value: Some(value.to_string()),
            }],
            ..SearchQuery::default()
        };
        let found = |hits: &[jojobot_domain::memory::search::Hit]| {
            hits.iter().any(|hit| {
                matches!(hit, jojobot_domain::memory::search::Hit::Entity { entity, .. } if entity.id == lisa)
            })
        };
        let before = retrieval.search(&holding("2")).await.expect("search ok");
        assert!(
            found(&before),
            "the newest write is what she holds: {before:?}"
        );

        harness
            .writes
            .declare_type(
                DeclaredType::new("donut-eaten", vec![Field::summing("donuts")]),
                None,
            )
            .await
            .expect("the declaration lands");
        assert_eq!(
            harness
                .reads
                .fields(&lisa)
                .await
                .expect("the State reads")
                .get("donuts")
                .map(String::as_str),
            Some("3"),
            "the State folds the key to the sum of its writes"
        );

        let mut hits = Vec::new();
        for _ in 0..50 {
            hits = retrieval.search(&holding("3")).await.expect("search ok");
            if found(&hits) {
                break;
            }
            tokio::task::yield_now().await;
        }
        assert!(
            found(&hits),
            "she holds the sum once the key is a counter, and the index says so: {hits:?}"
        );
    }

    /// **A merge takes the folded thing out of the index.** The write publishes the things it
    /// touched; the folded thing is one of them, so the index reads it again, finds it served
    /// as the survivor and drops the document it held under the folded name.
    #[tokio::test]
    async fn a_merge_takes_the_folded_thing_out_of_the_index() {
        use jojobot_domain::memory::search::{Hit, Search, SearchQuery};

        let harness = LogHarness::boot(&Provisions::default(), &[]).await;
        let lisa = a_person_and_a_writer(&harness, "person:lisa", "Lisa").await;
        let bart = a_person_and_a_writer(&harness, "person:bart", "Bart").await;
        let indexed = harness.indexed().await;
        let retrieval = crate::search::Retrieval::new(indexed.index(), Vec::new());
        let entity_ids = |hits: &[Hit]| {
            hits.iter()
                .filter_map(|hit| match hit {
                    Hit::Entity { entity, .. } => Some(entity.id.clone()),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let before = retrieval
            .search(&SearchQuery::text("Bart"))
            .await
            .expect("search before the merge");
        assert_eq!(entity_ids(&before), vec![bart.clone()]);
        harness
            .writes
            .merge(
                &bart,
                &lisa,
                Some("filed twice"),
                jiff::civil::date(2026, 9, 3),
                &EntityId("bot:gamma".into()),
                None,
            )
            .await
            .expect("the merge lands");

        let folded_hit = |hits: &[Hit]| {
            hits.iter()
                .any(|hit| matches!(hit, Hit::Entity { entity, .. } if entity.id == bart))
        };
        let survivor_hit = |hits: &[Hit]| {
            hits.iter()
                .any(|hit| matches!(hit, Hit::Entity { entity, .. } if entity.id == lisa))
        };
        let mut hits = Vec::new();
        for _ in 0..50 {
            hits = retrieval
                .search(&SearchQuery::text("Bart"))
                .await
                .expect("search ok");
            if !folded_hit(&hits) && survivor_hit(&hits) {
                break;
            }
            tokio::task::yield_now().await;
        }
        assert!(
            !folded_hit(&hits),
            "the folded thing is not a hit of its own after the merge: {hits:?}"
        );
        assert!(
            survivor_hit(&hits),
            "the same search finds the survivor after the merge: {hits:?}"
        );
        assert_eq!(
            entity_ids(&hits),
            vec![lisa],
            "the same answer contains exactly the survivor's entity document"
        );
    }
}
