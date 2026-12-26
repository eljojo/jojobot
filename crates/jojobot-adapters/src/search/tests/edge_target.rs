//! A claim found by the thing its explicit edge points at, through a rename and
//! a fold of that thing. The claim sits on another thing and names the target in
//! no word and no field.

use jojobot_domain::memory::NewFact;
use jojobot_domain::testing::*;

use super::*;

fn pet(slug: &str) -> EntityId {
    EntityId(format!("pet:{slug}"))
}

/// The pets `T` and `V`, and a claim on a person with an `About` edge to `T`
/// whose words only it holds.
async fn a_claim_about_a_pet(
    store: &crate::testing::log_memory::LogMemory,
) -> (EntityId, EntityId, FactAddress) {
    let target = pet("contract-quokka-kept");
    let spare = pet("contract-wombat-spare");
    let holder = EntityId::person("person:contract-bellringer");
    for (id, name) in [
        (&target, "Kept Pet"),
        (&spare, "Spare Pet"),
        (&holder, "Bell Ringer"),
    ] {
        store
            .add_entity(NewEntity::new(id.clone(), name, "user-named"))
            .await
            .expect("adds")
            .written()
            .expect("lands");
    }
    let claim = store
        .capture(NewFact {
            edge: Some(Edge::new(EdgeShape::About, target.clone())),
            ..build_new_fact(holder, "zeppelin diet noted", date(2026, 7, 1))
        })
        .await
        .expect("captures")
        .written()
        .expect("lands");
    (target, spare, claim.address())
}

/// The claims an edge search for `object` finds, and the total it states.
async fn about(
    retrieval: &Retrieval,
    text: Option<&str>,
    shape: Option<EdgeShape>,
    object: &EntityId,
) -> (Vec<FactAddress>, usize) {
    let page = retrieval
        .search_page(&SearchQuery {
            text: text.map(str::to_string),
            edge: Some(EdgeFilter {
                shape,
                object: object.clone(),
            }),
            ..SearchQuery::default()
        })
        .await
        .expect("search answers");
    let found = page
        .hits
        .iter()
        .filter_map(|hit| match hit {
            Hit::Fact { fact, .. } => Some(fact.address()),
            _ => None,
        })
        .collect();
    (found, page.total)
}

/// Every way of asking for the claim by `current` finds it once, and no way of
/// asking by one of `retired` finds anything.
async fn assert_found_only_under(
    retrieval: &Retrieval,
    claim: &FactAddress,
    current: &EntityId,
    retired: &[&EntityId],
) {
    let once = (vec![claim.clone()], 1);
    let none = (Vec::new(), 0);
    for text in [Some("zeppelin"), None] {
        for shape in [None, Some(EdgeShape::About)] {
            assert_eq!(
                about(retrieval, text, shape, current).await,
                once,
                "{text:?} {shape:?} {current:?}"
            );
            for old in retired {
                assert_eq!(
                    about(retrieval, text, shape, old).await,
                    none,
                    "{text:?} {shape:?} {old:?}"
                );
            }
        }
        assert_eq!(
            about(retrieval, text, Some(EdgeShape::Connection), current).await,
            none,
            "the wrong shape, {text:?} {current:?}"
        );
    }
}

/// The same questions asked of an index filled from nothing.
async fn assert_found_after_a_cold_fill(
    world: &LogIndexWorld,
    claim: &FactAddress,
    current: &EntityId,
    retired: &[&EntityId],
) {
    let cold = Retrieval::new(world.harness.indexed().await.index(), vec![]);
    assert_found_only_under(&cold, claim, current, retired).await;
}

async fn rename(store: &crate::testing::log_memory::LogMemory, from: &EntityId, to: &EntityId) {
    store
        .rename_entity(
            from,
            to,
            None,
            date(2026, 7, 2),
            jojobot_domain::memory::Override::none(),
            None,
        )
        .await
        .expect("the rename lands");
}

async fn fold(store: &crate::testing::log_memory::LogMemory, from: &EntityId, into: &EntityId) {
    store
        .merge(
            from,
            into,
            None,
            date(2026, 7, 3),
            &EntityId("bot:sigma".into()),
            None,
        )
        .await
        .expect("the fold lands");
}

#[tokio::test]
async fn a_claim_is_found_by_the_target_of_its_edge_with_its_shape() {
    let (world, store, retrieval) = an_index_over_the_log().await;
    let (target, spare, claim) = a_claim_about_a_pet(&store).await;

    assert_found_only_under(&retrieval, &claim, &target, &[&spare]).await;
    assert_found_after_a_cold_fill(&world, &claim, &target, &[&spare]).await;
}

#[tokio::test]
#[ignore = "known defect: the index files an edge under the handle it was written with"]
async fn a_renamed_edge_target_finds_the_claim_by_its_new_handle_alone() {
    let (world, store, retrieval) = an_index_over_the_log().await;
    let (target, spare, claim) = a_claim_about_a_pet(&store).await;
    let renamed = pet("contract-wombat-renamed");

    rename(&store, &target, &renamed).await;
    assert_found_only_under(&retrieval, &claim, &renamed, &[&target]).await;
    assert_found_after_a_cold_fill(&world, &claim, &renamed, &[&target]).await;

    fold(&store, &renamed, &spare).await;
    assert_found_only_under(&retrieval, &claim, &spare, &[&renamed]).await;
    assert_found_after_a_cold_fill(&world, &claim, &spare, &[&renamed]).await;
}

#[tokio::test]
#[ignore = "known defect: the index files an edge under the handle it was written with"]
async fn a_folded_edge_target_finds_the_claim_by_the_survivor_alone() {
    let (world, store, retrieval) = an_index_over_the_log().await;
    let (target, spare, claim) = a_claim_about_a_pet(&store).await;

    fold(&store, &target, &spare).await;
    assert_found_only_under(&retrieval, &claim, &spare, &[&target]).await;
    assert_found_after_a_cold_fill(&world, &claim, &spare, &[&target]).await;
}

/// The claims that hold a link to `object` in a field and say "dirigible", by each way of
/// asking: no shape, the shape a field link has, and another shape.
async fn linked_by_a_field(retrieval: &Retrieval, object: &EntityId) -> [usize; 3] {
    let mut found = [0; 3];
    for (at, shape) in [None, Some(EdgeShape::Connection), Some(EdgeShape::About)]
        .into_iter()
        .enumerate()
    {
        found[at] = about(retrieval, Some("dirigible"), shape, object).await.1;
    }
    found
}

/// A link held in a field is the control for the explicit edge: it is found under the handle
/// the target has now, after a rename and after a fold.
#[tokio::test]
async fn a_field_link_is_found_under_the_present_handle_of_its_target() {
    let (world, store, retrieval) = an_index_over_the_log().await;
    let (target, spare, _) = a_claim_about_a_pet(&store).await;
    let mut linking = build_new_fact(
        EntityId::person("person:contract-bellringer"),
        "dirigible walks noted",
        date(2026, 7, 1),
    );
    linking
        .fields
        .insert("walks".to_string(), target.to_string());
    store
        .capture(linking)
        .await
        .expect("captures")
        .written()
        .expect("lands");
    let renamed = pet("contract-wombat-renamed");
    assert_eq!(linked_by_a_field(&retrieval, &target).await, [1, 1, 0]);

    rename(&store, &target, &renamed).await;
    assert_eq!(linked_by_a_field(&retrieval, &renamed).await, [1, 1, 0]);
    assert_eq!(linked_by_a_field(&retrieval, &target).await, [0, 0, 0]);

    fold(&store, &renamed, &spare).await;
    let cold = Retrieval::new(world.harness.indexed().await.index(), vec![]);
    for index in [&retrieval, &cold] {
        assert_eq!(linked_by_a_field(index, &spare).await, [1, 1, 0]);
        assert_eq!(linked_by_a_field(index, &renamed).await, [0, 0, 0]);
    }
}
