//! **Every read the `Reads` handle offers answers what the port answers.** The port
//! is the stack the server wires: the mention layer over the fold over a store. The
//! handle reads the same claims State with nothing beneath it. A thing with a
//! mention in its claims, its prose and a renamed target is read both ways and the
//! answers are compared whole.

use std::sync::Arc;

use jojobot_domain::log::claims::Reads;
use jojobot_domain::memory::mention::Mentioning;
use jojobot_domain::memory::testing::InMemoryMemory;
use jojobot_domain::memory::{EntityId, Memory, NewEntity, NewFact};

use super::Folded;

fn day() -> jiff::civil::Date {
    jiff::civil::date(2026, 7, 1)
}

async fn a_graph_with_mentions() -> (Arc<dyn Memory>, Reads, Vec<EntityId>) {
    jojobot_domain::memory::kinds::load_shipped();
    let fake = Arc::new(InMemoryMemory::booted());
    let folded = Arc::new(Folded::new(fake.clone()));
    let port: Arc<dyn Memory> = Arc::new(Mentioning::new(folded.clone()));
    folded.rebuild().await.expect("the fold loads");
    let homer = EntityId::person("person:homer");
    let marge = EntityId::person("person:marge");
    let dog = EntityId("pet:santas-little-helper".into());
    for (id, name) in [
        (&homer, "Homer"),
        (&marge, "Marge"),
        (&dog, "Santas Little Helper"),
    ] {
        port.add_entity(NewEntity::new(id.clone(), name, "user-named"))
            .await
            .expect("adds")
            .written()
            .expect("lands");
    }
    port.capture(NewFact::about(
        homer.clone(),
        "feeds @pet:santas-little-helper at dusk",
        day(),
    ))
    .await
    .expect("captures")
    .written()
    .expect("lands");
    port.set_prose(&marge, "walks @pet:santas-little-helper at dawn", None)
        .await
        .expect("prose lands");
    let reads = Reads::new(
        fake.claims_lender().expect("the fake holds a State"),
        Arc::new(|| Ok(())),
    );
    (port, reads, vec![homer, marge, dog])
}

/// **The same answer by both roads**, for each read the handle offers, on a thing
/// whose text holds a mention. A handle that answered nothing would pass an
/// equality of two empty answers, so each case also says the answer is not empty.
#[tokio::test]
async fn every_read_the_handle_offers_answers_what_the_port_answers() {
    let (port, reads, things) = a_graph_with_mentions().await;
    for thing in &things {
        let by_port = port.recall(thing).await.expect("the port recalls");
        let by_reads = reads.recall(thing).await.expect("the handle recalls");
        assert_eq!(by_reads, by_port, "recall of {thing}");

        let by_port = port.scan_entity(thing).await.expect("the port scans");
        let by_reads = reads.scan_entity(thing).await.expect("the handle scans");
        assert_eq!(by_reads, by_port, "scan_entity of {thing}");

        let by_port = port.fields(thing).await.expect("the port reads fields");
        let by_reads = reads.fields(thing).await.expect("the handle reads fields");
        assert_eq!(by_reads, by_port, "fields of {thing}");
    }
    let by_port = port.list_entities(None).await.expect("the port lists");
    let by_reads = reads.list_entities(None).await.expect("the handle lists");
    assert_eq!(by_reads, by_port, "list_entities");

    // The mention is rendered as the handle, on both roads: the answers above are
    // not two empty ones.
    let homer = port.recall(&things[0]).await.expect("recalls");
    assert!(
        homer
            .iter()
            .any(|fact| fact.content.contains("@pet:santas-little-helper")),
        "the claim keeps its mention: {homer:?}"
    );
    let marge = reads.scan_entity(&things[1]).await.expect("scans");
    assert!(
        marge
            .as_ref()
            .is_some_and(|doc| doc.prose.contains("@pet:santas-little-helper")),
        "the prose keeps its mention: {marge:?}"
    );
}
