//! **The memory port over the log alone**, for the cases that hold a rule through the port's
//! verbs and its reads, as the shared memory contract and the seeded command sequences do.
//!
//! Every write goes through a [`Writes`] over the log and every read through a [`Reads`] over
//! the State, so a case that takes a `&LogMemory` runs against the path the served process
//! runs. Nothing here decides anything: a verb is the write handle's verb of the same name.

use std::collections::BTreeMap;

use async_trait::async_trait;
use jiff::civil::Date;

use crate::log::claims::{ClaimsLender, Reads, Writes};
use crate::memory as m;
use crate::memory::{EntityId, MemoryError};

/// The write handle and the reads of a log world, as a memory port.
pub struct LogMemory {
    writes: Writes,
    reads: Reads,
}

/// A world that holds the write handle and the reads of one log.
pub trait LogWorld {
    /// The write handle of the world.
    fn world_writes(&self) -> Writes;
    /// The reads of the world.
    fn world_reads(&self) -> Reads;
}

impl LogMemory {
    /// The port over the writes and the reads of `world`.
    pub fn of(world: &impl LogWorld) -> LogMemory {
        Self::over(world.world_writes(), world.world_reads())
    }

    /// The contract bridge over the concrete handles of a log world.
    pub fn over(writes: Writes, reads: Reads) -> LogMemory {
        LogMemory { writes, reads }
    }

    /// The write handle under the port.
    pub fn writes(&self) -> &Writes {
        &self.writes
    }

    /// The reads under the port.
    pub fn reads(&self) -> &Reads {
        &self.reads
    }

    pub fn image_field(&self, entity: &EntityId, key: &str) -> Option<Option<String>> {
        self.reads.image_field(entity, key)
    }

    pub async fn add_entity(
        &self,
        new: m::NewEntity,
    ) -> Result<m::Guarded<m::Entity>, MemoryError> {
        self.writes.add_entity(new).await
    }

    pub async fn add_entity_with_first_claim(
        &self,
        new: m::NewEntity,
        first: m::NewFact,
    ) -> Result<m::Guarded<(m::Entity, m::Fact)>, MemoryError> {
        self.writes.add_entity_with_first_claim(new, first).await
    }

    pub async fn update_entity_with_claim(
        &self,
        handle: &EntityId,
        patch: m::EntityPatch,
        claim: m::NewFact,
    ) -> Result<m::Guarded<(m::Entity, m::Fact)>, MemoryError> {
        self.writes
            .update_entity_with_claim(handle, patch, claim)
            .await
    }

    pub async fn capture_companion(
        &self,
        claim: m::NewFact,
    ) -> Result<m::Guarded<m::Fact>, MemoryError> {
        let _ = claim;
        Err(MemoryError::Store(
            "the log path writes the claim of a supplied edit inside the edit".into(),
        ))
    }

    pub async fn retract_with_claim(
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

    pub async fn list_entities(
        &self,
        kind: Option<m::EntityKind>,
    ) -> Result<Vec<m::Entity>, MemoryError> {
        self.reads.list_entities(kind).await
    }

    pub async fn former_handles(&self) -> Result<Vec<m::FormerHandle>, MemoryError> {
        self.reads.former_handles().await
    }

    pub async fn backing(
        &self,
        entity: &EntityId,
    ) -> Result<BTreeMap<String, m::FieldBacking>, MemoryError> {
        self.reads.backing(entity).await
    }

    pub async fn built_on(&self, source: &m::FactAddress) -> Result<Vec<m::Fact>, MemoryError> {
        self.reads.built_on(source).await
    }

    pub async fn thought_writers(&self, thread: &EntityId) -> Result<Vec<EntityId>, MemoryError> {
        self.reads.thought_writers(thread).await
    }

    pub async fn keys_holding(
        &self,
        key: &str,
        test: &m::filter::Test,
        kind: Option<m::EntityKind>,
    ) -> Result<Vec<EntityId>, MemoryError> {
        self.reads.keys_holding(key, test, kind).await
    }

    pub async fn ordered_first_k(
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

    pub async fn referring_to(&self, target: &EntityId) -> Result<Vec<m::Fact>, MemoryError> {
        self.reads.referring_to(target).await
    }

    pub async fn children(&self, parent: &EntityId) -> Result<Vec<EntityId>, MemoryError> {
        self.reads.children(parent).await
    }

    pub async fn update_entity(
        &self,
        handle: &EntityId,
        patch: m::EntityPatch,
    ) -> Result<m::Guarded<m::Entity>, MemoryError> {
        self.writes.update_entity(handle, patch).await
    }

    pub async fn rename_entity(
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

    pub async fn archive_entity(
        &self,
        id: &EntityId,
        reason: &str,
        session: Option<&str>,
    ) -> Result<m::Entity, MemoryError> {
        self.writes.archive_entity(id, reason, session).await
    }

    pub async fn restore_entity(
        &self,
        id: &EntityId,
        history: Option<&m::restore_history::RestoreHistory>,
        session: Option<&str>,
    ) -> Result<(m::Entity, m::Archived, Option<m::Fact>), MemoryError> {
        self.writes.restore_entity(id, history, session).await
    }

    pub async fn capture(&self, fact: m::NewFact) -> Result<m::Guarded<m::Fact>, MemoryError> {
        self.writes.capture(fact).await
    }

    pub async fn capture_many(
        &self,
        facts: Vec<m::NewFact>,
        continuation_of: BTreeMap<usize, usize>,
    ) -> Result<m::Guarded<Vec<m::Fact>>, MemoryError> {
        self.writes.capture_many(facts, continuation_of).await
    }

    pub async fn recall(&self, subject: &EntityId) -> Result<Vec<m::Fact>, MemoryError> {
        self.reads.recall(subject).await
    }

    pub async fn update_fact(
        &self,
        address: &m::FactAddress,
        patch: m::FactPatch,
        caller: &EntityId,
    ) -> Result<m::Guarded<m::Fact>, MemoryError> {
        self.writes.update_fact(address, patch, caller).await
    }

    pub async fn history(
        &self,
        entity: &EntityId,
        key: &str,
    ) -> Result<Vec<m::FieldWrite>, MemoryError> {
        self.reads.history(entity, key).await
    }

    pub async fn claim_history(
        &self,
        address: &m::FactAddress,
    ) -> Result<Vec<m::ClaimWrite>, MemoryError> {
        self.reads.claim_history(address).await
    }

    pub async fn entity_history(
        &self,
        entity: &EntityId,
    ) -> Result<Vec<m::EntityVersion>, MemoryError> {
        self.reads.entity_history(entity).await
    }

    pub async fn keys_kept_off_the_thing(
        &self,
        address: &m::FactAddress,
    ) -> Result<std::collections::BTreeSet<String>, MemoryError> {
        self.reads.keys_kept_off_the_thing(address).await
    }

    pub async fn claim_histories(
        &self,
        entity: &EntityId,
    ) -> Result<std::collections::HashMap<m::FactId, Vec<m::ClaimWrite>>, MemoryError> {
        self.reads.claim_histories(entity).await
    }

    pub async fn merge_events(
        &self,
        entity: Option<&EntityId>,
    ) -> Result<Vec<m::MergeEvent>, MemoryError> {
        self.reads.merge_events(entity).await
    }

    pub async fn moved_address(
        &self,
        address: &m::FactAddress,
    ) -> Result<Option<m::FactAddress>, MemoryError> {
        self.reads.moved_address(address).await
    }

    pub async fn unmapped_claims(
        &self,
        entity: &EntityId,
    ) -> Result<Vec<m::unmapped::UnmappedClaim>, MemoryError> {
        self.reads.unmapped_claims(entity).await
    }

    pub async fn key_trails(&self, entity: &EntityId) -> Result<m::KeyTrails, MemoryError> {
        self.reads.key_trails(entity).await
    }

    pub async fn fields(&self, entity: &EntityId) -> Result<BTreeMap<String, String>, MemoryError> {
        self.reads.fields(entity).await
    }

    pub async fn field_ages(&self, entity: &EntityId) -> Result<m::FieldAges, MemoryError> {
        self.reads.field_ages(entity).await
    }

    pub async fn record_app_event(
        &self,
        event: crate::app::AppEvent,
    ) -> Result<crate::app::AppOutcome, MemoryError> {
        self.writes.record_app_event(event).await
    }

    pub async fn echoed_defaults(
        &self,
        entity: &EntityId,
        fields: &BTreeMap<String, String>,
    ) -> Vec<String> {
        self.reads
            .echoed_defaults(entity, fields)
            .await
            .unwrap_or_default()
    }

    pub async fn retract(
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

    pub async fn merge(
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

    pub async fn set_prose(
        &self,
        entity: &EntityId,
        prose: &str,
        session: Option<&str>,
    ) -> Result<String, MemoryError> {
        self.writes.set_prose(entity, prose, session).await
    }

    pub async fn scan(&self) -> Result<Vec<m::search::DocScan>, MemoryError> {
        self.reads.scan().await
    }

    pub async fn scan_entity(
        &self,
        entity: &EntityId,
    ) -> Result<Option<m::search::DocScan>, MemoryError> {
        self.reads.scan_entity(entity).await
    }

    pub async fn names(&self, wanted: &m::Wanted) -> Result<Option<m::Names>, MemoryError> {
        self.reads.names(wanted).await
    }

    pub fn claims_lender(&self) -> Option<std::sync::Arc<dyn ClaimsLender>> {
        self.reads.claims_lender()
    }

    pub async fn declare_type(
        &self,
        declared: m::types::DeclaredType,
        by_session: Option<&str>,
    ) -> Result<m::types::DeclaredType, MemoryError> {
        self.writes.declare_type(declared, by_session).await
    }

    pub async fn declared_types(&self) -> Result<Vec<m::types::DeclaredType>, MemoryError> {
        self.reads.declared_types().await
    }

    pub async fn declared_types_shared(
        &self,
    ) -> Result<std::sync::Arc<Vec<m::types::DeclaredType>>, MemoryError> {
        self.reads.declared_types_shared().await
    }

    pub async fn displaced_type(
        &self,
        name: &str,
    ) -> Result<Option<m::types::Displaced>, MemoryError> {
        self.reads.displaced_type(name).await
    }

    pub async fn declared_kinds(&self) -> Result<Vec<(String, m::types::Origin)>, MemoryError> {
        self.reads.declared_kinds().await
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
        let _ = claim;
        Err(MemoryError::Store(
            "the log path writes the claim of a supplied edit inside the edit".into(),
        ))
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
        event: crate::app::AppEvent,
    ) -> Result<crate::app::AppOutcome, MemoryError> {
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
