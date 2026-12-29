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
use jojobot_domain::memory::{EntityId, NewEntity};
use jojobot_domain::request::{self, Scope};
use jojobot_domain::session::role_write::RoleWrite;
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
    let scratch = Scratch::new(name);
    let server = Dolt::start(&scratch.0, free_port()).await.unwrap();
    let pool = migrated_database(&server, "alpha").await.unwrap();
    crate::testing::begin_fresh_log(&pool).await;
    crate::testing::declare_shipped_kinds_in_the_log(&pool).await;
    let home = HeartbeatHome::open(pool.clone(), Clock::Real);

    let (bot, homer, role) = (
        EntityId("bot:marge".into()),
        EntityId("person:homer".into()),
        EntityId("role:contract-lease-stamp".into()),
    );
    let writer = crate::testing::writer_over(&pool).await;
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

/// **A role's claim, renewal and next claim over the rows of the real heartbeat table.**
/// The claim leaves no row; the renewal keeps one under the key the role is filed under;
/// the boot's load of the table resolves that key and serves the renewed moment over a
/// claim hours old; the next claim clears the row.
#[tokio::test]
async fn a_roles_renewal_is_kept_in_the_real_table_and_the_boot_load_resolves_its_key() {
    let world = world("serial-role").await;
    // The renewal is filed under the object the State names for the role.
    let key: String = world
        .writer
        .read_claims(|state| state.resolve(world.role.as_str()).cloned())
        .expect("the State holds the role")
        .0;
    let now = jiff::Timestamp::now();
    let claimed = now - jiff::SignedDuration::from_hours(3);
    let renewed = now - jiff::SignedDuration::from_mins(2);
    let derived = |holder: &str, at| fields_at(holder, at).into_keys().collect();

    let claim = world
        .writes
        .capture(
            build_new_fact(
                world.role.clone(),
                "delta claims the role",
                date(2026, 11, 1),
            )
            .with_fields(fields_at("delta", claimed))
            .with_derived(derived("delta", claimed)),
        )
        .await
        .expect("the claim commits")
        .written()
        .expect("not blocked");
    assert!(
        world.heartbeat_rows().await.is_empty(),
        "a claim leaves no row of the home"
    );

    world
        .writes
        .update_fact(
            &claim.address(),
            RoleWrite::Renew {
                claimant: "delta",
                at: renewed,
            }
            .patch("lease-stamp"),
            &world.bot,
        )
        .await
        .expect("the renewal lands")
        .written()
        .expect("not blocked");
    assert_eq!(
        world.heartbeat_rows().await,
        vec![(key.clone(), renewed.to_string())],
        "the renewal is one row of the real table, filed under the key of the role"
    );

    // One role asked for answers its own renewal, and a role nobody holds answers none.
    let kept = world.home.renewal(&EntityId(key.clone())).await;
    assert_eq!(
        kept.expect("the known role reads")
            .map(|(moment, _)| moment),
        Some(renewed.to_string()),
        "the row holds the renewed moment under the role's key"
    );
    let unknown = world.home.renewal(&EntityId("role:gamma".into())).await;
    assert_eq!(unknown.expect("the unknown role reads"), None);

    // The boot's load, and what the State then serves.
    world
        .home
        .load_into(Arc::new(world.writer.clone()))
        .await
        .expect("the home loads");
    let served = world.reads().fields(&world.role).expect("the role reads");
    assert_eq!(
        served.get(ROLE_CLAIMED_AT),
        Some(&renewed.to_string()),
        "the State serves the renewed moment, not the claim's"
    );

    // The next claim clears the row, so it never holds the previous moment. The holder
    // claims again: a rival is refused while the lease is live.
    world
        .writes
        .capture(
            build_new_fact(
                world.role.clone(),
                "delta claims the role again",
                date(2026, 11, 1),
            )
            .with_fields(fields_at("delta", now))
            .with_derived(derived("delta", now)),
        )
        .await
        .expect("the claim commits");
    assert!(
        world.heartbeat_rows().await.is_empty(),
        "a claim clears the row of the home"
    );
    world.finish().await;
}
