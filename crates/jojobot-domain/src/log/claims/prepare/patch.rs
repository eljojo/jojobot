//! **An edit of one claim, decided from the state alone.** [`prepare_patch`] reads
//! a [`PatchRequest`] and the [`State`] and answers with the events the edit
//! writes or the one refusal it meets. Pure, like [`prepare`](super::prepare).
//!
//! **The order of refusal is the order the edit has always met them in**, so a
//! request with two faults is told the first, and a caller that fixes it meets the
//! second:
//!
//! 1. the patch's own words: a find and replace nobody applied, the edge's
//!    spelling and what the edge and the fields point at;
//! 2. the claim: an address that names nothing, a claim already archived, a
//!    revision it moved past, the lease a role's claim moves;
//! 3. the marks and the source the edit names;
//! 4. whose words these are, then the shape the patch makes of the claim;
//! 5. the result held to the thing's kind and numbering, then who may write the
//!    keys it changes, then the thought's cap and the room.

use std::collections::BTreeMap;

use super::{Admitted, Door, Refusal, candidates, chart, field_links, kind, limits};
use crate::log::claims::job::{SizeMeasure, SizeOf};
use crate::log::claims::{ClaimBody, ClaimEvent, FieldValue, KeyId, ObjectId, RecordId, State};
use crate::memory::{
    self, Fact, FactAddress, FactPatch, FactStatus, MemoryError, WriteClass, types::DeclaredType,
};

/// **One edit, as the caller asks it.** The address is the spelling the caller
/// typed: [`prepare_patch`] resolves it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PatchRequest {
    pub address: String,
    pub patch: FactPatch,
    pub door: Door,
    /// **The writer's current day**: a relative day in a type's rule is read against
    /// it when the patch names no `must_day`.
    pub today: jiff::civil::Date,
    /// **This edit is the archive a retraction makes.** A retraction takes a claim
    /// back and writes nothing new, so the thing's kind, the rule of a type and the
    /// thing's numbering do not judge it.
    pub retraction: bool,
}

/// **The day a type's rule is judged on**: the caller's, else the writer's own.
pub(super) fn judged_on(request: &PatchRequest) -> jiff::civil::Date {
    request.patch.must_day.unwrap_or(request.today)
}

/// The claim an address names, or the refusal of an address that names none.
pub(super) fn located(state: &State, address: &str) -> Result<RecordId, Refusal> {
    state
        .claim_at_before_merges(address)
        .or_else(|| state.claim_at(address))
        .map(|located| located.record)
        .ok_or_else(|| match address.rsplit_once('#') {
            // A thing folded into another has its claims served by the survivor: an
            // address that names none there says where the thing went.
            Some((home, _)) if state.already_merged(home).is_some() => {
                Refusal::Invalid(state.already_merged(home).expect("checked just above"))
            }
            Some((home, _)) if state.resolve(home).is_some() => {
                Refusal::UnknownSourceClaim(address.to_string())
            }
            _ => Refusal::UnknownSourceHome(address.to_string()),
        })
}

/// **The claim `address` names, when it is held**, for a mark or a source.
fn named_claim(state: &State, address: &FactAddress) -> Result<RecordId, Refusal> {
    located(state, &address.to_string())
}

/// The thing's fold served as a reader sees it: every handle written as the id of
/// the thing it names is the handle that thing answers to now, and a manager or an
/// operator filed as a bare id is too.
fn served(state: &State, fold: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    let composed: BTreeMap<String, String> = fold
        .iter()
        .map(|(key, value)| {
            let value = state.serve_handles(value).unwrap_or_else(|| value.clone());
            (key.clone(), value)
        })
        .collect();
    memory::with_manager_served(&composed, |stored| {
        state
            .handle(&ObjectId(stored.to_string()))
            .unwrap_or_else(|| stored.clone())
    })
}

/// **The bag each key of a claim is held under now**: the class of the key's
/// newest write on the claim, for a key whose newest write did not take it off.
fn held_classes(state: &State, record: &RecordId) -> BTreeMap<String, WriteClass> {
    let mut held = BTreeMap::new();
    for (object, key) in state.streams_written_by(record) {
        let Some(write) = state
            .streams
            .get(&(object, key.clone()))
            .and_then(|stream| stream.iter().rev().find(|write| &write.record == record))
        else {
            continue;
        };
        if matches!(write.write, FieldValue::Set(_)) {
            held.insert(key.0.clone(), write.class);
        }
    }
    held
}

/// **A claim decided after an edit of another, as one act.** The claim is judged
/// against the State the edit leaves, as it was when the two were separate calls:
/// a thought archived by the edit frees its seat for the claim, and one the edit
/// makes takes a seat the claim then finds held.
pub fn prepare_after_edit(
    state: &State,
    declared: &[DeclaredType],
    edit: &[ClaimEvent],
    by: &crate::actor::Actor,
    run: Option<crate::log::claims::RunId>,
    at: jiff::Timestamp,
    capture: &super::CaptureRequest,
) -> Result<Admitted, Refusal> {
    let mut left = state.clone();
    for payload in edit {
        let mut event = crate::log::claims::import::live(payload.clone(), at, None);
        event.actor = Some(by.clone());
        event.run = run.clone();
        left.apply(&event);
    }
    super::prepare(&left, declared, capture)
}

/// Decide one edit over the state. `declared` is what the types declare: the
/// state does not hold it.
pub fn prepare_patch(
    state: &State,
    declared: &[DeclaredType],
    request: &PatchRequest,
) -> Result<Admitted, Refusal> {
    prepare_patch_by(state, declared, request, None, memory::must::judge)
        .map(|(admitted, _)| admitted)
}

/// **The edit and what the rules of the types found besides a refusal**: the types
/// whose rule could not be read, and the claims a written reason lifted (rule 545).
/// The writer reports both, so the override outlives the answer. `size` is the
/// job's measure, which holds the edited claim to the room one answer has for it.
pub fn prepare_patch_judged(
    state: &State,
    declared: &[DeclaredType],
    request: &PatchRequest,
    size: Option<&SizeMeasure>,
) -> Result<(Admitted, memory::must::MustVerdict), Refusal> {
    prepare_patch_by(state, declared, request, size, memory::must::judge)
}

/// The edit decided with `judge` as the judge of a type's rule: [`memory::must::judge`],
/// or the rule itself while that is switched off, which a case calls to pin what the
/// verdict carries.
pub(super) fn prepare_patch_by(
    state: &State,
    declared: &[DeclaredType],
    request: &PatchRequest,
    size: Option<&SizeMeasure>,
    judge: impl Fn(
        &[DeclaredType],
        &str,
        Option<&BTreeMap<String, String>>,
        &BTreeMap<String, String>,
        &[String],
        Option<&memory::must::Override>,
        jiff::civil::Date,
    ) -> Result<memory::must::MustVerdict, MemoryError>,
) -> Result<(Admitted, memory::must::MustVerdict), Refusal> {
    let mut verdict = memory::must::MustVerdict::default();
    let patch = &request.patch;
    if !matches!(&request.door.actor, crate::actor::Actor::System(_))
        && let Some((home, _)) = request.address.rsplit_once('#')
    {
        let spelling = memory::EntityId(home.to_string());
        let subject = state
            .resolved_entity(&spelling)
            .map(|entity| entity.id)
            .unwrap_or(spelling);
        let carried = if patch.status == Some(FactStatus::Archived) {
            located(state, &request.address)
                .ok()
                .and_then(|record| state.fact(&record))
        } else {
            None
        };
        if let Some(refused) = memory::bookkeeping::refuses_patch(&subject, patch, carried.as_ref())
        {
            return Err(Refusal::Invalid(refused));
        }
    }
    if let Some(refused) = memory::refuses_an_unapplied_text_edit(patch) {
        return Err(Refusal::Invalid(refused));
    }
    // What the edit points at is judged before the claim is looked up, as a new
    // claim's pointers are.
    let edge = match &patch.edge {
        Some(edge) => {
            memory::validate_edge_in(&state.kind_set(), edge).map_err(Refusal::Invalid)?;
            // The object may be named by a number held under a collection.
            let object = state
                .resolved_entity(&edge.object)
                .and_then(|found| state.resolve(found.id.as_str()))
                .or_else(|| state.resolve(edge.object.as_str()))
                .ok_or_else(|| {
                    Refusal::UnknownEdgeObject(
                        edge.object.to_string(),
                        candidates::of(state, edge.object.as_str()),
                    )
                })?;
            if let Some(handle) = state.handle_of(object) {
                memory::validate_resolved_edge(
                    &memory::Edge {
                        shape: edge.shape,
                        object: handle.clone(),
                    },
                    &handle,
                )
                .map_err(Refusal::Invalid)?;
            }
            Some((edge.shape.to_string(), object.clone()))
        }
        None => None,
    };
    let (reference_keys, targets) = field_links(state, declared, &patch.fields)?;

    let record_id = located(state, &request.address)?;
    let held = state
        .record(&record_id)
        .ok_or_else(|| Refusal::UnknownSourceClaim(request.address.clone()))?;
    let home = state.survivor(&held.claim.home).clone();
    if let Some(refused) = super::refuses_a_merge_loop(state, &home) {
        return Err(refused);
    }
    let handle = state
        .handle_of(&home)
        .ok_or_else(|| Refusal::UnknownSourceHome(request.address.clone()))?;
    if memory::bot_request::is_request(&handle)
        && let Some(caller) = request.door.actor.bot()
    {
        let generation = memory::bot_request::GENERATION;
        if !patch.derived.iter().any(|key| key.trim() == generation) {
            let sent = patch
                .fields
                .iter()
                .find(|(key, _)| key.trim() == generation)
                .map(|(_, value)| value.clone())
                .or_else(|| {
                    patch
                        .clear_fields
                        .iter()
                        .any(|key| key.trim() == generation)
                        .then(String::new)
                });
            if let Some(sent) = sent {
                let own = [(generation.to_string(), sent)].into();
                if let Some(refused) = memory::refuses_unlicensed_write(&handle, caller, &own, None)
                {
                    return Err(Refusal::Invalid(refused));
                }
            }
        }
    }
    let mut fact = state
        .fact(&record_id)
        .ok_or_else(|| Refusal::UnknownSourceClaim(request.address.clone()))?;
    let address = FactAddress::new(handle.clone(), fact.id.clone());
    // An archived claim is out of reach of an ordinary edit: archiving is one-way.
    if fact.status == FactStatus::Archived {
        return Err(Refusal::Invalid(MemoryError::NotRetractable {
            attempted: request.address.clone(),
            why: "it is archived, and an archived record is not editable — archiving is \
                  one-way. Capture what is so now as a new record"
                .to_string(),
        }));
    }
    if let Some(refused) =
        memory::refuses_a_stale_revision(&address, patch.expected_revision, held.history.len())
    {
        return Err(Refusal::Invalid(refused));
    }
    let writes = state.key_writes(&home);
    if !patch.must_back.is_empty()
        && let Some(refused) = memory::refuses_a_displaced_backing(
            &address,
            patch.expected_revision,
            &patch.must_back,
            &memory::folded_backing(&writes, declared),
        )
    {
        return Err(Refusal::Invalid(refused));
    }
    // A role's claim, renewed or re-claimed by patch, is judged against the lease
    // the role holds now.
    if let Some(role) = memory::role_named_by(&handle) {
        let lease = crate::session::role_state(Some(&state.fields(&home, declared)));
        if let Some(refused) =
            memory::refuses_role_write(&role, patch.role_move.as_ref(), &patch.fields, &lease)
        {
            return Err(Refusal::Invalid(refused));
        }
    }
    let carried = fact.fields.clone();

    // Every claim a mark names faces the existence rule a source does, and no
    // claim may stand for itself or for a claim that is a shape already.
    let mut stands_for: Option<Vec<RecordId>> = None;
    if let Some(named) = &patch.stands_for {
        let holders: Vec<FactAddress> = state
            .all_records()
            .filter(|(_, other)| {
                other.claim.status == FactStatus::Active
                    && other.claim.stands_for.contains(&record_id)
            })
            .filter_map(|(id, _)| state.fact(id).map(|fact| fact.address()))
            .collect();
        if let Some(refused) = memory::refuses_marking_a_source(&address, &holders) {
            return Err(Refusal::Invalid(refused));
        }
        let mut marked = Vec::new();
        for target in named {
            let id = named_claim(state, target)?;
            if id == record_id {
                return Err(Refusal::Invalid(MemoryError::InvalidFact(format!(
                    "a record cannot be marked as standing for itself: {target} is its own \
                     address"
                ))));
            }
            if state
                .record(&id)
                .is_some_and(|other| !other.claim.stands_for.is_empty())
            {
                return Err(Refusal::Invalid(MemoryError::InvalidFact(format!(
                    "{target} already stands for its own sources, so it cannot be folded into \
                     another mark: a shape may only name sources that are not themselves shapes"
                ))));
            }
            marked.push(id);
        }
        stands_for = Some(marked);
    }
    // A source named by an edit faces the rule a source named at capture faces.
    // Archive is a visibility switch, not a validity gate.
    let derived_from = match &patch.derived_from {
        Some(source) => Some(named_claim(state, source)?),
        None => None,
    };

    // Whose words these are, asked of the claim's FIRST write.
    let first_session = held.first_run.as_ref().map(|run| run.0.as_str());
    let caller = request.door.actor.bot();
    let patch =
        match memory::settle_rewrite(&address, &fact, patch.clone(), first_session, declared) {
            Ok(settled) => settled,
            // A ceiling key answers first: the refusal of a rewrite of testimony names
            // a route that, for a key this caller may not write, meets the key's own
            // refusal at its end.
            Err(refusal @ MemoryError::TestimonyRewritten { .. }) => {
                let before = served(state, &state.fields(&home, declared));
                let after = memory::fold_after_field_edits(&before, patch);
                let refused = caller.and_then(|caller| {
                    let lineage =
                        memory::chart_wanted_by_change(&handle, &before, &after).map(|named| {
                            chart::Chart::new(state, declared, &request.door.runs)
                                .lineage(&handle, &home, named)
                        });
                    memory::refuses_unlicensed_change(
                        &handle,
                        caller,
                        &before,
                        &after,
                        lineage.as_ref(),
                    )
                });
                return Err(Refusal::Invalid(refused.unwrap_or(refusal)));
            }
            Err(other) => return Err(Refusal::Invalid(other)),
        };
    let classes = memory::classes_for_write(
        &held_classes(state, &record_id),
        &patch.fields,
        &patch.sets,
        &patch.derived,
        &patch.clear_fields,
        declared,
        // A new own field stays on its claim, as the store's default decides.
        true,
    )
    .map_err(Refusal::Invalid)?;
    let fields_before = fact.fields.clone();
    let size_before = size.and_then(|size| size(state, SizeOf::Held(&fact)));
    memory::apply_fact_patch(&mut fact, &patch).map_err(Refusal::Invalid)?;
    // **An edit may not grow a claim past what one answer can carry**, and an edit
    // that does not grow a claim already over lands, so the claim stays repairable.
    if let Some(after) = size.and_then(|size| size(state, SizeOf::Held(&fact)))
        && after.size > after.room
        && size_before.is_none_or(|before| after.size > before.size)
    {
        return Err(Refusal::Invalid(limits::too_big(
            handle.to_string(),
            &after,
        )));
    }
    if let Some(refused) = limits::refuses_an_edited_star(state, declared, &home, &record_id, &fact)
    {
        return Err(refused);
    }

    // The thing's fields as they will stand, against the thing's fields as they
    // stand now: a write may not drop a thing below its kind.
    let before_fold = memory::folded_fields(&writes, declared);
    let after_fold = memory::stood_after(&writes, &fact, &patch, &carried, &classes, declared);
    if !request.retraction
        && let Some(refused) = kind::refuses_a_kind_change(
            state,
            declared,
            &home,
            &served(state, &before_fold),
            &served(state, &after_fold),
            classes
                .get(memory::kinds::STATUS)
                .is_some_and(|class| memory::reaches_the_thing(*class)),
            patch.must_override.as_ref(),
        )
    {
        return Err(Refusal::BreaksKind(refused));
    }
    if fact.app_stamp.is_none() && !request.retraction {
        let named: Vec<String> = patch
            .fields
            .keys()
            .chain(patch.clear_fields.iter())
            .cloned()
            .collect();
        verdict = judge(
            declared,
            &address.to_string(),
            Some(&fields_before),
            &fact.fields,
            &named,
            patch.must_override.as_ref(),
            judged_on(request),
        )
        .map_err(Refusal::Invalid)?;
    }
    if !request.retraction
        && let Some(refused) =
            super::numbering::refuses_an_edit(state, declared, &home, &after_fold, &patch)
    {
        return Err(refused);
    }
    // Who may write the keys the edit changes, judged on the fold either side.
    if patch.status == Some(FactStatus::Archived)
        && let Some(refused) =
            memory::bot_request::refuses_withdrawing_the_generation(&handle, &fields_before)
    {
        return Err(Refusal::Invalid(refused));
    }
    if let Some(caller) = caller {
        let before = served(state, &before_fold);
        let after = served(state, &after_fold);
        let lineage = memory::chart_wanted_by_change(&handle, &before, &after).map(|named| {
            chart::Chart::new(state, declared, &request.door.runs).lineage(&handle, &home, named)
        });
        if let Some(refused) =
            memory::refuses_unlicensed_change(&handle, caller, &before, &after, lineage.as_ref())
        {
            return Err(Refusal::Unlicensed(refused));
        }
    }
    // A claim another bot first wrote is no thought of this thing's, however the
    // edit leaves it.
    let another = limits::record_by_another(state, &home, held, &request.door.runs);
    let was_thought = held
        .claim
        .edge
        .as_ref()
        .is_some_and(|(shape, _)| shape == memory::EdgeShape::Connection.as_token())
        && !another;
    let becomes_thought = fact.status == FactStatus::Active
        && memory::authorship::is_thought_of(fact.edge.as_ref(), another);
    // The body cap runs on a change of the words, or on newly becoming a thought,
    // never on an edit that leaves an existing thought's words as they were.
    let capacity = whole(&after_fold, memory::THOUGHT_CAPACITY);
    if becomes_thought
        && (patch.content.is_some() || patch.details.is_some() || !was_thought)
        && let Some(refused) = memory::refuses_thought_over_cap(
            &handle,
            &fact.content,
            fact.details.as_deref(),
            whole(&after_fold, memory::THOUGHT_BODY_CAP),
            capacity,
        )
    {
        return Err(Refusal::Invalid(refused));
    }
    // The room only grows when a record newly joins it, or comes back into it
    // from having gone quiet.
    let was_quiet =
        was_thought && memory::is_quiet(state.last_touched(&record_id), patch.aged_before);
    if becomes_thought
        && (!was_thought || was_quiet)
        && let Some(capacity) = capacity
        && let Some(refused) = limits::room_is_full(
            state,
            &home,
            &request.door,
            patch.aged_before,
            capacity,
            &record_id,
        )
    {
        return Err(refused);
    }

    let claim = revised(&held.claim, &fact, edge, derived_from, stands_for);
    let mut events = vec![ClaimEvent::RecordRevised {
        record: record_id.clone(),
        claim,
    }];
    for (key, value) in memory::writes_of(&patch, &carried) {
        let key = KeyId(key);
        let reference = reference_keys.contains(key.0.as_str());
        events.push(ClaimEvent::FieldWritten {
            record: record_id.clone(),
            subject: home.clone(),
            ordinal: state.next_ordinal(&home, &key),
            class: classes.get(&key.0).copied().unwrap_or(WriteClass::Own),
            write: match &value {
                Some(value) => FieldValue::Set(super::marked_value(state, value, reference)),
                None => FieldValue::Clear,
            },
            targets: targets.get(&key.0).cloned().unwrap_or_default(),
            key,
        });
    }
    Ok((events, verdict))
}

fn whole(fold: &BTreeMap<String, String>, key: &str) -> Option<usize> {
    fold.get(key).and_then(|value| value.trim().parse().ok())
}

/// **The claim as the edit leaves it**, over the claim the state holds: the
/// fields the patch changes, and the pointers it names, resolved.
fn revised(
    before: &ClaimBody,
    after: &Fact,
    edge: Option<(String, ObjectId)>,
    derived_from: Option<RecordId>,
    stands_for: Option<Vec<RecordId>>,
) -> ClaimBody {
    ClaimBody {
        content: after.content.clone(),
        details: after.details.clone(),
        provenance: after.provenance,
        standing: after.standing,
        status: after.status,
        recorded_at: after.recorded_at,
        happened_at: after.happened_at,
        happened_through: after.happened_through,
        stale_after: after.stale_after,
        receipt: after.receipt.clone(),
        edge: match (&after.edge, edge) {
            (None, _) => None,
            (Some(_), Some(named)) => Some(named),
            (Some(_), None) => before.edge.clone(),
        },
        derived_from: match (&after.derived_from, derived_from) {
            (None, _) => None,
            (Some(_), Some(named)) => Some(named),
            (Some(_), None) => before.derived_from.clone(),
        },
        stands_for: match (after.stands_for.is_empty(), stands_for) {
            (true, _) => Vec::new(),
            (false, Some(named)) => named,
            (false, None) => before.stands_for.clone(),
        },
        ..before.clone()
    }
}
