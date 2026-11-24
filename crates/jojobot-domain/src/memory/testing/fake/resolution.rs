//! What serving claims resolves handles through, read once for a call that
//! serves many.

use super::*;

/// **What serving claims resolves handles through**, built once by a call that
/// serves many. The declared types are cloned when it is built; the rows and
/// the rename history are read the first time a value holds a handle, and then
/// kept for the rest of the call.
pub(super) struct Resolution<'a> {
    pub(super) store: &'a InMemoryMemory,
    pub(super) declared: Vec<crate::memory::types::DeclaredType>,
    pub(super) known: std::sync::OnceLock<Vec<Entity>>,
}

impl Resolution<'_> {
    pub(super) fn known(&self) -> &[Entity] {
        self.known.get_or_init(|| self.store.known())
    }

    /// The handle a stored value answers to today, as
    /// [`InMemoryMemory::current_handle`] answers it, over the rows read once.
    pub(super) fn current_handle(&self, stored: &EntityId) -> EntityId {
        match crate::memory::entity_wearing(stored.as_str(), self.known()) {
            Some(entity) => entity.id.clone(),
            None => stored.clone(),
        }
    }
}

impl InMemoryMemory {
    /// **The other direction**: a stored key — a badge, or an unrenamed
    /// handle stored as itself — read back as whatever handle it answers to
    /// today. A stored value wearing nobody's badge is kept as written: it
    /// predates this mechanism, or it was never a badge to begin with, and
    /// guessing at it would be inventing a resolution nobody asked for.
    pub(super) fn current_handle(&self, stored: &EntityId) -> EntityId {
        let known = self.known();
        match crate::memory::entity_wearing(stored.as_str(), &known) {
            Some(entity) => entity.id.clone(),
            None => stored.clone(),
        }
    }

    /// **The handle a recorded writer answers to now**: the bot it wears today,
    /// and the bot that one was folded into when a merge says so. A fold moves
    /// no row, so a write keeps naming the folded bot.
    pub(super) fn writer_handle(&self, recorded: &EntityId) -> EntityId {
        let known = self.known();
        follow_thing::<_, MergeLoop>(self.current_handle(recorded), |at| {
            Ok(known
                .iter()
                .find(|e| &e.id == at)
                .and_then(|e| e.merged_into.clone()))
        })
        .expect("the fake merges nothing into itself, so its merges never loop")
    }

    pub(super) fn decide_edge(
        &self,
        edge: &Edge,
        index: &[Entity],
    ) -> Result<Decision, MemoryError> {
        if let Some((_, handle)) = self.resolve(&edge.object) {
            crate::memory::validate_resolved_edge(edge, &handle)?;
        }
        Ok(self.decide_named(&edge.object, index))
    }

    pub(super) fn guard_fit_resolved(
        &self,
        thing: &EntityId,
        facts: &[Fact],
        kind: &str,
        before: &std::collections::BTreeMap<String, String>,
        after: &std::collections::BTreeMap<String, String>,
        declared: &[crate::memory::types::DeclaredType],
    ) -> Result<(), MemoryError> {
        let open = if crate::memory::done_gate::moves_to_done(kind, before, after) {
            self.open_entries_hung_on(facts, &|parent| parent == thing)
        } else {
            Vec::new()
        };
        self.guard_fit_with_open(kind, before, after, declared, &open)
    }

    /// **A write that finishes a thing is refused while a need it holds is not met**,
    /// read off the claims given, as the claims State reads it.
    pub(super) fn refuses_unmet_needs(
        &self,
        thing: &EntityId,
        facts: &[Fact],
        kind: &str,
        before: &std::collections::BTreeMap<String, String>,
        after: &std::collections::BTreeMap<String, String>,
        overriding: Option<&crate::memory::must::Override>,
    ) -> Result<(), MemoryError> {
        use crate::memory::done_gate;
        let declared = self.declarations();
        let fields_of = |handle: &EntityId| {
            let (key, _) = self.resolve(handle)?;
            Some(crate::memory::folded_fields(
                &self.writes_on(&key, facts),
                &declared,
            ))
        };
        let instance_fields =
            || fields_of(&EntityId(crate::memory::INSTANCE_RECORD.to_string())).unwrap_or_default();
        if !done_gate::finishes(kind, before, after, &instance_fields) {
            return Ok(());
        }
        let mut served = after.clone();
        self.compose_reference_fields(&mut served);
        let Some(held) = served.get(crate::memory::readiness::DEPENDS_ON) else {
            return Ok(());
        };
        let known = self.known();
        let mut read = done_gate::NeedsRead::default();
        for item in crate::memory::types::list_items(held) {
            let handle = EntityId(item.to_string());
            if let Some((_, current)) = self.resolve(&handle)
                && let Some(entity) = known.iter().find(|entity| entity.id == current)
                && let Some(fields) = fields_of(&handle)
            {
                read.named.insert(
                    item.to_string(),
                    (
                        entity.kind.as_token().to_string(),
                        fields,
                        entity.archived.is_some(),
                    ),
                );
            }
        }
        read.instance = instance_fields();
        match done_gate::refusal_of_unmet_needs(thing.as_str(), held, &read, overriding) {
            Some(refused) => Err(refused),
            None => Ok(()),
        }
    }

    /// **The guard with the open entries already gathered**, for a write that
    /// asks them of a state it has not stored yet (a merge).
    pub(super) fn guard_fit_with_open(
        &self,
        kind: &str,
        before: &std::collections::BTreeMap<String, String>,
        after: &std::collections::BTreeMap<String, String>,
        declared: &[crate::memory::types::DeclaredType],
        open: &[String],
    ) -> Result<(), MemoryError> {
        let mut resolved = std::collections::BTreeMap::new();
        for (_, items) in crate::memory::reference_field_values(after, declared) {
            for item in items {
                let id = EntityId(item);
                if crate::memory::numbered::numbered_handle(&id).is_some()
                    && let Some((_, handle)) = self.resolve(&id)
                {
                    resolved.insert(id, handle);
                }
            }
        }
        crate::memory::guard_fit_resolved(kind, before, after, declared, &resolved, open)
    }

    /// **The open entries of the live lists hung on a thing**, read off the
    /// claims given, as the real store reads them inside its own write.
    /// `hung_on` says whether a list's parent is the thing.
    pub(super) fn open_entries_hung_on(
        &self,
        facts: &[Fact],
        hung_on: &dyn Fn(&EntityId) -> bool,
    ) -> Vec<String> {
        let declared = self.declarations();
        let hung: Vec<(std::collections::BTreeMap<String, String>, Vec<Fact>)> = self
            .known()
            .iter()
            .filter(|e| {
                e.kind == EntityKind::LIST
                    && e.parent.as_ref().is_some_and(hung_on)
                    && e.merged_into.is_none()
                    && e.archived.is_none()
            })
            .map(|list| {
                let key = match &list.badge {
                    Some(badge) => EntityId(badge.clone()),
                    None => list.id.clone(),
                };
                let fields = crate::memory::folded_fields(&self.writes_on(&key, facts), &declared);
                let claims = facts
                    .iter()
                    .filter(|f| f.home == key)
                    // **Served under the handle**, as a read serves them: an
                    // entry is a claim on a thing of kind list, and a badge
                    // carries no kind to say so.
                    .map(|f| Fact {
                        home: list.id.clone(),
                        subject: list.id.clone(),
                        ..self.projected(f)
                    })
                    .collect();
                (fields, claims)
            })
            .collect();
        let lists: Vec<crate::memory::done_gate::HungList<'_>> = hung
            .iter()
            .map(|(fields, facts)| crate::memory::done_gate::HungList { fields, facts })
            .collect();
        crate::memory::done_gate::open_entries_of(&lists)
    }

    /// **What a handle is stored as, and what it is called today, together.**
    /// A member's address that goes through a member that numbers its own
    /// members is read through every collection, by the one resolver.
    pub(super) fn resolve(&self, id: &EntityId) -> Option<(EntityId, EntityId)> {
        let known = self.known();
        let former = self.former();
        let entity = crate::memory::resolve_handle(id, &known, &former)?;
        let key = match &entity.badge {
            Some(badge) => EntityId(badge.clone()),
            None => entity.id.clone(),
        };
        Some((key, entity.id.clone()))
    }

    /// [`guard::decide_named`] over this store's own resolution: a name it finds,
    /// a member's number included, exists.
    pub(super) fn decide_named(&self, id: &EntityId, index: &[Entity]) -> Decision {
        guard::decide_named(
            id,
            self.resolve(id).as_ref().map(|(_, handle)| handle),
            index,
        )
    }

    /// The handle of the row an edit, an archive, a restore or a parent names:
    /// a member's number is the member that holds it, and every other name is
    /// kept as sent, a former handle included, which these writes refuse.
    pub(super) fn row_handle(&self, id: &EntityId) -> EntityId {
        match crate::memory::numbered::numbered_handle(id) {
            Some(_) => self.resolve(id).map_or_else(|| id.clone(), |(_, h)| h),
            None => id.clone(),
        }
    }

    /// The storage key alone, for a caller that has no use for the handle.
    pub(super) fn storage_key(&self, id: &EntityId) -> Option<EntityId> {
        self.resolve(id).map(|(key, _)| key)
    }

    /// Whether the build supplies a record under this handle.
    pub(super) fn is_supplied(&self, id: &EntityId) -> bool {
        let supplied = self.supplied.lock().expect("fake mutex poisoned");
        supplied.record_for(id).is_some()
    }

    /// The things a write's reference keys name. Listed first and with the types
    /// lock released, because resolving each of them reads the types too.
    pub(super) fn named_by(
        &self,
        fields: &std::collections::BTreeMap<String, String>,
    ) -> Result<Vec<EntityId>, MemoryError> {
        self.references_checked(fields)
    }
}
