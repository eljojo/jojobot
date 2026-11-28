//! **The one test for "this handle is a retired supplied one"**, read by the claims
//! import. It reads `supplied_handle`, which no boot writes now: the importer cases write it
//! through [`super::DoltMemory::record_supplied_handles`], and the upgrade gate plants rows.
//! TEMPORARY(9.3.5), owner card `q-935-memory-whole` slice F: it goes with the importer that reads it.

use jojobot_domain::memory::MemoryError;

use super::store;

/// **A handle with writes filed under its text, no row, no former handle wearing it,
/// and listed as supplied by some build.** Whether this build supplies the handle now
/// is asked of the caller.
pub(super) async fn retired_supplied_handles<'e, E>(executor: E) -> Result<Vec<String>, MemoryError>
where
    E: sqlx::Executor<'e, Database = sqlx::MySql>,
{
    sqlx::query_scalar(
        "SELECT DISTINCT entity FROM (
             SELECT entity FROM fact UNION SELECT entity FROM field_write
         ) AS written
         WHERE entity LIKE '%:%'
           AND entity NOT IN (SELECT id FROM entity)
           AND entity NOT IN (SELECT former_handle FROM entity_former_handle)
           AND entity IN (SELECT handle FROM supplied_handle)
         ORDER BY entity",
    )
    .fetch_all(executor)
    .await
    .map_err(store)
}

#[cfg(test)]
impl super::DoltMemory {
    /// **Give a badge to every row written without one**, for the cases that seed rows
    /// below the surface and then read them through the mail and session migrations.
    /// No boot calls it: a row a build wrote carries its badge. Returns how many it gave.
    ///
    /// TEMPORARY(9.3.6): the mail and session migration cases still seed rows; goes with @work:q-936-mail-as-events and @work:q-936-sessions-as-events.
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

impl super::DoltMemory {
    /// **Record the handles this build supplies as records, and the handles the build
    /// lists as supplied by an earlier build**, in `supplied_handle`: what the claims
    /// import reads to tell a retired supplied handle. A row is never removed.
    /// TEMPORARY(9.3.5), owner card `q-935-memory-whole` slice F: no boot calls it now, only the importer cases.
    pub async fn record_supplied_handles(
        &self,
        retired: &[jojobot_domain::memory::EntityId],
    ) -> Result<(), MemoryError> {
        let supplied = self
            .supplied
            .records()
            .map(|(entity, _)| entity.id.as_str());
        let listed = retired.iter().map(jojobot_domain::memory::EntityId::as_str);
        for handle in supplied.chain(listed) {
            sqlx::query("INSERT IGNORE INTO supplied_handle (handle) VALUES (?)")
                .bind(handle)
                .execute(&self.pool)
                .await
                .map_err(store)?;
        }
        Ok(())
    }
}
