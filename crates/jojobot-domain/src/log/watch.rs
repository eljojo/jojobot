//! **What follows the log, in one trait.** A door tells its watchers of each operation over
//! the writer's State: the rail, the operation, how it ended and how long it took. Each word
//! is from a closed set, and no argument and no error text reaches a watcher. The claims'
//! door also tells them which things a landed write touched, so a layer can publish them.

use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;

use super::LogError;
use crate::memory::EntityId;

/// The family an operation served.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rail {
    Memory,
    Mailboxes,
    Sessions,
    Requests,
    Teachings,
}

impl Rail {
    pub const ALL: [Rail; 5] = [
        Rail::Memory,
        Rail::Mailboxes,
        Rail::Sessions,
        Rail::Requests,
        Rail::Teachings,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Rail::Memory => "memory",
            Rail::Mailboxes => "mailboxes",
            Rail::Sessions => "sessions",
            Rail::Requests => "requests",
            Rail::Teachings => "teachings",
        }
    }

    /// The rail of a family's door, by the name the door was opened with.
    pub(super) fn of_family(family: &str) -> Option<Rail> {
        match family {
            "claims" => Some(Rail::Memory),
            "mail" => Some(Rail::Mailboxes),
            "sessions" => Some(Rail::Sessions),
            _ => None,
        }
    }
}

/// What was asked. A family's door reads and writes, and the claims' door tells its writes
/// alone; the request ledger has four calls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    Read,
    Write,
    Lookup,
    Parts,
    Fill,
    Finish,
    FirstContact,
    FirstContacts,
    SelectContacts,
    HasContact,
    Forget,
    Taught,
}

impl Operation {
    pub const ALL: [Operation; 12] = [
        Operation::Read,
        Operation::Write,
        Operation::Lookup,
        Operation::Parts,
        Operation::Fill,
        Operation::Finish,
        Operation::FirstContact,
        Operation::FirstContacts,
        Operation::SelectContacts,
        Operation::HasContact,
        Operation::Forget,
        Operation::Taught,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Operation::Read => "read",
            Operation::Write => "write",
            Operation::Lookup => "lookup",
            Operation::Parts => "parts",
            Operation::Fill => "fill",
            Operation::Finish => "finish",
            Operation::FirstContact => "first_contact",
            Operation::FirstContacts => "first_contacts",
            Operation::SelectContacts => "select_contacts",
            Operation::HasContact => "has_contact",
            Operation::Forget => "forget",
            Operation::Taught => "taught",
        }
    }
}

/// How an operation ended. A read of a family's door is `Ok` when the State was lent: the
/// door does not see what the family made of it. A write is `Refused` when the family answers
/// an error; a guard's answer that names what stopped the call is an answer, so it is `Ok`. A
/// write whose outcome is unknown, or that collided with another, is a `StoreError`: the
/// caller did nothing wrong.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Ok,
    Refused,
    StoreError,
}

impl End {
    pub(super) fn of_log_error(error: &LogError) -> End {
        match error {
            LogError::Store(_)
            | LogError::InvalidBatch
            | LogError::Indeterminate
            | LogError::Conflict => End::StoreError,
            LogError::Refused(_) => End::Refused,
        }
    }
}

/// **The things one landed write touched.**
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Landed {
    /// Each under the handle it wears now; a handle a rename or a merge retired is named too,
    /// before its replacement or survivor, so a reader of the old name is told.
    pub touched: Vec<EntityId>,
    /// Whether a handle moved: a rename, or a merge folding one thing into another.
    pub names_changed: bool,
}

/// **A layer that follows the log.** It cannot fail the operation it watches, and an
/// implementation says which of the two it listens to.
#[async_trait]
pub trait Watch: Send + Sync {
    /// The operation ended, as it landed or as it did not.
    fn ended(&self, _rail: Rail, _operation: Operation, _end: End, _elapsed: Duration) {}

    /// **A write of the claims has landed**: told once, after the append and the heartbeat
    /// home, and never for a write that was refused or whose outcome is not known, so no layer
    /// follows a write the log does not hold.
    async fn landed(&self, _landed: &Landed) {}
}

/// The watchers a handle carries, told in the order they were given.
#[derive(Clone, Default)]
pub struct Watched(Vec<Arc<dyn Watch>>);

impl Watched {
    pub fn by(watch: Arc<dyn Watch>) -> Self {
        Watched(vec![watch])
    }

    /// These watchers and then `others`.
    pub(super) fn and(mut self, others: Watched) -> Self {
        self.0.extend(others.0);
        self
    }

    pub(super) async fn landed(&self, landed: &Landed) {
        for watch in &self.0 {
            watch.landed(landed).await;
        }
    }

    pub fn ended(&self, rail: Option<Rail>, operation: Operation, end: End, started: Instant) {
        let Some(rail) = rail else { return };
        let elapsed = started.elapsed();
        for watch in &self.0 {
            watch.ended(rail, operation, end, elapsed);
        }
    }
}
