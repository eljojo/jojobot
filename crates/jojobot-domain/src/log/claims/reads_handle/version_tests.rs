//! **How the version of a thing or a claim moves.** The cases write through the write handle
//! and compare what `entity_held` and `claim_held` answer before and after.

use jiff::Timestamp;
use jiff::civil::date;

use crate::log::claims::{ClaimHeld, EntityHeld, Reads, State, Writes};
use crate::memory::testing::state_log::state_log;
use crate::memory::{
    Edge, EdgeShape, EntityId, FactAddress, INSTANCE_RECORD, NewEntity, NewFact, Override,
};
use crate::testing::*;

fn id(handle: &str) -> EntityId {
    EntityId(handle.to_string())
}

/// The part of a handle after its kind, which names the thing.
fn slug(handle: &str) -> &str {
    handle.split_once(':').map_or(handle, |(_, slug)| slug)
}

async fn add(writes: &Writes, handle: &str, parent: Option<&str>) {
    writes
        .add_entity(NewEntity {
            parent: parent.map(id),
            ..NewEntity::new(id(handle), slug(handle), "fixture")
        })
        .await
        .expect("the entity is created")
        .written()
        .unwrap_or_else(|| panic!("nothing blocks {handle}"));
}

fn said(subject: &str, content: &str) -> NewFact {
    build_new_fact(id(subject), content, date(2026, 4, 1))
}

fn linking(subject: &str, content: &str, object: &str) -> NewFact {
    said(subject, content).with_edge(Some(Edge::new(EdgeShape::About, id(object))))
}

fn setting(subject: &str, content: &str, sets: &[(&str, &str)]) -> NewFact {
    said(subject, content)
        .with_fields(
            sets.iter()
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect(),
        )
        .with_sets(sets.iter().map(|(key, _)| key.to_string()).collect())
}

async fn keep(writes: &Writes, fact: NewFact) -> FactAddress {
    writes
        .capture(fact)
        .await
        .expect("the claim is kept")
        .written()
        .expect("nothing blocks it")
        .address()
}

fn version(reads: &Reads, handle: &str) -> EntityHeld {
    reads
        .entity_held(&id(handle))
        .expect("the thing has a version")
}

fn newest(reads: &Reads, handle: &str) -> Option<Timestamp> {
    version(reads, handle).own
}

#[tokio::test]
async fn a_things_prose_moves_its_version_and_a_link_held_on_another_thing_does_not() {
    let (writes, reads, _) = state_log();
    add(&writes, "person:homer", None).await;
    add(&writes, "person:lisa", None).await;
    keep(&writes, said("person:homer", "likes donuts")).await;
    let before = newest(&reads, "person:homer");
    assert!(before.is_some(), "a written thing has a version");

    keep(
        &writes,
        linking("person:lisa", "is proud of her father", "person:homer"),
    )
    .await;
    assert_eq!(
        newest(&reads, "person:homer"),
        before,
        "a link held on another thing does not move the version of the thing it names"
    );

    writes
        .set_prose(&id("person:homer"), "A page about Homer.", None)
        .await
        .expect("the page is set");
    assert!(
        newest(&reads, "person:homer") > before,
        "a write to the page moves the version"
    );
}

#[tokio::test]
async fn a_things_version_moves_when_what_its_text_derives_from_moves() {
    let (writes, reads, _) = state_log();
    for handle in [
        "thing:omega",
        "thing:alpha",
        "list:checklist",
        "work:sigma",
        "person:bart",
        "person:lisa",
        INSTANCE_RECORD,
    ] {
        add(&writes, handle, None).await;
    }
    keep(
        &writes,
        setting(
            "thing:omega",
            "is ruled by alpha",
            &[("ruled_by", "thing:alpha")],
        ),
    )
    .await;
    keep(
        &writes,
        linking("list:checklist", "finish sigma", "work:sigma"),
    )
    .await;
    keep(&writes, said("work:sigma", "has begun")).await;
    let (omega, list) = (
        version(&reads, "thing:omega"),
        version(&reads, "list:checklist"),
    );

    keep(&writes, said("person:bart", "skates")).await;
    assert_eq!(
        version(&reads, "thing:omega"),
        omega,
        "a write to a thing it does not name moves nothing"
    );
    assert_eq!(version(&reads, "list:checklist"), list);

    writes
        .rename_entity(
            &id("thing:alpha"),
            &id("thing:beta"),
            None,
            date(2026, 9, 1),
            Override::none(),
            None,
        )
        .await
        .expect("the rename lands")
        .written()
        .expect("nothing blocks it");
    assert_ne!(
        version(&reads, "thing:omega"),
        omega,
        "a field that names a renamed thing is served under its new handle"
    );

    keep(
        &writes,
        setting("work:sigma", "is finished", &[("status", "done")]),
    )
    .await;
    assert_ne!(
        version(&reads, "list:checklist"),
        list,
        "a list's progress reads the state of the work its entries link"
    );

    // Readiness reads the linked work's own dependencies, and progress reads
    // the status words the instance maps: a write to either, and to neither
    // the list nor the work it links, still changes what the list says.
    add(&writes, "work:phi", None).await;
    keep(
        &writes,
        setting(
            "work:sigma",
            "waits for the slab",
            &[("depends_on", "work:phi")],
        ),
    )
    .await;
    let list = version(&reads, "list:checklist");
    keep(
        &writes,
        setting("work:phi", "is poured", &[("status", "done")]),
    )
    .await;
    assert_ne!(
        version(&reads, "list:checklist"),
        list,
        "a list's readiness reads what the linked work depends on"
    );
    let list = version(&reads, "list:checklist");
    keep(&writes, said(INSTANCE_RECORD, "maps a status word")).await;
    assert_ne!(
        version(&reads, "list:checklist"),
        list,
        "a list's progress reads the status words the instance maps"
    );

    keep(
        &writes,
        setting(
            "person:bart",
            "looks after lisa",
            &[("looks_after", "person:lisa")],
        ),
    )
    .await;
    let lisa = version(&reads, "person:lisa");
    keep(
        &writes,
        setting("person:bart", "is proud", &[("mood", "proud")]),
    )
    .await;
    assert_ne!(
        version(&reads, "person:lisa"),
        lisa,
        "the held block reads the records that point at the thing"
    );
}

#[tokio::test]
async fn a_claims_version_moves_when_the_claim_it_derives_from_does() {
    let (writes, reads, _) = state_log();
    add(&writes, "person:homer", None).await;
    add(&writes, "bot:sigma", None).await;
    let source = keep(&writes, said("person:homer", "likes donuts")).await;
    let derived = keep(
        &writes,
        said("person:homer", "so he is often at the diner").with_derived_from(Some(source.clone())),
    )
    .await;
    let version = || -> ClaimHeld {
        reads
            .claim_held(&derived)
            .expect("a written claim has a version")
    };
    let before = version();

    add(&writes, "person:lisa", None).await;
    keep(&writes, said("person:lisa", "plays the saxophone")).await;
    assert_eq!(version(), before, "an unrelated write moves nothing");

    writes
        .retract(
            &source,
            Some("never true"),
            date(2026, 9, 2),
            &id("bot:sigma"),
            None,
        )
        .await
        .expect("the source is taken back");
    assert_ne!(
        version(),
        before,
        "the derived claim reads its source's standing"
    );
}

#[tokio::test]
async fn a_parents_version_moves_when_a_child_is_added_or_archived() {
    let (writes, reads, _) = state_log();
    add(&writes, "project:atlas", None).await;
    keep(&writes, said("project:atlas", "is the campaign")).await;
    let before = version(&reads, "project:atlas");

    add(&writes, "work:sigma", Some("project:atlas")).await;
    let with_child = version(&reads, "project:atlas");
    assert_ne!(with_child, before, "a child added to the parent");

    writes
        .archive_entity(&id("work:sigma"), "done with it", None)
        .await
        .expect("the child is archived");
    let archived = version(&reads, "project:atlas");
    assert_ne!(archived, with_child, "a child taken away from the parent");
    assert_eq!(
        (archived.children.live, archived.children.archived),
        (0, 1),
        "an archived child still stands under its parent in the count"
    );
}

#[tokio::test]
async fn a_bundles_version_follows_the_work_its_direct_lists_link_and_no_deeper() {
    let (writes, reads, _) = state_log();
    add(&writes, "work:alpha", None).await;
    for (handle, parent) in [
        ("work:omega", "work:alpha"),
        ("list:packing", "work:omega"),
        ("list:errands", "work:alpha"),
    ] {
        add(&writes, handle, Some(parent)).await;
    }
    for linked in ["work:sigma", "work:phi"] {
        add(&writes, linked, None).await;
        keep(&writes, said(linked, "has begun")).await;
    }
    for (list, linked) in [("list:packing", "work:sigma"), ("list:errands", "work:phi")] {
        keep(&writes, linking(list, "finish it", linked)).await;
    }
    let before = version(&reads, "work:alpha");

    keep(
        &writes,
        setting("work:sigma", "is finished", &[("status", "done")]),
    )
    .await;
    assert_eq!(
        version(&reads, "work:alpha"),
        before,
        "the work a list under a child work links is no part of the bundle's rows"
    );

    keep(
        &writes,
        setting("work:phi", "is finished", &[("status", "done")]),
    )
    .await;
    assert_ne!(
        version(&reads, "work:alpha"),
        before,
        "the work a list directly under the bundle links moves its rows"
    );
}

#[tokio::test]
async fn one_position_parent_versions_use_the_state_index_without_inventory_reads() {
    let (writes, reads, _) = state_log();
    add(&writes, "project:atlas", None).await;
    add(&writes, "thing:kettle", None).await;
    let mut parent = "project:atlas".to_string();
    for slug in [
        "homer", "marge", "milhouse", "nelson", "ralph", "apu", "smithers", "krusty",
    ] {
        let child = format!("work:{slug}");
        add(&writes, &child, Some(&parent)).await;
        parent = child;
    }
    let listings_of = |handle: &str| {
        let before = State::listings_examined();
        version(&reads, handle);
        State::listings_examined() - before
    };
    let leaf = listings_of("thing:kettle");
    let atlas = listings_of("project:atlas");
    assert_eq!((leaf, atlas), (0, 0), "versions use the State index");

    // Each parent uses the State index without a per-answer copy.
    add(&writes, "project:sigma", None).await;
    let cost = ["project:atlas", "project:sigma"].map(listings_of);
    assert_eq!(cost, [0, 0], "neither parent needs an inventory");
}

/// A checklist under `work:alpha` whose entry links a project that depends on `work:phi`.
async fn linked_project(writes: &Writes, status: &str) {
    for handle in ["work:alpha", "project:atlas", "work:phi", INSTANCE_RECORD] {
        add(writes, handle, None).await;
    }
    add(writes, "list:checklist", Some("work:alpha")).await;
    keep(
        writes,
        setting(
            "project:atlas",
            "has a dependency",
            &[("status", status), ("depends_on", "work:phi")],
        ),
    )
    .await;
    keep(
        writes,
        linking("list:checklist", "finish the project", "project:atlas"),
    )
    .await;
}

fn both(reads: &Reads) -> [EntityHeld; 2] {
    [
        version(reads, "list:checklist"),
        version(reads, "work:alpha"),
    ]
}

#[tokio::test]
async fn one_position_linked_projects_watch_their_dependencies() {
    let (writes, reads, _) = state_log();
    linked_project(&writes, "next").await;
    let before = both(&reads);
    keep(
        &writes,
        setting("work:phi", "is finished", &[("status", "done")]),
    )
    .await;
    let after = both(&reads);
    assert!(
        before.iter().zip(&after).all(|(was, now)| was != now),
        "both the list and its bundle watch the project's dependency: {before:?} -> {after:?}"
    );
}

#[tokio::test]
async fn one_position_linked_projects_watch_status_word_mappings() {
    let (writes, reads, _) = state_log();
    linked_project(&writes, "finished").await;
    let before = both(&reads);
    keep(
        &writes,
        setting(
            INSTANCE_RECORD,
            "maps a status word",
            &[("status_word/finished", "done")],
        ),
    )
    .await;
    let after = both(&reads);
    assert!(
        before.iter().zip(&after).all(|(was, now)| was != now),
        "both the list and its bundle watch the instance mapping: {before:?} -> {after:?}"
    );
}
