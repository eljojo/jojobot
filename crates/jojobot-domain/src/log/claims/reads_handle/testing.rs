//! What the cases ask of the reads and no served answer asks.

use super::*;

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
