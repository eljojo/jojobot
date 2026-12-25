//! **What a write to claims needs to know before it is made**, answered from the
//! state alone. Each lookup is a map read: [`State::apply`] keeps the maps, so no
//! lookup scans and nothing here reads a store.
//!
//! - [`State::next_ordinal`]: the place a new write of a key takes in the stream
//!   of an object.
//! - [`State::highest_claim_number`]: the number the next claim of a home counts
//!   up from. This module supplies the number; the rule that uses it is the
//!   admission's.
//! - [`State::highest_merge_number`]: the number of merges applied.
//! - [`State::numbered_member`]: the member a container's number belongs to.
//! - [`State::number_issued`]: whether a claim ever held a number, taken back
//!   or not.
//! - [`State::claim_at`]: the claim an address names.
//!
//! **Each index equals a recomputation from the final state.** The tests hold
//! that against a generated run of events.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use super::super::shared_map::{SharedList, SharedMap, SharedSet};
use super::{ClaimBody, FieldValue, KeyId, MovedRecord, ObjectId, RecordId, State};
use crate::memory::{
    self, EntityId, FactStatus,
    graph::ChildCounts,
    numbered::{NUMBERS_BY, whole_number},
};

/// The claim an address names, and the object it is homed on now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Located {
    pub record: RecordId,
    pub home: ObjectId,
}

/// A numbered member: the container, the key it numbers by, and the number.
type Seat = (ObjectId, String, u64);
type RecordStreams = SharedMap<RecordId, BTreeMap<(ObjectId, KeyId), usize>>;

// Snapshots keep stream membership in the shape older readers use. Positions
// are rebuilt before a restored State serves a read.
fn write_memberships<S: serde::Serializer>(
    written_by: &RecordStreams,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.collect_map(
        written_by
            .iter()
            .map(|(record, streams)| (record, streams.keys().collect::<Vec<_>>())),
    )
}

fn read_memberships<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<RecordStreams, D::Error> {
    let members: BTreeMap<RecordId, BTreeSet<(ObjectId, KeyId)>> =
        serde::Deserialize::deserialize(deserializer)?;
    Ok(members
        .into_iter()
        .map(|(record, streams)| {
            (
                record,
                streams.into_iter().map(|stream| (stream, 0)).collect(),
            )
        })
        .collect())
}

/// **The maps [`State::apply`] keeps.** A merge moves the folded object's
/// projections to its survivor; spellings retain the object that bound them.
#[derive(
    Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
pub(super) struct Indexes {
    /// The highest ordinal written in each stream.
    #[serde(with = "crate::log::shared_map::entries")]
    #[schemars(with = "Vec<((ObjectId, KeyId), u64)>")]
    top_ordinal: SharedMap<(ObjectId, KeyId), u64>,
    /// Per home, how many claims hold each claim number. A count, so a claim
    /// that leaves a home gives its number back.
    claim_numbers: SharedMap<ObjectId, BTreeMap<u64, u32>>,
    merges: u64,
    /// (home, label) to the claim that holds it.
    #[serde(with = "crate::log::shared_map::entries")]
    #[schemars(with = "Vec<((ObjectId, String), RecordId)>")]
    labels: SharedMap<(ObjectId, String), RecordId>,
    /// (home, label) the claim was CREATED under to the claim. A merge changes the
    /// home and the label a claim is served under and never the pair it was filed
    /// under in the store's rows, so this is the key of a write that names the claim
    /// by its row.
    #[serde(with = "crate::log::shared_map::entries")]
    #[schemars(with = "Vec<((ObjectId, String), RecordId)>")]
    origins: SharedMap<(ObjectId, String), RecordId>,
    /// The claims homed on each object, whatever label they hold. A merge that
    /// retains two claims under one label leaves one slot in `labels` and both
    /// claims here.
    homed: SharedMap<ObjectId, SharedSet<RecordId>>,
    /// The spellings bound to each object now, the reverse of the map of
    /// addresses.
    spellings: SharedMap<ObjectId, BTreeSet<String>>,
    /// The records whose newest write of some key names the object as a target,
    /// by the object as it was written.
    referred: SharedMap<ObjectId, SharedSet<RecordId>>,
    /// The objects each record's newest writes name now: what `referred` holds
    /// for the record, so a later write finds what to take back.
    naming: SharedMap<RecordId, BTreeSet<ObjectId>>,
    /// The claims worked out from each claim, by the source's identity. A merge
    /// never changes an identity, so a source that moved is found as before.
    built_on: SharedMap<RecordId, SharedSet<RecordId>>,
    /// The objects whose parent is the key.
    children: SharedMap<ObjectId, SharedSet<ObjectId>>,
    /// The streams each claim wrote to and its newest write's position. Rebuilt
    /// from the streams at restore, so old snapshots need no selector encoding.
    #[serde(
        serialize_with = "write_memberships",
        deserialize_with = "read_memberships"
    )]
    #[schemars(with = "BTreeMap<RecordId, BTreeSet<(ObjectId, KeyId)>>")]
    written_by: RecordStreams,
    #[serde(skip)]
    #[schemars(skip)]
    holding: SharedMap<(ObjectId, KeyId), usize>,
    /// Each seat to the members that hold it; two only if the writes disagree.
    #[serde(with = "crate::log::shared_map::entries")]
    #[schemars(with = "Vec<(Seat, BTreeSet<ObjectId>)>")]
    seats: SharedMap<Seat, BTreeSet<ObjectId>>,
    /// The seats each member holds, to take them back when the member changes.
    held_seats: SharedMap<ObjectId, BTreeSet<Seat>>,
    /// Every seat a claim ever held, whatever became of the claim. Nothing is
    /// removed: a number issued once is never issued again.
    issued: SharedSet<Seat>,
    /// The things each thing points at now, as merge survivors. A thing that
    /// points at none has no entry.
    links_out: SharedMap<ObjectId, BTreeSet<ObjectId>>,
    /// The same pointers read the other way: a thing to the things that point
    /// at it.
    links_in: SharedMap<ObjectId, BTreeSet<ObjectId>>,
}

impl Indexes {
    /// A merge moved a stream and changed each writer's newest position.
    pub(super) fn moved_stream(
        &mut self,
        folded: &(ObjectId, KeyId),
        survivor: &(ObjectId, KeyId),
        writes: &SharedList<super::Write>,
    ) {
        // The claims that wrote the stream wrote it under its new place.
        for (at, write) in writes.iter().enumerate() {
            let streams = self.written_by.entry(write.record.clone()).or_default();
            streams.remove(folded);
            streams.insert(survivor.clone(), at);
        }
        self.top_ordinal.remove(folded);
        self.holding.remove(folded);
        match writes.iter().map(|write| write.ordinal).max() {
            Some(top) => self.top_ordinal.insert(survivor.clone(), top),
            None => self.top_ordinal.remove(survivor),
        };
    }
}

/// The number a label counts as: `f12` is 12. Any other label counts as none.
pub(super) fn claim_number(label: &str) -> Option<u64> {
    whole_number(label.strip_prefix('f')?)
}

pub(super) fn handle_shaped(address: &str) -> bool {
    address.contains(':') && !address.contains(['/', '#'])
}

impl State {
    /// **The objects that stand**: none folded into another.
    pub(super) fn standing_objects(&self) -> impl Iterator<Item = &ObjectId> {
        self.objects
            .keys()
            .filter(|object| !self.redirects.contains_key(*object))
    }

    /// Every claim the state holds, with its identity.
    pub(super) fn all_records(&self) -> impl Iterator<Item = (&RecordId, &super::Record)> {
        self.records.iter()
    }

    /// **The claims homed on an object now**, every one the State holds under it,
    /// found by the index of homes and never by a scan of every claim. A claim a
    /// merge left unmapped is among them, under the survivor, whatever label it
    /// shares with a claim of the survivor's own.
    pub(super) fn records_homed_on(&self, home: &ObjectId) -> Vec<&RecordId> {
        self.indexes
            .homed
            .get(self.survivor(home))
            .into_iter()
            .flatten()
            .filter(|record| !super::supplied::is_defaults(record))
            .collect()
    }

    /// The streams a claim wrote to.
    pub(super) fn streams_written_by(&self, record: &RecordId) -> Vec<(ObjectId, KeyId)> {
        self.indexes
            .written_by
            .get(record)
            .map(|streams| streams.keys().cloned().collect())
            .unwrap_or_default()
    }

    pub(super) fn newest_write(
        &self,
        record: &RecordId,
        subject: &ObjectId,
        key: &KeyId,
    ) -> Option<&super::Write> {
        let stream = (subject.clone(), key.clone());
        self.streams
            .get(&stream)?
            .get(*self.indexes.written_by.get(record)?.get(&stream)?)
    }

    pub(super) fn refresh_holding(&mut self, subject: &ObjectId, key: &KeyId) {
        let stream = (subject.clone(), key.clone());
        match self
            .streams
            .get(&stream)
            .and_then(|writes| self.holding_index(writes))
        {
            Some(at) => self.indexes.holding.insert(stream, at),
            None => self.indexes.holding.remove(&stream),
        };
    }

    pub(super) fn rebuild_write_selectors(&mut self) {
        self.indexes.written_by.clear();
        self.indexes.holding.clear();
        for (stream, writes) in &self.streams {
            for (at, write) in writes.iter().enumerate() {
                self.indexes
                    .written_by
                    .entry(write.record.clone())
                    .or_default()
                    .insert(stream.clone(), at);
            }
        }
        let streams: Vec<_> = self.streams.keys().cloned().collect();
        for (subject, key) in streams {
            self.refresh_holding(&subject, &key);
        }
    }

    /// **The survivor's own current handle.** Numbered aliases and spellings
    /// of folded objects resolve to it without becoming its handle.
    pub(super) fn handle_of(&self, object: &ObjectId) -> Option<crate::memory::EntityId> {
        self.own_handle_of(self.survivor(object))
    }

    /// Refuse malformed new bindings before they become durable. Only the
    /// batch's touched addresses and handles are copied; replay never calls this.
    pub fn check<'a>(
        &self,
        events: impl IntoIterator<Item = &'a super::Event<super::ClaimEvent>>,
    ) -> Result<(), memory::MemoryError> {
        use super::ClaimEvent;

        let mut addresses: BTreeMap<String, Option<ObjectId>> = BTreeMap::new();
        let mut handles: BTreeMap<ObjectId, Option<String>> = BTreeMap::new();
        for event in events {
            match &event.payload {
                ClaimEvent::AddressBound { object, address } => {
                    let previous = addresses
                        .get(address)
                        .cloned()
                        .unwrap_or_else(|| self.addresses.get(address).cloned());
                    if handle_shaped(address) {
                        if let Some(previous) = previous {
                            let handle = handles.entry(previous.clone()).or_insert_with(|| {
                                self.own_handle_of(&previous).map(|handle| handle.0)
                            });
                            if handle.as_deref() == Some(address.as_str()) {
                                *handle = None;
                            }
                        }
                        let handle = handles
                            .entry(object.clone())
                            .or_insert_with(|| self.own_handle_of(object).map(|handle| handle.0));
                        if let Some(held) = handle.as_ref()
                            && held != address
                        {
                            return Err(memory::MemoryError::InvalidFact(format!(
                                "object {} holds current handle {held}; retire it before binding {address}",
                                object.0
                            )));
                        }
                        *handle = Some(address.clone());
                    }
                    addresses.insert(address.clone(), Some(object.clone()));
                }
                ClaimEvent::AddressRetired {
                    object, address, ..
                } => {
                    let held = addresses
                        .get(address)
                        .cloned()
                        .unwrap_or_else(|| self.addresses.get(address).cloned());
                    if held.as_ref() != Some(object) {
                        return Err(memory::MemoryError::InvalidFact(format!(
                            "object {} does not hold the spelling {address} it would retire",
                            object.0
                        )));
                    }
                    addresses.insert(address.clone(), None);
                    if handle_shaped(address) {
                        handles.insert(object.clone(), None);
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// **The handle an object wore itself**, folded or not.
    ///
    /// Spellings retain their original owner, so this reads the same binding
    /// before and after a merge without following the redirect.
    pub(super) fn own_handle_of(&self, object: &ObjectId) -> Option<crate::memory::EntityId> {
        self.own_handle_str(object)
            .map(|address| crate::memory::EntityId(address.to_string()))
    }

    /// **The handle an object wore itself, borrowed**: the same answer as
    /// [`Self::own_handle_of`] with nothing built, for a pass over every thing.
    pub(super) fn own_handle_str(&self, object: &ObjectId) -> Option<&str> {
        self.indexes
            .spellings
            .get(object)?
            .iter()
            .find(|address| handle_shaped(address))
            .map(String::as_str)
    }

    pub(super) fn bind_spelling(&mut self, object: &ObjectId, address: &str) {
        let spellings = self.indexes.spellings.entry(object.clone()).or_default();
        spellings.insert(address.to_string());
        self.relist(object);
    }

    pub(super) fn unbind_spelling(&mut self, object: &ObjectId, address: &str) {
        if let Some(held) = self.indexes.spellings.get_mut(object) {
            held.remove(address);
            if held.is_empty() {
                self.indexes.spellings.remove(object);
            }
        }
        self.relist(object);
    }

    /// **The ordinal a new write of `key` on `object` takes**: one past the
    /// highest in its stream, and one for a stream nothing was written to. The
    /// object is followed to its merge survivor.
    pub fn next_ordinal(&self, object: &ObjectId, key: &KeyId) -> u64 {
        self.indexes
            .top_ordinal
            .get(&(self.survivor(object).clone(), key.clone()))
            .map_or(1, |top| top.saturating_add(1))
    }

    /// **The highest claim number any claim homed on `home` holds**, archived and
    /// taken-back claims included; zero for a home with none. A label `fN` holds
    /// N; any other label holds none.
    pub fn highest_claim_number(&self, home: &ObjectId) -> u64 {
        self.indexes
            .claim_numbers
            .get(self.survivor(home))
            .and_then(|held| held.keys().next_back().copied())
            .unwrap_or(0)
    }

    /// Numbers the store left empty count as used: they are never reissued.
    pub(super) fn leave_merge_numbers_empty(&mut self, count: u64) {
        self.indexes.merges += count;
    }

    /// **The number of the latest merge**: merges are numbered from one in the
    /// order they were applied, so this is how many have been.
    pub fn highest_merge_number(&self) -> u64 {
        self.indexes.merges
    }

    /// **The member of `container` that holds `number` under `key`.** A container
    /// numbers its members by the key its `numbers_by` field holds; its members
    /// are every object under it by parent, however deep, that holds a whole
    /// number under that key. An archived member keeps its number.
    pub fn numbered_member(
        &self,
        container: &ObjectId,
        key: &str,
        number: u64,
    ) -> Option<&ObjectId> {
        self.indexes
            .seats
            .get(&(self.survivor(container).clone(), key.to_string(), number))?
            .iter()
            .next()
    }

    /// **Whether a claim ever held `number` under `key` in `container`**, one
    /// that stands, one taken back, or one on a member since archived. A
    /// claim counts by its newest write of the key: an earlier wording it was
    /// edited away from never held the number.
    pub fn number_issued(&self, container: &ObjectId, key: &str, number: u64) -> bool {
        self.indexes
            .issued
            .contains(&(self.survivor(container).clone(), key.to_string(), number))
    }

    /// **The containers above `member` that number their members**, nearest
    /// first, each with the key it numbers by.
    pub(super) fn numbering_scopes(&self, member: &ObjectId) -> Vec<(ObjectId, String)> {
        self.ancestors(member)
            .into_iter()
            .filter_map(|container| {
                let key = self.numbers_by(&container)?;
                Some((container, key))
            })
            .collect()
    }

    /// **The handle a spelling stands for now**, whether the object answers to it
    /// or gave it up: a spelling it answers to wins, then one it gave up, and a
    /// merged object's follows it to its survivor. `None` for a spelling no object
    /// ever wore.
    pub fn canonical_handle(&self, spelling: &str) -> Option<crate::memory::EntityId> {
        let object = match self.resolve(spelling) {
            Some(object) => object,
            None => self.survivor(self.retired_addresses.get(spelling)?),
        };
        self.handle_of(object)
    }

    /// **The record created under a home and a label**, as the store's rows file it:
    /// the home and the label of its first write, whatever a merge has since made
    /// of the ones it is served under. The first record to have been made under
    /// the pair answers.
    pub fn record_at_origin(&self, home: &ObjectId, label: &str) -> Option<RecordId> {
        self.indexes
            .origins
            .get(&(home.clone(), label.to_string()))
            .cloned()
    }

    /// Note where a record was created. Called once, when the first write of the
    /// record is applied.
    pub(super) fn note_origin(&mut self, record: &RecordId, claim: &ClaimBody) {
        self.indexes
            .origins
            .entry((claim.home.clone(), claim.label.clone()))
            .or_insert_with(|| record.clone());
    }

    /// **The claim an address names**: a spelling of the object, a `#`, and the
    /// label the claim is served under. The spelling may be one the object
    /// answers to now or one it gave up, and a merged object's follows it to its
    /// survivor.
    pub fn claim_at(&self, address: &str) -> Option<Located> {
        let (spelling, label) = address.rsplit_once('#')?;
        let object = match self.resolve(spelling) {
            Some(object) => object,
            None => self.survivor(self.retired_addresses.get(spelling)?),
        };
        let record = self
            .indexes
            .labels
            .get(&(object.clone(), label.to_string()))?;
        let home = self.survivor(&self.records.get(record)?.claim.home).clone();
        Some(Located {
            record: record.clone(),
            home,
        })
    }

    /// **The claim an address minted before a merge names**: the label a merge gave
    /// the claim it moved, when the spelling is a folded thing's and the merge listed
    /// that label. Asked by a write: an edit through the address a claim was made
    /// under changes that claim, not the survivor's own claim at the same label.
    /// `None` when no merge listed it, and the plain reading stands.
    pub fn claim_at_before_merges(&self, address: &str) -> Option<Located> {
        let (spelling, label) = address.rsplit_once('#')?;
        let named = match self.addresses.get(spelling) {
            Some(object) => object,
            None => self.retired_addresses.get(spelling)?,
        };
        let mut at = named.clone();
        let mut label = label.to_string();
        let mut moved = false;
        while let Some(entry) = self.merge_log.iter().find(|entry| entry.folded == at) {
            if let Some((_, new)) = entry.relabelled.iter().find(|(old, _)| *old == label) {
                label = new.clone();
                moved = true;
            }
            at = entry.survivor.clone();
        }
        if !moved {
            return None;
        }
        let record = self
            .indexes
            .labels
            .get(&(self.survivor(&at).clone(), label))?;
        let home = self.survivor(&self.records.get(record)?.claim.home).clone();
        Some(Located {
            record: record.clone(),
            home,
        })
    }

    // The hooks `apply` calls. Each keeps the maps above with the change.

    pub(super) fn index_object(
        &mut self,
        object: &ObjectId,
        before: Option<Option<ObjectId>>,
        parent: &Option<ObjectId>,
    ) {
        if before.as_ref() == Some(parent) {
            return;
        }
        if let Some(Some(old)) = &before {
            let key = self.survivor(old).clone();
            if let Some(held) = self.indexes.children.get_mut(&key) {
                held.remove(object);
            }
        }
        if let Some(new) = parent {
            let key = self.survivor(new).clone();
            self.indexes
                .children
                .entry(key)
                .or_default()
                .insert(object.clone());
        }
        self.refresh_subtree(object);
    }

    pub(super) fn index_record(
        &mut self,
        record: &RecordId,
        before: Option<&ClaimBody>,
        claim: &ClaimBody,
    ) {
        if let Some(before) = before {
            self.unindex_claim(record, before);
        }
        self.index_claim(record, claim, false);
        // The claim's status or standing decides what its writes fold to.
        let wrote = self.streams_written_by(record);
        let subjects: BTreeSet<ObjectId> =
            wrote.iter().map(|(subject, _)| subject.clone()).collect();
        for (subject, key) in wrote {
            self.refresh_written(&subject, &key);
        }
        for subject in subjects {
            self.refresh_links(&subject);
        }
    }

    /// **Index a claim by its address and its parts.** `listed` is a claim a merge
    /// lists at a label: it is the owner of that address, even when a claim an
    /// earlier merge left unlisted already fills it.
    fn index_claim(&mut self, record: &RecordId, claim: &ClaimBody, listed: bool) {
        if let Some(source) = &claim.derived_from {
            self.indexes
                .built_on
                .entry(source.clone())
                .or_default()
                .insert(record.clone());
        }
        let home = self.survivor(&claim.home).clone();
        if let Some(number) = claim_number(&claim.label) {
            *self
                .indexes
                .claim_numbers
                .entry(home.clone())
                .or_default()
                .entry(number)
                .or_insert(0) += 1;
        }
        self.indexes
            .homed
            .entry(home.clone())
            .or_default()
            .insert(record.clone());
        // A label another claim already serves stays that claim's: a claim a
        // merge left unlisted is homed on the folded object and shares the
        // survivor's label, and editing it must not take the address over. A claim
        // a merge lists is served at the label it lists, and the unlisted claim
        // that held it is reached through its home.
        if listed {
            self.indexes
                .labels
                .insert((home, claim.label.clone()), record.clone());
        } else {
            self.indexes
                .labels
                .entry((home, claim.label.clone()))
                .or_insert_with(|| record.clone());
        }
    }

    fn unindex_claim(&mut self, record: &RecordId, claim: &ClaimBody) {
        if let Some(source) = &claim.derived_from
            && let Some(held) = self.indexes.built_on.get_mut(source)
        {
            held.remove(record);
            if held.is_empty() {
                self.indexes.built_on.remove(source);
            }
        }
        let home = self.survivor(&claim.home).clone();
        if let Some(number) = claim_number(&claim.label)
            && let Some(held) = self.indexes.claim_numbers.get_mut(&home)
            && let Some(count) = held.get_mut(&number)
        {
            *count -= 1;
            if *count == 0 {
                held.remove(&number);
            }
        }
        if let Some(held) = self.indexes.homed.get_mut(&home) {
            held.remove(record);
            if held.is_empty() {
                self.indexes.homed.remove(&home);
            }
        }
        let at = (home, claim.label.clone());
        if self.indexes.labels.get(&at) == Some(record) {
            self.indexes.labels.remove(&at);
        }
    }

    pub(super) fn index_write(
        &mut self,
        record: &RecordId,
        subject: &ObjectId,
        key: &KeyId,
        ordinal: u64,
    ) {
        let stream = (subject.clone(), key.clone());
        let top = self.indexes.top_ordinal.entry(stream.clone()).or_default();
        *top = (*top).max(ordinal);
        self.indexes
            .written_by
            .entry(record.clone())
            .or_default()
            .insert(
                stream.clone(),
                self.streams
                    .get(&stream)
                    .map_or(0, |writes| writes.len() - 1),
            );
        self.refresh_written(subject, key);
        // Only the write just applied issues a number, and only while the
        // container numbers by the key; a revision later reads no stream's last.
        if key.0 != NUMBERS_BY {
            self.issue_written(subject, key);
        }
        self.refresh_links(subject);
        self.refresh_naming(record);
    }

    /// **Which objects the newest write of each key of a record names**, kept for
    /// the question of who points at a thing. A key written empty names nobody.
    pub(super) fn refresh_naming(&mut self, record: &RecordId) {
        let mut now: BTreeSet<ObjectId> = BTreeSet::new();
        for (subject, key) in self.streams_written_by(record) {
            let newest = self.newest_write(record, &subject, &key);
            if let Some(write) = newest
                && matches!(write.write, super::FieldValue::Set(_))
            {
                now.extend(write.targets.iter().cloned());
            }
        }
        let before = self.indexes.naming.remove(record).unwrap_or_default();
        for gone in before.difference(&now) {
            if let Some(held) = self.indexes.referred.get_mut(gone) {
                held.remove(record);
                if held.is_empty() {
                    self.indexes.referred.remove(gone);
                }
            }
        }
        for added in now.difference(&before) {
            self.indexes
                .referred
                .entry(added.clone())
                .or_default()
                .insert(record.clone());
        }
        if !now.is_empty() {
            self.indexes.naming.insert(record.clone(), now);
        }
    }

    /// **The claims worked out from a claim**, by its identity.
    pub(super) fn records_built_on(&self, source: &RecordId) -> BTreeSet<&RecordId> {
        self.indexes
            .built_on
            .get(source)
            .into_iter()
            .flatten()
            .collect()
    }

    /// **The records whose newest write of a key names a thing**, found through
    /// the thing and what was folded into it, and never by a scan of every record.
    pub(super) fn records_naming(&self, object: &ObjectId) -> BTreeSet<&RecordId> {
        let root = self.survivor(object);
        std::iter::once(root)
            .chain(self.folded_under.get(root).into_iter().flatten())
            .filter_map(|held| self.indexes.referred.get(held))
            .flatten()
            .collect()
    }

    /// **The records whose newest write of a key names this object itself**, with
    /// nothing folded into it and no survivor followed.
    pub(super) fn records_naming_exactly(&self, object: &ObjectId) -> BTreeSet<&RecordId> {
        self.indexes
            .referred
            .get(object)
            .into_iter()
            .flatten()
            .collect()
    }

    /// Before a merge changes anything: the claims it moves give up the number
    /// and label they hold under the home they are on.
    pub(super) fn index_before_merge(&mut self, records: &[MovedRecord]) {
        for moved in records {
            if let Some(held) = self.records.get(&moved.record) {
                let claim = held.claim.clone();
                self.unindex_claim(&moved.record, &claim);
            }
        }
    }

    /// The things filed directly under `object`, a merge survivor: the archived ones
    /// too, and none that was folded into another.
    pub(super) fn children_filed_under(&self, object: &ObjectId) -> Vec<ObjectId> {
        self.indexes
            .children
            .get(object)
            .into_iter()
            .flatten()
            .filter(|child| !self.redirects.contains_key(*child))
            .cloned()
            .collect()
    }

    /// After a merge changed the state: what the folded object held moves to its
    /// survivor, the moved claims take the labels they are served under, and
    /// every seat that can have changed is read again.
    pub(super) fn index_after_merge(
        &mut self,
        folded: &ObjectId,
        survivor: &ObjectId,
        before: Option<&ObjectId>,
        records: &[MovedRecord],
        numbered: bool,
    ) {
        if let Some(numbers) = self.indexes.claim_numbers.remove(folded) {
            let into = self
                .indexes
                .claim_numbers
                .entry(survivor.clone())
                .or_default();
            for (number, count) in numbers {
                *into.entry(number).or_insert(0) += count;
            }
        }
        // A number issued under the folded container is issued under the
        // survivor: the store derives retired numbers from the members' claims,
        // which a merge does not change.
        let issued: Vec<Seat> = self
            .indexes
            .issued
            .iter()
            .filter(|(container, _, _)| container == folded)
            .cloned()
            .collect();
        for seat in issued {
            self.indexes.issued.remove(&seat);
            self.indexes
                .issued
                .insert((survivor.clone(), seat.1, seat.2));
        }
        // The moved claims take their labels first, so a label a merge lists
        // is served to the claim it lists, and the leftover slots below only
        // fill labels nobody serves.
        for moved in records {
            if let Some(held) = self.records.get(&moved.record) {
                let claim = held.claim.clone();
                self.index_claim(&moved.record, &claim, true);
            }
        }
        let labels: Vec<(ObjectId, String)> = self
            .indexes
            .labels
            .range((folded.clone(), String::new())..)
            .map(|(at, _)| at.clone())
            .take_while(|(home, _)| home == folded)
            .collect();
        for at in labels {
            // A claim the merge did not list keeps the label it had, but a
            // label the survivor already serves stays the survivor's own: the
            // unlisted claim is reached through its home, not through the address.
            if let Some(record) = self.indexes.labels.remove(&at) {
                self.indexes
                    .labels
                    .entry((survivor.clone(), at.1))
                    .or_insert(record);
            }
        }
        // Every claim still homed on the folded object, mapped or not, is the
        // survivor's to hold; a shared label does not lose one of them here.
        if let Some(left) = self.indexes.homed.remove(folded) {
            self.indexes
                .homed
                .entry(survivor.clone())
                .or_default()
                .extend(left);
        }
        if let Some(children) = self.indexes.children.remove(folded) {
            self.indexes
                .children
                .entry(survivor.clone())
                .or_default()
                .extend(children);
        }
        // `before` is the end of the chain the folded thing was already on: its
        // children are filed there, and their parent leads to the survivor now.
        for child in before
            .and_then(|end| self.indexes.children.get(end))
            .cloned()
            .unwrap_or_default()
        {
            let parent = self
                .objects
                .get(&child)
                .and_then(|body| body.parent.as_ref());
            if parent.is_some_and(|parent| self.survivor(parent) == survivor) {
                if let Some(held) = before.and_then(|end| self.indexes.children.get_mut(end)) {
                    held.remove(&child);
                }
                self.indexes
                    .children
                    .entry(survivor.clone())
                    .or_default()
                    .insert(child);
            }
        }
        // A redirect the store never numbered folds the object and is not counted.
        if numbered {
            self.indexes.merges += 1;
        }
        self.release_seats(folded);
        self.refresh_subtree(survivor);
        self.relink_after_merge(folded, survivor);
    }

    // Links: who points at whom.

    /// **The things a thing points at now**: the frozen targets of the write
    /// holding each of its keys, a cleared or retracted key pointing at none.
    /// Read from the streams of the thing alone.
    fn links_computed(&self, subject: &ObjectId) -> BTreeSet<ObjectId> {
        let mut out = BTreeSet::new();
        for (key, _) in self.streams_of(subject) {
            if let Some(write) = self.holding_write(subject, key) {
                out.extend(self.survivors_of(&write.targets));
            }
        }
        out
    }

    /// **The write that holds a key now**, decided as the fold of the fields
    /// decides it: the writes that reach the thing from an active claim, in
    /// ordinal order. A write takes the key; a clear takes it off only when the
    /// clearing claim is the one holding it (a stored clear, `Removed`, takes it off
    /// whichever claim held it), and otherwise withdraws nothing the
    /// thing holds. A key a clear holds points at none, so no clear is returned,
    /// and an older write does not return. The one owner of that choice, for the
    /// link maps and for the scan.
    fn holding_index(&self, stream: &SharedList<super::Write>) -> Option<usize> {
        // A write joins the end of its stream, and a merge sorts the streams it joins
        // by ordinal; the ordinal says which write is newest.
        let mut reaching: Vec<_> = stream
            .iter()
            .enumerate()
            .filter(|(_, write)| {
                #[cfg(test)]
                super::reads::apply_cost_tests::note(1);
                memory::reaches_the_thing(write.class)
                    && self
                        .records
                        .get(&write.record)
                        .is_some_and(|record| record.claim.status == FactStatus::Active)
            })
            .collect();
        reaching.sort_by_key(|(_, write)| write.ordinal);
        let mut holder: Option<usize> = None;
        for (at, write) in reaching {
            let effect = match write.write {
                FieldValue::Set(_) => memory::KeyEffect::Sets,
                FieldValue::Clear => memory::KeyEffect::Clears,
                FieldValue::Removed => memory::KeyEffect::Removes,
            };
            let held = holder.map(|held| &stream[held].record);
            holder = match memory::holder_after(held, &write.record, effect) {
                Some(_) if effect == memory::KeyEffect::Sets => Some(at),
                Some(_) => holder,
                None => None,
            };
        }
        holder
    }

    pub(super) fn holding_write(&self, subject: &ObjectId, key: &KeyId) -> Option<&super::Write> {
        let stream = (subject.clone(), key.clone());
        self.streams
            .get(&stream)?
            .get(*self.indexes.holding.get(&stream)?)
    }

    /// The merge survivors of some objects, each once, in the order first met.
    pub(super) fn survivors_of(&self, targets: &[ObjectId]) -> Vec<ObjectId> {
        let mut seen = BTreeSet::new();
        targets
            .iter()
            .map(|target| self.survivor(target).clone())
            .filter(|survivor| seen.insert(survivor.clone()))
            .collect()
    }

    /// Read again what one thing points at, and move the maps by the difference.
    fn refresh_links(&mut self, subject: &ObjectId) {
        let subject = self.survivor(subject).clone();
        let now = self.links_computed(&subject);
        let before = self.indexes.links_out.remove(&subject).unwrap_or_default();
        for target in before.difference(&now) {
            if let Some(pointing) = self.indexes.links_in.get_mut(target) {
                pointing.remove(&subject);
                if pointing.is_empty() {
                    self.indexes.links_in.remove(target);
                }
            }
        }
        for target in now.difference(&before) {
            self.indexes
                .links_in
                .entry(target.clone())
                .or_default()
                .insert(subject.clone());
        }
        if !now.is_empty() {
            self.indexes.links_out.insert(subject, now);
        }
    }

    /// After a merge: what the folded thing pointed at is the survivor's to
    /// point at, and what pointed at the folded thing points at the survivor.
    fn relink_after_merge(&mut self, folded: &ObjectId, survivor: &ObjectId) {
        let pointing: Vec<ObjectId> = self
            .indexes
            .links_in
            .get(folded)
            .into_iter()
            .flatten()
            .filter(|subject| *subject != folded)
            .cloned()
            .collect();
        for target in self.indexes.links_out.remove(folded).unwrap_or_default() {
            if let Some(held) = self.indexes.links_in.get_mut(&target) {
                held.remove(folded);
                if held.is_empty() {
                    self.indexes.links_in.remove(&target);
                }
            }
        }
        for subject in pointing {
            self.refresh_links(&subject);
        }
        self.refresh_links(survivor);
    }

    /// **The objects a thing points at now.**
    pub fn links_from(&self, subject: &ObjectId) -> BTreeSet<ObjectId> {
        self.indexes
            .links_out
            .get(self.survivor(subject))
            .cloned()
            .unwrap_or_default()
    }

    /// **The things that point at an object now.**
    pub fn links_into(&self, target: &ObjectId) -> BTreeSet<ObjectId> {
        self.indexes
            .links_in
            .get(self.survivor(target))
            .cloned()
            .unwrap_or_default()
    }

    /// **The objects a thing points at under one key now**, as merge survivors.
    /// Read from the one stream the key names, so it costs one lookup and no walk.
    pub fn links_from_key(&self, subject: &ObjectId, key: &KeyId) -> BTreeSet<ObjectId> {
        self.holding_write(self.survivor(subject), key)
            .map(|write| self.survivors_of(&write.targets).into_iter().collect())
            .unwrap_or_default()
    }

    /// **The things that point at an object under one key now.** The links map
    /// names who points at the object under any key; each of those is asked
    /// for the one key, so the cost follows the pointers to the object and not
    /// the size of the State.
    pub fn links_into_key(&self, target: &ObjectId, key: &KeyId) -> BTreeSet<ObjectId> {
        let target = self.survivor(target);
        self.links_into(target)
            .into_iter()
            .filter(|subject| self.links_from_key(subject, key).contains(target))
            .collect()
    }

    // Seats: who holds which number under which container.

    /// What the fold gives one key of an object. The declared types are not in
    /// this state, so a key counts as an ordinary one: the newest write wins.
    fn held_value(&self, subject: &ObjectId, key: &str) -> Option<String> {
        let writes = self.key_writes_of(subject, &KeyId(key.to_string()));
        memory::folded_fields(&writes, &[]).remove(key)
    }

    /// The key an object numbers its members by, if it numbers them.
    pub(super) fn numbers_by(&self, object: &ObjectId) -> Option<String> {
        let key = self.held_value(object, NUMBERS_BY)?;
        let key = key.trim();
        (!key.is_empty()).then(|| key.to_string())
    }

    /// **Every object under `root` by parent**, archived ones included, none
    /// folded into another, the root left out.
    pub(super) fn members_below(&self, root: &ObjectId) -> Vec<ObjectId> {
        self.subtree(root)
            .into_iter()
            .skip(1)
            .filter(|object| !self.redirects.contains_key(object))
            .collect()
    }

    /// **How many things sit under `parent`**: its direct children that stand, those
    /// archived, and every thing that stands anywhere below it. An archived child hides
    /// what sits under it, and parents that loop are walked once. Nothing sits under a
    /// handle whose thing was folded away: the fold moved its children to the survivor.
    /// `projected` is how many live rows the State does not hold sit directly under each
    /// thing.
    pub(crate) fn child_counts(
        &self,
        parent: &EntityId,
        projected: &HashMap<&EntityId, usize>,
    ) -> ChildCounts {
        let mut counts = ChildCounts {
            parent: parent.clone(),
            live: 0,
            archived: 0,
            subtree: 0,
        };
        let Some(root) = self
            .resolve(parent.as_str())
            .filter(|root| self.own_handle_str(root) == Some(parent.as_str()))
        else {
            return counts;
        };
        let mut seen = BTreeSet::from([root]);
        let mut next = vec![root];
        while let Some(node) = next.pop() {
            let direct = node == root;
            if !projected.is_empty()
                && let Some(rows) = self.handle_of(node).and_then(|id| projected.get(&id))
            {
                counts.live += if direct { *rows } else { 0 };
                counts.subtree += rows;
            }
            for child in self.indexes.children.get(node).into_iter().flatten() {
                let served = self
                    .own_handle_of(child)
                    .is_some_and(|id| id.kind().is_some());
                if !served || self.redirects.contains_key(child) {
                    continue;
                }
                let archived = self.objects.get(child).is_none_or(|body| body.archived);
                match (direct, archived) {
                    (true, true) => counts.archived += 1,
                    (true, false) => counts.live += 1,
                    (false, _) => {}
                }
                if !archived && seen.insert(child) {
                    counts.subtree += 1;
                    next.push(child);
                }
            }
        }
        counts
    }

    /// **The numbers a claim once held under `key` in `container` that nobody
    /// holds now**: issued, and taken back.
    pub(super) fn issued_unheld(&self, container: &ObjectId, key: &str) -> BTreeSet<u64> {
        self.issued_numbers(container, key)
            .filter(|number| self.numbered_member(container, key, *number).is_none())
            .collect()
    }

    /// The collection's record under one key, without scanning other collections.
    pub(super) fn issued_numbers<'a>(
        &'a self,
        container: &ObjectId,
        key: &str,
    ) -> impl Iterator<Item = u64> + 'a {
        let container = self.survivor(container);
        self.indexes
            .issued
            .range(
                (container.clone(), key.to_string(), 0)
                    ..=(container.clone(), key.to_string(), u64::MAX),
            )
            .map(|(_, _, number)| *number)
    }

    /// The objects above one by parent, nearest first, merged objects followed
    /// to their survivors. A parent that loops back ends the walk.
    fn ancestors(&self, object: &ObjectId) -> Vec<ObjectId> {
        let start = self.survivor(object).clone();
        let mut out: Vec<ObjectId> = Vec::new();
        let mut at = start.clone();
        while let Some(parent) = self.objects.get(&at).and_then(|body| body.parent.as_ref()) {
            let parent = self.survivor(parent).clone();
            if parent == start || out.contains(&parent) {
                break;
            }
            out.push(parent.clone());
            at = parent;
        }
        out
    }

    /// **Where a thing sits in the tree**: the handles above it and its own,
    /// root first. A parent nothing answers to ends the walk, so the thing under
    /// it is the root of what can be reached. `None` for a handle that names
    /// nothing.
    pub fn ancestry(&self, thing: &EntityId) -> Option<Vec<EntityId>> {
        let object = self.resolve(&thing.0)?;
        let above = self.ancestors(object);
        let mut chain = vec![self.handle_of(object)?];
        chain.extend(above.iter().map_while(|parent| self.handle_of(parent)));
        chain.reverse();
        Some(chain)
    }

    /// The object and everything under it by parent.
    fn subtree(&self, root: &ObjectId) -> Vec<ObjectId> {
        let root = self.survivor(root).clone();
        let mut seen = BTreeSet::from([root.clone()]);
        let mut order = vec![root];
        let mut next = 0;
        while let Some(node) = order.get(next).cloned() {
            next += 1;
            for child in self.indexes.children.get(&node).into_iter().flatten() {
                // A folded object's children moved to its survivor.
                if self.survivor(child) == child && seen.insert(child.clone()) {
                    order.push(child.clone());
                }
            }
        }
        order
    }

    /// A write of `key` on `subject`, or a revision of a claim that wrote it,
    /// changed what the subject holds. It reads the seats again and issues
    /// nothing: a number is issued by the write that makes it and by no later
    /// revision ([`Self::issue_written`]).
    fn refresh_written(&mut self, subject: &ObjectId, key: &KeyId) {
        self.refresh_holding(subject, key);
        // What the thing holds is folded again, so a read takes the held fold.
        self.refold(subject);
        if key.0 == NUMBERS_BY {
            self.refresh_subtree(subject);
        } else {
            self.refresh_member(subject);
        }
    }

    /// **The number the write just applied issues**, under every container above
    /// the member that numbers by the key, whatever became of the claim after.
    fn issue_written(&mut self, member: &ObjectId, key: &KeyId) {
        let member = self.survivor(member).clone();
        let Some(write) = self
            .streams
            .get(&(member.clone(), key.clone()))
            .and_then(|stream| stream.last())
            .filter(|write| memory::reaches_the_thing(write.class))
        else {
            return;
        };
        let FieldValue::Set(value) = &write.write else {
            return;
        };
        let Some(number) = whole_number(value) else {
            return;
        };
        let issued: Vec<Seat> = self
            .ancestors(&member)
            .into_iter()
            .filter(|container| self.numbers_by(container).as_deref() == Some(key.0.as_str()))
            .map(|container| (container, key.0.clone(), number))
            .collect();
        self.indexes.issued.extend(issued);
    }

    fn refresh_subtree(&mut self, root: &ObjectId) {
        for member in self.subtree(root) {
            self.refresh_member(&member);
        }
    }

    /// Read again every seat one object holds, under every container above it.
    fn refresh_member(&mut self, member: &ObjectId) {
        let member = self.survivor(member).clone();
        self.release_seats(&member);
        let mut held: BTreeSet<Seat> = BTreeSet::new();
        for container in self.ancestors(&member) {
            let Some(key) = self.numbers_by(&container) else {
                continue;
            };
            if let Some(number) = self
                .held_value(&member, &key)
                .as_deref()
                .and_then(whole_number)
            {
                held.insert((container, key, number));
            }
        }
        // A number held now is issued; a number a taken-back claim wrote before
        // the container numbered, or before the member joined it, never was.
        self.indexes.issued.extend(held.iter().cloned());
        for seat in &held {
            self.indexes
                .seats
                .entry(seat.clone())
                .or_default()
                .insert(member.clone());
        }
        if !held.is_empty() {
            self.indexes.held_seats.insert(member, held);
        }
    }

    fn release_seats(&mut self, member: &ObjectId) {
        for seat in self.indexes.held_seats.remove(member).into_iter().flatten() {
            if let Some(members) = self.indexes.seats.get_mut(&seat) {
                members.remove(member);
                if members.is_empty() {
                    self.indexes.seats.remove(&seat);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
