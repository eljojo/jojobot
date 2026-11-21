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

    /// **The build's default for one key under a thing**, read from the events the
    /// way [`State::supplied_fields`] reads them all, for a read that asks one key
    /// of many things. `None` when the build supplies no value under the key.
    pub(super) fn supplied_value(&self, subject: &ObjectId, key: &str) -> Option<String> {
        let supplier = self.supplier(subject)?;
        let record = defaults_record(&supplier);
        let write = self
            .streams
            .get(&(supplier, KeyId(key.to_string())))?
            .iter()
            .rev()
            .find(|write| write.record == record)?;
        match &write.write {
            FieldValue::Set(value) => Some(value.clone()),
            _ => None,
        }
    }

    /// **The supply identity under a thing**: the one the boot linked it to, or the
    /// one named for the handle it wears when it was made after the boot.
    fn supplier(&self, subject: &ObjectId) -> Option<ObjectId> {
        let body = self.object(subject)?;
        if let Some(id) = body.metadata.get(SUPPLIED_BY) {
            return Some(ObjectId(id.clone()));
        }
        let identity = import::supply_identity(self.own_handle_of(subject)?.as_str());
        self.object(&identity).is_some().then_some(identity)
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

    /// **What a read of the page would serve were `own` the caller's half**, joined
    /// as a read joins it, so a writer can measure what a boot will serve.
    pub fn composed_prose(&self, spelling: &str, own: &str) -> String {
        match self.resolve(spelling) {
            Some(object) if !self.supplied_prose(object).trim().is_empty() => {
                crate::memory::owned::extended(self.supplied_prose(object), own)
            }
            _ => own.trim().to_string(),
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

    fn loops() -> (EntityId, Provisions) {
        crate::memory::kinds::load_shipped();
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
        use crate::log::claims::entity_write::{EntityRefusal, prepare_overlay_edit};
        use crate::memory::EntityPatch;
        let (handle, supplied) = loops();
        let state = State::replay(&reconcile(&State::default(), &supplied, the_day()));
        let patch = EntityPatch {
            name: Some("Weekly rounds".into()),
            aliases: Some(vec!["Rounds".into()]),
            ..Default::default()
        };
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
        let source = EntityPatch {
            source: Some("mine".into()),
            ..patch.clone()
        };
        assert!(matches!(
            prepare_overlay_edit(&state, handle.as_str(), &source),
            Err(EntityRefusal::Blocked { ref candidates, .. }) if candidates[0].handle == handle
        ));
        assert!(matches!(
            prepare_overlay_edit(&state, handle.as_str(), &EntityPatch::default()),
            Err(EntityRefusal::Blocked { .. })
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
                .listing()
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
        use crate::log::claims::entity_write::{EntityRefusal, ProseRequest, prepare_set_prose};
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
        assert!(
            matches!(
                repeated,
                Err(EntityRefusal::Invalid(
                    crate::memory::MemoryError::RepeatsShipped
                ))
            ),
            "{repeated:?}"
        );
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
        use crate::memory::filter::{Direction, Test};
        use crate::memory::types::ValueType;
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
            state.keys_holding("description", &Test::Equals("cadence".into()), None),
            vec![handle.clone()],
            "keys_holding finds the thing by the default"
        );
        let head = state.ordered_first_k(
            "rank",
            ValueType::Number,
            Direction::Ascending,
            None,
            None,
            5,
        );
        assert_eq!(
            head.head,
            vec![(handle.clone(), "3".to_string())],
            "an ordered query places the thing by the default"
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
                .is_empty()
        );
        assert_eq!(
            state.keys_holding("description", &Test::Equals("mine".into()), None),
            vec![handle]
        );
    }

    /// **The operator's page on a supplied-only record lives on its supply identity,
    /// below the build's own** (rule 508), and a read of the page joins the two.
    /// Writing back the whole served page is still refused, and an object bound to
    /// an app still refuses another writer.
    #[test]
    fn a_page_set_on_a_supplied_record_lands_on_its_supply_identity() {
        use crate::actor::Actor;
        use crate::log::claims::entity_write::{EntityRefusal, ProseRequest, prepare_set_prose};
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
            matches!(
                prepare_set_prose(&state, &request(&doc.prose)),
                Err(EntityRefusal::Invalid(
                    crate::memory::MemoryError::RepeatsShipped
                ))
            ),
            "writing back the whole served page is refused"
        );
    }
}
