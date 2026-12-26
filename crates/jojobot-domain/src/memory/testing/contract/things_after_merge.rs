//! **What a thing still answers to after it was merged, renamed or given up its
//! handle**: claim addresses, issued numbers, and what sits under or points at
//! it, proven over [`LogMemory`]. Each case asks only the port, so it holds
//! whatever keeps the answers underneath.

use std::collections::BTreeMap;

use super::support::{add, capture, other_caller, state};
use super::*;
use crate::memory::testing::{LogMemory, reads_of};
use crate::testing::*;

fn id(handle: &str) -> EntityId {
    EntityId(handle.to_string())
}

async fn thing(store: &LogMemory, handle: &str, parent: Option<&EntityId>) -> EntityId {
    let thing = id(handle);
    add(
        store,
        NewEntity {
            parent: parent.cloned(),
            ..NewEntity::new(thing.clone(), thing.slug(), "contract-fixture")
        },
    )
    .await;
    thing
}

async fn says(store: &LogMemory, subject: &EntityId, content: &str) -> Fact {
    capture(
        store,
        build_new_fact(subject.clone(), content, date(2026, 6, 1)),
    )
    .await
}

async fn holds(store: &LogMemory, subject: &EntityId, key: &str, value: &str) -> Fact {
    capture(
        store,
        state(
            build_new_fact(subject.clone(), format!("{key} {value}"), date(2026, 6, 1))
                .with_fields(BTreeMap::from([(key.to_string(), value.to_string())])),
        ),
    )
    .await
}

async fn fold(store: &LogMemory, folded: &EntityId, survivor: &EntityId) {
    store
        .merge(
            folded,
            survivor,
            Some("one thing filed twice"),
            date(2026, 6, 3),
            &other_caller(),
            None,
        )
        .await
        .expect("the fold lands");
}

async fn rename(store: &LogMemory, from: &EntityId, to: &EntityId) {
    store
        .rename_entity(
            from,
            to,
            None,
            date(2026, 6, 4),
            crate::memory::Override::none(),
            None,
        )
        .await
        .expect("the rename is answered")
        .written()
        .expect("the rename lands");
}

/// The wording the claim at an address has now.
async fn worded(store: &LogMemory, address: &FactAddress) -> String {
    store
        .claim_history(address)
        .await
        .unwrap_or_else(|error| panic!("{address} reads: {error}"))
        .last()
        .expect("a claim has a write")
        .content
        .clone()
}

async fn reword(store: &LogMemory, address: &FactAddress, content: &str) {
    store
        .update_fact(
            address,
            build_fact_patch()
                .with_content(Some(content.to_string()))
                .with_provenance(Some(Provenance::Inference)),
            &other_caller(),
        )
        .await
        .unwrap_or_else(|error| panic!("{address} edits: {error}"))
        .written()
        .expect("the edit is not blocked");
}

/// Every claim of a thing as `(content, address)`, by content.
async fn claims(store: &LogMemory, subject: &EntityId) -> BTreeMap<String, FactAddress> {
    store
        .recall(subject)
        .await
        .expect("the thing reads")
        .into_iter()
        .map(|fact| (fact.content.clone(), fact.address()))
        .collect()
}

/// **Three things each hold a claim at one label, and two merges put them on the
/// last.** The address each claim was made under, and the one the first merge
/// gave the first claim, still read and edit that claim and no other.
pub async fn an_old_address_reads_and_edits_its_own_claim_through_two_merges(store: &LogMemory) {
    let first = thing(store, "person:contract-twofold-ralph", None).await;
    let middle = thing(store, "person:contract-twofold-otto", None).await;
    let last = thing(store, "person:contract-twofold-moe", None).await;
    let hens = says(store, &first, "keeps hens").await;
    let goats = says(store, &middle, "keeps goats").await;
    let bees = says(store, &last, "keeps bees").await;
    assert_eq!(hens.id, goats.id, "the labels collide");
    assert_eq!(goats.id, bees.id, "the labels collide");

    fold(store, &first, &middle).await;
    let between = claims(store, &middle).await["keeps hens"].clone();
    fold(store, &middle, &last).await;

    let now = claims(store, &last).await;
    assert_eq!(now["keeps bees"], bees.address(), "{now:?}");
    let old = [
        (hens.address(), "keeps hens"),
        (between, "keeps hens"),
        (goats.address(), "keeps goats"),
        (bees.address(), "keeps bees"),
    ];
    for (address, content) in &old {
        assert_eq!(worded(store, address).await, *content, "{address}");
        let moved = store.moved_address(address).await.expect("reads");
        assert_eq!(
            moved,
            (now[*content] != *address).then(|| now[*content].clone()),
            "{address}"
        );
    }

    reword(store, &hens.address(), "keeps ducks").await;
    reword(store, &goats.address(), "keeps sheep").await;
    reword(store, &bees.address(), "keeps wasps").await;
    let mut edited = claims(store, &last).await;
    // A merge leaves a claim of its own, its reason, beside the things' claims.
    edited.retain(|content, _| content.starts_with("keeps "));
    assert_eq!(
        edited,
        BTreeMap::from([
            ("keeps ducks".to_string(), now["keeps hens"].clone()),
            ("keeps sheep".to_string(), now["keeps goats"].clone()),
            ("keeps wasps".to_string(), now["keeps bees"].clone()),
        ])
    );
}

/// **A handle a rename freed, taken by a new thing, names the new thing.** Until
/// then it reads and edits the renamed thing's claim. The renamed thing keeps the
/// claim under its new handle, through a merge as well.
pub async fn a_freed_handle_taken_again_names_the_new_thing(store: &LogMemory) {
    let old = id("person:contract-freed-lenny");
    add(
        store,
        NewEntity::new(old.clone(), "Hen keeper", "contract-fixture"),
    )
    .await;
    let new = id("person:contract-carl");
    let survivor = thing(store, "person:contract-freed-barney", None).await;
    let hens = says(store, &old, "keeps hens").await;
    rename(store, &old, &new).await;

    assert_eq!(worded(store, &hens.address()).await, "keeps hens");
    reword(store, &hens.address(), "keeps ducks").await;
    let renamed = claims(store, &new).await["keeps ducks"].clone();
    assert_eq!(renamed.local, hens.id);

    add(
        store,
        NewEntity::new(old.clone(), "Newcomer", "contract-fixture"),
    )
    .await;
    assert!(
        matches!(
            store.claim_history(&hens.address()).await,
            Err(MemoryError::UnknownFact { .. })
        ),
        "the new thing holds nothing at the label yet, and the address does not \
         fall back to the thing that gave the handle up"
    );
    let goats = says(store, &old, "keeps goats").await;
    assert_eq!(goats.address(), hens.address(), "one address, a new wearer");
    assert_eq!(worded(store, &hens.address()).await, "keeps goats");
    reword(store, &hens.address(), "keeps sheep").await;
    assert_eq!(worded(store, &renamed).await, "keeps ducks");
    assert!(
        store
            .former_handles()
            .iter()
            .any(|former| former.former == old),
        "the handle stays listed as one the renamed thing wore"
    );

    fold(store, &new, &survivor).await;
    let folded = claims(store, &survivor).await["keeps ducks"].clone();
    assert_eq!(worded(store, &renamed).await, "keeps ducks");
    assert_eq!(
        store.moved_address(&renamed).await.expect("reads"),
        Some(folded)
    );
    assert_eq!(worded(store, &hens.address()).await, "keeps sheep");
}

/// **A number taken back stays issued through two merges of collections and a
/// rename between them**, and the numbers still held are still found.
pub async fn an_issued_number_stays_issued_through_merges_and_a_rename(store: &LogMemory) {
    let first = thing(store, "topic:contract-issued-alpha", None).await;
    let second = thing(store, "topic:contract-issued-beta", None).await;
    let third = thing(store, "topic:contract-issued-gamma", None).await;
    for collection in [&first, &second, &third] {
        holds(store, collection, "numbers_by", "number").await;
    }
    let one = thing(store, "decision:contract-issued-delta", Some(&first)).await;
    holds(store, &one, "number", "1").await;
    let two = thing(store, "decision:contract-issued-epsilon", Some(&second)).await;
    let taken_back = holds(store, &two, "number", "2").await;
    store
        .retract(
            &taken_back.address(),
            Some("written in error"),
            date(2026, 6, 2),
            &other_caller(),
            None,
        )
        .await
        .expect("the number is taken back");
    let five = thing(store, "decision:contract-issued-omega", Some(&third)).await;
    holds(store, &five, "number", "5").await;

    let next = |collection: &EntityId| {
        reads_of(store)
            .numbering_of(collection)
            .expect("the collection reads")
            .expect("it numbers its members")
            .next_number
    };
    let asking = async |member: &EntityId, number: &str| {
        store
            .capture(state(
                build_new_fact(member.clone(), "asks for a number", date(2026, 6, 5))
                    .with_fields(BTreeMap::from([("number".to_string(), number.to_string())])),
            ))
            .await
    };

    fold(store, &second, &first).await;
    assert_eq!(next(&first), 3, "the taken-back 2 came across");
    let late = thing(store, "decision:contract-issued-kappa", Some(&first)).await;
    let refused = asking(&late, "2").await;
    assert!(
        matches!(refused, Err(MemoryError::NumberRetired { .. })),
        "{refused:?}"
    );

    let renamed = id("topic:contract-theta");
    rename(store, &first, &renamed).await;
    assert_eq!(next(&renamed), 3);

    fold(store, &renamed, &third).await;
    assert_eq!(next(&third), 6);
    let refused = asking(&late, "2").await;
    assert!(
        matches!(refused, Err(MemoryError::NumberRetired { .. })),
        "{refused:?}"
    );
    let refused = asking(&late, "1").await;
    assert!(
        matches!(refused, Err(MemoryError::NumberTaken { .. })),
        "{refused:?}"
    );
    for collection in [&third, &renamed, &first] {
        let held = store
            .fields(&id(&format!("{collection}/1")))
            .await
            .unwrap_or_else(|error| panic!("{collection}/1 reads: {error}"));
        assert_eq!(held.get("number").map(String::as_str), Some("1"));
    }
}

/// **What sits under or points at a thing follows it through two merges**, and
/// follows a descendant that is renamed afterwards.
pub async fn descendants_and_links_follow_two_merges_and_a_rename(store: &LogMemory) {
    let first = thing(store, "place:contract-nest-homer", None).await;
    let middle = thing(store, "place:contract-nest-marge", None).await;
    let last = thing(store, "place:contract-nest-lisa", None).await;
    let child = thing(store, "thing:contract-nest-bart", Some(&first)).await;
    let grandchild = thing(store, "thing:contract-nest-maggie", Some(&child)).await;
    let holder = thing(store, "person:contract-nest-abe", None).await;
    let pointing = holds(store, &grandchild, "contract_home", first.as_str()).await;
    holds(store, &holder, "contract_friend", grandchild.as_str()).await;

    fold(store, &first, &middle).await;
    fold(store, &middle, &last).await;

    let under = async |parent: &EntityId| store.children(parent).await.expect("children read");
    let held = async |subject: &EntityId, key: &str| {
        store
            .fields(subject)
            .await
            .expect("fields read")
            .remove(key)
    };
    let referring = async |target: &EntityId| -> Vec<FactAddress> {
        reads_of(store)
            .referring_to(target)
            .expect("the references read")
            .into_iter()
            .map(|fact| fact.address())
            .collect()
    };
    for asked in [&last, &middle, &first] {
        assert_eq!(under(asked).await, vec![child.clone()], "{asked}");
    }
    assert_eq!(under(&child).await, vec![grandchild.clone()]);
    assert_eq!(
        held(&grandchild, "contract_home").await,
        Some(last.to_string())
    );
    assert_eq!(referring(&last).await, vec![pointing.address()]);

    let moved_child = id("thing:contract-patty");
    rename(store, &child, &moved_child).await;
    let moved_grandchild = id("thing:contract-selma");
    rename(store, &grandchild, &moved_grandchild).await;
    assert_eq!(under(&last).await, vec![moved_child.clone()]);
    assert_eq!(under(&moved_child).await, vec![moved_grandchild.clone()]);
    assert_eq!(
        held(&holder, "contract_friend").await,
        Some(moved_grandchild.to_string())
    );
    assert_eq!(
        held(&moved_grandchild, "contract_home").await,
        Some(last.to_string())
    );
    assert_eq!(
        referring(&last).await,
        vec![FactAddress::new(moved_grandchild, pointing.id.clone())]
    );
}
