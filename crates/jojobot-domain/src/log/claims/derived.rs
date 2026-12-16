//! **What a read selects with, kept as events apply and never stored.** A snapshot holds
//! the State's own maps; these are worked out from them again when a snapshot is loaded
//! ([`State::restored`]), so a build that changes them needs no snapshot format change.
//!
//! - [`State::things_of_kind`]: the things a browse offers, by the kind their handle names.
//! - [`State::things_holding`]: the things whose folded fields hold a value under a key.
//! - [`State::live_children_of`] and [`State::live_child_count`]: the things that stand and
//!   are not archived, by the parent they are filed under now.
//!
//! **Each equals a recomputation from the State's own maps.** The generated run in
//! `indexes::tests` holds that.

use imbl::OrdSet;

use super::super::shared_map::SharedMap;
use super::{ObjectId, State};
use crate::memory::EntityKind;

/// **The members of one entry, shared between copies of the State**: a write copies the
/// nodes on the path to the member it changes and not the whole set.
type Members = OrdSet<ObjectId>;

/// **The maps a read selects with.** Each thing is entered under what it is now, and
/// the reverse map says where, so a change takes its old entry back out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Derived {
    /// The kind a thing is offered under, for each thing a browse offers.
    kind_of: SharedMap<ObjectId, String>,
    by_kind: SharedMap<String, Members>,
    /// The key and value pairs each thing holds.
    posted: SharedMap<ObjectId, Vec<(String, String)>>,
    postings: SharedMap<(String, String), Members>,
    /// The parent, as a merge survivor, each live thing is filed under.
    filed_under: SharedMap<ObjectId, ObjectId>,
    live_children: SharedMap<ObjectId, Members>,
}

/// Take `member` out of the set `at` holds in `map`, and drop the set when it empties.
fn take_out<K: Ord + Clone>(map: &mut SharedMap<K, Members>, at: &K, member: &ObjectId) {
    if let Some(held) = map.get_mut(at) {
        held.remove(member);
        if held.is_empty() {
            map.remove(at);
        }
    }
}

impl State {
    /// **The things a browse offers whose handle names `token` as their kind**: not
    /// archived, not folded into another, wearing a handle of a kind the process knows.
    /// **The kind is asked here and not when the thing is applied**: an import writes
    /// things before the boot declares their kinds, and nothing lists them again.
    pub fn things_of_kind(&self, token: &str) -> impl Iterator<Item = &ObjectId> + '_ {
        EntityKind::from_token(token)
            .and_then(|_| self.derived.by_kind.get(token))
            .into_iter()
            .flatten()
    }

    /// **The things whose folded fields hold `value` under `key`**, keyed by the survivor
    /// of a merge. `value` is the stored text: a handle in a value is a mark, so it is
    /// compared as the mark and not as the handle it names now. What the build supplies
    /// and a lease overlays are not held, so they are not here.
    pub fn things_holding(&self, key: &str, value: &str) -> impl Iterator<Item = &ObjectId> + '_ {
        self.derived
            .postings
            .get(&(key.to_string(), value.to_string()))
            .into_iter()
            .flatten()
    }

    /// **The things filed under `parent` now** (a merged parent is followed to its
    /// survivor) that stand and are not archived.
    pub fn live_children_of(&self, parent: &ObjectId) -> impl Iterator<Item = &ObjectId> + '_ {
        self.derived
            .live_children
            .get(self.survivor(parent))
            .into_iter()
            .flatten()
    }

    /// How many things [`State::live_children_of`] names.
    pub fn live_child_count(&self, parent: &ObjectId) -> usize {
        self.derived
            .live_children
            .get(self.survivor(parent))
            .map_or(0, OrdSet::len)
    }

    /// The kind token a thing is filed under now: the one its handle names, for a thing
    /// that stands, is not archived and wears a handle. Whether the kind is known is
    /// asked when the index is read.
    fn offered_kind(&self, object: &ObjectId) -> Option<String> {
        let body = self.objects.get(object)?;
        if body.archived || self.redirects.contains_key(object) {
            return None;
        }
        let (token, _) = self.own_handle_str(object)?.split_once(':')?;
        Some(token.to_string())
    }

    /// The parent a thing counts under now, as a merge survivor, while it stands and is
    /// not archived.
    fn counted_parent(&self, object: &ObjectId) -> Option<ObjectId> {
        let body = self.objects.get(object)?;
        if body.archived || self.redirects.contains_key(object) {
            return None;
        }
        Some(self.survivor(body.parent.as_ref()?).clone())
    }

    /// **Enter a thing again under its kind and its parent**, after its row, its handle
    /// or a merge changed either.
    pub(super) fn relist(&mut self, object: &ObjectId) {
        let kind = self.offered_kind(object);
        if self.derived.kind_of.get(object) != kind.as_ref() {
            if let Some(old) = self.derived.kind_of.remove(object) {
                take_out(&mut self.derived.by_kind, &old, object);
            }
            if let Some(new) = kind {
                self.derived
                    .by_kind
                    .entry(new.clone())
                    .or_default()
                    .insert(object.clone());
                self.derived.kind_of.insert(object.clone(), new);
            }
        }
        let parent = self.counted_parent(object);
        if self.derived.filed_under.get(object) != parent.as_ref() {
            if let Some(old) = self.derived.filed_under.remove(object) {
                take_out(&mut self.derived.live_children, &old, object);
            }
            if let Some(new) = parent {
                self.derived
                    .live_children
                    .entry(new.clone())
                    .or_default()
                    .insert(object.clone());
                self.derived.filed_under.insert(object.clone(), new);
            }
        }
    }

    /// **A merge folded `folded` into `survivor`**: what was filed under the folded thing
    /// is filed under the survivor, and the folded thing is no longer offered or counted.
    /// `before` is the end of the chain the folded thing was on before this merge, when it
    /// was already folded: its children are filed under that end, so they are entered
    /// again under where their parent leads now.
    pub(super) fn relist_after_merge(
        &mut self,
        folded: &ObjectId,
        survivor: &ObjectId,
        before: Option<&ObjectId>,
    ) {
        for child in self
            .derived
            .live_children
            .remove(folded)
            .into_iter()
            .flatten()
        {
            self.derived
                .live_children
                .entry(survivor.clone())
                .or_default()
                .insert(child.clone());
            self.derived.filed_under.insert(child, survivor.clone());
        }
        self.relist(folded);
        if let Some(end) = before {
            let filed: Vec<ObjectId> = self
                .derived
                .live_children
                .get(end)
                .into_iter()
                .flatten()
                .cloned()
                .collect();
            for child in &filed {
                self.relist(child);
            }
        }
    }

    /// **Enter a thing again under the values it holds**, after its fold changed.
    pub(super) fn repost(&mut self, subject: &ObjectId) {
        let now: Vec<(String, String)> = self
            .held_fields
            .things
            .get(subject)
            .map(|held| {
                held.keys
                    .iter()
                    .map(|(key, held)| (key.clone(), held.value.clone()))
                    .collect()
            })
            .unwrap_or_default();
        let before = self.derived.posted.remove(subject).unwrap_or_default();
        if before == now {
            if !now.is_empty() {
                self.derived.posted.insert(subject.clone(), now);
            }
            return;
        }
        for pair in before.iter().filter(|pair| !now.contains(pair)) {
            take_out(&mut self.derived.postings, pair, subject);
        }
        for pair in now.iter().filter(|pair| !before.contains(pair)) {
            self.derived
                .postings
                .entry(pair.clone())
                .or_default()
                .insert(subject.clone());
        }
        if !now.is_empty() {
            self.derived.posted.insert(subject.clone(), now);
        }
    }

    /// **Work every map again from the State's own**, for a State read back from a
    /// snapshot.
    pub(super) fn rebuild_derived(&mut self) {
        self.derived = Derived::default();
        let objects: Vec<ObjectId> = self.objects.keys().cloned().collect();
        for object in &objects {
            self.relist(object);
        }
        let held: Vec<ObjectId> = self.held_fields.things.keys().cloned().collect();
        for subject in &held {
            self.repost(subject);
        }
    }
}
