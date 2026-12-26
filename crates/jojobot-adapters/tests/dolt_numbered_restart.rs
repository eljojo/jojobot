//! Numbered collections over the real store, across a restart.

use jojobot_domain::testing::*;
use std::collections::BTreeMap;

use jiff::civil::date;
use jojobot_adapters::dolt::Dolt;
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::testing::{Scratch, TestStore, booted, free_port, migrated_database};
use jojobot_domain::memory::{
    Entity, EntityId, Fact, Guarded, MemoryError, NewEntity, NewFact, guard,
};

fn state(mut fact: NewFact) -> NewFact {
    fact.sets = fact.fields.keys().cloned().collect();
    fact
}

async fn capture(store: &TestStore, fact: NewFact) -> Fact {
    store
        .writes
        .capture(fact)
        .await
        .expect("capture should succeed")
        .written()
        .expect("the fixture is not blocked")
}

async fn add(store: &TestStore, new: NewEntity) -> Entity {
    let id = new.id.clone();
    let first = store
        .writes
        .add_entity(new.clone())
        .await
        .expect("add_entity should succeed");
    let written = match first {
        Guarded::Blocked {
            attempted,
            candidates,
        } if candidates
            .iter()
            .all(|m| m.reason == guard::MatchReason::SharedWord) =>
        {
            store
                .writes
                .add_entity(NewEntity {
                    override_token: Some(guard::override_token(&attempted, &candidates)),
                    override_reason: Some("a fixture of the same family".into()),
                    ..new
                })
                .await
                .expect("add_entity should succeed")
                .written()
        }
        other => other.written(),
    };
    written.unwrap_or_else(|| panic!("the guard must not block {id}"))
}

struct Ordinances {
    collection: EntityId,
}

async fn ordinances(store: &TestStore, name: &str, handles: [&str; 5]) -> Ordinances {
    let [collection, curfew, parking, leaves, fireworks] = handles.map(|h| EntityId(h.to_string()));
    add(
        store,
        NewEntity::new(collection.clone(), name, "contract-fixture"),
    )
    .await;
    capture(
        store,
        state(
            build_new_fact(collection.clone(), "numbers its members", date(2026, 5, 1))
                .with_fields(BTreeMap::from([(
                    "numbers_by".to_string(),
                    "number".to_string(),
                )])),
        ),
    )
    .await;
    for (id, title, number) in [
        (&curfew, "Curfew", "1"),
        (&parking, "Parking", "2"),
        (&leaves, "Leaf burning", "3"),
        (&fireworks, "Fireworks", "4"),
    ] {
        add(
            store,
            NewEntity {
                parent: Some(collection.clone()),
                ..NewEntity::new(id.clone(), format!("{title} of {name}"), "contract-fixture")
            },
        )
        .await;
        capture(
            store,
            state(
                build_new_fact(
                    id.clone(),
                    format!("{title} is ordinance {number}"),
                    date(2026, 5, 2),
                )
                .with_fields(BTreeMap::from([
                    ("number".to_string(), number.to_string()),
                    ("title".to_string(), title.to_string()),
                ])),
            ),
        )
        .await;
    }
    store
        .writes
        .archive_entity(&leaves, "repealed", None)
        .await
        .expect("archive ok");
    Ordinances { collection }
}

async fn prepare(store: &TestStore) {
    let o = ordinances(
        store,
        "Retired bylaws",
        [
            "topic:contract-ordinances-retired",
            "decision:contract-ordinance-retired-curfew",
            "decision:contract-ordinance-retired-parking",
            "decision:contract-ordinance-retired-leaves",
            "decision:contract-ordinance-retired-fireworks",
        ],
    )
    .await;
    async fn next_of(store: &TestStore, collection: &EntityId) -> u64 {
        store
            .reads
            .numbering_of(collection)
            .expect("the collection reads")
            .expect("it numbers its members")
            .next_number
    }
    let next = |_why: &'static str| next_of(store, &o.collection);
    let [signs, banner] = ["signs", "banner"]
        .map(|slug| EntityId(format!("decision:contract-ordinance-retired-{slug}")));
    for (id, title) in [(&signs, "Sandwich boards"), (&banner, "Streamer widths")] {
        add(
            store,
            NewEntity {
                parent: Some(o.collection.clone()),
                ..NewEntity::new(id.clone(), title, "contract-fixture")
            },
        )
        .await;
    }
    let number = |value: &str| BTreeMap::from([("number".to_string(), value.to_string())]);
    assert_eq!(next("before").await, 5, "the fixture holds 1 to 4");
    let given = capture(
        store,
        state(
            build_new_fact(signs.clone(), "signs are ordinance five", date(2026, 6, 3))
                .with_fields(number("5")),
        ),
    )
    .await;
    assert_eq!(next("given").await, 6, "the positive the rest rests on");

    store
        .writes
        .retract(
            &given.address(),
            Some("written in error"),
            date(2026, 6, 4),
            &EntityId("bot:sigma".into()),
            None,
        )
        .await
        .expect("a retraction is served");
    assert!(
        !store
            .reads
            .fields(&signs)
            .expect("the member reads")
            .contains_key("number"),
        "the retraction took the number off the member"
    );
    assert_eq!(next("retracted").await, 6, "the collection still issued 5");

    let before = store.reads.fields(&banner).expect("banner reads");
    let refused = store
        .writes
        .capture(state(
            build_new_fact(banner.clone(), "banner takes five", date(2026, 6, 5))
                .with_fields(number("5")),
        ))
        .await;
    assert!(
        matches!(&refused, Err(MemoryError::NumberRetired { number: 5, next: 6, key, .. })
            if key == "number"),
        "a number issued and taken back is refused, naming the next: {refused:?}"
    );
    assert_eq!(
        store.reads.fields(&banner).expect("banner reads"),
        before,
        "the refusal wrote nothing"
    );
    capture(
        store,
        state(
            build_new_fact(banner.clone(), "banner takes six", date(2026, 6, 5))
                .with_fields(number("6")),
        ),
    )
    .await;
    assert_eq!(
        next("six").await,
        7,
        "the next number moves past the one given"
    );
}

/// **A retracted member's number is still issued after a restart.** The spec
/// runs against the store, then a second store and a second fold are built over
/// the same database, as a restart does, and read the next number and refuse the
/// retracted one from what the database holds.
#[tokio::test]
async fn dolt_keeps_a_retracted_members_number_issued_across_a_restart() {
    let scratch = Scratch::new("numbered-restart");
    let mut store = Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store comes up");
    let pool = migrated_database(&store, "numberedrestart")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    prepare(&TestStore::open(&pool).await).await;

    let restarted = TestStore::open(&pool).await;
    let writes = &restarted.writes;
    let reads = &restarted.reads;
    let collection = EntityId("topic:contract-ordinances-retired".into());
    let numbering = reads
        .numbering_of(&collection)
        .expect("the collection reads")
        .expect("it numbers its members");
    assert_eq!(numbering.next_number, 7, "1 to 4, the retracted 5, and 6");
    let signs = EntityId("decision:contract-ordinance-retired-signs".into());
    let refused = writes
        .capture(state(
            build_new_fact(signs, "signs ask for five again", date(2026, 6, 6)).with_fields(
                std::collections::BTreeMap::from([("number".to_string(), "5".to_string())]),
            ),
        ))
        .await;
    assert!(
        matches!(
            &refused,
            Err(MemoryError::NumberRetired {
                number: 5,
                next: 7,
                ..
            })
        ),
        "the retracted number is refused after a restart: {refused:?}"
    );

    store.stop().await;
}
