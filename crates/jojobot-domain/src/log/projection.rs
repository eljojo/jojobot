//! The log's one projection. Its members are the manifest of log-owned families;
//! a family still served from old rows is never included in a snapshot.

use std::sync::Arc;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::request::events::LedgerEvent;
use crate::teaching::events::TeachingEvent;

/// **Each family is shared, so a copy of the State copies pointers.** A change to a family
/// another copy still holds copies that one family first.
#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
pub struct State {
    pub teaching: Arc<crate::teaching::events::State>,
    pub ledger: Arc<crate::request::events::State>,
    /// **The claims family's State.** Claim, field and identity events apply to it through
    /// the claims interpreter, which the adapter wraps to warn on a repaired duplicate handle,
    /// so it is not a member of [`State::apply`].
    pub claims: Arc<crate::log::claims::State>,
    pub mail: Arc<crate::log::mail::State>,
    #[serde(default)]
    pub sessions: Arc<crate::log::sessions::State>,
    /// **The log holds a ledger event.** The ledger State evicts, so it cannot say. A State
    /// read back from a snapshot carries it. Nothing reads it now that no import follows a
    /// boot; it stays because the snapshot shape holds it.
    pub ledger_seen: bool,
}

#[derive(Clone, Debug)]
pub enum Member {
    Teaching(TeachingEvent),
    Ledger(LedgerEvent),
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
    Mail(#[from] crate::log::mail::ApplyError),
    #[error(transparent)]
    Sessions(#[from] crate::log::sessions::ApplyError),
}

/// The shared families and the claims they name, borrowed at one applied position.
#[derive(Clone, Copy)]
pub struct FamilyView<'a> {
    pub claims: &'a Arc<crate::log::claims::State>,
    pub mail: &'a Arc<crate::log::mail::State>,
    pub sessions: &'a Arc<crate::log::sessions::State>,
    pub position: super::Position,
}

/// The families retained by a batch while its earlier claims are applied.
#[derive(Clone)]
pub struct FamilyImage {
    pub claims: Arc<crate::log::claims::State>,
    pub mail: Arc<crate::log::mail::State>,
    pub sessions: Arc<crate::log::sessions::State>,
    pub position: super::Position,
}

impl FamilyView<'_> {
    pub fn to_owned(&self) -> FamilyImage {
        FamilyImage {
            claims: self.claims.clone(),
            mail: self.mail.clone(),
            sessions: self.sessions.clone(),
            position: self.position,
        }
    }
}

impl FamilyImage {
    pub fn view(&self) -> FamilyView<'_> {
        FamilyView {
            claims: &self.claims,
            mail: &self.mail,
            sessions: &self.sessions,
            position: self.position,
        }
    }
}

/// The writer's projections, borrowed for one synchronous read or decision.
pub trait FamilyLender: Send + Sync {
    fn lend(&self, read: &mut dyn FnMut(FamilyView<'_>)) -> bool;
}

/// A log-owned family settles, decides over the borrowed State, and submits one batch.
#[async_trait::async_trait]
pub trait FamilyPort: FamilyLender {
    async fn settle(&self) -> Result<(), super::LogError>;
    async fn submit(
        &self,
        receipt: Option<(crate::request::Reservation, String)>,
        members: Vec<Member>,
        at: jiff::Timestamp,
    ) -> Result<(), super::LogError>;
    fn needs_the_writer(&self) -> bool {
        false
    }
}

impl State {
    pub fn family_view(&self, position: super::Position) -> FamilyView<'_> {
        FamilyView {
            claims: &self.claims,
            mail: &self.mail,
            sessions: &self.sessions,
            position,
        }
    }

    /// Admission borrows each fallible family. Teaching interpretation is infallible.
    pub fn check_members(&self, members: &[Member]) -> Result<(), CheckError> {
        self.ledger.check(members.iter().filter_map(|member| {
            if let Member::Ledger(event) = member {
                Some(event)
            } else {
                None
            }
        }))?;
        self.mail.check(members.iter().filter_map(|member| {
            if let Member::Mail(event) = member {
                Some(&event.payload)
            } else {
                None
            }
        }))?;
        self.sessions.check(members.iter().filter_map(|member| {
            if let Member::Sessions(event) = member {
                Some(&event.payload)
            } else {
                None
            }
        }))?;
        Ok(())
    }

    /// Boot and live writes use the same family interpreters.
    pub fn apply(&mut self, member: &Member, position: super::Position) -> Result<(), ApplyError> {
        match member {
            Member::Teaching(event) => Arc::make_mut(&mut self.teaching).apply(event),
            Member::Ledger(event) => self.apply_ledger(event)?,
            Member::Mail(event) => Arc::make_mut(&mut self.mail).apply_in_run(
                &event.payload,
                event.run.as_ref().map(|run| run.0.as_str()),
                position,
            )?,
            Member::Sessions(event) => Arc::make_mut(&mut self.sessions).apply(&event.payload)?,
        }
        Ok(())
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
        self.claims = Arc::new(Arc::unwrap_or_clone(self.claims).restored()?);
        Ok(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A batch changes its own claims and copies no other family: its mail and sessions stay
    /// the State's own, and the State's claims do not move.
    #[test]
    fn a_batch_that_changes_claims_shares_every_other_family_with_the_state() {
        let state = State::default();
        let mut image = state.family_view(super::super::Position(0)).to_owned();
        assert!(Arc::ptr_eq(&image.claims, &state.claims));
        Arc::make_mut(&mut image.claims).apply(&crate::log::claims::import::live(
            crate::log::claims::ClaimEvent::ImportCompleted { events: 0 },
            jiff::Timestamp::UNIX_EPOCH,
            None,
        ));
        assert!(image.claims.import_completed());
        assert!(!state.claims.import_completed());
        assert!(Arc::ptr_eq(&image.mail, &state.mail));
        assert!(Arc::ptr_eq(&image.sessions, &state.sessions));
    }

    #[test]
    fn admission_ledger_reuses_the_check_that_refuses_an_already_spent_slot() {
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
            state.ledger.check(std::slice::from_ref(&event)),
            Err(crate::request::events::Unsealable::Spent)
        );
        assert!(
            matches!(
                state.check_members(&[Member::Ledger(event)]),
                Err(CheckError::Ledger(
                    crate::request::events::Unsealable::Spent
                ))
            ),
            "admission must use the ledger's existing refusal"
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
