//! **Memory's test fixtures** — the arguments a verb takes, the entities a test
//! needs standing, and the doubles that make a store behave badly on purpose.
//!
//! Named for the context they belong to, mirroring `jojobot_domain::memory::
//! testing`. What builds a handler lives in [`crate::harness`]; what is ABOUT
//! Memory lives here.

use super::*;
use crate::harness::*;
use jojobot_domain::memory::search::RankedPage;
use std::sync::Mutex;

impl Default for SpySearch {
    fn default() -> Self {
        SpySearch {
            seen: Mutex::new(None),
            hits: Mutex::new(Vec::new()),
            coverage: Coverage::Loaded,
            memory: Coverage::Loaded,
            session: Coverage::Loaded,
        }
    }
}

impl SpySearch {
    pub(crate) fn answering(hits: Vec<Hit>) -> Self {
        SpySearch {
            hits: Mutex::new(hits),
            ..Default::default()
        }
    }

    /// A search port at a given mail coverage — the states a degraded index
    /// reports.
    pub(crate) fn covering(coverage: Coverage, hits: Vec<Hit>) -> Self {
        SpySearch {
            hits: Mutex::new(hits),
            coverage,
            ..Default::default()
        }
    }

    /// A search port whose MEMORY half is degraded — an index that could not
    /// re-read a document it wrote, or whose boot scan failed.
    pub(crate) fn over_memory(memory: Coverage, hits: Vec<Hit>) -> Self {
        SpySearch {
            hits: Mutex::new(hits),
            memory,
            ..Default::default()
        }
    }

    /// A search port whose mailbox world was never readable — the state an
    /// index is in when the boot scan of the board failed and nothing has
    /// indexed a message since.
    pub(crate) fn with_no_mail_indexed() -> Self {
        Self::covering(Coverage::Unread, Vec::new())
    }

    /// A search port whose SESSIONS half is degraded — a read that could not
    /// reach the store, with the last good index left standing.
    pub(crate) fn over_sessions(session: Coverage, hits: Vec<Hit>) -> Self {
        SpySearch {
            hits: Mutex::new(hits),
            session,
            ..Default::default()
        }
    }

    /// The hits this port answers with from now on, for a case whose hits are
    /// records the case itself has just written.
    pub(crate) fn answer_with(&self, hits: Vec<Hit>) {
        *self.hits.lock().unwrap() = hits;
    }

    pub(crate) fn query(&self) -> SearchQuery {
        self.seen
            .lock()
            .unwrap()
            .clone()
            .expect("search must have reached the port")
    }

    /// **Whether anything ever asked this port a question.** The same signal
    /// [`SpySearch::query`] leans on, without the panic — for a case whose
    /// whole point is that the port was never reached.
    pub(crate) fn reached(&self) -> bool {
        self.seen.lock().unwrap().is_some()
    }
}

#[async_trait::async_trait]
impl Search for SpySearch {
    async fn search_page(&self, query: &SearchQuery) -> Result<RankedPage, MemoryError> {
        *self.seen.lock().unwrap() = Some(query.clone());
        // The count describes every match; the page carries only its best hits.
        let hits = self.hits.lock().unwrap();
        Ok(RankedPage {
            total: hits.len(),
            hits: hits.iter().take(query.limit).cloned().collect(),
        })
    }

    fn mail_coverage(&self) -> Coverage {
        self.coverage
    }

    fn memory_coverage(&self) -> Coverage {
        self.memory
    }

    fn session_coverage(&self) -> Coverage {
        self.session
    }
}

/// A [`Search`] double: it records the query it was handed and answers with
/// canned hits. On this path the MCP layer's whole job is translating
/// arguments into a query and hits into JSON, and that is exactly what this
/// pins — the ranking and matching are the index's tests, not these.
pub(crate) struct SpySearch {
    seen: Mutex<Option<SearchQuery>>,
    hits: Mutex<Vec<Hit>>,
    /// How much of the mail board this double claims to hold. Default
    /// loaded: an index that has read the board is the ordinary case, and
    /// the degraded ones are worth writing down at a call site.
    coverage: Coverage,
    /// The same, for the memory half.
    memory: Coverage,
    /// The same, for the sessions half.
    session: Coverage,
}

pub(crate) fn capture_args(subject: &str, content: &str) -> CaptureArgs {
    CaptureArgs {
        override_token: None,
        override_reason: None,
        tick: None,
        entries: None,
        ticks: None,
        subject: subject.into(),
        content: content.into(),
        details: None,
        provenance: None,
        standing: None,
        recorded_at: None,
        happened_at: None,
        happened_through: None,
        shape: None,
        object: None,
        derived_from: None,
        fields: None,
        sets: None,
        sets_add: None,
        sets_remove: None,
        refs: None,
        check_in: None,
        sid: Some(crate::harness::TEST_SID.into()),
        stale_after: None,
        receipt: None,
        drop: None,
        drop_because: None,
        after: None,
        borrow: None,
        request_id: None,
    }
}

/// **The whole-page query**: one handle, its records, no walk. What `recall`
/// answered before it could walk, and still the commonest thing asked of it.
///
/// **It asks for the records explicitly**, since they are off by default: a
/// case that asserts on what a claim SAYS has to ask for the claim.
pub(crate) fn recall_args(subject: &str) -> RecallArgs {
    RecallArgs {
        subject: Some(subject.into()),
        facts: Some(true),
        ..Default::default()
    }
}

pub(crate) fn update_args(address: &str) -> UpdateFactArgs {
    UpdateFactArgs {
        override_token: None,
        override_reason: None,
        request_id: None,
        address: address.into(),
        fields: None,
        sets: None,
        sets_add: None,
        sets_remove: None,
        clear_fields: None,
        content: None,
        details: None,
        recorded_at: None,
        happened_at: None,
        clear_happened_at: None,
        happened_through: None,
        clear_happened_through: None,
        status: None,
        standing: None,
        provenance: None,
        confirmed_by_user: None,
        shape: None,
        object: None,
        stale_after: None,
        receipt: None,
        clear_stale_after: None,
        derived_from: None,
        clear_derived_from: None,
        stands_for: None,
        clear_stands_for: None,
        clear_edge: None,
        keep: None,
        find: None,
        replace: None,
        field: None,
        after: None,
        expected_revision: None,
        sid: Some(crate::harness::TEST_SID.into()),
    }
}

/// Make sure a handle names an entity, so the write guard's **existence
/// gate** is not what a spec about something else trips over. Idempotent —
/// an add that comes back blocked means it is already there.
pub(crate) async fn ensure(jojobot: &Jojobot, handle: &str) {
    let id = EntityId::person(handle);
    let kind = id.kind().expect("test handles are well-formed");
    add_fixture(
        jojobot,
        AddEntityArgs {
            request_id: None,
            kind: kind.as_token().into(),
            handle: id.slug().into(),
            name: id.slug().into(),
            aliases: None,
            source: "test-fixture".into(),
            crm: None,
            boot: None,
            parent: None,
            root: None,
            sets: None,
            override_token: None,
            override_reason: None,
            // The handler's own registry, for the same reason `make_bot` uses
            // it: a bare-registry test must be able to provision a subject.
            sid: Some(crate::harness::writing_as(jojobot)),
        },
    )
    .await;
}

/// [`ensure`], attributed to a session. Beats are written for whoever the
/// session names, so a spec that reads them back must provision as that session.
pub(crate) async fn ensure_as(jojobot: &Jojobot, sid: &str, handle: &str) {
    let id = EntityId::person(handle);
    let kind = id.kind().expect("test handles are well-formed");
    add_fixture(
        jojobot,
        AddEntityArgs {
            sid: Some(sid.to_string()),
            ..add_args(kind.as_token(), id.slug(), id.slug())
        },
    )
    .await;
}

/// **Create a fixture the way a bot that insists does.** A fixture's name is its
/// slug, so two of one family (`contract-view-filter-routine`,
/// `contract-view-filter-owner`) share rare words and the shared-word reason
/// refuses the second. No case that provisions this way is about that refusal,
/// so the refusal is lifted with the token it minted and a reason. Any other
/// refusal is left as it came: an add that comes back blocked means the thing
/// is already there.
async fn add_fixture(jojobot: &Jojobot, args: AddEntityArgs) {
    let result = jojobot
        .add_entity(Parameters(AddEntityArgs {
            override_token: args.override_token.clone(),
            override_reason: args.override_reason.clone(),
            request_id: args.request_id.clone(),
            kind: args.kind.clone(),
            handle: args.handle.clone(),
            name: args.name.clone(),
            aliases: args.aliases.clone(),
            source: args.source.clone(),
            crm: args.crm.clone(),
            boot: args.boot.clone(),
            parent: args.parent.clone(),
            root: args.root,
            sets: args.sets.clone(),
            sid: args.sid.clone(),
        }))
        .await
        .expect("add_entity call ok");
    let body = json_of(&result);
    let by_shared_words = body["status"] == "blocked"
        && body["candidates"].as_array().is_some_and(|found| {
            !found.is_empty() && found.iter().all(|c| c["reason"] == "shared-word")
        });
    if !by_shared_words {
        return;
    }
    let advice = body["how_to_proceed"].as_str().unwrap_or_default();
    let marker = "override_token: \"";
    let from = advice.find(marker).expect("the refusal names its token") + marker.len();
    let token = &advice[from..from + advice[from..].find('"').expect("the token ends")];
    jojobot
        .add_entity(Parameters(AddEntityArgs {
            override_token: Some(token.to_string()),
            override_reason: Some("a fixture of the same family".into()),
            ..args
        }))
        .await
        .expect("add_entity call ok");
}

/// [`capture_ok`], attributed to a session — same reason.
pub(crate) async fn capture_as(
    jojobot: &Jojobot,
    sid: &str,
    args: CaptureArgs,
) -> serde_json::Value {
    capture_ok(
        jojobot,
        CaptureArgs {
            sid: Some(sid.to_string()),
            ..args
        },
    )
    .await
}

/// Capture through the handler, expecting the guard to wave it through —
/// provisioning the subject and any edge object first, because every write
/// that names an entity now requires one that exists.
pub(crate) async fn capture_ok(jojobot: &Jojobot, args: CaptureArgs) -> serde_json::Value {
    ensure(jojobot, &args.subject).await;
    if let Some(object) = args.object.as_deref() {
        ensure(jojobot, object).await;
    }
    let result = jojobot.capture(Parameters(args)).await.expect("capture ok");
    let body = json_of(&result);
    assert_ne!(body["status"], "blocked", "the guard blocked: {body}");
    body
}

/// What a thing holds, folded, as `recall` renders it.
pub(crate) async fn fields_of(jojobot: &Jojobot, subject: &str) -> serde_json::Value {
    let body = json_of(
        &jojobot
            .recall(Parameters(recall_args(subject)))
            .await
            .expect("recall ok"),
    );
    body["objects"][0]["fields"].clone()
}

/// The `address` field of a rendered fact — every read carries one.
pub(crate) fn address_of(fact: &serde_json::Value) -> String {
    fact["address"]
        .as_str()
        .expect("every fact on the wire carries its address")
        .to_string()
}

pub(crate) fn add_args(kind: &str, handle: &str, name: &str) -> AddEntityArgs {
    AddEntityArgs {
        request_id: None,
        kind: kind.into(),
        handle: handle.into(),
        name: name.into(),
        aliases: None,
        source: "user-named".into(),
        crm: None,
        boot: None,
        parent: None,
        root: None,
        sets: None,
        override_token: None,
        override_reason: None,
        sid: Some(crate::harness::TEST_SID.into()),
    }
}

pub(crate) fn search_args() -> SearchArgs {
    SearchArgs {
        details: None,
        review_marks: None,
        answers_type: None,
        query: None,
        kind: None,
        status: None,
        provenance: None,
        standing: None,
        subject: None,
        edge: None,
        include_mail: None,
        include_links: None,
        include_history: None,
        limit: None,
        offset: None,
        clock: None,
        sid: None,
        reship: None,
        fits_type: None,
    }
}

/// **Why a store write fails**, for [`Down::WritesAfter`]: a store that could not
/// be reached, stored damage a person must repair, or a write the store's
/// constraints refused. Each wears a different word.
#[derive(Clone, Copy)]
pub(crate) enum Cause {
    Outage,
    Damage(&'static str),
    Refusal(&'static str),
    /// A write that met another at the same instant: the caller sends it again.
    Conflict,
}

/// **Which ONE read or write a pair of handlers cannot do.** One at a time, because a
/// port that failed wholesale could not say which read the surface under test
/// actually depends on.
pub(crate) enum Down {
    /// A claim read, the one a guard on the record's own fields depends on
    /// before it lets a retraction or an archive through.
    Recall,
    /// A claim read that fails with something other than a store error: the
    /// kind set was never loaded, so no handle can be read. The guard above
    /// has to refuse on this too, because it cannot say a record carries no
    /// role field when it could not read the record.
    RecallNeverLoaded,
    /// Every write of a claim: a capture and an edit both fail with a store
    /// error, while every read answers.
    Writes,
    /// **The instance's own record is not to be read.** A read of its fields
    /// panics, and every other read answers: the stand-in for a call that must
    /// not spend a read on the zone it has no use for. A failure would not do,
    /// because the zone read swallows one and answers as if no zone were set.
    InstanceRecord,
    /// **The type roster reads until a declaration lands, and not after it**: the
    /// flag is set by the write, and every read of the roster once it is set fails
    /// with a store error. The stand-in for a read that fails right after a write.
    TypeRosterAfterDeclare(
        Arc<std::sync::atomic::AtomicBool>,
        Arc<std::sync::atomic::AtomicUsize>,
    ),
    /// **The fields of ONE handle cannot be read**: that handle's read fails with
    /// a store error, and the fields of every other handle answer.
    FieldsOf(&'static str),
    /// **The entity index cannot be read**: every listing fails with a store error, and
    /// every other read answers. The one read ownership of a view depends on.
    EntityIndex,
    /// **The scan of ONE handle cannot be read**: that handle's entity scan fails with a
    /// store error, and every other read answers.
    ScanOf(&'static str),
    /// **The listing of ONE kind cannot be read**: a listing that names this kind token
    /// fails with a store error, and a listing of any other kind or of all of them answers.
    ListingKind(&'static str),
    /// **Claim writes stop landing after a number of them**: the first `allowed`
    /// captures answer and every later one fails with a store error, while every
    /// read answers. A batch cut partway through is this. The third part is
    /// the cause of the failure.
    WritesAfter(usize, Cause),
    /// **A role cannot be released**: an edit that carries a release move fails
    /// with a store error, and every other read and write answers.
    RoleRelease,
    /// **Every role but the one named cannot be released**: an edit that carries
    /// a release move for any other role fails with a store error, so a holder of
    /// two roles loses only the named one.
    RoleReleaseExcept(&'static str),
    /// **Only the role named cannot be released**: the release of any other role
    /// lands, so a holder of two roles keeps just the named one.
    RoleReleaseOnly(&'static str),
    /// **Nothing fails.** The healthy half of a pair that needs both halves to
    /// be the same kind of store.
    Nothing,
    /// **What was built on a record is not to be read.** The read panics, and
    /// every other read answers: the stand-in for a call that must not spend a
    /// read on a block it leaves out. A failure would not do, because a list
    /// read swallows one.
    BuiltOn,
}

/// **The Reads handle over the State `jojobot` holds, with its gate closed**: every
/// read through it is the error of a State that cannot answer. A case that swaps it in
/// with `with_reads` fails every read a verb makes through the handle, which a port
/// double cannot do once the verb reads the State.
pub(crate) fn blind_reads(jojobot: &Jojobot) -> jojobot_domain::log::claims::Reads {
    jojobot_domain::log::claims::Reads::new(
        jojobot
            .reads
            .claims_lender()
            .expect("the fake lends a State"),
        Arc::new(|| Err(MemoryError::Store("the rail is uncertain".into()))),
    )
}

/// **Two handlers over ONE store, the second with `down` failing.** They share
/// the store, the mail, the sessions and the registry, so a record the first
/// writes is the record the second is asked to take back — and a write the blind
/// one lets through is visible through the healthy one.
type Wrapper = Box<
    dyn FnOnce(
        Arc<dyn jojobot_domain::log::claims::WritePort>,
    ) -> Arc<dyn jojobot_domain::log::claims::WritePort>,
>;

pub(crate) fn healthy_and_down(down: Down) -> (Jojobot, Jojobot) {
    use crate::harness::{
        FailsFromCommit, FailsRoleRelease, ReleasesRefused, Served, SetsAfterCommit,
    };
    // The faults a log commit can express run over a world: nothing down is a second
    // connection to the same world, every write failing is a port that refuses every commit,
    // and writes failing after some number of claims is a port that refuses the commits after.
    // The rest still run over the double of a store.
    let over_a_world = |wrap: Option<Wrapper>| {
        let world = Served::bare();
        let second = match wrap {
            Some(wrap) => world.over(wrap),
            None => world.clone(),
        };
        pair_over(&world, &second)
    };
    match down {
        Down::Nothing => over_a_world(None),
        Down::Writes => over_a_world(Some(Box::new(FailsFromCommit::wrapping(1)))),
        Down::WritesAfter(allowed, cause) => over_a_world(Some(Box::new(
            FailsFromCommit::wrapping_for(allowed + 1, cause),
        ))),
        Down::RoleRelease => over_a_world(Some(Box::new(FailsRoleRelease::wrapping(
            ReleasesRefused::All,
        )))),
        Down::RoleReleaseExcept(kept) => over_a_world(Some(Box::new(FailsRoleRelease::wrapping(
            ReleasesRefused::Except(kept),
        )))),
        Down::RoleReleaseOnly(held) => over_a_world(Some(Box::new(FailsRoleRelease::wrapping(
            ReleasesRefused::Only(held),
        )))),
        Down::Recall => faulted_reads(&Served::bare(), |read, _| match read {
            "recall" => Err(MemoryError::Store("a claim cannot be read".into())),
            _ => Ok(()),
        }),
        Down::RecallNeverLoaded => faulted_reads(&Served::bare(), |read, subject| match read {
            "recall" => Err(MemoryError::KindsNeverLoaded {
                attempted: Some(subject.to_string()),
            }),
            _ => Ok(()),
        }),
        Down::InstanceRecord => faulted_reads(&Served::bare(), |read, subject| {
            if read == "fields" && subject == "topic:instance" {
                panic!("the instance's record was read by a call that needed no zone");
            }
            Ok(())
        }),
        Down::FieldsOf(handle) => faulted_reads(&Served::bare(), move |read, subject| match read {
            "fields" if subject == handle => Err(MemoryError::Store(format!(
                "the fields of {subject} cannot be read"
            ))),
            _ => Ok(()),
        }),
        Down::EntityIndex => faulted_reads(&Served::bare(), |read, _| match read {
            "list_entities" => Err(MemoryError::Store("the entity index cannot be read".into())),
            _ => Ok(()),
        }),
        Down::ScanOf(handle) => faulted_reads(&Served::bare(), move |read, subject| {
            match read == "scan_entity" && subject == handle {
                true => Err(MemoryError::StoredDamage {
                    what: format!("the scan of {subject} cannot be read"),
                    things: vec![EntityId(subject.to_string())],
                }),
                false => Ok(()),
            }
        }),
        Down::ListingKind(kind) => faulted_reads(&Served::bare(), move |read, subject| {
            match read == "list_entities" && subject == kind {
                true => Err(MemoryError::Store(format!(
                    "the listing of {subject} cannot be read"
                ))),
                false => Ok(()),
            }
        }),
        Down::BuiltOn => faulted_reads(&Served::bare(), |read, source| {
            if read == "built_on" {
                panic!("what was built on {source} was read by a call that left the entries out");
            }
            Ok(())
        }),
        Down::TypeRosterAfterDeclare(declared, failed) => {
            let world = Served::bare();
            let second = world.over(SetsAfterCommit::wrapping(declared.clone()));
            let (healthy, watching) = pair_over(&world, &second);
            let faulted = healthy.reads.clone().with_read_fault(move |read| {
                match read == "declared_types" && declared.load(std::sync::atomic::Ordering::SeqCst)
                {
                    true => {
                        failed.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        Err(MemoryError::Store("the type roster cannot be read".into()))
                    }
                    false => Ok(()),
                }
            });
            (healthy, watching.with_reads(faulted))
        }
    }
}

/// **Two handlers over one world, the second reading through a handle with a fault of the
/// name of the read and the thing it asks about.**
pub(crate) fn faulted_reads(
    world: &crate::harness::Served,
    fault: impl Fn(&'static str, &str) -> Result<(), MemoryError> + Send + Sync + 'static,
) -> (Jojobot, Jojobot) {
    let (healthy, second) = pair_over(world, world);
    let faulted = healthy.reads.clone().with_subject_fault(fault);
    (healthy, second.with_reads(faulted))
}

/// **Two handlers over two views of one world**, sharing the mail, the sessions, the teachings
/// and the registry, as two connections of one process do.
fn pair_over(
    first: &crate::harness::Served,
    second: &crate::harness::Served,
) -> (Jojobot, Jojobot) {
    let boxes = Arc::new(jojobot_domain::mailbox::testing::InMemoryMailboxes::knowing_any_owner());
    let sessions = Arc::new(jojobot_domain::session::testing::InMemorySessions::new());
    let teachings = Arc::new(jojobot_domain::teaching::testing::InMemoryTeachings::new());
    let registry = seeded_registry();
    let on = |world: &crate::harness::Served| {
        Jojobot::new(
            world.ports(),
            Arc::new(SpySearch::default()),
            boxes.clone(),
            sessions.clone(),
            teachings.clone(),
            registry.clone(),
        )
    };
    (on(first), on(second))
}

/// **Two handlers over one store, the second unable to read a role**: the heartbeat
/// home that lays the renewals over the State cannot be loaded, so every read of a
/// role answers an error and every other read answers as usual. The one read fault a
/// `Reads` handle holds for a kind (the lease gate), as the boot's handle does while
/// the home is down.
pub(crate) fn healthy_and_blind_to_roles() -> (Jojobot, Jojobot) {
    let (healthy, blind) = healthy_and_down(Down::Nothing);
    let gated = jojobot_domain::log::claims::Reads::new(
        healthy
            .reads
            .claims_lender()
            .expect("the fake lends a State"),
        Arc::new(|| Ok(())),
    )
    .with_leases(jojobot_domain::log::claims::LeaseGate::new(
        Arc::new(|| true),
        Arc::new(|| {
            Box::pin(async {
                Err(MemoryError::Store(
                    "the heartbeat home cannot be read".into(),
                ))
            })
        }),
    ));
    (healthy, blind.with_reads(gated))
}

/// **The reads of `jojobot` with its read number `reads` failing and every other
/// answering**: its rail turns uncertain for one read. The one read fault a `Reads`
/// handle holds for the whole State, placed at a read of a case's choosing by counting
/// the reads asked from here on.
pub(crate) fn reads_failing_read(
    jojobot: &Jojobot,
    reads: usize,
) -> jojobot_domain::log::claims::Reads {
    reads_failing_read_with(jojobot, reads, || {
        MemoryError::Store("the rail turned uncertain".into())
    })
}

/// [`reads_failing_read`] with the fault of the failed read chosen: an outage, or a
/// read the State does not serve.
pub(crate) fn reads_failing_read_with(
    jojobot: &Jojobot,
    reads: usize,
    fault: fn() -> MemoryError,
) -> jojobot_domain::log::claims::Reads {
    let asked = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    jojobot_domain::log::claims::Reads::new(
        jojobot
            .reads
            .claims_lender()
            .expect("the fake lends a State"),
        std::sync::Arc::new(move || {
            if asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == reads {
                Err(fault())
            } else {
                Ok(())
            }
        }),
    )
}

/// **Two handlers over one store, the second's State failing its read number `reads`
/// and answering every other.** See [`reads_failing_read`].
pub(crate) fn healthy_and_blind_at(reads: usize) -> (Jojobot, Jojobot) {
    let (healthy, blind) = healthy_and_down(Down::Nothing);
    let gated = reads_failing_read(&healthy, reads);
    (healthy, blind.with_reads(gated))
}

/// [`healthy_and_blind_at`] with the fault of the failed read chosen: an outage, or a
/// read the State does not serve.
pub(crate) fn healthy_and_failing_at(
    reads: usize,
    fault: fn() -> MemoryError,
) -> (Jojobot, Jojobot) {
    let (healthy, blind) = healthy_and_down(Down::Nothing);
    let gated = reads_failing_read_with(&healthy, reads, fault);
    (healthy, blind.with_reads(gated))
}

/// **Two handlers over one store, the second reading through a handle whose
/// State cannot answer**: its rail is uncertain and unfilled, so every read fails
/// as a whole. The fault a write verb's read can meet now that its reads go
/// through the handle.
pub(crate) fn healthy_and_blind() -> (Jojobot, Jojobot) {
    let (healthy, blind) = healthy_and_down(Down::Nothing);
    let blind = blind.with_reads(jojobot_domain::log::claims::Reads::new(
        healthy
            .reads
            .claims_lender()
            .expect("the fake lends a State"),
        Arc::new(|| {
            Err(jojobot_domain::memory::MemoryError::Store(
                "the rail is uncertain".into(),
            ))
        }),
    ));
    (healthy, blind)
}

/// **Two handlers over one store, the second reading through a handle whose gate
/// fails the reads `fails` names**, counted from zero across every read that handle
/// makes. A fault in `Reads` is a State that cannot answer, which fails a whole
/// call at its first read; this one fails the Nth read alone, or every read from
/// the Nth on, so a read a verb makes AFTER its write landed can be the one that
/// fails. The counter is the number of reads the handle has made.
pub(crate) fn healthy_and_failing_reads(
    fails: impl Fn(usize) -> bool + Send + Sync + 'static,
) -> (Jojobot, Jojobot, Arc<std::sync::atomic::AtomicUsize>) {
    let (healthy, blind) = healthy_and_down(Down::Nothing);
    let reads = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = reads.clone();
    let blind = blind.with_reads(jojobot_domain::log::claims::Reads::new(
        healthy
            .reads
            .claims_lender()
            .expect("the fake lends a State"),
        Arc::new(
            move || match fails(counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst)) {
                true => Err(jojobot_domain::memory::MemoryError::Store(
                    "a read fails".into(),
                )),
                false => Ok(()),
            },
        ),
    ));
    (healthy, blind, reads)
}

/// **Two handlers over one store, the second reading through a handle that fails
/// every read of ONE name**: the `Reads` method that asks (`list_entities`,
/// `fields`), told to the handle by the method itself, so nothing depends on the
/// call stack or on what the compiler inlines. This fails the listing and leaves the
/// fields reads, or the reverse, which a count of reads cannot say without knowing
/// a verb's order.
pub(crate) fn healthy_and_failing_read_of(read: &'static str) -> (Jojobot, Jojobot) {
    let (healthy, blind) = healthy_and_down(Down::Nothing);
    let blind = blind.with_reads(
        jojobot_domain::log::claims::Reads::new(
            healthy
                .reads
                .claims_lender()
                .expect("the fake lends a State"),
            Arc::new(|| Ok(())),
        )
        .with_read_fault(move |asked| match asked == read {
            true => Err(jojobot_domain::memory::MemoryError::Store(
                "a read fails".into(),
            )),
            false => Ok(()),
        }),
    );
    (healthy, blind)
}

/// **The names a receipt's `reads_left` block says it could not work out**, or none
/// when the receipt carries no such block.
pub(crate) fn left_unworked(receipt: &serde_json::Value) -> Vec<String> {
    receipt["reads_left"]["not_worked_out"]
        .as_array()
        .map(|left| {
            left.iter()
                .filter_map(|entry| entry["what"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// [`healthy_and_down`] over the records the build supplies, its views among
/// them, as [`crate::harness::handler_shipped`] reads them.
pub(crate) fn healthy_and_down_shipped(down: Down) -> (Jojobot, Jojobot) {
    let world = crate::harness::Served::bare_supplying(&crate::provisions());
    match down {
        Down::Nothing => pair_over(&world, &world),
        Down::BuiltOn => faulted_reads(&world, |read, source| {
            if read == "built_on" {
                panic!("what was built on {source} was read by a call that left the entries out");
            }
            Ok(())
        }),
        Down::ScanOf(handle) => faulted_reads(&world, move |read, subject| {
            match read == "scan_entity" && subject == handle {
                true => Err(MemoryError::StoredDamage {
                    what: format!("the scan of {subject} cannot be read"),
                    things: vec![EntityId(subject.to_string())],
                }),
                false => Ok(()),
            }
        }),
        Down::FieldsOf(handle) => faulted_reads(&world, move |read, subject| match read {
            "fields" if subject == handle => Err(MemoryError::Store(format!(
                "the fields of {subject} cannot be read"
            ))),
            _ => Ok(()),
        }),
        Down::EntityIndex => faulted_reads(&world, |read, _| match read {
            "list_entities" => Err(MemoryError::Store("the entity index cannot be read".into())),
            _ => Ok(()),
        }),
        Down::ListingKind(kind) => faulted_reads(&world, move |read, subject| {
            match read == "list_entities" && subject == kind {
                true => Err(MemoryError::Store(format!(
                    "the listing of {subject} cannot be read"
                ))),
                false => Ok(()),
            }
        }),
        _ => panic!(
            "the shipped pair is held down for what was built on a record, the scan of one, the fields of one, the entity index and the listing of one kind, and for nothing else"
        ),
    }
}

/// **A role claim taken at the boot door**, and the address of the record that
/// carries its holder and claim moment — the record whose retraction or archive
/// would take both off the fold.
pub(crate) async fn a_claimed_role(jojobot: &Jojobot) -> String {
    make_bot(jojobot, "gamma").await;
    let booted = json_of(
        &jojobot
            .start_here(Parameters(OrientArgs {
                agent: None,
                request_id: None,
                compacted: None,
                claim: Some("dev-dispatch".into()),
                timezone: None,
                bot: Some("gamma".into()),
                brief: None,
                skill: None,
                section: None,
                resume: None,
                sid: None,
                today: None,
                ask_for_code: None,
                challenge: None,
                code: None,
                offer_code: None,
            }))
            .await
            .expect("start_here ok"),
    );
    assert_eq!(booted["session"]["claim"]["status"], "taken", "{booted}");
    jojobot
        .reads
        .recall(&EntityId("role:dev-dispatch".into()))
        .await
        .expect("recall ok")
        .into_iter()
        .find(|fact| fact.fields.contains_key("holder"))
        .expect("the claim left a fact carrying its own fields")
        .address()
        .to_string()
}

/// **A role object that holds a claim and an ordinary claim, renamed since.**
/// Returns the address of the record that carries the role's holder and claim
/// moment and the address of the ordinary claim, both typed under the handle the
/// role object wore before the rename.
pub(crate) async fn a_role_and_an_ordinary_claim_under_a_former_handle(
    jojobot: &Jojobot,
) -> (String, String) {
    let claim = a_claimed_role(jojobot).await;
    let ordinary = address_of(
        &capture_ok(
            jojobot,
            capture_args("role:dev-dispatch", "an ordinary claim"),
        )
        .await,
    );
    // **Renamed by the bot that owns the role**: renaming a role object is the
    // owner's or the chart head's to do, whatever the rename changes.
    let owner = crate::harness::as_bot(jojobot, "gamma");
    let renamed = json_of(
        &jojobot
            .rename_entity(Parameters(RenameEntityArgs {
                request_id: None,
                handle: "role:dev-dispatch".into(),
                to: "role:dev-desk".into(),
                parent: None,
                recorded_at: None,
                override_token: None,
                override_reason: None,
                sid: Some(owner),
            }))
            .await
            .expect("rename ok"),
    );
    assert_ne!(renamed["status"], "blocked", "{renamed}");
    (claim, ordinary)
}

pub(crate) mod must_refusing;

/// **One listing of the entities that is held after it has read**, so a case can
/// land a write between that read and whatever the caller does with its answer.
/// Armed, it stops the next listing exactly once.
#[derive(Default)]
pub(crate) struct ListingPause {
    armed: std::sync::atomic::AtomicBool,
    reached: tokio::sync::Notify,
    release: tokio::sync::Notify,
}

impl ListingPause {
    /// Stop the next listing, once.
    pub(crate) fn arm(&self) {
        self.armed.store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// Wait until a listing has read and is held.
    pub(crate) async fn reached(&self) {
        self.reached.notified().await;
    }

    /// **Hold here, if armed, until the case lets go**: the armed pause stops this caller
    /// once, says it has been reached, and waits for [`ListingPause::release`].
    pub(crate) async fn hold(&self) {
        if self.armed.swap(false, std::sync::atomic::Ordering::SeqCst) {
            self.reached.notify_one();
            self.release.notified().await;
        }
    }

    /// Let the held listing answer.
    pub(crate) fn release(&self) {
        self.release.notify_one();
    }
}

#[cfg(test)]
mod down_hook_tests {
    //! **The panicking read faults are wired**: a fault that panics on a read nobody should
    //! make passes every case that never makes it, so the same armed read is made here and
    //! must panic.

    use super::*;

    #[tokio::test]
    #[should_panic(expected = "the instance's record was read by a call that needed no zone")]
    async fn the_instance_record_fault_panics_on_a_read_of_the_instance() {
        let (_, blind) = healthy_and_down(Down::InstanceRecord);
        let _ = blind.reads.fields(&EntityId("topic:instance".into())).await;
    }

    #[tokio::test]
    async fn the_instance_record_fault_leaves_another_thing_readable() {
        let (healthy, blind) = healthy_and_down(Down::InstanceRecord);
        make_bot(&healthy, "gamma").await;
        blind
            .reads
            .fields(&EntityId("bot:gamma".into()))
            .await
            .expect("the fields of another thing answer");
    }

    #[tokio::test]
    #[should_panic(expected = "was read by a call that left the entries out")]
    async fn the_built_on_fault_panics_on_a_read_of_what_was_built() {
        let (_, blind) = healthy_and_down(Down::BuiltOn);
        let _ = blind
            .reads
            .built_on(&jojobot_domain::memory::FactAddress::new(
                EntityId("person:homer".into()),
                jojobot_domain::memory::FactId("f1".into()),
            ))
            .await;
    }
}

#[tokio::test]
async fn a_repeated_set_does_not_rewrite_a_shape_changed_between_its_reads() {
    let world = Served::plain();
    let jojobot = handler_on(&world);
    make_bot(&jojobot, "gamma").await;
    let sid = sid_of(&boot(&jojobot, "gamma").await).expect("gamma boots");
    ensure(&jojobot, "person:alpha").await;
    let setting = |agent: &str| {
        serde_json::from_value::<UpdateEntityArgs>(serde_json::json!({
            "handle": "person:alpha", "sets": {"agent": agent}, "sid": sid
        }))
        .unwrap()
    };
    for agent in ["a0", "a1"] {
        let receipt = json_of(
            &jojobot
                .update_entity(Parameters(setting(agent)))
                .await
                .unwrap(),
        );
        assert_ne!(receipt["status"], "blocked", "{receipt}");
    }
    let before = world
        .reads
        .recall(&EntityId("person:alpha".into()))
        .await
        .unwrap();
    assert_eq!(before.len(), 1, "an unchanged own claim rewrites");
    let address = before[0].address();

    let moved = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let history_read = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let changed = moved.clone();
    let pinned = history_read.clone();
    let writes = world.writes.clone();
    let reads = world.reads.clone();
    let original_address = address.clone();
    let session = sid.clone();
    let hooked = jojobot.reads.clone().with_after_read(move |read| {
        let changed = changed.clone();
        let pinned = pinned.clone();
        let writes = writes.clone();
        let reads = reads.clone();
        let address = original_address.clone();
        let session = session.clone();
        async move {
            if read == "claim_history" {
                pinned.store(true, std::sync::atomic::Ordering::SeqCst);
            }
            if read == "recall"
                && pinned.load(std::sync::atomic::Ordering::SeqCst)
                && !changed.swap(true, std::sync::atomic::Ordering::SeqCst)
            {
                let before = reads.recall(&address.home).await.unwrap();
                assert_eq!(before.len(), 1);
                assert_eq!(
                    before[0].fields.get("agent").map(String::as_str),
                    Some("a1")
                );
                writes
                    .update_fact(
                        &address,
                        FactPatch {
                            fields: [
                                ("agent".into(), "a2".into()),
                                ("seat".into(), "front".into()),
                            ]
                            .into(),
                            sets: ["agent".into(), "seat".into()].into(),
                            session: Some(session),
                            ..Default::default()
                        },
                        &EntityId("bot:gamma".into()),
                    )
                    .await
                    .unwrap()
                    .written()
                    .unwrap();
            }
        }
    });
    let jojobot = jojobot.with_reads(hooked);
    let receipt = json_of(
        &jojobot
            .update_entity(Parameters(setting("a3")))
            .await
            .unwrap(),
    );
    assert_ne!(receipt["status"], "blocked", "{receipt}");
    assert!(moved.load(std::sync::atomic::Ordering::SeqCst));
    let after = world.reads.recall(&address.home).await.unwrap();
    assert_eq!(after.len(), 2, "the changed shape must append: {after:?}");
    let original = after.iter().find(|fact| fact.address() == address).unwrap();
    assert_eq!(original.fields.get("agent").map(String::as_str), Some("a2"));
    assert_eq!(
        original.fields.get("seat").map(String::as_str),
        Some("front")
    );
    let appended = after.iter().find(|fact| fact.address() != address).unwrap();
    assert_eq!(appended.fields.get("agent").map(String::as_str), Some("a3"));
}
