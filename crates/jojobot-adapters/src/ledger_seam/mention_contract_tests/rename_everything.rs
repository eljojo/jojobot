//! **A rename, through the real verb, is followed by every kind of reference**, whether the
//! claim was edited or retracted in between, and by a stale address.

use jiff::civil::date;
use jojobot_domain::memory::graph;
use jojobot_domain::memory::types::{DeclaredType, Field, ValueType};
use jojobot_domain::memory::{
    Edge, EdgeShape, EntityId, EntityKind, FactAddress, FactId, FactPatch, FactStatus, Guarded,
    NewEntity, NewFact, Override, Provenance,
};

use super::{add, capture, ensure, other_caller, raw, served, world};
use crate::testing::log_harness::LogHarness;

async fn rename(harness: &LogHarness, from: &EntityId, to: &EntityId, day: jiff::civil::Date) {
    harness
        .writes
        .rename_entity(from, to, None, day, Override::none(), None)
        .await
        .expect("the rename lands")
        .written()
        .expect("nothing collides with the destination");
}

fn walk_from(subject: &EntityId, facts: bool) -> graph::GraphQuery {
    graph::GraphQuery {
        select: graph::Selection {
            subject: Some(subject.clone()),
            ..graph::Selection::default()
        },
        include: graph::Include {
            facts,
            prose: false,
            stood_for: false,
            counted: false,
            status: None,
        },
        follow: None,
        history: None,
        masked: Default::default(),
    }
}

/// 🚨 **A rename, through the real verb, and every kind of reference a reader resolves still
/// resolves in the same call: a mention, a reference-typed field value, an edge and a ref.**
/// Paired with a claim's own home, both directions in the same read: the renamed thing's own
/// claim is found under its new handle and its stale one, and a handle that never existed
/// still misses.
#[tokio::test]
async fn a_rename_moves_the_handle_and_every_reference_still_resolves() {
    let harness = world().await;
    harness
        .writes
        .declare_type(
            DeclaredType::new(
                "contract-rename-link",
                vec![Field::new("about", ValueType::Reference)],
            ),
            None,
        )
        .await
        .expect("the type is declared");
    let author = EntityId::person("person:contract-rename-author");
    ensure(&harness, &author).await;
    let was = EntityId("thing:contract-rename-was".into());
    harness
        .writes
        .add_entity(NewEntity::new(
            was.clone(),
            "The Renamed Thing",
            "the roster",
        ))
        .await
        .expect("the fixture is written")
        .written()
        .expect("nothing collides with it");

    let mut linking = NewFact::about(
        author.clone(),
        "mentioned @thing:contract-rename-was in the same breath",
        date(2026, 6, 1),
    );
    linking.edge = Some(Edge::new(EdgeShape::About, was.clone()));
    linking.refs = vec![was.clone()];
    linking.fields = [("about".to_string(), was.to_string())]
        .into_iter()
        .collect();
    let written = capture(&harness, linking).await;

    // What the State keeps, before anything moves: a mention is stored as the badge, so
    // "nothing was rewritten" is proved by this staying byte-identical across the rename.
    let stored_before = raw(&harness, &written.address()).content;
    let own = capture(
        &harness,
        NewFact::about(was.clone(), "a claim on the thing itself", date(2026, 6, 1)),
    )
    .await;

    let now = EntityId("work:contract-rename-now".into());
    rename(&harness, &was, &now, date(2026, 6, 2)).await;

    let after = served(&harness, &author, &written.address()).await;
    assert!(
        after.content.contains(now.as_str()) && !after.content.contains(was.as_str()),
        "the mention did not follow the rename: {after:?}",
    );
    assert_eq!(
        after.edge.as_ref().map(|e| &e.object),
        Some(&now),
        "the edge did not follow the rename: {after:?}",
    );
    assert_eq!(
        after.refs,
        vec![now.clone()],
        "the ref did not follow the rename: {after:?}",
    );
    assert_eq!(
        after.fields.get("about").map(String::as_str),
        Some(now.as_str()),
        "the reference-typed field did not follow the rename: {after:?}",
    );

    let own_by =
        |facts: Vec<jojobot_domain::memory::Fact>| facts.into_iter().find(|f| f.id == own.id);
    assert!(
        own_by(harness.reads.recall(&now).await.expect("answers")).is_some(),
        "the renamed thing's own claim did not resolve under its new handle",
    );
    assert!(
        own_by(
            harness
                .reads
                .recall(&was)
                .await
                .expect("a stale handle still resolves")
        )
        .is_some(),
        "the renamed thing's own claim did not resolve under its stale handle",
    );
    let never = EntityId("thing:contract-rename-never-existed".into());
    assert!(
        harness.reads.recall(&never).await.is_err(),
        "a handle nothing ever answered to must still miss",
    );

    // The same three tiers through the graph walk, which is what a served caller reaches.
    let walked_by_old_name = graph::walk(&harness.reads, &[], &walk_from(&was, true))
        .await
        .expect("a walk from a stale-but-renamed handle must still resolve");
    assert_eq!(
        walked_by_old_name.objects.first().map(|o| &o.entity.id),
        Some(&now),
        "the walk resolved the old handle to the wrong thing, or not at all",
    );
    let walked_never = graph::walk(&harness.reads, &[], &walk_from(&never, false)).await;
    assert!(
        walked_never.is_err(),
        "a walk from a handle nothing ever answered to must still miss: {walked_never:?}",
    );

    let stored_after = raw(&harness, &written.address()).content;
    assert_eq!(
        stored_after, stored_before,
        "the stored mention changed, so this is find-and-replace rather than a pointer",
    );

    // **A new thing at the vacated handle takes none of the pointers.** The claim
    // keeps pointing at the thing it was written about, now under its new handle.
    harness
        .writes
        .add_entity(NewEntity::new(was.clone(), "Wiggum", "the roster"))
        .await
        .expect("the newcomer is written")
        .written()
        .expect("nothing collides with it");
    let beside = served(&harness, &author, &written.address()).await;
    assert_eq!(
        beside.edge.as_ref().map(|e| &e.object),
        Some(&now),
        "the newcomer took the edge: {beside:?}"
    );
    assert_eq!(
        beside.refs,
        vec![now.clone()],
        "the newcomer took the ref: {beside:?}"
    );
}

/// 🚨 **An edit that touches only the content still leaves every pointer resolvable after a
/// later rename.** The edit reads a record already served under today's handles, and writing
/// it back without lowering them first would store the handle where the badge belongs.
#[tokio::test]
async fn an_edit_that_touches_only_the_content_still_follows_a_later_rename() {
    let harness = world().await;
    let author = EntityId::person("person:contract-edit-pointer-author");
    ensure(&harness, &author).await;
    let was = EntityId("thing:contract-edit-pointer-was".into());
    add(
        &harness,
        NewEntity::new(was.clone(), "The Pointer Edit Target", "the roster"),
    )
    .await;
    let mut linking = NewFact::about(
        author.clone(),
        "mentions the pointer target before any edit",
        date(2026, 6, 10),
    );
    linking.edge = Some(Edge::new(EdgeShape::About, was.clone()));
    linking.refs = vec![was.clone()];
    let written = capture(&harness, linking).await;

    harness
        .writes
        .update_fact(
            &written.address(),
            FactPatch {
                content: Some("only the words changed".into()),
                provenance: Some(Provenance::Inference),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect("update_fact should succeed")
        .written()
        .expect("nothing blocks a content-only edit");

    let now = EntityId("work:contract-edit-pointer-now".into());
    rename(&harness, &was, &now, date(2026, 6, 11)).await;

    let after = served(&harness, &author, &written.address()).await;
    assert_eq!(
        after.edge.as_ref().map(|e| &e.object),
        Some(&now),
        "the edge did not follow the rename after a content-only edit: {after:?}",
    );
    assert_eq!(
        after.refs,
        vec![now],
        "the ref did not follow the rename after a content-only edit: {after:?}",
    );
}

/// 🚨 **A retraction still leaves every pointer resolvable after a later rename**: the
/// retracted row's own edge and ref follow, and it stays archived.
#[tokio::test]
async fn a_retraction_still_follows_a_later_rename() {
    let harness = world().await;
    let author = EntityId::person("person:contract-retract-pointer-author");
    ensure(&harness, &author).await;
    let was = EntityId("thing:contract-retract-pointer-was".into());
    add(
        &harness,
        NewEntity::new(was.clone(), "The Pointer Retraction Target", "the roster"),
    )
    .await;
    let mut linking = NewFact::about(
        author.clone(),
        "mentions the pointer target before any retraction",
        date(2026, 6, 12),
    );
    linking.edge = Some(Edge::new(EdgeShape::About, was.clone()));
    linking.refs = vec![was.clone()];
    let written = capture(&harness, linking).await;

    harness
        .writes
        .retract(
            &written.address(),
            Some("no longer so"),
            date(2026, 6, 13),
            &other_caller(),
            None,
        )
        .await
        .expect("the retraction lands");

    let now = EntityId("work:contract-retract-pointer-now".into());
    rename(&harness, &was, &now, date(2026, 6, 14)).await;

    let after = served(&harness, &author, &written.address()).await;
    assert_eq!(
        after.status,
        FactStatus::Archived,
        "the retraction did not land: {after:?}",
    );
    assert_eq!(
        after.edge.as_ref().map(|e| &e.object),
        Some(&now),
        "the retracted row's edge did not follow the rename: {after:?}",
    );
    assert_eq!(
        after.refs,
        vec![now],
        "the retracted row's ref did not follow the rename: {after:?}",
    );
}

/// 🚨 **A former handle carries more than one event, and a lookup on it resolves to the
/// newest.** Nothing reserves a handle a rename vacates: a second thing can claim it, and
/// renaming that one away writes a second event under the same former handle.
#[tokio::test]
async fn a_former_handle_reused_after_a_rename_resolves_to_the_newest_event() {
    let harness = world().await;
    let shared = EntityId("thing:contract-reused-former-handle".into());
    add(
        &harness,
        NewEntity::new(shared.clone(), "The First Claim", "the roster"),
    )
    .await;
    let first_gone = EntityId("work:contract-reused-former-first-gone".into());
    rename(&harness, &shared, &first_gone, date(2026, 6, 20)).await;
    add(
        &harness,
        NewEntity::new(shared.clone(), "The Second Claim", "the roster"),
    )
    .await;
    let second_gone = EntityId("work:contract-reused-former-second-gone".into());
    rename(&harness, &shared, &second_gone, date(2026, 6, 21)).await;

    let walked = graph::walk(&harness.reads, &[], &walk_from(&shared, false))
        .await
        .expect("a walk from a former handle carrying two events must still resolve");
    assert_eq!(
        walked.objects.first().map(|o| &o.entity.id),
        Some(&second_gone),
        "the former handle resolved to the first thing that ever wore it, not the newest",
    );
}

/// 🚨 **A retype and a reparent are each their own case, not a slug change in disguise.** The
/// reverse lookup is the proof that matters for the parent: a fix that patched only the field
/// and left the reverse lookup reading a stale value would lose a session asking what is under
/// a thing now.
#[tokio::test]
async fn a_retype_and_a_reparent_are_each_a_rename() {
    let harness = world().await;
    let parent = EntityId("person:contract-retype-parent".into());
    let was = EntityId("thing:contract-retype-was".into());
    let child = EntityId("thing:contract-retype-child".into());
    add(
        &harness,
        NewEntity::new(parent.clone(), "Contract Retype Parent", "the roster"),
    )
    .await;
    add(
        &harness,
        NewEntity::new(was.clone(), "Contract Retype Was", "the roster"),
    )
    .await;
    add(
        &harness,
        NewEntity {
            parent: Some(was.clone()),
            ..NewEntity::new(child.clone(), "Contract Retype Child", "the roster")
        },
    )
    .await;

    // Both at once: a different kind and a different parent in one call.
    let now = EntityId("work:contract-retype-now".into());
    let renamed = harness
        .writes
        .rename_entity(
            &was,
            &now,
            Some(parent.clone()),
            date(2026, 6, 3),
            Override::none(),
            None,
        )
        .await
        .expect("the rename lands")
        .written()
        .expect("nothing collides with the destination");
    assert_eq!(
        renamed.kind,
        EntityKind::WORK,
        "the retype did not land: {renamed:?}"
    );
    assert_eq!(
        renamed.parent.as_ref(),
        Some(&parent),
        "the reparent did not land: {renamed:?}",
    );
    let read_back = harness
        .reads
        .list_entities(None)
        .await
        .expect("the State answers")
        .into_iter()
        .find(|e| e.id == now)
        .expect("the renamed row is there");
    assert_eq!(read_back.kind, EntityKind::WORK);
    assert_eq!(read_back.parent.as_ref(), Some(&parent));

    let kids = harness
        .reads
        .children(&parent)
        .await
        .expect("children reads under the current handle");
    assert!(
        kids.contains(&now),
        "the renamed-and-reparented thing is not among its new parent's children: {kids:?}",
    );
    let grandkids = harness
        .reads
        .children(&now)
        .await
        .expect("children reads under the current handle");
    assert_eq!(
        grandkids,
        vec![child],
        "a thing parented on the renamed entity did not follow it: {grandkids:?}",
    );
    let kids_by_old_name = harness
        .reads
        .children(&was)
        .await
        .expect("a stale-but-renamed handle must still resolve");
    assert_eq!(
        kids_by_old_name, grandkids,
        "children() under the old handle did not match children() under the new one",
    );
}

/// 🚨 **A stale address resolves to the SAME claim after a rename, even once new claims exist
/// under the new handle.** A local id is minted per thing and not per handle, so a renamed
/// thing does not restart at `f1`. Paired: a local id this thing never held still misses.
#[tokio::test]
async fn a_stale_address_resolves_to_the_same_claim_after_a_rename() {
    let harness = world().await;
    let was = EntityId("person:contract-address-restart-was".into());
    let now = EntityId("work:contract-address-restart-now".into());
    match harness
        .writes
        .add_entity(NewEntity::new(
            was.clone(),
            "The Numbered One",
            "the roster",
        ))
        .await
        .expect("the fixture is written")
    {
        Guarded::Written(_) => {}
        blocked => panic!("nothing collides with it: {blocked:?}"),
    }
    let first = capture(
        &harness,
        NewFact::about(
            was.clone(),
            "the first claim under the old name",
            date(2026, 5, 1),
        ),
    )
    .await;
    let stale_address = first.address();

    rename(&harness, &was, &now, date(2026, 5, 2)).await;
    capture(
        &harness,
        NewFact::about(
            now.clone(),
            "a claim written after the rename",
            date(2026, 5, 3),
        ),
    )
    .await;

    let chain = harness
        .reads
        .claim_history(&stale_address)
        .await
        .unwrap_or_else(|e| panic!("the address minted before the rename must still resolve: {e}"));
    assert_eq!(
        chain.last().map(|w| w.content.as_str()),
        Some("the first claim under the old name"),
        "a stale address resolved to some other claim than the one it always named",
    );
    let never = FactAddress::new(was, FactId("f99".into()));
    assert!(
        harness.reads.claim_history(&never).await.is_err(),
        "a local id this thing never held must still miss, whichever of its handles is asked",
    );
}
