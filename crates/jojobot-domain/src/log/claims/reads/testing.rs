//! What only the cases call.

use super::*;
use crate::log::claims::{ObjectVersion, Retirement};
use crate::memory::search::DocScan;
use crate::memory::{ClaimWrite, KeyTrails, MergeEvent, RecordFieldWrite};

/// **One thing as the store's scan serves it, in the State's own terms**: the
/// object as it stands, the claims homed on it, what it holds, and the objects
/// the held values point at. The prose of the page, the store's document id and
/// the owner are not in the State; the shell supplies them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThingScan<'a> {
    pub object: ObjectId,
    pub body: &'a ObjectBody,
    /// The claims homed on the thing, every status, ordered by the number of
    /// the label and then the label.
    pub claims: Vec<(&'a RecordId, &'a Record)>,
    /// **The claims a merge left under the home of a folded thing and listed in
    /// no moved record**: the thing cannot serve them as its own, and they are
    /// named here, never dropped. They may share a label with a claim above.
    pub unmapped: Vec<(&'a RecordId, &'a Record)>,
    pub fields: BTreeMap<String, String>,
    /// For each held key, the objects its holding write pointed at when it was
    /// written, followed to their merge survivors. A key with none is absent.
    pub field_links: BTreeMap<String, Vec<ObjectId>>,
}

impl State {
    /// A thing as its scan serves it. A thing the State does not hold has none.
    pub fn scan(&self, subject: &ObjectId, declared: &[DeclaredType]) -> Option<ThingScan<'_>> {
        #[cfg(test)]
        State::note_scan();
        let subject = self.survivor(subject);
        let body = self.objects.get(subject)?;
        let (claims, unmapped) = self.claims_on(subject);
        Some(ThingScan {
            object: subject.clone(),
            body,
            claims,
            unmapped,
            fields: self.fields_served(subject, declared),
            field_links: self.held_targets(subject),
        })
    }

    /// The document of the thing an object stands for, its fields folded under `declared`.
    pub fn document_scan(&self, object: &ObjectId, declared: &[DeclaredType]) -> Option<DocScan> {
        let object = self.survivor(object);
        let mut document = self.document(object, true)?;
        document.fields = self.fields_served(object, declared);
        Some(document)
    }

    /// The things a browse offers that a merge loop damaged.
    pub fn declined_among(&self, kind: Option<memory::EntityKind>) -> Vec<EntityId> {
        let browsed = self.browse(kind);
        let damaged = browsed.filter(|(object, _)| self.readable(object).is_err());
        damaged.map(|(_, handle)| EntityId(handle.into())).collect()
    }

    /// The merges that folded a thing or folded something into it, by any name of the thing.
    pub fn merge_events_of(&self, spelling: &EntityId) -> Vec<MergeEvent> {
        let named = self.thing_named(spelling);
        named.map_or_else(Vec::new, |(_, own)| self.merge_events(Some(&own)))
    }

    /// The writes of every claim homed on a thing, by the claim's identity.
    pub fn claim_histories(
        &self,
        subject: &ObjectId,
    ) -> BTreeMap<&RecordId, &super::super::SharedList<Revision>> {
        let claims = self.records_homed_on(subject).into_iter();
        claims
            .map(|record| (record, self.claim_history(record)))
            .collect()
    }

    /// Every write of a thing's own row, and of every thing folded into it, in the order they
    /// were made.
    pub fn entity_versions(&self, subject: &ObjectId) -> Vec<&ObjectVersion> {
        let subject = self.survivor(subject);
        let mut versions: Vec<&ObjectVersion> = std::iter::once(subject)
            .chain(self.folded_under.get(subject).into_iter().flatten())
            .filter_map(|object| self.versions.get(object))
            .flatten()
            .collect();
        versions.sort_by_key(|version| version.seq);
        versions
    }

    /// The writes of the one claim at `label` on a thing.
    pub fn claim_chain_of(&self, object: &ObjectId, label: &FactId) -> Option<Vec<ClaimWrite>> {
        let record = self.record_at(self.survivor(object), &label.0)?;
        Some(self.chain_of(record))
    }

    /// The keys the claim at `label` on this very object keeps off its thing.
    pub fn keys_kept_off(
        &self,
        object: &ObjectId,
        label: &FactId,
    ) -> std::collections::BTreeSet<String> {
        let record = self.record_at(object, &label.0);
        record.map_or_else(Default::default, |record| self.keys_kept(record))
    }

    /// **The handles things no longer wear**, each with the badge of the thing that
    /// wore it and the day it stopped being current: by handle, and for one handle
    /// the latest retirement first.
    pub fn former_handles(&self) -> Vec<memory::FormerHandle> {
        let mut formers: Vec<&Retirement> = self.retirements.iter().rev().collect();
        // Stable, so for one handle the latest retirement stays first.
        formers.sort_by(|a, b| a.address.cmp(&b.address));
        formers
            .into_iter()
            .map(|retired| memory::FormerHandle {
                former: EntityId(retired.address.clone()),
                badge: retired.object.0.clone(),
                changed_at: retired.day,
            })
            .collect()
    }

    /// **The merges the State holds, as the port serves them**, in the order they
    /// were made. With a handle, only the merges that folded that thing or folded
    /// something into it.
    pub fn merge_events(&self, entity: Option<&EntityId>) -> Vec<memory::MergeEvent> {
        self.merge_log
            .iter()
            // The sides of a merge are the two things it joined, by the handle
            // each wore: a thing folded in by a later merge is not a side of this.
            .filter(|entry| {
                entity.is_none_or(|handle| {
                    self.handle_worn_by(&entry.folded) == *handle
                        || self.handle_worn_by(&entry.survivor) == *handle
                })
            })
            .map(|entry| memory::MergeEvent {
                folded: self.handle_worn_by(&entry.folded),
                survivor: self.handle_worn_by(&entry.survivor),
                merged_at: entry.at.unwrap_or(Timestamp::UNIX_EPOCH),
                session: entry.run.as_ref().map(|run| run.0.clone()),
                claims: entry
                    .relabelled
                    .iter()
                    .map(|(old, new)| (FactId(old.clone()), FactId(new.clone())))
                    .collect(),
            })
            .collect()
    }

    /// **Every write on a thing, by its key.** A write that reaches the thing is in the key's
    /// trail. One that stays on its claim is kept with its moment, and the key is kept off the
    /// thing by that claim while its newest write is such a one. A write whose claim the State
    /// does not hold is left out, and a thing folded into another has none.
    pub fn key_trails(&self, object: &ObjectId) -> KeyTrails {
        let mut trails = KeyTrails::default();
        if self.redirects.contains_key(object) {
            return trails;
        }
        for (key, stream) in self.streams_of(object) {
            for (write, record) in self.in_order(stream) {
                if memory::reaches_the_thing(write.class) {
                    let trail = trails.history.entry(key.0.clone()).or_default();
                    trail.push(self.history_write(write, record));
                    continue;
                }
                #[cfg(test)]
                apply_cost_tests::note(3);
                trails.record_writes.push(RecordFieldWrite {
                    fact: FactId(record.claim.label.clone()),
                    key: key.0.clone(),
                    ordinal: write.ordinal,
                    value: self.value_of(write),
                    written_at: write.written_at,
                });
            }
        }
        for (record, held) in self.claims_on(object).0 {
            let kept = self.keys_kept(record);
            if !kept.is_empty() {
                let label = FactId(held.claim.label.clone());
                trails.kept_off.insert(label, kept);
            }
        }
        trails
    }
}
