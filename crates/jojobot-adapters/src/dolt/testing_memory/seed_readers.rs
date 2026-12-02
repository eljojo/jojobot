//! Row readers used only by migration fixtures. Production reads the claims State.

use super::*;

impl DoltMemory {
    /// **The one way a warning about a row is logged.** The first time this
    /// process meets `row` it runs `warn`; every later time it only counts. A
    /// path that logs such a warning another way brings the repeats back.
    pub(super) fn warn_once(&self, row: &str, warn: impl FnOnce()) {
        let mut warned = self.warned.lock().expect("the warned set is not poisoned");
        let met = warned.entry(row.to_string()).or_insert(0);
        if *met == 0 {
            warn();
        }
        *met += 1;
    }

    /// **Which thing a folded row's forward means: the one decision every path
    /// that reads a forwarding handle makes.** A forwarding row names the handle
    /// its survivor wore at the fold, and a rename moves no other row. A handle
    /// the rename freed may since have been taken by a new thing, so the text
    /// names two things and says nothing about which.
    ///
    /// **One badge ever wore the handle: that thing. None: [`Wearer::NeverWorn`].**
    /// Two: the order of two moments decides. The survivor left the handle when
    /// its first write under the handle it wears now was made; the row was folded
    /// at its newest write. A row folded before the survivor left meant the
    /// survivor, and a row folded after meant the thing that wears the handle.
    /// Only that case is answered: one thing that wears the handle, one that wore
    /// it and wears one other handle now, and the two moments told apart.
    /// **Anything else is [`Wearer::Undecidable`], with the reason**, and the
    /// caller leaves the pointer where it is and says so. No path forwards a row
    /// this function cannot place.
    ///
    /// The moments are read through [`entity_writes_of`], so a write filed under
    /// a handle a thing no longer wears is still that thing's, and are compared as
    /// parsed instants, never as text: a stamp's fractional digits vary in length.
    /// A write with no readable stamp leaves its side unknown, and the case
    /// undecidable.
    ///
    /// `folded_handle` is the handle the folded row is filed under and
    /// `folded_key` its key (its badge, else its handle).
    pub(super) async fn wearer_of_folded_handle(
        tx: &mut Transaction<'_, MySql>,
        folded_handle: &str,
        folded_key: &str,
        forwarded: &str,
    ) -> Result<Wearer, MemoryError> {
        let folded = Moment::Folded(folded_handle, folded_key);
        Self::wearer_of_handle_at(tx, forwarded, folded).await
    }

    /// **The moments of the writes a thing owns**, parsed, or `None` when any
    /// of them has no readable stamp: the newest and the oldest of a list that
    /// hides one are not known. `under` keeps only the writes filed under that
    /// handle. Empty is `None` too.
    pub(super) async fn write_moments(
        tx: &mut Transaction<'_, MySql>,
        handle: &str,
        key: &str,
        under: Option<&str>,
    ) -> Result<Option<Vec<jiff::Timestamp>>, MemoryError> {
        let rows = entity_writes_of(
            tx,
            &EntityId(handle.to_string()),
            &EntityId(key.to_string()),
            "written_at, entity",
        )
        .await?;
        let mut moments = Vec::new();
        for row in &rows {
            let filed: String = row.try_get("entity").map_err(store)?;
            if under.is_some_and(|under| filed != under) {
                continue;
            }
            let stamp: Option<String> = row.try_get("written_at").map_err(store)?;
            match stamp.and_then(|stamp| stamp.parse::<jiff::Timestamp>().ok()) {
                Some(at) => moments.push(at),
                None => return Ok(None),
            }
        }
        Ok((!moments.is_empty()).then_some(moments))
    }

    /// Every rename event, inside the transaction a caller is already in.
    ///
    /// **Newest event first, within a former handle.** A former handle may
    /// carry more than one event — reused after a rename vacated it, or
    /// renamed away and back — and [`jojobot_domain::memory::resolve_handle`]
    /// takes the first match in this list. Ordering by `ordinal DESC` here is
    /// what makes that the newest one, the same newest-write-wins rule every
    /// other repeated write in this store follows.
    pub(super) async fn former_handles_in(
        tx: &mut Transaction<'_, MySql>,
    ) -> Result<Vec<FormerHandle>, MemoryError> {
        let rows = sqlx::query(
            "SELECT former_handle, badge, changed_at FROM entity_former_handle \
             ORDER BY former_handle, ordinal DESC",
        )
        .fetch_all(&mut **tx)
        .await
        .map_err(store)?;
        let mut out = Vec::with_capacity(rows.len());
        for row in &rows {
            let former = EntityId(row.try_get::<String, _>("former_handle").map_err(store)?);
            let badge = row.try_get::<String, _>("badge").map_err(store)?;
            let changed_at: Date = row
                .try_get::<String, _>("changed_at")
                .map_err(store)?
                .parse()
                .map_err(|_| {
                    unreadable("a former handle's changed-on day cannot be read as a date")
                })?;
            out.push(FormerHandle {
                former,
                badge,
                changed_at,
            });
        }
        Ok(out)
    }

    /// **Whether a merge folded this key into another thing.** The events say
    /// so whether or not the rows were moved. **A key that was folded away holds
    /// nothing of its own because its survivor holds it**, so a key whose
    /// survivors lead back to it has nowhere to be held and is damage, never an
    /// empty thing: the walk to its survivor says so.
    pub(super) async fn is_folded_key(
        &self,
        tx: &mut Transaction<'_, MySql>,
        key: &EntityId,
    ) -> Result<bool, MemoryError> {
        let found: Option<i64> = sqlx::query_scalar(
            "SELECT merge_no FROM merge_event WHERE ordinal = 0 AND folded = ? LIMIT 1",
        )
        .bind(key.as_str())
        .fetch_optional(&mut **tx)
        .await
        .map_err(store)?;
        if found.is_some() {
            self.forward_key(tx, key).await?;
        }
        Ok(found.is_some())
    }

    /// **The merges that folded things into a survivor, read from the merge
    /// events, in the order they were made**: every thing folded into it, and
    /// everything folded into those earlier. Each step names the two keys and,
    /// for each claim the merge gave a new id, the id it had and the id it was
    /// given. A merge made before events were kept has no event and no step.
    pub(super) async fn merges_into(
        tx: &mut Transaction<'_, MySql>,
        survivor: &EntityId,
    ) -> Result<Vec<MergeStep>, MemoryError> {
        let mut walk = FoldedInto::new(survivor.as_str().to_string());
        let mut steps: Vec<(i64, String, String)> = Vec::new();
        while let Some(key) = walk.pending() {
            let rows = sqlx::query(
                "SELECT merge_no, folded FROM merge_event WHERE ordinal = 0 AND survivor = ?",
            )
            .bind(&key)
            .fetch_all(&mut **tx)
            .await
            .map_err(store)?;
            let mut folded: Vec<(i64, String)> = Vec::with_capacity(rows.len());
            for row in &rows {
                folded.push((
                    row.try_get("merge_no").map_err(store)?,
                    row.try_get("folded").map_err(store)?,
                ));
            }
            let reached = walk.reach(folded.iter().map(|(_, name)| name.clone()));
            for (merge_no, name) in folded {
                if reached.contains(&name) {
                    steps.push((merge_no, name, key.clone()));
                }
            }
        }
        if let Err(looped) = walk.finish() {
            return Err(Self::damage_of(tx, looped).await);
        }
        steps.sort();
        let mut out = Vec::with_capacity(steps.len());
        for (merge_no, folded, survivor) in steps {
            let rows = sqlx::query(
                "SELECT folded_id, survivor_id FROM merge_event
                 WHERE merge_no = ? AND ordinal > 0",
            )
            .bind(merge_no)
            .fetch_all(&mut **tx)
            .await
            .map_err(store)?;
            let mut claims = std::collections::HashMap::with_capacity(rows.len());
            for row in &rows {
                claims.insert(
                    row.try_get::<String, _>("folded_id").map_err(store)?,
                    row.try_get::<String, _>("survivor_id").map_err(store)?,
                );
            }
            out.push(MergeStep {
                merge_no,
                folded,
                survivor,
                claims,
            });
        }
        Ok(out)
    }

    #[cfg(any(test, feature = "testing"))]
    pub(super) async fn index(
        &self,
        tx: &mut Transaction<'_, MySql>,
    ) -> Result<Vec<Entity>, MemoryError> {
        self.index_listings
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let rows = sqlx::query(
            "SELECT id, kind, name, source, crm, parent, boot, merged_into, badge,
                    archived_reason, archived_at
             FROM entity ORDER BY id",
        )
        .fetch_all(&mut **tx)
        .await
        .map_err(store)?;
        let aliases =
            sqlx::query("SELECT entity, alias FROM entity_alias ORDER BY entity, ordinal")
                .fetch_all(&mut **tx)
                .await
                .map_err(store)?;
        let kinds = self.own_kinds().await?;
        let mut entities = Vec::with_capacity(rows.len());
        for row in &rows {
            let id = EntityId(row.try_get::<String, _>("id").map_err(store)?);
            // **Joined on the badge, falling back to the handle for a row this
            // build has not badged yet** — the same tolerant join every other
            // badge-keyed lookup here makes, so an entity still waiting on
            // `badge_the_unbadged` reads its aliases exactly as it always
            // did, and one already badged reads them by the key its rows
            // actually carry.
            let key = row
                .try_get::<Option<String>, _>("badge")
                .map_err(store)?
                .unwrap_or_else(|| id.0.clone());
            let mine = aliases
                .iter()
                .filter(|a| a.get::<String, _>("entity") == key)
                .map(|a| a.get::<String, _>("alias"))
                .collect();
            entities.push(entity_from(&kinds, row, mine)?);
        }
        // **A parent pointer is badge-keyed exactly as `home` is** (rule
        // 268), resolved here on the way out. It names a DIFFERENT row, not
        // this one's own key, and nothing here queries by it: `children`
        // reads every entity and filters in memory. Resolved against a
        // snapshot taken before the loop mutates, since a row cannot lend
        // itself out while it is being written.
        //
        // **A parent a merge left naming the folded thing is served as the
        // survivor, and the survivor answers to the names the folded thing
        // had**, as it does when the merge rewrote the pointer and moved the
        // names. The merge events say which things were folded into which.
        let merges: Vec<(String, String)> = sqlx::query(
            "SELECT folded, survivor FROM merge_event WHERE ordinal = 0 ORDER BY merge_no",
        )
        .fetch_all(&mut **tx)
        .await
        .map_err(store)?
        .iter()
        .map(|row| {
            Ok((
                row.try_get::<String, _>("folded").map_err(store)?,
                row.try_get::<String, _>("survivor").map_err(store)?,
            ))
        })
        .collect::<Result<_, MemoryError>>()?;
        // **A fold made before events were kept is found on its forwarding
        // row**, which names the handle the survivor wears: the same answer
        // [`Self::survivor_of`] gives a pointer, read here from the rows already
        // in hand. A thing an event names is left to the event.
        let mut merges = merges;
        for folded in &entities {
            let Some(into) = &folded.merged_into else {
                continue;
            };
            let key = folded
                .badge
                .clone()
                .unwrap_or_else(|| folded.id.as_str().to_string());
            if merges.iter().any(|(held, _)| *held == key) {
                continue;
            }
            // **The thing the handle meant is decided by the one function every
            // path asks**, so a handle a new thing took after the survivor
            // left it is not read as the new thing's.
            match Self::wearer_of_folded_handle(tx, folded.id.as_str(), &key, into.as_str()).await?
            {
                Wearer::Placed(survivor) if survivor != key => merges.push((key, survivor)),
                Wearer::Placed(_) | Wearer::NeverWorn => {}
                Wearer::Undecidable(why) => self.warn_once(folded.id.as_str(), || {
                    tracing::warn!(
                        handle = %folded.id,
                        "store: {} forwards to {into}: {why}; a pointer at it stays where it is",
                        folded.id
                    )
                }),
            }
        }
        // **Where a fold went is served as the handle the survivor wears now**
        // (rule 598). A forwarding row keeps the handle its survivor wore at the
        // fold, so a survivor renamed since is named by a handle that is no thing,
        // or by one a new thing took. The merges above say which thing the fold
        // meant, and the names are put on it the way a parent pointer's are below.
        // A fold the merges cannot place keeps the row as stored. It is placed
        // before the folded names are given to survivors, so a survivor answers to
        // the names of the things that were folded into it and of no others.
        let wearing = entities.clone();
        for entity in &mut entities {
            if entity.merged_into.is_none() {
                continue;
            }
            let key = entity
                .badge
                .clone()
                .unwrap_or_else(|| entity.id.as_str().to_string());
            if let Some((_, survivor)) = merges.iter().rev().find(|(folded, _)| *folded == key)
                && let Some(found) = jojobot_domain::memory::entity_wearing(survivor, &wearing)
            {
                entity.merged_into = Some(found.id.clone());
            }
        }
        jojobot_domain::memory::with_folded_names(&mut entities)?;
        let snapshot = entities.clone();
        for entity in &mut entities {
            if let Some(parent) = &entity.parent {
                let parent = follow_thing::<_, MergeLoop>(parent.clone(), |at| {
                    Ok(merges
                        .iter()
                        .rev()
                        .find(|(folded, _)| folded == at.as_str())
                        .map(|(_, survivor)| EntityId(survivor.clone())))
                });
                let parent = match parent {
                    Ok(parent) => parent,
                    Err(looped) => return Err(Self::damage_of(tx, looped).await),
                };
                entity.parent = Some(
                    jojobot_domain::memory::entity_wearing(parent.as_str(), &snapshot)
                        .map(|found| found.id.clone())
                        .unwrap_or(parent),
                );
            }
        }
        Ok(entities)
    }

    /// **Every write on this thing, each with the standing of the record that
    /// carried it.**
    ///
    /// The substrate under [`Self::held_by`], read whole because that is what a
    /// write about to change a record's standing has to be weighed against. The
    /// status is joined in rather than assumed: a write inside a record
    /// somebody took back still happened and no longer counts.
    ///
    /// **A merge that left the folded thing's writes where they were made reads
    /// as one that moved them**: they are placed among the survivor's as the
    /// merge would have placed them. A key that was folded away holds none.
    pub(super) async fn writes_on(
        &self,
        tx: &mut Transaction<'_, MySql>,
        entity: &EntityId,
    ) -> Result<Vec<KeyWrite>, MemoryError> {
        if self.is_folded_key(tx, entity).await? {
            return Ok(Vec::new());
        }
        let steps = Self::merges_into(tx, entity).await?;
        let mut held = std::collections::HashMap::new();
        held.insert(
            entity.as_str().to_string(),
            Self::writes_stored_at(tx, entity).await?,
        );
        for step in &steps {
            held.insert(
                step.folded.clone(),
                Self::writes_stored_at(tx, &EntityId(step.folded.clone())).await?,
            );
        }
        apply_merges(&mut held, &steps);
        Ok(held.remove(entity.as_str()).unwrap_or_default())
    }

    /// **One `field_write` row joined to its record, read as the write it is**, or
    /// nothing when the write does not reach its thing. The one reading shared by
    /// the read of a single thing and the batched read of a collection's members.
    pub(super) fn key_write_of(
        row: &sqlx::mysql::MySqlRow,
        label: &str,
    ) -> Result<Option<KeyWrite>, MemoryError> {
        let class = jojobot_domain::memory::WriteClass::from_token(
            &row.try_get::<String, _>("write_class").map_err(store)?,
        );
        if !jojobot_domain::memory::reaches_the_thing(class) {
            return Ok(None);
        }
        // **The app mark off the joined record**, read as the claim's own
        // column is: NULL is a record no app wrote, and a cell that is not
        // what was written is damage.
        let claim_mark: Option<jojobot_domain::app::AppStamp> = match row
            .try_get::<Option<String>, _>("app_stamp")
            .map_err(store)?
        {
            None => None,
            Some(cell) => Some(
                serde_json::from_str(&cell)
                    .map_err(|_| unreadable("its app mark cannot be read"))?,
            ),
        };
        // **Writer, run and receipt off the one claim write the key write
        // points at**, so the three cannot disagree.
        let by = jojobot_domain::memory::write_origin::written_by(
            write_origin::origin_of(row)?,
            claim_mark.as_ref(),
        );
        let value: Option<String> = row.try_get("value").map_err(store)?;
        Ok(Some(KeyWrite {
            // **A row of no value is a stored removal unless the row writer marked
            // it a live clear** (migration 0124), the one reading of a stored clear
            // that the claims import also takes (rule 498).
            removed: value.is_none() && !row.try_get::<bool, _>("live_clear").map_err(store)?,
            recorded_by: by.recorded_by,
            writer: by.writer,
            run: by.run,
            key: row.try_get("key").map_err(store)?,
            ordinal: row.try_get::<i64, _>("ordinal").map_err(store)? as u64,
            value,
            fact: FactId(row.try_get::<String, _>("fact_id").map_err(store)?),
            // Read as tolerantly as a record's own status is read, and for
            // the same reason: a token this build does not know must not
            // make a thing unreadable.
            status: FactStatus::from_token(&row.try_get::<String, _>("status").map_err(store)?),
            // **Who backs the claim this write came from**, off the row the
            // status already comes from: a folded value that dropped this
            // handed back the user's own word and an assistant's guess in
            // the same shape.
            provenance: Provenance::from_token(
                &row.try_get::<String, _>("provenance").map_err(store)?,
            ),
            standing: Standing::parse(
                row.try_get::<Option<String>, _>("standing")
                    .map_err(store)?
                    .as_deref()
                    .unwrap_or(""),
                Provenance::from_token(&row.try_get::<String, _>("provenance").map_err(store)?),
            ),
            // **The note off the same row the standing comes from.** A
            // folded value that dropped it hands back an estimate and the
            // sentence saying it is an estimate stays on a record nothing
            // points at.
            note: row.try_get::<Option<String>, _>("details").map_err(store)?,
            // **The moment the store took this write in**, or nothing for a
            // write from before the column existed. A stamp that does not
            // parse reads as no stamp, as it does everywhere else here.
            written_at: parse_stamp(
                row.try_get::<Option<String>, _>("written_at")
                    .map_err(store)?,
                label,
            ),
        }))
    }

    /// The writes stored under one key, as they are stored.
    pub(super) async fn writes_stored_at(
        tx: &mut Transaction<'_, MySql>,
        entity: &EntityId,
    ) -> Result<Vec<KeyWrite>, MemoryError> {
        let rows = sqlx::query(AssertSqlSafe(format!(
            "SELECT w.`key`, w.ordinal, w.value, w.fact_id, w.write_class, w.live_clear, w.written_at,
                     f.status, f.provenance, f.standing, f.details, f.app_stamp, {}
             FROM field_write w
             JOIN fact f ON f.entity = w.entity AND f.id = w.fact_id
             {}
             WHERE w.entity = ?",
            write_origin::ORIGIN_COLUMNS,
            write_origin::origin_joins(),
        )))
        .bind(entity.as_str())
        .fetch_all(&mut **tx)
        .await
        .map_err(store)?;
        let mut writes = Vec::with_capacity(rows.len());
        for row in &rows {
            if let Some(write) = Self::key_write_of(row, entity.as_str())? {
                writes.push(write);
            }
        }
        Ok(writes)
    }

    /// **A thing's fields, projected from every write on it.**
    ///
    /// The other read of this table: [`Self::fields_of`] asks what one record
    /// says, this asks what the thing holds — one value per key, the newest
    /// write of that key on this thing, wherever it landed. Which of them wins
    /// is decided by [`folded_fields`], the one fold both stores run.
    pub(super) async fn held_by(
        &self,
        tx: &mut Transaction<'_, MySql>,
        entity: &EntityId,
    ) -> Result<std::collections::BTreeMap<String, String>, MemoryError> {
        let writes = self.writes_on(tx, entity).await?;
        // Read inside the same transaction the writes are, because a key's fold
        // is part of what its writes come to and a roster read beside the write
        // is one that may already have moved.
        let declared = Self::types_in(tx).await?;
        let ages = jojobot_domain::memory::folded_ages(&writes, &declared);
        Self::with_heartbeat(tx, entity, &ages, folded_fields(&writes, &declared)).await
    }

    /// **A thing's fields with its heartbeat laid over `claimed_at`**, when the
    /// heartbeat is the newer write of the moment than the write that holds it
    /// (see [`jojobot_domain::session::with_the_renewal_laid_over`]). `ages` is
    /// when each key's holding write was taken in, so a claim or a release made
    /// after the renewal, on whatever thing it landed, is not read past. A thing
    /// that holds no `claimed_at` reads nothing from the home.
    pub(super) async fn with_heartbeat(
        tx: &mut Transaction<'_, MySql>,
        key: &EntityId,
        ages: &std::collections::BTreeMap<String, jiff::Timestamp>,
        fields: std::collections::BTreeMap<String, String>,
    ) -> Result<std::collections::BTreeMap<String, String>, MemoryError> {
        if !fields.contains_key(jojobot_domain::session::ROLE_CLAIMED_AT) {
            return Ok(fields);
        }
        let row = sqlx::query_as::<_, (String, String)>(
            "SELECT moment, written_at FROM role_lease_heartbeat WHERE role = ?",
        )
        .bind(key.as_str())
        .fetch_optional(&mut **tx)
        .await
        .map_err(store)?;
        let renewal = row.and_then(|(moment, kept_at)| {
            parse_stamp(Some(kept_at), key.as_str()).map(|kept_at| (moment, kept_at))
        });
        Ok(jojobot_domain::session::with_the_renewal_laid_over(
            fields,
            ages,
            renewal
                .as_ref()
                .map(|(moment, kept_at)| (moment.as_str(), *kept_at)),
        ))
    }

    /// The declared types, read inside the transaction that is about to write.
    ///
    /// **Inside it rather than beside it**, because a guard that read the
    /// declarations outside the write is a guard deciding against a roster that
    /// may already have moved.
    pub(super) async fn types_in(
        tx: &mut Transaction<'_, MySql>,
    ) -> Result<Vec<DeclaredType>, MemoryError> {
        let rows = sqlx::query(
            "SELECT type_name, key_name, holds, folds, origin, required, one_of, must FROM type_field
             ORDER BY type_name, ordinal",
        )
        .fetch_all(&mut **tx)
        .await
        .map_err(store)?;
        gather_types(&rows)
    }
}

/// A row jojobot cannot read as the record it must be. **Its own failure rather
/// than a guess**: a kind read as some default files an entity under a handle
/// nobody wrote.
pub(super) fn unreadable(what: &str) -> MemoryError {
    MemoryError::Store(format!("a stored record could not be read: {what}"))
}

#[cfg(test)]
/// Write one whole entity — the row and the aliases under it — replacing
/// whatever was there. One writer for the creation and the edit alike.
/// **A badge no entity wears**, drawn inside the caller's transaction — so the
/// answer to "is it free" covers the row this call is about to write.
///
/// TEMPORARY(9.3.6): the mail and session migration cases still seed rows; owned by q-936-mail-as-events and q-936-sessions-as-events.
pub(super) async fn mint_badge(
    tx: &mut Transaction<'_, MySql>,
    draw: &Draw,
) -> Result<String, MemoryError> {
    ids::draw_free(tx, draw, "SELECT 1 FROM entity WHERE badge = ?", None)
        .await
        .map_err(store)?
        .ok_or_else(|| MemoryError::Store("no free entity badge could be drawn".into()))
}

/// **Keep that this entity was written, when, and what it looked like
/// afterwards** — the signal [`DoltMemory::write_summary`] reads, and the version
/// a history read returns, mirroring [`DoltMemory::append_fact_write`]'s role for
/// facts.
///
/// **The row is read back from the table inside the transaction**, so the
/// version is what the write left and every call site keeps it the same way.
/// Each caller therefore writes the entity row, and its aliases, first. A row
/// that is not there leaves the snapshot columns NULL, which reads as "not
/// recorded", as every row written before the snapshot does.
/// **Which `entity_write` rows belong to this thing**, decided in one place for
/// the history, the version count and the age of its fields.
///
/// `entity_write` is filed under the handle the row was written under, so a thing
/// renamed since holds rows under every handle it wore, and a handle freed by a
/// rename and taken by a new thing holds rows of both. **A row that names a badge
/// belongs to that badge only.** A row from before the snapshot names none, so
/// the handle it was filed under decides: it belongs to a thing that wore that
/// handle and has since left it, as the former-handle table records by badge, and
/// not to a thing that wears the handle now when another thing left it. Only a
/// handle nobody left is read as belonging to its wearer.
///
/// `columns` is a list the caller writes, never input.
pub(super) async fn entity_writes_of(
    tx: &mut Transaction<'_, MySql>,
    handle: &EntityId,
    key: &EntityId,
    columns: &str,
) -> Result<Vec<sqlx::mysql::MySqlRow>, MemoryError> {
    sqlx::query(AssertSqlSafe(format!(
        "SELECT {columns} FROM entity_write \
         WHERE (entity = ? OR entity = ? OR entity IN \
                (SELECT former_handle FROM entity_former_handle WHERE badge = ?)) \
           AND (badge = ? \
                OR (badge IS NULL \
                    AND (entity IN \
                           (SELECT former_handle FROM entity_former_handle WHERE badge = ?) \
                         OR NOT EXISTS \
                           (SELECT 1 FROM entity_former_handle left_it \
                            WHERE left_it.former_handle = entity_write.entity \
                              AND left_it.badge <> ?))))"
    )))
    .bind(handle.as_str())
    .bind(key.as_str())
    .bind(key.as_str())
    .bind(key.as_str())
    .bind(key.as_str())
    .bind(key.as_str())
    .fetch_all(&mut **tx)
    .await
    .map_err(store)
}

#[cfg(any(test, feature = "testing"))]
/// Versions made by one merge share the merge envelope's moment.
pub(super) async fn append_entity_version_at(
    tx: &mut Transaction<'_, MySql>,
    entity: &EntityId,
    parent_served: Option<&EntityId>,
    at: String,
    session: Option<&str>,
) -> Result<(), MemoryError> {
    let ordinal = ordinal::next(tx, "entity_write", &[("entity", entity.as_str())])
        .await
        .map_err(store)?;
    type Row = (
        String,
        String,
        String,
        Option<String>,
        Option<String>,
        String,
        Option<String>,
        Option<String>,
        Option<String>,
        String,
        Option<String>,
    );
    let held: Option<Row> = sqlx::query_as(
        "SELECT kind, name, source, crm, parent, boot, archived_reason, archived_at, \
         merged_into, prose, badge FROM entity WHERE id = ?",
    )
    .bind(entity.as_str())
    .fetch_optional(&mut **tx)
    .await
    .map_err(store)?;
    let aliases: Option<String> = match held.as_ref().and_then(|row| row.10.as_ref()) {
        None => None,
        Some(badge) => {
            let aliases: Vec<String> = sqlx::query_scalar(
                "SELECT alias FROM entity_alias WHERE entity = ? ORDER BY ordinal",
            )
            .bind(badge)
            .fetch_all(&mut **tx)
            .await
            .map_err(store)?;
            Some(serde_json::to_string(&aliases).expect("a list of text is JSON"))
        }
    };
    let Some((
        kind,
        name,
        source,
        crm,
        mut parent,
        boot,
        archived_reason,
        archived_at,
        merged_into,
        prose,
        badge,
    )) = held
    else {
        sqlx::query("INSERT INTO entity_write (entity, ordinal, written_at) VALUES (?, ?, ?)")
            .bind(entity.as_str())
            .bind(ordinal)
            .bind(at)
            .execute(&mut **tx)
            .await
            .map_err(store)?;
        return Ok(());
    };
    if let Some(served) = parent_served {
        parent = Some(served.to_string());
    }
    sqlx::query(
        "INSERT INTO entity_write (entity, ordinal, written_at, kind, name, source, crm, parent, \
         boot, archived_reason, archived_at, merged_into, aliases, prose, badge, session) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(entity.as_str())
    .bind(ordinal)
    .bind(at)
    .bind(kind)
    .bind(name)
    .bind(source)
    .bind(crm)
    .bind(parent)
    .bind(boot)
    .bind(archived_reason)
    .bind(archived_at)
    .bind(merged_into)
    .bind(aliases)
    .bind(prose)
    .bind(badge)
    .bind(session)
    .execute(&mut **tx)
    .await
    .map_err(store)?;
    Ok(())
}
