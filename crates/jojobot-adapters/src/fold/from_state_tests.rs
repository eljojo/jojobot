//! **A thing's document read from the claims State is the document the store's
//! own reads give.** A store written through the port in the shapes that move a
//! document (a rewritten claim, a link, a merge, a rename, an archive) is
//! imported, replayed into a State, and every thing is read both ways.

use jiff::civil::date;
use jojobot_domain::log::ObjectId;
use jojobot_domain::log::claims::{State, import};
use jojobot_domain::memory::{
    Edge, EdgeShape, EntityId, FactAddress, FactPatch, Guarded, Memory, NewEntity, NewFact,
    Override, Provenance, guard,
};

/// A thing's scan and what it holds, as the store reads them and as the State
/// builds them.
struct Document {
    scan: jojobot_domain::memory::search::DocScan,
    fields: std::collections::BTreeMap<String, String>,
}
use crate::dolt::Dolt;
use crate::dolt::memory::DoltMemory;
use crate::dolt::migrate;
use crate::testing::{Scratch, free_port, migrated_database};

async fn thing(memory: &dyn Memory, handle: &str, name: &str) -> EntityId {
    let id = EntityId(handle.to_string());
    let new = NewEntity::new(id.clone(), name, "fixture");
    match memory.add_entity(new.clone()).await.expect("add") {
        Guarded::Blocked {
            attempted,
            candidates,
        } => {
            memory
                .add_entity(NewEntity {
                    override_token: Some(guard::override_token(&attempted, &candidates)),
                    override_reason: Some("a fixture of the same family".into()),
                    ..new
                })
                .await
                .expect("add again")
                .written()
                .expect("not blocked twice");
        }
        other => {
            other.written().expect("written");
        }
    }
    id
}

async fn say(
    memory: &dyn Memory,
    about: &EntityId,
    what: &str,
    fields: &[(&str, &str)],
    day: i8,
) -> FactAddress {
    let mut fact = NewFact::about(about.clone(), what, date(2026, 9, day));
    fact.provenance = Provenance::Inference;
    fact.fields = fields
        .iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect();
    fact.sets = fact.fields.keys().cloned().collect();
    memory
        .capture(fact)
        .await
        .expect("capture")
        .written()
        .expect("not blocked")
        .address()
}

/// **Everything the State can answer today equals the store's answer**: the
/// document of every thing that no merge moved a claim into, the listing, the
/// former handles, who points at each thing and what stands on each claim.
#[tokio::test]
async fn a_document_read_from_the_state_is_the_document_the_store_reads() {
    compare(false).await;
}

/// **The merge survivor's document, and the merge events, equal the store's.**
#[tokio::test]
async fn a_merge_survivors_document_read_from_the_state_is_the_document_the_store_reads() {
    compare(true).await;
}

/// The store is written through the port, imported and replayed; then the things
/// of one kind are compared: the merge survivor with `merged`, every other thing
/// without.
async fn compare(merged: bool) {
    let scratch = Scratch::new("fold-from-state");
    let mut server = Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store comes up");
    let pool = migrated_database(&server, "fromstate")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    // The edits are decided over the State a writer holds, so the writes pass through
    // a writer and the reads below ask the store under it.
    let begun = crate::testing::TestStore::open(&pool).await;
    let store = (*begun.store).clone();
    let memory = begun.into_folded();

    let homer = thing(&memory, "person:homer", "Homer").await;
    let marge = thing(&memory, "person:marge", "Marge").await;
    let bart = thing(&memory, "person:bart", "Bart").await;
    let lisa = thing(&memory, "person:lisa", "Lisa").await;
    let nelson = thing(&memory, "person:nelson", "Nelson").await;
    let krusty = thing(&memory, "person:krusty", "Krusty").await;

    let eats = say(&memory, &homer, "eats donuts", &[("mood", "happy")], 1).await;
    say(
        &memory,
        &homer,
        "is married",
        &[("spouse", "person:marge")],
        2,
    )
    .await;
    let keeps = say(&memory, &marge, "keeps the house", &[("hair", "blue")], 1).await;
    memory
        .update_fact(
            &keeps,
            FactPatch {
                content: Some("keeps the house tidy".into()),
                provenance: Some(Provenance::Inference),
                ..Default::default()
            },
            &EntityId("bot:sigma".into()),
        )
        .await
        .expect("the claim is rewritten")
        .written()
        .expect("not blocked");
    let mut fact = NewFact::about(marge.clone(), "is married to Homer", date(2026, 9, 3));
    fact.provenance = Provenance::Testimony;
    fact.edge = Some(Edge::new(EdgeShape::Connection, homer.clone()));
    fact.derived_from = Some(eats);
    fact.refs = vec![homer.clone()];
    memory
        .capture(fact)
        .await
        .expect("capture")
        .written()
        .expect("not blocked");
    say(&memory, &bart, "skates", &[("mood", "mischievous")], 1).await;
    say(
        &memory,
        &lisa,
        "plays the saxophone",
        &[("instrument", "saxophone")],
        1,
    )
    .await;
    say(&memory, &krusty, "hosts a show", &[], 1).await;
    // **Ten claims on one thing**, so the labels run past f9 and a listing by the
    // text of the label (f10 before f2) differs from one by its number.
    for count in 3..=12 {
        say(&memory, &homer, &format!("remark {count}"), &[], 4).await;
    }
    memory
        .merge(
            &bart,
            &lisa,
            Some("filed twice"),
            date(2026, 9, 3),
            &EntityId("bot:sigma".into()),
            Some("run-a"),
        )
        .await
        .expect("the fold lands");
    // **A moved claim is edited at the address the merge serves it at**, so the
    // store holds a write of it filed under the survivor and the label the merge
    // gave it, after the merge.
    let served_at = memory
        .merge_events(Some(&lisa))
        .await
        .expect("the merge is read")
        .pop()
        .expect("the merge is there")
        .claims
        .first()
        .expect("the merge moved a claim")
        .1
        .clone();
    memory
        .update_fact(
            &FactAddress::new(lisa.clone(), served_at),
            FactPatch {
                fields: [("mood".to_string(), "wary".to_string())]
                    .into_iter()
                    .collect(),
                sets: ["mood".to_string()].into_iter().collect(),
                ..Default::default()
            },
            &EntityId("bot:sigma".into()),
        )
        .await
        .expect("the moved claim is edited")
        .written()
        .expect("not blocked");
    let renamed = EntityId("person:ralph".into());
    let rename = |token: Option<String>| {
        let (memory, nelson, renamed) = (&memory, &nelson, &renamed);
        async move {
            memory
                .rename_entity(
                    nelson,
                    renamed,
                    None,
                    date(2026, 9, 4),
                    Override::new(
                        token.as_deref(),
                        token.as_ref().map(|_| "a fixture of one family"),
                    ),
                    None,
                )
                .await
                .expect("the rename answers")
        }
    };
    if let Guarded::Blocked {
        attempted,
        candidates,
    } = rename(None).await
    {
        rename(Some(guard::override_token(&attempted, &candidates)))
            .await
            .written()
            .expect("the rename lands");
    }
    memory
        .archive_entity(&krusty, "off the air", None)
        .await
        .expect("the archive lands");

    // Every write above went through the writer; the checks read the store itself.
    let memory = store;
    let read = memory.import_rows().await.expect("the reader reads");
    assert!(read.findings.is_empty(), "{:?}", read.findings);
    let events = import::import(&read.rows).expect("the rows map");
    let state = State::replay(events.iter());
    let declared = memory.declared_types().await.expect("the types");

    let listed = memory.list_entities(None).await.expect("the listing");
    assert!(listed.len() >= 5, "the fixture lists its things");
    let mut differences: Vec<String> = Vec::new();
    for entity in listed
        .iter()
        .filter(|e| e.merged_into.is_none() && (e.id.0 == "person:lisa") == merged)
    {
        let handle = &entity.id;
        let stored = Document {
            scan: memory
                .scan_entity(handle)
                .await
                .expect("the store reads")
                .expect("the store holds the thing"),
            fields: memory
                .fields(handle)
                .await
                .expect("the store reads the fields"),
        };
        let object = ObjectId(stored.scan.doc_id.clone());
        let held_list = state.declared_types_shared();
        let mut differ = |part: &str, same: bool, held: String, stored: String| {
            if !same {
                differences.push(format!(
                    "{handle}: {part}\n  state:  {held}\n  stored: {stored}"
                ));
            }
        };
        let scanned = state
            .document_scan(&ObjectId(stored.scan.doc_id.clone()), &declared)
            .unwrap_or_else(|| panic!("{handle}: the State serves a scan"));
        let theirs = &stored.scan;
        differ(
            "scan entity",
            scanned.entity == theirs.entity,
            format!("{:?}", scanned.entity),
            format!("{:?}", theirs.entity),
        );
        differ(
            "scan facts",
            scanned.facts == theirs.facts,
            format!("{:#?}", scanned.facts),
            format!("{:#?}", theirs.facts),
        );
        differ(
            "scan unmapped",
            scanned.unmapped == theirs.unmapped,
            format!("{:?}", scanned.unmapped),
            format!("{:?}", theirs.unmapped),
        );
        differ(
            "scan the rest",
            (
                &scanned.doc_id,
                &scanned.title,
                &scanned.prose,
                &scanned.fields,
                &scanned.field_links,
                &scanned.owner,
            ) == (
                &theirs.doc_id,
                &theirs.title,
                &theirs.prose,
                &theirs.fields,
                &theirs.field_links,
                &theirs.owner,
            ),
            format!(
                "{:?}",
                (
                    &scanned.doc_id,
                    &scanned.title,
                    &scanned.prose,
                    &scanned.fields,
                    &scanned.field_links
                )
            ),
            format!(
                "{:?}",
                (
                    &theirs.doc_id,
                    &theirs.title,
                    &theirs.prose,
                    &theirs.fields,
                    &theirs.field_links
                )
            ),
        );
        let held_fields = state.fields_served(&object, &declared);
        differ(
            "fields",
            held_fields == stored.fields,
            format!("{:?}", held_fields),
            format!("{:?}", stored.fields),
        );
        // What the store answers of the thing's other parts, read once; the State's
        // parts are held to these.
        let stored_ages = memory.field_ages(handle).await.expect("the store's ages");
        let stored_histories = memory
            .claim_histories(handle)
            .await
            .expect("the store's histories");
        let stored_trails = memory.key_trails(handle).await.expect("the store's trails");
        let stored_versions = memory.entity_history(handle).await.ok();
        let mut stored_unmapped = std::collections::HashMap::new();
        for claim in &stored.scan.unmapped {
            if let Ok(chain) = memory.claim_history(&claim.address).await {
                stored_unmapped.insert(claim.address.clone(), chain);
            }
        }
        let held_ages = state.field_ages_of(&object, &held_list);
        differ(
            "ages",
            held_ages == stored_ages,
            format!("{:?}", held_ages),
            format!("{:?}", stored_ages),
        );
        let held_histories = state.claim_chains_of(&object);
        differ(
            "histories",
            held_histories == stored_histories,
            format!("{:?}", held_histories),
            format!("{:?}", stored_histories),
        );
        let held_backing = state.backing(&object, &declared);
        differ(
            "backing",
            held_backing == memory.backing(handle).await.expect("the store's backing"),
            format!("{:?}", held_backing),
            format!(
                "{:?}",
                memory.backing(handle).await.expect("the store's backing")
            ),
        );
        let held_trails = state.key_trails_served(&object);
        differ(
            "trails",
            held_trails == stored_trails,
            format!("{:?}", held_trails),
            format!("{:?}", stored_trails),
        );
        let held_versions = state.entity_versions_of(&object);
        differ(
            "entity versions",
            Some(&held_versions) == stored_versions.as_ref(),
            format!("{:?}", held_versions),
            format!("{:?}", stored_versions),
        );
        let assembled = Document {
            scan: state
                .document_scan(&object, &declared)
                .unwrap_or_else(|| panic!("{handle}: the State assembles a document")),
            fields: state
                .scan(&object, &declared)
                .unwrap_or_else(|| panic!("{handle}: the State scans the thing"))
                .fields,
        };
        let held_unmapped = state.unmapped_chains_of(&object);
        differ(
            "unmapped histories",
            held_unmapped == stored_unmapped,
            format!("{:?}", held_unmapped),
            format!("{:?}", stored_unmapped),
        );
        differ(
            "assembled scan and fields",
            (&assembled.scan, &assembled.fields) == (&stored.scan, &stored.fields),
            format!("{:?}", assembled.fields),
            format!("{:?}", stored.fields),
        );
    }
    if merged {
        // A merge the State decides holds its claims' moves in the log, and a
        // row-seeded merge holds them in the row: the pairs are compared, not the moves.
        let without_moves = |mut events: Vec<jojobot_domain::memory::MergeEvent>| {
            events.iter_mut().for_each(|event| event.claims.clear());
            events
        };
        let stored_merges = without_moves(memory.merge_events(None).await.expect("the merges"));
        let held_merges = without_moves(state.merge_events(None));
        if held_merges != stored_merges {
            differences.push(format!(
                "merge events\n  state:  {held_merges:?}\n  stored: {stored_merges:?}"
            ));
        }
    }
    if !merged {
        compare_the_whole_store(&memory, &state, &mut differences).await;
    }
    assert!(differences.is_empty(), "{}", differences.join("\n"));
    server.stop().await;
}

/// The answers that are about the whole store and not about one thing.
async fn compare_the_whole_store(
    memory: &DoltMemory,
    state: &State,
    differences: &mut Vec<String>,
) {
    let stored_listing = memory.list_entities(None).await.expect("the listing");
    let held_listing = state.listing();
    if held_listing != stored_listing {
        differences.push(format!(
            "listing\n  state:  {held_listing:#?}\n  stored: {stored_listing:#?}"
        ));
    }
    let stored_formers = memory.former_handles().await.expect("the former handles");
    let held_formers = state.former_handles();
    if held_formers != stored_formers {
        differences.push(format!(
            "former handles\n  state:  {held_formers:?}\n  stored: {stored_formers:?}"
        ));
    }
    for entity in stored_listing.iter().filter(|e| e.merged_into.is_none()) {
        let stored_referring = memory
            .referring_to(&entity.id)
            .await
            .expect("who points here");
        let held_referring = state.referring(&entity.id);
        if held_referring != stored_referring {
            differences.push(format!(
                "referring to {}\n  state:  {held_referring:#?}\n  stored: {stored_referring:#?}",
                entity.id
            ));
        }
    }
    for entity in stored_listing.iter().filter(|e| e.merged_into.is_none()) {
        let scanned = memory
            .scan_entity(&entity.id)
            .await
            .expect("the scan")
            .expect("the thing");
        for fact in &scanned.facts {
            let address = FactAddress::new(entity.id.clone(), fact.id.clone());
            let stored_built = memory.built_on(&address).await.expect("what stands on it");
            let held_built = state.built_on(&address);
            if held_built != stored_built {
                differences.push(format!(
                    "built on {address}\n  state:  {held_built:#?}\n  stored: {stored_built:#?}"
                ));
            }
        }
    }
}
