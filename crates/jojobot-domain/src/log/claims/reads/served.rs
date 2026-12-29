//! **A thing's document, put into the shape a reader is served**: the entity, the claims on it, what
//! it holds and the claims a merge left unmapped. Pure: the State is all it reads. The entity and
//! each claim come from the State's one projection of each ([`State::row_worn_by`],
//! [`State::fact`]). The owner is none.

use super::super::{ClaimBody, State};
use crate::log::ObjectId;
use crate::memory::search::DocScan;
use crate::memory::unmapped::UnmappedClaim;
use crate::memory::{Edge, EntityId, FactAddress, FactId};

impl State {
    /// **The document of one thing**, with its claims when they are asked for. A thing folded into
    /// another keeps its own page, under the handle it wore, and holds nothing. `None` when the
    /// State holds no such thing.
    pub(in crate::log::claims) fn document(
        &self,
        object: &ObjectId,
        claims: bool,
    ) -> Option<DocScan> {
        #[cfg(test)]
        State::note_scan();
        let entity = self.row_worn_by(object)?;
        let own = self.objects.get(object)?.metadata.get("prose");
        let own = own.map_or("", String::as_str);
        let mut document = DocScan {
            doc_id: object.0.clone(),
            title: entity.name.clone(),
            prose: own.to_string(),
            entity: Some(entity),
            facts: Vec::new(),
            fields: Default::default(),
            field_links: Default::default(),
            owner: None,
            unmapped: Vec::new(),
        };
        if self.redirects.contains_key(object) {
            return Some(document);
        }
        document.prose = self.layered_prose(object, own);
        document.fields = self.fields_served(object, &self.declared_types_shared());
        let links = self.held_targets(object).into_iter();
        document.field_links = links
            .map(|(key, held)| (key, held.iter().map(|to| self.called(to)).collect()))
            .collect();
        let (own, unmapped) = self.claims_on(object);
        if claims {
            document.facts = own.iter().filter_map(|(id, _)| self.fact(id)).collect();
        }
        let unmapped = unmapped.iter();
        document.unmapped = unmapped
            .map(|(_, held)| self.left_unmapped(&held.claim))
            .collect();
        Some(document)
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

    /// **The edges the claims homed on a thing draw**, each once, in the order the thing
    /// serves its claims. A handle the thing is no longer served under draws none: the page
    /// a merge left behind holds no claims.
    pub fn edges_drawn_by(&self, handle: &EntityId) -> Vec<Edge> {
        let home = self.resolve(&handle.0);
        let home = home.filter(|home| self.own_handle_str(home) == Some(handle.as_str()));
        let mut edges = Vec::new();
        for (_, held) in home.map_or_else(Vec::new, |home| self.claims_on(home).0) {
            edges.extend(
                self.edge_of(&held.claim)
                    .filter(|edge| !edges.contains(edge)),
            );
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

    /// **The claims of a thing that cannot be served**, listed in no event of the
    /// merge that left them under it: only these are built, and no claim of the
    /// thing is.
    pub fn unmapped_claims_of(&self, object: &ObjectId) -> Vec<UnmappedClaim> {
        let (_, unmapped) = self.claims_on(object);
        let unmapped = unmapped.into_iter();
        unmapped
            .map(|(_, held)| self.left_unmapped(&held.claim))
            .collect()
    }
}
