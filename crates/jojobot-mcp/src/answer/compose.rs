//! **The answer composer** — one place that decides which of an answer's
//! optional parts ship, and names the ones that did not.
//!
//! An answer is a core and a list of named layers. The core is always served
//! whole. Layers fill to the bot's budget by relevance, with suggestions after
//! all other layers. Only the best suggestion is kept; the rest are never
//! served and are named. Each layer left out is named once with the call that
//! returns it.
//! The account of what was left out is part of the answer and is counted
//! inside the budget; when even the core and the bare names do not fit, the
//! answer is served over budget and says so. A tighter budget only ever drops
//! layers: the shape never changes (rules 692, 694, 695).
//!
//! Pure: no I/O, no setting read, no teaching ledger read. The caller passes
//! the budget level and the domains the session was already taught.

use std::collections::BTreeSet;

use serde_json::{Map, Value, json};

/// Key under which the omissions ride, present only when a layer was left out.
pub(crate) const LEFT_OUT_KEY: &str = "left_out";

/// What a layer is. Only one suggestion ships (rule 3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Core,
    Note,
    Suggestion,
    Detail,
}

/// How much a caller needs a layer. The first tier fills first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Tier {
    High,
    Medium,
    Low,
}

type PageFrameFn =
    dyn Fn(&mut Map<String, Value>, &[&Value]) + Send + Sync + std::panic::RefUnwindSafe;

#[derive(Clone)]
struct PageFrame(std::sync::Arc<PageFrameFn>);

impl std::fmt::Debug for PageFrame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PageFrame(..)")
    }
}

type FinishFn = dyn Fn(&mut Map<String, Value>) + Send + Sync + std::panic::RefUnwindSafe;

#[derive(Clone)]
pub(crate) struct Finish(std::sync::Arc<FinishFn>);

impl Finish {
    pub(crate) fn new(
        finish: impl Fn(&mut Map<String, Value>) + Send + Sync + std::panic::RefUnwindSafe + 'static,
    ) -> Self {
        Self(std::sync::Arc::new(finish))
    }

    pub(crate) fn then(
        self,
        finish: impl Fn(&mut Map<String, Value>) + Send + Sync + std::panic::RefUnwindSafe + 'static,
    ) -> Self {
        Self::new(move |root| {
            (self.0)(root);
            finish(root);
        })
    }
}

impl std::fmt::Debug for Finish {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Finish(..)")
    }
}

/// A part of an answer that can be left out.
#[derive(Clone, Debug)]
pub(crate) struct Layer {
    /// Stable name: the key the layer is served under, and how an omission names it.
    pub(crate) name: &'static str,
    pub(crate) kind: Kind,
    pub(crate) tier: Tier,
    /// Served characters, by the door's own measure ([`super::served_len`]) of
    /// the layer as it rides under its key.
    pub(crate) cost: usize,
    /// A once-per-session layer names its teaching domain; a session already
    /// taught that domain does not see the layer, nor an omission for it.
    pub(crate) domain: Option<std::borrow::Cow<'static, str>>,
    domains: Vec<String>,
    /// The call that returns the layer when it is left out.
    pub(crate) returned_by: &'static str,
    pub(crate) body: Value,
    /// The key the layer is served under, when it is not its own name: Note
    /// layers that share a slot ride one array under it, in ranked order. The
    /// name stays unique and is what an omission names.
    pub(crate) slot: Option<&'static str>,
    /// Said once a session and bounded by its ledger, so the limit never drops
    /// it. It still counts toward the limit, which is why it can crowd out a
    /// layer that the limit does bound.
    pub(crate) outside_budget: bool,
    pub(crate) items: Option<Page>,
    /// Add fields to a core object while budgeting its note independently.
    pub(crate) merge: bool,
    root_fields: bool,
    /// Keep this envelope count equal to the selected page prefix.
    pub(crate) count: Option<&'static str>,
    page_frame: Option<PageFrame>,
    /// The core object that carries this layer inside the complete answer.
    parent: Option<&'static str>,
}

impl Layer {
    pub(crate) fn new(
        name: &'static str,
        kind: Kind,
        tier: Tier,
        returned_by: &'static str,
        body: Value,
    ) -> Self {
        let cost = super::served_len(&json!({ name: body }));
        Layer {
            name,
            kind,
            tier,
            cost,
            domain: None,
            domains: Vec::new(),
            returned_by,
            body,
            slot: None,
            outside_budget: false,
            items: None,
            merge: false,
            root_fields: false,
            count: None,
            page_frame: None,
            parent: None,
        }
    }

    /// A part that ships whole under any budget, so no call has to return it.
    pub(crate) fn core(name: &'static str, body: Value) -> Self {
        Self::new(name, Kind::Core, Tier::High, "recall", body)
    }

    pub(crate) fn items(
        name: &'static str,
        kind: Kind,
        tier: Tier,
        returned_by: &'static str,
        page: Page,
    ) -> Self {
        let mut layer = Self::new(name, kind, tier, returned_by, json!([]));
        let candidates = page.items.len().min(page.limit.max(1));
        layer.cost += page
            .items
            .iter()
            .take(candidates)
            .map(|item| item.cost)
            .sum::<usize>()
            + candidates.saturating_sub(1);
        layer.items = Some(page);
        layer
    }

    /// Serve the layer whatever the limit says; see [`Layer::outside_budget`].
    pub(crate) fn outside_the_budget(mut self) -> Self {
        self.outside_budget = true;
        self
    }

    /// Serve the layer inside the array under `slot`. Its cost is measured as
    /// the layer alone in that array, which counts the slot's key once for every
    /// layer, so a fill never serves over its limit. An existing slot array
    /// keeps its items in order beside the new notes.
    pub(crate) fn in_slot(mut self, slot: &'static str) -> Self {
        self.slot = Some(slot);
        self.cost = super::served_len(&json!({
            slot: if self.body.is_array() { self.body.clone() } else { json!([self.body]) }
        }));
        self
    }

    pub(crate) fn merged(mut self) -> Self {
        assert!(self.body.is_object(), "a merged layer holds fields");
        self.merge = true;
        self
    }

    /// Render one optional group beside the core's fields.
    pub(crate) fn at_root(mut self) -> Self {
        assert!(self.body.is_object(), "a root layer holds fields");
        self.root_fields = true;
        self.cost = super::served_len(&self.body);
        self
    }

    pub(crate) fn with_count(mut self, key: &'static str) -> Self {
        self.count = Some(key);
        self
    }

    pub(crate) fn with_frame(
        mut self,
        frame: impl Fn(&mut Map<String, Value>, &[&Value])
        + Send
        + Sync
        + std::panic::RefUnwindSafe
        + 'static,
    ) -> Self {
        self.page_frame = Some(PageFrame(std::sync::Arc::new(frame)));
        self
    }

    fn frame(&self, fields: &mut Map<String, Value>, selected: &[&Value]) {
        if let Some(key) = self.count {
            fields.insert(key.into(), selected.len().into());
        }
        if let Some(frame) = &self.page_frame {
            (frame.0)(fields, selected);
        }
    }

    pub(crate) fn under_object(mut self, key: &'static str) -> Self {
        self.parent = Some(key);
        self
    }

    fn fields<'a>(&self, root: &'a Map<String, Value>) -> &'a Map<String, Value> {
        self.parent.map_or(root, |key| {
            root.get(key)
                .and_then(Value::as_object)
                .expect("a layer's parent is a core object")
        })
    }

    fn in_map(&self, root: &mut Map<String, Value>, apply: impl FnOnce(&mut Map<String, Value>)) {
        let fields = match self.parent {
            Some(parent) => root
                .get_mut(parent)
                .and_then(Value::as_object_mut)
                .expect("a layer's parent object"),
            None => root,
        };
        apply(fields);
    }

    /// Render a selected scalar layer. Compatibility callers use the same shape.
    pub(crate) fn write_scalar_into(&self, served: &mut Map<String, Value>) {
        self.in_map(served, |served| match self.slot {
            Some(slot) => {
                let held = served
                    .entry(slot.to_string())
                    .or_insert_with(|| Value::Array(Vec::new()))
                    .as_array_mut()
                    .expect("a slot holds an array");
                match &self.body {
                    Value::Array(items) => held.extend(items.iter().cloned()),
                    item => held.push(item.clone()),
                }
            }
            None if self.root_fields => {
                served.extend(self.body.as_object().expect("root layer fields").clone());
            }
            None if self.merge => {
                served
                    .entry(self.name.to_string())
                    .or_insert_with(|| json!({}))
                    .as_object_mut()
                    .expect("a merged core block holds fields")
                    .extend(self.body.as_object().expect("merged layer fields").clone());
            }
            None => {
                served.insert(self.name.to_string(), self.body.clone());
            }
        });
    }

    pub(crate) fn when_page(self, trigger: fn(&[Value]) -> bool) -> ConditionalNote {
        ConditionalNote {
            layer: self,
            trigger,
        }
    }

    pub(crate) fn taught_once(mut self, domain: impl Into<std::borrow::Cow<'static, str>>) -> Self {
        self.domain = Some(domain.into());
        self
    }

    /// One surviving candidate can teach several independently gated domains.
    pub(crate) fn with_domains(mut self, domains: Vec<String>) -> Self {
        self.domains = domains;
        self
    }

    pub(crate) fn teaching_domains(&self) -> impl Iterator<Item = &str> {
        self.domain
            .as_deref()
            .into_iter()
            .chain(self.domains.iter().map(String::as_str))
    }

    pub(crate) fn with_body(mut self, body: Value) -> Self {
        assert!(self.items.is_none(), "a scalar merge cannot replace a page");
        self.body = body;
        self.cost = super::served_len(&json!({self.name: self.body}));
        if self.root_fields {
            self.cost = super::served_len(&self.body);
        }
        if let Some(slot) = self.slot {
            self = self.in_slot(slot);
        }
        self
    }
}

/// A teaching offered only when its trigger holds over the kept page prefix.
#[derive(Clone, Debug)]
pub(crate) struct ConditionalNote {
    pub(crate) layer: Layer,
    pub(crate) trigger: fn(&[Value]) -> bool,
}

fn trial_len(
    answer: &Answer,
    layer: &Layer,
    base: &Map<String, Value>,
    fields: &Map<String, Value>,
) -> usize {
    let trial = if let Some(parent) = layer.parent {
        // The nested object pays its own braces; all surrounding text stays charged.
        let mut root = base.clone();
        root.insert(parent.into(), Value::Object(fields.clone()));
        root
    } else {
        fields.clone()
    };
    answer.measured_len(&trial)
}

/// **A teaching note a capture would add, not yet spent.** Its gate has held;
/// whether it ships is the composer's choice, and its domain is spent only if
/// it does.
#[derive(Clone)]
pub(crate) struct TeachingNote {
    /// The name an omission gives it.
    pub(crate) name: &'static str,
    /// The ledger domain spent when the note is served.
    pub(crate) domain: std::borrow::Cow<'static, str>,
    pub(crate) text: String,
    pub(crate) tier: Tier,
}

impl TeachingNote {
    pub(crate) fn into_layer(self) -> Layer {
        super::teaching_layer(self.name, self.tier, "recall", &self.text)
            .taught_once(self.domain)
            .outside_the_budget()
    }

    pub(crate) fn new(
        name: &'static str,
        domain: impl Into<std::borrow::Cow<'static, str>>,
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

type GatedLayersFn =
    dyn Fn(&BTreeSet<&str>) -> Vec<Layer> + Send + Sync + std::panic::RefUnwindSafe;
type FitFn =
    dyn Fn(&Answer, Budget, &BTreeSet<&str>) -> Answer + Send + Sync + std::panic::RefUnwindSafe;

#[derive(Clone)]
struct GatedLayers {
    domains: Vec<String>,
    build: std::sync::Arc<GatedLayersFn>,
}

impl std::fmt::Debug for GatedLayers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("GatedLayers").field(&self.domains).finish()
    }
}

#[derive(Clone)]
struct Fit(std::sync::Arc<FitFn>);

impl std::fmt::Debug for Fit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Fit(..)")
    }
}

/// A verb's whole answer before the budget decides what ships.
#[derive(Clone, Debug)]
pub(crate) struct Answer(Box<AnswerParts>);

#[derive(Clone, Debug)]
pub(crate) struct AnswerParts {
    core: Map<String, Value>,
    layers: Vec<Layer>,
    excluded: Option<Value>,
    finish: Option<Finish>,
    notes: Vec<ConditionalNote>,
    gated: Vec<GatedLayers>,
    fit: Option<Fit>,
    pub(crate) meta: Option<rmcp::model::MetaObject>,
    /// The charter candidate's read time; only a delivered charter ends its notice.
    pub(crate) charter_read_at: Option<jiff::Timestamp>,
}

impl std::ops::Deref for Answer {
    type Target = AnswerParts;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for Answer {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl Answer {
    /// A handler's core before the call adds its layers and selects an answer.
    pub(crate) fn core(&self) -> Value {
        let mut core = self.core.clone();
        if let Some(excluded) = &self.excluded {
            core.insert(LEFT_OUT_KEY.into(), excluded.clone());
        }
        Value::Object(core)
    }

    /// Fitting runs after the call's layers and the writer's teaching gates join.
    pub(crate) fn with_fit(
        mut self,
        fit: impl Fn(&Answer, Budget, &BTreeSet<&str>) -> Answer
        + Send
        + Sync
        + std::panic::RefUnwindSafe
        + 'static,
    ) -> Self {
        self.fit = Some(Fit(std::sync::Arc::new(fit)));
        self
    }

    /// Partial candidates keep only the rows the writer has not taught yet.
    pub(crate) fn with_gated_layers(
        mut self,
        domains: Vec<String>,
        build: impl Fn(&BTreeSet<&str>) -> Vec<Layer>
        + Send
        + Sync
        + std::panic::RefUnwindSafe
        + 'static,
    ) -> Self {
        self.gated.push(GatedLayers {
            domains,
            build: std::sync::Arc::new(build),
        });
        self
    }

    pub(crate) fn domains(&self) -> Vec<String> {
        self.layers
            .iter()
            .chain(self.conditional_layers())
            .flat_map(|layer| {
                layer
                    .domain
                    .iter()
                    .map(ToString::to_string)
                    .chain(layer.domains.iter().cloned())
            })
            .chain(self.gated.iter().flat_map(|group| group.domains.clone()))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }

    /// Change fitted data without losing call-end layers or the held finisher.
    pub(crate) fn with_core(&self, core: Value) -> Self {
        let mut answer = Self::new(core, self.layers.clone()).with_notes(self.notes.clone());
        if answer.excluded.is_none() {
            answer.excluded = self.excluded.clone();
        }
        answer.finish = self.finish.clone();
        answer.gated = self.gated.clone();
        answer.meta = self.meta.clone();
        answer.charter_read_at = self.charter_read_at;
        answer
    }

    pub(crate) fn eligible(&self, taught: &BTreeSet<&str>) -> Self {
        let mut answer = self.clone();
        let layers: Vec<_> = std::mem::take(&mut answer.gated)
            .into_iter()
            .flat_map(|group| (group.build)(taught))
            .collect();
        answer.with_layers(&layers)
    }

    fn prepared(&self, budget: Budget, taught: &BTreeSet<&str>) -> Self {
        let mut answer = self.eligible(taught);
        let mut seen: BTreeSet<String> = answer
            .conditional_layers()
            .filter_map(|layer| layer.domain.as_ref().map(ToString::to_string))
            .collect();
        answer.layers.retain(|layer| {
            layer
                .domain
                .as_deref()
                .is_none_or(|domain| seen.insert(domain.to_string()))
        });
        if let Some(fit) = answer.fit.take() {
            answer = (fit.0)(&answer, budget, taught);
            assert!(answer.fit.is_none(), "a fit returns native parts");
        }
        answer
    }

    pub(crate) fn with_notes(mut self, notes: Vec<ConditionalNote>) -> Self {
        if notes.is_empty() {
            self.notes = notes;
            return self;
        }
        assert!(
            self.layers
                .iter()
                .filter(|layer| layer.items.is_some())
                .count()
                == 1,
            "conditional notes need exactly one page"
        );
        assert!(
            notes
                .iter()
                .all(|note| note.layer.kind == Kind::Note && note.layer.items.is_none()),
            "a conditional teaching is a scalar note"
        );
        let mut layers = self.layers.clone();
        layers.extend(notes.iter().map(|note| note.layer.clone()));
        Self::new(Value::Object(self.core.clone()), layers);
        self.notes = notes;
        self
    }

    pub(crate) fn conditional_layers(&self) -> impl Iterator<Item = &Layer> {
        self.notes.iter().map(|note| &note.layer)
    }

    /// An untaught list in the [`LEFT_OUT_KEY`] slot joins the exclusions, so
    /// the account of omitted layers adds to it and never replaces it.
    fn fold_exclusions(&mut self, taught: &BTreeSet<&str>) {
        let listed: Vec<Value> = self
            .layers
            .iter()
            .filter(|layer| layer.slot == Some(LEFT_OUT_KEY))
            .filter(|layer| {
                layer
                    .domain
                    .as_deref()
                    .is_none_or(|domain| !taught.contains(domain))
            })
            .filter_map(|layer| layer.body.as_array())
            .flatten()
            .cloned()
            .collect();
        if listed.is_empty() {
            return;
        }
        let mut entries = match self.excluded.take() {
            None => Vec::new(),
            Some(Value::Array(entries)) => entries,
            Some(entry) => vec![entry],
        };
        entries.extend(listed);
        self.excluded = Some(Value::Array(entries));
    }

    fn account(&self, omitted: &[LeftOut], form: Form) -> Option<Value> {
        if omitted.is_empty() && self.excluded.is_none() {
            return None;
        }
        Some(match &self.excluded {
            None => account(omitted, form),
            Some(earlier) if omitted.is_empty() => earlier.clone(),
            Some(earlier) => {
                let mut entries = match earlier {
                    Value::Array(entries) => entries.clone(),
                    entry => vec![entry.clone()],
                };
                match account(omitted, form) {
                    Value::Array(more) => entries.extend(more),
                    entry => entries.push(entry),
                }
                Value::Array(entries)
            }
        })
    }

    pub(crate) fn with_finisher(mut self, finish: Option<&Finish>) -> Self {
        self.finish = finish.cloned();
        self
    }

    fn finish_root(&self, root: &mut Map<String, Value>) {
        if let Some(finish) = &self.finish {
            (finish.0)(root);
        }
    }

    fn measured_len(&self, root: &Map<String, Value>) -> usize {
        let mut finished = root.clone();
        self.finish_root(&mut finished);
        super::served_len(&Value::Object(finished))
    }

    /// All requested native forms, before any budget removes or degrades them.
    pub(crate) fn candidates(&self) -> Value {
        if !self.gated.is_empty() {
            return self.eligible(&BTreeSet::new()).candidates();
        }
        let mut served = self.core().as_object().expect("an answer core").clone();
        for layer in &self.layers {
            if let Some(page) = &layer.items {
                let selected: Vec<_> = page
                    .items
                    .iter()
                    .take(page.limit.max(1))
                    .map(|item| &item.body)
                    .collect();
                layer.in_map(&mut served, |fields| {
                    page.trial(
                        layer.name,
                        fields,
                        &selected,
                        false,
                        &|fields, selected| layer.frame(fields, selected),
                        &|_| 0,
                    );
                });
            } else {
                layer.write_scalar_into(&mut served);
            }
        }
        for note in &self.notes {
            note.layer.write_scalar_into(&mut served);
        }
        served.into()
    }

    /// A legacy selection's budget mark belongs to its earlier ceiling.
    pub(crate) fn from_selected(mut core: Value) -> Self {
        core.as_object_mut()
            .expect("a selected answer")
            .remove(OVER_BUDGET_KEY);
        Self::new(core, Vec::new())
    }

    pub(crate) fn take_layers(&mut self) -> Vec<Layer> {
        std::mem::take(&mut self.layers)
    }

    pub(crate) fn with_layers(&self, layers: &[Layer]) -> Self {
        let mut core = self.core.clone();
        let mut joined: Vec<_> = self.layers.iter().chain(layers).cloned().collect();
        // Legacy verbs keep their earlier teaching ahead of the new candidates.
        if joined.iter().any(|layer| layer.slot == Some("teaching"))
            && let Some(held) = core.remove("teaching")
        {
            joined.insert(
                0,
                Layer::new("held_teaching", Kind::Core, Tier::High, "recall", held)
                    .in_slot("teaching"),
            );
        }
        if let Some(excluded) = &self.excluded {
            core.insert(LEFT_OUT_KEY.into(), excluded.clone());
        }
        let mut answer = Self::new(Value::Object(core), joined).with_notes(self.notes.clone());
        answer.finish = self.finish.clone();
        answer.gated = self.gated.clone();
        answer.fit = self.fit.clone();
        answer.meta = self.meta.clone();
        answer.charter_read_at = self.charter_read_at;
        answer
    }
    /// # Panics
    /// On a defect of the verb, never of a caller: a core that is not an
    /// object, repeated layer names, or competing keys in the rendered object.
    pub(crate) fn new(core: Value, mut layers: Vec<Layer>) -> Self {
        let mut domains = BTreeSet::new();
        layers.retain(|layer| {
            layer
                .domain
                .as_deref()
                .is_none_or(|domain| domains.insert(domain.to_string()))
        });
        let Value::Object(mut core) = core else {
            panic!("an answer's core is an object");
        };
        let excluded = core.remove(LEFT_OUT_KEY).filter(|value| {
            assert!(
                value.is_array() || value.is_object(),
                "exclusions are an array or an account"
            );
            !value.as_array().is_some_and(Vec::is_empty)
        });
        let mut names = BTreeSet::new();
        for layer in &layers {
            let core = layer.fields(&core);
            if layer.root_fields {
                assert!(
                    layer
                        .body
                        .as_object()
                        .expect("root layer fields")
                        .keys()
                        .all(|key| !core.contains_key(key)),
                    "a root layer overwrites core fields"
                );
            }
            // A scalar's name identifies its omission; its slot holds its data.
            assert!(
                names.insert(layer.name)
                    && (layer.merge
                        || layer.slot.is_some() && layer.items.is_none()
                        || !core.contains_key(layer.name)),
                "layer name {} is held twice",
                layer.name
            );
        }
        for layer in &layers {
            let core = layer.fields(&core);
            if let Some(page) = &layer.items {
                assert!(
                    names.insert(page.not_shown) && !core.contains_key(page.not_shown),
                    "page continuation key {} is held twice",
                    page.not_shown
                );
                assert!(
                    !core.contains_key("past_the_end") && !names.contains("past_the_end"),
                    "past_the_end is the pager's key"
                );
            }
        }
        for layer in &layers {
            let core = layer.fields(&core);
            if let Some(slot) = layer.slot {
                assert!(
                    !core.contains_key(slot) && !names.contains(slot),
                    "slot {slot} is held by a core key or a layer name"
                );
            }
        }
        assert!(
            [LEFT_OUT_KEY, OVER_BUDGET_KEY]
                .iter()
                .all(|key| !names.contains(key) && !core.contains_key(*key)),
            "{LEFT_OUT_KEY} and {OVER_BUDGET_KEY} are the composer's keys"
        );
        Answer(Box::new(AnswerParts {
            core,
            layers,
            excluded,
            finish: None,
            notes: Vec::new(),
            gated: Vec::new(),
            fit: None,
            meta: None,
            charter_read_at: None,
        }))
    }
}

/// The layer allowance and the ceiling of the complete answer. Core collections
/// use the ceiling; token saving only tightens the layer allowance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Budget {
    pub(crate) layers: usize,
    pub(crate) ceiling: usize,
}

impl Budget {
    pub(crate) fn of_setting(token_saving: bool) -> Self {
        Self {
            layers: if token_saving { 160 } else { 2400 },
            ceiling: jojobot_domain::text::ANSWER_CEILING,
        }
    }
}

/// A rendered candidate with its measured whole form and optional smaller form.
#[derive(Clone, Debug)]
pub(crate) struct PageItem {
    body: Value,
    cost: usize,
    degrade: Option<Value>,
    /// What names this item when the page is cut and continues by id.
    id: Option<String>,
}

impl PageItem {
    pub(crate) fn new(body: Value) -> Self {
        Self {
            cost: super::served_len(&body),
            body,
            degrade: None,
            id: None,
        }
    }

    /// Name the item, for a page that continues by id ([`ById`]).
    pub(crate) fn named(mut self, id: impl Into<String>) -> Self {
        self.id = Some(id.into());
        self
    }

    pub(crate) fn degrade(mut self, body: Value) -> Self {
        self.degrade = Some(body);
        self
    }

    fn smallest(&self) -> &Value {
        self.degrade
            .as_ref()
            .filter(|body| super::served_len(body) < self.cost)
            .unwrap_or(&self.body)
    }
}

/// Candidates already start at `offset`, as the read's rendered window does.
/// `total` counts the full population, not just that window.
#[derive(Clone, Debug)]
pub(crate) struct Page {
    pub(crate) items: Vec<PageItem>,
    pub(crate) what: &'static str,
    pub(crate) offset: usize,
    pub(crate) limit: usize,
    pub(crate) total: usize,
    pub(crate) not_shown: &'static str,
    /// Set when the page has no offset to read on from: what it leaves out is
    /// named by id instead.
    pub(crate) by_id: Option<ById>,
}

/// How a cut page names what it left out when no offset reads it on: the items
/// left out by id, the sentence that says what to do with them, and the note
/// that a body or a message was left out of the answer.
#[derive(Clone, Debug)]
pub(crate) struct ById {
    /// Says how the items left out are read.
    pub(crate) how_to_proceed: &'static str,
    /// The key and the sentence that ride on the answer when the page was cut or
    /// an item was served in its smaller form.
    pub(crate) cut_note: (&'static str, &'static str),
}

impl Page {
    fn floor(
        &self,
        name: &str,
        served: &mut Map<String, Value>,
        frame: &impl Fn(&mut Map<String, Value>, &[&Value]),
        measure: &impl Fn(&Map<String, Value>) -> usize,
    ) {
        let selected: Vec<_> = self
            .items
            .first()
            .map(PageItem::smallest)
            .into_iter()
            .collect();
        self.trial(name, served, &selected, false, frame, measure);
    }

    /// What the kept items are charged beyond the bodies served for them: the
    /// text a verb adds to its answer for each item after composing.
    fn beyond_its_body(&self, kept: &Value) -> usize {
        let kept = kept.as_array().map_or(&[][..], Vec::as_slice);
        self.items
            .iter()
            .zip(kept)
            .filter(|(item, served)| item.body == **served)
            .map(|(item, _)| item.cost.saturating_sub(super::served_len(&item.body)))
            .sum()
    }

    pub(crate) fn trial(
        &self,
        name: &str,
        served: &mut Map<String, Value>,
        selected: &[&Value],
        cut: bool,
        frame: &impl Fn(&mut Map<String, Value>, &[&Value]),
        measure: &impl Fn(&Map<String, Value>) -> usize,
    ) -> usize {
        let count = selected.len();
        served.insert(name.into(), selected.iter().copied().cloned().collect());
        let next = self.offset.saturating_add(count);
        let remaining = self.total.saturating_sub(next);
        if remaining > 0 {
            let block = match &self.by_id {
                Some(by) => {
                    assert!(
                        self.offset == 0 && self.total == self.items.len(),
                        "a page that continues by id holds every item"
                    );
                    let ids: Vec<&str> = self
                        .items
                        .iter()
                        .skip(count)
                        .map(|item| {
                            item.id
                                .as_deref()
                                .expect("an item of a by-id page is named")
                        })
                        .collect();
                    json!({
                        "count": ids.len(),
                        "ids": ids,
                        "how_to_proceed": by.how_to_proceed,
                    })
                }
                None => super::not_shown(remaining, next, self.what),
            };
            served.insert(self.not_shown.into(), block);
        } else {
            served.remove(self.not_shown);
        }
        if self.offset > 0 && self.total > 0 && self.offset >= self.total {
            served.insert("past_the_end".into(), json!(format!(
                "offset {} is past the last of the {} {} this read lists, so nothing is left to read",
                self.offset, self.total, self.what
            )));
        }
        frame(served, selected);
        if let (true, Some(by)) = (cut, &self.by_id) {
            served.insert(by.cut_note.0.into(), by.cut_note.1.into());
        }
        measure(served)
    }

    pub(crate) fn fit_measured(
        &self,
        name: &str,
        served: &mut Map<String, Value>,
        ceiling: usize,
        frame: &impl Fn(&mut Map<String, Value>, &[&Value]),
        measure: &impl Fn(&Map<String, Value>) -> usize,
    ) {
        let candidates = &self.items[..self.items.len().min(self.limit.max(1))];
        // Once the whole page has failed to fit, every form tried is a cut one
        // and carries the note that says so, so its room is paid for.
        let cut = std::cell::Cell::new(false);
        let fits = |served: &mut Map<String, Value>, selected: &[&Value], cost: usize| {
            let rendered_cost: usize = selected.iter().map(|item| super::served_len(item)).sum();
            self.trial(name, served, selected, cut.get(), frame, measure)
                .saturating_add(cost)
                .saturating_sub(rendered_cost)
                <= ceiling
        };
        let whole_cost = candidates.iter().map(|item| item.cost).sum();
        // Finishing the collection removes its continuation. Do not reject an
        // early prefix for a pointer that the complete page would not carry.
        let whole: Vec<_> = candidates.iter().map(|item| &item.body).collect();
        // Items that pass the ceiling by their own size do not fit, and a trial
        // of them costs as much as the whole page. That holds for a page that
        // continues by id: it is mail, and no finisher shrinks a message.
        let too_large = |cost: usize| self.by_id.is_some() && cost > ceiling;
        let kept: Vec<&Value> = if !too_large(whole_cost) && fits(served, &whole, whole_cost) {
            whole
        } else {
            cut.set(true);
            // A record adds more than the notes of a cut page can lose, so a
            // longer run never fits when a shorter one does not. The longest
            // run of whole records that fits is found by halving.
            let cost_of =
                |count: usize| -> usize { candidates[..count].iter().map(|item| item.cost).sum() };
            let mut high = (1..=candidates.len())
                .find(|count| cost_of(*count) > ceiling)
                .unwrap_or(candidates.len());
            let mut low = 0;
            while low < high {
                let middle = high - (high - low) / 2;
                if fits(served, &whole[..middle], cost_of(middle)) {
                    low = middle;
                } else {
                    high = middle - 1;
                }
            }
            #[cfg(test)]
            let low = if super::compose_tests::ONE_AT_A_TIME.get() {
                0
            } else {
                low
            };
            let mut kept = whole[..low].to_vec();
            let mut cost = cost_of(low);
            for item in &candidates[low..] {
                let trial: Vec<_> = kept.iter().copied().chain([&item.body]).collect();
                if fits(served, &trial, cost + item.cost) {
                    kept.push(&item.body);
                    cost += item.cost;
                    continue;
                }
                if let Some(degrade) = &item.degrade {
                    let smaller_cost = super::served_len(degrade);
                    let trial: Vec<_> = kept.iter().copied().chain([degrade]).collect();
                    if fits(served, &trial, cost + smaller_cost) {
                        kept.push(degrade);
                        cost += smaller_cost;
                        continue;
                    }
                }
                if kept.is_empty() {
                    // A forced prefix can be larger than the complete degraded page.
                    // A shorter prefix can also fit when its Core news is smaller.
                    let all: Vec<_> = candidates.iter().map(PageItem::smallest).collect();
                    let cost_of = |count: usize| -> usize {
                        all[..count]
                            .iter()
                            .map(|item| super::served_len(item))
                            .sum()
                    };
                    // The complete prefix carries no continuation, so it is tried
                    // by itself. Short of it each item adds more than it takes from
                    // the continuation, so halving finds the longest that fits.
                    let (mut low, mut high) = (0, all.len() - 1);
                    if !too_large(cost_of(all.len())) && fits(served, &all, cost_of(all.len())) {
                        low = all.len();
                    } else if high > 0 && !fits(served, &all[..1], cost_of(1)) {
                        high = 0;
                    }
                    while low < high {
                        let middle = high - (high - low) / 2;
                        if fits(served, &all[..middle], cost_of(middle)) {
                            low = middle;
                        } else {
                            high = middle - 1;
                        }
                    }
                    if low > 0 {
                        let mut prefix = all[..low].to_vec();
                        let mut prefix_cost = cost_of(low);
                        for (index, item) in candidates.iter().take(prefix.len()).enumerate() {
                            let richer_cost =
                                prefix_cost - super::served_len(prefix[index]) + item.cost;
                            let smaller = std::mem::replace(&mut prefix[index], &item.body);
                            if fits(served, &prefix, richer_cost) {
                                prefix_cost = richer_cost;
                            } else {
                                prefix[index] = smaller;
                            }
                        }
                        kept = prefix;
                    } else {
                        kept.push(item.smallest());
                    }
                }
                break;
            }
            kept
        };
        self.trial(name, served, &kept, cut.get(), frame, measure);
    }
}

/// An omission: the layer's name and the call that returns it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LeftOut {
    pub(crate) layer: &'static str,
    pub(crate) call: &'static str,
}

/// Key beside the omissions that says the answer is over its budget, present
/// only then. Its value is the size of the floor.
pub(crate) const OVER_BUDGET_KEY: &str = "over_budget";

/// How the account of what was left out is written, richest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Form {
    /// Each omitted layer by name, with the call that returns it.
    Full,
    /// The names gathered under each distinct call, each call written once.
    Grouped,
    /// The names alone, and each distinct call once, in the order its layer was
    /// left out.
    Floor,
}

impl Form {
    pub(crate) const RICHEST_FIRST: [Form; 3] = [Form::Full, Form::Grouped, Form::Floor];
}

/// What the omissions are written as under [`LEFT_OUT_KEY`], in one form.
pub(crate) fn account(omitted: &[LeftOut], form: Form) -> Value {
    let pairs: Vec<(&str, &str)> = omitted
        .iter()
        .map(|omitted| (omitted.layer, omitted.call))
        .collect();
    account_of(&pairs, form)
}

/// [`account`] for omissions given as `(layer, call)` pairs, so a layer named by
/// an account already written, not by a layer of this answer, is written the same
/// way.
pub(crate) fn account_of(omitted: &[(&str, &str)], form: Form) -> Value {
    match form {
        Form::Full => Value::Array(
            omitted
                .iter()
                .map(|(layer, call)| json!({ "layer": layer, "call": call }))
                .collect(),
        ),
        Form::Grouped => {
            let mut groups: Vec<(&str, Vec<&str>)> = Vec::new();
            for (layer, call) in omitted {
                match groups.iter_mut().find(|(held, _)| held == call) {
                    Some((_, layers)) => layers.push(layer),
                    None => groups.push((call, vec![layer])),
                }
            }
            Value::Array(
                groups
                    .into_iter()
                    .map(|(call, layers)| json!({ "call": call, "layers": layers }))
                    .collect(),
            )
        }
        Form::Floor => {
            let mut calls: Vec<&str> = Vec::new();
            for (_, call) in omitted {
                if !calls.contains(call) {
                    calls.push(call);
                }
            }
            json!({
                "layers": omitted.iter().map(|(layer, _)| *layer).collect::<Vec<_>>(),
                "calls": calls.join(", "),
            })
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Composed {
    pub(crate) served: Value,
    #[cfg_attr(not(test), expect(dead_code, reason = "the compose cases read it"))]
    pub(crate) left_out: Vec<LeftOut>,
    /// The form the account of `left_out` is written in; `Full` when nothing
    /// was left out.
    #[cfg_attr(not(test), expect(dead_code, reason = "the compose cases read it"))]
    pub(crate) form: Form,
    /// Set when the floor exceeds the complete answer's ceiling: its size.
    pub(crate) over_budget: Option<usize>,
    pub(crate) kept_domains: BTreeSet<String>,
}

/// **Core layers beside an answer that was composed earlier and saved.** The
/// saved answer is the core and is not composed again, so its omissions and its
/// over-budget mark stay as they were sent.
///
/// # Panics
/// On a defect of the caller: a saved answer that is not an object, or a layer
/// that the budget could drop.
pub(crate) fn beside_saved(mut saved: Value, layers: Vec<Layer>) -> Value {
    let fields = saved.as_object_mut().expect("a saved answer is an object");
    for layer in layers {
        assert_eq!(
            layer.kind,
            Kind::Core,
            "only a core layer joins a saved answer"
        );
        layer.write_scalar_into(fields);
    }
    saved
}

pub fn compose(answer: &Answer, budget: Budget, taught: &BTreeSet<&str>) -> Composed {
    #[cfg(test)]
    let _ = crate::settings::CALL_BUDGET.try_with(|setting| {
        if let Some(count) = setting.compositions {
            count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    });
    let mut prepared = answer.prepared(budget, taught);
    prepared.fold_exclusions(taught);
    let answer = &prepared;
    // A taught once-per-session layer is dropped: no layer, no omission
    // (table: taught_domain).
    let mut ranked: Vec<&Layer> = answer
        .layers
        .iter()
        .filter(|layer| {
            layer
                .domain
                .as_deref()
                .is_none_or(|domain| !taught.contains(domain))
        })
        .collect();
    // Suggestions are dropped before notes and details, so fill them last.
    // Within each group, tier first, then the cheaper layer;
    // the sort is stable, so ties keep declared order (table: rank_order).
    ranked.sort_by_key(|layer| {
        (
            layer.kind != Kind::Core,
            layer.kind == Kind::Suggestion,
            layer.tier,
            layer.cost,
        )
    });

    // Only the best-ranked suggestion may ship (table: one_suggestion). The
    // later ones never fill, but each is named in the account with the call that
    // returns it: a bot that sees one suggestion can tell it was not the only one.
    let mut first_suggestion = true;
    let mut below_the_best: Vec<&Layer> = Vec::new();
    ranked.retain(|layer| match layer.kind {
        Kind::Suggestion if !std::mem::replace(&mut first_suggestion, false) => {
            below_the_best.push(layer);
            false
        }
        _ => true,
    });
    // A layer outside the budget always ships and is charged; the limit bounds
    // the rest, which the prefix below fills.
    let fillable = ranked
        .iter()
        .filter(|layer| !layer.outside_budget && layer.kind != Kind::Core)
        .count();

    // The fill is a prefix of the eligible ranking, and the account of the
    // rest is paid for inside the limit (table: prefix_fill). The largest
    // prefix that fits wins, so a smaller limit serves a subset of a larger
    // one's layers.
    let attempt = |k: usize, form: Form| {
        let mut served = answer.core.clone();
        let mut left_out = Vec::new();
        let mut taken = 0;
        let mut layers_cost = 0;
        let mut pages = Vec::new();
        for layer in &ranked {
            let mandatory = layer.outside_budget || layer.kind == Kind::Core;
            if mandatory || taken < k {
                if !mandatory {
                    taken += 1;
                }
                // Folded into the exclusions already, which the account serves.
                if layer.slot == Some(LEFT_OUT_KEY) {
                    continue;
                }
                if layer.kind != Kind::Core {
                    layers_cost += if layer.items.is_some() {
                        super::served_len(&json!({ layer.name: [] }))
                    } else {
                        layer.cost
                    };
                }
                if let Some(page) = &layer.items {
                    layer.in_map(&mut served, |fields| {
                        fields.insert(layer.name.into(), json!([]));
                    });
                    pages.push((*layer, page));
                    continue;
                }
                layer.write_scalar_into(&mut served);
            } else {
                left_out.push(LeftOut {
                    layer: layer.name,
                    call: layer.returned_by,
                });
            }
        }
        for layer in &below_the_best {
            left_out.push(LeftOut {
                layer: layer.name,
                call: layer.returned_by,
            });
        }
        if let Some(account) = answer.account(&left_out, form) {
            served.insert(LEFT_OUT_KEY.to_string(), account);
        }
        let account_cost = served
            .get(LEFT_OUT_KEY)
            .map_or(0, |body| super::served_len(&json!({ LEFT_OUT_KEY: body })));
        // Each admitted page must advance before earlier pages spend room on richer forms.
        for (layer, page) in &pages {
            let before = super::served_len(&Value::Object(served.clone()));
            let base = served.clone();
            layer.in_map(&mut served, |fields| {
                page.floor(
                    layer.name,
                    fields,
                    &|fields, selected| layer.frame(fields, selected),
                    &|fields| trial_len(answer, layer, &base, fields),
                );
            });
            if layer.kind != Kind::Core {
                layers_cost +=
                    super::served_len(&Value::Object(served.clone())).saturating_sub(before);
            }
        }
        for (layer, page) in pages.iter().copied() {
            let raw_before = super::served_len(&Value::Object(served.clone()));
            let before = answer.measured_len(&served);
            let base = served.clone();
            // A conditional note outside the budget is added after the page is
            // fixed, so the page leaves its room.
            // Only a note that reserves room reads the candidates.
            let reads = answer.notes.iter().any(|note| note.layer.outside_budget);
            let candidates: Vec<Value> = page
                .items
                .iter()
                .take(if reads { page.limit.max(1) } else { 0 })
                .map(|item| item.body.clone())
                .collect();
            let reserved: usize = answer
                .notes
                .iter()
                .filter(|note| note.layer.outside_budget && (note.trigger)(&candidates))
                .filter(|note| {
                    note.layer
                        .domain
                        .as_deref()
                        .is_none_or(|domain| !taught.contains(domain))
                })
                .map(|note| note.layer.cost)
                .sum();
            let room = budget.ceiling.saturating_sub(reserved);
            let ceiling = if layer.kind == Kind::Core {
                room
            } else {
                room.min(before + budget.layers.saturating_sub(layers_cost + account_cost))
            };
            layer.in_map(&mut served, |fields| {
                page.fit_measured(
                    layer.name,
                    fields,
                    ceiling,
                    &|fields, selected| layer.frame(fields, selected),
                    &|fields| trial_len(answer, layer, &base, fields),
                );
            });
            if layer.kind != Kind::Core {
                layers_cost +=
                    super::served_len(&Value::Object(served.clone())).saturating_sub(raw_before);
            }
        }
        // What a kept item is charged beyond the body the page serves for it
        // (see [`PageItem::served_as`]): served by the verb after composing, so
        // it counts toward the answer's size and its over-budget mark.
        let beyond: usize = pages
            .iter()
            .map(|(layer, page)| page.beyond_its_body(&layer.fields(&served)[layer.name]))
            .sum();
        let actual = answer.measured_len(&served) + beyond;
        (
            Value::Object(served),
            left_out,
            actual,
            layers_cost + account_cost,
            beyond,
        )
    };

    let complete = |root: Value,
                    mut left_out: Vec<LeftOut>,
                    mut form: Form,
                    mut used: usize,
                    beyond: usize| {
        let Value::Object(mut served) = root else {
            unreachable!()
        };
        let mut kept_domains: BTreeSet<String> = ranked
            .iter()
            .filter(|layer| !left_out.iter().any(|omitted| omitted.layer == layer.name))
            .flat_map(|layer| {
                layer
                    .domain
                    .iter()
                    .map(ToString::to_string)
                    .chain(layer.domains.iter().cloned())
            })
            .collect();
        let mut seen = kept_domains.clone();
        let selected = answer
            .layers
            .iter()
            .find(|layer| layer.items.is_some())
            .and_then(|layer| layer.fields(&served).get(layer.name))
            .and_then(Value::as_array)
            .map_or(&[][..], Vec::as_slice);
        let mut notes: Vec<&Layer> = answer
            .notes
            .iter()
            .filter(|note| (note.trigger)(selected))
            .map(|note| &note.layer)
            .filter(|layer| {
                layer.domain.as_deref().is_none_or(|domain| {
                    !taught.contains(domain) && seen.insert(domain.to_string())
                })
            })
            .collect();
        notes.sort_by_key(|layer| (layer.tier, layer.cost));
        // The page is fixed. Conditional notes take only the room it left.
        let mut omitted_notes = Vec::new();
        for layer in notes {
            let mut proposed = served.clone();
            layer.write_scalar_into(&mut proposed);
            if (layer.outside_budget || used.saturating_add(layer.cost) <= budget.layers)
                && answer.measured_len(&proposed) + beyond <= budget.ceiling
            {
                served = proposed;
                used += layer.cost;
                kept_domains.extend(layer.domain.as_ref().map(ToString::to_string));
            } else {
                omitted_notes.push(LeftOut {
                    layer: layer.name,
                    call: layer.returned_by,
                });
            }
        }
        if !omitted_notes.is_empty() {
            left_out.extend(omitted_notes);
            for candidate in Form::RICHEST_FIRST {
                let mut proposed = served.clone();
                proposed.insert(
                    LEFT_OUT_KEY.into(),
                    answer.account(&left_out, candidate).unwrap(),
                );
                if answer.measured_len(&proposed) + beyond <= budget.ceiling {
                    served = proposed;
                    form = candidate;
                    break;
                }
            }
        }
        let floor = answer.measured_len(&served) + beyond;
        answer.finish_root(&mut served);
        let over_budget = (floor > budget.ceiling).then_some(floor);
        if over_budget.is_some() {
            served.insert(OVER_BUDGET_KEY.into(), floor.into());
        }
        Composed {
            served: served.into(),
            left_out,
            form,
            over_budget,
            kept_domains,
        }
    };
    for k in (0..=fillable).rev() {
        for form in Form::RICHEST_FIRST {
            let (served, left_out, len, layers_cost, beyond) = attempt(k, form);
            if len <= budget.ceiling && layers_cost <= budget.layers {
                return complete(served, left_out, form, layers_cost, beyond);
            }
            // With nothing left out the forms are one and the same answer.
            if left_out.is_empty() {
                break;
            }
        }
    }
    // Mandatory parts and the minimum account survive a tight layer allowance.
    // A floor that also exceeds the answer ceiling says how big it is.
    let (served, left_out, _, layers_cost, beyond) = attempt(0, Form::Floor);
    complete(served, left_out, Form::Floor, layers_cost, beyond)
}

#[cfg(test)]
pub(crate) mod testing;
