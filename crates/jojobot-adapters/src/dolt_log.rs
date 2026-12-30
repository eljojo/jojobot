//! **The event log in the database**: one row for each batch, and one row for the snapshot.
//!
//! **One connection appends, and it holds a lock**, so no second process writes the log. The
//! database gives the lock up when that connection has ended: a new connection that gets it knows
//! that nothing the old one sent can still commit. That is how an append whose answer was lost
//! finds out whether it is in the log.
use futures_util::future::BoxFuture;
use jojobot_domain::log::*;
use serde::{Deserialize, Serialize};
use sqlx::mysql::{MySqlConnectOptions, MySqlPool};
use sqlx::pool::PoolConnection;
use sqlx::{Connection, MySql, MySqlConnection, Row};
use std::time::Duration;
use tokio::sync::Mutex;

/// What the lock is called, for a database.
const LOCK: &str = "jojobot-owned-writer";
/// How long one wait for the lock lasts, in seconds: less than [`ANSWERS_WITHIN`], so that a lock
/// another writer holds is told from a store that says nothing.
const LOCK_WAIT: u32 = 4;
/// **What a wait for the lock that ran out says.**
pub(crate) const LOCK_HELD: &str = "another writer holds the log";
/// How often an append whose answer was lost asks for the lock before it answers that nobody knows.
const ASKS: usize = 6;

/// How long one wait for the store lasts: for a connection, and for what an append asks and sends.
pub(crate) const ANSWERS_WITHIN: Duration = Duration::from_secs(5);
/// What a wait that ran out says.
const NO_ANSWER: &str = "the store did not answer in time";
/// How many waits a read takes, and a start until it knows where the log ends. A start reads many
/// pages, and one slow answer must not end it.
const READ_TRIES: u32 = 12;

/// How often the store is asked for one page of the log.
const PAGE_TRIES: u32 = 4;

/// One page of the log, oldest first.
const PAGE_READ: &str = "SELECT first_position, last_position, payload FROM event_log WHERE first_position IS NOT NULL AND last_position > ? ORDER BY last_position LIMIT ?";

/// A row of one page: the first and the last position of a batch, and its payload.
type PageRow = (u64, u64, Vec<u8>);

/// **The columns of a stored snapshot**, in the order [`decode_snapshot`] reads them by name.
/// A macro, because the store takes only SQL that is a literal.
macro_rules! snapshot_columns {
    () => {
        "slot, covered_position, snapshot_format_version, projection_version, log_identity, \
         representation_epoch, erasure_epoch, batch_checksum, created_at, checksum, \
         serialized_length, body"
    };
}

pub struct DoltLog {
    pool: MySqlPool,
    /// The connection that appends, and the last position the log holds. None after an answer
    /// was lost.
    appends: Mutex<Option<(MySqlConnection, Position)>>,
}

fn failed(error: impl std::fmt::Display) -> LogError {
    LogError::Store(error.to_string())
}

/// Wait for a connection, or for the answer of a statement that writes nothing.
async fn within<T>(
    work: impl std::future::Future<Output = Result<T, sqlx::Error>>,
) -> Result<T, LogError> {
    within_waits(1, work).await
}

/// [`within`] so many times as long.
async fn within_waits<T>(
    waits: u32,
    work: impl std::future::Future<Output = Result<T, sqlx::Error>>,
) -> Result<T, LogError> {
    let answered = tokio::time::timeout(ANSWERS_WITHIN * waits, work).await;
    match answered {
        Ok(Err(sqlx::Error::PoolTimedOut)) | Err(_) => Err(failed(NO_ANSWER)),
        Ok(answer) => answer.map_err(failed),
    }
}

/// **Run a statement that the writer's queue waits for and that is no append**, on one
/// connection, for no longer than an append waits for the store. A connection that did not answer
/// is not used again.
pub(crate) async fn beside_the_log<T>(
    pool: &MySqlPool,
    work: impl for<'c> FnOnce(&'c mut MySqlConnection) -> BoxFuture<'c, T>,
) -> Result<T, LogError> {
    beside_the_log_by(pool, tokio::time::Instant::now() + ANSWERS_WITHIN, work).await
}

/// [`beside_the_log`] for a statement that shares `ends` with others of its job. One whose time
/// has passed is not sent.
pub(crate) async fn beside_the_log_by<T>(
    pool: &MySqlPool,
    ends: tokio::time::Instant,
    work: impl for<'c> FnOnce(&'c mut MySqlConnection) -> BoxFuture<'c, T>,
) -> Result<T, LogError> {
    if tokio::time::Instant::now() >= ends {
        return Err(failed(NO_ANSWER));
    }
    let acquired = tokio::time::timeout_at(ends, within(pool.acquire())).await;
    let mut connection = acquired.map_err(|_| failed(NO_ANSWER))??;
    let answered = tokio::time::timeout_at(ends, work(&mut connection)).await;
    answered.map_err(|_| {
        connection.close_on_drop();
        failed(NO_ANSWER)
    })
}

/// The lock of one database. Its name is known to the whole server, so it names the database.
fn lock_name(options: &MySqlConnectOptions) -> String {
    let database = options.get_database().unwrap_or_default();
    jojobot_domain::request::digest_of(&format!("{LOCK}:{database}"))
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
pub(crate) struct StoredBatch(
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
    pub(crate) fn decode(bytes: &[u8]) -> Result<SealedBatch, LogError> {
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
    /// **Open the log and take its lock**, before anything of it is read.
    pub async fn open(pool: MySqlPool) -> Result<Self, LogError> {
        let connection = Self::locked(&pool, READ_TRIES).await?;
        let log = Self {
            pool,
            appends: Mutex::new(Some(connection)),
        };
        log.create_validity().await?;
        Ok(log)
    }

    /// The first opener gives this log its identity. Reopens preserve it.
    async fn create_validity(&self) -> Result<(), LogError> {
        let validity = Validity {
            log_identity: jojobot_domain::handle::draw(26),
            representation_epoch: 0,
            erasure_epoch: 0,
            earliest_affected_position: None,
        };
        let bytes = serde_json::to_vec(&validity).map_err(failed)?;
        sqlx::query("INSERT IGNORE INTO event_log (slot, first_position, last_position, payload) VALUES ('validity', NULL, 0, ?)")
            .bind(bytes)
            .execute(&mut *self.reader().await?)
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

    /// The slot a batch is stored under: its identity, hashed.
    pub(crate) fn slot_of(batch: &SealedBatch) -> String {
        let id = jojobot_domain::request::digest_of(&batch.header().batch_id.0);
        format!("b:{id}")
    }

    /// A connection to read on.
    async fn reader(&self) -> Result<PoolConnection<MySql>, LogError> {
        for tries in 1..READ_TRIES {
            match within(self.pool.acquire()).await {
                Err(LogError::Store(why)) if why == NO_ANSWER => {
                    tracing::warn!(tries, "{why}; the read waits again");
                }
                answer => return answer,
            }
        }
        within(self.pool.acquire()).await
    }

    /// **The rows of one page.** A page that is slow or whose connection is lost is asked again, on
    /// another connection, with twice the wait and after a pause that grows. A start reads the
    /// whole log once, so one bad page must not end it. A refusal of the database is not asked
    /// again.
    async fn page(&self, from: Position, bound: usize) -> Result<Vec<PageRow>, LogError> {
        let unread = |why: String| {
            failed(format!(
                "the page of the log after position {} was not read: {why}",
                from.0
            ))
        };
        let mut tries = 1;
        loop {
            let mut connection = self.reader().await.map_err(|why| unread(why.to_string()))?;
            let read = sqlx::query_as(PAGE_READ)
                .bind(from.0)
                .bind(bound as u64)
                .fetch_all(&mut *connection);
            let answered = tokio::time::timeout(ANSWERS_WITHIN * (1 << (tries - 1)), read).await;
            let why = match answered {
                Ok(Ok(rows)) => return Ok(rows),
                Ok(Err(why @ sqlx::Error::Io(_))) => why.to_string(),
                Ok(Err(why)) => return Err(unread(why.to_string())),
                Err(_) => NO_ANSWER.into(),
            };
            // The answer of this statement may still come, so the connection is not used again.
            connection.close_on_drop();
            if tries == PAGE_TRIES {
                return Err(unread(why));
            }
            tracing::warn!(tries, after = from.0, "{why}; the page is read again");
            tokio::time::sleep(Duration::from_secs(tries.into())).await;
            tries += 1;
        }
    }

    /// A new connection that holds the lock of the log, and where the log ends, which it waits
    /// `waits` times as long for.
    async fn locked(pool: &MySqlPool, waits: u32) -> Result<(MySqlConnection, Position), LogError> {
        let options = pool.connect_options();
        let mut connection = within(MySqlConnection::connect_with(&options)).await?;
        let lock = sqlx::query_scalar("SELECT GET_LOCK(?, ?)")
            .bind(lock_name(&options))
            .bind(LOCK_WAIT);
        let held: Option<i64> = within(lock.fetch_one(&mut connection)).await?;
        match held {
            Some(1) => {}
            Some(_) => return Err(failed(LOCK_HELD)),
            None => return Err(failed("the store could not give the lock of the log")),
        }
        let end = sqlx::query_scalar(
            "SELECT MAX(last_position) FROM event_log WHERE first_position IS NOT NULL",
        );
        let end: Option<u64> = within_waits(waits, end.fetch_one(&mut connection)).await?;
        Ok((connection, Position(end.unwrap_or(0))))
    }

    /// **Whether the log holds this batch.** The same identity with other bytes is a conflict.
    async fn holds(
        connection: &mut MySqlConnection,
        batch: &SealedBatch,
    ) -> Result<bool, LogError> {
        let stored = sqlx::query_scalar("SELECT payload FROM event_log WHERE slot = ?")
            .bind(Self::slot_of(batch));
        let stored: Option<Vec<u8>> = within(stored.fetch_optional(connection)).await?;
        match stored {
            None => Ok(false),
            Some(bytes) if StoredBatch::decode(&bytes)? == *batch => Ok(true),
            Some(_) => Err(LogError::Conflict),
        }
    }

    /// One batch is one row and one statement, so the database keeps all of it or nothing.
    async fn insert(
        connection: &mut MySqlConnection,
        batch: &SealedBatch,
        payload: &[u8],
    ) -> Result<(), sqlx::Error> {
        sqlx::query("INSERT INTO event_log (slot, first_position, last_position, checksum, payload) VALUES (?, ?, ?, ?, ?)")
            .bind(Self::slot_of(batch))
            .bind(batch.range().first.0)
            .bind(batch.range().last.0)
            .bind(checksum_text(&batch.header().checksum))
            .bind(payload)
            .execute(connection)
            .await
            .map(|_| ())
    }

    /// **Put the snapshot into a transaction the caller owns.**
    async fn put_snapshot(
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

#[async_trait::async_trait]
impl LogStore for DoltLog {
    async fn validity(&self) -> Result<Validity, LogError> {
        Self::read_validity(&mut *self.reader().await?).await
    }

    /// **A batch lands only right behind the last one**: the end is read with the lock, and moves
    /// with each append. The first position of a batch is unique in the table as well, so a
    /// batch that somebody put there past the lock is a conflict.
    async fn append(&self, head: Position, batch: &SealedBatch) -> Result<Append, LogError> {
        if head != batch.header().expected_previous_position {
            return Err(LogError::Conflict);
        }
        let payload = StoredBatch::encode(batch)?;
        let mut appends = self.appends.lock().await;
        let mut open = appends.take();
        if let Some((connection, _)) = &mut open {
            match within(connection.ping()).await {
                // A store that says nothing now is not asked to take a write.
                Err(LogError::Store(why)) if why == NO_ANSWER => return Err(failed(why)),
                // The database closes a connection that was quiet for long, and the lock goes
                // with it.
                Err(_) => open = None,
                Ok(()) => {}
            }
        }
        let (mut connection, end) = match open {
            Some(open) => open,
            None => Self::locked(&self.pool, 1).await?,
        };
        if head != end {
            let held = Self::holds(&mut connection, batch).await;
            *appends = Some((connection, end));
            return match held? {
                true => Ok(Append::Committed(batch.range())),
                false => Err(LogError::Conflict),
            };
        }
        let sent = Self::insert(&mut connection, batch, &payload);
        let sent = tokio::time::timeout(ANSWERS_WITHIN, sent).await;
        let quiet = || Err(sqlx::Error::Io(std::io::ErrorKind::TimedOut.into()));
        let Err(why) = sent.unwrap_or_else(|_| quiet()) else {
            *appends = Some((connection, batch.range().last));
            return Ok(Append::Committed(batch.range()));
        };
        tracing::warn!(error = %why, "an append failed: the log is asked whether it holds the batch");
        let refused = why.as_database_error();
        // The connection ends first: its lock would refuse the one that asks, and after a refused
        // statement it goes on reading the store as it was at that statement.
        drop(connection);
        for _ in 0..ASKS {
            let answered = async {
                let (mut connection, end) = Self::locked(&self.pool, 1).await?;
                let landed = Self::holds(&mut connection, batch).await?;
                Ok((connection, end, landed))
            };
            let landed = match (answered.await, refused) {
                (Ok((connection, end, landed)), _) => {
                    *appends = Some((connection, end));
                    landed
                }
                // What the database refused it rolled back whole.
                (Err(LogError::Store(_)), Some(_)) => false,
                (Err(LogError::Store(error)), None) => {
                    tracing::warn!(%error, "the log did not answer; it is asked again");
                    continue;
                }
                (Err(other), _) => return Err(other),
            };
            return match (landed, refused) {
                (true, _) => Ok(Append::Committed(batch.range())),
                (false, None) => Ok(Append::DefinitelyNotCommitted),
                (false, Some(why)) if why.is_unique_violation() => Err(LogError::Conflict),
                (false, Some(why)) => Err(failed(why)),
            };
        }
        Ok(Append::Indeterminate)
    }

    async fn read_from(
        &self,
        position: Position,
        bound: usize,
    ) -> Result<Vec<SealedBatch>, LogError> {
        let rows = self.page(position, bound).await?;
        let batches = rows.into_iter().map(|(first, last, payload)| {
            let batch = StoredBatch::decode(&payload)?;
            match (batch.range().first.0, batch.range().last.0) == (first, last) {
                true => Ok(batch),
                false => Err(failed("event log range mismatch")),
            }
        });
        batches.collect()
    }

    /// **The checksum of the batch that ends at `position`**, from the column beside the
    /// positions, with no read of the payload. A row written before the column holds NULL, and
    /// that row is read whole.
    async fn checksum_ending_at(&self, position: Position) -> Result<Option<[u8; 32]>, LogError> {
        let row = sqlx::query(
            "SELECT checksum FROM event_log WHERE first_position IS NOT NULL AND last_position = ?",
        )
        .bind(position.0)
        .fetch_optional(&mut *self.reader().await?)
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

    /// Load the single slot, or the newest legacy slot before its replacement. **A store opened
    /// before its migrations ran holds no snapshot table**: the upgrade gate and a restore open
    /// the log over a recording older than it. There is nothing to restore there.
    async fn load_snapshot(&self) -> Result<Option<ValidatedSnapshot>, LogError> {
        let row = match sqlx::query(concat!(
            "SELECT ",
            snapshot_columns!(),
            " FROM log_snapshot ORDER BY covered_position DESC, slot DESC LIMIT 1"
        ))
        .fetch_optional(&mut *self.reader().await?)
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
                unreadable_snapshot(&row)
            })
        }))
    }

    async fn store_snapshot(&self, snapshot: &ValidatedSnapshot) -> Result<(), LogError> {
        let mut tx = self.pool.begin().await.map_err(failed)?;
        match Self::put_snapshot(&mut tx, snapshot).await {
            Ok(()) => tx.commit().await.map_err(failed),
            // As in `load_snapshot`: a recording with no snapshot table keeps none.
            Err(LogError::Store(why)) if no_table(&why) => Ok(()),
            Err(error) => Err(error),
        }
    }
}

/// **What a snapshot nobody can decode stands for.** Format 0 is no format any
/// build reads, so the boot refuses it by name and does not use it. It keeps which log the row
/// counts and how far, so a log that ends before it still refuses the start.
fn unreadable_snapshot(row: &sqlx::mysql::MySqlRow) -> ValidatedSnapshot {
    ValidatedSnapshot {
        snapshot_format_version: 0,
        projection_version: 0,
        log_identity: row.try_get("log_identity").unwrap_or_default(),
        representation_epoch: row.try_get("representation_epoch").unwrap_or_default(),
        erasure_epoch: row.try_get("erasure_epoch").unwrap_or_default(),
        covered_position: Position(row.try_get("covered_position").unwrap_or_default()),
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
