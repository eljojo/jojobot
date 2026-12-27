//! **A view, run over one moment**, as its page and the pages built from views show it. The verb
//! fills a call from the view and asks the same moment, so the two pick the same things.

use std::collections::{BTreeMap, BTreeSet};

use jojobot_domain::clock::Clock;
use jojobot_domain::log::ObjectId;
use jojobot_domain::log::claims::{Dropped, Moment, Picked};
use jojobot_domain::memory::types::DeclaredType;
use jojobot_domain::memory::{EntityId, MemoryError, completion, graph, kinds, readiness};
use jojobot_domain::memory::{EntityKind, view_inputs};

use crate::Question;

/// What a view came to, and what its page needs around the answer.
pub struct ViewAnswer {
    /// The inputs the view takes.
    pub inputs: Vec<view_inputs::InputDecl>,
    /// The keys the view shows.
    pub shown: Vec<String>,
    pub ready: Option<readiness::Ask>,
    pub outcome: ViewOutcome,
}

pub enum ViewOutcome {
    Answered(Picked, Dropped),
    /// A required input was not sent, so nothing was asked.
    NeedsInputs,
    /// The question cannot run, and why.
    Refused(String),
    Unreadable(MemoryError),
}

/// Runs the view with the inputs a page sent. A key the view does not take is no input.
pub fn run_view(
    now: &Moment,
    view: &EntityId,
    sent: &BTreeMap<String, String>,
    clock: &Clock,
) -> Result<ViewAnswer, MemoryError> {
    let record = now.thing(view)?;
    let asked = graph::asked_by_view(&record.fields()?, &record.claims()?);
    let today = clock.today_in(&now.frame());
    let inputs = view_inputs::parse(asked.inputs.as_deref().unwrap_or("")).unwrap_or_default();
    let mut given = sent.clone();
    given.retain(|name, value| {
        inputs.iter().any(|input| input.name == *name) && !value.trim().is_empty()
    });
    let bound = view_inputs::bind(view.as_str(), &inputs, &given, now, today);
    let mut answer = ViewAnswer {
        inputs,
        shown: asked.keys.clone().unwrap_or_default(),
        ready: asked.ready,
        outcome: ViewOutcome::NeedsInputs,
    };
    if given.is_empty() && bound.is_err() {
        return Ok(answer);
    }
    answer.outcome = match picked_by(now, view, asked, &given, today) {
        Ok((picked, dropped)) => ViewOutcome::Answered(picked, dropped),
        Err(MemoryError::InvalidQuery(words)) => ViewOutcome::Refused(words),
        Err(MemoryError::ViewNarrowsNothing { view }) => {
            ViewOutcome::Refused(narrows_nothing_words(&view))
        }
        Err(refused @ MemoryError::UnknownEntity { .. }) => {
            ViewOutcome::Refused(refused.to_string())
        }
        Err(error) => ViewOutcome::Unreadable(error),
    };
    Ok(answer)
}

fn picked_by(
    now: &Moment,
    view: &EntityId,
    asked: graph::Asked,
    given: &BTreeMap<String, String>,
    today: jiff::civil::Date,
) -> Result<(Picked, Dropped), MemoryError> {
    let refused = |words: String| MemoryError::InvalidQuery(words);
    let (asked, parent) = asked
        .filled(view.as_str(), given, now, today)
        .map_err(|error| refused(error.words))?;
    let kinds = now.kind_set();
    let kind = asked
        .selects
        .as_deref()
        .map(|token| kinds.resolve(token.trim()))
        .transpose();
    let kind = kind.map_err(|why| refused(why.to_string()))?;
    if asked.ready.is_some() && kind.is_some_and(|kind| kind != EntityKind::WORK) {
        return Err(refused(
            "it asks what is ready, which only work answers.".into(),
        ));
    }
    let named = |name: &String| {
        let declared = DeclaredType::named(now.declared(), name).cloned();
        declared.ok_or_else(|| refused(format!("no declared type is called '{name}'")))
    };
    let answers_type = asked.answers_type.as_ref().map(named).transpose()?;
    let question = Question::of_view(view, &asked, kind, answers_type, parent, today)?;
    question.query.validate()?;
    graph::check_declared(&kinds, &question.query, now.declared())?;
    let mut picked = now.pick(&question.query.select)?;
    let dropped = now.pass(&mut picked, &question.passes, None)?;
    Ok((picked, dropped))
}

/// **What a view that narrows nothing is told**: the view, every key that would narrow it, and
/// what else narrows the call. A key written `$name` narrows only when its input is sent.
pub fn narrows_nothing_words(view: &str) -> String {
    let refused = MemoryError::ViewNarrowsNothing {
        view: view.to_string(),
    };
    format!(
        "Nothing was read: {refused}. A view narrows by one of these keys: {}. A key \
         written `$name` narrows only when its input is sent. Or ask with a subject, \
         kind, parent, answers_type or fields of your own beside the view, which win \
         over it.",
        graph::Narrowing::view_keys().join(", ")
    )
}

/// **What a board of these things is laid out by**: the status words it uses, those the operator
/// set first, and which of the things are finished.
#[derive(serde::Serialize)]
pub struct Board {
    pub status_words: Vec<String>,
    pub done: usize,
    #[serde(skip)]
    pub finished: BTreeSet<ObjectId>,
}

impl Board {
    pub fn of(
        now: &Moment,
        project: Option<&EntityId>,
        things: &[ObjectId],
    ) -> Result<Board, MemoryError> {
        let instance = now.instance()?;
        let project = project
            .map(|project| now.thing(project)?.fields())
            .transpose()?;
        let mut status_words = kinds::accepted_words(instance, project.as_ref());
        let mut finished = BTreeSet::new();
        for object in things {
            let thing = now.one_of(object)?;
            let holds = thing.fields()?;
            let word = holds.get(kinds::STATUS).cloned().unwrap_or_default();
            if !status_words.contains(&word) {
                status_words.push(word);
            }
            if completion::is_met(thing.row.kind.as_token(), &holds, instance) {
                finished.insert(object.clone());
            }
        }
        Ok(Board {
            status_words,
            done: finished.len(),
            finished,
        })
    }
}
