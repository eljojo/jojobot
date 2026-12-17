//! **A thing's value parts, put into the shapes the port serves.** Each is b2's
//! read of the State; only the shape differs. Pure: the State is all it reads.

use std::collections::HashMap;

use super::{ObjectBody, ObjectVersion, Revision, State};
use crate::actor::Actor;
use crate::log::claims::{ClaimBody, FieldValue, KeyId, ObjectSnapshot};
use crate::log::{ObjectId, RecordId};
use crate::memory::{
    ClaimWrite, Edge, EdgeShape, EntityId, EntitySnapshot, EntityVersion, FactAddress, FactId,
    FieldAges, KeyTrails, types::DeclaredType,
};

/// The handle an object answers to now, or the id itself when it has none.
fn served(state: &State, object: &ObjectId) -> EntityId {
    state
        .handle_of(object)
        .unwrap_or_else(|| EntityId(object.0.clone()))
}

/// **The address a claim is served at now**: the handle of its home and its label.
fn address_of(state: &State, record: &RecordId) -> Option<FactAddress> {
    let Some(held) = state.records.get(record) else {
        // A record the State does not hold is served at the address it was filed under.
        return state.filed_address(record);
    };
    // **The claim as it stands now**, whose home and label a merge moved, and not
    // the claim as its last write left it: the store serves the relabelled address.
    let claim = &held.claim;
    Some(FactAddress::new(
        served(state, &claim.home),
        FactId(claim.label.clone()),
    ))
}

fn claim_write(state: &State, ordinal: usize, write: &Revision, current: &ClaimBody) -> ClaimWrite {
    let claim = write.body(current);
    // **An imported write's empty list is "not kept"**: the import wrote an empty
    // list for a write kept before the store recorded them, so the log cannot say it
    // pointed at nothing. Every other write, and an imported write that holds a
    // list, reads as kept.
    let imported = state.made_by_import(write.position);
    let kept = |list_is_empty: bool| !(imported && list_is_empty);
    ClaimWrite {
        ordinal,
        written_at: write.written_at,
        session: write.run.as_ref().map(|run| run.0.clone()),
        bot: write
            .actor
            .as_ref()
            .and_then(Actor::bot)
            .map(|bot| served(state, &ObjectId(bot.0.clone()))),
        content: claim.content.clone(),
        details: claim.details.clone(),
        provenance: claim.provenance,
        standing: claim.standing,
        status: claim.status,
        recorded_at: claim.recorded_at,
        happened_at: claim.happened_at,
        happened_through: claim.happened_through,
        edge: claim.edge.as_ref().and_then(|(shape, object)| {
            EdgeShape::from_token(shape).map(|shape| Edge {
                shape,
                object: served(state, object),
            })
        }),
        derived_from: claim
            .derived_from
            .as_ref()
            .and_then(|record| address_of(state, record)),
        stale_after: claim.stale_after,
        receipt: claim.receipt.clone(),
        app_stamp: claim.app.clone(),
        // By the handle each thing answers to now: the store resolves the mark of a
        // ref through a merge, so a ref to a thing a merge folded reads as its
        // survivor.
        refs: kept(claim.refs.is_empty())
            .then(|| claim.refs.iter().map(|o| served(state, o)).collect()),
        stands_for: kept(claim.stands_for.is_empty()).then(|| {
            claim
                .stands_for
                .iter()
                .filter_map(|record| address_of(state, record))
                .collect()
        }),
    }
}

fn snapshot(state: &State, body: &ObjectBody) -> EntitySnapshot {
    EntitySnapshot {
        kind: body.kind.0.clone(),
        name: body.name.clone(),
        source: body.source.clone(),
        crm: body.metadata.get("crm").cloned(),
        parent: body
            .parent
            .as_ref()
            .map(|parent| state.handle_worn_by(parent)),
        boot: body.boot.clone().unwrap_or_default(),
        archived_reason: body.metadata.get("archived_reason").cloned(),
        archived_at: body.metadata.get("archived_at").cloned(),
        merged_into: None,
        aliases: body.aliases.clone(),
        prose: body.metadata.get("prose").cloned().unwrap_or_default(),
    }
}

fn observed_snapshot(state: &State, snapshot: &ObjectSnapshot) -> EntitySnapshot {
    EntitySnapshot {
        kind: snapshot.kind.clone(),
        name: snapshot.name.clone(),
        source: snapshot.source.clone(),
        crm: snapshot.crm.clone(),
        parent: snapshot
            .parent
            .as_ref()
            .map(|parent| state.handle_worn_by(parent)),
        boot: snapshot.boot.clone(),
        archived_reason: snapshot.archived_reason.clone(),
        archived_at: snapshot.archived_at.clone(),
        merged_into: snapshot
            .merged_into
            .as_ref()
            .map(|survivor| served(state, survivor)),
        aliases: snapshot.aliases.clone(),
        prose: snapshot.prose.clone(),
    }
}

fn entity_version(state: &State, ordinal: usize, version: &ObjectVersion) -> EntityVersion {
    let mut body = snapshot(state, &version.body);
    body.merged_into = version.merged_into.as_ref().map(|into| served(state, into));
    EntityVersion {
        ordinal,
        thing: state.handle_worn_by(&version.thing),
        written_at: version.written_at,
        session: version.run.as_ref().map(|run| run.0.clone()),
        snapshot: Some(body),
    }
}

impl State {
    /// **The writes of each claim a merge left on the thing's object and no read
    /// serves as its own**, by the address the folded thing's own handle gives the
    /// claim. One chain for each such claim and nothing else built.
    pub fn unmapped_chains_of(&self, object: &ObjectId) -> HashMap<FactAddress, Vec<ClaimWrite>> {
        let subject = self.survivor(object);
        self.records_homed_on(subject)
            .into_iter()
            .filter_map(|record| Some((record, self.records.get(record)?)))
            .filter(|(_, held)| held.claim.home != *subject)
            .map(|(record, held)| {
                let address = FactAddress::new(
                    self.handle_worn_by(&held.claim.home),
                    FactId(held.claim.label.clone()),
                );
                (address, self.chain_of(record))
            })
            .collect()
    }

    /// **One claim's writes, oldest first**, the last being the claim now.
    pub(in crate::log::claims) fn chain_of(&self, record: &RecordId) -> Vec<ClaimWrite> {
        #[cfg(test)]
        State::note_chain();
        self.claim_history(record)
            .iter()
            .enumerate()
            .map(|(at, write)| claim_write(self, at + 1, write, &self.records[record].claim))
            .collect()
    }

    /// **The record of the claim at `label` on `object`**, found among the claims
    /// homed on the thing and no other.
    fn record_at(&self, object: &ObjectId, label: &FactId) -> Option<&RecordId> {
        let subject = self.survivor(object);
        self.records_homed_on(subject).into_iter().find(|record| {
            self.records
                .get(*record)
                .is_some_and(|held| held.claim.home == *subject && held.claim.label == label.0)
        })
    }

    /// **The writes of the one claim at `label` on `object`**, built for that claim
    /// and for no other. `None` when the thing holds no such claim.
    pub fn claim_chain_of(&self, object: &ObjectId, label: &FactId) -> Option<Vec<ClaimWrite>> {
        Some(self.chain_of(self.record_at(object, label)?))
    }

    /// **The writes of every claim homed on the thing**, each claim by its label:
    /// one chain for each claim and nothing else built.
    pub fn claim_chains_of(&self, object: &ObjectId) -> HashMap<FactId, Vec<ClaimWrite>> {
        if self.redirects.contains_key(object) {
            return HashMap::new();
        }
        let subject = self.survivor(object);
        self.records_homed_on(subject)
            .into_iter()
            .filter_map(|record| Some((record, self.records.get(record)?)))
            .filter(|(_, held)| held.claim.home == *subject)
            .map(|(record, held)| (FactId(held.claim.label.clone()), self.chain_of(record)))
            .collect()
    }

    /// **A thing's key trails as the port serves them**: the homes of the writes
    /// are the handles their things answer to now.
    pub fn key_trails_served(&self, object: &ObjectId) -> KeyTrails {
        if self.redirects.contains_key(object) {
            return KeyTrails {
                history: Default::default(),
                kept_off: Default::default(),
                record_writes: Vec::new(),
            };
        }
        let mut trails = self.key_trails(object);
        for write in trails.history.values_mut().flatten() {
            write.fact.home = served(self, &ObjectId(write.fact.home.0.clone()));
        }
        trails
    }

    /// **The writes of one key on a thing**, oldest first, built for that key and
    /// for no other.
    pub fn key_history(&self, object: &ObjectId, key: &str) -> Vec<crate::memory::FieldWrite> {
        if self.redirects.contains_key(object) {
            return Vec::new();
        }
        let stream = self.streams.get(&(object.clone(), KeyId(key.to_string())));
        #[cfg(test)]
        if stream.is_some() {
            super::apply_cost_tests::note(2);
        }
        let mut writes: Vec<_> = stream
            .into_iter()
            .flatten()
            .filter(|write| crate::memory::reaches_the_thing(write.class))
            .collect();
        writes.sort_by_key(|write| write.ordinal);
        writes
            .into_iter()
            .filter_map(|write| {
                let record = self.records.get(&write.record)?;
                let value = match &write.write {
                    FieldValue::Set(value) => Some(self.forwarded_value(value)),
                    FieldValue::Clear | FieldValue::Removed => None,
                };
                let mut write = self.history_write(write, record, value);
                write.fact.home = served(self, &ObjectId(write.fact.home.0.clone()));
                Some(write)
            })
            .collect()
    }

    /// **The keys the claim at `label` keeps off its thing**: its newest write of
    /// the key, unless a later one took the key off, was made under a class that
    /// does not reach the thing. Read from that claim's own writes.
    pub fn keys_kept_off(
        &self,
        object: &ObjectId,
        label: &FactId,
    ) -> std::collections::BTreeSet<String> {
        let original = self.record_at_origin(object, &label.0).or_else(|| {
            let imported = super::super::import::record_id(object, &label.0);
            self.records.contains_key(&imported).then_some(imported)
        });
        let Some(record) = (if self.redirects.contains_key(object) {
            original.as_ref()
        } else {
            self.record_at(object, label)
        }) else {
            return Default::default();
        };
        let mut kept = std::collections::BTreeSet::new();
        for (subject, key) in self.streams_written_by(record) {
            let Some(write) = self.newest_write(record, &subject, &key) else {
                continue;
            };
            #[cfg(test)]
            super::apply_cost_tests::note(0);
            if matches!(write.write, FieldValue::Set(_))
                && !crate::memory::reaches_the_thing(write.class)
            {
                kept.insert(key.0.clone());
            }
        }
        kept
    }

    /// **A thing's field ages**: the newest change of the thing and when each held
    /// key was last set. No scan of the thing is built.
    pub fn field_ages_of(&self, object: &ObjectId, declared: &[DeclaredType]) -> FieldAges {
        if self.redirects.contains_key(object) {
            // The folded row serves no claims or fields. Later edits of a moved
            // claim therefore change its survivor, not this forwarding stub.
            let own = self
                .own_entity_versions(object)
                .into_iter()
                .filter_map(|version| version.written_at)
                .chain(
                    self.own_observed(object)
                        .into_iter()
                        .filter_map(|write| write.source_time),
                );
            return FieldAges {
                newest: own.max(),
                keys: Default::default(),
            };
        }
        FieldAges {
            newest: self.newest_change(object),
            keys: self
                .held_since(object, declared)
                .into_iter()
                .filter(|(key, _)| !crate::memory::owned::is_overlay_key(key))
                .collect(),
        }
    }

    /// **The versions of a thing's own row**, in the order they happened.
    pub fn entity_versions_of(&self, object: &ObjectId) -> Vec<EntityVersion> {
        let mut versions: Vec<EntityVersion> = self
            .observed_chain(object)
            .into_iter()
            .filter(|(thing, _)| self.folded_through(thing, object))
            .map(|(thing, write)| EntityVersion {
                ordinal: 0,
                thing: self.handle_worn_by(thing),
                written_at: write.source_time,
                session: write.run.as_ref().map(|run| run.0.clone()),
                snapshot: write
                    .snapshot
                    .as_ref()
                    .map(|snapshot| observed_snapshot(self, snapshot)),
            })
            .chain(
                self.entity_versions(object)
                    .into_iter()
                    .filter(|version| self.folded_through(&version.thing, object))
                    .map(|version| entity_version(self, 0, version)),
            )
            .collect();
        // In the order they happened, the store's own order: a version nobody
        // stamped sorts first, and equal moments keep the order they were gathered
        // in. The ordinal is this list's own count.
        versions.sort_by_key(|version| version.written_at);
        versions
            .into_iter()
            .enumerate()
            .map(|(at, version)| EntityVersion {
                ordinal: at + 1,
                ..version
            })
            .collect()
    }
}
