//! **A thing's scan, put into the shapes the port serves**: the entity, the
//! claims homed on it and the claims a merge left unmapped. Pure: the State is
//! all it reads. The entity and each claim come from the State's one projection
//! of each ([`State::entity`], [`State::fact`]). The prose of the page rides on
//! the object as metadata, and the owner is none.

use std::collections::{HashMap, HashSet};

use super::super::{ClaimBody, State};
use crate::log::ObjectId;
use crate::memory::graph::Direction;
use crate::memory::mention;
use crate::memory::search::DocScan;
use crate::memory::unmapped::UnmappedClaim;
use crate::memory::{Edge, EntityId, FactAddress, FactId, types::DeclaredType};

impl State {
    /// **The handle an object is served under**: the one it wore itself, else the
    /// first of the handles that answer to it, else the id.
    fn served_handle(&self, object: &ObjectId) -> EntityId {
        self.handle_of(object)
            .unwrap_or_else(|| EntityId(object.0.clone()))
    }

    /// **Whether a thing's page holds anything**, read off the thing's own row: no
    /// document is built for the question. `false` for a thing the State does not
    /// hold.
    pub fn has_prose(&self, object: &ObjectId) -> bool {
        self.objects
            .get(object)
            .and_then(|body| body.metadata.get("prose"))
            .is_some_and(|prose| !prose.trim().is_empty())
            || !self.supplied_prose(object).trim().is_empty()
    }

    /// **The things that hold a record pointing at a thing, or a record worked out
    /// from one of its claims**, each once, in handle order. What a merge or a
    /// rename of the thing can change in what those things serve.
    pub fn holders_of(&self, target: &crate::memory::EntityId) -> Vec<EntityId> {
        let mut holders: std::collections::BTreeSet<EntityId> = self
            .referring(target)
            .into_iter()
            .map(|fact| fact.address().home)
            .collect();
        if let Some(object) = self.resolve(&target.0) {
            let claims = self.records_homed_on(object);
            for record in &claims {
                for built in self.records_built_on(record) {
                    if let Some(fact) = self.fact(built) {
                        holders.insert(fact.address().home);
                    }
                }
            }
            // A thing filed under it, or under a thing folded into it, serves the
            // handle it wears as its parent.
            let root = self.survivor(object);
            for (child, body) in &self.objects {
                if body
                    .parent
                    .as_ref()
                    .is_some_and(|parent| self.survivor(parent) == root)
                    && let Some(handle) = self.handle_of(child)
                {
                    holders.insert(handle);
                }
            }
            // A page that mentions the thing, or a thing folded into it, stores the
            // badge of what it mentions, so a rename or a merge changes the page a
            // reader is served: one pass over the pages, paid by a merge or a rename
            // and never by a read.
            let marks: Vec<String> = std::iter::once(root)
                .chain(self.folded_under.get(root).into_iter().flatten())
                .filter_map(|thing| self.objects.get(thing)?.metadata.get("badge"))
                .map(|badge| format!("{}{badge}", crate::memory::mention::MARK))
                .collect();
            for (page, body) in &self.objects {
                if body
                    .metadata
                    .get(crate::log::claims::entity_write::PROSE)
                    .is_some_and(|prose| marks.iter().any(|mark| prose.contains(mark.as_str())))
                    && let Some(handle) = self.handle_of(page)
                {
                    holders.insert(handle);
                }
            }
            // A claim that mentions it in its words or its details stores the badge
            // too, and no index of the records names it.
            for (record, held) in &self.records {
                let says = |text: &str| marks.iter().any(|mark| text.contains(mark.as_str()));
                if (says(&held.claim.content) || held.claim.details.as_deref().is_some_and(says))
                    && let Some(fact) = self.fact(record)
                {
                    holders.insert(fact.address().home);
                }
            }
            // A claim that stands for one of the thing's claims names it in its mark,
            // which no index holds: one pass over the records, paid by a merge or a
            // rename and never by a read.
            for (record, held) in &self.records {
                if held
                    .claim
                    .stands_for
                    .iter()
                    .any(|marked| claims.contains(&marked))
                    && let Some(fact) = self.fact(record)
                {
                    holders.insert(fact.address().home);
                }
            }
        }
        holders.into_iter().collect()
    }

    /// **The edges the claims homed on a thing draw**, each once, in the order the thing
    /// serves its claims. A handle the thing is no longer served under draws none: the page
    /// a merge left behind holds no claims.
    pub fn edges_drawn_by(&self, handle: &EntityId) -> Vec<Edge> {
        let served = self.entity(handle).is_some();
        let Some(home) = self.resolve(&handle.0).filter(|_| served) else {
            return Vec::new();
        };
        let mut claims: Vec<_> = self
            .records_homed_on(home)
            .into_iter()
            .filter_map(|record| self.records.get(record))
            .map(|held| &held.claim)
            .filter(|claim| claim.home == *home && claim.edge.is_some())
            .collect();
        claims.sort_by(|a, b| crate::memory::claim_label_order(&a.label, &b.label));
        let mut edges = Vec::new();
        for edge in claims.into_iter().filter_map(|claim| self.edge_of(claim)) {
            if !edges.contains(&edge) {
                edges.push(edge);
            }
        }
        edges
    }

    /// **A claim a merge left behind**, under the handle the folded thing answers to
    /// now, with the number of the merge that folded it.
    fn left_unmapped(&self, claim: &ClaimBody) -> UnmappedClaim {
        let home = &claim.home;
        let merge = self.merge_log.iter().find(|entry| &entry.folded == home);
        UnmappedClaim {
            address: FactAddress::new(self.handle_worn_by(home), FactId(claim.label.clone())),
            merge_no: merge.map_or(0, |entry| entry.number),
        }
    }

    /// **The things that can link to or from `root`** within `depth` links and the
    /// one past them, by every claim and every write that names a thing. An older
    /// write or a retracted claim may admit a thing that links no longer: the walk
    /// decides the links from the documents.
    pub(in crate::log::claims) fn linked(
        &self,
        root: &ObjectId,
        depth: usize,
        direction: Direction,
    ) -> HashSet<ObjectId> {
        // A name starts with `@`, so words without one name nothing.
        let naming = |c: &ClaimBody| {
            c.content.contains('@') || c.details.as_deref().is_some_and(|d| d.contains('@'))
        };
        let kinds = self.kind_set();
        // Each thing to what lies one link from it, going `direction`.
        let mut next: HashMap<ObjectId, Vec<ObjectId>> = HashMap::new();
        let mut link = |from: &ObjectId, to: &ObjectId| {
            let (at, other) = match direction {
                Direction::In => (to, from),
                Direction::Out => (from, to),
            };
            next.entry(at.clone()).or_default().push(other.clone());
        };
        for (_, held) in self.all_records() {
            let claim = &held.claim;
            // The names are read and not rendered: rendering looks each one up in
            // a list of every thing any claim names.
            let named = if naming(claim) {
                #[cfg(test)]
                Self::note_words();
                let words = std::iter::once(claim.content.as_str()).chain(claim.details.as_deref());
                mention::wanted_by(&kinds, &words.collect::<Vec<_>>())
            } else {
                Default::default()
            };
            let marked: Vec<ObjectId> = named.badges.into_iter().map(ObjectId).collect();
            // A walk reads `/N` after a handle as words, so the handle before it is named too.
            let typed = named.handles.iter().flat_map(|handle| {
                let before = handle.0.split_once('/').map(|(thing, _)| thing);
                std::iter::once(handle.0.as_str()).chain(before)
            });
            let targets = marked
                .iter()
                .chain(typed.filter_map(|handle| self.resolve(handle)))
                .chain(claim.edge.iter().map(|(_, object)| object))
                .chain(&claim.refs);
            for target in targets {
                link(self.survivor(&claim.home), self.survivor(target));
            }
        }
        for ((subject, _), writes) in &self.streams {
            for write in writes {
                let home = self.records.get(&write.record).map(|held| &held.claim.home);
                for target in &write.targets {
                    let from = std::iter::once(subject).chain(home);
                    for from in from {
                        link(self.survivor(from), self.survivor(target));
                    }
                }
            }
        }
        let mut found = HashSet::from([root.clone()]);
        let mut ring = vec![root.clone()];
        for _ in 0..=depth {
            ring = ring
                .iter()
                .flat_map(|at| next.get(at).into_iter().flatten())
                .filter(|to| found.insert((*to).clone()))
                .cloned()
                .collect();
        }
        found
    }

    /// **The claims of a thing that cannot be served**, listed in no event of the
    /// merge that left them under it: only these are built, and no claim of the
    /// thing is.
    pub fn unmapped_claims_of(&self, object: &ObjectId) -> Vec<UnmappedClaim> {
        let subject = self.survivor(object);
        let mut unmapped: Vec<_> = self
            .records_homed_on(subject)
            .into_iter()
            .filter_map(|id| self.records.get(id).map(|held| (id, held)))
            .filter(|(_, held)| held.claim.home != *subject)
            .collect();
        unmapped.sort_by(|a, b| {
            crate::memory::claim_label_order(&a.1.claim.label, &b.1.claim.label)
                .then_with(|| a.0.cmp(b.0))
        });
        unmapped
            .into_iter()
            .map(|(_, held)| self.left_unmapped(&held.claim))
            .collect()
    }

    /// The document at its own current handle, including a folded row's empty
    /// forwarding stub. Aliases and retired handles have no document of their own.
    /// `claims` says whether the thing's claims are built into it.
    pub fn document_scan_named(
        &self,
        handle: &EntityId,
        declared: &[DeclaredType],
        claims: bool,
    ) -> Option<DocScan> {
        let object = self.addresses.get(&handle.0)?;
        if self.own_handle_of(object).as_ref() != Some(handle) {
            return None;
        }
        let Some(survivor) = self.redirects.get(object) else {
            return self
                .graph_scan(object, declared, claims)
                .map(|(doc, _)| doc);
        };
        let body = self.objects.get(object)?;
        let mut entity = self.entity_row(body, handle.clone())?;
        entity.merged_into = Some(self.handle_worn_by(survivor));
        Some(DocScan {
            doc_id: object.0.clone(),
            title: entity.name.clone(),
            prose: body.metadata.get("prose").cloned().unwrap_or_default(),
            entity: Some(entity),
            facts: Vec::new(),
            fields: Default::default(),
            field_links: Default::default(),
            owner: None,
            unmapped: Vec::new(),
        })
    }

    /// **The document of one thing as its scan serves it**, from the State
    /// alone. `None` when the State holds no such thing.
    pub fn document_scan(&self, object: &ObjectId, declared: &[DeclaredType]) -> Option<DocScan> {
        self.graph_scan(object, declared, true).map(|(doc, _)| doc)
    }

    pub(crate) fn graph_scan(
        &self,
        object: &ObjectId,
        declared: &[DeclaredType],
        facts: bool,
    ) -> Option<(DocScan, usize)> {
        let thing = self.scan(object, declared)?;
        let facts_held = thing.claims.len();
        let handle = self.handle_of(&thing.object)?;
        let entity = self.entity(&handle)?;
        let facts = if facts {
            thing
                .claims
                .iter()
                .filter_map(|(record, _)| self.fact(record))
                .collect()
        } else {
            Vec::new()
        };
        let unmapped = thing
            .unmapped
            .iter()
            .map(|(_, held)| self.left_unmapped(&held.claim))
            .collect();
        Some((
            DocScan {
                doc_id: thing.object.0.clone(),
                title: entity.name.clone(),
                prose: self.layered_prose(
                    &thing.object,
                    thing.body.metadata.get("prose").map_or("", String::as_str),
                ),
                entity: Some(entity),
                facts,
                fields: thing.fields.clone(),
                field_links: thing
                    .field_links
                    .iter()
                    .map(|(key, objects)| {
                        (
                            key.clone(),
                            objects.iter().map(|o| self.served_handle(o)).collect(),
                        )
                    })
                    .collect(),
                owner: None,
                unmapped,
            },
            facts_held,
        ))
    }
}
