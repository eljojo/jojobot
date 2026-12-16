//! **The verbs of `Writes` on the log path, run in the writer's queue over the real
//! store**: the claim verbs spend the id of their call in the batch of the write, and a
//! role's lease is kept in the heartbeat rows of the real table. `serial_tests` runs
//! `set_prose` this way; these cases run the verbs the claims and the roles reach.

use jojobot_domain::log::LogStore;
use std::sync::Arc;

use jiff::civil::date;
use jojobot_domain::clock::Clock;
use jojobot_domain::log::RequestId as LogRequestId;
use jojobot_domain::log::claims::{Reads, Writes};
use jojobot_domain::log::projection::FamilyLender;
use jojobot_domain::memory::{EntityId, FactPatch, MemoryError, NewEntity, NewFact};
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
    let writer = Writer::default();
    let (bot, homer, role) = (
        EntityId("bot:marge".into()),
        EntityId("person:homer".into()),
        EntityId("role:contract-lease-stamp".into()),
    );
    crate::testing::open_seam(&writer, &pool).await;
    let adding = Writes::over_log(writer.family_port(), Clock::Real).serialised_by(writer.serial());
    let (b, h, r) = (bot.clone(), homer.clone(), role.clone());
    writer
        .run(async move {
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
        })
        .await;
    let writes = Writes::over_log(writer.family_port(), Clock::Real)
        .serialised_by(writer.serial())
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
    async fn renewals(
        &self,
        only: Option<&EntityId>,
    ) -> Result<Vec<jojobot_domain::session::LeaseRenewal>, MemoryError> {
        use crate::served_state::LeaseSource;
        let mut renewals = self.home.renewals().await?;
        if let Some(handle) = only {
            let key = self
                .reads()
                .at(|state| state.resolve(handle.as_str()).cloned())?;
            renewals.retain(|renewal| key.as_ref().is_some_and(|key| key.0 == renewal.key.0));
        }
        Ok(renewals)
    }

    fn reads(&self) -> Reads {
        let seam = self.writer.seam().expect("the ledgers are open");
        Reads::new(
            seam as Arc<dyn FamilyLender>,
            Arc::new(|| Ok::<(), MemoryError>(())),
        )
    }

    /// What the ledger holds for the id `id` of the bot's calls, as it landed.
    fn landed_of(&self, id: &str) -> Option<String> {
        let seam = self.writer.seam().expect("the ledgers are open");
        let actor = seam
            .read_claims(|state| state.wearer_of(self.bot.as_str()).cloned())
            .expect("the bot is held");
        seam.read(|ledger| {
            ledger
                .lookup(&actor, &LogRequestId(id.into()), jiff::Timestamp::now())
                .map(|commit| commit.landed.clone())
        })
    }

    /// How many batches the log holds.
    async fn batches(&self) -> usize {
        self.writer
            .shared_log(&self.pool)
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
        request::armed(world.writes.capture(NewFact::about(
            world.homer.clone(),
            "likes donuts",
            date(2026, 11, 1),
        ))),
    )
    .await
    .expect("the claim commits")
    .written()
    .expect("not blocked");

    assert!(scope.was_spent(), "the call's id is spent");
    assert_eq!(
        world.landed_of("alpha").as_deref(),
        Some(format!(r#"{{"address":"{}"}}"#, fact.address()).as_str()),
        "the ledger holds the address the write landed"
    );
    let held = world.reads().recall(&world.homer).await.expect("reads");
    assert_eq!(held.len(), 1, "{held:?}");
    assert_eq!(held[0].content, "likes donuts");
    assert_eq!(
        world.batches().await,
        before + 1,
        "one batch for the write and its receipt"
    );
    world.finish().await;
}

/// **A group of claims is one batch over the real store and one spend**, with every
/// address it wrote in the receipt.
#[tokio::test]
async fn a_capture_group_over_the_real_store_spends_its_id_once_and_reads_back() {
    let world = world("serial-capture-many").await;
    let before = world.batches().await;
    let scope = a_call("alpha");
    let claim = |content: &str| NewFact::about(world.homer.clone(), content, date(2026, 11, 1));

    // A group is admitted under the job of the verb layer, as a served call carries one.
    let job = jojobot_domain::log::claims::job::test_job(&jojobot_domain::actor::Actor::Operator);
    let written = jojobot_domain::log::claims::job::within(
        job,
        request::within(
            scope.clone(),
            request::armed(world.writes.capture_many(
                vec![claim("likes donuts"), claim("keeps bees")],
                Default::default(),
            )),
        ),
    )
    .await
    .expect("the group commits")
    .written()
    .expect("not blocked");

    assert_eq!(written.len(), 2);
    assert!(scope.was_spent(), "the call's id is spent");
    let addresses: Vec<String> = written
        .iter()
        .map(|fact| format!("\"{}\"", fact.address()))
        .collect();
    assert_eq!(
        world.landed_of("alpha").as_deref(),
        Some(format!(r#"{{"addresses":[{}]}}"#, addresses.join(",")).as_str()),
        "the ledger holds both addresses"
    );
    let held = world.reads().recall(&world.homer).await.expect("reads");
    assert_eq!(held.len(), 2, "{held:?}");
    assert_eq!(
        world.batches().await,
        before + 1,
        "one batch for the group and its receipt"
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
        .capture(NewFact::about(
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
        request::armed(world.writes.update_fact(
            &claim.address(),
            FactPatch {
                content: Some("likes jam".into()),
                ..FactPatch::default()
            },
            &world.bot,
        )),
    )
    .await
    .expect("the edit commits")
    .written()
    .expect("not blocked");

    assert_eq!(edited.content, "likes jam");
    assert!(scope.was_spent(), "the call's id is spent");
    assert!(
        world.landed_of("beta").is_some(),
        "the ledger holds the id the edit spent"
    );
    let held = world.reads().recall(&world.homer).await.expect("reads");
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
    // The case is about the real table, which files a role under the badge of its entity
    // row. A write of the log leaves no such row, so the row is seeded.
    crate::testing::legacy::seed_entity_rows(
        &world.pool,
        NewEntity::new(world.role.clone(), "lease-stamp", "contract-fixture"),
    )
    .await
    .expect("the entity row of the role");
    // The renewal is filed under the object the State names for the role, so the row of
    // the table carries that id as its badge, as a role filed by the store did.
    let key: String = world
        .writer
        .seam()
        .expect("the ledgers are open")
        .read_claims(|state| state.resolve(world.role.as_str()).cloned())
        .expect("the State holds the role")
        .0;
    sqlx::query("UPDATE entity SET badge = ? WHERE id = ?")
        .bind(&key)
        .bind(world.role.as_str())
        .execute(&world.pool)
        .await
        .expect("the badge of the role is the object's id");
    let now = jiff::Timestamp::now();
    let claimed = now - jiff::SignedDuration::from_hours(3);
    let renewed = now - jiff::SignedDuration::from_mins(2);
    let derived = |holder: &str, at| fields_at(holder, at).into_keys().collect();

    let claim = world
        .writes
        .capture(NewFact {
            fields: fields_at("delta", claimed),
            derived: derived("delta", claimed),
            ..NewFact::about(
                world.role.clone(),
                "delta claims the role",
                date(2026, 11, 1),
            )
        })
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
        vec![(key, renewed.to_string())],
        "the renewal is one row of the real table, filed under the key of the role"
    );

    // The boot's load: the rows the store hands the State, and what the State then serves.
    let renewals = world.renewals(None).await.expect("the renewals read");
    assert_eq!(renewals.len(), 1, "{renewals:?}");
    assert_eq!(
        renewals[0].moment,
        renewed.to_string(),
        "the row handed to the State holds the renewed moment under the role's key"
    );
    // One role asked for answers its own renewal, and a role nobody holds answers none.
    let known = world
        .renewals(Some(&world.role))
        .await
        .expect("the known role reads");
    assert_eq!(known.len(), 1, "{known:?}");
    assert_eq!(known[0].moment, renewals[0].moment);
    let unknown = world
        .renewals(Some(&EntityId("role:gamma".into())))
        .await
        .expect("the unknown role reads");
    assert!(unknown.is_empty(), "{unknown:?}");
    let seam = world.writer.seam().expect("the ledgers are open");
    seam.read_claims(|state| {
        state.load_leases(renewals.iter().map(|renewal| {
            (
                renewal.key.as_str(),
                renewal.moment.as_str(),
                renewal.kept_at,
                renewal.changed_at,
            )
        }))
    });
    let served = world
        .reads()
        .fields(&world.role)
        .await
        .expect("the role reads");
    assert_eq!(
        served.get(ROLE_CLAIMED_AT),
        Some(&renewed.to_string()),
        "the State serves the renewed moment, not the claim's"
    );

    // The next claim clears the row, so it never holds the previous moment. The holder
    // claims again: a rival is refused while the lease is live.
    world
        .writes
        .capture(NewFact {
            fields: fields_at("delta", now),
            derived: derived("delta", now),
            ..NewFact::about(
                world.role.clone(),
                "delta claims the role again",
                date(2026, 11, 1),
            )
        })
        .await
        .expect("the claim commits");
    assert!(
        world.heartbeat_rows().await.is_empty(),
        "a claim clears the row of the home"
    );
    world.finish().await;
}
