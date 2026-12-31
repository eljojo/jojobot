//! **Every rule about a thing with a claim's write on it**, asked once, of the State before the
//! write and the State with it. A new claim and an edit answer to the same rules.

use jiff::Timestamp;

use super::super::job::SizeMeasure;
use super::super::prepare::{self, chart::Chart, limits::ClaimSize};
use super::super::who::Asked;
use super::super::{ClaimBody, ClaimEvent, KeyId, RunBots, State};
use super::Fields;
use super::laid::{Laid, told};
use crate::actor::Actor;
use crate::log::RecordId;
use crate::memory::{
    self, EntityId, Fact, FactStatus, MemoryError, Over, Row, Shown, Writer, capacity, kinds,
    readiness, seats, types::DeclaredType,
};

/// One write, and what it is judged by.
pub(in crate::log::claims) struct Rules<'a> {
    pub was: &'a State,
    pub now: &'a State,
    pub declared: &'a [DeclaredType],
    pub runs: &'a RunBots,
    /// A thought last touched before this moment is outside its room's count.
    pub quiet_before: Option<Timestamp>,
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
            memory::refuses_role_write(&role, patch.released_by.as_deref(), &patch.fields, &lease)
        }))?;
        told(self.no_callers(&fact))?;
        told(self.licence(&before, &after))?;
        told(laid.refused.clone())?;
        self.has_a_seat()?;
        if !self.engine {
            fits_an_answer(self.size, was, &fact, laid.before.as_ref())?;
            // A value the kind does not know is refused in either bag of a new claim, as sent.
            // An edit is asked about the thing alone: an own key of the claim is kept as sent.
            let mut said = after.clone();
            let new = laid.before.is_none();
            let sent = patch.fields.iter();
            let sent = sent.filter(|(_, value)| new && !value.trim().is_empty());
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
            told(prepare::numbering::refuses(was, now, home, &patch.fields))?;
        }
        let given_up = self.fits_the_room()?;
        told(self.over_the_ceiling(given_up.as_ref()))?;
        told(self.closes_a_loop())?;
        Ok(given_up)
    }

    fn chart<'s>(&'s self, state: &'s State) -> Chart<'s> {
        Chart::new(state, self.declared, self.runs)
    }

    /// **What no caller writes of the own keys of a kind.** jojobot works out the number, so nobody
    /// takes the claim that holds only the number back; and what a bound app saw is that app's to
    /// say, so nobody else names those keys. An app whose grant is gone is stopped at its own door.
    fn no_callers(&self, fact: &Fact) -> Option<MemoryError> {
        let laid = self.laid;
        let ways = kinds::ways_of(&laid.handle)?;
        let withdrawn = laid.before.as_ref().is_some_and(|claim| {
            fact.status == FactStatus::Archived && ways.sets_only_the_number(&claim.fields)
        });
        let bound = self.was.object(&laid.home)?.bound_to.clone();
        let theirs = bound.is_some_and(|app| *self.by != Actor::App(app));
        let ours = |row: &&Row| match withdrawn {
            true => row.writer == Writer::Generation,
            false => row.writer == Writer::BoundApp && theirs && laid.names(row.key),
        };
        let row = ways.keys.iter().find(ours)?;
        Some(
            self.asked(&self.chart(self.was), &Fields::new())
                .not_yours(row),
        )
    }

    /// The write, asked about who may write its keys. `written` is where the bot it names stands.
    fn asked<'s>(&'s self, chart: &'s Chart<'s>, written: &Fields) -> Asked<'s> {
        Asked {
            chart,
            thing: &self.laid.handle,
            home: &self.laid.home,
            named: memory::named_in(&self.laid.handle, written),
            creating: self.creating,
        }
    }

    /// **Who may move the keys this write moves.** A key the caller names with another value than
    /// the thing holds counts as moved, whatever bag it came in. The number of a thing is refused
    /// by the name alone, where nothing moves, and so is an edit by a bot of its own ceiling.
    fn licence(&self, before: &Fields, after: &Fields) -> Option<MemoryError> {
        let (laid, chart) = (self.laid, self.chart(self.was));
        let caller = &chart.canonical(self.by.bot()?);
        let sent = memory::writes_of(&laid.patch, before);
        let sent: Fields = (sent.into_iter())
            .filter(|(key, _)| !laid.patch.derived.contains(key))
            .filter(|(key, _)| !laid.patch.verb_labels.contains(key))
            .map(|(key, value)| (key, value.unwrap_or_default()))
            .collect();
        // A new claim is judged by what it names itself, and an edit by what the thing ends with: a
        // key it sets is moved when the words differ, even if they name what is held. The record
        // number is judged by its name: a bot that writes into a thing does not name it.
        let new = laid.before.is_none();
        let moved = |&&Row { key, writer, .. }: &&Row| match writer {
            Writer::Ceiling(_) if *caller == laid.handle && laid.names(key) => {
                let said = sent.get(key).map(|sent| sent.trim());
                laid.before.is_some() || said != before.get(key).map(|held| held.trim())
            }
            Writer::Generation => laid.names(key) && !laid.patch.derived.contains(key),
            _ => {
                let (held, named) = (before.get(key), sent.get(key));
                let other = |value: &String| Some(value) != held;
                let ends = laid.sets(key) && after.contains_key(key);
                let by_name = new || ends || writer == Writer::Ceiling(Over::Claims);
                held != after.get(key) || by_name && named.is_some_and(other)
            }
        };
        let asked = self.asked(&chart, if new { &sent } else { after });
        let mut moved = kinds::every_row().filter(moved);
        let barred = moved.find_map(|row| asked.bars(row, caller))?;
        Some(asked.refuses(barred))
    }

    /// **A rule of a bot takes a seat.** One that is seated keeps it, and there is no reserve.
    fn has_a_seat(&self) -> Result<(), MemoryError> {
        let laid = self.laid;
        let rooms = (self.was.star_room(&laid.home)).zip(self.now.star_room(&laid.home));
        let Some((mut room, now)) = rooms else {
            return Ok(());
        };
        let count = laid.patch.fields.get(memory::RULE_SEATS);
        seats::seat_count_written(count.map(String::as_str))?;
        let stood = std::mem::replace(&mut room.live, now.live);
        told(room.full_for(&stood, &laid.record).map(|room| {
            let seated = self.was.all_shown(&room.live);
            let over = seated.len() + 1 - room.limit;
            seats::seats_are_full(&laid.handle, room.limit, seated, over)
        }))
    }

    /// **A thought fits its room**: by its length, and by the live ones beside it. In a full room
    /// it takes the place of the one the write gives up, or the one kept in reserve. An edit is
    /// asked when it makes a thought, or wakes one that went quiet. **The number is the one the
    /// write leaves**, so a write may make its own room or close it.
    fn fits_the_room(&self) -> Result<Option<ClaimEvent>, MemoryError> {
        let Self { was, now, laid, .. } = *self;
        let thought = |state: &State| {
            let held = state.record(&laid.record);
            held.is_some_and(|held| state.is_thought(&laid.home, held, self.runs))
        };
        let written = &now.record(&laid.record).expect("the claim stands").claim;
        if written.status != FactStatus::Active || !thought(now) {
            return Ok(None);
        }
        if laid.patch.content.is_some() || laid.patch.details.is_some() || !thought(was) {
            let over = now.over_its_cap(&laid.home, written);
            told(over.map(|(len, cap)| memory::thought_too_long(&laid.handle, len, cap)))?;
        }
        let (_, stood) = was.thoughts(&laid.home, self.runs, self.quiet_before);
        let room = now.thought_room(&laid.home, self.runs, self.quiet_before);
        let Some(room) = room.and_then(|room| room.full_for(&stood, &laid.record)) else {
            return Ok(None);
        };
        match laid
            .patch
            .drop
            .as_ref()
            .zip(laid.patch.drop_because.as_ref())
        {
            Some((address, why)) => {
                if let Some(archive) = self.given_up(&address.to_string(), why, &room.live) {
                    return Ok(Some(archive));
                }
            }
            None if laid.patch.borrow && room.live.len() == room.limit => return Ok(None),
            None => {}
        }
        let (held, quiet) = (was.all_shown(&room.live), room.quiet.len());
        let edit = laid.before.is_some();
        let borrow = laid.patch.borrow;
        Err(memory::room_is_full(&laid.handle, held, room.limit, quiet, edit, borrow).into())
    }

    /// The archive of the thought at `address`, when the room holds it and it holds no key that
    /// binds a ceiling or the chart: nothing here says who may move that key.
    fn given_up(&self, address: &str, why: &str, room: &[RecordId]) -> Option<ClaimEvent> {
        let record = self.was.claim_at(address)?.record;
        let binds =
            (self.was.streams_written_by(&record).iter()).any(|(_, key)| memory::binds(&key.0));
        if binds || !room.contains(&record) {
            return None;
        }
        let claim = ClaimBody {
            status: FactStatus::Archived,
            details: Some(why.to_string()),
            ..self.was.record(&record)?.claim.clone()
        };
        Some(ClaimEvent::RecordRevised { record, claim })
    }

    /// **The most live claims a thing takes.** One given up for this one frees its place, and an
    /// exactly full thing takes one more, once. **The number is the one from before the write**, so
    /// a claim does not buy its own place.
    fn over_the_ceiling(&self, given_up: Option<&ClaimEvent>) -> Option<MemoryError> {
        let (was, laid) = (self.was, self.laid);
        // The number of a thing comes with the caller's write, and must not stop it.
        let ways = kinds::ways_of(&laid.handle).filter(|_| self.engine);
        if ways.is_some_and(|ways| ways.sets_only_the_number(&laid.patch.fields)) {
            return None;
        }
        let mut room = was.claim_room(&laid.home)?;
        let stood = std::mem::replace(&mut room.live, self.now.live_claims(&laid.home));
        if let Some(ClaimEvent::RecordRevised { record, .. }) = given_up {
            room.live.retain(|held| held != record);
        }
        let room = room.full_for(&stood, &laid.record)?;
        let spends = laid.patch.borrow && room.live.len() == room.limit;
        let held = || was.all_shown(&room.live);
        (!spends).then(|| capacity::past_its_ceiling(&laid.handle, &room, held(), 1, false).into())
    }

    /// **A need may not close a loop** (rule 768): the things it names, followed through what each
    /// needs now, may not lead back to the thing itself. A label on a claim sets no need.
    fn closes_a_loop(&self) -> Option<MemoryError> {
        let (was, laid, key) = (self.was, self.laid, readiness::DEPENDS_ON);
        let mut named = laid.targets.get(key).filter(|_| laid.sets(key))?.clone();
        if laid.before.is_some() {
            // An edit that takes a need off mends a loop that stands, one need at a time.
            let held = was.links_from_key(&laid.home, &KeyId(key.to_string()));
            named.retain(|need| !held.contains(need));
        }
        let path = readiness::closes_a_loop(key, &laid.home, &named, |thing, key| {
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
