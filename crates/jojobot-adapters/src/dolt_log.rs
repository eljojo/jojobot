//! **The event log over the store**: its table, its batch codec, its head and the one
//! [`LogStore`] every caller reads and writes it through.
//!
//! An append is a job of the writer. It commits on the writer's native connection, and a
//! commit whose outcome is not known is settled by the writer's own fence: the old
//! connection is killed, the lock is taken, and one read of the log's tail on the reader
//! that fence opened says what the head is. A snapshot is no part of the log's order, so
//! it is stored and loaded on a connection of its own, beside the writer's queue.
use jojobot_domain::log::*;
use serde::{Deserialize, Serialize};
use sqlx::{Connection, MySqlConnection, MySqlPool, Row};
use std::sync::atomic::{AtomicBool, Ordering};
use std::{sync::Arc, time::Duration};

use crate::writer::{Writer, sql};

/// How often an append asks for the fence before it answers that the outcome is not known. An
/// old connection that ends its COMMIT slowly holds the first wait past its time.
const FENCE_TRIES: usize = 2;

const PAGE_READ: &str = "SELECT first_position, last_position, payload FROM event_log WHERE first_position IS NOT NULL AND last_position > ? ORDER BY last_position LIMIT ?";

/// **The columns of a stored snapshot**, in the order [`decode_snapshot`] reads them by name.
/// A macro, because the store takes only SQL that is a literal.
macro_rules! snapshot_columns {
    () => {
        "slot, covered_position, snapshot_format_version, projection_version, log_identity, \
         representation_epoch, erasure_epoch, batch_checksum, created_at, checksum, \
         serialized_length, body"
    };
}

#[derive(Clone)]
pub struct DoltLog {
    inner: Arc<Inner>,
    /// **The writer whose jobs this handle's appends and tail reads are.** None on the
    /// handle the writer itself shares, which would otherwise keep that writer alive: such a
    /// handle works in the job that is running.
    owner: Option<Writer>,
}
struct Inner {
    pool: sql::Pool,
    /// **The last position the log holds, kept in memory by its one writer.**
    /// Read from the store once, when first needed and again after a fence;
    /// moved only after a COMMIT is acknowledged. A write never reads the tail.
    head: std::sync::Mutex<Option<u64>>,
    /// True while the ledgers open. See [`DoltLog::starting`].
    starting: AtomicBool,
    #[cfg(test)]
    tail_reads: std::sync::atomic::AtomicU64,
}

fn failed(error: impl std::fmt::Display) -> LogError {
    LogError::Store(error.to_string())
}
/// What a wait that ran out says.
const NO_ANSWER: &str = "the store did not answer within 5 seconds";

/// How many waits a read at a start takes before the start ends.
const START_TRIES: u32 = 12;

/// **The log opens its ledgers while this is held.** See [`DoltLog::starting`].
pub(crate) struct Starting(Arc<Inner>);

impl Drop for Starting {
    fn drop(&mut self) {
        self.0.starting.store(false, Ordering::SeqCst);
    }
}

/// **A wait that ran out is a store error.** The wait wraps the opening of a
/// connection, before any statement is sent, so nothing is unknown about what it
/// wrote: the caller tries again.
async fn within<T>(
    work: impl std::future::Future<Output = Result<T, sqlx::Error>>,
) -> Result<T, LogError> {
    tokio::time::timeout(Duration::from_secs(5), work)
        .await
        .map_err(|_| failed(NO_ANSWER))?
        .map_err(failed)
}

/// **One member as it is stored**: the JSON text its codec wrote. The first form stored each
/// member as an array of numbers, a byte each, and a row written in it reads the same for as
/// long as a store holds one (rule 677). The two forms differ by the JSON type of a member, so
/// decode tells them apart with no marker.
#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum StoredMember {
    Text(String),
    Bytes(Vec<u8>),
}

#[derive(Serialize, Deserialize)]
struct StoredBatch(
    BatchId,
    Position,
    jiff::Timestamp,
    u32,
    [u8; 32],
    Vec<StoredMember>,
);
impl StoredBatch {
    /// **A member that is not UTF-8 is refused**: the payload is text, so the store's own
    /// functions read it. Every family's codec writes JSON, so none makes one.
    fn encode(batch: &SealedBatch) -> Result<Vec<u8>, LogError> {
        let h = batch.header();
        let members = batch
            .members()
            .iter()
            .map(|member| {
                String::from_utf8(member.clone())
                    .map(StoredMember::Text)
                    .map_err(|_| failed("an event log member is not UTF-8"))
            })
            .collect::<Result<Vec<_>, _>>()?;
        serde_json::to_vec(&Self(
            h.batch_id.clone(),
            h.expected_previous_position,
            h.append_time_utc,
            h.representation_version,
            h.checksum,
            members,
        ))
        .map_err(failed)
    }
    fn decode(bytes: &[u8]) -> Result<SealedBatch, LogError> {
        let Self(id, head, at, version, checksum, members) =
            serde_json::from_slice(bytes).map_err(failed)?;
        let members = members
            .into_iter()
            .map(|member| match member {
                StoredMember::Text(text) => text.into_bytes(),
                StoredMember::Bytes(bytes) => bytes,
            })
            .collect();
        let batch = SealedBatch::seal(id, head, at, version, members)?;
        if batch.header().checksum != checksum {
            return Err(failed("event log checksum mismatch"));
        }
        Ok(batch)
    }
}

/// A checksum as the 64 hexadecimal characters its column holds.
fn checksum_text(checksum: &[u8; 32]) -> String {
    checksum.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn checksum_of_text(text: &str) -> Result<[u8; 32], LogError> {
    let bad = || {
        failed(format!(
            "the checksum column holds {text:?}, not 64 hex digits"
        ))
    };
    if text.len() != 64 || !text.is_ascii() {
        return Err(bad());
    }
    let mut out = [0u8; 32];
    for (byte, pair) in out.iter_mut().zip(text.as_bytes().chunks(2)) {
        let pair = std::str::from_utf8(pair).map_err(|_| bad())?;
        *byte = u8::from_str_radix(pair, 16).map_err(|_| bad())?;
    }
    Ok(out)
}

impl DoltLog {
    /// The last position the log holds, as its one writer knows it. None while a
    /// commit of unknown outcome has left the head unsettled.
    pub fn head(&self) -> Option<Position> {
        (*self.inner.head.lock().expect("the head is not poisoned")).map(Position)
    }

    /// The first opener gives this log its identity. Reopens preserve it; the
    /// primary key chooses one identity if two initializers arrive together.
    pub(crate) async fn create_validity(&self) -> Result<(), LogError> {
        // This creation is one autocommitted statement, independent of the
        // writer's append transaction and its commit-acknowledgement fence.
        let mut connection = Self::fresh(&self.inner.pool).await?;
        let validity = Validity {
            log_identity: jojobot_domain::handle::draw(26),
            representation_epoch: 0,
            erasure_epoch: 0,
            earliest_affected_position: None,
        };
        let bytes = serde_json::to_vec(&validity).map_err(failed)?;
        sqlx::query("INSERT IGNORE INTO event_log (slot, first_position, last_position, payload) VALUES ('validity', NULL, 0, ?)")
            .bind(bytes)
            .execute(&mut connection)
            .await
            .map_err(failed)?;
        Ok(())
    }

    async fn read_validity(connection: &mut MySqlConnection) -> Result<Validity, LogError> {
        let bytes: Vec<u8> =
            sqlx::query_scalar("SELECT payload FROM event_log WHERE slot = 'validity' FOR UPDATE")
                .fetch_one(connection)
                .await
                .map_err(failed)?;
        serde_json::from_slice(&bytes).map_err(failed)
    }

    /// The log's table with no head held. The owner reads the tail once, on a
    /// connection that already holds its lock, through [`DoltLog::settle`].
    pub(crate) fn unread(pool: MySqlPool) -> Self {
        Self {
            inner: Arc::new(Inner {
                pool: pool.into(),
                head: std::sync::Mutex::new(None),
                starting: AtomicBool::new(false),
                #[cfg(test)]
                tail_reads: std::sync::atomic::AtomicU64::new(0),
            }),
            owner: None,
        }
    }

    /// **Read the tail once and hold it as the head**, whatever was held before: when the log
    /// opens, after a commit whose outcome was not known, and after the store was changed
    /// beneath the log. The caller has put `connection` behind the owner's lock or its fence.
    pub async fn settle(&self, connection: &mut MySqlConnection) -> Result<(), LogError> {
        self.forget_head();
        self.known_head(connection).await?;
        Ok(())
    }

    /// The slot a batch is stored under: its identity, hashed.
    pub(crate) fn slot_of(batch: &SealedBatch) -> String {
        format!(
            "b:{}",
            jojobot_domain::request::digest_of(&batch.header().batch_id.0)
        )
    }

    /// A stored batch read back, its checksum checked.
    pub(crate) fn decode_stored(bytes: &[u8]) -> Result<SealedBatch, LogError> {
        StoredBatch::decode(bytes)
    }

    /// The head the owner holds. The one read of the log's tail is made here,
    /// when no head is held.
    async fn known_head(&self, connection: &mut MySqlConnection) -> Result<u64, LogError> {
        if let Some(head) = *self.inner.head.lock().expect("the head is not poisoned") {
            return Ok(head);
        }
        #[cfg(test)]
        self.inner
            .tail_reads
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let last: Option<u64> = sqlx::query_scalar(
            "SELECT MAX(last_position) FROM event_log WHERE first_position IS NOT NULL",
        )
        .fetch_one(connection)
        .await
        .map_err(failed)?;
        Ok(self.hold_read(last.unwrap_or(0)))
    }

    /// The head the owner holds, read on `connection` only when none is held. A
    /// caller that stages a batch of its own asks for it here.
    pub(crate) async fn head_in(&self, connection: &mut MySqlConnection) -> Result<u64, LogError> {
        self.known_head(connection).await
    }

    /// **A read of the tail becomes the held head only if it is not behind it.**
    /// The read was made before an `await` returned, and an append can commit and
    /// move the head in that time. Storing the read as it came would set the head
    /// back, and every later append would then be refused as a conflict until a
    /// restart. Returns the head now held.
    fn hold_read(&self, read: u64) -> u64 {
        let mut held = self.inner.head.lock().expect("the head is not poisoned");
        let head = held.map_or(read, |now| now.max(read));
        *held = Some(head);
        head
    }

    /// The head after a COMMIT the store acknowledged.
    fn moved_to(&self, head: u64) {
        *self.inner.head.lock().expect("the head is not poisoned") = Some(head);
    }

    /// An outcome that is not known leaves no head to trust: the next write
    /// reads the tail once, after the fence.
    fn forget_head(&self) {
        *self.inner.head.lock().expect("the head is not poisoned") = None;
    }

    /// **A start waits again for a store that is slow to answer.** A start reads many pages,
    /// and one slow answer must not end it. A read that nobody is waiting on can take the
    /// time. After the start, the first wait that runs out is the answer.
    pub(crate) fn starting(&self) -> Starting {
        self.inner.starting.store(true, Ordering::SeqCst);
        Starting(self.inner.clone())
    }

    /// The connection a read runs on.
    async fn reader(&self) -> Result<MySqlConnection, LogError> {
        let mut tries = 1;
        loop {
            match Self::fresh(&self.inner.pool).await {
                Err(LogError::Store(why))
                    if why == NO_ANSWER
                        && tries < START_TRIES
                        && self.inner.starting.load(Ordering::SeqCst) =>
                {
                    tracing::warn!(tries, "{why}; the start waits again");
                    tries += 1;
                }
                answer => return answer,
            }
        }
    }

    async fn fresh(pool: &MySqlPool) -> Result<MySqlConnection, LogError> {
        within(MySqlConnection::connect_with(&pool.connect_options())).await
    }

    /// **Put a batch into a transaction the caller owns**, so its rows and the
    /// batch commit or roll back as one. The batch is admitted against the head
    /// the owner holds, with no read of the log. The head moves only when the
    /// caller reports the COMMIT acknowledged through [`Staged::committed`]; a
    /// transaction that rolls back, or a [`Staged`] dropped, leaves it where it
    /// was.
    pub async fn stage(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::MySql>,
        head: Position,
        batch: &SealedBatch,
    ) -> Result<Staged, LogError> {
        if head != batch.header().expected_previous_position {
            return Err(LogError::Conflict);
        }
        if head.0 != self.known_head(tx).await? {
            return Err(LogError::Conflict);
        }
        let slot = format!(
            "b:{}",
            jojobot_domain::request::digest_of(&batch.header().batch_id.0)
        );
        Self::insert(tx, &slot, batch).await?;
        Ok(Staged {
            log: self.clone(),
            last: batch.range().last.0,
        })
    }
}

impl DoltLog {
    /// **Put one more batch into a transaction that already staged one**, which
    /// ended at `after`. The head held is the head before that first batch, so
    /// this admits the batch against `after` alone, which the caller took from the
    /// batch it staged. Report each [`Staged`] in order after the COMMIT.
    pub async fn stage_after(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::MySql>,
        after: Position,
        batch: &SealedBatch,
    ) -> Result<Staged, LogError> {
        if after != batch.header().expected_previous_position {
            return Err(LogError::Conflict);
        }
        let slot = format!(
            "b:{}",
            jojobot_domain::request::digest_of(&batch.header().batch_id.0)
        );
        Self::insert(tx, &slot, batch).await?;
        Ok(Staged {
            log: self.clone(),
            last: batch.range().last.0,
        })
    }

    /// The row of one batch: its positions and checksum as columns, and its payload.
    async fn insert(
        tx: &mut sqlx::Transaction<'_, sqlx::MySql>,
        slot: &str,
        batch: &SealedBatch,
    ) -> Result<(), LogError> {
        let bytes = StoredBatch::encode(batch)?;
        sqlx::query("INSERT INTO event_log (slot, first_position, last_position, checksum, payload) VALUES (?, ?, ?, ?, ?)")
            .bind(slot)
            .bind(batch.range().first.0)
            .bind(batch.range().last.0)
            .bind(checksum_text(&batch.header().checksum))
            .bind(&bytes)
            .execute(&mut **tx)
            .await
            .map_err(failed)?;
        Ok(())
    }
}

/// A stored batch read back with its payload not yet decoded.
pub(crate) struct UndecodedBatch {
    first: u64,
    last: u64,
    payload: Vec<u8>,
}

impl UndecodedBatch {
    /// The batch, its checksum checked and its range checked against its row.
    pub(crate) fn decode(&self) -> Result<SealedBatch, LogError> {
        let batch = StoredBatch::decode(&self.payload)?;
        if batch.range().first.0 != self.first || batch.range().last.0 != self.last {
            return Err(failed("event log range mismatch"));
        }
        Ok(batch)
    }
}

/// **A batch inside a caller's transaction that has not committed.** Call
/// [`Staged::committed`] after the COMMIT is acknowledged; dropping it any other
/// way leaves the head where it was.
pub struct Staged {
    log: DoltLog,
    last: u64,
}

impl Staged {
    pub fn committed(self) {
        self.log.moved_to(self.last);
    }

    /// The COMMIT's outcome is not known: the head held is not trusted until
    /// [`DoltLog::settle`] reads the tail.
    pub fn unknown(self) {
        self.log.forget_head();
    }
}

impl DoltLog {
    /// The batches after `position`, at most `bound`, read on the connection a
    /// read runs on (see [`DoltLog::reader`]).
    async fn batches_from(
        &self,
        position: Position,
        bound: usize,
    ) -> Result<Vec<SealedBatch>, LogError> {
        self.undecoded_from(position, bound)
            .await?
            .iter()
            .map(UndecodedBatch::decode)
            .collect()
    }

    /// **The batches after `position`, at most `bound`, each decoded only when the caller
    /// asks.** A reader that stops part way through the page never decodes the batches
    /// after its stop, so an unreadable one there does not fail it.
    pub(crate) async fn undecoded_from(
        &self,
        position: Position,
        bound: usize,
    ) -> Result<Vec<UndecodedBatch>, LogError> {
        let mut reader = self.reader().await?;
        let rows = sqlx::query(PAGE_READ)
            .bind(position.0)
            .bind(bound as u64)
            .fetch_all(&mut reader)
            .await
            .map_err(failed)?;
        rows.into_iter()
            .map(|row| {
                Ok(UndecodedBatch {
                    first: row.try_get("first_position").map_err(failed)?,
                    last: row.try_get("last_position").map_err(failed)?,
                    payload: row.try_get("payload").map_err(failed)?,
                })
            })
            .collect()
    }

    /// **Put the snapshot into a transaction the caller owns.**
    pub(crate) async fn put_snapshot(
        connection: &mut MySqlConnection,
        snapshot: &ValidatedSnapshot,
    ) -> Result<(), LogError> {
        if !Self::read_validity(connection)
            .await?
            .permits_publication(snapshot)
        {
            return Err(LogError::Conflict);
        }
        // The caller's transaction replaces every legacy slot atomically.
        sqlx::query("DELETE FROM log_snapshot")
            .execute(&mut *connection)
            .await
            .map_err(failed)?;
        sqlx::query(concat!(
            "REPLACE INTO log_snapshot (",
            snapshot_columns!(),
            ") VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)"
        ))
        .bind("snapshot")
        .bind(snapshot.covered_position.0)
        .bind(snapshot.snapshot_format_version)
        .bind(snapshot.projection_version)
        .bind(&snapshot.log_identity)
        .bind(snapshot.representation_epoch)
        .bind(snapshot.erasure_epoch)
        .bind(&snapshot.batch_checksum[..])
        .bind(snapshot.created_at.to_string())
        .bind(&snapshot.checksum[..])
        .bind(snapshot.serialized_length)
        .bind(&snapshot.blob)
        .execute(&mut *connection)
        .await
        .map_err(failed)?;
        Ok(())
    }
}

/// Whether the store has no table of the name the statement used.
fn no_table(error: &impl std::fmt::Display) -> bool {
    error.to_string().contains("table not found")
}

impl DoltLog {
    /// The writer this handle's work runs under: its owner, or the one whose job is running.
    fn writer(&self) -> Option<Writer> {
        self.owner.clone().or_else(Writer::current)
    }

    /// **Read behind the writer's fence**: the old connection is ended and its lock is held, so
    /// nothing it sent can still commit. Says whether the log holds `batch`, and holds the tail
    /// as the head.
    async fn behind_the_fence(
        &self,
        writer: &Writer,
        batch: Option<&SealedBatch>,
    ) -> Result<bool, LogError> {
        let fenced = async {
            let mut connection = match writer.fence().await {
                Some(fenced) => fenced.map_err(failed)?,
                // With no native connection, nothing was sent that could still commit.
                None => self.reader().await?,
            };
            let landed = match batch {
                Some(batch) => Self::holds(&mut connection, batch).await?,
                None => false,
            };
            self.settle(&mut connection).await?;
            let _ = connection.close().await;
            Ok(landed)
        }
        .await;
        match &fenced {
            Ok(landed) => tracing::info!(landed, "the log is settled behind the writer's fence"),
            Err(error) => {
                tracing::warn!(%error, "the log is not settled; the next write tries the fence again")
            }
        }
        fenced
    }

    /// **Settle a log whose last commit left its head unknown**, before any work that needs it.
    async fn settled(&self, writer: &Writer) -> Result<(), LogError> {
        if self.head().is_none() {
            self.behind_the_fence(writer, None).await?;
        }
        Ok(())
    }

    /// **Append in the job that is running, and say what became of it.** A COMMIT whose reply
    /// was lost is asked about behind the fence, so the answer is that the batch is in the log
    /// or that it is not. `Indeterminate` is left for a store that gives no fence; the head then
    /// stays unknown, and the next append or tail read settles it first.
    async fn append_in_job(
        &self,
        writer: &Writer,
        head: Position,
        batch: &SealedBatch,
    ) -> Result<Append, LogError> {
        if self.settled(writer).await.is_err() {
            return Ok(Append::Indeterminate);
        }
        let appended = Box::pin(self.commit_batch(head, batch)).await;
        if appended != Err(LogError::Indeterminate) {
            return appended;
        }
        for _ in 0..FENCE_TRIES {
            match self.behind_the_fence(writer, Some(batch)).await {
                Ok(true) => return Ok(Append::Committed(batch.range())),
                Ok(false) => return Ok(Append::DefinitelyNotCommitted),
                Err(_) => {}
            }
        }
        Ok(Append::Indeterminate)
    }

    /// **Whether the log holds this batch.** The same identity with other bytes is a conflict.
    async fn holds(
        connection: &mut MySqlConnection,
        batch: &SealedBatch,
    ) -> Result<bool, LogError> {
        let stored: Option<Vec<u8>> =
            sqlx::query_scalar("SELECT payload FROM event_log WHERE slot = ?")
                .bind(Self::slot_of(batch))
                .fetch_optional(connection)
                .await
                .map_err(sql::store_error::<LogError>)?;
        match stored {
            None => Ok(false),
            Some(bytes) if Self::decode_stored(&bytes)? == *batch => Ok(true),
            Some(_) => Err(LogError::Conflict),
        }
    }

    async fn commit_batch(&self, head: Position, batch: &SealedBatch) -> Result<Append, LogError> {
        let mut tx = self
            .inner
            .pool
            .begin()
            .await
            .map_err(sql::store_error::<LogError>)?;
        // **A batch already stored answers as it did**: a repeat is committed, not applied twice.
        if Self::holds(&mut tx, batch).await? {
            return Ok(Append::Committed(batch.range()));
        }
        let staged = self.stage(&mut tx, head, batch).await?;
        match sql::commit(tx).await {
            Ok(()) => {
                staged.committed();
                Ok(Append::Committed(batch.range()))
            }
            Err(error) => {
                staged.unknown();
                Err(sql::store_error::<LogError>(error))
            }
        }
    }
}

#[async_trait::async_trait]
impl LogStore for DoltLog {
    async fn validity(&self) -> Result<Validity, LogError> {
        let mut reader = self.reader().await?;
        Self::read_validity(&mut reader).await
    }

    async fn append(&self, head: Position, batch: &SealedBatch) -> Result<Append, LogError> {
        let Some(writer) = self.writer() else {
            return Err(failed("the log is appended to inside a job of the writer"));
        };
        if writer.inside() {
            return self.append_in_job(&writer, head, batch).await;
        }
        let (this, owner, batch) = (self.clone(), writer.clone(), batch.clone());
        writer
            .run(async move { this.append_in_job(&owner, head, &batch).await })
            .await
    }

    /// **A read of the tail takes its turn in the writer's queue**, behind an append in flight,
    /// and a log whose head is unknown is settled before it is read. A read sends no write, so
    /// one that fails leaves the head as it was.
    async fn read_from(
        &self,
        position: Position,
        bound: usize,
    ) -> Result<Vec<SealedBatch>, LogError> {
        let Some(writer) = self.writer() else {
            return self.batches_from(position, bound).await;
        };
        if !writer.inside() {
            let this = self.clone();
            return writer
                .run(async move { this.read_from(position, bound).await })
                .await;
        }
        self.settled(&writer)
            .await
            .map_err(|_| LogError::Indeterminate)?;
        self.batches_from(position, bound).await
    }

    /// **The checksum of the batch that ends at `position`**, from the column beside the
    /// positions, with no read of the payload. A row written before the column holds NULL, and
    /// that row is read whole.
    async fn checksum_ending_at(&self, position: Position) -> Result<Option<[u8; 32]>, LogError> {
        let mut reader = self.reader().await?;
        let row = sqlx::query(
            "SELECT checksum FROM event_log WHERE first_position IS NOT NULL AND last_position = ?",
        )
        .bind(position.0)
        .fetch_optional(&mut reader)
        .await
        .map_err(failed)?;
        let Some(row) = row else {
            return Ok(None);
        };
        if let Some(text) = row
            .try_get::<Option<String>, _>("checksum")
            .map_err(failed)?
        {
            return checksum_of_text(&text).map(Some);
        }
        drop(reader);
        let Some(before) = position.0.checked_sub(1) else {
            return Ok(None);
        };
        Ok(self
            .batches_from(Position(before), 1)
            .await?
            .first()
            .filter(|batch| batch.range().last == position)
            .map(|batch| batch.header().checksum))
    }

    /// Load the single slot, or the newest legacy slot before its replacement. **A store opened
    /// before its migrations ran holds no snapshot table**: the upgrade gate and a restore open
    /// the log over a recording older than it. There is nothing to restore there.
    async fn load_snapshot(&self) -> Result<Option<ValidatedSnapshot>, LogError> {
        let mut reader = self.reader().await?;
        let row = match sqlx::query(concat!(
            "SELECT ",
            snapshot_columns!(),
            " FROM log_snapshot ORDER BY covered_position DESC, slot DESC LIMIT 1"
        ))
        .fetch_optional(&mut reader)
        .await
        {
            Ok(row) => row,
            Err(error) if no_table(&error) => return Ok(None),
            Err(error) => return Err(failed(error)),
        };
        // **A stored snapshot this build cannot decode is a snapshot it will not
        // use**, not a log it cannot read: it is handed back as one in no format,
        // the boot names the format as its reason and replays the whole log.
        Ok(row.map(|row| {
            decode_snapshot(&row).unwrap_or_else(|error| {
                tracing::warn!(%error, "a stored snapshot cannot be decoded; it is not used");
                unreadable_snapshot()
            })
        }))
    }

    async fn store_snapshot(&self, snapshot: &ValidatedSnapshot) -> Result<(), LogError> {
        let mut connection = Self::fresh(&self.inner.pool).await?;
        let mut tx = connection.begin().await.map_err(failed)?;
        match Self::put_snapshot(&mut tx, snapshot).await {
            Ok(()) => tx.commit().await.map_err(failed),
            // As in `load_snapshot`: a recording with no snapshot table keeps none.
            Err(LogError::Store(why)) if no_table(&why) => Ok(()),
            Err(error) => Err(error),
        }
    }
}

/// **What a snapshot nobody can decode stands for.** Format 0 is no format any
/// build reads, so the boot refuses it by name and nothing else of it is looked at.
fn unreadable_snapshot() -> ValidatedSnapshot {
    ValidatedSnapshot {
        snapshot_format_version: 0,
        projection_version: 0,
        log_identity: String::new(),
        representation_epoch: 0,
        erasure_epoch: 0,
        covered_position: Position(0),
        batch_checksum: [0; 32],
        created_at: jiff::Timestamp::UNIX_EPOCH,
        checksum: [0; 32],
        serialized_length: 0,
        blob: Vec::new(),
    }
}

/// **A stored snapshot, read from its row by column name.** A checksum that is not 32 bytes or
/// a moment that does not parse is an error here, and the caller hands the boot a snapshot in
/// no format instead.
fn decode_snapshot(row: &sqlx::mysql::MySqlRow) -> Result<ValidatedSnapshot, LogError> {
    let thirty_two = |column: &str| -> Result<[u8; 32], LogError> {
        let bytes: Vec<u8> = row.try_get(column).map_err(failed)?;
        <[u8; 32]>::try_from(bytes.as_slice()).map_err(|_| {
            failed(format!(
                "the column {column} is {} bytes, not 32",
                bytes.len()
            ))
        })
    };
    let created_at: String = row.try_get("created_at").map_err(failed)?;
    Ok(ValidatedSnapshot {
        snapshot_format_version: row.try_get("snapshot_format_version").map_err(failed)?,
        projection_version: row.try_get("projection_version").map_err(failed)?,
        log_identity: row.try_get("log_identity").map_err(failed)?,
        representation_epoch: row.try_get("representation_epoch").map_err(failed)?,
        erasure_epoch: row.try_get("erasure_epoch").map_err(failed)?,
        covered_position: Position(row.try_get("covered_position").map_err(failed)?),
        batch_checksum: thirty_two("batch_checksum")?,
        created_at: created_at.parse().map_err(failed)?,
        checksum: thirty_two("checksum")?,
        serialized_length: row.try_get("serialized_length").map_err(failed)?,
        blob: row.try_get("body").map_err(failed)?,
    })
}

#[cfg(test)]
#[path = "dolt_log_tests.rs"]
pub(crate) mod tests;

#[cfg(test)]
#[path = "dolt_log_form_tests.rs"]
mod form_tests;

#[cfg(test)]
mod fault_tests;
#[cfg(test)]
mod owner_tests;

#[cfg(any(test, feature = "testing"))]
pub(crate) mod gated;
