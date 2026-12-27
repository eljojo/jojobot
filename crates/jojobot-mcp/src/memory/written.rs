//! **What every write of a claim shares**: the turn it is decided in, the rules about the thing it
//! is on, and the receipt, read off the State before the write and the State with it.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

use super::declined::TokenSlot;
use super::needs_override::lifting;
use super::placement_gate::DroppedKeys;
use super::possible_subject::PossibleSubject;
use super::writing::{Halt, Writing};
use super::*;
use crate::answer::compose::{Layer, TeachingNote, Tier};
use crate::changed::{Changed, ReceiptChanges};
use crate::teaching::*;
use jojobot_domain::actor::Actor;
use jojobot_domain::attention;
use jojobot_domain::log::RecordId;
use jojobot_domain::log::RunId;
use jojobot_domain::log::claims::{self, Reads, State, turn::Mark, turn::Turn};
use jojobot_domain::log::watch::End;
use jojobot_domain::memory::done_gate::Override;
use jojobot_domain::memory::search::DocScan;
use jojobot_domain::memory::{FactId, authorship, capacity, kinds, review};

pub(super) type Fields = BTreeMap<String, String>;

/// What a write left on one claim, and what its answer says besides.
pub(super) struct Written {
    pub(super) fact: Fact,
    pub(super) dropped: DroppedKeys,
    pub(super) own_sent: Vec<String>,
    pub(super) sets_sent: Vec<String>,
    /// The keys sent with the value the build supplies, which the thing served before the write.
    pub(super) echoed: Vec<String>,
    /// What this verb adds to the answer, and to what jojobot worked out.
    pub(super) body: Map<String, Value>,
    pub(super) derived: Map<String, Value>,
    pub(super) warnings: Vec<Value>,
    pub(super) layers: Vec<Layer>,
    pub(super) lessons: Vec<(&'static str, String, Tier)>,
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
            dropped: Default::default(),
            own_sent: Vec::new(),
            sets_sent: Vec::new(),
            echoed: Vec::new(),
            body: Map::new(),
            derived: Map::new(),
            warnings: Vec::new(),
            layers: Vec::new(),
            lessons: Vec::new(),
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
    pub(super) fn halt(self, verb: &'static str, slot: &TokenSlot) -> Halt {
        match self {
            Self::Said(answer) | Self::Blocked(answer) => answer.into(),
            Self::By(MemoryError::Blocked {
                attempted,
                candidates,
            }) => blocked_result(&attempted, &candidates, Blocked::MustExist(verb)).into(),
            Self::By(refused) => {
                super::needs_override::declined_or_lifted(verb, refused, slot).into()
            }
        }
    }
}

impl Refused {
    /// The reason alone, for a call that tells which of its items was refused.
    pub(super) fn why(self, verb: &'static str) -> String {
        let said = match self.halt(verb, &TokenSlot::default()) {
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
    Reads::scan_entity_from(state, thing)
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
        Some(_) => Reads::fields_from(&turn.now, &record),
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
    let facts = Reads::recall_from(&turn.now, thing)?;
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
    let note = crate::answer::receipt_note("changed_left_out", how);
    Some(note.merged().taught_once("receipt-note:how_to_read"))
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
        let held = Reads::fields_from(was, thing).ok();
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
        let sets_a_day = |key: &str| {
            (kinds::holds_columns(kind) && key == kinds::STATUS)
                || carriers.iter().any(|carrier| {
                    carrier
                        .interface()
                        .fields
                        .iter()
                        .any(|field| field.key == key)
                        || carrier.also_reads().contains(&key)
                })
        };
        if !named.iter().any(|key| sets_a_day(key.trim())) {
            return Ok(attention::DueMove::Unchanged);
        }
        let stands = before
            .get(attention::DUE_ON)
            .and_then(|day| day.trim().parse().ok());
        let words = words_of(turn, thing, &[before, after])?;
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
        let has = Reads::fields_from(&turn.now, thing)?;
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
        let held = Reads::fields_from(&turn.now, work).unwrap_or_default();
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

pub(super) const HOW_TO_READ: &str = "you wrote this claim. recall the subject to read it back, with its \
    records and their addresses.";

/// **What every receipt opens with**: what was written, what moved, and what jojobot stored that the
/// caller did not send.
pub(super) fn opens(
    thing: &EntityId,
    address: Option<String>,
    changed: &ReceiptChanges,
    derived: Map<String, Value>,
    more: Map<String, Value>,
    dropped: &DroppedKeys,
    sent: &Map<String, Value>,
) -> Value {
    let said = |key: &str| {
        let bag = |name: &str| sent.get(name).and_then(|bag| bag.get(key));
        bag("sets")
            .or_else(|| bag("fields"))
            .or_else(|| sent.get(key))
    };
    // A total the caller did not send outlives the claim's echo of what it did.
    let moved = changed
        .values
        .iter()
        .filter(|(key, value)| said(key) != Some(value));
    let mut all: Map<String, Value> = moved.cloned().collect();
    all.extend(derived);
    all.retain(|key, value| said(key) != Some(value) || sent.contains_key(key));
    let mut body = json!({ "success": true, "id": thing.as_str(), "changed": changed.grouped() });
    body.as_object_mut().expect("a receipt").extend(more);
    if let Some(address) = address {
        body["address"] = address.into();
    }
    dropped.write_into(&mut body);
    for key in ["dropped_keys", "dropped_keys_note", "revision"] {
        all.extend(body.get(key).map(|value| (key.to_string(), value.clone())));
    }
    if all.contains_key(attention::DUE_ON) {
        body["falls_due"] = true.into();
    }
    if !all.is_empty() {
        body["derived"] = all.into();
    }
    body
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
    crate::answer::receipt_note("revision_note", note.into())
}

/// What a caller that asked how its budget is spent is told.
pub(super) fn explained() -> Vec<Layer> {
    let told = crate::settings::CALL_BUDGET.try_with(|setting| setting.explain_layers());
    told.ok().into_iter().flatten().collect()
}

/// The answer.
impl Jojobot {
    /// The things the words of a claim name, as they are served.
    pub(super) fn names_in(&self, fact: &Fact) -> Option<(String, Value)> {
        let names = jojobot_domain::memory::mention::served_names(
            &self.reads.kind_set(),
            &fact.content,
            fact.details.as_deref(),
        );
        (!names.is_empty()).then(|| ("mentions".to_string(), json!(names)))
    }

    /// **What jojobot stored of a claim that the caller did not send**: who backs it, how sure, and
    /// the things its words name. The first three are said of every new claim.
    pub(super) fn stored_beside(
        &self,
        done: &Written,
        sent: &Map<String, Value>,
    ) -> Map<String, Value> {
        let fact = &done.fact;
        let backing = [
            ("provenance", fact.provenance.as_token().to_string()),
            ("standing", fact.standing.as_token().to_string()),
            ("recorded_at", fact.recorded_at.to_string()),
            ("status", fact.status.as_token().to_string()),
            ("subject", fact.subject.to_string()),
        ];
        let other = backing
            .into_iter()
            .enumerate()
            .filter(|(at, (key, stored))| {
                sent.get(*key)
                    .map_or(done.new && *at < 3, |sent| sent != stored.as_str())
            });
        let mut all = done.derived.clone();
        all.extend(self.names_in(fact));
        all.extend(other.map(|(_, (key, stored))| (key.to_string(), stored.into())));
        all
    }

    /// **The receipt**: what moved, what jojobot worked out, and what a reader should know next.
    pub(super) async fn receipt(
        &self,
        mut done: Written,
        changed: Changed,
        call: &Writing<'_>,
        sent: &Map<String, Value>,
    ) -> Answer {
        let (fact, address) = (&done.fact, done.fact.address().to_string());
        let changed = changed.receipt();
        let derived = self.stored_beside(&done, sent);
        let more = std::mem::take(&mut done.body);
        let named = Some(address.clone());
        let mut body = opens(
            &fact.home,
            named,
            &changed,
            derived,
            more,
            &done.dropped,
            sent,
        );
        let restated = sent.contains_key("provenance") || sent.contains_key("standing");
        if !done.new && !restated && changed.rewords(&address) {
            body["provenance"] = fact.provenance.as_token().into();
            body["standing"] = fact.standing.as_token().into();
        }
        if let Some(link) = &done.links {
            self.tell_the_linked_work(link, &mut body["ticked"]).await;
        }
        if done.new {
            done.warnings
                .extend(self.full_rooms(&done.fact, call).await);
        }
        if !done.warnings.is_empty() {
            body["warnings"] = std::mem::take(&mut done.warnings).into();
        }
        let mut layers: Vec<Layer> = changes_left_out(&changed, &mut body).into_iter().collect();
        layers.push(crate::answer::receipt_note(
            "how_to_read",
            HOW_TO_READ.into(),
        ));
        // The save has landed, so nothing below may answer that it did not.
        if call
            .day(None)
            .await
            .is_ok_and(|today| done.fact.is_stale(today))
        {
            layers.push(crate::answer::receipt_note(
                "stale_note",
                super::wire::STALE.into(),
            ));
        }
        layers.append(&mut done.layers);
        layers.extend(self.notes(&done, call, sent, &body, &layers).await);
        let fact = &done.fact;
        self.add_depends_on_read(fact, &call.caller, &mut body, &mut layers)
            .await;
        let possible = match done.new || sent.contains_key("content") {
            true => match self.possible_subject_candidate(fact, &call.caller).await {
                Ok(possible) => possible,
                Err(error) => {
                    call.reads.left(
                        super::reads_left::POSSIBLE_SUBJECT_NOTE,
                        "list_entities",
                        &error,
                    );
                    None
                }
            },
            false => None,
        };
        call.reads.note(&mut body);
        layers.extend(explained());
        let answer = super::receipt::composed_receipt(body, layers);
        match possible {
            Some(possible) => PossibleSubject::told(vec![possible], answer),
            None => answer,
        }
    }

    /// **What a reader should know next about one claim**, and the lessons it can bring, each once
    /// for a session.
    pub(super) async fn notes(
        &self,
        done: &Written,
        call: &Writing<'_>,
        sent: &Map<String, Value>,
        body: &Value,
        held: &[Layer],
    ) -> Vec<Layer> {
        let (fact, reads, caller) = (&done.fact, &call.reads, &call.caller);
        let mut layers = crate::answer::echoes_defaults_layers(&done.echoed);
        if sent.contains_key("recorded_at")
            && let Some(stated) = caller.day.filter(|day| *day != fact.recorded_at)
        {
            layers.extend(crate::answer::recorded_at_mismatch_layers(
                stated,
                fact.recorded_at,
            ));
        }
        layers.extend(
            self.reach_and_hint_layers(fact, &done.own_sent, &done.sets_sent, reads)
                .await,
        );
        let hints = |layers: &[Layer]| super::receipt::holds_a_hint(body, layers);
        if done.new
            && !hints(held)
            && !hints(&layers)
            && let Some((hint, once)) = self.hint(done, caller).await
        {
            let hint = crate::answer::hint_layers(hint, Tier::Medium, "recall").into_iter();
            layers.extend(hint.map(|layer| match once {
                Some(domain) => layer.taught_once(domain),
                None => layer,
            }));
        }
        layers.extend(self.view_narrows_nothing_layers(&fact.subject).await);
        layers.extend(self.status_word_layers(fact, reads).await);
        let sid = caller.sid.as_str();
        if done.unstarred {
            self.registry.note_unstar(sid, fact.subject.as_str());
        }
        layers.extend(self.unstars_without_a_summary_layers(fact, done.unstarred, sid));

        let mut lessons = done.lessons.clone();
        lessons.extend([
            (CLAIMS_DOMAIN, CLAIMS_TEACHING.into(), Tier::Low),
            (
                CLAIM_SUBJECT_DOMAIN,
                CLAIM_SUBJECT_TEACHING.into(),
                Tier::Medium,
            ),
        ]);
        if sent.contains_key("shape") || (done.new && fact.edge.is_some()) {
            lessons.push((
                CLAIM_DIRECTION_DOMAIN,
                CLAIM_DIRECTION_TEACHING.into(),
                Tier::Medium,
            ));
        }
        let keys: Vec<String> = done
            .own_sent
            .iter()
            .chain(&done.sets_sent)
            .cloned()
            .collect();
        let shadow = field_shadow_teaching_for(call.verb, fact.subject.kind(), &keys);
        lessons.extend(shadow.map(|text| (FIELD_SHADOWS_ARGUMENT_DOMAIN, text, Tier::High)));
        let mut notes = Vec::new();
        for (domain, text, tier) in lessons {
            if self.untaught(domain, caller).await {
                notes.push(TeachingNote::new(domain, domain, text, tier));
            }
        }
        if done.new {
            use crate::orientation::skills::Act;
            notes.extend(self.span_in_words_note(fact, caller).await);
            if is_project_work(fact.subject.kind()) {
                self.skill_offer_notes(Act::ProjectWrite, caller, &mut notes)
                    .await;
            }
            if done.checked_in {
                self.skill_offer_notes(Act::CheckIn, caller, &mut notes)
                    .await;
            }
        }
        layers.extend(notes.into_iter().map(TeachingNote::into_layer));
        layers
    }

    /// The one hint a new claim brings, and the lesson it is when it is told once.
    async fn hint(
        &self,
        done: &Written,
        caller: &crate::caller::Caller,
    ) -> Option<(String, Option<&'static str>)> {
        use jojobot_domain::memory::entries;
        let fact = &done.fact;
        if done.body.contains_key("ticked") || entries::is_tick(fact) {
            let carry = self
                .pending_carry_teaching_after_ticks(&fact.subject, caller)
                .await;
            return carry.map(|carry| (carry.into(), Some(super::list_carry::PLAN_CARRY_DOMAIN)));
        }
        if let Some(rotation) = self.rotation_line(fact).await {
            return Some((rotation.into(), None));
        }
        if fact.edge.is_none()
            && entries::is_entry(fact)
            && let entries::Named::Several(things) =
                entries::named_in(&self.reads.kind_set(), &fact.content, &fact.subject)
        {
            let named: Vec<_> = things.iter().map(|thing| thing.as_str()).collect();
            let hint = format!(
                "This entry names {} things, so it links none of them. Send `object` with the one \
                 it is about ({}) and the list shows its state.",
                things.len(),
                named.join(", ")
            );
            return Some((hint, None));
        }
        let heading = fact.subject.kind() == Some(EntityKind::DOCUMENT)
            && fact.content.trim_start().starts_with('#');
        heading.then(|| (A_HEADING.into(), None))
    }

    /// **A room the claim filled or took past its ceiling**: the thoughts of a bot, and the
    /// records of a thing.
    async fn full_rooms(&self, fact: &Fact, call: &Writing<'_>) -> Option<Value> {
        let (thing, writer) = (&fact.subject, &call.caller.bot);
        let a_thought = authorship::is_connection(fact.edge.as_ref())
            && !authorship::another_bots_claim(thing, Some(writer), |_| false);
        // **A note whose read fails is named, never left off in silence** (rule 130).
        let left = |error: &MemoryError| {
            if a_thought {
                call.reads
                    .left(super::reads_left::RESERVE_NOTE, thing, error);
            }
            call.reads
                .left(super::reads_left::RECORD_RESERVE_NOTE, thing, error);
        };
        let now = self.reads.moment(self.clock().now(), None);
        let now = now.map_err(|error| left(&error)).ok()?;
        let held = now.thing(thing).map_err(|error| left(&error)).ok()?;
        let fields = held.fields().map_err(|error| left(&error)).ok();
        let facts = held.claims().map_err(|error| left(&error)).ok();
        let (fields, facts) = (fields?, facts?);
        let mut rooms = Vec::new();
        if a_thought && let Some(view) = super::room::room_of(&now, thing, &facts, &fields) {
            rooms.push((view.count.live.len(), view.count.capacity, THOUGHTS));
        }
        if let Some(ceiling) = capacity::ceiling_of(thing.kind(), &fields) {
            let live = capacity::live_records(&facts).len();
            rooms.push((live, ceiling.limit, RECORDS));
        }
        let told = rooms.into_iter().filter(|(live, room, _)| live >= room);
        let told =
            told.map(|(live, room, [full, holds, what, one])| {
                match live == room {
            true => format!("{thing}{full}: {live} of {room} {what}."),
            false => format!(
                "This used {thing}'s emergency reserve: {holds}, over its own ceiling. Bring it \
                 back by archiving a live {one} with update_fact — the priority now is steering \
                 back to a clean state, not borrowing again."
            )
            .replace("{live}", &live.to_string())
            .replace("{room}", &room.to_string()),
        }
            });
        let told: Vec<String> = told.collect();
        (!told.is_empty()).then(|| told.join(" ").into())
    }

    /// The state of the work a ticked entry links.
    async fn tell_the_linked_work(&self, work: &EntityId, ticked: &mut Value) {
        let now = self.reads.moment(self.clock().now(), None);
        match now.and_then(|now| super::list_linked::linked_in(&now, &[work.clone()].into())) {
            Ok(known) => {
                if let Some(work) = known.get(work) {
                    ticked["linked"] = work.as_receipt();
                }
            }
            Err(error) => {
                tracing::warn!(%error, %work, "a tick receipt could not read its linked work");
                ticked["linked_unread"] = "the tick landed; the work it links could not be read. \
                                           recall the list to read it."
                    .into();
            }
        }
    }
}

/// How a full room is told: when it is full, what it holds past its ceiling, and the word for
/// many and for one.
const THOUGHTS: [&str; 4] = [
    "'s thought room is at its ceiling",
    "its room now holds {live} of {room}",
    "live thoughts",
    "thought",
];
const RECORDS: [&str; 4] = [
    " is at its record ceiling",
    "it now holds {live} live records of {room}",
    "live records",
    "record",
];

const A_HEADING: &str = "This is a claim about the document, not a section, so read_document does \
    not show it. put_document with `after` the last section adds a section.";
