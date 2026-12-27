//! **The things a question keeps**, shown in order until the answer is full, with what was
//! left out and why.

use std::collections::{BTreeMap, HashSet};

use jojobot_domain::log::claims::{Dropped, Picked};
use jojobot_domain::memory::Damaged;
use jojobot_query_api::Board;
use serde_json::{Map, Value, json};

use super::one::Parts;
use super::show::{Left, Row, Show};
use super::*;
use crate::answer::compose::{Kind, Layer, Page, PageItem, Tier};

/// The place of a write among the parts of a thing.
const WRITES: &str = "writes";

/// The least room a first thing leaves for the rest of the answer when it is served uncut.
pub(super) const BESIDE_ONE: usize = 4_000;

/// **How a thing of a page is read**: its row, and what an empty answer adds to what it
/// looked through.
pub(super) struct Source<'s> {
    pub row: &'s dyn Fn(usize) -> (EntityId, Result<Row, MemoryError>),
    pub also_left_out: Vec<String>,
}

impl Show<'_> {
    /// The things a question keeps, after the questions that need more of a thing than its
    /// values: what is owed, what can be started, what waits for a review. The one the call
    /// names is served as that thing, and as an empty answer when a question drops it.
    pub(super) fn kept(
        &self,
        mut picked: Picked,
        holds: &HashSet<String>,
    ) -> Result<Parts, MemoryError> {
        let passes = self.passes;
        let dropped = self.now.pass(&mut picked, passes, self.named)?;
        let row = |at: usize| match self.now.one_of(&picked.things[at]) {
            Ok(thing) => (thing.row.id.clone(), self.show(thing)),
            Err(error) => (EntityId(picked.things[at].0.clone()), Err(error)),
        };
        let mut parts = match &self.select.subject {
            Some(name) if !picked.things.is_empty() => self.one(name)?,
            _ => self.many(
                &picked,
                holds,
                &Source {
                    row: &row,
                    also_left_out: Vec::new(),
                },
            )?,
        };
        parts.core.extend(self.values_in_use(&|key| {
            let held = picked
                .things
                .iter()
                .filter_map(|thing| self.now.shown_value(thing, key));
            held.map(|value| value.into_owned()).collect()
        }));
        parts.core.extend(self.said_of(&dropped));
        if self.finished {
            let board = Board::of(self.now, self.select.parent.as_ref(), &picked.things)?;
            parts.layers.push(Layer::core(
                "board",
                serde_json::to_value(board).expect("a board"),
            ));
        }
        Ok(parts)
    }

    /// What the questions of the call dropped, and why.
    pub(super) fn said_of(&self, dropped: &Dropped) -> Map<String, Value> {
        let passes = self.passes;
        let because = left_out::overdue_excluded_because(&dropped.owes_nothing);
        let excluded = dropped
            .owes_nothing
            .values()
            .flat_map(BTreeMap::values)
            .sum::<usize>();
        let said = [
            (
                "overdue_as_of",
                passes.owed_on.map(|day| day.to_string().into()),
            ),
            ("overdue_excluded", passes.owed_on.map(|_| excluded.into())),
            ("overdue_excluded_because", because),
            (
                "ready_note",
                passes.ready.map(|ask| left_out::ready_note(ask).into()),
            ),
            (
                "ready_left_out",
                left_out::ready_left_out(dropped.not_ready, passes.ready),
            ),
        ];
        said.into_iter()
            .filter_map(|(key, said)| Some((key.to_string(), said?)))
            .collect()
    }

    /// The values in use under the key the call names, among those its things hold.
    pub(super) fn values_in_use(
        &self,
        held: &dyn Fn(&str) -> Vec<String>,
    ) -> Option<(String, Value)> {
        let key = self.args.values.as_deref()?.trim();
        let most = self
            .args
            .values_most
            .map_or(graph::WRITES_SHOWN, |most| most as usize);
        Some((
            "values".into(),
            values_json(&graph::values_in_use(held(key)), key, most),
        ))
    }

    /// **A page of the things picked.** What the session already holds is served as its handle,
    /// so it costs the page no more than that. One thing alone is read in parts, by its records.
    pub(super) fn many(
        &self,
        picked: &Picked,
        holds: &HashSet<String>,
        source: &Source<'_>,
    ) -> Result<Parts, MemoryError> {
        let offset = self.args.offset.map_or(0, |offset| offset as usize);
        let limit = self.args.limit.map_or(usize::MAX, |limit| limit as usize);
        let (mut rows, mut lefts, mut shown) = (Vec::new(), Vec::new(), Vec::new());
        // Whether the first thing is new to the session, and its writes, newest first.
        let mut first = (false, Vec::new());
        let mut unreadable = picked.unreadable.clone();
        let mut lineage = Left::default();
        let built_on = self.built_on(&mut lineage)?;
        let mut core = Map::from_iter([
            ("archived_excluded".into(), picked.archived.into()),
            ("merged_excluded".into(), picked.merged.into()),
            ("withheld".into(), 0.into()),
        ]);
        core.extend(built_on.map(|built_on| ("built_on".into(), built_on)));
        core.extend(self.near_day([]));
        if self.select.near.is_some() {
            core.insert("near_unplaced".into(), picked.unplaced.into());
        }
        let unreached = match self.trace {
            Some(graph::Trace::Record(address)) => Some(format!(
                "no writes of {address} are here: this call selected no object it is filed under. \
                 Ask again with subject: {} to read them",
                address.home
            )),
            _ => None,
        };
        let unreached = move |shown: &[&Value]| {
            let reached = shown
                .iter()
                .any(|thing| thing.get("record_history").is_some());
            let words = unreached.as_ref().filter(|_| !reached)?;
            Some((
                "record_history_unreached".to_string(),
                Value::from(words.as_str()),
            ))
        };
        let holds_records = |row: &Row| {
            super::one::RECORDS.iter().any(|key| {
                row.out
                    .get(*key)
                    .and_then(Value::as_array)
                    .is_some_and(|records| !records.is_empty())
            })
        };
        if picked.things.len() == 1
            && let (_, Ok(row)) = (source.row)(0)
            && (self.select.subject.is_some() || holds_records(&row))
        {
            unreadable.extend(row.left.damaged.clone());
            core.extend(unreached(&[&json!(row.out)]));
            let mut parts = self.alone(Vec::new(), lineage, row);
            parts.core.extend(core);
            parts.layers.extend(self.not_here(picked, &unreadable));
            return Ok(parts);
        }
        let mut room = text::ANSWER_CEILING;
        for at in (offset..picked.things.len()).take(limit) {
            let (id, mut row) = match (source.row)(at) {
                (id, Ok(row)) => (id, row),
                (id, Err(damage)) => {
                    unreadable.extend(damage.named_from(id));
                    continue;
                }
            };
            let writes = self.newest_writes(&id, &mut row);
            // A thing the session holds comes as its handle only when it holds the records too.
            let records = super::one::RECORDS
                .iter()
                .filter_map(|key| row.out.get(*key)?.as_array());
            let known = records.flatten().all(|record| {
                record["address"]
                    .as_str()
                    .is_some_and(|address| holds.contains(address))
            });
            let held = known && writes.is_empty() && holds.contains(id.as_str());
            let (row, left) = (Value::Object(row.out), row.left);
            if rows.is_empty() {
                first = (!held, writes);
            }
            let size = if held {
                id.0.len()
            } else {
                crate::answer::served_len(&row)
            };
            rows.push(row);
            lefts.push(left);
            shown.push(id);
            match room.checked_sub(size) {
                Some(left) => room = left,
                None => break,
            }
        }
        let unlicensed = picked.unlicensed.clone();
        let all = lefts.iter().fold(
            Left {
                unlicensed,
                ..Left::default()
            },
            Left::and,
        );
        let mut layers = self.said_once(&all, &rows);
        unreadable.extend(all.damaged);
        layers.extend(self.not_here(picked, &unreadable));
        if picked.things.is_empty() {
            layers.extend(self.nothing_found(picked, &source.also_left_out));
        }
        let broad = self.args.sid.is_some()
            && crate::teaching::is_a_whole_read(self.args)
            && rows.len() >= crate::teaching::WHERE_ON_A_BROAD_READ_MIN;
        if let Some(kind) = self.args.kind.as_deref().filter(|_| broad)
            && let Some((key, value)) = crate::teaching::where_example(&rows)
        {
            let words =
                crate::teaching::where_on_a_broad_read_teaching(kind, rows.len(), &key, &value);
            layers.push(
                crate::answer::teaching_layer("where_note", Tier::Medium, "recall", &words)
                    .taught_once(crate::teaching::where_on_a_broad_read_domain(kind)),
            );
        }
        let total = picked.things.len();
        let too_large =
            |row: &Value| crate::answer::served_len(row) + BESIDE_ONE > text::ANSWER_CEILING;
        if rows.first().is_some_and(|row| too_large(row) && first.0) {
            let after = (offset + 1 < total)
                .then(|| crate::answer::not_shown(total - offset - 1, offset + 1, "objects"));
            let left = lineage.and(&lefts.swap_remove(0));
            let row = rows.swap_remove(0);
            core.extend(unreached(&[&row]));
            let before = self.before_the_writes(&shown[0], row.as_object().expect("a thing"));
            layers.push(in_parts(row, first.1, before, left, after));
        } else {
            let items = rows.into_iter().map(PageItem::new).collect();
            let page = Page {
                items,
                what: "objects",
                offset,
                limit,
                total,
                not_shown: "not_shown",
                by_id: None,
            };
            let frame = move |frame: &mut Map<String, Value>, shown: &[&Value]| {
                let kept = lefts[..shown.len()].iter().fold(lineage.clone(), Left::and);
                kept.account.write(frame);
                frame.extend(unreached(shown));
            };
            let page = Layer::items("objects", Kind::Core, Tier::High, "recall", page);
            layers.push(page.with_count("count").with_frame(frame));
        }
        let held = held_notes(self.args.follow.is_some()).into_iter();
        let notes = held.chain(self.claims_note()).collect();
        Ok(Parts {
            core,
            layers,
            notes,
            shown,
        })
    }

    /// What matched and is not among the things picked, with the way to each.
    fn not_here(&self, picked: &Picked, unreadable: &Damaged) -> Vec<Layer> {
        let mut layers = Vec::new();
        if !unreadable.is_empty() {
            layers.push(Layer::core(
                "unreadable",
                unreadable_things_json(unreadable),
            ));
        }
        let gone = [
            (
                picked.archived,
                "archived left out of this browse: recall the handle of one to read \
                               it whole, an archived entity answers by its own handle",
            ),
            (
                picked.merged,
                "merged into another thing left out: recall the handle of one and \
                             merged_into names where it went",
            ),
        ];
        let gone: Vec<_> = gone.iter().filter(|(count, _)| *count > 0).collect();
        if !gone.is_empty() && !picked.things.is_empty() {
            let words: Vec<_> = gone
                .iter()
                .map(|(count, how)| format!("{count} {how}"))
                .collect();
            layers.push(note("excluded_note", words.join("; ")));
        }
        if let Some(order) = &self.select.order
            && picked
                .ordered
                .as_ref()
                .is_some_and(|ordered| ordered.read_as_text_though_it_looks_otherwise)
        {
            layers.push(note("order_note", format!(
                "'{}' was ordered as text, so 10 comes before 2: no type declares it a number or a \
                 date. Declare one with declare_type to order it as one",
                order.key.trim()
            )));
        }
        layers
    }

    /// **An empty answer says what was looked through**, because nothing found and nothing
    /// there read the same.
    fn nothing_found(&self, picked: &Picked, also_left_out: &[String]) -> Vec<Layer> {
        let (args, select) = (self.args, self.select);
        let mut by = Vec::new();
        by.extend(args.view.iter().map(|view| format!("the view {view}")));
        by.extend(args.kind.iter().map(|kind| format!("kind {kind}")));
        by.extend(
            args.answers_type
                .iter()
                .map(|name| format!("things answering type {name}")),
        );
        by.extend(
            args.fields
                .iter()
                .flatten()
                .map(|filter| format!("key {}", filter.key.as_deref().unwrap_or("any"))),
        );
        by.extend(
            self.passes
                .owed_on
                .iter()
                .map(|day| format!("owed as of {day}")),
        );
        by.extend(select.near.iter().map(|near| format!("near {}", near.day)));
        by.extend(args.subject.iter().map(|name| format!("subject {name}")));
        by.extend(
            args.expression
                .iter()
                .map(|_| "a where expression".to_string()),
        );
        by.extend(args.parent.iter().map(|parent| format!("parent {parent}")));
        by.extend(args.follow.iter().map(|_| "a follow walk".to_string()));
        let mut looked = format!("{} entities", self.now.offered_of(select.kind));
        looked += &match by.is_empty() {
            true => ", no filter".to_string(),
            false => format!(", narrowed by {}", by.join(", ")),
        };
        let mut left_out = vec![format!("archived entities ({})", picked.archived)];
        if picked.merged > 0 {
            left_out.push(format!("{} merged into another entity", picked.merged));
        }
        left_out.extend(also_left_out.iter().cloned());
        let widen = "drop a filter, or call search with the words a record would use";
        let searched = crate::answer::population_line(&looked, &left_out, widen);
        let mut layers = vec![Layer::core("searched", searched.into())];
        if args
            .fields
            .iter()
            .flatten()
            .any(|filter| filter.scope.as_deref() != Some("record"))
        {
            layers.push(note("scope_note",
                "a key filter asks what the THING holds, and a key a claim holds as one of its own \
                 `fields` is held by no thing: to find a claim by it, ask again with `scope: record`"));
        }
        if let Some(declared) = &select.answers_type {
            let alone = select.kind.is_none() && select.parent.is_none();
            if alone
                && select.fields.is_empty()
                && select.near.is_none()
                && self.passes.owed_on.is_none()
            {
                layers.extend(crate::teaching::empty_answers_type_layers(
                    declared,
                    args.sid.is_some(),
                ));
            }
        }
        layers
    }
}

/// **A thing too large to come whole beside others**, with as many of its entries, its claims
/// and its writes as the answer takes, and the way to the rest of it and to the things after it.
/// `before` is what a read of it alone counts before its writes.
fn in_parts(
    row: Value,
    writes: Vec<Value>,
    before: usize,
    left: Left,
    after: Option<Value>,
) -> Layer {
    let Value::Object(mut thing) = row else {
        unreachable!("a thing is an object")
    };
    super::trail::put_newest(&mut thing, Vec::new(), before);
    let writes = writes.into_iter().map(|write| (WRITES, write));
    let (places, mut records): (Vec<_>, Vec<_>) = super::one::take_records(&mut thing)
        .into_iter()
        .chain(writes)
        .unzip();
    // A page never cuts a record and always serves its first. One too large to stand beside its
    // thing is left for the read of that thing alone.
    if records.first().is_some_and(|first| {
        crate::answer::served_len(first) + crate::answer::served_len(&json!(thing)) + BESIDE_ONE
            > text::ANSWER_CEILING
    }) {
        records.clear();
    }
    let page = Page {
        total: records.len(),
        items: records.into_iter().map(PageItem::new).collect(),
        what: "facts",
        offset: 0,
        limit: usize::MAX,
        not_shown: "not_shown",
        by_id: None,
    };
    let frame = move |frame: &mut Map<String, Value>, kept: &[&Value]| {
        let (mut thing, mut writes) = (thing.clone(), Vec::new());
        for (record, place) in kept.iter().zip(&places) {
            match *place {
                WRITES => writes.push((*record).clone()),
                place => thing[place]
                    .as_array_mut()
                    .expect("records")
                    .push((*record).clone()),
            }
        }
        super::trail::put_newest(&mut thing, writes, before);
        for key in super::one::RECORDS {
            let count = |places: &[&str]| places.iter().filter(|place| **place == key).count();
            let (shown, of) = (count(&places[..kept.len()]), count(&places));
            if shown < of {
                let id = thing["id"].as_str().unwrap_or_default();
                let rest = records_not_shown(id, key, of - shown, shown);
                thing.insert(format!("{key}_not_shown"), rest);
            }
        }
        frame.insert("objects".into(), json!([thing]));
        frame.insert("count".into(), 1.into());
        match &after {
            Some(after) => drop(frame.insert("not_shown".into(), after.clone())),
            None => drop(frame.remove("not_shown")),
        }
        left.account.write(frame);
    };
    Layer::items("objects", Kind::Core, Tier::High, "recall", page).with_frame(frame)
}
