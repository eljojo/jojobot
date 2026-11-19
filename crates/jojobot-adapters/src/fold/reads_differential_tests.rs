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
    use jojobot_domain::memory::types::{DeclaredType, Field, ValueType};
    port.declare_type(
        DeclaredType::new(
            "alpha",
            vec![
                Field::new("rating", ValueType::Number),
                Field::new("selector", ValueType::Expression),
            ],
        ),
        None,
    )
    .await
    .expect("declares fields");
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
        .capture(NewFact {
            details: Some("checks @pet:santas-little-helper".into()),
            fields: [
                ("selector".into(), "owner = pet:santas-little-helper".into()),
                ("purpose".into(), "fixture".into()),
            ]
            .into_iter()
            .collect(),
            sets: ["selector".into()].into_iter().collect(),
            ..NewFact::about(
                homer.clone(),
                "feeds @pet:santas-little-helper at dusk",
                day(),
            )
        })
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

    let old = EntityId("thing:alpha".into());
    port.add_entity(NewEntity::new(old.clone(), "Alpha", "user-named"))
        .await
        .expect("adds rename source")
        .written()
        .expect("lands");
    let renamed = EntityId("thing:beta".into());
    port.rename_entity(
        &old,
        &renamed,
        None,
        day(),
        jojobot_domain::memory::Override::none(),
        None,
    )
    .await
    .expect("renames")
    .written()
    .expect("lands");
    let by_port = port.former_handles().await.expect("the port lists handles");
    assert!(!by_port.is_empty());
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
    assert_eq!(by_port, ["purpose".to_string()].into_iter().collect());
    assert_eq!(by_reads, by_port, "keys_kept_off_the_thing");
    let missing = FactAddress {
        home: claim.home.clone(),
        local: jojobot_domain::memory::FactId("f999999".into()),
    };
    assert!(matches!(
        reads.keys_kept_off_the_thing(&missing).await,
        Err(jojobot_domain::memory::MemoryError::UnknownFact { .. })
    ));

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
    let mut selection = NewFact::about(things[0].clone(), "holds a selection", day());
    selection.fields.insert("rating".into(), "7".into());
    selection.sets.insert("rating".into());
    port.capture(selection)
        .await
        .expect("captures selection")
        .written()
        .expect("lands");
    let test = Test::Equals("7".into());
    let expected = port
        .keys_holding("rating", &test, None)
        .await
        .expect("port keys_holding");
    assert_eq!(expected, vec![things[0].clone()]);
    assert_eq!(
        reads
            .keys_holding("rating", &test, None)
            .await
            .expect("Reads keys_holding"),
        expected
    );
}

#[tokio::test]
async fn reads_backing_matches_the_rendered_port() {
    let (port, reads, things, _) = a_graph_with_mentions().await;
    let mut claim = NewFact::about(things[0].clone(), "keeps a rating", day());
    claim.fields.insert("rating".into(), "7".into());
    claim.sets.insert("rating".into());
    claim.details = Some("checks @pet:santas-little-helper".into());
    port.capture(claim)
        .await
        .expect("captures rating")
        .written()
        .expect("lands");
    let expected = port.backing(&things[0]).await.expect("port backing");
    assert!(
        expected
            .get("rating")
            .and_then(|held| held.note.as_deref())
            .is_some_and(|note| note.contains("@pet:santas-little-helper"))
    );
    assert_eq!(
        reads.backing(&things[0]).await.expect("Reads backing"),
        expected
    );
}

#[tokio::test]
async fn reads_ordered_first_k_matches_the_port() {
    use jojobot_domain::memory::{filter::Direction, types::ValueType};
    let (port, reads, things, _) = a_graph_with_mentions().await;
    let mut claim = NewFact::about(things[0].clone(), "keeps a rating", day());
    claim.fields.insert("rating".into(), "7".into());
    claim.sets.insert("rating".into());
    port.capture(claim)
        .await
        .expect("captures rating")
        .written()
        .expect("lands");
    let expected = port
        .ordered_first_k(
            "rating",
            ValueType::Number,
            Direction::Ascending,
            None,
            None,
            1,
        )
        .await
        .expect("port order");
    assert_eq!(expected.head, vec![(things[0].clone(), "7".into())]);
    assert_eq!(
        reads
            .ordered_first_k(
                "rating",
                ValueType::Number,
                Direction::Ascending,
                None,
                None,
                1
            )
            .await
            .expect("Reads order"),
        expected
    );
}

#[tokio::test]
async fn reads_thought_writers_matches_the_port() {
    use jojobot_domain::memory::{Edge, EdgeShape};
    let (port, reads, _, _) = a_graph_with_mentions().await;
    let bot = EntityId("bot:contract-order-lease-bot".into());
    let thread = EntityId("thread:contract-order-ceiling".into());
    for (id, name) in [(&bot, "Beta"), (&thread, "Gamma")] {
        port.add_entity(NewEntity::new(id.clone(), name, "user-named"))
            .await
            .expect("adds")
            .written()
            .expect("lands");
    }
    let mut thought = NewFact::about(bot.clone(), "follow the thread", day());
    thought.edge = Some(Edge::new(EdgeShape::Connection, thread.clone()));
    port.capture(thought)
        .await
        .expect("captures thought")
        .written()
        .expect("lands");
    let expected = port.thought_writers(&thread).await.expect("port writers");
    assert_eq!(expected, vec![bot]);
    assert_eq!(
        reads.thought_writers(&thread).await.expect("Reads writers"),
        expected
    );
}

#[tokio::test]
async fn reads_numbering_matches_the_port_with_a_taken_back_number() {
    let (port, reads, things, _) = a_graph_with_dependents().await;
    let root = &things[0];
    let child = EntityId("thing:alpha".into());
    let mut founding = NewFact::about(root.clone(), "numbers the collection", day());
    founding.fields.insert("numbers_by".into(), "rank".into());
    founding.sets.insert("numbers_by".into());
    port.capture(founding)
        .await
        .expect("founds")
        .written()
        .expect("lands");
    let mut first = NewFact::about(child.clone(), "holds the first number", day());
    first.fields.insert("rank".into(), "7".into());
    first.sets.insert("rank".into());
    let first = port
        .capture(first)
        .await
        .expect("numbers")
        .written()
        .expect("lands");
    port.retract(&first.address(), None, day(), root, None)
        .await
        .expect("takes back number");
    let mut second = NewFact::about(child.clone(), "holds another number", day());
    second.fields.insert("rank".into(), "3".into());
    second.sets.insert("rank".into());
    port.capture(second)
        .await
        .expect("numbers again")
        .written()
        .expect("lands");
    let expected = port.numbering_of(root).await.expect("port numbering");
    assert_eq!(expected.as_ref().map(|scope| scope.next_number), Some(8));
    assert_eq!(
        reads.numbering_of(root).await.expect("Reads numbering"),
        expected
    );
    let all = port.list_entities(None).await.expect("lists");
    let expected = port.numbered_scope(root, &all).await.expect("port scope");
    assert!(expected.as_ref().is_some_and(|scope| {
        scope
            .members
            .iter()
            .any(|member| member.retired.contains(&7))
    }));
    assert_eq!(
        reads.numbered_scope(root, &all).await.expect("Reads scope"),
        expected
    );
    let asked = EntityId(format!("{root}/99"));
    let expected = port.numbers_held(&asked).await.expect("port numbers");
    assert_eq!(expected.len(), 1);
    assert_eq!(
        reads.numbers_held(&asked).await.expect("Reads numbers"),
        expected
    );
    let expected = port.former_handles().await.expect("port formers");
    assert!(
        expected
            .iter()
            .any(|former| former.former == EntityId(format!("{root}/3")))
    );
    assert_eq!(
        reads.former_handles().await.expect("Reads formers"),
        expected
    );
}

#[tokio::test]
async fn reads_scan_matches_the_rendered_port() {
    let (port, reads, _, _) = a_graph_with_mentions().await;
    let expected = port.scan().await.expect("port corpus");
    assert!(!expected.is_empty());
    let actual = reads.scan().await.expect("Reads corpus");
    assert_eq!(actual, expected);
    assert!(
        actual
            .iter()
            .any(|doc| doc.prose.contains("@pet:santas-little-helper"))
    );
}

#[tokio::test]
async fn reads_merge_metadata_and_moved_dependencies_match_the_port() {
    let (port, reads, things, _) = a_graph_with_dependents().await;
    let moved_source = port
        .recall(&things[1])
        .await
        .expect("recalls source")
        .into_iter()
        .find(|fact| fact.derived_from.is_some())
        .expect("dependent exists")
        .address();
    let mut dependent = NewFact::about(
        EntityId("thing:alpha".into()),
        "follows @pet:santas-little-helper",
        day(),
    );
    dependent.derived_from = Some(moved_source.clone());
    port.capture(dependent)
        .await
        .expect("captures dependency")
        .written()
        .expect("lands");
    port.merge(&things[1], &things[0], None, day(), &things[0], None)
        .await
        .expect("merges");
    let expected = port.merge_events(None).await.expect("port merges");
    assert!(!expected.is_empty());
    assert_eq!(
        reads.merge_events(None).await.expect("Reads merges"),
        expected
    );
    assert_eq!(
        reads
            .merge_events(Some(&things[1]))
            .await
            .expect("Reads named merges"),
        port.merge_events(Some(&things[1]))
            .await
            .expect("port named merges")
    );
    let expected = port
        .moved_address(&moved_source)
        .await
        .expect("port moved address");
    assert!(expected.is_some());
    assert_eq!(
        reads
            .moved_address(&moved_source)
            .await
            .expect("Reads moved address"),
        expected
    );
    let expected = port
        .built_on(&moved_source)
        .await
        .expect("port moved dependencies");
    assert!(!expected.is_empty());
    assert_eq!(
        reads
            .built_on(&moved_source)
            .await
            .expect("Reads moved dependencies"),
        expected
    );
    assert_eq!(
        reads
            .unmapped_claims(&things[0])
            .await
            .expect("Reads unmapped claims"),
        port.unmapped_claims(&things[0])
            .await
            .expect("port unmapped claims")
    );
}

#[tokio::test]
async fn reads_missing_pages_and_composed_prose_match_the_port() {
    let (port, reads, things, _) = a_graph_with_mentions().await;
    let missing = EntityId("person:nelson".into());
    assert_eq!(
        reads
            .scan_entity(&missing)
            .await
            .expect("Reads missing scan"),
        port.scan_entity(&missing).await.expect("port missing scan")
    );
    assert_eq!(
        reads
            .has_prose(&missing)
            .await
            .expect("Reads missing prose"),
        port.has_prose(&missing).await.expect("port missing prose")
    );
    let own = "  a replacement page  ";
    assert_eq!(
        reads
            .composed_prose(&things[0], own)
            .await
            .expect("Reads composed prose"),
        port.composed_prose(&things[0], own)
            .await
            .expect("port composed prose")
    );
    assert_eq!(
        reads.image_field(&things[0], "name"),
        port.image_field(&things[0], "name")
    );
    assert_eq!(reads.read_width(), port.read_width());
    assert!(reads.claims_lender().is_some());
    let expected = port
        .declared_types_shared()
        .await
        .expect("port shared declarations");
    assert_eq!(
        reads
            .declared_types_shared()
            .await
            .expect("Reads shared declarations"),
        expected
    );
}

#[tokio::test]
async fn no_read_serves_a_badge_and_every_one_serves_the_handle() {
    use jojobot_domain::memory::{Override, mention::MARK};
    let (port, reads, things, source) = a_graph_with_dependents().await;
    let now = EntityId("pet:brian".into());
    port.rename_entity(&things[2], &now, None, day(), Override::none(), None)
        .await
        .expect("renames target")
        .written()
        .expect("lands");
    let check = |door: &str, texts: Vec<String>| {
        assert!(!texts.is_empty(), "{door} returned no text");
        for text in texts {
            assert!(!text.contains(MARK), "{door} served a badge: {text}");
            assert!(
                text.contains("pet:brian"),
                "{door} missed the current handle: {text}"
            );
        }
    };
    check(
        "recall",
        reads
            .recall(&things[0])
            .await
            .expect("recall")
            .into_iter()
            .flat_map(|fact| std::iter::once(fact.content).chain(fact.details))
            .collect(),
    );
    check(
        "claim_history",
        reads
            .claim_history(&source)
            .await
            .expect("chain")
            .into_iter()
            .flat_map(|write| std::iter::once(write.content).chain(write.details))
            .collect(),
    );
    check(
        "claim_histories",
        reads
            .claim_histories(&things[0])
            .await
            .expect("chains")
            .into_values()
            .flatten()
            .flat_map(|write| std::iter::once(write.content).chain(write.details))
            .collect(),
    );
    check(
        "history",
        reads
            .history(&things[0], "selector")
            .await
            .expect("history")
            .into_iter()
            .filter_map(|write| write.note)
            .collect(),
    );
    check(
        "key_trails",
        reads
            .key_trails(&things[0])
            .await
            .expect("trails")
            .history
            .into_values()
            .flatten()
            .filter_map(|write| write.note)
            .collect(),
    );
    check(
        "backing",
        reads
            .backing(&things[0])
            .await
            .expect("backing")
            .into_values()
            .filter_map(|held| held.note)
            .collect(),
    );
    check(
        "fields",
        vec![reads.fields(&things[0]).await.expect("fields")["selector"].clone()],
    );
    check(
        "fields_versioned",
        vec![
            reads
                .fields_versioned(&things[0])
                .await
                .expect("versioned fields")
                .0["selector"]
                .clone(),
        ],
    );
    check(
        "scan_entity",
        vec![
            reads
                .scan_entity(&things[1])
                .await
                .expect("scan")
                .expect("document")
                .prose,
        ],
    );
    check(
        "scan",
        reads
            .scan()
            .await
            .expect("corpus")
            .into_iter()
            .map(|doc| doc.prose)
            .filter(|prose| !prose.is_empty())
            .collect(),
    );
    check(
        "entity_history",
        reads
            .entity_history(&things[1])
            .await
            .expect("versions")
            .into_iter()
            .filter_map(|version| version.snapshot.map(|snapshot| snapshot.prose))
            .filter(|prose| !prose.is_empty())
            .collect(),
    );
    check(
        "built_on",
        reads
            .built_on(&source)
            .await
            .expect("derived")
            .into_iter()
            .map(|fact| fact.content)
            .collect(),
    );
    check(
        "referring_to",
        reads
            .referring_to(&now)
            .await
            .expect("referring")
            .into_iter()
            .map(|fact| fact.content)
            .collect(),
    );
    let listed = reads.list_entities(None).await.expect("listing");
    assert!(
        listed
            .iter()
            .filter_map(|entity| entity.archived.as_ref())
            .all(|archived| !archived.reason.contains(MARK))
    );
}
