//! **What a reader asks of a thing or of a claim by its name.** A thing's name is a handle it wears
//! or wore, or its number under a collection; a claim's is the name of its thing and a label. Each
//! read finds the thing by one question ([`State::sound`]) and serves every stored mark as the
//! handle it stands for now.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use jiff::Timestamp;

use super::super::{KeyId, State};
use crate::log::{ObjectId, RecordId};
use crate::memory::mention::serve_read;
use crate::memory::search::DocScan;
use crate::memory::{
    self, ClaimWrite, Damaged, Entity, EntityId, EntityKind, Fact, FactAddress, FactId,
    FieldBacking, MemoryError,
};

impl State {
    /// **The thing a name stands for, when it can be read**: a thing folded into another reads as
    /// its survivor. A name nothing answers to is refused with what it nearly was.
    pub fn sound(&self, name: &EntityId) -> Result<&ObjectId, MemoryError> {
        let object = self
            .resolved_object(name)
            .ok_or_else(|| self.unknown_entity(name))?;
        self.readable(object)?;
        Ok(object)
    }

    /// **A thing whose chain a merge loop damaged is not served**: the damage is a person's to
    /// repair, and the answer names the things in the loop (rule 130).
    pub(in crate::log::claims) fn readable(&self, object: &ObjectId) -> Result<(), MemoryError> {
        match self.merge_damage.get(self.survivor(object)) {
            Some(looped) => Err(damage_among(
                looped.iter().map(|thing| self.handle_worn_by(thing)),
            )),
            None => Ok(()),
        }
    }

    /// The same of everything a browse of a kind offers: a read that keeps some of them cannot
    /// say what a damaged one holds.
    pub(super) fn readable_kind(&self, kind: Option<EntityKind>) -> Result<(), MemoryError> {
        if self.merge_damage.is_empty() {
            return Ok(());
        }
        let damaged = self
            .browse(kind)
            .filter(|(object, _)| self.readable(object).is_err());
        let damaged: Vec<_> = damaged.map(|(_, handle)| EntityId(handle.into())).collect();
        match damaged.is_empty() {
            true => Ok(()),
            false => Err(damage_among(damaged)),
        }
    }

    /// [`State::listing`] as a reader is served it.
    pub fn listed(&self, kind: Option<EntityKind>) -> Vec<Entity> {
        let mut listed = self.listing(kind);
        serve_read(self, &mut listed);
        listed
    }

    /// What a thing holds.
    pub fn fields_of(&self, name: &EntityId) -> Result<BTreeMap<String, String>, MemoryError> {
        Ok(self.fields_read(self.sound(name)?))
    }

    pub(in crate::log::claims) fn fields_read(
        &self,
        object: &ObjectId,
    ) -> BTreeMap<String, String> {
        let mut fields = self.fields_served(object, &self.declared_types_shared());
        serve_read(self, [&mut fields]);
        fields
    }

    /// The claim behind each value a thing holds.
    pub fn backing_of(
        &self,
        name: &EntityId,
    ) -> Result<BTreeMap<String, FieldBacking>, MemoryError> {
        let mut backing = self.backing(self.sound(name)?, &self.declared_types_shared());
        serve_read(self, backing.values_mut());
        Ok(backing)
    }

    /// **A thing's document**, with its claims when they are asked for. `None` for a name that is
    /// not the thing's own handle; one folded into another answers with the page it kept.
    pub fn page_of(&self, handle: &EntityId, claims: bool) -> Result<Option<DocScan>, MemoryError> {
        let Some(object) = self.resolved_object(handle) else {
            return Ok(None);
        };
        self.readable(object)?;
        let own = self.addresses.get(&handle.0);
        let own = own.filter(|own| self.own_handle_str(own) == Some(handle.as_str()));
        let mut page = own.and_then(|own| self.document(own, claims));
        serve_read(self, &mut page);
        Ok(page)
    }

    /// **What each claim of a thing kept for itself under a key at a moment**, by the claim's
    /// label. A write nobody stamped is older than every stamped one.
    pub fn kept_at(
        &self,
        name: &EntityId,
        key: &str,
        moment: Timestamp,
    ) -> Result<HashMap<FactId, String>, MemoryError> {
        let stream = (self.sound(name)?.clone(), KeyId(key.into()));
        let mut kept = HashMap::new();
        for (write, record) in
            (self.streams.get(&stream).into_iter()).flat_map(|it| self.in_order(it))
        {
            if memory::reaches_the_thing(write.class) || write.written_at > Some(moment) {
                continue;
            }
            let label = FactId(record.claim.label.clone());
            match self.value_of(write) {
                Some(value) => kept.insert(label, value),
                None => kept.remove(&label),
            };
        }
        Ok(kept)
    }

    /// The claims that a merge after a moment brought to a thing, by the labels they wear there.
    pub fn brought_after(
        &self,
        name: &EntityId,
        moment: Timestamp,
    ) -> Result<HashSet<FactId>, MemoryError> {
        let thing = self.sound(name)?;
        let merges = self.merge_log.iter();
        let later = merges.filter(|merge| merge.survivor == *thing && merge.at > Some(moment));
        let brought = later.flat_map(|merge| &merge.relabelled);
        Ok(brought.map(|(_, now)| FactId(now.clone())).collect())
    }

    /// **The claims on a thing**, whatever their status, in the order of their numbers.
    pub fn claims_of(&self, name: &EntityId) -> Result<Vec<Fact>, MemoryError> {
        self.claims_read(self.facts_homed_on(self.sound(name)?))
    }

    /// Claims as a reader is served them. One that names a thing that cannot be read refuses all.
    pub(in crate::log::claims) fn claims_read(
        &self,
        mut claims: Vec<Fact>,
    ) -> Result<Vec<Fact>, MemoryError> {
        claims
            .iter()
            .try_for_each(|claim| self.names_readable(claim))?;
        serve_read(self, &mut claims);
        Ok(claims)
    }

    /// [`State::claims_read`], without the claims that cannot be read: the thing of each goes to
    /// `damaged`.
    pub(in crate::log::claims) fn claims_readable(
        &self,
        mut claims: Vec<Fact>,
        damaged: &mut Damaged,
    ) -> Vec<Fact> {
        claims.retain(|claim| {
            let named = self.names_readable(claim);
            named
                .map_err(|damage| damaged.insert(claim.subject.clone(), damage))
                .is_ok()
        });
        serve_read(self, &mut claims);
        claims
    }

    /// A claim on a sound thing cannot make sound the damaged thing it names.
    pub(in crate::log::claims) fn names_readable(&self, claim: &Fact) -> Result<(), MemoryError> {
        if self.merge_damage.is_empty() {
            return Ok(());
        }
        let sources = claim.derived_from.iter().chain(&claim.stands_for);
        let mut named = (claim.edge.iter().map(|edge| &edge.object))
            .chain(&claim.refs)
            .chain(sources.map(|address| &address.home))
            .chain(claim.field_links.values().flatten());
        named.try_for_each(|named| match self.resolve(named.as_str()) {
            Some(object) => self.readable(object),
            None => Ok(()),
        })
    }

    /// Every wording of every claim of a thing, by the claim's label.
    pub fn wordings_of(
        &self,
        name: &EntityId,
    ) -> Result<HashMap<FactId, Vec<ClaimWrite>>, MemoryError> {
        let mut wordings = self.claim_chains_of(self.sound(name)?);
        serve_read(self, wordings.values_mut().flatten());
        Ok(wordings)
    }

    /// Every wording of one claim.
    pub fn wordings_at(&self, address: &FactAddress) -> Result<Vec<ClaimWrite>, MemoryError> {
        let mut wordings = self.stored_wordings_at(address)?;
        serve_read(self, &mut wordings);
        Ok(wordings)
    }

    /// Every wording of one claim, as the State stores it.
    pub(crate) fn stored_wordings_at(
        &self,
        address: &FactAddress,
    ) -> Result<Vec<ClaimWrite>, MemoryError> {
        Ok(self.chain_of(self.claim_named(address)?))
    }

    /// **The claim an address names**, or the miss that offers the claims the thing has. A thing
    /// folded into another has its claims served by the survivor, so its miss says where it went,
    /// as an edit does.
    pub(in crate::log::claims) fn claim_named(
        &self,
        address: &FactAddress,
    ) -> Result<&RecordId, MemoryError> {
        let thing = self.sound(&address.home)?;
        if let Some(record) = self.record_named(address) {
            return Ok(record);
        }
        if let Some(merged) = self.already_merged(address.home.as_str()) {
            return Err(merged);
        }
        let (held, _) = self.claims_on(thing);
        let held = held
            .iter()
            .filter_map(|(record, _)| self.address_of(record));
        let held = held.map(|address| address.to_string());
        Err(memory::no_such_claim(address, held.collect()))
    }

    /// One claim, by the address it is served at now. `None` for an address that names no claim,
    /// and for one a claim gave up in a rename or a merge.
    pub fn claim_served_at(&self, address: &FactAddress) -> Result<Option<Fact>, MemoryError> {
        let held = self.record_named(address).and_then(|at| self.fact(at));
        let held = held.filter(|claim| claim.address() == *address);
        Ok(self.claims_read(held.into_iter().collect())?.pop())
    }

    /// The claims worked out from one, wherever they are filed.
    pub fn claims_built_on(&self, source: &FactAddress) -> Result<Vec<Fact>, MemoryError> {
        if let Some((home, _)) = self.standing_at(source) {
            self.readable(home)?;
        }
        self.claims_read(self.built_on(source))
    }

    /// **Where an address a caller holds reads now**: past the merges that moved its claim, under
    /// the handle its thing wears. One that no merge moved stays on its own thing, whatever claim
    /// of a survivor wears the label.
    pub fn address_now(&self, address: &FactAddress) -> Result<FactAddress, MemoryError> {
        let Some((home, label)) = self.standing_at(address) else {
            return Ok(address.clone());
        };
        self.readable(home)?;
        Ok(FactAddress::new(
            self.handle_worn_by(home),
            FactId(label.into()),
        ))
    }

    /// The keys a claim holds for itself. A claim nobody made holds none.
    pub fn keys_kept_by(&self, address: &FactAddress) -> BTreeSet<String> {
        let record = self.record_named(address);
        record.map_or_else(BTreeSet::new, |record| self.keys_kept(record))
    }
}

/// Damage named by the things it was found on.
fn damage_among(things: impl IntoIterator<Item = EntityId>) -> MemoryError {
    let things: BTreeSet<EntityId> = things.into_iter().collect();
    let among: Vec<&str> = things.iter().map(EntityId::as_str).collect();
    MemoryError::StoredDamage {
        what: format!(
            "merge events lead back to where they began, among {}",
            among.join(", ")
        ),
        things: things.into_iter().collect(),
    }
}
