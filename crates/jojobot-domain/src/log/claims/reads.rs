//! **What the fold re-reads after every write, answered from the State.** Each
//! read is one function of the writes the State already holds for one thing, so
//! it never scans the claims of any other thing. A read here is the same fold
//! the store's read runs ([`memory::folded_backing`], [`memory::folded_ages`]):
//! the value and what stands behind it cannot come from two passes that disagree.

use std::collections::BTreeMap;

use jiff::Timestamp;

use super::{
    ClaimBody, FieldValue, KeyId, ObjectBody, ObjectVersion, ObservedWrite, Record, Retirement,
    Revision, State, Write,
};
use crate::log::{ObjectId, RecordId};
use crate::memory::{
    self, EntityId, FactAddress, FactId, FieldBacking, FieldWrite, KeyTrails, RecordFieldWrite,
    WriteClass, types::DeclaredType,
};

impl State {
    /// **The address a claim is served at when the State does not hold its record.** A
    /// claim the import carried as written points at a record nothing holds, by the
    /// id it was filed under: the home the claim was filed on and its local id. The
    /// local id has no `/` in it, so the last one splits them. The home is served
    /// under the handle its object wears now when the State holds that object, as
    /// the store serves a stored home, and as filed when it holds none. An id that
    /// is not of that shape is no address.
    fn filed_address(&self, record: &RecordId) -> Option<FactAddress> {
        let (home, local) = record.0.rsplit_once('/')?;
        let home = self
            .handle_of(&ObjectId(home.to_string()))
            .unwrap_or_else(|| EntityId(home.to_string()));
        Some(FactAddress::new(home, FactId(local.to_string())))
    }

    /// **One thing as the guard and the measure read it**: the handle it answers
    /// to now, its names and its parent as a handle. `None` for a thing folded
    /// into another, which is served by its survivor, and for a thing with no
    /// handle.
    fn entity_of(&self, object: &ObjectId, body: &ObjectBody) -> Option<memory::Entity> {
        if self.redirects.contains_key(object) {
            return None;
        }
        #[cfg(test)]
        State::note_build();
        let members = std::iter::once((object, body)).chain(
            self.folded_under
                .get(object)
                .into_iter()
                .flatten()
                .filter_map(|folded| self.objects.get(folded).map(|body| (folded, body))),
        );
        self.named_rows(members)
            .into_iter()
            .find(|row| row.merged_into.is_none())
    }

    fn named_rows<'a>(
        &self,
        objects: impl IntoIterator<Item = (&'a ObjectId, &'a ObjectBody)>,
    ) -> Vec<memory::Entity> {
        let mut rows: Vec<_> = objects
            .into_iter()
            .filter_map(|(object, body)| {
                #[cfg(test)]
                State::note_recall_visit(object);
                let mut row = self.entity_row(body, self.own_handle_of(object)?)?;
                row = self.overlaid_row(object, row);
                row.merged_into = self
                    .redirects
                    .get(object)
                    .map(|survivor| self.handle_worn_by(survivor));
                Some(row)
            })
            .collect();
        rows.sort_by(|a, b| a.id.cmp(&b.id));
        // **The names the survivor answers to for what was folded into it**, by the one
        // function every store names them with: each folded thing's name and then its
        // aliases, in handle order, a name the survivor already answers to left out.
        // A fold that loops names nobody, and the rows stay as they are.
        let _ = memory::with_folded_names(&mut rows);
        rows
    }

    /// **A supplied record as the build ships it**, with no overlay laid over it,
    /// and the keys the overlay is stored under as the State holds them.
    pub(super) fn supplied_row(
        &self,
        object: &ObjectId,
    ) -> Option<(memory::Entity, BTreeMap<String, String>)> {
        let body = self.objects.get(object)?;
        let bare = self.entity_row(body, self.own_handle_of(object)?)?;
        let held = self.overlay_keys_of(object);
        Some((bare, held))
    }

    /// **The operator's name and aliases laid over a supplied record** (rule 498),
    /// the one place they are: a thing under a supply identity reads the keys the
    /// overlay is stored under. Any other row is returned as it is.
    fn overlaid_row(&self, object: &ObjectId, row: memory::Entity) -> memory::Entity {
        if !self.is_supplied(object) {
            return row;
        }
        let held = self.overlay_keys_of(object);
        memory::owned::overlaid(&row, &held)
    }

    /// **The row of a thing's own object under the handle it wears**, with no
    /// folded names and not folded into anything. `None` when the handle names no
    /// kind.
    fn entity_row(&self, body: &ObjectBody, id: EntityId) -> Option<memory::Entity> {
        let kind = id.kind()?;
        #[cfg(any(test, feature = "testing"))]
        State::note_read_build();
        Some(memory::Entity {
            id,
            merged_into: None,
            kind,
            name: body.name.clone(),
            aliases: body.aliases.clone(),
            folded_names: Vec::new(),
            source: body.source.clone(),
            crm: body.metadata.get("crm").cloned(),
            // A parent no handle answers to is served as the name it was filed under,
            // so a thing with a dangling parent reads as damaged and not as a root.
            parent: body.parent.as_ref().map(|parent| {
                self.handle_of(parent)
                    .unwrap_or_else(|| EntityId(parent.0.clone()))
            }),
            boot: memory::Boot::from_token(body.boot.as_deref().unwrap_or_default()),
            badge: body.metadata.get("badge").cloned(),
            archived: body.archived.then(|| memory::Archived {
                reason: body
                    .metadata
                    .get("archived_reason")
                    .cloned()
                    .unwrap_or_default(),
                at: body
                    .metadata
                    .get("archived_at")
                    .and_then(|at| at.parse().ok())
                    .unwrap_or(Timestamp::UNIX_EPOCH),
            }),
        })
    }

    /// Every thing the State holds, as entities, in the order of their ids.
    pub fn entities(&self) -> Vec<memory::Entity> {
        self.objects
            .iter()
            .filter_map(|(object, body)| self.entity_of(object, body))
            .collect()
    }

    /// **Every thing the State holds, folded rows too**, in the order of their
    /// handles, each wearing the handle it wore itself. A folded row names what
    /// it was folded into, and what was folded into a thing is named on it.
    pub fn listing(&self) -> Vec<memory::Entity> {
        self.listing_where()
    }

    /// Read one kind's current spellings from the applied address index. Folded
    /// names still need the rows folded into a selected survivor, across kinds.
    pub fn listing_of_kind(&self, kind: memory::EntityKind) -> Vec<memory::Entity> {
        let token = kind.as_token();
        let selected: std::collections::BTreeSet<&ObjectId> = self
            .addresses
            .range(format!("{token}:")..format!("{token};"))
            .filter(|(handle, object)| self.own_handle_str(object) == Some(handle.as_str()))
            .map(|(_, object)| object)
            .collect();
        let mut needed = selected.clone();
        for object in selected {
            needed.extend(self.folded_under.get(object).into_iter().flatten());
        }
        self.named_rows(
            needed
                .into_iter()
                .filter_map(|object| self.objects.get(object).map(|body| (object, body))),
        )
        .into_iter()
        .filter(|entity| entity.kind == kind)
        .collect()
    }

    pub(super) fn listing_among(
        &self,
        handles: &[EntityId],
        kind: Option<memory::EntityKind>,
    ) -> Vec<memory::Entity> {
        let mut needed: std::collections::BTreeSet<_> = handles
            .iter()
            .filter_map(|handle| {
                let object = self.addresses.get(&handle.0)?;
                (self.own_handle_str(object) == Some(handle.as_str())).then_some(object)
            })
            .chain(self.derived.excluded.iter())
            .filter(|object| {
                kind.is_none_or(|kind| {
                    self.own_handle_str(object)
                        .and_then(|handle| handle.split_once(':'))
                        .is_some_and(|(token, _)| token == kind.as_token())
                })
            })
            .collect();
        for object in needed.clone() {
            needed.extend(self.folded_under.get(object).into_iter().flatten());
        }
        self.named_rows(
            needed
                .into_iter()
                .filter_map(|object| self.objects.get(object).map(|body| (object, body))),
        )
        .into_iter()
        .filter(|entity| kind.is_none_or(|kind| entity.kind == kind))
        .collect()
    }

    fn listing_where(&self) -> Vec<memory::Entity> {
        #[cfg(any(test, feature = "testing"))]
        State::note_listing();
        self.named_rows(self.objects.iter())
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

    /// **Which claims were worked out from this one**, of every status, oldest
    /// first. At one instant they go by the key they are filed under and the
    /// number in their labels. That key is drawn, so it does not order claims of
    /// two things by itself.
    pub fn built_on(&self, source: &FactAddress) -> Vec<memory::Fact> {
        let Some(located) = self.claim_at(&format!("{}#{}", source.home.0, source.local.0)) else {
            return Vec::new();
        };
        let mut facts: Vec<memory::Fact> = self
            .records_built_on(&located.record)
            .into_iter()
            .filter(|record| self.has_served_address(record))
            .filter_map(|record| self.fact(record))
            .collect();
        facts.sort_by(|a, b| {
            a.inserted_at
                .cmp(&b.inserted_at)
                .then_with(|| a.home.0.cmp(&b.home.0))
                .then_with(|| memory::claim_label_order(a.id.as_str(), b.id.as_str()))
        });
        facts
    }

    /// **Which records point at a thing through a field**, whatever key they
    /// used, of every status, holders in the order of their keys.
    ///
    /// **A spelling a merge folded away is pointed at by no holder.** Every record
    /// that named the folded thing before the merge names its survivor now, so
    /// only the merge's own account, an engine record, still names the folded side.
    pub fn referring(&self, target: &EntityId) -> Vec<memory::Fact> {
        let folded = self
            .addresses
            .get(&target.0)
            .filter(|own| self.redirects.contains_key(*own));
        let named = match folded {
            Some(own) => self.records_naming_exactly(own),
            None => match self.resolve(&target.0) {
                Some(object) => self.records_naming(object),
                None => return Vec::new(),
            },
        };
        let mut facts: Vec<(&str, memory::Fact)> = named
            .into_iter()
            .filter(|record| self.has_served_address(record))
            .filter_map(|record| Some((self.filed_under(record)?, self.fact(record)?)))
            .filter(|(_, fact)| {
                folded.is_none() || fact.fields.contains_key(memory::capacity::ENGINE_RECORD)
            })
            .collect();
        // The holders in the order of the key their records are filed under, and a
        // holder's claims in the order it serves them.
        facts.sort_by(|a, b| {
            memory::referring_holder_order(a.0, b.0)
                .then_with(|| memory::claim_label_order(a.1.id.as_str(), b.1.id.as_str()))
        });
        facts.into_iter().map(|(_, fact)| fact).collect()
    }

    /// **The key a claim's records are filed under as they are served**: its home,
    /// which a rename does not change. A merge rewrites the home of every claim it
    /// moves to the survivor's, and a claim it leaves unmapped has no served
    /// address, so the home is the key a record is served under. A holder's
    /// records stand at this key.
    fn filed_under(&self, record: &RecordId) -> Option<&str> {
        self.records
            .get(record)
            .map(|held| held.claim.home.0.as_str())
    }

    /// The thing a handle names, when the handle is the one it answers to now.
    pub fn entity(&self, handle: &EntityId) -> Option<memory::Entity> {
        let object = self.resolve(&handle.0)?;
        let found = self.entity_of(object, self.objects.get(object)?)?;
        (found.id == *handle).then_some(found)
    }
}

impl State {
    /// **Who backs the value each key of a thing holds**, as the store's
    /// `backing` answers it. A key whose writes are summed, and a key a later
    /// write cleared, are absent.
    pub fn backing(
        &self,
        subject: &ObjectId,
        declared: &[DeclaredType],
    ) -> BTreeMap<String, FieldBacking> {
        #[cfg(any(test, feature = "testing"))]
        State::note_read_walk(1);
        let mut backing = memory::folded_backing(&self.key_writes(subject), declared);
        backing.retain(|key, _| !memory::owned::is_overlay_key(key));
        backing
    }
}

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
    /// **The targets of the write holding each key of a thing**, from the
    /// streams of that thing alone: the newest write that reaches the thing from
    /// an active claim, a cleared key pointing at none.
    fn held_targets(&self, subject: &ObjectId) -> BTreeMap<String, Vec<ObjectId>> {
        let mut out = BTreeMap::new();
        for (key, _) in self.streams_of(subject) {
            if let Some(write) = self.holding_write(subject, key)
                && !write.targets.is_empty()
            {
                out.insert(key.0.clone(), self.targets_in_value_order(write));
            }
        }
        out
    }

    /// **The things a write names, in the order its value names them**, each once
    /// and as the merge survivor it stands for. The write's own targets are the
    /// fallback for a value that marks none.
    fn targets_in_value_order(&self, write: &Write) -> Vec<ObjectId> {
        if let FieldValue::Set(value) = &write.write {
            let mut named: Vec<ObjectId> = Vec::new();
            for id in value.split(',').filter_map(memory::stored_handle_id) {
                let target = self.survivor(&ObjectId(id.to_string())).clone();
                if !named.contains(&target) {
                    named.push(target);
                }
            }
            if !named.is_empty() {
                return named;
            }
        }
        self.survivors_of(&write.targets)
    }

    /// **What a thing holds, as a read serves it**: every item of a value that
    /// wears the mark of a stored handle is composed to the handle its thing
    /// answers to now, each thing named once; text that wears no mark is served
    /// as written. A mark naming a thing with no handle is served as the id it
    /// names, mark off, which is what the store serves.
    pub fn fields_served(
        &self,
        subject: &ObjectId,
        declared: &[DeclaredType],
    ) -> BTreeMap<String, String> {
        let mut fields = self.fields(subject, declared);
        for (key, value) in fields.clone() {
            if let Some(served) = self.serve_handles(&value) {
                fields.insert(key, served);
            }
        }
        fields
    }

    /// **A value with the marks of stored handles composed to the handles**, or
    /// `None` when it wears none. The one composition a thing's fields and a
    /// record's own fields are served through.
    pub(in crate::log::claims) fn serve_handles(&self, value: &str) -> Option<String> {
        let items: Vec<&str> = value.split(',').map(str::trim).collect();
        if !items
            .iter()
            .any(|item| memory::stored_handle_id(item).is_some())
        {
            return None;
        }
        let composed = items
            .into_iter()
            .map(|item| {
                // A mark naming a thing with no handle is served as the id it
                // names, mark off, as the store serves it.
                let handle = memory::stored_handle_id(item).map(|id| {
                    self.handle_of(&ObjectId(id.to_string()))
                        .unwrap_or_else(|| EntityId(id.to_string()))
                });
                let text = handle
                    .as_ref()
                    .map_or_else(|| item.to_string(), |handle| handle.to_string());
                (handle, text)
            })
            .collect();
        Some(memory::list::serve_values(composed))
    }

    /// **Whether a claim has an ordinary served address.** A claim a merge left
    /// on the folded object has none: its old label can be another claim's label
    /// under the survivor, so a read that serves it there names the wrong claim.
    /// It stays in the scan's unmapped list.
    pub(super) fn has_served_address(&self, record: &RecordId) -> bool {
        self.records
            .get(record)
            .is_some_and(|held| self.survivor(&held.claim.home) == &held.claim.home)
    }

    /// **A claim as a read serves it**: the handle it is homed on, the handles
    /// its edge, refs and sources point at, the fields this record wrote with
    /// the marks composed to handles, the bags those keys were written under, and
    /// whether a bot other than the thing's own first wrote it. `None` for a
    /// record the State does not hold. The one projection of a claim: a capture
    /// returns it after its batch is applied.
    ///
    /// **`written_by_another` reads the actor on the claim's first write.** A
    /// write whose bot only a run names, through the sessions, reads `false`
    /// here, which is "not known to be another bot's".
    pub fn fact(&self, record: &RecordId) -> Option<memory::Fact> {
        #[cfg(test)]
        State::note_fact();
        let held = self.records.get(record)?;
        let claim = &held.claim;
        let home = self.handle_of(&claim.home)?;
        let handle = |object: &ObjectId| {
            self.handle_of(object)
                .unwrap_or_else(|| EntityId(object.0.clone()))
        };
        let address = |source: &RecordId| match self.records.get(source) {
            Some(held) => Some(FactAddress::new(
                self.handle_of(&held.claim.home)?,
                FactId(held.claim.label.clone()),
            )),
            None => self.filed_address(source),
        };
        let mut fields = BTreeMap::new();
        let mut sets = std::collections::BTreeSet::new();
        let mut reaching = std::collections::BTreeSet::new();
        let mut field_links = BTreeMap::new();
        for (object, key) in self.streams_written_by(record) {
            let Some(write) = self.newest_write(record, &object, &key) else {
                continue;
            };
            #[cfg(test)]
            apply_cost_tests::note(0);
            // A clear takes the key out of both bags.
            if matches!(write.write, FieldValue::Set(_)) {
                if memory::reaches_the_thing(write.class) {
                    reaching.insert(key.0.clone());
                }
                if write.class == WriteClass::Sets {
                    sets.insert(key.0.clone());
                }
            }
            if let FieldValue::Set(value) = &write.write {
                fields.insert(
                    key.0.clone(),
                    self.serve_handles(value).unwrap_or_else(|| value.clone()),
                );
            }
            if !write.targets.is_empty() {
                field_links.insert(
                    key.0.clone(),
                    self.targets_in_value_order(write)
                        .iter()
                        .map(handle)
                        .collect(),
                );
            }
        }
        let edge = self.edge_of(claim);
        let written_by_another = edge
            .as_ref()
            .is_some_and(|edge| edge.shape == memory::EdgeShape::Connection)
            && match &held.first_writer {
                Some(crate::actor::Actor::Bot(bot)) => {
                    memory::authorship::another_bots_claim(&home, Some(bot), |bot| {
                        // **The writer is kept as the id its bot is filed under**,
                        // which a rename never changes, so the id is compared
                        // first; a writer kept as a handle is resolved.
                        let home_object = self.survivor(&claim.home);
                        self.survivor(&ObjectId(bot.0.clone())) == home_object
                            || self
                                .resolve(&bot.0)
                                .is_some_and(|object| self.survivor(object) == home_object)
                    })
                }
                _ => false,
            };
        Some(memory::Fact {
            id: FactId(claim.label.clone()),
            home: home.clone(),
            subject: home,
            content: claim.content.clone(),
            details: claim.details.clone(),
            provenance: claim.provenance,
            standing: claim.standing,
            status: claim.status,
            recorded_at: claim.recorded_at,
            attributes: claim.attributes.clone(),
            inserted_at: claim.inserted_at,
            receipt: claim.receipt.clone(),
            app_stamp: claim.app.clone(),
            written_by_another,
            edge,
            fields,
            refs: claim.refs.iter().map(handle).collect(),
            derived_from: claim.derived_from.as_ref().and_then(address),
            stands_for: claim.stands_for.iter().filter_map(address).collect(),
            sets,
            reaching,
            field_links,
        })
    }

    /// The edge a claim draws, at the handle its object answers to now.
    pub(super) fn edge_of(&self, claim: &ClaimBody) -> Option<memory::Edge> {
        let (shape, object) = claim.edge.as_ref()?;
        Some(memory::Edge {
            shape: memory::EdgeShape::from_token(shape)?,
            object: self
                .handle_of(object)
                .unwrap_or_else(|| EntityId(object.0.clone())),
        })
    }

    /// **A thing as its scan serves it**, from that thing's own objects, claims
    /// and streams. A thing the State does not hold has none.
    pub fn scan(&self, subject: &ObjectId, declared: &[DeclaredType]) -> Option<ThingScan<'_>> {
        #[cfg(test)]
        State::note_scan();
        let subject = self.survivor(subject);
        let body = self.objects.get(subject)?;
        let (claims, unmapped) = self
            .ordered_claims(self.records_homed_on(subject))
            .into_iter()
            .partition(|(_, held)| held.claim.home == *subject);
        Some(ThingScan {
            object: subject.clone(),
            body,
            claims,
            unmapped,
            fields: self.fields_served(subject, declared),
            field_links: self.held_targets(subject),
        })
    }

    /// **Whether a claim the thing serves as its own was recorded on a day `holds`
    /// accepts.** It reads the claim bodies and builds no claim.
    pub(super) fn holds_a_claim_recorded(
        &self,
        subject: &ObjectId,
        holds: impl Fn(jiff::civil::Date) -> bool,
    ) -> bool {
        let subject = self.survivor(subject);
        self.records_homed_on(subject)
            .into_iter()
            .filter_map(|id| self.records.get(id))
            .any(|held| held.claim.home == *subject && holds(held.claim.recorded_at))
    }

    fn ordered_claims<'a>(
        &'a self,
        records: impl IntoIterator<Item = &'a RecordId>,
    ) -> Vec<(&'a RecordId, &'a Record)> {
        let mut claims: Vec<_> = records
            .into_iter()
            .filter_map(|id| self.records.get(id).map(|held| (id, held)))
            .collect();
        claims.sort_by(|a, b| {
            memory::claim_label_order(&a.1.claim.label, &b.1.claim.label).then_with(|| a.0.cmp(b.0))
        });
        claims
    }

    pub(super) fn facts_homed_on(&self, subject: &ObjectId) -> Vec<memory::Fact> {
        let records = self.records_homed_on(subject).into_iter().filter(|id| {
            self.records
                .get(*id)
                .is_some_and(|held| held.claim.home == *subject)
        });
        self.ordered_claims(records)
            .into_iter()
            .filter_map(|(id, _)| self.fact(id))
            .collect()
    }

    /// **The handle an object wore itself**, folded or not, else the id.
    pub(super) fn handle_worn_by(&self, object: &ObjectId) -> EntityId {
        self.own_handle_of(object)
            .or_else(|| self.handle_of(object))
            .unwrap_or_else(|| EntityId(object.0.clone()))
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

    /// Whether the original row's forwarding chain passes through `target`.
    /// Stopping there preserves the history of a survivor that was later folded.
    pub(super) fn folded_through(&self, source: &ObjectId, target: &ObjectId) -> bool {
        let mut at = source;
        loop {
            if at == target {
                return true;
            }
            let Some(next) = self.redirects.get(at) else {
                return false;
            };
            at = next;
        }
    }

    /// **The writes of a thing's own row that were filed under the thing itself.**
    /// A thing folded into it keeps its own writes, and the merge's row is filed
    /// under the folded thing too: the store counts neither as the survivor's.
    fn own_entity_versions(&self, subject: &ObjectId) -> Vec<&ObjectVersion> {
        self.entity_versions(subject)
            .into_iter()
            .filter(|version| version.thing == *subject)
            .collect()
    }

    /// The observed writes of a thing's own row, apart from those of the things
    /// folded into it.
    fn own_observed(&self, subject: &ObjectId) -> Vec<&ObservedWrite> {
        self.observed_chain(subject)
            .into_iter()
            .filter(|(object, _)| **object == *subject)
            .map(|(_, write)| write)
            .collect()
    }

    /// **The newest moment any write on a thing was taken in**: its own row, and
    /// every write of every claim homed on it, of any status, and every write
    /// of a key on it, whatever its class. What is no change of the thing is
    /// decided by the domain's one rule ([`memory::review::counts_as_a_change`]):
    /// a bookkeeping key, and any write of a claim that carries the ledger of
    /// release notes. A write with no moment counts for none.
    ///
    /// **Worked out from every write the thing holds**, for the apply that holds the
    /// answer ([`State::newest_change`]) and for the case that holds the held answer
    /// to it. A read never calls it.
    pub(super) fn computed_newest_change(&self, subject: &ObjectId) -> Option<Timestamp> {
        let subject = self.survivor(subject);
        let streams: Vec<(&KeyId, &super::SharedList<Write>)> = self.streams_of(subject).collect();
        let ledgers = memory::review::ledger_records(streams.iter().flat_map(|(key, stream)| {
            stream.iter().map(|write| {
                let value = match &write.write {
                    FieldValue::Set(value) => Some(value.as_str()),
                    FieldValue::Clear | FieldValue::Removed => None,
                };
                (key.0.as_str(), value, write.record.clone())
            })
        }));
        let own = self
            .own_entity_versions(subject)
            .into_iter()
            .filter_map(|version| version.written_at)
            .chain(
                self.own_observed(subject)
                    .into_iter()
                    .filter_map(|write| write.source_time),
            );
        let fields = streams
            .iter()
            .flat_map(|(key, stream)| stream.iter().map(move |write| (key, write)))
            .filter(|(key, write)| {
                memory::review::counts_as_a_change(Some(&key.0), &write.record, &ledgers)
            })
            .filter_map(|(_, write)| write.written_at);
        let claimed = self
            .records_homed_on(subject)
            .into_iter()
            .filter(|record| memory::review::counts_as_a_change(None, *record, &ledgers))
            .filter_map(|record| self.records.get(record))
            .flat_map(|held| held.history.iter().filter_map(|write| write.written_at));
        own.chain(fields).chain(claimed).max()
    }

    /// **Every write of a thing's own row that an import observed**, and of every
    /// thing folded into it, each with the object it was written under. Found from
    /// the thing and what was folded into it alone.
    pub(super) fn observed_chain<'a>(
        &'a self,
        subject: &ObjectId,
    ) -> Vec<(&'a ObjectId, &'a ObservedWrite)> {
        let root = self.survivor(subject).clone();
        let mut objects: Vec<&'a ObjectId> = Vec::new();
        if let Some((held, _)) = self.observed.get_key_value(&root) {
            objects.push(held);
        }
        objects.extend(self.folded_under.get(&root).into_iter().flatten());
        objects
            .into_iter()
            .flat_map(|object| {
                self.observed
                    .get(object)
                    .into_iter()
                    .flatten()
                    .map(move |write| (object, write))
            })
            .collect()
    }

    /// **Every write of a thing's own row, and of every thing folded into it**,
    /// in the order they were made. Found from the thing and what was folded
    /// into it alone.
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

    /// **Every write of one claim, oldest first**, the last being the claim now.
    /// A claim the State does not hold has none.
    pub fn claim_history(&self, record: &RecordId) -> &super::SharedList<Revision> {
        static EMPTY: std::sync::LazyLock<super::SharedList<Revision>> =
            std::sync::LazyLock::new(Default::default);
        #[cfg(any(test, feature = "testing"))]
        State::note_read_walk(2);
        self.records
            .get(record)
            .map_or(&*EMPTY, |held| &held.history)
    }

    /// **The writes of every claim homed on a thing**, each claim by its
    /// identity. Found from the claims of that thing alone.
    pub fn claim_histories(
        &self,
        subject: &ObjectId,
    ) -> BTreeMap<&RecordId, &super::SharedList<Revision>> {
        self.records_homed_on(subject)
            .into_iter()
            .map(|record| (record, self.claim_history(record)))
            .collect()
    }

    /// **A stored value with every link in it served as the thing it became**, by
    /// the one rule the store forwards a history by
    /// ([`memory::forward_field_value`]), the survivor of a thing found by this
    /// State's own walk. The value as written when no link in it names a folded
    /// thing. A loop among the merges is the walk's error in the store; this State
    /// never holds one, because its apply refuses a merge that would close a loop.
    fn forwarded_value(&self, value: &str) -> String {
        memory::forward_field_value::<memory::claim_walk::MergeLoop>(value, |thing| {
            let object = ObjectId(thing.0.clone());
            let survivor = self.survivor(&object);
            Ok((survivor != &object).then(|| EntityId(survivor.0.clone())))
        })
        .ok()
        .flatten()
        .unwrap_or_else(|| value.to_string())
    }

    /// **Every write on a thing, and the records they were written in**, as the
    /// store's `key_trails` answers it: a key's trail is its writes that reach
    /// the thing, a key that stays on its record keeps its writes with their
    /// moments, and a record's key is kept off the thing when its newest write
    /// of that key, unless a later one took the key off, was made under a class
    /// that does not reach it. A write whose claim the State does not hold is
    /// left out. The home of an address is the thing's permanent key.
    pub fn key_trails(&self, subject: &ObjectId) -> KeyTrails {
        let subject = self.survivor(subject);
        let mut writes: Vec<(&KeyId, &Write)> = self
            .streams_of(subject)
            .flat_map(|(key, stream)| stream.iter().map(move |write| (key, write)))
            .collect();
        writes.sort_by_key(|(_, write)| write.ordinal);
        let mut trails = KeyTrails::default();
        let mut held: BTreeMap<(FactId, String), WriteClass> = BTreeMap::new();
        for (key, write) in writes {
            let Some(record) = self.records.get(&write.record) else {
                continue;
            };
            let carried = FactId(record.claim.label.clone());
            let value = match &write.write {
                FieldValue::Set(value) => Some(self.forwarded_value(value)),
                FieldValue::Clear | FieldValue::Removed => None,
            };
            match &value {
                Some(_) => {
                    held.insert((carried.clone(), key.0.clone()), write.class);
                }
                None => {
                    held.remove(&(carried.clone(), key.0.clone()));
                }
            }
            if !memory::reaches_the_thing(write.class) {
                #[cfg(test)]
                apply_cost_tests::note(3);
                trails.record_writes.push(RecordFieldWrite {
                    fact: carried,
                    key: key.0.clone(),
                    ordinal: write.ordinal,
                    value,
                    written_at: write.written_at,
                });
                continue;
            }
            trails
                .history
                .entry(key.0.clone())
                .or_default()
                .push(self.history_write(write, record, value));
        }
        for ((fact, key), class) in held {
            if !memory::reaches_the_thing(class) {
                trails.kept_off.entry(fact).or_default().insert(key);
            }
        }
        trails
            .record_writes
            .sort_by(|a, b| (&a.key, a.ordinal).cmp(&(&b.key, b.ordinal)));
        trails
    }

    fn history_write(&self, write: &Write, record: &Record, value: Option<String>) -> FieldWrite {
        #[cfg(test)]
        State::note_trail_write();
        FieldWrite {
            written_at: write.written_at,
            recorded_by: record.claim.app.clone(),
            // **The writer is kept as the id its bot is filed under**; the
            // port serves the handle the bot answers to now, which follows
            // a merge to the survivor, as `ClaimWrite.bot` does.
            writer: write.writer.as_ref().map(|actor| match actor {
                crate::actor::Actor::Bot(bot) => {
                    let id = ObjectId(bot.0.clone());
                    crate::actor::Actor::Bot(self.handle_of(&id).unwrap_or(EntityId(id.0)))
                }
                other => other.clone(),
            }),
            run: write.run.as_ref().map(|run| run.0.clone()),
            value,
            fact: FactAddress::new(
                EntityId(record.claim.home.0.clone()),
                FactId(record.claim.label.clone()),
            ),
            recorded_at: record.claim.recorded_at,
            status: record.claim.status,
            provenance: record.claim.provenance,
            standing: record.claim.standing,
            note: record.claim.details.clone(),
        }
    }
}

#[cfg(test)]
pub(super) mod apply_cost_tests;
#[cfg(test)]
mod built_on_tests;
#[cfg(test)]
mod cost_tests;
#[cfg(test)]
mod declined_tests;
mod document;
#[cfg(test)]
mod fact_tests;
#[cfg(test)]
mod former_handles_tests;
#[cfg(test)]
mod held_ages_tests;
mod held_by_key;
#[cfg(test)]
mod held_fields_tests;
#[cfg(test)]
mod histories_tests;
#[cfg(test)]
mod history_cost_tests;
#[cfg(test)]
mod merge_events_tests;
mod names;
pub use names::Written;
#[cfg(test)]
mod newest_change_tests;
#[cfg(test)]
mod own_handle_tests;
#[cfg(test)]
mod referring_tests;
mod resolved;
#[cfg(test)]
mod scan_tests;
mod served;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod trails_tests;
#[cfg(test)]
mod versions_tests;
