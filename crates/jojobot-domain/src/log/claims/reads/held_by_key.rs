//! **Which things hold a key, and what they hold**, read from the State alone, in
//! one pass over the things it holds. The pass looks each thing's key up in the
//! fold the State already holds, in place: it builds no entity and copies no map
//! for a thing it does not return, and an id is built only for a thing the read
//! answers with.

use std::borrow::Cow;
use std::collections::HashMap;

use super::super::{KeyId, ObjectBody, State};
use crate::log::ObjectId;
use crate::memory::filter::{Filter, Leaf, Test};
use crate::memory::readiness::{DEPENDS_ON, NEEDED_BY, needed_by_words};
use crate::memory::{Entity, EntityId, EntityKind};

impl State {
    /// **The things a browse offers, borrowed**: every thing that is not archived and
    /// not folded into another, wears a handle of a kind the process knows, and is
    /// of `kind` when one is named. Each is its object and the handle it wears.
    /// Nothing is built.
    pub(super) fn browse(
        &self,
        kind: Option<EntityKind>,
    ) -> impl Iterator<Item = (&ObjectId, &str)> + '_ {
        self.objects
            .iter()
            .filter_map(move |(object, body)| self.offered(object, body, kind))
    }

    /// One thing as [`State::browse`] offers it, or `None` for one it leaves out.
    fn offered<'a>(
        &'a self,
        object: &'a ObjectId,
        body: &ObjectBody,
        kind: Option<EntityKind>,
    ) -> Option<(&'a ObjectId, &'a str)> {
        #[cfg(test)]
        State::note_visit();
        #[cfg(test)]
        State::note_recall_visit(object);
        if body.archived || self.redirects.contains_key(object) {
            return None;
        }
        let handle = self.own_handle_str(object)?;
        let found = EntityKind::from_token(handle.split_once(':')?.0)?;
        kind.is_none_or(|wanted| wanted == found)
            .then_some((object, handle))
    }

    /// **The things `tree` can keep, read from the postings**: every thing it keeps and
    /// perhaps others, so the caller asks the tree of each. `None` where they do not say.
    /// They answer a value, one of several and that a key is there. The other tests keep
    /// most of what holds the key, and a key the build supplies or a lease overlays has
    /// values no posting holds: those are a pass over the things.
    fn narrowed(&self, tree: &Filter) -> Option<Vec<&ObjectId>> {
        match tree {
            Filter::Leaf(Leaf {
                key: Some(key),
                test,
            }) if key != crate::session::ROLE_CLAIMED_AT
                && key != NEEDED_BY
                && !self.supplies(key) =>
            {
                let values = match test {
                    Test::Exists => {
                        let all = self.values_from(key, "");
                        return Some(all.flat_map(|(_, members)| members).collect());
                    }
                    Test::Equals(value) => std::slice::from_ref(value),
                    Test::In(values) => values,
                    _ => return None,
                };
                let named = self.marked_values(key).filter(|(stored, _)| {
                    let served = self.serve_handles(stored);
                    tree.holds_the_value_of_its_key(Some(served.as_deref().unwrap_or(stored)))
                });
                Some(
                    values
                        .iter()
                        .flat_map(|value| self.things_holding(key, value))
                        .chain(named.flat_map(|(_, members)| members))
                        .collect(),
                )
            }
            Filter::All(all) => all
                .iter()
                .filter_map(|one| self.narrowed(one))
                .min_by_key(Vec::len),
            Filter::Any(any) => {
                let each: Option<Vec<_>> = any.iter().map(|one| self.narrowed(one)).collect();
                each.map(|each| each.concat())
            }
            _ => None,
        }
    }

    /// **The value a thing holds under a key, as a read serves it**, looked up in
    /// the held fold and copied only when a mark of a stored handle has to be
    /// composed to the handle. `None` for a key the thing does not hold.
    pub(super) fn served_value(&self, object: &ObjectId, key: &str) -> Option<Cow<'_, str>> {
        // The overlay's keys are shown through the record's name and aliases and
        // never as a field, so no read of a key serves them (rule 498).
        if crate::memory::owned::is_overlay_key(key) {
            return None;
        }
        let held = self
            .held_fields
            .things
            .get(object)
            .and_then(|held| held.keys.get(key));
        // **What the build supplies sits beneath what the thing holds**, as the
        // fields read lays it (rule 498): a key the thing holds nothing under is
        // served the build's default.
        let supplied = match held {
            Some(_) => None,
            // **`needed_by` is worked out where nothing holds it**, as the read
            // of the thing works it out.
            None if key == NEEDED_BY => return self.needed_by_value(object).map(Cow::Owned),
            None => Some(self.supplied_value(object, key)?),
        };
        // **A renewal is served over the value beneath it**, the build's default
        // included, as the fields read lays it.
        if key == crate::session::ROLE_CLAIMED_AT
            && let Some((moment, _)) = self.lease_of(object)
        {
            return Some(Cow::Owned(moment));
        }
        let Some(held) = held else {
            let value = supplied?;
            return Some(Cow::Owned(self.serve_handles(&value).unwrap_or(value)));
        };
        Some(match self.serve_handles(&held.value) {
            Some(served) => Cow::Owned(served),
            None => Cow::Borrowed(held.value.as_str()),
        })
    }

    /// **The things a browse offers that this State does not decide a read of**: a
    /// thing a merge loop damaged, which only the store answers. A holder query
    /// leaves them to the store.
    pub fn declined_among(&self, kind: Option<EntityKind>) -> Vec<EntityId> {
        if self.merge_damage.is_empty() {
            return Vec::new();
        }
        self.browse(kind)
            .filter(|(object, _)| self.reads_from_the_store(object))
            .map(|(_, handle)| EntityId(handle.to_string()))
            .collect()
    }

    /// **The things whose fields hold a leaf**, in handle order: a thing a browse
    /// offers, of `kind` when one is named, whose `key` meets `test`.
    pub fn keys_holding(&self, key: &str, test: &Test, kind: Option<EntityKind>) -> Vec<EntityId> {
        let key = key.trim();
        let leaf = Filter::leaf(Some(key), test.clone());
        let mut held: Vec<EntityId> = self
            .browse(kind)
            .filter(|(object, _)| {
                leaf.holds_the_value_of_its_key(self.served_value(object, key).as_deref())
            })
            .map(|(_, handle)| EntityId(handle.to_string()))
            .collect();
        held.sort();
        held
    }

    /// **The things whose `depends_on` holds this one now**, by handle, in handle
    /// order.
    pub(in crate::log::claims) fn needing(&self, object: &ObjectId) -> Vec<EntityId> {
        let mut needing: Vec<EntityId> = self
            .links_into_key(object, &KeyId(DEPENDS_ON.to_string()))
            .iter()
            .filter_map(|subject| self.handle(subject))
            .collect();
        needing.sort();
        needing
    }

    /// **What a thing is served under [`NEEDED_BY`]**, or `None` when nothing
    /// needs it: such a thing carries no key.
    fn needed_by_value(&self, object: &ObjectId) -> Option<String> {
        let needing = self.needing(object);
        (!needing.is_empty()).then(|| needed_by_words(&needing))
    }

    /// **The things a browse offers that `tree` may keep**, in handle order, and whether
    /// they are exactly the things it keeps. A thing this State does not decide a read
    /// of stays in, so the read that follows names it (rule 130). The tree is asked of the
    /// things the postings name where they can, and of every thing otherwise.
    pub fn kept_by(&self, tree: &Filter, kind: Option<EntityKind>) -> (Vec<EntityId>, bool) {
        let (kinds, declared) = (self.kind_set(), self.declared_types_shared());
        let mut exact = true;
        let offered: Vec<_> = match self.narrowed(tree) {
            Some(named) => named
                .into_iter()
                .chain(self.merge_damage.keys())
                .filter_map(|object| self.offered(object, self.objects.get(object)?, kind))
                .collect(),
            None => self.browse(kind).collect(),
        };
        let mut kept: Vec<EntityId> = offered
            .into_iter()
            .filter(|(object, handle)| {
                let of = handle.split_once(':').map_or("", |(kind, _)| kind);
                let decided = (!self.reads_from_the_store(object))
                    .then(|| {
                        tree.decided_by(&|key| self.served_value(object, key), &|key, test| {
                            test.licensed_on(key, &kinds, &declared, of)
                        })
                    })
                    .flatten();
                exact &= decided.is_some();
                decided != Some(false)
            })
            .map(|(_, handle)| EntityId(handle.to_string()))
            .collect();
        kept.sort();
        kept.dedup();
        (kept, exact)
    }

    pub(in crate::log::claims) fn held_among(
        &self,
        key: &str,
        entities: &[Entity],
    ) -> HashMap<EntityId, String> {
        entities
            .iter()
            .filter_map(|entity| {
                let object = self.addresses.get(entity.id.as_str())?;
                let (_, handle) = self.offered(object, self.objects.get(object)?, None)?;
                if handle != entity.id.as_str() {
                    return None;
                }
                Some((
                    entity.id.clone(),
                    self.served_value(object, key)?.into_owned(),
                ))
            })
            .collect()
    }
}
