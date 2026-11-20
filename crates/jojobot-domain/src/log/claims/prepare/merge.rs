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
use super::super::{ObjectId, State};
use super::chart::Chart;
use super::{Declined, candidates, limits};
use crate::memory::merge::{self, MergeReads, SideRefusal, SurvivorRoom};
use crate::memory::types::DeclaredType;
use crate::memory::{self, EdgeShape, EntityId, Fact, Lineage, MemoryError};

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

/// **What a merge was admitted as**: the two objects it folds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergePlan {
    pub folded: ObjectId,
    pub survivor: ObjectId,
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
    Ok(MergePlan {
        folded: folded_object,
        survivor: survivor_object,
    })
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
