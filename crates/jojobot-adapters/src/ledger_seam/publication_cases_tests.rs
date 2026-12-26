//! **What the State serves around a damaged, delayed or racing batch**: the behaviour a
//! change to how the State is published has to keep.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use jojobot_domain::log::claims::ClaimEvent;
use jojobot_domain::log::sessions::Begin;
use jojobot_domain::log::testing::{Fault, FaultLog, InMemoryLog};
use jojobot_domain::log::{BatchId, Event, LogStore, ObjectId, Position, SealedBatch};
use jojobot_domain::mailbox::MailboxName;
use jojobot_domain::memory::{EntityId, MemoryError, NewEntity};
use jojobot_domain::request;
use jojobot_domain::session::SessionState;
use jojobot_domain::session::role_write::RoleWrite;
use jojobot_domain::testing::{build_new_fact, build_new_message};

use super::Seam;
use super::fixtures::{actor, at, request_id, spent};
use super::logstore_tests::{
    a_call, booted, creating, landed_under_alpha, writes_over_a_role, writes_with_a_bot_and_homer,
};
use crate::ledger_log::{LedgerError, REPRESENTATION_VERSION};
use crate::testing::log_harness::LogHarness;
use crate::writer::Writer;
use crate::writer::publish::{Change, Subscriber};

const UNREADABLE_CLAIM: &[u8] = br#"{"event_kind":"ClaimsSomethingNew","meaning_version":1,"actor":null,"run":null,"session_card":null,"request":null,"part":null,"occurred_at":null,"written_at":null,"imported_source_time":null,"payload":{"shape":"SomethingNew"}}"#;

fn encoded(events: &[Event<ClaimEvent>]) -> Vec<Vec<u8>> {
    events
        .iter()
        .map(crate::claims_log::codec::encode)
        .collect()
}

/// The last position the log holds.
async fn head(log: &InMemoryLog) -> Position {
    log.read_from(Position(0), 256)
        .await
        .expect("the log reads")
        .last()
        .map_or(Position(0), |batch| batch.range().last)
}

/// Append `members` as another writer's batch, past the seam.
async fn append_raw(log: &InMemoryLog, id: &str, members: Vec<Vec<u8>>) -> Position {
    let at_head = head(log).await;
    let batch = SealedBatch::seal(
        BatchId(id.into()),
        at_head,
        at(1),
        REPRESENTATION_VERSION,
        members,
    )
    .expect("a batch");
    log.append(at_head, &batch)
        .await
        .expect("the batch appends");
    batch.range().last
}

/// The creation of `person:bart` around `second`: three members.
fn around(seam: &Seam, second: &[u8]) -> Vec<Vec<u8>> {
    let mut members = encoded(&creating(seam, "person:bart", "badge-9"));
    members.insert(1, second.to_vec());
    members
}

fn holds_bart(seam: &Seam) -> bool {
    seam.read_claims(|state| state.resolve("person:bart").is_some())
}

fn holds_the_spent_id(seam: &Seam) -> bool {
    seam.read(|ledger| ledger.lookup(&actor(), &request_id(), at(1)).is_some())
}

/// **A claims member that does not read holds back every claims member of its batch**, the
/// readable ones on both sides too, while the other families of the batch apply.
#[tokio::test]
async fn one_unreadable_claims_member_holds_every_claim_of_its_batch() {
    let log = InMemoryLog::default();
    let seam = booted(&log).await;
    let before = seam.applied().expect("settled");
    let mut members = encoded(&creating(&seam, "person:bart", "badge-9"));
    members.insert(1, UNREADABLE_CLAIM.to_vec());
    assert_eq!(members.len(), 3);
    members.push(crate::ledger_log::codec::encode(&spent()));
    let end = append_raw(&log, "damaged", members).await;

    seam.catch_up().await.expect("the other families go on");

    assert!(!holds_bart(&seam), "a claim of the damaged batch applied");
    assert!(holds_the_spent_id(&seam), "the ledger member did not apply");
    assert_eq!(seam.applied(), Some(end));
    assert_eq!(seam.lock("test").0.claims_applied, before);
    assert!(!seam.answers_now() && seam.encoded().is_err());
}

/// **A member of another family that does not read refuses the whole batch**, live and at
/// boot: nothing of it applies, the position stays and no boot opens over it.
#[tokio::test]
async fn an_unreadable_member_of_another_family_refuses_the_whole_batch() {
    for bad in [
        r#"{"event_kind":"TeachingSomethingNew"}"#,
        r#"{"event_kind":"LedgerSomethingNew"}"#,
        r#"{"event_kind":"MailSomethingNew"}"#,
        r#"{"event_kind":"SessionsSomethingNew"}"#,
        r#"{}"#,
        "not json",
    ] {
        let log = InMemoryLog::default();
        let seam = booted(&log).await;
        let before = seam.applied();
        append_raw(&log, "damaged", around(&seam, bad.as_bytes())).await;

        let read = seam.catch_up().await;

        assert!(
            matches!(read, Err(LedgerError::Store(_))),
            "{bad}: {read:?}"
        );
        assert_eq!(seam.applied(), before, "{bad}");
        assert!(!holds_bart(&seam), "{bad}");
        assert!(
            Seam::over(Arc::new(log)).await.is_err(),
            "{bad}: a boot opened over it"
        );
    }
}

/// **A member of a family this build does not have is skipped**, and the members around it
/// apply at their own positions.
#[tokio::test]
async fn a_member_of_no_known_family_is_skipped_between_the_others() {
    let log = InMemoryLog::default();
    let seam = booted(&log).await;
    let members = around(&seam, br#"{"event_kind":"OtherSomethingNew"}"#);
    let end = append_raw(&log, "foreign", members).await;

    seam.catch_up().await.expect("the batch applies");

    assert!(holds_bart(&seam));
    assert_eq!(seam.applied(), Some(end));
    assert!(seam.answers_now());
}

/// **A head moved by a batch that does not read refuses every later write, and nothing marks
/// the State behind**: reads are still lent and a snapshot is still taken.
#[tokio::test]
async fn a_head_moved_by_an_unreadable_mail_batch_refuses_writes_and_leaves_reads_lent() {
    let log = InMemoryLog::default();
    let seam = booted(&log).await;
    let bad = br#"{"event_kind":"MailSomethingNew"}"#.to_vec();
    let end = append_raw(&log, "damaged", vec![bad]).await;

    for _ in 0..2 {
        let refused = seam
            .submit(vec![], creating(&seam, "person:lisa", "badge-2"), at(2))
            .await;
        assert!(matches!(refused, Err(LedgerError::Store(_))), "{refused:?}");
    }

    assert_eq!(head(&log).await, end, "a refused write appended");
    assert!(!seam.behind() && seam.answers_now() && seam.encoded().is_ok());
}

/// **While the claims are behind, a claims write spends no request id** and a write of the
/// ledgers alone lands.
#[tokio::test]
async fn a_write_refused_behind_a_damaged_claim_spends_no_id_and_the_ledgers_go_on() {
    let (writes, seam, log, homer) = writes_with_a_bot_and_homer().await;
    append_raw(&log, "damaged", vec![UNREADABLE_CLAIM.to_vec()]).await;
    seam.catch_up().await.expect("the other families go on");
    let end = head(&log).await;

    let scope = a_call("alpha");
    let refused = request::within(
        scope.clone(),
        request::armed(async { writes.set_prose(&homer, "Homer keeps bees.", None).await }),
    )
    .await;

    assert!(matches!(refused, Err(MemoryError::Store(_))), "{refused:?}");
    assert!(!scope.was_spent());
    assert_eq!(landed_under_alpha(&seam), None);
    assert_eq!(head(&log).await, end, "the refused write appended");

    seam.submit(vec![spent()], vec![], at(1))
        .await
        .expect("a write of the ledgers alone lands");
    assert!(holds_the_spent_id(&seam));
}

/// **A claims State that lags is read up to the log exactly**: it ends where an independent
/// replay of the log ends.
#[tokio::test]
async fn a_lagging_claims_state_catches_up_to_what_a_replay_holds() {
    let log = InMemoryLog::default();
    let live_seam = booted(&log).await;
    let reader = Seam::over(Arc::new(log.clone())).await.expect("a reader");
    reader.lock_mut("test").0.claims_unreadable = Some("a kind not held yet".into());
    for (handle, badge) in [("person:bart", "badge-9"), ("person:lisa", "badge-2")] {
        live_seam
            .submit(vec![], creating(&live_seam, handle, badge), at(1))
            .await
            .expect("the thing commits");
    }
    reader.catch_up().await.expect("the other families follow");
    assert!(!holds_bart(&reader), "a lagging State skipped ahead");

    reader
        .settle_claims()
        .await
        .expect("the member reads again");

    let replayed = crate::claims_log::test_only::replayed_from(&log).await;
    assert_eq!(
        serde_json::to_value(&reader.lock("test").0.projection.claims).unwrap(),
        serde_json::to_value(&replayed).unwrap(),
    );
    assert_eq!(reader.lock("test").0.claims_applied, head(&log).await);
    assert!(reader.answers_now());
}

/// **A commit still in flight leaves the State behind**: reads answer from before it, no
/// snapshot is taken and no write is decided. Whichever way it ends, the next write lands on
/// what the log then holds, and a boot holds the same.
#[tokio::test]
async fn a_delayed_commit_blocks_writes_until_it_ends_either_way() {
    for commits in [false, true] {
        let log = InMemoryLog::default();
        let seam = booted(&log).await;
        let delayed = creating(&seam, "person:bart", "badge-9");
        let next = creating(&seam, "person:lisa", "badge-2");
        log.inject(Fault::DelayedCommit).await;
        let lost = seam.submit(vec![], delayed, at(1)).await;
        assert!(matches!(lost, Err(LedgerError::Indeterminate)), "{lost:?}");
        assert!(seam.behind() && seam.encoded().is_err());
        assert!(seam.lend_families(&mut |view| {
            assert!(view.claims.resolve("person:bart").is_none());
        }));
        assert!(seam.submit(vec![], next.clone(), at(2)).await.is_err());

        log.finish_delayed(commits).await;
        seam.submit(vec![], next, at(3))
            .await
            .expect("the next write lands");

        let booted = Seam::over(Arc::new(log.clone())).await.expect("a boot");
        for state in [&seam, &booted] {
            assert_eq!(holds_bart(state), commits);
            assert!(state.read_claims(|claims| claims.resolve("person:lisa").is_some()));
        }
    }
}

/// What each delivery told, by the kind of change.
#[derive(Default)]
struct Told(Mutex<Vec<String>>);

#[async_trait]
impl Subscriber for Told {
    async fn changed(&self, changes: &[Change]) {
        let mut told = self.0.lock().expect("told");
        for change in changes {
            told.push(match change {
                Change::Appended(batch) => format!("appended {}", batch.range.last.0),
                Change::Things {
                    touched,
                    names_changed,
                } => format!("things {} {names_changed}", touched.len()),
            });
        }
    }
}

/// **A batch the seam recovers from the log is published as renamed things of unknown reach,
/// then as the batch**: after a lost confirmation and after a conflict alike.
#[tokio::test]
async fn a_recovered_batch_is_published_after_a_lost_confirmation_and_after_a_conflict() {
    for conflict in [false, true] {
        let log = InMemoryLog::default();
        let seam = booted(&log).await;
        let writer = Writer::default();
        let told = Arc::new(Told::default());
        let subscribed: Arc<dyn Subscriber> = told.clone();
        writer.subscribe_borrowed(Arc::downgrade(&subscribed));
        let other = encoded(&creating(&seam, "person:bart", "badge-9"));
        let lisa = creating(&seam, "person:lisa", "badge-2");
        let end = if conflict {
            Some(append_raw(&log, "other", other).await)
        } else {
            log.inject(Fault::LandedWithNoFence).await;
            None
        };

        let (job_seam, log_of_job) = (seam.clone(), log.clone());
        let end = writer
            .run(async move {
                assert!(job_seam.submit(vec![], lisa, at(1)).await.is_err());
                job_seam.settle().await.expect("the seam settles");
                match end {
                    Some(end) => end,
                    None => head(&log_of_job).await,
                }
            })
            .await;

        assert_eq!(
            *told.0.lock().expect("told"),
            ["things 0 true".to_string(), format!("appended {}", end.0)],
            "conflict: {conflict}"
        );
    }
}

/// Run `writes` while the seam encodes a snapshot, and hand back the snapshot, the bytes of
/// the State as it was before and the bytes of the State after.
async fn encoded_around<F>(seam: Arc<Seam>, writes: F) -> (Vec<u8>, Vec<u8>, Vec<u8>)
where
    F: std::future::Future<Output = ()> + Send + 'static,
{
    let bytes = |seam: &Seam| {
        let state = seam.lock("test").0.projection.clone();
        crate::log_snapshot::encode(&state).expect("the State encodes")
    };
    let before = bytes(&seam);
    let runtime = tokio::runtime::Handle::current();
    let writes = Mutex::new(Some(writes));
    let during: Box<dyn Fn(&Seam) + Send + Sync> = Box::new(move |_| {
        let writes = writes.lock().expect("writes").take().expect("one encode");
        runtime.block_on(writes);
    });
    assert!(seam.while_encoding.set(during).is_ok());
    let encoding = seam.clone();
    let (blob, _) = tokio::task::spawn_blocking(move || encoding.encoded())
        .await
        .expect("the encode returns")
        .expect("the State encodes");
    (blob, before, bytes(&seam))
}

/// **A snapshot being encoded holds none of a rename, a merge, a post or a wrap that lands
/// meanwhile.**
#[tokio::test(flavor = "multi_thread")]
async fn a_snapshot_holds_nothing_of_a_rename_merge_post_or_wrap_that_lands_meanwhile() {
    let world = LogHarness::boot(&Default::default(), &[]).await;
    for handle in ["bot:epsilon", "person:lisa", "person:marge", "person:bart"] {
        world
            .writes
            .add_entity(NewEntity::new(EntityId(handle.into()), handle, "fixture"))
            .await
            .expect("the add answers")
            .written()
            .expect("nothing blocks it");
    }
    let bot = EntityId("bot:epsilon".into());
    world
        .mail
        .create_mailbox(&MailboxName("epsilon".into()), &bot, None)
        .await
        .expect("a box");
    let run = jojobot_domain::log::RunId("tsttst".into());
    let begun = world
        .sessions
        .begin(
            Begin {
                run: run.clone(),
                bot: bot.clone(),
                focus: "fixture".into(),
                started_at: at(1),
                timezone: None,
                started_on: None,
                charter_told: None,
            },
            at(1),
        )
        .await
        .expect("the run begins");

    let (writes, mail, sessions) = (
        world.writes.clone(),
        world.mail.clone(),
        world.sessions.clone(),
    );
    let caller = bot.clone();
    let (blob, before, after) = encoded_around(world.seam(), async move {
        let day = jiff::civil::date(2026, 11, 2);
        writes
            .rename_entity(
                &EntityId("person:lisa".into()),
                &EntityId("person:maggie".into()),
                None,
                day,
                jojobot_domain::memory::Override::none(),
                None,
            )
            .await
            .expect("the rename commits");
        writes
            .merge(
                &EntityId("person:marge".into()),
                &EntityId("person:bart".into()),
                None,
                day,
                &caller,
                None,
            )
            .await
            .expect("the merge commits");
        mail.post_message(build_new_message(
            MailboxName("epsilon".into()),
            "a body",
            "bot:epsilon",
            at(2),
        ))
        .await
        .expect("the post commits");
        sessions
            .close(&begun, SessionState::Wrapped, at(3))
            .await
            .expect("the wrap commits");
    })
    .await;

    assert!(before != after, "no write landed during the encode");
    assert!(blob == before, "the snapshot holds a later write");
}

/// **A renewal of a role moves the served State and no edition taken before it**, appends
/// no batch and is no part of a snapshot.
#[tokio::test]
async fn an_edition_taken_before_a_role_renewal_keeps_the_moment_it_held() {
    let (writes, _reads, seam, log, _home) = writes_over_a_role().await;
    let mut claim = build_new_fact(
        EntityId("role:alpha".into()),
        jojobot_domain::session::role_keys::role_claim_content("alpha"),
        jiff::civil::date(2026, 11, 25),
    );
    let patch = RoleWrite::Claim {
        claimant: "alpha",
        now: at(1),
        agent: None,
        runs_agent: None,
    }
    .patch("alpha");
    claim.fields = patch.fields;
    claim.derived = patch.derived;
    claim.session = patch.session;
    let held = writes
        .capture(claim)
        .await
        .expect("the claim answers")
        .written()
        .expect("nothing blocks it");
    let end = head(&log).await;
    let edition = jojobot_domain::log::projection::State::clone(&seam.lock("test").0.projection);
    let moment = |state: &jojobot_domain::log::claims::State| {
        state
            .fields(&ObjectId("badge-r".into()), &state.declared_types())
            .get(jojobot_domain::session::ROLE_CLAIMED_AT)
            .cloned()
    };
    let claimed = moment(&edition.claims);
    let stored = crate::log_snapshot::encode(&edition).expect("the State encodes");

    writes
        .update_fact(
            &held.address(),
            RoleWrite::Renew {
                claimant: "alpha",
                at: at(1_800),
            }
            .patch("alpha"),
            &EntityId("bot:homer".into()),
        )
        .await
        .expect("the renewal answers")
        .written()
        .expect("nothing blocks it");

    assert!(claimed.is_some());
    assert_ne!(
        seam.read_claims(moment),
        claimed,
        "the renewal did not move"
    );
    assert_eq!(moment(&edition.claims), claimed, "the edition moved");
    assert_eq!(head(&log).await, end, "the renewal appended a batch");
    let served = seam.lock("test").0.projection.clone();
    assert!(
        crate::log_snapshot::encode(&served).expect("the State encodes") == stored,
        "the renewal reached the snapshot"
    );
}

/// **A read that is lent the State holds back no write.** `std`'s lock admits no new reader
/// while a writer waits, so a read that kept the lock would hold back the next write and,
/// behind it, every other read, for as long as it runs. It still reads one position.
#[tokio::test(flavor = "multi_thread")]
async fn a_long_read_holds_back_no_write() {
    let seam = booted(&InMemoryLog::default()).await;
    let bart = creating(&seam, "person:bart", "badge-9");

    let (reading, is_reading) = std::sync::mpsc::channel();
    let (release, released) = std::sync::mpsc::channel::<()>();
    let reader = seam.clone();
    let long = std::thread::spawn(move || {
        let mut saw_the_write = None;
        reader.lend_families(&mut |view| {
            reading.send(()).expect("the case waits");
            // Held until the case lets go.
            let _ = released.recv();
            saw_the_write = Some(view.claims.resolve("person:bart").is_some());
        });
        saw_the_write
    });
    is_reading.recv().expect("the long read is lent");

    let (landed, has_landed) = std::sync::mpsc::channel();
    let (writer, runtime) = (seam.clone(), tokio::runtime::Handle::current());
    let write = std::thread::spawn(move || {
        let wrote = runtime.block_on(writer.submit(vec![], bart, at(1)));
        landed.send(wrote.is_ok()).expect("the case waits");
    });
    let while_reading = has_landed.recv_timeout(std::time::Duration::from_secs(10));
    let served_meanwhile = while_reading.is_ok().then(|| holds_bart(&seam));
    drop(release);
    let saw_the_write = long.join().expect("the long read returns");
    write.join().expect("the write returns");

    assert_eq!(
        while_reading,
        Ok(true),
        "the write waited for a read that was lent the State"
    );
    assert_eq!(
        served_meanwhile,
        Some(true),
        "the next read holds the write"
    );
    assert_eq!(
        saw_the_write,
        Some(false),
        "the long read moved under its reader"
    );
}
