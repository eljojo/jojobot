//! **A merge's admission, decided from the state alone.** [`prepare_merge`] reads
//! a request and the [`State`] and answers with the two objects the merge folds,
//! or the one refusal it meets. Pure: no store, no clock, and the state is not
//! changed.
//!
//! The refusals come in the one order every store keeps: the kinds of both
//! sides, a merge into itself, the sides (each must exist and not forward, the
//! survivor must not sit below the duplicate), a document against a thing, the
//! account, and the guards over what the duplicate carries.

use std::collections::BTreeMap;

use jiff::civil::Date;

use super::super::entity_write::is_supplied_handle;
use super::super::import::record_id;
use super::super::{
    ClaimBody, ClaimEvent, FieldValue, HeldRecord, KeyId, MovedRecord, MovedWrite, ObjectId, State,
    emit,
};
use super::chart::Chart;
use super::{candidates, limits};
use crate::log::RecordId;
use crate::log::claims::who::{self, Asked, Barred};
use crate::memory::merge::ServedWrite;
use crate::memory::types::DeclaredType;
use crate::memory::{
    self, ClaimAttributes, EntityId, Fact, FactId, MemoryError, Shown, WriteClass, capacity,
};

#[cfg(test)]
mod tests;

/// **One merge, as the caller asks it.** Every name is a spelling the caller
/// typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergeRequest {
    /// The duplicate, folded into the survivor.
    pub folded: EntityId,
    /// The thing that keeps standing.
    pub survivor: EntityId,
    /// Why, when the caller says.
    pub reason: Option<String>,
    /// The day the account of the merge is dated.
    pub day: Date,
    /// Who folds.
    pub caller: EntityId,
    /// **The bot each run that first wrote a claim of the duplicate belongs to**,
    /// for the claims that name a run and no bot: a thought the survivor's bot
    /// did not write takes no seat in its room. A run absent here names nobody.
    pub runs: BTreeMap<super::super::RunId, EntityId>,
}

/// **What a merge was admitted as**: the two objects it folds, the id each claim of
/// the duplicate wears on the survivor, the id the merge's own account takes, and the
/// event that says where every claim and key write went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergePlan {
    pub folded: ObjectId,
    pub survivor: ObjectId,
    /// The claims the survivor serves from the duplicate, in the order they were
    /// filed: the id each had and the id each takes.
    pub moves: Vec<(FactId, FactId)>,
    /// The id of the account the merge writes, after the last claim's.
    pub account: FactId,
    /// The claims the `ObjectsMerged` event moves, each under its new id.
    pub records: Vec<MovedRecord>,
    /// The key writes the event places among the survivor's.
    pub writes: Vec<MovedWrite>,
    /// Where each section or entry of a folded document or list goes after the
    /// survivor's last, by the id it had.
    pub placed: Vec<memory::document::Relocated>,
    /// The ticks of a folded list, each with the id its entry takes on the survivor.
    pub ticks: Vec<memory::entries::TickMoved>,
}

/// **A key write as the State holds it**, placed among another thing's writes of
/// the key by the one interleave every store uses.
#[derive(Debug, Clone)]
struct HeldWrite {
    record: RecordId,
    key: String,
    ordinal: i64,
    at: Option<jiff::Timestamp>,
    fact: String,
}

impl ServedWrite for HeldWrite {
    fn at(&self) -> (&str, i64, Option<jiff::Timestamp>, &str) {
        (&self.key, self.ordinal, self.at, &self.fact)
    }
    fn place(&mut self, ordinal: i64, _fact: Option<&str>) {
        self.ordinal = ordinal;
    }
}

/// **Where the folded sections or entries go, and which entry each tick names.**
type Placement = (
    Vec<memory::document::Relocated>,
    Vec<memory::entries::TickMoved>,
);

/// **Where each claim and each key write goes**, worked out from the State.
fn plan_of(
    state: &State,
    folded: &ObjectId,
    survivor: &ObjectId,
    placement: Option<&Placement>,
) -> MergePlan {
    let mut moving: Vec<(RecordId, FactId)> = state
        .records_homed_on(folded)
        .into_iter()
        .filter_map(|record| {
            let held = state.record(record)?;
            // **A claim an earlier merge left unmapped is homed on another object**:
            // the duplicate does not serve it, so it moves nowhere and takes no id.
            (held.claim.home == *folded).then(|| (record.clone(), FactId(held.claim.label.clone())))
        })
        .collect();
    moving.sort_by_key(|(_, label)| label.ordinal());
    let highest = state.highest_claim_number(survivor);
    let minted: Vec<(RecordId, FactId, FactId)> = moving
        .into_iter()
        .zip(highest + 1..)
        .map(|((record, was), number)| (record, was, FactId(format!("f{number}"))))
        .collect();
    let account = FactId(format!("f{}", highest + minted.len() as u64 + 1));
    let claims: std::collections::HashMap<&str, &str> = minted
        .iter()
        .map(|(_, was, now)| (was.0.as_str(), now.0.as_str()))
        .collect();
    let held = |object: &ObjectId| -> Vec<HeldWrite> {
        state
            .streams_of(object)
            .flat_map(|(key, stream)| {
                stream.iter().filter_map(|write| {
                    Some(HeldWrite {
                        record: write.record.clone(),
                        key: key.0.clone(),
                        ordinal: write.ordinal as i64,
                        at: write.written_at,
                        fact: state.record(&write.record)?.claim.label.clone(),
                    })
                })
            })
            .collect()
    };
    // **The writes the placement appends belong to the plan**: each section or entry
    // the merge places is written its new order (and the heading it continues, and
    // the entry a tick names) on the duplicate before the merge event, and each is
    // newer than every write the State holds. They are placed among the survivor's
    // writes with the rest, so the order a section is served in does not depend on
    // which write came first.
    let mut folded_writes = held(folded);
    if let Some((placed, ticks)) = placement {
        let record_of: std::collections::HashMap<&str, &RecordId> = minted
            .iter()
            .map(|(record, was, _)| (was.0.as_str(), record))
            .collect();
        let mut top: BTreeMap<String, i64> = BTreeMap::new();
        for write in &folded_writes {
            let at = top.entry(write.key.clone()).or_default();
            *at = (*at).max(write.ordinal);
        }
        let mut append = |fact: &FactId, key: &str| {
            if let Some(record) = record_of.get(fact.0.as_str()) {
                let ordinal = top.entry(key.to_string()).or_default();
                *ordinal += 1;
                folded_writes.push(HeldWrite {
                    record: (*record).clone(),
                    key: key.to_string(),
                    ordinal: *ordinal,
                    at: Some(jiff::Timestamp::MAX),
                    fact: fact.0.clone(),
                });
            }
        };
        for tick in ticks {
            append(&tick.fact, memory::entries::TICK_ENTRY);
        }
        for place in placed {
            append(&place.fact, memory::document::ORDER);
            if place.continues.is_some() {
                append(&place.fact, memory::document::CONTINUES);
            }
        }
    }
    let writes: Vec<MovedWrite> = emit::placements(folded_writes, held(survivor), &claims)
        .into_iter()
        .map(|placed| MovedWrite {
            record: placed.write.record,
            key: KeyId(placed.write.key),
            from_ordinal: placed.write.ordinal as u64,
            ordinal: placed.ordinal as u64,
        })
        .collect();
    let records = minted
        .iter()
        .map(|(record, _, now)| MovedRecord {
            record: record.clone(),
            label: now.0.clone(),
        })
        .collect();
    let pairs: Vec<(FactId, FactId)> = minted
        .iter()
        .map(|(_, was, now)| (was.clone(), now.clone()))
        .collect();
    MergePlan {
        folded: folded.clone(),
        survivor: survivor.clone(),
        moves: pairs,
        account,
        records,
        writes,
        placed: Vec::new(),
        ticks: Vec::new(),
    }
}

/// **Two documents become one**: the folded sections follow the survivor's last
/// section, and a list's ticks name their entries by the new ids. Asked after the
/// merge has been judged, so a merge that breaks a rule is told that rule and not
/// the place of a section.
fn place_the_folded_records(
    state: &State,
    declared: &[DeclaredType],
    plan: &MergePlan,
    folded_handle: &EntityId,
) -> Result<Placement, MemoryError> {
    if !memory::entries::places_its_records(folded_handle.kind()) {
        return Ok((Vec::new(), Vec::new()));
    }
    let claims_of = |object: &ObjectId| -> Vec<Fact> {
        state
            .document_scan(object, declared)
            .map(|scan| scan.facts)
            .unwrap_or_default()
    };
    let (survivor_records, folded_records) = (claims_of(&plan.survivor), claims_of(&plan.folded));
    let is_list = folded_handle.kind() == Some(memory::EntityKind::LIST);
    // An entry of a list carries nothing on, so a list hands over no map.
    let moves: &[_] = if is_list { &[] } else { &plan.moves };
    let placed = memory::document::append_after(&survivor_records, &folded_records, moves)
        .map_err(|e| {
            MemoryError::InvalidFact(format!("the folded sections cannot be placed: {e}"))
        })?;
    let ticks = if is_list {
        memory::entries::ticks_following(&folded_records, &plan.moves)
    } else {
        Vec::new()
    };
    Ok((placed, ticks))
}

/// **Decide one merge over the state.**
pub fn prepare_merge(
    state: &State,
    declared: &[DeclaredType],
    request: &MergeRequest,
) -> Result<MergePlan, MemoryError> {
    let (folded, survivor) = (&request.folded, &request.survivor);
    let kinds = state.kind_set();
    memory::validate_write_subject_in(&kinds, folded)?;
    memory::validate_write_subject_in(&kinds, survivor)?;
    let chart = Chart::new(state, declared, &request.runs);
    for side in [folded, survivor] {
        if let Some(refused) = chart.refuses_role_change(side, &request.caller, "merge it", true) {
            return Err(refused);
        }
    }
    if folded == survivor {
        let say = format!(
            "'{folded}' cannot be folded into itself: name a survivor that differs from it"
        );
        return Err(memory::decline("NothingToMerge", folded, say).into());
    }
    let folded_object = side_object(state, folded)?;
    let survivor_object = side_object(state, survivor)?;
    if state
        .members_below(&folded_object)
        .contains(&survivor_object)
    {
        let say = format!(
            "'{survivor}' sits below '{folded}', and a thing is not folded into its own \
             descendant. Fold '{survivor}' into '{folded}' instead, or first move '{survivor}' out \
             from under it with rename_entity and a parent outside '{folded}'"
        );
        return Err(memory::decline("MergeIntoDescendant", folded, say).into());
    }
    if let Some(refused) =
        memory::document::refuses_a_merge_of_a_document_and_a_thing(folded, survivor)
    {
        return Err(refused);
    }
    memory::merge_account(folded, survivor, request.reason.as_deref(), request.day)?;
    refuses_what_the_duplicate_brings(state, &chart, request, &folded_object, &survivor_object)?;
    // **The place of the folded records is decided before the writes are placed**, and
    // refused only after the merge has been judged: a merge that breaks a rule is
    // told that rule and not the place of a section.
    let first = plan_of(state, &folded_object, &survivor_object, None);
    let placement = place_the_folded_records(state, declared, &first, folded);
    // The merge is judged over the State its event leaves, and the writes the
    // placement appends are not in that State yet.
    refuses_what_the_merge_leaves(state, declared, &first)?;
    let (placed, ticks) = placement?;
    let mut plan = plan_of(
        state,
        &folded_object,
        &survivor_object,
        Some(&(placed.clone(), ticks.clone())),
    );
    (plan.placed, plan.ticks) = (placed, ticks);
    Ok(plan)
}

/// **The events a merge appends before its own event**, in the order they are
/// appended: the account of the fold, created on the survivor under the id the
/// plan gave it; each tick of a folded list, written on the entry it names; each
/// section or entry placed after the survivor's last, written its new order and
/// the heading it continues. A claim that is placed is revised as it stands, so
/// its history says the merge touched it, and each key write takes the place
/// [`plan_of`] gave it among the duplicate's writes, which is the place the
/// merge event moves.
///
/// Pure, like the rest of the decision. `moment` is the moment the account is
/// taken in.
pub fn merge_staged_events(
    state: &State,
    plan: &MergePlan,
    request: &MergeRequest,
    moment: jiff::Timestamp,
) -> Result<Vec<ClaimEvent>, MemoryError> {
    let account = memory::merge_account(
        &request.folded,
        &request.survivor,
        request.reason.as_deref(),
        request.day,
    )?;
    // The account carries no edge and no pointer to another claim or thing: it is
    // written by the engine and says what the engine did.
    let record = record_id(&plan.survivor, &plan.account.0);
    let mut events = vec![ClaimEvent::RecordCreated {
        record: record.clone(),
        claim: ClaimBody {
            label: plan.account.0.clone(),
            home: plan.survivor.clone(),
            standing: memory::standing_of(&account),
            content: account.content.clone(),
            details: account.details.clone(),
            provenance: account.provenance,
            status: account.status,
            recorded_at: account.recorded_at,
            attributes: ClaimAttributes {
                stale_after: None,
                ..account.attributes.clone()
            },
            edge: None,
            derived_from: None,
            refs: Vec::new(),
            stands_for: Vec::new(),
            receipt: None,
            app: None,
            inserted_at: Some(moment),
        },
    }];
    let record_of: std::collections::HashMap<&str, &RecordId> = plan
        .moves
        .iter()
        .zip(&plan.records)
        .map(|((was, _), moved)| (was.0.as_str(), &moved.record))
        .collect();
    // The next place of each key among the duplicate's writes, counted as
    // `plan_of` counts it.
    let mut next: BTreeMap<String, u64> = BTreeMap::new();
    let record_named = |fact: &FactId| {
        record_of.get(fact.0.as_str()).copied().ok_or_else(|| {
            MemoryError::InvalidFact(format!(
                "the merge places {} which the folded thing does not hold",
                fact.as_str()
            ))
        })
    };
    // The claim as it stands, written again: the merge touched it.
    let revise = |events: &mut Vec<ClaimEvent>, record: &RecordId| {
        let held = state.record(record).ok_or_else(|| {
            MemoryError::InvalidFact(format!("the merge places {}, no claim", record.0))
        })?;
        events.push(ClaimEvent::RecordRevised {
            record: record.clone(),
            claim: held.claim.clone(),
        });
        Ok::<(), MemoryError>(())
    };
    let mut put = |events: &mut Vec<ClaimEvent>, record: &RecordId, key: &str, value: &str| {
        let ordinal = *next
            .entry(key.to_string())
            .or_insert_with(|| state.next_ordinal(&plan.folded, &KeyId(key.to_string())));
        next.insert(key.to_string(), ordinal + 1);
        // **The bag the key is held under now**: the class of its newest write on
        // the claim, unless that write took the key off.
        let class = state
            .streams_of(&plan.folded)
            .filter(|(held_key, _)| held_key.0 == key)
            .flat_map(|(_, stream)| stream.iter())
            .filter(|write| &write.record == record)
            .last()
            .filter(|write| matches!(write.write, FieldValue::Set(_)))
            .map_or(WriteClass::Own, |write| write.class);
        events.push(ClaimEvent::FieldWritten {
            record: record.clone(),
            subject: plan.folded.clone(),
            key: KeyId(key.to_string()),
            ordinal,
            class,
            write: FieldValue::Set(value.to_string()),
            targets: Vec::new(),
        });
    };
    for tick in &plan.ticks {
        let record = record_named(&tick.fact)?;
        revise(&mut events, record)?;
        put(
            &mut events,
            record,
            memory::entries::TICK_ENTRY,
            &tick.entry,
        );
    }
    for place in &plan.placed {
        let record = record_named(&place.fact)?;
        revise(&mut events, record)?;
        put(&mut events, record, memory::document::ORDER, &place.order);
        if let Some(head) = &place.continues {
            put(&mut events, record, memory::document::CONTINUES, head);
        }
    }
    // **The account's key writes take the place after every write of the key the
    // merge leaves on the survivor**: the survivor's own, the duplicate's and the
    // writes the placement appended. An earlier merge's account moves here under the
    // places the event gives it, so the number the survivor holds now is not the
    // place to take.
    let account_fields: Vec<ClaimEvent> = account
        .fields
        .iter()
        .map(|(key, value)| {
            let key = KeyId(key.clone());
            let survivor_held = state.next_ordinal(&plan.survivor, &key) - 1;
            let folded_held = next
                .get(&key.0)
                .copied()
                .unwrap_or_else(|| state.next_ordinal(&plan.folded, &key))
                - 1;
            ClaimEvent::FieldWritten {
                record: record.clone(),
                subject: plan.survivor.clone(),
                ordinal: survivor_held + folded_held + 1,
                class: WriteClass::Own,
                targets: memory::field_link_targets(value)
                    .iter()
                    .filter_map(|target| state.resolve(target).cloned())
                    .collect(),
                write: FieldValue::Set(value.clone()),
                key,
            }
        })
        .collect();
    events.splice(1..1, account_fields);
    Ok(events)
}

/// **What the survivor serves once the merge has landed is judged as a write to it
/// is**: the done rule over the lists it holds or the fold moves under it, and the
/// numbering of the collections the fold reaches. Asked of the State the planned
/// event leaves, so the survivor serves what the duplicate held.
fn refuses_what_the_merge_leaves(
    state: &State,
    declared: &[DeclaredType],
    plan: &MergePlan,
) -> Result<(), MemoryError> {
    let mut after = state.clone();
    after.apply(&emit::merge(
        plan.folded.clone(),
        plan.survivor.clone(),
        plan.records.clone(),
        plan.writes.clone(),
        &emit::Origin::default(),
    ));
    let survivor = &plan.survivor;
    let holds = after.fields_served(survivor, declared);
    if let Some(refused) = super::kind::refuses_a_kind_change(
        &after,
        declared,
        survivor,
        &state.fields_served(survivor, declared),
        &holds,
        super::kind::Sent {
            said: &holds,
            status_reaches: true,
            overriding: None,
        },
    ) {
        return Err(refused);
    }
    let children = state.members_below(&plan.folded);
    let mut touched = vec![survivor.clone()];
    touched.extend(children.iter().cloned());
    let mut scopes = Vec::new();
    for at in [survivor, &plan.folded].into_iter().chain(&children) {
        for scope in state.numbering_scopes(at) {
            if !scopes.contains(&scope) {
                scopes.push(scope);
            }
        }
    }
    let survivor_key = state.numbers_by(survivor);
    let folded_key = state.numbers_by(&plan.folded);
    if let Some(key) = &survivor_key {
        if folded_key.as_ref() == Some(key) {
            let folded = (plan.folded.clone(), key.clone());
            if !scopes.contains(&folded) {
                scopes.push(folded);
            }
        }
        let own = (survivor.clone(), key.clone());
        if !scopes.contains(&own) {
            scopes.push(own);
        }
    }
    for scope in &scopes {
        let (container, key) = scope;
        if *container == plan.folded && survivor_key.as_ref() == Some(key) {
            let folded = super::numbering::collection(state, declared, &plan.folded, key);
            let survivor = super::numbering::collection(state, declared, survivor, key);
            if let Some(refused) =
                crate::memory::numbered::refuses_issued_by_both(&folded, &survivor)
            {
                return Err(refused);
            }
            continue;
        }
        if let Some(refused) = super::numbering::compare(
            state,
            &after,
            declared,
            scope,
            &touched,
            &Default::default(),
            crate::memory::numbered::MERGED,
        ) {
            return Err(refused);
        }
    }
    if survivor_key.is_none()
        && after.numbers_by(survivor).is_some()
        && let Some(refused) = super::numbering::own_change(state, &after, declared, survivor)
    {
        return Err(refused);
    }
    Ok(())
}

/// **The stored thing a side of a merge names**, or the refusal it earns: it must
/// exist as a row, because a fold marks one and a record the build supplies has none
/// to mark (rule 234), and it must not forward.
fn side_object(state: &State, side: &EntityId) -> Result<ObjectId, MemoryError> {
    if is_supplied_handle(state, &side.0) {
        return Err(memory::supplied_handle(side));
    }
    let Some(object) = state
        .address_object(&side.0)
        .filter(|object| state.own_handle_of(object).as_ref() == Some(side))
    else {
        return Err(MemoryError::UnknownEntity {
            attempted: side.to_string(),
            nearest: candidates::of(state, &side.0),
        });
    };
    match state.redirects.get(object) {
        Some(into) => Err(memory::forwards_to(side, state.handle_worn_by(into))),
        None => Ok(object.clone()),
    }
}

/// **A merge cannot carry a guarded key onto a thing the caller may not write it on**: it folds
/// everything the duplicate holds onto the survivor, and so would set the key through another door.
/// A request's own keys are judged on the request, whatever the survivor is, so no request that
/// holds its number is folded.
fn refuses_the_keys_it_brings(
    chart: &Chart<'_>,
    request: &MergeRequest,
    judged: &BTreeMap<String, String>,
    folded_object: &ObjectId,
    survivor_object: &ObjectId,
) -> Option<MemoryError> {
    let (folded, survivor, caller) = (&request.folded, &request.survivor, &request.caller);
    let on = |thing, home, named| Asked {
        chart,
        thing,
        home,
        named,
        creating: false,
    };
    let from = on(folded, folded_object, None);
    let onto = on(
        survivor,
        survivor_object,
        memory::named_in(survivor, judged),
    );
    let side = |key: &str| match memory::bot_request::is_request(folded) && !memory::binds(key) {
        true => &from,
        false => &onto,
    };
    let mut barred = Vec::new();
    for key in who::guarded().filter(|key| judged.contains_key(*key)) {
        match side(key).bars(key, caller) {
            // A merge that would invert the chart is the chart's own refusal.
            Some(Barred::Cycle(manager)) => {
                return Some(memory::chart_cycle(survivor, &manager, true));
            }
            Some(Barred::NotYours { key, who, say }) => barred.push((key, who, say)),
            None => {}
        }
    }
    let (first, allowed, who) = barred.first()?;
    let keys: Vec<_> = barred.iter().map(|(key, ..)| *key).collect();
    // **The route of taking the keys off the duplicate is named only when it
    // opens**: the clear meets the same licence, asked of the duplicate.
    let clear_opens = keys.iter().all(|key| from.bars(key, caller).is_none());
    let keys = keys.join(", ");
    let ask = match allowed.is_empty() {
        true if *first == memory::REPORTS_TO => ". Then merge again",
        true => "",
        false => ". Ask one who may to make this merge",
    };
    let mut say = format!(
        "'{folded}' carries {keys}, and merging it into '{survivor}' would write that there: \
         {who}{ask}"
    );
    if side(first).thing == folded {
        say = format!(
            "'{folded}' is a bot request and carries {keys}, which no bot may move onto \
             '{survivor}': its target_bot is fixed, jojobot writes its generation and the bound app \
             its status. Leave '{folded}' where it is, or make a new request for the bot"
        );
    } else if clear_opens {
        // Archived and not cleared: the merge judges every key a claim wrote, and a clear is a
        // write.
        say += &format!(
            ". Or archive the claim that sets {keys} on '{folded}' first: update_fact it with \
             status archived, then merge again"
        );
    }
    let refused = memory::decline("MergeCarriesGuardedKeys", folded, say);
    let allowed = allowed.iter().map(ToString::to_string).collect();
    Some(
        refused
            .showing("who_may", memory::Shown::Words(allowed))
            .into(),
    )
}

/// **The guards over what the duplicate carries, in their one order, each asked only
/// after the one before it let the merge through.** Its keys are weighed against the
/// caller; then the survivor must not sit above the duplicate in the chart; then its
/// thoughts must fit the survivor's room, and its records the survivor's ceiling.
fn refuses_what_the_duplicate_brings(
    state: &State,
    chart: &Chart<'_>,
    request: &MergeRequest,
    folded_object: &ObjectId,
    survivor_object: &ObjectId,
) -> Result<(), MemoryError> {
    let (folded, survivor) = (&request.folded, &request.survivor);
    let carried = chart.held_by(folded_object);
    // **The guards judge the keys the duplicate wrote**, so a key it set and
    // cleared stands beside the keys it holds: the merge interleaves the whole
    // history, and the last write of the key on the survivor may be the duplicate's
    // clear. The placeholder is no handle and is not blank, so it names no manager
    // and still counts as held.
    let mut judged = carried.clone();
    for record in state.active_records(folded_object) {
        for (_, key) in state.streams_written_by(record) {
            judged.entry(key.0).or_insert_with(|| "-".to_string());
        }
    }
    if let Some(refused) =
        refuses_the_keys_it_brings(chart, request, &judged, folded_object, survivor_object)
    {
        return Err(refused);
    }
    let above = chart.chain_above(survivor);
    if let Some(refused) = memory::refuses_merge_below_the_duplicate(survivor, folded, &above) {
        return Err(refused);
    }
    // **A claim an earlier merge left unmapped is homed on another object**: neither
    // side serves it, so it is not counted.
    let live = |object: &ObjectId| {
        let mut live = state.live_records(object);
        live.retain(|held| {
            state
                .record(&held.record)
                .is_some_and(|record| record.claim.home == *object)
        });
        live
    };
    let incoming = live(folded_object);
    if incoming.is_empty() {
        return Ok(());
    }
    let held = state.fields_served(survivor_object, chart.declared);
    let standing = live(survivor_object);
    let facts = |records: &[HeldRecord]| -> Vec<Fact> {
        records
            .iter()
            .filter_map(|held| state.shown(&held.record))
            .collect()
    };
    // **Read against the survivor**: the duplicate's claims are thoughts of the
    // survivor's only if the survivor's bot wrote them, whoever wrote them on the
    // duplicate.
    let arriving = limits::thoughts(state, survivor_object, &incoming, &request.runs);
    let (capacity, cap) = (
        limits::whole(&held, memory::THOUGHT_CAPACITY),
        limits::whole(&held, memory::THOUGHT_BODY_CAP),
    );
    for thought in &arriving {
        let details = state
            .record(&thought.record)
            .and_then(|record| record.claim.details.as_deref());
        if let Some((len, cap)) = memory::over_its_cap(&thought.content, details, cap, capacity) {
            let (thought, deliberate) = (
                format!("{folded}#{}", thought.label),
                memory::CAP_IS_DELIBERATE,
            );
            let say = format!(
                "'{survivor}' would hold the thought {thought}, {len} characters long and over its \
                 cap of {cap}. Move the substance of {thought} onto the thing it points at with \
                 capture, archive {thought} with update_fact (status: archived, details saying \
                 where the substance went), and capture a pointer at or under {cap} characters \
                 with {thought} as its derived_from. Then merge again. {deliberate}"
            );
            return Err(memory::decline("MergeThoughtTooLong", survivor, say).into());
        }
    }
    // The request names the runs of the duplicate's claims only.
    let room = limits::thoughts(state, survivor_object, &standing, &BTreeMap::new());
    if let Some(capacity) = capacity
        && !arriving.is_empty()
        && room.len() + arriving.len() > capacity
    {
        let (live, incoming) = (room.len(), arriving.len());
        let archive = live + incoming - capacity;
        let way = memory::make_room(survivor, capacity, archive);
        let say = format!(
            "'{survivor}'s room holds {live} of {capacity}, and this merge brings {incoming} more \
             thoughts. {way}"
        );
        let mut refused = memory::decline("MergeOverfillsRoom", survivor, say)
            .showing("room", Shown::Claims(facts(&room)))
            .showing("incoming", Shown::Count(incoming));
        if capacity > 0 {
            refused = refused.showing("archive_needed", Shown::Count(archive));
        }
        return Err(refused.into());
    }
    // **Against the ceiling the merged thing will hold**: it folds to the
    // survivor's number or the duplicate's, so the lower of the two counts.
    let kind = survivor.kind();
    let held = capacity::held_after_a_merge(kind, &held, &carried);
    match capacity::ceiling_of(kind, &held) {
        Some(ceiling)
            if capacity::fits(ceiling.limit, standing.len(), incoming.len(), false)
                == capacity::Fits::No =>
        {
            let (held, adding) = (facts(&standing), incoming.len());
            Err(capacity::past_its_ceiling(survivor, ceiling, held, adding, true).into())
        }
        _ => Ok(()),
    }
}
