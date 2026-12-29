//! **One change to what jojobot knows**: the State before it and the State with it, held together
//! while it is decided.
//!
//! **A rule compares the two, and an answer is read off the two.** So no caller works out ahead
//! what a write would leave, and none reads back afterwards what it left. A change that is refused
//! is dropped whole: nothing was saved. A turn may hold several edits, and each sees the ones
//! before it.

use std::collections::BTreeMap;
use std::sync::Arc;

use jiff::{Timestamp, civil::Date};

use super::capture_write::BOTLESS_ACTOR;
use super::import::live;
use super::job::{self, BootMeasure, CaptureJob};
use super::prepare::{self, limits};
use super::{ClaimEvent, FieldValue, KeyId, RunBots, State};
use crate::actor::Actor;
use crate::attention::{self, DUE_ON, FallsDue};
use crate::log::projection::{Member, Memory};
use crate::log::sessions;
use crate::log::{Event, ObjectId, RecordId, RunId};
use crate::memory::bot_request::{self, GENERATION};
use crate::memory::{
    self, EntityId, FactAddress, FactPatch, FactStatus, MemoryError, WriteClass, mention,
};

mod code;
mod engine;
mod journal;
mod laid;
mod mail;
mod rules;
mod runs;
mod start;
#[cfg(test)]
pub(super) mod testing;
mod thing;
mod wrap;
pub use code::{Asked, Word, challenge_of};
pub use journal::{Said, Told};
use laid::Laid;
use rules::Rules;
pub(super) use rules::fits_an_answer;
pub use runs::Counted;
pub use start::*;
pub use wrap::Wrapped;

/// A thing's fields, as the rules read them.
pub type Fields = BTreeMap<String, String>;

/// A place in a change: see [`Turn::mark`].
pub struct Mark(State, sessions::State, Change);

/// What a change leaves to save.
#[derive(Clone, Default)]
pub(super) struct Change {
    pub(super) events: Vec<Event<ClaimEvent>>,
    /// The mail in it, what it does to runs, what a run forgets it was taught, and the attempt of
    /// an app it is.
    pub(super) beside: Vec<Member>,
    /// The call answers as landed when it changes nothing, so it spends its request id.
    pub(super) spends_unchanged: bool,
}

/// See the module's words.
pub struct Turn<'a> {
    /// Every family as it stands, before this change.
    pub before: &'a Memory,
    /// What is known with this change.
    pub now: State,
    /// Every run with this change.
    pub runs: sessions::State,
    /// Who changes it, in which run, and when.
    pub by: Actor,
    pub run: Option<RunId>,
    pub at: Timestamp,
    /// The day it is where the change is made.
    pub day: Date,
    /// Whether the last act moved a day that jojobot works out.
    worked_out: bool,
    /// The actor as the log files it: a bot by its permanent id.
    filed: Actor,
    pub(super) job: CaptureJob,
    draw: Draw,
    /// The words of the other claims this write holds, such as the sections of one put.
    pub(super) beside: Vec<String>,
    /// Whether a person is told of new mail by a push.
    pushes: bool,
    pub(super) change: Change,
}

/// **In whose voice a claim is written**, which says what is asked of it.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Voice {
    Caller,
    /// The first claim of a thing this change makes, judged as part of making it. Its writer is
    /// told by its run alone, so a thing jojobot makes for a bot is not that bot's for good.
    First,
    /// The settings of a record the build supplies, which a caller cannot write itself.
    Supply,
    /// The engine's own record of an act.
    Engine,
    /// The claim that records a restore. Its reason is stored as the caller sent it, so no name
    /// in the words is bound.
    AsSaid,
}

/// Where the key of a new thing comes from.
pub(super) type Draw = Arc<dyn Fn() -> String + Send + Sync>;

/// **The account a retraction of the claim at `address` writes**, or the refusal of a claim that
/// cannot be taken back.
pub(super) fn retraction_account(
    state: &State,
    address: &str,
    reason: Option<&str>,
    day: Date,
) -> Result<FactPatch, MemoryError> {
    let target = state.fact(&prepare::patch::located(state, address)?);
    let gone = || prepare::patch::unknown_claim(state, address);
    memory::retraction_of(&target.ok_or_else(gone)?, reason, day)
}

impl<'a> Turn<'a> {
    pub(super) fn new(
        before: &'a Memory,
        by: Actor,
        run: Option<RunId>,
        at: Timestamp,
        job: CaptureJob,
        draw: Draw,
        pushes: bool,
    ) -> Self {
        let now = before.claims.clone();
        let filed = |bot: &EntityId| {
            let id = ObjectId(bot.0.clone());
            let object = match now.object(&id) {
                Some(_) => Some(now.survivor(&id).clone()),
                None => now.resolve(bot.as_str()).cloned(),
            };
            object.map(|object| Actor::Bot(EntityId(object.0)))
        };
        // What jojobot writes inside a bot's run stays jojobot's own.
        let filed = by.bot().and_then(filed).unwrap_or_else(|| by.clone());
        let runs = before.sessions.clone();
        Turn {
            before,
            now,
            runs,
            by,
            run,
            at,
            day: at.to_zoned(jiff::tz::TimeZone::UTC).date(),
            worked_out: false,
            filed,
            job,
            draw,
            beside: Vec::new(),
            pushes,
            change: Change::default(),
        }
    }

    /// The memory with this change.
    pub fn held(&self) -> Arc<Memory> {
        Arc::new(Memory {
            claims: self.now.clone(),
            sessions: self.runs.clone(),
            ..self.before.clone()
        })
    }

    /// The bot that makes the change, when one does.
    pub fn bot(&self) -> Option<&EntityId> {
        self.by.bot()
    }

    /// Make events another decision admitted part of this change.
    pub(super) fn push(&mut self, events: Vec<Event<ClaimEvent>>) {
        for event in events {
            self.now.apply(&event);
            self.change.events.push(event);
        }
    }

    /// Make what a decision admitted part of this change, under who makes it.
    pub(super) fn admit(&mut self, payloads: Vec<ClaimEvent>) {
        let event = |mut payload| {
            if let ClaimEvent::RecordCreated { claim, .. } = &mut payload {
                claim.inserted_at.get_or_insert(self.at);
            }
            Event {
                actor: Some(self.filed.clone()),
                run: self.run.clone(),
                occurred_at: Some(self.at),
                ..live(payload, self.at, None)
            }
        };
        let events = payloads.into_iter().map(event).collect();
        self.push(events);
    }

    /// The claim `record` holds, as a reader is served it.
    pub fn fact(&self, record: &RecordId) -> Result<memory::Fact, MemoryError> {
        let held = self.now.fact(record);
        let mut fact = held.ok_or_else(|| MemoryError::Store("no claim is held".into()))?;
        mention::rendered_fact_after(&self.now, &mut fact);
        Ok(fact)
    }

    /// Where the change stands, to come back to.
    pub fn mark(&self) -> Mark {
        Mark(self.now.clone(), self.runs.clone(), self.change.clone())
    }

    /// Drop what was decided since `mark`.
    pub fn back_to(&mut self, Mark(now, runs, change): &Mark) {
        self.now = now.clone();
        self.runs = runs.clone();
        self.change = change.clone();
    }

    /// The bot of each run that first wrote a claim on `home`, and of this one.
    pub(super) fn runs(&self, home: &EntityId) -> RunBots {
        let home = self.now.resolve(home.as_str());
        let mut runs = home.map_or_else(Default::default, |home| self.now.first_runs_on(home));
        runs.extend(self.run.clone());
        job::run_bots(self.before, runs)
    }

    /// **Edit one claim.** Answers where the claim is.
    pub fn edit(
        &mut self,
        address: &FactAddress,
        patch: FactPatch,
    ) -> Result<RecordId, MemoryError> {
        self.numbered(|turn| turn.lay(Voice::Caller, &address.home, Some(address), patch))
    }

    /// **Say something new about a thing.**
    pub fn capture(&mut self, thing: &EntityId, said: FactPatch) -> Result<RecordId, MemoryError> {
        self.new_claim(Voice::Caller, thing, said)
    }

    /// Something new about a thing, said in `voice`.
    pub(super) fn new_claim(
        &mut self,
        voice: Voice,
        thing: &EntityId,
        said: FactPatch,
    ) -> Result<RecordId, MemoryError> {
        let filed = self.filed.clone();
        if voice == Voice::First && self.run.is_some() {
            self.filed = Actor::System(BOTLESS_ACTOR.into());
        }
        let record = self.numbered(|turn| turn.lay(voice, thing, None, said));
        self.filed = filed;
        record
    }

    /// **A turn of a loop**: what was said of it, and the schedule worked out from the claim that
    /// says it. They are one act, so the day moves once, on the schedule, and what was said keeps
    /// who backs it.
    pub fn check_in(
        &mut self,
        thing: &EntityId,
        said: FactPatch,
        schedule: impl FnOnce(Option<FactAddress>) -> FactPatch,
    ) -> Result<RecordId, MemoryError> {
        let said = self.numbered(|turn| {
            let said = turn.lay(Voice::Caller, thing, None, said)?;
            let source = turn.now.fact(&said).map(|fact| fact.address());
            turn.lay(Voice::Caller, thing, None, schedule(source))?;
            Ok(said)
        });
        self.worked_out = false;
        said
    }

    /// **A claim that moves a day jojobot works out is an inference**, and a provenance that the
    /// write rule refuses stands only when the claim moves one. Which it is shows after the write,
    /// so `write` is asked again, as an inference. Refused then too, or no day moved, it answers the
    /// first refusal: what the caller sent. Answers the claim, and whether it moved one.
    pub fn sourced(
        &mut self,
        mut write: impl FnMut(&mut Self, bool) -> Result<RecordId, MemoryError>,
    ) -> Result<(RecordId, bool), MemoryError> {
        let start = self.mark();
        let refused = match write(self, false) {
            Ok(record) if !self.worked_out => return Ok((record, false)),
            Err(no) if !no.is("UnsourcedObservation") && !no.is("UnconfirmedPromotion") => {
                return Err(no);
            }
            first => first.err(),
        };
        self.back_to(&start);
        match (write(self, true), refused) {
            (record, Some(refused)) if record.is_err() || !self.worked_out => Err(refused),
            (record, _) => Ok((record?, true)),
        }
    }

    /// **The day a thing falls due moves with the keys it is worked out from**: an act that writes
    /// one of them since the event `from` leaves the day on the same claim, or takes off a day that
    /// nothing sets any more.
    fn falls_due(&mut self, was: &State, from: usize) -> Result<(), MemoryError> {
        self.worked_out = false;
        let read = attention::read_keys();
        let finishes = |subject: &ObjectId, key: &str| {
            key == memory::kinds::STATUS
                && memory::kinds::holds_columns(self.now.called(subject).kind_token())
        };
        let mut wrote = self.change.events[from..].iter().rev();
        let Some((record, home)) = wrote.find_map(|event| match &event.payload {
            ClaimEvent::FieldWritten {
                record,
                subject,
                key,
                class,
                ..
            } => ((read.contains(key.0.as_str()) || finishes(subject, &key.0))
                && memory::reaches_the_thing(*class))
            .then(|| (record.clone(), subject.clone())),
            _ => None,
        }) else {
            return Ok(());
        };
        let thing = self.now.called(&home);
        let (before, after) = (was.fields_read(&home), self.now.fields_read(&home));
        let words = self
            .now
            .fields_of(&EntityId(memory::INSTANCE_RECORD.into()));
        let day = attention::day_held_after(
            thing.kind_token(),
            &before,
            &after,
            &words.unwrap_or_default(),
            self.day,
        );
        match day {
            day if day == attention::day_held(&before) => {}
            Some(day) => {
                self.worked_out = attention::falls_due(&after) == Some(FallsDue::OnASchedule);
                let held = prepare::patch::held_classes(&self.now, &record).remove(DUE_ON);
                let class = held.filter(|class| memory::reaches_the_thing(*class));
                let class = class.unwrap_or(WriteClass::Sets);
                self.write_key(record, home, DUE_ON, class, day.to_string());
            }
            None => {
                if let Some(held) = self.now.backing_of(&thing)?.remove(DUE_ON) {
                    let at = FactAddress::new(thing, held.fact);
                    let clear = FactPatch {
                        clear_fields: vec![DUE_ON.into()],
                        ..Default::default()
                    };
                    self.lay(Voice::Caller, &at.home, Some(&at), clear)?;
                }
            }
        }
        Ok(())
    }

    /// A key that jojobot works out, on the claim `record`.
    fn write_key(
        &mut self,
        record: RecordId,
        subject: ObjectId,
        key: &str,
        class: WriteClass,
        value: String,
    ) {
        let key = KeyId(key.into());
        self.admit(vec![ClaimEvent::FieldWritten {
            ordinal: self.now.next_ordinal(&subject, &key),
            record,
            subject,
            key,
            class,
            write: FieldValue::Set(value),
            targets: Vec::new(),
        }]);
    }

    /// **One act, the day its thing falls due, and the number of each request it changes.** The app
    /// of a request acts on a new number alone, so a spec that changed takes the next one, and so
    /// does a number that fell with a claim taken back. It is one past the highest ever written, so
    /// no number names two specs.
    pub(super) fn numbered<T>(
        &mut self,
        act: impl FnOnce(&mut Self) -> Result<T, MemoryError>,
    ) -> Result<T, MemoryError> {
        let (was, from) = (self.now.clone(), self.change.events.len());
        let done = act(self)?;
        self.falls_due(&was, from)?;
        let touched = self.change.events[from..]
            .iter()
            .filter_map(|event| match &event.payload {
                ClaimEvent::RecordCreated { record, claim }
                | ClaimEvent::RecordRevised { record, claim } => {
                    let home = self.now.survivor(&claim.home).clone();
                    Some((home, (record.clone(), claim.recorded_at)))
                }
                _ => None,
            });
        let touched: BTreeMap<_, _> = touched.collect();
        for (home, (record, day)) in touched {
            let handle = self.now.called(&home);
            if !bot_request::is_request(&handle) {
                continue;
            }
            let key = KeyId(GENERATION.into());
            let read = |value: &str| value.trim().parse::<u64>().ok();
            let (spec, number) = (
                |state: &State| bot_request::spec_of(&state.fields(&home, &state.declared_types())),
                |state: &State| read(&state.served_value(&home, GENERATION)?),
            );
            if spec(&was) == spec(&self.now) && number(&self.now) >= number(&was) {
                continue;
            }
            let written = self.now.key_writes_of(&home, &key).into_iter();
            let highest = written.filter_map(|write| read(&write.value?)).max();
            let next = (highest.unwrap_or(0) + 1).to_string();
            let live = |held: &super::Record| held.claim.status == FactStatus::Active;
            if self.now.record(&record).is_some_and(live) {
                self.write_key(record, home, GENERATION, WriteClass::Sets, next);
                continue;
            }
            let own = std::collections::BTreeSet::from([GENERATION.to_string()]);
            let words = format!("Set generation on @{handle}.");
            let account = FactPatch {
                fields: BTreeMap::from([(GENERATION.to_string(), next)]),
                sets: own.clone(),
                derived: own,
                ..FactPatch::about(words, day)
            };
            self.lay(Voice::Engine, &handle, None, account)?;
        }
        Ok(done)
    }

    /// **Take a claim back**: it is archived, and a dated account of why is written beside it.
    /// Answers where the two are.
    pub fn retract(
        &mut self,
        address: &FactAddress,
        reason: Option<&str>,
        day: Date,
    ) -> Result<(RecordId, RecordId), MemoryError> {
        let reason = mention::prepared_reason(&self.now, reason, true)?;
        let named = address.to_string();
        let mut account = retraction_account(&self.now, &named, reason.as_deref(), day)?;
        let taken_back = account.fields.remove(memory::RETRACTS).unwrap_or(named);
        let status = Some(FactStatus::Archived);
        self.numbered(|turn| {
            let archive = FactPatch {
                status,
                ..Default::default()
            };
            let retracted = turn.lay(Voice::Engine, &address.home, Some(address), archive)?;
            let thing = turn.fact(&retracted)?.home;
            let record = turn.lay(Voice::Engine, &thing, None, account)?;
            // The account is jojobot's, and the reason in it is as long as the caller made it.
            let size = turn.job.size.clone();
            fits_an_answer(size.as_ref(), &turn.now, &turn.fact(&record)?, None)?;
            let home = turn
                .now
                .record(&record)
                .expect("the account stands")
                .claim
                .home
                .clone();
            let (own, retracts) = (WriteClass::Own, memory::RETRACTS);
            turn.write_key(record.clone(), home, retracts, own, taken_back);
            Ok((retracted, record))
        })
    }

    /// **One write of a claim**: what is said, bound to the things it names, laid over the claim
    /// at `held` or over a new one of `thing`, and every rule asked of the result. Answers where
    /// the claim is.
    fn lay(
        &mut self,
        voice: Voice,
        thing: &EntityId,
        held: Option<&FactAddress>,
        mut patch: FactPatch,
    ) -> Result<RecordId, MemoryError> {
        if voice != Voice::Supply {
            memory::owned::refuse_overlay_keys(&patch)?;
        }
        memory::refuses_a_sent_mark(&patch.fields)?;
        let worn = self.now.canonical_handle(thing.as_str());
        let thing = &worn.filter(|_| held.is_none()).unwrap_or(thing.clone());
        if voice != Voice::AsSaid {
            let beside: Vec<&str> = self.beside.iter().map(String::as_str).collect();
            patch = mention::prepare_said(&self.now, thing, held, patch, &beside)?;
        }
        patch.session = self.run.as_ref().map(|run| run.0.clone());
        let engine = matches!(voice, Voice::Engine | Voice::AsSaid);
        // The engine archives a claim only as its caller may; what it says itself is its own.
        let by_caller = !matches!(self.by, Actor::System(_)) && (held.is_some() || !engine);
        let (was, declared) = (self.now.clone(), self.now.declared_types());
        let (at, fresh) = ((thing, held), job::fresh_record());
        let laid = Laid::over(&was, &declared, at, fresh, patch, by_caller)?;
        let quiet_before = was.quiet_before(&laid.home, &self.before.sessions);
        self.admit(laid.events.clone());
        let given_up = Rules {
            was: &was,
            now: &self.now,
            declared: &declared,
            runs: &self.runs(&laid.handle),
            quiet_before,
            by: &self.by,
            laid: &laid,
            size: self.job.size.as_ref(),
            engine,
            creating: voice == Voice::First,
        }
        .hold()?;
        self.admit(given_up.into_iter().collect());
        Ok(laid.record)
    }

    /// **What this turn writes was stored before**, so no write of it is measured. A copy names
    /// the record it came from and is a little longer than that record.
    pub fn writes_back_what_was_stored(&mut self) {
        let fits = crate::log::claims::prepare::limits::ClaimSize {
            size: 0,
            room: 0,
            row: None,
        };
        self.job.size = Arc::new(move |_, _, _| Some(fits.clone()));
    }

    /// The words of every claim this write is about to hold, so that each is read beside the rest.
    pub fn holds_together(&mut self, words: Vec<String>) {
        self.beside = words;
    }

    /// **The record that holds the instance's settings stays as it is**: its handle, its place,
    /// live, and no merge in either direction. Asked once of the whole change, so no verb and no
    /// app event is a way round it. A restore of it passes.
    pub(super) fn settings_record_stays(&self) -> Result<(), MemoryError> {
        let (was, now) = (&self.before.claims, &self.now);
        let Some(record) = was.settings_record() else {
            return Ok(());
        };
        let parent = |state: &State| state.object(record).and_then(|body| body.parent.clone());
        let archived = |state: &State| state.object(record).is_some_and(|body| body.archived);
        let stays = was.handle(record) == now.handle(record)
            && parent(was) == parent(now)
            && (archived(was) || !archived(now))
            && now.survivor(record) == record
            && was.folded_into(record).count() == now.folded_into(record).count();
        if stays {
            return Ok(());
        }
        let handle = was
            .handle(record)
            .unwrap_or_else(|| EntityId(memory::INSTANCE_RECORD.into()));
        let say = format!(
            "'{handle}' holds the instance's settings, so it is not renamed, moved under a \
             thing, merged or archived"
        );
        Err(memory::decline("SettingsRecordStays", &handle, say).into())
    }

    /// **No bot grows past what a start can carry**, asked once of the whole change.
    pub(super) fn starts_still_fit(&self) -> Result<(), MemoryError> {
        let measure: Option<&BootMeasure> = self.job.boot.as_deref();
        measure
            .and_then(|measure| {
                limits::refuses_boot(self.before, &self.change.events, self.at, measure)
            })
            .map_or(Ok(()), Err)
    }
}

#[cfg(test)]
mod due_tests;
#[cfg(test)]
mod numbered_tests;
#[cfg(test)]
mod voice_tests;
