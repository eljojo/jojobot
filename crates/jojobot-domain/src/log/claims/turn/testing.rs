//! **One claim's write decided over a State**, as the cases of a single rule ask for it: the door,
//! the declared types and the measure are theirs to choose.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use super::super::ClaimSize;
use super::super::job::SizeMeasure;
use super::*;
use crate::app::AppStamp;
use crate::memory::guard::EntityMatch;
use crate::memory::receipt::Receipt;
use crate::memory::{ClaimAttributes, Edge, EdgeShape, FactId, Provenance, Standing, done_gate};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    Verb,
    Engine,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Measures {
    pub claim: Option<ClaimSize>,
}

/// Who writes, in which run, and what was measured.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Door {
    pub actor: Actor,
    pub measures: Measures,
    pub runs: BTreeMap<RunId, EntityId>,
    pub run: Option<RunId>,
    pub aged_before: Option<Timestamp>,
    pub creating: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Draft {
    pub content: String,
    pub details: Option<String>,
    pub provenance: Provenance,
    pub standing: Standing,
    pub status: FactStatus,
    pub recorded_at: Date,
    pub attributes: ClaimAttributes,
    pub receipt: Option<Receipt>,
    pub app: Option<AppStamp>,
    pub moment: Option<Timestamp>,
}

/// A new claim, as a case sends it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureRequest {
    pub record: RecordId,
    pub route: Route,
    pub door: Door,
    pub subject: String,
    pub draft: Draft,
    pub edge: Option<(EdgeShape, String)>,
    pub refs: Vec<String>,
    pub fields: Fields,
    pub sets: BTreeSet<String>,
    pub derived: BTreeSet<String>,
    pub verb_labels: BTreeSet<String>,
    pub derived_from: Option<String>,
    pub borrow: bool,
    pub drop: Option<(String, String)>,
    pub needs_override: Option<done_gate::Override>,
}

impl CaptureRequest {
    pub fn of_fact(fact: &NewFact, record: RecordId, route: Route, door: Door) -> Self {
        Self {
            record,
            route,
            door,
            subject: fact.subject.0.clone(),
            draft: Draft {
                content: fact.content.clone(),
                details: fact.details.clone(),
                provenance: fact.provenance,
                standing: fact
                    .standing
                    .unwrap_or_else(|| Standing::default_for(fact.provenance)),
                status: fact.status,
                recorded_at: fact.recorded_at,
                attributes: fact.attributes.clone(),
                receipt: fact.receipt.clone(),
                app: fact.app_stamp.clone(),
                moment: None,
            },
            edge: fact
                .edge
                .as_ref()
                .map(|edge| (edge.shape, edge.object.0.clone())),
            refs: fact.refs.iter().map(|object| object.0.clone()).collect(),
            fields: fact.fields.clone(),
            sets: fact.sets.clone(),
            derived: fact.derived.clone(),
            verb_labels: fact.verb_labels.clone(),
            derived_from: fact.derived_from.as_ref().map(ToString::to_string),
            borrow: fact.borrow,
            drop: (fact.drop.as_ref().map(ToString::to_string)).zip(fact.drop_because.clone()),
            needs_override: fact.needs_override.clone(),
        }
    }
}

/// An edit, as a case sends it.
pub struct PatchRequest {
    pub address: String,
    pub patch: FactPatch,
    pub door: Door,
    pub retraction: bool,
}

/// The handle a case means by a bare word.
pub fn handled(name: &str) -> String {
    match name.contains(':') {
        true => name.to_string(),
        false => format!("thing:{name}"),
    }
}

pub fn unknown(name: String, candidates: Vec<EntityMatch>) -> MemoryError {
    MemoryError::Blocked {
        attempted: EntityId(handled(&name)),
        candidates,
    }
}

fn at(address: &str) -> FactAddress {
    let (home, label) = address.rsplit_once('#').expect("an address");
    FactAddress::new(EntityId(handled(home)), FactId(label.into()))
}

/// `state` with `edit` on it.
fn with(
    state: &State,
    edit: &[ClaimEvent],
    by: &Actor,
    run: &Option<RunId>,
    at: Timestamp,
) -> State {
    let mut now = state.clone();
    for payload in edit {
        now.apply(&Event {
            actor: Some(by.clone()),
            run: run.clone(),
            ..live(payload.clone(), at, None)
        });
    }
    now
}

fn decided(
    state: &State,
    declared: &[DeclaredType],
    laid: Laid,
    door: &Door,
    size: Option<Arc<SizeMeasure>>,
    engine: bool,
) -> Result<Vec<ClaimEvent>, MemoryError> {
    let now = with(
        state,
        &laid.events,
        &door.actor,
        &door.run,
        Timestamp::UNIX_EPOCH,
    );
    let fits: Arc<SizeMeasure> = Arc::new(|_, _, _| {
        Some(ClaimSize {
            size: 0,
            room: usize::MAX,
            row: None,
        })
    });
    let given_up = Rules {
        was: state,
        now: &now,
        declared,
        runs: &door.runs,
        by: &door.actor,
        laid: &laid,
        size: size.unwrap_or(fits).as_ref(),
        engine,
        creating: door.creating,
    }
    .hold()?;
    let day = now
        .fact(&laid.record)
        .expect("the claim stands")
        .recorded_at;
    let numbered = state.generation_events(&laid.events, declared, day, job::fresh_record);
    Ok([given_up.into_iter().collect(), laid.events, numbered].concat())
}

pub fn prepare(
    state: &State,
    declared: &[DeclaredType],
    request: &CaptureRequest,
) -> Result<Vec<ClaimEvent>, MemoryError> {
    let (sent, draft) = (request.clone(), request.draft.clone());
    let (drop, drop_because) = sent.drop.map(|(victim, why)| (at(&victim), why)).unzip();
    let fact = NewFact {
        details: draft.details,
        provenance: draft.provenance,
        standing: Some(draft.standing),
        status: draft.status,
        attributes: draft.attributes,
        receipt: draft.receipt,
        app_stamp: draft.app,
        edge: sent.edge.map(|(shape, object)| Edge {
            shape,
            object: EntityId(handled(&object)),
        }),
        refs: sent
            .refs
            .iter()
            .map(|name| EntityId(handled(name)))
            .collect(),
        fields: sent.fields,
        sets: sent.sets,
        derived: sent.derived,
        verb_labels: sent.verb_labels,
        derived_from: sent.derived_from.map(|source| at(&source)),
        borrow: sent.borrow,
        drop,
        drop_because,
        needs_override: sent.needs_override,
        aged_before: sent.door.aged_before,
        ..NewFact::about(
            EntityId(handled(&sent.subject)),
            draft.content,
            draft.recorded_at,
        )
    };
    let by_caller = sent.route == Route::Verb;
    memory::validate_new_fact_in(&state.kind_set(), &fact)?;
    let mut laid = Laid::new(state, declared, sent.record, fact, by_caller)?;
    if let Some(ClaimEvent::RecordCreated { claim, .. }) = laid.events.first_mut() {
        claim.inserted_at = draft.moment;
    }
    let size = sent.door.measures.claim.clone();
    let size: Arc<SizeMeasure> = Arc::new(move |_, _, _| size.clone());
    decided(state, declared, laid, &request.door, Some(size), false)
}

pub fn prepare_patch(
    state: &State,
    declared: &[DeclaredType],
    request: &PatchRequest,
) -> Result<Vec<ClaimEvent>, MemoryError> {
    prepare_patch_sized(state, declared, request, None)
}

pub fn prepare_patch_sized(
    state: &State,
    declared: &[DeclaredType],
    request: &PatchRequest,
    size: Option<Arc<SizeMeasure>>,
) -> Result<Vec<ClaimEvent>, MemoryError> {
    let door = &request.door;
    let mut patch = request.patch.clone();
    patch.aged_before = patch.aged_before.or(door.aged_before);
    let by_caller = !matches!(door.actor, Actor::System(_));
    let (home, label) = request.address.rsplit_once('#').expect("an address");
    let address = FactAddress::new(EntityId(home.into()), FactId(label.into()));
    let laid = Laid::over(state, declared, &address, patch, by_caller)?;
    decided(state, declared, laid, door, size, request.retraction)
}

pub fn prepare_after_edit(
    state: &State,
    declared: &[DeclaredType],
    edit: &[ClaimEvent],
    by: &Actor,
    run: Option<RunId>,
    at: Timestamp,
    capture: &CaptureRequest,
) -> Result<Vec<ClaimEvent>, MemoryError> {
    prepare(&with(state, edit, by, &run, at), declared, capture)
}
