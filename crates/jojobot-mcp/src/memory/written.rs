//! **What every write of a claim shares**: the turn it is decided in, the rules about the thing it
//! is on, and the receipt, read off the State before the write and the State with it.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

use super::declined::TokenSlot;
use super::list_carry::PLAN_CARRY_DOMAIN;
use super::needs_override::lifting;
use super::placement_gate::DroppedKeys;
use super::reads_left::{BOARD_WORD_NOTE, REACH_NOTE};
use super::thing::Left;
use super::writing::{Halt, Writing};
use super::*;
use crate::answer::any;
use crate::answer::compose::Layer;
use crate::changed::{Changed, ReceiptChanges};
use crate::teaching::*;
use jojobot_domain::actor::Actor;
use jojobot_domain::attention;
use jojobot_domain::log::RecordId;
use jojobot_domain::log::RunId;
use jojobot_domain::log::claims::{self, Moment, State, turn::Mark, turn::Turn};
use jojobot_domain::log::watch::End;
use jojobot_domain::memory::done_gate::Override;
use jojobot_domain::memory::search::DocScan;
use jojobot_domain::memory::{FactId, authorship, capacity, kinds, review};

pub(super) type Fields = BTreeMap<String, String>;

/// What became of the keys a call sent on one claim.
#[derive(Clone, Default)]
pub(super) struct SentKeys {
    pub(super) dropped: DroppedKeys,
    pub(super) own: Vec<String>,
    pub(super) sets: Vec<String>,
    /// The keys sent with the value the build supplies, which the thing served before the write.
    pub(super) echoed: Vec<String>,
}

/// What a write left on one claim, and what its answer says besides.
pub(super) struct Written {
    pub(super) fact: Fact,
    pub(super) keys: SentKeys,
    /// What this verb adds to the answer, and to what jojobot worked out.
    pub(super) body: Map<String, Value>,
    pub(super) derived: Map<String, Value>,
    pub(super) warnings: Vec<Value>,
    pub(super) layers: Vec<Layer>,
    /// The thing a ticked entry points at.
    pub(super) links: Option<EntityId>,
    pub(super) new: bool,
    pub(super) checked_in: bool,
    pub(super) unstarred: bool,
}

impl Written {
    pub(super) fn of(fact: Fact) -> Self {
        Written {
            fact,
            keys: SentKeys::default(),
            body: Map::new(),
            derived: Map::new(),
            warnings: Vec::new(),
            layers: Vec::new(),
            links: None,
            new: false,
            checked_in: false,
            unstarred: false,
        }
    }
}

/// Why nothing was written: a rule's own refusal, or one that is said already.
pub(super) enum Refused {
    By(MemoryError),
    Said(Answer),
    /// A guard's answer that names what stopped the call. The count of writes tells it as an
    /// answer and not as a refusal ([`End`]).
    Blocked(Answer),
}

impl From<MemoryError> for Refused {
    fn from(refused: MemoryError) -> Self {
        Self::By(refused)
    }
}

impl claims::Refuses for Refused {
    fn end(&self) -> End {
        match self {
            Self::By(refused) => claims::Refuses::end(refused),
            Self::Said(_) => End::Refused,
            Self::Blocked(_) => End::Ok,
        }
    }
}

impl Refused {
    /// The answer of a refused `verb`.
    pub(super) fn halt(self, verb: &'static str, slot: Option<TokenSlot>) -> Halt {
        match self {
            Self::Said(answer) | Self::Blocked(answer) => answer.into(),
            Self::By(MemoryError::Blocked {
                attempted,
                candidates,
            }) => blocked_result(&attempted, &candidates, Blocked::MustExist(verb)).into(),
            Self::By(refused) => match slot {
                Some(slot) => super::needs_override::declined_or_lifted(verb, refused, slot).into(),
                None => Halt::declined(verb, refused),
            },
        }
    }

    /// The reason alone, for a call that tells which of its items was refused.
    pub(super) fn why(self, verb: &'static str) -> String {
        let said = match self.halt(verb, None) {
            Halt::Refused(said) => said.core(),
            Halt::Failed(failed) => return failed.message.to_string(),
        };
        let said = said["how_to_proceed"].as_str().unwrap_or("it was refused");
        let said = said
            .trim_start_matches("Nothing was written")
            .trim_start_matches([':', '.', ' ']);
        let said = said
            .split(" Nothing is missing from the store")
            .next()
            .unwrap_or(said);
        said.trim_start_matches("bad claim: ")
            .trim_end_matches(['.', ' '])
            .to_string()
    }
}

pub(super) fn bad(why: impl Into<String>) -> Refused {
    Refused::By(MemoryError::InvalidFact(why.into()))
}

/// The token and the reason a caller lifts an unmet need with.
pub(super) struct Lifts(pub(super) Option<String>, pub(super) Option<String>);

impl Lifts {
    /// Write, and write again with the label of the override when the call lifts what refused it.
    pub(super) fn over(
        &self,
        turn: &mut Turn<'_>,
        start: &Mark,
        mut write: impl FnMut(
            &mut Turn<'_>,
            Option<(Override, String)>,
        ) -> Result<RecordId, MemoryError>,
    ) -> Result<RecordId, MemoryError> {
        write(turn, None).or_else(|refused| {
            let lifted = lifting(self.0.as_deref(), self.1.as_deref(), &refused).ok_or(refused)?;
            turn.back_to(start);
            write(turn, Some(lifted))
        })
    }
}

pub(super) fn scan(state: &State, thing: &EntityId) -> Result<Option<DocScan>, MemoryError> {
    state.page_of(thing, true)
}

/// **What the words of status on `held` mean here.** Only a word the operator named asks the
/// instance's record, and a write that needs one it cannot read is refused.
pub(super) fn words_of(
    turn: &Turn<'_>,
    thing: &EntityId,
    held: &[&Fields],
) -> Result<Fields, MemoryError> {
    let own = |word: &&String| kinds::meaning_of(word, &Fields::new()).is_none();
    let mut words = held.iter().filter_map(|fields| fields.get(kinds::STATUS));
    if !kinds::holds_columns(thing.kind_token()) || !words.any(|word| own(&word)) {
        return Ok(Fields::new());
    }
    let record = EntityId(crate::orientation::instance_zone::INSTANCE_RECORD.to_string());
    match turn.now.resolve(record.as_str()) {
        Some(_) => turn.now.fields_of(&record),
        None => Ok(Fields::new()),
    }
}

/// **A thing is marked reviewed by one claim of its own**, written again by every later mark.
/// `except` is the claim an archive takes off in the same act.
pub(super) fn mark_reviewed(
    turn: &mut Turn<'_>,
    thing: &EntityId,
    except: Option<&FactId>,
    stamp: (String, String),
    day: jiff::civil::Date,
) -> Result<RecordId, MemoryError> {
    let marks = |fact: &Fact| {
        Some(&fact.id) != except
            && fact.status == FactStatus::Active
            && review::is_review_mark(&fact.fields)
    };
    let derived = [stamp.0.clone()].into();
    let stamp: Fields = [stamp].into();
    let facts = turn.now.claims_of(thing)?;
    if let Some(mark) = facts.into_iter().find(marks) {
        let patch = FactPatch {
            fields: stamp,
            derived,
            ..Default::default()
        };
        return turn.edit(&mark.address(), patch);
    }
    let words = format!("Reviewed @{}.", thing.as_str());
    let labels = [review::SETTINGS_RECORD, review::REVIEW_MARK].map(str::to_string);
    let mut fields = review::settings_fields(stamp);
    fields.insert(review::REVIEW_MARK.to_string(), "true".to_string());
    turn.capture(NewFact {
        fields,
        derived,
        verb_labels: labels.into(),
        ..NewFact::about(thing.clone(), words, day)
    })
}

/// A claim worked out from an archived one says so.
pub(super) fn archived_source(now: &State, fact: &Fact) -> Option<Value> {
    let source = fact.derived_from.as_ref()?;
    let held = now.record(&now.claim_at(&source.to_string())?.record)?;
    (held.claim.status == FactStatus::Archived).then(|| {
        format!(
            "The claim this was derived from, {source}, is archived — read it to judge whether \
             the citation still holds."
        )
        .into()
    })
}

/// How many changes the answer left out, and how to read them.
pub(super) fn changes_left_out(changed: &ReceiptChanges, body: &mut Value) -> Option<Layer> {
    if changed.left_out == 0 {
        return None;
    }
    body["changed_left_out"] = json!({"count": changed.left_out});
    let how = json!({"how_to_read": crate::changed::CHANGES_HOW_TO_READ});
    let note = crate::answer::receipt_note("how_to_read", how);
    Some(note.merged().under_object("changed_left_out"))
}

/// **A key with space around it is the key.** It is trimmed before any guard reads it.
pub(super) fn trimmed_keys(keys: Fields) -> Fields {
    keys.into_iter()
        .map(|(key, value)| (key.trim().to_string(), value))
        .collect()
}

/// The decision of a write, run in the writer over one turn.
impl Jojobot {
    pub(super) async fn in_a_turn<T: Send + 'static>(
        &self,
        call: &Writing<'_>,
        decide: impl FnOnce(&mut Turn<'_>) -> Result<(T, String), Refused> + Send + 'static,
    ) -> Result<T, Refused> {
        let run = Some(call.caller.sid.as_str().to_string());
        let (actor, reads) = (Actor::Bot(call.caller.bot.clone()), call.reads.clone());
        self.in_a_turn_by(actor, run, reads, decide).await
    }

    /// [`Self::in_a_turn`], for a writer that is no session.
    pub(super) async fn in_a_turn_by<T: Send + 'static>(
        &self,
        by: Actor,
        run: Option<String>,
        reads: std::sync::Arc<super::reads_left::ReadsLeft>,
        decide: impl FnOnce(&mut Turn<'_>) -> Result<(T, String), Refused> + Send + 'static,
    ) -> Result<T, Refused> {
        let job = self.capture_job(&by, reads);
        self.decided(job, run.map(RunId), decide).await
    }

    /// [`Self::in_a_turn`], and the memory as the write left it.
    pub(super) async fn landed<'a, T: Send + 'static>(
        &self,
        call: &'a Writing<'a>,
        sent: &'a Map<String, Value>,
        today: jiff::civil::Date,
        decide: impl FnOnce(&mut Turn<'_>) -> Result<(T, String), Refused> + Send + 'static,
    ) -> Result<(T, Landed<'a>), Refused> {
        let decide = move |turn: &mut Turn<'_>| {
            let (done, landed) = decide(turn)?;
            Ok(((done, turn.held()), landed))
        };
        let (done, held) = self.in_a_turn(call, decide).await?;
        let now = self.reads.moment_of(held, self.clock().now(), None);
        Ok((
            done,
            Landed {
                call,
                sent,
                now,
                today,
            },
        ))
    }

    /// **A key only jojobot writes** is refused with the way to what it holds.
    pub(super) fn refuses_a_key_of_ours(
        &self,
        thing: &EntityId,
        was: &State,
        sent: &Fields,
        cleared: &[String],
    ) -> Result<(), Refused> {
        if let Some(refused) = jojobot_domain::memory::refuses_role_fields(thing, sent.keys()) {
            return Err(refused.into());
        }
        let held = was.fields_of(thing).ok();
        self.refuses_a_hand_written_due_moment(thing, held, sent, cleared)
            .or_else(|| self.refuses_a_hand_written_review_stamp(thing, sent, cleared))
            .map_or(Ok(()), |answer| Err(Refused::Said(answer)))
    }

    /// **What the day a thing falls due becomes**, when the write names a key that sets it.
    pub(super) fn due_moved(
        &self,
        turn: &Turn<'_>,
        thing: &EntityId,
        named: &[String],
        before: &Fields,
        after: &Fields,
        today: jiff::civil::Date,
    ) -> Result<attention::DueMove, MemoryError> {
        let (carriers, kind) = (self.carriers(), thing.kind_token());
        let mut read = attention::read_keys(&carriers);
        read.extend(kinds::holds_columns(kind).then(|| kinds::STATUS.to_string()));
        if !named.iter().any(|key| read.contains(key.trim())) {
            return Ok(attention::DueMove::Unchanged);
        }
        let stands = before
            .get(attention::DUE_ON)
            .and_then(|day| day.trim().parse().ok());
        // A word that is being replaced never refuses the write: only the new one has to be read.
        let words =
            words_of(turn, thing, &[before, after]).or_else(|_| words_of(turn, thing, &[after]))?;
        Ok(attention::moved_due_moment_as(
            kind, &carriers, stands, before, after, &words, today,
        ))
    }

    /// **A write, and the day it makes the thing fall due.** `write` is asked again from where it
    /// began with the day beside what it writes, and whether the day is worked out rather than
    /// sent; a write that ends what was owed takes the day off.
    pub(super) fn with_its_day(
        &self,
        turn: &mut Turn<'_>,
        thing: &EntityId,
        named: &[String],
        before: &Fields,
        today: jiff::civil::Date,
        mut write: impl FnMut(
            &mut Turn<'_>,
            Option<(jiff::civil::Date, bool)>,
        ) -> Result<RecordId, MemoryError>,
    ) -> Result<RecordId, MemoryError> {
        let start = turn.mark();
        let record = write(turn, None)?;
        let has = turn.now.fields_of(thing)?;
        match self.due_moved(turn, thing, named, before, &has, today)? {
            attention::DueMove::Unchanged => {}
            attention::DueMove::Cleared => turn.clear_due(thing)?,
            attention::DueMove::Set(day) => {
                turn.back_to(&start);
                return write(
                    turn,
                    Some((day, attention::due_is_derived(&self.carriers(), &has))),
                );
            }
        }
        Ok(record)
    }

    /// **Work its owner moves to `now` is what the owner is working on.** The bot says so on its
    /// own record; a rule that refuses it leaves the write as it is.
    pub(super) fn points_the_bot(
        &self,
        turn: &mut Turn<'_>,
        work: &EntityId,
        status: Option<&String>,
        today: jiff::civil::Date,
    ) {
        let Some(bot) = turn.bot().cloned() else {
            return;
        };
        let held = turn.now.fields_of(work).unwrap_or_default();
        let words = words_of(turn, work, &[&held]).unwrap_or_default();
        let starts = status.is_some_and(|word| kinds::meaning_of(word, &words) == Some("now"));
        let owns = held.get("owner").is_some_and(|owner| owner == bot.as_str());
        if !(starts && owns && work.kind() == Some(EntityKind::WORK)) {
            return;
        }
        let start = turn.mark();
        if let Err(error) = super::working_on::point(turn, &bot, Some(work), today) {
            tracing::warn!(%error, %work, "the bot's working_on was not filled");
            turn.back_to(&start);
        }
    }
}

/// **Which revision of a claim an edit made**, and how the next edit is held to it.
pub(super) fn tells_the_revision(
    turn: &Turn<'_>,
    fact: &Fact,
    record: &RecordId,
    body: &mut Map<String, Value>,
) -> Layer {
    body.insert(
        "revision".into(),
        turn.now.claim_history(record).len().into(),
    );
    let note = format!(
        "send revision as expected_revision to update_fact on {} to edit this claim again, and \
         that edit is refused if the claim has been written since",
        fact.address()
    );
    crate::answer::receipt_note("revision_note", note)
}

const HOW_TO_READ: &str = "you wrote this claim. recall the subject to read it back, with its \
    records and their addresses.";

/// **A write that landed**: its call, what the call sent, and the memory as the write left it. Every
/// line of a receipt is read from that memory, so none can miss the write or meet a later one.
pub(super) struct Landed<'a> {
    pub(super) call: &'a Writing<'a>,
    pub(super) sent: &'a Map<String, Value>,
    pub(super) now: Moment,
    pub(super) today: jiff::civil::Date,
}

impl Landed<'_> {
    /// What was read for a note, or nothing, and then the answer names the note as left out.
    pub(super) fn or_left<T: Default>(
        &self,
        what: &'static str,
        read: Result<T, MemoryError>,
    ) -> T {
        self.call.reads.or_left(what, read)
    }

    /// **What jojobot stored of a claim that the caller did not send**: who backs it, how sure, and
    /// the things its words name. The first three are said of every new claim.
    pub(super) fn stored_beside(&self, done: &Written) -> Map<String, Value> {
        let (fact, new) = (&done.fact, done.new);
        let mut all = done.derived.clone();
        all.extend(self.names_in(fact));
        all.extend(self.not_as_sent([
            ("provenance", fact.provenance.as_token().into(), new),
            ("standing", fact.standing.as_token().into(), new),
            ("recorded_at", fact.recorded_at.to_string().into(), new),
            ("status", fact.status.as_token().into(), false),
            ("subject", fact.subject.as_str().into(), false),
        ]));
        all
    }

    /// The stored values that the call sent another way, and those to say of a key it did not send.
    fn not_as_sent<const N: usize>(
        &self,
        stored: [(&str, Value, bool); N],
    ) -> impl Iterator<Item = (String, Value)> {
        let differs = |(key, stored, always): &(&str, Value, bool)| {
            (self.sent.get(*key)).map_or(*always, |sent| sent != stored)
        };
        let stored = stored.into_iter().filter(differs);
        stored.map(|(key, stored, _)| (key.to_string(), stored))
    }

    /// The things the words of a claim name, as they are served.
    pub(super) fn names_in(&self, fact: &Fact) -> Option<(String, Value)> {
        let names = jojobot_domain::memory::mention::served_names(
            &self.now.kind_set(),
            &fact.content,
            fact.details.as_deref(),
        );
        (!names.is_empty()).then(|| ("mentions".to_string(), json!(names)))
    }

    /// **What every receipt opens with**: what was written, what moved, and what jojobot stored
    /// that the caller did not send.
    pub(super) fn opens(
        &self,
        thing: &EntityId,
        changed: &ReceiptChanges,
        derived: Map<String, Value>,
        dropped: &DroppedKeys,
        more: Map<String, Value>,
    ) -> Value {
        let said = |key: &str| {
            let bag = |name: &str| self.sent.get(name).and_then(|bag| bag.get(key));
            bag("sets")
                .or_else(|| bag("fields"))
                .or_else(|| self.sent.get(key))
        };
        // A total the caller did not send outlives the claim's echo of what it did.
        let moved = changed.values.iter();
        let moved = moved.filter(|(key, value)| said(key) != Some(value));
        let mut all: Map<String, Value> = moved.cloned().collect();
        let derived = derived.into_iter();
        all.extend(
            derived.filter(|(key, value)| self.sent.contains_key(key) || said(key) != Some(value)),
        );
        let mut body = json!({ "success": true, "id": thing, "changed": changed.grouped() });
        body.as_object_mut().expect("a receipt").extend(more);
        dropped.write_into(&mut body);
        for key in ["dropped_keys", "dropped_keys_note", "revision"] {
            all.extend(body.get(key).map(|value| (key.to_string(), value.clone())));
        }
        let falls_due = all.contains_key(attention::DUE_ON);
        body["falls_due"] = falls_due.then_some(true).into();
        body["derived"] = any(all);
        body
    }

    /// The receipt of `body`, with what a caller that asked how its budget is spent is told.
    pub(super) fn close(&self, body: Value, mut layers: Vec<Layer>) -> Answer {
        let told = crate::settings::CALL_BUDGET.try_with(|setting| setting.explain_layers());
        layers.extend(told.ok().into_iter().flatten());
        self.call.receipt(body, layers)
    }

    /// **The receipt**: what moved, what jojobot worked out, and what a reader should know next.
    pub(super) fn receipt(&self, mut done: Written, changed: Changed) -> Answer {
        let (address, changed) = (done.fact.address().to_string(), changed.receipt());
        let stored = self.stored_beside(&done);
        let (fact, sent) = (&done.fact, self.sent);
        let more = std::mem::take(&mut done.body);
        let mut body = self.opens(&fact.home, &changed, stored, &done.keys.dropped, more);
        let restated = sent.contains_key("provenance") || sent.contains_key("standing");
        if !done.new && !restated && changed.rewords(&address) {
            body["provenance"] = fact.provenance.as_token().into();
            body["standing"] = fact.standing.as_token().into();
        }
        body["address"] = address.into();
        if let Some(work) = &done.links {
            self.tell_the_linked_work(work, &mut body["ticked"]);
        }
        if done.new {
            let full = self.or_left("warnings", self.full_rooms(fact));
            done.warnings.extend(full);
        }
        // Who an app is, is part of what its claim says, so every receipt of that claim says it.
        body["recorded_by"] = (fact.app_stamp.as_ref())
            .map(super::wire::recorded_by_json)
            .into();
        body["warnings"] = any(std::mem::take(&mut done.warnings));
        let mut layers: Vec<Layer> = changes_left_out(&changed, &mut body).into_iter().collect();
        layers.push(crate::answer::receipt_note("how_to_read", HOW_TO_READ));
        if fact.is_stale(self.today) {
            body["stale"] = true.into();
            let note = crate::answer::receipt_note("stale_note", super::wire::STALE);
            layers.push(note);
        }
        layers.append(&mut done.layers);
        if done.new || sent.contains_key("content") {
            layers.extend(self.possible_subject([fact]));
        }
        layers.extend(self.depends_on(fact));
        layers.extend(self.notes(&done));
        self.close(body, layers)
    }

    /// **The receipt of a thing made or edited**: what moved, and what jojobot stored that the
    /// caller did not send.
    pub(super) fn receipt_of_a_thing(&self, left: Left, mut layers: Vec<Layer>) -> Answer {
        let (entity, fact) = (&left.entity, left.fact.as_ref());
        let parent = entity.parent.as_ref().map_or("", |parent| parent.as_str());
        let mut derived = Map::from_iter(self.not_as_sent([
            ("name", json!(entity.name), false),
            ("aliases", json!(entity.aliases), false),
            ("source", json!(entity.source), false),
            ("crm", json!(entity.crm), false),
            ("parent", json!(parent), left.placed),
        ]));
        let named = self.sent.get("handle").and_then(Value::as_str);
        let named = named.filter(|_| self.call.verb == "update_entity");
        if named.is_some_and(|named| !named.eq_ignore_ascii_case(entity.id.as_str())) {
            derived.insert("handle".into(), json!(entity.id));
        }
        derived.extend(fact.and_then(|fact| self.names_in(fact)));
        // A claim written over says again which values are the build's own defaults.
        if let Some(fact) = fact.filter(|_| left.revised.is_some()) {
            let mut named = fact.fields.clone();
            let sets = self.sent.get("sets");
            named.retain(|key, _| sets.is_some_and(|sets| sets.get(key).is_some()));
            let echoed = self.now.echoed_defaults(fact.subject.as_str(), &named);
            layers.extend(crate::answer::echoes_defaults(&echoed));
        }
        let changed = left.changed.receipt();
        let mut body = self.opens(&entity.id, &changed, derived, &left.dropped, left.body);
        body["address"] = fact.map(|fact| fact.address().to_string()).into();
        // An edit of an archived thing says so, with why, when and how it comes back.
        body["archived"] = super::wire::entity_json(entity)["archived"].take();
        layers.extend(left.revised);
        layers.extend(changes_left_out(&changed, &mut body));
        layers.extend(self.view_narrows_nothing(&entity.id));
        if let Some(fact) = fact {
            layers.push(crate::answer::receipt_note("how_to_read", HOW_TO_READ));
            layers.extend(self.or_left(BOARD_WORD_NOTE, self.status_word(fact)));
            layers.extend(self.depends_on(fact));
        }
        self.close(body, layers)
    }

    /// **What a reader should know next about one claim**, and the lessons it can bring, each once
    /// for a session.
    pub(super) fn notes(&self, done: &Written) -> Vec<Layer> {
        let (fact, sent) = (&done.fact, self.sent);
        let (me, caller) = (self.call.server, &self.call.caller);
        let mut layers = Vec::from_iter(crate::answer::echoes_defaults(&done.keys.echoed));
        let stated = caller.day.filter(|day| *day != fact.recorded_at);
        let stated = stated.filter(|_| sent.contains_key("recorded_at"));
        layers.extend(stated.map(|day| crate::answer::recorded_at_mismatch(day, fact.recorded_at)));
        layers.extend(self.or_left(REACH_NOTE, self.reach(fact, &done.keys)));
        if done.new {
            layers.extend(self.or_left("hint", self.hint(done)));
        }
        layers.extend(self.view_narrows_nothing(&fact.subject));
        layers.extend(self.or_left(BOARD_WORD_NOTE, self.status_word(fact)));
        let sid = caller.sid.as_str();
        if done.unstarred {
            me.registry.note_unstar(sid, fact.subject.as_str());
        }
        layers.extend(me.unstars_without_a_summary_layers(fact, done.unstarred, sid));

        let lesson = |domain, text: &str| Layer::lesson(domain, domain, text);
        if sent.contains_key("shape") || (done.new && fact.edge.is_some()) {
            layers.push(lesson(CLAIM_DIRECTION_DOMAIN, CLAIM_DIRECTION_TEACHING));
        }
        let keys = [done.keys.own.as_slice(), &done.keys.sets].concat();
        if let Some(text) = field_shadow_teaching_for(self.call.verb, fact.subject.kind(), &keys) {
            layers.push(lesson(FIELD_SHADOWS_ARGUMENT_DOMAIN, &text));
        }
        layers.push(lesson(CLAIM_SUBJECT_DOMAIN, CLAIM_SUBJECT_TEACHING));
        if done.new {
            use crate::orientation::skills::Act;
            layers.extend(super::span_in_words::span_in_words_note(fact));
            if is_project_work(fact.subject.kind()) {
                layers.extend(me.offered_skills(Act::ProjectWrite, caller));
            }
            if done.checked_in {
                layers.extend(me.offered_skills(Act::CheckIn, caller));
            }
        }
        layers.push(lesson(CLAIMS_DOMAIN, CLAIMS_TEACHING));
        layers
    }

    /// The one hint a new claim brings.
    fn hint(&self, done: &Written) -> Result<Option<Layer>, MemoryError> {
        use crate::answer::hint;
        use jojobot_domain::memory::entries;
        let fact = &done.fact;
        if done.body.contains_key("ticked") || entries::is_tick(fact) {
            let told = |carry: &str| hint(carry.into()).taught_once(PLAN_CARRY_DOMAIN);
            return Ok(super::list_carry::carry_line(&self.now, &fact.subject)?.map(told));
        }
        if let Some(rotation) = super::rotation::rotation_line(&self.now, fact)? {
            return Ok(Some(hint(rotation.into())));
        }
        if fact.edge.is_none()
            && entries::is_entry(fact)
            && let entries::Named::Several(things) =
                entries::named_in(&self.now.kind_set(), &fact.content, &fact.subject)
        {
            let named: Vec<_> = things.iter().map(|thing| thing.as_str()).collect();
            return Ok(Some(hint(format!(
                "This entry names {} things, so it links none of them. Send `object` with the one \
                 it is about ({}) and the list shows its state.",
                things.len(),
                named.join(", ")
            ))));
        }
        let heading = fact.subject.kind() == Some(EntityKind::DOCUMENT)
            && fact.content.trim_start().starts_with('#');
        Ok(heading.then(|| hint(A_HEADING.into())))
    }

    /// **A room the claim filled or took past its ceiling**: the thoughts of a bot, and the
    /// records of a thing.
    fn full_rooms(&self, fact: &Fact) -> Result<Option<Value>, MemoryError> {
        let (thing, writer) = (&fact.subject, &self.call.caller.bot);
        let held = self.now.thing(thing)?;
        let (fields, claims) = (held.fields()?, held.claims()?);
        let mut rooms = Vec::new();
        if authorship::is_connection(fact.edge.as_ref())
            && !authorship::another_bots_claim(thing, Some(writer), |_| false)
            && let Some(view) = super::room::room_of(&self.now, thing, &claims, &fields)
        {
            rooms.push(("thought", view.count.live.len(), view.count.capacity));
        }
        if let Some(ceiling) = capacity::ceiling_of(thing.kind(), &fields) {
            let live = capacity::live_records(&claims).len();
            rooms.push(("record", live, ceiling.limit));
        }
        let told = rooms.into_iter().filter(|(_, live, room)| live >= room);
        let told = told.map(|(one, live, room)| match live == room {
            true => format!("{thing} is at its {one} ceiling: {live} of {room} live {one}s."),
            false => format!(
                "This used {thing}'s emergency reserve: it now holds {live} of {room} live {one}s, \
                 over its own ceiling. Bring it back by archiving a live {one} with update_fact — \
                 the priority now is steering back to a clean state, not borrowing again."
            ),
        });
        let told = told.collect::<Vec<_>>().join(" ");
        Ok((!told.is_empty()).then(|| told.into()))
    }

    /// The state of the work a ticked entry links.
    fn tell_the_linked_work(&self, work: &EntityId, ticked: &mut Value) {
        match super::list_linked::linked_in(&self.now, &[work.clone()].into()) {
            Ok(known) => ticked["linked"] = known.get(work).map(|work| work.as_receipt()).into(),
            Err(error) => {
                tracing::warn!(%error, %work, "a tick receipt could not read its linked work");
                ticked["linked_unread"] = "the tick landed; the work it links could not be read. \
                                           recall the list to read it."
                    .into();
            }
        }
    }
}

const A_HEADING: &str = "This is a claim about the document, not a section, so read_document does \
    not show it. put_document with `after` the last section adds a section.";
