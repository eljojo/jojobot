//! The read-only boundary shared by the verbs and their other renderers.

mod list_ticks;
mod mail;
mod question;
mod recalled;
mod runs;
mod search;
mod view;
mod working_on;

#[cfg(doctest)]
#[path = "boundary.rs"]
mod read_path_boundary;

pub use jojobot_domain::log::claims::{LeftOut, Moment, Thing};
pub use jojobot_domain::memory::graph::{GraphQuery, Include, Selection};
pub use jojobot_domain::memory::{EntityId, FieldAges, FieldBacking, MemoryError};
pub use list_ticks::TickRead;
pub use mail::{
    MailHandle, MailRail, OperatorIs, OperatorMail, OperatorMailCommands, RailMessages, Refused,
};
pub mod left_out;
pub mod words;
pub use question::{Question, parse_date};
pub use recalled::RecalledView;
pub use runs::{Runs, RunsFailed, may_read_runs, runs_of};
pub use search::{SearchQuestion, Searched};
pub use view::{Board, ViewAnswer, ViewOutcome, narrows_nothing_words, run_view};
pub use working_on::{Declaration, declarations};

use std::sync::Arc;

use jojobot_domain::actor::Actor;

/// The implementation is supplied by the composition root. It gives what can be read, and no
/// way to write or to reach what it reads from.
#[async_trait::async_trait]
pub trait Answerer: Send + Sync {
    /// **The memory as it stands now**, which a page reads every part of itself from. The things
    /// in it are nobody's own; whose runs may be read is [`runs_of`]'s question (rule 444).
    fn moment(&self) -> Result<Moment, MemoryError>;

    /// **A search by words, answered for the one asking**: the search verb's own
    /// prepared query, so a bot and a page ask the index one way.
    async fn search(
        &self,
        asker: &Actor,
        question: SearchQuestion,
    ) -> Result<Searched, MemoryError>;
}

#[derive(Clone)]
pub struct QueryHandle(Arc<dyn Answerer>);

impl From<Arc<dyn Answerer>> for QueryHandle {
    fn from(answerer: Arc<dyn Answerer>) -> Self {
        Self(answerer)
    }
}

impl QueryHandle {
    /// See [`Answerer::moment`].
    pub fn moment(&self) -> Result<Moment, MemoryError> {
        self.0.moment()
    }

    pub async fn search(
        &self,
        asker: &Actor,
        question: SearchQuestion,
    ) -> Result<Searched, MemoryError> {
        self.0.search(asker, question).await
    }
}
