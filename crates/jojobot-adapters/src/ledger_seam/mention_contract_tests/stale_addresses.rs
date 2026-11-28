//! **An address written under a handle a thing no longer wears reaches the claim it always
//! named**: what was built on it, an edit of it and a retraction of it. A local id is minted
//! per thing and not per handle, so the stale address never lands on some other claim.

use jiff::civil::date;
use jojobot_domain::memory::{
    EntityId, FactAddress, FactId, FactPatch, FactStatus, NewEntity, NewFact, Override, Provenance,
};

use super::{capture, other_caller, world};
use crate::testing::log_harness::LogHarness;

async fn rename(harness: &LogHarness, from: &EntityId, to: &EntityId, day: jiff::civil::Date) {
    harness
        .writes
        .rename_entity(from, to, None, day, Override::none(), None)
        .await
        .expect("the rename lands")
        .written()
        .expect("nothing collides with the destination");
}

/// 🚨 **What was built on a claim is found through an address written under a handle the thing
/// no longer wears**, and it is the same answer the current handle's address gets. The pair is
/// the proof: the current address finding the claim is what makes the stale one finding it
/// mean something.
#[tokio::test]
async fn built_on_through_a_stale_address_finds_what_was_built_on_the_claim() {
    let harness = world().await;
    let was = EntityId("person:contract-built-on-was".into());
    let now = EntityId("work:contract-built-on-now".into());
    harness
        .writes
        .add_entity(NewEntity::new(was.clone(), "The Source One", "the roster"))
        .await
        .expect("the fixture is written")
        .written()
        .expect("nothing collides with it");
    let source = capture(
        &harness,
        NewFact::about(was.clone(), "the claim others stand on", date(2026, 5, 1)),
    )
    .await;
    let stale_address = source.address();
    let built = capture(
        &harness,
        NewFact {
            derived_from: Some(stale_address.clone()),
            ..NewFact::about(was.clone(), "worked out from it", date(2026, 5, 2))
        },
    )
    .await;

    rename(&harness, &was, &now, date(2026, 5, 3)).await;

    let ids = |facts: Vec<jojobot_domain::memory::Fact>| {
        facts.into_iter().map(|f| f.id).collect::<Vec<_>>()
    };
    let by_current = ids(harness
        .reads
        .built_on(&FactAddress::new(now.clone(), source.id.clone()))
        .await
        .expect("the current address reads"));
    let by_stale = ids(harness
        .reads
        .built_on(&stale_address)
        .await
        .expect("an address written under a former handle reads"));
    assert_eq!(
        by_current,
        vec![built.id.clone()],
        "the current address does not find the claim built on it, so the pair proves nothing",
    );
    assert_eq!(
        by_stale, by_current,
        "an address written under a former handle finds a different lineage",
    );
}

/// 🚨 **An edit through a stale address lands on the record it always named — it does not fork
/// it onto a second key.** The read is the content, not merely success, and a local id this
/// thing never held still misses.
#[tokio::test]
async fn an_edit_through_a_stale_address_reaches_the_record_it_always_named() {
    let harness = world().await;
    let was = EntityId("person:contract-stale-edit-was".into());
    let now = EntityId("work:contract-stale-edit-now".into());
    harness
        .writes
        .add_entity(NewEntity::new(was.clone(), "Before The Edit", "the roster"))
        .await
        .expect("the fixture is written")
        .written()
        .expect("nothing collides with it");
    let written = capture(
        &harness,
        NewFact::about(was.clone(), "before the rename", date(2026, 5, 10)),
    )
    .await;
    let stale_address = written.address();

    rename(&harness, &was, &now, date(2026, 5, 11)).await;

    harness
        .writes
        .update_fact(
            &stale_address,
            FactPatch {
                content: Some("edited through the stale address".into()),
                provenance: Some(Provenance::Inference),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect("the edit lands")
        .written()
        .expect("nothing blocks it");

    let held = harness
        .reads
        .recall(&now)
        .await
        .expect("the State answers under the current handle");
    assert_eq!(
        held.len(),
        1,
        "the edit through a stale address left more or fewer than the one claim this thing has: \
         {held:?}",
    );
    assert_eq!(
        held[0].content, "edited through the stale address",
        "the edit did not reach the record its stale address named",
    );

    let never = FactAddress::new(now, FactId("f99".into()));
    assert!(
        harness
            .writes
            .update_fact(
                &never,
                FactPatch {
                    content: Some("must not land".into()),
                    ..Default::default()
                },
                &other_caller(),
            )
            .await
            .is_err(),
        "a local id this thing never held must still miss, whichever of its handles is asked",
    );
}

/// 🚨 **A retraction through a stale address retracts the record it always named — it does not
/// fork it onto a second key**, the same hazard as the edit above, over `retract`.
#[tokio::test]
async fn a_retraction_through_a_stale_address_reaches_the_record_it_always_named() {
    let harness = world().await;
    let was = EntityId("person:contract-stale-retract-was".into());
    let now = EntityId("work:contract-stale-retract-now".into());
    harness
        .writes
        .add_entity(NewEntity::new(
            was.clone(),
            "Before The Retraction",
            "the roster",
        ))
        .await
        .expect("the fixture is written")
        .written()
        .expect("nothing collides with it");
    let written = capture(
        &harness,
        NewFact::about(was.clone(), "stands until retracted", date(2026, 5, 12)),
    )
    .await;
    let stale_address = written.address();

    rename(&harness, &was, &now, date(2026, 5, 13)).await;

    harness
        .writes
        .retract(
            &stale_address,
            Some("no longer so"),
            date(2026, 5, 14),
            &other_caller(),
            None,
        )
        .await
        .expect("the retraction lands");

    let held = harness
        .reads
        .recall(&now)
        .await
        .expect("the State answers under the current handle");
    let original = held
        .iter()
        .find(|f| f.id == written.id)
        .expect("the original claim is still there, retracted or not");
    assert_eq!(
        original.status,
        FactStatus::Archived,
        "the retraction through a stale address did not reach the record it always named: \
         {original:?}",
    );

    let never = FactAddress::new(now, FactId("f99".into()));
    assert!(
        harness
            .writes
            .retract(&never, None, date(2026, 5, 14), &other_caller(), None)
            .await
            .is_err(),
        "a local id this thing never held must still miss, whichever of its handles is asked",
    );
}
