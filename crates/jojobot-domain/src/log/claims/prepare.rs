//! **Capture's admission, decided from the state alone.** [`prepare`] reads a
//! request and the [`State`], and answers with the events the capture writes or
//! the one refusal it meets. Pure: no store, no clock, nothing emitted, and the
//! state is not changed.
//!
//! **The order of refusal is part of the rule.** A request with two faults is
//! told the first, so a caller that fixes it meets the second. The order is:
//!
//! 1. the guards only the verb applies: a role's lease field, then a key
//!    jojobot writes itself (the stored due moment, the review stamp);
//! 2. the write alone: a setting with no value, a describing key set on a thing;
//! 3. the subject, then who may write the keys it holds (an app's owned keys,
//!    then a bot's guarded keys), then the edge's object, then the refs, then the objects a
//!    reference field names, then the claim the write is derived from;
//! 4. the number a container's member asks for, when another member holds it.
//!
//! The write is judged first because it needs no object: it is a fault of the
//! request, and a store that named a missing subject first would leave the
//! caller to find it after.

use std::collections::{BTreeMap, BTreeSet};

use jiff::civil::Date;

pub(in crate::log::claims) mod candidates;
pub(super) mod chart;
mod declined;
mod kind;
pub(super) mod limits;
mod merge;
mod needs;
mod numbering;
mod patch;
mod rename;
mod request;
mod withdraw;

use super::{
    ClaimBody, ClaimEvent, FieldValue, HeldRecord, KeyId, ObjectId, RecordId, RunId, State,
};
use crate::actor::Actor;
use crate::app::AppStamp;
use crate::attention;
use crate::memory::guard::EntityMatch;
use crate::memory::{
    self, ClaimAttributes, Edge, EdgeShape, EntityId, FactStatus, MemoryError, Provenance,
    Standing, WriteClass, receipt::Receipt, types::DeclaredType,
};
pub use limits::{
    BootFloor, BootSize, ClaimSize, Measures, PURPOSE_FILING_MAX, refuses_boot, widest_stamp,
};
pub use merge::{MergePlan, MergeRequest, merge_staged_events, prepare_merge};
pub use patch::{PatchRequest, prepare_after_edit, prepare_patch, prepare_patch_sized};
pub use rename::{RenameInputs, RenameRequest, prepare_rename};
pub use withdraw::{prepare_account_after_edit, retraction_account};

/// **Which door the request came through.** The verb is the caller-facing
/// surface; the engine writes its own records, and some of them carry keys the
/// verb refuses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    Verb,
    Engine,
}

/// **What the door resolved before the request reached the state**: who is
/// writing, which keys of the subject's kind its declaration marks as owned by
/// the object's binding, and whether the owner's grant is revoked. The state
/// holds none of it: revocation comes from the grants view, the marks from the
/// declarations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Door {
    pub actor: Actor,
    // GAP: no stored row binds an object to an app until the object resource ships, so
    // every door built outside a test leaves `owned_keys` empty and `owner_revoked`
    // false, and the ownership row below cannot fire: work:q-2713. The app grant check
    // at the verb stays the live check until then.
    pub owned_keys: BTreeSet<String>,
    pub owner_revoked: bool,
    /// The sizes the server measured for this request.
    pub measures: Measures,
    /// The bot each run belongs to, as the session projection reads it: a
    /// record whose first write names no bot is a bot's by its run.
    pub runs: BTreeMap<RunId, EntityId>,
    /// The run the request is written in, for a writer that is no bot of its own.
    pub run: Option<RunId>,
    /// The moment before which a thought untouched since has gone quiet: the
    /// bot's own ageing threshold, read from its runs.
    pub aged_before: Option<jiff::Timestamp>,
    /// **The write creates its subject in the same append.** The licence then
    /// judges a manager the claim names as a creation's.
    pub creating: bool,
}

/// **What the caller decided about the claim itself**, as opposed to where it
/// goes. [`prepare`] copies these into the claim and decides the rest.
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
    /// **The moment the claim is prepared at**, the clock of the write that keeps it.
    /// [`prepare`] holds no clock, so the writer hands it in; a request made where
    /// none is held has none, and the claim then carries none either.
    pub moment: Option<jiff::Timestamp>,
}

/// **One capture, as the caller asks it.** Every name is a spelling the caller
/// typed: [`prepare`] resolves it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureRequest {
    /// The identity the claim takes. The caller mints it: the state holds no
    /// counter for it.
    pub record: RecordId,
    pub route: Route,
    pub door: Door,
    pub subject: String,
    pub draft: Draft,
    /// The edge's shape and the spelling of the object it points at.
    pub edge: Option<(EdgeShape, String)>,
    pub refs: Vec<String>,
    pub fields: BTreeMap<String, String>,
    /// The keys of `fields` that are settings of the thing.
    pub sets: BTreeSet<String>,
    /// The keys of `fields` that jojobot computed.
    pub derived: BTreeSet<String>,
    /// The labels a verb put on a record it generated: kept on the claim, and not
    /// keys a caller sent.
    pub verb_labels: BTreeSet<String>,
    /// The claim this one is derived from: a spelling, a `#`, a label.
    pub derived_from: Option<String>,
    /// Spend the one-record reserve over a full ceiling.
    pub borrow: bool,
    /// The thought to give up when the room is full, and why.
    pub drop: Option<(String, String)>,
    /// The token a refusal minted and the reason, sent again by a caller who insists.
    pub needs_override: Option<crate::memory::done_gate::Override>,
}

/// **The one answer a refused request gets.** Each variant names the first
/// fault the order above meets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The subject is bound to an app, and the writer is not that app.
    OwnedKeyWritten {
        subject: String,
        key: String,
    },
    /// The owning app's grant is revoked: its keys stay locked, to the app too.
    OwnerRevoked {
        subject: String,
        key: String,
    },
    /// A role's lease field named through the verb. The boot door owns it.
    RoleFieldGuarded {
        role: String,
        key: String,
    },
    /// A bot writes a guarded key its declaration does not license it to
    /// write, or names a manager that would invert the chart.
    Unlicensed(MemoryError),
    /// The verb names a key jojobot writes itself: the stored due moment, the
    /// review stamp and the other bookkeeping keys.
    ServerWritten {
        key: String,
    },
    /// The numbering decision refuses the write for a reason the variants above
    /// do not name: a value that is no number, a number a member would free, a
    /// collection founded over members that break its promise.
    Numbering(MemoryError),
    /// The write would drop a thing below its kind's required keys, or puts in a
    /// key a value the kind declared it does not hold.
    BreaksKind(MemoryError),
    /// A star into full seats: every rule that holds a seat, oldest first.
    SeatsFull {
        subject: String,
        seats: usize,
        starred: usize,
        seated: Vec<RecordId>,
    },
    /// The room of thoughts is full and the write names no thought it may drop.
    RoomFull {
        subject: String,
        live: usize,
        capacity: usize,
        aged_out: usize,
        room: Vec<HeldRecord>,
    },
    /// The thing holds as many live records as its ceiling allows.
    OverCapacity {
        subject: String,
        limit: usize,
        adding: usize,
        from_setting: bool,
        records: Vec<HeldRecord>,
    },
    /// The write is malformed on its own. Carries the words the caller reads.
    Malformed(String),
    /// An input the claim itself gets wrong: a subject that is no place to
    /// write, an empty or multi-line content, a span with no start, a field the
    /// store reserves, an observation with no source, a receipt that says
    /// nothing or rides an unsettled claim, an edge the shape does not fit.
    Invalid(MemoryError),
    /// A name nothing holds, with the names the held State holds that it
    /// resembles (see [`candidates`]). Empty when nothing resembles it.
    UnknownSubject(String, Vec<EntityMatch>),
    UnknownEdgeObject(String, Vec<EntityMatch>),
    UnknownRef(String, Vec<EntityMatch>),
    /// A reference field names an object nobody holds.
    UnknownFieldTarget(String),
    /// The home a `derived_from` names is unknown.
    UnknownSourceHome(String),
    /// The home is known and holds no claim under the label.
    UnknownSourceClaim(String),
    /// A container numbers its members, and another member holds the number the
    /// write asks for. An archived member holds its number too.
    NumberHeld {
        container: ObjectId,
        key: String,
        number: u64,
        holder: ObjectId,
        /// The number the next member takes.
        next: u64,
    },
    /// Nobody holds the number now, and a claim that held it was taken back.
    /// A number issued once is never issued again.
    NumberRetired {
        container: ObjectId,
        key: String,
        number: u64,
        /// The number the next member takes.
        next: u64,
    },
}

/// **The events a capture writes**, in the order they apply: the claim, then one
/// write per key.
pub type Admitted = Vec<ClaimEvent>;

/// **A field value as it is stored**: every handle in it is written as the
/// permanent id of the thing it names, behind the mark, so a read serves the
/// handle the thing wears then and the value follows a rename or a reuse of the
/// handle. A declared reference key also takes the badge of a thing. Words that
/// name nothing are kept as written.
fn marked_value(state: &State, value: &str, reference: bool) -> String {
    let kinds = state.kind_set();
    if !reference && memory::handles_in_value(&kinds, value).is_empty() {
        return value.to_string();
    }
    value
        .split(',')
        .map(|item| {
            let item = item.trim();
            let names_a_thing =
                memory::validate_subject_in(&kinds, &memory::EntityId(item.to_string())).is_ok()
                    || reference;
            match object_named(state, item) {
                Some(object) if names_a_thing => memory::marked_stored_handle(&object.0),
                _ => item.to_string(),
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// **The object a name answers to in a field's value**: the handle it wears, the
/// permanent id it is filed under, or a number held under a collection. A handle it
/// wore stays refused.
fn object_named(state: &State, name: &str) -> Option<ObjectId> {
    if let Some(object) = state.resolve(name) {
        return Some(object.clone());
    }
    let filed = ObjectId(name.to_string());
    if state.object(&filed).is_some() {
        return Some(state.survivor(&filed).clone());
    }
    let spelled = EntityId(name.to_string());
    memory::numbered::numbered_handle(&spelled)?;
    state
        .resolved_entity(&spelled)
        .and_then(|found| state.resolve(found.id.as_str()).cloned())
}

/// **The object a spelling names in a capture**: the handle it wears, one it wore,
/// or `<collection>/<N>` read through the collection.
fn spelled(state: &State, name: &str) -> Option<ObjectId> {
    if let Some(object) = state.resolve(name) {
        return Some(object.clone());
    }
    let spelling = EntityId(name.to_string());
    memory::numbered::numbered_handle(&spelling)?;
    state
        .resolved_entity(&spelling)
        .and_then(|found| state.resolve(found.id.as_str()).cloned())
}

/// The reference keys of a write's fields, and the objects each key points at.
type FieldLinks = (BTreeSet<String>, BTreeMap<String, Vec<ObjectId>>);

/// **The link decision (rule 646) over the fields a write sends**: a lone name
/// under a reference key must be the badge of a thing, and any other value names a
/// thing only through the handles it holds, whatever its key. Prose names nothing.
/// Answers the reference keys and the objects each key's value points at.
fn field_links(
    state: &State,
    declared: &[DeclaredType],
    fields: &BTreeMap<String, String>,
) -> Result<FieldLinks, Refusal> {
    for (name, refusal) in memory::lone_reference_names(fields, declared) {
        if object_named(state, name).is_none() {
            return Err(Refusal::Malformed(match refusal {
                MemoryError::InvalidFact(words) => words,
                other => other.to_string(),
            }));
        }
    }
    let reference_keys: BTreeSet<String> = memory::reference_field_values(fields, declared)
        .into_iter()
        .map(|(key, _)| key)
        .collect();
    let mut targets: BTreeMap<String, Vec<ObjectId>> = BTreeMap::new();
    for (key, value) in fields {
        let mut named: Vec<String> = memory::handles_in_value(&state.kind_set(), value)
            .into_iter()
            .map(|handle| handle.to_string())
            .collect();
        // A reference key also takes the badge of a thing it holds.
        if reference_keys.contains(key) && named.is_empty() {
            named = value
                .split(',')
                .map(|item| item.trim().to_string())
                .filter(|item| object_named(state, item).is_some())
                .collect();
        }
        for item in named {
            let object = object_named(state, &item)
                .ok_or_else(|| Refusal::UnknownFieldTarget(item.clone()))?;
            targets.entry(key.clone()).or_default().push(object.clone());
        }
    }
    Ok((reference_keys, targets))
}

/// **The key a verb's capture sends that jojobot writes itself**, if it sends one:
/// the stored due moment or a bookkeeping key. A key the verb computed rides as
/// `derived` and is the verb's, not the caller's. The one place that says which
/// keys these are and who may send them (rule 498): the fake store asks it too.
pub fn server_written_key<'a>(
    fields: impl IntoIterator<Item = &'a String>,
    derived: &BTreeSet<String>,
) -> Option<String> {
    fields
        .into_iter()
        .map(|key| key.trim())
        .find(|key| {
            (*key == attention::DUE_ON || memory::review::SERVER_WRITTEN_KEYS.contains(key))
                && !derived.iter().any(|computed| computed.trim() == *key)
        })
        .map(str::to_string)
}

/// The error a caller reads when a verb's capture sends such a key.
pub fn server_written_error(key: &str) -> MemoryError {
    MemoryError::InvalidFact(format!("'{key}' is written by jojobot, not by a caller"))
}

/// **A write to a thing whose chain a merge loop damaged is refused**, by a capture and
/// by an edit alike: the damage is a person's to repair, and the answer names the
/// things in the loop (rule 130). `home` is the thing the write lands on.
pub(super) fn refuses_a_merge_loop(state: &State, home: &ObjectId) -> Option<Refusal> {
    if !state.in_merge_damage(home) {
        return None;
    }
    let named = state.merge_damage_named(home);
    let among = named
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    Some(Refusal::Invalid(MemoryError::StoredDamage {
        what: format!("merge events lead back to where they began, among {among}"),
        things: named,
    }))
}

/// Decide one capture over the state. `declared` is what the types declare: the
/// state does not hold it.
pub fn prepare(
    state: &State,
    declared: &[DeclaredType],
    request: &CaptureRequest,
) -> Result<Admitted, Refusal> {
    if request.route == Route::Verb {
        let subject = EntityId(request.subject.clone());
        if let Some(refused) = memory::bookkeeping::refuses_capture(&subject, request.fields.keys())
        {
            return Err(match refused {
                MemoryError::RoleFieldGuarded { role, key } => {
                    Refusal::RoleFieldGuarded { role, key }
                }
                other => Refusal::Invalid(other),
            });
        }
    }
    if request.route == Route::Verb
        && let Some(key) = server_written_key(
            request
                .fields
                .keys()
                .filter(|key| !request.verb_labels.contains(*key)),
            &request.derived,
        )
    {
        return Err(Refusal::ServerWritten { key });
    }
    // A need is written from the consumer's end. Until release 10 takes the
    // input's end, a stored needed_by would sit beside the one a read computes.
    if request.route == Route::Verb
        && request
            .fields
            .keys()
            .any(|key| key.trim() == memory::readiness::NEEDED_BY)
    {
        return Err(Refusal::Malformed(format!(
            "{} is read from {} and not written: write {} on the thing that needs this one. Release 10 takes this end.",
            memory::readiness::NEEDED_BY,
            memory::readiness::DEPENDS_ON,
            memory::readiness::DEPENDS_ON,
        )));
    }
    // The claim's own inputs, in the order the store reads them: the receipt,
    // then the subject as a place to write, the words, the span, the fields and
    // the source an observation names.
    let receipt = request
        .draft
        .receipt
        .clone()
        .map(Receipt::validated)
        .transpose()
        .map_err(Refusal::Invalid)?;
    memory::receipt::rides_only_settled(receipt.as_ref(), request.draft.standing)
        .map_err(Refusal::Invalid)?;
    // A spelling with no kind is no handle: only a handle names a kind that
    // cannot be written.
    let subject_spelling = EntityId(request.subject.clone());
    if subject_spelling.kind().is_some() {
        memory::validate_write_subject_in(&state.kind_set(), &subject_spelling)
            .map_err(Refusal::Invalid)?;
    }
    memory::validate_content(&request.draft.content).map_err(Refusal::Invalid)?;
    // The edge's spelling: its grammar and the kind its shape asks for, before
    // anything is looked up, as both stores read a new fact.
    if let Some((shape, object)) = &request.edge {
        memory::validate_edge_in(
            &state.kind_set(),
            &Edge {
                shape: *shape,
                object: EntityId(object.clone()),
            },
        )
        .map_err(Refusal::Invalid)?;
    }
    memory::validate_happened_span(
        request.draft.attributes.happened_at,
        request.draft.attributes.happened_through,
    )
    .map_err(Refusal::Invalid)?;
    memory::validate_fields(&request.fields).map_err(Refusal::Invalid)?;
    memory::validate_provenance_source(request.draft.provenance, &request.fields)
        .map_err(Refusal::Invalid)?;
    // The write alone, before any object is looked up.
    let classes = memory::classes_for_write(
        &BTreeMap::new(),
        &request.fields,
        &request.sets,
        &request.derived,
        &[],
        declared,
        // A new own field stays on its claim, as the store's default decides.
        true,
    )
    .map_err(|refused| match refused {
        MemoryError::InvalidFact(words) => Refusal::Malformed(words),
        other => Refusal::Malformed(other.to_string()),
    })?;

    let home = spelled(state, &request.subject).ok_or_else(|| {
        Refusal::UnknownSubject(
            request.subject.clone(),
            candidates::of(state, &request.subject),
        )
    })?;
    // **A chain a merge loop damaged is no place to write**: the damage is a person's
    // to repair, and the answer names the things in the loop.
    if let Some(refused) = refuses_a_merge_loop(state, &home) {
        return Err(refused);
    }
    // Who may write a key: only the app the subject is bound to, and only while
    // its grant stands. A key the kind does not mark, or a subject bound to no
    // app, is open.
    if let Some(owner) = state.object(&home).and_then(|body| body.bound_to.as_ref()) {
        let touched = request
            .fields
            .keys()
            .map(|key| key.trim())
            .find(|key| request.door.owned_keys.contains(*key));
        if let Some(key) = touched {
            let key = key.to_string();
            let subject = request.subject.clone();
            if request.door.owner_revoked {
                return Err(Refusal::OwnerRevoked { subject, key });
            }
            if request.door.actor != Actor::App(owner.clone()) {
                return Err(Refusal::OwnedKeyWritten { subject, key });
            }
        }
    }
    // A bot writes a guarded key only where its declaration licenses it, judged
    // over the chart the state holds. An app was judged by its grant at the door.
    if let Actor::Bot(caller) = &request.door.actor
        && memory::names_a_guarded_key(&request.fields)
    {
        let chart = chart::Chart::new(state, declared, &request.door.runs);
        // Identity is judged on the objects: a spelling is canonical, so a thing
        // and the bot that is it answer to one handle however they were reached.
        let subject = chart.canonical(&memory::EntityId(request.subject.clone()));
        let caller = &chart.canonical(caller);
        let held = chart.fold(&subject);
        // A resend of the value a key holds is not a change.
        let changing: BTreeMap<String, String> = request
            .fields
            .iter()
            .filter(|(key, value)| {
                let guarded = memory::GUARDED_KEYS
                    .iter()
                    .any(|rule| rule.key == key.trim());
                !(guarded
                    && held
                        .get(key.trim())
                        .is_some_and(|now| now.trim() == value.trim()))
            })
            .map(|(key, value)| (key.trim().to_string(), value.clone()))
            .collect();
        let lineage = memory::needs_the_chart(&subject, &changing).map(|named| memory::Lineage {
            creating: request.door.creating,
            ..chart.lineage(&subject, &home, named)
        });
        if let Some(refused) =
            memory::refuses_unlicensed_write(&subject, caller, &changing, lineage.as_ref())
        {
            return Err(Refusal::Unlicensed(refused));
        }
    }
    let edge = match &request.edge {
        Some((shape, object)) => {
            let object = &spelled(state, object).ok_or_else(|| {
                Refusal::UnknownEdgeObject(object.clone(), candidates::of(state, object))
            })?;
            if let Some(handle) = state.handle_of(object) {
                memory::validate_resolved_edge(
                    &Edge {
                        shape: *shape,
                        object: handle.clone(),
                    },
                    &handle,
                )
                .map_err(Refusal::Invalid)?;
            }
            Some((shape.to_string(), object.clone()))
        }
        None => None,
    };
    let mut refs = Vec::new();
    for name in &request.refs {
        let object = spelled(state, name)
            .ok_or_else(|| Refusal::UnknownRef(name.clone(), candidates::of(state, name)))?;
        refs.push(object);
    }
    let (reference_keys, targets) = field_links(state, declared, &request.fields)?;
    let derived_from = match &request.derived_from {
        Some(address) => Some(
            state
                .claim_at(address)
                .ok_or_else(|| match address.rsplit_once('#') {
                    Some((home, _)) if state.resolve(home).is_some() => {
                        Refusal::UnknownSourceClaim(address.clone())
                    }
                    _ => Refusal::UnknownSourceHome(address.clone()),
                })?
                .record,
        ),
        None => None,
    };

    let draft = &request.draft;
    let claim = ClaimBody {
        label: format!("f{}", state.highest_claim_number(&home) + 1),
        home: home.clone(),
        content: draft.content.clone(),
        details: draft.details.clone(),
        provenance: draft.provenance,
        standing: draft.standing,
        status: draft.status,
        recorded_at: draft.recorded_at,
        attributes: draft.attributes.clone(),
        edge,
        derived_from,
        refs,
        stands_for: Vec::new(),
        receipt,
        app: draft.app.clone(),
        inserted_at: draft.moment,
    };
    let mut events = vec![ClaimEvent::RecordCreated {
        record: request.record.clone(),
        claim,
    }];
    for (key, value) in &request.fields {
        let key = KeyId(key.clone());
        events.push(ClaimEvent::FieldWritten {
            record: request.record.clone(),
            subject: home.clone(),
            ordinal: state.next_ordinal(&home, &key),
            class: classes
                .get(key.0.trim())
                .copied()
                .unwrap_or(WriteClass::Own),
            write: FieldValue::Set(marked_value(
                state,
                value,
                reference_keys.contains(key.0.as_str()),
            )),
            targets: targets.get(&key.0).cloned().unwrap_or_default(),
            key,
        });
    }
    // The last fault in the order: it needs the subject and nothing else.
    // The number stays issued; the room rule alone judges the later drop archive.
    let written = request
        .fields
        .iter()
        .filter(|(key, _)| {
            request
                .sets
                .iter()
                .chain(&request.derived)
                .any(|set| set.trim() == key.trim())
        })
        .map(|(key, value)| (key.trim().to_string(), value.clone()))
        .collect();
    if let Some(refused) = numbering::refuses_write(state, declared, &home, &events, &written) {
        return Err(refused);
    }

    // What the claim may not grow past, in the order the verb asks it.
    if let Some(refused) = limits::refuses_a_boot_floor(state, &home, request) {
        return Err(Refusal::Invalid(refused));
    }
    if let Some(refused) = limits::refuses_a_star(state, declared, &home, request) {
        return Err(refused);
    }
    if let Some(refused) = limits::refuses_a_claim_too_big(state, &home, request) {
        return Err(Refusal::Invalid(refused));
    }
    // What the store decides inside the write, in its order: the role's lease,
    // the thought's body, then the ceiling.
    if let Some(refused) = limits::refuses_a_role_write(state, declared, &home, request) {
        return Err(Refusal::Invalid(refused));
    }
    if let Some(refused) = limits::refuses_a_thought_over_cap(state, declared, &home, request) {
        return Err(Refusal::Invalid(refused));
    }
    // A full room gives up the thought the write names, in the same act.
    let dropped = limits::room_for_a_thought(state, declared, &home, request)?;
    if let Some(refused) = limits::refuses_over_the_ceiling(
        state,
        declared,
        &home,
        request,
        dropped.as_ref().map(|(record, _)| record),
    ) {
        return Err(refused);
    }
    // The result is held to the subject's kind, after the ceiling as the store
    // reads it.
    if let Some(refused) = kind::refuses_a_kind_misfit(state, declared, &home, request, &classes) {
        return Err(Refusal::BreaksKind(refused));
    }
    // A need that closes a loop of needs (rule 768).
    if let Some(refused) = needs::refuses_a_loop(state, &home, request, &targets) {
        return Err(refused);
    }

    if let Some((_, archive)) = dropped {
        events.insert(0, archive);
    }
    Ok(events)
}

#[cfg(test)]
mod bag_tests;
#[cfg(test)]
mod chart_edit_tests;
#[cfg(test)]
mod citation_tests;
#[cfg(test)]
mod done_needs_tests;
#[cfg(test)]
mod patch_tests;
#[cfg(test)]
mod status_word_tests;
#[cfg(test)]
mod tests;
