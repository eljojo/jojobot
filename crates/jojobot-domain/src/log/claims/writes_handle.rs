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

use super::entity_write::{EntityRefusal, ProseRequest, prepare_set_prose};
use super::import::live;
use super::{State, WritePort, job};
use crate::clock::Clock;
use crate::memory::{
    self as memory, Archived, Entity, EntityId, EntityPatch, Fact, FactAddress, FactPatch, Guarded,
    Memory, MemoryError, Merge, NewEntity, NewFact, Retraction, types,
};

/// **A cheap handle on the memory writes.** Cloning it shares the one write path.
#[derive(Clone)]
pub struct Writes {
    /// The `Memory` port a verb that has not moved behind the log port still goes to.
    // TEMPORARY(9.3.5): each verb leaves this as its body moves into the handle.
    submit: Option<Arc<dyn Memory>>,
    /// The log a moved verb decides over and commits to.
    log: Option<LogPath>,
}

/// The log a write body reaches, and the clock it stamps with.
#[derive(Clone)]
struct LogPath {
    port: Arc<dyn WritePort>,
    clock: Clock,
}

impl LogPath {
    /// Run `read` over the State the log holds, or say the State cannot answer.
    fn read<T>(&self, read: impl FnOnce(&State) -> T) -> Result<T, MemoryError> {
        let mut read = Some(read);
        let mut out = None;
        let answered = self.port.lend(&mut |state| {
            if let Some(read) = read.take() {
                out = Some(read(state));
            }
        });
        match (answered, out) {
            (true, Some(out)) => Ok(out),
            _ => Err(MemoryError::Store(
                "the claims State cannot answer: it is behind the log or not yet filled".into(),
            )),
        }
    }
}

impl Writes {
    /// The handle over the write path of `memory`: the stack the process serves
    /// through, so a write through the handle is the write the port makes.
    pub fn over(memory: Arc<dyn Memory>) -> Writes {
        Writes {
            submit: Some(memory),
            log: None,
        }
    }

    /// **The handle over the log alone**: a verb that has moved behind the log port
    /// decides over its State and commits through it, and one that has not answers a
    /// store error naming it.
    pub fn over_log(port: Arc<dyn WritePort>, clock: Clock) -> Writes {
        Writes {
            submit: None,
            log: Some(LogPath { port, clock }),
        }
    }

    /// This handle with the log a moved verb commits to. A verb that has not moved
    /// still goes to the `Memory` port the handle was made over.
    pub fn through(mut self, port: Arc<dyn WritePort>, clock: Clock) -> Writes {
        self.log = Some(LogPath { port, clock });
        self
    }

    fn memory(&self) -> Result<&Arc<dyn Memory>, MemoryError> {
        self.submit.as_ref().ok_or_else(|| {
            MemoryError::Store(
                "this write has not moved behind the log port and the handle holds no Memory port"
                    .into(),
            )
        })
    }

    // ── entities ──────────────────────────────────────────────────────────

    pub async fn add_entity(&self, new: NewEntity) -> Result<Guarded<Entity>, MemoryError> {
        self.memory()?.add_entity(new).await
    }

    pub async fn add_entity_with_first_claim(
        &self,
        new: NewEntity,
        first: NewFact,
    ) -> Result<Guarded<(Entity, Fact)>, MemoryError> {
        self.memory()?.add_entity_with_first_claim(new, first).await
    }

    pub async fn update_entity(
        &self,
        handle: &EntityId,
        patch: EntityPatch,
    ) -> Result<Guarded<Entity>, MemoryError> {
        self.memory()?.update_entity(handle, patch).await
    }

    pub async fn update_entity_with_claim(
        &self,
        handle: &EntityId,
        patch: EntityPatch,
        claim: NewFact,
    ) -> Result<Guarded<(Entity, Fact)>, MemoryError> {
        self.memory()?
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
        self.memory()?
            .rename_entity(from, to, parent, date, resemblance, session)
            .await
    }

    pub async fn archive_entity(
        &self,
        id: &EntityId,
        reason: &str,
        session: Option<&str>,
    ) -> Result<Entity, MemoryError> {
        self.memory()?.archive_entity(id, reason, session).await
    }

    pub async fn restore_entity(
        &self,
        id: &EntityId,
        history: Option<&memory::restore_history::RestoreHistory>,
        session: Option<&str>,
    ) -> Result<(Entity, Archived, Option<Fact>), MemoryError> {
        self.memory()?.restore_entity(id, history, session).await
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
        self.memory()?
            .merge(folded, survivor, reason, date, caller, session)
            .await
    }

    /// **A page replaced, decided over the claims State and committed as one append
    /// through the log port.** The first verb of the body move: it reaches no `Memory`
    /// port when the handle holds a log.
    pub async fn set_prose(
        &self,
        entity: &EntityId,
        prose: &str,
        session: Option<&str>,
    ) -> Result<String, MemoryError> {
        let Some(log) = &self.log else {
            return self.memory()?.set_prose(entity, prose, session).await;
        };
        log.port.settle().await?;
        // The kinds the State holds; a State no reconcile has filled with kinds is
        // judged by the kinds this process loaded, which an empty set refuses.
        let kinds = log.read(|state| state.declared_kinds())?;
        let kinds = if kinds.is_empty() {
            memory::kinds::KindSet::new(
                memory::kinds::all()
                    .into_iter()
                    .map(|token| {
                        let origin = if memory::kinds::SHIPPED.contains(&token.as_str()) {
                            types::Origin::Shipped
                        } else {
                            types::Origin::Declared
                        };
                        (token, origin)
                    })
                    .collect(),
            )
        } else {
            memory::kinds::KindSet::new(kinds)
        };
        memory::validate_write_subject_in(&kinds, entity)?;
        let request = ProseRequest {
            handle: entity.to_string(),
            prose: prose.to_string(),
            actor: job::current_actor(),
        };
        let (events, stored, handle) = log
            .read(|state| {
                prepare_set_prose(state, &request).map(|(events, stored)| {
                    // The handle the page was written under: the receipt keeps it.
                    let handle = events.iter().find_map(|event| match event {
                        super::ClaimEvent::ObjectRevised { object, .. } => state.handle(object),
                        _ => None,
                    });
                    (events, stored, handle)
                })
            })?
            .map_err(EntityRefusal::error)?;
        let handle = handle.ok_or_else(|| MemoryError::Store("no handle".to_string()))?;
        let at = log.clock.now();
        let events = events
            .into_iter()
            .map(|payload| live(payload, at, session.map(str::to_string)))
            .collect();
        // The id of the call is spent in the batch of the write, once the write is
        // decided: a refusal before this point leaves the id unspent.
        let receipt = crate::request::take().map(|reservation| {
            (
                reservation,
                format!(
                    "{{\"handle\":{}}}",
                    crate::request::json_text(handle.as_str())
                ),
            )
        });
        log.port.submit(receipt, Vec::new(), events, at).await?;
        Ok(stored)
    }

    // ── claims ────────────────────────────────────────────────────────────

    pub async fn capture(&self, fact: NewFact) -> Result<Guarded<Fact>, MemoryError> {
        self.memory()?.capture(fact).await
    }

    pub async fn capture_many(
        &self,
        facts: Vec<NewFact>,
        continuation_of: std::collections::BTreeMap<usize, usize>,
    ) -> Result<Guarded<Vec<Fact>>, MemoryError> {
        self.memory()?.capture_many(facts, continuation_of).await
    }

    pub async fn capture_companion(&self, claim: NewFact) -> Result<Guarded<Fact>, MemoryError> {
        self.memory()?.capture_companion(claim).await
    }

    pub async fn update_fact(
        &self,
        address: &FactAddress,
        patch: FactPatch,
        caller: &EntityId,
    ) -> Result<Guarded<Fact>, MemoryError> {
        self.memory()?.update_fact(address, patch, caller).await
    }

    pub async fn update_fact_with_claim(
        &self,
        address: &FactAddress,
        patch: FactPatch,
        caller: &EntityId,
        claim: NewFact,
    ) -> Result<Guarded<(Fact, Fact)>, MemoryError> {
        self.memory()?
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
        self.memory()?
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
        self.memory()?
            .retract_with_claim(address, reason, date, caller, session, claim)
            .await
    }

    // ── the app's events and the declarations ─────────────────────────────

    pub async fn record_app_event(
        &self,
        event: crate::app::AppEvent,
    ) -> Result<crate::app::AppOutcome, MemoryError> {
        self.memory()?.record_app_event(event).await
    }

    pub async fn declare_type(
        &self,
        declared: types::DeclaredType,
        by_session: Option<&str>,
    ) -> Result<types::DeclaredType, MemoryError> {
        self.memory()?.declare_type(declared, by_session).await
    }

    pub async fn declare_kind(
        &self,
        token: &str,
        origin: types::Origin,
        fields: Vec<types::Field>,
    ) -> Result<bool, MemoryError> {
        self.memory()?.declare_kind(token, origin, fields).await
    }

    pub async fn reclaim_kind(&self, token: &str) -> Result<(), MemoryError> {
        self.memory()?.reclaim_kind(token).await
    }
}

#[cfg(test)]
mod tests {
    //! **One case per write verb, through the handle**, over the fake store. Each writes
    //! through [`Writes`] and reads what it wrote through [`Reads`](super::super::Reads),
    //! so a verb that did not reach the write path leaves the read empty.

    use super::*;
    use crate::memory::testing::{InMemoryMemory, reads_of};
    use crate::memory::{EntityKind, FactStatus};

    fn day() -> Date {
        jiff::civil::date(2026, 9, 1)
    }

    fn a_store() -> (Writes, Arc<InMemoryMemory>) {
        let store = Arc::new(InMemoryMemory::booted());
        (Writes::over(store.clone()), store)
    }

    fn id(handle: &str) -> EntityId {
        EntityId(handle.to_string())
    }

    async fn with_a_person(writes: &Writes, handle: &str, name: &str) -> EntityId {
        let person = id(handle);
        writes
            .add_entity(NewEntity::new(person.clone(), name, "test"))
            .await
            .expect("add")
            .written()
            .expect("an empty board blocks nothing");
        person
    }

    #[tokio::test]
    async fn add_entity_lands_a_thing_the_reads_serve() {
        let (writes, store) = a_store();
        let homer = with_a_person(&writes, "person:homer", "Homer").await;
        let listed = reads_of(store.as_ref())
            .list_entities(Some(EntityKind::PERSON))
            .await
            .expect("list");
        assert!(listed.iter().any(|entity| entity.id == homer), "{listed:?}");
    }

    #[tokio::test]
    async fn add_entity_with_first_claim_lands_the_thing_and_its_claim() {
        let (writes, store) = a_store();
        let homer = id("person:homer");
        writes
            .add_entity_with_first_claim(
                NewEntity::new(homer.clone(), "Homer", "test"),
                NewFact::about(homer.clone(), "keeps bees", day()),
            )
            .await
            .expect("add")
            .written()
            .expect("an empty board blocks nothing");
        let held = reads_of(store.as_ref())
            .recall(&homer)
            .await
            .expect("recall");
        assert!(
            held.iter().any(|fact| fact.content == "keeps bees"),
            "{held:?}"
        );
    }

    #[tokio::test]
    async fn capture_and_capture_many_land_claims_the_reads_serve() {
        let (writes, store) = a_store();
        let homer = with_a_person(&writes, "person:homer", "Homer").await;
        writes
            .capture(NewFact::about(homer.clone(), "keeps bees", day()))
            .await
            .expect("capture")
            .written()
            .expect("not blocked");
        writes
            .capture_many(
                vec![
                    NewFact::about(homer.clone(), "brews beer", day()),
                    NewFact::about(homer.clone(), "plays chess", day()),
                ],
                Default::default(),
            )
            .await
            .expect("capture_many")
            .written()
            .expect("not blocked");
        let held = reads_of(store.as_ref())
            .recall(&homer)
            .await
            .expect("recall");
        for what in ["keeps bees", "brews beer", "plays chess"] {
            assert!(
                held.iter().any(|fact| fact.content == what),
                "{what}: {held:?}"
            );
        }
    }

    #[tokio::test]
    async fn update_fact_and_retract_change_the_claim_the_reads_serve() {
        let (writes, store) = a_store();
        let homer = with_a_person(&writes, "person:homer", "Homer").await;
        let claim = writes
            .capture(NewFact::about(homer.clone(), "keeps bees", day()))
            .await
            .expect("capture")
            .written()
            .expect("not blocked");
        let edited = writes
            .update_fact(
                &claim.address(),
                FactPatch {
                    content: Some("keeps goats".into()),
                    ..Default::default()
                },
                &homer,
            )
            .await
            .expect("update")
            .written()
            .expect("not blocked");
        assert_eq!(edited.content, "keeps goats");

        writes
            .retract(&claim.address(), Some("a mistake"), day(), &homer, None)
            .await
            .expect("retract");
        let held = reads_of(store.as_ref())
            .recall(&homer)
            .await
            .expect("recall");
        assert!(
            held.iter()
                .filter(|fact| fact.address() == claim.address())
                .all(|fact| fact.status == FactStatus::Archived),
            "{held:?}"
        );
    }

    #[tokio::test]
    async fn update_entity_renames_a_thing_the_reads_serve() {
        let (writes, store) = a_store();
        let homer = with_a_person(&writes, "person:homer", "Homer").await;
        writes
            .update_entity(
                &homer,
                EntityPatch {
                    name: Some("Homer Jay".into()),
                    ..Default::default()
                },
            )
            .await
            .expect("update")
            .written()
            .expect("not blocked");
        let listed = reads_of(store.as_ref())
            .list_entities(Some(EntityKind::PERSON))
            .await
            .expect("list");
        assert!(
            listed
                .iter()
                .any(|entity| entity.id == homer && entity.name == "Homer Jay"),
            "{listed:?}"
        );
    }

    #[tokio::test]
    async fn archive_entity_and_restore_entity_move_a_thing_out_and_back() {
        let (writes, store) = a_store();
        let homer = with_a_person(&writes, "person:homer", "Homer").await;
        writes
            .archive_entity(&homer, "no longer here", None)
            .await
            .expect("archive");
        let reads = reads_of(store.as_ref());
        let listed = reads
            .list_entities(Some(EntityKind::PERSON))
            .await
            .expect("list");
        assert!(
            listed
                .iter()
                .find(|entity| entity.id == homer)
                .is_none_or(|e| e.archived.is_some()),
            "{listed:?}"
        );
        writes
            .restore_entity(&homer, None, None)
            .await
            .expect("restore");
        let listed = reads
            .list_entities(Some(EntityKind::PERSON))
            .await
            .expect("list");
        assert!(
            listed
                .iter()
                .any(|entity| entity.id == homer && entity.archived.is_none()),
            "{listed:?}"
        );
    }

    #[tokio::test]
    async fn rename_entity_moves_a_thing_to_its_new_handle() {
        let (writes, store) = a_store();
        let homer = with_a_person(&writes, "person:homer", "Homer").await;
        let marge = id("person:marge");
        writes
            .rename_entity(&homer, &marge, None, day(), Default::default(), None)
            .await
            .expect("rename")
            .written()
            .expect("not blocked");
        let listed = reads_of(store.as_ref())
            .list_entities(Some(EntityKind::PERSON))
            .await
            .expect("list");
        assert!(listed.iter().any(|entity| entity.id == marge), "{listed:?}");
    }

    #[tokio::test]
    async fn merge_folds_one_thing_into_another() {
        let (writes, store) = a_store();
        let homer = with_a_person(&writes, "person:homer", "Homer").await;
        let apu = with_a_person(&writes, "person:apu", "Apu").await;
        let merged = writes
            .merge(&apu, &homer, Some("filed twice"), day(), &homer, None)
            .await
            .expect("merge");
        assert_eq!(merged.survivor.id, homer);
        let listed = reads_of(store.as_ref())
            .list_entities(Some(EntityKind::PERSON))
            .await
            .expect("list");
        assert!(
            listed
                .iter()
                .any(|entity| entity.id == apu && entity.merged_into.is_some()),
            "{listed:?}"
        );
    }

    #[tokio::test]
    async fn set_prose_writes_the_page_the_reads_serve() {
        let (writes, store) = a_store();
        let homer = with_a_person(&writes, "person:homer", "Homer").await;
        writes
            .set_prose(&homer, "Homer keeps bees.", None)
            .await
            .expect("set_prose");
        let page = reads_of(store.as_ref())
            .scan_entity(&homer)
            .await
            .expect("scan")
            .expect("a document");
        assert!(page.prose.contains("keeps bees"), "{}", page.prose);
    }

    #[tokio::test]
    async fn declare_type_keeps_a_type_the_reads_serve() {
        let (writes, store) = a_store();
        let declared = writes
            .declare_type(
                types::DeclaredType::new(
                    "pledge",
                    vec![types::Field::new("witness", types::ValueType::Text)],
                ),
                None,
            )
            .await
            .expect("declare");
        let held = reads_of(store.as_ref())
            .declared_types()
            .await
            .expect("types");
        assert!(
            held.iter().any(|held| held.name == declared.name),
            "{held:?}"
        );
    }
}
