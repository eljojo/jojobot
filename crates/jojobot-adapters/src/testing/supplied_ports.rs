//! Supplied values through the log handles. These restore the provisioned PORT assertions.
use crate::testing::log_harness::LogHarness;
use crate::testing::overlay_contract::{shipped_record, supplied};
use jiff::civil::{Date, date};
use jojobot_domain::memory::owned::{Provision, Provisions};
use jojobot_domain::memory::*;
use std::collections::BTreeMap;
const CORE: &str = "You answer in one line unless asked otherwise.";
async fn fresh(supply: &Provisions) -> LogHarness {
    LogHarness::boot(
        supply,
        &jojobot_domain::memory::kinds::shipped_declarations(),
    )
    .await
}
async fn resupply(store: LogHarness, supply: Provisions) -> LogHarness {
    LogHarness::boot_over(
        store.log().clone(),
        &supply,
        &jojobot_domain::memory::kinds::shipped_declarations(),
    )
    .await
}
fn state(mut fact: NewFact) -> NewFact {
    fact.sets = fact.fields.keys().cloned().collect();
    fact
}
fn other_caller() -> EntityId {
    EntityId("bot:sigma".into())
}
async fn add(store: &LogHarness, new: NewEntity) {
    store
        .writes
        .add_entity(new)
        .await
        .expect("the fixture is added")
        .written()
        .expect("the fixture is not blocked");
}
async fn capture(store: &LogHarness, fact: NewFact) -> Fact {
    store
        .writes
        .capture(fact)
        .await
        .expect("the fixture is captured")
        .written()
        .expect("the fixture is not blocked")
}
async fn read_back(store: &LogHarness, entity: &EntityId, id: &FactId) -> Fact {
    store
        .reads
        .recall(entity)
        .await
        .expect("the claims read")
        .into_iter()
        .find(|fact| &fact.id == id)
        .expect("the claim exists")
}
async fn the_operators_own_view(store: &LogHarness) {
    add(
        store,
        NewEntity::new(EntityId("view:my-week".into()), "The week", "the operator"),
    )
    .await;
}

async fn provisioned() -> (LogHarness, EntityId) {
    let bot = EntityId("bot:gamma".into());
    let store = fresh(&Provisions::default()).await;
    store
        .writes
        .add_entity(NewEntity::new(bot.clone(), "Gamma", "jojobot"))
        .await
        .expect("the identity is created")
        .written()
        .expect("an empty board blocks nothing");
    let over = resupply(
        store,
        Provisions::new(vec![Provision::prose(bot.clone(), CORE)]),
    )
    .await;
    (over, bot)
}

/// Judge PORT: composing_prose_and_naming_echoed_defaults_need_no_store.
/// Sabotage: make either helper list entities before answering from the State.
#[tokio::test]
async fn composing_prose_and_naming_echoed_defaults_need_no_store() {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    let bot = EntityId("bot:gamma".into());
    let other = EntityId("bot:delta".into());
    let seed = fresh(&Provisions::default()).await;
    add(&seed, NewEntity::new(bot.clone(), "Gamma", "fixture")).await;
    let store = resupply(
        seed,
        Provisions::new(vec![
            Provision::prose(bot.clone(), CORE),
            Provision::field(bot.clone(), "one_liner", "The disposable implementer."),
        ]),
    )
    .await;
    let listings = Arc::new(AtomicUsize::new(0));
    let counted = listings.clone();
    let over = store.reads.clone().with_read_fault(move |read| {
        if read == "list_entities" {
            counted.fetch_add(1, Ordering::SeqCst);
            return Err(MemoryError::Store("the listing is unavailable".into()));
        }
        Ok(())
    });

    let composed = over
        .composed_prose(&bot, "its own line")
        .await
        .expect("the prose the build ships is joined to the instance's without listing");
    assert!(
        composed.contains(CORE) && composed.contains("its own line"),
        "both halves are joined: {composed}"
    );
    assert_eq!(
        over.composed_prose(&other, " its own line ")
            .await
            .expect("a handle the build ships nothing for answers with its own text"),
        "its own line"
    );
    let sent = BTreeMap::from([(
        "one_liner".to_string(),
        "The disposable implementer.".to_string(),
    )]);
    assert_eq!(
        over.echoed_defaults(&bot, &sent)
            .await
            .expect("the defaults read"),
        vec!["one_liner".to_string()],
        "the key equal to the build's default is named without listing"
    );
    assert!(
        over.echoed_defaults(&other, &sent)
            .await
            .expect("the defaults read")
            .is_empty(),
        "a handle the build ships no default for names none"
    );
    assert_eq!(
        listings.load(Ordering::SeqCst),
        0,
        "the helpers never listed"
    );
    let refused = over.list_entities(None).await;
    assert!(
        matches!(refused, Err(MemoryError::Store(ref why)) if why == "the listing is unavailable"),
        "the same armed fault refuses a listing: {refused:?}"
    );
    assert_eq!(
        listings.load(Ordering::SeqCst),
        1,
        "the control reached the fault"
    );
}

/// Judge PORT: the_layer_forwards_the_keys_a_switched_store_holds_off_a_thing.
/// Sabotage: promote Own writes to Sets, or clear Computed on edit.
#[tokio::test]
async fn the_layer_forwards_the_keys_a_switched_store_holds_off_a_thing() {
    let over = resupply(fresh(&Provisions::default()).await, Provisions::new(vec![])).await;
    own_fields_stay_while_settings_and_computed_keys_reach(&over).await;
}

async fn read(store: &LogHarness, bot: &EntityId) -> String {
    store
        .reads
        .scan_entity(bot)
        .await
        .expect("the scan reads")
        .expect("the entity is there")
        .prose
}

/// Judge PORT: sending_a_read_back_is_refused_and_the_callers_own_text_lands.
/// Sabotage: duplicate the shipped half when composing the stored own page.
#[tokio::test]
async fn sending_a_read_back_is_refused_and_the_callers_own_text_lands() {
    let (store, bot) = provisioned().await;
    let round_trip = format!(
        "{}\n\nAnd Gamma files the weekly note.",
        read(&store, &bot).await
    );

    let refused = store
        .writes
        .set_prose(&bot, &round_trip, None)
        .await
        .expect_err("a write carrying the build's own half is refused");
    assert!(
        matches!(refused, MemoryError::RepeatsShipped),
        "the refusal says what is wrong rather than failing the store: {refused:?}",
    );

    store
        .writes
        .set_prose(&bot, "Gamma files the weekly note.", None)
        .await
        .expect("the same intent, sent as what is being added, lands");

    let read = read(&store, &bot).await;
    assert!(
        read.contains("files the weekly note"),
        "the caller's own text is stored: {read}",
    );
    assert_eq!(
        read.matches(CORE).count(),
        1,
        "…and the build's half is there exactly once, not stored a second time: {read}",
    );
}

/// Judge PORT: an_extension_survives_an_upgrade_that_changes_what_the_build_ships.
/// Sabotage: keep the previous supplied prose during supply reconciliation.
#[tokio::test]
async fn an_extension_survives_an_upgrade_that_changes_what_the_build_ships() {
    let (store, bot) = provisioned().await;
    store
        .writes
        .set_prose(&bot, "Gamma files the weekly note.", None)
        .await
        .expect("the operator writes their own layer");

    // The upgrade: a later build, over the same store, supplying different
    // text at the same address. Nothing migrates and nothing runs.
    const IMPROVED: &str = "You answer in one line, and you say when you are unsure.";
    let upgraded = resupply(
        store,
        Provisions::new(vec![Provision::prose(bot.clone(), IMPROVED)]),
    )
    .await;

    let read = read(&upgraded, &bot).await;
    assert!(
        read.contains(IMPROVED),
        "the later build's half reached an instance that was already running: {read}",
    );
    assert!(
        !read.contains(CORE),
        "…and the older build's half is gone rather than accumulated: {read}",
    );
    assert!(
        read.contains("files the weekly note"),
        "…while what the operator wrote is exactly where they left it: {read}",
    );
}

/// Judge PORT: an_edit_that_only_sets_lands_on_a_supplied_record_and_one_that_changes_its_source_does_not.
/// Sabotage: apply the companion before rejecting a forbidden source change.
#[tokio::test]
async fn an_edit_that_only_sets_lands_on_a_supplied_record_and_one_that_changes_its_source_does_not()
 {
    let supplied = Provisions::new(vec![shipped_record("loops")]);
    let over = resupply(fresh(&supplied.clone()).await, supplied).await;
    let id = EntityId("view:loops".into());
    let claim = |content: &str, key: &str| {
        let mut fact = NewFact::about(id.clone(), content, Date::constant(2026, 10, 12));
        fact.fields
            .insert(key.to_string(), "kept on top".to_string());
        fact.sets.insert(key.to_string());
        fact
    };

    let landed = over
        .writes
        .update_entity_with_claim(&id, EntityPatch::default(), claim("a note", "note"))
        .await
        .expect("a sets-only edit of a supplied record answers");
    match landed {
        Guarded::Written((entity, _)) => assert_eq!(entity.id, id),
        other => panic!("a sets-only edit lands on a supplied record: {other:?}"),
    }
    let held = over.reads.fields(&id).await.expect("fields read");
    assert_eq!(
        held.get("note").map(String::as_str),
        Some("kept on top"),
        "{held:?}"
    );
    assert_eq!(
        held.get("selects").map(String::as_str),
        Some("rhythm"),
        "what the build ships is still under it: {held:?}",
    );
    let listed = over
        .reads
        .list_entities(Some(EntityKind::VIEW))
        .await
        .expect("the listing reads");
    assert_eq!(
        listed.iter().filter(|entity| entity.id == id).count(),
        1,
        "the edit's claim gave the supplied record no second listing: {listed:?}",
    );

    let renamed = over
        .writes
        .update_entity_with_claim(
            &id,
            EntityPatch {
                source: Some("the operator".into()),
                ..Default::default()
            },
            claim("another note", "other"),
        )
        .await
        .expect("the refusal is an answer");
    assert!(
        matches!(renamed, Guarded::Blocked { ref attempted, .. } if attempted == &id),
        "a source beside the sets refuses the call: {renamed:?}",
    );
    let held = over.reads.fields(&id).await.expect("fields read");
    assert!(
        !held.contains_key("other"),
        "a refused edit writes none of its claim: {held:?}",
    );

    let elsewhere = over
        .writes
        .update_entity_with_claim(
            &id,
            EntityPatch::default(),
            NewFact::about(
                EntityId("view:ready".into()),
                "about another record",
                Date::constant(2026, 10, 12),
            ),
        )
        .await;
    assert!(
        matches!(elsewhere, Err(MemoryError::InvalidFact(_))),
        "a claim about another record is a malformed call: {elsewhere:?}",
    );
}

async fn with_two_supplied_and_a_stored_thing() -> LogHarness {
    let store = fresh(&supplied()).await;
    the_operators_own_view(&store).await;
    resupply(store, supplied()).await
}

/// Judge PORT: the_operator_names_a_supplied_record_and_every_read_shows_it.
/// Sabotage: omit the overlay name from scan_entity while retaining it in the listing.
#[tokio::test]
async fn the_operator_names_a_supplied_record_and_every_read_shows_it() {
    let over = with_two_supplied_and_a_stored_thing().await;
    overlay_names(&over).await;
}

/// Judge PORT: the_operators_name_faces_the_screen_and_source_and_crm_stay_the_builds.
/// Sabotage: skip the supplied-name collision guard.
#[tokio::test]
async fn the_operators_name_faces_the_screen_and_source_and_crm_stay_the_builds() {
    let over = with_two_supplied_and_a_stored_thing().await;
    let id = EntityId("view:loops".into());
    let taken = over
        .writes
        .update_entity(
            &id,
            EntityPatch {
                name: Some("The week".into()),
                ..Default::default()
            },
        )
        .await
        .expect("a refusal is an answer");
    let Guarded::Blocked { candidates, .. } = taken else {
        panic!("a name another thing answers to is blocked: {taken:?}");
    };
    assert!(
        candidates
            .iter()
            .any(|c| c.handle.as_str() == "view:my-week")
    );
    let after = over.reads.list_entities(None).await.expect("lists");
    assert_eq!(
        after.iter().find(|e| e.id == id).map(|e| e.name.as_str()),
        Some("The loops view"),
        "a refused name leaves the record as it was"
    );
    assert!(over.reads.recall(&id).await.expect("recall").is_empty());

    for patch in [
        EntityPatch {
            source: Some("the operator".into()),
            ..Default::default()
        },
        EntityPatch {
            crm: Some("card-1".into()),
            ..Default::default()
        },
    ] {
        let refused = over
            .writes
            .update_entity(&id, patch)
            .await
            .expect("answers");
        assert!(
            matches!(refused, Guarded::Blocked { .. }),
            "source and crm stay the build's: {refused:?}"
        );
    }
}

/// Judge PORT: merging_a_supplied_record_is_refused_and_a_stored_pair_still_merges.
/// Sabotage: allow a supplied identity as either merge side.
#[tokio::test]
async fn merging_a_supplied_record_is_refused_and_a_stored_pair_still_merges() {
    let store = fresh(&Provisions::default()).await;
    for id in ["thing:merge-spare", "thing:merge-kept"] {
        store
            .writes
            .add_entity(jojobot_domain::memory::NewEntity::new(
                EntityId(id.into()),
                id.split_once(':').map_or(id, |(_, slug)| slug),
                "the operator",
            ))
            .await
            .expect("the operator's own thing is created")
            .written()
            .expect("an empty board blocks nothing");
    }
    let over = resupply(store, Provisions::new(vec![shipped_record("loops")])).await;

    let as_folded = over
        .writes
        .merge(
            &EntityId("view:loops".into()),
            &EntityId("thing:merge-kept".into()),
            None,
            Date::constant(2026, 6, 13),
            &EntityId("bot:sigma".into()),
            None,
        )
        .await
        .expect_err("folding a supplied record away must be refused");
    assert!(
        matches!(&as_folded, MemoryError::SuppliedHandle { attempted } if attempted == "view:loops"),
        "the refusal says the supplied handle exists and has no row to move: {as_folded:?}",
    );

    let as_survivor = over
        .writes
        .merge(
            &EntityId("thing:merge-spare".into()),
            &EntityId("view:loops".into()),
            None,
            Date::constant(2026, 6, 13),
            &EntityId("bot:sigma".into()),
            None,
        )
        .await
        .expect_err("folding a stored thing into a supplied record must be refused");
    assert!(
        matches!(&as_survivor, MemoryError::SuppliedHandle { attempted } if attempted == "view:loops"),
        "the refusal says the same when the supplied handle is the survivor: {as_survivor:?}",
    );

    over.writes
        .merge(
            &EntityId("thing:merge-spare".into()),
            &EntityId("thing:merge-kept".into()),
            None,
            Date::constant(2026, 6, 13),
            &EntityId("bot:sigma".into()),
            None,
        )
        .await
        .expect("a fold of two stored things is still the decorator's to pass through");
}

fn shipped_view_with_inputs(slug: &str) -> jojobot_domain::memory::owned::Provision {
    let id = EntityId::new(EntityKind::VIEW, slug);
    jojobot_domain::memory::owned::Provision::record(
        Entity {
            folded_names: Vec::new(),
            id: id.clone(),
            kind: EntityKind::VIEW,
            name: format!("The {slug} view"),
            aliases: Vec::new(),
            source: "jojobot".into(),
            crm: None,
            parent: Some(EntityId("topic:all-rules".into())),
            boot: Default::default(),
            merged_into: None,
            badge: None,
            archived: None,
        },
        BTreeMap::from([
            ("selects".to_string(), "rhythm".to_string()),
            ("inputs".to_string(), "project".to_string()),
            ("order".to_string(), "position".to_string()),
            ("shows_keys".to_string(), "status,owner".to_string()),
        ]),
    )
}

async fn stored_over_supplied() -> LogHarness {
    let store = fresh(&Provisions::default()).await;
    let board = EntityId("view:loops".into());
    store
        .writes
        .add_entity(NewEntity::new(board.clone(), "Mine", "user-named"))
        .await
        .expect("the operator's row is created")
        .written()
        .expect("nothing shipped it yet");
    store
        .writes
        .capture(state(NewFact {
            fields: [
                ("selects".to_string(), "work".to_string()),
                ("where".to_string(), "status = now".to_string()),
            ]
            .into_iter()
            .collect(),
            ..NewFact::about(
                board,
                "what the operator selects",
                Date::constant(2026, 6, 2),
            )
        }))
        .await
        .expect("the operator's keys land")
        .written()
        .expect("nothing blocks them");
    for spare in ["view:due", "view:plan"] {
        store
            .writes
            .add_entity(NewEntity::new(EntityId(spare.into()), spare, "user-named"))
            .await
            .expect("the operator's other row is created")
            .written()
            .expect("nothing blocks it");
    }
    resupply(
        store,
        Provisions::new(vec![shipped_view_with_inputs("loops")]),
    )
    .await
}

/// Judge PORT: a_stored_row_at_a_supplied_handle_reads_back_only_its_own_keys.
/// Sabotage: fold whole-record defaults into a stored binding.
#[tokio::test]
async fn a_stored_row_at_a_supplied_handle_reads_back_only_its_own_keys() {
    let over = stored_over_supplied().await;
    let board = EntityId("view:loops".into());

    let keys = |m: BTreeMap<String, String>| m.keys().cloned().collect::<Vec<_>>();
    let read = over.reads.fields(&board).await.expect("fields read");
    assert_eq!(keys(read.clone()), ["selects", "where"], "{read:?}");
    assert_eq!(read.get("selects").map(String::as_str), Some("work"));
    let versioned = over.reads.backing(&board).await.expect("backing reads");
    assert_eq!(
        versioned.keys().map(String::as_str).collect::<Vec<_>>(),
        ["selects", "where"]
    );

    let echoed = over
        .reads
        .echoed_defaults(
            &board,
            &BTreeMap::from([("inputs".to_string(), "project".to_string())]),
        )
        .await
        .expect("echoed defaults read");
    assert!(
        echoed.is_empty(),
        "no default sits under a stored row, so none can be echoed: {echoed:?}"
    );

    let supplies = Provisions::new(vec![shipped_view_with_inputs("loops")]);
    let no_row = resupply(fresh(&supplies.clone()).await, supplies).await;
    let supplied = no_row.reads.fields(&board).await.expect("fields read");
    assert_eq!(
        keys(supplied),
        ["inputs", "order", "selects", "shows_keys"],
        "a supplied record with no stored row keeps every default",
    );
}

/// Judge PORT: a_stored_row_at_a_supplied_handle_stays_in_the_stored_listing, for the read that
/// survives it. **A stored row at a supplied handle is listed once**, under the stored name,
/// beside the operator's other rows: the supply identity under it is no second row.
/// Sabotage: list the supply identity as a row of its own.
#[tokio::test]
async fn a_stored_row_at_a_supplied_handle_is_listed_once_under_its_stored_name() {
    let over = stored_over_supplied().await;
    let listed = over
        .reads
        .list_entities(None)
        .await
        .expect("the list reads");
    let at_handle: Vec<_> = listed
        .iter()
        .filter(|entity| entity.id.as_str() == "view:loops")
        .collect();
    assert_eq!(at_handle.len(), 1, "one row at the handle: {at_handle:?}");
    assert_eq!(
        at_handle[0].name, "Mine",
        "the stored name is the listed one"
    );
    let handles: Vec<&str> = listed
        .iter()
        .map(|entity| entity.id.as_str())
        .filter(|handle| handle.starts_with("view:"))
        .collect();
    for spare in ["view:due", "view:plan"] {
        assert!(
            handles.contains(&spare),
            "{spare} stays listed: {handles:?}"
        );
    }
}

/// Judge PORT: a_stored_row_at_a_supplied_handle_takes_edit_rename_archive_and_restore.
/// Sabotage: treat a stored collision as protected supply on archive.
#[tokio::test]
async fn a_stored_row_at_a_supplied_handle_takes_edit_rename_archive_and_restore() {
    let over = stored_over_supplied().await;
    let board = EntityId("view:loops".into());

    let edited = over
        .writes
        .update_entity(
            &board,
            EntityPatch {
                name: Some("Mine, edited".into()),
                ..Default::default()
            },
        )
        .await
        .expect("the edit reaches the store");
    assert!(
        matches!(edited, Guarded::Written(ref e) if e.name == "Mine, edited"),
        "{edited:?}"
    );

    let archived = over
        .writes
        .archive_entity(&board, "retired", None)
        .await
        .expect("the archive reaches the store");
    assert!(archived.archived.is_some(), "{archived:?}");
    let (restored, _, _) = over
        .writes
        .restore_entity(&board, None, None)
        .await
        .expect("the restore reaches the store");
    assert!(restored.archived.is_none(), "{restored:?}");

    let renamed = over
        .writes
        .rename_entity(
            &board,
            &EntityId("view:urgent-things".into()),
            None,
            Date::constant(2026, 6, 13),
            jojobot_domain::memory::Override::none(),
            None,
        )
        .await
        .expect("the rename reaches the store");
    assert!(
        matches!(renamed, Guarded::Written(ref e) if e.id == EntityId("view:urgent-things".into())),
        "{renamed:?}"
    );

    let still_supplied = resupply(
        fresh(&Provisions::default()).await,
        Provisions::new(vec![shipped_view_with_inputs("loops")]),
    )
    .await;
    assert!(matches!(
        still_supplied
            .writes
            .archive_entity(&board, "x", None)
            .await,
        Err(MemoryError::SuppliedHandle { attempted }) if attempted == board.as_str()
    ));
    assert!(matches!(
        still_supplied
            .writes
            .restore_entity(&board, None, None)
            .await,
        Err(MemoryError::SuppliedHandle { .. })
    ));
}

/// Judge PORT: a_stored_row_at_a_supplied_handle_merges_and_takes_a_named_edit_with_a_claim.
/// Sabotage: refuse a stored collision as a merge survivor.
#[tokio::test]
async fn a_stored_row_at_a_supplied_handle_merges_and_takes_a_named_edit_with_a_claim() {
    let over = stored_over_supplied().await;
    let board = EntityId("view:loops".into());
    let caller = EntityId("bot:sigma".into());

    over.writes
        .merge(
            &EntityId("view:due".into()),
            &board,
            None,
            Date::constant(2026, 6, 13),
            &caller,
            None,
        )
        .await
        .expect("the stored row is a survivor like any other");
    over.writes
        .merge(
            &board,
            &EntityId("view:plan".into()),
            None,
            Date::constant(2026, 6, 13),
            &caller,
            None,
        )
        .await
        .expect("the stored row folds away like any other");

    let over = stored_over_supplied().await;
    let edited = over
        .writes
        .update_entity_with_claim(
            &board,
            EntityPatch {
                name: Some("Mine again".into()),
                ..Default::default()
            },
            NewFact::about(
                board.clone(),
                "renamed by hand",
                Date::constant(2026, 6, 14),
            ),
        )
        .await
        .expect("the paired edit reaches the store");
    assert!(
        matches!(edited, Guarded::Written((ref e, _)) if e.name == "Mine again"),
        "{edited:?}"
    );
}

/// Judge PORT: a_supplied_field_default_sits_under_what_the_operator_wrote.
/// Sabotage: let the default overwrite an own field in fields.
#[tokio::test]
async fn a_supplied_field_default_sits_under_what_the_operator_wrote() {
    let store = fresh(&Provisions::default()).await;
    let bot = EntityId("bot:gamma".into());
    store
        .writes
        .add_entity(NewEntity::new(bot.clone(), "Gamma", "jojobot"))
        .await
        .expect("the identity is created")
        .written()
        .expect("an empty board blocks nothing");
    let over = resupply(
        store,
        Provisions::new(vec![Provision::field(
            bot.clone(),
            "one_liner",
            "The disposable implementer.",
        )]),
    )
    .await;

    let before = over.reads.fields(&bot).await.expect("fields read");
    assert_eq!(
        before.get("one_liner").map(String::as_str),
        Some("The disposable implementer."),
        "the shipped default answers when the operator wrote nothing: {before:?}",
    );

    over.writes
        .capture(state(NewFact {
            fields: [(
                "one_liner".to_string(),
                "Files the weekly note.".to_string(),
            )]
            .into_iter()
            .collect(),
            ..NewFact::about(
                bot.clone(),
                "gamma's own one-liner",
                Date::constant(2026, 4, 18),
            )
        }))
        .await
        .expect("capture ok")
        .written()
        .expect("nothing collides");

    let after = over.reads.fields(&bot).await.expect("fields read");
    assert_eq!(
        after.get("one_liner").map(String::as_str),
        Some("Files the weekly note."),
        "the operator's own write replaces the default rather than sitting beside it: {after:?}",
    );
}

async fn scanned_fields(
    over: &LogHarness,
    bot: &EntityId,
) -> (BTreeMap<String, String>, BTreeMap<String, String>) {
    let one = over
        .reads
        .scan_entity(bot)
        .await
        .expect("the entity scans")
        .expect("the thing is there");
    let listed = over
        .reads
        .scan()
        .await
        .expect("everything scans")
        .into_iter()
        .find(|doc| doc.entity.as_ref().is_some_and(|e| &e.id == bot))
        .expect("the thing is listed");
    (one.fields, listed.fields)
}

/// Judge PORT: a_scan_carries_a_supplied_field_default_under_what_the_operator_wrote.
/// Sabotage: retain the default in document_scan after an own field write.
#[tokio::test]
async fn a_scan_carries_a_supplied_field_default_under_what_the_operator_wrote() {
    let store = fresh(&Provisions::default()).await;
    let bot = EntityId("bot:gamma".into());
    store
        .writes
        .add_entity(NewEntity::new(bot.clone(), "Gamma", "jojobot"))
        .await
        .expect("the identity is created")
        .written()
        .expect("an empty board blocks nothing");
    let over = resupply(
        store,
        Provisions::new(vec![Provision::field(
            bot.clone(),
            "one_liner",
            "The disposable implementer.",
        )]),
    )
    .await;
    let (one, listed) = scanned_fields(&over, &bot).await;
    for fields in [&one, &listed] {
        assert_eq!(
            fields.get("one_liner").map(String::as_str),
            Some("The disposable implementer."),
            "the shipped default is in the scan: {fields:?}",
        );
    }

    over.writes
        .capture(state(NewFact {
            fields: [(
                "one_liner".to_string(),
                "Files the weekly note.".to_string(),
            )]
            .into_iter()
            .collect(),
            ..NewFact::about(
                bot.clone(),
                "gamma's own one-liner",
                Date::constant(2026, 4, 18),
            )
        }))
        .await
        .expect("capture ok")
        .written()
        .expect("nothing collides");
    let (one, listed) = scanned_fields(&over, &bot).await;
    for fields in [&one, &listed] {
        assert_eq!(
            fields.get("one_liner").map(String::as_str),
            Some("Files the weekly note."),
            "the operator's write replaces the default in the scan: {fields:?}",
        );
    }
}

/// Judge PORT: an_echoed_default_is_named_and_frozen_while_an_unwritten_key_still_follows_it.
/// Sabotage: replace an explicitly echoed field during supply reconciliation.
#[tokio::test]
async fn an_echoed_default_is_named_and_frozen_while_an_unwritten_key_still_follows_it() {
    let store = fresh(&Provisions::default()).await;
    let bot = EntityId("bot:gamma".into());
    store
        .writes
        .add_entity(NewEntity::new(bot.clone(), "Gamma", "jojobot"))
        .await
        .expect("the identity is created")
        .written()
        .expect("an empty board blocks nothing");
    let over = resupply(
        store,
        Provisions::new(vec![
            Provision::field(bot.clone(), "one_liner", "The disposable implementer."),
            Provision::field(bot.clone(), "boot", "on-demand"),
            Provision::field(bot.clone(), "role", "dev"),
        ]),
    )
    .await;

    // The caller sends one_liner equal to today's default (the echo,
    // whether deliberate or an accidental round trip) and boot as a real
    // customisation that happens to differ from today's default.
    let sent = BTreeMap::from([
        (
            "one_liner".to_string(),
            "The disposable implementer.".to_string(),
        ),
        ("boot".to_string(), "always-on".to_string()),
    ]);
    let echoed = over
        .reads
        .echoed_defaults(&bot, &sent)
        .await
        .expect("echoed defaults read");
    assert_eq!(
        echoed,
        vec!["one_liner".to_string()],
        "only the key that equals today's default is named, never the customisation: \
         {echoed:?}",
    );

    over.writes
        .capture(state(NewFact {
            fields: sent,
            ..NewFact::about(
                bot.clone(),
                "gamma's own fields, one of them a deliberate match on today's default",
                Date::constant(2026, 4, 18),
            )
        }))
        .await
        .expect("capture ok")
        .written()
        .expect("nothing collides");

    // The upgrade: a later build, over the same store, shipping different
    // defaults for all three keys. Nothing migrates and nothing runs.
    let upgraded = resupply(
        over,
        Provisions::new(vec![
            Provision::field(bot.clone(), "one_liner", "An upgraded one-liner."),
            Provision::field(bot.clone(), "boot", "always-on-by-default"),
            Provision::field(bot.clone(), "role", "senior-dev"),
        ]),
    )
    .await;

    let after = upgraded.reads.fields(&bot).await.expect("fields read");
    assert_eq!(
        after.get("one_liner").map(String::as_str),
        Some("The disposable implementer."),
        "the echoed value stays exactly what was written, through an upgrade that changed \
         the default: {after:?}",
    );
    assert_eq!(
        after.get("boot").map(String::as_str),
        Some("always-on"),
        "the real customisation is unaffected by the upgrade: {after:?}",
    );
    assert_eq!(
        after.get("role").map(String::as_str),
        Some("senior-dev"),
        "a key nobody ever wrote keeps following the default, wherever it moves: {after:?}",
    );

    // The comparison is live, not a memory taken at capture time: sending
    // the ONE echoed value again after the upgrade no longer names it,
    // because it no longer equals what this build ships today.
    let sent_again = BTreeMap::from([(
        "one_liner".to_string(),
        "The disposable implementer.".to_string(),
    )]);
    let echoed_after_upgrade = upgraded
        .reads
        .echoed_defaults(&bot, &sent_again)
        .await
        .expect("echoed defaults read");
    assert!(
        echoed_after_upgrade.is_empty(),
        "a value that no longer matches any current default must not be named: \
         {echoed_after_upgrade:?}",
    );
}

/// Judge PORT: a_record_the_build_ships_answers_like_a_stored_one_and_is_owned_by_the_build.
/// Sabotage: omit supply identities from typed listing.
#[tokio::test]
async fn a_record_the_build_ships_answers_like_a_stored_one_and_is_owned_by_the_build() {
    // **Both halves told the same set**, as the binary wires it: the store
    // below has to see the supplied record when its own gate asks what
    // exists, and a fixture telling only the layer above is a fixture
    // poorer than the deployment it stands for.
    let supplied = Provisions::new(vec![shipped_record("loops")]);
    let over = resupply(fresh(&supplied.clone()).await, supplied).await;
    let id = EntityId("view:loops".into());

    assert!(
        over.reads
            .list_entities(Some(EntityKind::VIEW))
            .await
            .expect("the listing reads")
            .iter()
            .any(|e| e.id == id),
        "a supplied record is in the listing its kind answers",
    );
    assert_eq!(
        over.reads
            .fields(&id)
            .await
            .expect("the keys read")
            .get("selects"),
        Some(&"rhythm".to_string()),
        "…and it carries the keys the build gave it",
    );
    assert_eq!(
        over.reads
            .scan_entity(&id)
            .await
            .expect("the scan reads")
            .expect("the record is there")
            .entity
            .map(|e| e.name),
        Some("The loops view".to_string()),
        "…and it scans like a document",
    );
    assert!(
        over.reads
            .recall(&id)
            .await
            .expect("recall is not a miss")
            .is_empty(),
        "…and recalling it is an empty page rather than an absence",
    );
}

/// Judge PORT: a_stored_things_scan_answers_like_a_supplied_ones.
/// Sabotage: return no document for a stored entity.
#[tokio::test]
async fn a_stored_things_scan_answers_like_a_supplied_ones() {
    let supplied = Provisions::new(vec![shipped_record("loops")]);
    let over = resupply(fresh(&supplied.clone()).await, supplied).await;

    let stored_id = EntityId("thing:contract-scan-stored".into());
    over.writes
        .add_entity(NewEntity::new(
            stored_id.clone(),
            "Scan Stored",
            "user-named",
        ))
        .await
        .expect("add_entity should succeed")
        .written()
        .expect("nothing collides with it");
    assert_eq!(
        over.reads
            .scan_entity(&stored_id)
            .await
            .expect("the scan reads")
            .expect("the record is there")
            .entity
            .map(|e| e.name),
        Some("Scan Stored".to_string()),
        "a stored thing must scan through this layer exactly as a supplied one does",
    );

    let supplied_id = EntityId("view:loops".into());
    assert_eq!(
        over.reads
            .scan_entity(&supplied_id)
            .await
            .expect("the scan reads")
            .expect("the record is there")
            .entity
            .map(|e| e.name),
        Some("The loops view".to_string()),
        "…and the supplied record still scans beside it",
    );
}

/// Judge PORT: a_key_set_on_a_supplied_record_scans_beside_the_fields_the_build_ships.
/// Sabotage: append a second supplied document instead of folding the own setting.
#[tokio::test]
async fn a_key_set_on_a_supplied_record_scans_beside_the_fields_the_build_ships() {
    let supplied = Provisions::new(vec![shipped_record("loops")]);
    let over = resupply(fresh(&supplied.clone()).await, supplied).await;
    let stored_id = EntityId("thing:contract-scan-stored".into());
    over.writes
        .add_entity(NewEntity::new(
            stored_id.clone(),
            "Scan Stored",
            "user-named",
        ))
        .await
        .expect("add_entity should succeed")
        .written()
        .expect("nothing collides with it");
    let supplied_id = EntityId("view:loops".into());

    for subject in [&stored_id, &supplied_id] {
        let mut fact = NewFact::about(
            subject.clone(),
            "a measurement",
            jiff::civil::date(2026, 10, 12),
        );
        fact.fields
            .insert("answer_99".to_string(), "found me".to_string());
        fact.sets.insert("answer_99".to_string());
        over.writes
            .capture(fact)
            .await
            .expect("the capture lands")
            .written()
            .expect("nothing blocks it");
    }

    let scanned = over.reads.scan().await.expect("the scan reads");
    for subject in [&stored_id, &supplied_id] {
        let docs: Vec<&search::DocScan> = scanned
            .iter()
            .filter(|doc| {
                doc.entity.as_ref().map(|e| &e.id) == Some(subject)
                    || doc.doc_id == subject.to_string()
            })
            .collect();
        assert_eq!(docs.len(), 1, "{subject} scans as one document: {docs:?}");
        assert_eq!(
            docs[0].entity.as_ref().map(|e| &e.id),
            Some(subject),
            "{subject}'s document names its entity"
        );
        assert_eq!(
            docs[0].fields.get("answer_99").map(String::as_str),
            Some("found me"),
            "{subject}'s document holds the key written onto it: {:?}",
            docs[0].fields
        );
    }
    assert_eq!(
        scanned
            .iter()
            .find(|doc| doc.entity.as_ref().map(|e| &e.id) == Some(&supplied_id))
            .and_then(|doc| doc.fields.get("selects"))
            .map(String::as_str),
        Some("rhythm"),
        "…and the supplied record keeps the fields the build ships"
    );
}

/// The listing of a stored thing and a supplied one, by kind and unfiltered.
/// Sabotage: ignore the kind filter in the served listing.
#[tokio::test]
async fn an_existing_thing_appears_in_its_kinds_listing_stored_and_supplied() {
    let supplied = Provisions::new(vec![shipped_record("loops")]);
    let over = resupply(fresh(&supplied.clone()).await, supplied).await;
    let stored = fresh(&Provisions::default()).await;
    let id = EntityId("thing:contract-listed-thing".into());
    add(&stored, NewEntity::new(id.clone(), "Listed", "user-named")).await;
    assert_listing(&stored, id).await;
    assert_listing(&over, EntityId("view:loops".into())).await;
}

/// Judge PORT: a_claim_on_a_supplied_record_is_in_its_one_document_over_the_fake.
/// Sabotage: assign a different doc_id to scan_entity than whole scan.
#[tokio::test]
async fn a_claim_on_a_supplied_record_is_in_its_one_document_over_the_fake() {
    let supplied = Provisions::new(vec![shipped_record("loops")]);
    let over = resupply(fresh(&supplied.clone()).await, supplied).await;
    a_claim_on_a_supplied_record_is_in_its_one_document(&over).await;
}

/// **A claim takes new words and the read serves them, on a record the build
/// supplies and on a stored thing.** Sabotage: the edit keeps the content the
/// claim held.
#[tokio::test]
async fn a_claim_on_a_supplied_or_stored_record_takes_new_words() {
    let supplied = Provisions::new(vec![shipped_record("loops")]);
    let over = resupply(fresh(&supplied.clone()).await, supplied).await;
    let stored = EntityId("thing:alpha".into());
    over.writes
        .add_entity(NewEntity::new(stored.clone(), "Alpha", "fixture"))
        .await
        .expect("the thing is added")
        .written()
        .expect("nothing blocks it");
    for record in [EntityId("view:loops".into()), stored] {
        let written = over
            .writes
            .capture(NewFact::about(
                record.clone(),
                "before the edit",
                date(2026, 5, 22),
            ))
            .await
            .expect("a claim is a write the gate allows")
            .written()
            .expect("nothing blocks it");
        let edited = over
            .writes
            .update_fact(
                &written.address(),
                FactPatch {
                    content: Some("after the edit".to_string()),
                    provenance: Some(Provenance::Inference),
                    ..Default::default()
                },
                &other_caller(),
            )
            .await
            .expect("the edit is a write the gate allows")
            .written()
            .expect("nothing blocks it");
        assert_eq!(edited.content, "after the edit", "{record}");
        let recalled = over.reads.recall(&record).await.expect("recall answers");
        assert!(
            recalled
                .iter()
                .any(|fact| fact.id == written.id && fact.content == "after the edit"),
            "the new words are what the read serves of {record}: {recalled:?}"
        );
    }
}

/// Judge PORT: a_stored_row_under_a_supplied_handle_stays_one_document_with_its_claims.
/// Sabotage: shadow a stored binding with the incoming supply identity.
#[tokio::test]
async fn a_stored_row_under_a_supplied_handle_stays_one_document_with_its_claims() {
    let shipped = EntityId("view:loops".into());
    let store = fresh(&Provisions::default()).await;
    store
        .writes
        .add_entity(NewEntity::new(
            shipped.clone(),
            "Stored Loops",
            "user-named",
        ))
        .await
        .expect("the operator wrote it first")
        .written()
        .expect("nothing shipped it yet");
    let claim = store
        .writes
        .capture(state(NewFact::about(
            shipped.clone(),
            "a stored zarbleflux habit",
            jiff::civil::date(2026, 6, 2),
        )))
        .await
        .expect("the claim lands")
        .written()
        .expect("nothing blocks it");
    let over = resupply(store, Provisions::new(vec![shipped_record("loops")])).await;

    let whole = over.reads.scan().await.expect("the scan reads");
    let mine: Vec<_> = whole
        .iter()
        .filter(|d| d.entity.as_ref().is_some_and(|e| e.id == shipped))
        .collect();
    assert_eq!(
        mine.len(),
        1,
        "one document, not a stored one and a supplied one"
    );
    assert_eq!(mine[0].title, "Stored Loops", "the stored row wins");
    assert!(
        mine[0].facts.iter().any(|f| f.address() == claim.address()),
        "the stored document keeps its claim: {:?}",
        mine[0].facts,
    );
    let one = over
        .reads
        .scan_entity(&shipped)
        .await
        .expect("the one-document read answers")
        .expect("the document exists");
    assert_eq!(one.title, "Stored Loops", "scan_entity agrees");
}

/// Judge PORT: a_build_that_stops_supplying_leaves_the_operators_text_alone.
/// Sabotage: erase the own page while retiring its provision.
#[tokio::test]
async fn a_build_that_stops_supplying_leaves_the_operators_text_alone() {
    let (store, bot) = provisioned().await;
    store
        .writes
        .set_prose(&bot, "Gamma files the weekly note.", None)
        .await
        .expect("the operator writes their own layer");

    let dropped = resupply(store, Provisions::default()).await;
    assert_eq!(read(&dropped, &bot).await, "Gamma files the weekly note.");
}

/// Judge PORT: the_claim_beside_a_retraction_or_an_edit_cannot_set_the_overlay_keys.
/// Sabotage: commit a retraction before rejecting its overlay-key companion.
#[tokio::test]
async fn the_claim_beside_a_retraction_cannot_set_the_overlay_keys() {
    use jojobot_domain::memory::FactStatus;
    let keys = jojobot_domain::memory::owned::OVERLAY_NAME;
    let id = EntityId("thing:merge-kept".into());
    let day = Date::constant(2026, 6, 13);
    let caller = EntityId("bot:sigma".into());
    let store = fresh(&Provisions::default()).await;
    store
        .writes
        .add_entity(jojobot_domain::memory::NewEntity::new(
            id.clone(),
            "merge-kept",
            "the operator",
        ))
        .await
        .expect("the operator's own thing is created")
        .written()
        .expect("an empty board blocks nothing");
    let mut addresses = Vec::new();
    for words in [
        "to take back",
        "to edit",
        "to edit again",
        "to take back too",
    ] {
        let made = store
            .writes
            .capture(NewFact::about(id.clone(), words, day))
            .await
            .expect("a claim lands")
            .written()
            .expect("nothing blocks it");
        addresses.push(made.address());
    }
    let over = resupply(store, Provisions::new(vec![shipped_record("loops")])).await;
    let beside = |words: &str, overlay: bool| {
        let mut claim = NewFact::about(id.clone(), words, day);
        if overlay {
            claim.fields.insert(keys.to_string(), "Sneaked".to_string());
            claim.sets.insert(keys.to_string());
        }
        claim
    };

    let retract = over
        .writes
        .retract_with_claim(
            &addresses[0],
            None,
            day,
            &caller,
            None,
            beside("beside", true),
        )
        .await;
    assert!(
        matches!(retract, Err(MemoryError::InvalidFact(_))),
        "a retraction whose claim sets the overlay's key is refused: {retract:?}"
    );
    let held = over.reads.recall(&id).await.expect("recall reads");
    assert!(
        held.iter().all(|fact| fact.status == FactStatus::Active),
        "nothing was taken back or edited: {held:?}"
    );
    assert!(
        held.iter().all(|fact| fact.content != "beside"),
        "no companion landed: {held:?}"
    );

    over.writes
        .retract_with_claim(
            &addresses[3],
            None,
            day,
            &caller,
            None,
            beside("beside", false),
        )
        .await
        .expect("a plain companion passes through")
        .written()
        .expect("nothing blocks it");
}

/// Judge PORT: the_claim_beside_a_retraction_or_an_edit_cannot_set_the_overlay_keys, for the
/// edit. The write handle has no edit with a companion claim, so an edit whose patch sets the
/// overlay key is the case left. Sabotage: commit the edit before the overlay-key refusal.
#[tokio::test]
async fn the_claim_beside_an_edit_cannot_set_the_overlay_keys() {
    use jojobot_domain::memory::{FactPatch, FactStatus};
    let keys = jojobot_domain::memory::owned::OVERLAY_NAME;
    let id = EntityId("thing:merge-kept".into());
    let day = Date::constant(2026, 6, 13);
    let caller = EntityId("bot:sigma".into());
    let store = fresh(&Provisions::default()).await;
    store
        .writes
        .add_entity(jojobot_domain::memory::NewEntity::new(
            id.clone(),
            "merge-kept",
            "the operator",
        ))
        .await
        .expect("the operator's own thing is created")
        .written()
        .expect("an empty board blocks nothing");
    let mut addresses = Vec::new();
    for words in [
        "to take back",
        "to edit",
        "to edit again",
        "to take back too",
    ] {
        let made = store
            .writes
            .capture(NewFact::about(id.clone(), words, day))
            .await
            .expect("a claim lands")
            .written()
            .expect("nothing blocks it");
        addresses.push(made.address());
    }
    let over = resupply(store, Provisions::new(vec![shipped_record("loops")])).await;
    let mut patch = FactPatch::default();
    patch.fields.insert(keys.to_string(), "Sneaked".to_string());
    let edit_patch = over.writes.update_fact(&addresses[2], patch, &caller).await;
    assert!(
        matches!(edit_patch, Err(MemoryError::InvalidFact(_))),
        "an edit whose patch sets the overlay's key is refused: {edit_patch:?}"
    );
    let held = over.reads.recall(&id).await.expect("recall reads");
    assert!(
        held.iter().all(|fact| fact.status == FactStatus::Active),
        "nothing was taken back or edited: {held:?}"
    );
}

async fn overlay_names(over: &LogHarness) {
    let id = EntityId("view:loops".into());
    let before = over.reads.list_entities(None).await.expect("lists");
    assert_eq!(
        before.iter().find(|e| e.id == id).map(|e| e.name.as_str()),
        Some("The loops view"),
        "before any update the record is the build's"
    );

    let written = over
        .writes
        .update_entity(
            &id,
            EntityPatch {
                name: Some("Weekly rounds".into()),
                aliases: Some(vec!["Rounds".into()]),
                ..Default::default()
            },
        )
        .await
        .expect("a name and aliases on a supplied record answer");
    match written {
        Guarded::Written(entity) => {
            assert_eq!(entity.name, "Weekly rounds");
            assert_eq!(entity.aliases, vec!["Rounds".to_string()]);
            assert_eq!(entity.source, "jojobot", "source stays the build's");
        }
        other => panic!("the operator's name lands on a supplied record: {other:?}"),
    }

    let listed = over.reads.list_entities(None).await.expect("lists");
    let there = listed.iter().find(|e| e.id == id).expect("still listed");
    assert_eq!(there.name, "Weekly rounds", "the listing shows it");
    assert_eq!(there.aliases, vec!["Rounds".to_string()]);
    let document = over
        .reads
        .scan_entity(&id)
        .await
        .expect("scan_entity reads")
        .expect("the supplied record has a document");
    assert_eq!(document.title, "Weekly rounds", "the document's title");
    assert_eq!(
        document.entity.as_ref().map(|e| e.aliases.clone()),
        Some(vec!["Rounds".to_string()]),
        "the document's entity"
    );
    let scanned = over.reads.scan().await.expect("scan reads");
    assert!(
        scanned.iter().any(|d| d
            .entity
            .as_ref()
            .is_some_and(|e| e.id == id && e.name == "Weekly rounds")),
        "the scan the index ingests carries it"
    );
    let held = over.reads.fields(&id).await.expect("fields read");
    assert!(
        held.keys()
            .all(|key| !jojobot_domain::memory::owned::is_overlay_key(key)),
        "a reader never sees the keys the overlay is stored under: {held:?}"
    );
    assert_eq!(held.get("selects").map(String::as_str), Some("rhythm"));
    let backing = over.reads.backing(&id).await.expect("backing reads");
    let ages = over.reads.field_ages(&id).await.expect("ages read");
    assert!(
        backing
            .keys()
            .chain(ages.keys.keys())
            .all(|key| !jojobot_domain::memory::owned::is_overlay_key(key)),
        "no read of the fields shows the keys the overlay is stored under: {backing:?} {ages:?}"
    );
    assert_eq!(
        over.reads.recall(&id).await.expect("recall reads").len(),
        1,
        "the overlay is one claim on the record"
    );

    // The near-miss screen reads the same names a listing does.
    let created = over
        .writes
        .add_entity(jojobot_domain::memory::NewEntity::new(
            EntityId("view:rounds".into()),
            "Rounds",
            "the operator",
        ))
        .await
        .expect("a creation answers");
    assert!(
        matches!(created, Guarded::Blocked { ref candidates, .. } if candidates.iter().any(|c| c.handle == id)),
        "a new thing under the operator's alias is blocked, naming the record: {created:?}"
    );
    let old = over
        .writes
        .add_entity(jojobot_domain::memory::NewEntity::new(
            EntityId("view:lantern".into()),
            "The loops view",
            "the operator",
        ))
        .await
        .expect("a creation answers");
    assert!(
        matches!(old, Guarded::Written(_)),
        "the shipped name no longer belongs to the record once the operator named it: {old:?}"
    );

    // The screen an edit of a stored thing faces reads the same names.
    let taken = over
        .writes
        .update_entity(
            &EntityId("view:my-week".into()),
            EntityPatch {
                name: Some("Rounds".into()),
                ..Default::default()
            },
        )
        .await
        .expect("an edit answers");
    assert!(
        matches!(taken, Guarded::Blocked { ref candidates, .. } if candidates.iter().any(|c| c.handle == id)),
        "a stored thing renamed onto the operator's alias is blocked, naming the record: {taken:?}"
    );

    // A second update moves the name and leaves the aliases.
    over.writes
        .update_entity(
            &id,
            EntityPatch {
                name: Some("Rounds weekly".into()),
                ..Default::default()
            },
        )
        .await
        .expect("answers")
        .written()
        .expect("lands");
    let again = over.reads.list_entities(None).await.expect("lists");
    let there = again.iter().find(|e| e.id == id).expect("listed");
    assert_eq!(
        (there.name.as_str(), there.aliases.clone()),
        ("Rounds weekly", vec!["Rounds".to_string()])
    );
}

async fn own_fields_stay_while_settings_and_computed_keys_reach(store: &LogHarness) {
    let thing = EntityId("thing:contract-stays".into());
    add(
        store,
        NewEntity::new(thing.clone(), "Contract Stays", "contract-fixture"),
    )
    .await;
    let pairs = |pairs: &[(&str, &str)]| -> std::collections::BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    };
    let named = |keys: &[&str]| -> std::collections::BTreeSet<String> {
        keys.iter().map(|k| k.to_string()).collect()
    };
    let claim = capture(
        store,
        NewFact {
            fields: pairs(&[("own_key", "o"), ("set_key", "s"), ("computed_key", "c")]),
            sets: named(&["set_key"]),
            derived: named(&["computed_key"]),
            session: Some("session-stays".to_string()),
            ..NewFact::about(thing.clone(), "three keys, three ways", date(2026, 9, 1))
        },
    )
    .await;
    let held = store.reads.fields(&thing).await.expect("fields read");
    assert!(
        !held.contains_key("own_key"),
        "an own field stays on its record: {held:?}"
    );
    assert_eq!(held["set_key"], "s", "a setting reaches the thing");
    assert_eq!(
        held["computed_key"], "c",
        "a key jojobot computed reaches the thing"
    );
    assert_eq!(
        read_back(store, &thing, &claim.id).await.fields,
        pairs(&[("own_key", "o"), ("set_key", "s"), ("computed_key", "c")]),
        "the claim carries all three",
    );

    // **A computed key written again, on the same record, goes on reaching**,
    // and an own field written again goes on staying.
    store
        .writes
        .update_fact(
            &claim.address(),
            FactPatch {
                fields: pairs(&[("own_key", "o2"), ("computed_key", "c2")]),
                derived: named(&["computed_key"]),
                session: Some("session-stays".to_string()),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect("the patch lands")
        .written()
        .expect("nothing blocks it");
    let held = store.reads.fields(&thing).await.expect("fields read");
    assert_eq!(held["computed_key"], "c2", "the rewritten key reached");
    assert!(!held.contains_key("own_key"), "{held:?}");

    // **The store says which keys of the record it holds off the thing**, from the
    // class it kept: the own field, and neither the setting nor the computed key.
    // Every decorator over a store forwards this read or answers the empty default.
    assert_eq!(
        store
            .reads
            .keys_kept_off_the_thing(&claim.address())
            .await
            .expect("the record's classes read"),
        named(&["own_key"]),
        "the keys held off the thing",
    );
}

async fn a_claim_on_a_supplied_record_is_in_its_one_document(served: &LogHarness) {
    let shipped = EntityId("view:loops".into());
    let person = EntityId("person:kyle".into());
    add(
        served,
        NewEntity::new(person.clone(), "Kyle", "contract-fixture"),
    )
    .await;
    let about_shipped = capture(
        served,
        state(NewFact::about(
            shipped.clone(),
            "read at dawn, a zarbleflux habit",
            date(2026, 6, 2),
        )),
    )
    .await;
    let about_person = capture(
        served,
        state(NewFact::about(
            person.clone(),
            "keeps a quuxwort jar",
            date(2026, 6, 2),
        )),
    )
    .await;

    let whole = served.reads.scan().await.expect("the scan reads");
    for (handle, claim, other) in [
        (&shipped, &about_shipped, &about_person),
        (&person, &about_person, &about_shipped),
    ] {
        let by_scan: Vec<_> = whole
            .iter()
            .filter(|d| d.entity.as_ref().is_some_and(|e| &e.id == handle))
            .collect();
        assert_eq!(
            by_scan.len(),
            1,
            "{handle} is not exactly one document in the scan: {:?}",
            by_scan.iter().map(|d| &d.doc_id).collect::<Vec<_>>(),
        );
        let by_entity = served
            .reads
            .scan_entity(handle)
            .await
            .expect("the one-document read answers")
            .unwrap_or_else(|| panic!("{handle} has no document by scan_entity"));
        assert_eq!(
            by_entity.doc_id, by_scan[0].doc_id,
            "the two routes name {handle}'s document differently",
        );
        for (route, doc) in [("scan", by_scan[0]), ("scan_entity", &by_entity)] {
            assert!(
                doc.facts.iter().any(|f| f.address() == claim.address()),
                "{handle}'s document by {route} does not carry its own claim: {:?}",
                doc.facts,
            );
            assert!(
                !doc.facts.iter().any(|f| f.address() == other.address()),
                "{handle}'s document by {route} carries a claim about something else",
            );
        }
    }
}

async fn assert_listing(store: &LogHarness, existing: EntityId) {
    let kind = existing.kind().expect("an existing handle names a kind");
    assert!(
        store
            .reads
            .list_entities(Some(kind))
            .await
            .expect("list_entities should succeed")
            .iter()
            .any(|e| e.id == existing),
        "the existing thing must appear in its kind's listing: {existing}",
    );
    assert!(
        store
            .reads
            .list_entities(None)
            .await
            .expect("list_entities should succeed")
            .iter()
            .any(|e| e.id == existing),
        "the existing thing must appear in the unfiltered listing: {existing}",
    );
    // **The negative half of the same read**: a kind nothing here answers
    // to selects nothing, stored or supplied — a listing that returned
    // everything regardless of the filter would pass the assertions above
    // for the wrong reason.
    let other = if kind == EntityKind::THING {
        EntityKind::PERSON
    } else {
        EntityKind::THING
    };
    assert!(
        store
            .reads
            .list_entities(Some(other))
            .await
            .expect("list_entities should succeed")
            .iter()
            .all(|e| e.id != existing),
        "the existing thing appeared under a kind it does not answer to: {existing}",
    );
}

/// Judge PORT: every_claim_write_screens_overlay_keys. A route is one verb of the write handle
/// that takes caller fields; the merge and the edit with a companion claim have no verb on the
/// log, so they are not routes. Sabotage: drop the overlay-key refusal of one route and its row
/// turns red, which names the route.
#[tokio::test]
async fn every_claim_write_screens_overlay_keys() {
    use jojobot_domain::app::{AppPrincipal, AppSpec, DeployEvent, authorize};
    use jojobot_domain::memory::owned::OVERLAY_NAME;

    let day = Date::constant(2026, 6, 13);
    let caller = EntityId("bot:sigma".into());
    let kept = EntityId("thing:merge-kept".into());
    let thread = EntityId("thread:contract-deploys".into());
    let principal = AppPrincipal::from_spec(
        &AppSpec {
            name: "springfield-ci".into(),
            operation: "record_deploy_event".into(),
            thread: thread.to_string(),
            kind: "event".into(),
            keys: vec!["commit".into()],
            operations: vec![],
            revoked: false,
        },
        &jojobot_domain::app::hash_token(&jojobot_domain::app::mint_token()),
    )
    .expect("a plain grant");
    let event = authorize(
        &principal,
        &DeployEvent {
            attempt_id: "run-1".into(),
            fields: [("commit".into(), "abc1234".into())].into(),
        },
    )
    .expect("inside the grant")
    .into_event("record_deploy_event", "2026-06-13T12:00:00Z".into(), day);

    for route in [
        "add_entity_with_first_claim",
        "update_entity_with_claim",
        "capture",
        "update_fact",
        "retract_with_claim",
        "record_app_event",
    ] {
        let store = fresh(&Provisions::default()).await;
        for (id, name) in [(&kept, "merge-kept"), (&thread, "contract-deploys")] {
            add(&store, NewEntity::new(id.clone(), name, "the operator")).await;
        }
        let original = capture(&store, NewFact::about(kept.clone(), "original", day)).await;
        let over = resupply(store, Provisions::new(vec![shipped_record("loops")])).await;
        let plain = NewFact::about(kept.clone(), "beside", day);
        let mut claim = plain.clone();
        claim.fields.insert(OVERLAY_NAME.into(), "Sneaked".into());
        claim.sets.insert(OVERLAY_NAME.into());
        let patch = FactPatch {
            fields: claim.fields.clone(),
            sets: claim.sets.clone(),
            ..FactPatch::default()
        };
        let address = original.address();

        let refused = match route {
            "add_entity_with_first_claim" => {
                claim.subject = event.entity.id.clone();
                over.writes
                    .add_entity_with_first_claim(event.entity.clone(), claim)
                    .await
                    .map(|_| ())
            }
            "update_entity_with_claim" => over
                .writes
                .update_entity_with_claim(&kept, EntityPatch::default(), claim)
                .await
                .map(|_| ()),
            "capture" => over.writes.capture(claim).await.map(|_| ()),
            "update_fact" => over
                .writes
                .update_fact(&address, patch, &caller)
                .await
                .map(|_| ()),
            "retract_with_claim" => over
                .writes
                .retract_with_claim(&address, None, day, &caller, None, claim)
                .await
                .map(|_| ()),
            "record_app_event" => {
                let mut event = event.clone();
                event
                    .first
                    .fields
                    .insert(OVERLAY_NAME.into(), "Sneaked".into());
                event.first.sets.insert(OVERLAY_NAME.into());
                over.writes.record_app_event(event).await.map(|_| ())
            }
            _ => unreachable!("the table names every route"),
        };
        assert!(
            matches!(refused, Err(MemoryError::InvalidFact(_))),
            "{route} must screen caller fields before it writes: {refused:?}"
        );
        assert!(
            over.reads
                .list_entities(Some(EntityKind::EVENT))
                .await
                .expect("lists")
                .is_empty(),
            "the refused write created no event"
        );
        match route {
            "add_entity_with_first_claim" => {
                let mut first = plain.clone();
                first.subject = event.entity.id.clone();
                over.writes
                    .add_entity_with_first_claim(event.entity.clone(), first)
                    .await
                    .expect("plain first claim passes")
                    .written()
                    .expect("the entity and claim landed");
            }
            "update_entity_with_claim" => {
                over.writes
                    .update_entity_with_claim(&kept, EntityPatch::default(), plain.clone())
                    .await
                    .expect("plain companion passes")
                    .written()
                    .expect("the edit and claim landed");
            }
            "capture" => {
                over.writes
                    .capture(plain.clone())
                    .await
                    .expect("plain claim passes")
                    .written()
                    .expect("the claim landed");
            }
            "update_fact" => {
                over.writes
                    .update_fact(
                        &address,
                        FactPatch {
                            content: Some("beside".into()),
                            ..FactPatch::default()
                        },
                        &caller,
                    )
                    .await
                    .expect("plain patch passes")
                    .written()
                    .expect("the patch landed");
            }
            "retract_with_claim" => {
                over.writes
                    .retract_with_claim(&address, None, day, &caller, None, plain.clone())
                    .await
                    .expect("plain retraction companion passes")
                    .written()
                    .expect("the retraction and claim landed");
            }
            "record_app_event" => {
                over.writes
                    .record_app_event(event.clone())
                    .await
                    .expect("plain event passes through")
                    .landed()
                    .expect("the refusal did not spend the attempt");
            }
            _ => unreachable!("the table names every route"),
        }
        let (subject, content) = if route == "add_entity_with_first_claim" {
            (&event.entity.id, "beside")
        } else if route == "record_app_event" {
            (&event.entity.id, event.first.content.as_str())
        } else {
            (&kept, "beside")
        };
        assert!(
            over.reads
                .recall(subject)
                .await
                .expect("plain write is readable")
                .iter()
                .any(|fact| fact.content == content),
            "{route} must land its own plain input"
        );
    }
}
