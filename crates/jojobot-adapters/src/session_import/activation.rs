//! One writer job commits the complete import in bounded batches.

use super::*;
use crate::writer::{Writer, sql};
use jiff::Timestamp;
use jojobot_domain::log::Position;
use jojobot_domain::log::sessions::{SessionEvent, State};
use jojobot_domain::memory::{Entity, FormerHandle};

pub use crate::import_activation::ImportOutcome;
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

#[cfg(test)]
tokio::task_local! {
    static FAIL_AFTER_BATCH: (usize, std::sync::Arc<std::sync::atomic::AtomicUsize>);
}

fn decode_and_apply(
    state: &mut (State, usize),
    bytes: &[u8],
    _: Position,
) -> Result<bool, ImportError> {
    let event =
        crate::family_codec::decode_own::<SessionEvent>(bytes).map_err(|error| match error {
            crate::family_codec::CodecError::Unknown(_, _) => ImportError::Row(error.to_string()),
            _ => failed(error),
        })?;
    if let Some(event) = event {
        state
            .0
            .apply(&event.payload)
            .map_err(|error| ImportError::Row(error.to_string()))?;
        state.1 += 1;
    }
    Ok(state.0.import_completed())
}

fn is_partial(state: &(State, usize)) -> Option<ImportError> {
    (state.1 != 0).then(|| ImportError::Row("the log holds an incomplete sessions import".into()))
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
        .run(async move { Ok(logged(&owner, &pool, decode_and_apply).await?.1) })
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
    let failure = FAIL_AFTER_BATCH
        .try_with(Clone::clone)
        .ok()
        .map(|(limit, seen)| {
            (
                limit,
                seen,
                ImportError::Row("injected import failure".into()),
            )
        });
    writer
        .run(async move {
            activate(
                &owner,
                &pool,
                at,
                Family {
                    prefix: "sessions-import-v1",
                    decode_and_apply,
                    is_partial,
                    #[cfg(test)]
                    failure,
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
mod tests;
