//! **Runs and weeks of usage.** The log of the runs holds them and the memory of things does
//! not, so each is worked out here as a thing that holds values and no claims. A run answers
//! its own bot. A week answers that bot, the bots above it on the chart, and the assistant.

use std::collections::BTreeMap;

use jojobot_domain::actor::Actor;
use jojobot_domain::log::sessions::{self as runs, Summary};
use jojobot_domain::log::{
    ObjectId, SessionCardId,
    claims::{Among, Dropped, LeftOut, Picked},
};
use jojobot_domain::memory::{ChainWalk, REPORTS_TO, is_the_assistant, search::DocScan};
use jojobot_domain::session::{self, SessionError, SessionId, mention};
use jojobot_domain::usage::{self as weeks, RunUsage, ServedDay};
use jojobot_query_api::{RunsFailed, runs_of};
use serde_json::{Map, Value, json};

use super::many::Source;
use super::one::Parts;
use super::show::{Left, Row, Show};
use super::*;

/// Why a question about runs or weeks has no answer.
enum Unread {
    /// The runs could not be read, for the run the call named when it named one.
    Runs(SessionError),
    Things(MemoryError),
}

impl From<MemoryError> for Unread {
    fn from(error: MemoryError) -> Self {
        Unread::Things(error)
    }
}

impl From<SessionError> for Unread {
    fn from(error: SessionError) -> Self {
        Unread::Runs(error)
    }
}

impl Jojobot {
    /// The answer to a question about runs or weeks, by the bot that asks it.
    pub(super) fn recall_runs(
        &self,
        show: &Show<'_>,
        more: Vec<Layer>,
        asker: Option<&Caller>,
    ) -> Result<Answer, McpError> {
        let sid = asker.map_or("", |asker| asker.sid.as_str());
        match (
            show.runs(asker.map(|asker| &asker.bot)),
            &show.select.subject,
        ) {
            (Ok(mut parts), _) => {
                parts.layers.extend(more);
                Ok(self.answered(show, parts))
            }
            (Err(Unread::Things(error)), _) => memory_declined("recall", error),
            (Err(Unread::Runs(error)), Some(run)) => {
                session_declined_for(error, &SessionId(run.slug().into()), sid)
            }
            (Err(Unread::Runs(error)), None) => session_declined(error, sid),
        }
    }
}

impl Show<'_> {
    fn runs(&self, asker: Option<&EntityId>) -> Result<Parts, Unread> {
        let (select, name) = (self.select, self.select.subject.as_ref());
        let of_runs = name.and_then(EntityId::kind).or(select.kind) == Some(EntityKind::SESSION);
        let noun = if of_runs { "run" } else { "week" };
        let under = select
            .parent
            .as_ref()
            .map(|parent| self.now.thing(parent))
            .transpose()?;
        let under = under.map(|parent| parent.row.id);
        let asked_of = |bot: &EntityId| under.as_ref().is_none_or(|under| under == bot);
        let (mut docs, mut others) = match of_runs {
            true => self.runs_of(asker)?,
            false => self.weeks_for(asker)?,
        };
        // How many of its own the asker would read without the filters.
        let mut own = if of_runs { docs.len() } else { 0 };
        if let Some(name) = name {
            let of_name = |doc: &DocScan| doc.entity.as_ref().is_some_and(|row| &row.id == name);
            if !docs.iter().any(of_name) {
                let view = self.now.view();
                let there = match of_runs {
                    true => {
                        asker.is_some()
                            && runs::summary_named(view.sessions, name.slug())?.is_some()
                    }
                    false => others.iter().any(|(_, week)| week.as_ref() == Some(name)),
                };
                let readable: Vec<_> = docs.iter().filter_map(|doc| doc.entity.clone()).collect();
                let attempted = name.to_string();
                return Err(Unread::Things(match there {
                    true => MemoryError::NotYours { attempted },
                    false => MemoryError::UnknownEntity {
                        nearest: guard::screen(name, &[], &readable),
                        attempted,
                    },
                }));
            }
            docs.retain(of_name);
            (own, others) = (0, Vec::new());
        }
        // The one a call names is asked for by its name, and no filter leaves it out.
        let named = name.is_some();
        docs.retain(|doc| named || doc.owner.as_ref().is_some_and(asked_of));
        let withheld = others.iter().filter(|(bot, _)| asked_of(bot)).count();
        let mut tests: Vec<_> = select
            .fields
            .iter()
            .map(|field| field.as_filter())
            .collect();
        if let Some(declared) = &select.answers_type {
            tests.push(filter::Filter::Any(
                declared
                    .fields
                    .iter()
                    .map(|field| filter::Filter::exists(&field.key))
                    .collect(),
            ));
        }
        let tree = filter::Filter::All(tests);
        if !named {
            self.now.know_the_question(select, &|| Among {
                count: docs.len(),
                holds: Box::new(|key, scope| {
                    scope == graph::Scope::Thing
                        && docs.iter().any(|doc| doc.fields.contains_key(key))
                }),
                keys: Box::new(|| {
                    docs.iter()
                        .flat_map(|doc| doc.fields.keys().cloned())
                        .collect()
                }),
            })?;
        }
        // A run holds no claim for a clock to read, so it is placed on the day it began.
        let near = |doc: &DocScan| {
            select.near.is_none_or(|near| {
                let began = doc
                    .fields
                    .get(session::STARTED_ON)
                    .and_then(|day| day.parse().ok());
                began.is_some_and(|day| near.holds_day(day))
            })
        };
        let of_records = select
            .fields
            .iter()
            .any(|field| field.scope == graph::Scope::Record);
        docs.retain(|doc| {
            named || !of_records && !select.roots && near(doc) && tree.holds(&doc.fields)
        });
        // A run owes nothing, is no work to start and waits for no review.
        let (passes, mut dropped) = (self.passes, Dropped::default());
        if passes.owed_on.is_some() && !docs.is_empty() {
            let kind = if of_runs {
                EntityKind::SESSION
            } else {
                EntityKind::USAGE
            };
            let count = BTreeMap::from([(kind.as_token().to_string(), docs.len())]);
            dropped.owes_nothing.insert(LeftOut::NoSchedule, count);
            docs.clear();
        }
        if passes.ready.is_some() {
            dropped.not_ready = docs.len();
            docs.clear();
        }
        if passes.unreviewed {
            docs.clear();
        }
        let mut picked = Picked::default();
        if let Some(order) = &select.order {
            let (kinds, kind) = (self.now.kind_set(), select.kind.map(|kind| kind.as_token()));
            let declared = self.now.declared();
            picked.ordered =
                Some(order.sort(&mut docs, |doc| Some(&doc.fields), &kinds, declared, kind));
        }
        picked.things = docs
            .iter()
            .map(|doc| ObjectId(doc.doc_id.clone()))
            .collect();
        let mut also_left_out = Vec::new();
        if withheld > 0 {
            also_left_out.push(match asker {
                Some(_) => format!("{withheld} owned by another identity"),
                None => format!("{withheld} {noun}s, because no sid was passed"),
            });
        }
        if own > 0 {
            also_left_out.push(format!(
                "{own} of your own runs, which the filters do not match"
            ));
        }
        let mut parts = self.many(
            &picked,
            &Default::default(),
            &Source {
                row: &|at| {
                    let row = &docs[at].entity.as_ref().expect("a projected row").id;
                    (
                        row.clone(),
                        self.run_row(&docs[at]).map_err(|error| match error {
                            Unread::Things(error) => error,
                            Unread::Runs(error) => MemoryError::Store(error.to_string()),
                        }),
                    )
                },
                also_left_out,
            },
        )?;
        if docs.is_empty() && own > 0 {
            parts
                .layers
                .push(Layer::core("own_runs_excluded", own.into()));
        }
        parts.core.insert("withheld".into(), withheld.into());
        parts.core.extend(self.said_of(&dropped));
        parts.core.extend(self.values_in_use(&|key| {
            docs.iter()
                .filter_map(|doc| doc.fields.get(key).cloned())
                .collect()
        }));
        parts.layers.extend(self.said_to_nobody(asker, noun));
        // What the session holds is counted by the memory of things, and these are not in it.
        parts.shown.clear();
        Ok(parts)
    }

    /// A reader with no identity owns nothing, and the count is all it is told.
    fn said_to_nobody(&self, asker: Option<&EntityId>, noun: &str) -> Option<Layer> {
        asker
            .is_none()
            .then(|| note("withheld_note", no_sid_note(noun)))
    }

    /// The runs of the bot that asks, newest first, and the bot of every other run. What a run
    /// was served by day and called by verb rides on the read of that one run.
    fn runs_of(&self, asker: Option<&EntityId>) -> Result<Owned, Unread> {
        let view = self.now.view();
        let own = asker.and_then(|asker| view.claims.resolve(asker.as_str()));
        let others = runs::run_counts(view.sessions)
            .into_iter()
            .filter(|(bot, _)| Some(bot) != own);
        let others = others
            .flat_map(|(bot, count)| {
                std::iter::repeat_n((runs::handle_of(view.claims, &bot), None), count)
            })
            .collect();
        let Some(asker) = asker else {
            return Ok((Vec::new(), others));
        };
        let named = self.select.subject.as_ref().map(EntityId::slug);
        let mut docs = Vec::new();
        let read = match runs_of(self.now, &Actor::Bot(asker.clone()), asker, 0) {
            Err(RunsFailed::Unreadable(error)) => return Err(error.into()),
            // A bot is never refused its own runs.
            read => read.unwrap_or_default(),
        };
        for run in read.summaries {
            let mut doc = session::projected_summary(&run, asker);
            let began = run
                .started_on
                .unwrap_or_else(|| self.frame.day(run.started_at));
            doc.fields
                .insert(session::STARTED_ON.into(), began.to_string());
            if named == Some(run.id.0.as_str()) {
                doc.fields.extend(self.cost_of(&run)?);
            }
            docs.push(doc);
        }
        Ok((docs, others))
    }

    /// What one run was served on each day, and what it called.
    fn cost_of(&self, run: &Summary) -> Result<Vec<(String, String)>, SessionError> {
        let view = self.now.view();
        let days = runs::served_days(view.sessions)
            .into_iter()
            .filter(|day| day.run == run.run);
        let mut fields = session::served_on_keys(days.map(|day| (day.day, day.chars)));
        let calls = runs::run_calls(view.sessions, &run.run)?;
        fields.extend(weeks::call_fields(&weeks::run_verbs(&calls, &run.run)));
        Ok(fields)
    }

    /// The weeks the asker may read, and the bot and the handle of every other week.
    fn weeks_for(&self, asker: Option<&EntityId>) -> Result<Owned, Unread> {
        let view = self.now.view();
        let handle = |bot: &ObjectId| runs::handle_of(view.claims, bot);
        let totals: Vec<_> = runs::run_totals(view.sessions)?
            .into_iter()
            .map(|run| RunUsage {
                bot: handle(&run.bot),
                began: run
                    .started_on
                    .unwrap_or_else(|| self.frame.day(run.started_at)),
                served_chars: run.served_chars,
                resets: run.resets,
                dated_from: run.dated_from,
            })
            .collect();
        let calls = usage::call_counts_of(view.claims, runs::call_counts(view.sessions)?);
        let served: Vec<_> = runs::served_days(view.sessions)
            .into_iter()
            .map(|day| ServedDay {
                run: SessionId(day.card.0),
                bot: handle(&day.bot),
                day: day.day,
                chars: day.chars,
            })
            .collect();
        let mut readable = BTreeMap::new();
        let (mut docs, mut others) = (Vec::new(), Vec::new());
        for week in weeks::weeks(
            &totals,
            &calls,
            &served,
            &|at| self.frame.day(at),
            self.today,
        ) {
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
    fn run_row(&self, doc: &DocScan) -> Result<Row, Unread> {
        let thing = doc.entity.as_ref().expect("a projected row");
        let Value::Object(out) = entity_json(thing) else {
            unreachable!("a thing is an object")
        };
        let mut row = Row {
            out,
            left: Left::default(),
        };
        self.holds(&doc.fields, &mut row);
        self.answers(&doc.fields, &mut row);
        let wrote = doc.fields.get("beats").is_some_and(|beats| beats != "0");
        if thing.kind == EntityKind::SESSION {
            match self.args.prose {
                Some(true) => row.put("prose", self.chronology(thing)?),
                _ => row.left.account.prose += usize::from(wrote),
            }
            self.run_trail(&thing.id, &mut row)?;
        } else if let Some(graph::Trace::Key(key)) = self.trace {
            row.put("history", json!({
                "key": key, "count": 0, "shown": 0, "writes": [],
                "note": "a usage record is computed when it is read and nobody writes it, so it \
                         has no write history",
            }));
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
        Ok(row)
    }

    /// What a run did, beat by beat, oldest first.
    fn chronology(&self, run: &Entity) -> Result<String, SessionError> {
        let view = self.now.view();
        let mut held = runs::session_by_card(view.sessions, &SessionCardId(run.id.slug().into()))?;
        mention::rendered_run(view.claims, &mut held);
        let owner = run.parent.as_ref().expect("a run has a bot");
        Ok(session::projected(&held, owner).prose)
    }
}

/// What a reader may read, and whose the rest is, each with its handle when it is a week.
type Owned = (Vec<DocScan>, Vec<(EntityId, Option<EntityId>)>);
