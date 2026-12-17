//! Test-only items moved out of the product file; compiled only where the file's gate is on.

use super::*;

impl DoltLog {
    /// **Open the log over a migrated store, served by `writer`.** The writer's ledgers open
    /// with it. Their open takes the lock before it reads the head: a predecessor that can
    /// still commit holds the lock, so a second owner is refused. A caller with no writer of
    /// its own passes a new one.
    pub async fn open(pool: MySqlPool, writer: Writer) -> Result<Self, LogError> {
        writer.open_ledgers(&pool).await.map_err(failed)?;
        Ok(Self {
            owner: Some(writer.clone()),
            ..writer.shared_log(&pool)
        })
    }

    /// The log's table with no writer, its head read: for a case that stages its own batches.
    pub(crate) async fn standalone(pool: MySqlPool) -> Result<Self, LogError> {
        let log = Self::unread(pool);
        log.create_validity().await?;
        let mut connection = Self::fresh(&log.inner.pool).await?;
        log.known_head(&mut connection).await?;
        Ok(log)
    }
}
