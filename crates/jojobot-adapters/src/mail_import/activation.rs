//! One writer job commits the complete import in bounded batches.

use super::*;
use crate::writer::{Writer, sql};
use jojobot_domain::log::Position;

pub use crate::import_activation::ImportOutcome;
#[cfg(test)]
use crate::import_activation::imported_event;
use crate::import_activation::{Family, activate, logged};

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

fn decode_and_apply(
    state: &mut State,
    bytes: &[u8],
    position: Position,
) -> Result<bool, ImportError> {
    let event =
        crate::family_codec::decode_own::<MailEvent>(bytes).map_err(|error| match error {
            crate::family_codec::CodecError::Unknown(_, _) => ImportError::Row(error.to_string()),
            _ => failed(error),
        })?;
    if let Some(event) = event {
        state
            .apply_in_run(
                &event.payload,
                event.run.as_ref().map(|run| run.0.as_str()),
                position,
            )
            .map_err(failed)?;
    }
    Ok(state.import_completed())
}

fn is_partial(state: &State) -> Option<ImportError> {
    state
        .boxes()
        .next()
        .map(|_| ImportError::Row("the log holds an incomplete mail import".into()))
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
        .run(async move { Ok(logged(&owner, &pool, decode_and_apply).await?.1) })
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
            activate(
                &owner,
                &pool,
                at,
                Family {
                    prefix: "mail-import-v1",
                    decode_and_apply,
                    is_partial,
                    #[cfg(test)]
                    failure: None,
                },
                move |tx| {
                    Box::pin(async move {
                        let rows = read_rows(tx).await?;
                        map_rows(&rows, &known, &former)
                    })
                },
            )
            .await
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
