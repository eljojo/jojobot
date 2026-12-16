//! **What a case puts into a read by its name**: a fault before it, or work after it.
//! Compiled with the `testing` feature alone.

use super::*;

/// What a case injects by the name of a read, asked before that read runs.
type ReadFault = Arc<dyn Fn(&'static str) -> Result<(), MemoryError> + Send + Sync>;
type SubjectFault = Arc<dyn Fn(&'static str, &str) -> Result<(), MemoryError> + Send + Sync>;

/// What a case runs once a read of that name has answered, before the caller sees the answer.
type AfterRead = Arc<
    dyn Fn(&'static str) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>
        + Send
        + Sync,
>;

/// What a case set on one handle.
#[derive(Clone, Default)]
pub(super) struct Faults {
    /// Asked before the read of that name: the only way to fail the listing and leave
    /// the fields reads, or the reverse.
    read: Option<ReadFault>,
    /// Asked before the read of that name about that thing: the way to fail the fields
    /// of one handle and answer the fields of every other.
    subject: Option<SubjectFault>,
    /// Run once a read of that name has answered. A write made there lands after the
    /// State the answer was read from, which is how a second session moves a claim
    /// between a verb's read of it and the write that carries the edit.
    after: Option<AfterRead>,
}

impl Faults {
    pub(super) fn named(&self, read: &'static str) -> Result<(), MemoryError> {
        self.read.as_ref().map_or(Ok(()), |fault| fault(read))
    }

    pub(super) fn named_of(&self, read: &'static str, subject: &str) -> Result<(), MemoryError> {
        self.subject
            .as_ref()
            .map_or(Ok(()), |fault| fault(read, subject))
    }

    pub(super) async fn followed(&self, read: &'static str) {
        if let Some(after) = &self.after {
            after(read).await;
        }
    }
}

impl Reads {
    /// **Fail or count a read by its name**: `fault` is asked the name of the read
    /// (`fields`, `list_entities`) before it runs, and its error is the read's.
    pub fn with_read_fault(
        mut self,
        fault: impl Fn(&'static str) -> Result<(), MemoryError> + Send + Sync + 'static,
    ) -> Reads {
        self.faults.read = Some(Arc::new(fault));
        self
    }

    /// **Fail or count a read by its name and the thing it asks about**: `fault` is asked the
    /// name of the read (`fields`, `recall`, `built_on`) and the handle it reads, before it
    /// runs, and its error is the read's.
    pub fn with_subject_fault(
        mut self,
        fault: impl Fn(&'static str, &str) -> Result<(), MemoryError> + Send + Sync + 'static,
    ) -> Reads {
        self.faults.subject = Some(Arc::new(fault));
        self
    }

    /// **Run work after a read answers**: `after` is handed the name of the read
    /// (`recall` or `claim_history`) once its answer is read from
    /// the State, and awaited before the answer is returned. The answer is the one the
    /// State held when it was read, whatever `after` writes.
    pub fn with_after_read<F, Fut>(mut self, after: F) -> Reads
    where
        F: Fn(&'static str) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = ()> + Send + 'static,
    {
        self.faults.after = Some(Arc::new(move |read| Box::pin(after(read))));
        self
    }

    /// The scope a collection numbers, over the things a case lists.
    pub async fn numbered_scope(
        &self,
        collection: &EntityId,
        all: &[Entity],
    ) -> Result<Option<memory::numbered::Numbered>, MemoryError> {
        self.at(|state| numbered_scope_in(state, collection, all))?
    }
}
