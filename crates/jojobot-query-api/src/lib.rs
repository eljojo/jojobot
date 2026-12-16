//! The read-only boundary shared by the verbs and their other renderers.

mod answer;
mod list_ticks;
mod mail;
mod question;
mod recalled;
mod runs;
mod search;
mod working_on;

#[cfg(doctest)]
#[path = "boundary.rs"]
mod read_path_boundary;

pub use answer::{
    Answered, Backing, Board, DueMark, Failed, LeftOut, Narrowed, OwedPass, ReadyPass, TickCell,
    Verdict, ViewAnswer, ViewOutcome,
};
pub use jojobot_domain::memory::graph::{GraphQuery, Include, Object, Selected, Selection};
pub use jojobot_domain::memory::{EntityId, FieldAges, FieldBacking, MemoryError};
pub use list_ticks::TickRead;
pub use mail::{
    MailHandle, MailRail, OperatorIs, OperatorMail, OperatorMailCommands, RailMessages, Refused,
};
pub mod left_out;
pub mod words;
pub use question::{Asks, Question, Readiness, ViewRequest, parse_date};
pub use recalled::{RecalledObject, RecalledView};
pub use runs::{Runs, RunsAsk, RunsFailed, may_read_runs};
pub use search::{SearchQuestion, Searched};
pub use working_on::{BotWrites, Declaration, declarations_from};

use std::collections::HashMap;
use std::sync::Arc;

use jojobot_domain::actor::Actor;

/// The implementation is supplied by the composition root. It exposes the
/// question, and no way to retrieve the implementation or its dependencies.
#[async_trait::async_trait]
pub trait Answerer: Send + Sync {
    /// **A question, answered for the one asking** (rule 444). The asker comes
    /// beside every question and is never defaulted, so a read with no asker
    /// cannot exist.
    async fn ask(&self, asker: &Actor, question: Question) -> Result<Answered, Failed>;

    /// **A search by words, answered for the one asking**: the search verb's own
    /// prepared query, so a bot and a page ask the index one way.
    async fn search(
        &self,
        asker: &Actor,
        question: SearchQuestion,
    ) -> Result<Searched, MemoryError>;

    /// **Every entity the store holds, archived and folded ones included**, and
    /// the records of none of them. A page resolves a handle to its entity
    /// whatever became of it, so this list is total and costs one pass over the
    /// index: a recall reads each thing's records, so it costs a pass over all of
    /// them and omits the archived and folded. This read is the index read, kept
    /// for that reason, and a bot's question may use it too.
    async fn entity_index(
        &self,
        asker: &Actor,
    ) -> Result<Vec<jojobot_domain::memory::Entity>, MemoryError>;

    /// **The newest write and the child counts of each thing named**, what a
    /// listing shows beside each row, read without the documents of the things.
    /// The answer holds the same values a counted question gives for the same
    /// things. A thing the store cannot serve has no newest write, and a thing
    /// with nothing under it has no counts.
    async fn counted(
        &self,
        asker: &Actor,
        things: &[EntityId],
    ) -> Result<HashMap<EntityId, Counts>, MemoryError>;

    /// **Where each thing named sits in the tree**, root first and the thing
    /// last, each under the handle it wears now. A handle nothing answers to is
    /// not in the answer.
    async fn ancestries(
        &self,
        asker: &Actor,
        things: &[EntityId],
    ) -> Result<HashMap<EntityId, Vec<EntityId>>, MemoryError>;
}

/// **What a listing counts for one thing**: the newest write of any kind on it,
/// and how much sits under it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Counts {
    pub written: Option<jiff::Timestamp>,
    pub children: Option<jojobot_domain::memory::graph::ChildCounts>,
}

#[derive(Clone)]
pub struct QueryHandle(Arc<dyn Answerer>);

impl From<Arc<dyn Answerer>> for QueryHandle {
    fn from(answerer: Arc<dyn Answerer>) -> Self {
        Self(answerer)
    }
}

impl QueryHandle {
    pub async fn ask(&self, asker: &Actor, question: Question) -> Result<Answered, Failed> {
        self.0.ask(asker, question).await
    }

    pub async fn search(
        &self,
        asker: &Actor,
        question: SearchQuestion,
    ) -> Result<Searched, MemoryError> {
        self.0.search(asker, question).await
    }

    /// **Every entity the store holds**, see [`Answerer::entity_index`].
    pub async fn entity_index(
        &self,
        asker: &Actor,
    ) -> Result<Vec<jojobot_domain::memory::Entity>, MemoryError> {
        self.0.entity_index(asker).await
    }

    /// **The newest write and the child counts of each thing**, see
    /// [`Answerer::counted`].
    pub async fn counted(
        &self,
        asker: &Actor,
        things: &[EntityId],
    ) -> Result<HashMap<EntityId, Counts>, MemoryError> {
        self.0.counted(asker, things).await
    }

    /// **Where each thing sits in the tree**, see [`Answerer::ancestries`].
    pub async fn ancestries(
        &self,
        asker: &Actor,
        things: &[EntityId],
    ) -> Result<HashMap<EntityId, Vec<EntityId>>, MemoryError> {
        self.0.ancestries(asker, things).await
    }
}
