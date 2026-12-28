//! **What a served process holds over the claims State**: the reads of it, the writes to it and
//! the load of the renewals the heartbeat home holds. It holds a [`Writer`], which lends the
//! State, and no store and no image of one.
//!
//! **The boot loads the renewals once, before anything reads a role.** A State without them
//! serves every role at the moment of its claim, so a load that fails stops the boot
//! (rule 130).

use std::sync::Arc;

use jojobot_domain::log::claims::{Reads, Writes};
use jojobot_domain::log::projection::FamilyLender;
use jojobot_domain::memory::MemoryError;

use crate::dolt::lease_note::HeartbeatHome;
use crate::writer::Writer;

/// **The state a served process keeps over the claims State.** Cheap to clone; clones
/// share it.
#[derive(Clone)]
pub struct ServedState {
    writer: Writer,
    /// One handle, so one index of the words: every reader answers from the one the start fills.
    reads: Reads,
}

impl ServedState {
    /// The state of `writer`'s own State, whichever ledgers it opens.
    pub fn over(writer: Writer) -> ServedState {
        let reads = Reads::new(Arc::new(writer.clone()), Arc::new(|| Ok(())));
        ServedState { writer, reads }
    }

    /// **The handle the process writes memory through**: the verbs decide over the claims
    /// State and commit through the writer's own ledgers in its queue. The heartbeat home is
    /// given to the handle because the domain reaches no store. The boot and the cases that
    /// stand for it both call this, so a case never runs over less than the served path holds.
    pub fn writes(&self, clock: jojobot_domain::clock::Clock, home: &HeartbeatHome) -> Writes {
        Writes::over_log(self.writer.family_port(), clock)
            .serialised_by(self.writer.serial())
            .with_lease_home(Arc::new(home.clone()))
    }

    /// The writer this state follows.
    pub fn writer(&self) -> Writer {
        self.writer.clone()
    }

    /// **The reads of the State.**
    pub fn reads(&self) -> Reads {
        self.reads.clone()
    }

    /// **Lay the renewals `home` holds over the State**, in the writer's queue. The error
    /// names the table, so the line that stops a boot says what to look at.
    pub async fn load_leases(&self, home: &HeartbeatHome) -> Result<(), MemoryError> {
        let (writer, home) = (self.writer.clone(), home.clone());
        self.writer
            .run(async move {
                let renewals = crate::writer::sql::reading(Box::pin(home.renewals()))
                    .await
                    .map_err(|why| {
                        MemoryError::Store(format!(
                            "the table `role_lease_heartbeat` could not be read: {why}"
                        ))
                    })?;
                let lent = writer.lend_claims(&mut |state| {
                    state.load_leases(
                        renewals
                            .iter()
                            .map(|r| (r.key.as_str(), r.moment.as_str(), r.kept_at, r.changed_at)),
                    )
                });
                match lent {
                    true => Ok(()),
                    false => Err(MemoryError::Store(
                        "the claims State could not take the renewals of the table \
                         `role_lease_heartbeat`: it is behind its log"
                            .into(),
                    )),
                }
            })
            .await
    }
}
