use super::support::{add, capture, edit, ensure, other_caller, state};
use super::*;
use crate::memory::THOUGHT_BODY_CAP;

/// Add an entity the guard is expected to **refuse first** — the way a
/// caller really gets one made: read the refusal, take the token it minted,
/// come again with it.
///
/// The token is read out of the answer rather than made up beside it. A
/// setup line that mints its own token proves nothing about the store it is
/// setting up, and would pass on one that accepts any string.
pub(super) async fn add_over_the_screen(store: &LogMemory, new: NewEntity) -> Entity {
    let id = new.id.clone();
    let Guarded::Blocked {
        attempted,
        candidates,
    } = store
        .add_entity(new.clone())
        .await
        .expect("add_entity should succeed")
    else {
        panic!("{id} was expected to hit the near-miss screen and did not");
    };
    store
        .add_entity(NewEntity {
            override_token: Some(guard::override_token(&attempted, &candidates)),
            // Asked for only where the refusal rests on the name alone, so a
            // refusal on the spelling is still lifted by the token it minted.
            override_reason: candidates
                .iter()
                .any(|m| m.reason.needs_a_reason())
                .then(|| "a different thing that shares the name".to_string()),
            ..new
        })
        .await
        .expect("add_entity should succeed")
        .written()
        .unwrap_or_else(|| panic!("the refusal's own token must let {id} through"))
}

/// Fetch the fact the store returned from `capture`, read back by id.
pub(super) async fn read_back(store: &LogMemory, subject: &EntityId, id: &FactId) -> Fact {
    store
        .recall(subject)
        .await
        .expect("recall should succeed")
        .into_iter()
        .find(|f| &f.id == id)
        .unwrap_or_else(|| panic!("recall must return the captured fact (id {id})"))
}

/// **The claim an address names, or nothing** — followed the ordinary way,
/// through a recall of the doc the address points into.
///
/// This is what "a pointer resolves" means to a caller: it has an address
/// and nothing else, so it goes to the home and looks for the id. **It
/// re-computes no part of the answer** — a case that worked out for itself
/// where a claim ought to have ended up would stay green over a store that
/// put it somewhere else.
pub(super) async fn claim_at(store: &LogMemory, address: &FactAddress) -> Option<Fact> {
    store
        .recall(&address.home)
        .await
        .ok()
        .and_then(|facts| facts.into_iter().find(|f| f.id == address.local))
}

/// **What the thing IS**, read the way the served answer reads it: one
/// dense row, folded, off the store rather than off records the caller
/// folded for itself.
pub(super) async fn thing_fields(
    store: &LogMemory,
    id: &EntityId,
) -> std::collections::BTreeMap<String, String> {
    graph::walk(
        &crate::memory::testing::reads_of(store),
        &[],
        &graph::GraphQuery {
            select: graph::Selection {
                subject: Some(id.clone()),
                ..graph::Selection::default()
            },
            include: graph::Include {
                facts: false,
                prose: false,
                stood_for: false,
                counted: false,
                status: None,
            },
            follow: None,
            history: None,
            masked: Default::default(),
        },
    )
    .await
    .expect("a handle is a selection")
    .objects
    .first()
    .unwrap_or_else(|| panic!("a walk from {id} must answer with the thing itself"))
    .fields
    .clone()
}

/// One entity out of the store's own listing — the read path for entities.
pub(super) async fn read_entity(store: &LogMemory, id: &EntityId) -> Entity {
    store
        .list_entities(None)
        .await
        .expect("list_entities should succeed")
        .into_iter()
        .find(|e| &e.id == id)
        .unwrap_or_else(|| panic!("list_entities must return {id}"))
}

// --- facts (slice 1, still binding) --------------------------------------

/// Every field survives capture→recall unchanged and byte-identical —
/// `derived_from` included, since it is a fact field like any other and
/// this is the one test that pins ALL of them at once.
pub async fn preserves_all_fields(store: &LogMemory) {
    let subject = EntityId::person("person:contract-fields");
    // A claim that is really there: `derived_from` names one, and naming
    // one that does not exist is refused rather than stored.
    let source = capture(
        store,
        NewFact::about(subject.clone(), "mentioned the café", date(2026, 3, 8)),
    )
    .await
    .address();
    assert_eq!(
        source.to_string(),
        "person:contract-fields#f1",
        "the first claim on an entity is addressed f1, and that address is what a link carries"
    );
    let new = NewFact {
        app_stamp: None,
        subject: subject.clone(),
        content: "prefers a café table".into(),
        details: Some("mentioned it twice".into()),
        provenance: Provenance::Testimony,
        standing: Some(Standing::Open),
        status: FactStatus::Active,
        recorded_at: date(2026, 3, 9),
        happened_at: Some(date(2026, 3, 7)),
        happened_through: Some(date(2026, 3, 8)),
        edge: None,
        fields: [("seats".to_string(), "2".to_string())]
            .into_iter()
            .collect(),
        refs: vec![subject.clone()],
        derived_from: Some(source.clone()),
        stale_after: None,
        receipt: None,
        drop: None,
        drop_because: None,
        borrow: false,
        aged_before: None,
        session: None,
        written_by_bot: None,
        sets: Default::default(),
        derived: Default::default(),
        verb_labels: Default::default(),
        also_written: Vec::new(),
        must_override: None,
        must_day: None,
    };
    let captured = capture(store, new).await;
    assert_eq!(captured.subject, subject);
    assert_eq!(captured.content, "prefers a café table");
    assert_eq!(captured.details.as_deref(), Some("mentioned it twice"));
    assert_eq!(captured.provenance, Provenance::Testimony);
    assert_eq!(captured.standing, Standing::Open);
    assert_eq!(captured.recorded_at, date(2026, 3, 9));
    // **The two dates are stored apart and neither takes the other's
    // value.** A store that kept one column would answer this with the
    // claim's own day and look correct until somebody read it.
    assert_eq!(captured.happened_at, Some(date(2026, 3, 7)));
    assert_eq!(captured.happened_through, Some(date(2026, 3, 8)));
    assert_eq!(captured.fields.get("seats").map(String::as_str), Some("2"));
    assert_eq!(captured.refs, vec![subject.clone()]);
    assert_eq!(captured.derived_from, Some(source));

    let seen = read_back(store, &subject, &captured.id).await;
    assert_eq!(seen, captured);
}

/// Two distinct captures are both recallable, each under its own id.
pub async fn multiple_facts_all_recallable(store: &LogMemory) {
    let subject = EntityId::person("person:contract-multi");
    let a = capture(
        store,
        NewFact::about(subject.clone(), "plays go", date(2026, 7, 1)),
    )
    .await;
    let b = capture(
        store,
        NewFact::about(subject.clone(), "learning Rust", date(2026, 7, 2)),
    )
    .await;
    assert_ne!(a.id, b.id, "each fact must get its own id");
    assert_eq!(read_back(store, &subject, &a.id).await.content, "plays go");
    assert_eq!(
        read_back(store, &subject, &b.id).await.content,
        "learning Rust"
    );
}

/// **A store with no entity write and no claim write still answers its write
/// summary, naming no latest moment, and the summary moves when a claim is
/// written.**
///
/// The summary reads an aggregate over each log, and a store is free to answer
/// an aggregate over a table with no row in it with no row at all. **That reads
/// as an error to a caller that expects one row**, and the first read of a new
/// store is the one a refresh makes. **It has to run before any case writes**,
/// so the contract lists it first.
///
/// **The count is not pinned to zero here**: a layer that answers from memory
/// counts the times its image changed, which is one after it is filled. A store
/// whose summary counts its write log pins zero where it is built. **Paired in
/// the same case with a write**: no moment above is only worth something beside
/// a count that moves.
pub async fn the_write_summary_of_a_store_with_no_writes_answers_and_names_no_moment(
    store: &LogMemory,
) {
    let Some(empty) = store
        .write_summary()
        .await
        .expect("a store with nothing written answers its summary")
    else {
        // A store that offers no cheap signal has nothing to say here.
        return;
    };
    assert_eq!(
        empty.entities.1, None,
        "a store that wrote no entity names no moment: {empty:?}"
    );
    assert_eq!(
        empty.facts.1, None,
        "a store that wrote no claim names no moment: {empty:?}"
    );

    capture(
        store,
        NewFact::about(
            EntityId::person("person:contract-summary"),
            "the summary moves",
            date(2026, 7, 1),
        ),
    )
    .await;
    let written = store
        .write_summary()
        .await
        .expect("the summary reads after a write")
        .expect("a store that offered the signal still does");
    assert!(
        written.facts.0 > empty.facts.0,
        "a claim was written and the summary counts no more than before: {empty:?} then {written:?}"
    );
}

/// Facts about one entity never leak into another's recall — each subject's
/// facts are isolated (a per-entity doc, in the real adapter).
pub async fn subjects_are_isolated(store: &LogMemory) {
    let solo = EntityId::person("person:contract-solo");
    let duet = EntityId::person("person:contract-duet");
    capture(
        store,
        NewFact::about(solo.clone(), "solo fact", date(2026, 7, 1)),
    )
    .await;
    capture(
        store,
        NewFact::about(duet.clone(), "duet fact", date(2026, 7, 1)),
    )
    .await;

    let solo_facts = store.recall(&solo).await.expect("recall solo");
    assert!(
        solo_facts.iter().all(|f| f.subject == solo),
        "recall(solo) must only return solo's facts"
    );
    assert!(solo_facts.iter().any(|f| f.content == "solo fact"));
    assert!(
        !solo_facts.iter().any(|f| f.content == "duet fact"),
        "duet's fact must not appear under solo"
    );
}

/// Recalling an entity nobody ever created is a MISS — `UnknownEntity`,
/// naming the attempt with the near candidates that explain it — never an
/// empty success. An empty page and a nonexistent entity are different
/// facts, and the production smoke test caught them dressed identically: a
/// caller told a bad handle "reads fine, no facts" can never repair it.
/// An entity that EXISTS with no facts still recalls empty, and nothing is
/// created either way.
pub async fn recall_unknown_is_a_miss_not_an_empty_page(store: &LogMemory) {
    let never = EntityId::person("person:contract-never-captured");
    let err = store
        .recall(&never)
        .await
        .expect_err("an unknown entity must not read as an empty page");
    match &err {
        MemoryError::UnknownEntity { attempted, .. } => {
            assert_eq!(attempted, &never.to_string());
        }
        other => panic!("expected UnknownEntity, got {other:?}"),
    }

    // A typo'd handle explains itself: the miss carries its neighbour.
    let real = EntityId::person("person:contract-orient");
    ensure(store, &real).await;
    let typo = EntityId::person("person:contract-orjent");
    let err = store
        .recall(&typo)
        .await
        .expect_err("a typo'd handle is a miss");
    match &err {
        MemoryError::UnknownEntity { nearest, .. } => {
            assert!(
                nearest.iter().any(|m| m.handle == real),
                "the near candidate must surface: {err:?}"
            );
        }
        other => panic!("expected UnknownEntity, got {other:?}"),
    }

    // Exists-but-empty is the OTHER case, and it still reads fine.
    let facts = store
        .recall(&real)
        .await
        .expect("an existing entity's empty page reads");
    assert!(
        facts.is_empty(),
        "no facts were created along the way: {facts:?}"
    );
}

// --- the entity model ----------------------------------------------------

/// A fact can be about any kind that memory owns, not just people — and
/// each lands in its own home, addressable under its own handle.
///
/// ⛔️ **`session` is the exception, and it is a real one rather than a gap
/// in this case.** A session is addressable so a bot can ask the graph
/// about its own past runs, and it is written through the session verbs
/// alone: its life is a state machine — bound to its bot, wrapped once and
/// never reopened, only an abandoned run walking back — that a memory write
/// would step straight past. **Selectable is not writable, and this kind is
/// where those two part company.** A week of `usage` is the other: computed at
/// the read, so there is nothing to hold a fact.
pub async fn every_kind_holds_facts(store: &LogMemory) {
    for kind in EntityKind::ALL
        .into_iter()
        .filter(|kind| !kind.is_projected())
    {
        let subject = EntityId::new(kind, format!("contract-kind-{kind}"));
        let captured = capture(
            store,
            NewFact::about(subject.clone(), format!("a {kind} fact"), date(2026, 7, 24)),
        )
        .await;
        assert_eq!(captured.subject.kind(), Some(kind));
        let seen = read_back(store, &subject, &captured.id).await;
        assert_eq!(seen.content, format!("a {kind} fact"));
    }
}

/// `add_entity` writes an entity of any kind, and the read path returns it
/// with every frontmatter field intact.
pub async fn add_entity_reads_back(store: &LogMemory) {
    let id = EntityId("project:contract-atlas".into());
    let added = add(
        store,
        NewEntity {
            crm: Some("card:874".into()),
            boot: Boot::Always,
            ..NewEntity::new(id.clone(), "Atlas", "user-named")
        },
    )
    .await;
    assert_eq!(added.kind, EntityKind::PROJECT);

    let seen = read_entity(store, &id).await;
    assert_eq!(seen, added, "the listed entity must be byte-identical");
    assert_eq!(seen.name, "Atlas");
    assert_eq!(seen.source, "user-named");
    assert_eq!(seen.crm.as_deref(), Some("card:874"));
    assert_eq!(seen.boot, Boot::Always);
}

/// **Every case of the memory contract, listed once.** The list is a macro so
/// that counting the cases and running a slice of them read the same list: a
/// case added here is counted and run, and no second list can drift from it.
/// `$m` is called once per case, with the case's call as its argument; `$store`
/// is the store the case is run against.
macro_rules! all_cases {
    ($m:ident, $store:ident) => {
        $m!(the_write_summary_of_a_store_with_no_writes_answers_and_names_no_moment($store));
        $m!(preserves_all_fields($store));
        $m!(a_document_split_into_sections_joins_back_to_the_bytes_put($store));
        $m!(a_move_of_a_document_section_is_layout_and_its_words_stay_protected($store));
        $m!(a_content_replacement_without_provenance_is_refused($store));
        $m!(a_rewrite_of_testimony_belongs_to_the_session_that_wrote_it($store));
        $m!(a_rewrite_of_testimony_details_belongs_to_the_session_that_wrote_it($store));
        $m!(a_testimony_claims_value_fields_belong_to_the_session_that_wrote_it($store));
        $m!(a_resend_of_a_handle_valued_field_on_another_sessions_testimony_is_not_a_rewrite($store));
        $m!(a_ceiling_key_on_another_sessions_testimony_gets_the_key_refusal($store));
        $m!(a_setting_bag_reaches_the_thing_and_a_key_stays_in_its_bag($store));
        $m!(a_key_that_stays_on_its_record_is_in_the_trails_with_its_moment($store));
        $m!(a_write_answers_with_the_bags_a_read_of_the_claim_serves($store));
        $m!(an_entity_edited_with_a_claim_is_made_whole_or_not_at_all($store));
        $m!(multiple_facts_all_recallable($store));
        $m!(subjects_are_isolated($store));
        $m!(recall_unknown_is_a_miss_not_an_empty_page($store));

        $m!(every_kind_holds_facts($store));

        $m!(a_claim_carries_when_it_was_taken_in($store));
        $m!(folding_a_duplicate_makes_the_split_answer_whole($store));
        $m!(a_fold_carries_the_lineage_that_points_at_what_it_moved($store));
        $m!(a_fold_names_the_duplicates_names_on_the_survivor_and_moves_none($store));
        $m!(a_fold_repoints_a_pointer_wearing_a_former_handle_of_the_folded_side($store));
        $m!(a_survivor_renamed_after_a_fold_is_not_a_near_miss_of_its_folded_side($store));
        $m!(a_fold_repoints_a_reference_field_naming_the_folded_side($store));
        $m!(a_fold_repoints_a_list_of_references_and_names_the_survivor_once($store));
        $m!(a_walk_from_a_folded_handle_says_where_it_went($store));
        $m!(a_merge_reads_back_as_an_event_with_its_session_and_the_claim_map($store));
        $m!(two_documents_merged_leave_one_document_holding_both_in_order($store));
        $m!(two_lists_merged_keep_each_lists_order($store));
        $m!(a_merged_lists_ticks_follow_their_entries($store));
        $m!(a_chain_of_three_document_merges_serves_each_section_once_in_order($store));
        $m!(a_merge_of_a_document_and_a_thing_is_refused_with_the_route($store));
        $m!(a_merge_judges_each_side_in_turn_so_an_already_folded_side_is_refused_before_a_missing_one($store));
        $m!(a_parent_cannot_be_folded_into_its_own_descendant($store));
        $m!(a_folded_row_takes_neither_prose_nor_an_edit($store));
        $m!(a_fold_that_earns_two_refusals_is_refused_for_the_first_guard($store));
        $m!(an_address_from_before_a_merge_still_names_its_claim($store));
        $m!(an_address_from_before_a_chain_of_merges_names_its_claim_at_the_end($store));
        $m!(what_was_built_on_a_folded_claim_is_found_from_every_address_it_has_had($store));
        $m!(a_bot_that_reported_to_a_folded_bot_reports_to_the_survivor($store));
        $m!(a_receipt_of_a_survivor_names_the_folded_names_the_roster_shows($store));
        $m!(the_folded_names_of_a_survivor_come_in_the_order_of_the_handles($store));
        $m!(merged_testimony_is_rewritten_only_by_the_session_that_made_it($store));
        $m!(a_key_only_the_folded_thing_wrote_has_a_trail_on_the_survivor($store));
        $m!(a_claims_lineage_is_walkable_from_its_source($store));
        $m!(a_folded_value_says_who_backs_it($store));
        $m!(a_summed_key_has_no_backing_to_report($store));
        $m!(a_machine_read_claim_names_what_it_was_read_from($store));
        $m!(referring_to_answers_from_the_far_end($store));
        $m!(referring_to_follows_a_declared_reference_key($store));
        $m!(referring_to_finds_a_reference_to_a_renamed_target($store));
        $m!(a_merge_into_the_callers_own_bot_cannot_carry_a_ceiling_onto_it($store));
        $m!(the_chart_is_judged_against_the_chain_read_inside_the_write($store));
        $m!(a_merge_cannot_fold_a_bot_into_one_that_sits_below_it($store));
        $m!(the_head_of_a_chart_places_itself($store));
        $m!(a_bot_requests_spec_is_judged_by_the_chain_above_its_target($store));
        $m!(a_bot_request_is_not_folded_into_another_thing($store));
        $m!(a_merge_judges_a_guarded_key_its_duplicate_set_and_cleared($store));
        $m!(a_first_target_is_judged_by_the_target_and_not_a_held_manager($store));
        $m!(a_retracted_generation_is_still_the_highest_ever_written($store));
        $m!(a_claim_that_sets_only_the_generation_is_not_taken_back($store));
        $m!(a_retraction_and_its_generation_claim_land_as_one_act($store));
        $m!(a_retraction_under_a_former_handle_carries_its_generation_claim($store));
        $m!(a_merge_into_a_request_carries_its_generation($store));
        $m!(the_operator_is_named_by_any_bot_and_changed_only_by_the_head_of_the_chart($store));
        $m!(a_threads_ceiling_is_set_only_above_the_bots_that_write_into_it($store));
        $m!(a_threads_ageing_is_set_only_above_the_bots_that_write_into_it($store));
        $m!(thought_writers_are_the_bots_whose_claims_point_at_the_thread($store));
        $m!(a_bot_renamed_twice_still_reads_its_own_thought_as_its_own($store));
        $m!(a_bot_folded_into_another_reads_as_the_survivor_in_a_claims_history($store));
        $m!(a_nested_merge_keeps_a_foreign_thoughts_author_when_the_cap_is_judged($store));
        $m!(a_dropped_thought_is_archived_by_the_session_that_captured($store));
        $m!(a_record_filed_by_a_folded_bot_makes_its_survivor_a_writer($store));
        $m!(a_run_with_no_session_row_that_filled_a_thread_is_a_writer_of_it($store));
        $m!(a_record_setting_a_request_key_makes_its_filer_a_writer_of_the_thread($store));
        $m!(keys_holding_answers_each_leaf_as_a_filter_reads_it($store));
        $m!(keys_holding_finds_the_decisions_that_name_a_handle($store));
        $m!(a_retired_chain_of_decisions_reads_on_to_the_one_that_stands($store));
        $m!(two_replacers_are_chosen_by_standing_then_by_handle($store));
        $m!(ordered_first_k_places_things_by_value_and_never_cuts_a_tie($store));
        $m!(undoing_the_newest_manager_cannot_close_a_loop($store));
        $m!(restating_the_same_manager_is_not_a_change($store));
        $m!(a_thought_carrying_a_guarded_key_cannot_be_dropped_to_make_room($store));
        $m!(a_thought_carrying_a_request_word_is_dropped_to_make_room($store));
        $m!(a_manager_folded_into_another_keeps_its_reports_in_the_chain($store));
        $m!(referring_to_finds_a_target_named_in_a_list_of_references($store));
        $m!(a_work_items_status_lands_whatever_word_it_holds($store));
        crate::where_keys_cases!($m, $store);
        $m!(a_child_names_its_parent_and_reads_back($store));
        $m!(numbered_siblings_are_not_refused_for_their_names($store));
        $m!(a_dated_series_under_one_parent_is_not_a_near_miss($store));
        $m!(a_numbered_series_under_one_parent_is_not_a_near_miss($store));
        $m!(children_are_handles_and_one_level_deep($store));
        $m!(a_write_that_rewrites_a_child_leaves_it_where_it_was($store));
        $m!(a_parent_that_is_not_a_handle_is_refused_before_the_guard($store));
        $m!(children_of_an_unknown_entity_is_a_miss($store));
        $m!(an_unnamed_parent_is_refused_and_provisions_nothing($store));
        $m!(nothing_may_be_its_own_parent($store));
        $m!(prose_is_replaced_whole_and_reads_back($store));
        $m!(a_blank_day_on_a_promise_is_refused_like_a_clear($store));
        $m!(add_entity_reads_back($store));
        $m!(list_entities_filters_by_kind($store));
        $m!(update_entity_edits_metadata_in_place($store));
        $m!(update_entity_screens_a_colliding_rename($store));
        $m!(update_entity_screens_a_colliding_alias($store));
        $m!(update_entity_is_not_blocked_by_its_own_labels($store));
        $m!(update_entity_does_not_re_screen_the_handle($store));
        $m!(a_creation_refused_on_the_name_alone_needs_a_reason_beside_the_token($store));
        $m!(a_rename_and_a_relabel_refused_on_the_name_alone_need_a_reason_beside_the_token($store));
        $m!(update_entity_without_a_rename_is_not_screened($store));
        $m!(update_entity_unknown_handle_never_creates($store));
        $m!(a_second_rename_of_a_stale_handle_reports_where_it_went($store));
        $m!(add_entity_keeps_its_alternate_names($store));
        $m!(add_entity_screens_every_name_an_entity_answers_to($store));
        $m!(rules_index_counts_only_rules($store));
        $m!(rules_index_preserves_authored_settings($store));
        $m!(capture_writes_an_edge_that_reads_back($store));
        $m!(reading_a_bots_thoughts_never_touches_their_history($store));
        $m!(field_ages_say_when_each_key_was_taken_in_and_when_anything_was($store));
        $m!(a_bookkeeping_write_is_no_change_of_the_thing($store));
        $m!(a_creation_writes_the_records_beside_its_first_claim_in_one_act($store));
        $m!(a_thought_pointing_at_a_thread_is_in_the_room($store));
        $m!(a_room_fulls_subject_is_never_a_bare_badge($store));
        $m!(a_bots_room_enforces_its_capacity($store));
        $m!(a_refused_capture_does_not_drop_the_thought_it_named($store));
        $m!(a_full_rooms_refusal_serves_each_thought_whole($store));
        $m!(a_claim_made_after_a_merge_gets_an_id_nobody_holds($store));
        $m!(a_capture_with_a_reserved_key_and_an_empty_receipt_is_told_the_key($store));
        $m!(the_ceiling_guard_reads_the_fold_across_every_edit_and_retract_path($store));
        $m!(update_fact_drawing_a_connection_edge_into_a_full_room_is_refused($store));
        $m!(a_thoughts_body_is_capped_at_its_containers_own_value_or_the_default($store));
        $m!(the_default_body_cap_binds_only_a_thing_that_carries_a_capacity($store));
        $m!(a_thoughts_details_count_against_its_body_cap($store));
        $m!(
            update_fact_over_the_body_cap_is_refused_on_content_and_on_the_edge_that_makes_it_a_thought(
                $store
            )
        );
        $m!(a_thing_cannot_set_its_own_thought_body_cap_either($store));
        $m!(an_edit_that_leaves_an_over_cap_thoughts_content_untouched_still_lands($store));
        $m!(an_edit_to_a_thought_already_in_an_over_capacity_room_still_lands($store));
        $m!(an_uncapped_thing_is_refused_nothing($store));
        $m!(a_non_bots_room_enforces_its_capacity_too($store));
        $m!(a_borrow_crosses_the_ceiling_exactly_once($store));
        $m!(an_aged_thought_frees_the_room($store));
        $m!(an_edit_into_a_room_counts_it_the_way_a_capture_does($store));
        $m!(touching_an_aged_thought_into_a_full_room_is_refused($store));
        $m!(an_archived_thought_frees_its_slot($store));
        $m!(a_dropped_thoughts_edge_survives_the_pointers_own_rename($store));
        $m!(every_edge_shape_reads_back($store));
        $m!(a_wrong_kind_edge_object_is_refused($store));
        $m!(an_edge_object_is_screened_by_the_guard($store));
        $m!(update_fact_attaches_an_edge($store));
        $m!(update_fact_sets_and_clears_a_field($store));

        $m!(a_key_written_many_times_holds_one_value_and_counts($store));
        $m!(a_counter_totals_its_writes_and_keeps_them($store));
        $m!(an_edit_appends_and_the_value_it_replaced_stays_in_the_history($store));
        $m!(clearing_a_key_leaves_its_writes_behind($store));
        $m!(history_of_an_unwritten_key_is_empty_and_of_no_entity_is_a_miss($store));
        $m!(a_correction_keeps_what_the_claim_used_to_say($store));
        $m!(claim_history_of_no_record_is_a_miss_and_of_no_entity_is_an_entity_miss($store));
        $m!(each_write_of_a_claim_records_its_own_moment($store));

        $m!(a_records_fields_survive_capture($store));
        $m!(a_records_ref_is_screened_by_the_guard($store));
        $m!(a_reserved_field_key_is_refused($store));
        $m!(retracting_a_record_marks_it_and_records_why($store));
        $m!(a_retraction_is_one_way($store));
        $m!(the_retraction_marker_is_not_one_of_the_things_fields($store));
        $m!(clearing_the_retraction_marker_is_refused($store));
        $m!(a_retraction_needs_no_reason($store));
        $m!(retracting_an_unknown_address_never_writes($store));

        $m!(facts_carry_a_usable_address($store));
        $m!(update_fact_edits_in_place($store));
        $m!(an_edit_against_a_stale_revision_is_refused_and_writes_nothing($store));
        $m!(a_text_edit_lands_on_the_text_it_read_and_is_refused_when_the_claim_moved($store));
        $m!(an_edit_can_carry_a_new_day_and_omitted_leaves_it_alone($store));
        $m!(a_refutation_is_an_ordinary_content_edit($store));
        $m!(promotion_to_testimony_needs_confirmation($store));
        $m!(demotion_to_inference_is_free($store));

        $m!(a_hedged_claim_round_trips($store));
        $m!(standing_defaults_to_what_the_provenance_implies($store));
        $m!(a_capture_declares_its_own_standing($store));
        $m!(settling_a_hedge_needs_confirmation_and_keeps_its_provenance($store));
        $m!(reopening_a_settled_claim_needs_no_ceremony($store));
        $m!(a_patch_moves_only_the_axis_it_names($store));
        $m!(update_fact_unknown_address_never_creates($store));
        $m!(update_fact_tells_an_unknown_handle_from_an_empty_entity($store));

        $m!(capture_requires_an_existing_subject($store));
        $m!(capture_requires_an_existing_edge_object($store));
        $m!(update_fact_requires_an_existing_edge_object($store));
        $m!(a_rename_and_a_recreated_handle_does_not_hijack_an_edge($store));
        $m!(a_rename_and_a_recreated_handle_does_not_hijack_a_ref($store));
        $m!(a_rename_and_a_recreated_handle_does_not_hijack_a_parent($store));
        $m!(a_same_handle_rename_with_a_different_parent_reparents($store));
        $m!(a_same_handle_rename_naming_no_real_change_is_still_refused($store));
        $m!(a_same_handle_rename_naming_an_unknown_parent_is_blocked($store));
        $m!(malformed_entity_fields_are_rejected($store));
        $m!(a_cross_link_takes_the_task_layers_own_grammar($store));
        $m!(a_field_at_the_validators_limit_survives_storage($store));

        $m!(a_declared_type_reads_back($store));
        $m!(the_type_roster_is_ordered_by_name($store));
        $m!(declaring_a_type_again_replaces_its_keys($store));
        $m!(a_type_with_no_keys_is_refused_and_writes_nothing($store));
        $m!(a_shipped_type_refuses_a_callers_redeclaration($store));
        $m!(a_shipped_write_displacing_a_callers_type_is_remembered($store));
        $m!(a_shipped_type_declared_fresh_displaces_nothing($store));
        $m!(two_stored_types_may_name_one_key($store));
        $m!(a_stored_type_matches_a_record_that_never_declared_it($store));

        $m!(a_graph_query_selects_a_kind_and_returns_its_prose($store));
        $m!(a_graph_query_filters_on_a_stored_value_and_walks_an_edge($store));
        $m!(a_walk_marks_a_link_whose_claim_the_store_took_back($store));
        $m!(a_documents_id_is_not_the_handle_and_survives_a_rewrite($store));
        $m!(a_value_is_found_without_naming_the_key_it_is_under($store));
        $m!(a_rewrite_can_take_the_edge_off_and_leaves_it_alone_otherwise($store));
        $m!(an_edit_serves_refs_under_the_handles_they_answer_to($store));
        $m!(a_declared_reference_key_is_walkable_against_the_store($store));
        $m!(a_relation_walk_reads_what_a_thing_holds_now($store));
        $m!(a_trip_records_who_came_and_answers_from_either_end($store));
        $m!(a_types_must_refuses_a_claim_that_does_not_meet_it($store));
        $m!(a_must_token_lifts_only_the_rule_it_names($store));
        $m!(a_must_relative_day_counts_from_the_callers_day($store));
        $m!(a_stored_must_refuses_no_write_while_it_is_switched_off($store));
        $m!(a_pet_is_its_own_kind_in_the_store($store));
        $m!(a_rhythm_is_refused_without_a_parent($store));
        $m!(a_rhythm_holding_advances_from_and_no_cadence_is_refused($store));
        $m!(a_rule_that_cannot_recur_from_the_loops_own_day_is_refused($store));
        $m!(a_write_that_moves_only_the_day_a_rule_runs_from_is_judged_against_the_stored_rule($store));
        $m!(a_rule_no_day_satisfies_is_refused_with_a_day_only_when_the_loop_has_one($store));
        $m!(a_promise_is_refused_without_a_parent_and_keeps_its_day($store));
        $m!(a_snooze_day_holds_the_loop_back_only_while_the_snooze_is_the_last_check_in($store));
        $m!(a_bots_own_boot_seats_are_not_its_own_to_set($store));
        $m!(a_thing_reads_back_as_its_fields_folded($store));
        $m!(a_filter_tree_gives_the_same_answer_from_every_store($store));
        $m!(the_newest_write_wins_however_old_the_record_it_landed_in($store));
        $m!(a_cleared_key_is_not_resurrected_by_an_older_record($store));
        $m!(clearing_a_key_the_record_never_carried_changes_nothing($store));
        $m!(a_reference_keeps_the_kind_it_points_at($store));
        $m!(a_reference_must_name_an_entity_that_exists($store));
        $m!(a_field_naming_nothing_is_refused_under_any_key($store));
        $m!(a_handle_under_an_undeclared_key_follows_a_rename($store));
        $m!(an_archived_entity_is_restored_and_nothing_else_moves($store));
        $m!(a_walk_flags_a_link_drawn_by_a_claim_archived_through_an_ordinary_edit($store));
        $m!(a_declared_type_with_no_must_governs_no_write($store));
        $m!(a_long_history_is_cut_to_its_newest_and_says_how_many($store));
        $m!(a_read_of_facts_says_how_many_times_each_was_written($store));
        $m!(an_entity_created_with_a_first_claim_is_made_whole_or_not_at_all($store));
        $m!(a_walk_with_no_facts_carries_no_revision_counts($store));
        $m!(claim_histories_agrees_with_claim_history_per_fact($store));

        $m!(archive_entity_persists_the_reason_and_the_moment($store));
        $m!(an_entity_history_returns_each_earlier_value_in_order_naming_its_session(
            $store
        ));
        $m!(a_merge_is_in_the_history_of_the_survivor_and_of_the_children_it_moved($store));
        $m!(a_second_archive_is_refused_not_overwritten($store));

        $m!(add_entity_refuses_a_session_kind_handle($store));
        $m!(add_entity_refuses_a_usage_kind_handle($store));
        $m!(merge_refuses_a_session_kind_handle_on_either_side($store));
        $m!(a_merge_that_would_overfill_a_room_or_a_body_cap_is_refused($store));
        $m!(a_retraction_and_a_merge_record_the_session_that_made_them($store));
        $m!(an_archive_with_a_reason_keeps_the_details_and_records_the_reason($store));
        $m!(a_claim_is_a_thought_of_its_home_by_one_test_on_a_bot_and_on_anything_else($store));
        $m!(a_claim_names_the_bot_that_wrote_it_whether_or_not_its_run_has_a_row($store));

    };
}

/// **A retraction and a fold record the session that made them.** Each writes
/// two claims, and each is written with the session the caller sent: the claim
/// taken back gains a write of its own, and the account the act leaves is a
/// first write. An ordinary capture names its session as it always did, which is
/// the positive the rest is read against.
pub async fn a_retraction_and_a_merge_record_the_session_that_made_them(store: &LogMemory) {
    let thing = EntityId("topic:contract-acting-thing".into());
    let keep = EntityId("topic:contract-acting-keep".into());
    let dup = EntityId("topic:contract-acting-dup".into());
    for (id, name) in [(&thing, "Gravel Pit"), (&keep, "Orchard"), (&dup, "Meadow")] {
        add(store, NewEntity::new(id.clone(), name, "contract-fixture")).await;
    }
    let written = |writes: &[crate::memory::ClaimWrite]| -> Vec<Option<String>> {
        writes.iter().map(|write| write.session.clone()).collect()
    };
    let claimed = capture(
        store,
        NewFact {
            session: Some("run-first".into()),
            ..NewFact::about(thing.clone(), "the quarry opens at dawn", date(2026, 8, 1))
        },
    )
    .await;
    let control = store
        .claim_history(&claimed.address())
        .await
        .expect("the history of a captured claim");
    assert_eq!(
        written(&control),
        vec![Some("run-first".to_string())],
        "an ordinary capture names its session"
    );

    let taken_back = store
        .retract(
            &claimed.address(),
            Some("written in error"),
            date(2026, 8, 2),
            &other_caller(),
            Some("run-second"),
        )
        .await
        .expect("the retraction lands");
    let history = store
        .claim_history(&claimed.address())
        .await
        .expect("the history of a retracted claim");
    assert_eq!(
        written(&history),
        vec![
            Some("run-first".to_string()),
            Some("run-second".to_string())
        ],
        "the retraction is a write of the claim and names the run that made it"
    );
    let account = store
        .claim_history(&taken_back.record.address())
        .await
        .expect("the history of the account");
    assert_eq!(
        written(&account),
        vec![Some("run-second".to_string())],
        "the account of a retraction names the run that made it"
    );

    capture(
        store,
        NewFact::about(dup.clone(), "the meadow floods in spring", date(2026, 8, 1)),
    )
    .await;
    let folded = store
        .merge(
            &dup,
            &keep,
            Some("one orchard under two names"),
            date(2026, 8, 3),
            &other_caller(),
            Some("run-third"),
        )
        .await
        .expect("the fold lands");
    let account = store
        .claim_history(&folded.record.address())
        .await
        .expect("the history of the fold's account");
    assert_eq!(
        written(&account),
        vec![Some("run-third".to_string())],
        "the account of a fold names the run that made it"
    );

    let unnamed = capture(
        store,
        NewFact::about(thing.clone(), "the quarry closes at dusk", date(2026, 8, 4)),
    )
    .await;
    let taken = store
        .retract(
            &unnamed.address(),
            None,
            date(2026, 8, 5),
            &other_caller(),
            None,
        )
        .await
        .expect("a retraction with no run lands");
    let history = store
        .claim_history(&taken.record.address())
        .await
        .expect("the history");
    assert_eq!(written(&history), vec![None], "no run, no name invented");
}

/// **A key that stays on its record is in the trails with the moment the store
/// took each write in, and a key that reaches the thing is in the history and
/// not here.** Paired in one claim: the setting reaches the thing, the own field
/// stays on the record, and an edit of the own field is a second write of it.
/// **Held on every layer**, because a layer that leaves the trails to the
/// trait's default answers from its own `history`, which leaves these out.
pub async fn a_key_that_stays_on_its_record_is_in_the_trails_with_its_moment(store: &LogMemory) {
    let thing = EntityId("thing:contract-record-writes".into());
    add(
        store,
        NewEntity::new(thing.clone(), "Contract Record Writes", "contract-fixture"),
    )
    .await;
    let pairs = |pairs: &[(&str, &str)]| -> std::collections::BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    };
    let claim = capture(
        store,
        NewFact {
            fields: pairs(&[("own_key", "o1"), ("set_key", "s1")]),
            sets: ["set_key".to_string()].into_iter().collect(),
            session: Some("session-record-writes".to_string()),
            ..NewFact::about(thing.clone(), "one claim, two bags", date(2026, 9, 1))
        },
    )
    .await;
    store
        .update_fact(
            &claim.address(),
            FactPatch {
                fields: pairs(&[("own_key", "o2")]),
                session: Some("session-record-writes".to_string()),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect("an edit of an own field lands");

    let trails = store.key_trails(&thing).await.expect("the trails read");
    let own: Vec<&crate::memory::RecordFieldWrite> = trails
        .record_writes
        .iter()
        .filter(|write| write.key == "own_key")
        .collect();
    assert_eq!(
        own.iter()
            .map(|write| write.value.as_deref())
            .collect::<Vec<_>>(),
        vec![Some("o1"), Some("o2")],
        "both writes of the own field are here, oldest first: {:?}",
        trails.record_writes
    );
    assert_eq!(
        own.iter().map(|write| write.ordinal).collect::<Vec<_>>(),
        vec![1, 2],
        "each write has its place among the writes of the key, from one: {own:?}"
    );
    assert!(
        own.iter().all(|write| write.fact == claim.id),
        "each write names the record that carried it: {own:?}"
    );
    assert!(
        own.iter().all(|write| write.written_at.is_some()),
        "each write carries the moment the store took it in: {own:?}"
    );
    assert!(
        own[0].written_at <= own[1].written_at,
        "the second write is not before the first: {own:?}"
    );
    // The pair: what reaches the thing is in the history and not in these.
    assert!(
        trails
            .record_writes
            .iter()
            .all(|write| write.key != "set_key"),
        "a key that reaches the thing is not one that stays on its record: {:?}",
        trails.record_writes
    );
    assert!(
        trails.history.contains_key("set_key") && !trails.history.contains_key("own_key"),
        "the history holds the setting and leaves out the own field: {:?}",
        trails.history.keys().collect::<Vec<_>>()
    );
}

/// **An archive that carries a reason keeps the details the claim held and
/// records the reason in the record's own `archive_reason`.** Paired: an archive
/// that sends no details changes none, and details sent back as they stand are
/// no reason.
pub async fn an_archive_with_a_reason_keeps_the_details_and_records_the_reason(store: &LogMemory) {
    use crate::memory::ARCHIVE_REASON;
    let subject = EntityId("thing:contract-archive-reason".into());
    add(
        store,
        NewEntity::new(
            subject.clone(),
            "Contract Archive Reason",
            "contract-fixture",
        ),
    )
    .await;
    let about = subject.clone();
    let claim = |content: &str| {
        let mut fact = NewFact::about(about.clone(), content, date(2026, 10, 1));
        fact.provenance = Provenance::Inference;
        fact.details = Some("Marge said it at the fair".into());
        fact
    };
    let read = |id: crate::memory::FactId| {
        let (store, subject) = (store, subject.clone());
        async move {
            store
                .recall(&subject)
                .await
                .expect("recall should succeed")
                .into_iter()
                .find(|f| f.id == id)
                .expect("the claim is read back")
        }
    };

    let reasoned = capture(store, claim("the picnic is off")).await;
    let archived = edit(
        store,
        &reasoned.address(),
        FactPatch {
            status: Some(FactStatus::Archived),
            details: Some("replaced by #f9".into()),
            ..FactPatch::default()
        },
    )
    .await;
    for held in [archived, read(reasoned.id.clone()).await] {
        assert_eq!(held.status, FactStatus::Archived);
        assert_eq!(held.details.as_deref(), Some("Marge said it at the fair"));
        assert_eq!(
            held.fields.get(ARCHIVE_REASON).map(String::as_str),
            Some("replaced by #f9")
        );
    }

    let bare = capture(store, claim("the picnic is on")).await;
    edit(
        store,
        &bare.address(),
        FactPatch {
            status: Some(FactStatus::Archived),
            ..FactPatch::default()
        },
    )
    .await;
    let held = read(bare.id.clone()).await;
    assert_eq!(held.details.as_deref(), Some("Marge said it at the fair"));
    assert!(
        !held.fields.contains_key(ARCHIVE_REASON),
        "{:?}",
        held.fields
    );

    let resent = capture(store, claim("the picnic moved")).await;
    edit(
        store,
        &resent.address(),
        FactPatch {
            status: Some(FactStatus::Archived),
            details: Some("Marge said it at the fair".into()),
            ..FactPatch::default()
        },
    )
    .await;
    let held = read(resent.id.clone()).await;
    assert!(
        !held.fields.contains_key(ARCHIVE_REASON),
        "{:?}",
        held.fields
    );
}

/// **Whether a connection claim is a thought of its home is one test, and a store
/// that is told who wrote the claim answers it the same way.** A cap a thing that
/// is not a bot set binds a bot's claim there; a cap a bot set on itself binds its
/// own claim and spares another bot's. Paired in one contract: each refusal sits
/// beside the claim that lands.
pub async fn a_claim_is_a_thought_of_its_home_by_one_test_on_a_bot_and_on_anything_else(
    store: &LogMemory,
) {
    let person = EntityId("person:contract-authorship-home".into());
    let alpha = EntityId("bot:contract-authorship-alpha".into());
    let beta = EntityId("bot:contract-authorship-beta".into());
    let object = EntityId("thing:contract-authorship-object".into());
    for id in [&person, &alpha, &beta, &object] {
        ensure(store, id).await;
    }
    for home in [&person, &alpha] {
        capture(
            store,
            state(NewFact {
                fields: [(THOUGHT_BODY_CAP.to_string(), "5".to_string())]
                    .into_iter()
                    .collect(),
                ..NewFact::about(home.clone(), "cap is five", date(2026, 10, 6))
            }),
        )
        .await;
    }
    let claim = |home: &EntityId, writer: &EntityId, content: &str| NewFact {
        edge: Some(Edge::new(EdgeShape::Connection, object.clone())),
        written_by_bot: Some(writer.clone()),
        ..NewFact::about(home.clone(), content, date(2026, 10, 7))
    };

    // A bot writing on a home that is not a bot is held to the home's cap.
    let refused = store
        .capture(claim(&person, &beta, "abcdef"))
        .await
        .expect_err("a cap set on a non-bot binds a bot's claim there");
    assert!(
        matches!(refused, MemoryError::ThoughtTooLong { cap: 5, .. }),
        "{refused:?}"
    );
    capture(store, claim(&person, &beta, "abcde")).await;

    // On a bot, the bot's own claim is held and another bot's is not.
    let refused = store
        .capture(claim(&alpha, &alpha, "abcdef"))
        .await
        .expect_err("a bot's own claim faces its cap");
    assert!(
        matches!(refused, MemoryError::ThoughtTooLong { cap: 5, .. }),
        "{refused:?}"
    );
    capture(store, claim(&alpha, &beta, "abcdefgh")).await;
}

/// **A claim carries the bot that wrote it, recorded at the write**, so a read
/// of the claim finds the author where the run behind it has no row. The claim
/// below names a run no row answers to: it reads as another bot's all the same,
/// and its first write names the bot. Paired with the home's own claim, which
/// reads as its own.
pub async fn a_claim_names_the_bot_that_wrote_it_whether_or_not_its_run_has_a_row(
    store: &LogMemory,
) {
    let alpha = EntityId("bot:contract-writer-alpha".into());
    let beta = EntityId("bot:contract-writer-beta".into());
    let object = EntityId("thing:contract-writer-object".into());
    for id in [&alpha, &beta, &object] {
        ensure(store, id).await;
    }
    let claim = |writer: &EntityId, content: &str| NewFact {
        edge: Some(Edge::new(EdgeShape::Connection, object.clone())),
        written_by_bot: Some(writer.clone()),
        session: Some("no-such-run".to_string()),
        ..NewFact::about(alpha.clone(), content, date(2026, 10, 7))
    };
    let others = capture(store, claim(&beta, "the battery is flat")).await;
    let own = capture(store, claim(&alpha, "the fern needs water")).await;

    let read = store.recall(&alpha).await.expect("recall should succeed");
    let find = |id: &FactId| read.iter().find(|f| &f.id == id).expect("read back");
    assert!(
        find(&others.id).written_by_another,
        "another bot's claim reads as another's with no row behind its run"
    );
    assert!(
        !find(&own.id).written_by_another,
        "the home's own claim reads as its own"
    );
    let first = store
        .claim_history(&others.address())
        .await
        .expect("the history reads");
    assert_eq!(first[0].bot, Some(beta), "the first write names its bot");
}

/// **The names of the cases the memory contract lists**, in the order it runs them, each as
/// its call is written (`name(store)`).
pub fn case_names() -> Vec<&'static str> {
    let mut names = Vec::new();
    macro_rules! named {
        ($case:expr) => {
            names.push(stringify!($case));
        };
    }
    all_cases!(named, nothing);
    names
}

/// **How many cases the memory contract lists.**
pub fn case_count() -> usize {
    let mut total = 0usize;
    macro_rules! counted {
        ($case:expr) => {
            total += 1;
        };
    }
    all_cases!(counted, nothing);
    total
}

/// **The cases of one part, as `from..to` positions in the list**: `of` parts
/// of `total` cases, each a run of neighbours and no two sharing one.
///
/// Neighbours stay together because a case may lean on a record a case near it
/// wrote. Every part runs on a store of its own, filled by its own cases only.
pub fn part_bounds(total: usize, part: usize, of: usize) -> (usize, usize) {
    (part * total / of, (part + 1) * total / of)
}

/// The whole contract on one store.
pub async fn run_all(store: &LogMemory) {
    run_part(store, 0, 1).await;
}

/// **One part of the contract: `part` of `of`.** Run every part in `0..of` and
/// each case runs exactly once. The answer is how many cases this call ran, so
/// the parts' answers add up to [`case_count`].
pub async fn run_part(store: &LogMemory, part: usize, of: usize) -> usize {
    let total = case_count();
    let (from, to) = part_bounds(total, part, of);
    let mut position = 0usize;
    let mut ran = 0usize;
    macro_rules! run {
        ($case:expr) => {
            if (from..to).contains(&position) {
                // Boxed, so each case's future lives on the heap: inlined, every
                // case's state shares this one future, and the largest overflows
                // a tokio worker's stack.
                Box::pin($case).await;
                ran += 1;
            }
            position += 1;
        };
    }
    all_cases!(run, store);
    assert_eq!(
        position, total,
        "the run walked a different list than it counted"
    );
    ran
}
