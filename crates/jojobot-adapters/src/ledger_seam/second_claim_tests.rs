//! **A write that decides a second claim beside its entity events**, over the seam's port:
//! restore with its history claim, rename with a kept reason, an edit of a thing with a
//! claim, and a creation with a first claim. The claim is decided over the State the
//! entity events staged, and both commit as one append or neither does.

use jojobot_domain::clock::Clock;
use jojobot_domain::log::testing::InMemoryLog;
use jojobot_domain::log::{LogStore, Position};
use jojobot_domain::memory::restore_history::RestoreHistory;
use jojobot_domain::memory::{EntityId, EntityPatch, Guarded, NewEntity, NewFact, Override};

use super::Seam;
use super::logstore_tests::writes_with_a_bot_and_homer;

fn id(handle: &str) -> EntityId {
    EntityId(handle.into())
}

async fn batches(log: &InMemoryLog) -> usize {
    log.read_from(Position(0), 100)
        .await
        .expect("the log reads")
        .len()
}

/// The claims on `entity` as the State stores them.
fn claims_on(seam: &Seam, entity: &EntityId) -> Vec<String> {
    seam.read_claims(|state| {
        let declared = state.declared_types();
        state
            .document_scan_named(entity, &declared, true)
            .map(|doc| doc.facts.into_iter().map(|fact| fact.content).collect())
            .unwrap_or_default()
    })
}

fn day() -> jiff::civil::Date {
    jiff::civil::date(2026, 11, 1)
}

/// **A restore that asks for its history claim writes the restore and the claim as one
/// append**, and answers the claim.
#[tokio::test]
async fn restore_with_a_history_claim_commits_both_as_one_append() {
    let (writes, seam, log, homer) = writes_with_a_bot_and_homer().await;
    writes
        .archive_entity(&homer, "a duplicate", None)
        .await
        .expect("the archive commits");
    let before = batches(&log).await;
    let history = RestoreHistory {
        reason: "it was not a duplicate".into(),
        day: day(),
        zone: jiff::tz::TimeZone::UTC,
        clock: Clock::Real,
    };

    let (entity, was, fact) = writes
        .restore_entity(&homer, Some(&history), None)
        .await
        .expect("the restore commits");

    assert!(entity.archived.is_none());
    assert_eq!(was.reason, "a duplicate");
    let fact = fact.expect("the history claim is answered");
    assert!(
        fact.content.contains("Restored from the archive"),
        "{fact:?}"
    );
    let held = claims_on(&seam, &homer);
    assert_eq!(held.len(), 1, "{held:?}");
    assert_eq!(batches(&log).await, before + 1, "one append for both");
}

/// **A rename let through with a reason keeps the reason as a claim, in the same append.**
#[tokio::test]
async fn rename_with_a_kept_reason_commits_both_as_one_append() {
    let (writes, seam, log, _) = writes_with_a_bot_and_homer().await;
    writes
        .add_entity(NewEntity::new(id("person:krusty"), "Krusty", "fixture"))
        .await
        .expect("the thing commits");
    let from = id("person:krusty");
    let to = id("person:homer-simpson");
    let blocked = writes
        .rename_entity(&from, &to, None, day(), Override::none(), None)
        .await
        .expect("a block is an answer");
    let Guarded::Blocked {
        attempted,
        candidates,
    } = blocked
    else {
        panic!("the near name is blocked first: {blocked:?}");
    };
    let token = jojobot_domain::memory::guard::override_token(&attempted, &candidates);
    let before = batches(&log).await;

    let moved = writes
        .rename_entity(
            &from,
            &to,
            None,
            day(),
            Override::new(Some(&token), Some("a different Homer")),
            None,
        )
        .await
        .expect("the rename commits");

    assert!(matches!(moved, Guarded::Written(_)), "{moved:?}");
    let held = claims_on(&seam, &to);
    assert_eq!(held.len(), 1, "the reason is kept as a claim: {held:?}");
    assert_eq!(batches(&log).await, before + 1, "one append for both");
}

/// **An edit with a claim writes both as one append; a claim that blocks leaves the edit
/// unwritten.**
#[tokio::test]
async fn update_entity_with_claim_commits_both_or_neither() {
    let (writes, seam, log, homer) = writes_with_a_bot_and_homer().await;
    let before = batches(&log).await;
    let patch = EntityPatch {
        name: Some("Homer J".into()),
        ..Default::default()
    };

    let blocked = writes
        .update_entity_with_claim(
            &homer,
            patch.clone(),
            NewFact::about(homer.clone(), "Knows @person:zeta.", day()),
        )
        .await
        .expect("a block is an answer");
    assert!(matches!(blocked, Guarded::Blocked { .. }), "{blocked:?}");
    assert_eq!(batches(&log).await, before, "a block appends nothing");
    assert!(claims_on(&seam, &homer).is_empty());

    let written = writes
        .update_entity_with_claim(
            &homer,
            patch,
            NewFact::about(homer.clone(), "Keeps bees.", day()),
        )
        .await
        .expect("the write commits");

    let Guarded::Written((entity, fact)) = written else {
        panic!("the write is admitted: {written:?}");
    };
    assert_eq!(entity.name, "Homer J");
    assert_eq!(fact.content, "Keeps bees.");
    assert_eq!(claims_on(&seam, &homer), vec!["Keeps bees."]);
    assert_eq!(batches(&log).await, before + 1, "one append for both");
}

/// **An edit to a name the screen blocks writes no claim and appends nothing.**
#[tokio::test]
async fn an_edit_to_a_colliding_name_with_a_claim_appends_nothing() {
    let (writes, seam, log, homer) = writes_with_a_bot_and_homer().await;
    writes
        .add_entity(NewEntity::new(id("person:krusty"), "Krusty", "fixture"))
        .await
        .expect("the thing commits");
    let before = batches(&log).await;

    let blocked = writes
        .update_entity_with_claim(
            &id("person:krusty"),
            EntityPatch {
                name: Some("Homer".into()),
                ..Default::default()
            },
            NewFact::about(id("person:krusty"), "Keeps bees.", day()),
        )
        .await
        .expect("a block is an answer");

    assert!(matches!(blocked, Guarded::Blocked { .. }), "{blocked:?}");
    assert_eq!(batches(&log).await, before, "a block appends nothing");
    assert!(claims_on(&seam, &id("person:krusty")).is_empty());
    assert!(claims_on(&seam, &homer).is_empty());
}

/// **A claim a guard blocks after the edit is staged takes the edit back.** The
/// claim sets a key naming a handle nobody holds, so it is blocked once the
/// edit is in the same act; the thing keeps its name and nothing is appended.
#[tokio::test]
async fn a_claim_blocked_after_the_edit_is_staged_takes_the_edit_back() {
    let (writes, seam, log, homer) = writes_with_a_bot_and_homer().await;
    let before = batches(&log).await;
    let original =
        seam.read_claims(|state| state.resolved_entity(&homer).map(|entity| entity.name));
    assert!(original.is_some(), "the thing has a name to keep");

    let blocked = writes
        .update_entity_with_claim(
            &homer,
            EntityPatch {
                name: Some("Homer Second Name".into()),
                ..Default::default()
            },
            NewFact {
                fields: [(
                    "blocks".to_string(),
                    "work:contract-claimed-nobody".to_string(),
                )]
                .into(),
                sets: ["blocks".to_string()].into(),
                ..NewFact::about(homer.clone(), "Sets a link to nothing.", day())
            },
        )
        .await
        .expect("a block is an answer");

    assert!(matches!(blocked, Guarded::Blocked { .. }), "{blocked:?}");
    assert_eq!(batches(&log).await, before, "a block appends nothing");
    assert!(claims_on(&seam, &homer).is_empty());
    let kept = seam.read_claims(|state| state.resolved_entity(&homer).map(|entity| entity.name));
    assert_eq!(
        kept, original,
        "the edit is taken back with the refused claim"
    );
}

/// **A creation with a first claim writes both as one append; a claim that blocks
/// creates nothing.**
#[tokio::test]
async fn add_entity_with_first_claim_commits_both_or_neither() {
    let (writes, seam, log, _) = writes_with_a_bot_and_homer().await;
    let marge = id("person:marge");
    let before = batches(&log).await;

    let blocked = writes
        .add_entity_with_first_claim(
            NewEntity::new(marge.clone(), "Marge", "fixture"),
            NewFact::about(marge.clone(), "Knows @person:zeta.", day()),
        )
        .await
        .expect("a block is an answer");
    assert!(matches!(blocked, Guarded::Blocked { .. }), "{blocked:?}");
    assert_eq!(batches(&log).await, before, "a block appends nothing");

    let written = writes
        .add_entity_with_first_claim(
            NewEntity::new(marge.clone(), "Marge", "fixture"),
            NewFact::about(marge.clone(), "Keeps bees.", day()),
        )
        .await
        .expect("the write commits");

    let Guarded::Written((entity, fact)) = written else {
        panic!("the write is admitted: {written:?}");
    };
    assert_eq!(entity.id, marge);
    assert_eq!(fact.content, "Keeps bees.");
    assert_eq!(claims_on(&seam, &marge), vec!["Keeps bees."]);
    assert_eq!(batches(&log).await, before + 1, "one append for both");
}
