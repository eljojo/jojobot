//! **What was written of a thing, put into the shapes a reader is served**: every wording of a claim,
//! every version of the thing's own row, and when each of its keys was last set. Pure: the State is
//! all it reads.

use std::collections::HashMap;

use super::{ObjectBody, Revision, State};
use crate::actor::Actor;
use crate::log::claims::{ClaimBody, ObjectSnapshot};
use crate::log::{ObjectId, RecordId, RunId};
use crate::memory::{
    ClaimWrite, EntitySnapshot, EntityVersion, FactId, FieldAges, types::DeclaredType,
};

#[cfg(any(test, feature = "testing"))]
mod testing;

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
            .map(|bot| state.called(&ObjectId(bot.0.clone()))),
        content: claim.content.clone(),
        details: claim.details.clone(),
        provenance: claim.provenance,
        standing: claim.standing,
        status: claim.status,
        recorded_at: claim.recorded_at,
        attributes: claim.attributes.clone(),
        edge: state.edge_of(claim),
        derived_from: (claim.derived_from.as_ref()).and_then(|source| state.address_of(source)),
        receipt: claim.receipt.clone(),
        app_stamp: claim.app.clone(),
        // By the handle each thing answers to now: the store resolves the mark of a
        // ref through a merge, so a ref to a thing a merge folded reads as its
        // survivor.
        refs: kept(claim.refs.is_empty()).then(|| {
            claim
                .refs
                .iter()
                .map(|object| state.called(object))
                .collect()
        }),
        stands_for: kept(claim.stands_for.is_empty()).then(|| {
            let sources = claim.stands_for.iter();
            sources
                .filter_map(|source| state.address_of(source))
                .collect()
        }),
    }
}

/// A row as the import's own snapshots spell one.
fn snapshot_of(body: &ObjectBody, merged_into: Option<&ObjectId>) -> ObjectSnapshot {
    let kept = |key: &str| body.metadata.get(key).cloned();
    ObjectSnapshot {
        kind: body.kind.0.clone(),
        name: body.name.clone(),
        source: body.source.clone(),
        crm: kept("crm"),
        parent: body.parent.clone(),
        boot: body.boot.clone().unwrap_or_default(),
        archived_reason: kept("archived_reason"),
        archived_at: kept("archived_at"),
        merged_into: merged_into.cloned(),
        aliases: body.aliases.clone(),
        prose: kept("prose").unwrap_or_default(),
    }
}

fn served(state: &State, row: ObjectSnapshot) -> EntitySnapshot {
    EntitySnapshot {
        kind: row.kind,
        name: row.name,
        source: row.source,
        crm: row.crm,
        parent: row.parent.map(|parent| state.handle_worn_by(&parent)),
        boot: row.boot,
        archived_reason: row.archived_reason,
        archived_at: row.archived_at,
        merged_into: row.merged_into.map(|survivor| state.called(&survivor)),
        aliases: row.aliases,
        prose: row.prose,
    }
}

impl State {
    /// **One claim's writes, oldest first**, the last being the claim now.
    pub(in crate::log::claims) fn chain_of(&self, record: &RecordId) -> Vec<ClaimWrite> {
        #[cfg(test)]
        State::note_chain();
        let Some(held) = self.records.get(record) else {
            return Vec::new();
        };
        let writes = held.history.iter().enumerate();
        writes
            .map(|(at, write)| claim_write(self, at + 1, write, &held.claim))
            .collect()
    }

    /// The writes of every claim of a thing, by the claim's label.
    pub fn claim_chains_of(&self, object: &ObjectId) -> HashMap<FactId, Vec<ClaimWrite>> {
        if self.redirects.contains_key(object) {
            return HashMap::new();
        }
        let (claims, _) = self.claims_on(object);
        let chain = |(id, held): (&RecordId, &super::Record)| {
            (FactId(held.claim.label.clone()), self.chain_of(id))
        };
        claims.into_iter().map(chain).collect()
    }

    /// **A thing's field ages**: the newest change of the thing and when each held
    /// key was last set. No scan of the thing is built.
    pub fn field_ages_of(&self, object: &ObjectId, declared: &[DeclaredType]) -> FieldAges {
        if self.redirects.contains_key(object) {
            // The folded row serves no claims or fields. Later edits of a moved
            // claim therefore change its survivor, not this forwarding stub.
            return FieldAges {
                newest: self.own_moments(object).max(),
                keys: Default::default(),
            };
        }
        let mut keys = self.held_since(object, declared);
        keys.retain(|key, _| !crate::memory::owned::is_overlay_key(key));
        FieldAges {
            newest: self.newest_change(object),
            keys: keys.into_iter().collect(),
        }
    }

    /// **The versions of a thing's own row**, and of the row of each thing folded into it until
    /// that merge, in the order they happened.
    pub fn entity_versions_of(&self, object: &ObjectId) -> Vec<EntityVersion> {
        let root = self.survivor(object);
        let folded = self.folded_under.get(root).into_iter().flatten();
        let rows = || {
            let rows = std::iter::once(root).chain(folded.clone());
            rows.filter(|thing| self.folded_through(thing, object))
        };
        let version = |thing: &ObjectId, written_at, run: &Option<RunId>, row| EntityVersion {
            ordinal: 0,
            thing: self.handle_worn_by(thing),
            written_at,
            session: run.as_ref().map(|run| run.0.clone()),
            snapshot: row,
        };
        let observed = rows().filter_map(|thing| Some((thing, self.observed.get(thing)?)));
        let observed = observed.flat_map(|(thing, writes)| {
            writes.iter().map(move |write| {
                let row = write.snapshot.clone().map(|row| served(self, row));
                version(thing, write.source_time, &write.run, row)
            })
        });
        let mut versions: Vec<EntityVersion> = observed.collect();
        let mut held: Vec<_> = rows()
            .filter_map(|thing| self.versions.get(thing))
            .flatten()
            .collect();
        held.sort_by_key(|write| write.seq);
        versions.extend(held.into_iter().map(|write| {
            let row = snapshot_of(&write.body, write.merged_into.as_ref());
            let row = Some(served(self, row));
            version(&write.thing, write.written_at, &write.run, row)
        }));
        // In the order they happened, the store's own order: a version nobody
        // stamped sorts first, and equal moments keep the order they were gathered
        // in. The ordinal is this list's own count.
        versions.sort_by_key(|version| version.written_at);
        for (at, version) in versions.iter_mut().enumerate() {
            version.ordinal = at + 1;
        }
        versions
    }
}
