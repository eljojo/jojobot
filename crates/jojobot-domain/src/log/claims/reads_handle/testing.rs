//! What the cases ask of the reads and no served answer asks.

use std::collections::{BTreeSet, HashMap};

use super::super::prepare::numbering;
use super::*;
use crate::memory::numbered::{Member, Numbered, Numbering};
use crate::memory::search::{RankedPage, SearchQuery};
use crate::memory::{
    EntityVersion, FactId, FieldAges, FieldBacking, FieldWrite, FormerHandle, KeyTrails,
};

/// The collection a case asks about, as the admission of a write reads it.
pub(in crate::log::claims) fn numbered_scope_in(
    state: &State,
    collection: &EntityId,
) -> Result<Option<Numbered>, MemoryError> {
    let object = state.known(collection)?;
    let Some(key) = state.numbers_by(object) else {
        return Ok(None);
    };
    let scope = numbering::collection(state, object, &key);
    let members = scope.members.into_iter().map(|member| Member {
        thing: state.called(&member.thing),
        value: member.value,
    });
    Ok(Some(Numbered {
        collection: state.called(object),
        key: scope.key,
        members: members.collect(),
        issued: scope.issued,
        withdrawn: scope.withdrawn,
    }))
}

/// A read of a name decodes its handle first, so a malformed one is refused as such.
fn read_subject(state: &State, subject: &EntityId) -> Result<(), MemoryError> {
    state.intern_every_kind();
    memory::validate_read_subject(subject)
}

impl Reads {
    /// **What a question finds in the words of the memory**, the best first, and how much of it
    /// there is.
    pub fn search(&self, query: &SearchQuery) -> Result<RankedPage, MemoryError> {
        let view = self.now();
        self.words.at(&view).0.page(&view, query)
    }

    /// The claims of a thing that nothing maps yet.
    pub fn unmapped_claims(&self, entity: &EntityId) -> Vec<memory::unmapped::UnmappedClaim> {
        self.lent(|state| {
            let object = state.resolved_object(entity);
            let object = object.filter(|it| state.own_handle_str(it) == Some(entity.as_str()));
            object.map_or_else(Vec::new, |object| state.unmapped_claims_of(object))
        })
    }

    /// The scope a collection numbers.
    pub fn numbered_scope(
        &self,
        collection: &EntityId,
        _all: &[Entity],
    ) -> Result<Option<Numbered>, MemoryError> {
        self.lent(|state| numbered_scope_in(state, collection))
    }

    /// How the members of a thing are numbered.
    pub fn numbering_of(&self, entity: &EntityId) -> Result<Option<Numbering>, MemoryError> {
        Ok(self
            .numbered_scope(entity, &[])?
            .as_ref()
            .map(Numbering::from))
    }

    /// Where the claim at an address went, `None` for one no merge moved.
    pub fn moved_address(&self, address: &FactAddress) -> Result<Option<FactAddress>, MemoryError> {
        self.lent(|state| {
            let now = state.address_now(address);
            let home = state.thing_named(&address.home).map(|(_, own)| own);
            let stays = home.is_none_or(|own| now == FactAddress::new(own, address.local.clone()));
            Ok((!stays).then_some(now))
        })
    }

    pub fn echoed_defaults(
        &self,
        entity: &EntityId,
        fields: &BTreeMap<String, String>,
    ) -> Vec<String> {
        self.lent(|state| state.echoed_defaults(entity.as_str(), fields))
    }

    pub fn backing(
        &self,
        entity: &EntityId,
    ) -> Result<BTreeMap<String, FieldBacking>, MemoryError> {
        self.lent(|state| state.backing_of(entity))
    }

    pub fn built_on(&self, source: &FactAddress) -> Result<Vec<Fact>, MemoryError> {
        self.lent(|state| {
            read_subject(state, &source.home)?;
            Ok(state.claims_built_on(source))
        })
    }

    pub fn referring_to(&self, target: &EntityId) -> Result<Vec<Fact>, MemoryError> {
        self.lent(|state| {
            read_subject(state, target)?;
            Ok(state.claims_read(state.referring(target)))
        })
    }

    pub fn children(&self, parent: &EntityId) -> Result<Vec<EntityId>, MemoryError> {
        self.lent(|state| {
            read_subject(state, parent)?;
            let found = state.resolved_object(parent);
            let found = found.ok_or_else(|| state.unknown_entity(parent))?;
            let children = state.children_filed_under(found);
            let children = children
                .iter()
                .filter_map(|child| state.own_handle_of(child));
            let mut children: Vec<_> = children.filter(|child| child.kind().is_some()).collect();
            children.sort();
            Ok(children)
        })
    }

    pub fn entity_held(&self, entity: &EntityId) -> Result<EntityHeld, MemoryError> {
        self.lent(|state| state.entity_held(entity))
    }

    pub fn claim_held(&self, address: &FactAddress) -> Result<ClaimHeld, MemoryError> {
        self.lent(|state| state.claim_held(address))
    }

    pub fn field_ages(&self, entity: &EntityId) -> Result<FieldAges, MemoryError> {
        self.lent(|state| {
            let object = state.known(entity)?;
            Ok(state.field_ages_of(object, &state.declared_types_shared()))
        })
    }

    pub fn has_prose(&self, entity: &EntityId) -> bool {
        self.lent(|state| {
            let object = state.resolved_object(entity);
            let object = object.filter(|it| state.own_handle_str(it) == Some(entity.as_str()));
            object.is_some_and(|object| state.has_prose(object))
        })
    }

    pub fn keys_kept_off_the_thing(
        &self,
        address: &FactAddress,
    ) -> Result<BTreeSet<String>, MemoryError> {
        self.lent(|state| {
            state.claim_named(address)?;
            Ok(state.keys_kept_by(address))
        })
    }

    pub fn displaced_type(&self, name: &str) -> Option<memory::types::Displaced> {
        self.lent(|state| state.displaced_type(name))
    }

    pub fn declared_types_shared(&self) -> Arc<Vec<DeclaredType>> {
        self.lent(State::declared_types_shared)
    }

    pub fn history(&self, entity: &EntityId, key: &str) -> Result<Vec<FieldWrite>, MemoryError> {
        self.lent(|state| {
            let mut writes = state.key_history(state.known(entity)?, key);
            memory::mention::serve_read(state, &mut writes);
            Ok(writes)
        })
    }

    /// [`Reads::history`] with each value as the State stores it.
    pub fn stored_history(
        &self,
        entity: &EntityId,
        key: &str,
    ) -> Result<Vec<FieldWrite>, MemoryError> {
        self.lent(|state| Ok(state.key_history(state.known(entity)?, key)))
    }

    pub fn key_trails(&self, entity: &EntityId) -> Result<KeyTrails, MemoryError> {
        self.lent(|state| {
            let mut trails = state.key_trails(state.known(entity)?);
            memory::mention::serve_read(state, trails.history.values_mut().flatten());
            Ok(trails)
        })
    }

    pub fn claim_histories(
        &self,
        entity: &EntityId,
    ) -> Result<HashMap<FactId, Vec<ClaimWrite>>, MemoryError> {
        self.lent(|state| state.wordings_of(entity))
    }

    pub fn entity_history(&self, entity: &EntityId) -> Result<Vec<EntityVersion>, MemoryError> {
        self.lent(|state| {
            let mut versions = state.entity_versions_of(state.known(entity)?);
            memory::mention::serve_read(state, &mut versions);
            Ok(versions)
        })
    }
}

impl Reads {
    pub fn thought_writers(&self, thread: &EntityId) -> Result<Vec<EntityId>, MemoryError> {
        self.lent(|state| {
            read_subject(state, thread)?;
            Ok(state.thought_writers(thread))
        })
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
            let listing = state.listing(None);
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
