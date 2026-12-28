//! Two acts in one save, as the cases that hold a rule across both ask for them.

use super::*;
use crate::memory::EntityPatch;

impl Writes {
<<<<<<< aaac18b7bf
    /// **A thing made with its first claim**, and what is written with it, in one append.
    pub async fn add_entity_with_first_claim(
        &self,
        new: NewEntity,
        first: NewFact,
    ) -> Result<Guarded<(Entity, Fact)>, MemoryError> {
        let made = self.made(new, Some(first)).await;
        answered(made.map(|(entity, fact)| (entity, fact.expect("a claim was sent"))))
||||||| edb7deb7bf
=======
    /// A thing put away.
    pub async fn archive_entity(
        &self,
        id: &EntityId,
        reason: &str,
        session: Option<&str>,
    ) -> Result<Entity, MemoryError> {
        let (id, reason) = (id.clone(), reason.to_string());
        self.decide(by(None), session.map(str::to_string), move |turn| {
            let archived = turn.archive(&id, &reason)?;
            let landed = landed(Some(&archived.id), None);
            Ok((archived, landed))
        })
        .await
    }

    /// A thing brought back.
    pub async fn restore_entity(
        &self,
        id: &EntityId,
        history: Option<&crate::memory::restore_history::RestoreHistory>,
        session: Option<&str>,
    ) -> Result<(Entity, crate::memory::Archived, Option<Fact>), MemoryError> {
        let (id, history) = (id.clone(), history.cloned());
        self.decide(by(None), session.map(str::to_string), move |turn| {
            let mut restored = turn.restore(&id, history.as_ref())?;
            restored.1.reason = mention::rendered_reason_in(&turn.now, &restored.1.reason)?;
            let landed = landed(Some(&restored.0.id), restored.2.as_ref());
            Ok((restored, landed))
        })
        .await
>>>>>>> 7fc296b069
    }

    /// A thing's metadata edited.
    pub async fn update_entity(
        &self,
        handle: &EntityId,
        patch: EntityPatch,
    ) -> Result<Guarded<Entity>, MemoryError> {
        let (handle, run) = (handle.clone(), patch.session.clone());
        let edited = self.decide(by(None), run, move |turn| {
            let entity = turn.relabel(&handle, &patch)?;
            let landed = landed(Some(&entity.id), None);
            Ok((entity, landed))
        });
        answered(edited.await)
    }

    /// A thing's metadata edited and a claim about it, as one append.
    pub async fn update_entity_with_claim(
        &self,
        handle: &EntityId,
        patch: EntityPatch,
        claim: NewFact,
    ) -> Result<Guarded<(Entity, Fact)>, MemoryError> {
        let handle = handle.clone();
        let run = patch.session.clone().or_else(|| claim.session.clone());
        let edited = self.decide(by(Some(&claim)), run, move |turn| {
            if claim.subject != handle {
                let why = format!("the claim is about {}, not {handle}", claim.subject);
                return Err(MemoryError::InvalidFact(why));
            }
            let entity = match patch.edits_a_label() {
                true => turn.relabel(&handle, &patch)?,
                false => turn.thing(&handle)?,
            };
            let record = turn.capture(claim)?;
            let fact = turn.fact(&record)?;
            let landed = landed(Some(&entity.id), Some(&fact));
            Ok(((entity, fact), landed))
        });
        answered(edited.await)
    }

    /// A claim taken back and another written, as one append.
    pub async fn retract_with_claim(
        &self,
        address: &FactAddress,
        reason: Option<&str>,
        date: Date,
        caller: &EntityId,
        session: Option<&str>,
        claim: NewFact,
    ) -> Result<Guarded<(Retraction, Fact)>, MemoryError> {
        let (address, reason) = (address.clone(), reason.map(str::to_string));
        let by = job::current().map_or_else(|| Actor::Bot(caller.clone()), |job| job.actor);
        let both = self.decide(by, session.map(str::to_string), move |turn| {
            let (retracted, record) = turn.retract(&address, reason.as_deref(), date)?;
            let claimed = turn.capture(claim)?;
            let retraction = Retraction {
                retracted: turn.fact(&retracted)?,
                record: turn.fact(&record)?,
            };
            let landed = crate::request::claim_landed(&address.to_string(), None);
            Ok(((retraction, turn.fact(&claimed)?), landed))
        });
        answered(both.await)
    }

    /// Whether `new` would be taken, with nothing saved.
    pub async fn check_capture(&self, new: NewFact) -> Result<(), MemoryError> {
        const CHECKED: &str = "checked";
        let checked = self.decide(by(Some(&new)), new.session.clone(), move |turn| {
            turn.capture(new)?;
            turn.starts_still_fit()?;
            Err::<((), String), _>(MemoryError::Store(CHECKED.into()))
        });
        match checked.await {
            Err(MemoryError::Store(why)) if why == CHECKED => Ok(()),
            checked => checked,
        }
    }
}

/// What `act` would write over `state`, made by `by` at `at`.
pub fn tried<T>(
    state: &State,
    by: Actor,
    at: Timestamp,
    act: impl FnOnce(&mut Turn<'_>) -> Result<T, MemoryError>,
) -> Result<Vec<ClaimEvent>, MemoryError> {
    let held = crate::log::projection::State {
        claims: state.clone(),
        ..Default::default()
    };
    let job = jobless_job(&by);
    let draw = Arc::new(|| crate::handle::draw(KEY_LEN));
    let view = held.family_view(crate::log::Position(0));
    let mut turn = Turn::new(view, by, None, at, job, draw, false);
    act(&mut turn)?;
    Ok(turn
        .change
        .events
        .into_iter()
        .map(|event| event.payload)
        .collect())
}

impl Writes {
    /// **Stamp with a clock a case moves.** The handle reads the clock from `hand` at each
    /// write, so a case that moves the hand between two writes has them stamped on two days.
    pub fn on_a_clock_that_moves(mut self, hand: Arc<std::sync::Mutex<Clock>>) -> Writes {
        self.hand = Some(hand);
        self
    }
}
