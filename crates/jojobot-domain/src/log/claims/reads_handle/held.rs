use super::*;
use crate::log::RecordId;
use crate::log::claims::FieldValue;
use crate::memory::mention;
use jiff::Timestamp;
use std::collections::{BTreeSet, HashMap};

/// **How a thing stands**, to be compared with how it stood: it moves when the thing is written.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct EntityHeld {
    /// The moment the store took in the newest write about the thing: its fields, its records of
    /// any status and its own row. None for a thing nobody has written to.
    pub own: Option<Timestamp>,
    /// The newest such moment of anything the thing's served text is worked out from, which
    /// `own` never counts: a renamed thing its field names, the work its list's entries link, the
    /// things that point at it.
    pub around: Option<Timestamp>,
    /// The counts a read of a parent carries, which moving a child changes with no write to the
    /// parent.
    pub children: memory::graph::ChildCounts,
    pub all_descendants: usize,
}

/// **How a claim stands**, to be compared with how it stood.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ClaimHeld {
    pub writes: usize,
    pub status: String,
    /// The same of the claim it was derived from, which it reads the standing of.
    pub source: Option<(usize, String)>,
    /// The newest moment of anything the claim names in its served words, note, edge, refs and
    /// field values: a target renamed since is served under its new name with no write to the
    /// claim.
    pub around: Option<Timestamp>,
}

impl State {
    /// A keyed version read does not build a claim's history or its home.
    pub fn claim_held(&self, address: &FactAddress) -> Result<ClaimHeld, MemoryError> {
        let id = self.claim_named(address)?;
        let held = &self.records[id];
        let source = held
            .claim
            .derived_from
            .as_ref()
            .and_then(|id| self.records.get(id))
            .map(|held| (held.history.len(), held.claim.status.as_token().into()));
        let mut sources = BTreeSet::new();
        let served = self.fact(id).filter(|fact| fact.address() == *address);
        for fact in self.claims_read(served.into_iter().collect()) {
            let kinds = self.kind_set();
            sources.extend(fact.field_links.values().flatten().cloned());
            sources.extend(fact.refs);
            sources.extend(fact.edge.map(|edge| edge.object));
            for value in fact.fields.values() {
                sources.extend(memory::handles_in_value(&kinds, value));
            }
            let (words, note) =
                mention::followable_words(&kinds, &fact.content, fact.details.as_deref());
            sources.extend(words.into_iter().chain(note).map(|(_, handle)| handle));
        }
        let newest = |source| {
            self.resolved_object(&source)
                .and_then(|it| self.newest_change(it))
        };
        Ok(ClaimHeld {
            writes: held.history.len(),
            status: held.claim.status.as_token().into(),
            source,
            around: sources.into_iter().filter_map(newest).max(),
        })
    }

    /// **A claim's own part of [`State::claim_held`]**: how many writes it has and its status.
    pub fn claim_own(&self, address: &FactAddress) -> Result<(usize, &str), MemoryError> {
        let held = &self.records[self.claim_named(address)?];
        Ok((held.history.len(), held.claim.status.as_token()))
    }

    /// **A thing's own part of [`State::entity_held`]**: the newest write about it.
    pub fn entity_own(&self, handle: &EntityId) -> Result<Option<Timestamp>, MemoryError> {
        Ok(self.newest_change(self.known(handle)?))
    }

    /// **What a thing's served text is worked out from**, by identity, with no claim built: what
    /// its page, its claims and its keys name, the things that point at it, and for a list the
    /// things that hold what was worked out from its claims. A claim counts whatever its status,
    /// as the list shows it.
    fn held_sources(&self, object: &ObjectId) -> BTreeSet<EntityId> {
        let kinds = self.kind_set();
        let (mut targets, mut badges) = (BTreeSet::new(), BTreeSet::new());
        let mut handles = BTreeSet::new();
        let mut name = |texts: &[&str]| {
            let (marked, typed) = mention::named_in_texts(&kinds, texts);
            badges.extend(marked.into_iter().map(ObjectId));
            handles.extend(typed);
        };
        let page = ["archived_reason", "prose"].map(|key| self.objects[object].metadata.get(key));
        let page: Vec<&str> = page.into_iter().flatten().map(String::as_str).collect();
        name(&page);
        let list = self.is_a(object, EntityKind::LIST);
        for (record, held) in self.claims_on(object).0 {
            let claim = &held.claim;
            targets.extend(claim.refs.iter().cloned());
            targets.extend(claim.edge.iter().map(|(_, target)| target.clone()));
            let words = std::iter::once(claim.content.as_str()).chain(claim.details.as_deref());
            name(&words.collect::<Vec<_>>());
            if list {
                targets.extend(self.homes_of(self.records_built_on(record)));
            }
        }
        for (_, stream) in self.streams_of(object) {
            let mut seen = BTreeSet::new();
            let newest = stream.iter().rev();
            for write in newest.filter(|write| seen.insert(&write.record)) {
                targets.extend(write.targets.iter().cloned());
                if let FieldValue::Set(value) = &write.write {
                    name(&[value]);
                }
            }
        }
        targets.extend(self.homes_of(self.records_naming(object)));
        targets.extend(badges);
        let typed = handles
            .iter()
            .filter_map(|typed| Some(self.resolved_entity(typed)?.id));
        let targets = targets.iter().filter_map(|target| self.handle_of(target));
        targets.chain(typed).collect()
    }

    fn homes_of<'a>(
        &'a self,
        records: BTreeSet<&'a RecordId>,
    ) -> impl Iterator<Item = ObjectId> + 'a {
        let held = records.into_iter().filter_map(|id| self.records.get(id));
        held.map(|held| held.claim.home.clone())
    }

    fn is_a(&self, object: &ObjectId, kind: EntityKind) -> bool {
        self.handle_of(object).and_then(|handle| handle.kind()) == Some(kind)
    }

    /// The dependencies of an entity actually served or already held.
    pub fn entity_held(&self, handle: &EntityId) -> Result<EntityHeld, MemoryError> {
        #[cfg(any(test, feature = "testing"))]
        State::note_held_read();
        let object = self.known(handle)?;
        let kinds = self.kind_set();
        let below = self.members_below(object);
        let own_sources = self.held_sources(object);
        let mut sources = own_sources.clone();
        let held_by = |object: &ObjectId, sources: &mut BTreeSet<EntityId>| {
            for value in self.fields_read(object).values() {
                sources.extend(memory::handles_in_value(&kinds, value));
            }
        };
        held_by(object, &mut sources);
        // A list shows the work its entries link, and a piece of work shows the lists under it.
        let mut lists = BTreeSet::new();
        if self.is_a(object, EntityKind::LIST) {
            lists.insert(object.clone());
        } else if self.is_a(object, EntityKind::WORK) {
            lists.extend(self.children_filed_under(object));
            lists.retain(|child| self.is_a(child, EntityKind::LIST));
        }
        for list in &lists {
            let linked = match list == object {
                true => own_sources.clone(),
                false => self.held_sources(list),
            };
            if !linked.is_empty() {
                sources.insert(EntityId(memory::INSTANCE_RECORD.into()));
            }
            for work in linked.iter().filter_map(|work| self.resolve(work.as_str())) {
                held_by(work, &mut sources);
            }
            sources.extend(linked);
        }
        sources.remove(handle);
        // What is below is already known by id, so it is not named and looked up
        // again. A date needs no field ages: those also date every held key.
        let around = sources
            .iter()
            .filter_map(|source| self.resolve(source.as_str()))
            .chain(&below)
            .filter_map(|id| self.newest_change(id))
            .max();
        Ok(EntityHeld {
            own: self.newest_change(object),
            around,
            children: self.child_counts(&self.handle_worn_by(object), &HashMap::new()),
            all_descendants: below.len(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::log::claims::ClaimEvent;
    use crate::log::claims::tests::{body, claim, shipped_state, stamped};

    fn at(day: u8) -> Timestamp {
        format!("2026-04-{day:02}T00:00:00Z").parse().unwrap()
    }

    fn fixture() -> (Arc<crate::log::testing::Unlogged>, Reads, FactAddress) {
        let mut state = shipped_state();
        for (kind, name, day) in [
            ("thing", "alpha", 1),
            ("role", "beta", 2),
            ("role", "gamma", 2),
            ("thing", "delta", 3),
        ] {
            let handle = format!("{kind}:{name}");
            for event in [
                ClaimEvent::ObjectCreated {
                    object: ObjectId(name.into()),
                    body: body(kind, name),
                },
                ClaimEvent::AddressBound {
                    object: ObjectId(name.into()),
                    address: handle,
                },
            ] {
                state.apply(&stamped(Some(at(day)), None, event));
            }
        }
        let content = mention::resolved(
            &state.kind_set(),
            "see @role:beta",
            &crate::log::claims::Written(&state),
        )
        .unwrap();
        let mut fact = claim("f1", "delta", &content, 3);
        fact.refs = vec![ObjectId("alpha".into())];
        state.apply(&stamped(
            Some(at(3)),
            None,
            ClaimEvent::RecordCreated {
                record: crate::log::RecordId("delta/f1".into()),
                claim: fact,
            },
        ));
        let held = Arc::new(crate::log::testing::Unlogged::of(state));
        let reads = Reads::new(held.clone());
        let address = FactAddress::parse("thing:delta#f1").unwrap();
        (held, reads, address)
    }

    /// `entity_held` dates a thing by `newest_change` alone.
    #[test]
    fn newest_change_is_the_newest_of_the_field_ages() {
        let (_, reads, _) = fixture();
        let state = &reads.now().claims;
        let declared = state.declared_types_shared();
        let things = state
            .objects
            .keys()
            .filter(|object| !state.redirects.contains_key(*object));
        for object in things {
            assert_eq!(
                state.newest_change(object),
                state.field_ages_of(object, &declared).newest,
                "{object:?}"
            );
        }
    }

    #[test]
    fn a_change_two_levels_below_dates_what_is_around_a_thing() {
        let (held, reads, _) = fixture();
        held.change(|state| {
            for (name, parent, day) in [("epsilon", "alpha", 5), ("zeta", "epsilon", 6)] {
                let mut below = body("thing", name);
                below.parent = Some(ObjectId(parent.into()));
                for event in [
                    ClaimEvent::ObjectCreated {
                        object: ObjectId(name.into()),
                        body: below,
                    },
                    ClaimEvent::AddressBound {
                        object: ObjectId(name.into()),
                        address: format!("thing:{name}"),
                    },
                ] {
                    state.apply(&stamped(Some(at(day)), None, event));
                }
            }
        });
        let alpha = reads.entity_held(&EntityId("thing:alpha".into())).unwrap();
        assert_eq!(alpha.around, Some(at(6)));
        assert_eq!(alpha.all_descendants, 2);
    }

    #[tokio::test]
    async fn a_claim_is_held_beside_a_source_in_a_loop_of_merges() {
        let (held, reads, address) = fixture();
        assert_eq!(reads.claim_held(&address).unwrap().around, Some(at(2)));
        held.change(|state| {
            for (folded, survivor) in [("beta", "gamma"), ("gamma", "beta")] {
                state.apply(&stamped(
                    Some(at(4)),
                    None,
                    ClaimEvent::ObjectsMerged {
                        folded: ObjectId(folded.into()),
                        survivor: ObjectId(survivor.into()),
                        records: Vec::new(),
                        writes: Vec::new(),
                    },
                ));
            }
        });
        // The first merge moved what the source held, and its day with it.
        assert_eq!(reads.claim_held(&address).unwrap().around, Some(at(1)));
    }
}
