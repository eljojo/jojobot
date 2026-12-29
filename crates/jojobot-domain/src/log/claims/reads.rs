//! **What the fold re-reads after every write, answered from the State.** Each
//! read is one function of the writes the State already holds for one thing, so
//! it never scans the claims of any other thing. A read here is the same fold
//! the store's read runs:
//! the value and what stands behind it cannot come from two passes that disagree.

use std::collections::{BTreeMap, BTreeSet};

use jiff::Timestamp;

use super::{ClaimBody, FieldValue, KeyId, ObjectBody, Record, Revision, State, Write};
use crate::actor::Actor;
use crate::log::{ObjectId, RecordId};
use crate::memory::{
    self, EntityId, FactAddress, FactId, FieldBacking, FieldWrite, WriteClass, types::DeclaredType,
};

#[cfg(any(test, feature = "testing"))]
mod testing;

/// A claim as the State keeps it, with its id.
type Filed<'a> = (&'a RecordId, &'a Record);

impl State {
    /// A thing's own row, under the handle it wears: one folded into another names where it went.
    /// `None` for one with no handle.
    fn own_row(&self, object: &ObjectId) -> Option<memory::Entity> {
        #[cfg(test)]
        State::note_recall_visit(object);
        let row = self.entity_row(self.objects.get(object)?, self.own_handle_of(object)?)?;
        let mut row = self.overlaid_row(object, row);
        let into = self.redirects.get(object);
        row.merged_into = into.map(|survivor| self.handle_worn_by(survivor));
        Some(row)
    }

    /// **The row of one thing, with the names it answers to for what was folded into it**: each
    /// folded thing's name and then its aliases, in the order of their handles, without a name the
    /// thing answers to already, whatever its case.
    pub(in crate::log) fn row_worn_by(&self, object: &ObjectId) -> Option<memory::Entity> {
        #[cfg(test)]
        State::note_build();
        let mut row = self.own_row(object)?;
        if row.merged_into.is_none() {
            let folded = self.folded_into(object);
            let mut folded: Vec<_> = folded.filter_map(|it| self.own_row(it)).collect();
            folded.sort_by(|a, b| a.id.cmp(&b.id));
            let names =
                |row: &memory::Entity| std::iter::once(row.name.clone()).chain(row.aliases.clone());
            let mut seen: BTreeSet<_> = names(&row).map(|name| name.to_lowercase()).collect();
            let named = folded.iter().flat_map(names);
            row.folded_names = named
                .filter(|name| seen.insert(name.to_lowercase()))
                .collect();
        }
        Some(row)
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
            parent: body.parent.as_ref().map(|parent| self.called(parent)),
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

    /// **Every thing there is, or every one of a kind**, those folded into another too, in the
    /// order of their handles.
    pub fn listing(&self, kind: Option<memory::EntityKind>) -> Vec<memory::Entity> {
        #[cfg(any(test, feature = "testing"))]
        State::note_listing();
        let under = kind.map_or_else(String::new, |kind| format!("{}:", kind.as_token()));
        let worn = self.addresses.range(under.clone()..);
        worn.take_while(|(handle, _)| handle.starts_with(&under))
            .filter(|(handle, object)| self.own_handle_str(object) == Some(handle.as_str()))
            .filter_map(|(_, object)| self.row_worn_by(object))
            .collect()
    }

    /// **The claims worked out from this one**, of every status, oldest first, and those of one
    /// instant as [`State::served`] orders them.
    pub fn built_on(&self, source: &FactAddress) -> Vec<memory::Fact> {
        let source = self.record_named(source);
        let built = source.map_or_else(BTreeSet::new, |source| self.records_built_on(source));
        let mut claims = self.served(built);
        claims.sort_by_key(|claim| claim.inserted_at);
        claims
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
        let mut facts = self.served(named);
        facts.retain(|fact| {
            folded.is_none() || fact.fields.contains_key(memory::capacity::ENGINE_RECORD)
        });
        facts
    }

    /// **The claims as they are served, by holder**: the holders in the order of the key their
    /// records are filed under, and a holder's claims in the order it serves them.
    pub(super) fn served<'r>(
        &'r self,
        records: impl IntoIterator<Item = &'r RecordId>,
    ) -> Vec<memory::Fact> {
        let mut facts: Vec<(&str, memory::Fact)> = records
            .into_iter()
            .filter(|record| self.has_served_address(record))
            .filter_map(|record| {
                // The home is the key a record is served under: a rename does not change it, a
                // merge moves it to the survivor's, and an unmapped claim has no served address.
                let home = &self.records.get(record)?.claim.home;
                Some((home.0.as_str(), self.fact(record)?))
            })
            .collect();
        facts.sort_by(|a, b| {
            memory::referring_holder_order(a.0, b.0)
                .then_with(|| memory::claim_label_order(a.1.id.as_str(), b.1.id.as_str()))
        });
        facts.into_iter().map(|(_, fact)| fact).collect()
    }

    /// The thing a handle names, when the handle is the one it answers to now.
    pub fn entity(&self, handle: &EntityId) -> Option<memory::Entity> {
        let object = self.resolve(&handle.0)?;
        (self.own_handle_str(object) == Some(handle.as_str())).then(|| self.row_worn_by(object))?
    }
}

impl State {
    /// **Who backs the value each key of a thing holds**, as the store's
    /// `backing` answers it. A key whose writes are summed, and a key a later
    /// write cleared, are absent.
    /// The source claim's note travels with the value so a reader sees any
    /// qualification on the same read, including what a number counts.
    pub fn backing(
        &self,
        subject: &ObjectId,
        declared: &[DeclaredType],
    ) -> BTreeMap<String, FieldBacking> {
        self.fold_streams(subject, declared)
            .filter_map(|(key, value, _)| {
                if memory::owned::is_overlay_key(&key.0)
                    || memory::types::fold_of(&key.0, declared) != memory::types::Fold::Newest
                {
                    return None;
                }
                let claim = &self.records.get(&value?.1.record)?.claim;
                Some((
                    key.0.clone(),
                    FieldBacking {
                        fact: FactId(claim.label.clone()),
                        provenance: claim.provenance,
                        standing: claim.standing,
                        note: claim.details.clone(),
                        recorded_by: claim.app.clone(),
                    },
                ))
            })
            .collect()
    }
}

impl State {
    /// **The targets of the write holding each key of a thing**, from the
    /// streams of that thing alone: the newest write that reaches the thing from
    /// an active claim, a cleared key pointing at none.
    fn held_targets(&self, subject: &ObjectId) -> BTreeMap<String, Vec<ObjectId>> {
        let held = self.streams_of(subject).filter_map(|(key, _)| {
            let write = self.holding_write(subject, key)?;
            let named = (!write.targets.is_empty()).then(|| self.targets_in_value_order(write))?;
            Some((key.0.clone(), named))
        });
        held.collect()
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
        for value in fields.values_mut() {
            *value = self.serve_handles(value).unwrap_or(std::mem::take(value));
        }
        fields
    }

    /// **A value with the marks of stored handles composed to the handles**, or
    /// `None` when it wears none. The one composition a thing's fields and a
    /// record's own fields are served through.
    pub(in crate::log::claims) fn serve_handles(&self, value: &str) -> Option<String> {
        if !value.contains(memory::mention::MARK) {
            return None;
        }
        let items = value.split(',').map(str::trim).map(|item| {
            // A mark naming a thing with no handle is served as the id it names, mark off.
            let marked = memory::stored_handle_id(item);
            let handle = marked.map(|id| self.called(&ObjectId(id.into())));
            let text = (handle.as_ref()).map_or_else(|| item.to_string(), EntityId::to_string);
            (handle, text)
        });
        let items: Vec<_> = items.collect();
        let marked = items.iter().any(|(handle, _)| handle.is_some());
        marked.then(|| memory::list::serve_values(items))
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
        let called = |object: &ObjectId| self.called(object);
        let mut fields = BTreeMap::new();
        let mut sets = BTreeSet::new();
        let mut reaching = BTreeSet::new();
        let mut field_links = BTreeMap::new();
        for (key, write) in self.newest_writes(record) {
            if !write.targets.is_empty() {
                let named = self.targets_in_value_order(write);
                field_links.insert(key.0.clone(), named.iter().map(called).collect());
            }
            // A clear takes the key out of both bags.
            let FieldValue::Set(value) = &write.write else {
                continue;
            };
            if memory::reaches_the_thing(write.class) {
                reaching.insert(key.0.clone());
            }
            if write.class == WriteClass::Sets {
                sets.insert(key.0.clone());
            }
            let served = self.serve_handles(value).unwrap_or_else(|| value.clone());
            fields.insert(key.0, served);
        }
        let edge = self.edge_of(claim);
        let written_by_another = edge
            .as_ref()
            .is_some_and(|edge| edge.shape == memory::EdgeShape::Connection)
            && match &held.first_writer {
                Some(Actor::Bot(bot)) => {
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
            refs: claim.refs.iter().map(called).collect(),
            derived_from: (claim.derived_from.as_ref()).and_then(|source| self.address_of(source)),
            stands_for: (claim.stands_for.iter())
                .filter_map(|source| self.address_of(source))
                .collect(),
            sets,
            reaching,
            field_links,
        })
    }

    /// The newest write of each key a claim wrote.
    pub(super) fn newest_writes(&self, record: &RecordId) -> Vec<(KeyId, &Write)> {
        let streams = self.streams_written_by(record).into_iter();
        let newest = streams.filter_map(|(object, key)| {
            #[cfg(test)]
            apply_cost_tests::note(0);
            let write = self.newest_write(record, &object, &key)?;
            Some((key, write))
        });
        newest.collect()
    }

    /// **The address a claim is served at now**: the handle of its home and its label. One that
    /// the import carried as written points at a record nothing holds, by the id it was filed
    /// under: its home and its label, which holds no `/`.
    pub(super) fn address_of(&self, record: &RecordId) -> Option<FactAddress> {
        let (home, label) = match self.records.get(record) {
            // One that a merge left on the folded thing keeps the address it has there.
            Some(held) => (
                self.handle_worn_by(&held.claim.home),
                held.claim.label.as_str(),
            ),
            None => {
                let (home, label) = record.0.rsplit_once('/')?;
                (self.called(&ObjectId(home.into())), label)
            }
        };
        Some(FactAddress::new(home, FactId(label.into())))
    }

    /// The edge a claim draws, at the handle its object answers to now.
    pub(super) fn edge_of(&self, claim: &ClaimBody) -> Option<memory::Edge> {
        let (shape, object) = claim.edge.as_ref()?;
        Some(memory::Edge {
            shape: memory::EdgeShape::from_token(shape)?,
            object: self.called(object),
        })
    }

    /// **The claims filed on a thing**, whatever their status, by the number of the label and then
    /// the label: its own, and apart from them those a merge left under a folded thing and listed
    /// nowhere, which no read serves as the thing's own.
    pub(super) fn claims_on(&self, object: &ObjectId) -> (Vec<Filed<'_>>, Vec<Filed<'_>>) {
        let home = self.survivor(object);
        let claims = self.records_homed_on(home).into_iter();
        let mut claims: Vec<Filed<'_>> = claims
            .filter_map(|record| self.records.get_key_value(record))
            .collect();
        claims.sort_by(|a, b| {
            memory::claim_label_order(&a.1.claim.label, &b.1.claim.label).then_with(|| a.0.cmp(b.0))
        });
        claims
            .into_iter()
            .partition(|(_, held)| held.claim.home == *home)
    }

    /// The claims filed on this very object: on a folded thing, those a merge left there.
    pub(super) fn facts_homed_on(&self, object: &ObjectId) -> Vec<memory::Fact> {
        let (own, left) = self.claims_on(object);
        let claims = own.into_iter().chain(left);
        let filed = claims.filter(|(_, held)| held.claim.home == *object);
        filed.filter_map(|(id, _)| self.fact(id)).collect()
    }

    /// **The handle an object wore itself**, folded or not, else the id.
    pub(super) fn handle_worn_by(&self, object: &ObjectId) -> EntityId {
        self.own_handle_of(object)
            .or_else(|| self.handle_of(object))
            .unwrap_or_else(|| EntityId(object.0.clone()))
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

    /// When each write of a thing's own row was taken in, those of a thing folded into it apart:
    /// the row and the merge's own write are filed under the folded thing.
    pub(super) fn own_moments(&self, object: &ObjectId) -> impl Iterator<Item = Timestamp> {
        let versions = self.versions.get(object).into_iter().flatten();
        let observed = self.observed.get(object).into_iter().flatten();
        (versions.filter_map(|version| version.written_at))
            .chain(observed.filter_map(|write| write.source_time))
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
        self.own_moments(subject).chain(fields).chain(claimed).max()
    }

    /// **Every write of one claim, oldest first**, the last being the claim now.
    /// A claim the State does not hold has none.
    pub fn claim_history(&self, record: &RecordId) -> &super::SharedList<Revision> {
        static EMPTY: std::sync::LazyLock<super::SharedList<Revision>> =
            std::sync::LazyLock::new(Default::default);
        self.records
            .get(record)
            .map_or(&*EMPTY, |held| &held.history)
    }

    /// The writes of one key that reach a thing, oldest first, built for that key and no other.
    pub fn key_history(&self, object: &ObjectId, key: &str) -> Vec<FieldWrite> {
        let folded = self.redirects.contains_key(object);
        let stream = self.streams.get(&(object.clone(), KeyId(key.into())));
        #[cfg(test)]
        if stream.is_some() {
            apply_cost_tests::note(2);
        }
        let writes = stream.filter(|_| !folded).into_iter();
        let writes = writes.flat_map(|stream| self.in_order(stream));
        let reaching = writes.filter(|(write, _)| memory::reaches_the_thing(write.class));
        reaching
            .map(|(write, record)| self.history_write(write, record))
            .collect()
    }

    /// **The keys a claim keeps off its thing**: those whose newest write there set a value and
    /// does not reach the thing.
    pub(super) fn keys_kept(&self, record: &RecordId) -> BTreeSet<String> {
        let newest = self.newest_writes(record).into_iter();
        let kept = newest.filter(|(_, write)| {
            matches!(write.write, FieldValue::Set(_)) && !memory::reaches_the_thing(write.class)
        });
        kept.map(|(key, _)| key.0).collect()
    }

    /// The writes of a key in the order they were made, each with the claim it came in.
    pub(super) fn in_order<'a>(
        &'a self,
        stream: &'a super::SharedList<Write>,
    ) -> Vec<(&'a Write, &'a Record)> {
        let writes = stream.iter();
        let mut writes: Vec<_> = writes
            .filter_map(|write| Some((write, self.records.get(&write.record)?)))
            .collect();
        writes.sort_by_key(|(write, _)| write.ordinal);
        writes
    }

    /// What a write set, a link in it to a folded thing moved to the survivor. `None` for a write
    /// that took the key off.
    pub(super) fn value_of(&self, write: &Write) -> Option<String> {
        let survivor = |thing: &str| self.survivor(&ObjectId(thing.into())).0.clone();
        match &write.write {
            FieldValue::Set(value) => Some(memory::forward_field_value(value, survivor)),
            FieldValue::Clear | FieldValue::Removed => None,
        }
    }

    fn history_write(&self, write: &Write, record: &Record) -> FieldWrite {
        #[cfg(test)]
        State::note_trail_write();
        let claim = &record.claim;
        FieldWrite {
            written_at: write.written_at,
            recorded_by: claim.app.clone(),
            // The writer is kept as the id its bot is filed under.
            writer: write.writer.as_ref().map(|actor| match actor {
                Actor::Bot(bot) => Actor::Bot(self.called(&ObjectId(bot.0.clone()))),
                other => other.clone(),
            }),
            run: write.run.as_ref().map(|run| run.0.clone()),
            value: self.value_of(write),
            fact: FactAddress::new(self.called(&claim.home), FactId(claim.label.clone())),
            recorded_at: claim.recorded_at,
            status: claim.status,
            provenance: claim.provenance,
            standing: claim.standing,
            note: claim.details.clone(),
        }
    }
}

#[cfg(test)]
pub(super) mod apply_cost_tests;
#[cfg(test)]
mod built_on_tests;
mod by_name;
pub use by_name::MERGE_LOOP;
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
