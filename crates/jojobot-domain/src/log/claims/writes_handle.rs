//! **The memory writes, through one handle.**
//!
//! A [`Writes`] is the twin of [`Reads`](super::Reads): a concrete, cheaply cloned
//! handle that a caller names instead of the whole `Memory` port. Each write it offers
//! keeps the port's name, argument types and [`MemoryError`] result, so a caller
//! changes its type and nothing else, and a write answers, stamps its receipt and maps
//! its errors exactly as the port's does.
//!
//! **No new write path.** The handle submits through what the port's write methods do
//! today. STEP 5a of the memory track moves the bodies of those methods behind it and
//! leaves the port calling the handle; until that lands, the handle calls the port, so
//! the callers can move onto it first (5b).

use std::sync::Arc;

use jiff::civil::Date;

use crate::memory::{
    self as memory, Archived, Entity, EntityId, EntityPatch, Fact, FactAddress, FactPatch, Guarded,
    Memory, MemoryError, Merge, NewEntity, NewFact, Retraction, types,
};

/// **A cheap handle on the memory writes.** Cloning it shares the one write path.
#[derive(Clone)]
pub struct Writes {
    submit: Arc<dyn Memory>,
}

impl Writes {
    /// The handle over the write path of `memory`: the stack the process serves
    /// through, so a write through the handle is the write the port makes.
    pub fn over(memory: Arc<dyn Memory>) -> Writes {
        Writes { submit: memory }
    }

    // ── entities ──────────────────────────────────────────────────────────

    pub async fn add_entity(&self, new: NewEntity) -> Result<Guarded<Entity>, MemoryError> {
        self.submit.add_entity(new).await
    }

    pub async fn add_entity_with_first_claim(
        &self,
        new: NewEntity,
        first: NewFact,
    ) -> Result<Guarded<(Entity, Fact)>, MemoryError> {
        self.submit.add_entity_with_first_claim(new, first).await
    }

    pub async fn update_entity(
        &self,
        handle: &EntityId,
        patch: EntityPatch,
    ) -> Result<Guarded<Entity>, MemoryError> {
        self.submit.update_entity(handle, patch).await
    }

    pub async fn update_entity_with_claim(
        &self,
        handle: &EntityId,
        patch: EntityPatch,
        claim: NewFact,
    ) -> Result<Guarded<(Entity, Fact)>, MemoryError> {
        self.submit
            .update_entity_with_claim(handle, patch, claim)
            .await
    }

    pub async fn rename_entity(
        &self,
        from: &EntityId,
        to: &EntityId,
        parent: Option<EntityId>,
        date: Date,
        resemblance: memory::Override<'_>,
        session: Option<&str>,
    ) -> Result<Guarded<Entity>, MemoryError> {
        self.submit
            .rename_entity(from, to, parent, date, resemblance, session)
            .await
    }

    pub async fn archive_entity(
        &self,
        id: &EntityId,
        reason: &str,
        session: Option<&str>,
    ) -> Result<Entity, MemoryError> {
        self.submit.archive_entity(id, reason, session).await
    }

    pub async fn restore_entity(
        &self,
        id: &EntityId,
        history: Option<&memory::restore_history::RestoreHistory>,
        session: Option<&str>,
    ) -> Result<(Entity, Archived, Option<Fact>), MemoryError> {
        self.submit.restore_entity(id, history, session).await
    }

    pub async fn merge(
        &self,
        folded: &EntityId,
        survivor: &EntityId,
        reason: Option<&str>,
        date: Date,
        caller: &EntityId,
        session: Option<&str>,
    ) -> Result<Merge, MemoryError> {
        self.submit
            .merge(folded, survivor, reason, date, caller, session)
            .await
    }

    pub async fn set_prose(
        &self,
        entity: &EntityId,
        prose: &str,
        session: Option<&str>,
    ) -> Result<String, MemoryError> {
        self.submit.set_prose(entity, prose, session).await
    }

    // ── claims ────────────────────────────────────────────────────────────

    pub async fn capture(&self, fact: NewFact) -> Result<Guarded<Fact>, MemoryError> {
        self.submit.capture(fact).await
    }

    pub async fn capture_many(
        &self,
        facts: Vec<NewFact>,
        continuation_of: std::collections::BTreeMap<usize, usize>,
    ) -> Result<Guarded<Vec<Fact>>, MemoryError> {
        self.submit.capture_many(facts, continuation_of).await
    }

    pub async fn capture_companion(&self, claim: NewFact) -> Result<Guarded<Fact>, MemoryError> {
        self.submit.capture_companion(claim).await
    }

    pub async fn update_fact(
        &self,
        address: &FactAddress,
        patch: FactPatch,
        caller: &EntityId,
    ) -> Result<Guarded<Fact>, MemoryError> {
        self.submit.update_fact(address, patch, caller).await
    }

    pub async fn update_fact_with_claim(
        &self,
        address: &FactAddress,
        patch: FactPatch,
        caller: &EntityId,
        claim: NewFact,
    ) -> Result<Guarded<(Fact, Fact)>, MemoryError> {
        self.submit
            .update_fact_with_claim(address, patch, caller, claim)
            .await
    }

    pub async fn retract(
        &self,
        address: &FactAddress,
        reason: Option<&str>,
        date: Date,
        caller: &EntityId,
        session: Option<&str>,
    ) -> Result<Retraction, MemoryError> {
        self.submit
            .retract(address, reason, date, caller, session)
            .await
    }

    pub async fn retract_with_claim(
        &self,
        address: &FactAddress,
        reason: Option<&str>,
        date: Date,
        caller: &EntityId,
        session: Option<&str>,
        claim: NewFact,
    ) -> Result<Guarded<(Retraction, Fact)>, MemoryError> {
        self.submit
            .retract_with_claim(address, reason, date, caller, session, claim)
            .await
    }

    // ── the app's events and the declarations ─────────────────────────────

    pub async fn record_app_event(
        &self,
        event: crate::app::AppEvent,
    ) -> Result<crate::app::AppOutcome, MemoryError> {
        self.submit.record_app_event(event).await
    }

    pub async fn declare_type(
        &self,
        declared: types::DeclaredType,
        by_session: Option<&str>,
    ) -> Result<types::DeclaredType, MemoryError> {
        self.submit.declare_type(declared, by_session).await
    }

    pub async fn declare_kind(
        &self,
        token: &str,
        origin: types::Origin,
        fields: Vec<types::Field>,
    ) -> Result<bool, MemoryError> {
        self.submit.declare_kind(token, origin, fields).await
    }

    pub async fn reclaim_kind(&self, token: &str) -> Result<(), MemoryError> {
        self.submit.reclaim_kind(token).await
    }
}
