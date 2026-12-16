//! **The memory reads, served from the claims State through one handle.**
//!
//! A [`Reads`] holds the State's lender and a gate, and each read it offers is the
//! State branch the fold already answers from, with the render a reader is served
//! (a mention as the handle the thing wears now) done here, once, beside it. It
//! keeps the port's read names, argument types and [`MemoryError`] results, so a
//! caller changes its type and nothing else.
//!
//! **It reads the State and nothing else.** Where the State cannot answer (it is
//! behind its log) the read is an error, not a read of the store: there is no store
//! beneath.

use std::sync::Arc;

use super::State;
use crate::log::projection::FamilyLender;
mod held;
use crate::log::ObjectId;
pub use held::EntityHeld;
use std::collections::HashMap;

use crate::memory::{
    self as memory, ClaimWrite, Entity, EntityId, EntityVersion, Fact, FactAddress, FactId,
    FieldAges, FieldWrite, FormerHandle, KeyTrails, MemoryError, Names, mention, search::DocScan,
    types::DeclaredType,
};

/// The graph's facts and optional scan, built from one document. The scan's
/// facts are returned separately, so they are neither built nor rendered twice.
pub(crate) struct GraphDocument {
    pub revision: u64,
    pub facts: Vec<Fact>,
    pub facts_held: usize,
    pub scan: Result<Option<DocScan>, MemoryError>,
}

/// What a read asks first: whether the rail the State follows can be read now.
pub type ReadGate = Arc<dyn Fn() -> Result<(), MemoryError> + Send + Sync>;

/// What a case injects by the name of a read, asked before that read runs.
#[cfg(feature = "testing")]
type ReadFault = Arc<dyn Fn(&'static str) -> Result<(), MemoryError> + Send + Sync>;
#[cfg(feature = "testing")]
type SubjectFault = Arc<dyn Fn(&'static str, &str) -> Result<(), MemoryError> + Send + Sync>;

/// What a case runs once a read of that name has answered, before the caller sees the answer.
#[cfg(feature = "testing")]
type AfterRead = Arc<
    dyn Fn(&'static str) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>
        + Send
        + Sync,
>;

/// **What a read of a role asks beside the gate**: whether the State still lacks the
/// renewals the heartbeat home holds, and the load that lays them over it. Only a
/// read of a role, or of roles by kind, asks it; every other read ignores it.
#[derive(Clone)]
pub struct LeaseGate {
    stale: Arc<dyn Fn() -> bool + Send + Sync>,
    reload: LeaseReload,
}

/// The load of the renewals the State lacks, as a future one read awaits.
pub type LeaseReload = Arc<
    dyn Fn() -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), MemoryError>> + Send>>
        + Send
        + Sync,
>;

impl LeaseGate {
    pub fn new(stale: Arc<dyn Fn() -> bool + Send + Sync>, reload: LeaseReload) -> LeaseGate {
        LeaseGate { stale, reload }
    }
}

/// **A cheap handle on the claims State for reads.**
#[derive(Clone)]
pub struct Reads {
    lender: Arc<dyn FamilyLender>,
    gate: ReadGate,
    leases: Option<LeaseGate>,
    /// **A fault a case injects by the name of the read**, asked before the read of
    /// that name: the only way to fail the listing and leave the fields reads, or the
    /// reverse. Compiled with the `testing` feature alone, so a served build has
    /// neither the field nor the check.
    #[cfg(feature = "testing")]
    fault: Option<ReadFault>,
    /// **A fault a case injects by the name of the read and the thing it asks about**, asked
    /// before the read of that name: the way to fail the fields of one handle and answer the
    /// fields of every other. Compiled with the `testing` feature alone.
    #[cfg(feature = "testing")]
    subject_fault: Option<SubjectFault>,
    /// **Work a case runs between a read and what follows it**, asked once a read of
    /// that name has answered. A write made there lands after the State the answer was
    /// read from, which is how a second session moves a claim between a verb's read of
    /// it and the write that carries the edit. Compiled with the `testing` feature alone.
    #[cfg(feature = "testing")]
    after_read: Option<AfterRead>,
}

impl Reads {
    pub fn new(lender: Arc<dyn FamilyLender>, gate: ReadGate) -> Reads {
        Reads {
            lender,
            gate,
            leases: None,
            #[cfg(feature = "testing")]
            fault: None,
            #[cfg(feature = "testing")]
            subject_fault: None,
            #[cfg(feature = "testing")]
            after_read: None,
        }
    }

    /// **Fail or count a read by its name**: `fault` is asked the name of the read
    /// (`fields`, `list_entities`) before it runs, and its error is the read's.
    #[cfg(feature = "testing")]
    pub fn with_read_fault(
        mut self,
        fault: impl Fn(&'static str) -> Result<(), MemoryError> + Send + Sync + 'static,
    ) -> Reads {
        self.fault = Some(Arc::new(fault));
        self
    }

    /// **Fail or count a read by its name and the thing it asks about**: `fault` is asked the
    /// name of the read (`fields`, `recall`, `built_on`) and the handle it reads, before it
    /// runs, and its error is the read's.
    #[cfg(feature = "testing")]
    pub fn with_subject_fault(
        mut self,
        fault: impl Fn(&'static str, &str) -> Result<(), MemoryError> + Send + Sync + 'static,
    ) -> Reads {
        self.subject_fault = Some(Arc::new(fault));
        self
    }

    /// **Run work after a read answers**: `after` is handed the name of the read
    /// (`recall` or `claim_history`) once its answer is read from
    /// the State, and awaited before the answer is returned. The answer is the one the
    /// State held when it was read, whatever `after` writes.
    #[cfg(feature = "testing")]
    pub fn with_after_read<F, Fut>(mut self, after: F) -> Reads
    where
        F: Fn(&'static str) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = ()> + Send + 'static,
    {
        self.after_read = Some(Arc::new(move |read| Box::pin(after(read))));
        self
    }

    /// Run the work a case set after a read of this name, when it set any.
    #[inline]
    async fn followed(&self, _read: &'static str) {
        #[cfg(feature = "testing")]
        if let Some(after) = &self.after_read {
            after(_read).await;
        }
    }

    /// The injected fault of a read of this name about this thing, when a case set one.
    #[inline]
    fn named_of(&self, _read: &'static str, _subject: &str) -> Result<(), MemoryError> {
        #[cfg(feature = "testing")]
        if let Some(fault) = &self.subject_fault {
            fault(_read, _subject)?;
        }
        Ok(())
    }

    /// The injected fault of a read of this name, when a case set one.
    #[inline]
    fn named(&self, _read: &'static str) -> Result<(), MemoryError> {
        #[cfg(feature = "testing")]
        if let Some(fault) = &self.fault {
            fault(_read)?;
        }
        Ok(())
    }

    /// **The lease gate a read of a role asks**, for a State that is filled
    /// without the renewals of the heartbeat home.
    pub fn with_leases(mut self, leases: LeaseGate) -> Reads {
        self.leases = Some(leases);
        self
    }

    /// **A read of a role while the State lacks its renewals retries the load**; the
    /// read answers once it succeeds, with no write between, and is an error while it
    /// fails (rule 130). A read of anything else is not asked.
    async fn leased(&self, entity: &EntityId) -> Result<(), MemoryError> {
        self.leased_kind(entity.kind()).await
    }

    /// A listing of roles by kind.
    async fn leased_kind(&self, kind: Option<memory::EntityKind>) -> Result<(), MemoryError> {
        if kind != Some(memory::EntityKind::ROLE) {
            return Ok(());
        }
        self.reload_if_stale().await
    }

    /// **A read whose answer is decided by the values things hold**, held by what
    /// the answer can contain and not by the kind the call names: a call over every
    /// kind, over roles, or over a list that names a role can serve a role at the
    /// moment of its claim.
    async fn leased_values(
        &self,
        kind: Option<memory::EntityKind>,
        among: Option<&[EntityId]>,
    ) -> Result<(), MemoryError> {
        let roles = |id: &EntityId| id.kind() == Some(memory::EntityKind::ROLE);
        if kind.is_none_or(|kind| kind == memory::EntityKind::ROLE)
            || among.is_some_and(|among| among.iter().any(roles))
        {
            return self.reload_if_stale().await;
        }
        Ok(())
    }

    async fn reload_if_stale(&self) -> Result<(), MemoryError> {
        let Some(leases) = &self.leases else {
            return Ok(());
        };
        if !(leases.stale)() {
            return Ok(());
        }
        (leases.reload)().await
    }

    /// **One lend of the State, for a read that needs one position.** The gate
    /// answers first; a State that cannot answer is an error.
    pub fn at<T>(&self, read: impl FnOnce(&State) -> T) -> Result<T, MemoryError> {
        (self.gate)()?;
        let mut read = Some(read);
        let mut out = None;
        let answered = self.lender.lend_claims(&mut |state| {
            if let Some(read) = read.take() {
                out = Some(read(state));
            }
        });
        match (answered, out) {
            (true, Some(out)) => Ok(out),
            _ => Err(MemoryError::Store(
                "the claims State cannot answer: it is behind its log".into(),
            )),
        }
    }

    /// **A read of one thing**, the thing a spelling answers to. A spelling nothing
    /// answers to is the miss the port gives; a thing the State declines is an error.
    fn served<T>(
        &self,
        entity: &EntityId,
        read: impl FnOnce(&State, &ObjectId, &[DeclaredType]) -> Result<T, MemoryError>,
    ) -> Result<T, MemoryError> {
        self.at(|state| Self::served_from(state, entity, read))?
    }

    fn served_from<T>(
        state: &State,
        entity: &EntityId,
        read: impl FnOnce(&State, &ObjectId, &[DeclaredType]) -> Result<T, MemoryError>,
    ) -> Result<T, MemoryError> {
        let found = state
            .resolved_entity(entity)
            .ok_or_else(|| state.unknown_entity(entity))?;
        let object = state
            .resolve(&found.id.0)
            .ok_or_else(|| contradicted(entity))?;
        served_object(state, object, entity)?;
        read(state, object, &state.declared_types_shared())
    }

    pub async fn merge_events(
        &self,
        entity: Option<&EntityId>,
    ) -> Result<Vec<memory::MergeEvent>, MemoryError> {
        self.at(|state| match entity {
            Some(entity) => state.merge_events_of(entity),
            None => state.merge_events(None),
        })
    }

    pub async fn moved_address(
        &self,
        address: &FactAddress,
    ) -> Result<Option<FactAddress>, MemoryError> {
        self.at(|state| moved_address_in(state, address))?
    }

    pub async fn unmapped_claims(
        &self,
        entity: &EntityId,
    ) -> Result<Vec<memory::unmapped::UnmappedClaim>, MemoryError> {
        self.at(|state| {
            let Some(found) = state.resolved_entity(entity) else {
                return Vec::new();
            };
            if found.id != *entity {
                return Vec::new();
            }
            state
                .resolve(&found.id.0)
                .map(|object| state.unmapped_claims_of(object))
                .unwrap_or_default()
        })
    }

    /// **What a read of the page would serve were `own` the caller's half**: the
    /// build's layer for the thing joined to `own`, as a read joins it, so a writer
    /// measures what a boot will serve.
    pub async fn composed_prose(
        &self,
        entity: &EntityId,
        own: &str,
    ) -> Result<String, MemoryError> {
        self.at(|state| state.composed_prose(entity.as_str(), own))
    }

    /// **The keys of a write whose value is the build's default**, which a receipt
    /// names. The build's defaults are in the State and nowhere else, so a State that
    /// cannot answer is an error and never an empty list: a receipt that names none
    /// would say that nothing matched.
    pub async fn echoed_defaults(
        &self,
        entity: &EntityId,
        fields: &std::collections::BTreeMap<String, String>,
    ) -> Result<Vec<String>, MemoryError> {
        self.at(|state| state.echoed_defaults(entity.as_str(), fields))
    }

    pub fn image_field(&self, entity: &EntityId, key: &str) -> Option<Option<String>> {
        self.named("image_field").ok()?;
        // A role read while the renewals are missing is no answer; this read is
        // sync, so it does not retry the load.
        if let Some(leases) = &self.leases
            && entity.kind() == Some(memory::EntityKind::ROLE)
            && (leases.stale)()
        {
            return None;
        }
        self.at(|state| {
            let found = state.resolved_entity(entity)?;
            let object = state.resolve(&found.id.0)?;
            if state.in_merge_damage(object) {
                return None;
            }
            Some(
                state
                    .fields(object, &state.declared_types_shared())
                    .get(key)
                    .cloned(),
            )
        })
        .ok()
        .flatten()
    }

    pub fn claims_lender(&self) -> Option<Arc<dyn FamilyLender>> {
        Some(self.lender.clone())
    }

    pub async fn numbering_of(
        &self,
        entity: &EntityId,
    ) -> Result<Option<memory::numbered::Numbering>, MemoryError> {
        self.at(|state| {
            read_subject(state, entity)?;
            let found = state
                .resolved_entity(entity)
                .ok_or_else(|| state.unknown_entity(entity))?;
            Ok(numbered_scope_in(state, &found.id, &state.listing())?
                .as_ref()
                .map(memory::numbered::Numbering::from))
        })?
    }

    pub async fn numbered_scope(
        &self,
        collection: &EntityId,
        all: &[Entity],
    ) -> Result<Option<memory::numbered::Numbered>, MemoryError> {
        self.at(|state| numbered_scope_in(state, collection, all))?
    }

    pub async fn scan(&self) -> Result<Vec<DocScan>, MemoryError> {
        // Every document is read, the roles among them.
        self.reload_if_stale().await?;
        self.at(|state| {
            let declared = state.declared_types_shared();
            let mut docs = Vec::new();
            for entity in state.listing() {
                let object = state
                    .resolve(&entity.id.0)
                    .ok_or_else(|| contradicted(&entity.id))?;
                served_object(state, object, &entity.id)?;
                // **Each listed thing's own document**, as `scan_entity` serves it: a folded
                // row stays in the listing and resolves to its survivor, so the survivor's
                // document would be served twice and the folded thing's forwarding document
                // never.
                docs.push(
                    state
                        .document_scan_named(&entity.id, &declared)
                        .ok_or_else(|| contradicted(&entity.id))?,
                );
            }
            let texts: Vec<&str> = docs
                .iter()
                .flat_map(|doc| mention::doc_texts(doc, &declared))
                .collect();
            let known = known_among(state, &texts)?;
            for doc in &mut docs {
                mention::render_scan_for_reader(&known.kinds, doc, &known, &declared);
            }
            Ok(docs)
        })?
    }

    pub async fn backing(
        &self,
        entity: &EntityId,
    ) -> Result<std::collections::BTreeMap<String, memory::FieldBacking>, MemoryError> {
        self.named("backing")?;
        self.named_of("backing", entity.as_str())?;
        self.leased(entity).await?;
        self.at(|state| Self::backing_from(state, entity))?
    }

    fn backing_from(
        state: &State,
        entity: &EntityId,
    ) -> Result<std::collections::BTreeMap<String, memory::FieldBacking>, MemoryError> {
        Self::served_from(state, entity, |state, object, declared| {
            let mut backing = state.backing(object, declared);
            let notes: Vec<&str> = backing
                .values()
                .filter_map(|held| held.note.as_deref())
                .collect();
            let known = known_among(state, &notes)?;
            mention::render_backing_for_reader(&known.kinds, &mut backing, &known);
            Ok(backing)
        })
    }

    pub async fn thought_writers(&self, thread: &EntityId) -> Result<Vec<EntityId>, MemoryError> {
        self.at(|state| {
            read_subject(state, thread)?;
            Ok(state.thought_writers(thread))
        })?
    }

    pub async fn ordered_first_k(
        &self,
        key: &str,
        holds: memory::types::ValueType,
        direction: memory::filter::Direction,
        kind: Option<memory::EntityKind>,
        among: Option<&[EntityId]>,
        k: usize,
    ) -> Result<memory::holders::OrderedHead, MemoryError> {
        self.leased_values(kind, among).await?;
        self.at(|state| state.ordered_first_k(key, holds, direction, kind, among, k))
    }

    pub async fn built_on(&self, source: &FactAddress) -> Result<Vec<Fact>, MemoryError> {
        self.named_of("built_on", source.home.as_str())?;
        self.at(|state| {
            read_subject(state, &source.home)?;
            let moved = moved_address_in(state, source)?;
            rendered_facts(state, state.built_on(moved.as_ref().unwrap_or(source)))
        })?
    }

    pub async fn referring_to(&self, target: &EntityId) -> Result<Vec<Fact>, MemoryError> {
        self.at(|state| {
            read_subject(state, target)?;
            rendered_facts(state, state.referring(target))
        })?
    }

    pub async fn children(&self, parent: &EntityId) -> Result<Vec<EntityId>, MemoryError> {
        self.at(|state| {
            read_subject(state, parent)?;
            let found = state
                .resolved_entity(parent)
                .ok_or_else(|| state.unknown_entity(parent))?;
            let all = state.listing();
            let mut children: Vec<EntityId> = memory::children_in(&all, &found.id)
                .into_iter()
                .map(|child| child.id.clone())
                .collect();
            children.sort();
            Ok(children)
        })?
    }

    pub async fn keys_holding(
        &self,
        key: &str,
        test: &memory::filter::Test,
        kind: Option<memory::EntityKind>,
    ) -> Result<Vec<EntityId>, MemoryError> {
        self.leased_values(kind, None).await?;
        self.at(|state| {
            let damaged = state.declined_among(kind);
            if !damaged.is_empty() {
                return Err(damage_among(damaged));
            }
            Ok(state.keys_holding(key, test, kind))
        })?
    }

    /// **The claims on a thing, as a reader is served them.**
    pub async fn recall(&self, subject: &EntityId) -> Result<Vec<Fact>, MemoryError> {
        self.named_of("recall", subject.as_str())?;
        self.leased(subject).await?;
        let answered = self
            .at(|state| Self::recall_from(state, subject))
            .and_then(std::convert::identity);
        self.followed("recall").await;
        answered
    }

    pub fn recall_from(state: &State, subject: &EntityId) -> Result<Vec<Fact>, MemoryError> {
        Self::served_from(state, subject, |state, object, declared| {
            let facts = state
                .document_scan(object, declared)
                .ok_or_else(|| contradicted(subject))?
                .facts;
            rendered_facts(state, facts)
        })
    }

    /// Read the graph's records and scan from one State position. A scan failure
    /// stays separate: graph answers can keep readable records and report the scan.
    pub(crate) async fn graph_document(
        &self,
        entity: &EntityId,
        facts: bool,
    ) -> Result<GraphDocument, MemoryError> {
        self.named_of("recall", entity.as_str())?;
        self.leased(entity).await?;
        let answered = self.served(entity, |state, object, declared| {
            // Damaged pointers must still report their refusal even when claims
            // are omitted. Sound images need no claim projection for that check.
            let (mut doc, facts_held) = state
                .graph_scan(object, declared, facts || !state.merge_damage.is_empty())
                .ok_or_else(|| contradicted(entity))?;
            let had_content = !doc.prose.is_empty() || facts_held > 0;
            let facts = rendered_facts(state, std::mem::take(&mut doc.facts))?;
            let scan = (|| {
                self.named("scan_entity")?;
                self.named_of("scan_entity", entity.as_str())?;
                // A folded handle's scan is its forwarding stub, while recall
                // returns the survivor's claims. Former handles have no own scan.
                let mut scan = if doc.entity.as_ref().is_some_and(|row| row.id == *entity) {
                    Some(doc)
                } else {
                    state.document_scan_named(entity, declared)
                };
                if let Some(doc) = scan.as_mut()
                    && had_content
                {
                    let known = known_among(state, &mention::doc_texts(doc, declared))?;
                    mention::render_scan_for_reader(&known.kinds, doc, &known, declared);
                }
                if let Some(entity) = scan.as_mut().and_then(|doc| doc.entity.as_mut())
                    && let Some(archived) = &entity.archived
                {
                    let known = known_among(state, &[&archived.reason])?;
                    mention::render_archive_reason(&known.kinds, entity, &known);
                }
                Ok(scan)
            })();
            Ok(GraphDocument {
                revision: state.read_revision,
                facts,
                facts_held,
                scan,
            })
        });
        self.followed("recall").await;
        answered
    }

    /// **A thing's document, as a reader is served it.** `None` for a spelling that is
    /// not the thing's own handle.
    pub async fn scan_entity(&self, entity: &EntityId) -> Result<Option<DocScan>, MemoryError> {
        self.named("scan_entity")?;
        self.named_of("scan_entity", entity.as_str())?;
        self.leased(entity).await?;
        self.at(|state| Self::scan_entity_from(state, entity))?
    }

    pub fn scan_entity_from(
        state: &State,
        entity: &EntityId,
    ) -> Result<Option<DocScan>, MemoryError> {
        let Some(found) = state.resolved_entity(entity) else {
            return Ok(None);
        };
        let object = state
            .resolve(&found.id.0)
            .ok_or_else(|| contradicted(entity))?;
        served_object(state, object, entity)?;
        let declared = state.declared_types_shared();
        // A spelling with no document of its own has none; a thing folded away
        // answers with its row's forwarding stub.
        let Some(mut doc) = state.document_scan_named(entity, &declared) else {
            return Ok(None);
        };
        if doc.prose.is_empty() && doc.facts.is_empty() {
            return Ok(Some(doc));
        }
        let known = known_among(state, &mention::doc_texts(&doc, &declared))?;
        mention::render_scan_for_reader(&known.kinds, &mut doc, &known, &declared);
        Ok(Some(doc))
    }

    /// **A thing's fields, as `fields` serves them**: an expression unbound.
    pub async fn fields(
        &self,
        entity: &EntityId,
    ) -> Result<std::collections::BTreeMap<String, String>, MemoryError> {
        self.named("fields")?;
        self.named_of("fields", entity.as_str())?;
        self.leased(entity).await?;
        self.at(|state| Self::fields_from(state, entity))?
    }

    pub fn fields_from(
        state: &State,
        entity: &EntityId,
    ) -> Result<std::collections::BTreeMap<String, String>, MemoryError> {
        Self::served_from(state, entity, fields_in)
    }

    /// **What each of these things holds, as its document serves it**, in the order
    /// they were named, from one lend and with no document built.
    ///
    /// `None` for a thing whose document could say something else or could not be
    /// read, so the caller reads that document: a role, whose renewals may still have
    /// to be loaded; a thing folded into another; and a thing that holds words a document
    /// renders (an expression, the reason an archive records).
    pub(crate) fn fields_as_documents_serve_them(
        &self,
        things: &[&memory::Entity],
    ) -> Result<Vec<Option<std::collections::BTreeMap<String, String>>>, MemoryError> {
        self.at(|state| {
            // A damaged merge is reported by the document read of each thing it touches.
            if !state.merge_damage.is_empty() {
                return vec![None; things.len()];
            }
            let declared = state.declared_types_shared();
            things
                .iter()
                .map(|thing| {
                    let object = state.resolve(&thing.id.0)?;
                    let own = thing.kind != memory::EntityKind::ROLE
                        && state.handle_of(object).as_ref() == Some(&thing.id)
                        && state.survivor(object) == object
                        && !state.reads_from_the_store(object);
                    if !own {
                        return None;
                    }
                    let fields = state.fields_served(object, &declared);
                    fields
                        .keys()
                        .all(|key| {
                            key != memory::ARCHIVE_REASON
                                && !mention::holds_an_expression(key, &declared)
                        })
                        .then_some(fields)
                })
                .collect()
        })
    }

    /// **The things that need this one**: those whose `depends_on` holds it now,
    /// by handle, in handle order. Read from the State's links, so the cost follows
    /// the pointers to the thing and not the size of the State. A thing the State
    /// does not know is needed by none.
    pub async fn needed_by(&self, entity: &EntityId) -> Result<Vec<EntityId>, MemoryError> {
        self.at(|state| {
            let Some(object) = state.resolve(&entity.0) else {
                return Vec::new();
            };
            let mut needing: Vec<EntityId> = state
                .links_into_key(
                    object,
                    &super::KeyId(memory::readiness::DEPENDS_ON.to_string()),
                )
                .iter()
                .filter_map(|subject| state.handle(subject))
                .collect();
            needing.sort();
            needing
        })
    }

    /// A changed image cannot acknowledge the document read before it.
    pub async fn entity_held_at(
        &self,
        entity: &EntityId,
        revision: u64,
    ) -> Result<Option<EntityHeld>, MemoryError> {
        self.leased(entity).await?;
        self.at(|state| {
            if state.read_revision == revision {
                state.entity_held(entity).map(Some)
            } else {
                Ok(None)
            }
        })?
    }

    /// The complete entity version, from one State position.
    pub async fn entity_held(&self, entity: &EntityId) -> Result<EntityHeld, MemoryError> {
        self.leased(entity).await?;
        self.at(|state| state.entity_held(entity))?
    }

    /// **When each key of a thing was last written.**
    pub async fn field_ages(&self, entity: &EntityId) -> Result<FieldAges, MemoryError> {
        self.leased(entity).await?;
        self.served(entity, |state, object, declared| {
            Ok(state.field_ages_of(object, declared))
        })
    }

    /// **The newest write and the child counts of each thing named**, from one
    /// lend of the State and no document of any thing: the values a counted walk
    /// gives the same things. The newest write is the one [`Reads::field_ages`]
    /// serves, so a thing the State cannot serve has none. The counts come from
    /// one inventory of the State, so a thing with nothing under it has none.
    pub async fn counted(
        &self,
        things: &[EntityId],
    ) -> Result<
        HashMap<EntityId, (Option<jiff::Timestamp>, Option<memory::graph::ChildCounts>)>,
        MemoryError,
    > {
        // A role's newest write is its lease renewal, which a stale State lacks.
        if things
            .iter()
            .any(|thing| thing.kind() == Some(memory::EntityKind::ROLE))
        {
            self.reload_if_stale().await?;
        }
        self.at(|state| {
            let mut children = memory::graph::ChildCounts::all(&state.listing());
            things
                .iter()
                .map(|thing| {
                    let newest = Self::served_from(state, thing, |state, object, declared| {
                        Ok(state.field_ages_of(object, declared).newest)
                    })
                    .ok()
                    .flatten();
                    (thing.clone(), (newest, children.remove(thing)))
                })
                .collect()
        })
    }

    /// **Whether a thing's page holds prose of its own.**
    pub async fn has_prose(&self, entity: &EntityId) -> Result<bool, MemoryError> {
        self.named_of("has_prose", entity.as_str())?;
        self.at(|state| {
            let Some(found) = state.resolved_entity(entity) else {
                return Ok(false);
            };
            if found.id != *entity {
                return Ok(false);
            }
            let object = state
                .resolve(&found.id.0)
                .ok_or_else(|| contradicted(entity))?;
            served_object(state, object, entity)?;
            Ok(state.has_prose(object))
        })?
    }

    /// **The keys a claim kept off the thing.**
    pub async fn keys_kept_off_the_thing(
        &self,
        address: &FactAddress,
    ) -> Result<std::collections::BTreeSet<String>, MemoryError> {
        self.named_of("keys_kept_off_the_thing", address.home.as_str())?;
        self.leased(&address.home).await?;
        self.served(&address.home, |state, object, declared| {
            if state
                .claim_chain_of(object, &address.local)
                .is_none_or(|chain| chain.is_empty())
            {
                let scan = state
                    .document_scan(object, declared)
                    .ok_or_else(|| contradicted(&address.home))?;
                return Err(MemoryError::UnknownFact {
                    attempted: address.to_string(),
                    nearest: scan
                        .facts
                        .iter()
                        .map(|fact| fact.address().to_string())
                        .collect(),
                });
            }
            Ok(state.keys_kept_off(object, &address.local))
        })
    }

    /// **The declarations in force.**
    pub async fn declared_types(&self) -> Result<Vec<DeclaredType>, MemoryError> {
        self.named("declared_types")?;
        self.at(|state| state.declared_types_shared().as_ref().clone())
    }

    /// **What a caller's own declaration of `name` held before a shipped one took the
    /// name.** `None` when nothing was taken from the name.
    pub async fn displaced_type(
        &self,
        name: &str,
    ) -> Result<Option<crate::memory::types::Displaced>, MemoryError> {
        self.at(|state| state.displaced_type(name))
    }

    /// **The kinds declared**, each with its origin. An empty list is a State that no
    /// reconcile has filled with kinds, which a caller must not read as "no kinds".
    pub async fn declared_kinds(
        &self,
    ) -> Result<Vec<(String, crate::memory::types::Origin)>, MemoryError> {
        self.named("declared_kinds")?;
        self.at(|state| state.declared_kinds())
    }

    /// **The kinds declared, as the set a handle is judged against** (see
    /// [`State::kind_set`]).
    pub async fn kind_set(&self) -> Result<memory::kinds::KindSet, MemoryError> {
        self.named("kind_set")?;
        self.at(|state| state.kind_set())
    }

    /// **The declarations in force, as the State's one shared list.**
    pub async fn declared_types_shared(&self) -> Result<Arc<Vec<DeclaredType>>, MemoryError> {
        self.named("declared_types")?;
        self.at(|state| state.declared_types_shared())
    }

    /// **The names these texts and handles wear**, or `None` when the State cannot
    /// say (a numbered address through a merged or archived collection).
    pub async fn names(
        &self,
        wanted: &crate::memory::Wanted,
    ) -> Result<Option<Names>, MemoryError> {
        self.at(|state| Some(state.names_read(wanted)))
    }

    /// **The handles things wore once, and the handles their numbers make.** A number
    /// that moves takes its handle with it, so the derived ones are read from the
    /// State when asked and stored nowhere.
    pub async fn former_handles(&self) -> Result<Vec<FormerHandle>, MemoryError> {
        self.at(|state| {
            let mut former: Vec<FormerHandle> = state
                .former_handles()
                .into_iter()
                .filter(|f| memory::numbered::numbered_handle(&f.former).is_none())
                .collect();
            let listing = state.listing();
            let declared = state.declared_types_shared();
            let fields: std::collections::BTreeMap<_, _> = listing
                .iter()
                .filter_map(|entity| {
                    let object = state.resolve(&entity.id.0)?;
                    Some((entity.id.clone(), state.fields(object, &declared)))
                })
                .collect();
            if fields
                .values()
                .any(|held| held.contains_key(memory::numbered::NUMBERS_BY))
            {
                former.extend(memory::numbered::derived_formers(&listing, &fields));
            }
            former
        })
    }

    /// **Every stored thing, optionally of one kind.** The reason an archived thing
    /// was archived for is served rendered.
    pub async fn list_entities(
        &self,
        kind: Option<crate::memory::EntityKind>,
    ) -> Result<Vec<Entity>, MemoryError> {
        self.named("list_entities")?;
        self.named_of("list_entities", kind.map_or("", |kind| kind.as_token()))?;
        self.leased_kind(kind).await?;
        let answered = self.at(|state| Self::list_entities_from(state, kind))?;
        self.followed("list_entities").await;
        answered
    }

    /// Resolve a spelling to its own row, including a folded row. Keep the
    /// listing's fault and hold hooks because this replaces that lookup.
    pub async fn current_handle(&self, id: &EntityId) -> Result<EntityId, MemoryError> {
        self.named("list_entities")?;
        self.named_of("list_entities", "")?;
        let answered = self.at(|state| {
            state
                .own_handle_named(id)
                .filter(|handle| handle.kind().is_some())
                .unwrap_or_else(|| id.clone())
        })?;
        self.followed("list_entities").await;
        Ok(answered)
    }

    pub fn list_entities_from(
        state: &State,
        kind: Option<memory::EntityKind>,
    ) -> Result<Vec<Entity>, MemoryError> {
        let mut listed = match kind {
            Some(kind) => state.listing_of_kind(kind),
            None => state.listing(),
        };
        let marked = |e: &Entity| {
            e.archived
                .as_ref()
                .is_some_and(|a| a.reason.contains(mention::MARK))
        };
        if listed.iter().any(marked) {
            let reasons: Vec<&str> = listed
                .iter()
                .filter_map(|e| e.archived.as_ref().map(|a| a.reason.as_str()))
                .collect();
            let known = known_among(state, &reasons)?;
            for entity in &mut listed {
                mention::render_archive_reason(&known.kinds, entity, &known);
            }
        }
        Ok(listed)
    }

    /// **The writes of one key of a thing**, each note served rendered.
    pub async fn history(
        &self,
        entity: &EntityId,
        key: &str,
    ) -> Result<Vec<FieldWrite>, MemoryError> {
        self.leased(entity).await?;
        self.served(entity, |state, object, _| {
            let mut writes = state.key_history(object, key);
            if writes.iter().all(|w| w.note.is_none()) {
                return Ok(writes);
            }
            let notes: Vec<&str> = writes.iter().filter_map(|w| w.note.as_deref()).collect();
            let known = known_among(state, &notes)?;
            for write in &mut writes {
                mention::render_write_note(&known.kinds, write, &known);
            }
            Ok(writes)
        })
    }

    /// **The trails of every key a thing holds**, each note served rendered.
    pub async fn key_trails(&self, entity: &EntityId) -> Result<KeyTrails, MemoryError> {
        self.leased(entity).await?;
        self.served(entity, |state, object, _| {
            let mut trails = state.key_trails_served(object);
            // **The notes and the values a reader is served**: a value holding a stored mark
            // reads as the handle its badge answers to, as the fields of the thing do.
            let texts: Vec<String> = trails
                .history
                .values()
                .flatten()
                .flat_map(|w| [w.note.as_deref(), w.value.as_deref()])
                .chain(trails.record_writes.iter().map(|w| w.value.as_deref()))
                .flatten()
                .map(str::to_string)
                .collect();
            if texts.is_empty() {
                return Ok(trails);
            }
            let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
            let known = known_among(state, &texts)?;
            let unbound = |value: &mut Option<String>| {
                if let Some(held) = value
                    && held.contains(mention::MARK)
                {
                    *held = mention::unbound_expression(held, &known);
                }
            };
            for write in trails.history.values_mut().flatten() {
                mention::render_write_note(&known.kinds, write, &known);
                unbound(&mut write.value);
            }
            for write in &mut trails.record_writes {
                unbound(&mut write.value);
            }
            Ok(trails)
        })
    }

    /// **Every wording of every claim of a thing**, served rendered.
    pub async fn claim_histories(
        &self,
        entity: &EntityId,
    ) -> Result<HashMap<FactId, Vec<ClaimWrite>>, MemoryError> {
        self.named("claim_histories")?;
        self.leased(entity).await?;
        self.served(entity, |state, object, _| {
            let mut chains = state.claim_chains_of(object);
            let texts: Vec<&str> = chains
                .values()
                .flatten()
                .flat_map(|w| std::iter::once(w.content.as_str()).chain(w.details.as_deref()))
                .collect();
            let known = known_among(state, &texts)?;
            for write in chains.values_mut().flatten() {
                mention::render_claim_write(&known.kinds, write, &known);
            }
            Ok(chains)
        })
    }

    /// **Every wording of one claim**, served rendered. A claim the thing holds none
    /// of is the miss the port gives, naming the claims it does hold.
    pub async fn claim_history(
        &self,
        address: &FactAddress,
    ) -> Result<Vec<ClaimWrite>, MemoryError> {
        self.named("claim_history")?;
        self.leased(&address.home).await?;
        let answered = self.at(|state| Self::claim_history_from(state, address));
        self.followed("claim_history").await;
        answered?
    }

    fn claim_history_from(
        state: &State,
        address: &FactAddress,
    ) -> Result<Vec<ClaimWrite>, MemoryError> {
        let mut chain = stored_chain_in(state, address)?;
        let texts: Vec<&str> = chain
            .iter()
            .flat_map(|w| std::iter::once(w.content.as_str()).chain(w.details.as_deref()))
            .collect();
        let known = known_among(state, &texts)?;
        for write in &mut chain {
            mention::render_claim_write(&known.kinds, write, &known);
        }
        Ok(chain)
    }

    /// **Every wording of one claim, as stored**: the marks a mention is kept as are not
    /// rendered, for a write that edits the words a reader is served.
    pub(crate) async fn stored_claim_chain(
        &self,
        address: &FactAddress,
    ) -> Result<Vec<ClaimWrite>, MemoryError> {
        self.leased(&address.home).await?;
        self.at(|state| stored_chain_in(state, address))?
    }

    /// **The versions of one thing's own row**, each page served rendered.
    pub async fn entity_history(
        &self,
        entity: &EntityId,
    ) -> Result<Vec<EntityVersion>, MemoryError> {
        self.named("entity_history")?;
        self.leased(entity).await?;
        self.served(entity, |state, object, _| {
            let mut versions = state.entity_versions_of(object);
            let prose: Vec<&str> = versions
                .iter()
                .filter_map(|v| v.snapshot.as_ref().map(|s| s.prose.as_str()))
                .collect();
            if prose.is_empty() {
                return Ok(versions);
            }
            let known = known_among(state, &prose)?;
            for version in &mut versions {
                mention::render_version_prose(&known.kinds, version, &known);
            }
            Ok(versions)
        })
    }
}

/// **Every wording of one claim, as the State stores it.** An address on a thing merged
/// away is moved first, when the merge kept an event that maps it; a claim the thing
/// holds none of is the miss the port gives, naming the claims it does hold.
pub(super) fn stored_chain_in(
    state: &State,
    address: &FactAddress,
) -> Result<Vec<ClaimWrite>, MemoryError> {
    let found = state
        .resolved_entity(&address.home)
        .ok_or_else(|| state.unknown_entity(&address.home))?;
    let object = state
        .resolve(&found.id.0)
        .ok_or_else(|| contradicted(&address.home))?;
    served_object(state, object, &address.home)?;
    let declared = state.declared_types_shared();
    let moved = moved_address_in(state, address)?;
    // A folded thing can hold an unmapped claim with the same local label as a
    // survivor's own claim. Its listed address names that history, not the survivor's.
    if moved.is_none()
        && state
            .stored_object_named(&address.home)
            .is_some_and(|home| home != object)
    {
        if let Some(chain) = state.unmapped_chains_of(object).remove(address) {
            return Ok(chain);
        }
        // A merge no event maps places no claim: the survivor's claim of the same local label
        // is another claim, so the address says where the thing went.
        if let Some(merged) = state.already_merged(address.home.as_str()) {
            return Err(merged);
        }
    }
    let local = moved.as_ref().map_or(&address.local, |moved| &moved.local);
    match state.claim_chain_of(object, local) {
        Some(chain) if !chain.is_empty() => Ok(chain),
        _ => {
            // A thing folded into another has its claims served by the survivor: an address
            // that names none there says where the thing went, as an edit of it does.
            if let Some(merged) = state.already_merged(address.home.as_str()) {
                return Err(merged);
            }
            let scan = state
                .document_scan(object, &declared)
                .ok_or_else(|| contradicted(&address.home))?;
            Err(MemoryError::UnknownFact {
                attempted: address.to_string(),
                nearest: scan.facts.iter().map(|f| f.address().to_string()).collect(),
            })
        }
    }
}

fn moved_address_in(
    state: &State,
    address: &FactAddress,
) -> Result<Option<FactAddress>, MemoryError> {
    use memory::claim_walk::{MergeLoop, follow_claim, moves_in};
    let Some(home) = state.own_handle_named(&address.home) else {
        return Ok(None);
    };
    // A claim on a thing whose chain a merge loop damaged has no end to move to, and the
    // closing merge is not kept in the log of merges the walk follows: the answer is the
    // damage, as a read of the thing gives it.
    if let Some(damage) = state
        .resolve(address.home.as_str())
        .and_then(|object| merge_damage(state, object))
    {
        return Err(damage);
    }
    let events = state.merge_events(None);
    let moved = follow_claim::<_, MergeLoop>(home, address.local.clone(), moves_in(&events))?;
    Ok(moved.map(|(home, local)| FactAddress::new(home, local)))
}

pub(super) fn numbered_scope_in(
    state: &State,
    collection: &EntityId,
    all: &[Entity],
) -> Result<Option<memory::numbered::Numbered>, MemoryError> {
    numbered_scope_under_in(state, collection, all, &state.declared_types_shared())
}

impl State {
    /// **The numbering of a collection as it would read under `declared`**, in place of
    /// the declarations in force: what a declaration would make of every member's
    /// number, asked before it is made.
    pub fn numbered_scope_under(
        &self,
        collection: &EntityId,
        all: &[Entity],
        declared: &[DeclaredType],
    ) -> Result<Option<memory::numbered::Numbered>, MemoryError> {
        numbered_scope_under_in(self, collection, all, declared)
    }

    /// **The collections that number their members by one of `keys`**, as they stand.
    pub fn collections_numbering_by(
        &self,
        keys: &std::collections::BTreeSet<&str>,
    ) -> Vec<EntityId> {
        self.listing()
            .into_iter()
            .filter(|entity| {
                self.resolve(&entity.id.0)
                    .and_then(|object| self.numbers_by(object))
                    .is_some_and(|key| keys.contains(key.as_str()))
            })
            .map(|entity| entity.id)
            .collect()
    }
}

fn numbered_scope_under_in(
    state: &State,
    collection: &EntityId,
    all: &[Entity],
    declared: &[DeclaredType],
) -> Result<Option<memory::numbered::Numbered>, MemoryError> {
    use memory::numbered;
    let found = state
        .resolved_entity(collection)
        .ok_or_else(|| state.unknown_entity(collection))?;
    let object = state
        .resolve(&found.id.0)
        .ok_or_else(|| contradicted(collection))?;
    served_object(state, object, collection)?;
    let held = fields_in(state, object, declared)?;
    let Some(key) = held
        .get(numbered::NUMBERS_BY)
        .map(|key| key.trim().to_string())
        .filter(|key| !key.is_empty())
    else {
        return Ok(None);
    };
    let mut fields = std::collections::BTreeMap::from([(collection.clone(), held)]);
    for member in numbered::descendants(collection, all) {
        let object = state
            .resolve(&member.id.0)
            .ok_or_else(|| contradicted(&member.id))?;
        served_object(state, object, &member.id)?;
        if let Some(value) = fields_in(state, object, declared)?.get(&key) {
            fields.insert(
                member.id.clone(),
                std::collections::BTreeMap::from([(key.clone(), value.clone())]),
            );
        }
    }
    let retired = retired_numbers_in(state, object, collection, &key, all);
    Ok(numbered::collection_of(collection, all, &fields, &retired))
}

/// A taken-back number stays with its member while that member stays in the
/// collection. Both reads and move admission need its founding and parent history.
pub(super) fn retired_numbers_in(
    state: &State,
    object: &ObjectId,
    collection: &EntityId,
    key: &str,
    all: &[Entity],
) -> memory::numbered::Retired {
    use memory::numbered::{self, Retired};
    let mut retired = Retired::default();
    let founded = state.key_history(object, numbered::NUMBERS_BY);
    retired.founded.insert(
        collection.clone(),
        numbered::founded_at(founded.iter().map(|write| {
            (
                write.value.as_deref(),
                write.status == memory::FactStatus::Active,
                write.written_at,
            )
        })),
    );
    for member in numbered::descendants(collection, all) {
        let object = state
            .resolve(&member.id.0)
            .expect("a listed member is bound");
        let writes = state.key_history(object, key);
        let taken = numbered::retired_numbers(writes.iter().map(|write| {
            (
                write.fact.to_string(),
                write.value.as_deref(),
                write.status == memory::FactStatus::Active,
                write.written_at,
            )
        }));
        if !taken.is_empty() {
            retired.taken_back.insert(
                member.id.clone(),
                std::collections::BTreeMap::from([(key.to_string(), taken)]),
            );
            numbered_versions_in(state, &member.id, collection, all, &mut retired);
        }
    }
    retired
}

fn numbered_versions_in(
    state: &State,
    from: &EntityId,
    collection: &EntityId,
    all: &[Entity],
    into: &mut memory::numbered::Retired,
) {
    use memory::numbered::{ParentVersion, last_parent};
    let mut starts = vec![from.clone()];
    let mut seen = std::collections::BTreeSet::new();
    while let Some(start) = starts.pop() {
        let mut at = start;
        while &at != collection && seen.insert(at.clone()) {
            let held = state
                .resolved_entity(&at)
                .and_then(|entity| state.resolve(&entity.id.0))
                .map(|object| state.entity_versions_of(object))
                .unwrap_or_default();
            let mut by_thing: std::collections::BTreeMap<EntityId, Vec<ParentVersion>> =
                std::collections::BTreeMap::new();
            // **A parent a merge folded away is the survivor it was folded into**: a
            // member that sat in a folded collection has sat in the survivor since
            // it first sat there, and the version the merge wrote does not start a
            // new joining.
            let as_served = |parent: &EntityId| {
                state
                    .canonical_handle(&parent.0)
                    .unwrap_or_else(|| parent.clone())
            };
            for version in &held {
                by_thing.entry(version.thing.clone()).or_default().push(
                    version.snapshot.as_ref().map(|snapshot| {
                        (snapshot.parent.as_ref().map(as_served), version.written_at)
                    }),
                );
            }
            into.versions
                .insert(at.clone(), by_thing.remove(&at).unwrap_or_default());
            for (folded, versions) in by_thing {
                starts.extend(last_parent(&versions));
                into.folded
                    .entry(at.clone())
                    .or_default()
                    .push(folded.clone());
                into.versions.insert(folded, versions);
            }
            let Some(parent) = all
                .iter()
                .find(|entity| entity.id == at)
                .and_then(|entity| entity.parent.clone())
                .or_else(|| last_parent(&into.versions[&at]))
            else {
                break;
            };
            at = parent;
        }
    }
}

fn rendered_facts(state: &State, mut facts: Vec<Fact>) -> Result<Vec<Fact>, MemoryError> {
    if facts.is_empty() {
        return Ok(facts);
    }
    // A sound subject cannot make a pointer into damaged identity history sound.
    for fact in &facts {
        for target in fact
            .edge
            .iter()
            .map(|edge| &edge.object)
            .chain(&fact.refs)
            .chain(fact.derived_from.iter().map(|address| &address.home))
            .chain(fact.stands_for.iter().map(|address| &address.home))
            .chain(fact.field_links.values().flatten())
        {
            if let Some(object) = state.resolve(target.as_str()) {
                served_object(state, object, target)?;
            }
        }
    }
    let declared = state.declared_types_shared();
    let texts: Vec<&str> = facts
        .iter()
        .flat_map(|fact| mention::fact_texts(fact, &declared))
        .collect();
    let known = known_among(state, &texts)?;
    for fact in &mut facts {
        mention::render_fact_for_reader(&known.kinds, fact, &known, &declared);
    }
    Ok(facts)
}

/// **A thing's fields as `fields` serves them**: an expression unbound.
fn fields_in(
    state: &State,
    object: &ObjectId,
    declared: &[DeclaredType],
) -> Result<std::collections::BTreeMap<String, String>, MemoryError> {
    let mut fields = state.fields_served(object, declared);
    if !fields
        .keys()
        .any(|key| mention::holds_an_expression(key, declared))
    {
        return Ok(fields);
    }
    let texts: Vec<String> = mention::field_texts(&fields, declared)
        .into_iter()
        .map(str::to_string)
        .collect();
    let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
    let known = known_among(state, &texts)?;
    mention::unbind_fields_for_reader(&mut fields, &known, declared);
    Ok(fields)
}

/// **The entities these texts name**, from the State: the things the stored marks
/// they hold read as, and the things their handles wear. A text with no mention
/// asks nothing.
fn known_among(state: &State, texts: &[&str]) -> Result<mention::Roster, MemoryError> {
    let kinds = state.kind_set();
    let wanted = mention::wanted_by(&kinds, texts);
    if wanted.is_empty() {
        return Ok(mention::Roster {
            kinds,
            ..Default::default()
        });
    }
    let names = state.names_read(&wanted);
    Ok(mention::Roster {
        known: names.known,
        kinds,
        ..Default::default()
    })
}

/// **A thing whose chain a merge loop damaged is not served**: the damage is a
/// person's to repair, and the answer names the things in the loop as handles.
fn served_object(state: &State, object: &ObjectId, entity: &EntityId) -> Result<(), MemoryError> {
    if !state.reads_from_the_store(object) {
        return Ok(());
    }
    Err(merge_damage(state, object).unwrap_or_else(|| damage_among(vec![entity.clone()])))
}

/// **The damage a merge loop made of the chain a thing is on**, naming the things in the
/// loop by their handles; `None` when no loop touches the chain.
fn merge_damage(state: &State, object: &ObjectId) -> Option<MemoryError> {
    let named = state.merge_damage_named(object);
    if named.is_empty() {
        return None;
    }
    let among = named
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    Some(MemoryError::StoredDamage {
        what: format!("merge events lead back to where they began, among {among}"),
        things: named,
    })
}

/// **Damage named by the things it was found on**, for a read that met a merge loop on things
/// it was not asked about one by one: a key filter over a kind that holds them.
pub(super) fn damage_among(mut things: Vec<EntityId>) -> MemoryError {
    things.sort();
    things.dedup();
    let among = things
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    MemoryError::StoredDamage {
        what: format!("merge events lead back to where they began, among {among}"),
        things,
    }
}

// Reachable only through a damaged snapshot: the events bind a spelling and its address together
// (claims.rs `apply` AddressBound, `retire_address`), and `State::entity` resolves the handle
// it returns (reads.rs:284-286), so a thing found by handle always places and a listed one too.
fn contradicted(entity: &EntityId) -> MemoryError {
    MemoryError::StoredDamage {
        what: format!(
            "the claims State found {entity} and could not place it: the State contradicts itself"
        ),
        things: vec![entity.clone()],
    }
}

/// **A read of an existing thing decodes its handle**, so a thing stored under a kind
/// that is no longer declared still reads (rule 677). The State shows the process its
/// kinds first, archived ones included.
fn read_subject(state: &State, subject: &EntityId) -> Result<(), MemoryError> {
    state.intern_every_kind();
    memory::validate_read_subject(subject)
}

/// **A State that finds a thing and cannot place it is stored damage, not a failure to try
/// again.** The same call meets the same answer, and a person repairs it, so the answer is
/// the damage kind that the surface words as one a person must repair, naming the thing.
/// Sabotage: answer it as a store error again.
#[cfg(test)]
#[test]
fn a_thing_found_and_not_placed_is_damage_naming_it() {
    let thing = EntityId("work:gamma".into());
    match contradicted(&thing) {
        MemoryError::StoredDamage { what, things } => {
            assert_eq!(things, [thing]);
            assert!(what.contains("work:gamma"), "{what}");
        }
        other => panic!("answered as {other:?}, which a caller is told to retry"),
    }
}

impl State {
    /// Compute the mask while a batch applies, using the same field, backing,
    /// history and session rules the served read used.
    pub(crate) fn computed_stale_working_on(
        &self,
        sessions: &crate::log::sessions::State,
    ) -> std::collections::BTreeSet<EntityId> {
        let mut stale = std::collections::BTreeSet::new();
        for bot in self.listing_of_kind(memory::EntityKind::BOT) {
            if !Reads::fields_from(self, &bot.id)
                .is_ok_and(|held| held.contains_key(memory::kinds::WORKING_ON))
            {
                continue;
            }
            let run = (|| -> Result<Option<String>, MemoryError> {
                let Some(held) =
                    Reads::backing_from(self, &bot.id)?.remove(memory::kinds::WORKING_ON)
                else {
                    return Ok(None);
                };
                let chain =
                    Reads::claim_history_from(self, &FactAddress::new(bot.id.clone(), held.fact))?;
                Ok(chain.last().and_then(|write| write.session.clone()))
            })();
            let live = run
                .ok()
                .flatten()
                .and_then(|run| {
                    crate::log::sessions::summary_named(sessions, &run)
                        .ok()
                        .flatten()
                })
                .is_some_and(|summary| summary.state == crate::session::SessionState::Active);
            if !live {
                stale.insert(bot.id);
            }
        }
        stale
    }
}
