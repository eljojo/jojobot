//! **Archive and restore, decided over the claims State the writer holds.** The
//! domain decides ([`jojobot_domain::log::claims::entity_write`]); what it admits
//! joins the transaction's batch, and the entity row is written from the object
//! the event carries, so the row is a projection of the event and nothing here
//! chooses a value.
//!
//! **A write that reaches this store with no writer job is refused**, because
//! the decision has no State to read.

use std::sync::Arc;

use jiff::Timestamp;
use jojobot_domain::log::ObjectId;
use jojobot_domain::log::claims::entity_write::{
    ArchiveRequest, EntityRefusal, ProseRequest, entity_named, is_supplied_handle,
    prepare_add_entity, prepare_archive, prepare_overlay_edit, prepare_restore, prepare_set_prose,
    prepare_update_entity,
};
use jojobot_domain::log::claims::import::live;
use jojobot_domain::log::claims::job::current_actor;
use jojobot_domain::log::claims::{ClaimEvent, ObjectBody};

use super::*;
use crate::ledger_seam::Seam;

impl DoltMemory {
    /// The seam of the writer this call runs in, caught up to the log.
    pub(super) async fn entity_seam(&self) -> Result<Arc<Seam>, MemoryError> {
        let seam = crate::writer::Writer::current()
            .and_then(|writer| writer.seam())
            .ok_or_else(|| {
                MemoryError::Store("the event log is not open on this writer".to_string())
            })?;
        seam.settle()
            .await
            .map_err(|why| MemoryError::Store(why.to_string()))?;
        seam.settle_claims()
            .await
            .map_err(|why| MemoryError::Store(why.to_string()))?;
        Ok(seam)
    }

    /// **Write the rows of the revisions a decision admitted and add the events to
    /// the batch.** A revision of an object rewrites its entity row from the body
    /// it carries.
    async fn write_entity_events(
        &self,
        tx: &mut Transaction<'_, MySql>,
        seam: &Arc<Seam>,
        events: Vec<ClaimEvent>,
        at: Timestamp,
        session: Option<&str>,
    ) -> Result<(), MemoryError> {
        // A thing made in this batch is not in the State yet: its handle is the one
        // the batch binds to it.
        let bound: std::collections::BTreeMap<&ObjectId, &str> = events
            .iter()
            .filter_map(|event| match event {
                ClaimEvent::AddressBound { object, address } => Some((object, address.as_str())),
                _ => None,
            })
            .collect();
        for event in &events {
            if let ClaimEvent::ObjectRevised { object, body }
            | ClaimEvent::ObjectCreated { object, body } = event
            {
                // A record the build supplies is in the log alone: no row is filed
                // at its handle, because a row there would be the operator's own.
                if object
                    .0
                    .starts_with(jojobot_domain::log::claims::import::SUPPLY_PREFIX)
                {
                    continue;
                }
                let handle = seam.read_claims(|state| state.handle(object)).or_else(|| {
                    bound
                        .get(object)
                        .map(|address| EntityId((*address).to_string()))
                });
                let entity = row_of(handle, body).ok_or_else(|| {
                    MemoryError::Store("an admitted object wears no handle".to_string())
                })?;
                // **The page is the object's, so the row takes it before the version
                // is kept**, which reads the row back.
                sqlx::query("UPDATE entity SET prose = ? WHERE id = ?")
                    .bind(body.metadata.get("prose").map_or("", String::as_str))
                    .bind(entity.id.as_str())
                    .execute(&mut **tx)
                    .await
                    .map_err(store)?;
                project_entity_row(tx, &self.draw, &entity, &self.clock, session).await?;
            }
        }
        let events = events
            .into_iter()
            .map(|payload| live(payload, at, session.map(str::to_string)))
            .collect();
        crate::writer::sql::emit(events).map_err(store)
    }

    /// **The job a call that carries none is decided under**: the actor named, no
    /// bot read for a run, no claim weighed and no boot measured, as the store's
    /// writes without a job always were.
    pub(super) fn jobless_job(
        actor: &jojobot_domain::actor::Actor,
    ) -> jojobot_domain::log::claims::job::CaptureJob {
        jojobot_domain::log::claims::job::CaptureJob::new(
            actor,
            None,
            Arc::new(|_, _| {
                Some(jojobot_domain::log::claims::ClaimSize {
                    size: 0,
                    room: usize::MAX,
                    row: None,
                })
            }),
            None,
        )
    }

    /// **The job of a claim written with no job**: the bot the claim names as its
    /// writer is the actor, else the engine is, and the bot a run belongs to is
    /// read off the session table, so authorship (a thought is another bot's or the
    /// thing's own) is decided as the rows always decided it.
    pub(super) fn jobless_for(
        &self,
        fact: &NewFact,
    ) -> jojobot_domain::log::claims::job::CaptureJob {
        let app = fact
            .app_stamp
            .as_ref()
            .and_then(|stamp| jojobot_domain::app::AppId::parse(&stamp.app).ok());
        let actor = match (&fact.written_by_bot, app) {
            (_, Some(app)) => jojobot_domain::actor::Actor::App(app),
            (Some(bot), None) => jojobot_domain::actor::Actor::Bot(bot.clone()),
            (None, None) => {
                jojobot_domain::actor::Actor::System(crate::claims_capture::BOTLESS_ACTOR.into())
            }
        };
        let mut job = Self::jobless_job(&actor);
        let pool = self.pool.clone();
        job.run_bots = Arc::new(move |runs| {
            let pool = pool.clone();
            Box::pin(async move {
                let mut bots = std::collections::BTreeMap::new();
                for run in runs {
                    // **A lookup that fails refuses the write**: a run whose bot was
                    // never read is not a run with no bot, and the claim could be
                    // judged the thing's own (rule 130).
                    let bot: Option<String> =
                        sqlx::query_scalar("SELECT bot FROM session WHERE sid = ? LIMIT 1")
                            .bind(&run.0)
                            .fetch_optional(&pool)
                            .await
                            .map_err(|error| {
                                MemoryError::Store(format!(
                                    "the bot of the run {} could not be read: {error}",
                                    run.0
                                ))
                            })?;
                    if let Some(bot) = bot {
                        bots.insert(run, EntityId(bot));
                    }
                }
                Ok(bots)
            })
        });
        job
    }

    /// **A claim decided over the State inside a transaction its caller owns**, the
    /// engine's own record beside a write. The caller runs it inside
    /// [`crate::writer::sql::preparing`], so the claim is decided over the events
    /// the transaction has already staged, and commits only when this answers
    /// `Written`.
    pub(super) async fn capture_in_state(
        &self,
        tx: &mut Transaction<'_, MySql>,
        seam: &Arc<Seam>,
        fact: NewFact,
    ) -> Result<Guarded<Fact>, MemoryError> {
        use jojobot_domain::log::claims::Declined;
        let job = self.jobless_for(&fact);
        let admitted =
            match crate::claims_capture::admit_fact(seam, &fact, &job, self.clock.now()).await? {
                Ok(admitted) => admitted,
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
        self.write_admitted(tx, seam, &admitted.events, &admitted.places)
            .await?;
        seam.read_claims(|state| state.fact(&admitted.record))
            .map(Guarded::Written)
            .ok_or_else(|| MemoryError::Store("an admitted claim is not held".to_string()))
    }

    /// **Create a thing and decide its first claim, and the engine's own records
    /// beside it, over the State** (rule 498: the one place that does).
    ///
    /// The first claim is decided under `job`, after the creation it follows,
    /// over a State that already holds the new thing; the records beside it are
    /// the engine's and are decided under the engine's own. Every row the events
    /// stand for is written in the caller's transaction. A block answers the
    /// refused name and the candidates, and the caller commits nothing.
    pub(super) async fn create_with_first_claim_in(
        &self,
        tx: &mut Transaction<'_, MySql>,
        seam: &Arc<Seam>,
        new: NewEntity,
        first: &NewFact,
        also: &[NewFact],
        job: &jojobot_domain::log::claims::job::CaptureJob,
    ) -> Result<
        Result<(Entity, Fact), (EntityId, Vec<jojobot_domain::memory::guard::EntityMatch>)>,
        MemoryError,
    > {
        use jojobot_domain::log::claims::Declined;
        let engine = Self::jobless_job(&jojobot_domain::actor::Actor::System("first_claim".into()));
        crate::writer::sql::preparing(seam.read_claims(Clone::clone), async {
            let entity = match self.create_decided_in(tx, seam, new).await? {
                Guarded::Written(entity) => entity,
                Guarded::Blocked {
                    attempted,
                    candidates,
                } => return Ok(Err((attempted, candidates))),
            };
            let mut landed = None;
            for (at, record) in std::iter::once(first).chain(also).enumerate() {
                let under = if at == 0 { job } else { &engine };
                let admitted =
                    match crate::claims_capture::admit_fact(seam, record, under, self.clock.now())
                        .await?
                    {
                        Ok(admitted) => admitted,
                        Err(Declined::Blocked {
                            attempted,
                            candidates,
                        }) => return Ok(Err((attempted, candidates))),
                        Err(Declined::Refused(error)) => return Err(error),
                    };
                self.write_admitted(tx, seam, &admitted.events, &admitted.places)
                    .await?;
                Box::pin(self.note_role_claims(tx, seam, &admitted.events)).await?;
                if at == 0 {
                    landed = crate::writer::sql::prepared().and_then(|held| {
                        held.lock()
                            .expect("the prepared state is not poisoned")
                            .fact(&admitted.record)
                    });
                }
            }
            let fact = landed.ok_or_else(|| {
                MemoryError::Store("an admitted first claim is not held".to_string())
            })?;
            Ok(Ok((entity, fact)))
        })
        .await
    }

    /// **The thing as the State lists it after the commit applied the batch**, with
    /// the names of what was folded into it, which only a listing names.
    pub(super) fn entity_after(seam: &Arc<Seam>, handle: &EntityId) -> Result<Entity, MemoryError> {
        seam.read_claims(|state| state.listing().into_iter().find(|row| &row.id == handle))
            .ok_or_else(|| {
                MemoryError::Store("the write committed and its thing is not held".to_string())
            })
    }

    /// **An edit of an entity's own labels, in a transaction its caller owns.** The
    /// caller commits it only when this answers `Written`. The decision is the
    /// domain's, over the State the writer holds; a label that resembles another
    /// answers `Blocked`, and the rows and the batch are left alone.
    pub(super) async fn edit_in(
        &self,
        tx: &mut Transaction<'_, MySql>,
        seam: &Arc<Seam>,
        handle: &EntityId,
        patch: &EntityPatch,
    ) -> Result<Guarded<Entity>, MemoryError> {
        let at = self.clock.now();
        let (events, entity) = match seam.read_claims(|state| {
            prepare_update_entity(state, handle.as_str(), patch, &current_actor())
        }) {
            Ok(decided) => decided,
            Err(EntityRefusal::Blocked {
                attempted,
                candidates,
            }) => {
                return Ok(Guarded::Blocked {
                    attempted: EntityId(attempted),
                    candidates,
                });
            }
            Err(refused) => return Err(refused.error()),
        };
        self.write_entity_events(tx, seam, events, at, patch.session.as_deref())
            .await?;
        Ok(Guarded::Written(entity))
    }

    /// **The thing an edit that changes nothing names**, as the State holds it.
    pub(super) fn entity_unchanged(
        seam: &Arc<Seam>,
        handle: &EntityId,
    ) -> Result<Entity, MemoryError> {
        seam.read_claims(|state| entity_named(state, handle.as_str()))
            .map_err(EntityRefusal::error)
    }

    /// **An edit of a record the build supplies**, which is the operator's name and
    /// aliases stored as one claim's settings on the record (rule 508). `None` when
    /// the handle is no supplied record, so the caller edits it as a stored thing.
    /// `claim` is the claim the caller writes with the edit, which carries the
    /// settings; without one the edit writes a claim of its own.
    pub(super) async fn update_supplied(
        &self,
        handle: &EntityId,
        patch: &EntityPatch,
        claim: Option<NewFact>,
    ) -> Result<Option<Guarded<(Entity, Option<Fact>)>>, MemoryError> {
        // Beginning a transaction opens the writer's seam, which the decision reads.
        // It is let go before the claim's own transaction begins, so a pool of one
        // connection is never asked for two.
        drop(self.pool.begin().await.map_err(store)?);
        let seam = self.entity_seam().await?;
        // An edit that names no label of a supplied record is its claim alone, and
        // the record is answered as the State lists it.
        if !patch.edits_a_label()
            && let Some(claim) = claim.clone()
            && seam.read_claims(|state| is_supplied_handle(state, handle.as_str()))
        {
            let entity = Self::entity_unchanged(&seam, handle)?;
            return Ok(Some(match self.capture_companion(claim).await? {
                Guarded::Written(fact) => Guarded::Written((entity, Some(fact))),
                Guarded::Blocked {
                    attempted,
                    candidates,
                } => Guarded::Blocked {
                    attempted,
                    candidates,
                },
            }));
        }
        let edit =
            match seam.read_claims(|state| prepare_overlay_edit(state, handle.as_str(), patch)) {
                Ok(None) => return Ok(None),
                Ok(Some(edit)) => edit,
                Err(EntityRefusal::Blocked {
                    attempted,
                    candidates,
                }) => {
                    return Ok(Some(Guarded::Blocked {
                        attempted: EntityId(attempted),
                        candidates,
                    }));
                }
                Err(refused) => return Err(refused.error()),
            };
        let carried = claim.is_some();
        let mut claim = claim.unwrap_or_else(|| {
            let mut fact = NewFact::about(
                handle.clone(),
                format!("Set the {} of this record.", edit.what),
                self.clock.today_in(&jiff::tz::TimeZone::UTC),
            );
            fact.session = patch.session.clone();
            fact
        });
        claim.sets.extend(edit.fields.keys().cloned());
        claim.fields.extend(edit.fields);
        Ok(Some(match self.capture_companion(claim).await? {
            Guarded::Written(fact) => Guarded::Written((edit.after, carried.then_some(fact))),
            Guarded::Blocked {
                attempted,
                candidates,
            } => Guarded::Blocked {
                attempted,
                candidates,
            },
        }))
    }

    pub(super) async fn update_on_the_log(
        &self,
        handle: &EntityId,
        patch: EntityPatch,
    ) -> Result<Guarded<Entity>, MemoryError> {
        validate_write_subject_in(&self.own_kinds().await?, handle)?;
        let mut tx = self.pool.begin().await.map_err(store)?;
        let seam = self.entity_seam().await?;
        let edited = self.edit_in(&mut tx, &seam, handle, &patch).await?;
        if let Guarded::Written(entity) = &edited {
            super::super::requests::commit(tx, &self.clock, || {
                serde_json::json!({ "handle": entity.id.to_string() }).to_string()
            })
            .await
            .map_err(store)?;
        }
        Ok(edited)
    }

    /// **A creation, in a transaction its caller owns.** The caller commits it only
    /// when this answers `Written`. The identity is drawn free in this transaction,
    /// the domain decides, and the row is written from the object it admitted.
    pub(super) async fn create_decided_in(
        &self,
        tx: &mut Transaction<'_, MySql>,
        seam: &Arc<Seam>,
        new: NewEntity,
    ) -> Result<Guarded<Entity>, MemoryError> {
        let key = ObjectId(mint_badge(tx, &self.draw).await?);
        let at = self.clock.now();
        let (events, entity) = match seam.read_claims(|state| prepare_add_entity(state, &new, &key))
        {
            Ok(decided) => decided,
            Err(EntityRefusal::Blocked {
                attempted,
                candidates,
            }) => {
                return Ok(Guarded::Blocked {
                    attempted: EntityId(attempted),
                    candidates,
                });
            }
            Err(refused) => return Err(refused.error()),
        };
        self.write_entity_events(tx, seam, events, at, new.session.as_deref())
            .await?;
        Ok(Guarded::Written(entity))
    }

    pub(super) async fn archive_on_the_log(
        &self,
        id: &EntityId,
        reason: &str,
        session: Option<&str>,
    ) -> Result<Entity, MemoryError> {
        validate_write_subject_in(&self.own_kinds().await?, id)?;
        let mut tx = self.pool.begin().await.map_err(store)?;
        let seam = self.entity_seam().await?;
        let at = self.clock.now();
        let request = ArchiveRequest {
            handle: id.to_string(),
            reason: reason.to_string(),
            actor: current_actor(),
        };
        let (handle, events) = seam
            .read_claims(|state| {
                prepare_archive(state, &request, at)
                    .map(|events| (handle_of_revision(state, &events), events))
            })
            .map_err(EntityRefusal::error)?;
        let handle = handle.ok_or_else(|| MemoryError::Store("no handle".to_string()))?;
        self.write_entity_events(&mut tx, &seam, events, at, session)
            .await?;
        super::super::requests::commit(tx, &self.clock, || {
            serde_json::json!({ "handle": handle.to_string() }).to_string()
        })
        .await
        .map_err(store)?;
        Self::entity_after(&seam, &handle)
    }

    pub(super) async fn set_prose_on_the_log(
        &self,
        id: &EntityId,
        prose: &str,
        session: Option<&str>,
    ) -> Result<String, MemoryError> {
        validate_write_subject_in(&self.own_kinds().await?, id)?;
        let mut tx = self.pool.begin().await.map_err(store)?;
        let seam = self.entity_seam().await?;
        let at = self.clock.now();
        let request = ProseRequest {
            handle: id.to_string(),
            prose: prose.to_string(),
            actor: current_actor(),
        };
        let (handle, (events, stored)) = seam
            .read_claims(|state| {
                prepare_set_prose(state, &request)
                    .map(|decided| (handle_of_revision(state, &decided.0), decided))
            })
            .map_err(EntityRefusal::error)?;
        let handle = handle.ok_or_else(|| MemoryError::Store("no handle".to_string()))?;
        self.write_entity_events(&mut tx, &seam, events, at, session)
            .await?;
        super::super::requests::commit(tx, &self.clock, || {
            serde_json::json!({ "handle": handle.to_string() }).to_string()
        })
        .await
        .map_err(store)?;
        Ok(stored)
    }

    /// **A restore, and with `history` the claim that records it, in one transaction.**
    /// The restore is decided over the State and written; the claim is made from what
    /// it cleared and written after it; the commit holds both or neither.
    pub(super) async fn restore_on_the_log(
        &self,
        id: &EntityId,
        history: Option<&jojobot_domain::memory::restore_history::RestoreHistory>,
        session: Option<&str>,
    ) -> Result<(Entity, Archived, Option<jojobot_domain::memory::Fact>), MemoryError> {
        let kinds = self.own_kinds().await?;
        validate_write_subject_in(&kinds, id)?;
        let mut tx = self.pool.begin().await.map_err(store)?;
        let seam = self.entity_seam().await?;
        let at = self.clock.now();
        let ((events, was), handle) = seam
            .read_claims(|state| {
                prepare_restore(state, id.as_str(), &current_actor()).map(|decided| {
                    let handle = handle_of_revision(state, &decided.0);
                    (decided, handle)
                })
            })
            .map_err(EntityRefusal::error)?;
        let handle = handle.ok_or_else(|| MemoryError::Store("no handle".to_string()))?;
        let claim = history.map(|history| history.claim(&handle, &was, session));
        if let Some(claim) = &claim {
            jojobot_domain::memory::validate_new_fact_in(&kinds, claim)?;
        }
        self.write_entity_events(&mut tx, &seam, events, at, session)
            .await?;
        let fact = match claim {
            None => None,
            Some(claim) => match self.capture_in_state(&mut tx, &seam, claim).await? {
                jojobot_domain::memory::Guarded::Written(fact) => Some(fact),
                jojobot_domain::memory::Guarded::Blocked { attempted, .. } => {
                    return Err(MemoryError::InvalidFact(format!(
                        "the claim that records the restore of {attempted} was blocked"
                    )));
                }
            },
        };
        // **What the restore cleared is part of what it returned**, because the
        // row no longer says it and the claim that records the restore needs it.
        super::super::requests::commit(tx, &self.clock, || {
            let mut body = serde_json::json!({
                "handle": handle.to_string(),
                "archived_at": was.at.to_string(),
                "archived_reason": was.reason.clone(),
            });
            if let Some(fact) = &fact {
                body["address"] = fact.address().to_string().into();
            }
            body.to_string()
        })
        .await
        .map_err(store)?;
        Ok((Self::entity_after(&seam, &handle)?, was, fact))
    }
}

/// The handle the revised object wears now.
fn handle_of_revision(
    state: &jojobot_domain::log::claims::State,
    events: &[ClaimEvent],
) -> Option<EntityId> {
    events.iter().find_map(|event| match event {
        ClaimEvent::ObjectRevised { object, .. } => state.handle(object),
        _ => None,
    })
}

/// **The row an object body stands for**, under the handle the object wears.
/// The parent is the permanent key the row stores. `None` for an object whose
/// kind or handle the process does not know.
fn row_of(handle: Option<EntityId>, body: &ObjectBody) -> Option<Entity> {
    let archived = body.archived.then(|| Archived {
        reason: body
            .metadata
            .get("archived_reason")
            .cloned()
            .unwrap_or_default(),
        at: body
            .metadata
            .get("archived_at")
            .and_then(|at| at.parse().ok())
            .unwrap_or(Timestamp::UNIX_EPOCH),
    });
    Some(Entity {
        id: handle?,
        merged_into: None,
        kind: EntityKind::from_token(&body.kind.0)?,
        name: body.name.clone(),
        aliases: body.aliases.clone(),
        folded_names: Vec::new(),
        source: body.source.clone(),
        crm: body.metadata.get("crm").cloned(),
        parent: body
            .parent
            .as_ref()
            .map(|parent: &ObjectId| EntityId(parent.0.clone())),
        boot: jojobot_domain::memory::Boot::from_token(body.boot.as_deref().unwrap_or_default()),
        badge: body.metadata.get("badge").cloned(),
        archived,
    })
}
