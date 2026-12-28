//! **What counts the operations of the log, in one trait.** A door tells its watcher of each
//! operation over the writer's State: the rail, the operation, how it ended and how long it
//! took. Each word is from a closed set, and no argument and no error text reaches a watcher.

use std::sync::Arc;
use std::time::{Duration, Instant};

/// The family an operation served.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rail {
    Memory,
    Mailboxes,
    Requests,
    /// What jojobot keeps of a call that nobody asked it to write: its counts, the lessons it told
    /// and the moment a charter was read.
    Bookkeeping,
}

impl Rail {
    pub const ALL: [Rail; 4] = [
        Rail::Memory,
        Rail::Mailboxes,
        Rail::Requests,
        Rail::Bookkeeping,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Rail::Memory => "memory",
            Rail::Mailboxes => "mailboxes",
            Rail::Requests => "requests",
            Rail::Bookkeeping => "bookkeeping",
        }
    }
}

/// What was asked: a write of the memory or of mail; an id looked up and its answer filled in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    Write,
    Lookup,
    Fill,
}

impl Operation {
    pub const ALL: [Operation; 3] = [Operation::Write, Operation::Lookup, Operation::Fill];

    pub fn as_str(self) -> &'static str {
        match self {
            Operation::Write => "write",
            Operation::Lookup => "lookup",
            Operation::Fill => "fill",
        }
    }
}

/// How an operation ended. A write is `Refused` when it answers an error; a guard's answer that names what stopped the call is an answer, so it is `Ok`. A
/// write whose outcome is unknown, or that collided with another, is a `StoreError`: the
/// caller did nothing wrong.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Ok,
    Refused,
    StoreError,
}

/// **A layer that counts what the log is asked.** It cannot fail the operation it watches.
pub trait Watch: Send + Sync {
    /// The operation ended, as it landed or as it did not.
    fn ended(&self, rail: Rail, operation: Operation, end: End, elapsed: Duration);
}

/// The watcher a handle carries, if it carries one.
#[derive(Clone, Default)]
pub struct Watched(Option<Arc<dyn Watch>>);

impl Watched {
    pub fn by(watch: Arc<dyn Watch>) -> Self {
        Watched(Some(watch))
    }

    pub fn ended(&self, rail: Rail, operation: Operation, end: End, started: Instant) {
        if let Some(watch) = &self.0 {
            watch.ended(rail, operation, end, started.elapsed());
        }
    }
}
