//! **What a question asks**: which things, how much of each, and what is asked of them that
//! needs more than their values.

use jojobot_domain::log::claims::{Moment, Passes};
use jojobot_domain::memory::types::DeclaredType;
use jojobot_domain::memory::{EntityId, EntityKind, MemoryError, graph};

/// A question ready to be asked of one moment.
#[derive(Default)]
pub struct Question {
    pub query: graph::GraphQuery,
    pub passes: Passes,
    /// The day lateness is counted from, when it is not the day the question is asked about.
    pub late_from: Option<jiff::civil::Date>,
}

impl Question {
    /// **Whether the question can be asked of this moment.** Every reader asks this first: a
    /// comparison no declaration licenses is refused, and never answered with none.
    pub fn sound(&self, now: &Moment) -> Result<(), MemoryError> {
        self.query.validate()?;
        graph::check_declared(&now.kind_set(), &self.query, now.declared())
    }

    /// **The question a stored view asks**, on the day of the run. A view that names no kind and
    /// asks what is ready asks it of work. A view that narrows nothing is refused.
    pub fn of_view(
        view: &EntityId,
        asked: &graph::Asked,
        kind: Option<EntityKind>,
        answers_type: Option<DeclaredType>,
        parent: Option<EntityId>,
        today: jiff::civil::Date,
    ) -> Result<Question, MemoryError> {
        let named = parse_date(asked.as_of.as_deref()).map_err(MemoryError::InvalidQuery);
        let passes = Passes {
            owed_on: asked
                .overdue
                .then_some(named)
                .transpose()?
                .map(|day| day.unwrap_or(today)),
            ready: asked.ready,
            unreviewed: asked.unreviewed,
        };
        let select = graph::Selection {
            kind: kind.or_else(|| asked.ready.is_some().then_some(EntityKind::WORK)),
            answers_type,
            parent,
            fields: asked.filters(today)?,
            order: asked.ordering()?,
            owed: asked.overdue,
            ready: asked.ready.is_some(),
            unreviewed: asked.unreviewed,
            ..graph::Selection::default()
        };
        if select.narrows_nothing() {
            return Err(MemoryError::ViewNarrowsNothing {
                view: view.to_string(),
            });
        }
        let query = graph::GraphQuery {
            select,
            ..graph::GraphQuery::default()
        };
        Ok(Question {
            query,
            passes,
            late_from: asked.overdue.then_some(today),
        })
    }
}

/// A day as a caller writes it. A blank is no day, and one that is no day is refused.
pub fn parse_date(raw: Option<&str>) -> Result<Option<jiff::civil::Date>, String> {
    let Some(named) = raw.map(str::trim).filter(|day| !day.is_empty()) else {
        return Ok(None);
    };
    named
        .parse()
        .map(Some)
        .map_err(|error| format!("date must be YYYY-MM-DD, got '{named}': {error}"))
}
