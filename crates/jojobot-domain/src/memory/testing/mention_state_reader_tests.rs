use crate::log::claims::{Reads, Writes};
use crate::log::projection::{FamilyLender, FamilyView};
use crate::memory::testing::state_log::{StateLog, state_log};
use crate::memory::*;
use std::sync::Arc;

async fn roster_for_reads(reads: &Reads, texts: &[&str]) -> Result<mention::Roster, MemoryError> {
    reads.at(|state| mention::roster_from(state, texts, Wanted::default()))
}

async fn known_among_reads(reads: &Reads, texts: &[&str]) -> Result<Vec<Entity>, MemoryError> {
    reads.at(|state| mention::known_from(state, texts))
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
    let roster = roster_for_reads(&reads, &["see @thing:alpha"])
        .await
        .expect("the State resolves the mention without old rows");
    let stored = mention::resolved(&roster.kinds, "see @thing:alpha", &roster.known).unwrap();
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
        .await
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
            .await
            .unwrap()
            .unwrap()
            .prose,
        "see @thing:beta"
    );
}

#[tokio::test]
async fn mentions_reader_a_declined_state_never_falls_back_to_rows() {
    // The handle has one source of names, the State: a State that cannot be read leaves a roster
    // and a read of known names with an error and nothing to consult instead.
    let withheld = Reads::new(Arc::new(Withheld), Arc::new(|| Ok(())));
    assert!(
        roster_for_reads(&withheld, &["see @thing:alpha"])
            .await
            .is_err()
    );
    assert!(
        known_among_reads(&withheld, &["see @thing:alpha"])
            .await
            .is_err()
    );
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
        let mut fact = NewFact::about(EntityId(id.into()), "states its numbering", day());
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
    let known = known_among_reads(&reads, &[text]).await.unwrap();
    assert!(known.iter().any(|row| row.id.0 == "topic:gamma"));
    let kinds = kinds::KindSet::shipped();
    assert_eq!(mention::rendered(&kinds, text, &known), text);
    let roster = roster_for_reads(&reads, &[text]).await.unwrap();
    let stored = mention::resolved(&kinds, text, &roster.known).unwrap();
    let known = known_among_reads(&reads, &[&stored]).await.unwrap();
    // **A number through a merged collection stays the text that was typed**, as the whole
    // roster serves it: it is not turned into the mark of the member.
    assert_eq!(stored, text);
    assert_eq!(mention::rendered(&kinds, &stored, &known), text);
    let missing_text = "@topic:gamma/99";
    let known = known_among_reads(&reads, &[missing_text]).await.unwrap();
    assert_eq!(
        mention::rendered(&kinds, missing_text, &known),
        missing_text
    );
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
        let mut fact = NewFact::about(EntityId(id.into()), "states its numbering", day());
        for (key, value) in keys {
            fact.sets.insert(key.into());
            fact.fields.insert(key.into(), value.into());
        }
        writes.capture(fact).await.unwrap().written().unwrap();
    }
    let found = roster_for_reads(&reads, &["see @topic:gamma/2"])
        .await
        .unwrap();
    let stored = mention::resolved(&found.kinds, "see @topic:gamma/2", &found.known).unwrap();
    let read = known_among_reads(&reads, &[&stored]).await.unwrap();
    assert_eq!(
        mention::rendered(&found.kinds, &stored, &read),
        "see @work:delta"
    );
    rename(&writes, "topic:gamma", "topic:epsilon").await;
    let read = known_among_reads(&reads, &["see @topic:gamma/99"])
        .await
        .unwrap();
    assert!(!read.iter().any(|e| e.id.0 == "topic:gamma/#"));
    assert!(read.iter().any(|e| e.id.0 == "topic:epsilon/#"));
    let missing = roster_for_reads(&reads, &["see @topic:gamma/99"])
        .await
        .unwrap();
    assert!(missing.known.iter().any(|e| e.id.0 == "topic:gamma/#"));
    let MemoryError::UnknownEntity { attempted, nearest } =
        mention::refusal_for_words("see @topic:gamma/99", None, &missing).unwrap()
    else {
        panic!("the whole numbered address is refused")
    };
    assert_eq!(attempted, "topic:gamma/99");
    assert!(
        nearest
            .iter()
            .any(|candidate| candidate.handle.0 == "topic:gamma/2")
    );
}
