use super::*;
use jiff::Timestamp;
use std::collections::{BTreeSet, HashMap};

/// The version of an entity and of the things its served parts depend on.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct EntityHeld {
    pub own: Option<Timestamp>,
    pub around: Option<Timestamp>,
    pub children: memory::graph::ChildCounts,
    pub all_descendants: usize,
}

/// The claim's own version, source standing and rendered dependencies at one State position.
pub struct ClaimHeld {
    pub writes: usize,
    pub status: String,
    pub source: Option<(usize, String)>,
    pub around: Option<Timestamp>,
}

impl Reads {
    /// A keyed version read does not build a claim's history or its home.
    pub async fn claim_held(&self, address: &FactAddress) -> Result<ClaimHeld, MemoryError> {
        self.named("claim_held")?;
        self.leased(&address.home).await?;
        self.at(|state| {
            let id = record_in(state, address)?;
            let held = &state.records[&id];
            let source = held
                .claim
                .derived_from
                .as_ref()
                .and_then(|id| state.records.get(id))
                .map(|held| (held.history.len(), held.claim.status.as_token().into()));
            let mut sources = BTreeSet::new();
            if let Some(mut fact) = state.fact(&id).filter(|fact| fact.address() == *address) {
                fact = rendered_facts(state, vec![fact])?.remove(0);
                let kinds = state.kind_set();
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
            let around = sources
                .into_iter()
                .filter_map(|source| state.newest_change(state.resolve(source.as_str())?))
                .max();
            Ok(ClaimHeld {
                writes: held.history.len(),
                status: held.claim.status.as_token().into(),
                source,
                around,
            })
        })?
    }
}

impl State {
    /// Dependencies need identities, not a second projection of the claims.
    /// List links are watched at every status, as the list's rendered records are.
    fn held_sources(&self, object: &ObjectId) -> BTreeSet<EntityId> {
        let kinds = self.kind_set();
        let mut targets = BTreeSet::new();
        let body = &self.objects[object];
        let mut wanted = mention::wanted_by(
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
            wanted.extend(mention::wanted_by(
                &kinds,
                &std::iter::once(held.claim.content.as_str())
                    .chain(held.claim.details.as_deref())
                    .collect::<Vec<_>>(),
            ));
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
                    wanted.extend(mention::wanted_by(&kinds, &[value]));
                }
            }
        }
        targets.extend(wanted.badges.into_iter().map(ObjectId));
        let mut sources: BTreeSet<_> = targets
            .iter()
            .filter_map(|target| self.handle_of(target))
            .collect();
        sources.extend(
            wanted
                .handles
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
        sources.extend(below.iter().filter_map(|id| self.handle_of(id)));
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
        let around = sources
            .into_iter()
            .filter_map(|source| {
                let id = self.resolve(source.as_str())?;
                self.field_ages_of(id, &declared).newest
            })
            .max();
        Ok(EntityHeld {
            own: self.field_ages_of(object, &declared).newest,
            around,
            children: self.child_counts(&entity.id, &HashMap::new()),
            all_descendants: below.len(),
        })
    }
}
