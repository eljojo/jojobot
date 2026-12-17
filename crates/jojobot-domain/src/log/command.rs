//! **One entry for a write of any log family**: the writer's queue, the event envelope
//! and what a call decided. A family keeps its own events, State and submit.

use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use jiff::Timestamp;

use super::claims::{Serial, job};
use super::projection::{FamilyPort, FamilyView, Member};
use super::watch::{End, Operation, Rail, Watched};
use super::{Event, LogError, RequestId, RunId};
use crate::actor::Actor;
use crate::request::{self, Reservation};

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
            part: None,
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
            part: self.part.clone(),
            occurred_at: self.occurred_at,
            written_at: self.written_at,
            imported_source_time: self.imported_source_time,
            ..Event::new(kind, version, self.actor.clone(), payload)
        }
    }
}

/// The envelopes of one call's payloads, and the request it took. The actor is the
/// job's, else the request's bot, else the engine's.
pub fn enveloped<P>(
    payloads: Vec<P>,
    run: Option<String>,
    at: Timestamp,
) -> (Vec<Event<P>>, Option<Reservation>) {
    let held = request::take();
    let actor = job::current().map(|job| job.actor).unwrap_or_else(|| {
        held.as_ref().map_or_else(
            || Actor::System("jojobot".into()),
            |held| Actor::Bot(held.request().bot.clone()),
        )
    });
    let request = held
        .as_ref()
        .map(|held| RequestId(held.request().id.as_str().into()));
    let part = held
        .as_ref()
        .and_then(|held| held.part().map(str::to_string));
    let events = payloads
        .into_iter()
        .map(|payload| Event {
            run: run.clone().map(RunId),
            request: request.clone(),
            part: part.clone(),
            written_at: Some(at),
            ..Event::new("", 0, Some(actor.clone()), payload)
        })
        .collect();
    (events, held)
}

/// **A family's one door to the log**: a read of the State the writer holds, and a write
/// that settles, decides over the State, and submits one batch in the writer's queue.
#[derive(Clone)]
pub struct Log {
    pub(super) port: Arc<dyn FamilyPort>,
    serial: Option<Serial>,
    family: &'static str,
    pub(super) watched: Watched,
}

impl Log {
    pub fn new(port: Arc<dyn FamilyPort>, family: &'static str) -> Self {
        Log {
            port,
            serial: None,
            family,
            watched: Watched::default(),
        }
    }

    pub fn serialised_by(mut self, serial: Serial) -> Self {
        self.serial = Some(serial);
        self
    }

    /// Tell `watched` too of each read and write, in this door and in every door taken from it.
    pub fn watched_by(mut self, watched: Watched) -> Self {
        self.watched = self.watched.and(watched);
        self
    }

    /// The same port, queue and watcher, answering for another family.
    pub(super) fn for_family(&self, family: &'static str) -> Self {
        Log {
            family,
            ..self.clone()
        }
    }

    /// Ask the State once; `None` when the writer cannot lend it.
    pub fn read<T>(&self, read: impl FnOnce(FamilyView<'_>) -> T) -> Option<T> {
        let started = Instant::now();
        let answer = self.ask(read);
        let end = match &answer {
            Some(_) => End::Ok,
            None => End::StoreError,
        };
        self.watched
            .ended(Rail::of_family(self.family), Operation::Read, end, started);
        answer
    }

    /// [`Log::read`] for a caller that writes when the State alone does not answer. The read
    /// is told to the watcher when it answers; when it does not, the write is told for both.
    /// A preparation error keeps the write's refusal observation without entering its queue.
    pub fn read_or_write<T, E>(
        &self,
        read: impl FnOnce(FamilyView<'_>) -> Option<Result<T, E>>,
    ) -> Option<Result<T, E>> {
        let started = Instant::now();
        let answer = self.ask(read).flatten();
        if let Some(result) = &answer {
            let (operation, end) = match result {
                Ok(_) => (Operation::Read, End::Ok),
                Err(_) => (Operation::Write, End::Refused),
            };
            self.watched
                .ended(Rail::of_family(self.family), operation, end, started);
        }
        answer
    }

    /// [`Log::read`], told to no watcher: the read a write decides over is part of the write,
    /// and the log position is no read of a family.
    pub(super) fn ask<T>(&self, read: impl FnOnce(FamilyView<'_>) -> T) -> Option<T> {
        let mut read = Some(read);
        let mut answer = None;
        self.port.lend(&mut |view| {
            answer = Some(read.take().expect("the State is lent once")(view));
        });
        answer
    }

    /// **Refuse a door that was built wrongly**: its port has to run in the writer's queue and
    /// the door holds none. The store would refuse such a call from inside, so it is refused
    /// here, before the port is asked anything.
    pub(super) fn has_its_writer(&self) -> Result<(), LogError> {
        if self.serial.is_none() && self.port.needs_the_writer() {
            return Err(LogError::Store(format!(
                "the {} handle has no writer: build it with serialised_by",
                self.family
            )));
        }
        Ok(())
    }

    /// Run `work` in this door's queue.
    pub(super) async fn serially<T: Send + 'static>(
        &self,
        work: impl Future<Output = T> + Send + 'static,
    ) -> T {
        serially(self.serial.as_ref(), work).await
    }

    /// Decide over the State and append what was decided. `prepare` answers with the events
    /// and, besides the call's answer, the receipt text the request ledger keeps. The watcher
    /// is told the whole time the caller waited, the wait for the writer's queue included.
    pub async fn execute<E, T, Er>(
        &self,
        run: Option<String>,
        at: Timestamp,
        member: fn(Event<E>) -> Member,
        prepare: impl FnOnce(FamilyView<'_>) -> Result<Prepared<E, (T, String)>, Er> + Send + 'static,
    ) -> Result<T, Er>
    where
        E: Send + 'static,
        T: Send + 'static,
        Er: From<LogError> + Send + 'static,
    {
        let started = Instant::now();
        // Boxed, so the caller's future does not hold `prepare` a second time.
        let (end, answer) = Box::pin(self.decide_and_submit(run, at, member, prepare)).await;
        self.watched
            .ended(Rail::of_family(self.family), Operation::Write, end, started);
        answer
    }

    /// [`Log::execute`]'s work, and how it ended for the watcher.
    async fn decide_and_submit<E, T, Er>(
        &self,
        run: Option<String>,
        at: Timestamp,
        member: fn(Event<E>) -> Member,
        prepare: impl FnOnce(FamilyView<'_>) -> Result<Prepared<E, (T, String)>, Er> + Send + 'static,
    ) -> (End, Result<T, Er>)
    where
        E: Send + 'static,
        T: Send + 'static,
        Er: From<LogError> + Send + 'static,
    {
        fn failed<T, Er: From<LogError>>(error: LogError) -> (End, Result<T, Er>) {
            (End::of_log_error(&error), Err(error.into()))
        }
        let family = self.family;
        if let Err(error) = self.has_its_writer() {
            return failed(error);
        }
        let me = self.clone();
        let work = async move {
            if let Err(error) = me.port.settle().await {
                return failed(error);
            }
            let prepared = match me.ask(prepare) {
                Some(Ok(prepared)) => prepared,
                Some(Err(refused)) => return (End::Refused, Err(refused)),
                None => {
                    return failed(LogError::Store(format!(
                        "the {family} State is not available"
                    )));
                }
            };
            let (answer, landed) = prepared.answer;
            if prepared.events.is_empty() {
                return (End::Ok, Ok(answer));
            }
            let (events, reservation) = enveloped(prepared.events, run, at);
            let members = events.into_iter().map(member).collect();
            match me
                .port
                .submit(reservation.map(|held| (held, landed)), members, at)
                .await
            {
                Ok(()) => (End::Ok, Ok(answer)),
                Err(error) => failed(error),
            }
        };
        self.serially(work).await
    }
}

#[cfg(test)]
mod tests;
