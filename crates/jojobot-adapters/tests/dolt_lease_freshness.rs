//! **A write judges a role's lease by the renewals the heartbeat home holds.** A
//! renewal is no event (rule 743): the State learns of it from the fold's read of the
//! home. When that read fails, the State still serves the moment of the claim until a
//! fill reads the home again. A rival's claim decided in that gap would take the role
//! from a holder whose renewal is on the home.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use jiff::civil::date;
use jojobot_adapters::dolt::memory::DoltMemory;
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::fold::Folded;
use jojobot_adapters::testing::{booted, shared_database};
use jojobot_domain::memory::{EntityId, Memory, MemoryError, NewEntity, NewFact};
use jojobot_domain::session::role_write::RoleWrite;
use jojobot_domain::session::{ROLE_CLAIMED_AT, ROLE_HOLDER};

fn fields_at(holder: &str, at: jiff::Timestamp) -> std::collections::BTreeMap<String, String> {
    std::collections::BTreeMap::from([
        (ROLE_HOLDER.to_string(), holder.to_string()),
        (ROLE_CLAIMED_AT.to_string(), at.to_string()),
    ])
}

/// **The real store, but the one read of a role a renewal makes after it lands fails
/// once the case arms it**, and every other read answers.
struct HomeReadFailsOnce {
    store: Arc<DoltMemory>,
    armed: AtomicBool,
}

#[jojobot_domain::forward(jojobot_domain::forward_memory, via = store)]
impl Memory for HomeReadFailsOnce {
    async fn lease_renewals(
        &self,
        only: Option<&EntityId>,
    ) -> Result<Vec<jojobot_domain::session::LeaseRenewal>, MemoryError> {
        if only.is_some() && self.armed.swap(false, Ordering::SeqCst) {
            return Err(MemoryError::Store(
                "the heartbeat home cannot be read".into(),
            ));
        }
        Memory::lease_renewals(&*self.store, only).await
    }
}

/// **A rival's claim is refused while the holder's renewal is on the home**, though
/// the read that would have told the State of it failed. The claim was made an hour
/// ago, longer than a lease lasts; the renewal is a few minutes old.
#[tokio::test]
async fn a_rival_cannot_take_a_role_whose_renewal_the_state_was_never_told_of() {
    let pool = shared_database("leasefresh")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    jojobot_adapters::testing::legacy::import_claims_now(&pool).await;
    let flaky = Arc::new(HomeReadFailsOnce {
        store: Arc::new(DoltMemory::open(pool.clone()).journaled()),
        armed: AtomicBool::new(false),
    });
    let folded = Folded::new(flaky.clone());
    jojobot_adapters::testing::open_seam(&folded.writer(), &pool).await;
    folded.rebuild().await.expect("the fold loads");

    let bot = EntityId("bot:contract-lease-holder".into());
    folded
        .add_entity(NewEntity::new(
            bot.clone(),
            "Contract Lease Holder",
            "user-named",
        ))
        .await
        .expect("add ok")
        .written()
        .expect("not blocked");
    let role = EntityId("role:contract-lease-stamp".into());
    folded
        .add_entity(NewEntity {
            parent: Some(bot.clone()),
            ..NewEntity::new(role.clone(), "lease-stamp", "contract-fixture")
        })
        .await
        .expect("add ok")
        .written()
        .expect("not blocked");
    let now = jiff::Timestamp::now();
    let claimed = now - jiff::SignedDuration::from_mins(60);
    let renewed_at = now - jiff::SignedDuration::from_mins(5);
    let claim = folded
        .capture(NewFact {
            fields: fields_at("delta", claimed),
            derived: fields_at("delta", claimed).into_keys().collect(),
            ..NewFact::about(role.clone(), "delta claims the role", date(2026, 9, 1))
        })
        .await
        .expect("capture ok")
        .written()
        .expect("not blocked");

    // The renewal lands on the home and the read that tells the State of it fails.
    flaky.armed.store(true, Ordering::SeqCst);
    let renewed = folded
        .update_fact(
            &claim.address(),
            RoleWrite::Renew {
                claimant: "delta",
                at: renewed_at,
            }
            .patch("lease-stamp"),
            &bot,
        )
        .await;
    assert!(
        matches!(&renewed, Err(MemoryError::FoldBehind { .. })),
        "the failed read was swallowed: {renewed:?}"
    );

    let rival = folded
        .capture(NewFact {
            fields: fields_at("gamma", now),
            derived: fields_at("gamma", now).into_keys().collect(),
            ..NewFact::about(role.clone(), "gamma claims the role", date(2026, 9, 1))
        })
        .await;
    assert!(
        matches!(rival, Err(MemoryError::RoleTaken { .. })),
        "the rival took a role whose holder renewed minutes ago: {rival:?}"
    );
}
