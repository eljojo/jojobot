//! Test-only items moved out of the product file; compiled only where the file's gate is on.

use super::*;

impl Pool {
    /// A connection on the writer's side, in the phase bookkeeping a commit
    /// reports through. Only the lost-connection cases call it.
    pub(crate) async fn acquire(&self) -> Result<sqlx::pool::PoolConnection<MySql>, sqlx::Error> {
        if READING.try_with(|()| ()).is_ok() {
            return self.reader().acquire().await;
        }
        set_phase(Phase::BeforeCommit);
        let conn = self.writer().acquire().await?;
        set_phase(Phase::InFlight);
        Ok(conn)
    }
}
