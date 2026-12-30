//! **What a reader asks of a thing or of a claim by its name.** A thing's name is a handle it wears
//! or wore, or its number under a collection; a claim's is the name of its thing and a label. Each
//! read finds the thing by one question ([`State::known`]) and serves every stored mark as the
//! handle it stands for now.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use jiff::Timestamp;

use super::super::{KeyId, State};
use crate::log::{ObjectId, RecordId};
use crate::memory::mention::serve_read;
use crate::memory::search::DocScan;
use crate::memory::{
    self, ClaimWrite, Entity, EntityId, EntityKind, Fact, FactAddress, FactId, FieldBacking,
    MemoryError,
};

impl State {
    /// **The thing a name stands for**: a thing folded into another reads as its survivor. A name
    /// nothing answers to is refused with what it nearly was.
    pub fn known(&self, name: &EntityId) -> Result<&ObjectId, MemoryError> {
        self.resolved_object(name)
            .ok_or_else(|| self.unknown_entity(name))
    }

    /// **The merges of a thing that lead back to where they began**, in words, with the things
    /// they name. A read serves them beside what the thing holds, under [`MERGE_LOOP`].
    pub(in crate::log::claims) fn merge_loop(&self, object: &ObjectId) -> Option<String> {
        let looped = self.merge_damage.get(self.survivor(object))?;
        let among: BTreeSet<_> = looped.iter().map(|it| self.handle_worn_by(it).0).collect();
        let among: Vec<_> = among.into_iter().collect();
        Some(format!(
            "merges lead back to where they began, among {}: a person must repair this. Until then \
             it takes no write, and mail left for one of them is read by none of the others",
            among.join(" and ")
        ))
    }

    /// [`State::merge_loop`] of the thing a name stands for.
    pub fn merge_loop_of(&self, name: &EntityId) -> Option<String> {
        self.merge_loop(self.resolved_object(name)?)
    }

    /// [`State::merge_loop`] of the thing an address stands on, past the merges that moved its
    /// claim. Its handle can lead to another thing.
    pub fn merge_loop_at(&self, address: &FactAddress) -> Option<String> {
        let (home, _) = self.standing_at(address)?;
        self.merge_loop(home)
    }

    /// The handles of the things whose merges lead back to where they began.
    pub fn merge_loops(&self) -> Vec<String> {
        let looped = self.merge_damage.keys();
        looped.map(|it| self.handle_worn_by(it).0).collect()
    }

    /// **A thing whose merges lead back to where they began takes no write**: nobody can say which
    /// thing the write is about.
    pub(crate) fn writable(&self, object: &ObjectId) -> Result<(), MemoryError> {
        match self.merge_loop(object) {
            Some(what) => Err(MemoryError::StoredDamage { what }),
            None => Ok(()),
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
        Ok(self.fields_read(self.known(name)?))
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
        let mut backing = self.backing(self.known(name)?, &self.declared_types_shared());
        serve_read(self, backing.values_mut());
        Ok(backing)
    }

    /// **A thing's document**, with its claims when they are asked for. `None` for a name that is
    /// not the thing's own handle; one folded into another answers with the page it kept.
    pub fn page_of(&self, handle: &EntityId, claims: bool) -> Option<DocScan> {
        let own = self.addresses.get(&handle.0);
        let own = own.filter(|own| self.own_handle_str(own) == Some(handle.as_str()));
        let mut page = own.and_then(|own| self.document(own, claims));
        serve_read(self, &mut page);
        page
    }

    /// **What each claim of a thing kept for itself under a key at a moment**, by the claim's
    /// label. A write nobody stamped is older than every stamped one.
    pub fn kept_at(
        &self,
        name: &EntityId,
        key: &str,
        moment: Timestamp,
    ) -> Result<HashMap<FactId, String>, MemoryError> {
        let stream = (self.known(name)?.clone(), KeyId(key.into()));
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
        let thing = self.known(name)?;
        let merges = self.merge_log.iter();
        let later = merges.filter(|merge| merge.survivor == *thing && merge.at > Some(moment));
        let brought = later.flat_map(|merge| &merge.relabelled);
        Ok(brought.map(|(_, now)| FactId(now.clone())).collect())
    }

    /// **The claims on a thing**, whatever their status, in the order of their numbers.
    pub fn claims_of(&self, name: &EntityId) -> Result<Vec<Fact>, MemoryError> {
        Ok(self.claims_read(self.facts_homed_on(self.known(name)?)))
    }

    /// Claims as a reader is served them.
    pub(in crate::log::claims) fn claims_read(&self, mut claims: Vec<Fact>) -> Vec<Fact> {
        serve_read(self, &mut claims);
        claims
    }

    /// Every wording of every claim of a thing, by the claim's label.
    pub fn wordings_of(
        &self,
        name: &EntityId,
    ) -> Result<HashMap<FactId, Vec<ClaimWrite>>, MemoryError> {
        let mut wordings = self.claim_chains_of(self.known(name)?);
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
        let thing = self.known(&address.home)?;
        if let Some(record) = self.record_named(address) {
            return Ok(record);
        }
        // A claim that a damaged thing no longer serves is damage, and no plain miss.
        self.writable(thing)?;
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
    pub fn claim_served_at(&self, address: &FactAddress) -> Option<Fact> {
        let held = self.record_named(address).and_then(|at| self.fact(at));
        let mut held = held.filter(|claim| claim.address() == *address);
        serve_read(self, &mut held);
        held
    }

    /// The claims worked out from one, wherever they are filed.
    pub fn claims_built_on(&self, source: &FactAddress) -> Vec<Fact> {
        self.claims_read(self.built_on(source))
    }

    /// **Where an address a caller holds reads now**: past the merges that moved its claim, under
    /// the handle its thing wears. One that no merge moved stays on its own thing, whatever claim
    /// of a survivor wears the label.
    pub fn address_now(&self, address: &FactAddress) -> FactAddress {
        match self.standing_at(address) {
            Some((home, label)) => {
                FactAddress::new(self.handle_worn_by(home), FactId(label.into()))
            }
            None => address.clone(),
        }
    }

    /// The keys a claim holds for itself. A claim nobody made holds none.
    pub fn keys_kept_by(&self, address: &FactAddress) -> BTreeSet<String> {
        let record = self.record_named(address);
        record.map_or_else(BTreeSet::new, |record| self.keys_kept(record))
    }
}

/// The key that says a thing's merges lead back to where they began. No write holds it.
pub const MERGE_LOOP: &str = "merge_loop";
