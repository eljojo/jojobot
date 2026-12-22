//! **A container can number what it holds.** A thing whose fields carry
//! `numbers_by` names the key its members are numbered by: every descendant of
//! it, however deep, that carries that key holds a positive whole number, and
//! no two hold the same one. Archived members keep theirs, and a number a
//! retraction took back is remembered as issued, so a number is never reused.
//!
//! Nothing here knows what is being numbered. The engine reads a key a caller
//! named and a handle that ends in a number; it holds no word for rules,
//! episodes or issues.
//!
//! **The rules are pure and take what the store read.** A store reads the
//! entities and the folded fields of the things in question inside the
//! transaction that makes the write, hands them here, and refuses on the
//! answer, so the check and the write commit together. The fake does the same
//! over its own rows.

use std::collections::{BTreeMap, BTreeSet};

use super::guard::{EntityMatch, MatchReason};
use super::{Entity, EntityId, FormerHandle, MemoryError};

/// The key a collection carries to say what its members are numbered by.
pub const NUMBERS_BY: &str = "numbers_by";

/// **A positive whole number in its one spelling**: digits only, no sign, no
/// leading zero. Two spellings of one number would let `07` and `7` both be
/// held. **The largest number a machine holds is no number**: the next number is
/// the largest held plus one, so a member holding it would leave no next, and
/// nothing can hold what the arithmetic cannot step past.
pub fn whole_number(raw: &str) -> Option<u64> {
    let raw = raw.trim();
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if raw.len() > 1 && raw.starts_with('0') {
        return None;
    }
    raw.parse::<u64>().ok().filter(|n| *n > 0 && *n < u64::MAX)
}

/// **Resolve a handle through the names a store keeps**, [`resolve_handle`]'s
/// one body: a direct match wins, then the handle's own rename history and the
/// handles the held numbers make.
pub(super) fn resolve_through<'a>(
    id: &EntityId,
    known: &'a [Entity],
    former: &[FormerHandle],
) -> Option<&'a Entity> {
    resolve_walk(id, &|id| match known.iter().find(|e| &e.id == id) {
        Some(direct) => Some(direct),
        None => {
            let held = former.iter().find(|f| &f.former == id)?;
            known.iter().find(|e| e.badge.as_ref() == Some(&held.badge))
        }
    })
}

/// **A chain of numbers read through every collection it passes**, over a store's
/// own one-step lookup `flat` (a direct name, then a former handle or a held
/// number): `outer/2/5` is member 5 of the collection that member 2 of `outer`
/// is, so the prefix is resolved first and the number is read in its scope, the
/// way `recall` reads a subject. **The prefix is resolved by the same walk**, so
/// a collection that was renamed answers to its old handle and a number through
/// it still finds the member; a prefix that names nothing, or a handle that holds
/// no number, ends the walk. A store that keeps its names another way passes
/// its own `flat` and gets the same policy.
pub fn resolve_walk<'a>(
    id: &EntityId,
    flat: &dyn Fn(&EntityId) -> Option<&'a Entity>,
) -> Option<&'a Entity> {
    if let Some(found) = flat(id) {
        return Some(found);
    }
    let (outer, number) = numbered_handle(id)?;
    let inner = resolve_walk(&outer, flat)?;
    flat(&EntityId(format!("{}/{number}", inner.id)))
}

/// **`<collection>/<N>` taken apart**: the handle of the collection and the
/// number. `None` for a handle that does not end in a slash and a whole number,
/// so every ordinary handle passes through untouched.
pub fn numbered_handle(id: &EntityId) -> Option<(EntityId, u64)> {
    let (collection, number) = id.as_str().rsplit_once('/')?;
    if number.trim() != number || !collection.contains(':') {
        return None;
    }
    Some((EntityId(collection.to_string()), whole_number(number)?))
}

/// One descendant of a collection and what it holds under the collection's key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    /// The member's handle.
    pub handle: EntityId,
    /// The value it holds under the key, as written; `None` when it holds none.
    pub value: Option<String>,
    /// **The numbers its claims held that a retraction took back**, issued by
    /// this collection: see [`Retired`]. They stay with the member, so a member
    /// that leaves takes its record out of the collection, which the guard refuses.
    pub retired: BTreeSet<u64>,
}

/// **A numbered collection as a write sees it**: the collection, the key, and
/// every descendant, archived ones included.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Numbered {
    /// The collection's handle.
    pub collection: EntityId,
    /// The key its members are numbered by.
    pub key: String,
    /// Every descendant of the collection.
    pub members: Vec<Member>,
}

/// **A number a retracted claim held, and the moment of that claim's newest
/// write** (`None` when the store stamped none).
pub type TakenBack = (u64, Option<jiff::Timestamp>);

/// **What a store reads beside the fields to know which numbers a collection
/// issued**: the numbers the claims of each thing held that are no longer current,
/// by key, and for each thing that numbers its members the moment it began
/// numbering by its current key (`None` when unknown). They are separate from a
/// member's held number, so the general fold of a thing's fields is unchanged.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Retired {
    /// Per thing, per key: the numbers its taken-back claims held.
    pub taken_back: BTreeMap<EntityId, BTreeMap<String, Vec<TakenBack>>>,
    /// Per collection: when it began numbering by the key it numbers by now.
    pub founded: BTreeMap<EntityId, Option<jiff::Timestamp>>,
    /// Per member: when it began to sit in the collection it sits in now, when a
    /// store has worked that out. Absent means the versions below decide.
    pub joined: BTreeMap<EntityId, Option<jiff::Timestamp>>,
    /// Per thing: the parent each write of its own row left, oldest first, for
    /// the things on the way from a member with taken-back numbers to the root.
    pub versions: BTreeMap<EntityId, Vec<ParentVersion>>,
    /// Per survivor: the things folded into it. A claim it serves from one of them
    /// was written while that thing was a member, so the survivor's own joining
    /// does not decide it.
    pub folded: BTreeMap<EntityId, Vec<EntityId>>,
}

/// **One write of a thing's own row seen as the parent it left and when it was
/// written**: `None` for a write that kept no snapshot, whose parent is not known.
pub type ParentVersion = Option<(Option<EntityId>, Option<jiff::Timestamp>)>;

/// **When a thing began to have the parent it has now**: the moment of the first
/// write of the unbroken run of writes that left that parent. `None` when that
/// moment is not known, which keeps every number (see [`issued_here`]).
pub fn parent_run_start(versions: &[ParentVersion]) -> Option<jiff::Timestamp> {
    let Some(Some((current, _))) = versions.last() else {
        return None;
    };
    let mut start = None;
    for version in versions.iter().rev() {
        match version {
            Some((parent, at)) if parent == current => start = Some(*at),
            Some(_) => break,
            None => return None,
        }
    }
    start.flatten()
}

/// **The parent a thing's newest write left**, which is how a thing a merge folded
/// away is followed up to the collection: the listing no longer holds its row.
pub fn last_parent(versions: &[ParentVersion]) -> Option<EntityId> {
    versions.last()?.as_ref()?.0.clone()
}

/// **When a member began to sit under the collection it sits under now**: the
/// latest of the moments every thing on the way up began to have its parent. A
/// move of a thing above it into the collection is its joining too.
pub fn joined_at(
    member: &EntityId,
    collection: &EntityId,
    parent_of: impl Fn(&EntityId) -> Option<EntityId>,
    versions_of: impl Fn(&EntityId) -> Vec<ParentVersion>,
) -> Option<jiff::Timestamp> {
    let mut at = member.clone();
    let mut since: Option<jiff::Timestamp> = None;
    let mut seen: BTreeSet<EntityId> = BTreeSet::new();
    while &at != collection {
        if !seen.insert(at.clone()) {
            return None;
        }
        let run = parent_run_start(&versions_of(&at))?;
        since = Some(since.map_or(run, |held| held.max(run)));
        at = parent_of(&at)?;
    }
    since
}

/// **The whole numbers that the claims of one key held, among claims that are no
/// longer current.** `writes` is oldest first, each as the claim that carried it,
/// what it put there, whether that claim is current and the moment of the write.
/// Only the newest write of a claim counts: an earlier wording the claim was
/// edited away from never held the claim's number.
pub fn retired_numbers<'a>(
    writes: impl IntoIterator<Item = (String, Option<&'a str>, bool, Option<jiff::Timestamp>)>,
) -> Vec<TakenBack> {
    let mut newest: BTreeMap<String, (Option<&'a str>, bool, Option<jiff::Timestamp>)> =
        BTreeMap::new();
    for (claim, value, current, at) in writes {
        newest.insert(claim, (value, current, at));
    }
    newest
        .into_values()
        .filter(|(_, current, _)| !current)
        .filter_map(|(value, _, at)| Some((whole_number(value?)?, at)))
        .collect()
}

/// **When a collection began numbering by the key it numbers by now**: the moment
/// of the first write of the unbroken run of writes that holds that key. `writes`
/// is every write of `numbers_by` on the thing, oldest first, as the value, whether
/// its claim is current and its moment. `None` when the run has no stamped start,
/// which reads as "unknown" and keeps every number.
pub fn founded_at<'a>(
    writes: impl IntoIterator<Item = (Option<&'a str>, bool, Option<jiff::Timestamp>)>,
) -> Option<jiff::Timestamp> {
    let mut run: Option<(String, Option<jiff::Timestamp>)> = None;
    for (value, current, at) in writes {
        if !current {
            continue;
        }
        match value.map(str::trim) {
            None | Some("") => run = None,
            Some(held) => {
                if run.as_ref().is_none_or(|(key, _)| key != held) {
                    run = Some((held.to_string(), at));
                }
            }
        }
    }
    run?.1
}

impl Numbered {
    /// The numbers held, those that are whole numbers.
    fn held(&self) -> impl Iterator<Item = u64> + '_ {
        self.members
            .iter()
            .filter_map(|m| m.value.as_deref().and_then(whole_number))
    }

    /// **The largest number issued, held or taken back, plus one.** There is no
    /// allocator: this is a read, and a race for it is caught by the guard. A
    /// number is below the largest a machine holds ([`whole_number`]), so the
    /// step cannot overflow.
    pub fn next(&self) -> u64 {
        self.held().chain(self.retired_all()).max().unwrap_or(0) + 1
    }

    /// **Every number the collection issued that a retraction took back**, from
    /// the members that are still in it.
    pub fn retired_all(&self) -> BTreeSet<u64> {
        self.members
            .iter()
            .flat_map(|m| m.retired.iter().copied())
            .collect()
    }

    /// The member holding `number`, if one does.
    pub fn holder_of(&self, number: u64) -> Option<&Member> {
        self.members
            .iter()
            .find(|m| m.value.as_deref().and_then(whole_number) == Some(number))
    }

    /// The handle a member holding `number` answers to through this collection.
    pub fn handle_for(&self, number: u64) -> EntityId {
        EntityId(format!("{}/{number}", self.collection))
    }

    /// **The handles of the members that hold a number**, in number order, as
    /// `<collection>/<N>` — what a miss offers instead of a guess.
    pub fn handles(&self) -> Vec<EntityId> {
        let mut numbers: Vec<u64> = self.held().collect();
        numbers.sort_unstable();
        numbers.dedup();
        numbers.into_iter().map(|n| self.handle_for(n)).collect()
    }
}

/// **Every descendant of `root`, however deep**, by the parent pointers. Merged
/// things are not members: a merge appends an event and moves no row, and the
/// survivor serves what the folded thing held, so the folded thing's own number
/// is held by the survivor or by nobody ([`refuses_numbering`] asks which). A
/// cycle in the pointers ends the walk rather than looping.
pub fn descendants<'a>(root: &EntityId, entities: &'a [Entity]) -> Vec<&'a Entity> {
    below(root, entities, false)
}

fn below<'a>(root: &EntityId, entities: &'a [Entity], folded_too: bool) -> Vec<&'a Entity> {
    let mut found: Vec<&Entity> = Vec::new();
    let mut seen: BTreeSet<&EntityId> = BTreeSet::from([root]);
    let mut frontier: Vec<&EntityId> = vec![root];
    while let Some(parent) = frontier.pop() {
        for entity in entities.iter().filter(|e| {
            e.parent.as_ref() == Some(parent) && (folded_too || e.merged_into.is_none())
        }) {
            if seen.insert(&entity.id) {
                found.push(entity);
                frontier.push(&entity.id);
            }
        }
    }
    found.sort_by(|a, b| a.id.cmp(&b.id));
    found
}

/// **The numbered collection a thing is, if it is one**: the key it carries and
/// every descendant with what it holds under that key.
pub fn collection_of(
    collection: &EntityId,
    entities: &[Entity],
    fields: &BTreeMap<EntityId, BTreeMap<String, String>>,
    retired: &Retired,
) -> Option<Numbered> {
    let key = fields.get(collection)?.get(NUMBERS_BY)?.trim().to_string();
    if key.is_empty() {
        return None;
    }
    Some(numbered_by(collection, &key, entities, fields, retired))
}

/// **A thing read as a collection numbering by `key`**, whether or not it
/// carries `numbers_by` yet: every descendant with what it holds under the key.
/// A write that would make the thing a collection is judged on this.
pub fn numbered_by(
    collection: &EntityId,
    key: &str,
    entities: &[Entity],
    fields: &BTreeMap<EntityId, BTreeMap<String, String>>,
    retired: &Retired,
) -> Numbered {
    let founded = retired.founded.get(collection).copied().flatten();
    Numbered {
        collection: collection.clone(),
        key: key.to_string(),
        members: descendants(collection, entities)
            .into_iter()
            .map(|e| {
                let joined = match retired.joined.get(&e.id) {
                    Some(held) => *held,
                    None => {
                        let parent_of = |node: &EntityId| {
                            entities
                                .iter()
                                .find(|x| &x.id == node)
                                .and_then(|x| x.parent.clone())
                                .or_else(|| last_parent(retired.versions.get(node)?))
                        };
                        let versions_of = |node: &EntityId| {
                            retired.versions.get(node).cloned().unwrap_or_default()
                        };
                        // **A claim the member serves from a thing folded into it was
                        // written while that thing was a member**: the earliest of
                        // their joinings stands, and one not known keeps every number.
                        let mut since = joined_at(&e.id, collection, parent_of, versions_of);
                        for folded in retired.folded.get(&e.id).into_iter().flatten() {
                            let other = joined_at(folded, collection, parent_of, versions_of);
                            since = since.zip(other).map(|(own, other)| own.min(other));
                        }
                        since
                    }
                };
                Member {
                    handle: e.id.clone(),
                    value: fields.get(&e.id).and_then(|f| f.get(key)).cloned(),
                    retired: issued_here(retired, &e.id, key, founded.max(joined)),
                }
            })
            .collect(),
    }
}

/// **The numbers a thing's taken-back claims held under `key` that the collection
/// issued**: those written when it already numbered by the key and the thing
/// already sat in it. `since` is the later of those two moments. A claim written
/// before it is left out; a claim with no stamp, or a `since` that is not known,
/// keeps the number.
pub fn issued_here(
    retired: &Retired,
    thing: &EntityId,
    key: &str,
    since: Option<jiff::Timestamp>,
) -> BTreeSet<u64> {
    retired
        .taken_back
        .get(thing)
        .and_then(|keys| keys.get(key))
        .into_iter()
        .flatten()
        .filter(|(_, at)| match (since, at) {
            (Some(start), Some(at)) => *at >= start,
            _ => true,
        })
        .map(|(number, _)| *number)
        .collect()
}

/// **What a write does to the key a thing numbers by.**
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyChange {
    /// The thing numbers by this key after the write, and did not before: it
    /// becomes a collection, or numbers by another key.
    By(String),
    /// The thing numbered before the write and numbers nothing after it.
    Off,
}

/// **The change a write makes to the key a thing numbers by, when it makes
/// one**: the `numbers_by` the thing holds after the write, against the one it
/// holds now. A write that sends the key it already has changes nothing, and a
/// write on a thing that never numbered and still does not changes nothing.
pub fn numbering_change(
    now: Option<&BTreeMap<String, String>>,
    after: &BTreeMap<String, String>,
) -> Option<KeyChange> {
    let key = |fields: &BTreeMap<String, String>| {
        fields
            .get(NUMBERS_BY)
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    };
    let held = now.and_then(key);
    let wanted = key(after);
    match (held, wanted) {
        (Some(held), Some(wanted)) if held == wanted => None,
        (_, Some(wanted)) => Some(KeyChange::By(wanted)),
        (Some(_), None) => Some(KeyChange::Off),
        (None, None) => None,
    }
}

/// **Every numbered collection a thing sits under**, nearest first: the
/// ancestors that carry `numbers_by`, each with its members. The thing itself
/// is not its own collection.
pub fn scopes_of(
    subject: &EntityId,
    entities: &[Entity],
    fields: &BTreeMap<EntityId, BTreeMap<String, String>>,
    retired: &Retired,
) -> Vec<Numbered> {
    let mut scopes = Vec::new();
    let mut seen: BTreeSet<EntityId> = BTreeSet::from([subject.clone()]);
    let mut at = entities
        .iter()
        .find(|e| &e.id == subject)
        .and_then(|e| e.parent.clone());
    while let Some(ancestor) = at {
        if !seen.insert(ancestor.clone()) {
            break;
        }
        if let Some(scope) = collection_of(&ancestor, entities, fields, retired) {
            scopes.push(scope);
        }
        at = entities
            .iter()
            .find(|e| e.id == ancestor)
            .and_then(|e| e.parent.clone());
    }
    scopes
}

/// **One change a write makes to the members of a numbered collection.**
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Edit {
    /// The thing holds `value` under the collection's key after the write. A
    /// thing that is not a member yet becomes one.
    Set {
        handle: EntityId,
        value: Option<String>,
    },
    /// The thing is not a member after the write.
    Leave(EntityId),
}

/// **What a write does to the things it touches**, in terms of what each holds
/// once the write has landed. Every write path that changes what a collection or
/// a member holds describes itself this way and asks [`Reach::refuses`]: one
/// question, however the number came to change.
#[derive(Debug, Clone, Default)]
pub struct Change {
    /// The things the write leaves where they are, holding these fields as
    /// served.
    pub holds: Vec<(EntityId, BTreeMap<String, String>)>,
    /// The things the write stops being members of anything: a merged-away
    /// thing, whose number is held on only if the survivor now serves it.
    pub leaves: Vec<EntityId>,
    /// The things the write moves to another parent, with what each holds: the
    /// collections they sit in change with them. A reparent moves the thing and
    /// everything under it; a merge moves what was under the duplicate to the
    /// survivor.
    pub moved: Vec<(EntityId, BTreeMap<String, String>)>,
    /// The keys the write set to an empty or blank value, per thing. The fold
    /// reads such a value as unset, so `holds` no longer carries it; a number a
    /// member was given blank is a bad number, not an absent one.
    pub blank: Vec<(EntityId, BTreeSet<String>)>,
}

impl Change {
    /// **What a capture of this record changes**: see [`Change::of_capture`].
    pub fn capture(
        subject: &EntityId,
        after: &BTreeMap<String, String>,
        stored: &super::Fact,
    ) -> Change {
        Change::of_capture(subject, after, &stored.fields)
    }

    /// **What a capture changes**: the subject as it will stand, and the keys the
    /// record set blank, which the fold reads as unset and `holds` no longer
    /// carries.
    pub fn of_capture(
        subject: &EntityId,
        after: &BTreeMap<String, String>,
        written: &BTreeMap<String, String>,
    ) -> Change {
        let blank = written
            .iter()
            .filter(|(_, value)| !super::types::holds_a_value(value))
            .map(|(key, _)| key.clone())
            .collect();
        Change {
            holds: vec![(subject.clone(), after.clone())],
            blank: vec![(subject.clone(), blank)],
            ..Default::default()
        }
    }

    /// **The things whose own `numbers_by` this change judges.** A merge reads
    /// its survivor through the fold and is judged by its own path, so a change
    /// that releases a thing founds nothing.
    pub fn founds(&self) -> impl Iterator<Item = (&EntityId, &BTreeMap<String, String>)> {
        self.holds
            .iter()
            .filter(|_| self.leaves.is_empty())
            .map(|(handle, fields)| (handle, fields))
    }

    /// Every thing the change names.
    pub fn touched(&self) -> impl Iterator<Item = &EntityId> {
        self.holds
            .iter()
            .chain(self.moved.iter())
            .map(|(handle, _)| handle)
            .chain(self.leaves.iter())
    }
}

/// **The collections a write touches, as they stand before it**, and the ones a
/// moved thing joins. Read by the store inside the transaction of the write (or
/// by the fake over its rows), then asked once.
#[derive(Debug, Clone, Default)]
pub struct Reach {
    /// Every numbered collection above a touched thing, and above the new parent.
    pub scopes: Vec<Numbered>,
    /// The collections at or above the new parent of a thing that moves.
    pub chain: BTreeSet<EntityId>,
    /// The things the write makes a collection, or numbers by another key.
    pub founded: Vec<Founding>,
}

/// **A thing the write makes a collection**, moves to another key or stops
/// numbering.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Founding {
    /// The collection as it numbers now, when it numbers already.
    pub old: Option<Numbered>,
    /// The collection as the write would have it: the thing, the new key and
    /// what every descendant holds under that key. `None` when the write takes
    /// the key off.
    pub new: Option<Numbered>,
}

impl Founding {
    /// **Refuse a collection whose members already break its promise.** Asked
    /// in this order: a key change, or the key taken off, frees every number
    /// held under the old key; then the members are asked for one whole number
    /// each and no number twice. A member that holds nothing under the key is
    /// welcome. **Which member a refusal names does not depend on the order a
    /// store walks them in**: the lowest handle.
    fn refuses(&self) -> Option<MemoryError> {
        if let Some(old) = &self.old
            && let Some((member, number)) = old
                .members
                .iter()
                .filter_map(|m| Some((m, whole_number(m.value.as_deref()?)?)))
                .min_by(|a, b| a.0.handle.cmp(&b.0.handle))
        {
            return Some(MemoryError::NumberFreed {
                collection: old.collection.to_string(),
                key: old.key.clone(),
                number,
                holder: member.handle.to_string(),
                taken_back: false,
            });
        }
        let new = self.new.as_ref()?;
        let held = |m: &Member| m.value.as_deref().and_then(whole_number);
        let mut unfit: Vec<String> = Vec::new();
        for member in &new.members {
            let Some(raw) = member.value.as_deref() else {
                continue;
            };
            let twice = held(member).is_some_and(|number| {
                new.members
                    .iter()
                    .any(|other| other.handle != member.handle && held(other) == Some(number))
            });
            if held(member).is_none() || twice {
                unfit.push(format!("{} ({raw})", member.handle));
            }
        }
        if unfit.is_empty() {
            return None;
        }
        unfit.sort();
        Some(MemoryError::MembersBreakNumbering {
            collection: new.collection.to_string(),
            key: new.key.clone(),
            members: unfit,
        })
    }
}

impl Numbered {
    /// **The edits a change makes to this collection.** `joins` says whether the
    /// things that move end up inside it.
    fn edits_for(&self, change: &Change, joins: bool) -> Vec<Edit> {
        let is_member = |h: &EntityId| self.members.iter().any(|m| &m.handle == h);
        let mut edits = Vec::new();
        for handle in &change.leaves {
            if is_member(handle) {
                edits.push(Edit::Leave(handle.clone()));
            }
        }
        for (handle, fields) in &change.holds {
            if is_member(handle) {
                let blank = change
                    .blank
                    .iter()
                    .any(|(h, keys)| h == handle && keys.contains(&self.key));
                edits.push(Edit::Set {
                    handle: handle.clone(),
                    value: fields
                        .get(&self.key)
                        .cloned()
                        .or_else(|| blank.then(String::new)),
                });
            }
        }
        for (handle, fields) in &change.moved {
            if joins {
                edits.push(Edit::Set {
                    handle: handle.clone(),
                    value: fields.get(&self.key).cloned(),
                });
            } else if is_member(handle) {
                edits.push(Edit::Leave(handle.clone()));
            }
        }
        edits
    }
}

impl Reach {
    /// **The survivor's scope, when `folded` is a collection the change folds into a
    /// survivor that numbers by the same key.** The survivor is the thing the change
    /// holds, so an ancestor that numbers by the same key is not mistaken for it.
    fn survivor_of<'a>(&'a self, folded: &Numbered, change: &Change) -> Option<&'a Numbered> {
        if !change.leaves.contains(&folded.collection) {
            return None;
        }
        self.scopes.iter().find(|scope| {
            scope.key == folded.key
                && change
                    .holds
                    .iter()
                    .any(|(held, _)| held == &scope.collection)
        })
    }

    /// **Refuse a write that would leave a member with a bad number or another
    /// member's, or leave a number nobody holds.** There is no override (rule
    /// 472).
    pub fn refuses(&self, change: &Change) -> Option<MemoryError> {
        // A collection inside the moved subtree moves with its members and
        // changes nothing for them.
        let moved: BTreeSet<&EntityId> = change.moved.iter().map(|(h, _)| h).collect();
        for founding in &self.founded {
            if let Some(refusal) = founding.refuses() {
                return Some(refusal);
            }
        }
        for scope in &self.scopes {
            if moved.contains(&scope.collection) {
                continue;
            }
            // **A collection a merge folds is judged as the survivor's** when the
            // survivor numbers by the same key: its members keep their numbers there,
            // which the survivor's own scope judges as it judges any member that moves
            // in. What is left to ask is the numbers the folded collection took back,
            // which no member of it holds.
            if let Some(survivor) = self.survivor_of(scope, change) {
                if let Some(refusal) = refuses_issued_by_both(scope, survivor) {
                    return Some(refusal);
                }
                continue;
            }
            let edits = scope.edits_for(change, self.chain.contains(&scope.collection));
            if let Some(refusal) = refuses_numbering(scope, &edits) {
                return Some(refusal);
            }
        }
        None
    }
}

/// **Refuse a merge of two collections that issued one number**: a number the
/// folded collection took back that the survivor holds or took back too. The
/// lowest number is named, so the answer does not depend on a walk's order.
fn refuses_issued_by_both(folded: &Numbered, survivor: &Numbered) -> Option<MemoryError> {
    let taken_back = survivor.retired_all();
    folded.retired_all().into_iter().find_map(|number| {
        if let Some(holder) = survivor.holder_of(number) {
            return Some(MemoryError::NumberTaken {
                collection: survivor.collection.to_string(),
                key: survivor.key.clone(),
                number,
                holder: holder.handle.to_string(),
                next: survivor.next(),
            });
        }
        taken_back
            .contains(&number)
            .then(|| MemoryError::NumberRetired {
                collection: survivor.collection.to_string(),
                key: survivor.key.clone(),
                number,
                next: survivor.next(),
            })
    })
}

/// **Refuse the edits that would leave one collection with a bad number, with
/// two holders of a number, or with a number nobody holds.**
///
/// Asked in this order: a value that is no number; a number two members hold
/// after the write, naming the one the write did not touch; a number held before
/// and held by nobody after. The last is how a number keeps naming one member
/// for ever: **a member keeps the number it holds**, so a member that left the
/// collection, was merged into a thing outside it, had the key taken off or was
/// given a different number frees a number, and `next` could hand it to a
/// different member. A write that sends the number the member already holds
/// changes nothing and lands. A member that holds no number may be given one.
/// **A retraction never asks this**: it says the record should never have been
/// written, so a number given by mistake can always be taken back. **What it
/// takes back is the claim and not the issue**: the collection remembers the
/// number as issued ([`Numbered::retired_all`]), and a later write that asks a member
/// to take it is refused. "Never reused" holds for a member that is retired,
/// which is archived and keeps its number, and for a number a retraction took
/// from a claim.
pub fn refuses_numbering(before: &Numbered, edits: &[Edit]) -> Option<MemoryError> {
    let mut after = before.members.clone();
    let mut touched: BTreeSet<&EntityId> = BTreeSet::new();
    for edit in edits {
        match edit {
            Edit::Leave(handle) => after.retain(|m| &m.handle != handle),
            Edit::Set { handle, value } => {
                touched.insert(handle);
                match after.iter_mut().find(|m| &m.handle == handle) {
                    Some(member) => member.value = value.clone(),
                    None => after.push(Member {
                        handle: handle.clone(),
                        value: value.clone(),
                        retired: BTreeSet::new(),
                    }),
                }
            }
        }
    }
    let held_before = |handle: &EntityId| {
        before
            .members
            .iter()
            .find(|m| &m.handle == handle)
            .and_then(|m| m.value.as_deref())
    };
    // A value that is no number, in a member the write set to it. A member that
    // already held it, and is only being read through a merge, is not refused for
    // what it held before.
    for edit in edits {
        if let Edit::Set {
            handle,
            value: Some(raw),
        } = edit
            && whole_number(raw).is_none()
            && held_before(handle) != Some(raw.as_str())
        {
            return Some(MemoryError::NotANumber {
                collection: before.collection.to_string(),
                key: before.key.clone(),
                value: raw.clone(),
            });
        }
    }
    let now = Numbered {
        collection: before.collection.clone(),
        key: before.key.clone(),
        members: after,
    };
    for handle in &touched {
        let Some(number) = now
            .members
            .iter()
            .find(|m| &m.handle == *handle)
            .and_then(|m| m.value.as_deref())
            .and_then(whole_number)
        else {
            continue;
        };
        let rivals: Vec<&Member> = now
            .members
            .iter()
            .filter(|m| {
                &m.handle != *handle && m.value.as_deref().and_then(whole_number) == Some(number)
            })
            .collect();
        if let Some(holder) = rivals
            .iter()
            .find(|m| !touched.contains(&m.handle))
            .or(rivals.first())
        {
            return Some(MemoryError::NumberTaken {
                collection: before.collection.to_string(),
                key: before.key.clone(),
                number,
                holder: holder.handle.to_string(),
                next: now.next(),
            });
        }
    }
    // **A number issued and taken back is issued no more.** A member that takes
    // a number it did not hold, which a retraction took from a claim, is refused.
    for handle in &touched {
        let Some(number) = now
            .members
            .iter()
            .find(|m| &m.handle == *handle)
            .and_then(|m| m.value.as_deref())
            .and_then(whole_number)
        else {
            continue;
        };
        let held_already = before
            .members
            .iter()
            .find(|m| &m.handle == *handle)
            .and_then(|m| m.value.as_deref())
            .and_then(whole_number)
            == Some(number);
        if before.retired_all().contains(&number) && !held_already {
            return Some(MemoryError::NumberRetired {
                collection: before.collection.to_string(),
                key: before.key.clone(),
                number,
                next: now.next(),
            });
        }
    }
    for member in &before.members {
        let Some(number) = member.value.as_deref().and_then(whole_number) else {
            continue;
        };
        if now.holder_of(number).is_some() {
            continue;
        }
        return Some(MemoryError::NumberFreed {
            collection: before.collection.to_string(),
            key: before.key.clone(),
            number,
            holder: member.handle.to_string(),
            taken_back: false,
        });
    }
    // **A member that leaves takes the record of the numbers its claims held out
    // of the collection**, so a number the collection issued could be issued
    // again. A merge into a member that stays serves that record, and so lets it
    // go; any other way out is refused, and archiving keeps the member.
    let kept = edits.iter().any(|edit| {
        matches!(edit, Edit::Set { handle, .. }
            if before.members.iter().any(|m| &m.handle == handle))
    });
    if !kept {
        let still = now.retired_all();
        for edit in edits {
            let Edit::Leave(handle) = edit else {
                continue;
            };
            let Some(member) = before.members.iter().find(|m| &m.handle == handle) else {
                continue;
            };
            if let Some(number) = member.retired.iter().find(|n| !still.contains(n)) {
                return Some(MemoryError::NumberFreed {
                    collection: before.collection.to_string(),
                    key: before.key.clone(),
                    number: *number,
                    holder: member.handle.to_string(),
                    taken_back: true,
                });
            }
        }
    }
    None
}

/// **The collections a change touches**, over a roster and what each thing
/// holds: the ones above any thing it holds or releases, and for a move the ones
/// at or above the new parent. The fake reads its rows this way; a store that
/// reads a transaction builds the same [`Reach`] from its own queries.
pub fn reach_of(
    change: &Change,
    under: Option<&EntityId>,
    entities: &[Entity],
    fields: &BTreeMap<EntityId, BTreeMap<String, String>>,
    retired: &Retired,
) -> Reach {
    let mut reach = Reach::default();
    let add = |scope: Numbered, reach: &mut Reach| {
        if !reach
            .scopes
            .iter()
            .any(|s| s.collection == scope.collection)
        {
            reach.scopes.push(scope);
        }
    };
    for handle in change.touched() {
        for scope in scopes_of(handle, entities, fields, retired) {
            add(scope, &mut reach);
        }
    }
    for (handle, after) in change.founds() {
        let new = match numbering_change(fields.get(handle), after) {
            Some(KeyChange::By(key)) => Some(numbered_by(handle, &key, entities, fields, retired)),
            Some(KeyChange::Off) => None,
            None => continue,
        };
        reach.founded.push(Founding {
            old: collection_of(handle, entities, fields, retired),
            new,
        });
    }
    if let Some(parent) = under {
        let mut above = scopes_of(parent, entities, fields, retired);
        if let Some(own) = collection_of(parent, entities, fields, retired) {
            above.insert(0, own);
        }
        for scope in above {
            reach.chain.insert(scope.collection.clone());
            add(scope, &mut reach);
        }
    }
    reach
}

/// **What a collection numbering says of a write that would free a number.** A
/// member that holds `number` is kept in the collection by it; a member that only
/// carries a number a retraction took back is kept by the record of it.
pub fn freed_words(
    collection: &str,
    key: &str,
    number: &u64,
    holder: &str,
    taken_back: &bool,
) -> String {
    if *taken_back {
        format!(
            "'{collection}' numbers its members by '{key}', and this write would take {holder} \
             out, which carries {number}: a number the collection issued, whose claim a \
             retraction took back"
        )
    } else {
        format!(
            "'{collection}' numbers its members by '{key}', and this write would leave {holder} \
             without {number}"
        )
    }
}

/// The day every derived former handle carries. **No rename happened**: the
/// entry exists because a member holds a number, and moves when the number does.
pub const NUMBERED_DAY: jiff::civil::Date = jiff::civil::date(1970, 1, 1);

/// **Every `<collection>/<N>` handle, as a former handle**: each numbered
/// member answers to the handle its number makes, through the same second tier
/// a renamed thing answers to its old name through, so every place that
/// resolves a handle resolves these with no code of its own (rule 498). They
/// are derived on every read and stored nowhere, so a number that moves takes
/// its handle with it, and a pointer, which holds a permanent id, never holds
/// one.
pub fn derived_formers(
    entities: &[Entity],
    fields: &BTreeMap<EntityId, BTreeMap<String, String>>,
) -> Vec<FormerHandle> {
    let mut derived = Vec::new();
    for collection in entities {
        let Some(scope) = collection_of(&collection.id, entities, fields, &Retired::default())
        else {
            continue;
        };
        for handle in scope.handles() {
            let Some((_, number)) = numbered_handle(&handle) else {
                continue;
            };
            let Some(holder) = scope.holder_of(number) else {
                continue;
            };
            let Some(badge) = entities
                .iter()
                .find(|e| e.id == holder.handle)
                .and_then(|e| e.badge.clone())
            else {
                continue;
            };
            derived.push(FormerHandle {
                former: handle,
                badge,
                changed_at: NUMBERED_DAY,
            });
        }
    }
    derived
}

/// **What a miss on `<collection>/<N>` offers**: the numbers the collection
/// holds, as handles, each with the member's name. `None` when the handle is not
/// a numbered one or its collection is not a numbered collection, so the
/// ordinary near-miss screen answers instead.
pub fn nearest_numbers(
    asked: &EntityId,
    entities: &[Entity],
    fields: &BTreeMap<EntityId, BTreeMap<String, String>>,
) -> Option<Vec<EntityMatch>> {
    let (collection, _) = numbered_handle(asked)?;
    let scope = collection_of(&collection, entities, fields, &Retired::default())?;
    Some(
        scope
            .handles()
            .into_iter()
            .filter_map(|handle| {
                let (_, number) = numbered_handle(&handle)?;
                let holder = scope.holder_of(number)?;
                let member = entities.iter().find(|e| e.id == holder.handle)?;
                Some(EntityMatch {
                    handle,
                    kind: member.kind,
                    name: member.name.clone(),
                    source: member.source.clone(),
                    reason: MatchReason::HeldNumber,
                    told_apart_by: None,
                })
            })
            .collect(),
    )
}

/// What a read of a numbered collection adds: the key and the number the next
/// member takes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Numbering {
    /// The key the members are numbered by.
    pub key: String,
    /// The largest number held, archived included, plus one.
    pub next_number: u64,
}

impl From<&Numbered> for Numbering {
    fn from(scope: &Numbered) -> Self {
        Numbering {
            key: scope.key.clone(),
            next_number: scope.next(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::Archived;

    fn handle(raw: &str) -> EntityId {
        EntityId(raw.to_string())
    }

    #[test]
    fn a_number_has_one_spelling() {
        assert_eq!(whole_number("7"), Some(7));
        assert_eq!(whole_number(" 12 "), Some(12));
        assert_eq!(whole_number("18446744073709551614"), Some(u64::MAX - 1));
        for refused in [
            "",
            "0",
            "07",
            "-3",
            "+3",
            "2.5",
            "1e3",
            "seven",
            "1 2",
            "18446744073709551615",
            "18446744073709551616",
        ] {
            assert_eq!(whole_number(refused), None, "{refused:?}");
        }
    }

    /// **A numbered handle is a handle to read, write to and point at, and it
    /// is never a handle to make.** A thing created or renamed to one would
    /// shadow the member the number names, because a direct match wins.
    #[test]
    fn a_numbered_handle_is_a_handle_to_take_and_never_one_to_make() {
        use crate::memory::tests::validate_subject;
        use crate::memory::{validate_entity, validate_new_handle};
        // A booted store is what loads the kinds a handle's kind is asked of.
        for taken in [
            "topic:contract-ordinances/2",
            "topic:contract-ordinances/2/3",
            "topic:contract-ordinances/12",
        ] {
            assert!(validate_subject(&handle(taken)).is_ok(), "{taken}");
            assert!(validate_new_handle(&handle(taken)).is_err(), "{taken}");
            assert!(
                validate_entity(
                    &crate::memory::kinds::KindSet::shipped(),
                    &handle(taken),
                    "Name",
                    &[],
                    "test",
                    None,
                    None
                )
                .is_err(),
                "{taken} is not a handle to make"
            );
        }
        for refused in [
            "topic:contract-ordinances/0",
            "topic:contract-ordinances/07",
            "topic:contract-ordinances/",
            "topic:contract-ordinances//2",
            "topic:contract-ordinances/two",
            "topic:/2",
            "topic:contract-ordinances/2/",
        ] {
            assert!(validate_subject(&handle(refused)).is_err(), "{refused}");
        }
        assert!(validate_new_handle(&handle("topic:contract-ordinances")).is_ok());
        assert!(
            validate_entity(
                &crate::memory::kinds::KindSet::shipped(),
                &handle("topic:contract-ordinances"),
                "Name",
                &[],
                "test",
                None,
                Some(&handle("topic:contract-ordinances/2")),
            )
            .is_ok(),
            "a numbered handle may be a parent"
        );
    }

    #[test]
    fn a_handle_ending_in_a_number_is_taken_apart_and_no_other_is() {
        assert_eq!(
            numbered_handle(&handle("topic:contract-ordinances/32")),
            Some((handle("topic:contract-ordinances"), 32))
        );
        for plain in [
            "topic:contract-ordinances",
            "topic:contract-ordinances/",
            "topic:contract-ordinances/0",
            "topic:contract-ordinances/07",
            "topic:contract-ordinances/two",
            "topic:contract-ordinances/ 2",
            "/2",
        ] {
            assert_eq!(numbered_handle(&handle(plain)), None, "{plain}");
        }
    }

    /// A numbered collection whose members hold `(handle, value, taken-back numbers)`.
    fn scope(members: &[(&str, Option<&str>, &[u64])]) -> Numbered {
        Numbered {
            collection: handle("topic:alpha"),
            key: "number".into(),
            members: members
                .iter()
                .map(|(member, value, retired)| Member {
                    handle: handle(member),
                    value: value.map(str::to_string),
                    retired: retired.iter().copied().collect(),
                })
                .collect(),
        }
    }

    /// One thing as the roster lists it, under `parent`.
    fn row(id: &str, parent: Option<&str>) -> Entity {
        let id = handle(id);
        Entity {
            folded_names: Vec::new(),
            kind: id.kind().expect("the fixtures use well-formed handles"),
            id,
            name: "Row".into(),
            aliases: Vec::new(),
            source: "user-named".into(),
            crm: None,
            parent: parent.map(handle),
            boot: Default::default(),
            merged_into: None,
            badge: None,
            archived: None,
        }
    }

    /// A row the roster lists as archived: a repealed member still sits in its
    /// collection.
    fn repealed(row: Entity) -> Entity {
        Entity {
            archived: Some(Archived {
                reason: "repealed".into(),
                at: jiff::Timestamp::UNIX_EPOCH,
            }),
            ..row
        }
    }

    fn fields_of(rows: &[(&str, &str, &str)]) -> BTreeMap<EntityId, BTreeMap<String, String>> {
        let mut held: BTreeMap<EntityId, BTreeMap<String, String>> = BTreeMap::new();
        for (id, key, value) in rows {
            held.entry(handle(id))
                .or_default()
                .insert(key.to_string(), value.to_string());
        }
        held
    }

    /// One line that names the refusal's variant, its holder and its number, so a
    /// row pins which refusal it is and not only whom it names.
    fn refusal_line(answer: Option<&MemoryError>) -> Option<String> {
        answer.map(|refusal| match refusal {
            MemoryError::NumberTaken { holder, number, .. } => format!("taken {holder} {number}"),
            MemoryError::NumberFreed {
                holder,
                number,
                taken_back: false,
                ..
            } => format!("freed {holder} {number}"),
            MemoryError::NumberFreed {
                holder,
                number,
                taken_back: true,
                ..
            } => format!("freed {holder} {number} taken back"),
            other => panic!("not a numbering refusal: {other:?}"),
        })
    }

    /// **Where a thing sits decides which numbers hold it, and a number moves
    /// with what carries it.** Alpha holds 2 in beta and 3 in a retired member,
    /// and a retraction took 9 back. Each row is a write path's change: a move in
    /// (a reparent), a move out, a fold out and a fold into a member that stays.
    #[test]
    fn a_write_that_moves_things_is_judged_by_the_numbers_it_carries() {
        let numbers = |value: &str| BTreeMap::from([("number".to_string(), value.to_string())]);
        let reach = |chain: &[&str]| Reach {
            scopes: vec![scope(&[
                ("thing:beta", Some("2"), &[]),
                ("thing:gamma", Some("3"), &[]),
                ("thing:delta", None, &[9]),
                ("thing:epsilon", None, &[]),
            ])],
            chain: chain.iter().map(|c| handle(c)).collect(),
            founded: Vec::new(),
        };
        let holds =
            |id: &str, value: Option<&str>| (handle(id), value.map(numbers).unwrap_or_default());
        // (row, chain the thing lands in, the change, the refusal as one line, or None)
        type Row<'a> = (&'a str, &'a [&'a str], Change, Option<&'a str>);
        let rows: Vec<Row> = vec![
            (
                "a move in of a thing holding a number the collection holds",
                &["topic:alpha"],
                Change {
                    moved: vec![holds("thing:zeta", Some("2"))],
                    ..Default::default()
                },
                Some("taken thing:beta 2"),
            ),
            (
                "a move in of a thing holding a free number",
                &["topic:alpha"],
                Change {
                    moved: vec![holds("thing:zeta", Some("12"))],
                    ..Default::default()
                },
                None,
            ),
            (
                "a move of a member out of the collection",
                &[],
                Change {
                    moved: vec![holds("thing:beta", Some("2"))],
                    ..Default::default()
                },
                Some("freed thing:beta 2"),
            ),
            (
                "a move of a member inside the collection",
                &["topic:alpha"],
                Change {
                    moved: vec![holds("thing:beta", Some("2"))],
                    ..Default::default()
                },
                None,
            ),
            (
                "a fold of a number's member into a thing outside",
                &[],
                Change {
                    leaves: vec![handle("thing:beta")],
                    holds: vec![holds("thing:eta", None)],
                    ..Default::default()
                },
                Some("freed thing:beta 2"),
            ),
            (
                "a fold of a number's member into a member that serves it",
                &[],
                Change {
                    leaves: vec![handle("thing:beta")],
                    holds: vec![holds("thing:epsilon", Some("2"))],
                    ..Default::default()
                },
                None,
            ),
            (
                "a fold of a member that holds none",
                &[],
                Change {
                    leaves: vec![handle("thing:epsilon")],
                    holds: vec![holds("thing:beta", Some("2"))],
                    ..Default::default()
                },
                None,
            ),
            (
                "a fold of a thing holding a held number into a member that holds none",
                &[],
                Change {
                    leaves: vec![handle("thing:eta")],
                    holds: vec![holds("thing:epsilon", Some("2"))],
                    ..Default::default()
                },
                Some("taken thing:beta 2"),
            ),
        ];
        for (rule, chain, change, expected) in rows {
            let answer = reach(chain).refuses(&change);
            assert_eq!(refusal_line(answer.as_ref()).as_deref(), expected, "{rule}");
        }
    }

    /// **A number a retraction took back leaves with the member that carries it,
    /// unless a member that stays serves it.** Delta carries 9: folding it into a
    /// thing outside, or moving it out, is refused for 9 and says so; folding it
    /// into a sibling lands, and the sibling then holds the record, so 9 is
    /// still refused as issued.
    #[test]
    fn a_member_carrying_a_taken_back_number_leaves_only_into_a_member_that_stays() {
        let before = scope(&[("thing:delta", None, &[9]), ("thing:epsilon", None, &[])]);
        let out = [Edit::Leave(handle("thing:delta"))];
        match refuses_numbering(&before, &out) {
            Some(MemoryError::NumberFreed {
                number: 9,
                holder,
                taken_back: true,
                ..
            }) => {
                assert_eq!(holder, "thing:delta");
            }
            other => panic!("a member leaves with an issued number: {other:?}"),
        }
        let folded = [
            Edit::Leave(handle("thing:delta")),
            Edit::Set {
                handle: handle("thing:epsilon"),
                value: None,
            },
        ];
        assert_eq!(
            refuses_numbering(&before, &folded),
            None,
            "a sibling serves it"
        );
        let after = scope(&[("thing:epsilon", None, &[9])]);
        let again = [Edit::Set {
            handle: handle("thing:epsilon"),
            value: Some("9".into()),
        }];
        assert!(
            matches!(
                refuses_numbering(&after, &again),
                Some(MemoryError::NumberRetired {
                    number: 9,
                    next: 10,
                    ..
                })
            ),
            "9 stays issued after the fold"
        );
    }

    /// **A collection is founded only over members that already keep its
    /// promise**, and a key change or removal frees the numbers held under the
    /// old key. Each row is a founding: the collection as it numbers now, if it
    /// does, and as the write would have it.
    #[test]
    fn a_founding_is_refused_for_what_the_members_hold_and_for_what_it_frees() {
        let founded = |old: Option<Numbered>, new: Option<Numbered>| Founding { old, new };
        let under_ordinal = |members: &[(&str, Option<&str>, &[u64])]| Numbered {
            key: "ordinal".into(),
            ..scope(members)
        };
        // (row, founding, expected members named by a MembersBreakNumbering, or the
        // holder a NumberFreed names)
        enum Said<'a> {
            Lands,
            Breaks(&'a [&'a str]),
            Frees(&'a str),
        }
        let rows: Vec<(&str, Founding, Said)> = vec![
            (
                "two members hold one number: both are named",
                founded(
                    None,
                    Some(scope(&[
                        ("thing:beta", Some("5"), &[]),
                        ("thing:gamma", Some("5"), &[]),
                    ])),
                ),
                Said::Breaks(&["thing:beta", "thing:gamma"]),
            ),
            (
                "a value that is no number: its holder is named",
                founded(None, Some(scope(&[("thing:beta", Some("five"), &[])]))),
                Said::Breaks(&["thing:beta"]),
            ),
            (
                "distinct numbers and a member with none",
                founded(
                    None,
                    Some(scope(&[
                        ("thing:beta", Some("1"), &[]),
                        ("thing:gamma", None, &[]),
                        ("thing:delta", Some("3"), &[]),
                    ])),
                ),
                Said::Lands,
            ),
            (
                "another key frees what the old key held",
                founded(
                    Some(scope(&[("thing:beta", Some("1"), &[])])),
                    Some(under_ordinal(&[("thing:beta", None, &[])])),
                ),
                Said::Frees("thing:beta"),
            ),
            (
                "the key taken off frees what it held",
                founded(Some(scope(&[("thing:beta", Some("1"), &[])])), None),
                Said::Frees("thing:beta"),
            ),
            (
                "another key over members that hold no number",
                founded(
                    Some(scope(&[("thing:beta", None, &[])])),
                    Some(under_ordinal(&[("thing:beta", None, &[])])),
                ),
                Said::Lands,
            ),
            (
                "the key taken off with no number held",
                founded(Some(scope(&[("thing:beta", None, &[])])), None),
                Said::Lands,
            ),
        ];
        for (rule, founding, said) in rows {
            match (said, founding.refuses()) {
                (Said::Lands, None) => {}
                (Said::Breaks(named), Some(MemoryError::MembersBreakNumbering { members, .. })) => {
                    for member in named {
                        assert!(
                            members.iter().any(|m| m.starts_with(member)),
                            "{rule}: {members:?}"
                        );
                    }
                }
                (Said::Frees(holder), Some(MemoryError::NumberFreed { holder: named, .. })) => {
                    assert_eq!(named, holder, "{rule}");
                }
                (_, answer) => panic!("{rule}: {answer:?}"),
            }
        }
    }

    /// **Archiving a member that carries a taken-back number keeps the number
    /// issued.** Delta carries 9 and is then listed as archived: the next number
    /// stays 10, 9 is refused as retired when a sibling asks for it, and 10 is
    /// free.
    #[test]
    fn archiving_a_member_that_carries_a_taken_back_number_keeps_it_issued() {
        let rows = [
            row("topic:alpha", None),
            repealed(row("thing:delta", Some("topic:alpha"))),
            row("thing:epsilon", Some("topic:alpha")),
        ];
        let fields = fields_of(&[("topic:alpha", NUMBERS_BY, "number")]);
        let retired = Retired {
            taken_back: BTreeMap::from([(
                handle("thing:delta"),
                BTreeMap::from([("number".to_string(), vec![(9, None)])]),
            )]),
            ..Default::default()
        };
        let collection =
            collection_of(&handle("topic:alpha"), &rows, &fields, &retired).expect("it numbers");
        assert_eq!(collection.next(), 10, "the archived member's 9 counts");
        let asking = |number: &str| {
            refuses_numbering(
                &collection,
                &[Edit::Set {
                    handle: handle("thing:epsilon"),
                    value: Some(number.into()),
                }],
            )
        };
        assert!(
            matches!(
                asking("9"),
                Some(MemoryError::NumberRetired {
                    number: 9,
                    next: 10,
                    ..
                })
            ),
            "9 stays issued: {:?}",
            asking("9")
        );
        assert_eq!(asking("10"), None, "the next number is free");
    }

    /// **The whole subtree is the scope, and a thing outside it is not.** A
    /// grandchild's number belongs to the collection, an archived member's number
    /// still counts toward the next, and a thing outside holds any number.
    #[test]
    fn a_collection_reads_its_whole_subtree_and_counts_what_was_issued() {
        let rows = [
            row("topic:alpha", None),
            row("thing:beta", Some("topic:alpha")),
            row("thing:gamma", Some("thing:beta")),
            repealed(row("thing:delta", Some("topic:alpha"))),
            row("thing:omega", None),
        ];
        let fields = fields_of(&[
            ("topic:alpha", NUMBERS_BY, "number"),
            ("thing:beta", "number", "1"),
            ("thing:gamma", "number", "6"),
            ("thing:delta", "number", "3"),
            ("thing:omega", "number", "2"),
        ]);
        let retired = Retired::default();
        let collection =
            collection_of(&handle("topic:alpha"), &rows, &fields, &retired).expect("it numbers");
        assert_eq!(
            collection.holder_of(6).map(|m| m.handle.as_str()),
            Some("thing:gamma"),
            "a grandchild's number is held in the collection"
        );
        assert_eq!(
            collection.holder_of(2),
            None,
            "a thing outside holds its own 2"
        );
        assert_eq!(
            collection.next(),
            7,
            "the largest held, archived included, plus one"
        );
        assert_eq!(
            collection.handles(),
            ["topic:alpha/1", "topic:alpha/3", "topic:alpha/6"].map(handle),
            "each held number is a handle, in number order"
        );
        assert!(
            collection_of(&handle("thing:beta"), &rows, &fields, &retired).is_none(),
            "a member that numbers nothing says nothing"
        );
        let taken_back = Retired {
            taken_back: BTreeMap::from([(
                handle("thing:delta"),
                BTreeMap::from([("number".to_string(), vec![(9, None)])]),
            )]),
            ..Default::default()
        };
        assert_eq!(
            collection_of(&handle("topic:alpha"), &rows, &fields, &taken_back)
                .expect("it numbers")
                .next(),
            10,
            "a number a retraction took back counts"
        );
    }
}
