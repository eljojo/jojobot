//! **One moment of the memory, and the things in it.** An answer takes one moment and
//! reads every part of itself from it, so no part can disagree with another and nothing is
//! locked while the answer is made.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, OnceLock};

use jiff::{Timestamp, civil::Date, tz::TimeZone};

use super::prepare::numbering;
use super::reads::MERGE_LOOP;
use super::{KeyId, Reads, State};
use crate::log::ObjectId;
use crate::log::projection::Memory;
use crate::log::sessions::Run;
use crate::log::words::Index;
use crate::memory::graph::{ChildCounts, REPLACEMENT_CHAIN_BOUND, decision_order};
use crate::memory::search::{RankedPage, SearchQuery};
use crate::memory::{
    self as memory, Entity, EntityId, EntityKind, EntityVersion, Fact, FieldAges, FieldBacking,
    FieldWrite, MemoryError,
};
use crate::memory::{mention, readiness, types::DeclaredType};
use crate::session::role_write::ROLE_AGENT;
use crate::session::{ROLE_CLAIMED_AT, ROLE_HOLDER, SessionState};

mod picked;
mod walk;
mod work;
pub use picked::{Among, Picked, Unlicensed};
pub use walk::Reached;
pub use work::{Dropped, LeftOut, Passes};

/// The memory as it stood when the answer began, and what decides whether a run still
/// counts as live in it: the clock, and the day the asking run stated.
#[derive(Clone)]
pub struct Moment {
    held: Arc<Memory>,
    declared: Arc<Vec<DeclaredType>>,
    at: Timestamp,
    stated: Option<Date>,
    /// The index of the words, which knows who names a thing.
    index: Arc<Index>,
    words: OnceLock<BTreeMap<String, String>>,
}

impl std::ops::Deref for Moment {
    type Target = State;

    fn deref(&self) -> &State {
        &self.held.claims
    }
}

impl Reads {
    /// **The memory as it stands now.** What it holds is shared with the memory, so taking
    /// one copies nothing large.
    pub fn moment(&self, at: Timestamp, stated: Option<Date>) -> Moment {
        self.moment_of(self.now(), at, stated)
    }

    /// [`Self::moment`], of the memory as a write left it.
    pub fn moment_of(&self, held: Arc<Memory>, at: Timestamp, stated: Option<Date>) -> Moment {
        held.claims.intern_every_kind();
        let declared = held.claims.declared_types_shared();
        Moment {
            held,
            declared,
            at,
            stated,
            index: self.words.clone(),
            words: OnceLock::new(),
        }
    }
}

#[cfg(test)]
impl Moment {
    /// The moment of a State a case built by hand.
    pub(crate) fn of_state(claims: State) -> Moment {
        let at = Timestamp::now();
        let held = Arc::new(Memory {
            claims,
            ..Memory::default()
        });
        let declared = held.claims.declared_types_shared();
        Moment {
            held,
            declared,
            at,
            stated: None,
            index: Default::default(),
            words: OnceLock::new(),
        }
    }
}

impl Moment {
    pub fn view(&self) -> &Memory {
        &self.held
    }

    pub fn declared(&self) -> &[DeclaredType] {
        &self.declared
    }

    /// Every thing of a kind that was not folded into another, archived ones too.
    pub fn all_of(&self, kind: EntityKind) -> Vec<Thing<'_>> {
        let mut all = self.by_handle(self.objects.keys().cloned());
        all.retain(|thing| thing.is(kind) && thing.row.merged_into.is_none());
        all
    }

    /// **The thing a name answers to**: the handle it wears or wore, or its number under a
    /// collection. A thing folded into another comes back as its own row, naming the survivor.
    pub fn thing(&self, name: &EntityId) -> Result<Thing<'_>, MemoryError> {
        self.found(name).ok_or_else(|| self.recall_miss(name))
    }

    /// [`Moment::thing`], or `None` for a name nothing answers to.
    pub fn found(&self, name: &EntityId) -> Option<Thing<'_>> {
        self.standing(self.named(name)?)
    }

    /// **What a question finds in the words of the memory**, the best first, and how much of it
    /// there is.
    pub fn search(&self, query: &SearchQuery) -> Result<RankedPage, MemoryError> {
        self.index.at(self.view()).0.page(self.view(), query)
    }

    /// Things that say something alike and are not joined to this one yet.
    pub fn related(&self, subject: &EntityId) -> Vec<Entity> {
        let view = self.view();
        self.index.at(view).0.related(view, subject)
    }

    /// The path of a page: the handles from the top of the tree down to the thing.
    pub fn path_of(&self, name: &EntityId) -> Option<Vec<EntityId>> {
        self.ancestry(name)
    }

    /// The moment it is by the clock.
    pub fn at(&self) -> Timestamp {
        self.at
    }

    /// What a run is served as: one that went quiet reads as abandoned.
    pub fn state_of(&self, run: &Run) -> SessionState {
        run.read_state(self.at, self.stated)
    }

    /// The things whose `depends_on` holds this one now, by handle.
    pub fn needed_by(&self, name: &EntityId) -> Vec<EntityId> {
        self.resolve(name.as_str())
            .map(|object| self.needing(object))
            .unwrap_or_default()
    }

    /// The operator's own status words and settings, empty when nobody wrote any.
    pub fn instance(&self) -> &BTreeMap<String, String> {
        self.words.get_or_init(|| {
            let record = self.found(&EntityId(memory::INSTANCE_RECORD.into()));
            record.map_or_else(BTreeMap::new, |record| record.fields())
        })
    }

    /// The zone the operator's days are told in, UTC when their record names none.
    pub fn frame(&self) -> TimeZone {
        memory::instance::frame_of_fields(self.instance())
    }

    /// The thing an object is. `None` for one with no handle of a known kind.
    pub fn standing(&self, object: &ObjectId) -> Option<Thing<'_>> {
        let mut row = self.row_worn_by(object)?;
        if row.archived.is_some() {
            mention::serve_read(self, [&mut row]);
        }
        Some(Thing {
            now: self,
            object: object.clone(),
            row,
        })
    }

    /// The things some objects are, in the order given.
    pub fn things<'m>(&'m self, objects: impl IntoIterator<Item = ObjectId>) -> Vec<Thing<'m>> {
        let standing = objects.into_iter().filter_map(|it| self.standing(&it));
        standing.collect()
    }

    /// [`Moment::things`], by handle.
    fn by_handle<'m>(&'m self, objects: impl IntoIterator<Item = ObjectId>) -> Vec<Thing<'m>> {
        let mut things = self.things(objects);
        things.sort_by(|a, b| a.row.id.cmp(&b.row.id));
        things
    }
}

/// **One thing of a moment.** Its row is here, and each other part is read when asked for.
pub struct Thing<'m> {
    pub now: &'m Moment,
    pub object: ObjectId,
    pub row: Entity,
}

impl<'m> Thing<'m> {
    pub fn is(&self, kind: EntityKind) -> bool {
        self.row.kind == kind
    }

    /// **What the thing holds, as a reader is served it.** Who needs it and whether its merges
    /// lead back to where they began are worked out here. A holder no live run stands behind is
    /// left out: a role's, or a bot's `working_on`.
    pub fn fields(&self) -> BTreeMap<String, String> {
        let (now, declared) = (self.now, self.now.declared());
        let mut fields = match self.row.merged_into {
            Some(_) => BTreeMap::new(),
            None => now.fields_served(&self.object, declared),
        };
        mention::serve_read(now, [&mut fields]);
        let needing = now.needing(&self.object);
        if !needing.is_empty() {
            let words = readiness::needed_by_words(&needing);
            fields.entry(readiness::NEEDED_BY.into()).or_insert(words);
        }
        if let Some(looped) = now.merge_loop(&self.object) {
            fields.insert(MERGE_LOOP.into(), looped);
        }
        if self.hides_working_on() {
            fields.remove(memory::kinds::WORKING_ON);
        }
        if self.is(EntityKind::ROLE)
            && let Some(holder) = fields.get(ROLE_HOLDER)
            && let Ok(run) = now.held.sessions.written(holder)
            && now.state_of(run) == SessionState::Abandoned
        {
            fields.retain(|key, _| {
                ![ROLE_HOLDER, ROLE_CLAIMED_AT, ROLE_AGENT].contains(&key.as_str())
            });
        }
        fields
    }

    /// Whether the thing holds a `working_on` whose session is gone.
    pub fn hides_working_on(&self) -> bool {
        let live = |run: &String| {
            let held = self.now.held.sessions.written(run);
            held.is_ok_and(|held| held.read_state(self.now.at, None) == SessionState::Active)
        };
        let writer = self.now.held.working_on_writers.get(&self.row.id);
        writer.is_some_and(|run| !run.as_ref().is_some_and(live))
    }

    /// Every claim filed on the thing, whatever its status, in the order of their numbers.
    pub fn claims(&self) -> Vec<Fact> {
        self.now.claims_read(self.now.facts_homed_on(&self.object))
    }

    /// What the thing that holds this one's records holds: its settings say how those
    /// records read.
    pub fn survivor_fields(&self) -> BTreeMap<String, String> {
        let holder = self.now.survivor(&self.object);
        let holder = self.now.standing(holder);
        holder.map_or_else(|| self.fields(), |holder| holder.fields())
    }

    /// The claims of the thing that holds this one's records now: of the thing itself, unless
    /// it was folded into another.
    pub fn survivor_claims(&self) -> Vec<Fact> {
        let holder = self.now.survivor(&self.object);
        self.now.claims_read(self.now.facts_homed_on(holder))
    }

    /// How many times one of its claims was written.
    pub fn times_written(&self, claim: &Fact) -> usize {
        let record = self.now.record_named(&claim.address());
        record.map_or(0, |record| self.now.claim_history(record).len())
    }

    /// Every write of one key of the thing, oldest first. Those of a thing folded into another
    /// went with it.
    pub fn key_writes(&self, key: &str) -> Vec<FieldWrite> {
        let survivor = self.now.survivor(&self.object);
        let mut writes = self.now.key_history(survivor, key);
        mention::serve_read(self.now, &mut writes);
        writes
    }

    /// Every version of the thing's own row, oldest first, those of a thing folded into it too.
    pub fn versions(&self) -> Vec<EntityVersion> {
        let mut versions = self.now.entity_versions_of(&self.object);
        mention::serve_read(self.now, &mut versions);
        versions
    }

    /// The claim behind each value the thing holds. A value nobody is served has none.
    pub fn backing(&self) -> BTreeMap<String, FieldBacking> {
        let (now, holds) = (self.now, self.fields());
        let mut backing = now.backing(now.survivor(&self.object), now.declared());
        backing.retain(|key, _| holds.contains_key(key));
        mention::serve_read(now, backing.values_mut());
        backing
    }

    /// Every claim anywhere that points at the thing.
    pub fn pointing(&self) -> Vec<Fact> {
        self.now.claims_read(self.now.referring(&self.row.id))
    }

    /// The page of the thing, with the build's own half in front. A thing folded into another
    /// keeps the page that was written on it.
    pub fn prose(&self) -> String {
        let body = self
            .now
            .objects
            .get(&self.object)
            .and_then(|body| body.metadata.get("prose"));
        let page = self
            .now
            .layered_prose(&self.object, body.map_or("", String::as_str));
        mention::rendered(&self.now.kind_set(), &page, &**self.now)
    }

    pub fn has_prose(&self) -> bool {
        self.now.has_prose(&self.object)
    }

    pub fn ages(&self) -> FieldAges {
        self.now.field_ages_of(&self.object, self.now.declared())
    }

    /// What sits under the thing, or `None` when nothing does.
    pub fn counts(&self) -> Option<ChildCounts> {
        self.now
            .child_counts(&self.row.id, &HashMap::new())
            .if_any()
    }

    /// The thing, and everything filed under it at any depth.
    pub fn and_all_below(&self) -> BTreeSet<ObjectId> {
        let mut found = BTreeSet::from([self.object.clone()]);
        let mut open = vec![self.object.clone()];
        while let Some(object) = open.pop() {
            for child in self.now.children_filed_under(&object) {
                if found.insert(child.clone()) {
                    open.push(child);
                }
            }
        }
        found
    }

    /// The things of one kind filed directly under this one, by handle.
    pub fn children(&self, kind: EntityKind) -> Vec<Thing<'m>> {
        let mut children = self
            .now
            .by_handle(self.now.children_filed_under(&self.object));
        children.retain(|child| child.is(kind));
        children
    }

    /// **The decision that took this one's place**: a decision that holds it under `replaces`,
    /// one that stands before one that was archived, then the first by handle.
    pub fn replacer(&self) -> Option<Thing<'m>> {
        let naming = self
            .now
            .links_into_key(&self.object, &KeyId("replaces".into()));
        let mut naming = self.now.by_handle(naming);
        naming.retain(|thing| thing.is(EntityKind::DECISION));
        naming
            .into_iter()
            .min_by_key(|thing| thing.row.archived.is_some())
    }

    /// The decision that stands at the end of the replacements, when one does.
    pub fn standing_replacer(&self) -> Option<Thing<'m>> {
        std::iter::successors(self.replacer(), Thing::replacer)
            .take(REPLACEMENT_CHAIN_BOUND)
            .find(|thing| thing.row.archived.is_none())
    }

    /// **The decisions under a thread or a topic**: by their number when the container numbers
    /// them, else by handle.
    pub fn decisions(&self) -> Vec<Thing<'m>> {
        if !(self.is(EntityKind::THREAD) || self.is(EntityKind::TOPIC)) {
            return Vec::new();
        }
        let number = self.now.numbers_by(&self.object);
        let mut decisions = self.children(EntityKind::DECISION);
        decisions.sort_by_cached_key(|decision| {
            decision_order(number.as_deref(), &decision.fields(), "").0
        });
        decisions
    }

    /// The number the next member of a numbered collection takes.
    pub fn next_number(&self) -> Option<u64> {
        let key = self.now.numbers_by(&self.object)?;
        Some(numbering::collection(self.now, &self.object, &key).next())
    }
}
