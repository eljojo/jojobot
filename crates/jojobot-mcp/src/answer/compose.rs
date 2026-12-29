//! **What ships of an answer.**
//!
//! An answer is a core, the rows of a list, and layers beside them. The core, the first row and
//! every layer that is told once a run ship always. The other layers ship by rank, as many as
//! their allowance holds, the first made first, and at most one of them is a suggestion; each one left out is named
//! with the call that returns it. Rows go before those layers when there is no room for both,
//! and a page that is cut says where to read on. A tighter allowance only ever drops layers (rules 692, 694, 695).
//!
//! Pure: no I/O and no setting read. The caller passes the budget, the lessons the run was
//! told, and what the session holds.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde_json::{Map, Value, json};

use crate::held::{HeldDelivery, Shelf};

/// Key under which the omissions ride, present only when something was left out.
pub(crate) const LEFT_OUT_KEY: &str = "left_out";
/// Key of an answer whose smallest form exceeds its ceiling. Its value is the size.
pub(crate) const OVER_BUDGET_KEY: &str = "over_budget";

/// How surely a layer ships. Those further up come first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Weight {
    /// In any case.
    Always,
    /// In any case too, once a run. It is paid from the allowance of those below.
    Told,
    High,
    Medium,
    /// The first of these, when there is allowance left.
    Suggestion,
}

/// Where a layer stands in its object.
#[derive(Clone, Copy, Debug)]
enum Place {
    /// Under its own name.
    Key,
    /// In the list under this key, beside other layers.
    List(&'static str),
    /// Its fields join those of the object.
    Fields,
}

type FrameFn = dyn Fn(&mut Map<String, Value>, &[&Value]) + Send + Sync;
type When = dyn Fn(&[Value]) -> bool + Send + Sync;
type PartFn = dyn Fn(usize) -> Value + Send + Sync;
type NameFn = dyn Fn(&mut Map<String, Value>, &[&Value], usize) + Send + Sync;

/// A part of an answer that can be left out.
#[derive(Clone)]
pub(crate) struct Layer {
    /// Unique in its answer: the key it is served under, and how an omission names it.
    pub(crate) name: &'static str,
    pub(crate) weight: Weight,
    /// The call that returns the layer when it is left out.
    returned_by: &'static str,
    pub(crate) body: Value,
    /// The lessons it tells. A layer that tells one the run was told is not in the answer.
    pub(crate) lessons: Vec<String>,
    /// Whether the rows that ship call for it.
    pub(crate) when: Option<Arc<When>>,
    place: Place,
    /// The object of the answer it stands in.
    within: Option<&'static str>,
}

impl Layer {
    /// A part of the core that a verb adds beside it.
    pub(crate) fn core(name: &'static str, body: impl Into<Value>) -> Self {
        Layer {
            name,
            weight: Weight::Always,
            returned_by: "recall",
            body: body.into(),
            lessons: Vec::new(),
            when: None,
            place: Place::Key,
            within: None,
        }
    }

    pub(crate) fn note(name: &'static str, body: impl Into<Value>) -> Self {
        Self::core(name, body).weighing(Weight::Medium)
    }

    /// A note under `teaching` that is told once a run.
    pub(crate) fn lesson(
        name: &'static str,
        lesson: impl Into<String>,
        text: impl Into<Value>,
    ) -> Self {
        let note = Self::core(name, text).weighing(Weight::Told);
        note.in_slot("teaching").taught_once(lesson)
    }

    pub(crate) fn weighing(mut self, weight: Weight) -> Self {
        self.weight = weight;
        self
    }

    pub(crate) fn returned_by(mut self, call: &'static str) -> Self {
        self.returned_by = call;
        self
    }

    /// Serve the layer inside the list under `slot`.
    pub(crate) fn in_slot(mut self, slot: &'static str) -> Self {
        self.place = Place::List(slot);
        self
    }

    /// Serve its fields beside those of the object it stands in.
    pub(crate) fn merged(mut self) -> Self {
        self.place = Place::Fields;
        self
    }

    pub(crate) fn under_object(mut self, key: &'static str) -> Self {
        self.within = Some(key);
        self
    }

    pub(crate) fn taught_once(mut self, lesson: impl Into<String>) -> Self {
        self.lessons = vec![lesson.into()];
        self
    }

    /// Serve it only when the rows that ship call for it.
    pub(crate) fn when_page(
        mut self,
        asks: impl Fn(&[Value]) -> bool + Send + Sync + 'static,
    ) -> Self {
        self.when = Some(Arc::new(asks));
        self
    }

    fn listed(&self) -> Vec<Value> {
        match &self.body {
            Value::Array(items) => items.clone(),
            item => vec![item.clone()],
        }
    }

    /// Served characters of the layer as it stands under its key.
    fn cost(&self) -> usize {
        super::served_len(&match self.place {
            Place::List(slot) => json!({ slot: self.listed() }),
            Place::Fields => self.body.clone(),
            Place::Key => json!({ self.name: self.body }),
        })
    }

    pub(crate) fn write_into(&self, root: &mut Map<String, Value>) {
        let object = within(root, self.within);
        match self.place {
            Place::Key => put(object, self.name, self.body.clone()),
            Place::List(slot) => {
                let list = object.entry(slot).or_insert_with(|| json!([]));
                let list = list.as_array_mut().expect("a slot holds a list");
                list.extend(self.listed());
            }
            Place::Fields => {
                for (key, value) in self.body.as_object().expect("a layer of fields") {
                    put(object, key, value.clone());
                }
            }
        }
    }
}

/// The layers that were left out, each with the call that returns it. In short, each call once
/// with its layers.
fn named(left_out: &[&Layer], short: bool) -> Vec<Value> {
    if !short {
        let each = left_out.iter();
        return each
            .map(|layer| json!({"layer": layer.name, "call": layer.returned_by}))
            .collect();
    }
    let mut calls: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for layer in left_out {
        calls.entry(layer.returned_by).or_default().push(layer.name);
    }
    let calls = calls.into_iter();
    calls
        .map(|(call, layers)| json!({"call": call, "layers": layers}))
        .collect()
}

/// **Each part of an answer writes keys of its own**: the core, the rows and every layer. Two
/// parts under one key are a defect of the verb. A build under test stops at it, and a release
/// keeps the first and says so in the log. A key that holds null is not served, and is free.
pub(crate) fn put(object: &mut Map<String, Value>, key: &str, value: Value) {
    if object.get(key).is_none_or(Value::is_null) {
        object.insert(key.into(), value);
    } else if !value.is_null() {
        tracing::error!(
            key,
            "two parts of an answer write one key, and the first is served"
        );
        debug_assert!(false, "two parts of an answer write {key}");
    }
}

fn within<'a>(
    root: &'a mut Map<String, Value>,
    key: Option<&'static str>,
) -> &'a mut Map<String, Value> {
    match key {
        Some(key) => root
            .entry(key)
            .or_insert_with(|| json!({}))
            .as_object_mut()
            .expect("a layer stands in an object"),
        None => root,
    }
}

/// What a page after the last row says.
pub(crate) fn past_the_end(offset: usize, total: usize, what: &str) -> String {
    format!(
        "offset {offset} is past the last of the {total} {what} this read lists, so nothing is \
         left to read"
    )
}

/// The rows of a list, the key they stand under, and how the answer says that more stand behind
/// them.
#[derive(Clone)]
pub(crate) struct Rows {
    key: &'static str,
    what: &'static str,
    /// Each row, and the smaller form it has.
    rows: Vec<(Value, Option<Value>)>,
    offset: usize,
    limit: usize,
    /// How many there are in all, before and behind these too.
    total: usize,
    within: Option<&'static str>,
    counted: bool,
    frame: Option<Arc<FrameFn>>,
    /// How many parts the first row has, and the row with only the first so many of them.
    parts: Option<(usize, Arc<PartFn>)>,
    /// How many items can be named beside the rows, and what says the first so many of them.
    names: Option<(usize, Arc<NameFn>)>,
}

impl Rows {
    /// A whole list, whose rows an answer calls `what`.
    pub(crate) fn new(
        key: &'static str,
        what: &'static str,
        rows: impl IntoIterator<Item = Value>,
    ) -> Self {
        Self::with_short_forms(key, what, rows.into_iter().map(|row| (row, None)))
    }

    pub(crate) fn with_short_forms(
        key: &'static str,
        what: &'static str,
        rows: impl IntoIterator<Item = (Value, Option<Value>)>,
    ) -> Self {
        let rows: Vec<_> = rows.into_iter().collect();
        Rows {
            key,
            what,
            total: rows.len(),
            rows,
            offset: 0,
            limit: usize::MAX,
            within: None,
            counted: false,
            frame: None,
            parts: None,
            names: None,
        }
    }

    /// The rows are those from `offset` on, of `total`, and at most `limit` of them ship.
    pub(crate) fn page(mut self, offset: usize, limit: usize, total: usize) -> Self {
        (self.offset, self.limit, self.total) = (offset, limit, total);
        self
    }

    /// Say how many rows ship, under `count`.
    pub(crate) fn counted(mut self) -> Self {
        self.counted = true;
        self
    }

    /// What the rows that ship change in what is said of them.
    pub(crate) fn with_frame(
        mut self,
        frame: impl Fn(&mut Map<String, Value>, &[&Value]) + Send + Sync + 'static,
    ) -> Self {
        self.frame = Some(Arc::new(frame));
        self
    }

    /// A first row that does not fit is served alone, with as many of its parts as do.
    pub(crate) fn first_in_parts(
        mut self,
        of: usize,
        cut: impl Fn(usize) -> Value + Send + Sync + 'static,
    ) -> Self {
        self.parts = Some((of, Arc::new(cut)));
        self
    }

    /// Name, beside the rows, as many of `of` items as fit with the first row.
    pub(crate) fn naming(
        mut self,
        of: usize,
        frame: impl Fn(&mut Map<String, Value>, &[&Value], usize) + Send + Sync + 'static,
    ) -> Self {
        self.names = Some((of, Arc::new(frame)));
        self
    }

    pub(crate) fn under_object(mut self, key: &'static str) -> Self {
        self.within = Some(key);
        self
    }

    fn write_into(&self, root: &mut Map<String, Value>, kept: &[&Value], named: usize) {
        let (offset, total, what) = (self.offset, self.total, self.what);
        let mut own = Map::new();
        own.insert(self.key.into(), kept.iter().copied().cloned().collect());
        let next = offset.saturating_add(kept.len());
        let rest = total.saturating_sub(next);
        if rest > 0 {
            own.insert("not_shown".into(), super::not_shown(rest, next, what));
        }
        if offset > 0 && total > 0 && offset >= total {
            own.insert(
                "past_the_end".into(),
                past_the_end(offset, total, what).into(),
            );
        }
        if self.counted {
            own.insert("count".into(), kept.len().into());
        }
        if let Some(frame) = &self.frame {
            frame(&mut own, kept);
        }
        if let Some((_, frame)) = &self.names {
            frame(&mut own, kept, named);
        }
        let object = within(root, self.within);
        for (key, value) in own {
            put(object, &key, value);
        }
    }
}

/// A verb's whole answer before the budget decides what ships.
#[derive(Clone, Default)]
pub(crate) struct Answer {
    core: Map<String, Value>,
    rows: Option<Box<Rows>>,
    pub(crate) layers: Vec<Layer>,
    /// A refusal of a key that stopped opening its run says how the key ended.
    pub(crate) ended_key: Option<String>,
    /// What the session holds, against the moment a read answered from.
    pub(crate) shelf: Option<Arc<Shelf>>,
}

impl std::fmt::Debug for Answer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let layers = self.layers.iter().map(|layer| (layer.name, &layer.body));
        write!(f, "{} {:?}", self.core(), layers.collect::<Vec<_>>())
    }
}

impl Answer {
    /// # Panics
    /// On a core that is not an object, which is a defect of the verb.
    pub(crate) fn new(core: Value, layers: Vec<Layer>) -> Self {
        let Value::Object(core) = core else {
            panic!("an answer's core is an object");
        };
        Answer {
            core,
            layers,
            ..Answer::default()
        }
    }

    pub(crate) fn with_rows(mut self, rows: Rows) -> Self {
        self.rows = Some(Box::new(rows));
        self
    }

    pub(crate) fn with_layers(mut self, layers: impl IntoIterator<Item = Layer>) -> Self {
        self.layers.extend(layers);
        self
    }

    /// The answer without its rows and layers.
    pub(crate) fn core(&self) -> Value {
        Value::Object(self.core.clone())
    }
}

/// The allowance of the layers, and the ceiling of the complete answer.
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

/// An answer as it ships.
#[derive(Debug)]
pub(crate) struct Composed {
    pub(crate) served: Value,
    size: usize,
    /// The lessons it tells.
    pub(crate) lessons: BTreeSet<String>,
    /// What the session holds once it has the answer.
    pub(crate) delivery: Option<HeldDelivery>,
}

/// The most of `of` that fit, found by halving.
fn most(of: usize, fits: impl Fn(usize) -> bool) -> usize {
    let (mut low, mut high) = (0, of);
    while low < high {
        let middle = high - (high - low) / 2;
        if fits(middle) {
            low = middle;
        } else {
            high = middle - 1;
        }
    }
    low
}

/// **Choose what ships.** `told` is every lesson the run was told, and `shelf` is what its
/// session holds.
pub(crate) fn compose(
    answer: &Answer,
    budget: Budget,
    told: &BTreeSet<String>,
    shelf: Option<&Shelf>,
) -> Composed {
    let layers = answer.layers.iter();
    let new = layers.filter(|layer| !layer.lessons.iter().any(|lesson| told.contains(lesson)));
    let mut ranked: Vec<_> = new.collect();
    ranked.sort_by_key(|layer| layer.weight);

    // The answer with the rows in `kept`, and of the optional layers those that fit their
    // allowance, `most` at most. In `short`, what it leaves out is named in the smaller form.
    let made = |most: usize, kept: &[&Value], short: bool, ids: usize| {
        let mut out = answer.core.clone();
        let rows = answer.rows.as_ref();
        if let Some(rows) = rows {
            rows.write_into(&mut out, kept, ids);
        }
        let shown = rows.map_or_else(Vec::new, |rows| {
            let shown = within(&mut out, rows.within).get(rows.key);
            shown.and_then(Value::as_array).cloned().unwrap_or_default()
        });
        let (mut lessons, mut left_out) = (BTreeSet::new(), Vec::new());
        let (mut spent, mut taken, mut suggested) = (0, 0, false);
        for layer in &ranked {
            if layer.when.as_ref().is_some_and(|asked| !asked(&shown))
                || layer.lessons.iter().any(|lesson| lessons.contains(lesson))
            {
                continue;
            }
            if layer.weight > Weight::Always {
                spent += layer.cost();
            }
            if layer.weight > Weight::Told {
                let second = suggested && layer.weight == Weight::Suggestion;
                if spent > budget.layers || taken == most || second {
                    left_out.push(*layer);
                    continue;
                }
                taken += 1;
                suggested = layer.weight == Weight::Suggestion;
            }
            layer.write_into(&mut out);
            lessons.extend(layer.lessons.iter().cloned());
        }
        if !left_out.is_empty() {
            let list = out.entry(LEFT_OUT_KEY).or_insert_with(|| json!([]));
            let list = list.as_array_mut().expect("a list");
            list.extend(named(&left_out, short));
        }
        let mut served = Value::Object(out);
        let delivery = shelf.map(|shelf| shelf.hand(&mut served));
        super::strip_nulls(&mut served);
        let size = served.to_string().chars().count();
        let composed = Composed {
            size,
            served,
            lessons,
            delivery,
        };
        (composed, taken)
    };

    let rows = answer.rows.as_ref();
    let offered = rows.map_or(&[][..], |rows| {
        &rows.rows[..rows.rows.len().min(rows.limit.max(1))]
    });
    let whole: Vec<_> = offered.iter().map(|(row, _)| row).collect();
    let fits = |composed: &Composed| composed.size <= budget.ceiling;
    let names = rows.and_then(|rows| rows.names.as_ref());
    let all = names.map_or(0, |(of, _)| *of);
    let (best, taken) = made(usize::MAX, &whole, false, all);
    if fits(&best) {
        return best;
    }
    // Rows go before optional layers: as many whole ones as fit, and then row by row, whole or
    // in short. The first ships in any case.
    // Where the items to name do not all fit beside the first row, the rest are not named.
    let first = offered
        .first()
        .map(|(row, short)| short.as_ref().unwrap_or(row));
    let ids = most(all, |ids| fits(&made(0, first.as_slice(), true, ids).0));
    let bare = |kept: &[&Value]| fits(&made(0, kept, true, ids).0);
    let low = most(whole.len(), |most| bare(&whole[..most]));
    let parts = rows.and_then(|rows| rows.parts.as_ref());
    let parts = parts.filter(|_| low == 0);
    let part = parts.map(|(of, cut)| cut(most(*of, |parts| bare(&[&cut(parts)]))));
    let mut kept = whole[..low].to_vec();
    kept.extend(&part);
    let after = if part.is_some() { offered.len() } else { low };
    for (row, short) in &offered[after..] {
        let forms = [Some(row), short.as_ref()];
        let fitting = forms.into_iter().flatten().find(|form| {
            kept.push(form);
            let fitted = bare(&kept);
            kept.pop();
            fitted
        });
        match fitting {
            Some(form) => kept.push(form),
            None => break,
        }
    }
    if let (true, Some((row, short))) = (kept.is_empty(), offered.first()) {
        kept.push(short.as_ref().unwrap_or(row));
    }
    let fewer = (0..=taken).rev();
    let fewer = fewer.flat_map(|most| [(most, false), (most, true)]);
    let mut fewer = fewer.map(|(most, short)| made(most, &kept, short, ids).0);
    fewer.find(fits).unwrap_or_else(|| {
        let mut over = made(0, &kept, true, ids).0;
        over.served[OVER_BUDGET_KEY] = over.size.into();
        over
    })
}
