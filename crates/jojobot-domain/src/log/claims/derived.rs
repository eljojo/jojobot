//! **What a read selects with, kept as events apply and never stored.** A snapshot holds
//! the State's own maps; these are worked out from them again when a snapshot is loaded
//! ([`State::restored`]), so a build that changes them needs no snapshot format change.
//!
//! - [`State::things_of_kind`]: the things a browse offers, by the kind their handle names.
//! - [`State::things_holding`]: the things whose folded fields hold a value under a key.
//!
//! **Each equals a recomputation from the State's own maps.** The generated run in
//! `indexes::tests` holds that.

use imbl::OrdSet;

use super::super::shared_map::SharedMap;
use super::{ObjectId, State};
use crate::memory::EntityKind;
use crate::memory::mention::MARK;

/// **The members of one entry, shared between copies of the State**: a write copies the
/// nodes on the path to the member it changes and not the whole set.
pub(super) type Members = OrdSet<ObjectId>;

/// **The maps a read selects with.** Each thing is entered under what it is now, and
/// the reverse map says where, so a change takes its old entry back out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Derived {
    /// The kind a thing is offered under, for each thing a browse offers.
    kind_of: SharedMap<ObjectId, String>,
    by_kind: SharedMap<String, Members>,
    /// Archived and folded rows still contribute to recall's exclusion counts.
    pub(super) excluded: Members,
    /// The key and value pairs each thing holds.
    posted: SharedMap<ObjectId, Vec<(String, String)>>,
    postings: SharedMap<(String, String), Members>,
}

/// **What a value is posted as**: its text without the space around it, or, when a mark of
/// a handle is in it, the stored text behind one more mark, so those stand together.
fn posted_as(value: &str) -> String {
    match value.contains(MARK) {
        true => format!("{MARK}{value}"),
        false => value.trim().to_string(),
    }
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
    /// of a merge, for a value that wears no mark of a handle. What the build supplies and
    /// a lease overlays are not held, so they are not here.
    pub fn things_holding(&self, key: &str, value: &str) -> impl Iterator<Item = &ObjectId> + '_ {
        self.derived
            .postings
            .get(&(key.to_string(), value.trim().to_string()))
            .into_iter()
            .flatten()
    }

    /// **The values held under `key` that wear the mark of a handle**, as they are stored,
    /// each with its holders. The handle a mark names now is not in the text, so a reader
    /// composes each value before it compares it.
    pub(super) fn marked_values(&self, key: &str) -> impl Iterator<Item = (&str, &Members)> {
        self.values_from(key, MARK)
            .map_while(|(value, members)| Some((value.strip_prefix(MARK)?, members)))
    }

    /// The values posted under `key` from `first` on, each with its holders.
    pub(super) fn values_from(
        &self,
        key: &str,
        first: &str,
    ) -> impl Iterator<Item = (&str, &Members)> {
        self.derived
            .postings
            .range((key.to_string(), first.to_string())..)
            .take_while(move |((held, _), _)| held == key)
            .map(|((_, value), members)| (value.as_str(), members))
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

    /// **Enter a thing again under its kind**, after its row, its handle or a merge
    /// changed it.
    pub(super) fn relist(&mut self, object: &ObjectId) {
        if self
            .objects
            .get(object)
            .is_some_and(|body| body.archived || self.redirects.contains_key(object))
        {
            self.derived.excluded.insert(object.clone());
        } else {
            self.derived.excluded.remove(object);
        }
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
                    .map(|(key, held)| (key.clone(), posted_as(&held.value)))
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
