//! **A merge refuses the same things in the same order in every store** (card
//! 2381), proven over [`LogMemory`]. A side is judged before the
//! other: a side that is missing or already folded is the refusal, whichever
//! comes first in the order [folded, survivor]. A thing cannot be folded into
//! one of its own descendants. Each refusal is read beside the merge that lands.

use super::support::{add, capture, other_caller, state};
use super::*;
use crate::memory::{REPORTS_TO, THOUGHT_CAPACITY};
use crate::testing::*;

/// Fold `folded` into `survivor` as a caller who owns neither.
async fn fold(
    store: &LogMemory,
    folded: &EntityId,
    survivor: &EntityId,
) -> Result<Merge, MemoryError> {
    store
        .merge(
            folded,
            survivor,
            None,
            date(2026, 10, 15),
            &other_caller(),
            Some("session-merge-refusals"),
        )
        .await
}

/// **An already-folded side and a missing side are one refusal, and the first
/// side named decides it.** `alpha` was folded into `beta`; folding it into a
/// handle nobody holds is refused for `alpha`, because `alpha` is judged before
/// the survivor is looked for. Folding a handle nobody holds into the live `beta`
/// is the other order, refused for the missing one. **Paired**: the live pair
/// merges, so the refusals are about the sides and not about merging.
pub async fn a_merge_judges_each_side_in_turn_so_an_already_folded_side_is_refused_before_a_missing_one(
    store: &LogMemory,
) {
    let alpha = EntityId("person:contract-refusal-alpha".into());
    let beta = EntityId("person:contract-refusal-beta".into());
    let gamma = EntityId("person:contract-refusal-gamma".into());
    let omega = EntityId("person:contract-refusal-omega".into());
    for handle in [&alpha, &beta, &gamma] {
        add(
            store,
            NewEntity::new(handle.clone(), handle.slug(), "contract-fixture"),
        )
        .await;
        capture(
            store,
            build_new_fact(handle.clone(), "a claim to carry", date(2026, 10, 15)),
        )
        .await;
    }
    fold(store, &alpha, &beta)
        .await
        .expect("alpha folds into beta");

    // The folded side comes first in the order, so it decides.
    let refused = fold(store, &alpha, &omega)
        .await
        .expect_err("a folded side is refused");
    assert!(
        matches!(&refused, MemoryError::AlreadyMerged { attempted, into }
            if attempted == alpha.as_str() && into == beta.as_str()),
        "the already-folded side is the refusal, not the missing survivor: {refused:?}"
    );
    // And the other order: a missing duplicate into a live survivor.
    let refused = fold(store, &omega, &beta)
        .await
        .expect_err("a missing side is refused");
    assert!(
        matches!(&refused, MemoryError::UnknownEntity { attempted, .. }
            if attempted == omega.as_str()),
        "the missing duplicate is the refusal: {refused:?}"
    );
    // The positive the refusals depend on: two live things merge.
    fold(store, &gamma, &beta)
        .await
        .expect("two live things merge");
}

/// **A parent cannot be folded into its own descendant, however deep.** The
/// served refusal's way forward is read at the surface, in the stories. The folded thing's children are served under
/// the survivor, so a survivor below it would be served as its own parent.
/// **Paired**: the child folds into the parent, and a thing beside the parent
/// takes it, so the refusal is about descent and not about parents.
pub async fn a_parent_cannot_be_folded_into_its_own_descendant(store: &LogMemory) {
    let parent = EntityId("org:contract-parent-one".into());
    let child = EntityId("org:contract-child-one".into());
    let grandchild = EntityId("org:contract-grandchild-one".into());
    let sibling = EntityId("org:contract-sibling-one".into());
    add(
        store,
        NewEntity::new(parent.clone(), parent.slug(), "contract-fixture"),
    )
    .await;
    add(
        store,
        NewEntity {
            parent: Some(parent.clone()),
            ..NewEntity::new(child.clone(), child.slug(), "contract-fixture")
        },
    )
    .await;
    add(
        store,
        NewEntity {
            parent: Some(child.clone()),
            ..NewEntity::new(grandchild.clone(), grandchild.slug(), "contract-fixture")
        },
    )
    .await;
    add(
        store,
        NewEntity::new(sibling.clone(), sibling.slug(), "contract-fixture"),
    )
    .await;

    for below in [&child, &grandchild] {
        let refused = fold(store, &parent, below)
            .await
            .expect_err("a parent does not fold into its own descendant");
        assert!(
            matches!(&refused, MemoryError::MergeIntoDescendant { folded, survivor }
                if folded == parent.as_str() && survivor == below.as_str()),
            "the refusal names both sides and says the survivor sits below: {refused:?}"
        );
    }
    // Nothing moved: neither handle was folded.
    let held = store.list_entities(None).await.expect("lists");
    for side in [&parent, &child, &grandchild] {
        assert!(
            held.iter()
                .any(|e| &e.id == side && e.merged_into.is_none()),
            "{side} was not folded"
        );
    }
    // The positives the refusal depends on: a child folds into its parent, and
    // a thing beside the parent takes it.
    fold(store, &grandchild, &parent)
        .await
        .expect("a descendant folds into its ancestor");
    fold(store, &parent, &sibling)
        .await
        .expect("a parent folds into a thing beside it");
}

/// **A folded row takes neither a page nor an edit.** After a fold the row only
/// forwards to the survivor, so a write on it is refused as archive, restore and
/// rename refuse it: `AlreadyMerged`, naming the survivor, with the row left as
/// the fold left it. **Paired**: the same two calls on the survivor land.
pub async fn a_folded_row_takes_neither_prose_nor_an_edit(store: &LogMemory) {
    let kept = EntityId("person:contract-folded-write-beta".into());
    let spare = EntityId("person:contract-folded-write-alpha".into());
    for (handle, name) in [(&kept, "Keeper Of Writes"), (&spare, "Spare Of Writes")] {
        add(
            store,
            NewEntity::new(handle.clone(), name, "contract-fixture"),
        )
        .await;
    }
    fold(store, &spare, &kept).await.expect("the spare folds");

    let refused = store
        .set_prose(&spare, "A page for a forwarding row.", None)
        .await
        .expect_err("a folded row takes no page");
    assert!(
        matches!(&refused, MemoryError::AlreadyMerged { attempted, into }
            if attempted == spare.as_str() && into == kept.as_str()),
        "set_prose names the survivor: {refused:?}"
    );
    let renamed = build_entity_patch().with_name(Some("Spare Of Writes Again".into()));
    let refused = store
        .update_entity(&spare, renamed.clone())
        .await
        .expect_err("a folded row takes no edit");
    assert!(
        matches!(&refused, MemoryError::AlreadyMerged { attempted, into }
            if attempted == spare.as_str() && into == kept.as_str()),
        "update_entity names the survivor: {refused:?}"
    );
    // **The edit composed with a claim takes the same road**: it is refused for the
    // folded row before the claim is judged.
    let refused = store
        .update_entity_with_claim(
            &spare,
            renamed.clone(),
            build_new_fact(
                spare.clone(),
                "a claim on a forwarding row",
                date(2026, 10, 16),
            ),
        )
        .await
        .expect_err("a folded row takes no edit with a claim either");
    assert!(
        matches!(&refused, MemoryError::AlreadyMerged { attempted, into }
            if attempted == spare.as_str() && into == kept.as_str()),
        "update_entity_with_claim names the survivor: {refused:?}"
    );
    // No read shows whether the refused claim was written: a claim homed on a folded
    // key is not served by `recall` of the survivor, and `recall` of the folded key
    // answers nothing. The refusal above, which both stores raise before the claim
    // is judged, is the whole proof.
    // The row is as the fold left it.
    assert!(
        store
            .scan_entity(&spare)
            .await
            .expect("the page reads")
            .is_none_or(|doc| doc.prose.trim().is_empty()),
        "the refused page was not written"
    );
    let held = store.list_entities(None).await.expect("lists");
    let row = held.iter().find(|e| e.id == spare).expect("the row stays");
    assert_eq!(
        row.name, "Spare Of Writes",
        "the refused edit changed nothing"
    );

    // The survivor takes both.
    store
        .set_prose(&kept, "A page for the survivor.", None)
        .await
        .expect("the survivor takes a page");
    assert!(
        store
            .scan_entity(&kept)
            .await
            .expect("the page reads")
            .is_some_and(|doc| !doc.prose.trim().is_empty())
    );
    store
        .update_entity(&kept, renamed)
        .await
        .expect("the survivor takes an edit")
        .written()
        .expect("not blocked");
}

/// **A fold that earns two refusals is refused for the first guard in the
/// order**, in every store. The caller is the survivor, and the duplicate both
/// carries a ceiling the caller may not take onto its own bot and sits above
/// the survivor in the chart. The ceiling is weighed first, so the refusal names
/// the ceiling; the loop the chart would make is the second. **Paired**: with the
/// ceiling gone the same fold is refused for the loop, so the first refusal was
/// the order and not the only thing wrong.
pub async fn a_fold_that_earns_two_refusals_is_refused_for_the_first_guard(store: &LogMemory) {
    let carrier = EntityId("bot:contract-order-carrier".into());
    let keeper = EntityId("bot:contract-order-keeper".into());
    for (id, name) in [
        (&carrier, "Contract Order Carrier"),
        (&keeper, "Contract Order Keeper"),
    ] {
        add(store, NewEntity::new(id.clone(), name, "contract-fixture")).await;
    }
    capture(
        store,
        state(
            build_new_fact(carrier.clone(), "capacity is five", date(2026, 10, 1)).with_fields(
                [(THOUGHT_CAPACITY.to_string(), "5".to_string())]
                    .into_iter()
                    .collect(),
            ),
        ),
    )
    .await;
    // The survivor reports to the duplicate.
    capture(
        store,
        state(
            build_new_fact(keeper.clone(), "reports to the carrier", date(2026, 10, 1))
                .with_fields(
                    [(REPORTS_TO.to_string(), carrier.to_string())]
                        .into_iter()
                        .collect(),
                ),
        ),
    )
    .await;

    let refused = store
        .merge(&carrier, &keeper, None, date(2026, 10, 2), &keeper, None)
        .await
        .expect_err("a fold that earns two refusals is refused");
    assert!(
        matches!(&refused, MemoryError::MergeCarriesGuardedKeys { .. }),
        "the ceiling is weighed before the chart: {refused:?}"
    );

    // Somebody else folds it: the ceiling is no longer in the way, and the loop is.
    let refused = store
        .merge(
            &carrier,
            &keeper,
            None,
            date(2026, 10, 2),
            &other_caller(),
            None,
        )
        .await
        .expect_err("the chart refuses the loop");
    assert!(
        matches!(&refused, MemoryError::ChartCycle { .. }),
        "with the ceiling out of the way the loop is the refusal: {refused:?}"
    );
}
