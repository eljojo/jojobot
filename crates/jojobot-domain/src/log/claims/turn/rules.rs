//! **Every rule about a thing with a claim's write on it**, asked once, of the State before the
//! write and the State with it. A new claim and an edit answer to the same rules.

use std::collections::BTreeMap;

use super::super::job::SizeMeasure;
use super::super::prepare::{self, chart::Chart, limits, limits::ClaimSize};
use super::super::{ClaimBody, ClaimEvent, HeldRecord, KeyId, State};
use super::Fields;
use super::laid::{Laid, told};
use crate::actor::Actor;
use crate::log::{RecordId, RunId};
use crate::memory::{
    self, EntityId, EntityKind, Fact, FactStatus, GUARDED_KEYS, MayWrite, MemoryError, Shown,
    authorship, capacity, readiness, seats, types::DeclaredType,
};

/// One write, and what it is judged by.
pub(in crate::log::claims) struct Rules<'a> {
    pub was: &'a State,
    pub now: &'a State,
    pub declared: &'a [DeclaredType],
    pub runs: &'a BTreeMap<RunId, EntityId>,
    pub by: &'a Actor,
    pub laid: &'a Laid,
    pub size: &'a SizeMeasure,
    /// jojobot's own record of an act. It may take a thing below what its kind asks for, and it is
    /// nothing a caller could shorten.
    pub engine: bool,
    /// The write makes the thing as well.
    pub creating: bool,
}

impl Rules<'_> {
    /// **In the order a caller meets them.** Answers the archive of a thought given up for this
    /// one.
    pub fn hold(&self) -> Result<Option<ClaimEvent>, MemoryError> {
        let Self {
            was,
            now,
            declared,
            laid,
            ..
        } = *self;
        let (home, patch) = (&laid.home, &laid.patch);
        let unread = || MemoryError::Store("the claim cannot be read back".to_string());
        let fact = now.fact(&laid.record).ok_or_else(unread)?;
        let before = self.chart(was).held_by(home);
        let after = self.chart(now).held_by(home);
        told(memory::role_named_by(&laid.handle).and_then(|role| {
            let lease = crate::session::role_state(Some(&was.fields(home, declared)));
            memory::refuses_role_write(&role, patch.role_move.as_ref(), &patch.fields, &lease)
        }))?;
        // The number of a request is jojobot's own, so nobody takes it back.
        let withdrawn = laid
            .before
            .as_ref()
            .filter(|_| fact.status == FactStatus::Archived);
        told(withdrawn.and_then(|claim| {
            memory::bot_request::refuses_withdrawing_the_generation(&laid.handle, &claim.fields)
        }))?;
        told(self.the_apps_own())?;
        told(self.licence(&before, &after))?;
        told(laid.refused.clone())?;
        self.has_a_seat(&fact, &before)?;
        if !self.engine {
            fits_an_answer(self.size, was, &fact, laid.before.as_ref())?;
            // A value the kind does not know is refused in either bag, as it was sent.
            let mut said = after.clone();
            let sent = patch
                .fields
                .iter()
                .filter(|(_, value)| !value.trim().is_empty());
            said.extend(sent.map(|(key, value)| (key.clone(), value.clone())));
            told(prepare::kind::refuses_a_kind_change(
                was,
                declared,
                home,
                &before,
                &after,
                prepare::kind::Sent {
                    said: &said,
                    status_reaches: laid.sets(memory::kinds::STATUS),
                    overriding: patch.needs_override.as_ref(),
                },
            ))?;
            told(prepare::numbering::refuses(
                was,
                now,
                declared,
                home,
                &patch.fields,
            ))?;
        }
        let given_up = self.fits_the_room(&fact, &after)?;
        told(self.over_the_ceiling(&before, given_up.as_ref()))?;
        told(self.closes_a_loop())?;
        Ok(given_up)
    }

    fn chart<'s>(&'s self, state: &'s State) -> Chart<'s> {
        Chart::new(state, self.declared, self.runs)
    }

    /// **What an app saw is that app's to say.** On a request bound to an app, nobody else writes
    /// or takes off the keys of its status. An app whose grant is gone is stopped at its own door.
    fn the_apps_own(&self) -> Option<MemoryError> {
        let (laid, bound) = (
            self.laid,
            self.was.object(&self.laid.home)?.bound_to.as_ref()?,
        );
        let keys = laid
            .patch
            .fields
            .keys()
            .chain(&laid.patch.clear_fields)
            .map(|key| key.trim());
        let own = |key: &&str| memory::bot_request::STATUS_KEYS.contains(key);
        let key = keys.into_iter().find(own)?;
        let theirs =
            memory::bot_request::is_request(&laid.handle) && *self.by != Actor::App(bound.clone());
        theirs.then(|| {
            MemoryError::InvalidFact(format!(
                "'{key}' on {} belongs to the app the thing is bound to, and only that app writes it",
                laid.handle
            ))
        })
    }

    /// **Who may move the keys this write moves.** A key the caller names with another value than
    /// the thing holds counts as moved, whatever bag it came in, and the number of a request is
    /// never a caller's to name.
    fn licence(&self, before: &Fields, after: &Fields) -> Option<MemoryError> {
        let (laid, chart) = (self.laid, self.chart(self.was));
        let caller = &chart.canonical(self.by.bot()?);
        // **A bot that names one of its own ceilings is refused by the name**, in a new claim as
        // in an edit, even with the value it holds or as the claim's own field, where nothing
        // moves.
        if *caller == laid.handle {
            let named = |rule: &&memory::GuardedKey| {
                let mut keys = laid.patch.fields.keys().chain(&laid.patch.clear_fields);
                matches!(
                    rule.may,
                    MayWrite::DifferentIdentity | MayWrite::WritersSuperior
                ) && keys.any(|key| key.trim() == rule.key)
            };
            let own: Vec<_> = GUARDED_KEYS.iter().filter(named).collect();
            let refused = memory::refuses_unlicensed(&own, &laid.handle, caller, None);
            if refused.is_some() {
                return refused;
            }
        }
        let sent = memory::writes_of(&laid.patch, before);
        let sent: Fields = (sent.into_iter())
            .filter(|(key, _)| !laid.patch.derived.contains(key))
            .map(|(key, value)| (key, value.unwrap_or_default()))
            .collect();
        // A new claim is judged by what it names itself, and an edit by what the thing ends with: a
        // key it sets is moved when the words differ, even if they name what is held. The record
        // number is judged by its name: a bot that writes into a thing does not name it.
        let new = laid.before.is_none();
        let moved = |rule: &&memory::GuardedKey| {
            let (held, named) = (before.get(rule.key), sent.get(rule.key));
            match rule.may {
                MayWrite::RequestGeneration => {
                    let mut cleared = laid.patch.clear_fields.iter();
                    named.is_some() || cleared.any(|key| key.trim() == rule.key)
                }
                _ => {
                    let other = |value: &String| Some(value) != held;
                    let ends = laid.sets(rule.key) && after.contains_key(rule.key);
                    let by_name = new || ends || rule.key == capacity::RECORD_CAPACITY;
                    held != after.get(rule.key) || by_name && named.is_some_and(other)
                }
            }
        };
        let moved: Vec<_> = GUARDED_KEYS.iter().filter(moved).collect();
        let named = if new { sent } else { after.clone() };
        let lineage =
            memory::chart_wanted(&laid.handle, &moved, &named).map(|named| memory::Lineage {
                creating: self.creating,
                ..chart.lineage(&laid.handle, &laid.home, named)
            });
        memory::refuses_unlicensed(&moved, &laid.handle, caller, lineage.as_ref())
    }

    /// **A rule of a bot takes a seat.** One that is seated keeps it, and a thought is no rule.
    fn has_a_seat(&self, fact: &Fact, before: &Fields) -> Result<(), MemoryError> {
        let (was, laid) = (self.was, self.laid);
        if !limits::is_a_bot(was, &laid.home) {
            return Ok(());
        }
        let count = laid.patch.fields.get(memory::RULE_SEATS);
        seats::seat_count_written(count.map(String::as_str))?;
        let (held, seats) = (was.starred_rules(&laid.home), memory::rule_seats_of(before));
        if !seats::is_starred(&fact.fields)
            || authorship::is_connection(fact.edge.as_ref())
            || held.contains(&laid.record)
            || !seats::star_has_no_seat(seats, held.len())
        {
            return Ok(());
        }
        let seated = held.iter().filter_map(|record| was.shown(record));
        Err(seats::seats_are_full(&laid.handle, seats, seated.collect()).into())
    }

    /// **A thought fits its room**: by its length, and by the live ones beside it. In a full room
    /// it takes the place of the one the write gives up, or the one kept in reserve.
    fn fits_the_room(
        &self,
        fact: &Fact,
        after: &Fields,
    ) -> Result<Option<ClaimEvent>, MemoryError> {
        let Self { was, now, laid, .. } = *self;
        let (home, patch) = (&laid.home, &laid.patch);
        let written = now.record(&laid.record).expect("the claim stands");
        let another = limits::record_by_another(now, home, written, self.runs);
        let was_a_thought = (laid.before.as_ref())
            .is_some_and(|before| authorship::is_thought_of(before.edge.as_ref(), another));
        if fact.status != FactStatus::Active
            || !authorship::is_thought_of(fact.edge.as_ref(), another)
        {
            return Ok(None);
        }
        let capacity = limits::whole(after, memory::THOUGHT_CAPACITY);
        if patch.content.is_some() || patch.details.is_some() || !was_a_thought {
            told(memory::refuses_thought_over_cap(
                &laid.handle,
                &fact.content,
                fact.details.as_deref(),
                limits::whole(after, memory::THOUGHT_BODY_CAP),
                capacity,
            ))?;
        }
        let quiet =
            |record: &RecordId| memory::is_quiet(was.last_touched(record), patch.aged_before);
        let Some(capacity) = capacity.filter(|_| !was_a_thought || quiet(&laid.record)) else {
            return Ok(None);
        };
        let mut room = limits::thoughts(was, home, &was.live_records(home), self.runs);
        room.retain(|held| held.record != laid.record);
        let (aged, room): (Vec<_>, Vec<_>) = room.into_iter().partition(|held| quiet(&held.record));
        if room.len() < capacity {
            return Ok(None);
        }
        match &laid.give_up {
            Some((address, why)) => {
                if let Some(archive) = self.given_up(&address.to_string(), why, &room) {
                    return Ok(Some(archive));
                }
            }
            None if laid.borrow && room.len() == capacity => return Ok(None),
            None => {}
        }
        let (room, edit) = (self.facts(room), laid.before.is_some());
        Err(memory::room_is_full(&laid.handle, room, capacity, aged.len(), edit).into())
    }

    /// The archive of the thought at `address`, when the room holds it and it holds no key that
    /// binds a ceiling or the chart: nothing here says who may move that key.
    fn given_up(&self, address: &str, why: &str, room: &[HeldRecord]) -> Option<ClaimEvent> {
        let record = self.was.claim_at(address)?.record;
        let binds = (self.was.streams_written_by(&record).iter())
            .any(|(_, key)| memory::ceiling_keys().any(|rule| rule.key == key.0));
        if binds || !room.iter().any(|held| held.record == record) {
            return None;
        }
        let claim = ClaimBody {
            status: FactStatus::Archived,
            details: Some(why.to_string()),
            ..self.was.record(&record)?.claim.clone()
        };
        Some(ClaimEvent::RecordRevised { record, claim })
    }

    fn facts(&self, records: Vec<HeldRecord>) -> Vec<Fact> {
        records
            .iter()
            .filter_map(|held| self.was.shown(&held.record))
            .collect()
    }

    /// **The most live claims a thing takes.** A record of jojobot's own acts is not counted, and
    /// a thing already over takes nothing more.
    fn over_the_ceiling(
        &self,
        before: &Fields,
        given_up: Option<&ClaimEvent>,
    ) -> Option<MemoryError> {
        let (was, laid) = (self.was, self.laid);
        let adding = capacity::slots_taken(&laid.patch.fields);
        if laid.before.is_some() || adding == 0 {
            return None;
        }
        let kind = EntityKind::from_token(&was.object(&laid.home)?.kind.0);
        let ceiling = capacity::ceiling_of(kind, before)?;
        let mut live = was.live_records(&laid.home);
        live.retain(|held| {
            !matches!(given_up, Some(ClaimEvent::RecordRevised { record, .. }) if *record == held.record)
        });
        let fits = capacity::fits(ceiling.limit, live.len(), adding, laid.borrow);
        let refused = || {
            let held = self.facts(live);
            capacity::past_its_ceiling(&laid.handle, ceiling, held, adding, false).into()
        };
        matches!(fits, capacity::Fits::No).then(refused)
    }

    /// **A need may not close a loop** (rule 768): the things it names, followed through what each
    /// needs now, may not lead back to the thing itself. A label on a claim sets no need.
    fn closes_a_loop(&self) -> Option<MemoryError> {
        let (was, laid, key) = (self.was, self.laid, readiness::DEPENDS_ON);
        let named = laid.targets.get(key).filter(|_| laid.sets(key))?;
        let path = readiness::closes_a_loop(key, &laid.home, named, |thing, key| {
            was.links_from_key(thing, &KeyId(key.to_string()))
        })?;
        let handle = |object| was.handle_of(object).map(|handle| handle.0);
        let names: Vec<_> = path
            .iter()
            .map(|at| handle(at).unwrap_or(at.0.clone()))
            .collect();
        Some(MemoryError::InvalidFact(format!(
            "{key} would close a loop of needs: {}. Take one of these needs off.",
            names.join(" -> ")
        )))
    }
}

/// **One answer can carry the claim whole.** An edit that does not grow it lands, so a claim
/// already over stays repairable, and so does an edit nothing can measure: it may be the repair.
pub(in crate::log::claims) fn fits_an_answer(
    size: &SizeMeasure,
    state: &State,
    fact: &Fact,
    before: Option<&Fact>,
) -> Result<(), MemoryError> {
    let Some(now) = size(state, &fact.home, Some(fact)) else {
        let unchecked = "the size of this claim could not be checked, so nothing was written; the \
                         same call is safe to send again";
        return before
            .map(|_| ())
            .ok_or_else(|| MemoryError::Store(unchecked.to_string()));
    };
    let was = before.and_then(|before| size(state, &before.home, Some(before)));
    if now.size <= now.room || was.is_some_and(|was| now.size <= was.size) {
        return Ok(());
    }
    let ClaimSize { size, room, row } = now;
    if let Some((size, room)) = row {
        return Err(thing_too_large(&fact.home, size, room));
    }
    let say = format!(
        "this claim would be {size} characters as a read serves it, and the most one answer can \
         carry of a claim on '{}' is {room}. Shorten it ({} characters over); or split it into \
         claims that each say one thing; or keep the long text on a document (add_entity of kind \
         document, then put_document) and write a pointer claim that names it",
        fact.home,
        size - room
    );
    Err(too_large(
        "ClaimTooLarge",
        &fact.home,
        "the claim",
        say,
        size,
        room,
    ))
}

/// **A thing's own row cannot be read back whole**, so no claim on it could be served either.
pub(in crate::log::claims) fn thing_too_large(
    thing: &EntityId,
    size: usize,
    room: usize,
) -> MemoryError {
    let say = format!(
        "'{thing}' would be {size} characters as a read serves it before any claim on it, and the \
         most one answer can carry of it is {room}. The thing's own name, aliases and keys are \
         what is over ({} characters), not a claim. Make them smaller: send a shorter name, fewer \
         or shorter aliases, or fewer keys in `sets`. On a thing that stands, shorten its name or \
         aliases with update_entity, take keys off with update_fact and clear_fields, or keep the \
         long text on a document (put_document) behind a pointer claim on another thing",
        size - room
    );
    let what = "the thing's name, aliases and keys";
    too_large("ThingTooLarge", thing, what, say, size, room)
}

fn too_large(
    code: &'static str,
    subject: &EntityId,
    what: &str,
    say: String,
    size: usize,
    room: usize,
) -> MemoryError {
    memory::decline(code, subject, say)
        .showing("what_is_over", Shown::Word(what.to_string()))
        .showing("size", Shown::Count(size))
        .showing("room", Shown::Count(room))
        .showing("over", Shown::Count(size - room))
        .into()
}
