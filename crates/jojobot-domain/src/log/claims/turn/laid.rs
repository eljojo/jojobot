//! **A claim with a write laid over it**: a new one, or a held one with an edit on it. What was
//! sent, what the claim says now, and the events that say so.

use std::collections::BTreeMap;

use super::super::prepare::{self, patch::located, patch::revised};
use super::super::{ClaimBody, ClaimEvent, FieldValue, KeyId, State};
use crate::log::{ObjectId, RecordId};
use crate::memory::{
    self, EntityId, Fact, FactAddress, FactPatch, FactStatus, MemoryError, NewFact, Standing,
    WriteClass, receipt::Receipt, types::DeclaredType,
};

/// See the module's words.
pub(in crate::log::claims) struct Laid {
    pub record: RecordId,
    pub home: ObjectId,
    pub handle: EntityId,
    /// The claim as it stood: none for a new one.
    pub before: Option<Fact>,
    /// What was sent, without what would change nothing.
    pub patch: FactPatch,
    /// The thought this one may replace in a full room, and why.
    pub give_up: Option<(FactAddress, String)>,
    /// Spend the one place a full thing keeps in reserve.
    pub borrow: bool,
    pub classes: BTreeMap<String, WriteClass>,
    /// The things each key names.
    pub targets: BTreeMap<String, Vec<ObjectId>>,
    pub events: Vec<ClaimEvent>,
    /// What is wrong with who sends it, the bags its keys came in, the claim it makes or the names
    /// it holds, told after who may set the keys.
    pub refused: Option<MemoryError>,
}

pub(super) fn told(refused: Option<impl Into<MemoryError>>) -> Result<(), MemoryError> {
    refused.map_or(Ok(()), |refused| Err(refused.into()))
}

impl Laid {
    /// **Something new said about a thing.** What is refused here is refused for the claim's own
    /// sake; what the thing may hold is asked after it (see [`super::rules::Rules`]). The engine's
    /// own records are kept from a caller.
    pub fn new(
        state: &State,
        declared: &[DeclaredType],
        record: RecordId,
        fact: NewFact,
        by_caller: bool,
    ) -> Result<Self, MemoryError> {
        if by_caller {
            told(memory::bookkeeping::refuses_capture(
                &fact.subject,
                fact.fields.keys(),
            ))?;
            told(prepare::refuses_a_key_of_ours(&fact))?;
        }
        let receipt = fact.receipt.clone().map(Receipt::validated).transpose()?;
        let standing = fact
            .standing
            .unwrap_or_else(|| Standing::default_for(fact.provenance));
        memory::receipt::rides_only_settled(receipt.as_ref(), standing)?;
        let classes = memory::classes_for_write(
            &BTreeMap::new(),
            &fact.fields,
            &fact.sets,
            &fact.derived,
            &[],
            declared,
            true,
        )?;
        let home = prepare::named(state, fact.subject.as_str())?;
        told(prepare::refuses_a_merge_loop(state, &home))?;
        let edge = fact
            .edge
            .as_ref()
            .map(|edge| prepare::edge_named(state, edge))
            .transpose()?;
        let refs = fact
            .refs
            .iter()
            .map(|name| prepare::named(state, name.as_str()));
        let refs = refs.collect::<Result<_, _>>()?;
        let source = |source: &FactAddress| {
            let spelled = source.to_string();
            located(state, &spelled).map_err(|refused| match refused {
                folded if folded.is("AlreadyMerged") => {
                    prepare::patch::no_such_claim(state, &spelled)
                }
                refused => refused,
            })
        };
        let derived_from = fact.derived_from.as_ref().map(source).transpose()?;
        let content = memory::normalize_content(&fact.content);
        let details = memory::normalize_details(fact.details.as_deref());
        let claim = ClaimBody {
            label: format!("f{}", state.highest_claim_number(&home) + 1),
            home: home.clone(),
            content: content.clone(),
            details: details.clone(),
            provenance: fact.provenance,
            standing,
            status: fact.status,
            recorded_at: fact.recorded_at,
            attributes: fact.attributes,
            edge,
            derived_from,
            refs,
            stands_for: Vec::new(),
            receipt,
            app: fact.app_stamp,
            inserted_at: None,
        };
        let mut laid = Laid {
            handle: state.handle_of(&home).unwrap_or(fact.subject),
            before: None,
            give_up: fact.drop.zip(fact.drop_because),
            borrow: fact.borrow,
            events: vec![ClaimEvent::RecordCreated {
                record: record.clone(),
                claim,
            }],
            patch: FactPatch {
                content: Some(content),
                details,
                fields: fact.fields,
                sets: fact.sets,
                derived: fact.derived,
                needs_override: fact.needs_override,
                aged_before: fact.aged_before,
                ..Default::default()
            },
            targets: BTreeMap::new(),
            refused: None,
            record,
            home,
            classes,
        };
        laid.write(state, declared, &BTreeMap::new());
        Ok(laid)
    }

    /// **`patch` over the claim at `address`.**
    pub fn over(
        state: &State,
        declared: &[DeclaredType],
        address: &FactAddress,
        patch: FactPatch,
        by_caller: bool,
    ) -> Result<Self, MemoryError> {
        let edge = patch
            .edge
            .as_ref()
            .map(|edge| prepare::edge_named(state, edge))
            .transpose()?;
        let spelled = address.to_string();
        let record = located(state, &spelled)?;
        let gone = || prepare::patch::unknown_claim(state, &spelled);
        let held = state.record(&record).ok_or_else(gone)?;
        let home = state.survivor(&held.claim.home).clone();
        told(prepare::refuses_a_merge_loop(state, &home))?;
        let before = state.fact(&record).ok_or_else(gone)?;
        let (handle, address) = (before.home.clone(), before.address());
        if by_caller {
            told(memory::bookkeeping::refuses_patch(
                &handle,
                &patch,
                Some(&before),
            ))?;
        }
        if before.status == FactStatus::Archived {
            let say = format!(
                "'{spelled}' is archived, and an archived record is not editable: archiving is \
                 one-way. Capture what is so now as a new record"
            );
            return Err(memory::decline("NotRetractable", spelled, say).into());
        }
        let revision = held.history.len();
        told(memory::refuses_a_stale_revision(
            &address,
            patch.expected_revision,
            revision,
        ))?;
        let source = |source: &FactAddress| located(state, &source.to_string());
        let stands_for = (patch.stands_for.as_ref())
            .map(|sources| prepare::patch::marked(state, &address, &record, sources))
            .transpose()?;
        let derived_from = patch.derived_from.as_ref().map(source).transpose()?;
        let first_run = held.first_run.as_ref().map(|run| run.0.as_str());
        let (patch, not_yours) =
            memory::settled_rewrite(&address, &before, patch, first_run, declared);
        let classes = memory::classes_for_write(
            &prepare::patch::held_classes(state, &record),
            &patch.fields,
            &patch.sets,
            &patch.derived,
            &patch.clear_fields,
            declared,
            true,
        );
        let (classes, other_bag) = classes.map_or_else(
            |refused| (BTreeMap::new(), Some(refused)),
            |held| (held, None),
        );
        let mut fact = before.clone();
        let shape = memory::apply_fact_patch(&mut fact, &patch).err();
        let claim = revised(&held.claim, &fact, edge, derived_from, stands_for);
        let fields = before.fields.clone();
        let mut laid = Laid {
            events: vec![ClaimEvent::RecordRevised {
                record: record.clone(),
                claim,
            }],
            before: Some(before),
            give_up: None,
            borrow: false,
            targets: BTreeMap::new(),
            refused: not_yours.or(other_bag).or(shape),
            record,
            home,
            handle,
            patch,
            classes,
        };
        laid.write(state, declared, &fields);
        Ok(laid)
    }

    /// Add the keys it writes, each under the bag it belongs in and with the things it names. One
    /// that names nothing is told with the other faults, after who may set the key.
    fn write(&mut self, state: &State, declared: &[DeclaredType], held: &BTreeMap<String, String>) {
        let sent = self.patch.fields.iter();
        let sent = sent
            .map(|(key, value)| (key.trim().to_string(), value.clone()))
            .collect();
        let (references, targets) =
            prepare::field_links(state, declared, &sent).unwrap_or_else(|unknown| {
                self.refused.get_or_insert(unknown);
                Default::default()
            });
        let write = |(key, value): (String, Option<String>)| ClaimEvent::FieldWritten {
            record: self.record.clone(),
            subject: self.home.clone(),
            ordinal: state.next_ordinal(&self.home, &KeyId(key.clone())),
            class: self
                .classes
                .get(key.trim())
                .copied()
                .unwrap_or(WriteClass::Own),
            write: value.map_or(FieldValue::Clear, |value| {
                FieldValue::Set(prepare::marked_value(
                    state,
                    &value,
                    references.contains(&key),
                ))
            }),
            targets: targets.get(&key).cloned().unwrap_or_default(),
            key: KeyId(key),
        };
        // One write of a key, however it is spelled, and a key set again in the call is set.
        let writes: BTreeMap<_, _> = memory::writes_of(&self.patch, held).into_iter().collect();
        let keys: Vec<_> = writes.into_iter().map(write).collect();
        self.events.extend(keys);
        self.targets = targets;
    }

    /// Whether the write names `key`, to set it or to take it off, in either bag.
    pub fn names(&self, key: &str) -> bool {
        let mut sent = self.patch.fields.keys().chain(&self.patch.clear_fields);
        sent.any(|sent| sent.trim() == key)
    }

    /// Whether the thing itself holds `key` by this write.
    pub fn sets(&self, key: &str) -> bool {
        self.classes
            .get(key)
            .is_some_and(|class| memory::reaches_the_thing(*class))
    }
}
