//! Badges for rows seeded by the mail and session migration cases.

use super::store;
use jojobot_domain::memory::MemoryError;

#[cfg(test)]
impl super::DoltMemory {
    /// **Give a badge to every row written without one**, for the cases that seed rows
    /// below the surface and then read them through the mail and session migrations.
    /// No boot calls it: a row a build wrote carries its badge. Returns how many it gave.
    ///
    /// TEMPORARY(9.3.6): the mail and session migration cases still seed rows; owned by q-936-mail-as-events and q-936-sessions-as-events.
    pub async fn badge_the_unbadged(&self) -> Result<usize, MemoryError> {
        let waiting: Vec<String> =
            sqlx::query_scalar("SELECT id FROM entity WHERE badge IS NULL ORDER BY id")
                .fetch_all(&self.pool)
                .await
                .map_err(store)?;
        let mut given = 0;
        for handle in waiting {
            let mut tx = self.pool.begin().await.map_err(store)?;
            let badge = super::mint_badge(&mut tx, &self.draw).await?;
            sqlx::query("UPDATE entity SET badge = ? WHERE id = ? AND badge IS NULL")
                .bind(&badge)
                .bind(&handle)
                .execute(&mut *tx)
                .await
                .map_err(store)?;
            super::append_entity_write(
                &mut tx,
                &jojobot_domain::memory::EntityId(handle.clone()),
                &self.clock,
                None,
            )
            .await?;
            tx.commit().await.map_err(store)?;
            given += 1;
        }
        Ok(given)
    }
}
