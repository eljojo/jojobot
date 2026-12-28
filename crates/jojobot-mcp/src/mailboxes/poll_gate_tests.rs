//! **A poll never waits behind the memory write gate.** A read of one's own
//! mailbox renews the caller's role claim, and a due renewal is a memory write.
//! These cases hold that write the way a long merge holds the gate, and ask
//! whether the read still answers.
//!
//! **What they prove and what they do not.** The renewal appends nothing: it is a row of the
//! heartbeat home, kept through the one writer, so a write that waits in the writer holds it.
//! Five of the six cases prove that the lease renews and that one renewal runs at a time; they
//! stay green when the writer is not held. The case of a hung renewal is the one that depends on
//! the hold. That a poll never waits for the writer is not proven by a mutation: the registry's
//! `settled()` is compiled for tests only, so a mutation that makes the poll wait for its
//! renewal does not build.

use jojobot_adapters::testing::log_harness::LogHarness;
use jojobot_domain::testing::*;
use serde_json::json;
use std::sync::Arc;

#[allow(unused_imports)]
use jojobot_domain::memory::*;

/// **The gate, as a case holds it.** Open until a case holds it; while it is
/// held a renewal waits, as a write waits behind a merge. Releasing lets every
/// waiting renewal through.
#[derive(Default)]
pub(crate) struct Gate {
    held: std::sync::atomic::AtomicBool,
    changed: tokio::sync::Notify,
}

impl Gate {
    pub(crate) fn hold(&self) {
        self.held.store(true, std::sync::atomic::Ordering::SeqCst);
    }

    pub(crate) fn release(&self) {
        self.held.store(false, std::sync::atomic::Ordering::SeqCst);
        self.changed.notify_waiters();
    }

    async fn passes(&self) {
        loop {
            let changed = self.changed.notified();
            tokio::pin!(changed);
            changed.as_mut().enable();
            if !self.held.load(std::sync::atomic::Ordering::SeqCst) {
                return;
            }
            changed.await;
        }
    }
}

// --- the cases ---------------------------------------------------------------

use std::sync::atomic::{AtomicUsize, Ordering};

use crate::Jojobot;
use crate::harness::{
    Served, assert_lease_had_lapsed, assert_lease_was_held, json_of, make_bot, run_name, sid_of,
};
use crate::session::testing::{Fault, FaultsAppendsNaming};

/// One world: a store whose writes to one thing wait for a gate, which holds the one writer
/// the way a long merge does, and a server for each moment a case asks about.
struct World {
    store: Arc<FaultsAppendsNaming>,
    served: crate::harness::Served,
    gate: Arc<Gate>,
    entered: Arc<AtomicUsize>,
    blocker: std::sync::Mutex<Option<tokio::task::JoinHandle<()>>>,
    teachings: Arc<jojobot_domain::teaching::testing::InMemoryTeachings>,
    registry: Arc<crate::sid::SessionRegistry>,
}

impl World {
    async fn new() -> Self {
        let store = FaultsAppendsNaming::new();
        Self {
            served: Served::of(LogHarness::bare_over_store(store.clone()).await),
            store,
            gate: Arc::default(),
            entered: Arc::default(),
            blocker: Default::default(),
            teachings: Arc::new(jojobot_domain::teaching::testing::InMemoryTeachings::new()),
            registry: Arc::new(crate::sid::SessionRegistry::new()),
        }
    }

    /// The server `elapsed_secs` after the claim was taken.
    fn at(&self, elapsed_secs: i64) -> Jojobot {
        Jojobot::new(
            self.served.ports(),
            self.teachings.clone(),
            self.registry.clone(),
        )
        .with_reads(self.served.reads.clone())
        .with_writes(self.served.writes.clone())
        .on_clock(jojobot_domain::clock::Clock::Stated {
            day: "2026-06-01".parse().expect("a date"),
            began: jiff::Timestamp::now() - jiff::SignedDuration::from_secs(elapsed_secs),
        })
    }

    /// A session of `gamma` that claimed the role `dev-dispatch` at the start.
    async fn claimed(&self) -> String {
        let start = self.at(0);
        make_bot(&start, "gamma").await;
        let args: serde_json::Value = serde_json::from_value(serde_json::json!({
            "bot": "gamma", "claim": "dev-dispatch", "resume": "new"
        }))
        .expect("boot arguments");
        let claimed = json_of(&start.call("start_here", args).await.expect("boot"));
        assert_eq!(claimed["session"]["claim"]["status"], "taken", "{claimed}");
        // **The blocker's own thing waits for the gate**: a write to it enters the writer, is
        // counted and waits, so the renewal a poll makes queues behind it.
        crate::memory::testing::ensure(&start, "person:homer").await;
        let gate = self.gate.clone();
        self.store.arm(
            "person:homer",
            Fault::Hold {
                wait: Arc::new(move || {
                    let gate = gate.clone();
                    Box::pin(async move { gate.passes().await })
                }),
                entered: self.entered.clone(),
            },
        );
        sid_of(&claimed).expect("a handle")
    }

    /// **Hold the writer**, as a merge holds it: a write enters it and waits for the gate, so
    /// every write after it, a renewal among them, queues. Returns once the write is in.
    async fn hold_the_writer(&self) {
        self.gate.hold();
        let writes = self.served.writes.clone();
        let held = tokio::spawn(async move {
            let blocker = jojobot_domain::memory::EntityId("person:homer".into());
            let fact = build_new_fact(
                blocker,
                "a write that holds the writer",
                jiff::civil::date(2026, 6, 1),
            );
            let _ = writes.capture(fact).await;
        });
        *self.blocker.lock().expect("the blocker") = Some(held);
        let before = self.entered.load(Ordering::SeqCst);
        for _ in 0..1000 {
            if self.entered.load(Ordering::SeqCst) > before {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        panic!("the write that holds the writer never reached the store");
    }

    /// Let the held write go, and wait until it has landed.
    async fn release_the_writer(&self) {
        self.gate.release();
        let held = self.blocker.lock().expect("the blocker").take();
        if let Some(held) = held {
            held.await.expect("the held write ends");
        }
    }

    /// A second session claiming the same role at `secs`: it says whether the
    /// first run's lease was still fresh then.
    async fn rival_at(&self, secs: i64) -> serde_json::Value {
        let args: serde_json::Value = serde_json::from_value(serde_json::json!({
            "bot": "gamma", "claim": "dev-dispatch", "resume": "new"
        }))
        .expect("boot arguments");
        json_of(&self.at(secs).call("start_here", args).await.expect("boot"))
    }
}

fn poll(sid: &str, counts_only: bool) -> serde_json::Value {
    json!({"counts_only": counts_only,"sid": sid.to_string()})
}

/// A poll that must answer without the gate: it fails rather than hangs.
async fn polled(server: &Jojobot, sid: &str, counts_only: bool) -> serde_json::Value {
    let answered = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        server.call("read_mailbox", poll(sid, counts_only)),
    )
    .await
    .unwrap_or_else(|_| panic!("the poll (counts_only {counts_only}) waited for the gate"))
    .expect("the poll answers");
    json_of(&answered)
}

/// Wait until `count` renewals have been kept. The writer that makes them runs on another
/// runtime, so the wait is in time and not in turns of this one.
async fn until_renewed(world: &World, count: usize) {
    for _ in 0..1000 {
        if world.served.lease_renewals() >= count {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    panic!(
        "{count} renewals were never kept; {} were",
        world.served.lease_renewals()
    );
}

/// **The red case.** The gate is held, as a merge holds it, and a poll is made
/// when its renewal is due. The poll answers, in both of its shapes, while the
/// renewal waits. The lease still renews once the gate lets go: a rival at 3000
/// seconds, past the 2700 of the lease from the claim, finds the claim held.
#[tokio::test]
async fn a_poll_answers_while_the_gate_is_held_and_the_lease_renews_after() {
    for counts_only in [true, false] {
        let world = World::new().await;
        let holder = world.claimed().await;
        world.hold_the_writer().await;
        let server = world.at(2000);

        let body = polled(&server, &holder, counts_only).await;
        assert_ne!(body["status"], "blocked", "{body}");

        world.release_the_writer().await;
        until_renewed(&world, 1).await;
        server.registry.role_renewals().settled().await;
        let rival = world.rival_at(3000).await;
        assert_lease_was_held(&rival, &run_name(&world.at(0), &holder));
    }
}

/// Wait for the renewals running on `server` to end, and fail rather than hang
/// when one never does: a renewal that leaves its claimant behind blocks every
/// later one.
async fn settled_soon(server: &Jojobot) {
    tokio::time::timeout(
        std::time::Duration::from_secs(5),
        server.registry.role_renewals().settled(),
    )
    .await
    .expect("the renewal ended, and its claimant was taken off");
}

/// **A session that only polls renews again after each renewal ends.** One poll
/// renews at 2000 seconds and its renewal finishes; a second poll at 4000
/// renews again. The proof is the lease: a rival at 6000 finds it held, which
/// only the second renewal (to 4000, so held to 6700) can have done, since the
/// first (held to 4700) had run out by then.
#[tokio::test]
async fn a_poll_renews_again_after_the_renewal_before_it_has_finished() {
    let world = World::new().await;
    let holder = world.claimed().await;

    let first = world.at(2000);
    polled(&first, &holder, true).await;
    until_renewed(&world, 1).await;
    settled_soon(&first).await;

    // The renewals running belong to the process (the one registry the world
    // builds every handler from), not to a clock: the second poll meets the
    // record the first left.
    let second = world.at(4000);
    polled(&second, &holder, true).await;
    until_renewed(&world, 2).await;
    settled_soon(&second).await;
    assert_eq!(world.served.lease_renewals(), 2);

    let rival = world.rival_at(6000).await;
    assert_lease_was_held(&rival, &run_name(&world.at(0), &holder));
}

/// Give a second renewal, had one started, the time to be kept before the count is read. The
/// writer is free by now, so no renewal is near its timeout.
async fn a_second_renewal_lands() {
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
}

/// **Two polls while the renewal waits start one renewal**, not two racing.
///
/// Each poll takes its claimant's place before it answers, so the case lets the writer go at
/// once. A wait here would run into [`crate::session::renewals::RENEWAL_TIMEOUT`].
#[tokio::test]
async fn two_polls_in_a_row_start_one_renewal() {
    let world = World::new().await;
    let holder = world.claimed().await;
    world.hold_the_writer().await;
    let server = world.at(2000);
    for _ in 0..2 {
        polled(&server, &holder, true).await;
    }
    world.release_the_writer().await;
    until_renewed(&world, 1).await;
    server.registry.role_renewals().settled().await;
    a_second_renewal_lands().await;
    assert_eq!(world.served.lease_renewals(), 1);
}

/// **Two handlers built from one registry, as production builds one for each
/// connection, start one renewal between them** while the first is running.
#[tokio::test]
async fn polls_from_two_handlers_start_one_renewal() {
    let world = World::new().await;
    let holder = world.claimed().await;
    world.hold_the_writer().await;
    let first = world.at(2000);
    let second = world.at(2000);
    polled(&first, &holder, true).await;
    polled(&second, &holder, true).await;
    world.release_the_writer().await;
    until_renewed(&world, 1).await;
    first.registry.role_renewals().settled().await;
    a_second_renewal_lands().await;
    assert_eq!(world.served.lease_renewals(), 1);
}

/// **A renewal that hangs is cut off**, so the poll after it starts a new one.
#[tokio::test]
async fn a_hung_renewal_is_cut_off_at_its_timeout() {
    let world = World::new().await;
    let holder = world.claimed().await;
    world.hold_the_writer().await;
    let server = world.at(2000);
    polled(&server, &holder, true).await;
    tokio::time::timeout(
        std::time::Duration::from_secs(5),
        server.registry.role_renewals().settled(),
    )
    .await
    .expect("the hung renewal was never cut off");
    polled(&server, &holder, true).await;
    // **The hung append is the writer's, not the renewal's**: cutting the renewal off leaves
    // the write waiting in the writer's queue, so the new renewal queues behind it and
    // reaches the store when the gate lets go.
    world.release_the_writer().await;
    until_renewed(&world, 2).await;
    server.registry.role_renewals().settled().await;
}

/// **Reading your own message by id renews your role claim; reading another
/// bot's does not.** `gamma` reads at 2000 seconds, and a rival at 3000 finds
/// the claim held only when that read renewed it. The other bot's message is
/// one `gamma` sent, so the read answers and takes nothing.
#[tokio::test]
async fn reading_your_own_message_renews_your_claim_and_reading_anothers_does_not() {
    for (to, lease_held) in [("gamma", true), ("delta", false)] {
        let world = World::new().await;
        let holder = world.claimed().await;
        let start = world.at(0);
        make_bot(&start, "delta").await;
        let posted = json_of(
            &start
                .call(
                    "post_message",
                    json!({"to": to, "body": "Room four.", "sid": holder.clone()}),
                )
                .await
                .expect("the post answers"),
        );
        let id = posted["id"].as_str().expect("an id").to_string();

        let later = world.at(2000);
        let read = json_of(
            &later
                .call(
                    "read_message",
                    json!({"message_id": id, "sid": holder.clone()}),
                )
                .await
                .expect("the read answers"),
        );
        assert_eq!(read["body"], "Room four.", "{read}");
        settled_soon(&later).await;

        let rival = world.rival_at(3000).await;
        match lease_held {
            true => assert_lease_was_held(&rival, &run_name(&world.at(0), &holder)),
            false => assert_lease_had_lapsed(&rival),
        }
    }
}

#[tokio::test]
async fn closing_an_already_processed_message_renews_the_role_lease() {
    let world = World::new().await;
    let holder = world.claimed().await;
    let start = world.at(0);
    let posted = json_of(
        &start
            .call(
                "post_message",
                json!({"to": "gamma", "body": "Room four.", "sid": holder}),
            )
            .await
            .expect("the post answers"),
    );
    let id = posted["id"].as_str().expect("an id");
    let close = json!({"message_id": id, "sid": holder});
    for server in [start, world.at(2000)] {
        let closed = json_of(
            &server
                .call("mark_processed", close.clone())
                .await
                .expect("the close answers"),
        );
        assert_eq!(closed["state"], "processed", "{closed}");
    }

    let rival = world.rival_at(3000).await;
    assert_lease_was_held(&rival, &run_name(&world.at(0), &holder));
}
