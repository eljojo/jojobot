//! **The one owner of what a capture receipt says beyond the facts of the
//! write.** The receipt's facts (what landed, what was not stored, what changed)
//! are its core and always ship. Every advisory part a capture adds is a named
//! layer here, and the composer decides which ship: at most one suggestion,
//! ranked, inside the bot's budget. A teaching note is outside that budget, so
//! a receipt whose core and teaching pass it ships both and drops the
//! suggestion. Teaching notes ride one array in ranked order.

use std::borrow::Cow;
use std::collections::BTreeSet;

use serde_json::Value;

use super::possible_subject::PossibleSubject;
use super::unlocks::OwedUnlock;

use crate::answer::compose::{
    Answer, Composed, Finish, Form, Kind, LEFT_OUT_KEY, Layer, OVER_BUDGET_KEY, Tier, account_of,
    compose_within,
};
use crate::{Jojobot, caller::Caller};

/// **A teaching note a capture would add, not yet spent.** Its gate has held;
/// whether it ships is the composer's choice, and its domain is spent only if
/// it does.
#[derive(Clone)]
pub(crate) struct TeachingNote {
    /// The name an omission gives it.
    pub(crate) name: &'static str,
    /// The ledger domain spent when the note is served.
    pub(crate) domain: Cow<'static, str>,
    pub(crate) text: String,
    pub(crate) tier: Tier,
}

impl TeachingNote {
    pub(crate) fn new(
        name: &'static str,
        domain: impl Into<Cow<'static, str>>,
        text: impl Into<String>,
        tier: Tier,
    ) -> Self {
        TeachingNote {
            name,
            domain: domain.into(),
            text: text.into(),
            tier,
        }
    }
}

/// The key the teaching notes ride under, as every other verb serves them.
const TEACHING_SLOT: &str = "teaching";

type SelectAnswer =
    dyn Fn(&BTreeSet<String>, &[Layer], Option<&Finish>) -> (Value, BTreeSet<String>) + Send + Sync;

/// Owned answer data and its pure final selection cross the writer boundary together.
#[derive(Clone)]
pub(crate) struct TeachingSelection {
    domains: Vec<String>,
    select: std::sync::Arc<SelectAnswer>,
    native: Option<std::sync::Arc<Answer>>,
    finish: Option<Finish>,
}

impl TeachingSelection {
    pub(crate) fn new(
        domains: Vec<String>,
        select: impl Fn(&BTreeSet<String>, &[Layer], Option<&Finish>) -> (Value, BTreeSet<String>)
        + Send
        + Sync
        + 'static,
    ) -> Self {
        let mut seen = BTreeSet::new();
        Self {
            domains: domains
                .into_iter()
                .filter(|domain| seen.insert(domain.clone()))
                .collect(),
            select: std::sync::Arc::new(select),
            native: None,
            finish: None,
        }
    }

    pub(crate) fn core(body: Value) -> Self {
        if body.is_object() {
            Self::answer(Answer::from_selected(body))
        } else {
            Self::new(Vec::new(), move |_, _, _| (body.clone(), BTreeSet::new()))
        }
    }

    pub(crate) fn answer(mut answer: Answer) -> Self {
        // Native layers use the same domain owner as following layers.
        let layers = answer.take_layers();
        let native = std::sync::Arc::new(answer);
        let candidate = native.clone();
        let domains = candidate
            .conditional_layers()
            .filter_map(|layer| layer.domain.as_ref().map(ToString::to_string))
            .collect();
        let mut selection = Self::new(domains, move |untaught, layers, finish| {
            let taught = candidate
                .conditional_layers()
                .filter_map(|layer| layer.domain.as_deref())
                .filter(|domain| !untaught.contains(*domain))
                .collect();
            let composed = crate::answer::compose::compose(
                &candidate.with_layers(layers).with_finisher(finish),
                crate::settings::budget(),
                &taught,
            );
            (composed.served, composed.kept_domains)
        });
        selection.native = Some(native);
        selection.with_layers(layers)
    }

    pub(crate) fn with_layers(self, layers: Vec<Layer>) -> Self {
        let finish = self.finish.clone();
        let reserved: BTreeSet<String> = self
            .native
            .as_ref()
            .into_iter()
            .flat_map(|answer| answer.conditional_layers())
            .filter_map(|layer| layer.domain.as_ref().map(ToString::to_string))
            .collect();
        let native = self.native.as_ref().map(|answer| {
            let mut answer = (**answer).clone();
            let mut seen = reserved.clone();
            let native_layers = answer
                .take_layers()
                .into_iter()
                .chain(layers.iter().cloned())
                .filter(|layer| {
                    layer
                        .domain
                        .as_deref()
                        .is_none_or(|domain| seen.insert(domain.to_string()))
                })
                .collect::<Vec<_>>();
            std::sync::Arc::new(answer.with_layers(&native_layers))
        });
        let mut domains = self.domains.clone();
        domains.extend(
            layers
                .iter()
                .filter_map(|layer| layer.domain.as_ref().map(ToString::to_string)),
        );
        let mut selection = Self::new(domains, move |untaught, following, finish| {
            let mut seen = reserved.clone();
            let layers: Vec<_> = layers
                .iter()
                .chain(following)
                .filter(|layer| {
                    layer.domain.as_deref().is_none_or(|domain| {
                        untaught.contains(domain) && seen.insert(domain.to_string())
                    })
                })
                .cloned()
                .collect();
            let (body, mut kept) = (self.select)(untaught, &layers, finish);
            if !body.is_object() {
                return (body, kept);
            }
            kept.extend(
                layers
                    .iter()
                    .filter(|layer| {
                        !marks_named(&body[LEFT_OUT_KEY])
                            .iter()
                            .any(|(name, _)| name == layer.name)
                    })
                    .filter_map(|layer| layer.domain.as_ref().map(ToString::to_string)),
            );
            (body, kept)
        });
        selection.native = native;
        selection.finish = finish;
        selection
    }

    pub(crate) fn with_status(self, bar: crate::status_bar::StatusBar) -> Self {
        let finish = self.finish.clone();
        let native = self.native.clone();
        let mut domains = self.domains.clone();
        if bar.has_pile() {
            domains.push(crate::status_bar::MAIL_PILE_DOMAIN.into());
        }
        let mut selection = Self::new(domains, move |untaught, following, finish| {
            let mut layers = bar.layers(untaught);
            layers.extend_from_slice(following);
            let (body, mut kept) = (self.select)(untaught, &layers, finish);
            if body.pointer("/status_bar/mail_pile").is_some() {
                kept.insert(crate::status_bar::MAIL_PILE_DOMAIN.into());
            }
            (body, kept)
        });
        selection.native = native;
        selection.finish = finish;
        selection
    }

    pub(crate) fn with_candidates(mut self, body: Value) -> Self {
        self.native = body
            .is_object()
            .then(|| std::sync::Arc::new(Answer::from_selected(body)));
        self
    }

    pub(crate) fn with_finish(mut self, finish: Finish) -> Self {
        self.finish = Some(finish);
        self
    }

    pub(crate) fn untracked(&self) -> Value {
        self.selected(&self.domains.iter().cloned().collect()).0
    }

    pub(crate) fn candidates(&self) -> Option<Value> {
        self.native.as_ref().map(|answer| answer.candidates())
    }

    /// The call owner keeps native forms until the writer's final selection.
    pub(crate) fn before_delivery(&self) -> Value {
        if crate::write_receipts::defer_selection(self.clone())
            && let Some(candidates) = self.candidates()
        {
            return candidates;
        }
        self.untracked()
    }

    fn selected(&self, untaught: &BTreeSet<String>) -> (Value, BTreeSet<String>) {
        (self.select)(untaught, &[], self.finish.as_ref())
    }
}

/// **A capture's body and the layers it hands the composer.** A bare body has
/// none.
pub(crate) struct LayeredBody(pub(crate) Value, pub(crate) Vec<Layer>);

impl From<Value> for LayeredBody {
    fn from(body: Value) -> Self {
        Self(body, Vec::new())
    }
}

impl Jojobot {
    /// **The skill offers an act makes, as teaching notes**: one per skill, the
    /// least urgent kind, each spent under its own domain only if served.
    pub(crate) async fn skill_offer_notes(
        &self,
        act: crate::orientation::skills::Act,
        caller: &Caller,
        notes: &mut Vec<TeachingNote>,
    ) {
        for (skill, domain, line) in self.skill_offers_for(act, caller).await {
            notes.push(TeachingNote::new(skill, domain, line, Tier::Low));
        }
    }

    /// **What a capture receipt serves, and the teachings it spends for it.** A
    /// part that is dropped spends nothing: a possible-subject note spends the
    /// rows of the things it names, a carry hint its domain, a type step its
    /// ledger key and a teaching note its domain, each only if the receipt still
    /// carries it once the composer has chosen. Selection removes domains that
    /// another receipt taught before composing against the current State in
    /// the writer. A smaller set can then promote the next suggestion. The
    /// writer commits only the kept domains once. Bulk items hold their domains
    /// until the merged receipt is delivered. A failed ledger write serves the
    /// core without the teachings it could not record.
    pub(crate) async fn own_capture_receipt(
        &self,
        receipt: impl Into<LayeredBody>,
        caller: &Caller,
        carry_hint: bool,
        owed: &[OwedUnlock],
        possible: Option<PossibleSubject>,
        notes: Vec<TeachingNote>,
    ) -> Value {
        let LayeredBody(body, layers) = receipt.into();
        let (body, layers) = super::receipt::split(body, layers);
        let mut receipt = CaptureSelection::new(body.clone(), carry_hint, owed, possible, notes);
        receipt.add_layers(layers);
        if crate::write_receipts::single_write() {
            crate::write_receipts::defer_capture(receipt);
            return body;
        }
        if crate::teaching::BATCH_SPENDS.try_with(|_| ()).is_err() {
            return self.deliver_capture_receipt(receipt, caller).await;
        }
        let mut available = BTreeSet::new();
        for domain in receipt.domains() {
            if self.untaught(&domain, caller).await {
                available.insert(domain);
            }
        }
        let (served, kept) = receipt.clone().select(&available);
        crate::teaching::BATCH_SPENDS.with(|held| {
            let mut held = held.lock().expect("a batch's spends are poisoned");
            for domain in &kept {
                if !held.contains(domain) {
                    held.push(domain.clone());
                }
            }
        });
        // **A bulk capture's item hands up what it served**, by key, so
        // the batch that merges the receipts can take out one lost part.
        let lost = receipt.domains().difference(&kept).cloned().collect();
        let _ = crate::teaching::BATCH_SERVED.try_with(|sink| {
            let mut sink = sink.lock().expect("a batch's served parts are poisoned");
            if served.get("possible_subject_note").is_some()
                && let Some(possible) = receipt.possible.and_then(|note| note.without(&lost))
            {
                sink.possible.push(possible);
            }
            if served.get("unlocks").is_some() {
                sink.owed.extend(
                    receipt
                        .owed
                        .into_iter()
                        .filter(|(key, _)| kept.contains(key)),
                );
            }
            sink.teaching.extend(
                receipt
                    .notes
                    .into_iter()
                    .filter(|note| kept.contains(note.domain.as_ref()))
                    .map(|note| (note.domain.into_owned(), note.text)),
            );
        });
        served
    }

    pub(crate) async fn deliver_capture_receipt(
        &self,
        receipt: CaptureSelection,
        caller: &Caller,
    ) -> Value {
        let domains: Vec<String> = receipt.domains().into_iter().collect();
        let candidate = receipt.clone();
        match self
            .select_receipt(caller, &domains, move |untaught| candidate.select(untaught))
            .await
        {
            Ok(body) => body,
            Err(error) => {
                tracing::warn!(%error, "receipt teachings could not be recorded");
                receipt.select(&BTreeSet::new()).0
            }
        }
    }

    pub(crate) async fn deliver_teaching_selection(
        &self,
        selection: TeachingSelection,
        caller: &Caller,
    ) -> Value {
        let candidate = selection.clone();
        match self
            .select_receipt(caller, &selection.domains, move |untaught| {
                candidate.selected(untaught)
            })
            .await
        {
            Ok(body) => body,
            Err(error) => {
                tracing::warn!(%error, "answer teachings could not be recorded");
                selection.selected(&BTreeSet::new()).0
            }
        }
    }

    async fn select_receipt(
        &self,
        caller: &Caller,
        domains: &[String],
        select: impl FnOnce(&BTreeSet<String>) -> (Value, BTreeSet<String>) + Send + 'static,
    ) -> Result<Value, jojobot_domain::teaching::TeachingError> {
        let selected = std::sync::Arc::new(std::sync::Mutex::new(None));
        let output = selected.clone();
        let setting = self.call_budget(Some(caller));
        let kept = self
            .teachings
            .select_contacts(
                &caller.sid,
                domains,
                Box::new(move |untaught| {
                    // The writer task does not inherit the caller's task locals.
                    let (body, kept) =
                        crate::settings::CALL_BUDGET.sync_scope(setting, || select(untaught));
                    *output.lock().expect("a receipt selection is poisoned") = Some(body);
                    kept
                }),
                self.clock().now(),
            )
            .await?;
        self.remember_teaching_selection(caller, &kept);
        Ok(selected
            .lock()
            .expect("a receipt selection is poisoned")
            .take()
            .expect("a successful selection ran the composer"))
    }
}

/// The advisory parts of a capture receipt, by the key each is served under.
/// The composer ranks by tier, then by cost, so inside a tier the cheaper
/// layer ranks first and declaration order breaks only an equal cost. A wrong
/// subject outranks every other suggestion, and what the write unlocked is the
/// least urgent.
/// **A fact about what the write did is not here**: a status outside the
/// vocabulary and a view that narrows nothing say how the write stands, so they
/// stay in the core and always ship.
const SUGGESTIONS: [(&str, Tier); 3] = [
    ("possible_subject_note", Tier::High),
    ("hint", Tier::Medium),
    ("unlocks", Tier::Low),
];

/// Owned candidates cross the writer's task boundary with the caller's budget.
/// The final composition uses the ledger's current untaught domains.
#[derive(Clone)]
pub(crate) struct CaptureSelection {
    body: Value,
    carry_hint: bool,
    possible: Option<PossibleSubject>,
    owed: Vec<(String, String)>,
    notes: Vec<TeachingNote>,
    layers: Vec<Layer>,
    limit: usize,
}

impl CaptureSelection {
    pub(crate) fn into_selection(self) -> TeachingSelection {
        let candidates = self.body.clone();
        TeachingSelection::new(
            self.domains().into_iter().collect(),
            move |untaught, layers, finish| {
                let mut receipt = self.clone();
                receipt.add_layers(layers.to_vec());
                receipt.select_with_finish(untaught, finish)
            },
        )
        .with_candidates(candidates)
    }
    fn new(
        body: Value,
        carry_hint: bool,
        owed: &[OwedUnlock],
        possible: Option<PossibleSubject>,
        notes: Vec<TeachingNote>,
    ) -> Self {
        Self {
            body,
            carry_hint,
            possible,
            owed: owed
                .iter()
                .map(|step| (step.key.clone(), step.sentence.clone()))
                .collect(),
            notes,
            layers: Vec::new(),
            limit: crate::settings::budget().limit(),
        }
    }

    pub(crate) fn core(body: Value) -> Self {
        Self::new(body, false, &[], None, Vec::new())
    }

    pub(crate) fn set_body(&mut self, body: Value) {
        self.body = body;
    }

    pub(crate) fn set_possible(&mut self, possible: PossibleSubject) {
        self.possible = Some(possible);
    }

    pub(crate) fn add_layers(&mut self, layers: Vec<Layer>) {
        self.layers.extend(layers);
    }

    fn domains(&self) -> BTreeSet<String> {
        let mut domains: BTreeSet<String> = self
            .possible
            .iter()
            .flat_map(PossibleSubject::keys)
            .map(str::to_string)
            .chain(self.owed.iter().map(|(key, _)| key.clone()))
            .chain(self.notes.iter().map(|note| note.domain.to_string()))
            .chain(
                self.layers
                    .iter()
                    .filter_map(|layer| layer.domain.as_ref().map(ToString::to_string)),
            )
            .collect();
        if self.carry_hint {
            domains.insert(super::list_carry::PLAN_CARRY_DOMAIN.into());
        }
        domains
    }

    fn select(self, untaught: &BTreeSet<String>) -> (Value, BTreeSet<String>) {
        self.select_with_finish(untaught, None)
    }

    fn select_with_finish(
        mut self,
        untaught: &BTreeSet<String>,
        finish: Option<&Finish>,
    ) -> (Value, BTreeSet<String>) {
        let lost = self.domains().difference(untaught).cloned().collect();
        if let Some(possible) = self.possible.take() {
            self.possible = possible.without(&lost);
            let object = self
                .body
                .as_object_mut()
                .expect("a capture receipt is an object");
            match &self.possible {
                Some(rest) => {
                    object.insert("possible_subject_note".into(), rest.note().into());
                }
                None => {
                    object.remove("possible_subject_note");
                }
            }
        }
        if self.body.get("unlocks").is_some() && !self.owed.is_empty() {
            // One step goes for each lost key, so shared sentences keep the
            // step belonging to a key that is still available.
            let steps = self.body["unlocks"]["steps"]
                .as_array_mut()
                .expect("the served block came from the body");
            for (key, sentence) in &self.owed {
                if lost.contains(key)
                    && let Some(at) = steps
                        .iter()
                        .position(|step| step["unlocks"].as_str() == Some(sentence))
                {
                    steps.remove(at);
                }
            }
            if steps.is_empty() {
                self.body.as_object_mut().unwrap().remove("unlocks");
            }
        }
        if self.carry_hint && lost.contains(super::list_carry::PLAN_CARRY_DOMAIN) {
            self.body.as_object_mut().unwrap().remove("hint");
        }
        self.notes
            .retain(|note| untaught.contains(note.domain.as_ref()));
        let mut seen = BTreeSet::new();
        self.layers.retain(|layer| {
            layer
                .domain
                .as_deref()
                .is_none_or(|domain| untaught.contains(domain) && seen.insert(domain.to_string()))
        });
        let composed =
            compose_receipt_within(self.body, &self.notes, &self.layers, self.limit, finish);
        let mut kept = BTreeSet::new();
        if composed.served.get("possible_subject_note").is_some() {
            kept.extend(
                self.possible
                    .iter()
                    .flat_map(PossibleSubject::keys)
                    .map(str::to_string),
            );
        }
        if self.carry_hint && composed.served.get("hint").is_some() {
            kept.insert(super::list_carry::PLAN_CARRY_DOMAIN.into());
        }
        if composed.served.get("unlocks").is_some() {
            kept.extend(
                self.owed
                    .into_iter()
                    .map(|(key, _)| key)
                    .filter(|key| untaught.contains(key)),
            );
        }
        kept.extend(
            self.notes
                .iter()
                .filter(|note| !composed.left_out.iter().any(|left| left.layer == note.name))
                .map(|note| note.domain.to_string()),
        );
        kept.extend(
            self.layers
                .iter()
                .filter(|layer| {
                    !composed
                        .left_out
                        .iter()
                        .any(|left| left.layer == layer.name)
                })
                .filter_map(|layer| layer.domain.as_ref().map(ToString::to_string)),
        );
        (composed.served, kept)
    }
}

/// **The suggestion a ledger domain was spent for**, by the prefix each
/// suggestion's rows are written under. A domain no suggestion owns, such as a
/// teaching note's, answers `None`.
fn suggestion_of(domain: &str) -> Option<&'static str> {
    if domain.starts_with(super::possible_subject::NOTED_DOMAIN) {
        Some("possible_subject_note")
    } else if domain.starts_with(super::unlocks::TYPE_UNLOCKS_DOMAIN) {
        Some("unlocks")
    } else if domain == super::list_carry::PLAN_CARRY_DOMAIN {
        Some("hint")
    } else {
        None
    }
}

/// **The `(layer, call)` pairs an account of what was left out names**, whichever
/// of its three forms it is written in. The compact object form keeps its calls
/// apart from its layers; with one call it applies to every layer, and with
/// several the pairing is gone, so each layer is given the call every capture
/// layer is returned by.
fn marks_named(account: &Value) -> Vec<(String, String)> {
    let call_of = |value: &Value| value.as_str().unwrap_or(RETURNED_BY).to_string();
    let mut marks = Vec::new();
    match account {
        Value::Array(entries) => {
            for entry in entries {
                if let Some(layer) = entry["layer"].as_str() {
                    marks.push((layer.to_string(), call_of(&entry["call"])));
                }
                for layer in entry["layers"].as_array().into_iter().flatten() {
                    if let Some(layer) = layer.as_str() {
                        marks.push((layer.to_string(), call_of(&entry["call"])));
                    }
                }
            }
        }
        Value::Object(_) => {
            let calls = account["calls"].as_str().unwrap_or_default();
            let call = if calls.contains(", ") || calls.is_empty() {
                RETURNED_BY
            } else {
                calls
            };
            for layer in account["layers"].as_array().into_iter().flatten() {
                if let Some(layer) = layer.as_str() {
                    marks.push((layer.to_string(), call.to_string()));
                }
            }
        }
        _ => {}
    }
    marks
}

/// **A batch's merged receipt, composed once**: the items' notes were each
/// composed by their own item, so the merge can hold more than one suggestion.
/// The owner keeps the top-ranked one. The spends the batch held back come back
/// without the domains of every suggestion the receipt no longer carries, since
/// a suggestion nobody was shown stays owed.
#[cfg(test)]
pub(crate) fn own_batch_receipt(body: Value, spends: Vec<String>) -> (Value, Vec<String>) {
    own_batch_receipt_within(body, spends, crate::settings::budget().limit())
}

fn own_batch_receipt_within(
    mut body: Value,
    spends: Vec<String>,
    limit: usize,
) -> (Value, Vec<String>) {
    let earlier = body
        .as_object_mut()
        .and_then(|core| core.remove(LEFT_OUT_KEY));
    let held: Vec<&'static str> = SUGGESTIONS
        .iter()
        .map(|(key, _)| *key)
        .filter(|key| body.get(*key).is_some())
        .collect();
    let mut served = compose_receipt_within(body, &[], &[], limit, None).served;
    let dropped: Vec<&'static str> = held
        .into_iter()
        .filter(|key| served.get(*key).is_none())
        .collect();
    // What the items left out stays named unless the receipt serves it after all.
    // **An account is read by the layers it names, in any of its three forms**,
    // and written back in the form the composer chose for this receipt.
    let made = served.get(LEFT_OUT_KEY).cloned();
    let mut named = made.as_ref().map(marks_named).unwrap_or_default();
    for (layer, call) in earlier.as_ref().map(marks_named).unwrap_or_default() {
        if served.get(&layer).is_none() && !named.iter().any(|(held, _)| *held == layer) {
            named.push((layer, call));
        }
    }
    let omitted: Vec<(&str, &str)> = named
        .iter()
        .map(|(layer, call)| (layer.as_str(), call.as_str()))
        .collect();
    if let Some(object) = served.as_object_mut()
        && !omitted.is_empty()
    {
        let form = match &made {
            Some(Value::Object(_)) => Form::Floor,
            Some(Value::Array(entries))
                if entries.iter().any(|entry| entry.get("layers").is_some()) =>
            {
                Form::Grouped
            }
            _ => Form::Full,
        };
        object.insert(LEFT_OUT_KEY.to_string(), account_of(&omitted, form));
    }
    let kept = spends
        .into_iter()
        .filter(|domain| suggestion_of(domain).is_none_or(|key| !dropped.contains(&key)))
        .collect();
    (served, kept)
}

/// **What the items of a batch served, by the ledger key each spent.** An item
/// composes its own receipt, so the batch's merged text no longer says which key
/// bought which sentence. The parts stay here, per key, so a key another receipt
/// spent first takes out only the part it bought.
#[derive(Clone, Default)]
pub(crate) struct ServedParts {
    /// The possible-subject notes the items served, each with its things' rows.
    pub(crate) possible: Vec<PossibleSubject>,
    /// The type steps the items served, by ledger key and sentence.
    pub(crate) owed: Vec<(String, String)>,
    /// The teaching notes the items served, by ledger domain and text.
    pub(crate) teaching: Vec<(String, String)>,
}

impl Jojobot {
    /// **The batch's merged receipt, composed by the owner, and the rows it
    /// spends.** The writer removes the parts whose domains another receipt
    /// taught first, then composes the merged receipt against the current State.
    /// Only the kept domains are committed. A smaller candidate set can promote
    /// the next suggestion without a second spend.
    pub(crate) async fn deliver_batch_receipt(
        &self,
        body: Value,
        spends: Vec<String>,
        parts: &ServedParts,
        caller: &Caller,
    ) -> Value {
        let limit = crate::settings::budget().limit();
        let candidates = body.clone();
        let (candidate, domains, owned) = (body, spends.clone(), parts.clone());
        let selection = TeachingSelection::new(spends, move |untaught, layers, finish| {
            let (body, kept) = select_batch_receipt(
                candidate.clone(),
                domains.clone(),
                owned.clone(),
                limit,
                untaught,
            );
            let answer = Answer::from_selected(body)
                .with_layers(layers)
                .with_finisher(finish);
            (
                crate::answer::compose::compose(
                    &answer,
                    crate::settings::budget(),
                    &BTreeSet::new(),
                )
                .served,
                kept,
            )
        })
        .with_candidates(candidates);
        if crate::write_receipts::defer_selection(selection.clone()) {
            return selection
                .candidates()
                .expect("a batch receipt is an object");
        }
        self.deliver_teaching_selection(selection, caller).await
    }
}

fn select_batch_receipt(
    mut body: Value,
    mut spends: Vec<String>,
    mut parts: ServedParts,
    limit: usize,
    untaught: &BTreeSet<String>,
) -> (Value, BTreeSet<String>) {
    let lost = spends
        .iter()
        .filter(|domain| !untaught.contains(*domain))
        .cloned()
        .collect();
    parts.take_out(&lost, &mut body);
    spends.retain(|domain| untaught.contains(domain));
    let (served, kept) = own_batch_receipt_within(body, spends, limit);
    (served, kept.into_iter().collect())
}

impl ServedParts {
    /// **Take out of the merged body the parts the lost keys bought**, and
    /// forget them. A step two keys share stays while a key behind it is not
    /// lost, since the batch merged the items' equal steps into one.
    fn take_out(&mut self, lost: &BTreeSet<String>, body: &mut Value) {
        let Some(object) = body.as_object_mut() else {
            return;
        };
        if !self.possible.is_empty() {
            let mut notes: Vec<String> = Vec::new();
            self.possible = std::mem::take(&mut self.possible)
                .into_iter()
                .filter_map(|note| note.without(lost))
                .collect();
            for note in self.possible.iter().map(PossibleSubject::note) {
                if !notes.contains(&note) {
                    notes.push(note);
                }
            }
            if notes.is_empty() {
                object.remove("possible_subject_note");
            } else {
                object.insert("possible_subject_note".into(), notes.join("\n\n").into());
            }
        }
        let gone_sentences: Vec<String> = self
            .owed
            .iter()
            .filter(|(key, _)| lost.contains(key))
            .map(|(_, sentence)| sentence.clone())
            .collect();
        self.owed.retain(|(key, _)| !lost.contains(key));
        if !gone_sentences.is_empty() {
            let kept: Vec<&String> = self.owed.iter().map(|(_, sentence)| sentence).collect();
            if let Some(steps) = object
                .get_mut("unlocks")
                .and_then(|block| block.get_mut("steps"))
                .and_then(Value::as_array_mut)
            {
                steps.retain(|step| {
                    let sentence = step["unlocks"].as_str().unwrap_or_default();
                    !gone_sentences.iter().any(|gone| gone == sentence)
                        || kept.iter().any(|held| held.as_str() == sentence)
                });
                if steps.is_empty() {
                    object.remove("unlocks");
                }
            }
        }
        let gone_lines: Vec<String> = self
            .teaching
            .iter()
            .filter(|(domain, _)| lost.contains(domain))
            .map(|(_, text)| text.clone())
            .collect();
        self.teaching.retain(|(domain, _)| !lost.contains(domain));
        if !gone_lines.is_empty() {
            let kept: Vec<&String> = self.teaching.iter().map(|(_, text)| text).collect();
            if let Some(lines) = object.get_mut("teaching").and_then(Value::as_array_mut) {
                lines.retain(|line| {
                    let text = line.as_str().unwrap_or_default();
                    !gone_lines.iter().any(|gone| gone == text)
                        || kept.iter().any(|held| held.as_str() == text)
                });
                if lines.is_empty() {
                    object.remove("teaching");
                }
            }
        }
        if lost.contains(super::list_carry::PLAN_CARRY_DOMAIN) {
            object.remove("hint");
        }
    }
}

/// **The one exit of every capture answer**, a refusal and a note-free answer
/// included. An answer that carries no `status`, still holds two or more
/// suggestions and has not been composed, is composed here: nothing it holds has
/// been spent, since a path that spends builds its answer through
/// [`Jojobot::own_capture_receipt`]. A refusal, which always carries a `status`,
/// and any other answer leave exactly as built.
pub(crate) fn finish_native(body: Value) -> Value {
    let holds = |key: &str| body.get(key).is_some();
    let suggestions = SUGGESTIONS.iter().filter(|(key, _)| holds(key)).count();
    if suggestions < 2 || holds("status") || holds(LEFT_OUT_KEY) || holds(OVER_BUDGET_KEY) {
        return body;
    }
    compose_receipt(body, &[]).served
}

/// The call that returns a left-out suggestion's ground: the thing it is about.
/// **Ground, not the suggestion itself**: `recall` does not return a hint or an
/// unlocks block, it returns the thing and its claims that the suggestion is
/// about, which is what a bot reads to judge the suggestion for itself.
const RETURNED_BY: &str = "recall";

/// **The finished receipt, composed**: its core whole, the one top-ranked
/// suggestion and the teaching notes in ranked order. Every other suggestion is
/// dropped without trace. The bot's setting picks the budget and the suggestion
/// is what it bounds: a teaching note is said once a session, its ledger bounds
/// it, and it ships whatever the budget says. Teaching already in the core ships first and unranked, as every
/// other verb's does.
fn compose_receipt(body: Value, notes: &[TeachingNote]) -> Composed {
    compose_receipt_within(body, notes, &[], crate::settings::budget().limit(), None)
}

fn compose_receipt_within(
    mut body: Value,
    notes: &[TeachingNote],
    extra: &[Layer],
    limit: usize,
    finish: Option<&Finish>,
) -> Composed {
    let aliases = super::receipt::alias_layer(&mut body);
    let Value::Object(mut core) = body else {
        return Composed::of(body);
    };
    let held = core.remove(TEACHING_SLOT);
    let mut layers: Vec<Layer> = SUGGESTIONS
        .iter()
        .filter_map(|(key, tier)| {
            let held = core.remove(*key)?;
            Some(Layer::new(key, Kind::Suggestion, *tier, RETURNED_BY, held))
        })
        .collect();
    layers.extend(notes.iter().map(|note| {
        Layer::new(
            note.name,
            Kind::Note,
            note.tier,
            RETURNED_BY,
            Value::String(note.text.clone()),
        )
        .taught_once(note.domain.clone())
        .in_slot(TEACHING_SLOT)
        .outside_the_budget()
    }));
    layers.extend_from_slice(extra);
    layers.extend(aliases);
    if let Some(held) = held {
        layers.insert(
            0,
            Layer::new("held_teaching", Kind::Core, Tier::High, RETURNED_BY, held)
                .in_slot(TEACHING_SLOT),
        );
    }
    if layers.is_empty() && finish.is_none() {
        Composed::of(Value::Object(core))
    } else {
        compose_within(
            &Answer::new(Value::Object(core), layers).with_finisher(finish),
            limit,
            &BTreeSet::new(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::TeachingNote;
    use crate::CaptureArgs;
    use crate::answer::compose::{Budget, Tier};
    use crate::harness::*;
    use crate::memory::testing::*;
    use crate::memory::unlocks::OwedUnlock;
    use rmcp::handler::server::wrapper::Parameters;
    use serde_json::{Value, json};

    fn the_caller() -> crate::caller::Caller {
        crate::caller::Caller {
            sid: crate::sid::Sid(TEST_RUN.into()),
            bot: jojobot_domain::memory::EntityId("bot:gamma".into()),
            card: None,
            zone: None,
            day: None,
        }
    }

    #[test]
    fn s6_native_candidates_keep_one_layer_per_domain_before_construction() {
        use super::TeachingSelection;
        use crate::answer::compose::{Answer, Kind, Layer};

        let first = Layer::new(
            "how_to_read",
            Kind::Note,
            Tier::Medium,
            "recall",
            json!("recall thing:alpha"),
        )
        .taught_once("receipt-note:how_to_read");
        let repeated = Layer::new(
            "how_to_read",
            Kind::Note,
            Tier::Medium,
            "recall",
            json!("recall thing:beta"),
        )
        .taught_once("receipt-note:how_to_read");
        let independent = Layer::new(
            "revision_note",
            Kind::Note,
            Tier::Medium,
            "recall",
            json!("recall thing:gamma"),
        )
        .taught_once("receipt-note:revision_note");
        let selection = TeachingSelection::answer(Answer::new(
            json!({"id": "thing:alpha"}),
            vec![first.clone()],
        ))
        .with_layers(vec![repeated, independent.clone()]);
        let candidates = selection.candidates().expect("native candidates");
        assert_eq!(candidates["how_to_read"], first.body);
        assert_eq!(candidates["revision_note"], independent.body);
        let delivered = selection.untracked();
        assert_eq!(delivered["how_to_read"], candidates["how_to_read"]);
        assert_eq!(delivered["revision_note"], candidates["revision_note"]);
        assert!(delivered.get("left_out").is_none(), "{delivered}");
    }

    /// A receipt that carries an `unlocks` block of the steps given, by sentence.
    fn a_receipt_with_steps(sentences: &[&str]) -> Value {
        let steps: Vec<Value> = sentences
            .iter()
            .map(
                |sentence| json!({"type": "journey", "add": ["departs_from"], "unlocks": sentence}),
            )
            .collect();
        json!({"address": "thing:delta#f1", "unlocks": {"holds": {"keys": 1, "records": 1}, "steps": steps}})
    }

    fn owed(key: &str, sentence: &str) -> OwedUnlock {
        OwedUnlock {
            key: key.into(),
            sentence: sentence.into(),
        }
    }

    /// A batch's merged receipt: a note and a type step, with the marks its
    /// items left, and a core padded by `pad` characters.
    fn a_merged_batch_receipt(marks: Value, pad: usize) -> Value {
        let mut receipt = a_receipt_with_steps(&["Set returns_on in sets"]);
        receipt["possible_subject_note"] = json!("The words also name thing:delta.");
        receipt["filler"] = json!("x".repeat(pad));
        if !marks.is_null() {
            receipt["left_out"] = marks;
        }
        receipt
    }

    /// The layers an account names, in the order it names them.
    fn named_in(receipt: &Value) -> Vec<String> {
        super::marks_named(&receipt["left_out"])
            .into_iter()
            .map(|(layer, _)| layer)
            .collect()
    }

    /// **A batch names what its items left out unless the receipt serves it
    /// after all.** The note outranks the step, so the step is dropped and named;
    /// the item's mark for the hint stays; and an item's mark for the note, which
    /// the receipt serves, is not kept.
    #[test]
    fn a_batch_names_what_it_left_out_and_not_what_it_serves() {
        let marks = json!([
            {"layer": "hint", "call": "recall"},
            {"layer": "possible_subject_note", "call": "recall"},
        ]);
        let (served, _) = super::own_batch_receipt(a_merged_batch_receipt(marks, 0), Vec::new());
        assert!(served["possible_subject_note"].is_string(), "{served}");
        assert!(served.get("unlocks").is_none(), "{served}");
        let mut named = named_in(&served);
        named.sort();
        assert_eq!(named, ["hint", "unlocks"], "{served}");
    }

    /// A suggestion dropped by the batch owner leaves its earned domain free.
    #[test]
    fn a_batch_spends_only_the_suggestion_it_serves() {
        let spends = vec![
            "possible-subject:delta".to_string(),
            "type-unlocks:delta".to_string(),
        ];
        let (served, kept) =
            super::own_batch_receipt(a_merged_batch_receipt(Value::Null, 0), spends);
        assert!(served.get("possible_subject_note").is_some(), "{served}");
        assert!(served.get("unlocks").is_none(), "{served}");
        assert_eq!(kept, ["possible-subject:delta"]);
    }

    /// **A mark an item left for a layer the batch serves is removed**, and with
    /// no layer left out the account goes.
    #[test]
    fn a_mark_for_a_layer_the_batch_serves_is_removed() {
        let mut receipt = a_receipt_with_steps(&["Set returns_on in sets"]);
        receipt["left_out"] = json!([{"layer": "unlocks", "call": "recall"}]);
        let (served, _) = super::own_batch_receipt(receipt, Vec::new());
        assert!(served["unlocks"].is_object(), "{served}");
        assert!(served.get("left_out").is_none(), "{served}");
    }

    /// **A mark an item left for a layer that is not a suggestion is kept**, in
    /// each form, with the call the item named.
    #[test]
    fn a_mark_for_a_layer_that_is_not_a_suggestion_is_kept() {
        let (served, _) = super::own_batch_receipt(
            a_merged_batch_receipt(json!([{"layer": "teaching:claims", "call": "search"}]), 0),
            Vec::new(),
        );
        assert!(
            served["left_out"].as_array().is_some_and(
                |marks| marks.contains(&json!({"layer": "teaching:claims", "call": "search"}))
            ),
            "the call the item named is kept: {served}"
        );
        for marks in [
            json!([{"layer": "teaching:claims", "call": "recall"}]),
            json!([{"call": "recall", "layers": ["teaching:claims"]}]),
            json!({"layers": ["teaching:claims"], "calls": "recall"}),
        ] {
            let (served, _) =
                super::own_batch_receipt(a_merged_batch_receipt(marks.clone(), 0), Vec::new());
            let named = named_in(&served);
            assert!(
                named.iter().any(|layer| layer == "teaching:claims"),
                "{marks}: {served}"
            );
            assert!(
                named.iter().any(|layer| layer == "unlocks"),
                "the batch's own omission stays: {served}"
            );
        }
    }

    /// **An item's compact account joins the batch's**: its layers are read
    /// whichever form it is written in.
    #[test]
    fn an_items_compact_account_joins_the_batchs_account() {
        for marks in [
            json!([{"call": "recall", "layers": ["hint"]}]),
            json!({"layers": ["hint"], "calls": "recall"}),
        ] {
            let (served, _) =
                super::own_batch_receipt(a_merged_batch_receipt(marks.clone(), 0), Vec::new());
            let mut named = named_in(&served);
            named.sort();
            assert_eq!(named, ["hint", "unlocks"], "{marks}: {served}");
        }
    }

    /// **A compact account the composer made stays compact, and keeps its
    /// marks beside the items'.** A core near the limit makes the composer write
    /// the names alone.
    #[test]
    fn a_compact_account_of_the_composer_keeps_its_marks_and_the_items() {
        let marks = json!([{"layer": "hint", "call": "recall"}]);
        let ceiling = Budget::of_setting(false).ceiling;
        let compact = (ceiling - 400..=ceiling)
            .map(|pad| {
                super::own_batch_receipt(a_merged_batch_receipt(marks.clone(), pad), Vec::new()).0
            })
            .find(|served| served["left_out"].is_object())
            .expect("some core size makes the composer write a compact account");
        // The core is near the limit, so the composer may leave the note out too.
        let named = named_in(&compact);
        for layer in ["hint", "unlocks"] {
            assert!(named.iter().any(|name| name == layer), "{layer}: {compact}");
        }
        assert!(
            named.iter().all(|name| compact.get(name).is_none()),
            "a layer named as left out is not served: {compact}"
        );
    }

    /// **A step whose key another receipt spent first is taken out of the
    /// block**, and the steps whose keys are still free ship and are spent. A
    /// block left with no step goes with them.
    #[tokio::test]
    async fn a_step_another_receipt_spent_first_is_not_served() {
        let jojobot = handler();
        let caller = the_caller();
        assert!(
            jojobot
                .first_contact("type-unlocks:taken", Some(&caller))
                .await,
            "the other receipt spends the key first"
        );
        let both = jojobot
            .own_capture_receipt(
                a_receipt_with_steps(&["taken step", "free step"]),
                &caller,
                false,
                &[
                    owed("type-unlocks:taken", "taken step"),
                    owed("type-unlocks:free", "free step"),
                ],
                None,
                Vec::new(),
            )
            .await;
        let steps = both["unlocks"]["steps"]
            .as_array()
            .expect("a block with a step");
        assert_eq!(steps.len(), 1, "only the free step ships: {both}");
        assert_eq!(steps[0]["unlocks"], "free step", "{both}");
        assert!(
            !jojobot
                .first_contact("type-unlocks:free", Some(&caller))
                .await,
            "the step that shipped is spent"
        );

        let none = jojobot
            .own_capture_receipt(
                a_receipt_with_steps(&["taken step"]),
                &caller,
                false,
                &[owed("type-unlocks:taken", "taken step")],
                None,
                Vec::new(),
            )
            .await;
        assert!(
            none.get("unlocks").is_none(),
            "a block with no step left is not served: {none}"
        );
    }

    /// **A carry hint that is lost to another receipt lets the block ship, and
    /// the block then spends its keys.** The hint outranks the block, so the
    /// block is dropped while the hint stands; when the hint's spend fails the
    /// receipt is chosen again without it.
    #[tokio::test]
    async fn a_lost_carry_hint_lets_the_block_ship_and_spend() {
        let jojobot = handler();
        let caller = the_caller();
        assert!(
            jojobot
                .first_contact(crate::memory::list_carry::PLAN_CARRY_DOMAIN, Some(&caller))
                .await,
            "another receipt spent the carry teaching first"
        );
        let mut body = a_receipt_with_steps(&["step"]);
        body["hint"] = json!("carry the open entries");
        let served = jojobot
            .own_capture_receipt(
                body,
                &caller,
                true,
                &[owed("type-unlocks:step", "step")],
                None,
                Vec::new(),
            )
            .await;
        assert!(
            served.get("hint").is_none(),
            "the lost hint is not served: {served}"
        );
        assert_eq!(
            served["unlocks"]["steps"].as_array().map(Vec::len),
            Some(1),
            "the block ships once the hint is gone: {served}"
        );
        assert!(
            !jojobot
                .first_contact("type-unlocks:step", Some(&caller))
                .await,
            "the step that shipped is spent"
        );
    }

    /// **Two suggestions on one write: only the top-ranked ships, and the other
    /// is named in `left_out` with the call that returns it.** A heading written onto a document gets the
    /// "this is a claim about the document" hint, and its words name a known
    /// thing, which gets the "possible subject" note. A wrong subject outranks a
    /// feature hint. The keys are the wire's own and nothing outside this
    /// process declares them, so the literals are pinned here.
    #[tokio::test]
    async fn two_suggestions_on_one_write_ship_the_top_ranked_and_name_the_other() {
        let jojobot = handler();
        ensure(&jojobot, "thing:the-furnace").await;
        ensure(&jojobot, "document:alpha").await;
        make_bot(&jojobot, "gamma").await;
        let sid = booted(&jojobot, "gamma").await;
        after_the_first_contact_teaching(&jojobot, &sid).await;
        let receipt = json_of(
            &jojobot
                .capture(Parameters(CaptureArgs {
                    sid: Some(sid),
                    ..capture_args("document:alpha", "# The furnace's service is due in March")
                }))
                .await
                .expect("capture ok"),
        );
        assert_ne!(receipt["status"], "blocked", "the write lands: {receipt}");
        assert!(
            receipt["possible_subject_note"].is_string(),
            "the top-ranked suggestion ships: {receipt}"
        );
        assert!(
            receipt.get("hint").is_none(),
            "the lower suggestion does not: {receipt}"
        );
        assert_eq!(
            receipt["left_out"],
            json!([{"layer": "hint", "call": "recall"}]),
            "the lower suggestion is named with the call that returns it: {receipt}"
        );
    }

    /// **Every capture answer leaves through the owner's exit.** An answer that
    /// still holds two suggestions is composed there: the higher one ships and
    /// the other is named as left out. An answer with one suggestion, or none,
    /// leaves exactly as it was built.
    #[test]
    fn the_exit_chooses_between_two_suggestions_and_leaves_any_other_answer_alone() {
        let answer = super::finish_native;
        let two =
            answer(json!({"address": "thing:delta#f1", "hint": "h", "unlocks": {"steps": []}}));
        assert_eq!(two["hint"], "h", "{two}");
        assert!(two.get("unlocks").is_none(), "{two}");
        assert_eq!(two["left_out"][0]["layer"], "unlocks", "{two}");
        let one = json!({"address": "thing:delta#f1", "hint": "h"});
        assert_eq!(answer(one.clone()), one);
        // A refusal carries a `status` and leaves as it was built.
        let refusal = json!({"status": "blocked", "hint": "h", "unlocks": {"steps": []}});
        assert_eq!(answer(refusal.clone()), refusal);
    }

    /// **A fact about how the write stands ships beside a suggestion.** A status
    /// outside the vocabulary lands and counts as not finished, and the receipt
    /// says so in `status_word_note`. The words also name a known thing, which
    /// earns the suggestion. Both are served: the fact is core, never ranked.
    #[tokio::test]
    async fn a_status_word_note_ships_beside_a_suggestion() {
        let jojobot = handler();
        ensure(&jojobot, "thing:the-furnace").await;
        ensure(&jojobot, "work:atlas-root").await;
        make_bot(&jojobot, "gamma").await;
        let sid = booted(&jojobot, "gamma").await;
        after_the_first_contact_teaching(&jojobot, &sid).await;
        let receipt = json_of(
            &jojobot
                .capture(Parameters(CaptureArgs {
                    sid: Some(sid),
                    fields: Some([("status".to_string(), "nonsense".to_string())].into()),
                    ..capture_args("work:atlas-root", "The furnace's service is due in March")
                }))
                .await
                .expect("capture ok"),
        );
        assert!(
            receipt["status_word_note"].is_string(),
            "the fact about the status ships: {receipt}"
        );
        assert!(
            receipt["possible_subject_note"].is_string(),
            "the suggestion ships beside it: {receipt}"
        );
    }

    /// A session's first-contact teaching is outside the budget and crowds a
    /// suggestion out of its first receipts; an earlier capture says it, so the
    /// write under test is left with the suggestion and the facts.
    async fn after_the_first_contact_teaching(jojobot: &crate::Jojobot, sid: &str) {
        jojobot
            .capture(Parameters(CaptureArgs {
                sid: Some(sid.to_string()),
                ..capture_args("thing:the-furnace", "keeps the house warm")
            }))
            .await
            .expect("the first capture answers");
    }

    fn note(name: &'static str, domain: &'static str, text: &str, tier: Tier) -> TeachingNote {
        TeachingNote::new(name, domain, text, tier)
    }

    /// **A teaching note ships in the one `teaching` array, ranked by tier, and
    /// its domain is spent by the receipt that served it**: the next receipt
    /// finds it taught.
    #[tokio::test]
    async fn a_teaching_note_ships_ranked_and_is_spent_by_the_receipt_that_served_it() {
        let jojobot = handler();
        let caller = the_caller();
        let served = jojobot
            .own_capture_receipt(
                json!({"address": "thing:delta#f1"}),
                &caller,
                false,
                &[],
                None,
                vec![
                    note("teaching:low", "owner-test:low", "low note", Tier::Low),
                    note("teaching:high", "owner-test:high", "high note", Tier::High),
                ],
            )
            .await;
        assert_eq!(
            served["teaching"],
            json!(["high note", "low note"]),
            "{served}"
        );
        for domain in ["owner-test:low", "owner-test:high"] {
            assert!(
                !jojobot.untaught(domain, &caller).await,
                "{domain} is spent by the receipt that served it"
            );
        }
    }

    /// **A note whose domain another receipt spent first is not served**, and
    /// the note beside it still is, and is spent.
    #[tokio::test]
    async fn a_note_another_receipt_spent_first_is_not_served() {
        let jojobot = handler();
        let caller = the_caller();
        assert!(
            jojobot
                .first_contact("owner-test:taken", Some(&caller))
                .await,
            "the other receipt spends the domain first"
        );
        let served = jojobot
            .own_capture_receipt(
                json!({"address": "thing:delta#f1"}),
                &caller,
                false,
                &[],
                None,
                vec![
                    note(
                        "teaching:taken",
                        "owner-test:taken",
                        "taken note",
                        Tier::High,
                    ),
                    note("teaching:free", "owner-test:free", "free note", Tier::Low),
                ],
            )
            .await;
        assert_eq!(served["teaching"], json!(["free note"]), "{served}");
        assert!(
            !jojobot.untaught("owner-test:free", &caller).await,
            "the note that shipped is spent"
        );
    }

    /// **Teaching another part of the receipt already carries ships first**,
    /// ahead of the ranked notes, and is not ranked itself.
    #[tokio::test]
    async fn teaching_already_in_the_receipt_ships_ahead_of_the_ranked_notes() {
        let jojobot = handler();
        let served = jojobot
            .own_capture_receipt(
                json!({"address": "thing:delta#f1", "teaching": ["already there"]}),
                &the_caller(),
                false,
                &[],
                None,
                vec![note(
                    "teaching:one",
                    "owner-test:one",
                    "ranked note",
                    Tier::High,
                )],
            )
            .await;
        assert_eq!(
            served["teaching"],
            json!(["already there", "ranked note"]),
            "{served}"
        );
    }

    fn naming(things: &[(&str, &str)]) -> (super::PossibleSubject, serde_json::Value) {
        let possible = super::PossibleSubject::of("work:atlas-root", "work:atlas-root#f1", things);
        let body = json!({
            "address": "work:atlas-root#f1",
            "possible_subject_note": possible.note(),
            "hint": "a hint",
        });
        (possible, body)
    }

    #[tokio::test]
    async fn a6b_concurrent_receipts_select_and_spend_their_final_domains_once() {
        use jojobot_domain::log::{LogStore, Position};
        use std::sync::Arc;

        let log = Arc::new(jojobot_domain::log::testing::InMemoryLog::default());
        let teachings = Arc::new(jojobot_adapters::counted_rails::CountedTeachings::new(
            Arc::new(
                jojobot_adapters::teaching_log::LoggedTeachings::open(log.clone(), &[])
                    .await
                    .unwrap(),
            ),
        ));
        let mut jojobot = handler();
        jojobot.teachings = teachings.clone();
        let caller = the_caller();
        let receipt = || async {
            let (possible, body) = naming(&[("thing:the-furnace", "possible-subject:one")]);
            jojobot
                .own_capture_receipt(
                    body,
                    &caller,
                    true,
                    &[],
                    Some(possible),
                    vec![note("teaching:one", "a6b:one", "a note", Tier::High)],
                )
                .await
        };
        let (first, second) = tokio::join!(receipt(), receipt());
        let receipts = [first, second];
        for key in ["possible_subject_note", "hint", "teaching"] {
            assert_eq!(
                receipts
                    .iter()
                    .filter(|body| body.get(key).is_some())
                    .count(),
                1,
                "each candidate ships once; the lost suggestion gives way: {receipts:?}"
            );
        }
        assert_eq!(
            teachings.calls.writes(),
            2,
            "one writer selection per receipt: {:?}",
            teachings.calls.seen()
        );
        assert_eq!(teachings.calls.seen().get("select_contacts"), Some(&2));
        assert_eq!(log.read_from(Position(0), 10).await.unwrap().len(), 2);
    }

    /// **A possible-subject note spends the row of each thing it names when it
    /// ships**, and not before: the next receipt finds the rows taught.
    #[tokio::test]
    async fn a_possible_subject_note_that_ships_spends_its_rows() {
        let jojobot = handler();
        let caller = the_caller();
        let (possible, body) = naming(&[
            ("thing:the-furnace", "possible-subject:one"),
            ("thing:the-air-filter", "possible-subject:two"),
        ]);
        for key in ["possible-subject:one", "possible-subject:two"] {
            assert!(jojobot.untaught(key, &caller).await, "{key} is fresh");
        }
        let served = jojobot
            .own_capture_receipt(body, &caller, false, &[], Some(possible), Vec::new())
            .await;
        let note = served["possible_subject_note"].as_str().expect("the note");
        assert!(note.contains("thing:the-furnace") && note.contains("thing:the-air-filter"));
        for key in ["possible-subject:one", "possible-subject:two"] {
            assert!(!jojobot.untaught(key, &caller).await, "{key} is spent");
        }
    }

    /// **A row another receipt spent first takes its thing out of the note**,
    /// and the thing whose row was free is still named and spent.
    #[tokio::test]
    async fn a_thing_whose_row_another_receipt_spent_first_is_not_named() {
        let jojobot = handler();
        let caller = the_caller();
        let (possible, body) = naming(&[
            ("thing:the-furnace", "possible-subject:taken"),
            ("thing:the-air-filter", "possible-subject:free"),
        ]);
        assert!(
            jojobot
                .first_contact("possible-subject:taken", Some(&caller))
                .await
        );
        let served = jojobot
            .own_capture_receipt(body, &caller, false, &[], Some(possible), Vec::new())
            .await;
        let note = served["possible_subject_note"].as_str().expect("the note");
        assert!(note.contains("thing:the-air-filter"), "{note}");
        assert!(!note.contains("thing:the-furnace"), "{note}");
        assert!(
            !jojobot.untaught("possible-subject:free", &caller).await,
            "the row that shipped is spent"
        );
    }

    /// **A note left naming nothing goes, and the hint it outranked ships in
    /// its place.**
    #[tokio::test]
    async fn a_note_left_naming_nothing_gives_way_to_the_next_suggestion() {
        let jojobot = handler();
        let caller = the_caller();
        let (possible, body) = naming(&[("thing:the-furnace", "possible-subject:taken")]);
        assert!(
            jojobot
                .first_contact("possible-subject:taken", Some(&caller))
                .await
        );
        let served = jojobot
            .own_capture_receipt(body, &caller, false, &[], Some(possible), Vec::new())
            .await;
        assert!(served.get("possible_subject_note").is_none(), "{served}");
        assert_eq!(served["hint"], "a hint", "{served}");
    }

    /// **A first capture whose teaching passes the layer allowance keeps its
    /// teaching and carries no suggestion**: the budget bounds the suggestion,
    /// which drops and is named, and the teaching ships and is spent.
    #[tokio::test]
    async fn a_receipt_over_the_budget_keeps_its_teaching_and_drops_the_suggestion() {
        let jojobot = handler();
        let caller = the_caller();
        let served = jojobot
            .own_capture_receipt(
                json!({
                    "address": "thing:delta#f1",
                    "padding": "x".repeat(Budget::of_setting(false).layers - 200),
                    "hint": "a hint"
                }),
                &caller,
                false,
                &[],
                None,
                vec![note(
                    "teaching:one",
                    "owner-test:one",
                    &"taught ".repeat(420),
                    Tier::High,
                )],
            )
            .await;
        assert_eq!(
            served["teaching"],
            json!(["taught ".repeat(420)]),
            "the teaching ships over the budget: {served}"
        );
        assert!(
            served.get("hint").is_none(),
            "the suggestion is what the budget drops: {served}"
        );
        assert!(
            served["left_out"].to_string().contains("hint"),
            "and it is named: {served}"
        );
        assert!(
            served.get("over_budget").is_none(),
            "the core and the account fit: {served}"
        );
        assert!(
            !jojobot.untaught("owner-test:one", &caller).await,
            "the teaching that shipped is spent"
        );
    }

    /// **A token-saving bot's receipt is composed at the strict limit.** Single
    /// writes are compacted afterwards, but a batch is not, so the owner's own
    /// answer is what the bot reads: the suggestion drops and is named, and a
    /// its core stays whole without being charged to the layer allowance.
    #[tokio::test]
    async fn a_token_saving_receipt_is_composed_at_the_strict_limit() {
        let jojobot = handler();
        let served = crate::settings::CALL_BUDGET
            .scope(
                crate::settings::TokenSaving::on(),
                jojobot.own_capture_receipt(
                    json!({
                        "address": "thing:delta#f1",
                        "padding": "x".repeat(300),
                        "hint": "a hint ".repeat(30)
                    }),
                    &the_caller(),
                    false,
                    &[],
                    None,
                    Vec::new(),
                ),
            )
            .await;
        assert!(served.get("hint").is_none(), "{served}");
        assert!(served["left_out"].to_string().contains("hint"), "{served}");
        assert_eq!(served["padding"], "x".repeat(300));
        assert!(served.get("over_budget").is_none(), "{served}");
    }

    /// **Steps come out by key, not by sentence.** Two keys share one sentence and
    /// only one is lost: one step still ships, and its key is spent.
    #[tokio::test]
    async fn a_shared_sentence_loses_one_step_for_one_lost_key() {
        let jojobot = handler();
        let caller = the_caller();
        assert!(
            jojobot
                .first_contact("type-unlocks:one", Some(&caller))
                .await
        );
        let served = jojobot
            .own_capture_receipt(
                a_receipt_with_steps(&["same step", "same step"]),
                &caller,
                false,
                &[
                    owed("type-unlocks:one", "same step"),
                    owed("type-unlocks:two", "same step"),
                ],
                None,
                Vec::new(),
            )
            .await;
        assert_eq!(
            served["unlocks"]["steps"].as_array().map(Vec::len),
            Some(1),
            "{served}"
        );
        assert!(!jojobot.untaught("type-unlocks:two", &caller).await);
    }

    /// **A note that spent stays spent when the note after it is lost**: the
    /// receipt is composed again and the first note is not spent a second time,
    /// which would read as lost.
    #[tokio::test]
    async fn a_note_ahead_of_a_lost_note_stays_served_and_spent() {
        let jojobot = handler();
        let caller = the_caller();
        assert!(
            jojobot
                .first_contact("owner-test:taken", Some(&caller))
                .await
        );
        let served = jojobot
            .own_capture_receipt(
                json!({"address": "thing:delta#f1"}),
                &caller,
                false,
                &[],
                None,
                vec![
                    note("teaching:free", "owner-test:free", "free note", Tier::High),
                    note(
                        "teaching:taken",
                        "owner-test:taken",
                        "taken note",
                        Tier::Low,
                    ),
                ],
            )
            .await;
        assert_eq!(served["teaching"], json!(["free note"]), "{served}");
        assert!(!jojobot.untaught("owner-test:free", &caller).await);
    }

    /// **A part spent in one pass stays spent when another part is lost in the
    /// next**: a free possible-subject note ships and is spent, a teaching note
    /// another receipt took comes out, and the note is still served.
    #[tokio::test]
    async fn a_part_spent_before_a_loss_stays_served() {
        let jojobot = handler();
        let caller = the_caller();
        assert!(
            jojobot
                .first_contact("owner-test:taken", Some(&caller))
                .await
        );
        let (possible, body) = naming(&[("thing:the-furnace", "possible-subject:free")]);
        let served = jojobot
            .own_capture_receipt(
                body,
                &caller,
                false,
                &[],
                Some(possible),
                vec![note(
                    "teaching:taken",
                    "owner-test:taken",
                    "taken note",
                    Tier::High,
                )],
            )
            .await;
        assert!(served.get("possible_subject_note").is_some(), "{served}");
        assert!(served.get("teaching").is_none(), "{served}");
        assert!(!jojobot.untaught("possible-subject:free", &caller).await);
    }

    /// A ledger write failure leaves only the core: no undelivered teaching,
    /// possible-subject note or carry hint spends a domain.
    #[tokio::test]
    async fn a_receipt_that_cannot_spend_serves_its_core_and_no_teaching() {
        struct CannotSpend(jojobot_domain::teaching::testing::InMemoryTeachings);
        #[async_trait::async_trait]
        impl jojobot_domain::teaching::Teachings for CannotSpend {
            async fn select_contacts(
                &self,
                _sid: &jojobot_domain::session::Sid,
                _domains: &[String],
                _select: jojobot_domain::teaching::ContactSelection,
                _at: jiff::Timestamp,
            ) -> Result<std::collections::BTreeSet<String>, jojobot_domain::teaching::TeachingError>
            {
                Err(jojobot_domain::teaching::TeachingError::Store(
                    "teaching write unavailable".into(),
                ))
            }

            async fn forget(
                &self,
                sid: &jojobot_domain::session::Sid,
            ) -> Result<(), jojobot_domain::teaching::TeachingError> {
                self.0.forget(sid).await
            }
            async fn has_contact(
                &self,
                sid: &jojobot_domain::session::Sid,
                domain: &str,
            ) -> Result<bool, jojobot_domain::teaching::TeachingError> {
                self.0.has_contact(sid, domain).await
            }
            async fn taught(
                &self,
            ) -> Result<
                Option<Vec<(jojobot_domain::session::Sid, String)>>,
                jojobot_domain::teaching::TeachingError,
            > {
                self.0.taught().await
            }
            async fn first_contact(
                &self,
                _sid: &jojobot_domain::session::Sid,
                _domain: &str,
                _at: jiff::Timestamp,
            ) -> Result<bool, jojobot_domain::teaching::TeachingError> {
                Err(jojobot_domain::teaching::TeachingError::Store(
                    "teaching write unavailable".into(),
                ))
            }
        }
        let mut jojobot = handler();
        jojobot.teachings = std::sync::Arc::new(CannotSpend(
            jojobot_domain::teaching::testing::InMemoryTeachings::new(),
        ));
        let (possible, body) = naming(&[("thing:the-furnace", "possible-subject:one")]);
        let served = crate::settings::CALL_BUDGET
            .scope(
                crate::settings::TokenSaving::on(),
                jojobot.own_capture_receipt(
                    body,
                    &the_caller(),
                    true,
                    &[],
                    Some(possible),
                    vec![note("teaching:one", "owner-test:one", "a note", Tier::High)],
                ),
            )
            .await;
        for key in ["teaching", "possible_subject_note", "hint"] {
            assert!(served.get(key).is_none(), "{key} shipped: {served}");
        }
        assert_eq!(served["address"], "work:atlas-root#f1", "{served}");
    }

    /// A batch's merged receipt of two items, each naming one thing, and the parts
    /// they served. The first item's row is `taken`, the second's `free`.
    fn two_items_naming_one_thing_each() -> (Value, super::ServedParts, Vec<String>) {
        let furnace = super::PossibleSubject::of(
            "list:homer-chores",
            "list:homer-chores#f1",
            &[("thing:the-furnace", "possible-subject:taken")],
        );
        let filter = super::PossibleSubject::of(
            "list:homer-chores",
            "list:homer-chores#f2",
            &[("thing:the-air-filter", "possible-subject:free")],
        );
        let body = json!({
            "list": "list:homer-chores",
            "possible_subject_note": format!("{}\n\n{}", furnace.note(), filter.note()),
        });
        let parts = super::ServedParts {
            possible: vec![furnace, filter],
            ..Default::default()
        };
        let spends = vec![
            "possible-subject:taken".to_string(),
            "possible-subject:free".to_string(),
        ];
        (body, parts, spends)
    }

    /// **A batch whose item lost a row to another call ships the parts no one
    /// spent.** Two items each name a thing; another call of the session spent the
    /// first thing's row between the batch's peek and its write. The note names the
    /// second thing alone, the free row is spent, and the lost thing is not told.
    #[tokio::test]
    async fn a_batch_that_loses_a_row_ships_the_parts_no_one_spent() {
        let jojobot = handler();
        let caller = the_caller();
        let (body, parts, spends) = two_items_naming_one_thing_each();
        assert!(
            jojobot
                .first_contact("possible-subject:taken", Some(&caller))
                .await,
            "the other call spends the first row"
        );
        let served = jojobot
            .deliver_batch_receipt(body, spends, &parts, &caller)
            .await;
        let note = served["possible_subject_note"].as_str().expect("the note");
        assert!(note.contains("thing:the-air-filter"), "{note}");
        assert!(!note.contains("thing:the-furnace"), "{note}");
        assert!(
            !jojobot.untaught("possible-subject:free", &caller).await,
            "the row that shipped is spent"
        );
    }

    /// **A batch whose every row was lost serves no note, and the suggestion the
    /// note outranked ships in its place and is spent.**
    #[tokio::test]
    async fn a_batch_left_naming_nothing_gives_way_to_the_hint() {
        let jojobot = handler();
        let caller = the_caller();
        let (mut body, parts, mut spends) = two_items_naming_one_thing_each();
        for key in ["possible-subject:taken", "possible-subject:free"] {
            assert!(jojobot.first_contact(key, Some(&caller)).await);
        }
        body["hint"] = json!("a hint");
        spends.push(super::super::list_carry::PLAN_CARRY_DOMAIN.to_string());
        let served = jojobot
            .deliver_batch_receipt(body, spends, &parts, &caller)
            .await;
        assert!(served.get("possible_subject_note").is_none(), "{served}");
        assert_eq!(served["hint"], "a hint", "{served}");
        assert!(
            !jojobot
                .untaught(super::super::list_carry::PLAN_CARRY_DOMAIN, &caller)
                .await,
            "the hint that shipped is spent"
        );
    }

    /// **A step comes out for its lost key and a step another key still owns
    /// stays.** Two items owed the same sentence under two keys, which the batch
    /// merged into one step: one key lost, the step still ships for the other.
    /// A different step whose key was lost comes out.
    #[tokio::test]
    async fn a_batch_loses_a_step_only_when_every_key_behind_it_is_lost() {
        let jojobot = handler();
        let caller = the_caller();
        let body = a_receipt_with_steps(&["shared step", "own step"]);
        let parts = super::ServedParts {
            owed: vec![
                ("type-unlocks:a".into(), "shared step".into()),
                ("type-unlocks:b".into(), "shared step".into()),
                ("type-unlocks:c".into(), "own step".into()),
            ],
            ..Default::default()
        };
        let spends: Vec<String> = ["a", "b", "c"]
            .iter()
            .map(|key| format!("type-unlocks:{key}"))
            .collect();
        for key in ["type-unlocks:a", "type-unlocks:c"] {
            assert!(jojobot.first_contact(key, Some(&caller)).await);
        }
        let served = jojobot
            .deliver_batch_receipt(body, spends, &parts, &caller)
            .await;
        let steps: Vec<&str> = served["unlocks"]["steps"]
            .as_array()
            .expect("the steps")
            .iter()
            .filter_map(|step| step["unlocks"].as_str())
            .collect();
        assert_eq!(steps, ["shared step"], "{served}");
        assert!(!jojobot.untaught("type-unlocks:b", &caller).await);
    }

    /// **A teaching line comes out for its lost domain and the line of a free
    /// domain stays and is spent.**
    #[tokio::test]
    async fn a_batch_loses_a_teaching_line_for_its_lost_domain() {
        let jojobot = handler();
        let caller = the_caller();
        let body = json!({"list": "list:homer-chores", "teaching": ["taken line", "free line"]});
        let parts = super::ServedParts {
            teaching: vec![
                ("batch-test:taken".into(), "taken line".into()),
                ("batch-test:free".into(), "free line".into()),
            ],
            ..Default::default()
        };
        assert!(
            jojobot
                .first_contact("batch-test:taken", Some(&caller))
                .await
        );
        let served = jojobot
            .deliver_batch_receipt(
                body,
                vec!["batch-test:taken".into(), "batch-test:free".into()],
                &parts,
                &caller,
            )
            .await;
        assert_eq!(served["teaching"], json!(["free line"]), "{served}");
        assert!(!jojobot.untaught("batch-test:free", &caller).await);
    }
}
