//! **A claim with a write laid over it**: a new one, or a held one with an edit on it. What was
//! sent, what the claim says now, and the events that say so.

use std::collections::BTreeMap;

use super::super::prepare::{self, patch::located};
use super::super::{ClaimBody, ClaimEvent, FieldValue, KeyId, State};
use crate::log::{ObjectId, RecordId};
use crate::memory::{
    self, EntityId, Fact, FactAddress, FactId, FactPatch, FactStatus, MemoryError, Named,
    WriteClass, types::DeclaredType,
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
    /// **`patch` over the claim at `held`**, or, with none, over an empty claim of `thing` that is
    /// filed as `fresh`. What is refused here is refused for the claim's own sake; what the thing
    /// may hold is asked after it (see [`super::rules::Rules`]). The engine's own records are kept
    /// from a caller.
    pub fn over(
        state: &State,
        declared: &[DeclaredType],
        (thing, held): (&EntityId, Option<&FactAddress>),
        fresh: RecordId,
        mut patch: FactPatch,
        by_caller: bool,
    ) -> Result<Self, MemoryError> {
        let (record, mut claim, before) = match held.map(ToString::to_string) {
            Some(spelled) => {
                let record = located(state, &spelled)?;
                let stands = state.record(&record).zip(state.fact(&record));
                let (held, before) =
                    stands.ok_or_else(|| prepare::patch::unknown_claim(state, &spelled))?;
                (record, held.claim.clone(), Some(before))
            }
            None => {
                memory::validate_write_subject_in(&state.kind_set(), thing)?;
                let home = prepare::named(state, thing.as_str())?;
                let label = format!("f{}", state.highest_claim_number(&home) + 1);
                let undated = || MemoryError::InvalidFact("a new claim says its day".into());
                let day = patch.recorded_at.ok_or_else(undated)?;
                (fresh, ClaimBody::about(label, home, "", day), None)
            }
        };
        let home = state.survivor(&claim.home).clone();
        state.writable(&home)?;
        let handle = state.handle_of(&home).unwrap_or_else(|| thing.clone());
        let address = FactAddress::new(handle.clone(), FactId(claim.label.clone()));
        if by_caller {
            let carried = before.as_ref();
            told(memory::bookkeeping::refuses_patch(&handle, &patch, carried))?;
            if carried.is_none() {
                told(prepare::refuses_a_key_of_ours(&patch))?;
            }
        }
        let mut refused = None;
        if let (Some(before), Some(sent)) = (&before, held) {
            if before.status == FactStatus::Archived {
                let say = format!(
                    "'{sent}' is archived, and an archived record is not editable: archiving is \
                     one-way. Capture what is so now as a new record"
                );
                return Err(memory::decline("NotRetractable", sent, say).into());
            }
            let held = state.record(&record).expect("the claim stands");
            let revision = held.history.len();
            let read = patch.expected_revision;
            told(memory::refuses_a_stale_revision(&address, read, revision))?;
            let first_run = held.first_run.as_ref().map(|run| run.0.as_str());
            (patch, refused) =
                memory::settled_rewrite(&address, before, patch, first_run, declared);
        }
        let source = |source: &FactAddress| {
            let spelled = source.to_string();
            located(state, &spelled).map_err(|refused| {
                // Something new is told the claims that stand, and an edit where the thing went.
                let tells = before.is_none() && refused.is("AlreadyMerged");
                let standing = tells.then(|| prepare::patch::no_such_claim(state, &spelled));
                standing.unwrap_or(refused)
            })
        };
        let edge = patch.edge.as_ref();
        let edge = edge.map(|edge| prepare::edge_named(state, edge));
        let refs = patch.refs.iter();
        let refs = refs.map(|name| prepare::named(state, name.as_str()));
        let sources = patch.stands_for.as_ref();
        let sources =
            sources.map(|sources| prepare::patch::marked(state, &address, &record, sources));
        let named = Named {
            edge: edge.transpose()?,
            refs: refs.collect::<Result<_, _>>()?,
            stands_for: sources.transpose()?,
            derived_from: patch.derived_from.as_ref().map(source).transpose()?,
        };
        let classes = memory::classes_for_write(
            &prepare::patch::held_classes(state, &record),
            &patch.fields,
            &patch.sets,
            &patch.derived,
            &patch.clear_fields,
            declared,
            true,
        );
        let classes = classes.unwrap_or_else(|other_bag| {
            refused.get_or_insert(other_bag);
            BTreeMap::new()
        });
        let fields = before.as_ref().map(|before| before.fields.clone());
        let shape = memory::apply_fact_patch(&mut claim, fields.as_ref(), &patch, named);
        let said = match before {
            Some(_) => ClaimEvent::RecordRevised {
                record: record.clone(),
                claim,
            },
            None => ClaimEvent::RecordCreated {
                record: record.clone(),
                claim,
            },
        };
        let mut laid = Laid {
            events: vec![said],
            before,
            targets: BTreeMap::new(),
            refused: refused.or(shape.err()),
            record,
            home,
            handle,
            patch,
            classes,
        };
        laid.write(state, declared, &fields.unwrap_or_default());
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
