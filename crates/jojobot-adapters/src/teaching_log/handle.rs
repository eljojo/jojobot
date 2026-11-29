//! Teaching decisions over State lent by the shared seam. S5 connects this handle.
use super::{State, TeachingError, Writer};
use jiff::Timestamp;
use jojobot_domain::session::Sid;
use jojobot_domain::teaching::events::Prepared;

/// A writer-bound handle with no teaching State, log cursor or recovery lane.
#[derive(Clone)]
pub struct Handle {
    writer: Writer,
}

impl Handle {
    pub fn new(writer: Writer) -> Self {
        Self { writer }
    }

    /// Prepare inside this writer's job; publish the answer only after its
    /// events commit through the shared seam.
    pub fn first_contact(
        &self,
        state: &State,
        sid: &Sid,
        domain: &str,
        at: Timestamp,
    ) -> Result<Prepared<bool>, TeachingError> {
        self.inside()?;
        state
            .first_contact(&super::run(sid), domain, at)
            .map_err(|error| TeachingError::Refused(error.to_string()))
    }

    /// Prepare a clear against the same lent State, without publishing it.
    pub fn forget(&self, state: &State, sid: &Sid) -> Result<Prepared<()>, TeachingError> {
        self.inside()?;
        Ok(state.forget(&super::run(sid)))
    }

    fn inside(&self) -> Result<(), TeachingError> {
        if !self.writer.inside() {
            return Err(TeachingError::Refused(
                "teaching must be prepared inside its writer".into(),
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jojobot_domain::teaching::events::{RunId, TeachingEvent};

    fn at() -> Timestamp {
        "2026-11-01T00:00:00Z".parse().unwrap()
    }

    #[tokio::test]
    async fn teaching_handle_prepares_only_in_its_own_writer() {
        let writer = Writer::default();
        let handle = Handle::new(writer.clone());
        let other = Handle::new(Writer::default());
        let sid = Sid("alpha".into());
        assert!(matches!(
            handle.first_contact(&State::default(), &sid, "claims", at()),
            Err(TeachingError::Refused(_))
        ));
        assert!(matches!(
            handle.forget(&State::default(), &sid),
            Err(TeachingError::Refused(_))
        ));
        writer
            .run(async move {
                let state = State::default();
                assert!(other.first_contact(&state, &sid, "claims", at()).is_err());
                assert!(other.forget(&state, &sid).is_err());
                assert!(
                    handle
                        .first_contact(&state, &sid, "claims", at())
                        .unwrap()
                        .answer
                );
                assert!(handle.forget(&state, &sid).unwrap().events.is_empty());
            })
            .await;
    }

    #[tokio::test]
    async fn teaching_handle_plans_follow_the_lent_state_without_publishing() {
        let writer = Writer::default();
        let handle = Handle::new(writer.clone());
        let clone = handle.clone();
        writer
            .run(async move {
                let sid = Sid("alpha".into());
                let run = RunId("alpha".into());
                let other = RunId("beta".into());
                let mut state = State::default();
                let plan = handle.first_contact(&state, &sid, "claims", at()).unwrap();
                assert!(plan.answer);
                assert_eq!(
                    plan.events,
                    [TeachingEvent::Recorded {
                        run: run.clone(),
                        domain: "claims".into(),
                        taught_at: at()
                    }]
                );
                assert_eq!(state, State::default(), "preparing publishes nothing");
                assert_eq!(
                    clone.first_contact(&state, &sid, "claims", at()).unwrap(),
                    plan
                );
                for event in &plan.events {
                    state.apply(event);
                }
                let duplicate = clone.first_contact(&state, &sid, "claims", at()).unwrap();
                assert!(!duplicate.answer);
                assert!(duplicate.events.is_empty());
                state.apply(&TeachingEvent::Recorded {
                    run: other.clone(),
                    domain: "claims".into(),
                    taught_at: at(),
                });
                let before = state.clone();
                let clear = clone.forget(&state, &sid).unwrap();
                assert_eq!(clear.events, [TeachingEvent::Cleared { run: run.clone() }]);
                assert_eq!(state, before, "preparing a clear publishes nothing");
                for event in &clear.events {
                    state.apply(event);
                }
                assert!(!state.has_contact(&run, "claims"));
                assert!(state.has_contact(&other, "claims"));
                assert!(handle.forget(&state, &sid).unwrap().events.is_empty());
                assert!(
                    handle
                        .first_contact(&state, &sid, "claims", at())
                        .unwrap()
                        .answer
                );
            })
            .await;
    }

    #[tokio::test]
    async fn teaching_handle_keeps_the_domain_character_limit() {
        let writer = Writer::default();
        let handle = Handle::new(writer.clone());
        writer
            .run(async move {
                let state = State::default();
                let sid = Sid("alpha".into());
                assert!(
                    handle
                        .first_contact(&state, &sid, &"é".repeat(64), at())
                        .unwrap()
                        .answer
                );
                assert!(matches!(
                    handle.first_contact(&state, &sid, &"é".repeat(65), at()),
                    Err(TeachingError::Refused(_))
                ));
                assert_eq!(state, State::default());
            })
            .await;
    }
}
