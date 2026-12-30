//! **The verbs of `Writes` on the log path, run in the writer's queue over the real
//! store**: the claim verbs spend the id of their call in the batch of the write, and a
//! role's lease is kept in the heartbeat rows of the real table. `serial_tests` runs
//! `set_prose` this way; these cases run the verbs the claims and the roles reach.

use jojobot_domain::testing::*;
use std::sync::Arc;

use jiff::civil::date;
use jojobot_domain::clock::Clock;
use jojobot_domain::log::RequestId as LogRequestId;
use jojobot_domain::log::claims::lease_home::LeaseHome;
use jojobot_domain::log::claims::{Reads, Writes};
use jojobot_domain::log::projection::Keeper;
use jojobot_domain::memory::{EntityId, MemoryError, NewEntity};
use jojobot_domain::request::{self, Scope};
use jojobot_domain::session::{ROLE_CLAIMED_AT, ROLE_HOLDER};

use crate::dolt::Dolt;
use crate::dolt::lease_note::HeartbeatHome;
use crate::testing::{Scratch, free_port, migrated_database};
use crate::writer::Writer;

/// A store with a bot and a thing and a role, made by the writer so its State holds them,
/// and the handle over the writer's log that runs its verbs in the writer's queue, with
/// the heartbeat home of the real table.
struct World {
    _scratch: Scratch,
    server: Dolt,
    writer: Writer,
    pool: sqlx::MySqlPool,
    home: HeartbeatHome,
    writes: Writes,
    bot: EntityId,
    homer: EntityId,
    role: EntityId,
}

async fn world(name: &str) -> World {
    world_behind(name, Hushes::default()).await
}

/// The words of a statement that the store takes and never answers, while there are some.
type Hushes = Arc<std::sync::Mutex<Option<&'static str>>>;

/// [`world`] whose boundary marks and heartbeat rows reach the store through a proxy that keeps
/// every statement holding the words of `hushes`.
async fn world_behind(name: &str, hushes: Hushes) -> World {
    let scratch = Scratch::new(name);
    let server = Dolt::start(&scratch.0, free_port()).await.unwrap();
    let pool = migrated_database(&server, "alpha").await.unwrap();
    crate::testing::begin_fresh_log(&pool).await;
    crate::testing::declare_shipped_kinds_in_the_log(&pool).await;
    let options = pool.connect_options();
    let port = crate::dolt_log::tests::quiet_proxy(options.get_port(), hushes).await;
    let behind = sqlx::MySqlPool::connect_lazy_with((*options).clone().port(port));
    let home = HeartbeatHome::open(behind.clone());

    let (bot, homer, role) = (
        EntityId("bot:marge".into()),
        EntityId("person:homer".into()),
        EntityId("role:contract-lease-stamp".into()),
    );
    let log = crate::dolt_log::DoltLog::open(pool.clone()).await;
    let log = Arc::new(log.expect("the log opens"));
    let writer = Writer::open(log, Some(behind))
        .await
        .expect("the writer opens");
    let adding = writer.writes(Clock::Real);
    let (b, h, r) = (bot.clone(), homer.clone(), role.clone());
    async move {
        for new in [
            NewEntity::new(b.clone(), "Marge Bot", "fixture"),
            NewEntity::new(h, "Homer", "fixture"),
            NewEntity {
                parent: Some(b),
                ..NewEntity::new(r, "lease-stamp", "contract-fixture")
            },
        ] {
            adding
                .add_entity(new)
                .await
                .expect("add")
                .written()
                .expect("written");
        }
    }
    .await;
    let writes = writer
        .writes(Clock::Real)
        .with_lease_home(Arc::new(home.clone()));
    World {
        _scratch: scratch,
        server,
        writer,
        pool,
        home,
        writes,
        bot,
        homer,
        role,
    }
}

impl World {
    fn reads(&self) -> Reads {
        Reads::new(Arc::new(self.writer.clone()))
    }

    /// What the ledger holds for the id `id` of the bot's calls, as it landed.
    fn landed_of(&self, id: &str) -> Option<String> {
        let memory = self.writer.now();
        let actor = memory
            .claims
            .wearer_of(self.bot.as_str())
            .cloned()
            .expect("the bot is held");
        memory
            .ledger
            .lookup(&actor, &LogRequestId(id.into()), jiff::Timestamp::now())
            .map(|commit| commit.landed.clone())
    }

    /// `holder` claims the role at `claimed`.
    async fn claims_the_role(&self, holder: &str, claimed: jiff::Timestamp) {
        let claim = build_new_fact(self.role.clone(), "claims the role", date(2026, 11, 1))
            .with_fields(fields_at(holder, claimed))
            .with_derived(fields_at(holder, claimed).into_keys().collect());
        self.writes
            .capture(claim)
            .await
            .expect("the claim commits")
            .written()
            .expect("not blocked");
    }

    /// How many batches the log holds.
    async fn batches(&self) -> usize {
        self.writer
            .log()
            .read_from(jojobot_domain::log::Position(0), 100)
            .await
            .expect("the log reads")
            .len()
    }

    async fn heartbeat_rows(&self) -> Vec<(String, String)> {
        sqlx::query_as("SELECT role, moment FROM role_lease_heartbeat")
            .fetch_all(&self.pool)
            .await
            .expect("the heartbeat rows read")
    }

    async fn finish(mut self) {
        self.writer.drain().await;
        self.server.stop().await;
    }
}

/// A call that carries the id `id` for the bot `bot:marge`.
fn a_call(id: &str) -> Arc<Scope> {
    Scope::new(request::Request {
        bot: EntityId("bot:marge".into()),
        id: request::RequestId::parse(id).expect("a good id"),
        verb: "capture".into(),
        digest: "digest-alpha".into(),
    })
}

fn fields_at(holder: &str, at: jiff::Timestamp) -> std::collections::BTreeMap<String, String> {
    std::collections::BTreeMap::from([
        (ROLE_HOLDER.to_string(), holder.to_string()),
        (ROLE_CLAIMED_AT.to_string(), at.to_string()),
    ])
}

/// **A capture runs in the queue over the real store, spends the id of its call in its
/// own batch, and reads back.** The ledger holds the address the write landed.
#[tokio::test]
async fn a_capture_over_the_real_store_spends_its_id_and_reads_back() {
    let world = world("serial-capture").await;
    let before = world.batches().await;
    let scope = a_call("alpha");

    let fact = request::within(
        scope.clone(),
        world.writes.capture(build_new_fact(
            world.homer.clone(),
            "likes donuts",
            date(2026, 11, 1),
        )),
    )
    .await
    .expect("the claim commits")
    .written()
    .expect("not blocked");

    assert!(scope.spent().is_some(), "the call's id is spent");
    assert_eq!(
        world.landed_of("alpha").as_deref(),
        Some(format!(r#"{{"address":"{}"}}"#, fact.address()).as_str()),
        "the ledger holds the address the write landed"
    );
    let held = world.reads().recall(&world.homer).expect("reads");
    assert_eq!(held.len(), 1, "{held:?}");
    assert_eq!(held[0].content, "likes donuts");
    assert_eq!(
        world.batches().await,
        before + 1,
        "one batch for the write and its receipt"
    );
    world.finish().await;
}

/// **An edit of a plain claim runs in the queue over the real store, spends the id of
/// its call, and reads back.**
#[tokio::test]
async fn an_edit_over_the_real_store_spends_its_id_and_reads_back() {
    let world = world("serial-update-fact").await;
    let claim = world
        .writes
        .capture(build_new_fact(
            world.homer.clone(),
            "likes donuts",
            date(2026, 11, 1),
        ))
        .await
        .expect("the claim commits")
        .written()
        .expect("not blocked");
    let scope = a_call("beta");

    let edited = request::within(
        scope.clone(),
        world.writes.update_fact(
            &claim.address(),
            build_fact_patch().with_content(Some("likes jam".into())),
            &world.bot,
        ),
    )
    .await
    .expect("the edit commits")
    .written()
    .expect("not blocked");

    assert_eq!(edited.content, "likes jam");
    assert!(scope.spent().is_some(), "the call's id is spent");
    assert!(
        world.landed_of("beta").is_some(),
        "the ledger holds the id the edit spent"
    );
    let held = world.reads().recall(&world.homer).expect("reads");
    assert_eq!(held.len(), 1, "{held:?}");
    assert_eq!(held[0].content, "likes jam");
    world.finish().await;
}

/// **A role's claim and its renewals over the rows of the real heartbeat table.** The claim leaves
/// no row; a renewal keeps one under the key the role is filed under, and the next replaces it;
/// the boot's load of the table resolves that key and serves the renewed moment over a claim hours
/// old. **A renewal whose row cannot be written is refused and not served**: a start would not
/// load it.
#[tokio::test]
async fn a_roles_renewal_is_kept_in_the_real_table_and_the_boot_load_resolves_its_key() {
    let world = world("serial-role").await;
    // The renewal is filed under the object the State names for the role.
    let key: String = world
        .writer
        .read_claims(|state| state.resolve(world.role.as_str()).cloned())
        .expect("the State holds the role")
        .0;
    let claimed = jiff::Timestamp::now() - jiff::SignedDuration::from_hours(3);
    let after = |minutes| claimed + jiff::SignedDuration::from_mins(minutes);
    let served = || {
        let fields = world.reads().fields(&world.role).expect("the role reads");
        fields.get(ROLE_CLAIMED_AT).cloned()
    };
    world.claims_the_role("delta", claimed).await;
    assert!(
        world.heartbeat_rows().await.is_empty(),
        "a claim leaves no row of the home"
    );

    for renewed in [after(10), after(20)] {
        world
            .writes
            .renew_leases("delta", renewed)
            .await
            .expect("the renewal lands");
        assert_eq!(
            world.heartbeat_rows().await,
            vec![(key.clone(), renewed.to_string())],
            "the renewal is one row of the real table, filed under the key of the role"
        );
    }

    world
        .home
        .load_into(Arc::new(world.writer.clone()))
        .await
        .expect("the home loads");
    assert_eq!(
        served(),
        Some(after(20).to_string()),
        "the State serves the renewed moment, not the claim's"
    );

    sqlx::query("DROP TABLE role_lease_heartbeat")
        .execute(&world.pool)
        .await
        .expect("the table is gone");
    let refused = world.writes.renew_leases("delta", after(30)).await;
    assert_eq!(served(), Some(after(20).to_string()), "{refused:?}");
    assert!(refused.is_err(), "the renewal says that it failed");
    world.finish().await;
}

/// A heartbeat home over the real one that loses answers.
struct Lossy {
    home: HeartbeatHome,
    /// How many of the next renewals reach no row.
    unkept: std::sync::atomic::AtomicUsize,
    /// Whether the answer of a row that was written is lost.
    silent: bool,
    /// Whether that answer comes only when the time the write was given has passed.
    late: bool,
}

#[async_trait::async_trait]
impl LeaseHome for Lossy {
    fn deadline(&self) -> std::time::Instant {
        self.home.deadline()
    }

    async fn keep(
        &self,
        role: &EntityId,
        moment: jiff::Timestamp,
        kept_at: jiff::Timestamp,
        by: std::time::Instant,
    ) -> Result<(), MemoryError> {
        use std::sync::atomic::Ordering::SeqCst;
        let lost = || MemoryError::Store("the reply was lost".into());
        if self
            .unkept
            .fetch_update(SeqCst, SeqCst, |left| left.checked_sub(1))
            .is_ok()
        {
            return Err(lost());
        }
        self.home.keep(role, moment, kept_at, by).await?;
        if self.late {
            tokio::time::sleep_until(by.into()).await;
        }
        match self.silent || self.late {
            true => Err(lost()),
            false => Ok(()),
        }
    }

    async fn renewal(
        &self,
        role: &EntityId,
        by: std::time::Instant,
    ) -> Result<Option<jiff::Timestamp>, MemoryError> {
        self.home.renewal(role, by).await
    }
}

impl World {
    /// The write verbs over a heartbeat home that loses answers.
    fn writes_over_lossy(&self, unkept: usize, silent: bool) -> Writes {
        self.writes_over(unkept, silent, false)
    }

    fn writes_over(&self, unkept: usize, silent: bool, late: bool) -> Writes {
        self.writer
            .writes(Clock::Real)
            .with_lease_home(Arc::new(Lossy {
                home: self.home.clone(),
                unkept: unkept.into(),
                silent,
                late,
            }))
    }

    /// A second role of the same bot, claimed by `holder`.
    async fn claims_a_second_role(&self, holder: &str, claimed: jiff::Timestamp) -> EntityId {
        let second = EntityId("role:beta".into());
        self.writes
            .add_entity(NewEntity {
                parent: Some(self.bot.clone()),
                ..NewEntity::new(second.clone(), "beta", "contract-fixture")
            })
            .await
            .expect("add")
            .written()
            .expect("written");
        let claim = build_new_fact(second.clone(), "claims the role", date(2026, 11, 1))
            .with_fields(fields_at(holder, claimed))
            .with_derived(fields_at(holder, claimed).into_keys().collect());
        self.writes
            .capture(claim)
            .await
            .expect("the claim commits")
            .written()
            .expect("not blocked");
        second
    }

    /// The moment the State serves on a role.
    fn claimed_at(&self, role: &EntityId) -> Option<String> {
        let fields = self.reads().fields(role).expect("the role reads");
        fields.get(ROLE_CLAIMED_AT).cloned()
    }
}

/// **A renewal whose row was written and whose reply was lost is served**: a start loads the row,
/// so the memory that kept the old moment would let a second run claim a role the row holds.
#[tokio::test]
async fn a_renewal_written_with_a_lost_reply_is_served() {
    let world = world("serial-lost-reply").await;
    let claimed = jiff::Timestamp::now() - jiff::SignedDuration::from_hours(3);
    let renewed = claimed + jiff::SignedDuration::from_mins(10);
    world.claims_the_role("delta", claimed).await;

    let writes = world.writes_over_lossy(0, true);
    writes
        .renew_leases("delta", renewed)
        .await
        .expect("the row holds the renewal");
    assert_eq!(world.claimed_at(&world.role), Some(renewed.to_string()));
    world.finish().await;
}

/// **A renewal whose row was written and whose reply comes after its time is served**: the job
/// keeps a part of its deadline for reading the row back.
#[tokio::test]
async fn a_renewal_written_with_a_late_reply_is_served() {
    let world = world("serial-late-reply").await;
    let claimed = jiff::Timestamp::now() - jiff::SignedDuration::from_hours(3);
    let renewed = claimed + jiff::SignedDuration::from_mins(10);
    world.claims_the_role("delta", claimed).await;

    let writes = world.writes_over(0, false, true);
    writes
        .renew_leases("delta", renewed)
        .await
        .expect("the row holds the renewal");
    assert_eq!(world.claimed_at(&world.role), Some(renewed.to_string()));
    world.finish().await;
}

/// **A renewal that fails does not take the other roles of the run with it.**
#[tokio::test]
async fn a_failed_renewal_leaves_the_other_roles_of_the_run_renewed() {
    let world = world("serial-two-roles").await;
    let claimed = jiff::Timestamp::now() - jiff::SignedDuration::from_hours(3);
    let renewed = claimed + jiff::SignedDuration::from_mins(10);
    world.claims_the_role("delta", claimed).await;
    let second = world.claims_a_second_role("delta", claimed).await;

    let writes = world.writes_over_lossy(1, false);
    let answer = writes.renew_leases("delta", renewed).await;
    assert!(answer.is_err(), "the failure is said");
    let served = [world.claimed_at(&world.role), world.claimed_at(&second)];
    let held = served
        .iter()
        .filter(|at| **at == Some(renewed.to_string()))
        .count();
    assert_eq!(
        held, 1,
        "one role was not written, the other renewed: {served:?}"
    );
    world.finish().await;
}

/// What a case allows a write behind a statement the store never answers.
const BEHIND: std::time::Duration = std::time::Duration::from_secs(20);

impl World {
    /// **A write queued now lands**, whatever is ahead of it in the writer's queue.
    async fn a_write_behind_lands(&self) {
        let claim = build_new_fact(self.homer.clone(), "likes jam", date(2026, 11, 1));
        tokio::time::timeout(BEHIND, self.writes.capture(claim))
            .await
            .expect("the writer is not held")
            .expect("the claim commits");
    }
}

/// **A boundary mark that the store does not answer does not hold the writer.**
#[tokio::test]
async fn a_boundary_mark_the_store_never_answers_does_not_hold_the_writer() {
    let hushes = Hushes::default();
    let world = world_behind("serial-quiet-mark", hushes.clone()).await;
    *hushes.lock().unwrap() = Some("DOLT_ADD");
    crate::testing::start_run(&world.writer, "delta", "bot:marge").await;
    world.a_write_behind_lands().await;
    world.finish().await;
}

/// **A heartbeat row that the store does not answer does not hold the writer.**
#[tokio::test]
async fn a_heartbeat_the_store_never_answers_does_not_hold_the_writer() {
    let hushes = Hushes::default();
    let world = world_behind("serial-quiet-heartbeat", hushes.clone()).await;
    let claimed = jiff::Timestamp::now() - jiff::SignedDuration::from_hours(3);
    world.claims_the_role("delta", claimed).await;
    *hushes.lock().unwrap() = Some("role_lease_heartbeat");
    let writes = world.writes.clone();
    let later = claimed + jiff::SignedDuration::from_mins(10);
    let renewal = tokio::spawn(async move { writes.renew_leases("delta", later).await });
    // The renewal is in the queue before the write that waits behind it.
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    world.a_write_behind_lands().await;
    let _ = renewal.await.expect("the renewal ends");
    world.finish().await;
}

/// What a write behind one renewal job may wait: the one deadline of the job, and its own time.
const ONE_DEADLINE: std::time::Duration = std::time::Duration::from_secs(8);

/// **The renewal of every role of a run has one deadline**, so a quiet store holds the writer for
/// no longer than for one statement, and a role that was not confirmed is tried again.
#[tokio::test]
async fn a_quiet_store_holds_the_writer_for_one_deadline_over_every_role() {
    let hushes = Hushes::default();
    let world = world_behind("serial-quiet-roles", hushes.clone()).await;
    let claimed = jiff::Timestamp::now() - jiff::SignedDuration::from_hours(3);
    let renewed = claimed + jiff::SignedDuration::from_mins(10);
    world.claims_the_role("delta", claimed).await;
    let second = world.claims_a_second_role("delta", claimed).await;
    *hushes.lock().unwrap() = Some("role_lease_heartbeat");
    let writes = world.writes.clone();
    let renewal = tokio::spawn(async move { writes.renew_leases("delta", renewed).await });
    // The renewal is in the queue before the write that waits behind it.
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    let behind = build_new_fact(world.homer.clone(), "likes jam", date(2026, 11, 1));
    tokio::time::timeout(ONE_DEADLINE, world.writes.capture(behind))
        .await
        .expect("the writer is held for one deadline")
        .expect("the claim commits");
    assert!(renewal.await.expect("the renewal ends").is_err());
    let served = [world.claimed_at(&world.role), world.claimed_at(&second)];
    assert_eq!(
        served,
        [Some(claimed.to_string()), Some(claimed.to_string())]
    );

    *hushes.lock().unwrap() = None;
    world
        .writes
        .renew_leases("delta", renewed)
        .await
        .expect("the next call renews them");
    let served = [world.claimed_at(&world.role), world.claimed_at(&second)];
    assert_eq!(
        served,
        [Some(renewed.to_string()), Some(renewed.to_string())]
    );
    world.finish().await;
}
