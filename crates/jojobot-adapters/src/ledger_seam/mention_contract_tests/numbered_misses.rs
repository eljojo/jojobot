//! **A numbered mention that names nothing is refused with the numbers the collection holds.**

use jojobot_domain::testing::*;
use std::collections::BTreeMap;

use jiff::civil::date;
use jojobot_domain::memory::{EntityId, Guarded, NewEntity, Override, guard};

use super::{capture, numbered, ordinances, raw_count, state, world};

/// **A missing number offers every number held**, archived members included, once each, and
/// writes nothing; a held number still lands.
#[tokio::test]
async fn a_missing_numbered_mention_offers_the_numbers_held() {
    let harness = world().await;
    let o = ordinances(
        &harness,
        "Missed ordinances",
        [
            "topic:contract-ordinances-missed",
            "decision:contract-ordinance-missed-curfew",
            "decision:contract-ordinance-missed-parking",
            "decision:contract-ordinance-missed-leaves",
            "decision:contract-ordinance-missed-fireworks",
        ],
    )
    .await;
    let before = raw_count(&harness, &o.collection).await;
    let refused = harness
        .writes
        .capture(build_new_fact(
            o.collection.clone(),
            format!("see @{}/999 and @{}/2", o.collection, o.collection),
            date(2026, 5, 3),
        ))
        .await
        .unwrap();
    let Guarded::Blocked {
        attempted,
        candidates,
    } = refused
    else {
        panic!("a missing member must be refused: {refused:?}");
    };
    assert_eq!(attempted, numbered(&o.collection, 999));
    assert_eq!(candidates.len(), 4, "each held number is offered once");
    let offered: std::collections::BTreeSet<_> = candidates
        .iter()
        .map(|candidate| {
            assert_eq!(candidate.reason, guard::MatchReason::HeldNumber);
            candidate.handle.clone()
        })
        .collect();
    assert_eq!(
        offered,
        (1..=4).map(|n| numbered(&o.collection, n)).collect(),
        "a missing numbered mention must offer all held numbers, including archived members"
    );
    assert_eq!(raw_count(&harness, &o.collection).await, before);

    let written = harness
        .writes
        .capture(build_new_fact(
            o.collection.clone(),
            format!("see @{}/2", o.collection),
            date(2026, 5, 3),
        ))
        .await
        .unwrap()
        .written()
        .expect("a held numbered mention still lands");
    assert_eq!(written.content, format!("see @{}", o.parking));
}

/// **A numbered collection that holds no number offers none, and the ordinary near-miss
/// screen answers.** Paired with the case above, where the collection holds numbers and offers
/// exactly those.
#[tokio::test]
async fn a_missing_numbered_mention_in_a_collection_holding_no_number_is_screened_as_a_name() {
    let harness = world().await;
    let collection = EntityId("topic:contract-ordinances-empty".into());
    harness
        .writes
        .add_entity(NewEntity::new(
            collection.clone(),
            "Empty ordinances",
            "contract-fixture",
        ))
        .await
        .unwrap()
        .written()
        .expect("the collection is added");
    capture(
        &harness,
        state(
            build_new_fact(collection.clone(), "numbers its members", date(2026, 5, 1))
                .with_fields(BTreeMap::from([(
                    "numbers_by".to_string(),
                    "number".to_string(),
                )])),
        ),
    )
    .await;
    // A name one character from the missing handle, so the ordinary screen has something to
    // answer with. The collection is a prefix of the near name, so setup insists.
    let near = EntityId("topic:contract-ordinances-empty-7".into());
    let new_near = NewEntity::new(near.clone(), "Empty ordinances seven", "contract-fixture");
    let Guarded::Blocked {
        attempted,
        candidates,
    } = harness.writes.add_entity(new_near.clone()).await.unwrap()
    else {
        panic!("the near name must meet the collection it begins with");
    };
    harness
        .writes
        .add_entity(NewEntity {
            override_token: Some(guard::override_token(&attempted, &candidates)),
            override_reason: Some("a fixture the ordinary screen is asked about".into()),
            ..new_near
        })
        .await
        .unwrap()
        .written()
        .expect("the near name is added");
    let refused = harness
        .writes
        .capture(build_new_fact(
            collection.clone(),
            format!("see @{collection}/7"),
            date(2026, 5, 3),
        ))
        .await
        .unwrap();
    let Guarded::Blocked {
        attempted,
        candidates,
    } = refused
    else {
        panic!("a missing member must be refused: {refused:?}");
    };
    assert_eq!(attempted, numbered(&collection, 7));
    let screen = guard::screen(&attempted, &[], &harness.reads.list_entities(None).unwrap());
    assert!(
        screen.iter().any(|candidate| candidate.handle == near),
        "the fixture must give the ordinary screen something to answer: {screen:?}"
    );
    assert_eq!(
        candidates, screen,
        "an empty collection falls back to the ordinary screen"
    );
    assert!(
        candidates
            .iter()
            .all(|candidate| candidate.reason != guard::MatchReason::HeldNumber),
        "no number is held, so none is offered: {candidates:?}"
    );
}

/// **A missing number written under a former handle of its collection offers the numbers
/// the collection holds**, under the spelling the caller wrote.
#[tokio::test]
async fn a_missing_numbered_mention_under_a_former_collection_handle_offers_the_numbers_held() {
    let harness = world().await;
    let o = ordinances(
        &harness,
        "Renamed ordinances",
        [
            "topic:contract-ordinances-renamed",
            "decision:contract-ordinance-renamed-curfew",
            "decision:contract-ordinance-renamed-parking",
            "decision:contract-ordinance-renamed-leaves",
            "decision:contract-ordinance-renamed-fireworks",
        ],
    )
    .await;
    let now = EntityId("topic:contract-ordinances-renamed-now".into());
    harness
        .writes
        .rename_entity(
            &o.collection,
            &now,
            None,
            date(2026, 5, 2),
            Override::none(),
            None,
        )
        .await
        .unwrap()
        .written()
        .expect("the collection is renamed");
    let refused = harness
        .writes
        .capture(build_new_fact(
            now.clone(),
            format!("see @{}/999", o.collection),
            date(2026, 5, 3),
        ))
        .await
        .unwrap();
    let Guarded::Blocked {
        attempted,
        candidates,
    } = refused
    else {
        panic!("a missing member must be refused: {refused:?}");
    };
    assert_eq!(attempted, numbered(&o.collection, 999));
    assert_eq!(candidates.len(), 4, "each held number is offered once");
    let offered: std::collections::BTreeSet<_> = candidates
        .iter()
        .map(|candidate| {
            assert_eq!(candidate.reason, guard::MatchReason::HeldNumber);
            candidate.handle.clone()
        })
        .collect();
    assert_eq!(
        offered,
        (1..=4).map(|n| numbered(&o.collection, n)).collect(),
        "the held numbers come back under the former handle the text wrote"
    );
}
