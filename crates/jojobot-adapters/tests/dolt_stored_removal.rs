//! **A clear by a claim that did not hold the key withdraws only its own write.**
//! Before the refusal of such a clear, any clear took the key off the thing (rule
//! 677). A clear written now is one claim's write, and the State serves the newer
//! claim's value. How the older stored removal reads is proven where the rows are
//! imported (`import::tests`, `upgrade_gate`).

use std::sync::Arc;

use jiff::civil::date;
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::served_state::ServedState;
use jojobot_adapters::testing::shared_database;
use jojobot_domain::memory::{EntityId, FactPatch, NewEntity, NewFact};

#[derive(Clone)]
struct Store {
    writes: jojobot_domain::log::claims::Writes,
    reads: jojobot_domain::log::claims::Reads,
}

impl Store {
    fn of(folded: impl Into<Arc<ServedState>>) -> Store {
        Store::at(folded, jojobot_domain::clock::Clock::Real)
    }

    fn at(folded: impl Into<Arc<ServedState>>, clock: jojobot_domain::clock::Clock) -> Store {
        let folded: Arc<ServedState> = folded.into();
        let writer = folded.writer();
        Store {
            writes: jojobot_domain::log::claims::Writes::over_log(writer.family_port(), clock)
                .serialised_by(writer.serial()),
            reads: folded.reads(),
        }
    }
}

async fn a_store(label: &str) -> Store {
    let pool = shared_database(label).await.expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    // An edit is decided over the State a writer holds, so the writes pass through one.
    Store::of(
        jojobot_adapters::testing::TestStore::open(&pool)
            .await
            .into_folded(),
    )
}

/// A thing whose mood two claims wrote, the older `calm` and the newer `queasy`.
async fn two_claims_on_one_key(
    memory: &Store,
    handle: &str,
) -> (EntityId, jojobot_domain::memory::Fact) {
    let id = EntityId(handle.to_string());
    memory
        .writes
        .add_entity(NewEntity::new(id.clone(), "Kettle", "fixture"))
        .await
        .expect("add")
        .written()
        .expect("not blocked");
    let mut older = None;
    for (words, mood) in [("felt calm", "calm"), ("felt queasy", "queasy")] {
        let mut fact = NewFact::about(id.clone(), words, date(2026, 10, 9));
        fact.fields.insert("mood".into(), mood.into());
        fact.sets.insert("mood".into());
        let written = memory
            .writes
            .capture(fact)
            .await
            .expect("capture")
            .written()
            .expect("the claim lands");
        older.get_or_insert(written);
    }
    (id, older.expect("the older claim"))
}

/// **A clear written now by a claim that does not hold the key withdraws only its
/// own write**, and the State keeps the newer claim's value.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_live_clear_by_a_claim_that_does_not_hold_the_key_leaves_the_value() {
    let memory = a_store("stored-removal-live").await;
    let (thing, older) = two_claims_on_one_key(&memory, "thing:kettle").await;
    memory
        .writes
        .add_entity(NewEntity::new(
            EntityId("bot:beta".into()),
            "Beta",
            "fixture",
        ))
        .await
        .expect("add")
        .written()
        .expect("not blocked");
    let mood_of_the_older = |claims: Vec<jojobot_domain::memory::Fact>| {
        claims
            .into_iter()
            .find(|claim| claim.id == older.id)
            .map(|claim| claim.fields.get("mood").cloned())
    };
    assert_eq!(
        mood_of_the_older(memory.reads.recall(&thing).await.expect("recall")),
        Some(Some("calm".to_string())),
        "the older claim holds its own write before the clear"
    );
    memory
        .writes
        .update_fact(
            &older.address(),
            FactPatch {
                clear_fields: vec!["mood".into()],
                ..Default::default()
            },
            &EntityId("bot:beta".into()),
        )
        .await
        .expect("edit")
        .written()
        .expect("the clear lands");
    assert_eq!(
        mood_of_the_older(memory.reads.recall(&thing).await.expect("recall")),
        Some(None),
        "the clear withdrew the older claim's own write"
    );
    let fields = memory.reads.fields(&thing).await.expect("the fields read");
    assert_eq!(
        fields.get("mood").map(String::as_str),
        Some("queasy"),
        "the newer claim still holds the key: {fields:?}"
    );
}
