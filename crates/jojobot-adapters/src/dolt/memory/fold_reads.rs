//! **The two store reads the fold falls back to** while it holds no filled State.
//! They are inherent so the fold needs no `Memory` for the store beneath it.

use super::*;

impl DoltMemory {
    /// **Selected on the pointer, because the store has an index for it.** The
    /// default reads every entity's records to answer this; the pair of columns
    /// the pointer lives in carries an index, so the claims standing on one
    /// claim are a query.
    pub(crate) async fn built_on(&self, source: &FactAddress) -> Result<Vec<Fact>, MemoryError> {
        validate_read_subject(&source.home)?;
        self.counted_targeted_read();
        let mut tx = self.pool.begin().await.map_err(store)?;
        let moved = self.moved_in(&mut tx, source).await?;
        let source = moved.as_ref().unwrap_or(source);
        // **The column holds the badge, and a caller's address names a
        // handle.** Resolved here for the same reason every other addressed
        // lookup resolves one first — a stale-but-renamed handle still finds
        // what was built on it.
        let key = match self.resolve(&mut tx, &source.home).await? {
            Some((key, _)) => key,
            None => source.home.clone(),
        };
        // **A claim is named by every address it has had.** A merge that left
        // its pointers alone leaves a derived claim naming the address the
        // source had before, so each is asked for.
        let mut named_by = vec![FactAddress::new(key.clone(), source.local.clone())];
        let mut walk = ClaimWalk::new(named_by[0].home.clone(), named_by[0].local.clone());
        while Self::step_back(&mut tx, &mut walk).await? {
            let (home, local) = walk.at();
            named_by.push(FactAddress::new(home.clone(), local.clone()));
        }
        walk.finish()?;
        let mut standing_on: Vec<(FactAddress, Fact)> = Vec::new();
        for named in &named_by {
            let rows = sqlx::query(AssertSqlSafe(format!(
                "SELECT {FACT_COLUMNS} FROM fact WHERE derived_from = ? AND derived_from_id = ? \
                 ORDER BY entity, id"
            )))
            .bind(named.home.as_str())
            .bind(named.local.as_str())
            .fetch_all(&mut *tx)
            .await
            .map_err(store)?;
            // **Assembled by the one reader every other read here uses**, so a
            // claim reached through its lineage is the same record a recall
            // gives.
            let found = self.assemble(&mut tx, &rows).await?;
            for (row, mut fact) in rows.iter().zip(found) {
                let held = FactAddress::new(
                    EntityId(row.try_get::<String, _>("entity").map_err(store)?),
                    FactId(row.try_get::<String, _>("id").map_err(store)?),
                );
                // **A holder a merge left under the folded key is served at the
                // address the merge event gave it**, and one with no address
                // there is left out, as the claims read are.
                let served = Self::forward_address(&mut tx, &held).await?;
                if served != held {
                    let handle = self.current_handle(&mut tx, &served.home).await?;
                    fact.id = served.local.clone();
                    fact.home = handle.clone();
                    fact.subject = handle;
                } else if self.is_folded_key(&mut tx, &held.home).await? {
                    continue;
                }
                if !standing_on.iter().any(|(at, _)| at == &served) {
                    standing_on.push((served, fact));
                }
            }
        }
        standing_on.sort_by(|a, b| {
            a.0.home.as_str().cmp(b.0.home.as_str()).then_with(|| {
                jojobot_domain::memory::claim_label_order(a.0.local.as_str(), b.0.local.as_str())
            })
        });
        commit_native(tx).await.map_err(store)?;
        Ok(standing_on.into_iter().map(|(_, fact)| fact).collect())
    }

    /// **Two aggregates, not a read of either table's rows — plus two
    /// hashes, which are not either.** [`Self::scan`] pays for every entity
    /// and fact body it returns; the aggregates pay for neither —
    /// `entity_write` and `fact_write` are written on every mutation to
    /// each (see their own migrations' docs), so their count and newest
    /// moment answer "has anything changed through this application"
    /// without touching a body.
    ///
    /// **The hashes answer the question the aggregates cannot: has anything
    /// changed at all.** `DOLT_HASHOF_TABLE` is the table's own
    /// content-addressed root — maintained on every write to the table
    /// itself, application or not, and read as a lookup of an already-
    /// current value rather than recomputed by scanning. It is what makes a
    /// row removed or edited directly against `entity` or `fact` — rule 60's
    /// own supported path for a record to leave — visible to a signal built
    /// from an audit log that write never touches.
    pub(crate) async fn write_summary(&self) -> Result<Option<WriteSummary>, MemoryError> {
        let mut tx = self.pool.begin().await.map_err(store)?;
        let (entity_count, entity_latest): (i64, Option<String>) =
            sqlx::query_as("SELECT COUNT(*), MAX(written_at) FROM entity_write")
                .fetch_one(&mut *tx)
                .await
                .map_err(store)?;
        let (fact_count, fact_latest): (i64, Option<String>) =
            sqlx::query_as("SELECT COUNT(*), MAX(written_at) FROM fact_write")
                .fetch_one(&mut *tx)
                .await
                .map_err(store)?;
        let entity_hash: String = sqlx::query_scalar("SELECT DOLT_HASHOF_TABLE('entity')")
            .fetch_one(&mut *tx)
            .await
            .map_err(store)?;
        // `fact_write` rather than `fact`: `facts_projected`'s own doc says
        // a claim read answers from the newest write, never from the
        // claim's own row — so `fact_write` is the table a direct delete
        // has to be noticed against, and hashing `fact` would watch a table
        // nothing reads.
        let fact_hash: String = sqlx::query_scalar("SELECT DOLT_HASHOF_TABLE('fact_write')")
            .fetch_one(&mut *tx)
            .await
            .map_err(store)?;
        commit_native(tx).await.map_err(store)?;
        Ok(Some(WriteSummary {
            entities: (
                entity_count,
                entity_latest.and_then(|at| at.parse::<jiff::Timestamp>().ok()),
            ),
            facts: (
                fact_count,
                fact_latest.and_then(|at| at.parse::<jiff::Timestamp>().ok()),
            ),
            entity_hash: Some(entity_hash),
            fact_hash: Some(fact_hash),
        }))
    }

    /// The renewals the heartbeat home holds, of the role named or of every role.
    pub(crate) async fn lease_renewals(
        &self,
        only: Option<&EntityId>,
    ) -> Result<Vec<jojobot_domain::session::LeaseRenewal>, MemoryError> {
        self.lease_renewal_rows(only).await
    }
}
