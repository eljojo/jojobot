//! **The children a fold serves under the survivor** (card 2428).
//!
//! A numbered collection counts the number a child holds under a folded parent
//! as one of its own, so the next number and the refusal of a taken one are the
//! questions that tell. A merge made before events were kept left only a
//! forwarding row; how that shape reads is held where the rows are imported
//! (`claims_import_reads_a_merge_with_no_event_as_a_redirect`), because a merge
//! made now writes events and no row.

use jiff::civil::date;

use jojobot_adapters::dolt::migrate;
use jojobot_adapters::testing::shared_database;

use jojobot_domain::memory::{EntityId, FactAddress, MemoryError, NewEntity, NewFact, Provenance};

/// **The log path over the case's own Dolt writer**: the verbs of `Writes` commit through the
/// writer's seam in its queue, and `Reads` answer from the State the seam holds.
struct Store {
    writes: jojobot_domain::log::claims::Writes,
    reads: jojobot_domain::log::claims::Reads,
    /// Held so the writer and the State behind the verbs stay up for the case.
    _folded: jojobot_adapters::fold::Folded,
}

/// A database of its own on the shared store, and the verbs and reads over it.
async fn store_of(name: &str) -> Store {
    let pool = shared_database(name).await.expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let folded = jojobot_adapters::testing::TestStore::open(&pool)
        .await
        .into_folded();
    let writer = folded.writer();
    Store {
        writes: jojobot_domain::log::claims::Writes::over_log(
            writer.write_port(),
            jojobot_domain::clock::Clock::Real,
        )
        .serialised_by(writer.serial()),
        reads: folded.reads(),
        _folded: folded,
    }
}

async fn thing(memory: &Store, handle: &str, name: &str, parent: Option<&EntityId>) -> EntityId {
    let id = EntityId(handle.to_string());
    memory
        .writes
        .add_entity(NewEntity {
            parent: parent.cloned(),
            ..NewEntity::new(id.clone(), name, "fixture")
        })
        .await
        .expect("add")
        .written()
        .expect("not blocked");
    id
}

async fn say(memory: &Store, about: &EntityId, what: &str, fields: &[(&str, &str)]) -> FactAddress {
    let mut fact = NewFact::about(about.clone(), what, date(2026, 9, 1));
    fact.provenance = Provenance::Testimony;
    fact.fields = fields
        .iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect();
    fact.sets = fact.fields.keys().cloned().collect();
    memory
        .writes
        .capture(fact)
        .await
        .expect("capture")
        .written()
        .expect("not blocked")
        .address()
}

async fn merge(memory: &Store, folded: &EntityId, survivor: &EntityId) {
    memory
        .writes
        .merge(
            folded,
            survivor,
            Some("filed twice"),
            date(2026, 9, 2),
            &EntityId("bot:sigma".into()),
            Some("run-a"),
        )
        .await
        .expect("the fold lands");
}

/// **The children a fold serves under the survivor count as its members**: the
/// next number follows the number a child holds under the folded parent, and a
/// number held there stays held.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_children_of_a_fold_are_served_under_its_survivor() {
    let memory = store_of("forwarded-children").await;

    let survivor = thing(&memory, "person:burns", "Burns", None).await;
    say(
        &memory,
        &survivor,
        "numbers its members",
        &[("numbers_by", "number")],
    )
    .await;
    let folded = thing(&memory, "person:homer", "Homer", None).await;
    let child = thing(&memory, "person:lisa", "Lisa", Some(&folded)).await;
    say(&memory, &child, "holds seven", &[("number", "7")]).await;
    merge(&memory, &folded, &survivor).await;

    let next = memory
        .reads
        .numbering_of(&survivor)
        .await
        .expect("reads")
        .expect("numbered")
        .next_number;
    assert_eq!(next, 8, "a child of a fold is a member of its survivor");

    let taken = memory
        .writes
        .capture({
            let mut fact = NewFact::about(
                thing(&memory, "person:apu", "Apu", Some(&survivor)).await,
                "asks for seven",
                date(2026, 9, 3),
            );
            fact.fields = [("number".to_string(), "7".to_string())].into();
            fact.sets = fact.fields.keys().cloned().collect();
            fact
        })
        .await;
    assert!(
        matches!(&taken, Err(MemoryError::NumberTaken { holder, .. }) if holder == "person:lisa"),
        "a number held under a folded parent stays held: {taken:?}"
    );
}
