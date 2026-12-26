//! **The entities a set of texts names, read from the State by key.** A mention layer
//! renders the stored marks a text holds and resolves the handles it writes; most need
//! only the few things the text names. A mark carries the
//! object it names, a handle is an address the State keeps, a merge is a redirect, and
//! a numbered collection says which key it numbers by, so each is one lookup.

use std::collections::BTreeSet;

use super::super::State;
use crate::log::ObjectId;
use crate::memory::mention::Named;
use crate::memory::numbered::numbered_handle;
use crate::memory::{Entity, EntityId, Names, Wanted};

/// **The names a read renders with, asked of the State by key.** It answers as
/// the listing does: a handle is here when some row wears it as its own.
impl Named for State {
    fn wearer(&self, badge: &str) -> Option<EntityId> {
        let worn = ObjectId(badge.to_string());
        if self
            .objects
            .get(&worn)?
            .metadata
            .get("badge")
            .map(String::as_str)
            != Some(badge)
        {
            return None;
        }
        let own = self.own_handle_of(&worn)?;
        let mut at = &worn;
        let mut visited: BTreeSet<&ObjectId> = BTreeSet::new();
        while let Some(next) = self.redirects.get(at) {
            // A row whose forwarding loops reads as itself.
            if !visited.insert(at) {
                return Some(own);
            }
            at = next;
        }
        Some(self.own_handle_of(at).unwrap_or(own))
    }

    fn holds(&self, handle: &EntityId) -> bool {
        let wears = |object: &ObjectId, spelling: &str| {
            self.objects.contains_key(object) && self.own_handle_str(object) == Some(spelling)
        };
        if let Some(collection) = handle.as_str().strip_suffix("/#") {
            return self.addresses.get(collection).is_some_and(|object| {
                wears(object, collection)
                    && !self.redirects.contains_key(object)
                    && !self.objects[object].archived
                    && self.numbers_by(object).is_some()
            });
        }
        if self
            .wearer_of(&handle.0)
            .is_some_and(|object| wears(object, &handle.0))
        {
            return true;
        }
        // A handle a stored row gave up is the build's again.
        let supplied = super::super::import::supply_identity(&handle.0);
        !self.addresses.contains_key(&handle.0)
            && self.is_supplied(&supplied)
            && wears(&supplied, &handle.0)
    }
}

impl State {
    /// Whether `spelling`, typed before `/N`, leads to a collection that numbers,
    /// by its own handle, one it gave up or a numbered address. A merged thing's
    /// own handle does not.
    pub(crate) fn numbered_through(&self, spelling: &EntityId) -> bool {
        let merged = self.wearer_of(&spelling.0).is_some_and(|object| {
            self.redirects.contains_key(object)
                && self.own_handle_str(object) == Some(spelling.as_str())
        });
        !merged
            && self.resolved_entity(spelling).is_some_and(|held| {
                held.archived.is_none()
                    && self
                        .resolve(&held.id.0)
                        .and_then(|object| self.numbers_by(object))
                        .is_some()
            })
    }

    /// **What a set of texts asks for, as the renderers take it**: see [`Names`].
    /// Never reads a store. A miss and its suggestions use this same State.
    pub fn names_read(&self, wanted: &Wanted) -> Names {
        let mut names = Names::default();
        let mut seen: BTreeSet<EntityId> = BTreeSet::new();
        let mut known = |entity: Entity, names: &mut Names| {
            if seen.insert(entity.id.clone()) {
                names.known.push(entity);
            }
        };
        let objects = wanted.badges.iter().cloned().map(ObjectId).chain(
            wanted
                .handles
                .iter()
                .filter_map(|handle| self.wearer_of(&handle.0).cloned()),
        );
        for object in objects {
            // The badge is the object's own id; the row it wears forwards to its
            // survivor when a merge folded it away, and the survivor in its turn.
            let mut at = object;
            let mut visited: BTreeSet<ObjectId> = BTreeSet::new();
            while visited.insert(at.clone())
                && let Some(row) = self.listed_row(&at)
            {
                known(row, &mut names);
                match self.redirects.get(&at) {
                    Some(next) => at = next.clone(),
                    None => break,
                }
            }
        }
        for handle in &wanted.handles {
            match numbered_handle(handle) {
                Some((collection, _)) => self.name_a_member(handle, &collection, &mut names),
                None => match self.row_wearing(handle) {
                    Some(row) => {
                        // **A handle a stored row gave up is the build's again.** The row
                        // that wore it answers the handle as a retired address, and the
                        // record the build supplies there is still what the listing
                        // serves, so it is named beside that row.
                        let supplied = super::super::import::supply_identity(&handle.0);
                        if !self.addresses.contains_key(&handle.0)
                            && self.is_supplied(&supplied)
                            && let Some(record) = self
                                .objects
                                .get(&supplied)
                                .and_then(|body| self.entity_row(body, handle.clone()))
                                .map(|row| self.overlaid_row(&supplied, row))
                        {
                            known(record, &mut names);
                        }
                        known(row, &mut names);
                    }
                    None => names.missed.push(handle.clone()),
                },
            }
        }
        if !names.missed.is_empty() {
            let markers: Vec<_> = names
                .known
                .iter()
                .filter(|e| e.id.0.ends_with("/#"))
                .cloned()
                .collect();
            names.known = self.listing();
            let mut numbered = Vec::new();
            for entity in &names.known {
                if entity.archived.is_none()
                    && entity.merged_into.is_none()
                    && self
                        .resolve(&entity.id.0)
                        .and_then(|object| self.numbers_by(object))
                        .is_some()
                {
                    numbered.push(Entity {
                        id: EntityId(format!("{}/#", entity.id)),
                        badge: None,
                        ..entity.clone()
                    });
                }
            }
            for missed in &names.missed {
                let numbered = numbered_handle(missed).and_then(|(collection, number)| {
                    Some((
                        collection.clone(),
                        EntityId(format!(
                            "{}/{number}",
                            self.resolved_entity(&collection)?.id
                        )),
                    ))
                });
                let asked = numbered.as_ref().map_or(missed, |(_, canonical)| canonical);
                let mut nearest = self.nearest_in(asked, &names.known);
                if let Some((collection, _)) = numbered {
                    for offer in &mut nearest {
                        if let Some((_, number)) = numbered_handle(&offer.handle) {
                            offer.handle = EntityId(format!("{collection}/{number}"));
                        }
                    }
                }
                names.offers.push((missed.clone(), nearest));
            }
            for marker in numbered.into_iter().chain(markers) {
                if !names.known.iter().any(|e| e.id == marker.id) {
                    names.known.push(marker);
                }
            }
        }
        names
    }

    /// **The row of the thing a handle is worn by now**, or by one that gave it up, the
    /// way the port's `resolve_handle` reads it. `None` when nothing answers to it, and
    /// for a record the supply layer serves.
    fn row_wearing(&self, handle: &EntityId) -> Option<Entity> {
        let object = match self.addresses.get(&handle.0) {
            Some(object) => object.clone(),
            None => self.retired_addresses.get(&handle.0)?.clone(),
        };
        // A handle the thing gave up answers with the row of the thing wearing its badge,
        // which `resolve_handle` finds by that badge; a renderer looks a handle up among
        // the ids wearing it now, so the old spelling names nothing there, as before.
        self.listed_row(&object)
    }

    /// **One numbered address `collection/N`, resolved through the collection** the
    /// way [`State::resolved_entity`] walks it. A member enters `members` under the
    /// address, and its own row enters `known` so filters can recover its real handle.
    /// The collection, and each collection a chain passes through, enters
    /// `known` as the entity of its own handle and under its numbering marker when it
    /// numbers. An address no member holds is a miss.
    fn name_a_member(&self, address: &EntityId, collection: &EntityId, names: &mut Names) {
        let member = self.resolved_entity(address);
        let mut at = Some(collection.clone());
        let mut through_merged = false;
        while let Some(handle) = at {
            // A merged collection still wears its old handle in stored text.
            // Keep its row beside the survivor that resolves its members.
            if let Some(row) = self.row_wearing(&handle) {
                through_merged |= row.merged_into.is_some();
                if !names.known.iter().any(|held| held.id == row.id) {
                    names.known.push(row);
                }
            }
            let Some(container) = self.resolved_entity(&handle) else {
                break;
            };
            let numbers = self
                .resolve(&container.id.0)
                .and_then(|object| self.numbers_by(object))
                .is_some();
            if numbers && container.archived.is_none() {
                // Reads keep only current collection markers. A write also needs
                // the typed former or nested address to refuse its whole number.
                for spelling in [&container.id, &handle] {
                    let marker = EntityId(format!("{spelling}/#"));
                    let markers = if spelling == &container.id {
                        &mut names.known
                    } else {
                        &mut names.members
                    };
                    if !markers.iter().any(|held| held.id == marker) {
                        markers.push(Entity {
                            id: marker,
                            badge: None,
                            ..container.clone()
                        });
                    }
                }
            }
            if !names.known.iter().any(|held| held.id == container.id) {
                names.known.push(container);
            }
            at = numbered_handle(&handle).map(|(outer, _)| outer);
        }
        // The collection numbers whether or not the address is held, so a miss still
        // carries the marker; the miss itself is named.
        match member {
            Some(member) => {
                if !names.known.iter().any(|held| held.id == member.id) {
                    names.known.push(member.clone());
                }
                // **A number through a merged collection stays the text that was typed**,
                // as the whole roster serves it: it is not turned into a badge.
                if !through_merged {
                    names.members.push(Entity {
                        id: address.clone(),
                        ..member
                    });
                }
            }
            None => names.missed.push(address.clone()),
        }
    }

    /// **A thing's row as the listing serves it**: the handle it wore itself, and the
    /// handle of what it was folded into. `None` for an object the State does not hold.
    fn listed_row(&self, object: &ObjectId) -> Option<Entity> {
        let body = self.objects.get(object)?;
        let mut row = self.entity_row(body, self.own_handle_of(object)?)?;
        row = self.overlaid_row(object, row);
        row.merged_into = self
            .redirects
            .get(object)
            .map(|survivor| self.handle_worn_by(survivor));
        Some(row)
    }
}
