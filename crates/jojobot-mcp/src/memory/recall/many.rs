//! **The things a question keeps**, shown in order until the answer is full, with what was
//! left out and why.

use std::collections::{BTreeMap, HashSet};

use jojobot_domain::log::claims::Picked;
use jojobot_domain::memory::Damaged;
use jojobot_query_api::Board;
use serde_json::{Map, Value, json};

use super::one::Parts;
use super::show::{Left, Row, Show};
use super::*;
use crate::answer::compose::{Kind, Layer, Page, PageItem, Tier};

/// The least room a first thing leaves for the rest of the answer when it is served uncut.
pub(super) const BESIDE_ONE: usize = 4_000;

/// **How a thing of a page is read**: its row, the value of one key it holds, and what an
/// empty answer adds to what it looked through.
pub(super) struct Source<'s> {
    pub row: &'s dyn Fn(usize) -> (EntityId, Result<Row, MemoryError>),
    pub value: &'s dyn Fn(usize, &str) -> Option<String>,
    pub also_left_out: Vec<String>,
}

impl Show<'_> {
    /// The things a question keeps, after the questions that need more of a thing than its
    /// values: what is owed, what can be started, what waits for a review.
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
        let value = |at: usize, key: &str| {
            self.now
                .shown_value(&picked.things[at], key)
                .map(|value| value.into_owned())
        };
        let mut parts = self.many(
            &picked,
            holds,
            &Source {
                row: &row,
                value: &value,
                also_left_out: Vec::new(),
            },
        )?;
        let because = left_out::overdue_excluded_because(&dropped.owes_nothing);
        let excluded = dropped
            .owes_nothing
            .values()
            .flat_map(BTreeMap::values)
            .sum::<usize>();
        for (key, said) in [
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
        ] {
            parts.core.extend(said.map(|said| (key.to_string(), said)));
        }
        if self.finished {
            let board = Board::of(self.now, self.select.parent.as_ref(), &picked.things)?;
            parts.layers.push(Layer::core(
                "board",
                serde_json::to_value(board).expect("a board"),
            ));
        }
        Ok(parts)
    }

    /// **A page of the things picked.** What the session already holds is served as its handle,
    /// so it costs the page no more than that.
    pub(super) fn many(
        &self,
        picked: &Picked,
        holds: &HashSet<String>,
        source: &Source<'_>,
    ) -> Result<Parts, MemoryError> {
        let offset = self.args.offset.map_or(0, |offset| offset as usize);
        let limit = self.args.limit.map_or(usize::MAX, |limit| limit as usize);
        let (mut rows, mut lefts, mut shown) = (Vec::new(), Vec::new(), Vec::new());
        let mut unreadable = picked.unreadable.clone();
        let mut room = text::ANSWER_CEILING;
        let most = self.part();
        for at in (offset..picked.things.len()).take(limit) {
            let (id, mut row) = match (source.row)(at) {
                (id, Ok(row)) => (id, row),
                (id, Err(damage)) => {
                    unreadable.extend(damage.named_from(id));
                    continue;
                }
            };
            if let Some((_, mut writes)) = super::trail::take_writes(&mut row.out) {
                let older = writes.len().saturating_sub(most);
                writes.truncate(most);
                super::trail::put_writes(
                    &mut row.out,
                    writes,
                    (older > 0).then(|| {
                        let again = format!("recall subject: {id} with the same history and");
                        super::trail::older(older, most, &again)
                    }),
                );
            }
            let (held, row, left) = (
                holds.contains(id.as_str()),
                Value::Object(row.out),
                row.left,
            );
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
        if rows
            .first()
            .is_some_and(|row| too_large(row) && !holds.contains(shown[0].as_str()))
        {
            let after = (offset + 1 < total)
                .then(|| crate::answer::not_shown(total - offset - 1, offset + 1, "objects"));
            layers.push(in_parts(rows.swap_remove(0), lefts.swap_remove(0), after));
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
            let frame = move |frame: &mut Map<String, Value>, kept: &[&Value]| {
                let kept = lefts[..kept.len()].iter().fold(Left::default(), Left::and);
                kept.account.write(frame);
            };
            let page = Layer::items("objects", Kind::Core, Tier::High, "recall", page);
            layers.push(page.with_count("count").with_frame(frame));
        }
        let mut core = Map::from_iter([
            ("archived_excluded".into(), picked.archived.into()),
            ("merged_excluded".into(), picked.merged.into()),
            ("withheld".into(), 0.into()),
        ]);
        if let Some(key) = &self.args.values {
            let most = self
                .args
                .values_most
                .map_or(graph::WRITES_SHOWN, |most| most as usize);
            let held = (0..picked.things.len()).filter_map(|at| (source.value)(at, key));
            core.insert(
                "values".into(),
                values_json(&graph::values_in_use(held), key, most),
            );
        }
        if let Some(graph::Trace::Record(address)) = self.trace {
            let home = self.now.found(&address.home)?.map(|home| home.object);
            if !picked
                .things
                .iter()
                .any(|object| Some(object) == home.as_ref())
            {
                core.insert(
                    "record_history_unreached".into(),
                    format!(
                        "no writes of {address} are here: this call selected no object it is filed \
                     under. Ask again with subject: {} to read them",
                        address.home
                    )
                    .into(),
                );
            }
        }
        let mut lineage = Left::default();
        if let Some(built_on) = self.built_on(&mut lineage)? {
            core.insert("built_on".into(), built_on);
        }
        core.extend(self.near_day([]));
        if self.select.near.is_some() {
            core.insert("near_unplaced".into(), picked.unplaced.into());
        }
        let notes = held_notes(self.args.follow.is_some()).into();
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

/// **A thing too large to come whole beside others**, with as many of its entries and claims
/// as the answer takes, and the way to the rest of it and to the things after it.
fn in_parts(row: Value, left: Left, after: Option<Value>) -> Layer {
    let Value::Object(mut thing) = row else {
        unreachable!("a thing is an object")
    };
    let (places, mut records): (Vec<_>, Vec<_>) =
        super::one::take_records(&mut thing).into_iter().unzip();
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
        let mut thing = thing.clone();
        for (record, place) in kept.iter().zip(&places) {
            thing[*place]
                .as_array_mut()
                .expect("records")
                .push((*record).clone());
        }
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
