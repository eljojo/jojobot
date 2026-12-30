//! **The rows a role's renewals are kept in** (HEARTBEAT, rule 743). A renewal is no event: the
//! memory holds it, and one row for each role keeps it for the next start.

use crate::dolt_log::{ANSWERS_WITHIN, beside_the_log_by};
use jiff::Timestamp;
use jojobot_domain::log::claims::lease_home::LeaseHome;
use jojobot_domain::log::command::queued;
use jojobot_domain::log::projection::Keeper;
use jojobot_domain::memory::{EntityId, MemoryError};
use sqlx::MySqlPool;
use std::time::Instant;

#[derive(Clone)]
pub struct HeartbeatHome {
    pool: MySqlPool,
}

impl HeartbeatHome {
    /// Open the home over the server's pool.
    pub fn open(pool: MySqlPool) -> Self {
        Self { pool }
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
                    .map(|(key, moment, at)| (key.as_str(), moment.as_str(), *at)),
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
    async fn renewals(&self) -> Result<Vec<(String, String, Timestamp)>, sqlx::Error> {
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
}

#[async_trait::async_trait]
impl LeaseHome for HeartbeatHome {
    fn deadline(&self) -> Instant {
        Instant::now() + ANSWERS_WITHIN
    }

    async fn keep(
        &self,
        role: &EntityId,
        moment: Timestamp,
        kept_at: Timestamp,
        by: Instant,
    ) -> Result<(), MemoryError> {
        let row = sqlx::query(
            "REPLACE INTO role_lease_heartbeat (role, moment, written_at) VALUES (?, ?, ?)",
        )
        .bind(role.as_str().to_string())
        .bind(moment.to_string())
        .bind(kept_at.to_string());
        let unkept = |why: &dyn std::fmt::Display| {
            MemoryError::Store(format!("the row of a renewal was not written: {why}"))
        };
        let kept = beside_the_log_by(&self.pool, by.into(), |connection| {
            Box::pin(row.execute(connection))
        });
        let kept = kept.await.map_err(|why| unkept(&why))?;
        kept.map(|_| ()).map_err(|why| unkept(&why))
    }

    async fn renewal(
        &self,
        role: &EntityId,
        by: Instant,
    ) -> Result<Option<Timestamp>, MemoryError> {
        let row = sqlx::query_scalar::<_, String>(
            "SELECT moment FROM role_lease_heartbeat WHERE role = ?",
        )
        .bind(role.as_str().to_string());
        let unread = |why: &dyn std::fmt::Display| {
            MemoryError::Store(format!("the row of a renewal was not read: {why}"))
        };
        let held = beside_the_log_by(&self.pool, by.into(), |connection| {
            Box::pin(row.fetch_optional(connection))
        });
        let held = held.await.map_err(|why| unread(&why))?;
        let held = held.map_err(|why| unread(&why))?;
        held.map(|moment| moment.parse().map_err(|why| unread(&why)))
            .transpose()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **The heartbeat home keeps a moment and replaces it**: one row for each role, written
    /// outside any transaction of a write, and every row is read at the start.
    #[tokio::test]
    async fn the_heartbeat_home_keeps_one_row_for_each_role() {
        let pool = crate::testing::shared_database("heartbeathome")
            .await
            .expect("a database");
        crate::dolt::migrate::run(&pool).await.expect("the schema");
        let home = HeartbeatHome::open(pool);
        let role = EntityId("badge-r".into());
        let at = |text: &str| text.parse::<Timestamp>().expect("a timestamp");
        for moment in ["2026-11-25T01:00:00Z", "2026-11-25T01:30:00Z"] {
            home.keep(
                &role,
                at(moment),
                at("2026-11-25T02:00:00Z"),
                home.deadline(),
            )
            .await
            .expect("the row is written");
            assert_eq!(
                home.renewals().await.expect("the rows read"),
                [(
                    role.to_string(),
                    moment.to_string(),
                    at("2026-11-25T02:00:00Z")
                )]
            );
        }
    }
}
