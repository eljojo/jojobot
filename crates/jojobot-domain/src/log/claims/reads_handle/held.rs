use super::*;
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

impl Reads {
    pub fn claim_held(&self, address: &FactAddress) -> Result<ClaimHeld, MemoryError> {
        self.named("claim_held")?;
        self.at(|state| state.claim_held(address))?
    }
}

impl State {
    /// A keyed version read does not build a claim's history or its home.
    pub fn claim_held(&self, address: &FactAddress) -> Result<ClaimHeld, MemoryError> {
        let id = record_in(self, address)?;
        let held = &self.records[&id];
        let source = held
            .claim
            .derived_from
            .as_ref()
            .and_then(|id| self.records.get(id))
            .map(|held| (held.history.len(), held.claim.status.as_token().into()));
        let mut sources = BTreeSet::new();
        if let Some(mut fact) = self.fact(&id).filter(|fact| fact.address() == *address) {
            fact = rendered_facts(self, vec![fact])?.remove(0);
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
            Reads::served_from(self, &source, |state, object, _| {
                Ok(state.newest_change(object))
            })
        };
        Ok(ClaimHeld {
            writes: held.history.len(),
            status: held.claim.status.as_token().into(),
            source,
            around: sources
                .into_iter()
                .filter_map(|source| newest(source).ok()?)
                .max(),
        })
    }

    /// Dependencies need identities, not a second projection of the claims.
    /// List links are watched at every status, as the list's rendered records are.
    fn held_sources(&self, object: &ObjectId) -> BTreeSet<EntityId> {
        let kinds = self.kind_set();
        let mut targets = BTreeSet::new();
        let body = &self.objects[object];
        let (mut badges, mut handles) = mention::named_in_texts(
            &kinds,
            &body
                .metadata
                .iter()
                .filter(|(key, _)| matches!(key.as_str(), "prose" | "archived_reason"))
                .map(|(_, value)| value.as_str())
                .collect::<Vec<_>>(),
        );
        let list = self.handle_of(object).and_then(|handle| handle.kind())
            == Some(memory::EntityKind::LIST);
        for record in self.records_homed_on(object) {
            let Some(held) = self
                .records
                .get(record)
                .filter(|held| held.claim.home == *object)
            else {
                continue;
            };
            targets.extend(held.claim.refs.iter().cloned());
            targets.extend(held.claim.edge.iter().map(|(_, target)| target.clone()));
            let words = std::iter::once(held.claim.content.as_str())
                .chain(held.claim.details.as_deref())
                .collect::<Vec<_>>();
            let (more_badges, more_handles) = mention::named_in_texts(&kinds, &words);
            badges.extend(more_badges);
            handles.extend(more_handles);
            if list {
                targets.extend(
                    self.records_built_on(record)
                        .into_iter()
                        .filter_map(|source| {
                            self.records.get(source).map(|held| held.claim.home.clone())
                        }),
                );
            }
        }
        for (_, stream) in self.streams_of(object) {
            let mut seen = BTreeSet::new();
            for write in stream
                .iter()
                .rev()
                .filter(|write| seen.insert(&write.record))
            {
                targets.extend(write.targets.iter().cloned());
                if let crate::log::claims::FieldValue::Set(value) = &write.write {
                    let (more_badges, more_handles) = mention::named_in_texts(&kinds, &[value]);
                    badges.extend(more_badges);
                    handles.extend(more_handles);
                }
            }
        }
        targets.extend(badges.into_iter().map(ObjectId));
        let mut sources: BTreeSet<_> = targets
            .iter()
            .filter_map(|target| self.handle_of(target))
            .collect();
        sources.extend(
            handles
                .iter()
                .filter_map(|handle| self.resolved_entity(handle).map(|row| row.id)),
        );
        sources.extend(
            self.records_naming(object)
                .into_iter()
                .filter_map(|record| {
                    self.records
                        .get(record)
                        .and_then(|held| self.handle_of(&held.claim.home))
                }),
        );
        sources
    }

    /// The dependencies of an entity actually served or already held.
    pub fn entity_held(&self, handle: &EntityId) -> Result<EntityHeld, MemoryError> {
        #[cfg(any(test, feature = "testing"))]
        State::note_held_read();
        let entity = self
            .resolved_entity(handle)
            .ok_or_else(|| self.unknown_entity(handle))?;
        let object = self
            .resolve(entity.id.as_str())
            .ok_or_else(|| contradicted(handle))?;
        served_object(self, object, handle)?;
        let declared = self.declared_types_shared();
        let kinds = self.kind_set();
        let below = self.members_below(object);
        let direct = self.children_filed_under(object);
        let own_sources = self.held_sources(object);
        let mut sources = own_sources.clone();
        for value in fields_in(self, object, &declared)?.values() {
            sources.extend(memory::handles_in_value(&kinds, value));
        }
        let lists: Vec<_> = if handle.kind() == Some(memory::EntityKind::LIST) {
            vec![object]
        } else if handle.kind() == Some(memory::EntityKind::WORK) {
            direct
                .iter()
                .filter(|id| {
                    self.handle_of(id).and_then(|handle| handle.kind())
                        == Some(memory::EntityKind::LIST)
                })
                .collect()
        } else {
            Vec::new()
        };
        for list in lists {
            let linked = if list == object {
                own_sources.clone()
            } else {
                self.held_sources(list)
            };
            for work in &linked {
                sources.insert(EntityId(memory::INSTANCE_RECORD.into()));
                if let Some(id) = self.resolve(work.as_str())
                    && let Ok(fields) = fields_in(self, id, &declared)
                {
                    for value in fields.values() {
                        sources.extend(memory::handles_in_value(&kinds, value));
                    }
                }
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
            children: self.child_counts(&entity.id, &HashMap::new()),
            all_descendants: below.len(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::log::claims::ClaimEvent;
    use crate::log::claims::tests::{body, claim, shipped_state, stamped};
    use std::sync::Mutex;

    fn at(day: u8) -> Timestamp {
        format!("2026-04-{day:02}T00:00:00Z").parse().unwrap()
    }

    fn fixture() -> (Arc<Mutex<State>>, Reads, FactAddress) {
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
        let held = Arc::new(Mutex::new(state));
        let reads = Reads::new(held.clone(), Arc::new(|| Ok(())));
        let address = FactAddress::parse("thing:delta#f1").unwrap();
        (held, reads, address)
    }

    /// `entity_held` dates a thing by `newest_change` alone.
    #[test]
    fn newest_change_is_the_newest_of_the_field_ages() {
        let (held, _, _) = fixture();
        let state = held.lock().unwrap();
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
        {
            let mut state = held.lock().unwrap();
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
        }
        let alpha = reads.entity_held(&EntityId("thing:alpha".into())).unwrap();
        assert_eq!(alpha.around, Some(at(6)));
        assert_eq!(alpha.all_descendants, 2);
    }

    #[tokio::test]
    async fn claim_held_skips_a_source_refused_as_stored_damage() {
        let (held, reads, address) = fixture();
        assert_eq!(reads.claim_held(&address).unwrap().around, Some(at(2)));
        {
            let mut state = held.lock().unwrap();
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
        }
        assert!(matches!(
            reads.field_ages(&EntityId("role:beta".into())),
            Err(MemoryError::StoredDamage { .. })
        ));
        assert_eq!(reads.claim_held(&address).unwrap().around, Some(at(1)));
    }
}
