//! **The names a text holds, asked of the State by key.** A mark carries the object it
//! names, a handle is an address the State keeps, a merge is a redirect, and a numbered
//! collection says which key it numbers by, so each is one lookup and no list is built.

use super::super::State;
use crate::log::ObjectId;
use crate::memory::guard::EntityMatch;
use crate::memory::mention::{Binds, Named};
use crate::memory::numbered::numbered_handle;
use crate::memory::{Entity, EntityId};

/// **The names a read renders with, asked of the State by key.** It answers as
/// the listing does: a handle is here when some row wears it as its own, and a number when a
/// member holds it.
impl Named for State {
    fn wearer(&self, badge: &str) -> Option<EntityId> {
        let worn = ObjectId(badge.to_string());
        self.badge_worn_by(&worn).filter(|held| *held == badge)?;
        let own = self.own_handle_of(&worn)?;
        Some(self.handle_of(&worn).unwrap_or(own))
    }

    fn holds(&self, handle: &EntityId) -> bool {
        match handle.as_str().strip_suffix("/#") {
            Some(collection) => (self.wearer_of(collection)).is_some_and(|it| self.numbers(it)),
            None => self.row_named(handle).is_some() || Written(self).member(handle).is_some(),
        }
    }

    fn renumbered(&self, handle: &EntityId) -> Option<EntityId> {
        let (collection, number) = numbered_handle(handle)?;
        let now = self.own_handle_of(self.wearer_of(&collection.0)?)?;
        (now != collection).then(|| EntityId(format!("{now}/{number}")))
    }
}

impl State {
    fn badge_worn_by(&self, object: &ObjectId) -> Option<&str> {
        self.objects
            .get(object)?
            .metadata
            .get("badge")
            .map(String::as_str)
    }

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

    /// Whether a thing stands and numbers its members.
    fn numbers(&self, object: &ObjectId) -> bool {
        self.objects.get(object).is_some_and(|held| !held.archived)
            && !self.redirects.contains_key(object)
            && self.numbers_by(object).is_some()
    }

    /// **The handle a value names by the member's number**, for a line that compares a value
    /// with what a field serves. An address that names no held member names nothing here.
    pub fn member_named(&self, word: &str) -> Option<String> {
        let member = Written(self).member(&EntityId(word.trim().to_string()))?;
        Some(member.id.to_string())
    }
}

/// **The names a write binds with.** Beside what a read holds, a held numbered
/// address is a thing, and a numbering collection is read by every spelling it had.
pub struct Written<'a>(pub &'a State);

impl Written<'_> {
    /// The member a numbered address holds. A number read through a merged
    /// collection stays the text that was typed, so it names no member here.
    fn member(&self, address: &EntityId) -> Option<Entity> {
        let outer = |at: &EntityId| numbered_handle(at).map(|(collection, _)| collection);
        let mut through = std::iter::successors(Some(outer(address)?), outer);
        let merged = through.any(|collection| {
            let worn = self.0.wearer_of(&collection.0);
            worn.is_some_and(|object| self.0.redirects.contains_key(object))
        });
        (!merged).then(|| self.0.resolved_entity(address))?
    }
}

impl Named for Written<'_> {
    fn wearer(&self, badge: &str) -> Option<EntityId> {
        self.0.wearer(badge)
    }

    fn holds(&self, handle: &EntityId) -> bool {
        // The collection by its own handle, one it gave up, or a numbered address.
        let numbers = |collection: &str| {
            let object = self.0.resolved_object(&EntityId(collection.into()));
            object.is_some_and(|object| self.0.numbers(object))
        };
        self.0.holds(handle) || handle.as_str().strip_suffix("/#").is_some_and(numbers)
    }
}

impl Binds for Written<'_> {
    fn badge_of(&self, handle: &EntityId) -> Option<String> {
        let badge = match self.member(handle) {
            Some(member) => member.badge,
            None => match self.0.row_named(handle)? {
                (object, false) => self.0.badge_worn_by(&object).map(str::to_string),
                // The build's own record wears no badge.
                (_, true) => None,
            },
        };
        badge.filter(|badge| !badge.is_empty())
    }

    fn near(&self, handle: &EntityId) -> Vec<EntityMatch> {
        let listing = self.0.listing(None);
        let unheld = numbered_handle(handle).filter(|_| self.0.resolved_object(handle).is_none());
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
