//! **The event log, written and read through the one writer.** A batch goes into
//! the store inside a transaction on the writer's native connection, so it
//! commits or rolls back with whatever else that transaction holds, and a commit
//! whose outcome is not known is settled by the writer's own fence: the old
//! connection is killed, the lock is taken, and one read of the log's tail on the
//! reader that fence opened says what the head is. One fence, not two.
//!
//! The log's table, its batch codec and its head are [`DoltLog`]'s; this type
//! owns when they run.

use std::future::Future;

use crate::dolt_log::DoltLog;
use crate::writer::{Writer, recovery::guarded, sql};
use jojobot_domain::log::*;
use sqlx::MySqlPool;

/// The rail the log is uncertain on, in the writer's account of uncertainty.
const RAIL: &str = "event-log";

#[derive(Clone)]
pub struct WriterLog {
    writer: Writer,
    pool: sql::Pool,
    log: DoltLog,
}

impl WriterLog {
    /// Open the log over a migrated store, served by `writer`. A caller with no
    /// writer of its own passes a new one: it then has a private owner.
    pub async fn open(pool: MySqlPool, writer: Writer) -> Result<Self, LogError> {
        let this = Self {
            log: writer.shared_log(&pool),
            pool: pool.into(),
            writer,
        };
        // The head is read on the writer's connection, which takes the lock
        // first: a predecessor that can still commit holds the lock, so this
        // read cannot be taken beside it, and a second owner is refused.
        let (pool, log) = (this.pool.clone(), this.log.clone());
        this.job(Box::pin(async move {
            let mut tx = pool.begin().await.map_err(sql::store_error::<LogError>)?;
            log.create_validity().await?;
            let settled = log.settle_on(&mut tx).await;
            let _ = tx.rollback().await;
            settled
        }))
        .await?;
        Ok(this)
    }

    /// **The log over the writer whose job is running, and the store the seam holds.** The
    /// ledger seam commits a write through it from inside the job of that write: the writer
    /// runs a nested call in the job it is in, so the append shares the write's connection
    /// and fence, and the log's uncertainty is tracked as for every other append.
    pub(crate) fn over(writer: Writer, pool: sql::Pool, log: DoltLog) -> Self {
        Self { writer, pool, log }
    }

    /// The last position the log holds, as its one writer knows it. None while a
    /// commit of unknown outcome has left the head unsettled.
    pub fn head(&self) -> Option<Position> {
        self.log.held_head().map(Position)
    }

    /// **Settle the head after the store was changed beneath the log**, by one
    /// read of its tail on a connection the caller has fenced. A restore, a
    /// migration tool or a test that writes the table itself calls this; the
    /// log never calls it.
    pub async fn settle(&self, reader: &MySqlPool) -> Result<(), LogError> {
        self.log.settle(reader).await
    }

    /// Run `work` as one job of the writer, under the log's uncertainty scope. A
    /// job that finds the log uncertain first fences and settles the head; a job
    /// whose commit is not known leaves it uncertain and does the same.
    async fn job<T: Send + 'static>(
        &self,
        work: impl Future<Output = Result<T, LogError>> + Send + 'static,
    ) -> Result<T, LogError> {
        let log = self.log.clone();
        let writer = self.writer.clone();
        let done = Box::pin(self.writer.run(async move {
            guarded(&writer, RAIL, work, || {
                let log = log.clone();
                let writer = writer.clone();
                async move {
                    log.settle_in_fence().await?;
                    // The recovered tail may have changed any name. Delivery waits for
                    // the outer writer job, after the seam has replayed that tail.
                    writer.publish(crate::writer::publish::Change::Things {
                        touched: Vec::new(),
                        names_changed: true,
                        generation: None,
                    });
                    Ok::<(), LogError>(())
                }
            })
            .await
        }))
        .await;
        match done {
            // A job refused while the log is uncertain was not started, and what
            // the log holds is still not known: the caller is told so.
            Err(_) if self.writer.rail_uncertain(RAIL) => Err(LogError::Indeterminate),
            other => other,
        }
    }

    /// **Run a read of the log as a job of the writer.** It waits its turn and finds
    /// the log settled as any job does, but it sends no write, so a read that fails
    /// is a store error that leaves the log certain.
    async fn read_job<T: Send + 'static>(
        &self,
        work: impl Future<Output = Result<T, LogError>> + Send + 'static,
    ) -> Result<T, LogError> {
        self.job(Box::pin(async move {
            sql::nothing_sent();
            work.await
        }))
        .await
    }

    async fn append_in_job(&self, head: Position, batch: &SealedBatch) -> Result<Append, LogError> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(sql::store_error::<LogError>)?;
        // **A batch already stored answers as it did.** A repeat of the same
        // batch is committed, not applied twice; the same identity with other
        // bytes is a conflict.
        let stored: Option<Vec<u8>> =
            sqlx::query_scalar("SELECT payload FROM event_log WHERE slot = ?")
                .bind(DoltLog::slot_of(batch))
                .fetch_optional(&mut *tx)
                .await
                .map_err(sql::store_error::<LogError>)?;
        if let Some(bytes) = stored {
            return if DoltLog::decode_stored(&bytes)? == *batch {
                Ok(Append::Committed(batch.range()))
            } else {
                Err(LogError::Conflict)
            };
        }
        let staged = self.log.stage(&mut tx, head, batch).await?;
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

#[cfg(test)]
mod fault_tests;
#[cfg(test)]
mod tests;

impl WriterLog {
    async fn append_batch(&self, head: Position, batch: &SealedBatch) -> Result<Append, LogError> {
        let this = self.clone();
        let batch = batch.clone();
        let appended = self
            .job(Box::pin(
                async move { this.append_in_job(head, &batch).await },
            ))
            .await;
        match appended {
            // The contract answers an unknown commit as a value, not an error.
            Err(LogError::Indeterminate) => Ok(Append::Indeterminate),
            other => other,
        }
    }
}

#[async_trait::async_trait]
impl LogStore for WriterLog {
    async fn validity(&self) -> Result<Validity, LogError> {
        let log = self.log.clone();
        self.read_job(async move { log.validity().await }).await
    }

    async fn append(&self, head: Position, batch: &SealedBatch) -> Result<Append, LogError> {
        self.append_batch(head, batch).await
    }

    async fn read_from(
        &self,
        position: Position,
        bound: usize,
    ) -> Result<Vec<SealedBatch>, LogError> {
        let log = self.log.clone();
        self.read_job(async move { log.read_from(position, bound).await })
            .await
    }

    async fn checksum_ending_at(&self, position: Position) -> Result<Option<[u8; 32]>, LogError> {
        let log = self.log.clone();
        self.read_job(async move { log.checksum_ending_at(position).await })
            .await
    }

    async fn load_snapshot(&self) -> Result<Option<ValidatedSnapshot>, LogError> {
        let log = self.log.clone();
        self.read_job(async move { log.load_snapshot().await })
            .await
    }

    async fn store_snapshot(&self, snapshot: &ValidatedSnapshot) -> Result<(), LogError> {
        let pool = self.pool.clone();
        let snapshot = snapshot.clone();
        self.job(Box::pin(async move {
            let mut tx = pool.begin().await.map_err(sql::store_error::<LogError>)?;
            DoltLog::put_snapshot(&mut tx, &snapshot).await?;
            sql::commit(tx).await.map_err(sql::store_error::<LogError>)
        }))
        .await
    }
}
