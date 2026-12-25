//! **What a claim may not grow past**: the seats of a bot's rules, the floor of
//! its boot and the one answer a read of the thing serves.
//!
//! The sizes come from the door. Rendering a claim as a read serves it, or a
//! bot's boot, belongs to the served text, so the domain does not render
//! anything twice: it is handed what the server measured and decides "at most
//! the room". **A size the door could not measure for a thing the State holds
//! is refused**, as a failure the same call can be sent again after, because
//! admitting a write whose size nobody read admits a claim no answer may carry.

use super::super::{ClaimEvent, HeldRecord, ObjectId, RecordId, State};
use super::{CaptureRequest, Refusal};
use crate::actor::Actor;
use crate::memory::{
    self, EntityKind, MemoryError, RULE_SEATS, THOUGHT_BODY_CAP, THOUGHT_CAPACITY, capacity, seats,
    types::DeclaredType,
};

/// **The claim as a read would serve it, and the room one answer has for it.**
/// `row` is the thing's own row and the room one answer has for it, when the row
/// alone does not fit: then no claim on the thing can, and the cause is the row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaimSize {
    pub size: usize,
    pub room: usize,
    pub row: Option<(usize, usize)>,
}

/// **A bot's boot floor, measured with the claim and without it.** `stamp_margin`
/// is what the measure kept back for the moment the store will stamp on a
/// starred rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BootFloor {
    pub after: usize,
    pub before: usize,
    pub parts: Vec<(String, usize)>,
    pub stamp_margin: usize,
}

/// The size and parts rendered by the boot's own code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BootSize {
    pub total: usize,
    pub parts: Vec<(String, usize)>,
}

impl BootFloor {
    /// A bot already over its ceiling must remain repairable without growth.
    pub fn refusal(&self, subject: &str) -> Option<MemoryError> {
        let budget = crate::text::BOOT_ANSWER.budget;
        (self.after > budget && self.after > self.before).then(|| MemoryError::BootTooHeavy {
            subject: subject.to_string(),
            floor: self.after,
            budget,
            parts: self.parts.clone(),
            stamp_margin: self.stamp_margin,
            purpose_cap: None,
        })
    }
}

/// **The widest moment the store can stamp a record with**, on the second after
/// `now`. A timestamp drops its trailing zeros, so a stamp renders anywhere from
/// 20 to 30 characters, and the store takes its moment later than any check
/// does: the check cannot know which width it will get. A fraction with a
/// nonzero last digit renders the most, so a rule that fits with this stamp fits
/// with any stamp the store can give it. **The second after, and not the second
/// of**, so a record not yet written is newer than every record already stored,
/// which is what the boot's seats order by age.
pub fn widest_stamp(now: jiff::Timestamp) -> jiff::Timestamp {
    jiff::Timestamp::new(now.as_second() + 1, 123_456_789).unwrap_or(now)
}

/// The label a bot already over the ceiling may add while it files its rules.
pub const PURPOSE_FILING_MAX: usize = 80;

/// Judge the complete write. Unstarring and retractions never add a check.
pub fn refuses_boot(
    view: crate::log::projection::FamilyView<'_>,
    events: &[crate::log::Event<ClaimEvent>],
    at: jiff::Timestamp,
    measure: &super::super::job::BootMeasure,
) -> Option<MemoryError> {
    use super::super::FieldValue;
    let state = view.claims;
    let mut bots = std::collections::BTreeSet::new();
    let mut changed = Vec::new();
    let mut new_stars = std::collections::BTreeSet::new();
    for event in events {
        match &event.payload {
            ClaimEvent::ObjectCreated { object, .. } | ClaimEvent::AddressBound { object, .. } => {
                bots.insert(object.clone());
            }
            ClaimEvent::ObjectRevised { object, body }
                if state.object(object).is_some_and(|old| {
                    old.name != body.name
                        || old.aliases != body.aliases
                        || old.metadata.get(super::super::entity_write::PROSE)
                            != body.metadata.get(super::super::entity_write::PROSE)
                }) =>
            {
                bots.insert(object.clone());
            }
            ClaimEvent::ObjectsMerged { survivor, .. } => {
                bots.insert(survivor.clone());
            }
            ClaimEvent::FieldWritten { subject, key, .. } if key.0 == RULE_SEATS => {
                bots.insert(subject.clone());
            }
            ClaimEvent::RecordCreated { record, claim }
            | ClaimEvent::RecordRevised { record, claim }
                if claim.status == memory::FactStatus::Active
                    && claim
                        .edge
                        .as_ref()
                        .is_none_or(|(shape, _)| shape != "connection") =>
            {
                let starred = events
                    .iter()
                    .rev()
                    .find_map(|event| match &event.payload {
                        ClaimEvent::FieldWritten {
                            record: writer,
                            key,
                            write,
                            ..
                        } if writer == record && key.0 == "starred" => {
                            Some(matches!(write, FieldValue::Set(value) if value == "true"))
                        }
                        _ => None,
                    })
                    .unwrap_or_else(|| {
                        state
                            .fact(record)
                            .is_some_and(|fact| seats::is_starred(&fact.fields))
                    });
                if starred {
                    bots.insert(claim.home.clone());
                    changed.push(record.clone());
                    if matches!(event.payload, ClaimEvent::RecordCreated { .. }) {
                        new_stars.insert(record.clone());
                    }
                }
            }
            _ => {}
        }
    }
    bots.retain(|bot| state.object(bot).is_some_and(|body| body.kind.0 == "bot") || events.iter().any(|event| matches!(&event.payload, ClaimEvent::ObjectCreated { object, body } | ClaimEvent::ObjectRevised { object, body } if object == bot && body.kind.0 == "bot")));
    if bots.is_empty() {
        return None;
    }
    let widest = widest_stamp(at);
    let after = crate::log::projection::stage_claims(
        state,
        events.iter().cloned().map(|mut event| {
            if let ClaimEvent::RecordCreated { record, claim } = &mut event.payload
                && new_stars.contains(record)
            {
                claim.inserted_at = Some(widest);
            }
            event
        }),
    );
    let after_view = crate::log::projection::FamilyView {
        claims: &after,
        ..view
    };
    for bot in bots {
        let Some(handle) = after
            .handle(&bot)
            .filter(|handle| handle.kind() == Some(EntityKind::BOT))
        else {
            continue;
        };
        let Some(heavier) = measure(after_view, &handle) else {
            continue;
        };
        if heavier.total <= crate::text::BOOT_ANSWER.budget {
            continue;
        }
        let before = match state.handle(&bot) {
            Some(old) if old.kind() == Some(EntityKind::BOT) => match measure(view, &old) {
                Some(size) => size.total,
                None => continue,
            },
            _ => 0,
        };
        let filing = changed
            .iter()
            .filter_map(|record| {
                let (mut old, mut new) = (state.fact(record)?, after.fact(record)?);
                if old.home != handle
                    || !memory::seats::is_unfiled(&old)
                    || memory::seats::is_unfiled(&new)
                {
                    return None;
                }
                let length = new.fields.remove("purpose")?.chars().count();
                old.fields.remove("purpose");
                old.field_links.remove("purpose");
                new.field_links.remove("purpose");
                (old == new).then_some(length)
            })
            .next();
        if before > crate::text::BOOT_ANSWER.budget
            && filing.is_some_and(|length| length <= PURPOSE_FILING_MAX)
        {
            continue;
        }
        let margin = changed.iter().any(|record| {
            new_stars.contains(record)
                && after
                    .record(record)
                    .is_some_and(|record| after.survivor(&record.claim.home) == &bot)
        });
        let floor = BootFloor {
            after: heavier.total,
            before,
            parts: heavier.parts,
            stamp_margin: if margin {
                widest_stamp(jiff::Timestamp::UNIX_EPOCH).to_string().len()
                    - jiff::Timestamp::UNIX_EPOCH.to_string().len()
            } else {
                0
            },
        };
        if let Some(mut refused) = floor.refusal(handle.as_str()) {
            if before > crate::text::BOOT_ANSWER.budget
                && filing.is_some_and(|length| length > PURPOSE_FILING_MAX)
                && let MemoryError::BootTooHeavy { purpose_cap, .. } = &mut refused
            {
                *purpose_cap = Some(PURPOSE_FILING_MAX);
            }
            return Some(refused);
        }
    }
    None
}

/// **What the door measured for the request.** `None` is a size nobody could
/// read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Measures {
    pub claim: Option<ClaimSize>,
}

fn is_a_bot(state: &State, home: &ObjectId) -> bool {
    state.object(home).is_some_and(|body| body.kind.0 == "bot")
}

/// **A star into full seats is refused.** A thought is no rule and takes no
/// seat, and a bot is never refused for a star it does not write.
pub(super) fn refuses_a_star(
    state: &State,
    declared: &[DeclaredType],
    home: &ObjectId,
    request: &CaptureRequest,
) -> Option<Refusal> {
    let connection = request
        .edge
        .as_ref()
        .is_some_and(|(shape, _)| *shape == memory::EdgeShape::Connection);
    if !is_a_bot(state, home) || !seats::is_starred(&request.fields) || connection {
        return None;
    }
    let held = state.starred_rules(home);
    let seats = memory::rule_seats_of(&state.fields(home, declared));
    seats::star_has_no_seat(seats, held.len()).then(|| Refusal::SeatsFull {
        subject: subject_of(state, home, request),
        seats,
        starred: held.len(),
        seated: held,
    })
}

/// An edit of a seated rule keeps its seat; a newly starred rule needs a free one.
pub(super) fn refuses_an_edited_star(
    state: &State,
    declared: &[DeclaredType],
    home: &ObjectId,
    record: &RecordId,
    edited: &memory::Fact,
) -> Option<Refusal> {
    if !is_a_bot(state, home)
        || !seats::is_starred(&edited.fields)
        || memory::authorship::is_connection(edited.edge.as_ref())
    {
        return None;
    }
    let held = state.starred_rules(home);
    if held.contains(record) {
        return None;
    }
    let seats = memory::rule_seats_of(&state.fields(home, declared));
    seats::star_has_no_seat(seats, held.len()).then(|| Refusal::SeatsFull {
        subject: edited.home.to_string(),
        seats,
        starred: held.len(),
        seated: held,
    })
}

/// **A write that grows a bot's boot past what a boot can carry.** Asked only of
/// a write that could grow the floor: a star, or a seat count. A bot naming its
/// own seat count never gets here: the licence of a guarded key refuses it first.
pub(super) fn refuses_a_boot_floor(
    state: &State,
    home: &ObjectId,
    request: &CaptureRequest,
) -> Option<MemoryError> {
    if !is_a_bot(state, home) {
        return None;
    }
    let starred = seats::is_starred(&request.fields);
    let seats = request.fields.get(RULE_SEATS);
    if !starred && seats.is_none() {
        return None;
    }
    if let Err(refused) = seats::seat_count_written(seats.map(String::as_str)) {
        return Some(refused);
    }
    None
}

/// **A claim no reader could receive whole** is refused, instead of storing what
/// one answer cannot carry.
pub(super) fn refuses_a_claim_too_big(
    state: &State,
    home: &ObjectId,
    request: &CaptureRequest,
) -> Option<MemoryError> {
    let Some(measured) = request.door.measures.claim.as_ref() else {
        return state.object(home).map(|_| {
            MemoryError::Store(
                "the size of this claim could not be checked, so nothing was written; the same \
                 call is safe to send again"
                    .to_string(),
            )
        });
    };
    if measured.size <= measured.room {
        return None;
    }
    Some(too_big(subject_of(state, home, request), measured))
}

/// **The refusal of a claim measured past its room**: the thing's own row when that
/// is what is over, else the claim.
pub(super) fn too_big(subject: String, measured: &ClaimSize) -> MemoryError {
    match measured.row {
        Some((size, room)) => MemoryError::ThingTooLarge {
            subject,
            size,
            room,
        },
        None => MemoryError::ClaimTooLarge {
            subject,
            size: measured.size,
            room: measured.room,
        },
    }
}

fn subject_of(state: &State, home: &ObjectId, request: &CaptureRequest) -> String {
    state
        .handle_of(home)
        .map_or_else(|| request.subject.clone(), |handle| handle.to_string())
}

/// **A write to a role object is judged against the lease the role holds.** The
/// lease is read off the role's own fields, so the renewal itself stays a
/// heartbeat off the log and this only reads it.
pub(super) fn refuses_a_role_write(
    state: &State,
    declared: &[DeclaredType],
    home: &ObjectId,
    request: &CaptureRequest,
) -> Option<MemoryError> {
    let role = memory::role_named_by(&state.handle_of(home)?)?;
    let lease = crate::session::role_state(Some(&state.fields(home, declared)));
    memory::refuses_role_write(&role, None, &request.fields, &lease)
}

/// **Whether another bot wrote the claim**: the bot the actor is, else the bot
/// the writing run belongs to, when that bot is not the thing it writes on.
/// A claim no bot is known to have written is the thing's own, and so is every
/// claim on a thing that is no bot: only a bot has another bot's claims.
fn written_by_another(state: &State, home: &ObjectId, request: &CaptureRequest) -> bool {
    let writer = match &request.door.actor {
        Actor::Bot(bot) => Some(bot),
        _ => request
            .door
            .run
            .as_ref()
            .and_then(|run| request.door.runs.get(run)),
    };
    is_a_bot(state, state.survivor(home))
        && writer
            .and_then(|bot| writer_object(state, bot))
            .is_some_and(|bot| state.survivor(&bot) != state.survivor(home))
}

/// **A thought is a claim the thing keeps of itself**: it draws a `connection`
/// edge and no other bot wrote it.
fn is_a_thought(state: &State, home: &ObjectId, request: &CaptureRequest) -> bool {
    request
        .edge
        .as_ref()
        .is_some_and(|(shape, _)| *shape == memory::EdgeShape::Connection)
        && !written_by_another(state, home, request)
}

pub(super) fn whole(held: &std::collections::BTreeMap<String, String>, key: &str) -> Option<usize> {
    held.get(key).and_then(|value| value.trim().parse().ok())
}

/// **A thought over its container's own body cap is refused**, whether or not
/// the room has space.
pub(super) fn refuses_a_thought_over_cap(
    state: &State,
    declared: &[DeclaredType],
    home: &ObjectId,
    request: &CaptureRequest,
) -> Option<MemoryError> {
    if !is_a_thought(state, home, request) {
        return None;
    }
    let held = state.fields(home, declared);
    memory::refuses_thought_over_cap(
        &state.handle_of(home)?,
        &memory::normalize_content(&request.draft.content),
        memory::normalize_details(request.draft.details.as_deref()).as_deref(),
        whole(&held, THOUGHT_BODY_CAP),
        whole(&held, THOUGHT_CAPACITY),
    )
}

/// **The record ceiling of a thing**, decided over the live records it holds. A
/// write that adds none (the review mark, a record about an act of jojobot's own)
/// is exempt, and a thing already over its ceiling admits nothing that adds.
pub(super) fn refuses_over_the_ceiling(
    state: &State,
    declared: &[DeclaredType],
    home: &ObjectId,
    request: &CaptureRequest,
    dropped: Option<&RecordId>,
) -> Option<Refusal> {
    let kind = state
        .object(home)
        .and_then(|body| EntityKind::from_token(&body.kind.0));
    let held = state.fields(home, declared);
    let ceiling = capacity::ceiling_of(kind, &held)?;
    let adding = capacity::slots_taken(&request.fields);
    if adding == 0 {
        return None;
    }
    let mut live = state.live_records(home);
    live.retain(|held| Some(&held.record) != dropped);
    match capacity::fits(ceiling.limit, live.len(), adding, request.borrow) {
        capacity::Fits::Yes | capacity::Fits::OnTheReserve => None,
        capacity::Fits::No => Some(Refusal::OverCapacity {
            subject: subject_of(state, home, request),
            limit: ceiling.limit,
            adding,
            from_setting: ceiling.from == capacity::CeilingFrom::Setting,
            records: live,
        }),
    }
}

/// **Whether another bot wrote a claim already in the state**: the bot its first
/// write names, else the bot its run belongs to, when that bot is not the thing.
pub(super) fn record_by_another(
    state: &State,
    home: &ObjectId,
    record: &super::super::Record,
    runs: &std::collections::BTreeMap<super::super::RunId, memory::EntityId>,
) -> bool {
    let writer = match &record.first_writer {
        Some(Actor::Bot(bot)) => Some(bot),
        _ => record.first_run.as_ref().and_then(|run| runs.get(run)),
    };
    is_a_bot(state, state.survivor(home))
        && writer
            .and_then(|bot| writer_object(state, bot))
            .is_some_and(|bot| state.survivor(&bot) != state.survivor(home))
}

/// **The object a writer is**: a writer is kept as the id its bot is filed under or
/// as a handle.
pub(super) fn writer_object(state: &State, named: &memory::EntityId) -> Option<ObjectId> {
    let filed = ObjectId(named.0.clone());
    match state.object(&filed) {
        Some(_) => Some(filed),
        None => state.resolve(named.as_str()).cloned(),
    }
}

/// **The thoughts of `home` among live records**: each draws a `connection` edge and
/// no other bot wrote it.
pub(super) fn thoughts(
    state: &State,
    home: &ObjectId,
    live: &[HeldRecord],
    runs: &std::collections::BTreeMap<super::super::RunId, memory::EntityId>,
) -> Vec<HeldRecord> {
    live.iter()
        .filter(|held| {
            state.record(&held.record).is_some_and(|record| {
                record
                    .claim
                    .edge
                    .as_ref()
                    .is_some_and(|(shape, _)| *shape == memory::EdgeShape::Connection.to_string())
                    && !record_by_another(state, home, record, runs)
            })
        })
        .cloned()
        .collect()
}

/// **The thoughts a thing keeps that count against its room**: live claims that
/// draw a `connection` edge, no other bot wrote, and have not gone quiet since
/// `aged_before`, with how many have. `except` is a claim the caller is editing.
fn counted_room(
    state: &State,
    home: &ObjectId,
    door: &super::Door,
    aged_before: Option<jiff::Timestamp>,
    except: Option<&RecordId>,
) -> (Vec<HeldRecord>, usize) {
    let mut nominal = thoughts(state, home, &state.live_records(home), &door.runs);
    nominal.retain(|held| Some(&held.record) != except);
    let (aged, live): (Vec<HeldRecord>, Vec<HeldRecord>) = nominal
        .into_iter()
        .partition(|held| memory::is_quiet(state.last_touched(&held.record), aged_before));
    (live, aged.len())
}

/// **A thought joining a full room is refused** when the edit that makes it one
/// names nothing to give up. The room counts the other thoughts the thing keeps
/// that have not gone quiet.
pub(super) fn room_is_full(
    state: &State,
    home: &ObjectId,
    door: &super::Door,
    aged_before: Option<jiff::Timestamp>,
    capacity: usize,
    joining: &RecordId,
) -> Option<Refusal> {
    let (live, aged_out) = counted_room(state, home, door, aged_before, Some(joining));
    (live.len() >= capacity).then(|| Refusal::RoomFull {
        subject: state
            .handle_of(home)
            .map_or_else(String::new, |handle| handle.to_string()),
        live: live.len(),
        capacity,
        aged_out,
        room: live,
    })
}

/// **A thought joining a full room gives up one the write names, or spends the
/// reserve, or is refused.** The room counts the thoughts the thing keeps that
/// have not gone quiet. Giving one up archives it in the same act, with the
/// reason as its details: the archive is the first event.
pub(super) fn room_for_a_thought(
    state: &State,
    declared: &[DeclaredType],
    home: &ObjectId,
    request: &CaptureRequest,
) -> Result<Option<(RecordId, ClaimEvent)>, Refusal> {
    if !is_a_thought(state, home, request) {
        return Ok(None);
    }
    let Some(capacity) = whole(&state.fields(home, declared), THOUGHT_CAPACITY) else {
        return Ok(None);
    };
    let nominal = thoughts(state, home, &state.live_records(home), &request.door.runs);
    if nominal.len() < capacity {
        return Ok(None);
    }
    let (aged, live): (Vec<HeldRecord>, Vec<HeldRecord>) = nominal.into_iter().partition(|held| {
        memory::is_quiet(state.last_touched(&held.record), request.door.aged_before)
    });
    if live.len() < capacity {
        return Ok(None);
    }
    let over = live.len() > capacity;
    let refuse = |live: Vec<HeldRecord>| Refusal::RoomFull {
        subject: subject_of(state, home, request),
        live: live.len(),
        capacity,
        aged_out: aged.len(),
        room: live,
    };
    if let Some((address, reason)) = &request.drop {
        let victim = state
            .claim_at(address)
            .filter(|located| state.survivor(&located.home) == state.survivor(home))
            .filter(|located| live.iter().any(|held| held.record == located.record));
        let Some(victim) = victim else {
            return Err(refuse(live));
        };
        // A thought that carries a key that binds a ceiling or the chart is not
        // droppable: nothing here says who may change that key. A request's word
        // (`model`) on a thought is no such key.
        if state
            .streams_written_by(&victim.record)
            .iter()
            .any(|(_, key)| memory::ceiling_keys().any(|rule| rule.key == key.0))
        {
            return Err(refuse(live));
        }
        let Some(held) = state.record(&victim.record) else {
            return Err(refuse(live));
        };
        let mut claim = held.claim.clone();
        claim.status = memory::FactStatus::Archived;
        claim.details = Some(reason.clone());
        return Ok(Some((
            victim.record.clone(),
            ClaimEvent::RecordRevised {
                record: victim.record,
                claim,
            },
        )));
    }
    if request.borrow && !over {
        return Ok(None);
    }
    Err(refuse(live))
}
