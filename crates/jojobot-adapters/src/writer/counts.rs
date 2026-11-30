//! Coalesced accounting for the one writer. S5 connects this handle to the seam.
use super::Writer;
use jiff::civil::Date;
use jojobot_domain::log::RunId;
use jojobot_domain::log::sessions::{self, Prepared, SessionEvent, State, UsageKey};
use jojobot_domain::session::SessionError;
use std::collections::BTreeMap;
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The maximum idle interval between count batches.
pub const TICK: Duration = Duration::from_secs(60);

#[derive(Clone, Default)]
struct Counts {
    calls: BTreeMap<UsageKey, u64>,
    served: BTreeMap<(RunId, Date), u64>,
}
#[derive(Default)]
struct Pending {
    counts: Counts,
    reserved: bool,
}
#[derive(Default)]
pub(super) struct Buffer(Mutex<Pending>);

/// A handle to pending increments, not another sessions State.
#[derive(Clone)]
pub struct Handle {
    writer: Writer,
}

impl Handle {
    pub(super) fn new(writer: Writer) -> Self {
        Self { writer }
    }

    /// This submits no job and waits on no store. The owner is a permanent id.
    pub fn count(&self, key: UsageKey) -> Result<(), SessionError> {
        if jojobot_domain::usage::CallOutcome::from_tokens(
            &key.outcome,
            key.fix_by.as_deref().unwrap_or(""),
            key.code.as_deref().unwrap_or(""),
        )
        .is_none()
        {
            return Err(SessionError::Refused("invalid usage outcome".into()));
        }
        let mut held = self.writer.0.counts.0.lock().expect("pending counts lock");
        let count = held.counts.calls.entry(key).or_default();
        *count = count
            .checked_add(1)
            .ok_or_else(|| SessionError::Refused("pending calls overflow".into()))?;
        Ok(())
    }
    pub fn served(&self, run: RunId, day: Date, chars: u64) -> Result<(), SessionError> {
        if chars == 0 {
            return Ok(());
        }
        let mut held = self.writer.0.counts.0.lock().expect("pending counts lock");
        let count = held.counts.served.entry((run, day)).or_default();
        *count = count
            .checked_add(chars)
            .ok_or_else(|| SessionError::Refused("pending serving overflow".into()))?;
        Ok(())
    }
    pub fn has_pending(&self) -> bool {
        let held = self.writer.0.counts.0.lock().expect("pending counts lock");
        !held.counts.calls.is_empty() || !held.counts.served.is_empty()
    }

    /// Prepare counts first, then a write or count read against their result.
    /// The writer lends state; this handle never retains it. Seal these events
    /// in the ordinary batch and acknowledge after commit. Drop leaves a retry.
    pub fn prepare<T>(
        &self,
        state: &State,
        decide: impl FnOnce(&State) -> Result<Prepared<T>, SessionError>,
    ) -> Result<Counted<T>, SessionError> {
        if !self.writer.inside() {
            return Err(SessionError::Refused(
                "counts must be prepared inside their writer".into(),
            ));
        }
        let included = {
            let mut held = self.writer.0.counts.0.lock().expect("pending counts lock");
            if held.reserved {
                return Err(SessionError::Refused(
                    "a count batch is already awaiting its outcome".into(),
                ));
            }
            held.reserved = true;
            held.counts.clone()
        };
        let mut plan = Counted {
            owner: self.clone(),
            included: Some(included),
            events: Vec::new(),
            answer: None,
        };
        let included = plan
            .included
            .as_ref()
            .expect("the plan reserves its counts");
        let mut preview = state.clone();
        for (key, increments) in &included.calls {
            let prepared = sessions::prepare_usage(&preview, key.clone(), *increments)?;
            apply(&mut preview, &prepared.events)?;
            plan.events.extend(prepared.events);
        }
        for ((run, day), chars) in &included.served {
            let prepared = sessions::prepare_served(&preview, run, *day, *chars)?;
            apply(&mut preview, &prepared.events)?;
            plan.events.extend(prepared.events);
        }
        let decided = decide(&preview)?;
        apply(&mut preview, &decided.events)?;
        plan.events.extend(decided.events);
        plan.answer = Some(decided.answer);
        Ok(plan)
    }

    /// The serving assembly supplies the one-seam seal operation. Tick and
    /// final flush run as jobs of this writer. Close request admission before
    /// ending stop. The final flush closes writer admission when queued. Finish
    /// the writer only after a successful drain; an error leaves pending counts
    /// available for retry while normal admission stays closed.
    pub async fn run<F, Fut>(
        &self,
        stop: impl Future<Output = ()>,
        seal: F,
    ) -> Result<(), SessionError>
    where
        F: Fn(Handle) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<(), SessionError>> + Send + 'static,
    {
        let seal = Arc::new(seal);
        tokio::pin!(stop);
        let mut ticks = tokio::time::interval_at(tokio::time::Instant::now() + TICK, TICK);
        ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                () = &mut stop => return self.flush(seal, true).await,
                _ = ticks.tick() => {
                    if let Err(error) = self.flush(seal.clone(), false).await {
                        tracing::warn!(%error, "pending session counts could not be sealed");
                    }
                },
            }
        }
    }
    async fn flush<F, Fut>(&self, seal: Arc<F>, final_drain: bool) -> Result<(), SessionError>
    where
        F: Fn(Handle) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<(), SessionError>> + Send + 'static,
    {
        let handle = self.clone();
        let work = async move {
            if !handle.has_pending() {
                return Ok(());
            }
            seal(handle).await
        };
        if final_drain {
            self.writer.close_and_run(work).await
        } else {
            self.writer.run(work).await
        }
    }
}

fn apply(state: &mut State, events: &[SessionEvent]) -> Result<(), SessionError> {
    for event in events {
        state
            .apply(event)
            .map_err(|error| SessionError::Unreadable {
                what: error.to_string(),
            })?;
    }
    Ok(())
}

/// A single reservation. Increments accepted after preparation remain pending.
pub struct Counted<T> {
    owner: Handle,
    included: Option<Counts>,
    pub events: Vec<SessionEvent>,
    answer: Option<T>,
}
impl<T> Counted<T> {
    pub fn answer(&self) -> &T {
        self.answer.as_ref().expect("the plan has an answer")
    }
    pub fn committed(mut self) -> T {
        self.acknowledge();
        self.answer.take().expect("the plan has an answer")
    }
    /// Never retry counts whose batch may have committed. The seam settles
    /// that batch before its next use; accounting does not duplicate it.
    pub fn unknown(mut self) {
        self.acknowledge();
    }
    fn acknowledge(&mut self) {
        let counts = self.included.take().expect("a plan is acknowledged once");
        let mut held = self
            .owner
            .writer
            .0
            .counts
            .0
            .lock()
            .expect("pending counts lock");
        for (key, n) in counts.calls {
            let count = held
                .counts
                .calls
                .get_mut(&key)
                .expect("reserved call count");
            *count -= n;
            if *count == 0 {
                held.counts.calls.remove(&key);
            }
        }
        for (key, n) in counts.served {
            let count = held
                .counts
                .served
                .get_mut(&key)
                .expect("reserved served count");
            *count -= n;
            if *count == 0 {
                held.counts.served.remove(&key);
            }
        }
        held.reserved = false;
    }
}
impl<T> Drop for Counted<T> {
    fn drop(&mut self) {
        if self.included.is_some() {
            self.owner
                .writer
                .0
                .counts
                .0
                .lock()
                .expect("pending counts lock")
                .reserved = false;
        }
    }
}
#[cfg(test)]
mod tests;
