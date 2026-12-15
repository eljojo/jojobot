//! **The state a served process keeps beside the claims State**: the gate that holds every
//! read while the rail is uncertain and the State is unfilled, and the load of the renewals
//! the heartbeat home holds (rule 130). No memory port stands anywhere in it.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use async_trait::async_trait;
use jojobot_domain::log::claims::ClaimsLender;
use jojobot_domain::log::testing::InMemoryLog;
use jojobot_domain::memory::MemoryError;
use jojobot_domain::memory::filter::Test;
use jojobot_domain::session::LeaseRenewal;

use super::logstore_tests::booted;
use crate::served_state::{LeaseSource, ServedState};
use crate::writer::Writer;

/// A served reader can pass another reader; a committed apply still waits for it.
#[tokio::test]
async fn seam_readers_overlap_while_apply_waits() {
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    let seam = booted(&InMemoryLog::default()).await;
    let claims = super::logstore_tests::creating(&seam, "person:alpha", "alpha");
    let runtime = tokio::runtime::Handle::current();
    let waits = seam_histogram(0, "served_read", "count");
    let (started, start) = mpsc::channel();
    let (finished, finish) = mpsc::channel();
    let (applied, apply_done) = mpsc::channel();
    let a = seam.clone();
    let reader_a = std::thread::spawn(move || {
        a.read_claims_served(&mut |_| {
            started.send(Instant::now()).unwrap();
            std::thread::sleep(Duration::from_millis(200));
        })
    });
    let start = start.recv().unwrap();
    std::thread::sleep(Duration::from_millis(10));
    let b = seam.clone();
    let reader_b = std::thread::spawn(move || {
        let began = Instant::now();
        b.read_claims_served(&mut |_| finished.send(began.elapsed()).unwrap())
    });
    // Queue apply only after B has had its chance: Linux blocks new readers behind a writer.
    let elapsed = finish.recv_timeout(Duration::from_millis(50));
    let writer = std::thread::spawn(move || {
        runtime
            .block_on(seam.submit(vec![], claims, super::fixtures::at(1)))
            .expect("the writer commits");
        applied.send(Instant::now()).unwrap();
    });
    let early_apply = apply_done.recv_timeout(Duration::from_millis(50));
    assert!(reader_a.join().unwrap());
    assert!(reader_b.join().unwrap());
    writer.join().unwrap();
    assert!(elapsed.is_ok(), "B waited for A: {elapsed:?}");
    assert!(elapsed.unwrap() < Duration::from_millis(50));
    assert!(seam_histogram(0, "served_read", "count") > waits);
    assert!(early_apply.is_err(), "apply passed a held reader");
    assert!(apply_done.recv().unwrap().duration_since(start) >= Duration::from_millis(200));
}

fn seam_histogram(index: usize, site: &'static str, suffix: &str) -> f64 {
    let family = &crate::observe::SEAM_LOCK_HISTOGRAMS[index];
    drop(family.get_or_create(&[("site", site)]));
    let mut registry = prometheus_client::registry::Registry::default();
    registry.register("seam", "", family.clone());
    let mut text = String::new();
    prometheus_client::encoding::text::encode(&mut text, &registry).unwrap();
    text.lines()
        .find(|line| line.starts_with(&format!("seam_{suffix}{{site=\"{site}\"}} ")))
        .unwrap_or_else(|| panic!("missing {suffix}: {text}"))
        .split_whitespace()
        .last()
        .unwrap()
        .parse()
        .unwrap()
}

/// **Every acquisition of the seam's lock carries its own site label**, so a long wait or
/// hold on the histograms names the job that took it. The spellings are served as label
/// values and nothing else declares them, so this is where they are pinned, each to the
/// function that takes the lock, in the order of the source. A label that is not written
/// out at the acquisition reads as none here.
#[test]
fn every_seam_acquisition_names_its_own_site() {
    let taken: Vec<(&str, &str)> = [
        include_str!("../ledger_seam.rs"),
        include_str!("write_port.rs"),
    ]
    .into_iter()
    .flat_map(acquisitions)
    .collect();
    assert_eq!(
        taken,
        [
            ("unknown", "staged_unknown"),
            ("applied_commit", "apply"),
            ("mark_sessions", "session_mark"),
            ("spend_id", "spend_id"),
            ("submit_attempts", "commit_check"),
            ("submit_attempts", "commit_head"),
            ("submit_attempts", "commit_unknown"),
            ("submit_attempts", "conflict_before"),
            ("submit_attempts", "conflict_after"),
            ("open", "boot_report"),
            ("holds_through", "holds_through"),
            ("encoded", "snapshot"),
            ("catch_up", "catch_up_reset"),
            ("catch_up", "catch_up_cursor"),
            ("catch_up", "catch_up_finish"),
            ("catch_up", "catch_up_apply"),
            ("stage_import", "import_check"),
            ("admit", "admit_behind"),
            ("admit", "admit_check"),
            ("admit", "admit_import"),
            ("checked_claims", "claims_check"),
            ("checked_members", "members_check"),
            ("numbered", "number_claims"),
            ("settle", "settle"),
            ("behind", "behind"),
            ("claims_behind", "claims_behind"),
            ("settle_claims", "claims_settle"),
            ("settle_claims", "claims_settle_cursor"),
            ("settle_claims", "claims_settle_finish"),
            ("settle_claims", "claims_settle_apply"),
            ("read", "ledger_read"),
            ("lend_families", "family_lend"),
            ("read_claims_served", "served_read"),
            ("read_claims", "import_plan"),
        ]
    );
}

/// Each `.lock(` and `.lock_mut(` of `source` that takes an argument, as the function it is
/// in and the label written there, or an empty label when the argument is not a literal. A
/// `.lock()` with no argument is a mutex, not the seam's lock.
fn acquisitions(source: &str) -> Vec<(&str, &str)> {
    let mut found: Vec<(usize, &str, &str)> = [".lock(", ".lock_mut("]
        .into_iter()
        .flat_map(|call| source.match_indices(call))
        .filter_map(|(at, call)| {
            let argument = source[at + call.len()..].trim_start();
            if argument.starts_with(')') {
                return None;
            }
            let label = argument
                .strip_prefix('"')
                .and_then(|rest| rest.split('"').next())
                .unwrap_or_default();
            let (_, after) = source[..at].rsplit_once("fn ")?;
            let function = after
                .split(|c: char| !c.is_alphanumeric() && c != '_')
                .next()?;
            Some((at, function, label))
        })
        .collect();
    found.sort_unstable();
    found
        .into_iter()
        .map(|(_, function, label)| (function, label))
        .collect()
}

#[tokio::test]
async fn seam_hold_histogram_measures_the_callback() {
    let seam = booted(&InMemoryLog::default()).await;
    let before = seam_histogram(1, "served_read", "sum");
    assert!(seam.read_claims_served(&mut |_| {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }));
    assert!(seam_histogram(1, "served_read", "sum") - before >= 0.020);
}

/// **The apply hold ends with the guard.** A publish kept waiting after the State
/// holds the write adds nothing to the apply hold sample.
#[tokio::test(flavor = "multi_thread")]
async fn apply_hold_ends_before_a_slow_publish() {
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    let seam = booted(&InMemoryLog::default()).await;
    let claims = super::logstore_tests::creating(&seam, "person:alpha", "alpha");
    let writer = Writer::default();
    let (holding, held) = mpsc::channel();
    let holder = writer.clone();
    let publication = std::thread::spawn(move || {
        let _pending = holder.hold_publication();
        holding.send(()).unwrap();
        std::thread::sleep(Duration::from_millis(300));
    });
    held.recv().unwrap();
    let before = seam_histogram(1, "apply", "sum");
    let began = Instant::now();
    writer
        .run(async move { seam.submit(vec![], claims, super::fixtures::at(1)).await })
        .await
        .expect("the write commits");
    let write = began.elapsed();
    let hold = seam_histogram(1, "apply", "sum") - before;
    publication.join().unwrap();
    // The write waited on the held publication, so the case is about a slow publish.
    assert!(
        write >= Duration::from_millis(250),
        "the publish did not wait: {write:?}"
    );
    assert!(hold < 0.150, "the apply hold counted the publish: {hold}s");
}

/// A heartbeat home a case takes down and counts the reads of.
struct Home {
    down: Arc<AtomicBool>,
    calls: Arc<AtomicUsize>,
}

#[async_trait]
impl LeaseSource for Home {
    async fn renewals(&self) -> Result<Vec<LeaseRenewal>, MemoryError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        match self.down.load(Ordering::SeqCst) {
            true => Err(MemoryError::Store("the heartbeat home is down".into())),
            false => Ok(Vec::new()),
        }
    }
}

async fn served() -> (ServedState, Arc<AtomicBool>, Arc<AtomicUsize>) {
    let log = InMemoryLog::default();
    let seam = booted(&log).await;
    let down = Arc::new(AtomicBool::new(false));
    let calls = Arc::new(AtomicUsize::new(0));
    let state = ServedState::over_lender(
        Writer::default(),
        seam as Arc<dyn ClaimsLender>,
        Arc::new(Home {
            down: down.clone(),
            calls: calls.clone(),
        }),
    );
    (state, down, calls)
}

/// A read that is of roles, whatever kind it names.
async fn a_read_of_roles(state: &ServedState) -> Result<(), MemoryError> {
    state
        .reads()
        .keys_holding(jojobot_domain::session::ROLE_HOLDER, &Test::Exists, None)
        .await
        .map(|_| ())
}

/// **Every read is held while the rail is uncertain and the State is unfilled**, and
/// answers once a fill has marked it filled.
#[tokio::test]
async fn a_read_is_held_while_the_rail_is_uncertain_until_a_fill() {
    let (state, _down, _calls) = served().await;
    state.writer().mark_uncertain("memory");

    state
        .reads()
        .declared_types()
        .await
        .expect_err("an unfilled State on an uncertain rail is held");

    state.rebuild().await.expect("the fill reads nothing");
    state
        .reads()
        .declared_types()
        .await
        .expect("the filled State answers");
}

/// **A failed lease load holds the reads of roles and no other read** (rule 130): a role
/// read over a State without the renewals would serve a lapsed lease as live.
#[tokio::test]
async fn a_failed_lease_load_holds_the_reads_of_roles_and_no_other() {
    let (state, down, _calls) = served().await;
    state.rebuild().await.expect("the fill reads nothing");
    down.store(true, Ordering::SeqCst);

    state
        .load_leases()
        .await
        .expect_err("the heartbeat home is down");

    a_read_of_roles(&state)
        .await
        .expect_err("a read of roles is held while the renewals are missing");
    state
        .reads()
        .declared_types()
        .await
        .expect("a read that is not of roles answers");
}

/// **A read of roles retries the load once the backoff has passed, and answers once it
/// succeeds with no write between.** Within the backoff it asks the home nothing.
#[tokio::test]
async fn a_read_of_roles_retries_the_load_and_answers_once_the_home_is_up() {
    let (state, down, calls) = served().await;
    state.rebuild().await.expect("the fill reads nothing");
    down.store(true, Ordering::SeqCst);
    state
        .load_leases()
        .await
        .expect_err("the heartbeat home is down");
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    a_read_of_roles(&state)
        .await
        .expect_err("held within the backoff");
    assert_eq!(
        calls.load(Ordering::SeqCst),
        1,
        "a read within the backoff asks the home nothing"
    );

    down.store(false, Ordering::SeqCst);
    tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    a_read_of_roles(&state)
        .await
        .expect("the load succeeds and the read answers");
    assert_eq!(calls.load(Ordering::SeqCst), 2, "one reload");
}

/// **A fill after a failed load reads the home again**, and a failure there is the fill's.
#[tokio::test]
async fn a_fill_after_a_failed_load_reads_the_home_again() {
    let (state, down, calls) = served().await;
    down.store(true, Ordering::SeqCst);
    state
        .load_leases()
        .await
        .expect_err("the heartbeat home is down");

    state
        .rebuild()
        .await
        .expect_err("the fill owes the renewals and cannot read them");
    assert_eq!(calls.load(Ordering::SeqCst), 2);

    down.store(false, Ordering::SeqCst);
    state.rebuild().await.expect("the fill reads the home");
    a_read_of_roles(&state)
        .await
        .expect("the renewals are laid, so a read of roles answers");
}

/// **A state over a log that holds a role**, the home it reads the renewals from, the switch
/// that takes the home down and the count of reads the home was asked.
async fn served_with_a_role() -> (
    ServedState,
    jojobot_domain::memory::EntityId,
    Arc<AtomicBool>,
    Arc<AtomicUsize>,
) {
    let (_writes, _reads, seam, _log, _home) = super::logstore_tests::writes_over_a_role().await;
    let down = Arc::new(AtomicBool::new(false));
    let calls = Arc::new(AtomicUsize::new(0));
    let state = ServedState::over_lender(
        Writer::default(),
        seam as Arc<dyn ClaimsLender>,
        Arc::new(Home {
            down: down.clone(),
            calls: calls.clone(),
        }),
    );
    state.rebuild().await.expect("the fill reads nothing");
    (
        state,
        jojobot_domain::memory::EntityId("role:alpha".into()),
        down,
        calls,
    )
}

/// **A read that can serve a role's lease is held while the State lacks the renewals,
/// whatever it names** (rule 130): one role's document, every document and a role's
/// fields carry a role at the moment of its claim, which reads a lapsed lease as live.
#[tokio::test]
async fn a_failed_lease_load_holds_every_read_that_can_serve_a_role() {
    let (state, role, down, _calls) = served_with_a_role().await;
    state
        .reads()
        .fields(&role)
        .await
        .expect("the control: the role reads");
    down.store(true, Ordering::SeqCst);
    state
        .load_leases()
        .await
        .expect_err("the heartbeat home is down");

    let reads = state.reads();
    reads
        .fields(&role)
        .await
        .expect_err("a role's fields are held");
    reads
        .scan_entity(&role)
        .await
        .expect_err("a role's document is held");
    reads.scan().await.expect_err("every document is held");
}

/// **While the home is down, reads of roles share one reload** and none starts another
/// within the backoff after a failure, so a walk over many roles does not queue a writer
/// job per read: the first read asks the home once and the other fifteen are answered from
/// its failure.
#[tokio::test]
async fn reads_of_roles_while_the_home_is_down_share_one_reload() {
    let (state, role, down, calls) = served_with_a_role().await;
    down.store(true, Ordering::SeqCst);
    state
        .load_leases()
        .await
        .expect_err("the heartbeat home is down");
    state.backing_off_for(3_600_000);
    state.forget_the_failure();
    let before = calls.load(Ordering::SeqCst);

    let reads = state.reads();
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

/// **The failure the backoff counts from is recorded by the load that failed and cleared by
/// any load that succeeds.** A read within the backoff asks the home nothing; a fill that
/// recovers the renewals lets the next read answer; a failure after a recovery holds the
/// reads at once, so the read after it does not ask the home again.
#[tokio::test]
async fn a_load_records_its_failure_and_a_recovery_clears_it() {
    let (state, role, down, calls) = served_with_a_role().await;
    state.backing_off_for(3_600_000);
    down.store(true, Ordering::SeqCst);
    state
        .load_leases()
        .await
        .expect_err("the heartbeat home is down");
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    state
        .reads()
        .fields(&role)
        .await
        .expect_err("a read within the backoff is held");
    assert_eq!(
        calls.load(Ordering::SeqCst),
        1,
        "a read within the backoff asks the home nothing"
    );

    down.store(false, Ordering::SeqCst);
    state
        .rebuild()
        .await
        .expect("a fill lays the renewals over the State");
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    state
        .reads()
        .fields(&role)
        .await
        .expect("the role reads once the fill has recovered it");

    down.store(true, Ordering::SeqCst);
    state
        .load_leases()
        .await
        .expect_err("the home is down again");
    assert_eq!(calls.load(Ordering::SeqCst), 3);
    state
        .reads()
        .fields(&role)
        .await
        .expect_err("the failure after a recovery holds the read at once");
    assert_eq!(
        calls.load(Ordering::SeqCst),
        3,
        "the failure was recorded when it happened, so the read asked the home nothing"
    );
}

/// **A role read made inside a writer job does not wait for a reload queued behind that
/// job.** A task outside the job reads a role and holds the one reload while it waits for
/// the writer; the job reads a role while it holds the writer. If the job waited for the
/// reload the two would wait on each other for good. Each is bounded by a timeout.
#[tokio::test]
async fn a_role_read_inside_a_job_does_not_wait_for_a_reload_queued_behind_that_job() {
    use std::time::Duration;
    let (state, role, down, _calls) = served_with_a_role().await;
    down.store(true, Ordering::SeqCst);
    state
        .load_leases()
        .await
        .expect_err("the heartbeat home is down");
    state.forget_the_failure();
    let writer = state.writer();
    let submitted = writer.submitted_jobs();
    let reads = state.reads();

    // The job holds the writer until the outside task's reload is queued behind it, then
    // reads a role from inside.
    let job = {
        let (reads, role, writer) = (reads.clone(), role.clone(), writer.clone());
        tokio::spawn(async move {
            let queued = writer.clone();
            writer
                .run_as_a_job(async move {
                    while queued.submitted_jobs() < submitted + 2 {
                        tokio::task::yield_now().await;
                    }
                    reads.fields(&role).await
                })
                .await
        })
    };
    while writer.submitted_jobs() < submitted + 1 {
        tokio::task::yield_now().await;
    }
    let outside = {
        let (reads, role) = (reads.clone(), role.clone());
        tokio::spawn(async move { reads.fields(&role).await })
    };

    tokio::time::timeout(Duration::from_secs(5), job)
        .await
        .expect("the read inside the job does not wait for the reload queued behind it")
        .expect("joined")
        .expect_err("the role is held while the home is down");
    tokio::time::timeout(Duration::from_secs(5), outside)
        .await
        .expect("the read outside the job finishes once the job has")
        .expect("joined")
        .expect_err("the role is held while the home is down");
}

/// **A role read made from inside a writer job retries the lease load in that job** and
/// neither waits on the job it runs in nor hangs. While the home is down the read is an
/// error, and once it is up the same read answers.
#[tokio::test]
async fn a_role_read_inside_a_writer_job_retries_the_lease_load_without_waiting_on_it() {
    use std::time::Duration;
    let (state, role, down, _calls) = served_with_a_role().await;
    down.store(true, Ordering::SeqCst);
    state
        .load_leases()
        .await
        .expect_err("the heartbeat home is down");
    let reads = state.reads();
    let writer = state.writer();
    let in_a_job = |reads: jojobot_domain::log::claims::Reads,
                    role: jojobot_domain::memory::EntityId| {
        writer.run_as_a_job(async move { reads.fields(&role).await })
    };

    tokio::time::timeout(
        Duration::from_secs(5),
        in_a_job(reads.clone(), role.clone()),
    )
    .await
    .expect("the read inside the job does not wait on the job it runs in")
    .expect_err("the role is not served while the renewals are missing");

    down.store(false, Ordering::SeqCst);
    state.forget_the_failure();
    tokio::time::timeout(Duration::from_secs(5), in_a_job(reads, role))
        .await
        .expect("the read inside the job does not wait on the job it runs in")
        .expect("the retried load answers the role");
}

/// **A filled State answers every read while the rail is uncertain, and says whole what a
/// merge left** (rule 130): a read that learns whether a write landed is told the State at its
/// last applied batch, never the store's, and the state owns no store to ask. The case holds a
/// thing and its claim, a merge survivor with the folded thing's claim and holder, and a role.
#[tokio::test]
async fn a_filled_state_answers_every_read_while_the_rail_is_uncertain() {
    use jojobot_domain::memory::{EntityId, NewEntity, NewFact};

    let (writes, _reads, seam, _log, _home) = super::logstore_tests::writes_over_a_role().await;
    let (thing, gone) = (
        EntityId("person:lisa".into()),
        EntityId("person:bart".into()),
    );
    for (handle, name) in [(&thing, "Lisa"), (&gone, "Bart")] {
        writes
            .add_entity(NewEntity::new(handle.clone(), name, "fixture"))
            .await
            .expect("added")
            .written()
            .expect("not blocked");
    }
    writes
        .capture(NewFact::about(
            thing.clone(),
            "before the unknown commit",
            jiff::civil::date(2026, 9, 1),
        ))
        .await
        .expect("captured")
        .written()
        .expect("not blocked");
    let mut assigned = NewFact::about(gone.clone(), "assigned", jiff::civil::date(2026, 9, 2));
    assigned.fields = [("agent".to_string(), "bot:homer".to_string())].into();
    assigned.sets = ["agent".to_string()].into();
    writes
        .capture(assigned)
        .await
        .expect("captured")
        .written()
        .expect("not blocked");
    writes
        .merge(
            &gone,
            &thing,
            Some("filed twice"),
            jiff::civil::date(2026, 9, 3),
            &EntityId("bot:homer".into()),
            None,
        )
        .await
        .expect("the merge lands");

    let state = ServedState::over_lender(
        Writer::default(),
        seam as Arc<dyn ClaimsLender>,
        Arc::new(Home {
            down: Arc::default(),
            calls: Arc::default(),
        }),
    );
    state.rebuild().await.expect("the fill reads nothing");
    state.writer().mark_uncertain("memory");
    let reads = state.reads();

    let claims = reads.recall(&thing).await.expect("served from the State");
    assert!(
        claims
            .iter()
            .any(|fact| fact.content == "before the unknown commit"),
        "{claims:?}"
    );
    reads
        .recall(&EntityId("role:alpha".into()))
        .await
        .expect("a role is served from the State");
    let documents = reads
        .scan()
        .await
        .expect("the whole scan comes from the State");
    let survivor = documents
        .iter()
        .find(|doc| doc.entity.as_ref().is_some_and(|entity| entity.id == thing))
        .expect("the survivor is listed");
    assert!(survivor.facts.iter().any(|fact| fact.content == "assigned"));
    let holders = reads
        .keys_holding("agent", &Test::NotEquals(String::new()), None)
        .await
        .expect("holders from the State");
    assert_eq!(holders, vec![thing]);
}

/// **An address the State cannot follow is refused, not read from elsewhere.** A State that
/// lends nothing, as the seam does while it is behind the log, answers no read: the read of
/// where an address went is an error.
#[tokio::test]
async fn an_address_the_state_cannot_follow_is_refused() {
    use jojobot_domain::memory::{EntityId, FactAddress, FactId};

    struct Untrusted;
    impl ClaimsLender for Untrusted {
        fn lend(&self, _read: &mut dyn FnMut(&jojobot_domain::log::claims::State)) -> bool {
            false
        }
    }
    let state = ServedState::over_lender(
        Writer::default(),
        Arc::new(Untrusted),
        Arc::new(Home {
            down: Arc::default(),
            calls: Arc::default(),
        }),
    );
    state.rebuild().await.expect("the fill reads nothing");
    state.writer().mark_uncertain("memory");
    let asked = FactAddress::new(EntityId("person:alpha".into()), FactId("f1".into()));
    state
        .reads()
        .moved_address(&asked)
        .await
        .expect_err("a State that lends nothing answers no read");
}

/// **A write lands while a snapshot is encoded**, and the snapshot is the State before it.
#[tokio::test]
async fn a_write_lands_while_a_snapshot_is_encoded_and_the_snapshot_does_not_hold_it() {
    use super::fixtures::{actor, at, request_id, spent};
    use jojobot_domain::log::Position;
    let log = jojobot_domain::log::testing::InMemoryLog::default();
    let seam = super::Seam::over(std::sync::Arc::new(log)).await.unwrap();
    let held = |seam: &super::Seam| {
        seam.read(|ledger| ledger.lookup(&actor(), &request_id(), at(1)).is_some())
    };
    let set = seam.while_encoding.set(Box::new(|seam| {
        assert!(
            seam.held.try_write().is_ok(),
            "the encode holds the State's lock"
        );
        seam.applied_commit(&[spent()], &[], &[], 2, false, Position(1));
    }));
    assert!(set.is_ok());

    let (blob, covered) = seam.encoded().unwrap();

    assert!(held(&seam), "the write did not reach the served State");
    assert_eq!(
        covered,
        Position(0),
        "the snapshot covers the State it took"
    );
    let taken: super::Projection = serde_json::from_slice(&blob).unwrap();
    assert!(!taken.ledger_seen, "the snapshot holds the later write");
}
