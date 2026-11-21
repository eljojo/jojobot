//! **The fake's entity writers emit their claims events**, so the claims State
//! the fake keeps holds the objects a capture is decided against.
//!
//! The fake chooses no event itself. It decodes its own record into the
//! domain's [`EntityRow`], hands it to `entity_change_events` with the change,
//! and applies what comes back with `State::apply`, as the seam does.

use super::*;
use crate::log::ObjectId;
use crate::log::claims::entity_change::{EntityChange, entity_change_events};
use crate::log::claims::import::EntityRow;

impl InMemoryMemory {
    /// **The prose of `row`**, which the fake keeps under the handle the thing was
    /// written under and never re-keys on a rename, as the real store keeps it in
    /// a column of the row. The handle the row wears now answers first, then the
    /// one it is being renamed from (its former-handle entry is written after the
    /// event), then the handles it has left, newest first.
    ///
    /// The former handles are read before the prose is, so no two locks are held
    /// at once.
    fn prose_of(&self, row: &Entity, renamed_from: Option<&EntityId>) -> String {
        let badge = row.badge.as_deref();
        let former: Vec<EntityId> = self
            .former_handles
            .lock()
            .expect("fake mutex poisoned")
            .iter()
            .filter(|held| Some(held.badge.as_str()) == badge)
            .map(|held| held.former.clone())
            .rev()
            .collect();
        let prose = self.prose.lock().expect("fake mutex poisoned");
        std::iter::once(row.id.clone())
            .chain(renamed_from.cloned())
            .chain(former)
            .find_map(|handle| prose.get(&handle).cloned())
            .unwrap_or_default()
    }

    /// **Emit the claims events of a change to `row`**, the entity as the fake
    /// stores it (its parent already the key it wears). The decode to the
    /// domain's row is storage, as the Dolt adapter's is; the choice of events
    /// is the domain's.
    pub(super) fn emit_entity_change(
        &self,
        row: &Entity,
        change: EntityChange<'_>,
        session: Option<&str>,
    ) {
        let renamed_from = match &change {
            EntityChange::Renamed { from, .. } => Some(EntityId((*from).to_string())),
            _ => None,
        };
        let prose = self.prose_of(row, renamed_from.as_ref());
        let decoded = EntityRow {
            key: ObjectId(row.badge.clone().unwrap_or_else(|| row.id.to_string())),
            handle: row.id.to_string(),
            kind: row.kind.as_token().to_string(),
            name: row.name.clone(),
            source: row.source.clone(),
            boot: Some(row.boot.as_token().to_string()),
            parent: row
                .parent
                .as_ref()
                .map(|parent| ObjectId(parent.to_string())),
            aliases: row.aliases.clone(),
            crm: row.crm.clone(),
            prose,
            badge: row.badge.clone(),
            archived: row
                .archived
                .as_ref()
                .map(|archived| (archived.reason.clone(), archived.at)),
            merged_into: None,
            taken_in: None,
        };
        // **The moment the write stamped the row**, which is the moment of its
        // event: the store has one moment for both.
        let stamped = EntityId(row.badge.clone().unwrap_or_else(|| row.id.to_string()));
        let at = self
            .entity_writes
            .lock()
            .expect("fake mutex poisoned")
            .iter()
            .rev()
            .find(|(held, _)| held == &stamped)
            .map(|(_, at)| *at)
            .unwrap_or_else(|| self.clock().now());
        let events = entity_change_events(&decoded, change, at, session.map(str::to_string));
        {
            let mut claims = self.claims.lock().expect("fake mutex poisoned");
            for event in &events {
                claims.apply(event);
            }
        }
        // TEMPORARY(9.3.5): slice F deletes the fake. A thing the build
        // supplies values for, created after the fake was told the supply, meets
        // them at the boot's next reconcile. The fake has no next boot, so it
        // reconciles when such a thing is written.
        let supplied = self.supplied.lock().expect("fake mutex poisoned").clone();
        if supplied.addresses().any(|address| address == &row.id) {
            self.bind_supplied_in_state(&supplied, jiff::civil::date(2026, 1, 1));
        }
    }

    /// **Emit the claims event of declaring `declared`**, unless the State already
    /// holds exactly that declaration for its name. The choice is the domain's
    /// (`type_declaration_events`); the fake applies what comes back, as the seam
    /// applies it.
    pub(super) fn emit_type_declaration(
        &self,
        declared: &crate::memory::types::DeclaredType,
        session: Option<&str>,
    ) {
        let mut claims = self.claims.lock().expect("fake mutex poisoned");
        let events = crate::log::claims::type_change::type_declaration_events(
            claims.declared(&ObjectId(declared.name.clone())),
            declared,
            self.clock().now(),
            session.map(str::to_string),
        );
        for event in &events {
            claims.apply(event);
        }
    }

    /// **Make the claims State hold a kind object for each kind the rows hold**, as
    /// the boot's reconcile does for a real store, so a read of the State and a read
    /// of the rows agree.
    pub(super) fn sync_kind_objects(&self) {
        let held = self.kinds.lock().unwrap().clone();
        let mut claims = self.claims.lock().expect("fake mutex poisoned");
        for event in crate::log::claims::import::kind_objects_of(&claims, &held) {
            claims.apply(&event);
        }
    }

    /// **Emit the claims event of reclaiming `kind`**, whose rows now hold no
    /// declaration. The choice is the domain's (`type_withdrawal_events`): one
    /// withdrawal when the State holds a declaration for the kind, and none when
    /// it holds nothing. The fake applies what comes back, as the seam does.
    pub(super) fn emit_type_withdrawal(&self, kind: &str) {
        let kind = ObjectId(kind.to_string());
        let mut claims = self.claims.lock().expect("fake mutex poisoned");
        let events = crate::log::claims::type_change::type_withdrawal_events(
            &kind,
            claims.declared(&kind),
            self.clock().now(),
            None,
        );
        for event in &events {
            claims.apply(event);
        }
    }

    /// **Bind the records the build supplies in the claims State**, as the boot's
    /// import and reconcile do for a real store: each is an object under its
    /// supply identity, answering at its handle, with the build's name and none of
    /// the operator's overlay. A case about what a reader serves for a record the
    /// State knows starts from this; without it the fake's State has never heard
    /// of one, which a served store's State has.
    pub fn bind_supplied_in_state(
        &self,
        supplied: &crate::memory::owned::Provisions,
        day: jiff::civil::Date,
    ) {
        let mut claims = self.claims.lock().expect("fake mutex poisoned");
        let events = crate::log::claims::supplied::reconcile(&claims, supplied, day);
        for event in &events {
            claims.apply(event);
        }
    }

    /// **Damage the merge chain of a thing as a log can hold it**: a merge whose
    /// folded and surviving objects are one. No verb makes one, so a case that wants
    /// a thing the State cannot serve stands it up here. A read of the thing is the
    /// store's to answer, and the State has no store to ask.
    pub fn damage_the_merge_chain_of(&self, entity: &EntityId) {
        let key = self.object_key(entity);
        let event = crate::log::claims::emit::merge(
            key.clone(),
            key,
            Vec::new(),
            Vec::new(),
            &Default::default(),
        );
        self.claims
            .lock()
            .expect("fake mutex poisoned")
            .apply(&event);
    }

    /// The claims State as the entity writers have left it.
    pub fn claims_state(&self) -> crate::log::claims::State {
        self.claims.lock().expect("fake mutex poisoned").clone()
    }
}

#[cfg(test)]
mod tests;
