//! **A view, run over one moment**, as its page and the pages built from views show it. The verb
//! fills a call from the view and asks the same moment, so the two pick the same things.

use std::collections::{BTreeMap, BTreeSet};

use jojobot_domain::clock::Clock;
use jojobot_domain::log::ObjectId;
use jojobot_domain::log::claims::{Dropped, Moment, Picked, Thing};
use jojobot_domain::memory::graph::{Asked, GraphQuery};
use jojobot_domain::memory::view_inputs::{self, InputDecl};
use jojobot_domain::memory::{EntityId, EntityKind, MemoryError, completion, kinds};

/// The inputs a view takes, and what it came to.
pub struct ViewAnswer {
    pub inputs: Vec<InputDecl>,
    pub outcome: ViewOutcome,
}

pub enum ViewOutcome {
    /// The question it asked, and what that kept and dropped.
    Answered(Box<GraphQuery>, Picked, Dropped),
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
    let view = now.thing(view)?;
    let fields = view.fields()?;
    let inputs = fields.get(view_inputs::KEY).map_or("", String::as_str);
    let inputs = view_inputs::parse(inputs).unwrap_or_default();
    let mut given = sent.clone();
    given.retain(|name, value| {
        inputs.iter().any(|input| input.name == *name) && !value.trim().is_empty()
    });
    let outcome = if given.is_empty() && inputs.iter().any(InputDecl::is_required) {
        ViewOutcome::NeedsInputs
    } else {
        match asked_by(now, &view, &given, clock.today_in(&now.frame())) {
            Ok((query, picked, dropped)) => ViewOutcome::Answered(Box::new(query), picked, dropped),
            Err(MemoryError::InvalidQuery(words)) => ViewOutcome::Refused(words),
            Err(refused @ (MemoryError::UnknownEntity { .. } | MemoryError::Declined(_))) => {
                ViewOutcome::Refused(refused.to_string())
            }
            Err(error) => ViewOutcome::Unreadable(error),
        }
    };
    Ok(ViewAnswer { inputs, outcome })
}

fn asked_by(
    now: &Moment,
    view: &Thing<'_>,
    given: &BTreeMap<String, String>,
    today: jiff::civil::Date,
) -> Result<(GraphQuery, Picked, Dropped), MemoryError> {
    // A page shows what a view selects and never walks from it, so a walk that cannot be asked
    // stops no page.
    let asked = Asked {
        follow: None,
        ..Asked::of_view(view, given, today)?
    };
    let query = asked.question()?;
    let of_work = query
        .select
        .kind
        .is_none_or(|kind| kind == EntityKind::WORK);
    if query.passes.ready.is_some() && !of_work {
        let words = "it asks what is ready, which only work answers.";
        return Err(MemoryError::InvalidQuery(words.into()));
    }
    query.sound(now)?;
    let mut picked = now.pick(&query.select)?;
    let dropped = now.pass(&mut picked, &query.passes, None)?;
    Ok((query, picked, dropped))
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
