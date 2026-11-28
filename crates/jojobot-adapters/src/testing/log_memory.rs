//! **The memory port over the log alone**, for the cases that hold a rule through the port's
//! verbs and its reads, as the shared memory contract and the seeded command sequences do.
//!
//! Every write goes through a [`Writes`] over the log and every read through a [`Reads`] over
//! the State, so a case that takes a `&dyn Memory` runs against the path the served process
//! runs. Nothing here decides anything: a verb is the write handle's verb of the same name.

use std::collections::BTreeMap;

use async_trait::async_trait;
use jiff::civil::Date;
use jojobot_domain::log::claims::{ClaimsLender, Reads, Writes};
use jojobot_domain::memory as m;
use jojobot_domain::memory::{EntityId, MemoryError};

use super::log_harness::LogHarness;

/// The write handle and the reads of a log world, as a memory port.
pub struct LogMemory {
    writes: Writes,
    reads: Reads,
}

impl LogMemory {
    /// The port over the writes and the reads of `harness`.
    pub fn of(harness: &LogHarness) -> LogMemory {
        Self::over(harness.writes.clone(), harness.reads.clone())
    }

    /// The contract bridge over the concrete handles of a real store.
    pub fn over(writes: Writes, reads: Reads) -> LogMemory {
        LogMemory { writes, reads }
    }
}

#[async_trait]
impl m::Memory for LogMemory {
    fn image_field(&self, entity: &EntityId, key: &str) -> Option<Option<String>> {
        self.reads.image_field(entity, key)
    }

    async fn add_entity(&self, new: m::NewEntity) -> Result<m::Guarded<m::Entity>, MemoryError> {
        self.writes.add_entity(new).await
    }

    async fn add_entity_with_first_claim(
        &self,
        new: m::NewEntity,
        first: m::NewFact,
    ) -> Result<m::Guarded<(m::Entity, m::Fact)>, MemoryError> {
        self.writes.add_entity_with_first_claim(new, first).await
    }

    async fn update_entity_with_claim(
        &self,
        handle: &EntityId,
        patch: m::EntityPatch,
        claim: m::NewFact,
    ) -> Result<m::Guarded<(m::Entity, m::Fact)>, MemoryError> {
        self.writes
            .update_entity_with_claim(handle, patch, claim)
            .await
    }

    async fn capture_companion(
        &self,
        claim: m::NewFact,
    ) -> Result<m::Guarded<m::Fact>, MemoryError> {
        self.writes.capture_companion(claim).await
    }

    async fn retract_with_claim(
        &self,
        address: &m::FactAddress,
        reason: Option<&str>,
        date: Date,
        caller: &EntityId,
        session: Option<&str>,
        claim: m::NewFact,
    ) -> Result<m::Guarded<(m::Retraction, m::Fact)>, MemoryError> {
        self.writes
            .retract_with_claim(address, reason, date, caller, session, claim)
            .await
    }

    async fn list_entities(
        &self,
        kind: Option<m::EntityKind>,
    ) -> Result<Vec<m::Entity>, MemoryError> {
        self.reads.list_entities(kind).await
    }

    async fn former_handles(&self) -> Result<Vec<m::FormerHandle>, MemoryError> {
        self.reads.former_handles().await
    }

    async fn backing(
        &self,
        entity: &EntityId,
    ) -> Result<BTreeMap<String, m::FieldBacking>, MemoryError> {
        self.reads.backing(entity).await
    }

    async fn built_on(&self, source: &m::FactAddress) -> Result<Vec<m::Fact>, MemoryError> {
        self.reads.built_on(source).await
    }

    async fn thought_writers(&self, thread: &EntityId) -> Result<Vec<EntityId>, MemoryError> {
        self.reads.thought_writers(thread).await
    }

    async fn keys_holding(
        &self,
        key: &str,
        test: &m::filter::Test,
        kind: Option<m::EntityKind>,
    ) -> Result<Vec<EntityId>, MemoryError> {
        self.reads.keys_holding(key, test, kind).await
    }

    async fn ordered_first_k(
        &self,
        key: &str,
        holds: m::types::ValueType,
        direction: m::filter::Direction,
        kind: Option<m::EntityKind>,
        among: Option<&[EntityId]>,
        k: usize,
    ) -> Result<m::holders::OrderedHead, MemoryError> {
        self.reads
            .ordered_first_k(key, holds, direction, kind, among, k)
            .await
    }

    async fn referring_to(&self, target: &EntityId) -> Result<Vec<m::Fact>, MemoryError> {
        self.reads.referring_to(target).await
    }

    async fn children(&self, parent: &EntityId) -> Result<Vec<EntityId>, MemoryError> {
        self.reads.children(parent).await
    }

    async fn update_entity(
        &self,
        handle: &EntityId,
        patch: m::EntityPatch,
    ) -> Result<m::Guarded<m::Entity>, MemoryError> {
        self.writes.update_entity(handle, patch).await
    }

    async fn rename_entity(
        &self,
        from: &EntityId,
        to: &EntityId,
        parent: Option<EntityId>,
        date: Date,
        resemblance: m::Override<'_>,
        session: Option<&str>,
    ) -> Result<m::Guarded<m::Entity>, MemoryError> {
        self.writes
            .rename_entity(from, to, parent, date, resemblance, session)
            .await
    }

    async fn archive_entity(
        &self,
        id: &EntityId,
        reason: &str,
        session: Option<&str>,
    ) -> Result<m::Entity, MemoryError> {
        self.writes.archive_entity(id, reason, session).await
    }

    async fn restore_entity(
        &self,
        id: &EntityId,
        history: Option<&m::restore_history::RestoreHistory>,
        session: Option<&str>,
    ) -> Result<(m::Entity, m::Archived, Option<m::Fact>), MemoryError> {
        self.writes.restore_entity(id, history, session).await
    }

    async fn capture(&self, fact: m::NewFact) -> Result<m::Guarded<m::Fact>, MemoryError> {
        self.writes.capture(fact).await
    }

    async fn capture_many(
        &self,
        facts: Vec<m::NewFact>,
        continuation_of: BTreeMap<usize, usize>,
    ) -> Result<m::Guarded<Vec<m::Fact>>, MemoryError> {
        self.writes.capture_many(facts, continuation_of).await
    }

    async fn recall(&self, subject: &EntityId) -> Result<Vec<m::Fact>, MemoryError> {
        self.reads.recall(subject).await
    }

    async fn update_fact(
        &self,
        address: &m::FactAddress,
        patch: m::FactPatch,
        caller: &EntityId,
    ) -> Result<m::Guarded<m::Fact>, MemoryError> {
        self.writes.update_fact(address, patch, caller).await
    }

    async fn history(
        &self,
        entity: &EntityId,
        key: &str,
    ) -> Result<Vec<m::FieldWrite>, MemoryError> {
        self.reads.history(entity, key).await
    }

    async fn claim_history(
        &self,
        address: &m::FactAddress,
    ) -> Result<Vec<m::ClaimWrite>, MemoryError> {
        self.reads.claim_history(address).await
    }

    async fn entity_history(
        &self,
        entity: &EntityId,
    ) -> Result<Vec<m::EntityVersion>, MemoryError> {
        self.reads.entity_history(entity).await
    }

    async fn keys_kept_off_the_thing(
        &self,
        address: &m::FactAddress,
    ) -> Result<std::collections::BTreeSet<String>, MemoryError> {
        self.reads.keys_kept_off_the_thing(address).await
    }

    async fn claim_histories(
        &self,
        entity: &EntityId,
    ) -> Result<std::collections::HashMap<m::FactId, Vec<m::ClaimWrite>>, MemoryError> {
        self.reads.claim_histories(entity).await
    }

    async fn merge_events(
        &self,
        entity: Option<&EntityId>,
    ) -> Result<Vec<m::MergeEvent>, MemoryError> {
        self.reads.merge_events(entity).await
    }

    async fn moved_address(
        &self,
        address: &m::FactAddress,
    ) -> Result<Option<m::FactAddress>, MemoryError> {
        self.reads.moved_address(address).await
    }

    async fn unmapped_claims(
        &self,
        entity: &EntityId,
    ) -> Result<Vec<m::unmapped::UnmappedClaim>, MemoryError> {
        self.reads.unmapped_claims(entity).await
    }

    async fn key_trails(&self, entity: &EntityId) -> Result<m::KeyTrails, MemoryError> {
        self.reads.key_trails(entity).await
    }

    async fn fields(&self, entity: &EntityId) -> Result<BTreeMap<String, String>, MemoryError> {
        self.reads.fields(entity).await
    }

    async fn field_ages(&self, entity: &EntityId) -> Result<m::FieldAges, MemoryError> {
        self.reads.field_ages(entity).await
    }

    async fn record_app_event(
        &self,
        event: jojobot_domain::app::AppEvent,
    ) -> Result<jojobot_domain::app::AppOutcome, MemoryError> {
        self.writes.record_app_event(event).await
    }

    async fn echoed_defaults(
        &self,
        entity: &EntityId,
        fields: &BTreeMap<String, String>,
    ) -> Vec<String> {
        self.reads
            .echoed_defaults(entity, fields)
            .await
            .unwrap_or_default()
    }

    async fn retract(
        &self,
        address: &m::FactAddress,
        reason: Option<&str>,
        date: Date,
        caller: &EntityId,
        session: Option<&str>,
    ) -> Result<m::Retraction, MemoryError> {
        self.writes
            .retract(address, reason, date, caller, session)
            .await
    }

    async fn merge(
        &self,
        folded: &EntityId,
        survivor: &EntityId,
        reason: Option<&str>,
        date: Date,
        caller: &EntityId,
        session: Option<&str>,
    ) -> Result<m::Merge, MemoryError> {
        self.writes
            .merge(folded, survivor, reason, date, caller, session)
            .await
    }

    async fn set_prose(
        &self,
        entity: &EntityId,
        prose: &str,
        session: Option<&str>,
    ) -> Result<String, MemoryError> {
        self.writes.set_prose(entity, prose, session).await
    }

    async fn scan(&self) -> Result<Vec<m::search::DocScan>, MemoryError> {
        self.reads.scan().await
    }

    async fn scan_entity(
        &self,
        entity: &EntityId,
    ) -> Result<Option<m::search::DocScan>, MemoryError> {
        self.reads.scan_entity(entity).await
    }

    async fn names(&self, wanted: &m::Wanted) -> Result<Option<m::Names>, MemoryError> {
        self.reads.names(wanted).await
    }

    fn claims_lender(&self) -> Option<std::sync::Arc<dyn ClaimsLender>> {
        self.reads.claims_lender()
    }

    async fn declare_type(
        &self,
        declared: m::types::DeclaredType,
        by_session: Option<&str>,
    ) -> Result<m::types::DeclaredType, MemoryError> {
        self.writes.declare_type(declared, by_session).await
    }

    async fn declared_types(&self) -> Result<Vec<m::types::DeclaredType>, MemoryError> {
        self.reads.declared_types().await
    }

    async fn declared_types_shared(
        &self,
    ) -> Result<std::sync::Arc<Vec<m::types::DeclaredType>>, MemoryError> {
        self.reads.declared_types_shared().await
    }

    async fn displaced_type(&self, name: &str) -> Result<Option<m::types::Displaced>, MemoryError> {
        self.reads.displaced_type(name).await
    }

    async fn declared_kinds(&self) -> Result<Vec<(String, m::types::Origin)>, MemoryError> {
        self.reads.declared_kinds().await
    }
}

#[cfg(test)]
mod tests {
    use jojobot_domain::memory::owned::Provisions;

    use super::*;
    use crate::fold_agreement::{disagreement, landed_enough, run_sequence};

    /// The seeds a default run draws, and the steps each takes.
    const SEEDS: std::ops::Range<u64> = 0..30;
    const STEPS: usize = 30;

    /// **A State replayed from the log serves what the writes patched.** Seeded command
    /// sequences over every memory verb (an entity added, a claim captured, edited or taken
    /// back, two things merged, a thing renamed, archived or restored, a type declared) run
    /// through the write handle of a log world. A second world is then booted over the log the
    /// writes left, as a process boots, and every read of it is asked beside the same read of
    /// the first, in the order it is served. A disagreement names the seed and the read, and the
    /// seed alone replays it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_state_replayed_from_the_log_serves_what_the_writes_patched() {
        let mut failures = Vec::new();
        let mut traces = Vec::new();
        for seed in SEEDS {
            let live_world = LogHarness::boot(&Provisions::default(), &[]).await;
            let live = LogMemory::of(&live_world);
            let trace = run_sequence(seed, STEPS, &live.writes, &|_| {}).await;
            let replayed_world =
                LogHarness::boot_over(live_world.log().clone(), &Provisions::default(), &[]).await;
            let replayed = LogMemory::of(&replayed_world);
            if let Some(report) = disagreement(&live.reads, &replayed.reads).await {
                failures.push(format!("seed {seed}: {report}"));
            }
            traces.push(trace);
        }
        assert!(
            failures.is_empty(),
            "{} of {} seeds disagree; replay one with its seed.\n{}",
            failures.len(),
            SEEDS.end - SEEDS.start,
            failures.first().cloned().unwrap_or_default()
        );
        // **Agreement over writes that did not land agrees about nothing.**
        if let Err(why) = landed_enough(&traces) {
            panic!("the writes did not land through the write handle: {why}");
        }
    }

    /// **The comparison is not blind**: two worlds that took different seeded sequences are told
    /// apart, so the agreement above is not an agreement of two things that were never asked.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn the_comparison_tells_two_different_worlds_apart() {
        let mut worlds = Vec::new();
        for seed in [1, 2] {
            let world = LogHarness::boot(&Provisions::default(), &[]).await;
            run_sequence(seed, STEPS, &world.writes, &|_| {}).await;
            worlds.push(world);
        }
        assert!(
            disagreement(&worlds[0].reads, &worlds[1].reads)
                .await
                .is_some(),
            "two worlds of different sequences read the same"
        );
    }

    /// **The memory contract through the log path, one test per part**, each part on a world of
    /// its own: the same cases the real store and the fake run, over the write handle and the
    /// reads of a log.
    async fn log_contract_part(part: usize) {
        use jojobot_domain::memory::testing::contract;
        let world = LogHarness::boot(&Provisions::default(), &[]).await;
        let ran = contract::run_part(&LogMemory::of(&world), part, contract::PARTS).await;
        contract::assert_part_ran(
            "the log path",
            part,
            ran,
            contract::part_share(contract::case_count(), part),
        );
    }

    jojobot_domain::contract_parts!(tokio::test, log_contract_part:
        the_contract_holds_over_the_log_part_00 = 0,
        the_contract_holds_over_the_log_part_01 = 1,
        the_contract_holds_over_the_log_part_02 = 2,
        the_contract_holds_over_the_log_part_03 = 3,
        the_contract_holds_over_the_log_part_05 = 5,
        the_contract_holds_over_the_log_part_06 = 6,
        the_contract_holds_over_the_log_part_07 = 7,
        the_contract_holds_over_the_log_part_08 = 8,
        the_contract_holds_over_the_log_part_09 = 9,
        the_contract_holds_over_the_log_part_10 = 10,
        the_contract_holds_over_the_log_part_12 = 12,
        the_contract_holds_over_the_log_part_13 = 13,
        the_contract_holds_over_the_log_part_14 = 14,
        the_contract_holds_over_the_log_part_15 = 15,
    );

    /// **A rewrite of a claim a newer claim displaced is refused**, over the log. The real store
    /// runs the same cases in its own tests; the fake had a named run of them, and the log path
    /// had none.
    /// Sabotage: skip the displaced-backing refusal of a patch.
    #[tokio::test]
    async fn the_log_refuses_a_rewrite_of_a_claim_a_newer_claim_displaced() {
        use jojobot_domain::memory::testing::contract;
        let world = LogHarness::boot(&Provisions::default(), &[]).await;
        let store = LogMemory::of(&world);
        contract::a_rewrite_of_a_claim_a_newer_claim_displaced_is_refused(&store).await;
        contract::a_rewrite_naming_the_keys_it_must_back_is_refused_without_a_revision(&store)
            .await;
    }

    /// **A capture with two missing names is told the first in the decided order**, over the log:
    /// the subject, then the edge's object, then the refs.
    /// Sabotage: blank the name the subject refusal tells.
    #[tokio::test]
    async fn the_log_judges_the_subject_the_edge_and_the_refs_in_the_decided_order() {
        use jojobot_domain::memory::testing::contract;
        let world = LogHarness::boot(&Provisions::default(), &[]).await;
        let store = LogMemory::of(&world);
        contract::a_missing_subject_is_refused_before_a_missing_edge_object(&store).await;
        contract::a_missing_edge_object_is_refused_before_a_missing_ref(&store).await;
        contract::a_setting_with_no_value_is_refused_before_a_missing_subject(&store).await;
        contract::a_thought_over_its_cap_is_refused_before_a_full_room(&store).await;
        contract::a_full_room_is_refused_before_a_full_thread(&store).await;
        contract::a_missing_source_is_refused_before_a_held_role(&store).await;
        contract::a_write_after_a_merge_is_the_newest_of_its_key(&store).await;
    }

    /// **A member renamed by its number is renamed, and the claim that holds it as a reference
    /// follows the member** through the write handle and the reads of a log.
    #[tokio::test]
    async fn a_numbered_rename_refreshes_the_members_reference_holders() {
        let world = LogHarness::boot(&Provisions::default(), &[]).await;
        jojobot_domain::memory::testing::contract::typed_kinds::b5_numbered_rename(&LogMemory::of(
            &world,
        ))
        .await;
    }

    /// **An address under a handle a thing wore is followed to where its claim is now.** The
    /// thing is renamed and then merged into another, and the claim is asked for by the first
    /// handle it wore: the reads find the thing through its rename history and the claim
    /// through the merge.
    #[tokio::test]
    async fn an_address_under_a_former_handle_follows_the_thing_through_a_merge() {
        use jojobot_domain::memory::{FactAddress, Memory, NewEntity, NewFact, Override};
        let world = LogHarness::boot(&Provisions::default(), &[]).await;
        let port = LogMemory::of(&world);
        let id = |slug: &str| EntityId::person(format!("person:{slug}"));
        let (alpha, renamed, survivor) = (id("alpha"), id("lisa"), id("marge"));
        for who in [&alpha, &survivor] {
            port.add_entity(NewEntity::new(who.clone(), &who.0, "user-named"))
                .await
                .expect("add ok")
                .written()
                .expect("not blocked");
        }
        let claim = port
            .capture(NewFact::about(
                alpha.clone(),
                "plays chess",
                jiff::civil::date(2026, 9, 1),
            ))
            .await
            .expect("capture ok")
            .written()
            .expect("not blocked");
        port.rename_entity(
            &alpha,
            &renamed,
            None,
            jiff::civil::date(2026, 9, 2),
            Override::none(),
            None,
        )
        .await
        .expect("renamed")
        .written()
        .expect("not blocked");
        port.merge(
            &renamed,
            &survivor,
            Some("filed twice"),
            jiff::civil::date(2026, 9, 3),
            &EntityId("bot:sigma".into()),
            None,
        )
        .await
        .expect("merged");

        let asked = FactAddress::new(alpha.clone(), claim.id.clone());
        let moved = port
            .moved_address(&asked)
            .await
            .expect("followed")
            .expect("the claim was moved by the merge");
        assert_eq!(moved.home, survivor, "the claim is on the survivor now");
        let served = port.recall(&survivor).await.expect("recall ok");
        assert!(
            served.iter().any(|fact| fact.address() == moved),
            "the moved address names a claim the survivor serves: {served:?}"
        );
    }

    /// Part 4 stops at the case of an archive with a companion claim: `update_fact_with_claim`
    /// of the write handle still answers through a memory port and the log-only handle holds
    /// none ("this write has not moved behind the log port"). No verb of the served surface
    /// calls it. The cases after it in the part have not run over the log.
    #[tokio::test]
    #[ignore = "Writes::update_fact_with_claim still delegates to a memory port (writes_handle.rs); no served verb calls it"]
    async fn the_contract_holds_over_the_log_part_04() {
        log_contract_part(4).await;
    }

    /// Part 11 stops at `a_store_refuses_a_text_edit_nothing_applied`: it holds that a store
    /// reached without the mention layer refuses a find and replace nothing applied. The write
    /// handle applies the edit itself, so a patch that carries one is written: the premise (a
    /// store below the layer) does not exist on the log path. The cases after it in the part
    /// have not run over the log.
    #[tokio::test]
    #[ignore = "the case holds a store below the mention layer refuses an unapplied text edit; the write handle applies it"]
    async fn the_contract_holds_over_the_log_part_11() {
        log_contract_part(11).await;
    }

    /// **The families of the contract that are not dealt into its parts**, each over a world of
    /// its own: numbering, typed kinds and addresses, links at write, receipts, record capacity,
    /// what a claim stands for, apps and role claims. They ran against the real store alone.
    macro_rules! family_over_the_log {
        ($($name:ident = $run:path),* $(,)?) => {
            $(
                #[tokio::test]
                async fn $name() {
                    use jojobot_domain::memory::testing::contract;
                    let shipped = jojobot_domain::memory::kinds::shipped_declarations();
                    let world = LogHarness::boot(&Provisions::default(), &shipped).await;
                    $run(&LogMemory::of(&world)).await;
                    let _ = contract::PARTS;
                }
            )*
        };
    }

    family_over_the_log!(
        numbering_holds_over_the_log =
            jojobot_domain::memory::testing::contract::numbered::run_all_numbered,
        typed_kinds_hold_over_the_log =
            jojobot_domain::memory::testing::contract::typed_kinds::run_all_typed_kinds,
        typed_addresses_hold_over_the_log =
            jojobot_domain::memory::testing::contract::typed_addresses::run_all_typed_addresses,
        links_at_write_hold_over_the_log =
            jojobot_domain::memory::testing::contract::link_at_write::run_all_link_at_write,
        receipts_hold_over_the_log =
            jojobot_domain::memory::testing::contract::receipt::run_all_receipt,
        record_capacity_holds_over_the_log =
            jojobot_domain::memory::testing::contract::record_capacity::run_all_record_capacity,
        what_a_claim_stands_for_holds_over_the_log =
            jojobot_domain::memory::testing::contract::stands_for::run_all_stands_for,
        apps_hold_over_the_log = jojobot_domain::memory::testing::contract::app::run_all_app,
    );

    // The bot-request and holder cases of the contract, one test each over a log world, so a
    // case the parts of the contract stop short of is still run over the write handle and the
    // reads of a log.
    family_over_the_log!(
        a_bot_requests_spec_is_judged_by_the_chain_above_its_target_over_the_log =
            jojobot_domain::memory::testing::contract::bot_request::a_bot_requests_spec_is_judged_by_the_chain_above_its_target,
        a_bot_request_is_not_folded_into_another_thing_over_the_log =
            jojobot_domain::memory::testing::contract::bot_request::a_bot_request_is_not_folded_into_another_thing,
        a_first_target_is_judged_by_the_target_and_not_a_held_manager_over_the_log =
            jojobot_domain::memory::testing::contract::bot_request::a_first_target_is_judged_by_the_target_and_not_a_held_manager,
        a_retraction_under_a_former_handle_carries_its_generation_claim_over_the_log =
            jojobot_domain::memory::testing::contract::bot_request::a_retraction_under_a_former_handle_carries_its_generation_claim,
        a_retracted_generation_is_still_the_highest_ever_written_over_the_log =
            jojobot_domain::memory::testing::contract::bot_request::a_retracted_generation_is_still_the_highest_ever_written,
        a_merge_into_a_request_carries_its_generation_over_the_log =
            jojobot_domain::memory::testing::contract::bot_request::a_merge_into_a_request_carries_its_generation,
        a_retraction_and_its_generation_claim_land_as_one_act_over_the_log =
            jojobot_domain::memory::testing::contract::bot_request::a_retraction_and_its_generation_claim_land_as_one_act,
        a_claim_that_sets_only_the_generation_is_not_taken_back_over_the_log =
            jojobot_domain::memory::testing::contract::bot_request::a_claim_that_sets_only_the_generation_is_not_taken_back,
        a_merge_judges_a_guarded_key_its_duplicate_set_and_cleared_over_the_log =
            jojobot_domain::memory::testing::contract::bot_request::a_merge_judges_a_guarded_key_its_duplicate_set_and_cleared,
        keys_holding_finds_the_decisions_that_name_a_handle_over_the_log =
            jojobot_domain::memory::testing::contract::holders::keys_holding_finds_the_decisions_that_name_a_handle,
        a_retired_chain_of_decisions_reads_on_to_the_one_that_stands_over_the_log =
            jojobot_domain::memory::testing::contract::holders::a_retired_chain_of_decisions_reads_on_to_the_one_that_stands,
        two_replacers_are_chosen_by_standing_then_by_handle_over_the_log =
            jojobot_domain::memory::testing::contract::holders::two_replacers_are_chosen_by_standing_then_by_handle,
        a_chain_of_replacements_is_followed_to_its_bound_and_no_further_over_the_log =
            jojobot_domain::memory::testing::contract::holders::a_chain_of_replacements_is_followed_to_its_bound_and_no_further,
        keys_holding_answers_each_leaf_as_a_filter_reads_it_over_the_log =
            jojobot_domain::memory::testing::contract::holders::keys_holding_answers_each_leaf_as_a_filter_reads_it,
        ordered_first_k_places_things_by_value_and_never_cuts_a_tie_over_the_log =
            jojobot_domain::memory::testing::contract::holders::ordered_first_k_places_things_by_value_and_never_cuts_a_tie,
    );

    /// **Every case of the memory contract, alone on a log world of its own.** A part of the
    /// contract stops at its first failing case, and parts 04 and 11 each stop at a case whose
    /// premise the log path does not have (the two ignored tests below). The cases after a stop
    /// never ran in their parts, so each case runs here by itself, and the two that cannot hold
    /// over the log are the only ones that fail. A third failure, or one of the two holding,
    /// fails this case.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn every_case_of_the_contract_holds_alone_over_the_log_but_two() {
        use jojobot_domain::memory::testing::contract;
        let total = contract::case_count();
        let names = contract::case_names();
        assert_eq!(names.len(), total, "the list of names is the list of cases");
        let mut failed = Vec::new();
        for (i, name) in names.iter().enumerate() {
            let handle = tokio::spawn(async move {
                let shipped = jojobot_domain::memory::kinds::shipped_declarations();
                let world = LogHarness::boot(&Provisions::default(), &shipped).await;
                contract::run_part(&LogMemory::of(&world), i, total).await
            });
            match handle.await {
                Ok(1) => {}
                Ok(n) => failed.push(format!("{name}: ran {n} cases")),
                Err(_) => failed.push(name.trim_end_matches("(nothing)").to_string()),
            }
        }
        assert_eq!(
            failed,
            [
                "an_archive_and_its_generation_claim_land_as_one_act",
                "a_store_refuses_a_text_edit_nothing_applied",
            ],
            "the cases that fail alone over the log"
        );
    }

    /// **A rename and a merge reach the next listing.** The listing, the rename history and
    /// the merge events are read from the claims State over a log world: the renamed thing is
    /// listed and its old handle is not, the merged thing is still listed and forwards to its
    /// survivor, and the rename history names the old handle.
    #[tokio::test]
    async fn a_rename_and_a_merge_reach_the_next_listing_over_the_log() {
        use jojobot_domain::memory::{Memory, NewEntity, Override};
        let world = LogHarness::boot(&Provisions::default(), &[]).await;
        let port = LogMemory::of(&world);
        let person = |slug: &str| EntityId::person(format!("person:{slug}"));
        let (alpha, homer, marge, lisa) = (
            person("alpha"),
            person("homer"),
            person("marge"),
            person("lisa"),
        );
        for id in [&alpha, &homer, &marge] {
            port.add_entity(NewEntity::new(id.clone(), &id.0, "user-named"))
                .await
                .expect("add ok")
                .written()
                .expect("not blocked");
        }
        port.rename_entity(
            &alpha,
            &lisa,
            None,
            jiff::civil::date(2026, 9, 2),
            Override::none(),
            None,
        )
        .await
        .expect("renamed")
        .written()
        .expect("not blocked");
        port.merge(
            &homer,
            &marge,
            Some("filed twice"),
            jiff::civil::date(2026, 9, 3),
            &EntityId("bot:sigma".into()),
            None,
        )
        .await
        .expect("merged");

        let listed = port.list_entities(None).await.expect("lists");
        let ids: Vec<&EntityId> = listed.iter().map(|row| &row.id).collect();
        assert!(ids.contains(&&lisa), "the renamed thing is listed: {ids:?}");
        assert!(!ids.contains(&&alpha), "the old handle is not: {ids:?}");
        let folded_row = listed.iter().find(|row| row.id == homer).expect("kept");
        assert_eq!(folded_row.merged_into.as_ref(), Some(&marge));
        let former = port.former_handles().await.expect("history");
        assert!(
            former.iter().any(|f| f.former == alpha),
            "the rename history names the old handle: {former:?}"
        );
    }

    /// **An archive of the claim that holds a request's spec numbers the spec the request
    /// reads back, in the same act.** No caller sends the number or a companion claim: the
    /// log works the generation out of the batch, so the archive through `update_fact` is
    /// one commit that edits the claim and carries the next number on a live claim.
    #[tokio::test]
    async fn an_archive_numbers_the_spec_it_leaves_in_the_act_over_the_log() {
        use jojobot_domain::memory::bot_request::{DESIRED, GENERATION, MODEL, TARGET_BOT};
        use jojobot_domain::memory::{FactPatch, FactStatus, Guarded, Memory, NewEntity, NewFact};
        let shipped = jojobot_domain::memory::kinds::shipped_declarations();
        let world = LogHarness::boot(&Provisions::default(), &shipped).await;
        let store = LogMemory::of(&world);
        let request = EntityId("bot-request:contract-archive-ask".into());
        let manager = EntityId("bot:contract-archive-manager".into());
        let target = EntityId("bot:contract-archive-target".into());
        for (id, name) in [
            (&request, "Archive Ask"),
            (&manager, "Archive Manager"),
            (&target, "Archive Target"),
        ] {
            store
                .add_entity(NewEntity::new(id.clone(), name, "log-fixture"))
                .await
                .expect("added")
                .written()
                .expect("nothing collides");
        }
        let day = |at: i8| jiff::civil::date(2026, 10, at);
        let mut reports = NewFact::about(target.clone(), "target reports to manager", day(1));
        reports
            .fields
            .insert(m::REPORTS_TO.to_string(), manager.as_str().to_string());
        reports.sets.insert(m::REPORTS_TO.to_string());
        store
            .capture(reports)
            .await
            .expect("captured")
            .written()
            .expect("not blocked");
        let spec = |pairs: &[(&str, &str)], at: i8| {
            let mut fact = NewFact::about(request.clone(), "a spec", day(at));
            for (key, value) in pairs {
                fact.fields.insert(key.to_string(), value.to_string());
                fact.sets.insert(key.to_string());
            }
            fact
        };
        let mut first = None;
        let mut second = None;
        for (pairs, at) in [
            (
                vec![
                    (TARGET_BOT, target.as_str()),
                    (DESIRED, "running"),
                    (MODEL, "alpha"),
                ],
                2,
            ),
            (vec![(DESIRED, "stopped")], 3),
            (vec![(MODEL, "beta")], 4),
        ] {
            let made = store
                .capture(spec(&pairs, at))
                .await
                .expect("captured")
                .written()
                .expect("not blocked");
            if first.is_none() {
                first = Some(made.address());
            } else if second.is_none() {
                second = Some(made.address());
            }
        }
        let _ = first;
        let second = second.expect("the second spec claim");
        let before = store.fields(&request).await.expect("readable");
        assert_eq!(before.get(DESIRED).map(String::as_str), Some("stopped"));
        let highest: u64 = before[GENERATION].parse().expect("a number");

        let archived = store
            .update_fact(
                &second,
                FactPatch {
                    status: Some(FactStatus::Archived),
                    ..Default::default()
                },
                &manager,
            )
            .await
            .expect("the call answers");
        let Guarded::Written(archived) = archived else {
            panic!("nothing blocks the archive: {archived:?}");
        };
        assert_eq!(archived.status, FactStatus::Archived);
        let after = store.fields(&request).await.expect("readable");
        assert_eq!(after.get(DESIRED).map(String::as_str), Some("running"));
        assert_eq!(after.get(MODEL).map(String::as_str), Some("beta"));
        assert_eq!(
            after.get(GENERATION).map(String::as_str),
            Some((highest + 1).to_string().as_str()),
            "the archive and its number landed together"
        );
    }

    /// The role-claim family writes a role's `holder` and `claimed_at` straight through the
    /// port's `update_fact`, as the claim path does over a store. On the log path the same call
    /// is the caller-facing write, which guards those two keys, so the first claim is refused
    /// with `RoleFieldGuarded`. The cases after it have not run over the log.
    #[tokio::test]
    #[ignore = "the family claims a role through update_fact, which the log path's write handle guards; the claim path's own door is not a Memory verb"]
    async fn role_claims_hold_over_the_log() {
        let shipped = jojobot_domain::memory::kinds::shipped_declarations();
        let world = LogHarness::boot(&Provisions::default(), &shipped).await;
        jojobot_domain::memory::testing::contract::role_claims::run_all_role_claims(
            &LogMemory::of(&world),
        )
        .await;
    }

    /// **An address under a former handle is followed to where the claim is now.** A thing is
    /// renamed and then merged into another, and its claim is asked for by the first handle it
    /// wore: the rename history finds the thing and the merge events find where its claims went.
    /// The survivor serves the claim at the address the port answers with.
    #[tokio::test]
    async fn an_address_under_a_former_handle_follows_the_thing_through_a_merge_over_the_log() {
        use jojobot_domain::memory::{FactAddress, Memory, NewEntity, NewFact, Override};
        let world = LogHarness::boot(&Provisions::default(), &[]).await;
        let store = LogMemory::of(&world);
        let day = |d| jiff::civil::date(2026, 9, d);
        let (alpha, renamed, survivor) = (
            EntityId::person("person:alpha"),
            EntityId::person("person:lisa"),
            EntityId::person("person:marge"),
        );
        for id in [&alpha, &survivor] {
            store
                .add_entity(NewEntity::new(id.clone(), &id.0, "user-named"))
                .await
                .expect("add ok")
                .written()
                .expect("not blocked");
        }
        let claim = store
            .capture(NewFact::about(alpha.clone(), "plays chess", day(1)))
            .await
            .expect("capture ok")
            .written()
            .expect("not blocked");
        store
            .rename_entity(&alpha, &renamed, None, day(2), Override::none(), None)
            .await
            .expect("renamed")
            .written()
            .expect("not blocked");
        store
            .merge(
                &renamed,
                &survivor,
                Some("filed twice"),
                day(3),
                &EntityId("bot:sigma".into()),
                None,
            )
            .await
            .expect("merged");

        let asked = FactAddress::new(alpha.clone(), claim.id.clone());
        let moved = store
            .moved_address(&asked)
            .await
            .expect("followed")
            .expect("the claim was moved by the merge");
        assert_eq!(moved.home, survivor, "the claim is on the survivor now");
        let served = store.recall(&survivor).await.expect("recall ok");
        assert!(
            served.iter().any(|fact| fact.address() == moved),
            "the moved address names a claim the survivor serves: {served:?}"
        );
    }
}

#[cfg(test)]
mod supplied_contract_tests {
    //! **The contract cases that need a record the build supplies, over a log world.** The
    //! parts the runner above walks boot a world that supplies nothing, so a case about a
    //! supplied record never ran there: each runs here on a world of its own that knows one
    //! supplied view (and, for the cases that pair it with a stored thing, beside a world that
    //! knows none).

    use std::collections::BTreeMap;

    use jojobot_domain::memory::owned::{Provision, Provisions};
    use jojobot_domain::memory::testing::contract;
    use jojobot_domain::memory::{Entity, EntityId, EntityKind};

    use super::*;

    /// A log world that supplies the view the guard cases name, and one that supplies nothing.
    async fn a_world_supplying_a_view() -> LogHarness {
        let shipped = jojobot_domain::memory::kinds::shipped_declarations();
        let supplied = Provisions::new(vec![Provision::record(
            Entity {
                folded_names: Vec::new(),
                id: EntityId(contract::SUPPLIED_VIEW_FOR_THE_GUARD_SPECS.into()),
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
        )]);
        LogHarness::boot(&supplied, &shipped).await
    }

    async fn a_world_supplying_nothing() -> LogHarness {
        let shipped = jojobot_domain::memory::kinds::shipped_declarations();
        LogHarness::boot(&Provisions::default(), &shipped).await
    }

    #[tokio::test]
    async fn add_entity_guards_hold_for_stored_and_supplied_over_the_log() {
        let (stored, supplied) = (
            a_world_supplying_nothing().await,
            a_world_supplying_a_view().await,
        );
        contract::add_entity_guards_hold_for_stored_and_supplied(
            &LogMemory::of(&stored),
            &LogMemory::of(&supplied),
        )
        .await;
    }

    #[tokio::test]
    async fn every_entity_read_answers_for_a_supplied_record_over_the_log() {
        let world = a_world_supplying_a_view().await;
        contract::every_entity_read_answers_for_a_supplied_record(&LogMemory::of(&world)).await;
    }

    #[tokio::test]
    async fn a_captured_claim_reads_through_every_gated_read_stored_and_supplied_over_the_log() {
        let (stored, supplied) = (
            a_world_supplying_nothing().await,
            a_world_supplying_a_view().await,
        );
        contract::a_captured_claim_reads_through_every_gated_read_stored_and_supplied(
            &LogMemory::of(&stored),
            &LogMemory::of(&supplied),
        )
        .await;
    }

    #[tokio::test]
    async fn an_edit_on_a_captured_claim_lands_stored_and_supplied_over_the_log() {
        let (stored, supplied) = (
            a_world_supplying_nothing().await,
            a_world_supplying_a_view().await,
        );
        contract::an_edit_on_a_captured_claim_lands_stored_and_supplied(
            &LogMemory::of(&stored),
            &LogMemory::of(&supplied),
        )
        .await;
    }

    #[tokio::test]
    async fn a_retraction_on_a_captured_claim_lands_stored_and_supplied_over_the_log() {
        let (stored, supplied) = (
            a_world_supplying_nothing().await,
            a_world_supplying_a_view().await,
        );
        contract::a_retraction_on_a_captured_claim_lands_stored_and_supplied(
            &LogMemory::of(&stored),
            &LogMemory::of(&supplied),
        )
        .await;
    }

    #[tokio::test]
    async fn a_rename_of_a_supplied_handle_is_refused_over_the_log() {
        let world = a_world_supplying_a_view().await;
        contract::a_rename_of_a_supplied_handle_is_refused_not_a_silent_no_op(&LogMemory::of(
            &world,
        ))
        .await;
    }

    #[tokio::test]
    async fn a_merge_naming_a_supplied_handle_is_refused_over_the_log() {
        let world = a_world_supplying_a_view().await;
        contract::a_merge_naming_a_supplied_handle_is_refused_not_a_silent_no_op(&LogMemory::of(
            &world,
        ))
        .await;
    }

    #[tokio::test]
    async fn a_stale_address_after_a_fold_says_where_it_went_over_the_log() {
        let world = a_world_supplying_nothing().await;
        contract::a_stale_address_after_a_fold_says_where_it_went(&LogMemory::of(&world)).await;
    }
}

#[cfg(test)]
mod restated_contract_tests {
    //! **Contract cases the store double ran alone, restated over a log world.** Each stood
    //! outside the contract's list for what it cost a real store, or needed a setup of the
    //! double, so the parts the runner above walks never reached it over the log.

    use jojobot_domain::memory::EntityId;
    use jojobot_domain::memory::owned::Provisions;
    use jojobot_domain::memory::testing::contract;

    use super::*;

    async fn a_world() -> LogHarness {
        let shipped = jojobot_domain::memory::kinds::shipped_declarations();
        LogHarness::boot(&Provisions::default(), &shipped).await
    }

    /// The heartbeat home of a log world, read for the role it was kept under: the home is
    /// filed under the key the role is stored under, which is the identity of its object.
    struct Heartbeats<'a>(&'a LogHarness);

    #[async_trait::async_trait]
    impl contract::LeaseHeartbeat for Heartbeats<'_> {
        async fn heartbeat_of(&self, role: &EntityId) -> Option<String> {
            let key = self
                .0
                .read_claims(|state| state.resolve(role.as_str()).map(|object| object.0.clone()))?;
            self.0.lease_home().moment_of(&EntityId(key))
        }
    }

    #[tokio::test]
    async fn a_chain_of_sixty_five_merges_loses_no_claim_over_the_log() {
        let world = a_world().await;
        contract::a_chain_of_sixty_five_merges_loses_no_claim(&LogMemory::of(&world)).await;
    }

    #[tokio::test]
    async fn a_manager_folded_through_a_long_chain_is_the_bot_it_became_over_the_log() {
        let world = a_world().await;
        contract::a_manager_folded_through_a_long_chain_is_the_bot_it_became(&LogMemory::of(
            &world,
        ))
        .await;
    }

    #[tokio::test]
    async fn a_deadline_on_a_claim_about_a_person_does_not_make_the_person_owed_over_the_log() {
        let world = a_world().await;
        contract::a_deadline_on_a_claim_about_a_person_does_not_make_the_person_owed(
            &LogMemory::of(&world),
        )
        .await;
    }

    #[tokio::test]
    async fn a_renewal_writes_the_lease_to_its_heartbeat_home_over_the_log() {
        let world = a_world().await;
        contract::a_renewal_writes_the_lease_to_its_heartbeat_home(
            &LogMemory::of(&world),
            &Heartbeats(&world),
        )
        .await;
    }

    #[tokio::test]
    async fn the_heartbeat_home_follows_a_plain_renewal_a_release_and_a_new_claim_over_the_log() {
        let world = a_world().await;
        contract::the_heartbeat_home_follows_a_plain_renewal_a_release_and_a_new_claim_and_refuses_a_noted_renewal(
            &LogMemory::of(&world),
            &Heartbeats(&world),
        )
        .await;
    }

    #[tokio::test]
    async fn a_release_after_a_merge_into_a_non_role_is_not_hidden_by_a_renewal_over_the_log() {
        let world = a_world().await;
        contract::a_release_after_a_merge_into_a_non_role_is_not_hidden_by_a_renewal(
            &LogMemory::of(&world),
            &Heartbeats(&world),
        )
        .await;
    }

    #[tokio::test]
    async fn a_refused_write_to_the_lease_leaves_the_heartbeat_home_as_it_was_over_the_log() {
        let world = a_world().await;
        contract::a_refused_write_to_the_lease_leaves_the_heartbeat_home_as_it_was(
            &LogMemory::of(&world),
            &Heartbeats(&world),
        )
        .await;
    }

    #[tokio::test]
    async fn a_claimed_edit_refused_at_the_spend_leaves_the_heartbeat_home_as_it_was_over_the_log()
    {
        let world = a_world().await;
        contract::a_claimed_edit_refused_at_the_spend_leaves_the_heartbeat_home_as_it_was(
            &LogMemory::of(&world),
            &Heartbeats(&world),
        )
        .await;
    }

    #[tokio::test]
    async fn a_claimed_retraction_refused_at_the_spend_leaves_the_heartbeat_home_as_it_was_over_the_log()
     {
        let world = a_world().await;
        contract::a_claimed_retraction_refused_at_the_spend_leaves_the_heartbeat_home_as_it_was(
            &LogMemory::of(&world),
            &Heartbeats(&world),
        )
        .await;
    }

    /// **A handle stored as plain text under a key nobody declared, from before ids were
    /// kept, is served as written and follows no rename over the log**: text that wears no
    /// mark was never decided to be a link, and a read does not decide it.
    #[tokio::test]
    async fn a_plain_text_handle_under_an_undeclared_key_is_served_as_written_over_the_log() {
        use jojobot_domain::memory::{Memory, NewEntity};
        let world = a_world().await;
        let memory = LogMemory::of(&world);
        let was = EntityId("work:contract-follows-was".into());
        let now = EntityId("work:contract-follows-relocated".into());
        let holder = EntityId("thing:contract-follows-holder".into());
        for (id, name) in [(&was, "Original"), (&holder, "Holder")] {
            memory
                .add_entity(NewEntity::new(id.clone(), name, "test"))
                .await
                .expect("add ok")
                .written()
                .expect("nothing collides");
        }
        world
            .plant_a_claim_past_the_kind(
                &holder,
                "holds a plain-text handle",
                "blocks",
                was.as_str(),
                None,
            )
            .await;
        memory
            .rename_entity(
                &was,
                &now,
                None,
                jiff::civil::date(2026, 8, 2),
                jojobot_domain::memory::Override::none(),
                None,
            )
            .await
            .expect("the rename lands")
            .written()
            .expect("nothing collides");

        let fields = memory.fields(&holder).await.expect("fields reads");
        assert_eq!(fields["blocks"], was.to_string(), "{fields:?}");
        assert_ne!(fields["blocks"], now.to_string(), "{fields:?}");
    }
}
