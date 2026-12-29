//! **The memory reads, through one handle.**
//!
//! A read takes the memory once and asks it, so what a read says is written on the State, once,
//! for a reader with a handle and for one that holds a moment of the memory. There is no store
//! beneath it.

use std::collections::BTreeMap;
use std::sync::Arc;

use super::{KeyId, State};
use crate::log::ObjectId;
use crate::log::mail::Post;
use crate::log::projection::{Keeper, Memory};
use crate::log::words::Index;
use crate::memory::filter::Test;
use crate::memory::search::{DocScan, RankedPage, SearchQuery};
use crate::memory::{
    self, ClaimWrite, Entity, EntityId, EntityKind, Fact, FactAddress, MemoryError, kinds,
    types::{DeclaredType, Origin},
};

mod held;
#[cfg(any(test, feature = "testing"))]
pub(super) mod testing;
#[cfg(test)]
mod version_tests;
pub use held::{ClaimHeld, EntityHeld};

/// **A cheap handle on the claims State for reads.**
#[derive(Clone)]
pub struct Reads {
    keeper: Arc<dyn Keeper>,
    /// The index of every word the memory says. A question brings it level.
    pub(super) words: Arc<Index>,
}

impl Reads {
    pub fn new(keeper: Arc<dyn Keeper>) -> Reads {
        Reads {
            keeper,
            words: Default::default(),
        }
    }

    /// The memory now.
    pub fn now(&self) -> Arc<Memory> {
        self.keeper.now()
    }

    /// A read of the things.
    pub fn lent<T>(&self, read: impl FnOnce(&State) -> T) -> T {
        read(&self.now().claims)
    }

    /// Read mail and the things it names at one moment.
    pub fn mail<T>(&self, read: impl FnOnce(Post<'_>) -> T) -> T {
        read((&*self.now()).into())
    }

    /// **What a question finds in the words of the memory**, the best first, and how much of it
    /// there is.
    pub fn search(&self, query: &SearchQuery) -> Result<RankedPage, MemoryError> {
        let view = self.now();
        self.words.at(&view).0.page(&view, query)
    }

    /// Read every word that was not read yet, so that the next question finds them read, and say
    /// how many texts that was.
    pub fn read_words(&self) -> usize {
        self.words.at(&self.now()).1
    }

    /// Every document there is, those of folded things too, by handle.
    pub fn scan(&self) -> Vec<DocScan> {
        self.lent(|state| {
            let objects = state.objects.keys();
            let mut documents: Vec<_> = objects
                .filter_map(|object| state.document(object, true))
                .collect();
            memory::mention::serve_read(state, &mut documents);
            documents.sort_by_cached_key(|page| page.entity.as_ref().map(|row| row.id.clone()));
            documents
        })
    }

    /// **What a thing holds.**
    pub fn fields(&self, thing: &EntityId) -> Result<BTreeMap<String, String>, MemoryError> {
        self.lent(|state| state.fields_of(thing))
    }

    /// An absent instance carries no settings. Building near misses here
    /// would list every thing for suggestions no caller can see.
    pub fn instance_fields(&self) -> BTreeMap<String, String> {
        let id = EntityId(memory::INSTANCE_RECORD.into());
        self.lent(|state| {
            let object = state.resolved_object(&id);
            object.map_or_else(BTreeMap::new, |object| state.fields_read(object))
        })
    }

    /// One key of a thing as it is stored, `None` for a thing that is not there.
    pub fn image_field(&self, thing: &EntityId, key: &str) -> Option<Option<String>> {
        self.lent(|state| {
            let object = state.resolved_object(thing)?;
            Some(
                state
                    .fields(object, &state.declared_types_shared())
                    .remove(key),
            )
        })
    }

    /// The claims on a thing.
    pub fn recall(&self, thing: &EntityId) -> Result<Vec<Fact>, MemoryError> {
        self.lent(|state| state.claims_of(thing))
    }

    /// A thing's document. `None` for a name that is not the thing's own handle.
    pub fn scan_entity(&self, thing: &EntityId) -> Option<DocScan> {
        self.lent(|state| state.page_of(thing, true))
    }

    /// Every wording of one claim.
    pub fn claim_history(&self, address: &FactAddress) -> Result<Vec<ClaimWrite>, MemoryError> {
        self.lent(|state| state.wordings_at(address))
    }

    /// Every stored thing, or every one of a kind.
    pub fn list_entities(&self, kind: Option<EntityKind>) -> Vec<Entity> {
        self.lent(|state| state.listed(kind))
    }

    /// The things whose key passes a test.
    pub fn keys_holding(&self, key: &str, test: &Test, kind: Option<EntityKind>) -> Vec<EntityId> {
        self.lent(|state| state.keys_holding(key, test, kind))
    }

    /// **The declarations in force.**
    pub fn declared_types(&self) -> Vec<DeclaredType> {
        self.lent(|state| state.declared_types_shared().as_ref().clone())
    }

    /// **The kinds declared**, each with its origin. An empty list is a State that no
    /// reconcile has filled with kinds, which a caller must not read as "no kinds".
    pub fn declared_kinds(&self) -> Vec<(String, Origin)> {
        self.lent(State::declared_kinds)
    }

    /// **The kinds declared, as the set a handle is judged against** (see
    /// [`State::kind_set`]).
    pub fn kind_set(&self) -> kinds::KindSet {
        self.lent(State::kind_set)
    }

    /// **The thing a name answers to, folded or not**: its permanent id and the
    /// handle it wears now, for a handle it wears, one it wore or a member's number.
    /// Read from the State's addresses, so it lists nothing.
    pub fn resolve(&self, name: &EntityId) -> Option<(ObjectId, EntityId)> {
        let named = self.lent(|state| state.thing_named(name));
        named.filter(|(_, handle)| handle.kind().is_some())
    }
}

impl State {
    /// The session that last wrote the claim behind each bot's `working_on`, read while a batch
    /// applies. Whether that session is still live is decided when the value is read, because it
    /// depends on the moment.
    pub(crate) fn working_on_writers(&self) -> BTreeMap<EntityId, Option<String>> {
        let key = KeyId(kinds::WORKING_ON.into());
        let holding = self
            .values_from(kinds::WORKING_ON, "")
            .flat_map(|(_, held)| held);
        let written = holding.filter_map(|bot| {
            let own = self.own_handle_of(bot)?;
            let held = self.holding_write(bot, &key)?;
            let run = self.records.get(&held.record)?.history.last()?.run.as_ref();
            let bot = own.kind() == Some(EntityKind::BOT);
            bot.then(|| (own, run.map(|run| run.0.clone())))
        });
        written.collect()
    }
}
