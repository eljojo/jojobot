//! **A role's claim of its seat rides the heartbeat home.** A claim writes the key
//! `claimed_at` on a role, and the heartbeat row of that role must not keep the
//! moment of a previous claimant. The claim is decided over the claims State and
//! its events are what a write has to show for it, so the note is made from the
//! events a decision admitted and from nothing a row says.

use super::memory_boot::store;
use crate::writer::requests::commit_native;
use jojobot_domain::{
    clock::Clock,
    memory::{EntityId, MemoryError},
};
use sqlx::{MySql, MySqlPool, Transaction};

/// **HEARTBEAT (rule 743): the rows a role's renewals are kept in**, as the write
/// bodies of the domain ask of them. Each write is its own transaction and follows the
/// batch it belongs to: the call has landed, so a row that cannot be written is named in
/// the log by this hook and the call is not failed.
#[derive(Clone)]
pub struct HeartbeatHome {
    pub(super) pool: crate::writer::sql::Pool,
    pub(super) clock: Clock,
}

impl HeartbeatHome {
    /// Open the durable renewal home over the server's pool and clock.
    pub fn open(pool: MySqlPool, clock: Clock) -> Self {
        Self {
            pool: pool.into(),
            clock,
        }
    }

    /// **Keep a renewal's moment in the heartbeat home**, one row per role,
    /// replaced in place. Answers the instant the row was kept.
    async fn set_lease_heartbeat(
        tx: &mut Transaction<'_, MySql>,
        role: &EntityId,
        moment: &str,
        clock: &Clock,
    ) -> Result<jiff::Timestamp, MemoryError> {
        let kept_at = clock.now();
        sqlx::query(
            "REPLACE INTO role_lease_heartbeat (role, moment, written_at) VALUES (?, ?, ?)",
        )
        .bind(role.as_str())
        .bind(moment)
        .bind(kept_at.to_string())
        .execute(&mut **tx)
        .await
        .map_err(store)?;
        Ok(kept_at)
    }

    /// The session lookup used when a claim checks its writer.
    pub fn run_bots(&self) -> std::sync::Arc<jojobot_domain::log::claims::job::RunBotsMeasure> {
        let pool = self.pool.clone();
        std::sync::Arc::new(move |runs| {
            let pool = pool.clone();
            Box::pin(async move {
                super::run_bots::bots_of_the_runs_in(&pool, runs.into_iter().collect()).await
            })
        })
    }

    fn named(role: &EntityId, what: &str, error: &MemoryError) {
        tracing::warn!(
            role = %role,
            %error,
            "the heartbeat home could not {what}; the write landed and the log holds the moment"
        );
    }
}

/// **The home is where the served State reads its renewals from**: every row, filed under
/// the key the write filed it under. The State finds the object by that key, and the home
/// reads no entity row to name one.
#[async_trait::async_trait]
impl crate::served_state::LeaseSource for HeartbeatHome {
    async fn renewals(&self) -> Result<Vec<jojobot_domain::session::LeaseRenewal>, MemoryError> {
        let mut tx = self.pool.begin().await.map_err(store)?;
        let rows: Vec<(String, String, String)> =
            sqlx::query_as("SELECT role, moment, written_at FROM role_lease_heartbeat")
                .fetch_all(&mut *tx)
                .await
                .map_err(store)?;
        commit_native(tx).await.map_err(store)?;
        Ok(rows
            .into_iter()
            .filter_map(|(key, moment, written_at)| {
                let kept_at = parse_stamp(Some(written_at), &key)?;
                // **A renewal is a change of the role at the moment the home kept it.**
                // The role's other writes are the State's own, and the State orders this
                // one against them.
                Some(jojobot_domain::session::LeaseRenewal {
                    key: EntityId(key),
                    moment,
                    kept_at,
                    changed_at: Some(kept_at),
                })
            })
            .collect())
    }
}

#[async_trait::async_trait]
impl jojobot_domain::log::claims::lease_home::LeaseHome for HeartbeatHome {
    async fn renewal(
        &self,
        role: &EntityId,
    ) -> Result<Option<(String, jiff::Timestamp)>, MemoryError> {
        let mut tx = self.pool.begin().await.map_err(store)?;
        let row: Option<(String, String)> =
            sqlx::query_as("SELECT moment, written_at FROM role_lease_heartbeat WHERE role = ?")
                .bind(role.as_str())
                .fetch_optional(&mut *tx)
                .await
                .map_err(store)?;
        commit_native(tx).await.map_err(store)?;
        Ok(row.and_then(|(moment, kept)| {
            parse_stamp(Some(kept), role.as_str()).map(|kept| (moment, kept))
        }))
    }

    async fn keep(&self, role: &EntityId, moment: &str) -> Result<jiff::Timestamp, MemoryError> {
        let kept = async {
            let mut tx = self.pool.begin().await.map_err(store)?;
            let kept_at = Self::set_lease_heartbeat(&mut tx, role, moment, &self.clock).await?;
            commit_native(tx).await.map_err(store)?;
            Ok(kept_at)
        }
        .await;
        if let Err(error) = &kept {
            Self::named(role, "keep the renewal", error);
        }
        kept
    }

    async fn keep_in_place(
        &self,
        role: &EntityId,
        _handle: &EntityId,
        moment: &str,
        _session: Option<&str>,
    ) -> Result<jiff::Timestamp, MemoryError> {
        let mut tx = self.pool.begin().await.map_err(store)?;
        let kept_at = Self::set_lease_heartbeat(&mut tx, role, moment, &self.clock).await?;
        crate::writer::requests::commit_emitted(tx, &self.clock)
            .await
            .map_err(store)?;
        Ok(kept_at)
    }

    async fn clear(&self, role: &EntityId) -> Result<(), MemoryError> {
        let cleared = async {
            let mut tx = self.pool.begin().await.map_err(store)?;
            sqlx::query("DELETE FROM role_lease_heartbeat WHERE role = ?")
                .bind(role.as_str())
                .execute(&mut *tx)
                .await
                .map_err(store)?;
            commit_native(tx).await.map_err(store)?;
            Ok(())
        }
        .await;
        if let Err(error) = &cleared {
            Self::named(role, "clear the row", error);
        }
        cleared
    }
}

fn parse_stamp(stamp: Option<String>, entity: &str) -> Option<jiff::Timestamp> {
    let text = stamp?;
    match text.parse::<jiff::Timestamp>() {
        Ok(at) => Some(at),
        Err(e) => {
            tracing::warn!(error = %e, entity, "a write's stamp does not parse; it reads as unstamped");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use jojobot_domain::log::claims::lease_home::LeaseHome;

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
