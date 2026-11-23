//! **The rows of an admitted rename**, written from the claims State: the
//! row's id, kind and parent, the forwarding rows that meant the thing, the former
//! handle and the version row. Admission is not here.

use super::*;

impl DoltMemory {
    /// **Write the rows a rename of `from` to `to` changes**, in `tx`.
    /// `stored_parent` is the parent's permanent key, or `None` for a thing with
    /// none.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn write_rename_rows(
        &self,
        tx: &mut Transaction<'_, MySql>,
        from: &EntityId,
        to: &EntityId,
        badge: &str,
        stored_parent: Option<&EntityId>,
        date: Date,
        at: jiff::Timestamp,
        session: Option<&str>,
    ) -> Result<(), MemoryError> {
        // **Which forwarding rows meant this thing is decided before its handle
        // moves**, while it still wears the handle the rows name and the thing that
        // wore it before has not yet been told apart from it by a rename. A row
        // that meant a thing that wore the handle before, or that cannot be told,
        // is left naming it.
        let mut carried: Vec<String> = Vec::new();
        if from != to {
            let forwards_here: Vec<(String, Option<String>)> =
                sqlx::query_as("SELECT id, badge FROM entity WHERE merged_into = ?")
                    .bind(from.as_str())
                    .fetch_all(&mut **tx)
                    .await
                    .map_err(store)?;
            for (row, row_badge) in forwards_here {
                let key = row_badge.unwrap_or_else(|| row.clone());
                match Self::wearer_of_folded_handle(tx, &row, &key, from.as_str()).await? {
                    Wearer::Placed(wearer) if wearer == badge => carried.push(row),
                    Wearer::Placed(_) | Wearer::NeverWorn => {}
                    Wearer::Undecidable(why) => self.warn_once(&row, || {
                        tracing::warn!(
                            "store: {row} forwards to {from}: {why}; the rename leaves it \
                             naming that handle"
                        )
                    }),
                }
            }
        }
        // **A straight primary-key rewrite, never delete-then-insert.**
        // Every other column — the badge above all — rides along untouched:
        // nothing here asks "what was this row's badge" the way
        // `project_entity_row`'s REPLACE would if handed a row that already
        // carries the new id, which is exactly the shape that would mint a
        // fresh one and sever it from everything the old one wore.
        sqlx::query("UPDATE entity SET id = ?, kind = ?, parent = ? WHERE id = ?")
            .bind(to.as_str())
            .bind(to.kind_token())
            .bind(stored_parent.map(EntityId::as_str))
            .bind(from.as_str())
            .execute(&mut **tx)
            .await
            .map_err(store)?;
        // **A forwarding row names the survivor by the handle it wears now.** A
        // fold stores the handle as it stood, and this rename moves it, so every
        // row that forwards here and meant this thing is brought along in the same
        // transaction.
        for row in &carried {
            sqlx::query("UPDATE entity SET merged_into = ? WHERE id = ?")
                .bind(to.as_str())
                .bind(row)
                .execute(&mut **tx)
                .await
                .map_err(store)?;
        }
        // **Nothing else needs to move.** A parent pointer is a badge now;
        // the badge this row wears never changes across a rename, so a
        // child naming it as `parent` needs no sweep — the former,
        // handle-rewriting version of this statement touched every other
        // entity's `parent` column for exactly the reason this no longer
        // does.
        //
        // **This former handle may already carry an event** — nothing
        // reserves a handle a rename vacates, so it may have been claimed by
        // something else and renamed away in turn, and a rename may return
        // a handle to one it already left — so the ordinal is this former
        // handle's own next one, the same [`Self::append_writes`] pattern,
        // never an assumption that this is its first.
        //
        // **A same-handle reparent is not a former handle of itself** — the
        // handle never moved, so there is nothing here for a later resolve
        // to walk back through.
        if from != to {
            let ordinal = ordinal::next(
                tx,
                "entity_former_handle",
                &[("former_handle", from.as_str())],
            )
            .await
            .map_err(store)?;
            sqlx::query(
                "INSERT INTO entity_former_handle (former_handle, badge, changed_at, ordinal) \
                 VALUES (?, ?, ?, ?)",
            )
            .bind(from.as_str())
            .bind(badge)
            .bind(date.to_string())
            .bind(ordinal)
            .execute(&mut **tx)
            .await
            .map_err(store)?;
        }
        append_entity_version(tx, to, None, at, session).await?;
        Ok(())
    }
}

impl DoltMemory {
    /// **A rename decided over the claims State the writer holds.** `prepare_rename`
    /// admits it as events, the rows the events stand for are written in the same
    /// transaction, and the events join the transaction's batch. The entity
    /// returned is the State's own read of the thing, after the commit applied the
    /// events.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn rename_on_the_log(
        &self,
        seam: &std::sync::Arc<crate::ledger_seam::Seam>,
        from: &EntityId,
        to: &EntityId,
        parent: Option<EntityId>,
        date: Date,
        resemblance: jojobot_domain::memory::Override<'_>,
        session: Option<&str>,
    ) -> Result<Guarded<Entity>, MemoryError> {
        use jojobot_domain::log::claims::{ClaimEvent, Declined, RenameRequest, prepare_rename};
        let mut tx = self.pool.begin().await.map_err(store)?;
        seam.settle()
            .await
            .map_err(|e| MemoryError::Store(e.to_string()))?;
        seam.settle_claims()
            .await
            .map_err(|e| MemoryError::Store(e.to_string()))?;
        let request = RenameRequest {
            inputs: jojobot_domain::log::claims::RenameInputs::current(),
            from: from.clone(),
            to: to.clone(),
            parent,
            day: date,
            token: resemblance.token.map(str::to_string),
            reason: resemblance.reason.map(str::to_string),
        };
        let decided = seam.read_claims(|state| {
            prepare_rename(state, &state.declared_types(), &request).map(|events| {
                let source = events.iter().find_map(|event| match event {
                    ClaimEvent::ObjectRevised { object, .. } => {
                        Some((object.clone(), state.handle(object)?))
                    }
                    _ => None,
                });
                (events, source)
            })
        });
        let (payloads, source) = match decided {
            Ok(decided) => decided,
            Err(Declined::Blocked {
                attempted,
                candidates,
            }) => {
                return Ok(Guarded::Blocked {
                    attempted,
                    candidates,
                });
            }
            Err(Declined::Refused(error)) => return Err(error),
        };
        let (object, from) = source.ok_or_else(|| {
            MemoryError::Store("a rename was admitted for a handle nothing holds".into())
        })?;
        let stored_parent = payloads.iter().find_map(|payload| match payload {
            ClaimEvent::ObjectRevised { body, .. } => body
                .parent
                .as_ref()
                .map(|parent| EntityId(parent.0.clone())),
            _ => None,
        });
        let at = self.clock.now();
        self.write_rename_rows(
            &mut tx,
            &from,
            to,
            &object.0,
            stored_parent.as_ref(),
            date,
            at,
            session,
        )
        .await?;
        let events: Vec<_> = payloads
            .into_iter()
            .map(|payload| jojobot_domain::log::Event {
                event_kind: String::new(),
                meaning_version: 1,
                actor: None,
                run: session.map(|run| jojobot_domain::log::RunId(run.to_string())),
                session_card: None,
                request: None,
                part: None,
                occurred_at: Some(at),
                written_at: Some(at),
                imported_source_time: None,
                payload,
            })
            .collect();
        crate::writer::sql::emit(events).map_err(store)?;
        // **The reason a rename was let through is kept in the same transaction**: the
        // claim is made from the thing as it stands and the reasons it holds, and a claim
        // the store refuses refuses the whole rename.
        if let Some(reason) = resemblance.kept_reason() {
            let (name, held) = seam.read_claims(|state| {
                let declared = state.declared_types();
                (
                    state.entity(to).map(|entity| entity.name),
                    state
                        .fields_served(&object, &declared)
                        .get(jojobot_domain::memory::guard::TOLD_APART_BY)
                        .cloned(),
                )
            });
            let name = name.ok_or_else(|| {
                MemoryError::Store("the renamed thing is not in the State".into())
            })?;
            let claim = jojobot_domain::memory::rename_reason::claim(
                to,
                &name,
                held.as_deref(),
                reason,
                date,
                session,
            );
            if let Guarded::Blocked { .. } = self.capture_in_state(&mut tx, seam, claim).await? {
                return Err(MemoryError::InvalidFact(
                    "the claim that keeps the reason was blocked".into(),
                ));
            }
        }
        crate::dolt::requests::commit(tx, &self.clock, || {
            serde_json::json!({ "handle": to.to_string() }).to_string()
        })
        .await
        .map_err(store)?;
        Self::entity_after(seam, to).map(Guarded::Written)
    }
}
