//! **What the build ships, compared with what the log holds, once at a start**
//! ([`differences`]), and the reads of a default.

use super::import::{self, kind_identity, live, plain as event};
use super::{ClaimBody, ClaimEvent, FieldValue, KeyId, ObjectBody, State};
use crate::log::{Event, ObjectId, RecordId};
use crate::memory::owned::Provisions;
use crate::memory::types::{DeclaredType, Origin};
use crate::memory::{Entity, EntityId};
use crate::memory::{Standing, WriteClass, kinds};
use jiff::{Timestamp, civil::Date};
use std::collections::{BTreeMap, BTreeSet};

#[cfg(any(test, feature = "testing"))]
pub(super) mod testing;
#[cfg(any(test, feature = "testing"))]
pub use testing::reconcile;

const SUPPLIED_BY: &str = "supplied_by";
/// The handle the boot linked a thing to its supply identity at. A link holds only
/// while the thing wears that handle: a row renamed away from it is no longer what
/// the build supplies under that handle.
const SUPPLIED_AT: &str = "supplied_at";
/// Set on a supply identity the build no longer supplies: it is an ordinary thing.
const RETIRED: &str = "supply_retired";

impl State {
    /// **Whether an object is a record the build supplies now**: under a supply
    /// identity and not retired. A retired one is an ordinary thing (rule 508).
    ///
    /// **The object's own body answers, not its survivor's.** A retired identity merged
    /// into another thing keeps its own `supply_retired` mark; read through the merge it
    /// would answer with the survivor's body, which has none, and be supplied again.
    pub fn is_supplied(&self, object: &ObjectId) -> bool {
        object.0.starts_with(import::SUPPLY_PREFIX)
            && self
                .objects
                .get(object)
                .is_some_and(|body| !body.metadata.contains_key(RETIRED))
    }
}

fn defaults_record(object: &ObjectId) -> RecordId {
    RecordId(format!("{}/defaults", object.0))
}

pub(in crate::log) fn is_defaults(record: &RecordId) -> bool {
    record.0.starts_with(import::SUPPLY_PREFIX) && record.0.ends_with("/defaults")
}

/// **What this build ships.**
#[derive(Debug, Clone, Default)]
pub struct Build {
    /// The records, pages and default keys.
    pub supplied: Provisions,
    /// Every kind with the keys it carries, then every type. A shipped name this
    /// list does not hold is one the build dropped.
    pub declarations: Vec<DeclaredType>,
}

impl Build {
    /// These records with the kinds this build ships and no type.
    pub fn of(supplied: Provisions) -> Self {
        Build {
            supplied,
            declarations: kinds::shipped_declarations(),
        }
    }
}

/// **What a start has to write**, and what it leaves alone.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Differences {
    pub events: Vec<Event<ClaimEvent>>,
    /// The kinds the build no longer ships that an object still wears.
    pub held_back: Vec<ObjectId>,
}

/// **The one comparison**: kinds, then handles, things and their defaults, then
/// declarations. A log that holds what the build ships gets no event. `at` stamps
/// the declarations and `day` is the day a handle or a default is written on.
pub fn differences(held: &State, ships: &Build, at: Timestamp, day: Date) -> Differences {
    let shipped = kinds::SHIPPED.iter().map(|token| (*token, Origin::Shipped));
    let mut events = kind_events(held, &shipped.collect());
    let with_kinds = crate::log::projection::stage_claims(held, events.iter().cloned());
    events.extend(supplied_events(&with_kinds, &ships.supplied, day));
    let held_back = declaration_events(&with_kinds, &ships.declarations, at, &mut events);
    Differences { events, held_back }
}

/// **Each wanted kind holds a live object**, and a shipped kind that is not wanted
/// has its object archived, never deleted, so what wears it stays readable
/// (rule 508).
fn kind_events(held: &State, wanted: &BTreeMap<&str, Origin>) -> Vec<Event<ClaimEvent>> {
    let mut events = Vec::new();
    for (token, origin) in wanted {
        let object = kind_identity(token);
        let body = import::kind_body(token, *origin, false);
        match held.object(&object) {
            None => events.push(event(ClaimEvent::ObjectCreated { object, body })),
            Some(old) if old.archived => {
                events.push(event(ClaimEvent::ObjectRevised { object, body }));
            }
            Some(_) => {}
        }
    }
    for (token, body) in held.kind_objects() {
        let origin = body.metadata.get(super::KIND_ORIGIN_KEY);
        let shipped = origin.map(String::as_str) == Some(Origin::Shipped.as_token());
        if shipped && !body.archived && !wanted.contains_key(token) {
            events.push(event(ClaimEvent::ObjectRevised {
                object: kind_identity(token),
                body: import::kind_body(token, Origin::Shipped, true),
            }));
        }
    }
    events
}

/// **Kinds and types as one list.** Each one the State does not hold as it is, is
/// declared, stamped `at`, so a shipped declaration that lands on a caller's
/// leaves the day it did so. A shipped one the list no longer names is withdrawn,
/// unless an object wears the kind: then it stays and is returned, so no object
/// is left with a kind nothing declares (rule 508). A caller's declaration is
/// never the build's to take back.
fn declaration_events(
    held: &State,
    declared: &[DeclaredType],
    at: Timestamp,
    events: &mut Vec<Event<ClaimEvent>>,
) -> Vec<ObjectId> {
    for declaration in declared {
        let kind = ObjectId(declaration.name.clone());
        if held.declared(&kind) != Some(declaration) {
            let declaration = declaration.clone();
            let payload = ClaimEvent::TypeDeclared { kind, declaration };
            events.push(live(payload, at, None));
        }
    }
    let mut held_back = Vec::new();
    for kind in held.declared_names() {
        let ours = held
            .declared(kind)
            .is_some_and(|declaration| declaration.origin == Origin::Shipped);
        if !ours || declared.iter().any(|named| named.name == kind.0) {
            continue;
        }
        if held.holds_object_of_kind(kind) {
            held_back.push(kind.clone());
        } else {
            events.push(event(ClaimEvent::TypeWithdrawn { kind: kind.clone() }));
        }
    }
    held_back
}

/// **One address the build supplies**, listed once for the walk.
struct Supplied<'a> {
    /// Named for the handle the record was first supplied under.
    identity: ObjectId,
    address: &'a EntityId,
    /// The record and its default keys, where the build supplies one here.
    record: Option<(&'a Entity, &'a BTreeMap<String, String>)>,
}

/// The records in the order the build lists them, then the other addresses.
fn listed(supplied: &Provisions) -> Vec<Supplied<'_>> {
    let records = supplied
        .records_with_first_handles()
        .zip(supplied.records())
        .map(|((entity, first), record)| Supplied {
            identity: import::supply_identity(first),
            address: &entity.id,
            record: Some(record),
        });
    let others: BTreeSet<_> = supplied
        .addresses()
        .filter(|address| supplied.record_for(address).is_none())
        .collect();
    records
        .chain(others.into_iter().map(|address| Supplied {
            identity: import::supply_identity(address.as_str()),
            address,
            record: None,
        }))
        .collect()
}

/// An object with a kind, a name and a source, and nothing else.
pub(super) fn bare_body(kind: &str, name: &str, source: &str) -> ObjectBody {
    ObjectBody {
        kind: super::KindId(kind.into()),
        parent: None,
        name: name.into(),
        source: source.into(),
        aliases: Vec::new(),
        boot: None,
        metadata: BTreeMap::new(),
        archived: false,
        bound_to: None,
    }
}

/// **The records the log lacks, and the handles that move.** A handle a stored row
/// wears stays that row's (rule 508), so a new record there stays unbound. A
/// renamed record keeps its identity and its old address is retired. **Every
/// retirement is decided before any binding**: one build can move a record into
/// the address another record leaves.
fn moves(held: &State, list: &[Supplied<'_>], day: Date) -> Vec<Event<ClaimEvent>> {
    let records = || {
        list.iter()
            .filter_map(|row| row.record.map(|(entity, _)| (row, entity)))
    };
    let mut events = Vec::new();
    let mut retired = Vec::new();
    for (row, entity) in records() {
        if held.object(&row.identity).is_none() {
            events.push(event(ClaimEvent::ObjectCreated {
                object: row.identity.clone(),
                body: bare_body(entity.kind.as_token(), &entity.name, &entity.source),
            }));
        }
        for address in held.addresses_of(&row.identity) {
            if address != row.address.as_str() {
                retired.push((row.identity.clone(), address));
            }
        }
    }
    events.extend(retired.iter().map(|(object, address)| {
        event(ClaimEvent::AddressRetired {
            object: object.clone(),
            address: address.clone(),
            day,
        })
    }));
    for (row, _) in records() {
        let address = row.address.as_str();
        let free = held.resolve(address).is_none_or(|holder| {
            retired
                .iter()
                .any(|(object, left)| object == holder && left == address)
        });
        if free {
            events.push(event(ClaimEvent::AddressBound {
                object: row.identity.clone(),
                address: address.into(),
            }));
        }
    }
    events
}

/// **The page and the default keys of one identity, where they differ from what is
/// held.** `claim` is the defaults record as it must read, and `None` leaves a
/// record that was never filed. `overlay` is written between the page and the keys.
fn write_defaults(
    held: &State,
    identity: &ObjectId,
    claim: Option<ClaimBody>,
    overlay: Vec<Event<ClaimEvent>>,
    mut keys: BTreeMap<String, String>,
    events: &mut Vec<Event<ClaimEvent>>,
) {
    let record = defaults_record(identity);
    if let Some(claim) = claim {
        match held.record(&record) {
            None => events.push(event(ClaimEvent::RecordCreated {
                record: record.clone(),
                claim,
            })),
            Some(old) if old.claim != claim => events.push(event(ClaimEvent::RecordRevised {
                record: record.clone(),
                claim,
            })),
            _ => {}
        }
    }
    events.extend(overlay);
    let old = held.defaults_fields(identity);
    let names: BTreeSet<_> = old.keys().chain(keys.keys()).cloned().collect();
    for name in names {
        let value = keys.remove(&name);
        if old.get(&name) == value.as_ref() {
            continue;
        }
        let key = KeyId(name);
        events.push(event(ClaimEvent::FieldWritten {
            record: record.clone(),
            subject: identity.clone(),
            ordinal: held.next_ordinal(identity, &key),
            key,
            class: WriteClass::Own,
            write: value.map_or(FieldValue::Clear, FieldValue::Set),
            targets: vec![],
        }));
    }
}

/// The part of [`differences`] that is about what the build supplies.
fn supplied_events(state: &State, supplied: &Provisions, day: Date) -> Vec<Event<ClaimEvent>> {
    let list = listed(supplied);
    let mut events = moves(state, &list, day);
    let held = crate::log::projection::stage_claims(state, events.iter().cloned());
    // Where two records name one address, the first listed supplies it.
    let mut addresses: BTreeMap<&EntityId, &Supplied<'_>> = BTreeMap::new();
    for row in &list {
        addresses.entry(row.address).or_insert(row);
    }
    let links = decide_links(&held, &addresses);
    let mut current: BTreeSet<ObjectId> = BTreeSet::new();
    // The bodies the batch decides, each revised once after every decision is made.
    let mut decided: BTreeMap<ObjectId, ObjectBody> = BTreeMap::new();
    for (address, row) in addresses {
        let identity = &row.identity;
        current.insert(identity.clone());
        let existing = held.object(identity);
        let (mut body, kept) = supplied_body(&held, existing, row);
        if existing.is_none() {
            set_link(&mut body.metadata, links.get(identity));
            events.push(event(ClaimEvent::ObjectCreated {
                object: identity.clone(),
                body,
            }));
        } else {
            decided.insert(identity.clone(), body);
        }
        let page = supplied.prose_for(address).unwrap_or_default();
        let claim = match held.record(&defaults_record(identity)) {
            Some(old) => ClaimBody {
                content: page.into(),
                ..old.claim.clone()
            },
            None => ClaimBody {
                standing: Standing::Settled,
                ..ClaimBody::about(String::new(), identity.clone(), page, day)
            },
        };
        let overlay = match (kept, row.record) {
            (Some((name, aliases)), Some((entity, _))) => {
                lay_back_overlay(&held, identity, claim.clone(), entity, &name, &aliases)
            }
            _ => Vec::new(),
        };
        let mut keys = supplied.fields_for(address);
        if let Some((_, defaults)) = row.record {
            if held.resolve(address.as_str()) == Some(identity) {
                let mut under = defaults.clone();
                under.extend(keys);
                keys = under;
            } else {
                keys.clear();
            }
        }
        write_defaults(&held, identity, Some(claim), overlay, keys, &mut events);
    }
    events.extend(retire_what_the_build_dropped(
        &held,
        &current,
        day,
        &mut decided,
    ));
    events.extend(revise_the_bodies(&held, decided, &links));
    events
}

/// **What a supplied identity's body should be**: the build's own over what is held.
/// A handle the build supplies again is the build's again, so what the operator
/// wrote while it was dropped is returned too, to be laid back over the build's.
fn supplied_body(
    held: &State,
    existing: Option<&ObjectBody>,
    row: &Supplied<'_>,
) -> (ObjectBody, Option<(String, Vec<String>)>) {
    let mut body = existing.cloned().unwrap_or_else(|| {
        let address = row.address.as_str();
        let kind = address.split_once(':').map_or("", |(kind, _)| kind);
        bare_body(kind, address, "shipped")
    });
    let kept = body
        .metadata
        .remove(RETIRED)
        .map(|_| (body.name.clone(), body.aliases.clone()));
    if let Some((entity, _)) = row.record {
        body.name = entity.name.clone();
        body.source = entity.source.clone();
        body.aliases = entity.aliases.clone();
        body.boot = Some(entity.boot.as_token().into());
        body.parent = entity
            .parent
            .as_ref()
            .and_then(|id| held.resolve(id.as_str()).cloned());
    }
    (body, kept)
}

/// **The link a thing holds to the supply identity that supplies it**, set or
/// taken off.
fn set_link(metadata: &mut BTreeMap<String, String>, link: Option<&(ObjectId, String)>) {
    match link {
        Some((identity, address)) => {
            metadata.insert(SUPPLIED_BY.into(), identity.0.clone());
            metadata.insert(SUPPLIED_AT.into(), address.clone());
        }
        None => {
            metadata.remove(SUPPLIED_BY);
            metadata.remove(SUPPLIED_AT);
        }
    }
}

/// **Which identity supplies each thing, decided in one place from the State the
/// batch leaves** (rule 498): a function of the things, their handles, their
/// merges and the supply, and of nothing that came before. A thing is linked to
/// the identity that supplies the handle it wears, and to no other: a handle
/// folded into it by a merge supplies it nothing. A thing no supplied handle names
/// has no link, whatever it held before.
fn decide_links(
    held: &State,
    addresses: &BTreeMap<&EntityId, &Supplied<'_>>,
) -> BTreeMap<ObjectId, (ObjectId, String)> {
    addresses
        .iter()
        .filter_map(|(address, row)| {
            let target = held.resolve(address.as_str())?;
            held.handle_of(target)
                .is_some_and(|own| own == **address)
                .then(|| (target.clone(), (row.identity.clone(), address.to_string())))
        })
        .collect()
}

/// **Every body the batch decides, revised once**: the identities as the loop and
/// the retirement left them, and every other thing as it is held, each with the
/// link `decide_links` gave it. One revision for a thing, so the order of the
/// decisions cannot matter.
fn revise_the_bodies(
    held: &State,
    mut decided: BTreeMap<ObjectId, ObjectBody>,
    links: &BTreeMap<ObjectId, (ObjectId, String)>,
) -> Vec<Event<ClaimEvent>> {
    held.objects
        .iter()
        .filter_map(|(object, body)| {
            let mut next = decided.remove(object).unwrap_or_else(|| body.clone());
            set_link(&mut next.metadata, links.get(object));
            (next != *body).then(|| {
                event(ClaimEvent::ObjectRevised {
                    object: object.clone(),
                    body: next,
                })
            })
        })
        .collect()
}

/// **The name and aliases the operator wrote while the build did not supply a
/// handle, laid over the build's own when it supplies the handle again.** The
/// build's values are the bare ones; only what differs from them is the overlay,
/// stored on a new claim the way an edit stores it.
fn lay_back_overlay(
    held: &State,
    identity: &ObjectId,
    mut template: ClaimBody,
    shipped: &crate::memory::Entity,
    name: &str,
    aliases: &[String],
) -> Vec<Event<ClaimEvent>> {
    let own_aliases: Vec<String> = aliases
        .iter()
        .filter(|alias| !shipped.aliases.contains(alias))
        .cloned()
        .collect();
    let fields = crate::memory::owned::overlay_fields(
        (name != shipped.name).then_some(name),
        (!own_aliases.is_empty()).then_some(own_aliases.as_slice()),
    );
    if fields.is_empty() {
        return Vec::new();
    }
    let label = format!("f{}", held.highest_claim_number(identity) + 1);
    template.label = label.clone();
    template.content = "Set the name and aliases of this record.".into();
    let record = RecordId(format!("{}/{label}", identity.0));
    let mut events = vec![event(ClaimEvent::RecordCreated {
        record: record.clone(),
        claim: template,
    })];
    for (key, value) in fields {
        let key = KeyId(key);
        events.push(event(ClaimEvent::FieldWritten {
            record: record.clone(),
            subject: identity.clone(),
            ordinal: held.next_ordinal(identity, &key),
            key,
            class: WriteClass::Sets,
            write: FieldValue::Set(value),
            targets: vec![],
        }));
    }
    events
}

/// **Whether anything was filed under a supply identity besides what the build
/// supplies**: a claim or field written on it, a name or alias overlay, or a page.
fn holds_an_operator_write(held: &State, identity: &ObjectId, body: &ObjectBody) -> bool {
    body.metadata.contains_key(super::entity_write::PROSE)
        || !held.records_homed_on(identity).is_empty()
}

/// **A handle the build stops supplying stays readable as a stored thing holding
/// the operator's writes** (rule 508). Its supply identity is retired: the
/// operator's name and aliases are folded into the object, the build's page and
/// defaults are cleared, and from then on it is an ordinary thing at the same
/// handle that can be edited, archived, renamed and merged.
fn retire_what_the_build_dropped(
    held: &State,
    current: &BTreeSet<ObjectId>,
    day: Date,
    decided: &mut BTreeMap<ObjectId, ObjectBody>,
) -> Vec<Event<ClaimEvent>> {
    let mut events = Vec::new();
    let dropped: Vec<ObjectId> = held
        .objects
        .keys()
        // An identity merged into another thing is the survivor's now: its own body is
        // not revised from the survivor's.
        .filter(|object| {
            held.survivor(object) == *object
                && held.is_supplied(object)
                && !current.contains(*object)
        })
        .cloned()
        .collect();
    for identity in dropped {
        let Some(mut body) = held.objects.get(&identity).cloned() else {
            continue;
        };
        if !holds_an_operator_write(held, &identity, &body) {
            // Nobody wrote on it: it goes with the build and names nothing after.
            events.extend(held.addresses_of(&identity).into_iter().map(|address| {
                event(ClaimEvent::AddressRetired {
                    object: identity.clone(),
                    address,
                    day,
                })
            }));
            clear(held, &identity, &mut events);
            continue;
        }
        if let Some((bare, overlay)) = held.supplied_row(&identity) {
            let served = crate::memory::owned::overlaid(&bare, &overlay);
            body.name = served.name;
            body.aliases = served.aliases;
        }
        body.metadata.insert(RETIRED.into(), "1".into());
        // An ordinary thing carries a document id, which a rename needs; a `/`
        // is no badge, so the identity's own text is spelled without it.
        body.metadata
            .entry("badge".into())
            .or_insert_with(|| identity.0.replace('/', "-"));
        decided.insert(identity.clone(), body);
        // The overlay now lives in the name and aliases above, so it is taken off
        // the claim that holds it: the defaults record cannot clear it, and a
        // stale overlay would return over a later edit when the handle comes back.
        for key in held.overlay_keys_of(&identity).into_keys() {
            let key = KeyId(key);
            // A clear takes a key off only from the claim that holds it, and the
            // newest write can be another claim's.
            let Some(holder) = held
                .holding_write(&identity, &key)
                .map(|write| write.record.clone())
            else {
                continue;
            };
            events.push(event(ClaimEvent::FieldWritten {
                record: holder,
                subject: identity.clone(),
                ordinal: held.next_ordinal(&identity, &key),
                key,
                class: WriteClass::Sets,
                write: FieldValue::Clear,
                targets: vec![],
            }));
        }
        clear(held, &identity, &mut events);
    }
    events
}

/// **The build's page and defaults taken off a supply identity it no longer
/// supplies**, so no read through a link or a handle serves them.
fn clear(held: &State, identity: &ObjectId, events: &mut Vec<Event<ClaimEvent>>) {
    let claim = held
        .record(&defaults_record(identity))
        .map(|old| ClaimBody {
            content: String::new(),
            ..old.claim.clone()
        });
    write_defaults(held, identity, claim, Vec::new(), BTreeMap::new(), events);
}

impl State {
    fn defaults_fields(&self, supplier: &ObjectId) -> BTreeMap<String, String> {
        let record = defaults_record(supplier);
        self.streams_written_by(&record)
            .into_iter()
            .filter_map(|(object, key)| {
                let write = self.newest_write(&record, &object, &key)?;
                match &write.write {
                    FieldValue::Set(value) => Some((key.0, value.clone())),
                    _ => None,
                }
            })
            .collect()
    }

    /// **The build's default for one key under a thing**, read from the events the
    /// way [`State::supplied_fields`] reads them all, for a read that asks one key
    /// of many things. `None` when the build supplies no value under the key.
    pub(super) fn supplied_value(&self, subject: &ObjectId, key: &str) -> Option<String> {
        let supplier = self.supplier(subject)?;
        let record = defaults_record(&supplier);
        let write = self.newest_write(&record, &supplier, &KeyId(key.to_string()))?;
        match &write.write {
            FieldValue::Set(value) => Some(value.clone()),
            _ => None,
        }
    }

    /// **Whether the build supplies a value under a key**, to any thing.
    pub(super) fn supplies(&self, key: &str) -> bool {
        self.objects
            .range(ObjectId(import::SUPPLY_PREFIX.to_string())..)
            .take_while(|(object, _)| object.0.starts_with(import::SUPPLY_PREFIX))
            .any(|(object, _)| {
                let record = defaults_record(object);
                self.newest_write(&record, object, &KeyId(key.to_string()))
                    .is_some()
            })
    }

    /// **The supply identity under a thing**: the one the boot linked it to, or the
    /// one named for the handle it wears when it was made after the boot.
    fn supplier(&self, subject: &ObjectId) -> Option<ObjectId> {
        let body = self.object(subject)?;
        if let Some(id) = body.metadata.get(SUPPLIED_BY) {
            let moved = match (body.metadata.get(SUPPLIED_AT), self.own_handle_of(subject)) {
                (Some(at), Some(now)) => at != now.as_str(),
                _ => false,
            };
            if !moved {
                return Some(ObjectId(id.clone()));
            }
        }
        // Without a link, a thing is its handle's identity's unless the identity
        // wears another handle: an identity the build moved elsewhere supplies
        // nothing here. An identity no thing wears yet is the one a thing made
        // after the boot is served from.
        let handle = self.own_handle_of(subject)?;
        let identity = import::supply_identity(handle.as_str());
        let wears = self.own_handle_of(&identity);
        (self.object(&identity).is_some() && wears.as_ref().is_none_or(|own| *own == handle))
            .then_some(identity)
    }

    /// The build's field defaults beneath the caller's writes, read from events.
    pub fn supplied_fields(&self, subject: &ObjectId) -> BTreeMap<String, String> {
        self.supplier(subject)
            .map_or_else(BTreeMap::new, |supplier| self.defaults_fields(&supplier))
    }

    /// **The page a reader is served**: the build's text with the caller's page
    /// below it, or the caller's page alone where the build supplies none.
    pub fn layered_prose(&self, subject: &ObjectId, own: &str) -> String {
        let shipped = self.supplied_prose(subject);
        if shipped.trim().is_empty() {
            own.to_string()
        } else {
            crate::memory::owned::extended(shipped, own)
        }
    }

    /// **The keys of a write whose value is the build's default and is what a read
    /// serves**, sorted. A value that differs is not named, and neither is a
    /// default the operator has changed.
    pub fn echoed_defaults(
        &self,
        spelling: &str,
        fields: &BTreeMap<String, String>,
    ) -> Vec<String> {
        let Some(object) = self.resolve(spelling) else {
            return Vec::new();
        };
        let defaults = self.supplied_fields(object);
        // A key the operator changed no longer serves the build's value, so a write
        // of that value is not an echo of what a reader sees.
        let served = self.fields(object, &self.declared_types());
        fields
            .iter()
            .filter(|(key, value)| {
                defaults.get(key.as_str()) == Some(*value)
                    && served.get(key.as_str()) == Some(*value)
            })
            .map(|(key, _)| key.clone())
            .collect()
    }

    /// The build's text beneath the caller's page, read from events.
    pub fn supplied_prose(&self, subject: &ObjectId) -> &str {
        self.supplier(subject)
            .and_then(|supplier| self.record(&defaults_record(&supplier)))
            .map_or("", |held| held.claim.content.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::owned::Provision;
    use crate::memory::{Entity, EntityId, EntityKind};
    use crate::testing::*;
    use std::collections::BTreeMap;

    /// Supplied values survive replay without a build-side read wrapper.
    #[test]
    fn supplied_values_are_in_the_replayed_state() {
        let handle = EntityId("view:loops".into());
        let supplied = Provisions::new(vec![
            Provision::record(
                Entity {
                    id: handle.clone(),
                    kind: EntityKind::VIEW,
                    name: "Loops".into(),
                    source: "shipped".into(),
                    aliases: vec![],
                    folded_names: vec![],
                    parent: None,
                    boot: Default::default(),
                    badge: None,
                    archived: None,
                    merged_into: None,
                    crm: None,
                },
                BTreeMap::from([("description".into(), "cadence".into())]),
            ),
            Provision::prose(handle.clone(), "Cadence."),
        ]);
        let events = reconcile(&State::default(), &supplied, jiff::civil::date(2026, 4, 1));
        let state = State::replay(&events);
        let identity = import::supply_identity("view:loops");
        assert_eq!(state.resolve(handle.as_str()), Some(&identity));
        let doc = state
            .document_scan(&identity, &[])
            .expect("a supplied document");
        assert_eq!(
            doc.fields.get("description").map(String::as_str),
            Some("cadence")
        );
        assert_eq!(doc.prose, "Cadence.");
        assert!(doc.facts.is_empty(), "defaults are not caller claims");
        assert!(reconcile(&state, &supplied, jiff::civil::date(2026, 4, 2)).is_empty());
    }

    fn loops() -> (EntityId, Provisions) {
        let handle = EntityId("view:loops".into());
        let supplied = Provisions::new(vec![Provision::record(
            Entity {
                id: handle.clone(),
                kind: EntityKind::VIEW,
                name: "Loops".into(),
                source: "shipped".into(),
                aliases: vec![],
                folded_names: vec![],
                parent: None,
                boot: Default::default(),
                badge: None,
                archived: None,
                merged_into: None,
                crm: None,
            },
            BTreeMap::from([("description".into(), "cadence".into())]),
        )]);
        (handle, supplied)
    }

    fn the_day() -> Date {
        jiff::civil::date(2026, 4, 1)
    }

    /// **An edit of a supplied record names the operator's keys and the record
    /// after them, and writes nothing.** A source, an edit with no name, and a
    /// handle nothing supplies each take their own answer.
    #[test]
    fn an_edit_of_a_supplied_record_decides_the_overlay() {
        use crate::log::claims::entity_write::prepare_overlay_edit;
        use crate::memory::MemoryError;
        let (handle, supplied) = loops();
        let state = State::replay(&reconcile(&State::default(), &supplied, the_day()));
        let patch = build_entity_patch()
            .with_name(Some("Weekly rounds".into()))
            .with_aliases(Some(vec!["Rounds".into()]));
        let edit = prepare_overlay_edit(&state, handle.as_str(), &patch)
            .expect("a decision")
            .expect("a supplied record");
        assert_eq!(edit.after.name, "Weekly rounds");
        assert_eq!(edit.after.aliases, vec!["Rounds".to_string()]);
        assert_eq!(edit.after.source, "shipped", "the source stays the build's");
        assert_eq!(edit.what, "name and aliases");
        assert!(
            edit.fields
                .keys()
                .all(|key| crate::memory::owned::is_overlay_key(key))
        );
        let source = patch.clone().with_source(Some("mine".into()));
        assert!(matches!(
            prepare_overlay_edit(&state, handle.as_str(), &source),
            Err(MemoryError::Blocked { ref candidates, .. }) if candidates[0].handle == handle
        ));
        assert!(matches!(
            prepare_overlay_edit(&state, handle.as_str(), &build_entity_patch()),
            Err(MemoryError::Blocked { .. })
        ));
        assert!(matches!(
            prepare_overlay_edit(&state, "person:milhouse", &patch),
            Ok(None)
        ));
    }

    /// **The operator's overlay is read by one place and a boot never writes over
    /// it.** Once the overlay's keys are written on the record, the listing serves
    /// the operator's name, the fields hide the keys, and a later boot that
    /// supplies another name leaves the overlay on top.
    #[test]
    fn the_overlay_reads_through_the_listing_and_survives_a_boot() {
        let (handle, supplied) = loops();
        let mut state = State::replay(&reconcile(&State::default(), &supplied, the_day()));
        let identity = import::supply_identity("view:loops");
        let mut claim = state
            .record(&defaults_record(&identity))
            .expect("the defaults record")
            .claim
            .clone();
        claim.content = "Set the name of this record.".into();
        claim.label = "f1".into();
        let record = RecordId(format!("{}/f1", identity.0));
        state.apply(&event(ClaimEvent::RecordCreated {
            record: record.clone(),
            claim,
        }));
        let key = KeyId(crate::memory::owned::OVERLAY_NAME.into());
        let ordinal = state.next_ordinal(&identity, &key);
        state.apply(&event(ClaimEvent::FieldWritten {
            record,
            subject: identity.clone(),
            ordinal,
            key,
            class: WriteClass::Sets,
            write: FieldValue::Set("Weekly rounds".into()),
            targets: vec![],
        }));
        let served = |state: &State| {
            state
                .listing(None)
                .into_iter()
                .find(|row| row.id == handle)
                .map(|row| row.name)
        };
        assert_eq!(served(&state).as_deref(), Some("Weekly rounds"));
        let doc = state.document_scan(&identity, &[]).expect("a document");
        assert!(
            doc.fields
                .keys()
                .all(|key| !crate::memory::owned::is_overlay_key(key)),
            "a reader never sees the overlay's keys: {:?}",
            doc.fields
        );
        // No read of a key serves the overlay's keys: a where on one finds nothing.
        use crate::memory::filter::Test;
        assert!(
            state
                .keys_holding(
                    crate::memory::owned::OVERLAY_NAME,
                    &Test::Equals("Weekly rounds".into()),
                    None
                )
                .unwrap()
                .is_empty()
        );
        assert!(
            state
                .keys_holding(crate::memory::owned::OVERLAY_NAME, &Test::Exists, None)
                .unwrap()
                .is_empty()
        );
        let renamed = Provisions::new(
            supplied
                .records()
                .map(|(entity, fields)| {
                    Provision::record(
                        Entity {
                            name: "Loops, renamed".into(),
                            ..entity.clone()
                        },
                        fields.clone(),
                    )
                })
                .collect(),
        );
        for next in reconcile(&state, &renamed, jiff::civil::date(2026, 4, 2)) {
            state.apply(&next);
        }
        assert_eq!(served(&state).as_deref(), Some("Weekly rounds"));
    }

    /// **A page of the operator's own that repeats what the build ships is
    /// refused** wherever the build supplies a page.
    #[test]
    fn a_page_repeating_the_shipped_page_is_refused() {
        use crate::log::claims::entity_write::{ProseRequest, prepare_set_prose};
        use crate::log::claims::tests::{body, object};
        let (handle, _) = loops();
        let shipped = "Cadence of every loop.\n\nRead the board first.";
        let supplied = Provisions::new(vec![Provision::prose(handle.clone(), shipped)]);
        let mut state = State::default();
        for payload in [
            ClaimEvent::ObjectCreated {
                object: object("k-loops"),
                body: body("view", "Mine"),
            },
            ClaimEvent::AddressBound {
                object: object("k-loops"),
                address: handle.to_string(),
            },
        ] {
            state.apply(&event(payload));
        }
        for next in reconcile(&state, &supplied, the_day()) {
            state.apply(&next);
        }
        let request = |prose: &str| ProseRequest {
            handle: handle.to_string(),
            prose: prose.to_string(),
            actor: crate::actor::Actor::Operator,
        };
        let repeated = prepare_set_prose(&state, &request(shipped));
        assert!(repeated.says_no("RepeatsShipped", &[]), "{repeated:?}");
        assert!(prepare_set_prose(&state, &request("Mine, and different.")).is_ok());
    }

    /// **A write that repeats a shipped default names the key, and one that
    /// differs does not.**
    #[test]
    fn a_default_repeated_in_a_write_is_named() {
        let (_, supplied) = loops();
        let state = State::replay(&reconcile(&State::default(), &supplied, the_day()));
        let write = |value: &str| BTreeMap::from([("description".to_string(), value.to_string())]);
        assert_eq!(
            state.echoed_defaults("view:loops", &write("cadence")),
            vec!["description".to_string()]
        );
        assert!(
            state
                .echoed_defaults("view:loops", &write("other"))
                .is_empty()
        );
        assert!(
            state
                .echoed_defaults("view:ready", &write("cadence"))
                .is_empty()
        );
    }

    /// **A default the operator changed is not echoed by a write of the shipped
    /// value**, and one nobody changed still is.
    #[test]
    fn a_default_the_operator_changed_is_not_echoed() {
        let (_, supplied) = loops();
        let mut state = State::replay(&reconcile(&State::default(), &supplied, the_day()));
        let identity = import::supply_identity("view:loops");
        let mut claim = state
            .record(&defaults_record(&identity))
            .expect("the defaults record")
            .claim
            .clone();
        claim.content = "Changed the description.".into();
        claim.label = "f1".into();
        let record = RecordId(format!("{}/f1", identity.0));
        state.apply(&event(ClaimEvent::RecordCreated {
            record: record.clone(),
            claim,
        }));
        let key = KeyId("description".into());
        let ordinal = state.next_ordinal(&identity, &key);
        state.apply(&event(ClaimEvent::FieldWritten {
            record,
            subject: identity,
            ordinal,
            key,
            class: WriteClass::Sets,
            write: FieldValue::Set("mine".into()),
            targets: vec![],
        }));
        let write = |value: &str| BTreeMap::from([("description".to_string(), value.to_string())]);
        assert!(
            state
                .echoed_defaults("view:loops", &write("cadence"))
                .is_empty(),
            "the operator changed it, so the shipped value is not what a read serves"
        );
        let (_, other) = loops();
        let untouched = State::replay(&reconcile(&State::default(), &other, the_day()));
        assert_eq!(
            untouched.echoed_defaults("view:loops", &write("cadence")),
            vec!["description".to_string()]
        );
    }

    /// **A supplied default is served by every read of a key, not by the read of a
    /// thing's fields alone** (rule 498): the browse that answers which things hold
    /// a value, and the ordered head of a key, see the build's value as `fields`
    /// does, and a value the operator wrote on top wins in all three.
    #[test]
    fn a_supplied_default_is_held_by_the_key_queries_as_the_fields_read_serves_it() {
        use crate::memory::filter::Test;
        let (handle, mut supplied) = loops();
        // A key with a place in the order: text has none.
        supplied.extend(vec![Provision::field(handle.clone(), "rank", "3")]);
        let mut state = State::replay(&reconcile(&State::default(), &supplied, the_day()));
        let identity = import::supply_identity("view:loops");
        assert_eq!(
            state
                .fields(&identity, &state.declared_types())
                .get("description")
                .map(String::as_str),
            Some("cadence"),
            "the fields read serves the default"
        );
        assert_eq!(
            state
                .keys_holding("description", &Test::Equals("cadence".into()), None)
                .unwrap(),
            vec![handle.clone()],
            "keys_holding finds the thing by the default"
        );
        // The operator's own write on the key wins in every read.
        let mut claim = state
            .record(&defaults_record(&identity))
            .expect("the defaults record")
            .claim
            .clone();
        claim.content = "Changed the description.".into();
        claim.label = "f1".into();
        let record = RecordId(format!("{}/f1", identity.0));
        state.apply(&event(ClaimEvent::RecordCreated {
            record: record.clone(),
            claim,
        }));
        let key = KeyId("description".into());
        let ordinal = state.next_ordinal(&identity, &key);
        state.apply(&event(ClaimEvent::FieldWritten {
            record,
            subject: identity,
            ordinal,
            key,
            class: WriteClass::Sets,
            write: FieldValue::Set("mine".into()),
            targets: vec![],
        }));
        assert!(
            state
                .keys_holding("description", &Test::Equals("cadence".into()), None)
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            state
                .keys_holding("description", &Test::Equals("mine".into()), None)
                .unwrap(),
            vec![handle]
        );
    }

    /// **A stored row at a supplied handle serves what the build supplies there only
    /// while it wears that handle.** Renamed away, it serves its own page and its
    /// own keys, and the handle it left is no longer its link.
    #[test]
    fn a_row_renamed_away_from_a_supplied_handle_stops_serving_what_the_build_supplies_there() {
        use crate::log::claims::tests::{body, object};
        let (handle, _) = loops();
        let supplied = Provisions::new(vec![
            Provision::prose(handle.clone(), "Cadence."),
            Provision::field(handle.clone(), "rank", "3"),
        ]);
        let mut state = State::default();
        for payload in [
            ClaimEvent::ObjectCreated {
                object: object("k-loops"),
                body: body("view", "Mine"),
            },
            ClaimEvent::AddressBound {
                object: object("k-loops"),
                address: handle.to_string(),
            },
        ] {
            state.apply(&event(payload));
        }
        for next in reconcile(&state, &supplied, the_day()) {
            state.apply(&next);
        }
        let row = object("k-loops");
        assert_eq!(
            state
                .fields(&row, &state.declared_types())
                .get("rank")
                .map(String::as_str),
            Some("3"),
            "at the supplied handle the row serves the build's default"
        );
        assert!(
            state
                .composed_prose("view:loops", "")
                .starts_with("Cadence.")
        );
        for payload in [
            ClaimEvent::AddressRetired {
                object: row.clone(),
                address: handle.to_string(),
                day: the_day(),
            },
            ClaimEvent::AddressBound {
                object: row.clone(),
                address: "view:my-week".into(),
            },
        ] {
            state.apply(&event(payload));
        }
        assert!(
            !state
                .fields(&row, &state.declared_types())
                .contains_key("rank"),
            "renamed away, the row serves no default of the handle it left"
        );
        assert_eq!(state.composed_prose("view:my-week", "Own."), "Own.");
    }

    /// **A handle the build stops supplying becomes an ordinary thing at the same
    /// handle** (rule 508): it keeps the operator's name and aliases, drops the
    /// build's page and defaults, and can be edited and archived. Before the
    /// retirement the same record is listed with the old page and refuses every
    /// edit.
    #[test]
    fn a_handle_the_build_stops_supplying_becomes_an_ordinary_editable_thing() {
        use crate::log::claims::entity_write::{
            ArchiveRequest, ProseRequest, prepare_archive, prepare_set_prose, prepare_update_entity,
        };

        let (handle, mut supplied) = loops();
        supplied.extend(vec![
            Provision::prose(handle.clone(), "Cadence."),
            Provision::field(handle.clone(), "rank", "3"),
        ]);
        let mut state = State::replay(&reconcile(&State::default(), &supplied, the_day()));
        let identity = import::supply_identity("view:loops");
        // The operator names the record: the overlay's key, as an edit writes it.
        let mut claim = state
            .record(&defaults_record(&identity))
            .expect("the defaults record")
            .claim
            .clone();
        claim.content = "Set the name of this record.".into();
        claim.label = "f1".into();
        let record = RecordId(format!("{}/f1", identity.0));
        state.apply(&event(ClaimEvent::RecordCreated {
            record: record.clone(),
            claim,
        }));
        let key = KeyId(crate::memory::owned::OVERLAY_NAME.into());
        let ordinal = state.next_ordinal(&identity, &key);
        state.apply(&event(ClaimEvent::FieldWritten {
            record,
            subject: identity.clone(),
            ordinal,
            key,
            class: WriteClass::Sets,
            write: FieldValue::Set("Weekly rounds".into()),
            targets: vec![],
        }));
        assert!(
            state
                .composed_prose("view:loops", "")
                .starts_with("Cadence.")
        );

        // The next build supplies nothing at the handle.
        for next in reconcile(
            &state,
            &Provisions::default(),
            jiff::civil::date(2026, 4, 2),
        ) {
            state.apply(&next);
        }
        let listed = state
            .listing(None)
            .into_iter()
            .find(|row| row.id == handle)
            .expect("the thing is still listed at its handle");
        assert_eq!(listed.name, "Weekly rounds", "the operator's name stays");
        assert_eq!(state.composed_prose("view:loops", ""), "", "the page goes");
        let fields = state.fields(&identity, &state.declared_types());
        assert!(!fields.contains_key("rank"), "the defaults go: {fields:?}");
        assert!(
            state
                .keys_holding("rank", &crate::memory::filter::Test::Exists, None)
                .unwrap()
                .is_empty()
        );
        // And it is an ordinary thing: it can be edited, given a page and archived.
        assert!(
            prepare_update_entity(
                &state,
                "view:loops",
                &build_entity_patch().with_name(Some("Rounds, renamed".into())),
                &crate::actor::Actor::Operator,
            )
            .is_ok(),
            "update_entity lands on the dropped record"
        );
        assert!(
            prepare_set_prose(
                &state,
                &ProseRequest {
                    handle: "view:loops".into(),
                    prose: "Mine.".into(),
                    actor: crate::actor::Actor::Operator,
                },
            )
            .is_ok()
        );
        assert!(
            prepare_archive(
                &state,
                &ArchiveRequest {
                    handle: "view:loops".into(),
                    reason: "no longer shipped".into(),
                    actor: crate::actor::Actor::Operator,
                },
                "2026-04-02T12:00:00Z".parse().expect("a moment"),
            )
            .is_ok(),
            "archive lands on the dropped record"
        );
        // A second boot with nothing to supply appends nothing.
        assert!(
            reconcile(
                &state,
                &Provisions::default(),
                jiff::civil::date(2026, 4, 3)
            )
            .is_empty()
        );
    }

    /// **The operator's page on a supplied-only record lives on its supply identity,
    /// below the build's own** (rule 508), and a read of the page joins the two.
    /// Writing back the whole served page is still refused, and an object bound to
    /// an app still refuses another writer.
    #[test]
    fn a_page_set_on_a_supplied_record_lands_on_its_supply_identity() {
        use crate::actor::Actor;
        use crate::log::claims::entity_write::{ProseRequest, prepare_set_prose};
        let (handle, mut supplied) = loops();
        supplied.extend(vec![Provision::prose(handle.clone(), "Cadence.")]);
        let mut state = State::replay(&reconcile(&State::default(), &supplied, the_day()));
        let identity = import::supply_identity("view:loops");
        let request = |prose: &str| ProseRequest {
            handle: handle.to_string(),
            prose: prose.to_string(),
            actor: Actor::Operator,
        };
        let (events, stored) = prepare_set_prose(&state, &request("Mine."))
            .expect("a supplied-only record takes a page");
        assert_eq!(stored, "Mine.");
        assert!(matches!(
            events.as_slice(),
            [ClaimEvent::ObjectRevised { object, .. }] if *object == identity
        ));
        for payload in events {
            state.apply(&event(payload));
        }
        let doc = state.document_scan(&identity, &[]).expect("a document");
        assert!(
            doc.prose.starts_with("Cadence.") && doc.prose.ends_with("Mine."),
            "the build's text above, the operator's below: {:?}",
            doc.prose
        );
        assert!(
            prepare_set_prose(&state, &request(&doc.prose)).says_no("RepeatsShipped", &[]),
            "writing back the whole served page is refused"
        );
    }

    fn apply_all(state: &mut State, events: Vec<Event<ClaimEvent>>) {
        for next in events {
            state.apply(&next);
        }
    }

    /// One boot: reconcile over the state and apply what it decides.
    fn boot(state: &mut State, supplied: &Provisions, day: Date) {
        let events = reconcile(state, supplied, day);
        apply_all(state, events);
    }

    /// Store the operator's overlay name on a supply identity, as an edit does.
    fn name_overlay(state: &mut State, identity: &ObjectId, label: &str, name: &str) {
        let mut claim = state
            .record(&defaults_record(identity))
            .expect("the defaults record")
            .claim
            .clone();
        claim.content = "Set the name of this record.".into();
        claim.label = label.into();
        let record = RecordId(format!("{}/{label}", identity.0));
        state.apply(&event(ClaimEvent::RecordCreated {
            record: record.clone(),
            claim,
        }));
        let key = KeyId(crate::memory::owned::OVERLAY_NAME.into());
        let ordinal = state.next_ordinal(identity, &key);
        state.apply(&event(ClaimEvent::FieldWritten {
            record,
            subject: identity.clone(),
            ordinal,
            key,
            class: WriteClass::Sets,
            write: FieldValue::Set(name.into()),
            targets: vec![],
        }));
    }

    /// **An edit made while the build did not supply a handle outlives the build
    /// supplying it again.** The operator's overlay name is folded into the object
    /// at retirement and cleared where it is held, so the name the operator wrote
    /// last is the one served after the handle returns.
    #[test]
    fn an_edit_made_during_retirement_survives_the_handle_returning() {
        use crate::log::claims::entity_write::prepare_update_entity;

        let (handle, supplied) = loops();
        let mut state = State::replay(&reconcile(&State::default(), &supplied, the_day()));
        let identity = import::supply_identity("view:loops");
        name_overlay(&mut state, &identity, "f1", "Weekly rounds");
        boot(
            &mut state,
            &Provisions::default(),
            jiff::civil::date(2026, 4, 2),
        );
        let (events, _) = prepare_update_entity(
            &state,
            "view:loops",
            &build_entity_patch()
                .with_name(Some("Rounds, renamed".into()))
                .with_aliases(Some(vec!["Mine".into()])),
            &crate::actor::Actor::Operator,
        )
        .expect("a dropped record is editable");
        apply_all(&mut state, events.into_iter().map(event).collect());
        boot(&mut state, &supplied, jiff::civil::date(2026, 4, 3));
        let listed = state
            .listing(None)
            .into_iter()
            .find(|row| row.id == handle)
            .expect("listed");
        assert_eq!(listed.name, "Rounds, renamed");
        assert!(listed.aliases.contains(&"Mine".to_string()), "{listed:?}");
        let shipped = state.object(&identity).expect("the identity").name.clone();
        assert_eq!(shipped, "Loops", "the build's own name is the bare one");
        assert!(
            reconcile(&state, &supplied, jiff::civil::date(2026, 4, 4)).is_empty(),
            "a second boot appends nothing"
        );
    }

    #[test]
    fn a_handle_the_build_stops_supplying_keeps_edges_refs_and_operator_writes() {
        let (_, supplied) = loops();
        let mut state = State::replay(&reconcile(&State::default(), &supplied, the_day()));
        let target = import::supply_identity("view:loops");
        let source = ObjectId("alpha".into());
        let mut body = state.object(&target).unwrap().clone();
        body.kind = super::super::KindId("topic".into());
        body.name = "Alpha".into();
        body.source = "user-named".into();
        body.metadata.clear();
        apply_all(
            &mut state,
            vec![
                event(ClaimEvent::ObjectCreated {
                    object: source.clone(),
                    body,
                }),
                event(ClaimEvent::AddressBound {
                    object: source.clone(),
                    address: "topic:alpha".into(),
                }),
            ],
        );
        let template = state
            .record(&defaults_record(&target))
            .unwrap()
            .claim
            .clone();
        let operator_event = |payload| {
            let mut next = event(payload);
            next.actor = Some(crate::actor::Actor::Operator);
            next
        };
        let own_record = RecordId("operator-note".into());
        let mut own = template.clone();
        own.label = "f1".into();
        own.content = "Keep the operator note.".into();
        state.apply(&operator_event(ClaimEvent::RecordCreated {
            record: own_record.clone(),
            claim: own,
        }));
        state.apply(&operator_event(ClaimEvent::FieldWritten {
            record: own_record.clone(),
            subject: target.clone(),
            key: KeyId("purpose".into()),
            ordinal: 1,
            class: WriteClass::Sets,
            write: FieldValue::Set("weekly review".into()),
            targets: vec![],
        }));
        let incoming_record = RecordId("incoming-note".into());
        let mut incoming = template;
        incoming.home = source;
        incoming.label = "f1".into();
        incoming.content = "The loop is named here.".into();
        incoming.edge = Some(("connection".into(), target.clone()));
        incoming.refs = vec![target];
        state.apply(&operator_event(ClaimEvent::RecordCreated {
            record: incoming_record.clone(),
            claim: incoming,
        }));

        for day in [jiff::civil::date(2026, 4, 2), jiff::civil::date(2026, 4, 3)] {
            boot(&mut state, &Provisions::default(), day);
            let own = state
                .fact(&own_record)
                .expect("the operator claim stays readable");
            assert_eq!(own.subject.as_str(), "view:loops");
            assert_eq!(own.content, "Keep the operator note.");
            assert_eq!(
                own.fields.get("purpose").map(String::as_str),
                Some("weekly review")
            );
            let incoming = state
                .fact(&incoming_record)
                .expect("the incoming claim stays readable");
            assert_eq!(incoming.content, "The loop is named here.");
            let edge = incoming.edge.expect("the incoming edge stays");
            assert_eq!(edge.shape.as_token(), "connection");
            assert_eq!(edge.object.as_str(), "view:loops");
            assert_eq!(
                incoming
                    .refs
                    .iter()
                    .map(EntityId::as_str)
                    .collect::<Vec<_>>(),
                vec!["view:loops"]
            );
        }
    }

    /// **A dropped handle nobody wrote on is gone, and leaves no retired thing
    /// behind.** Only an address that holds an operator write becomes an ordinary
    /// thing. A build that supplies the handle again serves it as the build's.
    #[test]
    fn a_dropped_handle_with_no_write_is_gone_and_returns_as_the_builds() {
        let (handle, supplied) = loops();
        let mut state = State::replay(&reconcile(&State::default(), &supplied, the_day()));
        let identity = import::supply_identity("view:loops");
        boot(
            &mut state,
            &Provisions::default(),
            jiff::civil::date(2026, 4, 2),
        );
        assert!(state.resolve(handle.as_str()).is_none(), "nothing answers");
        assert!(
            state.listing(None).into_iter().all(|row| row.id != handle),
            "no listing names it"
        );
        assert!(
            state
                .object(&identity)
                .is_some_and(|body| !body.metadata.contains_key(RETIRED)),
            "no retired thing is left"
        );
        assert!(
            reconcile(
                &state,
                &Provisions::default(),
                jiff::civil::date(2026, 4, 3)
            )
            .is_empty(),
            "a second boot appends nothing"
        );
        boot(&mut state, &supplied, jiff::civil::date(2026, 4, 4));
        assert_eq!(state.resolve(handle.as_str()), Some(&identity));
        assert!(state.is_supplied(&identity));
        let listed = state
            .listing(None)
            .into_iter()
            .find(|row| row.id == handle)
            .expect("listed again");
        assert_eq!(listed.name, "Loops");
    }

    /// **An overlay the operator held before the handle was dropped does not come
    /// back when the operator's last name equals the build's.** Nothing is laid
    /// back then, so only the clear at retirement keeps the old overlay off.
    #[test]
    fn an_old_overlay_does_not_return_over_the_build_name_the_operator_chose() {
        use crate::log::claims::entity_write::prepare_update_entity;

        let (handle, supplied) = loops();
        let mut state = State::replay(&reconcile(&State::default(), &supplied, the_day()));
        let identity = import::supply_identity("view:loops");
        name_overlay(&mut state, &identity, "f1", "Weekly rounds");
        boot(
            &mut state,
            &Provisions::default(),
            jiff::civil::date(2026, 4, 2),
        );
        let (events, _) = prepare_update_entity(
            &state,
            "view:loops",
            &build_entity_patch().with_name(Some("Loops".into())),
            &crate::actor::Actor::Operator,
        )
        .expect("a dropped record is editable");
        apply_all(&mut state, events.into_iter().map(event).collect());
        boot(&mut state, &supplied, jiff::civil::date(2026, 4, 3));
        let listed = state
            .listing(None)
            .into_iter()
            .find(|row| row.id == handle)
            .expect("listed");
        assert_eq!(listed.name, "Loops");
    }

    /// **A row that returns to an old handle does not take back a link the build has
    /// moved.** The build moved the record's address; the row linked at the old
    /// one, renamed away and back, serves nothing the build supplies there.
    #[test]
    fn a_row_returning_to_a_handle_the_build_moved_away_from_serves_nothing_of_it() {
        use crate::log::claims::tests::{body, object};
        let (handle, _) = loops();
        let first = Provisions::new(vec![
            Provision::prose(handle.clone(), "Cadence."),
            Provision::field(handle.clone(), "rank", "3"),
        ]);
        let mut state = State::default();
        for payload in [
            ClaimEvent::ObjectCreated {
                object: object("k-loops"),
                body: body("view", "Mine"),
            },
            ClaimEvent::AddressBound {
                object: object("k-loops"),
                address: handle.to_string(),
            },
        ] {
            state.apply(&event(payload));
        }
        boot(&mut state, &first, the_day());
        let row = object("k-loops");
        for payload in [
            ClaimEvent::AddressRetired {
                object: row.clone(),
                address: handle.to_string(),
                day: the_day(),
            },
            ClaimEvent::AddressBound {
                object: row.clone(),
                address: "view:my-week".into(),
            },
        ] {
            state.apply(&event(payload));
        }
        // A later build moves the supplied record to another handle.
        let moved = {
            let (_, base) = loops();
            let mut records: Vec<_> = base
                .records()
                .map(|(e, f)| (e.clone(), f.clone()))
                .collect();
            let (mut entity, fields) = records.remove(0);
            entity.id = EntityId("view:rounds".into());
            Provisions::new(vec![
                Provision::record(entity, fields).first_supplied_as("view:loops"),
                Provision::prose(EntityId("view:rounds".into()), "Cadence."),
                Provision::field(EntityId("view:rounds".into()), "rank", "3"),
            ])
        };
        boot(&mut state, &moved, jiff::civil::date(2026, 4, 2));
        for payload in [
            ClaimEvent::AddressRetired {
                object: row.clone(),
                address: "view:my-week".into(),
                day: the_day(),
            },
            ClaimEvent::AddressBound {
                object: row.clone(),
                address: handle.to_string(),
            },
        ] {
            state.apply(&event(payload));
        }
        assert!(
            !state
                .fields(&row, &state.declared_types())
                .contains_key("rank"),
            "the build supplies nothing at view:loops now"
        );
        assert_eq!(state.composed_prose("view:loops", "Own."), "Own.");
    }

    fn stored_row_at(state: &mut State, key: &str, handle: &EntityId) -> ObjectId {
        use crate::log::claims::tests::{body, object};
        let row = object(key);
        let kind = handle.as_str().split_once(':').map_or("view", |(k, _)| k);
        for payload in [
            ClaimEvent::ObjectCreated {
                object: row.clone(),
                body: body(kind, "Mine"),
            },
            ClaimEvent::AddressBound {
                object: row.clone(),
                address: handle.to_string(),
            },
        ] {
            state.apply(&event(payload));
        }
        row
    }

    /// **What must hold of every link after a boot, whatever led to it**: a link
    /// names an identity the supply names, at the handle the thing wears, and every
    /// supplied record's handle answers to something.
    fn link_problems(state: &State, supply: &Provisions, label: &str) -> Vec<String> {
        let mut problems = Vec::new();
        let supplied: BTreeMap<ObjectId, String> = supply
            .addresses()
            .map(|address| {
                let first = supply
                    .records_with_first_handles()
                    .find(|(entity, _)| entity.id == *address)
                    .map_or(address.as_str(), |(_, first)| first);
                (import::supply_identity(first), address.to_string())
            })
            .collect();
        for (object, body) in &state.objects {
            let Some(by) = body.metadata.get(SUPPLIED_BY) else {
                continue;
            };
            let at = body.metadata.get(SUPPLIED_AT);
            let wears = state.handle_of(object).map(|handle| handle.to_string());
            if supplied.get(&ObjectId(by.clone())) != at || at != wears.as_ref() {
                problems.push(format!(
                    "{label}: {object:?} is linked to {by} at {at:?} and wears {wears:?}"
                ));
            }
        }
        for (entity, _) in supply.records() {
            if state.resolve(entity.id.as_str()).is_none() {
                problems.push(format!("{label}: {} answers to nothing", entity.id));
            }
        }
        // **A thing that wears a supplied handle must be linked to that handle's
        // identity**: a read that skipped it would serve it none of the supply.
        for (identity, address) in &supplied {
            let Some(thing) = state.resolve(address) else {
                continue;
            };
            if state
                .handle_of(thing)
                .is_some_and(|own| own.as_str() == address)
            {
                let body = state.object(thing).expect("a resolved thing");
                let linked = body.metadata.get(SUPPLIED_BY) == Some(&identity.0)
                    && body.metadata.get(SUPPLIED_AT) == Some(address);
                if !linked {
                    problems.push(format!(
                        "{label}: the thing at {address} is not linked to {}",
                        identity.0
                    ));
                }
            }
        }
        problems
    }

    /// **A stored row at a supplied handle serves nothing of a build that stops
    /// supplying it** (rule 508), and serves it again when the build returns.
    #[test]
    fn a_stored_row_serves_nothing_of_a_supply_the_build_drops() {
        let (handle, _) = loops();
        let supplied = Provisions::new(vec![
            Provision::prose(handle.clone(), "Cadence."),
            Provision::field(handle.clone(), "rank", "3"),
        ]);
        let mut state = State::default();
        let row = stored_row_at(&mut state, "k-loops", &handle);
        boot(&mut state, &supplied, the_day());
        assert_eq!(
            state
                .fields(&row, &state.declared_types())
                .get("rank")
                .map(String::as_str),
            Some("3")
        );
        boot(
            &mut state,
            &Provisions::default(),
            jiff::civil::date(2026, 4, 2),
        );
        assert!(
            !state
                .fields(&row, &state.declared_types())
                .contains_key("rank"),
            "the dropped default is not served"
        );
        assert_eq!(state.composed_prose("view:loops", "Own."), "Own.");
        assert!(
            reconcile(
                &state,
                &Provisions::default(),
                jiff::civil::date(2026, 4, 3)
            )
            .is_empty(),
            "a second boot appends nothing"
        );
        boot(&mut state, &supplied, jiff::civil::date(2026, 4, 4));
        assert_eq!(
            state
                .fields(&row, &state.declared_types())
                .get("rank")
                .map(String::as_str),
            Some("3"),
            "a build that supplies it again is served again"
        );
    }

    /// **A stored row made after the boot, at a handle the build supplies prose and
    /// defaults for, is served them at once**, and does not wait for the next boot
    /// to be linked.
    #[test]
    fn a_row_made_after_the_boot_is_served_the_supply_at_its_handle() {
        let (handle, _) = loops();
        let supplied = Provisions::new(vec![
            Provision::prose(handle.clone(), "Cadence."),
            Provision::field(handle.clone(), "rank", "3"),
        ]);
        let mut state = State::default();
        boot(&mut state, &supplied, the_day());
        let row = stored_row_at(&mut state, "k-late", &handle);
        assert!(
            state
                .composed_prose("view:loops", "")
                .starts_with("Cadence.")
        );
        assert_eq!(
            state
                .fields(&row, &state.declared_types())
                .get("rank")
                .map(String::as_str),
            Some("3")
        );
    }

    /// **A supply nobody wrote on takes its page and defaults with it**, so a row
    /// made later at the handle is served nothing the build once supplied.
    #[test]
    fn a_dropped_supply_takes_its_build_values_with_it() {
        let (handle, _) = loops();
        let supplied = Provisions::new(vec![
            Provision::prose(handle.clone(), "Cadence."),
            Provision::field(handle.clone(), "rank", "3"),
        ]);
        let mut state = State::default();
        boot(&mut state, &supplied, the_day());
        boot(
            &mut state,
            &Provisions::default(),
            jiff::civil::date(2026, 4, 2),
        );
        let row = stored_row_at(&mut state, "k-late", &handle);
        assert!(
            !state
                .fields(&row, &state.declared_types())
                .contains_key("rank")
        );
        assert_eq!(state.composed_prose("view:loops", "Own."), "Own.");
    }

    /// **A row's link is decided once from the final supply**, so the order of the
    /// identities cannot matter: one identity leaves a handle a stored row wears
    /// while another starts supplying it, and the row is linked to the new one.
    #[test]
    fn a_handle_passed_between_identities_links_its_row_to_the_new_one() {
        use crate::memory::{Entity, EntityKind};
        let record = |handle: &str, page: &str, first: Option<&str>| {
            let entity = Entity {
                id: EntityId(handle.into()),
                kind: EntityKind::VIEW,
                name: handle.into(),
                source: "shipped".into(),
                aliases: vec![],
                folded_names: vec![],
                parent: None,
                boot: Default::default(),
                badge: None,
                archived: None,
                merged_into: None,
                crm: None,
            };
            let mut provision = Provision::record(entity, BTreeMap::new());
            if let Some(first) = first {
                provision = provision.first_supplied_as(first);
            }
            vec![provision, Provision::prose(EntityId(handle.into()), page)]
        };
        let before = Provisions::new(record("view:loops", "Old page.", Some("view:my-week")));
        let mut now = record("view:rounds", "Old page.", Some("view:my-week"));
        now.extend(record("view:loops", "New page.", None));
        let after = Provisions::new(now);
        let mut state = State::default();
        stored_row_at(&mut state, "k-loops", &EntityId("view:loops".into()));
        boot(&mut state, &before, the_day());
        boot(&mut state, &after, jiff::civil::date(2026, 4, 2));
        assert!(
            state
                .composed_prose("view:loops", "")
                .starts_with("New page."),
            "the row serves the identity that supplies its handle now: {:?}",
            state.composed_prose("view:loops", "")
        );
        assert!(
            reconcile(&state, &after, jiff::civil::date(2026, 4, 3)).is_empty(),
            "a second reconcile appends nothing"
        );
    }

    /// **A supplied default of the lease moment gives way to the renewal in a key
    /// query as it does in the fields read.**
    #[test]
    fn a_key_query_serves_the_renewal_over_a_supplied_lease_moment() {
        use crate::memory::filter::Test;
        let (handle, _) = loops();
        // A stored row at the handle holds no claimed_at of its own: the build's
        // default is all it has beneath the renewal.
        let supplied = Provisions::new(vec![Provision::field(
            handle.clone(),
            crate::session::ROLE_CLAIMED_AT,
            "2026-04-01T00:00:00Z",
        )]);
        let mut state = State::default();
        let row = stored_row_at(&mut state, "k-loops", &handle);
        boot(&mut state, &supplied, the_day());
        let kept: jiff::Timestamp = "2026-04-05T10:00:00Z".parse().expect("a moment");
        assert!(state.note_lease(handle.as_str(), "2026-04-05T10:00:00Z", kept, None));
        assert_eq!(
            state
                .fields(&row, &state.declared_types())
                .get(crate::session::ROLE_CLAIMED_AT)
                .map(String::as_str),
            Some("2026-04-05T10:00:00Z"),
            "the fields read serves the renewal"
        );
        assert_eq!(
            state
                .keys_holding(
                    crate::session::ROLE_CLAIMED_AT,
                    &Test::Equals("2026-04-05T10:00:00Z".into()),
                    None
                )
                .unwrap(),
            vec![handle]
        );
    }

    /// **What a thing is served from a build's supply, for every way the link between
    /// the two can come about** (rule 498). Each case ends in a state, the supply
    /// the last boot saw, and the handle read; and for each the page and the default
    /// are what the fields read and the page read serve, a key query finds the
    /// same, and a second boot appends nothing.
    #[test]
    fn what_a_handle_is_served_from_the_supply_in_every_situation_the_link_can_meet() {
        use crate::memory::filter::Test;
        use crate::memory::{Entity, EntityKind};
        struct Case {
            name: &'static str,
            state: State,
            supply: Provisions,
            handle: &'static str,
            page: Option<&'static str>,
            rank: Option<&'static str>,
        }
        let id = |handle: &str| EntityId(handle.into());
        let supply = |handle: &str, page: &str, rank: &str| {
            vec![
                Provision::prose(id(handle), page),
                Provision::field(id(handle), "rank", rank),
            ]
        };
        let record = |handle: &str, page: &str, first: Option<&str>| {
            let entity = Entity {
                id: id(handle),
                kind: EntityKind::VIEW,
                name: handle.into(),
                source: "shipped".into(),
                aliases: vec![],
                folded_names: vec![],
                parent: None,
                boot: Default::default(),
                badge: None,
                archived: None,
                merged_into: None,
                crm: None,
            };
            let mut provision = Provision::record(entity, BTreeMap::new());
            if let Some(first) = first {
                provision = provision.first_supplied_as(first);
            }
            vec![provision, Provision::prose(id(handle), page)]
        };
        let none = || Provisions::default();
        // A supplied record of its own, bound to its handle when no row wears it.
        let own_record = || {
            let mut provisions = record("view:loops", "A page.", None);
            provisions.push(Provision::field(id("view:loops"), "rank", "1"));
            Provisions::new(provisions)
        };
        let day = |d: i8| jiff::civil::date(2026, 4, d);
        let rename = |state: &mut State, row: &ObjectId, from: &str, to: &str| {
            for payload in [
                ClaimEvent::AddressRetired {
                    object: row.clone(),
                    address: from.into(),
                    day: the_day(),
                },
                ClaimEvent::AddressBound {
                    object: row.clone(),
                    address: to.into(),
                },
            ] {
                state.apply(&event(payload));
            }
        };
        let mut cases: Vec<Case> = Vec::new();

        // A stored row at a supplied handle serves the supply.
        let build = Provisions::new(supply("view:loops", "A page.", "1"));
        let mut state = State::default();
        let row = stored_row_at(&mut state, "k-a", &id("view:loops"));
        boot(&mut state, &build, day(1));
        cases.push(Case {
            name: "a stored row at a supplied handle",
            state: state.clone(),
            supply: build.clone(),
            handle: "view:loops",
            page: Some("A page."),
            rank: Some("1"),
        });

        // Renamed away from it, the row serves nothing there.
        rename(&mut state, &row, "view:loops", "view:my-week");
        boot(&mut state, &build, day(2));
        cases.push(Case {
            name: "a row renamed away",
            state: state.clone(),
            supply: build.clone(),
            handle: "view:my-week",
            page: None,
            rank: None,
        });

        // The build moved the record while the row was away; the row comes back.
        let first = Provisions::new(record("view:loops", "Old page.", Some("view:my-week")));
        let mut state = State::default();
        let row = stored_row_at(&mut state, "k-a", &id("view:loops"));
        boot(&mut state, &first, day(1));
        rename(&mut state, &row, "view:loops", "view:my-week");
        let moved = Provisions::new(record("view:rounds", "Old page.", Some("view:my-week")));
        boot(&mut state, &moved, day(2));
        rename(&mut state, &row, "view:my-week", "view:loops");
        cases.push(Case {
            name: "a row back at a handle the build moved away from",
            state,
            supply: moved,
            handle: "view:loops",
            page: None,
            rank: None,
        });

        // Dropped and retired, renamed, then a new supply at the new handle.
        let build = own_record();
        let mut state = State::default();
        boot(&mut state, &build, day(1));
        let identity = import::supply_identity("view:loops");
        name_overlay(&mut state, &identity, "f1", "Weekly rounds");
        boot(&mut state, &none(), day(2));
        rename(&mut state, &identity, "view:loops", "view:rounds");
        let build = Provisions::new(supply("view:rounds", "B page.", "2"));
        boot(&mut state, &build, day(3));
        cases.push(Case {
            name: "a retired row renamed, then supplied at its new handle",
            state,
            supply: build,
            handle: "view:rounds",
            page: Some("B page."),
            rank: Some("2"),
        });

        // A handle passed between identities.
        let before = Provisions::new(record("view:loops", "Old page.", Some("view:my-week")));
        let mut now = record("view:rounds", "Old page.", Some("view:my-week"));
        now.extend(record("view:loops", "New page.", None));
        let after = Provisions::new(now);
        let mut state = State::default();
        stored_row_at(&mut state, "k-a", &id("view:loops"));
        boot(&mut state, &before, day(1));
        boot(&mut state, &after, day(2));
        cases.push(Case {
            name: "a handle passed between identities",
            state,
            supply: after,
            handle: "view:loops",
            page: Some("New page."),
            rank: None,
        });

        // Two stored rows merged, then both their handles supplied.
        let mut state = State::default();
        let survivor = stored_row_at(&mut state, "k-a", &id("view:loops"));
        let folded = stored_row_at(&mut state, "k-b", &id("view:rounds"));
        state.apply(&event(ClaimEvent::ObjectsMerged {
            folded,
            survivor,
            records: vec![],
            writes: vec![],
        }));
        let mut both = supply("view:loops", "A page.", "1");
        both.extend(supply("view:rounds", "B page.", "2"));
        let both = Provisions::new(both);
        boot(&mut state, &both, day(1));
        cases.push(Case {
            name: "two stored rows merged, both handles supplied",
            state,
            supply: both,
            handle: "view:loops",
            page: Some("A page."),
            rank: Some("1"),
        });

        // The same, with the survivor at the handle that sorts later.
        let mut state = State::default();
        let folded = stored_row_at(&mut state, "k-a", &id("view:loops"));
        let survivor = stored_row_at(&mut state, "k-b", &id("view:rounds"));
        state.apply(&event(ClaimEvent::ObjectsMerged {
            folded,
            survivor,
            records: vec![],
            writes: vec![],
        }));
        let mut both = supply("view:loops", "A page.", "1");
        both.extend(supply("view:rounds", "B page.", "2"));
        let both = Provisions::new(both);
        boot(&mut state, &both, day(1));
        cases.push(Case {
            name: "two stored rows merged, the survivor at the later handle",
            state,
            supply: both,
            handle: "view:rounds",
            page: Some("B page."),
            rank: Some("2"),
        });

        // The merged survivor is supplied nothing by a handle it does not wear: the
        // supply is only at the handle folded into it.
        let mut state = State::default();
        let folded = stored_row_at(&mut state, "k-a", &id("view:loops"));
        let survivor = stored_row_at(&mut state, "k-b", &id("view:rounds"));
        state.apply(&event(ClaimEvent::ObjectsMerged {
            folded,
            survivor,
            records: vec![],
            writes: vec![],
        }));
        let only = Provisions::new(supply("view:loops", "A page.", "1"));
        boot(&mut state, &only, day(1));
        cases.push(Case {
            name: "two stored rows merged, the supply only at the folded handle",
            state,
            supply: only,
            handle: "view:rounds",
            page: None,
            rank: None,
        });

        // A stored bot row at a handle the build supplies keeps what it ships.
        let build = Provisions::new(supply("bot:sigma", "A charter.", "1"));
        let mut state = State::default();
        stored_row_at(&mut state, "k-bot", &id("bot:sigma"));
        boot(&mut state, &build, day(1));
        cases.push(Case {
            name: "a stored bot row at a supplied handle",
            state,
            supply: build,
            handle: "bot:sigma",
            page: Some("A charter."),
            rank: Some("1"),
        });

        // The supply dropped beneath a row.
        let build = Provisions::new(supply("view:loops", "A page.", "1"));
        let mut state = State::default();
        stored_row_at(&mut state, "k-a", &id("view:loops"));
        boot(&mut state, &build, day(1));
        boot(&mut state, &none(), day(2));
        cases.push(Case {
            name: "the supply dropped beneath a row",
            state,
            supply: none(),
            handle: "view:loops",
            page: None,
            rank: None,
        });

        // The supply dropped after the operator wrote on it.
        let mut state = State::default();
        boot(&mut state, &own_record(), day(1));
        let identity = import::supply_identity("view:loops");
        name_overlay(&mut state, &identity, "f1", "Weekly rounds");
        boot(&mut state, &none(), day(2));
        cases.push(Case {
            name: "the supply dropped with an operator write",
            state,
            supply: none(),
            handle: "view:loops",
            page: None,
            rank: None,
        });

        let mut problems: Vec<String> = Vec::new();
        for case in cases {
            let Case {
                name,
                state,
                supply,
                handle,
                page,
                rank,
            } = case;
            let thing = state.resolve(handle).expect(name).clone();
            let served = state.composed_prose(handle, "");
            if !page.map_or(served.is_empty(), |page| served.starts_with(page)) {
                problems.push(format!("{name}: the page served is {served:?}"));
            }
            let fields = state.fields(&thing, &state.declared_types());
            if fields.get("rank").map(String::as_str) != rank {
                problems.push(format!("{name}: the fields read serves {fields:?}"));
            }
            let found = state.keys_holding("rank", &Test::Exists, None).unwrap();
            if found.contains(&id(handle)) != rank.is_some() {
                problems.push(format!("{name}: a key query finds {found:?}"));
            }
            if let Some(rank) = rank
                && !state
                    .keys_holding("rank", &Test::Equals(rank.into()), None)
                    .unwrap()
                    .contains(&id(handle))
            {
                problems.push(format!("{name}: a key query by the value misses it"));
            }
            if !reconcile(&state, &supply, day(9)).is_empty() {
                problems.push(format!("{name}: a second boot appends"));
            }
            problems.extend(link_problems(&state, &supply, name));
        }
        assert!(problems.is_empty(), "{problems:#?}");
    }

    /// **A generated set of sequences of supplies, renames, merges, overlay writes
    /// and drops keeps the invariants after every boot**: a second boot appends
    /// nothing, every supplied record's handle answers to something, and every link
    /// names an identity the supply names at the handle the thing wears. The seed is
    /// fixed, so a failure names the same sequence every run.
    #[test]
    fn generated_sequences_keep_every_boot_idempotent_and_every_link_true() {
        use crate::memory::{Entity, EntityKind};
        struct Rng(u64);
        impl Rng {
            fn below(&mut self, n: usize) -> usize {
                self.0 ^= self.0 << 13;
                self.0 ^= self.0 >> 7;
                self.0 ^= self.0 << 17;
                (self.0 % n as u64) as usize
            }
        }
        let handles = ["view:loops", "view:rounds", "view:my-week"];
        let id = |handle: &str| EntityId(handle.into());
        let record = |handle: &str| {
            Provision::record(
                Entity {
                    id: id(handle),
                    kind: EntityKind::VIEW,
                    name: handle.into(),
                    source: "shipped".into(),
                    aliases: vec![],
                    folded_names: vec![],
                    parent: None,
                    boot: Default::default(),
                    badge: None,
                    archived: None,
                    merged_into: None,
                    crm: None,
                },
                BTreeMap::new(),
            )
        };
        let mut failures: Vec<String> = Vec::new();
        for seed in 1..=300u64 {
            let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
            let mut state = State::default();
            let mut rows: Vec<ObjectId> = Vec::new();
            let mut steps: Vec<String> = Vec::new();
            for step in 0..10i8 {
                match rng.below(6) {
                    0 | 1 => {
                        let mut provisions = Vec::new();
                        let mut shape = Vec::new();
                        for handle in handles {
                            let kind = rng.below(4);
                            shape.push(format!("{handle}={kind}"));
                            if kind == 2 {
                                provisions.push(record(handle));
                            }
                            if kind != 0 {
                                provisions.push(Provision::prose(id(handle), "A page."));
                                provisions.push(Provision::field(id(handle), "rank", "1"));
                            }
                        }
                        steps.push(format!("boot {}", shape.join(" ")));
                        let supply = Provisions::new(provisions);
                        boot(&mut state, &supply, jiff::civil::date(2026, 4, step + 1));
                        let label = format!("seed {seed}");
                        let mut problems = link_problems(&state, &supply, &label);
                        if !reconcile(&state, &supply, jiff::civil::date(2026, 4, 28)).is_empty() {
                            problems.push(format!("{label}: a second boot appends"));
                        }
                        if !problems.is_empty() {
                            failures.push(format!("{problems:?} after {steps:?}"));
                            break;
                        }
                    }
                    2 => {
                        let handle = handles[rng.below(3)];
                        if state.resolve(handle).is_none() {
                            let key = format!("k-{}", rows.len());
                            rows.push(stored_row_at(&mut state, &key, &id(handle)));
                            steps.push(format!("row at {handle}"));
                        }
                    }
                    3 if !rows.is_empty() => {
                        let row = rows[rng.below(rows.len())].clone();
                        let to = handles[rng.below(3)];
                        if let Some(from) = state.handle_of(&row)
                            && state.survivor(&row) == &row
                            && state.resolve(to).is_none()
                        {
                            for payload in [
                                ClaimEvent::AddressRetired {
                                    object: row.clone(),
                                    address: from.to_string(),
                                    day: the_day(),
                                },
                                ClaimEvent::AddressBound {
                                    object: row.clone(),
                                    address: to.into(),
                                },
                            ] {
                                state.apply(&event(payload));
                            }
                            steps.push(format!("rename {from} to {to}"));
                        }
                    }
                    4 if rows.len() > 1 => {
                        let (a, b) = (rng.below(rows.len()), rng.below(rows.len()));
                        let (folded, survivor) = (rows[a].clone(), rows[b].clone());
                        if a != b
                            && state.survivor(&folded) == &folded
                            && state.survivor(&survivor) == &survivor
                        {
                            steps.push(format!("merge {folded:?} into {survivor:?}"));
                            state.apply(&event(ClaimEvent::ObjectsMerged {
                                folded,
                                survivor,
                                records: vec![],
                                writes: vec![],
                            }));
                        }
                    }
                    5 => {
                        let handle = handles[rng.below(3)];
                        let identity = import::supply_identity(handle);
                        if state.object(&identity).is_some()
                            && state.record(&defaults_record(&identity)).is_some()
                        {
                            let label = format!("f{}", state.highest_claim_number(&identity) + 1);
                            name_overlay(&mut state, &identity, &label, "Weekly rounds");
                            steps.push(format!("overlay on {handle}"));
                        }
                    }
                    _ => {}
                }
            }
        }
        assert!(
            failures.is_empty(),
            "{} sequences failed, the first few: {:#?}",
            failures.len(),
            &failures[..failures.len().min(4)]
        );
    }

    /// **A dropped record is an ordinary thing a rename moves** (rule 508): the
    /// retirement leaves it a document id like any stored row.
    #[test]
    fn a_dropped_record_can_be_renamed() {
        use crate::log::claims::prepare::{RenameRequest, prepare_rename};
        let (_, supplied) = loops();
        let mut state = State::replay(&reconcile(&State::default(), &supplied, the_day()));
        let identity = import::supply_identity("view:loops");
        name_overlay(&mut state, &identity, "f1", "Weekly rounds");
        boot(
            &mut state,
            &Provisions::default(),
            jiff::civil::date(2026, 4, 2),
        );
        crate::log::claims::tests::declare_shipped_kinds(&mut state);
        let declared = state.declared_types();
        let request = RenameRequest {
            caller: None,
            from: EntityId("view:loops".into()),
            to: EntityId("view:my-week".into()),
            parent: None,
            day: jiff::civil::date(2026, 4, 3),
            token: None,
            reason: None,
        };
        let outcome = prepare_rename(&state, &declared, &request);
        assert!(outcome.is_ok(), "rename of a dropped record: {outcome:?}");
    }

    /// **A retired supply identity merged into another thing stays as it is at every boot**
    /// (rule 508 lets a retired identity be merged). The folded identity is read as itself:
    /// read through its survivor it would answer as a supplied record again, be dropped
    /// again, and be revised with the survivor's body whenever the survivor changes. The
    /// boot after the merge and the one after it emit nothing, and the folded object's
    /// own body does not change.
    #[test]
    fn a_retired_identity_merged_into_another_thing_is_not_retired_again_at_each_boot() {
        let (_, supplied) = loops();
        let mut state = State::replay(&reconcile(&State::default(), &supplied, the_day()));
        let identity = import::supply_identity("view:loops");
        name_overlay(&mut state, &identity, "f1", "Weekly rounds");
        boot(
            &mut state,
            &Provisions::default(),
            jiff::civil::date(2026, 4, 2),
        );
        assert!(
            state
                .objects
                .get(&identity)
                .is_some_and(|body| body.metadata.contains_key(RETIRED)),
            "the precondition: the build dropped the identity and the operator had written on it"
        );
        let survivor = stored_row_at(&mut state, "k-survivor", &EntityId("view:rounds".into()));
        state.apply(&event(ClaimEvent::ObjectsMerged {
            folded: identity.clone(),
            survivor,
            records: vec![],
            writes: vec![],
        }));
        let folded_before = state.objects.get(&identity).cloned();

        for (boot_number, day) in [(1, 3), (2, 4)] {
            let events = reconcile(
                &state,
                &Provisions::default(),
                jiff::civil::date(2026, 4, day),
            );
            assert!(
                events.is_empty(),
                "boot {boot_number} after the merge emitted: {events:?}"
            );
            apply_all(&mut state, events);
        }
        assert_eq!(
            state.objects.get(&identity),
            folded_before.as_ref(),
            "a boot changed the folded identity's own body"
        );
    }
}
