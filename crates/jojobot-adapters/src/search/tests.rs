mod ingestion;
mod mail;
mod retrieval;
mod sessions;

mod contract_parts_tests;

use std::collections::BTreeMap;

use super::test_only::SearchViaPort;

use crate::log_capture::log_sink;
use jiff::civil::date;
use jojobot_domain::mailbox::{MailboxName, Message, MessageId, MessageState};
use jojobot_domain::memory::search::{
    DEFAULT_LIMIT, EdgeFilter, EntityRef, RankClock, SourceStanding,
};
use jojobot_domain::memory::testing::contract;
use jojobot_domain::memory::{
    Archived, Boot, ClaimAttributes, Edge, EdgeShape, FactStatus, NewEntity, NewFact, Provenance,
    Standing, validate_subject_in,
};

pub(super) use super::mail_fixtures::asking_for_mail;
use super::*;

const ASSISTANT: &str = jojobot_domain::memory::ASSISTANT;
const DEFRAG: &str = jojobot_domain::memory::review::DEFRAG;

/// **The shared searchable cases over a log world**: the contract-shaped search cases, with
/// the writes through the write handle and the index filled from the State of the world.
#[tokio::test]
async fn a_things_own_word_is_found_stored_and_supplied_over_the_log() {
    let (_world, stored, stored_retrieval) = an_index_over_the_log().await;
    let id = EntityId(contract::SUPPLIED_VIEW_FOR_THE_GUARD_SPECS.into());
    let supplied = jojobot_domain::memory::owned::Provisions::new(vec![
        jojobot_domain::memory::owned::Provision::record(
            Entity {
                folded_names: Vec::new(),
                id: id.clone(),
                kind: EntityKind::VIEW,
                name: "Contract Shipped View".into(),
                aliases: Vec::new(),
                source: "jojobot".into(),
                crm: None,
                parent: None,
                boot: Default::default(),
                merged_into: None,
                badge: None,
                archived: None,
            },
            BTreeMap::new(),
        ),
    ]);
    let supplied_world = crate::testing::log_harness::LogHarness::boot(&supplied, &[]).await;
    let supplied_index = Arc::new(supplied_world.indexed().await);
    contract::a_things_own_word_is_found_stored_and_supplied(
        &stored,
        &stored_retrieval,
        &Retrieval::new(supplied_index.index(), vec![]),
    )
    .await;
}

#[tokio::test]
async fn a_search_holding_a_key_and_a_value_finds_exactly_the_things_that_hold_them_over_the_log() {
    let (_world, store, retrieval) = an_index_over_the_log().await;
    contract::search_finds_the_things_holding_a_key_and_a_value(&store, &retrieval).await;
}

#[tokio::test]
async fn a_fold_makes_the_holders_of_the_folded_thing_findable_by_the_survivor_over_the_log() {
    let (_world, store, retrieval) = an_index_over_the_log().await;
    contract::a_holder_of_the_folded_thing_is_found_by_the_survivor_after_a_fold(
        &store, &retrieval,
    )
    .await;
}

/// A log world with an index over its State. The index subscribes to the writer the write
/// verbs publish into, so it is current after each write with nothing refreshed in front of
/// it, and the cases read it as the subscriber left it. Hold the world for as long as the
/// index is read.
pub(super) struct LogIndexWorld {
    pub harness: crate::testing::log_harness::LogHarness,
    pub indexed: Arc<IndexedMemory>,
}

/// **An index the writer's delivery has updated is current, so a search with nothing
/// refreshed in front of it finds the write.** The writes run through the write handle of a
/// log world, the path the served process runs; the port answers for them.
pub(super) async fn an_index_over_the_log() -> (
    LogIndexWorld,
    crate::testing::log_memory::LogMemory,
    Retrieval,
) {
    an_index_over_the_log_in_front_of(false).await
}

/// The same index with the refresh half the binary wires in front of it.
async fn an_index_over_the_log_with_its_refresh_half() -> (
    LogIndexWorld,
    crate::testing::log_memory::LogMemory,
    Retrieval,
) {
    an_index_over_the_log_in_front_of(true).await
}

async fn an_index_over_the_log_in_front_of(
    refresh_half: bool,
) -> (
    LogIndexWorld,
    crate::testing::log_memory::LogMemory,
    Retrieval,
) {
    let harness = crate::testing::log_harness::LogHarness::boot(
        &jojobot_domain::memory::owned::Provisions::default(),
        &[],
    )
    .await;
    let indexed = Arc::new(harness.indexed().await);
    let halves: Vec<Arc<dyn Refresh>> = if refresh_half {
        vec![indexed.clone()]
    } else {
        vec![]
    };
    let retrieval = Retrieval::new(indexed.index(), halves);
    let port = crate::testing::log_memory::LogMemory::of(&harness);
    (LogIndexWorld { harness, indexed }, port, retrieval)
}

fn a_hit_names(hits: &[Hit], who: &EntityId) -> bool {
    hits.iter().any(|h| match h {
        Hit::Entity { entity, .. } => &entity.id == who,
        Hit::Fact { subject, .. } => &subject.id == who,
        _ => false,
    })
}

/// **After a write the index finds it with nothing refreshed in front of it.** An
/// index that simply never updated cannot pass: the write is searched for by words
/// that were not in it before.
#[tokio::test]
async fn a_search_after_a_write_finds_it_without_scanning_the_store() {
    let (_fake, store, retrieval) = an_index_over_the_log().await;
    let bart = EntityId::person("person:bart");
    store
        .add_entity(NewEntity::new(bart.clone(), "Bart", "user-named"))
        .await
        .expect("adds")
        .written()
        .expect("lands");
    let captured = store
        .capture(NewFact::about(
            bart.clone(),
            "keeps a lasagna in the cellar",
            date(2026, 7, 1),
        ))
        .await
        .expect("captures")
        .written()
        .expect("lands");

    let hits = retrieval
        .search(&SearchQuery::text("lasagna"))
        .await
        .expect("search answers");
    assert!(
        a_hit_names(&hits, &bart),
        "the claim just written is found: {hits:?}"
    );
    assert!(
        hits.iter().any(|hit| matches!(
            hit,
            Hit::Fact { fact, .. } if fact.address() == captured.address()
        )),
        "and it is served under its own address: {hits:?}"
    );
}

/// **Hits whose text scores differ by float noise alone are served by the day,
/// through the real index.** Two claims with the same words score alike, bit for bit,
/// so the case states the noise it wants (the older claim scores a millionth higher)
/// and the page must settle it: the newer claim comes first. Paired in one read with a
/// claim that matches the word three times and is the oldest of the three, which a real
/// gap in score keeps first, so a page that ignored the scores would not pass.
#[tokio::test]
async fn hits_whose_scores_differ_by_float_noise_alone_are_served_by_the_day() {
    let (_fake, store, retrieval) = an_index_over_the_log().await;
    let (older, newer, stronger) = (
        EntityId::person("person:alpha"),
        EntityId::person("person:beta"),
        EntityId::person("person:gamma"),
    );
    for (who, name, said, day) in [
        (
            &older,
            "Alpha",
            "keeps a pot of marmalade",
            date(2026, 1, 5),
        ),
        (
            &newer,
            "Beta",
            "keeps a pot of marmalade",
            date(2026, 3, 15),
        ),
        (
            &stronger,
            "Gamma",
            "marmalade marmalade marmalade",
            date(2025, 1, 1),
        ),
    ] {
        store
            .add_entity(NewEntity::new(who.clone(), name, "user-named"))
            .await
            .expect("adds")
            .written()
            .expect("lands");
        store
            .capture(NewFact::about(who.clone(), said, day))
            .await
            .expect("captures")
            .written()
            .expect("lands");
    }

    // The days are encoded in calendar order: 2026-03-01 is 120_260_301.
    let _noise = super::ranked::ScoreNoise::apply(|score, day| {
        if day < 120_260_301 {
            score * 1.000_001
        } else {
            score
        }
    });
    let hits = retrieval
        .search(&SearchQuery::text("marmalade"))
        .await
        .expect("search answers");
    let order: Vec<&EntityId> = hits
        .iter()
        .filter_map(|hit| match hit {
            Hit::Fact { subject, .. } => Some(&subject.id),
            _ => None,
        })
        .collect();
    assert_eq!(
        order,
        [&stronger, &newer, &older],
        "the real gap leads, then the later day wins over a millionth of score: {hits:?}"
    );
}

/// **A fold reaches the things that held the folded one, and the search after
/// it, with nothing refreshed, finds the holder by the survivor.** The holders are
/// re-read one by one at the merge, so the answer does not depend on a refresh the
/// next read happens to take.
#[tokio::test]
async fn a_fold_reaches_its_holders_without_a_scan_of_the_store() {
    let (_fake, store, retrieval) = an_index_over_the_log().await;
    let kept = EntityId("pet:contract-quokka-kept".into());
    let spare = EntityId("pet:contract-wombat-spare".into());
    let holder = EntityId::person("person:contract-bellringer");
    for (id, name) in [
        (&kept, "Kept Pet"),
        (&spare, "Spare Pet"),
        (&holder, "Bell Ringer"),
    ] {
        store
            .add_entity(NewEntity::new(id.clone(), name, "user-named"))
            .await
            .expect("adds")
            .written()
            .expect("lands");
    }
    store
        .capture(contract::state(NewFact {
            fields: [("companion".to_string(), spare.as_str().to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(holder.clone(), "keeps the spare one", date(2026, 7, 1))
        }))
        .await
        .expect("captures")
        .written()
        .expect("lands");
    store
        .merge(&spare, &kept, None, date(2026, 7, 2), &holder, None)
        .await
        .expect("the fold lands");

    let by_survivor = retrieval
        .search(&holding_companion(&kept))
        .await
        .expect("search answers");
    assert!(
        a_hit_names(&by_survivor, &holder),
        "the holder is found by the survivor: {by_survivor:?}"
    );
}

/// **A pet, and a person whose `companion` field names it**, both added through
/// the index. The holder is what a rename of the pet has to reach.
async fn a_pet_and_the_person_who_keeps_it(
    store: &crate::testing::log_memory::LogMemory,
) -> (EntityId, EntityId) {
    let pet = EntityId("pet:contract-quokka-kept".into());
    let holder = EntityId::person("person:contract-bellringer");
    for (id, name) in [(&pet, "Kept Pet"), (&holder, "Bell Ringer")] {
        store
            .add_entity(NewEntity::new(id.clone(), name, "user-named"))
            .await
            .expect("adds")
            .written()
            .expect("lands");
    }
    store
        .capture(contract::state(NewFact {
            fields: [("companion".to_string(), pet.as_str().to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(holder.clone(), "keeps the quokka", date(2026, 7, 1))
        }))
        .await
        .expect("captures")
        .written()
        .expect("lands");
    (pet, holder)
}

fn holding_companion(who: &EntityId) -> SearchQuery {
    contract::holding_the_value("companion", who.as_str())
}

/// **A rename reaches the things that name the renamed one, and the search after
/// it, with nothing refreshed, finds them by the new handle.** Paired: the new handle
/// finds the holder and the old one does not.
#[tokio::test]
async fn a_rename_reaches_its_holders_without_a_scan_of_the_store() {
    let (_fake, store, retrieval) = an_index_over_the_log().await;
    let (pet, holder) = a_pet_and_the_person_who_keeps_it(&store).await;
    let renamed = EntityId("pet:contract-wombat-renamed".into());
    store
        .rename_entity(
            &pet,
            &renamed,
            None,
            date(2026, 7, 2),
            jojobot_domain::memory::Override::none(),
            None,
        )
        .await
        .expect("the rename lands");

    let by_new = retrieval
        .search(&holding_companion(&renamed))
        .await
        .expect("search answers");
    let by_old = retrieval
        .search(&holding_companion(&pet))
        .await
        .expect("search answers");
    assert!(
        a_hit_names(&by_new, &holder),
        "the holder is found by the new handle: {by_new:?}"
    );
    assert!(
        !a_hit_names(&by_old, &holder),
        "and not by the old one: {by_old:?}"
    );
}

/// **A rename reaches the words that name the renamed one**, not only the
/// fields that hold its handle. A claim that mentions the pet in its words and a
/// page of prose that mentions it read as the new handle after the rename.
/// **This is the one rename case that searches as the binary wires it**, with the
/// refresh half in front of the index: a rename changes what other things'
/// documents say, so the next search re-reads the corpus through the half. The other
/// rename cases read the index with nothing in front of it. Paired: the new spelling
/// finds the holders and the old one does not.
#[tokio::test]
async fn a_rename_reaches_the_words_that_mention_the_renamed_thing() {
    // The half the binary wires (wiring.rs) sits in front of the index, so the writes run
    // through the write handle of a log world and the next search re-reads the corpus.
    let (_world, store, retrieval) = an_index_over_the_log_with_its_refresh_half().await;
    let (pet, holder) = a_pet_and_the_person_who_keeps_it(&store).await;
    let pager = EntityId::person("person:contract-lamplighter");
    store
        .add_entity(NewEntity::new(pager.clone(), "Lamp Lighter", "user-named"))
        .await
        .expect("adds")
        .written()
        .expect("lands");
    store
        .capture(NewFact::about(
            holder.clone(),
            "feeds @pet:contract-quokka-kept at dusk",
            date(2026, 7, 1),
        ))
        .await
        .expect("captures")
        .written()
        .expect("lands");
    store
        .set_prose(&pager, "walks @pet:contract-quokka-kept at dawn", None)
        .await
        .expect("prose lands");
    // The positive the later negatives rest on: before the rename the old
    // spelling finds the claim and the prose.
    let before = retrieval
        .search(&SearchQuery::text("quokka"))
        .await
        .expect("search answers");
    assert!(
        a_hit_names(&before, &holder)
            && before
                .iter()
                .any(|h| { matches!(h, Hit::Prose { entity: Some(e), .. } if e.id == pager) }),
        "before the rename the old spelling finds the claim and the prose: {before:?}"
    );
    let renamed = EntityId("pet:contract-wombat-renamed".into());
    store
        .rename_entity(
            &pet,
            &renamed,
            None,
            date(2026, 7, 2),
            jojobot_domain::memory::Override::none(),
            None,
        )
        .await
        .expect("the rename lands");

    for (word, handle, gone) in [
        ("wombat", "contract-wombat-renamed", false),
        ("quokka", "contract-quokka-kept", true),
    ] {
        let hits = retrieval
            .search(&SearchQuery::text(word))
            .await
            .expect("search answers");
        // The claim whose words mention the pet, and the page that does.
        let by_claim = hits.iter().any(|h| {
            matches!(h, Hit::Fact { fact, .. }
                if fact.subject == holder && fact.content.contains(handle))
        });
        let by_prose = hits
            .iter()
            .any(|h| matches!(h, Hit::Prose { entity: Some(e), .. } if e.id == pager));
        assert_eq!(
            (by_claim, by_prose),
            (!gone, !gone),
            "{word}: the claim and the prose that mention the pet read as its current handle: {hits:?}"
        );
    }
}

/// **An edit of a thing is found by the next search with nothing refreshed.**
#[tokio::test]
async fn an_entity_edit_is_found_without_a_scan_of_the_store() {
    let (_fake, store, retrieval) = an_index_over_the_log().await;
    let (pet, _) = a_pet_and_the_person_who_keeps_it(&store).await;
    store
        .update_entity(
            &pet,
            EntityPatch {
                name: Some("Marmalade Quokka".into()),
                ..Default::default()
            },
        )
        .await
        .expect("edits")
        .written()
        .expect("lands");

    let hits = retrieval
        .search(&SearchQuery::text("Marmalade"))
        .await
        .expect("search answers");
    assert!(a_hit_names(&hits, &pet), "the new name is found: {hits:?}");
}

/// **An edit that carries a claim is found by the next search with nothing refreshed.**
#[tokio::test]
async fn an_entity_edit_with_a_claim_is_found_without_a_scan_of_the_store() {
    let (_fake, store, retrieval) = an_index_over_the_log().await;
    let (pet, _) = a_pet_and_the_person_who_keeps_it(&store).await;
    store
        .update_entity_with_claim(
            &pet,
            EntityPatch {
                name: Some("Marmalade Quokka".into()),
                ..Default::default()
            },
            NewFact::about(pet.clone(), "naps in the pantry", date(2026, 7, 2)),
        )
        .await
        .expect("edits")
        .written()
        .expect("lands");

    let by_name = retrieval
        .search(&SearchQuery::text("Marmalade"))
        .await
        .expect("search answers");
    let by_claim = retrieval
        .search(&SearchQuery::text("pantry"))
        .await
        .expect("search answers");
    assert!(
        a_hit_names(&by_name, &pet),
        "the name is found: {by_name:?}"
    );
    assert!(
        a_hit_names(&by_claim, &pet),
        "the claim is found: {by_claim:?}"
    );
}

/// **A page of prose is found by the next search with nothing refreshed.**
#[tokio::test]
async fn a_prose_write_is_found_without_a_scan_of_the_store() {
    let (_fake, store, retrieval) = an_index_over_the_log().await;
    let (pet, _) = a_pet_and_the_person_who_keeps_it(&store).await;
    store
        .set_prose(&pet, "sleeps under the marmalade tree", None)
        .await
        .expect("prose lands");

    let hits = retrieval
        .search(&SearchQuery::text("marmalade"))
        .await
        .expect("search answers");
    assert!(
        hits.iter().any(|h| matches!(
            h,
            Hit::Prose { entity: Some(e), .. } if e.id == pet
        )),
        "the prose is found: {hits:?}"
    );
}

/// **The page a fold leaves behind draws no edges.** Its claims moved to the thing that took
/// it, so an edge on the survivor is the survivor's and not the page's.
#[tokio::test]
async fn a_folded_page_found_by_its_prose_carries_no_edges_of_the_survivor() {
    let (_world, store, retrieval) = an_index_over_the_log().await;
    let (pet, holder) = a_pet_and_the_person_who_keeps_it(&store).await;
    let spare = EntityId("pet:contract-wombat-spare".into());
    store
        .add_entity(NewEntity::new(spare.clone(), "Spare Pet", "user-named"))
        .await
        .expect("adds")
        .written()
        .expect("lands");
    store
        .set_prose(&spare, "sleeps under the marmalade tree", None)
        .await
        .expect("prose lands");
    store
        .capture(NewFact {
            edge: Some(Edge::new(EdgeShape::About, holder.clone())),
            ..NewFact::about(pet.clone(), "walks with the ringer", date(2026, 7, 1))
        })
        .await
        .expect("captures")
        .written()
        .expect("lands");
    store
        .merge(&spare, &pet, None, date(2026, 7, 2), &holder, None)
        .await
        .expect("the fold lands");

    let hits = retrieval
        .search(&SearchQuery {
            include_links: true,
            ..SearchQuery::text("marmalade")
        })
        .await
        .expect("search answers");
    let edges = hits
        .iter()
        .find_map(|hit| match hit {
            Hit::Prose {
                entity: Some(page),
                edges,
                ..
            } if page.id == spare => Some(edges),
            _ => None,
        })
        .unwrap_or_else(|| panic!("the folded page keeps its prose: {hits:?}"));
    assert!(edges.is_empty(), "the folded page draws none: {edges:?}");
}

/// **One delivery that names a thing twice writes it once.** The thing has not changed, so
/// nothing is written at all.
#[tokio::test]
async fn a_thing_named_by_two_changes_of_one_delivery_is_taken_once() {
    use crate::writer::publish::{Change, Subscriber};
    let (world, store, _retrieval) = an_index_over_the_log().await;
    let (pet, _) = a_pet_and_the_person_who_keeps_it(&store).await;
    let index = world.indexed.index();
    let written = || {
        index
            .documents_written
            .load(std::sync::atomic::Ordering::SeqCst)
    };
    let before = written();
    let change = || Change::Things {
        touched: vec![pet.clone()],
        names_changed: false,
    };

    world.indexed.changed(&[change(), change()]).await;

    assert_eq!(written(), before, "the index held the thing as it stands");
}

/// **An archive and a restore each reach the index with nothing refreshed, and
/// each answers as a real scan would.** The oracle is a scan forced by a row
/// staged past the writes.
#[tokio::test]
async fn an_archive_and_a_restore_are_found_without_a_scan_of_the_store() {
    let (world, store, retrieval) = an_index_over_the_log().await;
    let (pet, holder) = a_pet_and_the_person_who_keeps_it(&store).await;
    async fn answers(retrieval: &Retrieval, pet: &EntityId, holder: &EntityId) -> (bool, bool) {
        let hits = retrieval
            .search(&holding_companion(pet))
            .await
            .expect("search answers");
        (
            a_hit_names(&hits, holder),
            hits.iter()
                .any(|h| a_hit_names(std::slice::from_ref(h), pet)),
        )
    }
    for step in ["archive", "restore"] {
        if step == "archive" {
            store
                .archive_entity(&pet, "no longer kept", None)
                .await
                .expect("archives");
        } else {
            store
                .restore_entity(&pet, None, None)
                .await
                .expect("restores");
        }
        let fast = answers(&retrieval, &pet, &holder).await;
        // The oracle: a second index filled whole from the State as it stands.
        let oracle = Arc::new(world.harness.indexed().await);
        let scanned = answers(&Retrieval::new(oracle.index(), vec![]), &pet, &holder).await;
        assert_eq!(
            fast, scanned,
            "after the {step} the unscanned answer differs from a scan's"
        );
    }
}

// --- the index as a projection --------------------------------------------

mod docs;

pub(super) use crate::testing::index_over::{IndexOver, Told};

pub(super) fn scan(doc_id: &str, entity: Entity, prose: &str, facts: Vec<Fact>) -> DocScan {
    docs::scan(doc_id, entity, prose, facts)
}

pub(super) fn entity(id: &str, name: &str) -> Entity {
    let id = EntityId(id.into());
    assert!(
        validate_subject_in(&jojobot_domain::memory::kinds::KindSet::shipped(), &id).is_ok(),
        "test ids are well-formed"
    );
    Entity {
        folded_names: Vec::new(),
        kind: id.kind().expect("a well-formed id has a kind"),
        id,
        name: name.into(),
        aliases: Vec::new(),
        source: "user-named".into(),
        crm: None,
        parent: None,
        boot: Boot::OnDemand,
        merged_into: None,
        badge: None,
        archived: None,
    }
}

pub(super) fn fact(home: &str, id: &str, content: &str, on: jiff::civil::Date) -> Fact {
    Fact::about(
        jojobot_domain::memory::FactId(id.into()),
        EntityId(home.into()),
        content,
        on,
    )
}

pub(super) fn index_of(scans: Vec<DocScan>) -> IndexOver {
    IndexOver::new(&scans)
}

/// An edited fact is re-indexed in place: one hit, saying the new thing. The
/// incremental path re-reads the doc, so a stale copy can't survive an edit.
#[tokio::test]
async fn an_edit_leaves_one_indexed_copy_saying_the_new_thing() {
    let (world, _port, _retrieval) = an_index_over_the_log().await;
    let store = world.indexed.clone();
    world
        .harness
        .writes
        .add_entity(NewEntity::new(
            EntityId::person("person:alpha"),
            "Alpha",
            "user-named",
        ))
        .await
        .expect("add ok")
        .written()
        .expect("not blocked");
    let captured = world
        .harness
        .writes
        .capture(NewFact::about(
            EntityId::person("person:alpha"),
            "works at the old place",
            date(2026, 7, 1),
        ))
        .await
        .expect("capture ok")
        .written()
        .expect("not blocked");

    world
        .harness
        .writes
        .update_fact(
            &captured.address(),
            FactPatch {
                content: Some("works at the new place".into()),
                provenance: Some(Provenance::Inference),
                ..Default::default()
            },
            &EntityId("bot:sigma".into()),
        )
        .await
        .expect("update ok")
        .written()
        .expect("not blocked");

    assert!(
        store
            // **One distinctive word, not a phrase.** Matching is
            // approximate now, so "old place" would match the NEW text on
            // `place` alone and this would stop measuring a stale copy.
            .search_via_port(&SearchQuery::text("old"))
            .await
            .expect("search ok")
            .is_empty(),
        "the superseded text must be gone from the index"
    );
    assert_eq!(
        store
            .search_via_port(&SearchQuery::text("new place"))
            .await
            .expect("search ok")
            .len(),
        1
    );
}

/// A fair and a college that share a rare word and nothing else, with the college's claim.
async fn a_fair_and_a_college_sharing_a_word(
    world: &LogIndexWorld,
) -> (EntityId, EntityId, FactAddress) {
    let fair = EntityId("event:wagstaff-fair".into());
    let college = EntityId("org:quahog-community-college".into());
    let mut claims = Vec::new();
    for (id, name) in [(&fair, "Wagstaff Fair"), (&college, "Quahog College")] {
        world
            .harness
            .writes
            .add_entity(NewEntity::new(id.clone(), name, "user-named"))
            .await
            .expect("add ok")
            .written()
            .expect("not blocked");
        let captured = world
            .harness
            .writes
            .capture(NewFact::about(id.clone(), "certificate", date(2026, 7, 1)))
            .await
            .expect("capture ok")
            .written()
            .expect("not blocked");
        claims.push(captured.address());
    }
    (fair, college, claims.remove(1))
}

/// **An index that is short names nothing as related.** The write landed and its re-read failed,
/// so the index still holds the old words of the college's claim.
#[tokio::test]
async fn a_short_index_offers_nothing_as_related() {
    let (world, _port, retrieval) = an_index_over_the_log().await;
    let (fair, _, claim) = a_fair_and_a_college_sharing_a_word(&world).await;
    let named = retrieval.related(&fair).await.expect("related");
    assert_eq!(named.len(), 1, "the control: {named:?}");

    world.indexed.index().fail_next_commit();
    world
        .harness
        .writes
        .update_fact(
            &claim,
            FactPatch {
                content: Some("axolotl".into()),
                provenance: Some(Provenance::Inference),
                ..Default::default()
            },
            &EntityId("bot:sigma".into()),
        )
        .await
        .expect("the write lands though the index does not")
        .written()
        .expect("not blocked");

    let named = retrieval
        .related(&fair)
        .await
        .expect("related still answers");
    assert!(named.is_empty(), "stale words named a thing: {named:?}");
}

/// **A thing the subject's own page mentions is already linked**, so it is not offered.
#[tokio::test]
async fn a_thing_the_page_mentions_is_not_offered_as_related() {
    let (world, _port, retrieval) = an_index_over_the_log().await;
    let (fair, college, _) = a_fair_and_a_college_sharing_a_word(&world).await;
    let named = retrieval.related(&fair).await.expect("related");
    assert_eq!(named.len(), 1, "the control: {named:?}");

    world
        .harness
        .writes
        .set_prose(&fair, &format!("ask @{college}"), None)
        .await
        .expect("prose lands");

    let named = retrieval.related(&fair).await.expect("related");
    assert!(named.is_empty(), "already on the page: {named:?}");
}

/// **The build's charter is the software's text**, so its words relate nothing, from either
/// end. What the instance wrote on the same page is a record.
#[tokio::test]
async fn a_shipped_charter_relates_nothing_and_a_written_one_does() {
    let fair = EntityId("event:wagstaff-fair".into());
    let mut wrong = Vec::new();
    for (case, handle, shipped, written, claim, from_bot, expected) in [
        (
            "shipped, from the fair",
            ASSISTANT,
            "certificate",
            "",
            "",
            false,
            0,
        ),
        (
            "shipped, from the bot",
            ASSISTANT,
            "certificate",
            "",
            "",
            true,
            0,
        ),
        (
            "written, from the fair",
            ASSISTANT,
            "axolotl",
            "certificate",
            "",
            false,
            1,
        ),
        (
            "written, from the bot",
            ASSISTANT,
            "axolotl",
            "certificate",
            "",
            true,
            1,
        ),
        (
            "claim on the bot",
            ASSISTANT,
            "axolotl",
            "",
            "certificate",
            false,
            1,
        ),
        (
            "claim on defrag",
            DEFRAG,
            "axolotl",
            "",
            "certificate",
            false,
            1,
        ),
        (
            "shipped beside other words, from the fair",
            ASSISTANT,
            "certificate",
            "walrus",
            "",
            false,
            0,
        ),
        (
            "shipped beside other words, from the bot",
            ASSISTANT,
            "certificate",
            "walrus",
            "",
            true,
            0,
        ),
    ] {
        let bot = EntityId(handle.into());
        let supplied = jojobot_domain::memory::owned::Provisions::new(vec![
            jojobot_domain::memory::owned::Provision::prose(bot.clone(), shipped),
        ]);
        let harness = crate::testing::log_harness::LogHarness::boot(&supplied, &[]).await;
        let indexed = Arc::new(harness.indexed().await);
        let retrieval = Retrieval::new(indexed.index(), vec![]);
        for (id, name) in [(&fair, "Wagstaff Fair"), (&bot, "Helper")] {
            harness
                .writes
                .add_entity(NewEntity::new(id.clone(), name, "user-named"))
                .await
                .expect("add ok")
                .written()
                .expect("not blocked");
        }
        harness
            .writes
            .capture(NewFact::about(
                fair.clone(),
                "certificate",
                date(2026, 7, 1),
            ))
            .await
            .expect("capture ok")
            .written()
            .expect("not blocked");
        if !claim.is_empty() {
            harness
                .writes
                .capture(NewFact::about(bot.clone(), claim, date(2026, 7, 1)))
                .await
                .expect("capture ok")
                .written()
                .expect("not blocked");
        }
        if !written.is_empty() {
            harness
                .writes
                .set_prose(&bot, written, None)
                .await
                .expect("prose lands");
        }
        let subject = if from_bot { &bot } else { &fair };
        let named = retrieval.related(subject).await.expect("related");
        if named.len() != expected {
            wrong.push(format!("{case}: {} named", named.len()));
        }
    }
    assert!(wrong.is_empty(), "rows that went wrong: {wrong:?}");
}

/// A blocked write indexes nothing — the guard said nothing was written, and
/// the projection has to agree.
#[tokio::test]
async fn a_blocked_write_indexes_nothing() {
    let (world, _port, _retrieval) = an_index_over_the_log().await;
    let store = world.indexed.clone();
    world
        .harness
        .writes
        .add_entity(NewEntity::new(
            EntityId::person("person:zenith"),
            "Zenith",
            "user-named",
        ))
        .await
        .expect("add ok")
        .written()
        .expect("not blocked");

    let blocked = world
        .harness
        .writes
        .capture(NewFact::about(
            EntityId::person("person:zenit"),
            "should not be indexed",
            date(2026, 7, 1),
        ))
        .await
        .expect("call ok");
    assert!(matches!(blocked, Guarded::Blocked { .. }));
    assert!(
        store
            .search_via_port(&SearchQuery::text("should not be indexed"))
            .await
            .expect("search ok")
            .is_empty(),
        "a blocked capture must leave nothing in the index either"
    );
}

/// The boot path: a store already holding docs is indexed by one full re-scan.
#[tokio::test]
async fn rebuild_indexes_a_store_that_was_already_full() {
    let harness = crate::testing::log_harness::LogHarness::boot(&Default::default(), &[]).await;
    let inner = &harness.writes;
    inner
        .add_entity(NewEntity::new(
            EntityId::person("person:alpha"),
            "Alpha",
            "user-named",
        ))
        .await
        .expect("add ok");
    inner
        .capture(NewFact::about(
            EntityId::person("person:alpha"),
            "was here before the server started",
            date(2026, 7, 1),
        ))
        .await
        .expect("capture ok")
        .written()
        .expect("not blocked");

    let store = Arc::new(
        IndexedMemory::over_reads(harness.reads.clone(), harness.writer()).expect("index opens"),
    );
    // An index nobody has filled yet still answers from the State, because
    // the search makes the fill. "Nothing is searchable until the boot
    // scan runs" is a statement about the projection rather than about what
    // the store holds.
    assert_eq!(
        store
            .search_via_port(&SearchQuery::text("before"))
            .await
            .expect("search ok")
            .len(),
        1,
        "the store holds it, so a read finds it with no boot scan"
    );
    assert_eq!(
        store.rebuild().await.expect("rebuild"),
        1,
        "one doc scanned"
    );
    assert_eq!(
        store
            .search_via_port(&SearchQuery::text("before"))
            .await
            .expect("search ok")
            .len(),
        1
    );
}

/// **The boot path over a log world**: a State already holding a thing and a claim is indexed by
/// one full scan, and an index nobody has refreshed still answers what the State holds.
#[tokio::test]
async fn rebuild_indexes_a_store_that_was_already_full_over_the_log() {
    let harness = crate::testing::log_harness::LogHarness::boot(
        &jojobot_domain::memory::owned::Provisions::default(),
        &[],
    )
    .await;
    let port = crate::testing::log_memory::LogMemory::of(&harness);
    port.add_entity(NewEntity::new(
        EntityId::person("person:alpha"),
        "Alpha",
        "user-named",
    ))
    .await
    .expect("add ok");
    port.capture(NewFact::about(
        EntityId::person("person:alpha"),
        "was here before the server started",
        date(2026, 7, 1),
    ))
    .await
    .expect("capture ok")
    .written()
    .expect("not blocked");

    // The index is built after the writes, as a boot builds it over a State that is full.
    let indexed = Arc::new(harness.indexed().await);
    let retrieval = Retrieval::new(indexed.index(), vec![]);
    assert_eq!(
        retrieval
            .search(&SearchQuery::text("before"))
            .await
            .expect("search ok")
            .len(),
        1,
        "the State holds it, so a read finds it"
    );
    assert_eq!(
        indexed.rebuild().await.expect("rebuild"),
        1,
        "one doc scanned"
    );
    assert_eq!(
        retrieval
            .search(&SearchQuery::text("before"))
            .await
            .expect("search ok")
            .len(),
        1
    );
}

/// **A claim taken back before this server started is not served by it.**
///
/// The shared contract drives both states against a live index, so what is
/// left to ask is the path it does not travel: a record marked in the store
/// and read back by the BOOT SCAN, rather than by the refresh that follows a
/// write. Taking something back is the one move whose whole purpose is that
/// it stops being served, so the state has to survive the journey out to the
/// store and back rather than only the write that set it.
///
/// Both roads to archived are driven here, because they are set by
/// different verbs: `retract` marks an event, and an ordinary edit is
/// what moves a fact there directly. The first is left out of the default
/// answer; the second is served below the claim that stands.
#[tokio::test]
async fn a_claim_taken_back_before_the_scan_is_not_served_after_it() {
    let harness = crate::testing::log_harness::LogHarness::boot(&Default::default(), &[]).await;
    let inner = &harness.writes;
    inner
        .add_entity(NewEntity::new(
            EntityId::person("person:alpha"),
            "Alpha",
            "user-named",
        ))
        .await
        .expect("add ok");
    let stands = inner
        .capture(NewFact::about(
            EntityId::person("person:alpha"),
            "the quartet rehearsed",
            date(2026, 7, 1),
        ))
        .await
        .expect("capture ok")
        .written()
        .expect("not blocked");
    let taken_back = inner
        .capture(NewFact::about(
            EntityId::person("person:alpha"),
            "the quartet rehearsed twice",
            date(2026, 7, 2),
        ))
        .await
        .expect("capture ok")
        .written()
        .expect("not blocked");
    inner
        .retract(
            &taken_back.address(),
            Some("it never happened"),
            date(2026, 7, 3),
            &EntityId("bot:sigma".into()),
            None,
        )
        .await
        .expect("retract ok");
    // The card's claim names both states, so both are driven: they leave a
    // row standing for different reasons and are marked by different verbs.
    let moved_past = inner
        .capture(NewFact::about(
            EntityId::person("person:alpha"),
            "the quartet rehearsed on Tuesdays",
            date(2026, 7, 4),
        ))
        .await
        .expect("capture ok")
        .written()
        .expect("not blocked");
    inner
        .update_fact(
            &moved_past.address(),
            FactPatch {
                status: Some(FactStatus::Archived),
                ..Default::default()
            },
            &EntityId("bot:sigma".into()),
        )
        .await
        .expect("edit ok");

    let store = Arc::new(
        IndexedMemory::over_reads(harness.reads.clone(), harness.writer()).expect("index opens"),
    );
    store.rebuild().await.expect("rebuild");

    let seen: Vec<String> = store
        .search_via_port(&SearchQuery::text("rehearsed"))
        .await
        .expect("search ok")
        .iter()
        .filter_map(|h| match h {
            Hit::Fact { fact, .. } => Some(fact.address().to_string()),
            _ => None,
        })
        .collect();
    // The positive first: "the retracted one is absent" passes identically
    // on a scan that indexed nothing at all.
    assert!(
        seen.contains(&stands.address().to_string()),
        "the claim that still stands is served: {seen:?}"
    );
    assert!(
        !seen.contains(&taken_back.address().to_string()),
        "the claim that was taken back is not: {seen:?}"
    );
    // **A claim the record moved past is served, below the one that stands.**
    // Only a taken-back claim is left out by default.
    let position = |address: &str| seen.iter().position(|seen| seen == address);
    let moved_past_at = position(&moved_past.address().to_string())
        .unwrap_or_else(|| panic!("the claim the record has moved past is served: {seen:?}"));
    let stands_at = position(&stands.address().to_string()).expect("stands, asserted above");
    assert!(
        stands_at < moved_past_at,
        "and it ranks below the claim that stands: {seen:?}"
    );
}

/// One run with one beat, owned by `bot` — the fixture the owner-scoping
/// cases are built from.
pub(super) fn run(id: &str, bot: &str, focus: &str, beat: &str) -> Told {
    Told {
        focus: focus.into(),
        ..run_of(id, bot, &[("e1", beat)])
    }
}

/// A run with named beats.
fn run_of(id: &str, bot: &str, beats: &[(&str, &str)]) -> Told {
    Told {
        id: id.into(),
        bot: bot.into(),
        focus: "the kiln slice".into(),
        beats: beats
            .iter()
            .map(|(id, text)| ((*id).into(), (*text).into()))
            .collect(),
    }
}

fn finds(index: &FullTextIndex, bot: &str, needle: &str) -> bool {
    index
        .search(&SearchQuery {
            text: Some(needle.into()),
            asked_by: Some(EntityId(bot.into())),
            ..SearchQuery::default()
        })
        .expect("search ok")
        .iter()
        .any(|h| matches!(h, Hit::Session { .. }))
}

mod derivation_after_rename;

mod kind_declarations;

mod read_through_reads;

// --- mail in the one list -------------------------------------------------

pub(super) fn message(
    id: &str,
    mailbox: &str,
    sender: &str,
    subject: Option<&str>,
    body: &str,
    state: MessageState,
) -> Message {
    Message {
        id: MessageId(id.into()),
        mailbox: MailboxName(mailbox.into()),
        body: body.into(),
        subject: subject.map(str::to_string),
        sender: sender.into(),
        sent_at: jiff::Timestamp::from_second(1_780_000_000).expect("a fixed instant"),
        state,
        notes: None,
        in_reply_to: None,
        taken_by: None,
        sender_mail_waiting_at_send: None,
        posted_by_session: None,
        superseded_by: None,
        supersedes: None,
    }
}

/// The ids of the messages a mail search returns for one distinctive word.
fn mail_ids_for(index: &FullTextIndex, needle: &str) -> Vec<String> {
    index
        .search(&asking_for_mail(needle))
        .expect("search ok")
        .iter()
        .filter_map(|h| match h {
            Hit::Message { message, .. } => Some(message.id.as_str().to_string()),
            _ => None,
        })
        .collect()
}

/// The ids of the facts a memory search returns for one distinctive word.
fn fact_ids_for(index: &FullTextIndex, needle: &str) -> Vec<String> {
    index
        .search(&SearchQuery::text(needle))
        .expect("search ok")
        .iter()
        .filter_map(|h| match h {
            Hit::Fact { fact, .. } => Some(fact.id.as_str().to_string()),
            _ => None,
        })
        .collect()
}

fn alpha_scan(content: &str) -> DocScan {
    scan(
        "doc-1",
        entity("person:alpha", "Alpha"),
        "",
        vec![fact("person:alpha", "f1", content, date(2026, 1, 1))],
    )
}

fn beta_scan() -> DocScan {
    scan(
        "doc-2",
        entity("person:beta", "Beta"),
        "",
        vec![fact(
            "person:beta",
            "f2",
            "unrelated axolotl",
            date(2026, 1, 1),
        )],
    )
}

/// **The version of tantivy the merge-warning filter was written against.**
/// [`is_the_benign_merge_race`] drops every warning from tantivy's segment
/// manager module, which is right only while that module raises just the two
/// warnings of the merge race. That is a fact about this version, and nothing
/// else would redden when the version moves.
const TANTIVY_READ_AT: &str = "0.26.2";

/// **A declaration changes what an already-scanned doc's fields answer.**
///
/// Two captures, no declaration in between: the scan's own fold is
/// newest-write-wins. Declare the key a counter and scan again with NOTHING else
/// written: the next whole scan reads the State as the declaration left it.
#[tokio::test]
async fn a_declaration_the_fold_holds_shows_in_the_next_whole_scan() {
    let harness = crate::testing::log_harness::LogHarness::boot(&Default::default(), &[]).await;
    let inner = &harness.writes;
    let alpha = EntityId::person("person:alpha");
    inner
        .add_entity(NewEntity::new(alpha.clone(), "Alpha", "user-named"))
        .await
        .expect("add ok")
        .written()
        .expect("not blocked");
    inner
        .capture(jojobot_domain::memory::testing::contract::state(NewFact {
            fields: BTreeMap::from([("laps".to_string(), "1".to_string())]),
            ..NewFact::about(alpha.clone(), "lap one", date(2026, 9, 1))
        }))
        .await
        .expect("capture ok")
        .written()
        .expect("not blocked");
    inner
        .capture(jojobot_domain::memory::testing::contract::state(NewFact {
            fields: BTreeMap::from([("laps".to_string(), "1".to_string())]),
            ..NewFact::about(alpha.clone(), "lap two", date(2026, 9, 2))
        }))
        .await
        .expect("capture ok")
        .written()
        .expect("not blocked");

    let indexed = harness.indexed().await;
    let scanned = indexed.rebuild_scanned().await.expect("the scan reads");
    let doc = scanned
        .iter()
        .find(|d| d.entity.as_ref().is_some_and(|e| e.id == alpha))
        .expect("alpha is scanned");
    assert_eq!(
        doc.fields.get("laps"),
        Some(&"1".to_string()),
        "undeclared, laps folds newest-write-wins: the second write alone"
    );

    inner
        .declare_type(
            DeclaredType::new(
                "running",
                vec![jojobot_domain::memory::types::Field::summing("laps")],
            ),
            None,
        )
        .await
        .expect("declare ok");

    // Nothing else was written since the first scan, so only the declaration
    // can change what the next whole scan reads.
    let scanned = indexed.rebuild_scanned().await.expect("the scan reads");
    let doc = scanned
        .iter()
        .find(|d| d.entity.as_ref().is_some_and(|e| e.id == alpha))
        .expect("alpha is scanned");
    assert_eq!(
        doc.fields.get("laps"),
        Some(&"2".to_string()),
        "declared a counter, the same two writes now sum to two"
    );
}
