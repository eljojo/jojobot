//! The build's supplied values, reconciled onto their existing supply identities.

use super::{ClaimBody, ClaimEvent, FieldValue, KeyId, ObjectBody, State, import};
use crate::log::{Event, ObjectId, RecordId};
use crate::memory::owned::Provisions;
use crate::memory::{FactStatus, Provenance, Standing, WriteClass};
use jiff::civil::Date;
use std::collections::{BTreeMap, BTreeSet};

const SUPPLIED_BY: &str = "supplied_by";

fn defaults_record(object: &ObjectId) -> RecordId {
    RecordId(format!("{}/defaults", object.0))
}

pub(super) fn is_defaults(record: &RecordId) -> bool {
    record.0.starts_with(import::SUPPLY_PREFIX) && record.0.ends_with("/defaults")
}

/// Decide only the supplied values that differ from the log at this boot.
pub fn reconcile(state: &State, supplied: &Provisions, day: Date) -> Vec<Event<ClaimEvent>> {
    let rows: Vec<_> = supplied
        .records_with_first_handles()
        .map(|(entity, first)| import::SuppliedRow {
            handle: entity.id.to_string(),
            first_handle: first.to_string(),
            kind: entity.kind.as_token().to_string(),
            name: entity.name.clone(),
            source: entity.source.clone(),
        })
        .collect();
    let mut events = import::reconcile_supply_list(state, &rows, day);
    let mut held = state.clone();
    for event in &events {
        held.apply(event);
    }
    let addresses: BTreeSet<_> = supplied.addresses().cloned().collect();
    for address in addresses {
        let first = supplied
            .records_with_first_handles()
            .find(|(entity, _)| entity.id == address)
            .map_or(address.as_str(), |(_, first)| first);
        let identity = import::supply_identity(first);
        let target = held.resolve(address.as_str()).cloned();
        let mut body = held
            .object(&identity)
            .cloned()
            .unwrap_or_else(|| ObjectBody {
                kind: super::KindId(
                    address
                        .as_str()
                        .split_once(':')
                        .map_or("", |(kind, _)| kind)
                        .into(),
                ),
                parent: None,
                name: address.to_string(),
                source: "shipped".into(),
                aliases: vec![],
                boot: None,
                metadata: BTreeMap::new(),
                archived: false,
                bound_to: None,
            });
        if let Some((entity, _)) = supplied.record_for(&address) {
            body.name = entity.name.clone();
            body.source = entity.source.clone();
            body.aliases = entity.aliases.clone();
            body.boot = Some(entity.boot.as_token().into());
            body.parent = entity
                .parent
                .as_ref()
                .and_then(|id| held.resolve(id.as_str()).cloned());
        }
        if held.object(&identity).is_none() {
            events.push(event(ClaimEvent::ObjectCreated {
                object: identity.clone(),
                body: body.clone(),
            }));
        } else if held.object(&identity) != Some(&body) {
            events.push(event(ClaimEvent::ObjectRevised {
                object: identity.clone(),
                body: body.clone(),
            }));
        }
        let record = defaults_record(&identity);
        let prose = supplied.prose_for(&address).unwrap_or_default();
        let claim = held
            .record(&record)
            .map(|held| {
                let mut claim = held.claim.clone();
                claim.content = prose.into();
                claim
            })
            .unwrap_or_else(|| ClaimBody {
                label: String::new(),
                home: identity.clone(),
                content: prose.into(),
                details: None,
                provenance: Provenance::Inference,
                standing: Standing::Settled,
                status: FactStatus::Active,
                recorded_at: day,
                inserted_at: None,
                happened_at: None,
                happened_through: None,
                stale_after: None,
                edge: None,
                derived_from: None,
                refs: vec![],
                stands_for: vec![],
                receipt: None,
                app: None,
            });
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
        let mut fields = supplied.fields_for(&address);
        if let Some((_, defaults)) = supplied.record_for(&address)
            && target.as_ref() == Some(&identity)
        {
            let mut defaults = defaults.clone();
            defaults.extend(fields);
            fields = defaults;
        } else if supplied.record_for(&address).is_some() {
            fields.clear();
        }
        let old = held.defaults_fields(&identity);
        let keys: BTreeSet<_> = old.keys().chain(fields.keys()).cloned().collect();
        for key in keys {
            if old.get(&key) != fields.get(&key) {
                let write = fields
                    .get(&key)
                    .map_or(FieldValue::Clear, |value| FieldValue::Set(value.clone()));
                let key = KeyId(key);
                events.push(event(ClaimEvent::FieldWritten {
                    record: record.clone(),
                    subject: identity.clone(),
                    ordinal: held.next_ordinal(&identity, &key),
                    key,
                    class: WriteClass::Own,
                    write,
                    targets: vec![],
                }));
            }
        }
        if let Some(target) = target {
            let mut target_body = if target == identity {
                body
            } else {
                held.object(&target).expect("a resolved target").clone()
            };
            if target_body.metadata.get(SUPPLIED_BY) != Some(&identity.0) {
                target_body
                    .metadata
                    .insert(SUPPLIED_BY.into(), identity.0.clone());
                events.push(event(ClaimEvent::ObjectRevised {
                    object: target,
                    body: target_body,
                }));
            }
        }
    }
    events
}

fn event(payload: ClaimEvent) -> Event<ClaimEvent> {
    Event {
        event_kind: "claim".into(),
        meaning_version: 1,
        actor: None,
        run: None,
        session_card: None,
        request: None,
        part: None,
        occurred_at: None,
        written_at: None,
        imported_source_time: None,
        payload,
    }
}

impl State {
    fn defaults_fields(&self, supplier: &ObjectId) -> BTreeMap<String, String> {
        let record = defaults_record(supplier);
        self.streams_written_by(&record)
            .into_iter()
            .filter_map(|(object, key)| {
                let write = self
                    .streams
                    .get(&(object, key.clone()))?
                    .iter()
                    .rev()
                    .find(|write| write.record == record)?;
                match &write.write {
                    FieldValue::Set(value) => Some((key.0, value.clone())),
                    _ => None,
                }
            })
            .collect()
    }

    fn supplier(&self, subject: &ObjectId) -> Option<ObjectId> {
        self.object(subject)?
            .metadata
            .get(SUPPLIED_BY)
            .map(|id| ObjectId(id.clone()))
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
    use std::collections::BTreeMap;

    /// Supplied values survive replay without a build-side read wrapper.
    #[test]
    fn supplied_values_are_in_the_replayed_state() {
        crate::memory::kinds::load_shipped();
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
}
