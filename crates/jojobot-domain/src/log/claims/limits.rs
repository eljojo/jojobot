//! **The three limits of a thing**: how many live claims it holds, how many thoughts, and on a bot
//! how many starred rules.
//!
//! **Each is a question to the memory by ids**, asked by a write with its change already in it and
//! by a read alike, so what counts is decided once. Names are read for a refusal alone.
//!
//! **Nothing is pushed out unasked.** A full thing refuses and shows what it holds, and the writer
//! chooses what gives.

use std::collections::BTreeMap;

use jiff::Timestamp;

use super::{ClaimBody, ObjectId, Record, RecordId, State};
use crate::actor::Actor;
use crate::log::{RunId, projection::Memory, sessions};
use crate::memory::{
    self, EdgeShape, EntityId, EntityKind, Fact, FactStatus, RULE_SEATS, THOUGHT_BODY_CAP,
    THOUGHT_CAPACITY, capacity, review, seats,
};

/// The bot each run belongs to, for a claim whose first write names a run and no bot.
pub type RunBots = BTreeMap<RunId, EntityId>;

/// **What a thing holds against one of its limits.**
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Room {
    pub limit: usize,
    /// The thing carries the number itself, and it is no default.
    pub set: bool,
    /// What counts: claims and thoughts by the number of their label, starred rules oldest first.
    pub live: Vec<RecordId>,
    /// The thoughts nobody touched for too many runs. They still stand, outside the count, and a
    /// refusal says how many: a bot could not tell a small room from one that emptied itself.
    pub quiet: Vec<RecordId>,
}

impl Room {
    pub fn over(&self) -> bool {
        self.live.len() > self.limit
    }

    /// **The room as `record` finds it, when it takes a place there and none is left**: `self` is
    /// the room with the write in it, under the limit the write is held to, and `stood` is what
    /// counted before. A claim that had its place keeps it, so a thing over its limit can still be
    /// edited.
    pub(super) fn full_for(mut self, stood: &[RecordId], record: &RecordId) -> Option<Room> {
        let place = self.live.iter().position(|live| live == record)?;
        if stood.contains(record) || !self.over() {
            return None;
        }
        self.live.remove(place);
        Some(self)
    }
}

impl State {
    /// **The moment before which a thought on `thing` has gone quiet**: the start of the run that
    /// is as many runs back as a thought may go untouched, and none before there were that many.
    /// **Runs are counted and never days**, so a worker that boots once per task and an assistant
    /// that boots once a day each age at their own pace.
    pub fn quiet_before(&self, thing: &ObjectId, runs: &sessions::State) -> Option<Timestamp> {
        let own = self.limit(thing, memory::THOUGHT_AGES_AFTER_RUNS, 1);
        let starts = runs.starts(self.survivor(thing));
        let back = own.unwrap_or(memory::AGES_AFTER_RUNS) - 1;
        starts.get(back).copied()
    }

    /// A claim as a refusal shows it, its links under the names they wear now.
    pub(super) fn shown(&self, record: &RecordId) -> Option<Fact> {
        let mut fact = self.fact(record)?;
        memory::mention::serve_read(self, [&mut fact]);
        Some(fact)
    }

    pub(super) fn all_shown(&self, records: &[RecordId]) -> Vec<Fact> {
        let shown = records.iter().filter_map(|record| self.shown(record));
        shown.collect()
    }

    /// **A limit the thing carries itself.** A value that is no whole number of `least` or more
    /// reads as none, so a mistyped one never makes a thing unwritable or a bot boot with nothing.
    pub fn limit(&self, thing: &ObjectId, key: &str, least: usize) -> Option<usize> {
        let value = self.served_value(self.survivor(thing), key)?;
        value.trim().parse().ok().filter(|limit| *limit >= least)
    }

    /// **The live claims of a thing**: the active ones that a read serves as its own. The review
    /// mark and a record jojobot wrote about an act of its own force no decision about what to
    /// keep, so they take no place.
    pub fn live_claims(&self, thing: &ObjectId) -> Vec<RecordId> {
        let ours = |record: &RecordId| {
            let written = self.streams_written_by(record);
            written
                .iter()
                .any(|(_, key)| capacity::takes_no_slot(&key.0))
        };
        let (own, _) = self.claims_on(thing);
        let live = own
            .into_iter()
            .filter(|(record, held)| held.claim.status == FactStatus::Active && !ours(record));
        live.map(|(record, _)| record.clone()).collect()
    }

    /// **The claims a thing holds of the ones it may**, or none for a thing that is not bound. A
    /// thread is bound without a number of its own.
    pub fn claim_room(&self, thing: &ObjectId) -> Option<Room> {
        self.claim_room_as(thing, EntityKind::from_token(&self.object(thing)?.kind.0))
    }

    /// [`Self::claim_room`], were the thing of this kind.
    pub(super) fn claim_room_as(&self, thing: &ObjectId, kind: Option<EntityKind>) -> Option<Room> {
        let own = self.limit(thing, capacity::RECORD_CAPACITY, 1);
        let thread = kind == Some(EntityKind::THREAD);
        Some(Room {
            limit: own.or(thread.then_some(capacity::THREAD_RECORDS))?,
            set: own.is_some(),
            live: self.live_claims(thing),
            quiet: Vec::new(),
        })
    }

    /// **The thoughts a thing holds of the ones it may**, or none for a thing that carries no
    /// number. A thought last touched before `quiet_before` is outside the count.
    pub fn thought_room(
        &self,
        thing: &ObjectId,
        runs: &RunBots,
        quiet_before: Option<Timestamp>,
    ) -> Option<Room> {
        let limit = self.limit(thing, THOUGHT_CAPACITY, 0)?;
        let (quiet, live) = self.thoughts(thing, runs, quiet_before);
        Some(Room {
            limit,
            set: true,
            live,
            quiet,
        })
    }

    /// The live thoughts of a thing: the quiet ones, and the ones that count.
    pub(super) fn thoughts(
        &self,
        thing: &ObjectId,
        runs: &RunBots,
        quiet_before: Option<Timestamp>,
    ) -> (Vec<RecordId>, Vec<RecordId>) {
        let mut thoughts = self.live_claims(thing);
        thoughts.retain(|record| {
            let held = self.record(record);
            held.is_some_and(|held| self.is_thought(thing, held, runs))
        });
        // A claim with no recorded moment is never quiet: that is no evidence of its age.
        let quiet = |record: &RecordId| {
            let touched = self.last_touched(record).zip(quiet_before);
            touched.is_some_and(|(at, before)| at < before)
        };
        thoughts.into_iter().partition(quiet)
    }

    /// **The starred rules of a bot, of the seats its boot has**, or none for a thing that is no
    /// bot. A bot over its seats, as an old store may hold one, boots with the newest: a store may
    /// serve claims by the text of their ids, where `f9` comes after `f118`, so age decides.
    pub fn star_room(&self, bot: &ObjectId) -> Option<Room> {
        if !self.is_a_bot(bot) {
            return None;
        }
        let own = self.limit(bot, RULE_SEATS, 1);
        // Only a claim that wrote the key can be starred, so only that one is served whole.
        let starred = |record: &RecordId| {
            let written = self.streams_written_by(record);
            written.iter().any(|(_, key)| key.0 == "starred")
        };
        let (claims, _) = self.claims_on(bot);
        let claims = claims.into_iter().filter(|(record, _)| starred(record));
        let mut rules: Vec<_> = claims
            .filter_map(|(record, _)| Some((record, self.fact(record)?)))
            .filter(|(_, rule)| review::is_rule(rule) && seats::is_starred(&rule.fields))
            .collect();
        rules.sort_by(|(_, a), (_, b)| seats::by_age(a, b));
        Some(Room {
            limit: own.unwrap_or(crate::text::CARRIED_RULES),
            set: own.is_some(),
            live: rules
                .into_iter()
                .map(|(record, _)| record.clone())
                .collect(),
            quiet: Vec::new(),
        })
    }

    pub(super) fn is_a_bot(&self, thing: &ObjectId) -> bool {
        self.object(self.survivor(thing))
            .is_some_and(|body| body.kind.0 == "bot")
    }

    /// **Whether a claim is a thought of `thing`**: it draws a connection, and no other bot wrote it.
    pub(super) fn is_thought(&self, thing: &ObjectId, held: &Record, runs: &RunBots) -> bool {
        let connection = EdgeShape::Connection.as_token();
        let edge = held.claim.edge.as_ref();
        edge.is_some_and(|(shape, _)| shape == connection)
            && !self.is_another_bots(thing, held, runs)
    }

    /// **Whether a bot other than `thing` wrote a claim on it.** A claim no bot is known to have
    /// written is the thing's own. So is every claim on a thing that is no bot, whoever wrote it:
    /// what is set there binds them all.
    pub(super) fn is_another_bots(&self, thing: &ObjectId, held: &Record, runs: &RunBots) -> bool {
        let another = |writer: ObjectId| self.survivor(&writer) != self.survivor(thing);
        self.is_a_bot(thing) && self.writer_of(held, runs).is_some_and(another)
    }

    /// **The bot that wrote a claim first**: the one its first write names, by the id it is filed
    /// under or as a handle, else the one its run belongs to. A run no bot is known by names nobody.
    /// A rename never changes the id, so that is looked up first.
    pub(super) fn writer_of(&self, held: &Record, runs: &RunBots) -> Option<ObjectId> {
        let bot = match &held.first_writer {
            Some(Actor::Bot(bot)) => bot,
            _ => runs.get(held.first_run.as_ref()?)?,
        };
        let filed = ObjectId(bot.0.clone());
        match self.object(&filed) {
            Some(_) => Some(filed),
            None => self.resolve(bot.as_str()).cloned(),
        }
    }

    /// **How long a thought is and the cap it is over.** A thought is a pointer, and details left
    /// out of the count would be the way to fit a whole state under a short line. The default cap
    /// is part of what a capacity means, so a thing with neither number is not capped.
    pub(super) fn over_its_cap(
        &self,
        thing: &ObjectId,
        claim: &ClaimBody,
    ) -> Option<(usize, usize)> {
        let of_a_room = || {
            let room = self.limit(thing, THOUGHT_CAPACITY, 0);
            room.map(|_| memory::DEFAULT_THOUGHT_BODY_CAP)
        };
        let cap = self.limit(thing, THOUGHT_BODY_CAP, 0).or_else(of_a_room)?;
        let details = claim.details.iter().map(|details| details.chars().count());
        let len = claim.content.chars().count() + details.sum::<usize>();
        (len > cap).then_some((len, cap))
    }

    /// **When a claim was last touched**: the newest moment the store took in a
    /// write of the claim, of any kind: its creation, a revision or a field.
    /// It is never the day the claim is recorded on, which answers another question.
    /// A claim with no recorded write moment is never quiet.
    pub fn last_touched(&self, record: &RecordId) -> Option<Timestamp> {
        let written = self.streams_written_by(record).into_iter();
        written
            .filter_map(|stream| self.streams.get(&stream))
            .flatten()
            .filter(|write| &write.record == record)
            .filter_map(|write| write.written_at)
            .chain(self.records.get(record).and_then(|held| held.written_at))
            .max()
    }
}

impl Memory {
    /// [`State::thought_room`], for a read. **A read knows only a writer the claim's first write
    /// names**: a claim whose bot is told by its run alone counts here, and not for a write.
    pub fn thought_room(&self, thing: &ObjectId) -> Option<Room> {
        let quiet_before = self.claims.quiet_before(thing, &self.sessions);
        self.claims
            .thought_room(thing, &RunBots::new(), quiet_before)
    }
}

#[cfg(test)]
mod tests;
