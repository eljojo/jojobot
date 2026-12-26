//! **The state a served process keeps beside the claims State**: what it serves after a merge
//! and while its writer lends nothing. No memory port stands anywhere in it.

use jojobot_domain::log::testing::InMemoryLog;
use jojobot_domain::memory::filter::Test;
use jojobot_domain::testing::*;

use super::logstore_tests::booted;
use crate::served_state::ServedState;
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
        a.lend_families(&mut |_| {
            started.send(Instant::now()).unwrap();
            std::thread::sleep(Duration::from_millis(200));
        })
    });
    let start = start.recv().unwrap();
    std::thread::sleep(Duration::from_millis(10));
    let b = seam.clone();
    let reader_b = std::thread::spawn(move || {
        let began = Instant::now();
        b.lend_families(&mut |_| finished.send(began.elapsed()).unwrap())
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
        include_str!("gated.rs"),
        include_str!("test_only.rs"),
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
            ("append", "commit_check"),
            ("append", "commit_head"),
            ("append", "commit_unknown"),
            ("open", "boot_report"),
            ("applied", "applied"),
            ("encoded", "snapshot"),
            ("catch_up", "catch_up_reset"),
            ("catch_up", "catch_up_cursor"),
            ("catch_up", "catch_up_finish"),
            ("catch_up", "catch_up_apply"),
            ("stage_import", "import_check"),
            ("admit", "admit_behind"),
            ("admit", "admit_import"),
            ("checked", "members_check"),
            ("numbered", "number_claims"),
            ("settle", "settle"),
            ("behind", "behind"),
            ("settle_claims", "claims_settle"),
            ("settle_claims", "claims_settle_cursor"),
            ("settle_claims", "claims_settle_finish"),
            ("settle_claims", "claims_settle_apply"),
            ("read_teaching", "teaching_read"),
            ("lend_families", "served_read"),
            ("lend_now", "served_read"),
            ("answers_now", "served_read"),
            ("read_claims", "import_plan"),
            ("set_behind", "set_behind"),
            ("claims_behind", "claims_behind"),
            ("read", "ledger_read"),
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
    assert!(seam.lend_families(&mut |_| {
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

/// **The served State says whole what a merge left** (rule 130): a read is told the State at
/// its last applied batch, never the store's, and the state owns no store to ask. The case holds a
/// thing and its claim, a merge survivor with the folded thing's claim and holder, and a role.
#[tokio::test]
async fn the_served_state_says_whole_what_a_merge_left() {
    use jojobot_domain::memory::{EntityId, NewEntity};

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
        .capture(build_new_fact(
            thing.clone(),
            "before the unknown commit",
            jiff::civil::date(2026, 9, 1),
        ))
        .await
        .expect("captured")
        .written()
        .expect("not blocked");
    let mut assigned = build_new_fact(gone.clone(), "assigned", jiff::civil::date(2026, 9, 2));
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

    let state = ServedState::over(Writer::holding(seam));
    let reads = state.reads();

    let claims = reads.recall(&thing).expect("served from the State");
    assert!(
        claims
            .iter()
            .any(|fact| fact.content == "before the unknown commit"),
        "{claims:?}"
    );
    reads
        .recall(&EntityId("role:alpha".into()))
        .expect("a role is served from the State");
    let documents = reads.scan().expect("the whole scan comes from the State");
    let survivor = documents
        .iter()
        .find(|doc| doc.entity.as_ref().is_some_and(|entity| entity.id == thing))
        .expect("the survivor is listed");
    assert!(survivor.facts.iter().any(|fact| fact.content == "assigned"));
    let holders = reads
        .keys_holding("agent", &Test::NotEquals(String::new()), None)
        .expect("holders from the State");
    assert_eq!(holders, vec![thing]);
}

/// **An address the State cannot follow is refused, not read from elsewhere.** A State that
/// lends nothing, as the seam does while it is behind the log, answers no read: the read of
/// where an address went is an error.
#[tokio::test]
async fn an_address_the_state_cannot_follow_is_refused() {
    use jojobot_domain::memory::{EntityId, FactAddress, FactId};

    // No seam is open on this writer, so it lends nothing.
    let state = ServedState::over(Writer::default());
    let asked = FactAddress::new(EntityId("person:alpha".into()), FactId("f1".into()));
    state
        .reads()
        .moved_address(&asked)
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
        let range = jojobot_domain::log::Range {
            first: Position(1),
            last: Position(1),
        };
        let members = vec![jojobot_domain::log::projection::Member::Ledger(spent())];
        seam.applied_commit(crate::replica::StoredBatch::committed(
            range, members, false,
        ));
    }));
    assert!(set.is_ok());

    let (blob, covered) = seam.encoded().unwrap();

    assert!(held(&seam), "the write did not reach the served State");
    assert_eq!(
        covered,
        Position(0),
        "the snapshot covers the State it took"
    );
    let taken: super::Projection =
        serde_json::from_slice(&zstd::stream::decode_all(&blob[..]).unwrap()).unwrap();
    assert!(!taken.ledger_seen, "the snapshot holds the later write");
}

/// Live writes refresh immediately; replay rebuilds once after its last batch.
#[tokio::test]
async fn replay_writer_map_refreshes_once_and_matches_live_writes() {
    use jojobot_domain::memory::EntityId;
    let (writes, seam, log, person) = super::logstore_tests::writes_with_a_bot_and_homer().await;
    let bot = EntityId("bot:homer".into());
    let map = || seam.lock("test").0.projection.working_on_writers.clone();
    let before = seam.lock("test").0.writer_refreshes;
    let mut fact = build_new_fact(bot.clone(), "working", jiff::civil::date(2026, 9, 1));
    fact.fields = [("working_on".into(), person.to_string())].into();
    fact.sets = ["working_on".into()].into();
    fact.session = Some("run-a".into());
    let address = writes
        .capture(fact)
        .await
        .unwrap()
        .written()
        .unwrap()
        .address();
    assert_eq!(map(), [(bot.clone(), Some("run-a".into()))].into());
    assert_eq!(seam.lock("test").0.writer_refreshes, before + 1);
    let check = |boot: crate::log_snapshot::Boot| {
        assert_eq!(
            serde_json::to_value(&boot.replica.projection).unwrap(),
            serde_json::to_value(&seam.lock("test").0.projection).unwrap(),
        );
        assert_eq!(boot.replica.projection.working_on_writers, map());
        assert_eq!(boot.replica.writer_refreshes, 1, "replay rebuilds once");
    };
    check(crate::log_snapshot::boot(&log).await.unwrap());
    // A second boot restores the snapshot that the full replay published.
    check(crate::log_snapshot::boot(&log).await.unwrap());
    writes
        .update_fact(
            &address,
            build_fact_patch()
                .with_clear_fields(vec!["working_on".into()])
                .with_session(Some("run-b".into())),
            &bot,
        )
        .await
        .unwrap()
        .written()
        .unwrap();
    assert!(map().is_empty());
    assert_eq!(seam.lock("test").0.writer_refreshes, before + 2);
    check(crate::log_snapshot::boot(&log).await.unwrap());
    log.replace_snapshot(None);
    check(crate::log_snapshot::boot(&log).await.unwrap());
}

/// A refused batch does not leave the preceding claims with an old writer map.
#[tokio::test]
async fn replay_page_error_refreshes_the_applied_claims() {
    refused_replay_page(false).await;
}

#[tokio::test]
async fn replay_claims_page_error_refreshes_the_applied_claims() {
    refused_replay_page(true).await;
}

async fn refused_replay_page(settle: bool) {
    use jojobot_domain::log::{BatchId, LogStore, SealedBatch};
    use jojobot_domain::memory::EntityId;
    let (writes, live, log, person) = super::logstore_tests::writes_with_a_bot_and_homer().await;
    let reader = super::Seam::over(std::sync::Arc::new(log.clone()))
        .await
        .unwrap();
    let bot = EntityId("bot:homer".into());
    let mut fact = build_new_fact(bot.clone(), "working", jiff::civil::date(2026, 9, 1));
    fact.fields = [("working_on".into(), person.to_string())].into();
    fact.sets = ["working_on".into()].into();
    fact.session = Some("run-a".into());
    writes.capture(fact).await.unwrap().written().unwrap();
    let head = live.applied().unwrap();
    let tail = log.read_from(reader.applied().unwrap(), 1).await.unwrap();
    // Keep the emitted envelope and replace its kind with an unknown mail kind.
    let mut future: serde_json::Value = serde_json::from_slice(&tail[0].members()[0]).unwrap();
    future["event_kind"] = "MailSomethingNew".into();
    let refused = SealedBatch::seal(
        BatchId("future-mail".into()),
        head,
        super::fixtures::at(3),
        crate::ledger_log::REPRESENTATION_VERSION,
        vec![serde_json::to_vec(&future).unwrap()],
    )
    .unwrap();
    log.append(head, &refused).await.unwrap();
    if settle {
        reader.lock_mut("test").0.claims_unreadable = Some("retry claims".into());
        assert!(reader.settle_claims().await.is_err());
    } else {
        assert!(reader.catch_up().await.is_err());
    }
    let mut served = None;
    reader.lend_now(&mut |state| {
        served = Some(state.working_on_writers.clone());
    });
    assert_eq!(
        served.unwrap(),
        live.lock("test").0.projection.working_on_writers
    );
    assert_eq!(reader.lock("test").0.claims_applied, head);
}

/// **A thread that holds the State does not ask for it again.** `std`'s lock admits no new
/// reader while a writer waits, so the second take and the writer wait for each other for
/// ever. A debug build refuses the second take, so the first case that reaches such a path
/// fails.
#[cfg(debug_assertions)]
#[tokio::test]
#[should_panic(expected = "served_read")]
async fn a_thread_that_holds_the_state_is_refused_when_it_asks_again() {
    let seam = booted(&InMemoryLog::default()).await;
    seam.lend_families(&mut |_| seam.lend_now(&mut |_| {}));
}
