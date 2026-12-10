use super::*;
use jiff::Timestamp;
use std::collections::BTreeSet;

/// The version of an entity and of the things its served parts depend on.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct EntityHeld {
    pub own: Option<Timestamp>,
    pub around: Option<Timestamp>,
    pub children: memory::graph::ChildCounts,
    pub all_descendants: usize,
}

#[cfg(any(test, feature = "testing"))]
thread_local! { static HELD_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }

impl State {
    #[cfg(any(test, feature = "testing"))]
    pub fn reset_held_reads() {
        HELD_READS.with(|n| n.set(0));
    }
    #[cfg(any(test, feature = "testing"))]
    pub fn held_reads() -> usize {
        HELD_READS.with(std::cell::Cell::get)
    }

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
        HELD_READS.with(|n| n.set(n.get() + 1));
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
        let direct = self.children_before_merge(object);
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
        let children: Vec<_> = below
            .iter()
            .filter_map(|id| self.handle_of(id).and_then(|handle| self.entity(&handle)))
            .collect();
        Ok(EntityHeld {
            own: self.field_ages_of(object, &declared).newest,
            around,
            children: memory::graph::ChildCounts::of(&children, &entity.id),
            all_descendants: below.len(),
        })
    }
}
