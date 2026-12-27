//! **One thing by its name**, whole, with the standing decisions of a thread in front of it
//! and the writes behind it.

use jojobot_domain::memory::{Damaged, FactStatus};
use serde_json::{Map, Value, json};

use super::show::{Left, Row, Show};
use super::*;
use crate::answer::compose::{ConditionalNote, Kind, Layer, Page, PageItem, Tier};

impl Jojobot {
    /// **What the word search calls near the named thing.** A hint never refuses an answer the
    /// memory can give.
    pub(super) async fn put_related(&self, parts: &mut Parts) {
        match self.search.related(&parts.shown[0]).await {
            Ok(related) if !related.is_empty() => {
                let related: Vec<_> = related
                    .iter()
                    .map(|thing| json!({ "id": thing.id, "name": thing.name }))
                    .collect();
                parts.core.insert("related".into(), related.into());
            }
            Ok(_) => {}
            Err(error) => tracing::warn!(%error, "related is left out of a recall"),
        }
    }

    /// An answer whose things are credited as this moment showed them.
    pub(super) fn answered(&self, show: &Show<'_>, parts: Parts) -> Answer {
        let revision = show.now.revision();
        // A bot that was handed its own charter knows it, under whichever name it asked.
        let read_its_charter = [show.args.charter, show.args.prose].contains(&Some(true))
            && show.asker.is_some_and(|asker| parts.shown.contains(asker));
        let versions = parts.shown.into_iter().map(|id| (id.0, revision)).collect();
        let mut answer = Answer::new(parts.core.into(), parts.layers).with_notes(parts.notes);
        answer.marks.versions = versions;
        answer.charter_read_at = read_its_charter.then(|| show.now.at());
        answer
    }
}

/// The keys of a thing that hold its records, in the order a page serves them.
pub(super) const RECORDS: [&str; 2] = ["entries", "facts"];

/// Takes the records out of a thing, each with the key it came from.
pub(super) fn take_records(thing: &mut Map<String, Value>) -> Vec<(&'static str, Value)> {
    let mut taken = Vec::new();
    for key in RECORDS {
        if let Some(Value::Array(records)) = thing.get_mut(key) {
            taken.extend(
                std::mem::take(records)
                    .into_iter()
                    .map(|record| (key, record)),
            );
        }
    }
    taken
}

/// What an answer is made of, and the things it shows, the named one first.
pub(super) struct Parts {
    pub core: Map<String, Value>,
    pub layers: Vec<Layer>,
    /// What to say only of the things the page keeps.
    pub notes: Vec<ConditionalNote>,
    pub shown: Vec<EntityId>,
}

impl Show<'_> {
    /// The thing the call names, behind the decisions that stand in front of it.
    pub(super) fn one(&self, name: &EntityId) -> Result<Parts, MemoryError> {
        let thing = self.now.thing(name)?;
        let near = self.near_day(&thing.claims()?);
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
                    self.newest_writes(&id, &mut row);
                    row.put(STANDING_DECISION_OF, thing.row.id.as_str());
                    left = left.and(&row.left);
                    leads.push(Value::Object(row.out));
                }
                Err(damage) => unreadable.extend(damage.named_from(id)),
            }
        }
        let replaced: Map<_, _> = archived
            .iter()
            .filter_map(|old| {
                Some((
                    old.row.id.to_string(),
                    json!(old.replacer()?.row.id.as_str()),
                ))
            })
            .collect();
        let built_on = self.built_on(&mut left)?;
        // A thing asked by an old name or a number answers under the handle it wears today.
        let today = thing.row.id.clone();
        let row = self.show(thing)?;
        let picture = match self
            .passes
            .ready
            .map(|_| needs::block_of(self.now, &today, row.room_beside()))
        {
            Some(Err(damage)) => {
                unreadable.extend(damage.named_from(name.clone()));
                None
            }
            picture => picture.and_then(Result::ok).flatten(),
        };
        unreadable.extend(
            left.damaged
                .clone()
                .into_iter()
                .chain(row.left.damaged.clone()),
        );
        let mut parts = self.alone(leads, left, row);
        parts.core.extend(near);
        parts
            .core
            .extend(built_on.map(|lineage| ("built_on".into(), lineage)));
        if !unreadable.is_empty() {
            parts.layers.push(Layer::core(
                "unreadable",
                unreadable_things_json(&unreadable),
            ));
        }
        parts
            .layers
            .extend(picture.map(|picture| Layer::core("dependencies", picture)));
        if let Some(ask) = self.passes.ready {
            parts
                .core
                .insert("ready_note".into(), left_out::ready_note(ask).into());
        }
        if !archived.is_empty() {
            let mut block = json!({
                "handles": archived.iter().map(|old| old.row.id.as_str()).collect::<Vec<_>>(),
                "how_to_proceed": "recall one of these handles to read it, with the reason it was archived",
            });
            if !replaced.is_empty() {
                block["replaced"] = json!({ "count": replaced.len(), "by": replaced });
            }
            parts.layers.push(Layer::core("decisions_archived", block));
        }
        Ok(parts)
    }

    /// **One thing read in parts.** `offset` counts the decisions in front of it, then the
    /// entries of a list, then its claims, then the writes behind it, newest first.
    pub(super) fn alone(&self, leads: Vec<Value>, left: Left, mut row: Row) -> Parts {
        let left = left.and(&row.left);
        let mut shown = vec![EntityId(row.out["id"].as_str().unwrap_or_default().into())];
        shown.extend(
            leads
                .iter()
                .filter_map(|lead| Some(EntityId(lead["id"].as_str()?.into()))),
        );
        let mut items: Vec<_> = leads.into_iter().map(|lead| ("objects", lead)).collect();
        let trailed = super::trail::take_writes(&mut row.out);
        let what = match (
            items.is_empty(),
            row.out.contains_key("entries"),
            row.out.contains_key("facts"),
        ) {
            (false, _, true) => "decisions and facts",
            (false, _, false) => "decisions",
            (_, true, true) => "entries and facts",
            (_, true, false) => "entries",
            (_, _, false) if trailed.is_some() => "writes",
            _ => "facts",
        };
        items.extend(take_records(&mut row.out));
        let offset = self.args.offset.map_or(0, |offset| offset as usize);
        let mut limit = self.args.limit.map_or(usize::MAX, |limit| limit as usize);
        if let Some((block, writes)) = trailed {
            limit = limit.min(items.len().saturating_sub(offset) + self.part());
            items.extend(writes.into_iter().map(|write| (block, write)));
        }
        let core = Map::from_iter([
            ("archived_excluded".into(), 0.into()),
            ("merged_excluded".into(), 0.into()),
            ("withheld".into(), 0.into()),
        ]);
        let things = [Value::Object(row.out.clone())];
        let mut layers = self.said_once(&left, &things);
        let held = held_notes(self.args.follow.is_some()).into_iter();
        layers.extend(
            held.filter(|note| (note.trigger)(&things))
                .map(|note| note.layer),
        );
        let page = Page {
            total: items.len(),
            items: items
                .iter()
                .skip(offset)
                .map(|(_, item)| PageItem::new(item.clone()))
                .collect(),
            what,
            offset,
            limit,
            not_shown: "not_shown",
            by_id: None,
        };
        let places: Vec<_> = items
            .into_iter()
            .skip(offset)
            .map(|(place, _)| place)
            .collect();
        let (thing, account) = (row.out, left.account);
        let frame = move |frame: &mut Map<String, Value>, kept: &[&Value]| {
            account.write(frame);
            // A page says that what it counts as left out is of the whole thing.
            if (offset > 0 || frame.contains_key("not_shown"))
                && let Some(details) = frame.get_mut("details_left_out")
            {
                details["of"] =
                    "everything this call asks of the thing, not this page alone".into();
            }
            let (mut objects, mut writes, mut thing) = (Vec::new(), Vec::new(), thing.clone());
            for (item, place) in kept.iter().zip(&places) {
                match thing.get_mut(*place) {
                    Some(Value::Array(records)) => records.push((*item).clone()),
                    Some(_) => writes.push((*item).clone()),
                    None => objects.push((*item).clone()),
                }
            }
            // Once every record is here, what is left is older writes, and the history says so.
            let older = (!writes.is_empty())
                .then(|| frame.remove("not_shown"))
                .flatten()
                .map(|rest| {
                    let number = |key: &str| rest[key].as_u64().unwrap_or_default() as usize;
                    super::trail::older(number("count"), number("offset"), "")
                });
            super::trail::put_writes(&mut thing, writes, older);
            objects.push(thing.into());
            frame.insert("count".into(), objects.len().into());
            frame.insert("objects".into(), objects.into());
        };
        layers.push(
            Layer::items("objects", Kind::Core, Tier::High, "recall", page).with_frame(frame),
        );
        Parts {
            core,
            layers,
            notes: self.claims_note().into_iter().collect(),
            shown,
        }
    }

    /// The day a neighbourhood read went by, and how many of these claims its clock cannot place.
    pub(super) fn near_day<'c>(
        &self,
        claims: impl IntoIterator<Item = &'c Fact>,
    ) -> Map<String, Value> {
        let Some(near) = &self.select.near else {
            return Map::new();
        };
        let lost = |claim: &&Fact| claim.status == FactStatus::Active && near.unplaceable(claim);
        Map::from_iter([
            ("near_day".into(), near.day.to_string().into()),
            ("near_within_days".into(), near.within_days.into()),
            ("near_clock".into(), clock_word(near.clock).into()),
            (
                "near_unplaced".into(),
                claims.into_iter().filter(lost).count().into(),
            ),
        ])
    }

    /// **What the things of the answer left out, each said once** with the call that returns
    /// it, and what a reader of their claims should know.
    pub(super) fn said_once(&self, left: &Left, things: &[Value]) -> Vec<Layer> {
        let mut layers = Vec::new();
        let unlicensed: Vec<_> = left.unlicensed.iter().map(|(kind, (things, because))| {
            json!({ "kind": kind.as_token(), "count": things.len(), "because": because })
        }).collect();
        if !unlicensed.is_empty() {
            layers.push(Layer::core("left_out_unlicensed", unlicensed.into()));
        }
        // An answer that found nothing under a type says what the type is.
        let alone = |thing: &Value| thing["connected"].as_array().is_none_or(Vec::is_empty);
        let answers = self
            .select
            .answers_type
            .iter()
            .filter(|_| things.is_empty());
        let fits = self.follow.iter().flat_map(|follow| &follow.fits_type);
        let described: Vec<_> = answers
            .chain(fits.filter(|_| things.iter().all(alone)))
            .map(wire::declared_type_json)
            .collect();
        if !described.is_empty() {
            layers.push(Layer::core("type_keys", described.into()));
        }
        if let Some(keys) = self.keys.filter(|_| names_keys(self.keys)) {
            let identity: Vec<_> = IDENTITY
                .into_iter()
                .filter(|key| !keys.wants(key))
                .collect();
            let held = !ships_held(self.args.held, self.include.facts, true);
            layers.push(Layer::core(
                "narrowed",
                narrowed_note(
                    keys.keys,
                    &identity,
                    &left.keys,
                    left.claims,
                    held,
                    left.values,
                ),
            ));
        }
        if !left.hidden.is_empty() && wants_key(self.keys, "working_on") {
            layers.push(note(
                "working_on_note",
                super::working_on::hidden_note(&left.hidden),
            ));
        }
        if left.values && !names_keys(self.keys) {
            let words = crate::teaching::FIELDS_BACKING_TEACHING;
            let domain = crate::teaching::FIELDS_BACKING_DOMAIN;
            layers.push(
                note("fields_backing_note", words)
                    .taught_once(domain)
                    .outside_the_budget(),
            );
        }
        layers.extend(keys_note(self.args.keys.as_deref().unwrap_or_default()));
        layers
    }

    /// What a reader of claims should know, said to a page that keeps one that stands.
    pub(super) fn claims_note(&self) -> Option<ConditionalNote> {
        fn stands(claim: &Value) -> bool {
            claim["status"] == FactStatus::Active.as_token() && claim["provenance"].is_string()
        }
        let words = crate::teaching::CLAIMS_TEACHING;
        let note = crate::answer::teaching_layer("claims_note", Tier::Medium, "recall", words)
            .taught_once(crate::teaching::CLAIMS_DOMAIN);
        self.args.sid.is_some().then(|| {
            note.when_page(|items| {
                items.iter().any(|item| {
                    stands(item)
                        || item["facts"]
                            .as_array()
                            .is_some_and(|facts| facts.iter().any(stands))
                })
            })
        })
    }
}
