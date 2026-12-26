//! **The names a text holds, asked of the State by key.** A mark carries the object it
//! names, a handle is an address the State keeps, a merge is a redirect, and a numbered
//! collection says which key it numbers by, so each is one lookup and no list is built.

use std::collections::BTreeSet;

use super::super::State;
use crate::log::ObjectId;
use crate::memory::guard::EntityMatch;
use crate::memory::mention::{Binds, Named};
use crate::memory::numbered::numbered_handle;
use crate::memory::{Entity, EntityId};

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
        self.row_named(handle).is_some()
    }
}

impl State {
    /// The row that wears `handle` as its own, and whether it is the record the
    /// build supplies, which takes a handle back once a stored row gives it up,
    /// whatever handle its own row has by then.
    fn row_named(&self, handle: &EntityId) -> Option<(ObjectId, bool)> {
        if let Some(object) = self.wearer_of(&handle.0)
            && self.objects.contains_key(object)
            && self.own_handle_str(object) == Some(handle.as_str())
        {
            return Some((object.clone(), false));
        }
        let supplied = super::super::import::supply_identity(&handle.0);
        (!self.addresses.contains_key(&handle.0)
            && self.is_supplied(&supplied)
            && self.objects.contains_key(&supplied))
        .then_some((supplied, true))
    }

    /// Whether `spelling`, typed before `/N`, leads to a collection that numbers: by
    /// its own handle, one it gave up, or a numbered address.
    pub(crate) fn numbers_at(&self, spelling: &EntityId) -> bool {
        self.resolved_entity(spelling).is_some_and(|held| {
            held.archived.is_none()
                && self
                    .resolve(&held.id.0)
                    .and_then(|object| self.numbers_by(object))
                    .is_some()
        })
    }

    /// Whether `spelling` is the own handle of a thing that was folded away.
    pub(crate) fn is_folded_handle(&self, spelling: &EntityId) -> bool {
        self.wearer_of(&spelling.0).is_some_and(|object| {
            self.redirects.contains_key(object)
                && self.own_handle_str(object) == Some(spelling.as_str())
        })
    }

    /// **A saved expression with each member's address in a value written as the
    /// handle of the member**, for a reader that compares a value with what a field
    /// serves. An address that names no held member is left as written.
    pub fn members_named(&self, text: &str) -> String {
        let Ok(values) = crate::memory::filter::expression::saved_value_words(text) else {
            return text.to_string();
        };
        let chars: Vec<char> = text.chars().collect();
        let (mut out, mut cut) = (String::new(), 0);
        for value in values {
            let address = EntityId(value.text.trim().to_string());
            let Some(member) = Written(self).member(&address) else {
                continue;
            };
            out.extend(&chars[cut..value.start]);
            out.push_str(member.id.as_str());
            cut = value.end;
        }
        out.extend(&chars[cut..]);
        out
    }
}

/// **The names a write binds with.** Beside what a read holds, a held numbered
/// address is a thing, and a numbering collection is read by every spelling it had.
pub struct Written<'a>(pub &'a State);

impl Written<'_> {
    /// The member a numbered address holds. A number read through a merged
    /// collection stays the text that was typed, so it names no member here.
    fn member(&self, address: &EntityId) -> Option<Entity> {
        let mut at = Some(numbered_handle(address)?.0);
        while let Some(spelling) = at {
            if self
                .0
                .wearer_of(&spelling.0)
                .is_some_and(|object| self.0.redirects.contains_key(object))
            {
                return None;
            }
            at = numbered_handle(&spelling).map(|(outer, _)| outer);
        }
        self.0.resolved_entity(address)
    }
}

impl Named for Written<'_> {
    fn wearer(&self, badge: &str) -> Option<EntityId> {
        self.0.wearer(badge)
    }

    fn holds(&self, handle: &EntityId) -> bool {
        self.0.holds(handle)
            || self.member(handle).is_some()
            || handle
                .as_str()
                .strip_suffix("/#")
                .is_some_and(|spelling| self.0.numbers_at(&EntityId(spelling.into())))
    }
}

impl Binds for Written<'_> {
    fn badge_of(&self, handle: &EntityId) -> Option<String> {
        let badge = match self.member(handle) {
            Some(member) => member.badge,
            None => {
                // The build's own record wears no badge.
                let (object, false) = self.0.row_named(handle)? else {
                    return None;
                };
                self.0.objects.get(&object)?.metadata.get("badge").cloned()
            }
        };
        badge.filter(|badge| !badge.is_empty())
    }

    fn near(&self, handle: &EntityId) -> Vec<EntityMatch> {
        let listing = self.0.listing();
        let unheld = numbered_handle(handle).filter(|_| self.0.resolved_entity(handle).is_none());
        let through = unheld.and_then(|(collection, number)| {
            let current = self.0.resolved_entity(&collection)?.id;
            Some((collection, EntityId(format!("{current}/{number}"))))
        });
        let Some((collection, current)) = through else {
            return self.0.nearest_in(handle, &listing);
        };
        let mut nearest = self.0.nearest_in(&current, &listing);
        for offer in &mut nearest {
            if let Some((_, number)) = numbered_handle(&offer.handle) {
                offer.handle = EntityId(format!("{collection}/{number}"));
            }
        }
        nearest
    }
}
