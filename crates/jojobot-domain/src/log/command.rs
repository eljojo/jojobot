//! **What every write shares**: the writer's queue, the event envelope and what a call decided.

use std::future::Future;
use std::sync::{Arc, Mutex};

use super::Event;
use super::claims::Serial;
use crate::actor::Actor;

/// What a call decided: the events to append, possibly none, and its answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prepared<E, T> {
    pub events: Vec<E>,
    pub answer: T,
}

impl<E, T> Prepared<E, T> {
    pub fn nothing(answer: T) -> Self {
        Prepared {
            events: Vec::new(),
            answer,
        }
    }
}

/// Run `work` in the writer's queue, or in place when there is none.
pub async fn serially<T: Send + 'static>(
    serial: Option<&Serial>,
    work: impl Future<Output = T> + Send + 'static,
) -> T {
    let work = Box::pin(work); // the caller's future holds a pointer, not the work
    let Some(serial) = serial else {
        return work.await;
    };
    let slot = Arc::new(Mutex::new(None));
    let put = Arc::clone(&slot);
    serial(Box::pin(async move {
        *put.lock().expect("the answer slot") = Some(work.await);
    }))
    .await;
    let answer = slot.lock().expect("the answer slot").take();
    answer.expect("the writer ran the work it was given")
}

impl<P> Event<P> {
    /// **The one constructor of an envelope.** `kind` and `version` are what the event
    /// is called in memory; the codec of its family writes the stored ones. What is not
    /// named here (the run, the request, the moments) is empty until the caller sets it.
    pub fn new(kind: &str, version: u32, actor: Option<Actor>, payload: P) -> Self {
        Event {
            event_kind: kind.to_string(),
            meaning_version: version,
            actor,
            run: None,
            session_card: None,
            request: None,
            occurred_at: None,
            written_at: None,
            imported_source_time: None,
            payload,
        }
    }

    /// The same envelope around the stored form of its payload, under the kind and the
    /// version a codec writes.
    pub fn stored_as<Q>(&self, kind: &str, version: u32, payload: Q) -> Event<Q> {
        Event {
            run: self.run.clone(),
            session_card: self.session_card.clone(),
            request: self.request.clone(),
            occurred_at: self.occurred_at,
            written_at: self.written_at,
            imported_source_time: self.imported_source_time,
            ..Event::new(kind, version, self.actor.clone(), payload)
        }
    }
}

#[cfg(test)]
mod tests;
