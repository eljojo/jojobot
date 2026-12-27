use crate::log::claims::{Reads, Writes, Written};
use crate::log::projection::{FamilyLender, FamilyView};
use crate::memory::mention::Named;
use crate::memory::testing::state_log::{StateLog, state_log};
use crate::memory::*;
use crate::testing::*;
use std::sync::Arc;

/// What a write of `text` stores, over the State the reads lend.
async fn stored_by(reads: &Reads, text: &str) -> Result<String, MemoryError> {
    reads.at(|state| {
        mention::resolved(&state.kind_set(), text, &Written(state)).expect("kinds are loaded")
    })
}

/// What a read of `text` serves.
async fn served_by(reads: &Reads, text: &str) -> Result<String, MemoryError> {
    reads.at(|state| mention::rendered(&state.kind_set(), text, state))
}

fn day() -> jiff::civil::Date {
    jiff::civil::date(2026, 11, 1)
}

async fn fixture() -> (Writes, Reads, Arc<StateLog>, Entity) {
    let (writes, reads, log) = state_log();
    let thing = writes
        .add_entity(NewEntity::new(
            EntityId("thing:alpha".into()),
            "Alpha",
            "contract-fixture",
        ))
        .await
        .unwrap()
        .written()
        .unwrap();
    writes
        .add_entity(NewEntity::new(
            EntityId("bot:bart".into()),
            "Bart",
            "contract-fixture",
        ))
        .await
        .unwrap()
        .written()
        .unwrap();
    (writes, reads, log, thing)
}

async fn rename(writes: &Writes, from: &str, to: &str) {
    writes
        .rename_entity(
            &EntityId(from.into()),
            &EntityId(to.into()),
            None,
            day(),
            Override::none(),
            None,
        )
        .await
        .unwrap()
        .written()
        .unwrap();
}

/// A store whose State cannot be read: it lends nothing, as a declined read does.
struct Withheld;

impl FamilyLender for Withheld {
    fn lend(&self, _read: &mut dyn FnMut(FamilyView<'_>)) -> bool {
        false
    }
}

#[tokio::test]
async fn mentions_reader_resolves_from_state_without_listing_rows() {
    let (_, reads, _, entity) = fixture().await;
    let stored = stored_by(&reads, "see @thing:alpha")
        .await
        .expect("the State resolves the mention without old rows");
    assert_eq!(
        stored,
        format!("see {}{}", mention::MARK, entity.badge.unwrap())
    );
}

#[tokio::test]
async fn mentions_reader_memory_keeps_the_id_and_reads_the_current_name() {
    let (writes, reads, log, thing) = fixture().await;
    writes
        .set_prose(&thing.id, "see @thing:alpha", None)
        .await
        .unwrap();
    let raw = log.stored_scan(&thing.id);
    assert_eq!(
        raw.prose,
        format!("see {}{}", mention::MARK, thing.badge.unwrap())
    );
    rename(&writes, "thing:alpha", "thing:beta").await;
    let read = reads
        .scan_entity(&EntityId("thing:beta".into()))
        .unwrap()
        .unwrap();
    assert_eq!(read.prose, "see @thing:beta");
    // **A handle a rename gave up, typed afterwards, stays the words it was**, as the whole
    // roster keeps it: the name is no link, and a reader is told so. The current handle is the
    // link, and reads back as itself.
    let reply = writes
        .set_prose(&EntityId("thing:beta".into()), "see @thing:alpha", None)
        .await
        .unwrap();
    assert_eq!(reply, "see @thing:alpha (no such handle)");
    let reply = writes
        .set_prose(&EntityId("thing:beta".into()), "see @thing:beta", None)
        .await
        .unwrap();
    assert_eq!(reply, "see @thing:beta");
    assert_eq!(
        reads
            .scan_entity(&EntityId("thing:beta".into()))
            .unwrap()
            .unwrap()
            .prose,
        "see @thing:beta"
    );
}

#[tokio::test]
async fn mentions_reader_a_declined_state_never_falls_back_to_rows() {
    // The handle has one source of names, the State: a State that cannot be read leaves a write
    // and a read with an error and nothing to consult instead.
    let withheld = Reads::new(Arc::new(Withheld), Arc::new(|| Ok(())));
    assert!(stored_by(&withheld, "see @thing:alpha").await.is_err());
    assert!(served_by(&withheld, "see @thing:alpha").await.is_err());
}

#[tokio::test]
async fn mentions_reader_keeps_a_merged_collection_row_beside_its_survivor() {
    let (writes, reads, _, _) = fixture().await;
    for (id, parent, keys) in [
        ("topic:gamma", None, [("numbers_by", "number")]),
        ("topic:epsilon", None, [("numbers_by", "number")]),
        ("work:delta", Some("topic:epsilon"), [("number", "1")]),
    ] {
        writes
            .add_entity(NewEntity {
                parent: parent.map(|p| EntityId(p.into())),
                ..NewEntity::new(
                    EntityId(id.into()),
                    EntityId(id.into()).slug(),
                    "contract-fixture",
                )
            })
            .await
            .unwrap()
            .written()
            .unwrap();
        let mut fact = build_new_fact(EntityId(id.into()), "states its numbering", day());
        for (key, value) in keys {
            fact.sets.insert(key.into());
            fact.fields.insert(key.into(), value.into());
        }
        writes.capture(fact).await.unwrap().written().unwrap();
    }
    writes
        .merge(
            &EntityId("topic:gamma".into()),
            &EntityId("topic:epsilon".into()),
            Some("filed twice"),
            day(),
            &EntityId("bot:bart".into()),
            None,
        )
        .await
        .unwrap();
    let text = "@topic:gamma/1";
    assert_eq!(served_by(&reads, text).await.unwrap(), text);
    // **A number through a merged collection stays the text that was typed**: it is not
    // turned into the mark of the member.
    let stored = stored_by(&reads, text).await.unwrap();
    assert_eq!(stored, text);
    assert_eq!(served_by(&reads, &stored).await.unwrap(), text);
    let missing_text = "@topic:gamma/99";
    assert_eq!(served_by(&reads, missing_text).await.unwrap(), missing_text);
}

#[tokio::test]
async fn mentions_reader_numbered_hits_misses_and_former_collections_use_state() {
    let (writes, reads, _, _) = fixture().await;
    for (id, parent, keys) in [
        ("topic:gamma", None, [("numbers_by", "number")]),
        ("work:delta", Some("topic:gamma"), [("number", "2")]),
    ] {
        let entity = NewEntity {
            parent: parent.map(|p| EntityId(p.into())),
            ..NewEntity::new(
                EntityId(id.into()),
                EntityId(id.into()).slug(),
                "contract-fixture",
            )
        };
        writes.add_entity(entity).await.unwrap().written().unwrap();
        let mut fact = build_new_fact(EntityId(id.into()), "states its numbering", day());
        for (key, value) in keys {
            fact.sets.insert(key.into());
            fact.fields.insert(key.into(), value.into());
        }
        writes.capture(fact).await.unwrap().written().unwrap();
    }
    let stored = stored_by(&reads, "see @topic:gamma/2").await.unwrap();
    assert_eq!(served_by(&reads, &stored).await.unwrap(), "see @work:delta");
    rename(&writes, "topic:gamma", "topic:epsilon").await;
    let marker = |id: &str| EntityId(format!("{id}/#"));
    let (old_reads, new_reads, old_writes) = reads
        .at(|state| {
            (
                state.holds(&marker("topic:gamma")),
                state.holds(&marker("topic:epsilon")),
                Written(state).holds(&marker("topic:gamma")),
            )
        })
        .unwrap();
    // A number that names nobody is served under the name its collection wears now, so a read
    // knows the collection by the name it gave up too.
    assert!(old_reads);
    assert!(new_reads);
    assert!(old_writes);
    let refused = reads
        .at(|state| {
            mention::refusal_for_words(
                &state.kind_set(),
                "see @topic:gamma/99",
                None,
                &[],
                &Written(state),
            )
        })
        .unwrap();
    let Some(MemoryError::UnknownEntity { attempted, nearest }) = refused else {
        panic!("the whole numbered address is refused")
    };
    assert_eq!(attempted, "topic:gamma/99");
    assert!(
        nearest
            .iter()
            .any(|candidate| candidate.handle.0 == "topic:gamma/2")
    );
}
