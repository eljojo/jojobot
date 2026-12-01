//! **Plant the rows of a merge on a bare store, as a deployed build wrote them.**
//! TEMPORARY(9.3.6) q-936-seed-merge-callers-over-the-log
//! Thirteen remaining callers hold live rules that still need log-path fixtures.
//! For the cases whose subject is the rows themselves (the claims import, the row
//! readers): they need a store that holds a merge and no log, and no store route
//! writes those rows any more. It decides nothing and refuses nothing a merge
//! refuses: the sides must exist, and a document or a list is not planted.
//!
//! Like [`seed_capture`](DoltMemory::seed_capture), a bare store emits no event
//! for what it plants.

use super::*;

impl DoltMemory {
    /// **One merge, as rows**: the account of the fold on the survivor under the
    /// next id the survivor's rows hold, the id each claim of the duplicate takes
    /// there, the merge event rows, the versions of the duplicate and its children,
    /// and the mark that sends the duplicate's name to the survivor.
    pub async fn seed_merge(
        &self,
        folded: &EntityId,
        survivor: &EntityId,
        reason: Option<&str>,
        date: Date,
        caller: &EntityId,
        session: Option<&str>,
    ) -> Result<Merge, MemoryError> {
        if jojobot_domain::memory::entries::places_its_records(folded.kind()) {
            return Err(MemoryError::InvalidFact(
                "seed_merge plants the rows of a thing and no document or list".into(),
            ));
        }
        let account = merge_account(folded, survivor, reason, date)?;
        let standing = standing_of(&account);
        let mut tx = self.pool.begin().await.map_err(store)?;
        let missing = |side: &EntityId| MemoryError::UnknownEntity {
            attempted: side.to_string(),
            nearest: Vec::new(),
        };
        let (folded_key, _) = self
            .resolve(&mut tx, folded)
            .await?
            .ok_or_else(|| missing(folded))?;
        let (survivor_key, survivor_handle) = self
            .resolve(&mut tx, survivor)
            .await?
            .ok_or_else(|| missing(survivor))?;
        Self::drop_the_renewal(&mut tx, &folded_key).await?;
        let moving: Vec<FactId> = {
            let mut served = self.facts_projected(&mut tx, &folded_key).await?;
            served.sort_by_key(|fact| fact.id.ordinal());
            served.into_iter().map(|fact| fact.id).collect()
        };
        let mut minted = Self::mint_many(&mut tx, &survivor_key, moving.len() + 1).await?;
        let account_id = minted.pop().expect("one more id than claims was asked for");
        let rehomed = moving.len();
        let address_map: Vec<(String, String)> = moving
            .iter()
            .zip(&minted)
            .map(|(was, now)| (was.as_str().to_string(), now.as_str().to_string()))
            .collect();
        let record = Fact {
            app_stamp: None,
            written_by_another: false,
            sets: Default::default(),
            reaching: account.fields.keys().cloned().collect(),
            field_links: Default::default(),
            id: account_id,
            home: survivor_key.clone(),
            subject: survivor_key.clone(),
            content: account.content,
            details: account.details,
            provenance: account.provenance,
            standing,
            status: account.status,
            recorded_at: account.recorded_at,
            happened_at: account.happened_at,
            happened_through: account.happened_through,
            edge: account.edge,
            fields: account.fields,
            refs: account.refs,
            derived_from: account.derived_from,
            stands_for: Vec::new(),
            inserted_at: Some(self.clock.now()),
            stale_after: None,
            receipt: None,
        };
        let bot = if caller.kind() == Some(jojobot_domain::memory::EntityKind::BOT) {
            Some(self.stored_writer(&mut tx, caller).await?)
        } else {
            None
        };
        let claim_write = self
            .write_fact(&mut tx, &record, &self.clock, session, bot.as_ref())
            .await?;
        self.append_writes(
            &mut tx,
            &record.home,
            &record.id,
            written_keys(&record),
            &Default::default(),
            claim_write,
        )
        .await?;
        let merged_at = self.clock.now().to_string();
        append_merge_event(
            &mut tx,
            &folded_key,
            &survivor_key,
            merged_at.clone(),
            session,
            &address_map,
        )
        .await?;
        let bare = Self::folds_without_an_event(&mut tx).await?;
        for child in self
            .children_served_under(&mut tx, &folded_key, &bare)
            .await?
        {
            append_entity_version_at(
                &mut tx,
                &child,
                Some(&survivor_key),
                merged_at.clone(),
                session,
            )
            .await?;
        }
        sqlx::query("UPDATE entity SET merged_into = ? WHERE id = ?")
            .bind(survivor.as_str())
            .bind(folded.as_str())
            .execute(&mut *tx)
            .await
            .map_err(store)?;
        append_entity_version_at(&mut tx, folded, None, merged_at, session).await?;
        let survived = self
            .index(&mut tx)
            .await?
            .into_iter()
            .find(|e| &e.id == survivor)
            .ok_or_else(|| missing(survivor))?;
        crate::writer::requests::commit(tx, &self.clock, || {
            serde_json::json!({
                "folded": folded.to_string(),
                "survivor": survivor.to_string(),
            })
            .to_string()
        })
        .await
        .map_err(store)?;
        Ok(Merge {
            survivor: survived,
            folded: folded.clone(),
            record: Fact {
                home: survivor_handle.clone(),
                subject: survivor_handle,
                ..record
            },
            rehomed,
        })
    }
}
