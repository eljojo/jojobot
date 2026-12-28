//! **What follows the log, in one trait.** A door tells its watchers of each operation over
//! the writer's State: the rail, the operation, how it ended and how long it took. Each word
//! is from a closed set, and no argument and no error text reaches a watcher. The claims'
//! door also tells them which things a landed write touched, so a layer can publish them.

use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;

use crate::memory::EntityId;

/// The family an operation served.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rail {
    Memory,
    Mailboxes,
    Requests,
    Teachings,
    /// What jojobot keeps of a call that nobody asked it to write: its counts, and the moment a
    /// charter was read.
    Bookkeeping,
}

impl Rail {
    pub const ALL: [Rail; 5] = [
        Rail::Memory,
        Rail::Mailboxes,
        Rail::Requests,
        Rail::Teachings,
        Rail::Bookkeeping,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Rail::Memory => "memory",
            Rail::Mailboxes => "mailboxes",
            Rail::Requests => "requests",
            Rail::Teachings => "teachings",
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
    FirstContact,
    FirstContacts,
    SelectContacts,
    HasContact,
    Forget,
    Taught,
}

impl Operation {
    pub const ALL: [Operation; 9] = [
        Operation::Write,
        Operation::Lookup,
        Operation::Fill,
        Operation::FirstContact,
        Operation::FirstContacts,
        Operation::SelectContacts,
        Operation::HasContact,
        Operation::Forget,
        Operation::Taught,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Operation::Write => "write",
            Operation::Lookup => "lookup",
            Operation::Fill => "fill",
            Operation::FirstContact => "first_contact",
            Operation::FirstContacts => "first_contacts",
            Operation::SelectContacts => "select_contacts",
            Operation::HasContact => "has_contact",
            Operation::Forget => "forget",
            Operation::Taught => "taught",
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

    pub fn ended(&self, rail: Rail, operation: Operation, end: End, started: Instant) {
        let elapsed = started.elapsed();
        for watch in &self.0 {
            watch.ended(rail, operation, end, elapsed);
        }
    }
}
