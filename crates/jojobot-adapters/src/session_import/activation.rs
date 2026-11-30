//! One writer job commits the complete import in bounded batches.

use super::*;
use crate::writer::{Writer, sql};
use jiff::Timestamp;
use jojobot_domain::log::sessions::{SessionEvent, State};
use jojobot_domain::log::{BatchId, Event, Position, SealedBatch};
use jojobot_domain::memory::{Entity, FormerHandle};

const BATCH_SIZE: usize = 256;

#[cfg(test)]
tokio::task_local! {
    static FAIL_AFTER_BATCH: (usize, std::sync::Arc<std::sync::atomic::AtomicUsize>);
}

#[derive(Debug, PartialEq, Eq)]
pub enum ImportOutcome {
    Done { events: usize },
    AlreadyDone,
}

impl crate::writer::recovery::StoreError for ImportError {
    fn store(why: String) -> Self {
        Self::Store(why)
    }
    fn indeterminate() -> Self {
        Self::Indeterminate
    }
    fn unknown(&self) -> bool {
        matches!(self, Self::Store(_) | Self::Indeterminate)
    }
}

fn imported_event(payload: SessionEvent, at: Timestamp) -> Event<SessionEvent> {
    Event {
        event_kind: String::new(),
        meaning_version: 0,
        actor: None,
        run: None,
        session_card: None,
        request: None,
        part: None,
        occurred_at: None,
        written_at: Some(at),
        imported_source_time: None,
        payload,
    }
}

async fn logged(writer: &Writer, pool: &sql::Pool) -> Result<(State, usize), ImportError> {
    let log = writer.shared_log(pool);
    let mut from = Position::default();
    let mut state = State::default();
    let mut count = 0;
    loop {
        let batches = log.read_from(from, 256).await.map_err(failed)?;
        if batches.is_empty() {
            return Ok((state, count));
        }
        for batch in batches {
            for bytes in batch.members() {
                let event =
                    crate::family_codec::decode_own::<SessionEvent>(bytes).map_err(|error| {
                        match error {
                            crate::family_codec::CodecError::Unknown(_, _) => {
                                ImportError::Row(error.to_string())
                            }
                            _ => failed(error),
                        }
                    })?;
                if let Some(event) = event {
                    state
                        .apply(&event.payload)
                        .map_err(|error| ImportError::Row(error.to_string()))?;
                    count += 1;
                }
            }
            from = batch.range().last;
        }
    }
}

pub fn require_sessions_import(state: &State) -> Result<(), ImportError> {
    if state.import_completed() {
        Ok(())
    } else {
        Err(ImportError::Inactive)
    }
}

pub async fn sessions_import_done(
    writer: &Writer,
    pool: &sqlx::MySqlPool,
) -> Result<bool, ImportError> {
    let owner = writer.clone();
    let pool = sql::Pool::from(pool.clone());
    writer
        .run(async move { Ok(logged(&owner, &pool).await?.0.import_completed()) })
        .await
}

/// The caller supplies the same identity world the old permanent-id passes used.
pub async fn import_sessions_once(
    writer: &Writer,
    pool: &sqlx::MySqlPool,
    known: &[Entity],
    former: &[FormerHandle],
    at: Timestamp,
) -> Result<ImportOutcome, ImportError> {
    let owner = writer.clone();
    let pool = sql::Pool::from(pool.clone());
    let known = known.to_vec();
    let former = former.to_vec();
    #[cfg(test)]
    let failure = FAIL_AFTER_BATCH.try_with(Clone::clone).ok();
    writer
        .run(async move {
            let log = owner.shared_log(&pool);
            let mut tx = pool.writer().begin().await.map_err(failed)?;
            log.settle_on(&mut tx).await.map_err(failed)?;
            let (before, count) = logged(&owner, &pool).await?;
            if before.import_completed() {
                return Ok(ImportOutcome::AlreadyDone);
            }
            if count != 0 {
                return Err(ImportError::Row(
                    "the log holds an incomplete sessions import".into(),
                ));
            }
            let rows = read_rows(&mut tx).await?;
            let events = map_rows(&rows, &known, &former)?;
            let mut head = Position(log.head_in(&mut tx).await.map_err(failed)?);
            let mut staged = Vec::new();
            for (index, chunk) in events.chunks(BATCH_SIZE).enumerate() {
                let members = chunk
                    .iter()
                    .map(|event| {
                        crate::family_codec::encode(&imported_event(event.clone(), at))
                            .map_err(failed)
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                let batch = SealedBatch::seal(
                    BatchId(format!("sessions-import-v1:{index}")),
                    head,
                    at,
                    1,
                    members,
                )
                .map_err(failed)?;
                staged.push(
                    if index == 0 {
                        log.stage(&mut tx, head, &batch).await
                    } else {
                        log.stage_after(&mut tx, head, &batch).await
                    }
                    .map_err(failed)?,
                );
                head = batch.range().last;
                #[cfg(test)]
                if let Some((limit, seen)) = &failure {
                    let count = seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
                    if count == *limit {
                        return Err(ImportError::Row("injected import failure".into()));
                    }
                }
            }
            match sql::commit(tx).await {
                Ok(()) => {
                    for batch in staged {
                        batch.committed();
                    }
                    if let Some(seam) = owner.seam() {
                        seam.catch_up().await.map_err(failed)?;
                    }
                    Ok(ImportOutcome::Done {
                        events: events.len(),
                    })
                }
                Err(error) => {
                    for batch in staged {
                        batch.unknown();
                    }
                    Err(sql::store_error(error))
                }
            }
        })
        .await
}

#[cfg(test)]
mod tests;
