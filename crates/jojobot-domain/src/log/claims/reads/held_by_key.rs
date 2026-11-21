//! **Which things hold a key, and in what order**, read from the State alone, in
//! one pass over the things it holds. The pass looks each thing's key up in the
//! fold the State already holds, in place: it builds no entity and copies no map
//! for a thing it does not return, and an id is built only for a thing the read
//! answers with.

use std::borrow::Cow;
use std::cmp::Ordering;

use super::super::State;
use crate::log::ObjectId;
use crate::memory::filter::{Direction, Filter, Orderable, Test};
use crate::memory::holders::OrderedHead;
use crate::memory::types::ValueType;
use crate::memory::{EntityId, EntityKind};

impl State {
    /// **The things a browse offers, borrowed**: every thing that is not archived and
    /// not folded into another, wears a handle of a kind the process knows, and is
    /// of `kind` when one is named. Each is its object and the handle it wears.
    /// Nothing is built.
    pub(super) fn browse(
        &self,
        kind: Option<EntityKind>,
    ) -> impl Iterator<Item = (&ObjectId, &str)> + '_ {
        self.objects.iter().filter_map(move |(object, body)| {
            #[cfg(test)]
            State::note_visit();
            if body.archived || self.redirects.contains_key(object) {
                return None;
            }
            let handle = self.own_handle_str(object)?;
            let found = EntityKind::from_token(handle.split_once(':')?.0)?;
            kind.is_none_or(|wanted| wanted == found)
                .then_some((object, handle))
        })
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

    /// **The front of the order of a key**: the things a browse offers that are of
    /// `kind` and among `among` when it is given, each holding a value of `holds`
    /// that has a place in the order, cut after the last tie of the `k`th. The
    /// things are placed borrowed; an id and a value are built for the head alone.
    pub fn ordered_first_k(
        &self,
        key: &str,
        holds: ValueType,
        direction: Direction,
        kind: Option<EntityKind>,
        among: Option<&[EntityId]>,
        k: usize,
    ) -> OrderedHead {
        let key = key.trim();
        let among: Option<std::collections::HashSet<&str>> =
            among.map(|among| among.iter().map(EntityId::as_str).collect());
        let mut placed: Vec<(Orderable, &str, Cow<'_, str>)> = self
            .browse(kind)
            .filter(|(_, handle)| among.as_ref().is_none_or(|among| among.contains(handle)))
            .filter_map(|(object, handle)| {
                let held = self.served_value(object, key)?;
                Some((Orderable::read_to_order(holds, &held)?, handle, held))
            })
            .collect();
        placed.sort_by(|a, b| {
            let by_value = match direction {
                Direction::Ascending => a.0.cmp(&b.0),
                Direction::Descending => b.0.cmp(&a.0),
            };
            by_value.then_with(|| a.1.cmp(b.1))
        });
        let mut end = k.min(placed.len());
        while end > 0
            && end < placed.len()
            && placed[end].0.cmp(&placed[end - 1].0) == Ordering::Equal
        {
            end += 1;
        }
        let cut = end < placed.len();
        placed.truncate(end);
        OrderedHead {
            head: placed
                .into_iter()
                .map(|(_, handle, held)| (EntityId(handle.to_string()), held.into_owned()))
                .collect(),
            cut,
        }
    }
}
