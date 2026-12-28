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
use super::lease_home::renewal_moment;
use super::prepare::{self, limits};
use super::{ClaimEvent, FieldValue, KeyId, Reads, State};
use crate::actor::Actor;
use crate::attention::DUE_ON;
use crate::log::projection::{FamilyImage, FamilyView, Member};
use crate::log::sessions;
use crate::log::{Event, ObjectId, RecordId, RunId};
use crate::memory::bot_request::{self, GENERATION};
use crate::memory::{
    self, EntityId, FactAddress, FactPatch, FactStatus, Guarded, MemoryError, NewFact, mention,
    types::DeclaredType,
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
    /// The role claims in it, which a newer heartbeat can still refuse, and the moment of a
    /// renewal, which the heartbeat home keeps (rule 743).
    pub(super) leases: Vec<(EntityId, Fields)>,
    pub(super) renewal: Option<String>,
    /// The role a merge folded, whose lease ends with it.
    pub(super) folded_role: Option<EntityId>,
    /// The call answers as landed when it changes nothing, so it spends its request id.
    pub(super) spends_unchanged: bool,
}

/// See the module's words.
pub struct Turn<'a> {
    /// Every family as it stands, before this change.
    pub before: FamilyView<'a>,
    /// What is known with this change.
    pub now: State,
    /// Every run with this change.
    pub runs: sessions::State,
    /// Who changes it, in which run, and when.
    pub by: Actor,
    pub run: Option<RunId>,
    pub at: Timestamp,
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

/// Where the key of a new thing comes from.
pub(super) type Draw = Arc<dyn Fn() -> String + Send + Sync>;

fn unblocked<T>(guarded: Guarded<T>) -> Result<T, MemoryError> {
    match guarded {
        Guarded::Written(written) => Ok(written),
        Guarded::Blocked {
            attempted,
            candidates,
        } => Err(MemoryError::Blocked {
            attempted,
            candidates,
        }),
    }
}

/// **The account a retraction of the claim at `address` writes**, or the refusal of a claim that
/// cannot be taken back.
pub(super) fn retraction_account(
    state: &State,
    address: &str,
    reason: Option<&str>,
    day: Date,
) -> Result<NewFact, MemoryError> {
    let target = state.fact(&prepare::patch::located(state, address)?);
    let gone = || prepare::patch::unknown_claim(state, address);
    memory::retraction_of(&target.ok_or_else(gone)?, reason, day)
}

impl<'a> Turn<'a> {
    pub(super) fn new(
        before: FamilyView<'a>,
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
            filed,
            job,
            draw,
            beside: Vec::new(),
            pushes,
            change: Change::default(),
        }
    }

    /// The memory with this change.
    pub fn held(&self) -> FamilyImage {
        let mut held = self.before.to_owned();
        (held.claims, held.sessions) = (self.now.clone(), self.runs.clone());
        held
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
        mention::rendered_fact_after(&self.now, &mut fact)?;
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

    /// **The moment before which a thought on `bot` has gone quiet**, by the runs it began since.
    /// None for a thing with no room.
    fn quiet_before(&self, bot: &EntityId) -> Option<Timestamp> {
        let fields = Reads::fields_from(&self.now, bot).ok()?;
        limits::whole(&fields, memory::THOUGHT_CAPACITY)?;
        let starts = self.before.sessions.starts(self.now.resolve(bot.as_str())?);
        memory::aging_cutoff(&starts, memory::ages_after_runs_of(&fields))
    }

    /// The bot of each run that first wrote a claim on `home`, and of this one.
    pub(super) fn runs(&self, home: &EntityId) -> BTreeMap<RunId, EntityId> {
        let mut runs = self.now.first_runs_on(home.as_str());
        runs.extend(self.run.clone());
        job::run_bots(&self.before, runs)
    }

    /// **Edit one claim**: what was sent, bound to the things it names and laid over the claim as
    /// it stands. Answers where the claim is.
    pub fn edit(
        &mut self,
        address: &FactAddress,
        patch: FactPatch,
    ) -> Result<RecordId, MemoryError> {
        self.numbered(|turn| turn.lay(address, patch, false))
    }

    /// **One act, and the number of each request it changes.** The app of a request acts on a new
    /// number alone, so a spec that changed takes the next one, and so does a number that fell with
    /// a claim taken back. It is one past the highest ever written, so no number names two specs.
    pub(super) fn numbered<T>(
        &mut self,
        act: impl FnOnce(&mut Self) -> Result<T, MemoryError>,
    ) -> Result<T, MemoryError> {
        let (was, from) = (self.now.clone(), self.change.events.len());
        let done = act(self)?;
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
                self.admit(vec![ClaimEvent::FieldWritten {
                    record,
                    ordinal: self.now.next_ordinal(&home, &key),
                    subject: home,
                    key,
                    class: memory::WriteClass::Sets,
                    write: FieldValue::Set(next),
                    targets: Vec::new(),
                }]);
                continue;
            }
            let own = std::collections::BTreeSet::from([GENERATION.to_string()]);
            let words = format!("Set generation on @{handle}.");
            let account = NewFact {
                fields: BTreeMap::from([(GENERATION.to_string(), next)]),
                sets: own.clone(),
                derived: own,
                ..NewFact::about(handle, words, day)
            };
            self.write(account, true, false)?;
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
            let retracted = turn.lay(address, archive, true)?;
            let record = turn.write(account, true, false)?;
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
            let key = KeyId(memory::RETRACTS.to_string());
            turn.admit(vec![ClaimEvent::FieldWritten {
                record: record.clone(),
                ordinal: turn.now.next_ordinal(&home, &key),
                subject: home,
                key,
                class: memory::WriteClass::Own,
                write: FieldValue::Set(taken_back),
                targets: Vec::new(),
            }]);
            Ok((retracted, record))
        })
    }

    /// **The day a thing falls due is taken off the claim that holds it**, when nothing on the
    /// thing sets one any more.
    pub fn clear_due(&mut self, thing: &EntityId) -> Result<(), MemoryError> {
        let backing = Reads::backing_from(&self.now, thing)?;
        let Some(held) = backing.get(DUE_ON) else {
            return Ok(());
        };
        let carrier = FactAddress::new(thing.clone(), held.fact.clone());
        let clear_fields = vec![DUE_ON.to_string()];
        self.edit(
            &carrier,
            FactPatch {
                clear_fields,
                ..Default::default()
            },
        )
        .map(|_| ())
    }

    fn lay(
        &mut self,
        address: &FactAddress,
        patch: FactPatch,
        engine: bool,
    ) -> Result<RecordId, MemoryError> {
        memory::owned::refuse_overlay_keys_in_patch(&patch)?;
        let mut patch = unblocked(mention::prepare_edit(&self.now, address, patch)?)?;
        patch.aged_before = patch
            .aged_before
            .or_else(|| self.quiet_before(&address.home));
        patch.session = self.run.as_ref().map(|run| run.0.clone());
        self.change.renewal = renewal_moment(&patch).or(self.change.renewal.take());
        if patch.role_move.is_none() {
            self.leases(&address.home, &patch.fields);
        }
        let declared = self.now.declared_types();
        let laid = Laid::over(&self.now, &declared, address, patch, self.by_caller())?;
        self.put(laid, &declared, engine, false)
    }

    fn by_caller(&self) -> bool {
        !matches!(self.by, Actor::System(_))
    }

    /// Put a claim's write on the State and ask every rule of the result.
    fn put(
        &mut self,
        laid: Laid,
        declared: &[DeclaredType],
        engine: bool,
        creating: bool,
    ) -> Result<RecordId, MemoryError> {
        let was = self.now.clone();
        self.admit(laid.events.clone());
        let given_up = Rules {
            was: &was,
            now: &self.now,
            declared,
            runs: &self.runs(&laid.handle),
            by: &self.by,
            laid: &laid,
            size: self.job.size.as_ref(),
            engine,
            creating,
        }
        .hold()?;
        self.admit(given_up.into_iter().collect());
        Ok(laid.record)
    }

    /// A write of a role's claim is asked of the heartbeat home before it is saved, unless nobody
    /// holds the role, as after this same change released it: no renewal is kept for it then.
    fn leases(&mut self, thing: &EntityId, fields: &Fields) {
        let held = |held: Fields| crate::session::role_state(Some(&held)).holder.is_some();
        if memory::role_named_by(thing).is_some()
            && Reads::fields_from(&self.now, thing).is_ok_and(held)
        {
            self.change.leases.push((thing.clone(), fields.clone()));
        }
    }

    /// **Say something new about a thing.**
    pub fn capture(&mut self, fact: NewFact) -> Result<RecordId, MemoryError> {
        memory::owned::refuse_overlay_keys(fact.fields.keys())?;
        self.numbered(|turn| turn.write(fact, false, false))
    }

    /// The first claim of a thing this change makes, judged as part of making it. Its writer is
    /// told by its run alone, so a thing jojobot makes for a bot is not that bot's for good.
    pub(super) fn first(&mut self, fact: NewFact) -> Result<RecordId, MemoryError> {
        memory::owned::refuse_overlay_keys(fact.fields.keys())?;
        let filed = self.filed.clone();
        if self.run.is_some() {
            self.filed = Actor::System(BOTLESS_ACTOR.into());
        }
        let first = self.numbered(|turn| turn.write(fact, false, true));
        self.filed = filed;
        first
    }

    /// The engine's own record of an act.
    pub(super) fn note(&mut self, fact: NewFact) -> Result<RecordId, MemoryError> {
        self.numbered(|turn| turn.write(fact, true, false))
    }

    /// The claim that records a restore. Its reason is stored as the caller sent it, so no name
    /// in the words is bound.
    pub(super) fn note_as_said(&mut self, fact: NewFact) -> Result<RecordId, MemoryError> {
        self.numbered(|turn| {
            let fact = turn.admitted(fact)?;
            turn.lay_new(fact, true, false)
        })
    }

    /// The settings of a record the build supplies, which a caller cannot write itself.
    fn supply(&mut self, fact: NewFact) -> Result<RecordId, MemoryError> {
        self.numbered(|turn| turn.write(fact, false, false))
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

    fn write(
        &mut self,
        fact: NewFact,
        engine: bool,
        creating: bool,
    ) -> Result<RecordId, MemoryError> {
        let fact = self.admitted(fact)?;
        let beside: Vec<&str> = self.beside.iter().map(String::as_str).collect();
        let fact = unblocked(mention::prepare_fact_beside(&self.now, fact, &beside)?)?;
        self.lay_new(fact, engine, creating)
    }

    /// A claim under the handle its subject wears, with the age it starts from, judged as sent.
    fn admitted(&self, mut fact: NewFact) -> Result<NewFact, MemoryError> {
        if let Some(subject) = self.now.canonical_handle(fact.subject.as_str()) {
            fact.subject = subject;
        }
        fact.aged_before = fact
            .aged_before
            .or_else(|| self.quiet_before(&fact.subject));
        memory::validate_new_fact_in(&self.now.kind_set(), &fact)?;
        Ok(fact)
    }

    fn lay_new(
        &mut self,
        fact: NewFact,
        engine: bool,
        creating: bool,
    ) -> Result<RecordId, MemoryError> {
        self.leases(&fact.subject, &fact.fields);
        let declared = self.now.declared_types();
        let by_caller = !engine && self.by_caller();
        let laid = Laid::new(&self.now, &declared, job::fresh_record(), fact, by_caller)?;
        self.put(laid, &declared, engine, creating)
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
mod numbered_tests;
