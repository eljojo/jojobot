//! **What a case puts into a read by its name**: a fault before it.
//! Compiled with the `testing` feature alone.

use super::*;

/// What a case injects by the name of a read, asked before that read runs.
type ReadFault = Arc<dyn Fn(&'static str) -> Result<(), MemoryError> + Send + Sync>;
type SubjectFault = Arc<dyn Fn(&'static str, &str) -> Result<(), MemoryError> + Send + Sync>;

/// What a case set on one handle.
#[derive(Clone, Default)]
pub(super) struct Faults {
    /// Asked before the read of that name: the only way to fail the listing and leave
    /// the fields reads, or the reverse.
    read: Option<ReadFault>,
    /// Asked before the read of that name about that thing: the way to fail the fields
    /// of one handle and answer the fields of every other.
    subject: Option<SubjectFault>,
}

impl Faults {
    pub(super) fn asked(&self, read: &'static str, about: Option<&str>) -> Result<(), MemoryError> {
        self.read.as_ref().map_or(Ok(()), |fault| fault(read))?;
        let subject = self.subject.as_ref().zip(about);
        subject.map_or(Ok(()), |(fault, about)| fault(read, about))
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
}
