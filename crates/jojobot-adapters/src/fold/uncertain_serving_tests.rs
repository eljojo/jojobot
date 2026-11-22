//! **While a commit's outcome is unknown, a served read answers from the State at
//! its last applied batch, and a read the State does not serve is refused.** It
//! never crosses the uncertain rail into the store: the store may hold a write the
//! State does not, and a caller that reads to learn whether a write landed is told
//! the document from before it.

use super::*;
use crate::counted::Counted;
use jiff::civil::date;
use jojobot_domain::memory::testing::InMemoryMemory;
use jojobot_domain::memory::{NewEntity, NewFact};

/// A fold over a counted store, with a thing and a claim, a merge survivor, and the rail
/// then made uncertain.
async fn uncertain_fold() -> (Folded, Arc<Counted>, EntityId, EntityId) {
    let counted = Arc::new(Counted::new(Arc::new(InMemoryMemory::booted())));
    let folded = Folded::new(counted.clone());
    folded.rebuild().await.expect("the fold loads");
    let thing = EntityId::person("person:alpha");
    let role = EntityId::person("person:kappa");
    let gone = EntityId::person("person:beta");
    for (id, name) in [(&thing, "Alpha"), (&role, "Kappa"), (&gone, "Beta")] {
        folded
            .add_entity(NewEntity::new(id.clone(), name, "user-named"))
            .await
            .expect("added")
            .written()
            .expect("not blocked");
    }
    folded
        .capture(NewFact::about(
            thing.clone(),
            "before the unknown commit",
            date(2026, 9, 1),
        ))
        .await
        .expect("captured")
        .written()
        .expect("not blocked");
    folded
        .merge(
            &gone,
            &role,
            Some("filed twice"),
            date(2026, 9, 3),
            &EntityId("bot:sigma".to_string()),
            None,
        )
        .await
        .expect("the merge lands");
    folded.writer().mark_uncertain("memory");
    counted.reset();
    (folded, counted, thing, role)
}

#[tokio::test]
async fn a_read_while_the_rail_is_uncertain_is_served_from_the_state_and_asks_the_store_nothing() {
    let (folded, counted, thing, _) = uncertain_fold().await;
    let served = folded.recall(&thing).await.expect("served from the State");
    assert_eq!(
        served.len(),
        1,
        "the document from before the unknown commit"
    );
    assert_eq!(
        counted.calls(),
        0,
        "the read crossed the rail into the store"
    );
}

/// **A role is read from the State while the rail is uncertain**: its lease is the
/// State's own overlay, so no read of it crosses the rail.
#[tokio::test]
async fn a_role_is_read_from_the_state_while_the_rail_is_uncertain() {
    let (folded, counted, _, role) = uncertain_fold().await;
    let served = folded.recall(&role).await;
    assert!(served.is_ok(), "a role was refused: {served:?}");
    assert_eq!(counted.calls(), 0, "the read crossed the rail");
}

/// **A scan that lists a role is answered whole from the State while the rail is
/// uncertain** (architect #f56): the role's lease is the State's own overlay, so the
/// scan crosses the rail for nothing.
#[tokio::test]
async fn a_scan_listing_a_role_is_served_whole_while_the_rail_is_uncertain() {
    let (folded, counted, _, _role) = uncertain_fold().await;
    let served = folded.scan().await;
    assert!(
        served.is_ok(),
        "a scan listing a role was refused: {served:?}"
    );
    assert_eq!(counted.calls(), 0, "the scan crossed the rail");
}

/// **Paired: a scan that lists nothing the State declines is served whole from the
/// State**, so the refusal above is the declined thing's and not every scan's.
#[tokio::test]
async fn a_scan_listing_no_declined_thing_is_served_from_the_state_while_the_rail_is_uncertain() {
    let counted = Arc::new(Counted::new(Arc::new(InMemoryMemory::booted())));
    let folded = Folded::new(counted.clone());
    folded.rebuild().await.expect("the fold loads");
    let thing = EntityId::person("person:alpha");
    folded
        .add_entity(NewEntity::new(thing.clone(), "Alpha", "user-named"))
        .await
        .expect("added")
        .written()
        .expect("not blocked");
    folded.writer().mark_uncertain("memory");
    counted.reset();
    let served = folded.scan().await.expect("served from the State");
    assert_eq!(served.len(), 1, "the one thing the fold lists");
    assert_eq!(counted.calls(), 0, "the scan crossed the rail");
}

/// **A holder query over a role is answered from the State while the rail is
/// uncertain**, as a scan listing one is.
#[tokio::test]
async fn a_holder_query_over_a_role_is_served_while_the_rail_is_uncertain() {
    let (folded, counted, _, _role) = uncertain_fold().await;
    let test = jojobot_domain::memory::filter::Test::NotEquals(String::new());
    for key in ["agent", jojobot_domain::session::ROLE_CLAIMED_AT] {
        let served = folded.keys_holding(key, &test, None).await;
        assert!(
            served.is_ok(),
            "a holder query of {key} was refused: {served:?}"
        );
        assert_eq!(counted.calls(), 0, "the query crossed the rail");
    }
}

/// A merge-touched document and its holders are served whole from the State
/// while the rail is uncertain, without crossing into the store.
#[tokio::test]
async fn a_merge_survivor_is_served_whole_while_the_rail_is_uncertain() {
    let counted = Arc::new(Counted::new(Arc::new(InMemoryMemory::booted())));
    let folded = Folded::new(counted.clone());
    folded.rebuild().await.expect("the fold loads");
    let (survivor, gone, caller) = (
        EntityId::person("person:alpha"),
        EntityId::person("person:beta"),
        EntityId("bot:sigma".to_string()),
    );
    for (id, name) in [(&survivor, "Alpha"), (&gone, "Beta"), (&caller, "Sigma")] {
        folded
            .add_entity(NewEntity::new(id.clone(), name, "user-named"))
            .await
            .expect("added")
            .written()
            .expect("not blocked");
    }
    folded
        .capture(NewFact {
            fields: BTreeMap::from([("agent".into(), caller.0.clone())]),
            sets: ["agent".into()].into(),
            ..NewFact::about(gone.clone(), "assigned", date(2026, 9, 2))
        })
        .await
        .expect("captured")
        .written()
        .expect("accepted");
    folded
        .merge(
            &gone,
            &survivor,
            Some("filed twice"),
            date(2026, 9, 3),
            &caller,
            None,
        )
        .await
        .expect("the merge lands");
    folded.writer().mark_uncertain("memory");
    counted.reset();
    let test = jojobot_domain::memory::filter::Test::NotEquals(String::new());
    let served = folded
        .scan()
        .await
        .expect("the whole scan comes from the State");
    assert_eq!(served.len(), 3);
    let stub = served
        .iter()
        .find(|doc| doc.entity.as_ref().is_some_and(|entity| entity.id == gone))
        .expect("the forwarding stub is listed");
    assert_eq!(
        stub.entity.as_ref().unwrap().merged_into,
        Some(survivor.clone())
    );
    assert!(stub.facts.is_empty());
    let document = served
        .iter()
        .find(|doc| {
            doc.entity
                .as_ref()
                .is_some_and(|entity| entity.id == survivor)
        })
        .expect("the survivor is listed");
    assert!(document.facts.iter().any(|fact| fact.content == "assigned"));
    let held = folded
        .keys_holding("agent", &test, None)
        .await
        .expect("holders from the State");
    assert_eq!(held, vec![survivor]);
    assert_eq!(counted.calls(), 0, "the reads crossed the rail");
}

/// **Paired: with nothing declined the holder query is served from the State.**
#[tokio::test]
async fn a_holder_query_with_nothing_declined_is_served_from_the_state_while_the_rail_is_uncertain()
{
    let counted = Arc::new(Counted::new(Arc::new(InMemoryMemory::booted())));
    let folded = Folded::new(counted.clone());
    folded.rebuild().await.expect("the fold loads");
    let thing = EntityId::person("person:alpha");
    folded
        .add_entity(NewEntity::new(thing.clone(), "Alpha", "user-named"))
        .await
        .expect("added")
        .written()
        .expect("not blocked");
    folded.writer().mark_uncertain("memory");
    counted.reset();
    let held = folded
        .keys_holding(
            "agent",
            &jojobot_domain::memory::filter::Test::NotEquals(String::new()),
            None,
        )
        .await
        .expect("served from the State");
    assert!(held.is_empty(), "{held:?}");
    assert_eq!(counted.calls(), 0, "the query crossed the rail");
}

/// A State that lends nothing, as the seam does while it is behind the log.
struct UntrustedState;

impl jojobot_domain::log::claims::ClaimsLender for UntrustedState {
    fn lend(&self, _read: &mut dyn FnMut(&jojobot_domain::log::claims::State)) -> bool {
        false
    }
}

struct WithoutAState(Arc<InMemoryMemory>);

#[jojobot_domain::forward(jojobot_domain::forward_memory, via = 0)]
impl Memory for WithoutAState {
    fn claims_lender(&self) -> Option<Arc<dyn jojobot_domain::log::claims::ClaimsLender>> {
        Some(Arc::new(UntrustedState))
    }
}

/// **Where an address went is never read across an uncertain rail.** The State lends
/// nothing, so the fold would fall back to the store, which may hold a merge the
/// State does not: the read is refused and asks the store nothing.
#[tokio::test]
async fn an_address_the_state_cannot_follow_is_refused_while_the_rail_is_uncertain() {
    let counted = Arc::new(Counted::new(Arc::new(WithoutAState(Arc::new(
        InMemoryMemory::booted(),
    )))));
    let folded = Folded::new(counted.clone());
    folded.rebuild().await.expect("the fold fills");
    folded.writer().mark_uncertain("memory");
    counted.reset();

    let asked = FactAddress::new(EntityId::person("person:alpha"), FactId("f1".into()));
    let refused = folded.moved_address(&asked).await;
    assert!(
        matches!(&refused, Err(MemoryError::Store(why)) if why.contains("uncertain")),
        "the address read went on: {refused:?}"
    );
    assert_eq!(
        counted.calls(),
        0,
        "the read crossed the rail: {:?}",
        counted.seen()
    );
}

/// **A role's renewal is served from the State**, which holds it beside the log
/// (rule 743): the role reads as renewed with the rail uncertain and the store asked
/// nothing, and a holder query over `claimed_at` finds the renewed moment and not the
/// claim's.
#[tokio::test]
async fn a_role_renewed_is_read_from_the_state_while_the_rail_is_uncertain() {
    use jojobot_domain::memory::{FactPatch, filter::Test};
    use jojobot_domain::session::{ROLE_CLAIMED_AT, ROLE_HOLDER, RoleMove, RoleMoveKind};

    let counted = Arc::new(Counted::new(Arc::new(InMemoryMemory::booted())));
    let folded = Folded::new(counted.clone());
    folded.rebuild().await.expect("the fold loads");
    let (bot, role) = (
        EntityId("bot:sigma".to_string()),
        EntityId("role:kappa".to_string()),
    );
    folded
        .add_entity(NewEntity::new(bot.clone(), "Sigma", "user-named"))
        .await
        .expect("added")
        .written()
        .expect("not blocked");
    folded
        .add_entity(NewEntity {
            parent: Some(bot.clone()),
            ..NewEntity::new(role.clone(), "kappa", "user-named")
        })
        .await
        .expect("added")
        .written()
        .expect("not blocked");
    let claimed_at: jiff::Timestamp = "2026-05-28T20:27:40Z".parse().expect("a moment");
    let renewed_at: jiff::Timestamp = "2026-05-28T20:32:40Z".parse().expect("a moment");
    let lease = |at: jiff::Timestamp| {
        std::collections::BTreeMap::from([
            (ROLE_HOLDER.to_string(), "delta".to_string()),
            (ROLE_CLAIMED_AT.to_string(), at.to_string()),
        ])
    };
    let mut claim = NewFact::about(role.clone(), "delta claims the role", date(2026, 9, 1));
    claim.fields = lease(claimed_at);
    claim.derived = claim.fields.keys().cloned().collect();
    claim.session = Some("delta".into());
    let claimed = folded
        .capture(claim)
        .await
        .expect("captured")
        .written()
        .expect("not blocked");
    let mut renewal = FactPatch {
        fields: lease(renewed_at),
        role_move: Some(RoleMove {
            kind: RoleMoveKind::Renew,
            role: "kappa".into(),
            claimant: "delta".into(),
        }),
        ..FactPatch::default()
    };
    renewal.derived = renewal.fields.keys().cloned().collect();
    folded
        .update_fact(&claimed.address(), renewal, &bot)
        .await
        .expect("renewed")
        .written()
        .expect("not blocked");

    folded.writer().mark_uncertain("memory");
    counted.reset();
    let fields = folded.fields(&role).await.expect("served from the State");
    assert_eq!(
        fields.get(ROLE_CLAIMED_AT),
        Some(&renewed_at.to_string()),
        "{fields:?}"
    );
    let held = |moment: jiff::Timestamp| Test::Equals(moment.to_string());
    let renewed = folded
        .keys_holding(ROLE_CLAIMED_AT, &held(renewed_at), None)
        .await
        .expect("served from the State");
    assert_eq!(renewed, vec![role.clone()]);
    let claimed = folded
        .keys_holding(ROLE_CLAIMED_AT, &held(claimed_at), None)
        .await
        .expect("served from the State");
    assert!(claimed.is_empty(), "{claimed:?}");
    assert_eq!(
        counted.calls(),
        0,
        "the read crossed the rail: {:?}",
        counted.seen()
    );
}

/// **The store, but for a heartbeat home read that fails**: the whole read a fill
/// makes (`only` is none) when `fails_fill` is set, and the one read of a role a
/// renewal makes after it lands (`only` names the role) when it is not.
struct HomeReadFails {
    store: Arc<InMemoryMemory>,
    fails_fill: bool,
}

#[jojobot_domain::forward(jojobot_domain::forward_memory, via = store)]
impl jojobot_domain::memory::Memory for HomeReadFails {
    async fn lease_renewals(
        &self,
        only: Option<&EntityId>,
    ) -> Result<Vec<jojobot_domain::session::LeaseRenewal>, MemoryError> {
        if only.is_none() == self.fails_fill {
            return Err(MemoryError::Store(
                "the heartbeat home cannot be read".into(),
            ));
        }
        self.store.lease_renewals(only).await
    }
}

/// **A heartbeat home that can be taken down and brought back**: the read of every
/// renewal fails while `down` is set.
struct HomeThatFlaps {
    store: Arc<InMemoryMemory>,
    down: Arc<std::sync::atomic::AtomicBool>,
    /// How many reads of every renewal were asked of the home.
    calls: Arc<std::sync::atomic::AtomicUsize>,
}

#[jojobot_domain::forward(jojobot_domain::forward_memory, via = store)]
impl jojobot_domain::memory::Memory for HomeThatFlaps {
    async fn lease_renewals(
        &self,
        only: Option<&EntityId>,
    ) -> Result<Vec<jojobot_domain::session::LeaseRenewal>, MemoryError> {
        if only.is_none() {
            self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
        if only.is_none() && self.down.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(MemoryError::Store(
                "the heartbeat home cannot be read".into(),
            ));
        }
        self.store.lease_renewals(only).await
    }
}

/// **A fold whose lease load has failed**, the handle over it, a role it holds, the
/// switch that takes the home down and the count of reads the home was asked.
async fn folded_with_a_failed_lease_load() -> (
    Arc<Folded>,
    jojobot_domain::log::claims::Reads,
    EntityId,
    Arc<std::sync::atomic::AtomicBool>,
    Arc<std::sync::atomic::AtomicUsize>,
) {
    let down = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let folded = Arc::new(Folded::new(Arc::new(HomeThatFlaps {
        store: Arc::new(InMemoryMemory::booted()),
        down: down.clone(),
        calls: calls.clone(),
    })));
    folded
        .rebuild()
        .await
        .expect("a fill reads nothing from the store");
    let (_bot, role, _address, _renewal) = claimed_role(&folded).await;
    down.store(true, std::sync::atomic::Ordering::SeqCst);
    folded
        .load_leases()
        .await
        .expect_err("the heartbeat home is down");
    let reads = folded.reads();
    (folded, reads, role, down, calls)
}

/// **A read that can serve a role's lease is held while the State lacks the
/// renewals, whatever the read names** (rule 130): a key holder listing over every
/// kind carries a role at the moment of its claim, which reads a lapsed lease as live.
#[tokio::test]
async fn a_failed_lease_load_holds_a_key_holder_listing_over_every_kind() {
    let (_folded, reads, _role, _down, _calls) = folded_with_a_failed_lease_load().await;
    reads
        .keys_holding(
            jojobot_domain::session::ROLE_HOLDER,
            &jojobot_domain::memory::filter::Test::Exists,
            None,
        )
        .await
        .expect_err("a holder listing over every kind is held");
}

/// **One role's document is held while the State lacks the renewals.**
#[tokio::test]
async fn a_failed_lease_load_holds_the_document_of_a_role() {
    let (_folded, reads, role, _down, _calls) = folded_with_a_failed_lease_load().await;
    reads
        .scan_entity(&role)
        .await
        .expect_err("a role's document is held");
}

/// **Every document is held while the State lacks the renewals**, since each carries
/// the roles among them.
#[tokio::test]
async fn a_failed_lease_load_holds_the_scan_of_every_document() {
    let (_folded, reads, _role, _down, _calls) = folded_with_a_failed_lease_load().await;
    reads.scan().await.expect_err("every document is held");
}

/// **While the home is down, reads of roles share one reload** and none starts
/// another within the backoff after a failure, so a walk over many roles does not
/// queue a writer job per read. The backoff is made longer than the case, so the count
/// does not depend on how fast the reads run: the first read asks the home once and
/// the other fifteen are answered from its failure.
#[tokio::test]
async fn reads_of_roles_while_the_home_is_down_share_one_reload() {
    use std::sync::atomic::Ordering;
    let (folded, reads, role, _down, calls) = folded_with_a_failed_lease_load().await;
    folded
        .lease_retry
        .backoff_ms
        .store(3_600_000, Ordering::SeqCst);
    // The load that set the case up recorded its own failure; the reads that follow
    // are counted from a clean start.
    *folded.lease_retry.failed_at.lock().expect("never poisoned") = None;
    let before = calls.load(Ordering::SeqCst);

    let mut readers = Vec::new();
    for _ in 0..8 {
        let (reads, role) = (reads.clone(), role.clone());
        readers.push(tokio::spawn(async move { reads.fields(&role).await }));
    }
    for reader in readers {
        reader
            .await
            .expect("joined")
            .expect_err("the role is held while the home is down");
    }
    for _ in 0..8 {
        reads
            .fields(&role)
            .await
            .expect_err("the role is held while the home is down");
    }
    let asked = calls.load(Ordering::SeqCst) - before;
    assert_eq!(asked, 1, "the home was asked {asked} times by 16 reads");
}

/// **The failure the backoff counts from is recorded by the load that failed and
/// cleared by any load that succeeds.** It is written where the load runs, under the
/// writer, so a reader that saw the load fail cannot write it after a fill has
/// recovered the renewals. A fill that recovers them clears it, and a failure that
/// comes after is recorded at once.
#[tokio::test]
async fn a_load_records_its_failure_and_a_recovery_clears_it() {
    use std::sync::atomic::Ordering;
    let (folded, reads, role, down, _calls) = folded_with_a_failed_lease_load().await;
    folded
        .lease_retry
        .backoff_ms
        .store(3_600_000, Ordering::SeqCst);
    let failed_at = || {
        folded
            .lease_retry
            .failed_at
            .lock()
            .expect("never poisoned")
            .is_some()
    };
    assert!(failed_at(), "the load that failed records when it failed");
    reads
        .fields(&role)
        .await
        .expect_err("a read within the backoff is held without asking again");

    down.store(false, Ordering::SeqCst);
    folded
        .rebuild()
        .await
        .expect("a fill lays the renewals over the State");
    assert!(
        !failed_at(),
        "a fill that recovers the renewals clears the failure"
    );
    reads
        .fields(&role)
        .await
        .expect("the role reads once the fill has recovered it");

    down.store(true, Ordering::SeqCst);
    folded
        .load_leases()
        .await
        .expect_err("the home is down again");
    assert!(
        failed_at(),
        "a failure after a recovery is recorded at once"
    );
}

/// **The shortcut for a read made inside a writer job is what keeps the job from
/// waiting on a reload queued behind it.** A task outside the job reads a role and
/// holds the one reload while it waits for the writer; the job reads a role while it
/// holds the writer. If the job waited for the reload the two would wait on each
/// other for good. Each is bounded by a timeout.
#[tokio::test]
async fn a_role_read_inside_a_job_does_not_wait_for_a_reload_queued_behind_that_job() {
    use std::time::Duration;
    let (folded, reads, role, _down, _calls) = folded_with_a_failed_lease_load().await;
    let submitted = folded.writer.submitted_jobs();
    // The load that set the case up recorded its own failure; the outside read must
    // reload, not be held by the backoff.
    *folded.lease_retry.failed_at.lock().expect("never poisoned") = None;

    // The job: it holds the writer until the outside task's reload is queued behind
    // it, then reads a role from inside.
    let job = {
        let (folded, reads, role) = (folded.clone(), reads.clone(), role.clone());
        tokio::spawn(async move {
            let queued = folded.clone();
            folded
                .writer
                .run_as_a_job(async move {
                    while queued.writer.submitted_jobs() < submitted + 2 {
                        tokio::task::yield_now().await;
                    }
                    reads.fields(&role).await
                })
                .await
        })
    };
    // The outside task: its read takes the one reload and queues the load behind the job.
    while folded.writer.submitted_jobs() < submitted + 1 {
        tokio::task::yield_now().await;
    }
    let outside = {
        let (reads, role) = (reads.clone(), role.clone());
        tokio::spawn(async move { reads.fields(&role).await })
    };

    let in_job = tokio::time::timeout(Duration::from_secs(5), job)
        .await
        .expect("the read inside the job does not wait for the reload queued behind it")
        .expect("joined");
    in_job.expect_err("the role is held while the home is down");
    tokio::time::timeout(Duration::from_secs(5), outside)
        .await
        .expect("the read outside the job finishes once the job has")
        .expect("joined")
        .expect_err("the role is held while the home is down");
}

/// **A failed lease load holds only the reads of roles.** A read of anything else
/// answers while the State lacks the renewals, because no other answer depends on
/// them.
#[tokio::test]
async fn a_failed_lease_load_leaves_the_reads_that_are_not_of_a_role_answering() {
    let down = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let folded = Folded::new(Arc::new(HomeThatFlaps {
        store: Arc::new(InMemoryMemory::booted()),
        down: down.clone(),
        calls: Arc::default(),
    }));
    folded
        .rebuild()
        .await
        .expect("a fill reads nothing from the store");
    let (bot, _role, _address, _renewal) = claimed_role(&folded).await;
    down.store(true, std::sync::atomic::Ordering::SeqCst);
    folded
        .load_leases()
        .await
        .expect_err("the heartbeat home is down");

    let reads = folded.reads();
    reads
        .fields(&bot)
        .await
        .expect("a bot's fields do not depend on the renewals");
    reads
        .recall(&bot)
        .await
        .expect("a bot's claims do not depend on the renewals");
    reads
        .list_entities(None)
        .await
        .expect("a listing of every thing does not depend on the renewals");
}

/// **A role read retries the lease load, and answers once it succeeds with no write
/// between** (rule 130). While the home is down the read is an error.
#[tokio::test]
async fn a_role_read_retries_the_lease_load_and_answers_once_it_succeeds() {
    let down = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let folded = Folded::new(Arc::new(HomeThatFlaps {
        store: Arc::new(InMemoryMemory::booted()),
        down: down.clone(),
        calls: Arc::default(),
    }));
    folded
        .rebuild()
        .await
        .expect("a fill reads nothing from the store");
    let (_bot, role, _address, _renewal) = claimed_role(&folded).await;
    let reads = folded.reads();

    down.store(true, std::sync::atomic::Ordering::SeqCst);
    folded
        .load_leases()
        .await
        .expect_err("the heartbeat home is down");
    reads
        .fields(&role)
        .await
        .expect_err("the role is not served while the renewals are missing");

    down.store(false, std::sync::atomic::Ordering::SeqCst);
    // A reload that just failed is not asked again within a short window.
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    reads
        .fields(&role)
        .await
        .expect("the next read of the role retries the load and answers");
}

/// **A role read made from inside a writer job retries the lease load in that job**
/// and neither waits on the job it runs in nor hangs: the load joins the write it is
/// called from. While the home is down the read is an error, and once it is up the
/// same read answers.
#[tokio::test]
async fn a_role_read_inside_a_writer_job_retries_the_lease_load_without_waiting_on_it() {
    use std::time::Duration;
    let down = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let folded = Folded::new(Arc::new(HomeThatFlaps {
        store: Arc::new(InMemoryMemory::booted()),
        down: down.clone(),
        calls: Arc::default(),
    }));
    folded
        .rebuild()
        .await
        .expect("a fill reads nothing from the store");
    let (_bot, role, _address, _renewal) = claimed_role(&folded).await;
    down.store(true, std::sync::atomic::Ordering::SeqCst);
    folded
        .load_leases()
        .await
        .expect_err("the heartbeat home is down");

    let reads = folded.reads();
    let in_a_job = |reads: jojobot_domain::log::claims::Reads, role: EntityId| {
        folded
            .writer
            .run_as_a_job(async move { reads.fields(&role).await })
    };
    let while_down = tokio::time::timeout(
        Duration::from_secs(5),
        in_a_job(reads.clone(), role.clone()),
    )
    .await
    .expect("the read inside the job does not wait on the job it runs in");
    while_down.expect_err("the role is not served while the renewals are missing");

    down.store(false, std::sync::atomic::Ordering::SeqCst);
    // A reload that just failed is not asked again within a short window.
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    tokio::time::timeout(Duration::from_secs(5), in_a_job(reads, role))
        .await
        .expect("the read inside the job does not wait on the job it runs in")
        .expect("the retried load answers the role");
}

/// **A role claimed in `folded`**, and the call that renews it.
async fn claimed_role(
    folded: &Folded,
) -> (
    EntityId,
    EntityId,
    jojobot_domain::memory::FactAddress,
    jojobot_domain::memory::FactPatch,
) {
    use jojobot_domain::memory::FactPatch;
    use jojobot_domain::session::{ROLE_CLAIMED_AT, ROLE_HOLDER, RoleMove, RoleMoveKind};

    let (bot, role) = (
        EntityId("bot:sigma".to_string()),
        EntityId("role:kappa".to_string()),
    );
    folded
        .add_entity(NewEntity::new(bot.clone(), "Sigma", "user-named"))
        .await
        .expect("added")
        .written()
        .expect("not blocked");
    folded
        .add_entity(NewEntity {
            parent: Some(bot.clone()),
            ..NewEntity::new(role.clone(), "kappa", "user-named")
        })
        .await
        .expect("added")
        .written()
        .expect("not blocked");
    let lease = |at: &str| {
        std::collections::BTreeMap::from([
            (ROLE_HOLDER.to_string(), "delta".to_string()),
            (ROLE_CLAIMED_AT.to_string(), at.to_string()),
        ])
    };
    let mut claim = NewFact::about(role.clone(), "delta claims the role", date(2026, 9, 1));
    claim.fields = lease("2026-05-28T20:27:40Z");
    claim.derived = claim.fields.keys().cloned().collect();
    claim.session = Some("delta".into());
    let claimed = folded
        .capture(claim)
        .await
        .expect("captured")
        .written()
        .expect("not blocked");
    let mut renewal = FactPatch {
        fields: lease("2026-05-28T20:32:40Z"),
        role_move: Some(RoleMove {
            kind: RoleMoveKind::Renew,
            role: "kappa".into(),
            claimant: "delta".into(),
        }),
        ..FactPatch::default()
    };
    renewal.derived = renewal.fields.keys().cloned().collect();
    (bot, role, claimed.address(), renewal)
}

/// **A load that cannot read the heartbeat home fails**, and does not serve a State that
/// holds every role at the moment of its claim: the fold is left unfilled, so every read
/// goes to the store. A fill reads nothing from the store, so the boot's load is the read.
#[tokio::test]
async fn a_load_that_cannot_read_the_heartbeat_home_fails() {
    let folded = Folded::new(Arc::new(HomeReadFails {
        store: Arc::new(InMemoryMemory::booted()),
        fails_fill: true,
    }));
    folded
        .rebuild()
        .await
        .expect("a fill reads nothing from the store");
    let loaded = folded.load_leases().await;
    assert!(
        matches!(&loaded, Err(MemoryError::Store(why)) if why.contains("heartbeat home")),
        "the load went on without the renewals: {loaded:?}"
    );
}

/// **A role read through the Reads handle is unreadable while the State lacks the
/// renewals the heartbeat home holds** (rule 130). Such a State serves every role at the
/// moment of its claim, which is not the lease. The same read answers before the load
/// fails, so the failure cannot pass for a role that holds nothing.
#[tokio::test]
async fn a_role_read_over_a_state_without_the_renewals_is_unreadable() {
    let folded = Folded::new(Arc::new(HomeReadFails {
        store: Arc::new(InMemoryMemory::booted()),
        fails_fill: true,
    }));
    folded
        .rebuild()
        .await
        .expect("a fill reads nothing from the store");
    let (_bot, role, _address, _renewal) = claimed_role(&folded).await;
    let reads = folded.reads();
    reads
        .fields(&role)
        .await
        .expect("the role reads while the State holds its renewals");

    let _ = folded.load_leases().await;
    let unread = reads.fields(&role).await;
    assert!(
        matches!(&unread, Err(MemoryError::Store(why)) if why.contains("heartbeat home")),
        "the role was served at the moment of its claim: {unread:?}"
    );
}

/// **A renewal whose heartbeat read fails is told to the caller**, as a write that
/// landed and left the fold behind. The State would otherwise go on serving the
/// claim's moment, and a rival could take a role that was renewed.
#[tokio::test]
async fn a_renewal_whose_home_read_fails_is_not_swallowed() {
    let folded = Folded::new(Arc::new(HomeReadFails {
        store: Arc::new(InMemoryMemory::booted()),
        fails_fill: false,
    }));
    folded.rebuild().await.expect("the fold loads");
    let (bot, role, address, renewal) = claimed_role(&folded).await;
    assert_eq!(
        folded.image_field(&role, jojobot_domain::session::ROLE_HOLDER),
        Some(Some("delta".to_string())),
        "the fold serves the role before the renewal"
    );
    let renewed = folded.update_fact(&address, renewal, &bot).await;
    assert!(
        matches!(&renewed, Err(MemoryError::FoldBehind { .. })),
        "the failed read was swallowed: {renewed:?}"
    );
    assert_eq!(
        folded.image_field(&role, jojobot_domain::session::ROLE_HOLDER),
        None,
        "the fold is left unfilled, so no read serves the lease as it was"
    );
}
