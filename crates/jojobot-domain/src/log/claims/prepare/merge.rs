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
use super::super::{KeyId, MovedRecord, MovedWrite, ObjectId, State, emit};
use super::chart::Chart;
use super::{Declined, candidates, limits};
use crate::log::RecordId;
use crate::memory::merge::{self, MergeReads, ServedWrite, SideRefusal, SurvivorRoom};
use crate::memory::numbered::{Change, Reach};
use crate::memory::types::DeclaredType;
use crate::memory::{self, EdgeShape, EntityId, Fact, FactId, Lineage, MemoryError};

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
    let placed = if is_list {
        memory::entries::append_after(&survivor_records, &folded_records)
    } else {
        memory::document::append_after(&survivor_records, &folded_records, &plan.moves)
    }
    .map_err(|e| MemoryError::InvalidFact(format!("the folded sections cannot be placed: {e}")))?;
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
) -> Result<MergePlan, Declined> {
    let (folded, survivor) = (&request.folded, &request.survivor);
    memory::validate_write_subject(folded).map_err(Declined::Refused)?;
    memory::validate_write_subject(survivor).map_err(Declined::Refused)?;
    if folded == survivor {
        return Err(Declined::Refused(MemoryError::NothingToMerge {
            attempted: folded.to_string(),
        }));
    }
    // **Rows only**: a fold marks a stored row, and a record the build supplies
    // has none to mark.
    let stored: Vec<memory::Entity> = state
        .listing()
        .into_iter()
        .filter(|row| !is_supplied_handle(state, &row.id.0))
        .collect();
    match merge::refuses_merge_sides(folded, survivor, &stored) {
        Some(SideRefusal::Missing(side)) => {
            let supplied = is_supplied_handle(state, &side.0);
            let nearest = if supplied {
                Vec::new()
            } else {
                candidates::of(state, &side.0)
            };
            return Err(Declined::Refused(merge::missing_side(
                &side, supplied, nearest,
            )));
        }
        Some(SideRefusal::Refused(refused)) => return Err(Declined::Refused(refused)),
        None => {}
    }
    if let Some(refused) =
        memory::document::refuses_a_merge_of_a_document_and_a_thing(folded, survivor)
    {
        return Err(Declined::Refused(refused));
    }
    memory::merge_account(folded, survivor, request.reason.as_deref(), request.day)
        .map_err(Declined::Refused)?;
    let (Some(folded_object), Some(survivor_object)) = (
        state.address_object(&folded.0).cloned(),
        state.address_object(&survivor.0).cloned(),
    ) else {
        return Err(Declined::Refused(MemoryError::UnknownEntity {
            attempted: folded.to_string(),
            nearest: Vec::new(),
        }));
    };
    merge::refuses_merge_guards(
        &merge::Fold {
            caller: &request.caller,
            folded,
            survivor,
            survivor_named: survivor,
        },
        &mut StateFoldReads {
            state,
            declared,
            runs: BTreeMap::new(),
            survivor,
            folded_object: &folded_object,
            survivor_object: &survivor_object,
        },
    )
    .map_err(Declined::Refused)?;
    // **The place of the folded records is decided before the writes are placed**, and
    // refused only after the merge has been judged: a merge that breaks a rule is
    // told that rule and not the place of a section.
    let first = plan_of(state, &folded_object, &survivor_object, None);
    let placement = place_the_folded_records(state, declared, &first, folded);
    // The merge is judged over the State its event leaves, and the writes the
    // placement appends are not in that State yet.
    refuses_what_the_merge_leaves(state, declared, &first).map_err(Declined::Refused)?;
    let (placed, ticks) = placement.map_err(Declined::Refused)?;
    let mut plan = plan_of(
        state,
        &folded_object,
        &survivor_object,
        Some(&(placed.clone(), ticks.clone())),
    );
    (plan.placed, plan.ticks) = (placed, ticks);
    Ok(plan)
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
    if let Some(refused) = super::kind::refuses_a_kind_change(
        &after,
        declared,
        survivor,
        &state.fields_served(survivor, declared),
        &after.fields_served(survivor, declared),
        true,
    ) {
        return Err(refused);
    }
    let handle = |at: &ObjectId| {
        state
            .handle_of(at)
            .unwrap_or_else(|| EntityId(at.0.clone()))
    };
    let children = state.members_below(&plan.folded);
    let change = Change {
        holds: vec![(handle(survivor), after.fields(survivor, declared))],
        leaves: vec![handle(&plan.folded)],
        moved: children
            .iter()
            .map(|child| (handle(child), state.fields(child, declared)))
            .collect(),
        ..Default::default()
    };
    // **The collections above every thing the fold touches, and at or above the
    // survivor**, as they stand before it; a merge founds no collection.
    let mut reach = Reach::default();
    let mut add = |container: &ObjectId, key: &str, chain: bool| {
        let scope = super::numbering::collection_for_move(state, declared, container, key);
        if chain {
            reach.chain.insert(scope.collection.clone());
        }
        if !reach
            .scopes
            .iter()
            .any(|held| held.collection == scope.collection)
        {
            reach.scopes.push(scope);
        }
    };
    for at in [survivor, &plan.folded].into_iter().chain(&children) {
        for (container, key) in state.numbering_scopes(at) {
            add(&container, &key, false);
        }
    }
    let own = state
        .numbers_by(survivor)
        .map(|key| (survivor.clone(), key));
    for (container, key) in own.into_iter().chain(state.numbering_scopes(survivor)) {
        add(&container, &key, true);
    }
    match reach.refuses(&change) {
        Some(refusal) => Err(refusal),
        None => Ok(()),
    }
}

/// **What a fold reads to be judged, from the state.** The same answers the
/// stores give from their rows.
struct StateFoldReads<'a> {
    state: &'a State,
    declared: &'a [DeclaredType],
    runs: BTreeMap<super::super::RunId, EntityId>,
    survivor: &'a EntityId,
    folded_object: &'a ObjectId,
    survivor_object: &'a ObjectId,
}

impl StateFoldReads<'_> {
    fn chart(&self) -> Chart<'_> {
        Chart::new(self.state, self.declared, &self.runs)
    }

    /// Every claim an object serves, under the handle it answers to.
    fn claims_of(&self, object: &ObjectId) -> Vec<Fact> {
        self.state
            .document_scan(object, self.declared)
            .map(|scan| scan.facts)
            .unwrap_or_default()
    }
}

impl MergeReads for StateFoldReads<'_> {
    fn carried(&mut self) -> Result<BTreeMap<String, String>, MemoryError> {
        Ok(self.chart().held_by(self.folded_object))
    }

    fn written_keys(&mut self) -> Result<std::collections::BTreeSet<String>, MemoryError> {
        Ok(self
            .state
            .active_records(self.folded_object)
            .into_iter()
            .flat_map(|record| self.state.streams_written_by(record))
            .map(|(_, key)| key.0)
            .collect())
    }

    fn lineage(&mut self, named: Option<EntityId>) -> Result<Lineage, MemoryError> {
        Ok(self
            .chart()
            .lineage(self.survivor, self.survivor_object, named))
    }

    fn lineage_of(&mut self, subject: &EntityId) -> Result<Lineage, MemoryError> {
        Ok(self.chart().lineage(subject, self.folded_object, None))
    }

    fn chain_above_survivor(&mut self) -> Result<Vec<EntityId>, MemoryError> {
        Ok(self.chart().chain_above(self.survivor))
    }

    fn incoming(&mut self) -> Result<Vec<Fact>, MemoryError> {
        let mut claims = self.claims_of(self.folded_object);
        // **Read against the survivor**: the duplicate's claims are thoughts of the
        // survivor's only if the survivor's bot wrote them, whoever wrote them on
        // the duplicate.
        for claim in &mut claims {
            if claim
                .edge
                .as_ref()
                .is_some_and(|edge| edge.shape == EdgeShape::Connection)
                && let Some(held) = self
                    .state
                    .records_homed_on(self.folded_object)
                    .into_iter()
                    .filter_map(|record| self.state.record(record))
                    .find(|held| held.claim.label == claim.id.0)
            {
                claim.written_by_another =
                    limits::record_by_another(self.state, self.survivor_object, held, &self.runs);
            }
        }
        Ok(claims)
    }

    fn survivors_room(&mut self) -> Result<SurvivorRoom, MemoryError> {
        Ok(SurvivorRoom {
            claims: self.claims_of(self.survivor_object),
            held: self
                .state
                .fields_served(self.survivor_object, self.declared),
        })
    }
}
