//! **The things a question keeps**, shown in order until the answer is full, with what was
//! left out and why.

use std::collections::{BTreeMap, BTreeSet};

use jojobot_domain::log::claims::{Dropped, Picked};
use jojobot_domain::memory::Damaged;
use jojobot_query_api::Board;
use serde_json::{Map, Value, json};

use super::one::{Parts, records_of};
use super::show::{Left, Row, Show};
use super::*;
use crate::answer::compose::{Layer, Rows, Weight};
use crate::held::Room;

/// **How a thing of a page is read**: its row, and what an empty answer adds to what it
/// looked through.
pub(super) struct Source<'s> {
    pub row: &'s dyn Fn(usize) -> (EntityId, Result<Row, MemoryError>),
    /// How many the one who asks may not read.
    pub withheld: usize,
    pub also_left_out: Vec<String>,
}

impl Show<'_> {
    /// The things a question keeps, after the questions that need more of a thing than its
    /// values: what is owed, what can be started, what waits for a review. The one the call
    /// names is served as that thing, and as an empty answer when a question drops it.
    pub(super) fn kept(&self, mut picked: Picked) -> Result<Parts, MemoryError> {
        let dropped = self.now.pass(&mut picked, &self.query.passes, self.named)?;
        let row = |at: usize| match self.now.one_of(&picked.things[at]) {
            Ok(thing) => (thing.row.id.clone(), self.show(thing)),
            Err(error) => (EntityId(picked.things[at].0.clone()), Err(error)),
        };
        let (row, withheld, also_left_out) = (&row, 0, Vec::new());
        let mut parts = match &self.query.select.subject {
            Some(name) if !picked.things.is_empty() => self.one(name)?,
            _ => self.many(
                &picked,
                &Source {
                    row,
                    withheld,
                    also_left_out,
                },
            )?,
        };
        // The decisions in front of a thread are in the answer too.
        let shown = parts.shown.iter();
        let shown = shown.filter_map(|id| self.now.resolve(id.as_str()));
        let things: BTreeSet<_> = picked.things.iter().chain(shown).collect();
        let values = self.values_in_use(&|key| {
            let held = things
                .iter()
                .filter_map(|thing| self.now.shown_value(thing, key));
            held.map(|value| value.into_owned()).collect()
        });
        parts.say(values);
        parts.say(self.said_of(&dropped));
        if self.is_the_board() {
            let board = Board::of(self.now, self.query.select.parent.as_ref(), &picked.things)?;
            parts.layers.push(Layer::core("board", json!(board)));
        }
        Ok(parts)
    }

    /// What the questions of the call dropped, and why.
    pub(super) fn said_of(&self, dropped: &Dropped) -> Value {
        let (owed_on, ready) = (self.query.passes.owed_on, self.query.passes.ready);
        let owes_nothing = dropped.owes_nothing.values().flat_map(BTreeMap::values);
        let excluded: usize = owes_nothing.sum();
        json!({
            "overdue_as_of": owed_on.map(|day| day.to_string()),
            "overdue_excluded": owed_on.map(|_| excluded),
            "overdue_excluded_because": left_out::overdue_excluded_because(&dropped.owes_nothing),
            "ready_note": ready.map(left_out::ready_note),
            "ready_left_out": left_out::ready_left_out(dropped.not_ready, ready),
        })
    }

    /// The values in use under the key the call names, among those its things hold.
    pub(super) fn values_in_use(&self, held: &dyn Fn(&str) -> Vec<String>) -> Value {
        let most = self.args.values_most;
        let most = most.map_or(graph::WRITES_SHOWN, |most| most as usize);
        let values = self.args.values.as_deref().map(|key| {
            let key = key.trim();
            values_json(&graph::values_in_use(held(key)), key, most)
        });
        json!({ "values": values })
    }

    /// **A page of the things picked.** What the session already holds is served as its handle,
    /// so it costs the page no more than that. One thing alone is read in parts, by its records.
    pub(super) fn many(&self, picked: &Picked, source: &Source<'_>) -> Result<Parts, MemoryError> {
        let ((mut offset, limit), total) = (self.page_asked(), picked.things.len());
        // The offset of a read of one thing counts its records.
        let alone = total == 1
            && (source.row)(0)
                .1
                .is_ok_and(|row| self.query.select.subject.is_some() || records_of(&row.out) > 0);
        if alone {
            offset = 0;
        }
        let (mut rows, mut shown) = (Vec::new(), Vec::new());
        let mut unreadable = picked.unreadable.clone();
        let mut lineage = Left::default();
        let built_on = self.built_on(&mut lineage)?;
        let mut room = Room::new(self.shelf.map(|shelf| &**shelf));
        for at in (offset..total).take(limit) {
            let (id, mut row) = match (source.row)(at) {
                (id, Ok(row)) => (id, row),
                (id, Err(damage)) => {
                    unreadable.extend(damage.named_from(id));
                    continue;
                }
            };
            self.beside(&mut row);
            let more = room.takes(&json!(row.out));
            rows.push(row);
            shown.push(id);
            if !more {
                break;
            }
        }
        let (mut layers, rows) = if alone {
            let row = rows.swap_remove(0);
            let left = lineage.and(&row.left);
            unreadable.extend(left.damaged.clone());
            self.in_parts(Vec::new(), left, row)
        } else {
            let first = rows.first().map(|row| self.beside_in_parts(row));
            let (things, lefts): (Vec<_>, Vec<_>) = rows
                .into_iter()
                .map(|row| (Value::Object(row.out), row.left))
                .unzip();
            let unlicensed = picked.unlicensed.clone();
            let all = lefts.iter().fold(
                Left {
                    unlicensed,
                    ..lineage.clone()
                },
                Left::and,
            );
            let mut layers = self.said_once(&all, &things);
            unreadable.extend(all.damaged);
            layers.extend(self.a_narrower_read(&things));
            let frame = move |frame: &mut Map<String, Value>, shown: &[&Value]| {
                let kept = lefts[..shown.len()].iter().fold(lineage.clone(), Left::and);
                kept.account.write(frame);
            };
            let rows = Rows::new("objects", "objects", things).page(offset, limit, total);
            let mut rows = rows.counted().with_frame(frame);
            if let Some((of, cut)) = first {
                rows = rows.first_in_parts(of, move |room| cut(room).into());
            }
            (layers, rows)
        };
        layers.extend(self.not_here(picked, &unreadable));
        if total == 0 {
            layers.extend(self.nothing_found(picked, &source.also_left_out));
        }
        // The writes of a claim come with the thing it is filed under.
        if let Some(graph::Trace::Record(address)) = &self.query.history {
            let unreached = format!(
                "no writes of {address} are here: this call selected no object it is filed under. \
                 Ask again with subject: {} to read them",
                address.home
            );
            let traced = |thing: &Value| thing.get("record_history").is_some();
            let unreached = Layer::core("record_history_unreached", unreached);
            layers.push(unreached.when_page(move |things| !things.iter().any(traced)));
        }
        let core = Map::new();
        let mut parts = Parts {
            core,
            layers,
            rows,
            shown,
        };
        parts.say(self.counted(picked, source.withheld));
        parts.say(json!({ "built_on": built_on }));
        Ok(parts)
    }

    /// After a broad read, the expression that keeps some of these things.
    fn a_narrower_read(&self, things: &[Value]) -> Option<Layer> {
        let broad = self.args.sid.is_some()
            && crate::teaching::is_a_whole_read(self.args)
            && things.len() >= crate::teaching::WHERE_ON_A_BROAD_READ_MIN;
        let kind = self.args.kind.as_deref().filter(|_| broad)?;
        let (key, value) = crate::teaching::where_example(things)?;
        let words =
            crate::teaching::where_on_a_broad_read_teaching(kind, things.len(), &key, &value);
        let lesson = crate::teaching::where_on_a_broad_read_domain(kind);
        Some(Layer::lesson("where_note", lesson, words).weighing(Weight::Medium))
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
        let gone = gone
            .iter()
            .filter(|(count, _)| *count > 0 && !picked.things.is_empty());
        let words: Vec<_> = gone.map(|(count, how)| format!("{count} {how}")).collect();
        if !words.is_empty() {
            layers.push(Layer::core("excluded_note", words.join("; ")));
        }
        if let (Some(order), Some(ordered)) = (&self.query.select.order, &picked.ordered)
            && ordered.read_as_text_though_it_looks_otherwise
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
        let (query, select) = (self.query, &self.query.select);
        let keys = select.fields.iter().filter(|asked| !asked.in_words);
        let keys = keys.map(|asked| {
            let key = asked.filter.keys();
            format!("key {}", key.first().copied().unwrap_or("any"))
        });
        let named = |word: &str, named: &Option<EntityId>| {
            named.as_ref().map(|named| format!("{word} {named}"))
        };
        let first = [
            (self.args.view.as_ref()).map(|view| format!("the view {view}")),
            select.kind.map(|kind| format!("kind {}", kind.as_token())),
            (select.answers_type.as_ref())
                .map(|asked| format!("things answering type {}", asked.name)),
        ];
        let last = [
            (query.passes.owed_on).map(|day| format!("owed as of {day}")),
            select.near.map(|near| format!("near {}", near.day)),
            named("subject", &select.subject),
            (select.fields.iter().any(|asked| asked.in_words)).then(|| "a where expression".into()),
            named("parent", &select.parent),
            query.follow.as_ref().map(|_| "a follow walk".into()),
        ];
        let by = first
            .into_iter()
            .flatten()
            .chain(keys)
            .chain(last.into_iter().flatten());
        let by = by.collect::<Vec<_>>().join(", ");
        let by = match by.is_empty() {
            true => "no filter".to_string(),
            false => format!("narrowed by {by}"),
        };
        let looked = format!("{} entities, {by}", self.now.offered_of(select.kind));
        let mut left_out = vec![format!("archived entities ({})", picked.archived)];
        if picked.merged > 0 {
            left_out.push(format!("{} merged into another entity", picked.merged));
        }
        left_out.extend(also_left_out.iter().cloned());
        let widen = "drop a filter, or call search with the words a record would use";
        let searched = crate::answer::population_line(&looked, &left_out, widen);
        let mut layers = vec![Layer::core("searched", searched)];
        let of_things = |asked: &graph::FieldFilter| asked.scope == graph::Scope::Thing;
        if (select.fields.iter()).any(|asked| !asked.in_words && of_things(asked)) {
            layers.push(Layer::core("scope_note",
                "a key filter asks what the THING holds, and a key a claim holds as one of its own \
                 `fields` is held by no thing: to find a claim by it, ask again with `scope: record`"));
        }
        let by_type_alone = select.kind.is_none()
            && select.parent.is_none()
            && select.fields.is_empty()
            && select.near.is_none()
            && query.passes.owed_on.is_none();
        if by_type_alone && self.args.sid.is_some() {
            let declared = select.answers_type.as_ref();
            layers.extend(declared.and_then(crate::teaching::empty_type_note));
        }
        layers
    }
}
