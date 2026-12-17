//! Test-only items moved out of the product file; compiled only where the file's gate is on.

use super::*;

impl Seam {
    /// The batches `catch_up` has read since the seam opened.
    pub(crate) fn batches_reread(&self) -> u64 {
        self.reread.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Stage `events` as one batch in `tx`, against the head the log holds.
    pub(crate) async fn stage(
        self: &Arc<Self>,
        tx: &mut Transaction<'_, MySql>,
        events: Vec<LedgerEvent>,
        at: Timestamp,
    ) -> Result<Pending, LedgerError> {
        self.stage_members(tx, Self::members(events, Vec::new()), at)
            .await
    }

    /// **Stage `members` as one batch in `tx`**: one batch per transaction, the ledger
    /// members first and the claims members after them. What is staged passed
    /// [`Seam::admit`], so a member the log could not read again, or a claims event while
    /// the log holds no completed claims import (see [`CLAIMS_IMPORT_PREFIX`]), is refused
    /// before the transaction commits and never after it.
    pub(crate) async fn stage_members(
        self: &Arc<Self>,
        tx: &mut Transaction<'_, MySql>,
        members: Vec<Member>,
        at: Timestamp,
    ) -> Result<Pending, LedgerError> {
        let members = self.admit(members, at).await?;
        let head = self.rows()?.head_in(tx).await.map_err(refused)?;
        let batch = Self::seal(head, &members, at, None)?;
        let staged = self
            .rows()?
            .stage(tx, Position(head), &batch)
            .await
            .map_err(refused)?;
        Ok(Pending {
            seam: Arc::clone(self),
            staged,
            batch: StoredBatch::committed(batch.range(), members, false),
        })
    }

    /// Append `events` as a batch of their own, in a transaction of their own.
    pub(crate) async fn append_event_batch(
        self: &Arc<Self>,
        pool: &sql::Pool,
        events: Vec<LedgerEvent>,
        at: Timestamp,
    ) -> Result<(), LedgerError> {
        // As [`sql::Pool::begin`] does: a settle takes the fence, which ends the connection
        // that a transaction already open would be on.
        self.settle().await?;
        let mut tx = pool
            .writer()
            .begin()
            .await
            .map_err(|e| LedgerError::Store(sql::why(&e)))?;
        let pending = self.stage(&mut tx, events, at).await?;
        match sql::commit(tx).await {
            Ok(()) => {
                pending.committed();
                Ok(())
            }
            Err(error) => {
                pending.unknown();
                // **The error goes through the writer's own classification**, which
                // marks the native connection uncertain: the job then closes it at a
                // terminal boundary before any read of the tail, as for every other
                // commit of this writer.
                Err(sql::store_error::<LedgerError>(error))
            }
        }
    }

    /// **Whether the claims state is behind the log** because a claims member could
    /// not be read. Only the cases ask.
    pub(crate) fn claims_behind(&self) -> bool {
        self.lock("claims_behind").0.claims_unreadable.is_some()
    }

    /// Read the held ledgers. Only the cases ask.
    pub(crate) fn read<T>(&self, read: impl FnOnce(&State) -> T) -> T {
        read(&self.lock("ledger_read").0.projection.ledger)
    }
}
