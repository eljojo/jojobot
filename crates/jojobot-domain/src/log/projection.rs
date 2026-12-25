//! The log's one projection. Its members are the manifest of log-owned families;
//! a family still served from old rows is never included in a snapshot.

use std::sync::Arc;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::request::events::LedgerEvent;
use crate::teaching::events::TeachingEvent;

/// **A copy of the State copies no entry**: the maps of the claims, the mail, the sessions and
/// the ledger share theirs between copies, and the teaching State, which holds none, is shared
/// whole.
#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
pub struct State {
    pub teaching: Arc<crate::teaching::events::State>,
    pub ledger: Arc<crate::request::events::State>,
    pub claims: crate::log::claims::State,
    pub mail: crate::log::mail::State,
    #[serde(default)]
    pub sessions: crate::log::sessions::State,
    /// **The log holds a ledger event.** The ledger State evicts, so it cannot say. A State
    /// read back from a snapshot carries it. Nothing reads it now that no import follows a
    /// boot; it stays because the snapshot shape holds it.
    pub ledger_seen: bool,
    /// Derived from the claims after apply, rebuilt on snapshot restore: the session that wrote
    /// each bot's held `working_on`.
    #[serde(skip)]
    #[schemars(skip)]
    pub working_on_writers: std::collections::BTreeMap<crate::memory::EntityId, Option<String>>,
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
    Ledger(#[from] crate::request::events::MissingPart),
    #[error(transparent)]
    Mail(#[from] crate::log::mail::ApplyError),
    #[error(transparent)]
    Sessions(#[from] crate::log::sessions::ApplyError),
}

#[derive(Debug, thiserror::Error)]
pub enum CheckError {
    #[error(transparent)]
    Ledger(#[from] crate::request::events::Unsealable),
    #[error(transparent)]
    Claims(#[from] crate::memory::MemoryError),
    #[error(transparent)]
    Mail(#[from] crate::log::mail::ApplyError),
    #[error(transparent)]
    Sessions(#[from] crate::log::sessions::ApplyError),
}

/// Every family a write decides over, borrowed at one applied position.
#[derive(Clone, Copy)]
pub struct FamilyView<'a> {
    pub teaching: &'a Arc<crate::teaching::events::State>,
    pub ledger: &'a Arc<crate::request::events::State>,
    pub claims: &'a crate::log::claims::State,
    pub mail: &'a crate::log::mail::State,
    pub sessions: &'a crate::log::sessions::State,
    pub working_on_writers: &'a std::collections::BTreeMap<crate::memory::EntityId, Option<String>>,
    pub position: super::Position,
}

/// The families retained by a batch while its earlier claims are applied.
#[derive(Clone)]
pub struct FamilyImage {
    teaching: Arc<crate::teaching::events::State>,
    ledger: Arc<crate::request::events::State>,
    pub claims: crate::log::claims::State,
    pub mail: crate::log::mail::State,
    pub sessions: crate::log::sessions::State,
    pub working_on_writers: std::collections::BTreeMap<crate::memory::EntityId, Option<String>>,
    pub position: super::Position,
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

impl FamilyView<'_> {
    /// The newest stamp of the families on `day` or after it.
    pub fn newest_stamp_from(&self, day: jiff::civil::Date) -> Option<jiff::Timestamp> {
        self.claims
            .newest_stamp_from(day)
            .max(self.mail.newest_stamp_from(day))
            .max(self.sessions.newest_stamp_from(day))
            .max(
                self.teaching
                    .history()
                    .iter()
                    .map(|(_, _, at)| *at)
                    .filter(|at| at.to_zoned(jiff::tz::TimeZone::UTC).date() >= day)
                    .max(),
            )
    }

    /// **The bots whose held `working_on` is not shown at `now`**: the session that wrote it
    /// is gone, wrapped, abandoned or quiet. A bot whose writer cannot be found counts as gone.
    pub fn stale_working_on(
        &self,
        now: jiff::Timestamp,
    ) -> std::collections::BTreeSet<crate::memory::EntityId> {
        self.working_on_writers
            .iter()
            .filter(|(_, writer)| {
                !writer
                    .as_deref()
                    .is_some_and(|run| crate::log::sessions::reads_active(self.sessions, run, now))
            })
            .map(|(bot, _)| bot.clone())
            .collect()
    }

    pub fn to_owned(&self) -> FamilyImage {
        FamilyImage {
            teaching: Arc::clone(self.teaching),
            ledger: Arc::clone(self.ledger),
            claims: self.claims.clone(),
            mail: self.mail.clone(),
            sessions: self.sessions.clone(),
            working_on_writers: self.working_on_writers.clone(),
            position: self.position,
        }
    }
}

impl FamilyImage {
    pub fn view(&self) -> FamilyView<'_> {
        FamilyView {
            teaching: &self.teaching,
            ledger: &self.ledger,
            claims: &self.claims,
            mail: &self.mail,
            sessions: &self.sessions,
            working_on_writers: &self.working_on_writers,
            position: self.position,
        }
    }
}

/// **A holder of the State that lends it to one synchronous read or decision.**
pub trait FamilyLender: Send + Sync {
    /// Run `read` on the State and say so, or answer `false` and run nothing when the
    /// State cannot answer: it is short of the log, or no import has filled it yet.
    fn lend(&self, read: &mut dyn FnMut(FamilyView<'_>)) -> bool;

    /// Whether [`FamilyLender::lend`] would run a read now. A verb asks once, at
    /// its entry, and refuses when the answer is no. A lender that cannot fall
    /// behind its log keeps the default.
    fn ready(&self) -> bool {
        true
    }

    /// Run `read` on the State as it stands, for a call that passed
    /// [`FamilyLender::ready`]. `false` only when there is no State to read.
    fn lend_now(&self, read: &mut dyn FnMut(FamilyView<'_>)) -> bool {
        self.lend(read)
    }

    /// [`FamilyLender::lend`] for a read of the claims alone.
    fn lend_claims(&self, read: &mut dyn FnMut(&crate::log::claims::State)) -> bool {
        self.lend(&mut |view| read(view.claims))
    }
}

/// **The one port a write reaches the log through.** A write settles, decides over the
/// State it borrows, and submits one batch. The ledger seam implements it, so a write runs
/// the same over the stored log and over one in memory (rule 806).
#[async_trait::async_trait]
pub trait FamilyPort: FamilyLender {
    /// Bring the State level with the log when an earlier commit's outcome was not known,
    /// so the write is decided over what the log holds.
    async fn settle(&self) -> Result<(), super::LogError>;

    /// **Commit one write as one append**: the log holds every member of it or none.
    /// `receipt` is the call's reservation and what the write landed; the port builds the
    /// event that spends the id over the State the batch is sealed on, places it after the
    /// ledger events the batch opens with, and tells the reservation how it went. A commit
    /// whose outcome is not known answers [`LogError::Indeterminate`](super::LogError) and
    /// leaves the next write to settle first, so a resend finds the id. A log that another
    /// writer moved, or an id that is spent, answers [`LogError::Conflict`](super::LogError),
    /// and the caller decides the write again.
    async fn submit(
        &self,
        receipt: Option<(crate::request::Reservation, String)>,
        members: Vec<Member>,
        at: jiff::Timestamp,
    ) -> Result<(), super::LogError>;

    /// **Whether a write through this port has to run in the writer's queue.** A port over
    /// the store's own log commits from inside the writer's job and refuses a write made
    /// outside one; a port over a log of its own does not.
    fn needs_the_writer(&self) -> bool {
        false
    }
}

impl State {
    pub fn family_view(&self, position: super::Position) -> FamilyView<'_> {
        FamilyView {
            teaching: &self.teaching,
            ledger: &self.ledger,
            claims: &self.claims,
            mail: &self.mail,
            sessions: &self.sessions,
            working_on_writers: &self.working_on_writers,
            position,
        }
    }

    /// **Refuse a batch that this State cannot apply**, by applying it to a copy. The State
    /// itself is left alone. A family the batch does not touch is not copied, and a copy
    /// shares its entries with the State, so the cost is that of the entries that change.
    pub fn check_members<'a>(
        &self,
        members: impl IntoIterator<Item = &'a Member, IntoIter: Clone>,
    ) -> Result<(), CheckError> {
        let members = members.into_iter();
        let (mut ledger, mut mail, mut sessions) = (None, None, None);
        for member in members.clone() {
            match member {
                Member::Ledger(event) => ledger
                    .get_or_insert_with(|| crate::request::events::State::clone(&self.ledger))
                    .admit(event)?,
                Member::Mail(event) => mail
                    .get_or_insert_with(|| self.mail.clone())
                    .apply(&event.payload)?,
                Member::Sessions(event) => sessions
                    .get_or_insert_with(|| self.sessions.clone())
                    .apply(&event.payload)?,
                Member::Claims(_) | Member::Teaching(_) => {}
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
        match member {
            Member::Claims(event) => return Ok(self.claims.apply_at(event, position)),
            Member::Teaching(event) => Arc::make_mut(&mut self.teaching).apply(event),
            Member::Ledger(event) => self.apply_ledger(event)?,
            Member::Mail(event) => self.mail.apply_in_run(
                &event.payload,
                event.run.as_ref().map(|run| run.0.as_str()),
                position,
            )?,
            Member::Sessions(event) => self.sessions.apply(&event.payload)?,
        }
        Ok(Default::default())
    }

    /// Finish the cross-family projection before a batch is lent to readers.
    pub fn refresh_working_on_writers(&mut self) {
        self.working_on_writers = self.claims.working_on_writers();
    }

    /// Apply one ledger event and note that the log holds one.
    pub fn apply_ledger(
        &mut self,
        event: &LedgerEvent,
    ) -> Result<(), crate::request::events::MissingPart> {
        Arc::make_mut(&mut self.ledger).apply(event)?;
        self.ledger_seen = true;
        Ok(())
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
        let mut state = State::default();
        state
            .sessions
            .apply(&sessions::SessionEvent::SessionsImportCompleted)
            .unwrap();
        let decision = sessions::prepare_start(
            &state.sessions,
            Started {
                run: crate::log::RunId("abc123".into()),
                card: crate::log::SessionCardId("alpha".into()),
                bot: crate::log::ObjectId("alpha".into()),
                focus: "working".into(),
                started_at: late,
                timezone: Some("UTC".into()),
                started_on: Some(day),
            },
        )
        .unwrap();
        for event in decision.events {
            state.sessions.apply(&event).unwrap();
        }
        assert_eq!(
            state
                .family_view(super::super::Position(0))
                .newest_stamp_from(day),
            Some(late)
        );
        assert_eq!(
            state
                .family_view(super::super::Position(0))
                .newest_stamp_from(jiff::civil::date(2026, 6, 3)),
            None
        );
    }

    #[test]
    fn stated_clock_reads_cleared_teaching_from_the_family_view() {
        let day = jiff::civil::date(2026, 6, 1);
        let late: jiff::Timestamp = "2026-06-02T00:00:00.5Z".parse().unwrap();
        let mut state = State::default();
        let run = crate::teaching::events::RunId("abc123".into());
        let teaching = Arc::make_mut(&mut state.teaching);
        let decision = teaching.first_contact(&run, "alpha", late).unwrap();
        for event in decision.events {
            teaching.apply(&event);
        }
        for event in teaching.forget(&run).events {
            teaching.apply(&event);
        }
        assert_eq!(teaching.taught().count(), 0);
        assert_eq!(
            state
                .family_view(super::super::Position(0))
                .newest_stamp_from(day),
            Some(late)
        );
        assert_eq!(
            state
                .family_view(super::super::Position(0))
                .newest_stamp_from(jiff::civil::date(2026, 6, 3)),
            None
        );
        let restored: State = serde_json::from_slice(&serde_json::to_vec(&state).unwrap()).unwrap();
        assert_eq!(
            restored
                .family_view(super::super::Position(0))
                .newest_stamp_from(day),
            Some(late)
        );
    }

    #[test]
    fn admission_refuses_an_already_spent_slot() {
        use crate::request::events::{Commit, Request, RequestKey};
        let at = jiff::Timestamp::from_second(1_700_000_000).unwrap();
        let event = LedgerEvent::RequestCommitted(Commit {
            request: Request {
                key: RequestKey {
                    actor: crate::log::ObjectId("bot:homer".into()),
                    id: crate::log::RequestId("alpha".into()),
                    generation: 1,
                },
                verb: "capture".into(),
                digest: "digest-alpha".into(),
            },
            landed: "{}".into(),
            receipt: None,
            written_at: at,
            expires_at: at + jiff::SignedDuration::from_secs(10),
        });
        let mut state = State::default();
        state
            .apply(&Member::Ledger(event.clone()), super::super::Position(0))
            .unwrap();
        assert_eq!(
            Arc::make_mut(&mut state.ledger.clone()).admit(&event),
            Err(crate::request::events::Unsealable::Spent)
        );
        assert!(
            matches!(
                state.check_members([Member::Ledger(event)].iter()),
                Err(CheckError::Ledger(
                    crate::request::events::Unsealable::Spent
                ))
            ),
            "admission must answer the ledger's own refusal"
        );
    }

    /// **The ledger State evicts, so the State says on its own that the log holds a ledger
    /// event**, and says it again after it is serialized and read back.
    #[test]
    fn a_ledger_member_marks_the_log_as_holding_one_through_a_restore() {
        use crate::request::events::{Commit, LedgerEvent, Request, RequestKey};
        let mut state = State::default();
        assert!(!state.ledger_seen, "an empty State holds no ledger event");
        let at = jiff::Timestamp::from_second(1_700_000_000).expect("a moment");
        let spent = LedgerEvent::RequestCommitted(Commit {
            request: Request {
                key: RequestKey {
                    actor: crate::log::ObjectId("bot:homer".into()),
                    id: crate::log::RequestId("alpha".into()),
                    generation: 1,
                },
                verb: "capture".into(),
                digest: "digest-alpha".into(),
            },
            landed: "{}".into(),
            receipt: None,
            written_at: at,
            expires_at: at + jiff::SignedDuration::from_secs(10),
        });
        state
            .apply(&Member::Ledger(spent), super::super::Position(0))
            .expect("a committed request applies");
        assert!(state.ledger_seen);
        let restored: State =
            serde_json::from_slice(&serde_json::to_vec(&state).expect("the State serializes"))
                .expect("the State reads back");
        assert!(
            restored
                .restored()
                .expect("the State is one a log built")
                .ledger_seen,
            "a restored State forgot that the log holds a ledger event"
        );
    }
}
