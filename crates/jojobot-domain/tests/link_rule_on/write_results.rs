//! Write results carry the same marked links as the persisted claim.

use jiff::civil::date;
use jojobot_domain::memory::FactPatch;

fn other_caller() -> EntityId {
    EntityId("bot:sigma".into())
}
fn state(fact: NewFact) -> NewFact {
    contract::state(fact)
}
fn state_patch(patch: FactPatch) -> FactPatch {
    contract::state_patch(patch)
}
async fn ensure(store: &claims_log::World, id: &EntityId) {
    store
        .writes
        .add_entity(NewEntity::new(id.clone(), id.slug(), "contract-fixture"))
        .await
        .unwrap()
        .written()
        .unwrap();
}
use super::*;

async fn world(store: &claims_log::World) -> [EntityId; 3] {
    let ids = ["thing:contract-links-holder", "person:alpha", "person:beta"]
        .map(|id| EntityId(id.into()));
    for id in &ids {
        ensure(store, id).await;
    }
    ensure(store, &other_caller()).await;
    ids
}

pub async fn capture_has_the_persisted_links(store: &claims_log::World) {
    let [holder, alpha, _] = world(store).await;
    let written = store
        .writes
        .capture(state(NewFact {
            fields: [("mixed".into(), format!("kitchen, {alpha}"))]
                .into_iter()
                .collect(),
            ..NewFact::about(holder.clone(), "capture result", date(2026, 8, 1))
        }))
        .await
        .unwrap()
        .written()
        .unwrap();
    let read = store
        .reads
        .recall(&holder)
        .await
        .unwrap()
        .into_iter()
        .find(|fact| fact.id == written.id)
        .unwrap();
    assert_eq!(read.field_links["mixed"], vec![alpha.clone()]);
    assert_eq!(written.field_links, read.field_links, "{written:?}");
    assert_eq!(written.field_handles(), vec![alpha]);
    assert_eq!(written.fields, read.fields);
}

pub async fn edit_replaces_and_clears_the_persisted_links(store: &claims_log::World) {
    let [holder, alpha, beta] = world(store).await;
    let first = store
        .writes
        .capture(state(NewFact {
            fields: [
                ("mixed".into(), format!("kitchen, {alpha}")),
                ("cleared".into(), alpha.to_string()),
                ("unchanged".into(), alpha.to_string()),
            ]
            .into_iter()
            .collect(),
            ..NewFact::about(holder.clone(), "edit result", date(2026, 8, 1))
        }))
        .await
        .unwrap()
        .written()
        .unwrap();
    let written = store
        .writes
        .update_fact(
            &first.address(),
            state_patch(FactPatch {
                fields: [("mixed".into(), format!("kitchen, {beta}"))]
                    .into_iter()
                    .collect(),
                clear_fields: vec!["cleared".into()],
                ..Default::default()
            }),
            &other_caller(),
        )
        .await
        .unwrap()
        .written()
        .unwrap();
    let read = store
        .reads
        .recall(&holder)
        .await
        .unwrap()
        .into_iter()
        .find(|fact| fact.id == first.id)
        .unwrap();
    assert_eq!(read.field_links["mixed"], vec![beta]);
    assert_eq!(read.field_links["unchanged"], vec![alpha]);
    assert!(!read.field_links.contains_key("cleared"));
    assert_eq!(written.field_links, read.field_links, "{written:?}");
    assert_eq!(written.fields, read.fields);
}

/// **A link to a target that has been renamed is answered under the handle the
/// target wears now.** The result of the write and a later read agree, so the
/// receipt of a write never shows the key the store holds for the target.
pub async fn capture_naming_a_renamed_target_has_the_current_handle(store: &claims_log::World) {
    let [holder, alpha, _] = world(store).await;
    let now = EntityId("person:gamma".into());
    store
        .writes
        .rename_entity(
            &alpha,
            &now,
            None,
            date(2026, 8, 2),
            jojobot_domain::memory::Override::none(),
            None,
        )
        .await
        .unwrap()
        .written()
        .unwrap();
    let written = store
        .writes
        .capture(state(NewFact {
            fields: [("mixed".into(), format!("kitchen, {now}"))]
                .into_iter()
                .collect(),
            ..NewFact::about(holder.clone(), "renamed target", date(2026, 8, 3))
        }))
        .await
        .unwrap()
        .written()
        .unwrap();
    let read = store
        .reads
        .recall(&holder)
        .await
        .unwrap()
        .into_iter()
        .find(|fact| fact.id == written.id)
        .unwrap();
    assert_eq!(read.field_links["mixed"], vec![now.clone()], "{read:?}");
    assert_eq!(written.field_links, read.field_links, "{written:?}");
}

/// **One handle listed twice in a field is one link.** The result of the write
/// and a later read carry the same single link.
pub async fn capture_listing_a_handle_twice_has_one_link(store: &claims_log::World) {
    let [holder, alpha, beta] = world(store).await;
    let written = store
        .writes
        .capture(state(NewFact {
            fields: [("mixed".into(), format!("{alpha}, {beta}, {alpha}"))]
                .into_iter()
                .collect(),
            ..NewFact::about(holder.clone(), "duplicate items", date(2026, 8, 1))
        }))
        .await
        .unwrap()
        .written()
        .unwrap();
    let read = store
        .reads
        .recall(&holder)
        .await
        .unwrap()
        .into_iter()
        .find(|fact| fact.id == written.id)
        .unwrap();
    assert_eq!(read.field_links["mixed"], vec![alpha, beta], "{read:?}");
    assert_eq!(written.field_links, read.field_links, "{written:?}");
}

#[tokio::test]
async fn link_rule_write_results_fake_capture_has_the_stored_metadata() {
    capture_has_the_persisted_links(&claims_log::World::new().await).await;
    edit_replaces_and_clears_the_persisted_links(&claims_log::World::new().await).await;
    capture_naming_a_renamed_target_has_the_current_handle(&claims_log::World::new().await).await;
    capture_listing_a_handle_twice_has_one_link(&claims_log::World::new().await).await;
}
