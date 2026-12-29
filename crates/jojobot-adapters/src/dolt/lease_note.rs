//! **The rows a role's renewals are kept in** (HEARTBEAT, rule 743). A renewal is no event: the
//! memory holds it, and one row for each role keeps it for the next start. A row is written
//! after the batch it belongs to, so a write that landed never fails for its row.

use jojobot_domain::clock::Clock;
use jojobot_domain::log::claims::lease_home::LeaseHome;
use jojobot_domain::log::command::queued;
use jojobot_domain::log::projection::Keeper;
use jojobot_domain::memory::{EntityId, MemoryError};
use sqlx::MySqlPool;

#[derive(Clone)]
pub struct HeartbeatHome {
    pool: MySqlPool,
    clock: Clock,
}

fn store(error: sqlx::Error) -> MemoryError {
    tracing::error!(%error, "the rows of the role renewals failed");
    MemoryError::Store("the memory store could not be reached".into())
}

impl HeartbeatHome {
    /// Open the durable renewal home over the server's pool and clock.
    pub fn open(pool: MySqlPool, clock: Clock) -> Self {
        Self { pool, clock }
    }

    /// **Lay every renewal the rows hold over the memory**, before anything reads a role: without
    /// them a live role reads as lapsed. The error names the table and the store's own words,
    /// because the line that stops a start says what to look at.
    pub async fn load_into(&self, keeper: std::sync::Arc<dyn Keeper>) -> Result<(), MemoryError> {
        let (home, held) = (self.clone(), keeper.clone());
        let loaded = queued(&*keeper, async move {
            let renewals = home.renewals().await?;
            // A row is filed under the key of its write, and the memory finds the role by it.
            held.now().claims.load_leases(
                renewals
                    .iter()
                    .map(|(key, moment, at)| (key.as_str(), moment.as_str(), *at, Some(*at))),
            );
            Ok(())
        });
        loaded.await.map_err(|why: sqlx::Error| {
            MemoryError::Store(format!(
                "the table `role_lease_heartbeat` could not be read: {why}"
            ))
        })
    }

    /// Every row: the key of the role, the moment, and when it was kept. One whose stamp does not
    /// parse is as unreadable as the table: left out, its role would read as lapsed.
    async fn renewals(&self) -> Result<Vec<(String, String, jiff::Timestamp)>, sqlx::Error> {
        let rows: Vec<(String, String, String)> =
            sqlx::query_as("SELECT role, moment, written_at FROM role_lease_heartbeat")
                .fetch_all(&self.pool)
                .await?;
        let read = rows.into_iter().map(|(key, moment, kept)| {
            let at = kept.parse().map_err(|e| {
                let why = format!("the renewal of {key} has the stamp {kept:?}: {e}");
                sqlx::Error::Decode(why.into())
            })?;
            Ok((key, moment, at))
        });
        read.collect()
    }

    /// Say that a row was not written, for a write that landed all the same.
    fn named<T>(
        role: &EntityId,
        what: &str,
        done: Result<T, MemoryError>,
    ) -> Result<T, MemoryError> {
        done.inspect_err(|error| {
            tracing::warn!(
                role = %role,
                %error,
                "the heartbeat home could not {what}; the write landed and the log holds the moment"
            );
        })
    }
}

#[async_trait::async_trait]
impl LeaseHome for HeartbeatHome {
    async fn renewal(
        &self,
        role: &EntityId,
    ) -> Result<Option<(String, jiff::Timestamp)>, MemoryError> {
        let row: Option<(String, String)> =
            sqlx::query_as("SELECT moment, written_at FROM role_lease_heartbeat WHERE role = ?")
                .bind(role.as_str())
                .fetch_optional(&self.pool)
                .await
                .map_err(store)?;
        Ok(row.and_then(|(moment, kept)| match kept.parse() {
            Ok(at) => Some((moment, at)),
            Err(error) => {
                tracing::warn!(%error, %role, "a renewal's stamp does not parse; it is not used");
                None
            }
        }))
    }

    async fn keep(&self, role: &EntityId, moment: &str) -> Result<jiff::Timestamp, MemoryError> {
        let kept = self.keep_in_place(role, role, moment, None).await;
        Self::named(role, "keep the renewal", kept)
    }

    async fn keep_in_place(
        &self,
        role: &EntityId,
        _handle: &EntityId,
        moment: &str,
        _session: Option<&str>,
    ) -> Result<jiff::Timestamp, MemoryError> {
        let kept_at = self.clock.now();
        sqlx::query(
            "REPLACE INTO role_lease_heartbeat (role, moment, written_at) VALUES (?, ?, ?)",
        )
        .bind(role.as_str())
        .bind(moment)
        .bind(kept_at.to_string())
        .execute(&self.pool)
        .await
        .map_err(store)?;
        Ok(kept_at)
    }

    async fn clear(&self, role: &EntityId) -> Result<(), MemoryError> {
        let cleared = sqlx::query("DELETE FROM role_lease_heartbeat WHERE role = ?")
            .bind(role.as_str())
            .execute(&self.pool)
            .await
            .map(|_| ())
            .map_err(store);
        Self::named(role, "clear the row", cleared)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **The heartbeat home keeps a moment, replaces it and clears it**, in the rows the
    /// store reads at its fill: one row for each role, written outside any transaction
    /// of a write.
    #[tokio::test]
    async fn the_heartbeat_home_keeps_replaces_and_clears_the_row_of_a_role() {
        let pool = crate::testing::shared_database("heartbeathome")
            .await
            .expect("a database");
        crate::dolt::migrate::run(&pool).await.expect("the schema");
        let home = HeartbeatHome::open(pool.clone(), Clock::Real);
        let role = EntityId("badge-r".into());
        let moment_of = || async {
            sqlx::query_scalar::<_, String>(
                "SELECT moment FROM role_lease_heartbeat WHERE role = ?",
            )
            .bind(role.as_str())
            .fetch_optional(&pool)
            .await
            .expect("the row reads")
        };

        let first = home
            .keep(&role, "2026-11-25T01:00:00Z")
            .await
            .expect("the moment is kept");
        assert_eq!(moment_of().await.as_deref(), Some("2026-11-25T01:00:00Z"));

        let second = home
            .keep(&role, "2026-11-25T01:30:00Z")
            .await
            .expect("the moment is replaced");
        assert!(second >= first, "the instant kept does not run backwards");
        assert_eq!(
            moment_of().await.as_deref(),
            Some("2026-11-25T01:30:00Z"),
            "one row for each role, replaced in place"
        );

        home.clear(&role).await.expect("the row is cleared");
        assert_eq!(moment_of().await, None, "a clear leaves no row");
    }
}
