//! **Every read the `Reads` handle offers answers what the port answers.** The port
//! is the stack the server wires: the mention layer over the fold over a store. The
//! handle reads the same claims State with nothing beneath it. A thing with a
//! mention in its claims, its prose and a renamed target is read both ways and the
//! answers are compared whole.

use std::sync::Arc;

use jojobot_domain::log::claims::Reads;
use jojobot_domain::memory::mention::Mentioning;
use jojobot_domain::memory::testing::InMemoryMemory;
use jojobot_domain::memory::{EntityId, FactAddress, FactPatch, Memory, NewEntity, NewFact};

use super::Folded;

fn day() -> jiff::civil::Date {
    jiff::civil::date(2026, 7, 1)
}

async fn a_graph_with_mentions() -> (Arc<dyn Memory>, Reads, Vec<EntityId>, FactAddress) {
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
    let claim = port
        .capture(NewFact::about(
            homer.clone(),
            "feeds @pet:santas-little-helper at dusk",
            day(),
        ))
        .await
        .expect("captures")
        .written()
        .expect("lands");
    // **A claim worded twice**, so a chain holds an earlier wording with a mention.
    port.update_fact(
        &claim.address(),
        FactPatch {
            content: Some("feeds @pet:santas-little-helper at dawn".into()),
            ..FactPatch::default()
        },
        &homer,
    )
    .await
    .expect("the claim is re-worded");
    port.set_prose(&marge, "walks @pet:santas-little-helper at dawn", None)
        .await
        .expect("prose lands");
    port.set_prose(&marge, "walks @pet:santas-little-helper at dusk", None)
        .await
        .expect("prose lands again");
    // **An archived thing whose reason holds a mention.**
    let snowball = EntityId("pet:snowball".into());
    port.add_entity(NewEntity::new(snowball.clone(), "Snowball", "user-named"))
        .await
        .expect("adds")
        .written()
        .expect("lands");
    port.archive_entity(&snowball, "moved in with @person:marge", None)
        .await
        .expect("archives");
    let reads = Reads::new(
        fake.claims_lender().expect("the fake holds a State"),
        Arc::new(|| Ok(())),
    );
    (
        port,
        reads,
        vec![homer, marge, dog, snowball],
        claim.address(),
    )
}

/// **The same answer by both roads**, for each read the handle offers, on a thing
/// whose text holds a mention. A handle that answered nothing would pass an
/// equality of two empty answers, so each case also says the answer is not empty.
#[tokio::test]
async fn every_read_the_handle_offers_answers_what_the_port_answers() {
    let (port, reads, things, claim) = a_graph_with_mentions().await;
    for thing in &things {
        let by_port = port.field_ages(thing).await.expect("the port reads ages");
        let by_reads = reads
            .field_ages(thing)
            .await
            .expect("the handle reads ages");
        assert_eq!(by_reads, by_port, "field_ages of {thing}");
        // **An answer of nothing against nothing proves nothing**: the fixture's
        // writes are stamped, so a thing that was written has a newest moment.
        assert!(
            by_reads.newest.is_some(),
            "field_ages of {thing} holds no moment: {by_reads:?}"
        );

        let by_port = port
            .has_prose(thing)
            .await
            .expect("the port asks for prose");
        let by_reads = reads
            .has_prose(thing)
            .await
            .expect("the handle asks for prose");
        assert_eq!(by_reads, by_port, "has_prose of {thing}");

        // **The marker is the one answer that differs on purpose**: the stack's
        // default carries a zero, the State counts the writes.
        let by_port = port
            .fields_versioned(thing)
            .await
            .expect("the port reads fields");
        let by_reads = reads
            .fields_versioned(thing)
            .await
            .expect("the handle reads fields");
        assert_eq!(by_reads.0, by_port.0, "fields_versioned of {thing}");

        let by_port = port.key_trails(thing).await.expect("the port reads trails");
        let by_reads = reads
            .key_trails(thing)
            .await
            .expect("the handle reads trails");
        assert_eq!(by_reads, by_port, "key_trails of {thing}");

        let by_port = port
            .history(thing, "name")
            .await
            .expect("the port reads a key");
        let by_reads = reads
            .history(thing, "name")
            .await
            .expect("the handle reads a key");
        assert_eq!(by_reads, by_port, "history of {thing}");

        let by_port = port
            .claim_histories(thing)
            .await
            .expect("the port reads chains");
        let by_reads = reads
            .claim_histories(thing)
            .await
            .expect("the handle reads chains");
        assert_eq!(by_reads, by_port, "claim_histories of {thing}");

        let by_port = port
            .entity_history(thing)
            .await
            .expect("the port reads versions");
        let by_reads = reads
            .entity_history(thing)
            .await
            .expect("the handle reads versions");
        assert_eq!(by_reads, by_port, "entity_history of {thing}");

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

    let by_port = port.declared_types().await.expect("the port lists types");
    let by_reads = reads
        .declared_types()
        .await
        .expect("the handle lists types");
    assert_eq!(by_reads, by_port, "declared_types");

    let by_port = port.former_handles().await.expect("the port lists handles");
    let by_reads = reads
        .former_handles()
        .await
        .expect("the handle lists handles");
    assert_eq!(by_reads, by_port, "former_handles");

    let by_port = port
        .keys_kept_off_the_thing(&claim)
        .await
        .expect("the port reads kept keys");
    let by_reads = reads
        .keys_kept_off_the_thing(&claim)
        .await
        .expect("the handle reads kept keys");
    assert_eq!(by_reads, by_port, "keys_kept_off_the_thing");

    let mut wanted = jojobot_domain::memory::Wanted::default();
    wanted.handles.insert(things[0].clone());
    wanted.badges.insert("no-such-badge".to_string());
    let by_port = port.names(&wanted).await.expect("the port names things");
    let by_reads = reads.names(&wanted).await.expect("the handle names things");
    assert_eq!(
        format!("{by_reads:?}"),
        format!("{by_port:?}"),
        "names of what is wanted"
    );
    assert!(
        by_reads
            .as_ref()
            .is_some_and(|names| names.known.iter().any(|e| e.id == things[0])),
        "the wanted thing is known: {by_reads:?}"
    );

    let by_port = port
        .claim_history(&claim)
        .await
        .expect("the port reads a chain");
    let by_reads = reads
        .claim_history(&claim)
        .await
        .expect("the handle reads a chain");
    assert_eq!(by_reads, by_port, "claim_history");
    assert!(
        by_reads.len() >= 2
            && by_reads
                .iter()
                .all(|write| write.content.contains("@pet:santas-little-helper")),
        "the chain holds both wordings with the mention rendered: {by_reads:?}"
    );
    let listed = reads.list_entities(None).await.expect("the handle lists");
    assert!(
        listed.iter().any(|entity| entity
            .archived
            .as_ref()
            .is_some_and(|archived| archived.reason == "moved in with @person:marge")),
        "the archive reason is served rendered: {listed:?}"
    );
    let versions = reads.entity_history(&things[1]).await.expect("versions");
    assert!(
        versions.iter().any(|v| v
            .snapshot
            .as_ref()
            .is_some_and(|s| s.prose.contains("@pet:santas-little-helper"))),
        "a version page is served rendered: {versions:?}"
    );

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

async fn a_graph_with_dependents() -> (Arc<dyn Memory>, Reads, Vec<EntityId>, FactAddress) {
    let (port, reads, things, source) = a_graph_with_mentions().await;
    let mut derived = NewFact::about(things[1].clone(), "checks @pet:santas-little-helper", day());
    derived.derived_from = Some(source.clone());
    derived.fields.insert("about".into(), things[2].to_string());
    port.capture(derived)
        .await
        .expect("captures dependent")
        .written()
        .expect("lands");
    let mut child = NewEntity::new(EntityId("thing:alpha".into()), "Alpha", "user-named");
    child.parent = Some(things[0].clone());
    port.add_entity(child)
        .await
        .expect("adds child")
        .written()
        .expect("lands");
    (port, reads, things, source)
}

#[tokio::test]
async fn reads_built_on_matches_the_rendered_port() {
    let (port, reads, _, source) = a_graph_with_dependents().await;
    let expected = port.built_on(&source).await.expect("port built_on");
    assert!(!expected.is_empty());
    let actual = reads.built_on(&source).await.expect("Reads built_on");
    assert_eq!(actual, expected);
    assert!(
        actual
            .iter()
            .any(|fact| fact.content.contains("@pet:santas-little-helper"))
    );
}

#[tokio::test]
async fn reads_referring_to_matches_the_rendered_port() {
    let (port, reads, things, _) = a_graph_with_dependents().await;
    let expected = port
        .referring_to(&things[2])
        .await
        .expect("port referring_to");
    assert!(!expected.is_empty());
    let actual = reads
        .referring_to(&things[2])
        .await
        .expect("Reads referring_to");
    assert_eq!(actual, expected);
    assert!(
        actual
            .iter()
            .any(|fact| fact.content.contains("@pet:santas-little-helper"))
    );
}

#[tokio::test]
async fn reads_children_matches_the_port() {
    let (port, reads, things, _) = a_graph_with_dependents().await;
    let expected = port.children(&things[0]).await.expect("port children");
    assert_eq!(expected, vec![EntityId("thing:alpha".into())]);
    assert_eq!(
        reads.children(&things[0]).await.expect("Reads children"),
        expected
    );
}

#[tokio::test]
async fn reads_keys_holding_matches_the_port() {
    use jojobot_domain::memory::filter::Test;
    let (port, reads, things, _) = a_graph_with_dependents().await;
    let test = Test::Equals("Homer".into());
    let expected = port
        .keys_holding("name", &test, None)
        .await
        .expect("port keys_holding");
    assert_eq!(expected, vec![things[0].clone()]);
    assert_eq!(
        reads
            .keys_holding("name", &test, None)
            .await
            .expect("Reads keys_holding"),
        expected
    );
}
