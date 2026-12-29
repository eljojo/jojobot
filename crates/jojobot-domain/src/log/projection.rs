//! The log's one projection. Its members are the manifest of log-owned families;
//! a family still served from old rows is never included in a snapshot.

use std::sync::Arc;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::request::events::LedgerEvent;
use crate::teaching::events::TeachingEvent;

/// **The whole memory at one position of the log.** A copy copies no entry: the maps of the
/// claims, the mail, the sessions and the ledger share theirs between copies, and the teaching
/// State, which holds none, is shared whole.
#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
pub struct Memory {
    pub teaching: Arc<crate::teaching::events::State>,
    pub ledger: Arc<crate::request::events::State>,
    pub claims: crate::log::claims::State,
    pub mail: crate::log::mail::State,
    #[serde(default)]
    pub sessions: crate::log::sessions::State,
    /// Derived from the claims after apply, rebuilt on snapshot restore: the session that wrote
    /// each bot's held `working_on`.
    #[serde(skip)]
    #[schemars(skip)]
    pub working_on_writers: std::collections::BTreeMap<crate::memory::EntityId, Option<String>>,
    /// The last position of the log that it holds.
    #[serde(skip)]
    #[schemars(skip)]
    pub position: super::Position,
}

/// One event of one family, as a batch holds it.
#[derive(Clone, Debug)]
#[expect(
    clippy::large_enum_variant,
    reason = "a claim is the largest member and the most common one, so a box would cost an allocation each"
)]
pub enum Member {
    Teaching(TeachingEvent),
    Ledger(LedgerEvent),
    Claims(crate::log::Event<crate::log::claims::ClaimEvent>),
    Mail(crate::log::Event<crate::log::mail::MailEvent>),
    Sessions(crate::log::Event<crate::log::sessions::SessionEvent>),
}

#[derive(Debug, thiserror::Error)]
pub enum ApplyError {
    #[error(transparent)]
    Mail(#[from] crate::log::mail::ApplyError),
    #[error(transparent)]
    Sessions(#[from] crate::log::sessions::ApplyError),
}

#[derive(Debug, thiserror::Error)]
pub enum CheckError {
    #[error(transparent)]
    Claims(#[from] crate::memory::MemoryError),
    #[error(transparent)]
    Mail(#[from] crate::log::mail::ApplyError),
    #[error(transparent)]
    Sessions(#[from] crate::log::sessions::ApplyError),
}

/// Apply the planned claim events to a shared copy. Other families are borrowed
/// unchanged by the write and are not copied here.
pub fn stage_claims(
    before: &crate::log::claims::State,
    events: impl IntoIterator<Item = super::Event<crate::log::claims::ClaimEvent>>,
) -> crate::log::claims::State {
    let mut after = before.clone();
    for event in events {
        after.apply(&event);
    }
    after
}

/// Work for the one queue that every write goes through.
pub type Work = std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>;

/// **The one holder of the memory.** The store of a server is one, and so is a log in memory
/// (rule 806).
#[async_trait::async_trait]
pub trait Keeper: Send + Sync {
    /// The memory now. A reader keeps the pointer, so no write waits for a read.
    fn now(&self) -> Arc<Memory>;

    /// Run `work` when every write before it has ended.
    fn queued(&self, work: Work) -> Work;

    /// **Commit one write as one append**, from inside [`Keeper::queued`]: the log holds every
    /// member of it or none, and [`Keeper::now`] holds them when this answers. A commit whose
    /// outcome is not known answers [`LogError::Indeterminate`](super::LogError).
    async fn submit(
        &self,
        members: Vec<Member>,
        at: jiff::Timestamp,
    ) -> Result<(), super::LogError>;
}

impl Memory {
    /// The newest stamp of the families on `day` or after it.
    pub fn newest_stamp_from(&self, day: jiff::civil::Date) -> Option<jiff::Timestamp> {
        self.claims
            .newest_stamp_from(day)
            .max(self.mail.newest_stamp_from(day))
            .max(self.sessions.newest_stamp_from(day))
            .max(
                self.teaching
                    .newest()
                    .filter(|at| at.to_zoned(jiff::tz::TimeZone::UTC).date() >= day),
            )
    }

    /// **Refuse a batch that this State cannot apply**, by applying it to a copy. The State
    /// itself is left alone. A family the batch does not touch is not copied, and a copy
    /// shares its entries with the State, so the cost is that of the entries that change.
    pub fn check_members<'a>(
        &self,
        members: impl IntoIterator<Item = &'a Member, IntoIter: Clone>,
    ) -> Result<(), CheckError> {
        let members = members.into_iter();
        let (mut mail, mut sessions) = (None, None);
        for member in members.clone() {
            match member {
                Member::Mail(event) => mail
                    .get_or_insert_with(|| self.mail.clone())
                    .apply_in_run(&event.payload, None)?,
                Member::Sessions(event) => sessions
                    .get_or_insert_with(|| self.sessions.clone())
                    .apply(&event.payload)?,
                Member::Claims(_) | Member::Teaching(_) | Member::Ledger(_) => {}
            }
        }
        // The claims interpreter repairs what it meets, so a malformed binding is asked for.
        self.claims
            .check(members.filter_map(|member| match member {
                Member::Claims(event) => Some(event),
                _ => None,
            }))?;
        Ok(())
    }

    /// **Apply one member**, at boot and for a live write alike. The answer says what the
    /// caller has to report, because an interpreter does no I/O.
    pub fn apply(
        &mut self,
        member: &Member,
        position: super::Position,
    ) -> Result<crate::log::claims::Applied, ApplyError> {
        self.position = position;
        match member {
            Member::Claims(event) => return Ok(self.claims.apply_at(event, position)),
            Member::Teaching(event) => Arc::make_mut(&mut self.teaching).apply(event),
            Member::Ledger(event) => Arc::make_mut(&mut self.ledger).apply(event),
            Member::Mail(event) => self
                .mail
                .apply_in_run(&event.payload, event.run.as_ref().map(|run| run.0.as_str()))?,
            Member::Sessions(event) => self.sessions.apply(&event.payload)?,
        }
        Ok(Default::default())
    }

    /// Finish the cross-family projection before a batch is lent to readers.
    pub fn refresh_working_on_writers(&mut self) {
        self.working_on_writers = self.claims.working_on_writers();
    }

    /// **A State read back from a snapshot, finished.** The one door a loaded State comes
    /// through: what each family leaves out of its serialized form is made again here.
    pub fn restored(mut self) -> Result<Self, String> {
        self.claims = self.claims.restored()?;
        self.refresh_working_on_writers();
        Ok(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stated_clock_reads_sessions_from_the_family_view() {
        use crate::log::sessions::{self, Started};
        let day = jiff::civil::date(2026, 6, 1);
        let late: jiff::Timestamp = "2026-06-02T00:00:00.5Z".parse().unwrap();
        let mut state = Memory::default();
        state
            .sessions
            .apply(&sessions::SessionEvent::SessionsImportCompleted)
            .unwrap();
        let started = sessions::SessionEvent::SessionStarted(Started {
            run: crate::log::RunId("abc123".into()),
            card: crate::log::SessionCardId("alpha".into()),
            bot: crate::log::ObjectId("alpha".into()),
            focus: "working".into(),
            started_at: late,
            timezone: Some("UTC".into()),
            started_on: Some(day),
        });
        state.sessions.apply(&started).unwrap();
        assert_eq!(state.newest_stamp_from(day), Some(late));
        assert_eq!(state.newest_stamp_from(jiff::civil::date(2026, 6, 3)), None);
    }

    #[test]
    fn stated_clock_reads_cleared_teaching_from_the_family_view() {
        let day = jiff::civil::date(2026, 6, 1);
        let late: jiff::Timestamp = "2026-06-02T00:00:00.5Z".parse().unwrap();
        let mut state = Memory::default();
        let run = crate::log::RunId("abc123".into());
        let teaching = Arc::make_mut(&mut state.teaching);
        teaching.apply(&TeachingEvent::Recorded {
            run: run.clone(),
            domain: "alpha".into(),
            taught_at: late,
        });
        teaching.apply(&TeachingEvent::Cleared { run });
        assert!(teaching.all().is_empty());
        assert_eq!(state.newest_stamp_from(day), Some(late));
        assert_eq!(state.newest_stamp_from(jiff::civil::date(2026, 6, 3)), None);
        let restored: Memory =
            serde_json::from_slice(&serde_json::to_vec(&state).unwrap()).unwrap();
        assert_eq!(restored.newest_stamp_from(day), Some(late));
    }
}
