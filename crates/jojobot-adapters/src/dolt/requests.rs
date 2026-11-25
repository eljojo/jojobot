//! The ledger of spent request ids. See [`jojobot_domain::request`].
//!
//! **A write spends its id in its own transaction.** The commit that stores the
//! write calls [`claim`] before it commits, and the ledger event for the id goes
//! into the event log in that same transaction. A process that stops before the
//! commit stores neither. A read of the ledger is answered from the state the
//! writer's ledger holds ([`crate::ledger_seam`]); the old tables are not read
//! or written after the writer opened it.
//!
//! **A row is keyed by the permanent identity of the bot**, found the way every
//! other lookup finds it: the entity's badge, or its id when it holds none, and a
//! former handle resolves through the badge it belonged to. A rename moves the
//! handle and leaves the key.

use std::sync::Arc;

use crate::ledger_log::LedgerError;
use crate::ledger_seam::{Pending, Seam};
pub(crate) use crate::writer::sql::commit as commit_native;
use crate::writer::{Writer, owned};
use jojobot_domain::clock::Clock;
use jojobot_domain::log::{ObjectId, RequestId as LogRequestId};
use jojobot_domain::memory::EntityId;
use jojobot_domain::request::events::{self, LedgerEvent, NotSpent, RequestKey};
use jojobot_domain::request::{
    KEPT_FOR, PartRow, Receipt, RequestError, RequestId, Requests, Reservation, Stored, take,
};
use sqlx::{MySql, MySqlPool, Transaction};

/// **A call under an id that another call spent first.** The ledger holds one
/// row for an id, so a call that inserts a second is refused by the store as a
/// key held twice. That is not a rule the caller broke: the id is spent, and the
/// same call sent again finds the row and answers as a repeat. The error says
/// what the store says for a write that collided with another (SQLSTATE `40001`),
/// which every mapper of a store failure already tells apart and answers with a
/// retry.
#[derive(Debug)]
struct SpentByAnother;

impl std::fmt::Display for SpentByAnother {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the request id was spent by another call that committed first")
    }
}

impl std::error::Error for SpentByAnother {}

impl sqlx::error::DatabaseError for SpentByAnother {
    fn message(&self) -> &str {
        "the request id was spent by another call that committed first"
    }

    fn code(&self) -> Option<std::borrow::Cow<'_, str>> {
        Some("40001".into())
    }

    fn as_error(&self) -> &(dyn std::error::Error + Send + Sync + 'static) {
        self
    }

    fn as_error_mut(&mut self) -> &mut (dyn std::error::Error + Send + Sync + 'static) {
        self
    }

    fn into_error(self: Box<Self>) -> Box<dyn std::error::Error + Send + Sync + 'static> {
        self
    }

    fn kind(&self) -> sqlx::error::ErrorKind {
        sqlx::error::ErrorKind::Other
    }
}

/// The ledger of spent ids.
#[derive(Clone)]
pub struct DoltRequests {
    writer: crate::writer::Writer,
    pool: crate::writer::sql::Pool,
    /// The clock a lookup measures the keep window against.
    clock: Clock,
}

impl DoltRequests {
    pub fn new(pool: MySqlPool) -> Self {
        Self {
            writer: crate::writer::Writer::default(),
            pool: pool.into(),
            clock: Clock::default(),
        }
    }

    /// **The ledger, told which clock it measures the keep window with.** The
    /// real one unless the server acts out a day, and the same clock the writes
    /// stamp their rows with.
    pub fn on_clock(mut self, clock: Clock) -> Self {
        self.clock = clock;
        self
    }

    /// Receipt writes use the same owner as the parts they close.
    pub fn with_writer(mut self, writer: crate::writer::Writer) -> Self {
        self.writer = writer;
        self
    }
}

fn ledger_failed(e: LedgerError) -> RequestError {
    match e {
        LedgerError::Indeterminate => RequestError::Indeterminate,
        other => {
            tracing::error!(error = %other, "the request ledger failed");
            RequestError::Store(other.to_string())
        }
    }
}

impl DoltRequests {
    /// **The ledger, open and settled.** Opened on the first call as a job of the
    /// writer (a replay of the log), and brought up to the log again when a commit
    /// left its outcome unknown.
    async fn seam(&self) -> Result<Arc<Seam>, RequestError> {
        if let Some(seam) = self.writer.seam()
            && !seam.behind()
        {
            return Ok(seam);
        }
        let (writer, pool) = (self.writer.clone(), self.pool.clone());
        self.writer
            .run(async move {
                let seam = writer.ensure_seam(&pool).await?;
                seam.settle().await?;
                Ok(seam)
            })
            .await
            .map_err(ledger_failed)
    }

    /// The identity a handle answers to, read from the claims State the seam holds:
    /// the object that answers to the handle now, else the newest one that wore it,
    /// and `None` for a handle nothing ever wore. A merge is not followed: ledger
    /// rows stay filed under the object that spent the id, and the write path reads
    /// the same identity from the entity rows. No read goes to the store.
    async fn actor(&self, bot: &EntityId) -> Result<Option<ObjectId>, RequestError> {
        let seam = self.seam().await?;
        let mut answered = None;
        let readable = seam.read_claims_served(&mut |claims| {
            answered = claims
                .wearer_of(bot.as_str())
                .map(|object| ObjectId(object.0.clone()));
        });
        if !readable {
            return Err(RequestError::Store(
                "the claims state is not readable, so a bot's identity cannot be served".into(),
            ));
        }
        Ok(answered)
    }

    /// Append events to the log as a batch of their own, in a job of the writer,
    /// through the same submit a write's receipt goes through.
    async fn append(&self, events: Vec<LedgerEvent>) -> Result<(), RequestError> {
        let (writer, pool, now) = (self.writer.clone(), self.pool.clone(), self.clock.now());
        self.writer
            .run(async move {
                let seam = writer.ensure_seam(&pool).await?;
                seam.settle().await?;
                seam.submit(events, Vec::new(), now).await
            })
            .await
            .map_err(ledger_failed)
    }
}

#[async_trait::async_trait]
impl Requests for DoltRequests {
    async fn lookup(&self, bot: &EntityId, id: &RequestId) -> Result<Option<Stored>, RequestError> {
        let Some(actor) = self.actor(bot).await? else {
            return Ok(None);
        };
        let seam = self.seam().await?;
        let id = LogRequestId(id.as_str().to_string());
        // **A row older than the keep window is not a spent id**, whether or not a
        // later write has removed it yet: the id answers as a repeat exactly while
        // the ledger keeps it.
        let now = self.clock.now();
        Ok(seam.read(|state| {
            state.lookup(&actor, &id, now).map(|commit| Stored {
                verb: commit.request.verb.clone(),
                digest: commit.request.digest.clone(),
                landed: commit.landed.clone(),
                receipt: commit.receipt.clone(),
            })
        }))
    }

    async fn fill(&self, request: &Receipt, receipt: &str) -> Result<(), RequestError> {
        owned!(
            self,
            this,
            [request = request.clone(), receipt = receipt.to_string()],
            this.fill(&request, &receipt).await
        );
        let seam = self.seam().await?;
        let Some(key) = request.key.clone() else {
            return Ok(());
        };
        // Filling an id nobody spent changes nothing, and appends nothing.
        if !seam.read(|state| {
            state
                .request(&key)
                .is_some_and(|held| held.committed.is_some())
        }) {
            return Ok(());
        }
        self.append(vec![LedgerEvent::RequestReceiptRecorded {
            key,
            receipt: receipt.to_string(),
        }])
        .await
    }

    async fn parts(&self, bot: &EntityId, id: &RequestId) -> Result<Vec<PartRow>, RequestError> {
        let Some(actor) = self.actor(bot).await? else {
            return Ok(Vec::new());
        };
        let seam = self.seam().await?;
        let id = LogRequestId(id.as_str().to_string());
        let now = self.clock.now();
        // **Oldest first, in the order the parts were written**, and the keep
        // window applies as it does to the whole write's row.
        Ok(seam.read(|state| {
            state
                .parts(&actor, &id, now)
                .into_iter()
                .map(|part| PartRow {
                    key: Some(part.request.key.clone()),
                    part: part.name.clone(),
                    verb: part.request.verb.clone(),
                    digest: part.request.digest.clone(),
                    recorded: part.recorded.clone(),
                })
                .collect()
        }))
    }

    async fn finish(&self, request: &Receipt, receipt: &str) -> Result<(), RequestError> {
        owned!(
            self,
            this,
            [request = request.clone(), receipt = receipt.to_string()],
            this.finish(&request, &receipt).await
        );
        let seam = self.seam().await?;
        let Some(key) = request.key.clone() else {
            return Ok(());
        };
        let now = self.clock.now();
        let Some((parts, spent)) = seam.read(|state| {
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
        }) else {
            return Ok(());
        };
        if !spent && parts.is_empty() {
            return Ok(());
        }
        // **One row for one id**: a second finish keeps the row and takes the
        // newer receipt.
        if spent {
            return self
                .append(vec![LedgerEvent::RequestReceiptRecorded {
                    key,
                    receipt: receipt.to_string(),
                }])
                .await;
        }
        let names = parts
            .iter()
            .map(|name| format!("{name:?}"))
            .collect::<Vec<_>>()
            .join(",");
        self.append(vec![LedgerEvent::RequestCompleted {
            commit: events::Commit {
                request: events::Request {
                    key,
                    verb: request.request.verb.clone(),
                    digest: request.request.digest.clone(),
                },
                landed: format!("{{\"parts\":[{names}]}}"),
                receipt: Some(receipt.to_string()),
                written_at: now,
                expires_at: now + KEPT_FOR,
            },
            required_parts: parts,
        }])
        .await
    }
}

/// **The claim a commit holds on the id of the call it is storing.** Empty when
/// the call carries no id.
///
/// Call [`Claim::committed`] after the transaction commits. A claim dropped any
/// other way (the commit failed, or an earlier step returned) leaves the id
/// unspent, because the ledger event went into the same transaction and the
/// transaction did not commit.
pub(crate) struct Claim {
    reservation: Option<Reservation>,
    /// What the store returned for a part, as the event holds it. Empty for the
    /// whole write.
    landed: String,
    /// The ledger event, staged in the transaction of the write.
    pending: Option<Pending>,
    key: Option<RequestKey>,
}

impl Claim {
    pub(crate) fn committed(mut self) {
        if let Some(pending) = self.pending.take() {
            pending.committed();
        }
        if let Some(reservation) = self.reservation.take() {
            reservation.spent_as(
                self.key.take().expect("a staged request has its key"),
                std::mem::take(&mut self.landed),
            );
        }
    }

    /// The COMMIT's outcome is not known. The id stays unspent for this call; the
    /// ledger settles from the log before anything else is built on it.
    fn unknown(mut self) {
        if let Some(pending) = self.pending.take() {
            pending.unknown();
        }
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        if let Some(reservation) = self.reservation.take() {
            reservation.failed();
        }
    }
}

fn ledger(e: LedgerError) -> sqlx::Error {
    sqlx::Error::Protocol(e.to_string())
}

/// **Stage the id's ledger event in the transaction that stores the write**, when
/// the call carries an id. `landed` says what the write returned, as JSON text,
/// and is only built for a call that carries one.
///
/// The ledger is the one the writer opened (see
/// [`crate::writer::Writer::ensure_seam`]); a commit that finds none fails and
/// never writes the old tables.
pub(crate) async fn claim(
    tx: &mut Transaction<'_, MySql>,
    clock: &Clock,
    landed: impl FnOnce() -> String,
) -> Result<Claim, sqlx::Error> {
    let claims = crate::writer::sql::take_emitted();
    let Some(reservation) = take() else {
        // **No id, but the writer may have emitted**: its events are a batch of
        // their own, in this transaction.
        let pending = match claims.is_empty() {
            true => None,
            false => Some(stage_claims(tx, clock, claims).await?),
        };
        return Ok(Claim {
            reservation: None,
            landed: String::new(),
            pending,
            key: None,
        });
    };
    // **Held by the claim from here on**, so every way out of this function that
    // is not the committed write hands the request back (see `Claim`'s drop).
    let mut claim = Claim {
        reservation: Some(reservation),
        landed: String::new(),
        pending: None,
        key: None,
    };
    let seam = Writer::current()
        .and_then(|writer| writer.seam())
        .ok_or_else(|| {
            sqlx::Error::Protocol(
                "the request ledger is not open on this writer; a write that carries a request \
                 id cannot commit without it"
                    .into(),
            )
        })?;
    if seam.behind() {
        seam.settle().await.map_err(ledger)?;
    }
    let now = clock.now();
    let whole_write = claim
        .reservation
        .as_ref()
        .expect("the claim was just made with one")
        .part()
        .is_none();
    // **The spend is the domain's one rule**: the bot's key from the claims State, the
    // generation and the spent test from the ledger, and the event with its key.
    let spent = seam
        .spend_id(
            claim
                .reservation
                .as_ref()
                .expect("the claim was just made with one"),
            landed(),
            now,
        )
        .map_err(|error| match error {
            NotSpent::Spent => sqlx::Error::Database(Box::new(SpentByAnother)),
            NotSpent::UnknownBot => sqlx::Error::RowNotFound,
        })?;
    claim.key = Some(spent.key);
    // What a part landed is what the commit says afterwards; the whole write's row
    // carries its own.
    if !whole_write {
        claim.landed = spent.landed;
    }
    claim.pending = Some(
        seam.stage_with(tx, vec![spent.event], claims, now)
            .await
            .map_err(ledger)?,
    );
    Ok(claim)
}

async fn stage_claims(
    tx: &mut Transaction<'_, MySql>,
    clock: &Clock,
    claims: Vec<jojobot_domain::log::Event<jojobot_domain::log::claims::ClaimEvent>>,
) -> Result<Pending, sqlx::Error> {
    let seam = Writer::current()
        .and_then(|writer| writer.seam())
        .ok_or_else(|| {
            sqlx::Error::Protocol(
                "the event log is not open on this writer; a write that emits events cannot \
                 commit without it"
                    .into(),
            )
        })?;
    seam.stage_with(tx, Vec::new(), claims, clock.now())
        .await
        .map_err(ledger)
}

/// **Commit a transaction that carries no request id, sealing the claim events
/// its writers emitted.** A write that spends no id (a role's renewal) commits
/// natively; when a companion claim written in the same transaction emitted
/// events, those events join the transaction and are applied when it commits,
/// as a covered write's are. With nothing emitted it is the native commit.
pub(crate) async fn commit_emitted(
    mut tx: Transaction<'_, MySql>,
    clock: &Clock,
) -> Result<(), sqlx::Error> {
    let claims = crate::writer::sql::take_emitted();
    if claims.is_empty() {
        return crate::writer::sql::commit(tx).await;
    }
    let pending = stage_claims(&mut tx, clock, claims).await?;
    match crate::writer::sql::commit(tx).await {
        Ok(()) => {
            pending.committed();
            Ok(())
        }
        Err(e) => {
            pending.unknown();
            Err(e)
        }
    }
}

/// **Commit the transaction that stores a write, with the id's ledger event in
/// it** when the call carries an id. This is the whole of what a covered write
/// does at its commit point.
pub(crate) async fn commit(
    mut tx: Transaction<'_, MySql>,
    clock: &Clock,
    landed: impl FnOnce() -> String,
) -> Result<(), sqlx::Error> {
    let claim = claim(&mut tx, clock, landed).await?;
    match crate::writer::sql::commit(tx).await {
        Ok(()) => {
            claim.committed();
            Ok(())
        }
        Err(e) => {
            claim.unknown();
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests;
