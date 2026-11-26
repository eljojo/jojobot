//! **The cases the fold's tests held over a fake, run over a log world.** Each case writes
//! through the write handle and reads through the reads of a log, the path the served process
//! runs, and states what it expects as values; none compares with a store.

use std::collections::BTreeMap;

use jiff::civil::date;
use jojobot_domain::memory::owned::Provisions;
use jojobot_domain::memory::testing::contract;
use jojobot_domain::memory::types::{DeclaredType, Field, ValueType};
use jojobot_domain::memory::{EntityId, EntityPatch, Memory, NewEntity, NewFact, Override};

use super::log_harness::LogHarness;
use super::log_memory::LogMemory;

fn person(slug: &str) -> EntityId {
    EntityId::person(format!("person:{slug}"))
}

async fn world() -> (LogHarness, LogMemory) {
    let shipped = jojobot_domain::memory::kinds::shipped_declarations();
    let harness = LogHarness::boot(&Provisions::default(), &shipped).await;
    let port = LogMemory::of(&harness);
    (harness, port)
}

async fn add(port: &LogMemory, id: &EntityId, name: &str) {
    port.add_entity(NewEntity::new(id.clone(), name, "user-named"))
        .await
        .expect("add ok")
        .written()
        .expect("not blocked");
}

async fn say(port: &LogMemory, about: &EntityId, words: &str, day: i8, field: (&str, &str)) {
    port.capture(contract::state(NewFact {
        fields: BTreeMap::from([(field.0.to_string(), field.1.to_string())]),
        ..NewFact::about(about.clone(), words, date(2026, 9, day))
    }))
    .await
    .expect("capture ok")
    .written()
    .expect("not blocked");
}

/// Judge report row: fold/tests.rs `merge_moves_the_fold_to_the_survivor`. **A merge moves
/// fields, not only claims.** The survivor's key starts reading. The case no longer holds that
/// the folded handle reads no key: over the log that handle forwards to the survivor.
#[tokio::test]
async fn a_merge_moves_the_fields_to_the_survivor_over_the_log() {
    let (_world, port) = world().await;
    let (alpha, beta) = (person("alpha"), person("beta"));
    add(&port, &alpha, "Alpha").await;
    add(&port, &beta, "Beta").await;
    say(
        &port,
        &alpha,
        "alpha's own due date",
        1,
        ("due_on", "2026-09-14"),
    )
    .await;
    port.merge(
        &alpha,
        &beta,
        Some("same thing"),
        date(2026, 9, 10),
        &person("gamma"),
        None,
    )
    .await
    .expect("merge ok");

    // Over the log the folded handle forwards to its survivor, so the fields read under it are
    // the survivor's: the key is not lost with the folded thing, and it is not held twice.
    assert_eq!(
        port.fields(&alpha).await.expect("fields ok"),
        port.fields(&beta).await.expect("fields ok"),
        "the folded handle answers what its survivor holds"
    );
    let listed = port.list_entities(None).await.expect("lists");
    assert_eq!(
        listed
            .iter()
            .find(|row| row.id == alpha)
            .and_then(|row| row.merged_into.clone()),
        Some(beta.clone()),
        "the folded row forwards to its survivor"
    );
    assert_eq!(
        port.fields(&beta).await.expect("fields ok").get("due_on"),
        Some(&"2026-09-14".to_string()),
        "the survivor holds what moved"
    );
}

/// Judge report row: fold/tests.rs `the_fold_forwards_the_keys_a_switched_store_holds_off_a_thing`.
#[tokio::test]
async fn own_fields_stay_off_the_thing_and_settings_reach_it_over_the_log() {
    let (_world, port) = world().await;
    contract::own_fields_stay_while_settings_and_computed_keys_reach(&port).await;
}

/// Judge report row: fold/tests.rs `declaring_a_counter_changes_what_the_same_two_writes_already_fold_to`.
/// Two writes read newest-only, then as their sum once the key is declared a counter, with no
/// write after the declaration.
#[tokio::test]
async fn declaring_a_counter_changes_what_the_same_two_writes_already_fold_to_over_the_log() {
    let (_world, port) = world().await;
    let alpha = person("alpha");
    add(&port, &alpha, "Alpha").await;
    say(&port, &alpha, "lap one", 1, ("laps", "1")).await;
    say(&port, &alpha, "lap two", 2, ("laps", "1")).await;
    assert_eq!(
        port.fields(&alpha).await.expect("fields ok").get("laps"),
        Some(&"1".to_string()),
        "undeclared, laps folds newest-write-wins: the second write alone"
    );
    port.declare_type(
        DeclaredType::new("running", vec![Field::summing("laps")]),
        None,
    )
    .await
    .expect("declare ok");
    assert_eq!(
        port.fields(&alpha).await.expect("fields ok").get("laps"),
        Some(&"2".to_string()),
        "declared a counter, the same two writes sum to two"
    );
}

/// Judge report row: fold/tests.rs `a_rename_drops_the_old_handles_entry_so_it_answers_current_data`.
/// A read under the old handle after a rename and a later write answers what the thing holds
/// now, not what it held before the rename.
#[tokio::test]
async fn an_old_handle_answers_current_data_after_a_rename_over_the_log() {
    let (_world, port) = world().await;
    let (alpha, gamma) = (person("alpha"), person("gamma"));
    add(&port, &alpha, "Alpha").await;
    say(&port, &alpha, "before the rename", 1, ("due_on", "before")).await;
    assert_eq!(
        port.fields(&alpha).await.expect("fields ok").get("due_on"),
        Some(&"before".to_string())
    );
    port.rename_entity(
        &alpha,
        &gamma,
        None,
        date(2026, 9, 2),
        Override::none(),
        None,
    )
    .await
    .expect("rename ok")
    .written()
    .expect("not blocked");
    say(&port, &gamma, "after the rename", 3, ("due_on", "after")).await;
    assert_eq!(
        port.fields(&alpha).await.expect("fields ok").get("due_on"),
        Some(&"after".to_string()),
        "the old handle resolves through history to current data"
    );
}

/// Judge report row: fold/tests.rs `a_rename_drops_the_cached_fields_that_name_the_old_handle`.
/// A field that names a renamed thing is served under the handle the thing wears now.
#[tokio::test]
async fn a_field_naming_a_renamed_thing_reads_the_new_handle_over_the_log() {
    let (_world, port) = world().await;
    port.declare_type(
        DeclaredType::new(
            "fold-pointing",
            vec![Field::new("friend", ValueType::Reference)],
        ),
        None,
    )
    .await
    .expect("the type is declared");
    let (alpha, gamma, holder) = (person("alpha"), person("gamma"), person("kenny"));
    add(&port, &alpha, "Alpha").await;
    add(&port, &holder, "Kenny").await;
    say(
        &port,
        &holder,
        "has a friend",
        1,
        ("friend", &alpha.to_string()),
    )
    .await;
    assert_eq!(
        port.fields(&holder).await.expect("fields ok").get("friend"),
        Some(&alpha.to_string())
    );
    port.rename_entity(
        &alpha,
        &gamma,
        None,
        date(2026, 9, 2),
        Override::none(),
        None,
    )
    .await
    .expect("rename ok")
    .written()
    .expect("not blocked");
    assert_eq!(
        port.fields(&holder).await.expect("fields ok").get("friend"),
        Some(&gamma.to_string()),
        "the holder names the friend by the handle it wears now"
    );
}

/// The links the two referring cases read: two holders of the friend field point at alpha, one
/// at beta, and gamma has no holder.
async fn a_world_with_links() -> (LogHarness, LogMemory) {
    let (harness, port) = world().await;
    port.declare_type(
        DeclaredType::new(
            "fill-pointing",
            vec![Field::new("friend", ValueType::Reference)],
        ),
        None,
    )
    .await
    .expect("the type is declared");
    let (kenny, stan) = (person("kenny"), person("stan"));
    for (id, name) in [
        (person("alpha"), "Alpha"),
        (person("beta"), "Beta"),
        (person("gamma"), "Gamma"),
        (kenny.clone(), "Kenny"),
        (stan.clone(), "Stan"),
    ] {
        add(&port, &id, name).await;
    }
    for (holder, friend) in [
        (&kenny, person("alpha")),
        (&stan, person("alpha")),
        (&stan, person("beta")),
    ] {
        say(
            &port,
            holder,
            "has a friend",
            1,
            ("friend", &friend.to_string()),
        )
        .await;
    }
    (harness, port)
}

/// Judge report rows: fold/tests.rs `entity_writes_patch_referring_without_asking_for_unchanged_names`
/// and `entity_writes_keep_referring_lists_equal_to_the_store`. **An entity change keeps the
/// records that point at a thing, and in the order they were held, in every list; a claim written
/// with an entity change adds its links; a rename moves the list to the new handle.**
#[tokio::test]
async fn entity_writes_keep_the_records_pointing_at_a_thing_over_the_log() {
    let (_world, port) = a_world_with_links().await;
    let (alpha, beta, gamma) = (person("alpha"), person("beta"), person("gamma"));
    let (stan, milhouse, butters, marjorine) = (
        person("stan"),
        person("milhouse"),
        person("butters"),
        person("marjorine"),
    );
    let baseline = port.referring_to(&alpha).await.expect("answers");
    assert_eq!(baseline.len(), 2, "two holders point at alpha");
    assert_eq!(port.referring_to(&beta).await.expect("answers").len(), 1);
    assert!(port.referring_to(&gamma).await.expect("answers").is_empty());

    add(&port, &milhouse, "Milhouse").await;
    port.update_entity(
        &stan,
        EntityPatch {
            source: Some("entity-parity".into()),
            ..EntityPatch::default()
        },
    )
    .await
    .expect("update ok")
    .written()
    .expect("update lands");
    assert_eq!(
        port.referring_to(&alpha).await.expect("answers"),
        baseline,
        "an add and a metadata edit leave the holders and their order as they were"
    );
    port.archive_entity(&stan, "set aside", None)
        .await
        .expect("archive ok");
    port.restore_entity(&stan, None, None)
        .await
        .expect("restore ok");
    port.set_prose(&stan, "A friend's page.", None)
        .await
        .expect("prose ok");
    assert_eq!(
        port.referring_to(&alpha).await.expect("answers"),
        baseline,
        "an archive, a restore and a page leave the holders and their order as they were"
    );

    port.add_entity_with_first_claim(
        NewEntity::new(butters.clone(), "Butters", "user-named"),
        contract::state(NewFact {
            fields: BTreeMap::from([("friend".into(), alpha.to_string())]),
            ..NewFact::about(butters, "has a friend", date(2026, 9, 2))
        }),
    )
    .await
    .expect("add with claim ok")
    .written()
    .expect("first claim lands");
    assert_eq!(
        port.referring_to(&alpha).await.expect("answers").len(),
        3,
        "a creation with its first claim adds a holder"
    );
    port.update_entity_with_claim(
        &stan,
        EntityPatch {
            source: Some("entity-with-claim".into()),
            ..EntityPatch::default()
        },
        contract::state(NewFact {
            fields: BTreeMap::from([("friend".into(), gamma.to_string())]),
            ..NewFact::about(stan.clone(), "another friend", date(2026, 9, 3))
        }),
    )
    .await
    .expect("edit with claim ok")
    .written()
    .expect("edit with claim lands");
    assert_eq!(
        port.referring_to(&gamma).await.expect("answers").len(),
        1,
        "an edit with a claim adds the claim's link"
    );
    port.rename_entity(
        &gamma,
        &marjorine,
        None,
        date(2026, 9, 4),
        Override::none(),
        None,
    )
    .await
    .expect("rename ok")
    .written()
    .expect("rename lands");
    assert_eq!(
        port.referring_to(&marjorine).await.expect("answers").len(),
        1,
        "the holder follows the rename to the new handle"
    );
}

/// Judge report row: the prose case of the deleted fold refresh file, `a_prose_write_is_served_as_a_fold_filled_anew_serves_it`.
/// **A page written onto a thing is served as a State rebuilt from the log serves it.** After
/// `set_prose` the document read of the thing carries the exact prose, and a second world booted
/// over the same log, as a restart does, serves the same document.
#[tokio::test]
async fn a_prose_write_is_served_as_a_state_rebuilt_from_the_log_serves_it() {
    let shipped = jojobot_domain::memory::kinds::shipped_declarations();
    let live = LogHarness::boot(&Provisions::default(), &shipped).await;
    let port = LogMemory::of(&live);
    let alpha = person("alpha");
    add(&port, &alpha, "Alpha").await;
    port.set_prose(&alpha, "walks the quokka at dawn", None)
        .await
        .expect("prose lands");

    let restarted =
        LogHarness::boot_over(live.log().clone(), &Provisions::default(), &shipped).await;
    let served = port.scan_entity(&alpha).await.expect("scan ok");
    let anew = LogMemory::of(&restarted)
        .scan_entity(&alpha)
        .await
        .expect("scan ok");
    assert_eq!(
        served.as_ref().map(|doc| doc.prose.clone()),
        anew.as_ref().map(|doc| doc.prose.clone()),
        "the prose differs between the live State and one rebuilt from the log"
    );
    assert_eq!(
        served.map(|doc| doc.prose).as_deref(),
        Some("walks the quokka at dawn")
    );
}
