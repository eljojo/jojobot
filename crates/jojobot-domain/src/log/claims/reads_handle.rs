//! **The memory reads, through one handle.**
//!
//! A [`Reads`] holds the State's lender and a gate. A read takes the State once and asks it, so
//! what a read says is written on the State, once, for a reader with a handle and for one that
//! holds a moment of the memory.
//!
//! **It reads the State and nothing else.** Where the State cannot answer (it is
//! behind its log) the read is an error, not a read of the store: there is no store
//! beneath.

use std::collections::BTreeMap;
use std::sync::Arc;

use super::{KeyId, State};
use crate::log::ObjectId;
use crate::log::mail::Post;
use crate::log::projection::{FamilyLender, FamilyView};
use crate::log::words::Index;
use crate::memory::filter::Test;
use crate::memory::search::{DocScan, RankedPage, SearchQuery};
use crate::memory::{
    self, ClaimWrite, Entity, EntityId, EntityKind, Fact, FactAddress, MemoryError, kinds,
    types::{DeclaredType, Origin},
};

#[cfg(feature = "testing")]
mod faults;
mod held;
#[cfg(any(test, feature = "testing"))]
pub(super) mod testing;
#[cfg(test)]
mod version_tests;
pub use held::{ClaimHeld, EntityHeld};

/// What a read asks first: whether the rail the State follows can be read now.
pub type ReadGate = Arc<dyn Fn() -> Result<(), MemoryError> + Send + Sync>;

/// **A cheap handle on the claims State for reads.**
#[derive(Clone)]
pub struct Reads {
    pub(super) lender: Arc<dyn FamilyLender>,
    gate: ReadGate,
    /// The index of every word the memory says. A question brings it level.
    pub(super) words: Arc<Index>,
    /// What a case puts into a read. Compiled with the `testing` feature alone, so a
    /// served build has neither the field nor the check.
    #[cfg(feature = "testing")]
    faults: faults::Faults,
}

impl Reads {
    pub fn new(lender: Arc<dyn FamilyLender>, gate: ReadGate) -> Reads {
        Reads {
            lender,
            gate,
            words: Default::default(),
            #[cfg(feature = "testing")]
            faults: Default::default(),
        }
    }

    /// The fault a case put into the read of this name about this thing.
    #[inline]
    fn asked(&self, _read: &'static str, _about: Option<&str>) -> Result<(), MemoryError> {
        #[cfg(feature = "testing")]
        self.faults.asked(_read, _about)?;
        Ok(())
    }

    /// Check a named read before answering it from an already borrowed view.
    pub fn check_read(&self, read: &'static str, about: Option<&str>) -> Result<(), MemoryError> {
        self.asked(read, about)?;
        (self.gate)()
    }

    /// One read of the State, by its name.
    fn read<T>(
        &self,
        name: &'static str,
        about: &str,
        read: impl FnOnce(&State) -> Result<T, MemoryError>,
    ) -> Result<T, MemoryError> {
        self.asked(name, Some(about))?;
        self.at(read)?
    }

    /// **The one question a verb asks before it reads**: whether the rail the State
    /// follows can be read now. A verb that is refused here ran nothing.
    pub fn ready(&self) -> Result<(), MemoryError> {
        (self.gate)()?;
        match self.lender.ready() {
            true => Ok(()),
            false => Err(MemoryError::Store(
                "the claims State cannot answer: it is behind its log".into(),
            )),
        }
    }

    /// **A read that cannot fail**: the call passed [`Reads::ready`] at its entry, and the
    /// State answers from where it stands.
    pub fn lent<T>(&self, read: impl FnOnce(&State) -> T) -> T {
        let mut read = Some(read);
        let mut out = None;
        self.lender.lend_now(&mut |view| {
            if let Some(read) = read.take() {
                out = Some(read(view.claims));
            }
        });
        out.expect("a call that passed the entry check has a State to read")
    }

    /// **One lend of the State, for a read that needs one position.** The gate
    /// answers first; a State that cannot answer is an error.
    pub fn at<T>(&self, read: impl FnOnce(&State) -> T) -> Result<T, MemoryError> {
        self.over(|view| read(view.claims))
    }

    /// Read mail and the things it names at one moment.
    pub fn mail<T>(&self, read: impl FnOnce(Post<'_>) -> T) -> Result<T, MemoryError> {
        self.over(|view| read(view.into()))
    }

    /// [`Reads::at`], over every family the log holds.
    pub fn over<T>(&self, read: impl FnOnce(FamilyView<'_>) -> T) -> Result<T, MemoryError> {
        (self.gate)()?;
        let mut read = Some(read);
        let mut out = None;
        let answered = self.lender.lend(&mut |view| {
            if let Some(read) = read.take() {
                out = Some(read(view));
            }
        });
        match (answered, out) {
            (true, Some(out)) => Ok(out),
            _ => Err(MemoryError::Store(
                "the claims State cannot answer: it is behind its log".into(),
            )),
        }
    }

    /// **What a question finds in the words of the memory**, the best first, and how much of it
    /// there is.
    pub fn search(&self, query: &SearchQuery) -> Result<RankedPage, MemoryError> {
        self.over(|view| self.words.at(view).0.page(view, query))?
    }

    /// Read every word that was not read yet, so that the next question finds them read, and say
    /// how many texts that was.
    pub fn read_words(&self) -> Result<usize, MemoryError> {
        self.over(|view| self.words.at(view).1)
    }

    pub fn claims_lender(&self) -> Option<Arc<dyn FamilyLender>> {
        Some(self.lender.clone())
    }

    /// Every document there is, those of folded things too, by handle.
    pub fn scan(&self) -> Result<Vec<DocScan>, MemoryError> {
        self.at(|state| {
            let mut documents = Vec::new();
            for object in state.objects.keys() {
                state.readable(object)?;
                documents.extend(state.document(object, true));
            }
            memory::mention::serve_read(state, &mut documents);
            documents.sort_by_cached_key(|page| page.entity.as_ref().map(|row| row.id.clone()));
            Ok(documents)
        })?
    }

    /// **What a thing holds.**
    pub fn fields(&self, thing: &EntityId) -> Result<BTreeMap<String, String>, MemoryError> {
        self.read("fields", &thing.0, |state| state.fields_of(thing))
    }

    /// An absent instance carries no settings. Building near misses here
    /// would list every thing for suggestions no caller can see.
    pub fn instance_fields(&self) -> Result<BTreeMap<String, String>, MemoryError> {
        let id = EntityId(memory::INSTANCE_RECORD.into());
        self.read("fields", &id.0, |state| match state.resolved_object(&id) {
            Some(object) => state.readable(object).map(|()| state.fields_read(object)),
            None => Ok(BTreeMap::new()),
        })
    }

    /// One key of a thing as it is stored, `None` for a thing that is not there or cannot be read.
    pub fn image_field(&self, thing: &EntityId, key: &str) -> Option<Option<String>> {
        let read = self.read("image_field", &thing.0, |state| {
            let object = state.resolved_object(thing);
            let object = object.filter(|object| state.readable(object).is_ok());
            let declared = state.declared_types_shared();
            Ok(object.map(|object| state.fields(object, &declared).remove(key)))
        });
        read.ok().flatten()
    }

    /// The claims on a thing.
    pub fn recall(&self, thing: &EntityId) -> Result<Vec<Fact>, MemoryError> {
        self.read("recall", &thing.0, |state| state.claims_of(thing))
    }

    /// A thing's document. `None` for a name that is not the thing's own handle.
    pub fn scan_entity(&self, thing: &EntityId) -> Result<Option<DocScan>, MemoryError> {
        self.read("scan_entity", &thing.0, |state| state.page_of(thing, true))
    }

    /// Every wording of one claim.
    pub fn claim_history(&self, address: &FactAddress) -> Result<Vec<ClaimWrite>, MemoryError> {
        self.read("claim_history", &address.home.0, |state| {
            state.wordings_at(address)
        })
    }

    /// Every stored thing, or every one of a kind.
    pub fn list_entities(&self, kind: Option<EntityKind>) -> Result<Vec<Entity>, MemoryError> {
        let about = kind.map_or("", |kind| kind.as_token());
        self.read("list_entities", about, |state| Ok(state.listed(kind)))
    }

    /// The things whose key passes a test.
    pub fn keys_holding(
        &self,
        key: &str,
        test: &Test,
        kind: Option<EntityKind>,
    ) -> Result<Vec<EntityId>, MemoryError> {
        self.at(|state| state.keys_holding(key, test, kind))?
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
