//! **What a watcher is told of one operation over the writer's State**: the rail, the
//! operation, how it ended and how long it took. Each word is from a closed set. No
//! argument and no error text reaches a watcher.

use std::sync::Arc;
use std::time::{Duration, Instant};

use super::LogError;

/// The family an operation served.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rail {
    Mailboxes,
    Sessions,
    Requests,
}

impl Rail {
    pub const ALL: [Rail; 3] = [Rail::Mailboxes, Rail::Sessions, Rail::Requests];

    pub fn as_str(self) -> &'static str {
        match self {
            Rail::Mailboxes => "mailboxes",
            Rail::Sessions => "sessions",
            Rail::Requests => "requests",
        }
    }

    /// The rail of a family's door, by the name the door was opened with.
    pub(super) fn of_family(family: &str) -> Option<Rail> {
        match family {
            "mail" => Some(Rail::Mailboxes),
            "sessions" => Some(Rail::Sessions),
            _ => None,
        }
    }
}

/// What was asked. A family's door reads and writes; the request ledger has four calls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    Read,
    Write,
    Lookup,
    Parts,
    Fill,
    Finish,
}

impl Operation {
    pub const ALL: [Operation; 6] = [
        Operation::Read,
        Operation::Write,
        Operation::Lookup,
        Operation::Parts,
        Operation::Fill,
        Operation::Finish,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Operation::Read => "read",
            Operation::Write => "write",
            Operation::Lookup => "lookup",
            Operation::Parts => "parts",
            Operation::Fill => "fill",
            Operation::Finish => "finish",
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

/// A watcher cannot fail the operation it watches, and makes no store call of its own.
pub trait Watch: Send + Sync {
    fn ended(&self, rail: Rail, operation: Operation, end: End, elapsed: Duration);
}

/// The watcher a handle carries, if it carries one.
#[derive(Clone, Default)]
pub struct Watched(Option<Arc<dyn Watch>>);

impl Watched {
    pub fn by(watch: Arc<dyn Watch>) -> Self {
        Watched(Some(watch))
    }

    pub(crate) fn ended(
        &self,
        rail: Option<Rail>,
        operation: Operation,
        end: End,
        started: Instant,
    ) {
        if let (Some(watch), Some(rail)) = (&self.0, rail) {
            watch.ended(rail, operation, end, started.elapsed());
        }
    }
}
