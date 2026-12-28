//! **One thing by its name**, whole, with the standing decisions of a thread in front of it
//! and the writes behind it.

use jojobot_domain::log::claims::Picked;
use jojobot_domain::memory::{Damaged, FactStatus};
use serde_json::{Map, Value, json};

use super::show::{Left, Row, Show};
use super::*;
use crate::answer::compose::{Layer, Rows, Weight, put};

/// The keys of a thing that hold its records, in the order a page serves them.
pub(super) const RECORDS: [&str; 2] = ["entries", "facts"];
/// The place of a decision in front of the thing, and of a write behind it.
const LEAD: &str = "objects";
const WRITE: &str = "writes";

/// How many records a thing holds.
pub(super) fn records_of(thing: &Map<String, Value>) -> usize {
    let of = RECORDS.iter().filter_map(|key| thing.get(*key)?.as_array());
    of.map(Vec::len).sum()
}

/// **The first part of a thing that is too large for a page of things**: so many of its records,
/// and the read of it alone that goes on.
pub(super) fn first_records(thing: &Map<String, Value>, mut room: usize) -> Map<String, Value> {
    let (mut part, id) = (thing.clone(), thing["id"].as_str().unwrap_or_default());
    for key in RECORDS {
        let Some(records) = part.get_mut(key).and_then(Value::as_array_mut) else {
            continue;
        };
        let (of, shown) = (records.len(), records.len().min(room));
        records.truncate(shown);
        room -= shown;
        if shown < of {
            let left = records_not_shown(id, key, of - shown, shown);
            part.insert(format!("{key}_not_shown"), left);
        }
    }
    part
}

impl Jojobot {
    /// **What the word search calls near the named thing.** A hint never refuses an answer the
    /// memory can give.
    pub(super) async fn put_related(&self, parts: &mut Parts) {
        match self.reads.related(&parts.shown[0]) {
            Ok(related) if !related.is_empty() => {
                let related = related.iter();
                let related = related.map(|thing| json!({ "id": thing.id, "name": thing.name }));
                parts.core.insert("related".into(), related.collect());
            }
            Ok(_) => {}
            Err(error) => tracing::warn!(%error, "related is left out of a recall"),
        }
    }

    /// An answer whose things are credited as this moment showed them.
    pub(super) fn shown(&self, show: &Show<'_>, parts: Parts) -> Answer {
        let mut answer = Answer::new(parts.core.into(), parts.layers).with_rows(parts.rows);
        answer.shelf = show.shelf.cloned();
        answer
    }
}

/// What an answer is made of, and the things it shows, the named one first.
pub(super) struct Parts {
    pub core: Map<String, Value>,
    pub layers: Vec<Layer>,
    pub rows: Rows,
    pub shown: Vec<EntityId>,
}

impl Parts {
    /// Says these keys beside the rows.
    pub fn say(&mut self, said: Value) {
        for (key, value) in said.as_object().into_iter().flatten() {
            put(&mut self.core, key, value.clone());
        }
    }
}

impl Show<'_> {
    /// The thing the call names, behind the decisions that stand in front of it.
    pub(super) fn one(&self, name: &EntityId) -> Result<Parts, MemoryError> {
        let thing = self.now.thing(name)?;
        let near = self.select.near.as_ref();
        let lost = |claim: &&Fact| {
            claim.status == FactStatus::Active && near.is_some_and(|near| near.unplaceable(claim))
        };
        let unplaced = thing.claims()?.iter().filter(lost).count();
        let (mut left, mut leads, mut unreadable) = (Left::default(), Vec::new(), Damaged::new());
        let (standing, archived): (Vec<_>, Vec<_>) = thing
            .decisions()
            .into_iter()
            .partition(|decision| decision.row.archived.is_none());
        // A decision comes whole: what the call asks of the thread says nothing about it, but a
        // history is of a key, and a decision may have written that key too.
        let (select, passes) = (graph::Selection::default(), Passes::default());
        let include = graph::Include {
            facts: true,
            counted: self.include.counted,
            ..Default::default()
        };
        let whole = Show {
            select: &select,
            passes: &passes,
            include,
            follow: None,
            ..*self
        };
        for decision in standing {
            let id = decision.row.id.clone();
            match decision.sound().and_then(|()| whole.show(decision)) {
                Ok(mut row) => {
                    self.beside(&mut row);
                    row.put(STANDING_DECISION_OF, thing.row.id.as_str());
                    left = left.and(&row.left);
                    leads.push(Value::Object(row.out));
                }
                Err(damage) => unreadable.extend(damage.named_from(id)),
            }
        }
        let (mut replaced, mut handles) = (Map::new(), Vec::new());
        for old in archived {
            if let Some(by) = old.replacer() {
                replaced.insert(old.row.id.to_string(), json!(by.row.id));
            }
            handles.push(old.row.id.clone());
        }
        let built_on = self.built_on(&mut left)?;
        // A thing asked by an old name or a number answers under the handle it wears today.
        let mut shown = vec![thing.row.id.clone()];
        let row = self.show(thing)?;
        left = left.and(&row.left);
        let picture = self
            .passes
            .ready
            .map(|_| needs::block_of(self.now, &shown[0], row.room_beside()));
        let picture = picture.transpose().unwrap_or_else(|damage| {
            unreadable.extend(damage.named_from(name.clone()));
            None
        });
        unreadable.extend(left.damaged.clone());
        let ids = leads.iter().filter_map(|lead| lead["id"].as_str());
        shown.extend(ids.map(|id| EntityId(id.into())));
        let (mut layers, rows) = self.in_parts(leads, left, row);
        if !unreadable.is_empty() {
            let unreadable = unreadable_things_json(&unreadable);
            layers.push(Layer::core("unreadable", unreadable));
        }
        layers.extend(
            picture
                .flatten()
                .map(|picture| Layer::core("dependencies", picture)),
        );
        if !handles.is_empty() {
            let replaced =
                (!replaced.is_empty()).then(|| json!({ "count": replaced.len(), "by": replaced }));
            layers.push(Layer::core("decisions_archived", json!({
                "handles": handles,
                "how_to_proceed": "recall one of these handles to read it, with the reason it was archived",
                "replaced": replaced,
            })));
        }
        let core = Map::new();
        let mut parts = Parts {
            core,
            layers,
            rows,
            shown,
        };
        let counted = Picked {
            unplaced,
            ..Picked::default()
        };
        parts.say(self.counted(&counted, 0));
        parts.say(json!({ "built_on": built_on }));
        Ok(parts)
    }

    /// **A thing whose records are the rows of the page**: the decisions in front of it, the
    /// entries of a list, its claims, then the writes behind it, newest first. `offset` counts
    /// them.
    pub(super) fn in_parts(&self, leads: Vec<Value>, left: Left, row: Row) -> (Vec<Layer>, Rows) {
        let mut thing = Value::Object(row.out);
        let layers = self.said_once(&left, std::slice::from_ref(&thing));
        let has = RECORDS.map(|key| thing.get(key).is_some());
        let what = match (leads.is_empty(), has) {
            (false, [_, true]) => "decisions and facts",
            (false, _) => "decisions",
            (_, [true, true]) => "entries and facts",
            (_, [true, _]) => "entries",
            (_, [_, false]) if row.trail.is_some() => "writes",
            _ => "facts",
        };
        let mut items: Vec<_> = leads.into_iter().map(|lead| (LEAD, lead)).collect();
        for key in RECORDS {
            let records = thing.get_mut(key).and_then(Value::as_array_mut);
            let records = records.map(std::mem::take).unwrap_or_default();
            items.extend(records.into_iter().map(|record| (key, record)));
        }
        let records = items.len();
        let trail = row.trail;
        let writes = trail.iter().flat_map(|trail| &trail.writes);
        items.extend(writes.map(|write| (WRITE, write.clone())));
        let total = items.len();
        let (places, items): (Vec<_>, Vec<_>) = items.into_iter().unzip();
        let (offset, limit) = self.page_asked();
        let limit = limit.min(records.saturating_sub(offset) + self.part());
        let frame = move |frame: &mut Map<String, Value>, kept: &[&Value]| {
            left.account.write(frame);
            let (mut thing, mut objects, mut writes) = (thing.clone(), Vec::new(), Vec::new());
            let next = offset + kept.len();
            for (place, record) in places
                .iter()
                .skip(offset)
                .zip(kept.iter().copied().cloned())
            {
                match *place {
                    LEAD => objects.push(record),
                    WRITE => writes.push(record),
                    key => thing[key].as_array_mut().expect("records").push(record),
                }
            }
            // A page says that what it counts as left out is of the whole thing.
            if (offset > 0 || next < total)
                && let Some(details) = frame.get_mut("details_left_out")
            {
                details["of"] =
                    "everything this call asks of the thing, not this page alone".into();
            }
            // Once every record is here, what is left is older writes, and the history says so.
            if !writes.is_empty() {
                frame.remove("not_shown");
            }
            if let Some(trail) = &trail {
                let (thing, older) = (thing.as_object_mut(), next.saturating_sub(records));
                trail.put(thing.expect("a thing"), writes, older, records, "");
            }
            objects.push(thing);
            frame.insert("count".into(), objects.len().into());
            frame.insert("objects".into(), objects.into());
        };
        let page = items.into_iter().skip(offset);
        let rows = Rows::new("objects", what, page).page(offset, limit, total);
        (layers, rows.with_frame(frame))
    }

    /// How many items the call has read already, and the most that it asks for.
    pub(super) fn page_asked(&self) -> (usize, usize) {
        let limit = self.args.limit.map_or(usize::MAX, |limit| limit as usize);
        (self.args.offset.unwrap_or(0) as usize, limit)
    }

    /// What the answer counts and does not show, and the day a neighbourhood read went by.
    pub(super) fn counted(&self, picked: &Picked, withheld: usize) -> Value {
        let near = self.select.near.as_ref();
        json!({
            "archived_excluded": picked.archived,
            "merged_excluded": picked.merged,
            "withheld": withheld,
            "near_day": near.map(|near| near.day.to_string()),
            "near_within_days": near.map(|near| near.within_days),
            "near_clock": near.map(|near| clock_word(near.clock)),
            "near_unplaced": near.map(|_| picked.unplaced),
        })
    }

    /// **What the things of the answer left out, each said once** with the call that returns
    /// it, and what a reader of them should know.
    pub(super) fn said_once(&self, left: &Left, things: &[Value]) -> Vec<Layer> {
        let unlicensed = left.unlicensed.iter().map(|(kind, (things, because))| {
            json!({ "kind": kind.as_token(), "count": things.len(), "because": because })
        });
        // An answer that found nothing under a type says what the type is.
        let alone = |thing: &Value| thing["connected"].as_array().is_none_or(Vec::is_empty);
        let answers = self
            .select
            .answers_type
            .iter()
            .filter(|_| things.is_empty());
        let fits = self.follow.iter().flat_map(|follow| &follow.fits_type);
        let fits = fits.filter(|_| things.iter().all(alone));
        let mut layers: Vec<_> = [
            ("left_out_unlicensed", unlicensed.collect::<Vec<_>>()),
            (
                "type_keys",
                answers.chain(fits).map(wire::declared_type_json).collect(),
            ),
        ]
        .into_iter()
        .filter(|(_, said)| !said.is_empty())
        .map(|(name, said)| Layer::core(name, said))
        .collect();
        if let Some(keys) = self.keys.filter(|_| names_keys(self.keys)) {
            let held = !ships_held(self.args.held, self.include.facts, true);
            layers.push(Layer::core("narrowed", narrowed_note(keys, left, held)));
        } else if left.values {
            let words = crate::teaching::FIELDS_BACKING_TEACHING;
            let backing = note("fields_backing_note", words).weighing(Weight::Told);
            layers.push(backing.taught_once(crate::teaching::FIELDS_BACKING_DOMAIN));
        }
        if !left.hidden.is_empty() && wants_key(self.keys, "working_on") {
            let hidden = super::working_on::hidden_note(&left.hidden);
            layers.push(Layer::core("working_on_note", hidden));
        }
        layers.extend(keys_note(self.args.keys.as_deref().unwrap_or_default()));
        layers.extend(held_notes(self.args.follow.is_some()));
        // What a reader of claims should know, said to a page that keeps one that stands.
        if self.args.sid.is_some() {
            let stands = |claim: &Value| {
                claim["status"] == FactStatus::Active.as_token() && claim["provenance"].is_string()
            };
            let (lesson, words) = (
                crate::teaching::CLAIMS_DOMAIN,
                crate::teaching::CLAIMS_TEACHING,
            );
            let note = Layer::lesson("claims_note", lesson, words).weighing(Weight::Medium);
            layers.push(note.when_page(move |things| {
                let facts = things.iter().filter_map(|thing| thing["facts"].as_array());
                facts.flatten().any(stands)
            }));
        }
        layers
    }
}
