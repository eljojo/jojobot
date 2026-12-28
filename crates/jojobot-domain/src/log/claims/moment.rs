//! **One moment of the memory, and the things in it.** An answer takes one moment and
//! reads every part of itself from it, so no part can disagree with another and nothing is
//! locked while the answer is made.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, OnceLock};

use jiff::{Timestamp, civil::Date, tz::TimeZone};

use super::reads_handle::{
    key_writes_in, readable_facts, record_in, rendered_facts, served_object, versions_in,
};
use super::{KeyId, Reads, State};
use crate::log::ObjectId;
use crate::log::projection::{FamilyImage, FamilyView};
use crate::log::sessions::Run;
use crate::log::words::Index;
use crate::memory::graph::{ChildCounts, REPLACEMENT_CHAIN_BOUND, decision_order};
use crate::memory::search::{RankedPage, SearchQuery};
use crate::memory::{
    self as memory, Damaged, Entity, EntityId, EntityKind, EntityVersion, Fact, FieldAges,
    FieldBacking, FieldWrite, MemoryError,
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
    held: FamilyImage,
    declared: Arc<Vec<DeclaredType>>,
    at: Timestamp,
    stated: Option<Date>,
    /// Whether it may lack a write whose outcome nobody knew yet.
    pub unsettled: bool,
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
    pub fn moment(&self, at: Timestamp, stated: Option<Date>) -> Result<Moment, MemoryError> {
        Ok(self.moment_of(self.over(|view| view.to_owned())?, at, stated))
    }

    /// [`Self::moment`], of the memory as a write left it.
    pub fn moment_of(&self, held: FamilyImage, at: Timestamp, stated: Option<Date>) -> Moment {
        held.claims.intern_every_kind();
        let declared = held.claims.declared_types_shared();
        Moment {
            held,
            declared,
            at,
            stated,
            unsettled: self.lender.unsettled(),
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
        let held = FamilyImage::of_claims(claims);
        let declared = held.claims.declared_types_shared();
        Moment {
            held,
            declared,
            at,
            stated: None,
            unsettled: false,
            index: Default::default(),
            words: OnceLock::new(),
        }
    }
}

impl Moment {
    pub fn view(&self) -> FamilyView<'_> {
        self.held.view()
    }

    pub fn declared(&self) -> &[DeclaredType] {
        &self.declared
    }

    /// Every thing of a kind that was not folded into another, archived ones too.
    pub fn all_of(&self, kind: EntityKind) -> Vec<Thing<'_>> {
        let mut all = self.things(self.objects.keys().cloned());
        all.retain(|thing| thing.is(kind) && thing.row.merged_into.is_none());
        all
    }

    /// **The thing a name answers to**: the handle it wears or wore, or its number under a
    /// collection. A thing folded into another comes back as its own row, naming the survivor.
    pub fn thing(&self, name: &EntityId) -> Result<Thing<'_>, MemoryError> {
        self.found(name)?.ok_or_else(|| self.recall_miss(name))
    }

    /// [`Moment::thing`], or `None` for a name nothing answers to.
    pub fn found(&self, name: &EntityId) -> Result<Option<Thing<'_>>, MemoryError> {
        let object = self
            .wearer_of(name.as_str())
            .or_else(|| self.member_numbered(name));
        let found = object.and_then(|object| self.standing(object));
        found.iter().try_for_each(Thing::sound)?;
        Ok(found)
    }

    /// Every thing there is, by handle, archived and folded ones too.
    pub fn rows(&self) -> Result<Vec<Entity>, MemoryError> {
        Reads::list_entities_from(self, None)
    }

    /// **What a question finds in the words of the memory**, the best first, and how much of it
    /// there is.
    pub fn search(&self, query: &SearchQuery) -> Result<RankedPage, MemoryError> {
        self.index.at(self.view()).0.page(self.view(), query)
    }

    /// Things that say something alike and are not joined to this one yet.
    pub fn related(&self, subject: &EntityId) -> Result<Vec<Entity>, MemoryError> {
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

    /// The operator's own status words and settings, empty when nobody wrote any. Read when a
    /// question needs them, so damage to that record refuses those questions and no other, and
    /// says what it refuses.
    pub fn instance(&self) -> Result<&BTreeMap<String, String>, MemoryError> {
        if self.words.get().is_none() {
            let record = self.found(&EntityId(memory::INSTANCE_RECORD.into()));
            let record = record.map_err(|damage| match damage {
                MemoryError::StoredDamage { what, things } => MemoryError::StoredDamage {
                    what: format!(
                        "{what}. The operator's own words for a status are on {}, so what is ready, \
                         due or finished is not told until it is repaired",
                        memory::INSTANCE_RECORD
                    ),
                    things,
                },
                damage => damage,
            })?;
            let words = record.map(|record| record.fields()).transpose()?;
            let _ = self.words.set(words.unwrap_or_default());
        }
        Ok(self.words.get().expect("set above"))
    }

    /// The zone the operator's days are told in, UTC when their record names none or cannot
    /// be read.
    pub fn frame(&self) -> TimeZone {
        self.instance()
            .map_or(TimeZone::UTC, memory::instance::frame_of_fields)
    }

    /// The thing an object is, damaged or not. `None` for one with no handle of a known kind.
    fn standing(&self, object: &ObjectId) -> Option<Thing<'_>> {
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

    fn things<'m>(&'m self, objects: impl IntoIterator<Item = ObjectId>) -> Vec<Thing<'m>> {
        let mut things: Vec<_> = objects
            .into_iter()
            .filter_map(|object| self.standing(&object))
            .collect();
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

    /// Whether a read of this thing is refused, because a merge damaged it.
    pub fn sound(&self) -> Result<(), MemoryError> {
        served_object(self.now, &self.object, &self.row.id)
    }

    /// **What the thing holds, as a reader is served it.** Who needs it is worked out here. A
    /// holder no live run stands behind is left out: a role's, or a bot's `working_on`.
    pub fn fields(&self) -> Result<BTreeMap<String, String>, MemoryError> {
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
        Ok(fields)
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
    pub fn claims(&self) -> Result<Vec<Fact>, MemoryError> {
        rendered_facts(self.now, self.now.facts_homed_on(&self.object))
    }

    /// What the thing that holds this one's records holds: its settings say how those
    /// records read.
    pub fn survivor_fields(&self) -> Result<BTreeMap<String, String>, MemoryError> {
        let holder = self.now.survivor(&self.object);
        let holder = self.now.standing(holder);
        holder.map_or_else(|| self.fields(), |holder| holder.fields())
    }

    /// The claims of the thing that holds this one's records now: of the thing itself, unless
    /// it was folded into another.
    pub fn survivor_claims(&self) -> Result<Vec<Fact>, MemoryError> {
        let holder = self.now.survivor(&self.object);
        rendered_facts(self.now, self.now.facts_homed_on(holder))
    }

    /// How many times one of its claims was written.
    pub fn times_written(&self, claim: &Fact) -> Result<usize, MemoryError> {
        Ok(self
            .now
            .claim_history(&record_in(self.now, &claim.address())?)
            .len())
    }

    /// Every write of one key of the thing, oldest first. Those of a thing folded into another
    /// went with it.
    pub fn key_writes(&self, key: &str) -> Result<Vec<FieldWrite>, MemoryError> {
        key_writes_in(self.now, self.now.survivor(&self.object), key)
    }

    /// Every version of the thing's own row, oldest first, those of a thing folded into it too.
    pub fn versions(&self) -> Vec<EntityVersion> {
        versions_in(self.now, &self.object)
    }

    /// The claim behind each value the thing holds. A value nobody is served has none.
    pub fn backing(&self) -> Result<BTreeMap<String, FieldBacking>, MemoryError> {
        let holds = self.fields()?;
        let mut backing = Reads::backing_from(self.now, &self.row.id)?;
        backing.retain(|key, _| holds.contains_key(key));
        Ok(backing)
    }

    /// Every claim anywhere that points at the thing. The thing of one that cannot be read goes
    /// to `damaged`.
    pub fn pointing(&self, damaged: &mut Damaged) -> Vec<Fact> {
        readable_facts(self.now, self.now.referring(&self.row.id), damaged)
    }

    /// The page of the thing, with the build's own half in front. A thing folded into another
    /// keeps the page that was written on it.
    pub fn prose(&self) -> Result<String, MemoryError> {
        let body = self
            .now
            .objects
            .get(&self.object)
            .and_then(|body| body.metadata.get("prose"));
        let page = self
            .now
            .layered_prose(&self.object, body.map_or("", String::as_str));
        Ok(mention::rendered(&self.now.kind_set(), &page, &**self.now))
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
        let mut children = self.now.things(self.now.children_filed_under(&self.object));
        children.retain(|child| child.is(kind));
        children
    }

    /// **The decision that took this one's place**: a decision that holds it under `replaces`,
    /// one that stands before one that was archived, then the first by handle.
    pub fn replacer(&self) -> Option<Thing<'m>> {
        let naming = self
            .now
            .links_into_key(&self.object, &KeyId("replaces".into()));
        let mut naming = self.now.things(naming);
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
            let held = decision.fields().unwrap_or_default();
            decision_order(number.as_deref(), &held, "").0
        });
        decisions
    }

    /// The number the next member of a numbered collection takes.
    pub fn next_number(&self) -> Option<u64> {
        self.now.numbers_by(&self.object)?;
        let scope =
            super::reads_handle::numbered_scope_in(self.now, &self.row.id, &self.now.listing());
        scope
            .ok()?
            .map(|scope| memory::numbered::Numbering::from(&scope).next_number)
    }
}
