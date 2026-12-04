//! Atomic event batches and a connection-lifetime commit fence.
use jojobot_domain::log::*;
use serde::{Deserialize, Serialize};
use sqlx::{Connection, MySqlConnection, MySqlPool, Row};
use std::{sync::Arc, time::Duration};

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
pub struct DoltLog(Arc<Inner>);
struct Inner {
    pool: MySqlPool,
    /// **The last position the log holds, kept in memory by its one writer.**
    /// Read from the store once, when first needed and again after a fence;
    /// moved only after a COMMIT is acknowledged. A write never reads the tail.
    head: std::sync::Mutex<Option<u64>>,
    #[cfg(test)]
    tail_reads: std::sync::atomic::AtomicU64,
}

enum Reader {
    Fenced(sqlx::pool::PoolConnection<sqlx::MySql>),
    Fresh(MySqlConnection),
}

impl Reader {
    fn connection(&mut self) -> &mut MySqlConnection {
        match self {
            Self::Fenced(connection) => connection,
            Self::Fresh(connection) => connection,
        }
    }
}

fn failed(error: impl std::fmt::Display) -> LogError {
    LogError::Store(error.to_string())
}
/// **A wait that ran out is a store error.** The wait wraps the opening of a
/// connection, before any statement is sent, so nothing is unknown about what it
/// wrote: the caller tries again.
async fn within<T>(
    work: impl std::future::Future<Output = Result<T, sqlx::Error>>,
) -> Result<T, LogError> {
    tokio::time::timeout(Duration::from_secs(5), work)
        .await
        .map_err(|_| failed("the store did not answer within 5 seconds"))?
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
    /// Open the log's table over a migrated store. The head is read once, here,
    /// so no write after it reads the tail. The log takes no connection and no
    /// lock of its own: its owner, the writer, holds both.
    pub async fn open(pool: MySqlPool) -> Result<Self, LogError> {
        let log = Self::unread(pool);
        log.create_validity().await?;
        let mut connection = Self::fresh(&log.0.pool).await?;
        log.known_head(&mut connection).await?;
        Ok(log)
    }

    /// The first opener gives this log its identity. Reopens preserve it; the
    /// primary key chooses one identity if two initializers arrive together.
    pub(crate) async fn create_validity(&self) -> Result<(), LogError> {
        // This creation is one autocommitted statement, independent of the
        // writer's append transaction and its commit-acknowledgement fence.
        let mut connection = Self::fresh(&self.0.pool).await?;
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

    pub(crate) async fn validity(&self) -> Result<Validity, LogError> {
        let mut reader = self.reader().await?;
        Self::read_validity(reader.connection()).await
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
    /// connection that already holds its lock, through [`DoltLog::settle_on`].
    pub(crate) fn unread(pool: MySqlPool) -> Self {
        Self(Arc::new(Inner {
            pool,
            head: std::sync::Mutex::new(None),
            #[cfg(test)]
            tail_reads: std::sync::atomic::AtomicU64::new(0),
        }))
    }

    /// Read the tail once on `connection`, which the caller has put behind the
    /// owner's lock, and hold it as the head.
    pub(crate) async fn settle_on(&self, connection: &mut MySqlConnection) -> Result<(), LogError> {
        self.forget_head();
        self.known_head(connection).await?;
        Ok(())
    }

    /// **Settle the head after a commit whose outcome was not known**, by one
    /// read of the log's tail on a connection the caller has fenced (the
    /// writer's reader, taken after the old connection's terminal boundary).
    pub async fn settle(&self, reader: &MySqlPool) -> Result<(), LogError> {
        self.forget_head();
        let mut connection = reader.acquire().await.map_err(failed)?;
        self.known_head(&mut connection).await?;
        Ok(())
    }

    /// **Settle the head inside a recovery's fence**: one read of the tail on the
    /// reader that fence opened (see [`DoltLog::reader`]).
    pub(crate) async fn settle_in_fence(&self) -> Result<(), LogError> {
        self.forget_head();
        let mut reader = self.reader().await?;
        self.known_head(reader.connection()).await?;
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
        if let Some(head) = *self.0.head.lock().expect("the head is not poisoned") {
            return Ok(head);
        }
        #[cfg(test)]
        self.0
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
        let mut held = self.0.head.lock().expect("the head is not poisoned");
        let head = held.map_or(read, |now| now.max(read));
        *held = Some(head);
        head
    }

    /// The head the owner holds now, or none while it is unsettled.
    pub(crate) fn held_head(&self) -> Option<u64> {
        *self.0.head.lock().expect("the head is not poisoned")
    }

    /// The head after a COMMIT the store acknowledged.
    fn moved_to(&self, head: u64) {
        *self.0.head.lock().expect("the head is not poisoned") = Some(head);
    }

    /// An outcome that is not known leaves no head to trust: the next write
    /// reads the tail once, after the fence.
    fn forget_head(&self) {
        *self.0.head.lock().expect("the head is not poisoned") = None;
    }

    /// **The connection a read runs on.** Inside a recovery's fence the read uses
    /// the reader that fence opened, and no other: a read made on any other
    /// connection could meet a commit the fence has not yet settled.
    async fn reader(&self) -> Result<Reader, LogError> {
        if let Some(pool) = crate::writer::sql::fenced_reader() {
            return Ok(Reader::Fenced(pool.acquire().await.map_err(failed)?));
        }
        Ok(Reader::Fresh(Self::fresh(&self.0.pool).await?))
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

    /// The position of the batch's last member, read from its row.
    pub(crate) fn last(&self) -> Position {
        Position(self.last)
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
    pub(crate) async fn read_from(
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
        let rows = sqlx::query("SELECT first_position, last_position, payload FROM event_log WHERE first_position IS NOT NULL AND last_position > ? ORDER BY first_position LIMIT ?")
            .bind(position.0).bind(bound as u64).fetch_all(reader.connection()).await.map_err(failed)?;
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

    /// **The checksum of the batch that ends at `position`**, from the column beside the
    /// positions, with no read of the payload. A row written before the column holds NULL, and
    /// that row is read whole.
    pub(crate) async fn checksum_ending_at(
        &self,
        position: Position,
    ) -> Result<Option<[u8; 32]>, LogError> {
        let mut reader = self.reader().await?;
        let row = sqlx::query(
            "SELECT checksum FROM event_log WHERE first_position IS NOT NULL AND last_position = ?",
        )
        .bind(position.0)
        .fetch_optional(reader.connection())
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
            .read_from(Position(before), 1)
            .await?
            .first()
            .filter(|batch| batch.range().last == position)
            .map(|batch| batch.header().checksum))
    }

    /// Load the single slot, or the newest legacy slot before its replacement.
    pub(crate) async fn load_snapshot(&self) -> Result<Option<ValidatedSnapshot>, LogError> {
        let mut reader = self.reader().await?;
        let row = sqlx::query(concat!(
            "SELECT ",
            snapshot_columns!(),
            " FROM log_snapshot ORDER BY covered_position DESC, slot DESC LIMIT 1"
        ))
        .fetch_optional(reader.connection())
        .await
        .map_err(failed)?;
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
