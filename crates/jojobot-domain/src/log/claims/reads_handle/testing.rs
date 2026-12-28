//! What the cases ask of the reads and no served answer asks.

use super::*;
use crate::memory::FormerHandle;

impl Reads {
    /// The claims of a thing that nothing maps yet.
    pub fn unmapped_claims(&self, entity: &EntityId) -> Vec<memory::unmapped::UnmappedClaim> {
        self.lent(|state| {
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

    /// How the members of a thing are numbered.
    pub fn numbering_of(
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
}

impl Reads {
    pub fn thought_writers(&self, thread: &EntityId) -> Result<Vec<EntityId>, MemoryError> {
        self.at(|state| {
            read_subject(state, thread)?;
            Ok(state.thought_writers(thread))
        })?
    }

    /// **The handles things wore once, and the handles their numbers make.** A number
    /// that moves takes its handle with it, so the derived ones are read from the
    /// State when asked and stored nowhere.
    pub fn former_handles(&self) -> Vec<FormerHandle> {
        self.lent(|state| {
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
                former.extend(memory::numbered::testing::derived_formers(
                    &listing, &fields,
                ));
            }
            former
        })
    }

    /// **What a read of the page would serve were `own` the caller's half**: the
    /// build's layer for the thing joined to `own`, as a read joins it, so a writer
    /// measures what a boot will serve.
    pub fn composed_prose(&self, entity: &EntityId, own: &str) -> String {
        self.lent(|state| state.composed_prose(entity.as_str(), own))
    }
}
