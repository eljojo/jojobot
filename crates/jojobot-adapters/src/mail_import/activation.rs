//! One writer job commits the complete import in bounded batches.

use super::*;
use crate::writer::{Writer, sql};
use jojobot_domain::log::{BatchId, Event, Position, SealedBatch};

const BATCH_SIZE: usize = 256;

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

// The payload is its own wire form; no mirror of M1's types is maintained here.
fn imported_event(payload: MailEvent, at: Timestamp) -> Event<MailEvent> {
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

async fn logged(writer: &Writer, pool: &sql::Pool) -> Result<State, ImportError> {
    let log = writer.shared_log(pool);
    let mut from = Position::default();
    let mut state = State::default();
    loop {
        let batches = log.read_from(from, 256).await.map_err(failed)?;
        if batches.is_empty() {
            return Ok(state);
        }
        for batch in batches {
            for (index, bytes) in batch.members().iter().enumerate() {
                let event = crate::family_codec::decode_own::<MailEvent>(bytes).map_err(
                    |error| match error {
                        crate::family_codec::CodecError::Unknown(_, _) => {
                            ImportError::Row(error.to_string())
                        }
                        _ => failed(error),
                    },
                )?;
                if let Some(event) = event {
                    state
                        .apply_in_run(
                            &event.payload,
                            event.run.as_ref().map(|run| run.0.as_str()),
                            Position(batch.range().first.0 + index as u64),
                        )
                        .map_err(failed)?;
                }
            }
            from = batch.range().last;
        }
    }
}

/// Completion gate for mail write jobs preparing against the replayed State.
pub fn require_mail_import(state: &State) -> Result<(), ImportError> {
    if state.import_completed() {
        Ok(())
    } else {
        Err(ImportError::Inactive)
    }
}

/// Read the completion marker, rather than treating a partial import as complete.
pub async fn mail_import_done(
    writer: &Writer,
    pool: &sqlx::MySqlPool,
) -> Result<bool, ImportError> {
    let owner = writer.clone();
    let pool = sql::Pool::from(pool.clone());
    writer
        .run(async move { Ok(logged(&owner, &pool).await?.import_completed()) })
        .await
}

/// The boot caller supplies the same entity world the old row repairs used.
pub async fn import_mail_once(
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
    writer
        .run(async move {
            let log = owner.shared_log(&pool);
            let mut tx = pool.writer().begin().await.map_err(failed)?;
            log.settle_on(&mut tx).await.map_err(failed)?;
            let before = logged(&owner, &pool).await?;
            if before.import_completed() {
                return Ok(ImportOutcome::AlreadyDone);
            }
            if before.boxes().next().is_some() {
                return Err(ImportError::Row(
                    "the log holds an incomplete mail import".into(),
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
                    BatchId(format!("mail-import-v1:{index}")),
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
mod tests {
    use super::*;
    #[test]
    fn mail_import_activation_requires_the_completion_event() {
        let mut state = State::default();
        assert!(matches!(
            require_mail_import(&state),
            Err(ImportError::Inactive)
        ));
        state.apply(&MailEvent::MailImportCompleted).unwrap();
        assert!(require_mail_import(&state).is_ok());
        let at: Timestamp = "2026-01-01T00:00:00Z".parse().unwrap();
        let bytes =
            crate::family_codec::encode(&imported_event(MailEvent::MailImportCompleted, at))
                .unwrap();
        assert_eq!(
            crate::family_codec::decode_own::<MailEvent>(&bytes)
                .unwrap()
                .map(|event| event.payload),
            Some(MailEvent::MailImportCompleted)
        );
        let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(value["event_kind"], "MailMailImportCompleted");
    }
}
