//! **Runs and weeks of usage.** The log of the runs holds them and the memory of things does
//! not, so each is worked out here as a thing that holds values and no claims. A run answers
//! its own bot. A week answers that bot, the bots above it on the chart, and the assistant.

use std::collections::BTreeMap;

use jojobot_domain::actor::Actor;
use jojobot_domain::log::{
    ObjectId,
    claims::{Among, Dropped, LeftOut, Picked},
};
use jojobot_domain::memory::{ChainWalk, REPORTS_TO, is_the_assistant, search::DocScan};
use jojobot_domain::session::{self, mention::rendered_in};
use jojobot_domain::usage as weeks;
use jojobot_query_api::runs_of;
use serde_json::{Map, Value, json};

use super::many::Source;
use super::one::Parts;
use super::show::{Row, Show};
use super::trail::Trail;
use super::*;

impl Jojobot {
    /// The answer to a question about runs or weeks, by the bot that asks it.
    pub(super) fn recall_runs(
        &self,
        show: &Show<'_>,
        more: Vec<Layer>,
        asker: Option<&Caller>,
    ) -> Result<Answer, McpError> {
        match show.runs(asker.map(|asker| &asker.bot)) {
            Ok(mut parts) => {
                parts.layers.extend(more);
                Ok(self.shown(show, parts))
            }
            Err(error) => memory_declined("recall", error),
        }
    }
}

impl Show<'_> {
    fn runs(&self, asker: Option<&EntityId>) -> Result<Parts, MemoryError> {
        let (select, name) = (self.select, self.select.subject.as_ref());
        let of_runs = name.and_then(EntityId::kind).or(select.kind) == Some(EntityKind::SESSION);
        let (kind, noun, whose) = match of_runs {
            true => (
                EntityKind::SESSION,
                "run",
                "A session's chronology is its own bot's",
            ),
            false => (
                EntityKind::USAGE,
                "week",
                "A week of usage is read by its own bot, by the bots above it on the chart, and by \
                 the assistant",
            ),
        };
        let under = select.parent.as_ref().map(|parent| self.now.thing(parent));
        let under = under.transpose()?.map(|parent| parent.row.id);
        let asked_of = |bot: &EntityId| under.as_ref().is_none_or(|under| under == bot);
        let (mut docs, mut others) = match of_runs {
            true => self.runs_of(asker),
            false => self.weeks_for(asker)?,
        };
        // How many of its own the asker would read without the filters.
        let mut own = if of_runs { docs.len() } else { 0 };
        if let Some(name) = name {
            let of_name = |doc: &DocScan| doc.entity.as_ref().is_some_and(|row| &row.id == name);
            if !docs.iter().any(of_name) {
                let there = match of_runs {
                    true => {
                        asker.is_some() && self.now.view().sessions.written(name.slug()).is_ok()
                    }
                    false => others.iter().any(|(_, week)| week.as_ref() == Some(name)),
                };
                let attempted = name.to_string();
                if there {
                    let say = format!("'{name}' is there, and it is not yours to read. {whose}");
                    return Err(jojobot_domain::memory::decline("NotYours", attempted, say).into());
                }
                let readable: Vec<_> = docs.iter().filter_map(|doc| doc.entity.clone()).collect();
                let nearest = guard::screen(name, &[], &readable);
                return Err(MemoryError::UnknownEntity { nearest, attempted });
            }
            docs.retain(of_name);
            (own, others) = (0, Vec::new());
        }
        // The one a call names is asked for by its name, and no filter leaves it out.
        let named = name.is_some();
        docs.retain(|doc| named || doc.owner.as_ref().is_some_and(asked_of));
        let withheld = others.iter().filter(|(bot, _)| asked_of(bot)).count();
        if !named {
            self.now.know_the_question(select, &|| Among {
                count: docs.len(),
                holds: Box::new(|key, scope| {
                    let held = docs.iter().any(|doc| doc.fields.contains_key(key));
                    held && scope == graph::Scope::Thing
                }),
                keys: Box::new(|| {
                    let keys = docs.iter().flat_map(|doc| doc.fields.keys());
                    keys.cloned().collect()
                }),
            })?;
        }
        // A run holds no claim for a clock to read, so it is placed on the day it began.
        let near = |doc: &DocScan| {
            let began = doc.fields.get(session::STARTED_ON);
            let began = began.and_then(|day| day.parse().ok());
            let near = select.near.as_ref();
            near.is_none_or(|near| began.is_some_and(|day| near.holds_day(day)))
        };
        let tree = select.asked_of_things();
        let mut fields = select.fields.iter();
        let nothing = select.roots || fields.any(|field| field.scope == graph::Scope::Record);
        docs.retain(|doc| named || !nothing && near(doc) && tree.holds(&doc.fields));
        // A run owes nothing, is no work to start and waits for no review.
        let (passes, mut dropped) = (self.passes, Dropped::default());
        if passes.owed_on.is_some() && !docs.is_empty() {
            let count = BTreeMap::from([(kind.as_token().to_string(), docs.len())]);
            dropped.owes_nothing.insert(LeftOut::NoSchedule, count);
            docs.clear();
        }
        if passes.ready.is_some() {
            dropped.not_ready = docs.len();
        }
        if passes.ready.is_some() || passes.unreviewed {
            docs.clear();
        }
        let mut picked = Picked::default();
        if let Some(order) = &select.order {
            let (kinds, kind) = (self.now.kind_set(), select.kind.map(|kind| kind.as_token()));
            let declared = self.now.declared();
            let ordered = order.sort(&mut docs, |doc| Some(&doc.fields), &kinds, declared, kind);
            picked.ordered = Some(ordered);
        }
        let things = docs.iter().map(|doc| ObjectId(doc.doc_id.clone()));
        picked.things = things.collect();
        let withheld_as = match asker {
            Some(_) => format!("{withheld} owned by another identity"),
            None => format!("{withheld} {noun}s, because no sid was passed"),
        };
        let own_as = format!("{own} of your own runs, which the filters do not match");
        let also_left_out = [(withheld, withheld_as), (own, own_as)];
        let also_left_out = also_left_out.into_iter().filter(|(count, _)| *count > 0);
        let mut parts = self.many(
            &picked,
            &Source {
                row: &|at| {
                    let row = &docs[at].entity.as_ref().expect("a projected row").id;
                    (row.clone(), Ok(self.run_row(&docs[at])))
                },
                withheld,
                also_left_out: also_left_out.map(|(_, said)| said).collect(),
            },
        )?;
        // A reader with no identity owns nothing, and the count is all it is told.
        parts.say(json!({
            "own_runs_excluded": (docs.is_empty() && own > 0).then_some(own),
            "withheld_note": asker.is_none().then(|| no_sid_note(noun)),
        }));
        parts.say(self.said_of(&dropped));
        parts.say(self.values_in_use(&|key| {
            let held = docs.iter().filter_map(|doc| doc.fields.get(key));
            held.cloned().collect()
        }));
        // What the session holds is counted by the memory of things, and these are not in it.
        parts.shown.clear();
        Ok(parts)
    }

    /// The runs of the bot that asks, newest first, and the bot of every other run. What a run
    /// was served by day and called by verb rides on the read of that one run.
    fn runs_of(&self, asker: Option<&EntityId>) -> Owned {
        let view = self.now.view();
        let own = asker.and_then(|asker| view.claims.resolve(asker.as_str()));
        let others = view
            .sessions
            .all()
            .into_iter()
            .filter(|run| Some(&run.bot) != own);
        let others = others
            .map(|run| (view.claims.called(&run.bot), None))
            .collect();
        let Some(asker) = asker else {
            return (Vec::new(), others);
        };
        let named = self.select.subject.as_ref().map(EntityId::slug);
        // A bot is never refused its own runs.
        let own = runs_of(self.now, &Actor::Bot(asker.clone()), asker).unwrap_or_default();
        let doc = |run: jojobot_query_api::Listed<'_>| {
            let mut doc = session::projected(&run, &run.focus, run.state, asker);
            let began = run
                .started_on
                .unwrap_or_else(|| self.frame.day(run.started_at));
            let fields = &mut doc.fields;
            fields.insert(session::STARTED_ON.into(), began.to_string());
            if named == Some(run.card.0.as_str()) {
                let days = run.served_on.iter().filter(|(_, chars)| **chars > 0);
                let days = days.map(|(day, chars)| (*day, *chars));
                fields.extend(session::served_on_keys(days));
                fields.extend(weeks::call_fields(&weeks::run_verbs(&run)));
            }
            doc
        };
        (own.into_iter().map(doc).collect(), others)
    }

    /// The weeks the asker may read, and the bot and the handle of every other week.
    fn weeks_for(&self, asker: Option<&EntityId>) -> Result<Owned, MemoryError> {
        let view = self.now.view();
        let handle = |bot: &ObjectId| view.claims.called(bot);
        let mut readable = BTreeMap::new();
        let (mut docs, mut others) = (Vec::new(), Vec::new());
        for week in weeks::weeks(view.sessions, &handle, &|at| self.frame.day(at), self.today) {
            let doc = week.projected();
            let owner = doc.owner.clone().expect("a week has a bot");
            let may = match readable.get(&owner) {
                Some(may) => *may,
                None => {
                    let may = self.reads_the_weeks_of(asker, &owner)?;
                    *readable.entry(owner.clone()).or_insert(may)
                }
            };
            match may {
                true => docs.push(doc),
                false => others.push((owner, doc.entity.map(|row| row.id))),
            }
        }
        docs.sort_by(|a, b| a.doc_id.cmp(&b.doc_id));
        Ok((docs, others))
    }

    fn reads_the_weeks_of(
        &self,
        asker: Option<&EntityId>,
        owner: &EntityId,
    ) -> Result<bool, MemoryError> {
        let Some(asker) = asker else { return Ok(false) };
        if asker == owner || is_the_assistant(asker) {
            return Ok(true);
        }
        let mut chart = ChainWalk::from(owner);
        while let Some(at) = chart.at().cloned() {
            // A bot no record answers to is below nobody.
            let Some(bot) = self.now.found(&at)? else {
                return Ok(false);
            };
            chart.step(bot.fields()?.get(REPORTS_TO).map(String::as_str));
        }
        Ok(chart.above().contains(asker))
    }

    /// A run or a week as the answer carries it.
    fn run_row(&self, doc: &DocScan) -> Row {
        let thing = doc.entity.as_ref().expect("a projected row");
        let mut row = Row::of(thing);
        self.holds(&doc.fields, &mut row);
        self.answers(&doc.fields, &mut row);
        let wrote = doc.fields.get("beats").is_some_and(|beats| beats != "0");
        if thing.kind == EntityKind::SESSION {
            match self.args.prose {
                Some(true) => row.put("prose", self.chronology(&thing.id)),
                _ => row.left.account.prose += usize::from(wrote),
            }
            row.trail = self.run_trail(&thing.id);
        } else if let Some(graph::Trace::Key(key)) = self.trace {
            let note = "a usage record is computed when it is read and nobody writes it, so it has \
                        no write history";
            let head = json!({ "key": key, "note": note });
            row.trail = Some(Trail::new("history", "writes", head, Vec::new()));
        }
        if self.include.facts {
            row.put("facts", Vec::<Value>::new());
        }
        if ships_held(self.args.held, self.include.facts, names_keys(self.keys)) {
            row.put("held", held_json(&[], self.day));
        }
        match self.args.backing {
            Some(true) => row.put("fields_backing", Map::new()),
            _ => row.left.values = true,
        }
        row.put("connected", Vec::<Value>::new());
        self.narrowed(&mut row);
        row
    }

    /// What a run did, beat by beat, oldest first.
    fn chronology(&self, run: &EntityId) -> String {
        let view = self.now.view();
        let run = view.sessions.run(run.slug()).expect("the run was selected");
        let said = run
            .entries
            .iter()
            .map(|entry| rendered_in(view.claims, &entry.text));
        said.collect::<Vec<_>>().join("\n\n")
    }
}

/// What a reader may read, and whose the rest is, each with its handle when it is a week.
type Owned = (Vec<DocScan>, Vec<(EntityId, Option<EntityId>)>);
