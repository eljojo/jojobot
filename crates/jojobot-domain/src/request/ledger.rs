//! The request ledger over the one writer's State and log.

use super::events::{Commit, LedgerEvent, Request as Filed, State};
use super::{KEPT_FOR, PartRow, Receipt, RequestError, RequestId, Stored};
use crate::clock::Clock;
use crate::log::claims::Serial;
use crate::log::projection::{FamilyPort, Member};
use crate::log::watch::{End, Operation, Rail, Watched};
use crate::memory::{EntityId, MemoryError};
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// A cheap handle on the ledger shared by the write families.
#[derive(Clone)]
pub struct Ledger {
    port: Arc<dyn FamilyPort>,
    clock: Clock,
    serial: Option<Serial>,
    watched: Watched,
    #[cfg(any(test, feature = "testing"))]
    last_fill: Arc<Mutex<Option<Receipt>>>,
    #[cfg(any(test, feature = "testing"))]
    refusal: Arc<Mutex<Option<String>>>,
}

impl Ledger {
    pub fn over_log(port: Arc<dyn FamilyPort>, clock: Clock) -> Self {
        Self {
            port,
            clock,
            serial: None,
            watched: Watched::default(),
            #[cfg(any(test, feature = "testing"))]
            last_fill: Arc::new(Mutex::new(None)),
            #[cfg(any(test, feature = "testing"))]
            refusal: Arc::new(Mutex::new(None)),
        }
    }
    pub fn serialised_by(mut self, serial: Serial) -> Self {
        self.serial = Some(serial);
        self
    }
    /// Tell `watched` of each lookup, parts read, fill and finish.
    pub fn watched_by(mut self, watched: Watched) -> Self {
        self.watched = watched;
        self
    }
    pub fn on_clock(mut self, clock: Clock) -> Self {
        self.clock = clock;
        self
    }

    async fn run<T: Send + 'static, E: From<MemoryError> + Send + 'static>(
        &self,
        work: impl Future<Output = Result<T, E>> + Send + 'static,
    ) -> Result<T, E> {
        let Some(serial) = &self.serial else {
            if self.port.needs_the_writer() {
                return Err(
                    MemoryError::Store("the ledger handle holds no writer runner".into()).into(),
                );
            }
            return work.await;
        };
        let answer = Arc::new(Mutex::new(None));
        let put = answer.clone();
        serial(Box::pin(async move {
            let result = work.await;
            *put.lock().expect("the ledger answer") = Some(result);
        }))
        .await;
        answer
            .lock()
            .expect("the ledger answer")
            .take()
            .expect("the writer ran the ledger call")
    }

    /// [`Ledger::run`], told to the watcher as `operation`.
    async fn watch<T: Send + 'static>(
        &self,
        operation: Operation,
        work: impl Future<Output = Result<T, RequestError>> + Send + 'static,
    ) -> Result<T, RequestError> {
        let started = Instant::now();
        let answer = self.run(work).await;
        let end = match &answer {
            Ok(_) => End::Ok,
            Err(RequestError::Store(_) | RequestError::Indeterminate) => End::StoreError,
            Err(RequestError::Invalid(_)) => End::Refused,
        };
        self.watched
            .ended(Some(Rail::Requests), operation, end, started);
        answer
    }

    fn read<T>(&self, read: impl FnOnce(&State) -> T) -> Result<T, RequestError> {
        let mut read = Some(read);
        let mut answer = None;
        self.port.lend(&mut |view| {
            answer = Some(read.take().expect("one ledger read")(view.ledger));
        });
        answer
            .ok_or_else(|| RequestError::Store("the writer's ledger State is not readable".into()))
    }

    fn actor(&self, bot: &EntityId) -> Result<Option<crate::log::ObjectId>, RequestError> {
        let mut actor = None;
        if !self
            .port
            .lend_claims(&mut |state| actor = state.wearer_of(bot.as_str()).cloned())
        {
            return Err(RequestError::Store(
                "the claims state is not readable, so a bot's identity cannot be served".into(),
            ));
        }
        Ok(actor)
    }

    async fn append(&self, events: Vec<LedgerEvent>) -> Result<(), RequestError> {
        self.port
            .submit(
                None,
                events.into_iter().map(Member::Ledger).collect(),
                self.clock.now(),
            )
            .await
            .map_err(failed)
    }

    pub async fn lookup(
        &self,
        bot: &EntityId,
        id: &RequestId,
    ) -> Result<Option<Stored>, RequestError> {
        let (me, bot, id) = (self.clone(), bot.clone(), id.clone());
        self.watch(Operation::Lookup, async move {
            me.port.settle().await.map_err(failed)?;
            let Some(actor) = me.actor(&bot)? else {
                return Ok(None);
            };
            me.read(|state| {
                state
                    .lookup(
                        &actor,
                        &crate::log::RequestId(id.as_str().into()),
                        me.clock.now(),
                    )
                    .map(|commit| Stored {
                        verb: commit.request.verb.clone(),
                        digest: commit.request.digest.clone(),
                        landed: commit.landed.clone(),
                        receipt: commit.receipt.clone(),
                    })
            })
        })
        .await
    }

    pub async fn parts(
        &self,
        bot: &EntityId,
        id: &RequestId,
    ) -> Result<Vec<PartRow>, RequestError> {
        let (me, bot, id) = (self.clone(), bot.clone(), id.clone());
        self.watch(Operation::Parts, async move {
            me.port.settle().await.map_err(failed)?;
            let Some(actor) = me.actor(&bot)? else {
                return Ok(Vec::new());
            };
            me.read(|state| {
                state
                    .parts(
                        &actor,
                        &crate::log::RequestId(id.as_str().into()),
                        me.clock.now(),
                    )
                    .into_iter()
                    .map(|part| PartRow {
                        key: Some(part.request.key.clone()),
                        part: part.name.clone(),
                        verb: part.request.verb.clone(),
                        digest: part.request.digest.clone(),
                        recorded: part.recorded.clone(),
                    })
                    .collect()
            })
        })
        .await
    }

    pub async fn fill(&self, request: &Receipt, receipt: &str) -> Result<(), RequestError> {
        #[cfg(any(test, feature = "testing"))]
        {
            *self.last_fill.lock().expect("the ledger receipt") = Some(request.clone());
        }
        let (me, request, receipt) = (self.clone(), request.clone(), receipt.to_owned());
        self.watch(Operation::Fill, async move {
            me.port.settle().await.map_err(failed)?;
            let Some(key) = request.key else {
                return Ok(());
            };
            if !me.read(|state| {
                state
                    .request(&key)
                    .is_some_and(|held| held.committed.is_some())
            })? {
                return Ok(());
            }
            me.append(vec![LedgerEvent::RequestReceiptRecorded { key, receipt }])
                .await
        })
        .await
    }

    pub async fn finish(&self, request: &Receipt, receipt: &str) -> Result<(), RequestError> {
        let (me, request, receipt) = (self.clone(), request.clone(), receipt.to_owned());
        self.watch(Operation::Finish, async move {
            me.port.settle().await.map_err(failed)?;
            let Some(key) = request.key else {
                return Ok(());
            };
            let now = me.clock.now();
            let Some((parts, spent)) = me.read(|state| {
                let held = state.request(&key)?;
                let mut parts: Vec<_> = held
                    .parts
                    .values()
                    .filter(|part| part.expires_at >= now)
                    .collect();
                parts.sort_by(|a, b| (a.written_at, &a.name).cmp(&(b.written_at, &b.name)));
                Some((
                    parts
                        .into_iter()
                        .map(|part| part.name.clone())
                        .collect::<Vec<_>>(),
                    held.committed.is_some(),
                ))
            })?
            else {
                return Ok(());
            };
            if !spent && parts.is_empty() {
                return Ok(());
            }
            if spent {
                return me
                    .append(vec![LedgerEvent::RequestReceiptRecorded { key, receipt }])
                    .await;
            }
            let names = parts
                .iter()
                .map(|name| format!("{name:?}"))
                .collect::<Vec<_>>()
                .join(",");
            me.append(vec![LedgerEvent::RequestCompleted {
                commit: Commit {
                    request: Filed {
                        key,
                        verb: request.request.verb,
                        digest: request.request.digest,
                    },
                    landed: format!("{{\"parts\":[{names}]}}"),
                    receipt: Some(receipt),
                    written_at: now,
                    expires_at: now + KEPT_FOR,
                },
                required_parts: parts,
            }])
            .await
        })
        .await
    }

    #[cfg(any(test, feature = "testing"))]
    pub fn last_fill(&self) -> Option<Receipt> {
        self.last_fill.lock().expect("the ledger receipt").clone()
    }

    #[cfg(any(test, feature = "testing"))]
    pub async fn expire_for_test(&self, receipt: &Receipt) {
        let me = self.clone();
        let key = receipt
            .key
            .clone()
            .expect("a log receipt has its generation");
        self.run(async move {
            me.port.settle().await.map_err(failed)?;
            me.append(vec![LedgerEvent::RequestExpired { key }]).await
        })
        .await
        .expect("the request expires through the log");
    }
}

#[cfg(any(test, feature = "testing"))]
#[async_trait::async_trait]
impl crate::request::testing::SpendRequests for Ledger {
    async fn spend(
        &self,
        reservation: crate::request::Reservation,
        landed: String,
    ) -> Result<(), MemoryError> {
        let me = self.clone();
        // The fake mail and session rails use the same log submission as claims.
        let result = self
            .run(async move {
                if let Err(error) = me.port.settle().await {
                    reservation.failed();
                    return Err(error.into());
                }
                me.port
                    .submit(Some((reservation, landed)), Vec::new(), me.clock.now())
                    .await
                    .map_err(MemoryError::from)
            })
            .await;
        *self.refusal.lock().expect("the ledger refusal") = match &result {
            Err(MemoryError::Refused(words)) => Some(words.clone()),
            _ => None,
        };
        result
    }

    fn take_refusal(&self) -> Option<String> {
        self.refusal.lock().expect("the ledger refusal").take()
    }
}

fn failed(error: impl Into<MemoryError>) -> RequestError {
    match error.into() {
        MemoryError::Indeterminate => RequestError::Indeterminate,
        other => RequestError::Store(other.to_string()),
    }
}

impl From<MemoryError> for RequestError {
    fn from(error: MemoryError) -> Self {
        failed(error)
    }
}
