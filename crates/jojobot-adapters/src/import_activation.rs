//! One replay and transaction path for legacy family imports.

use crate::writer::{Writer, recovery::StoreError, sql};
use futures_util::future::BoxFuture;
use jiff::Timestamp;
use jojobot_domain::log::{BatchId, Event, Position, SealedBatch};

const BATCH_SIZE: usize = 256;

fn failed<E: StoreError>(error: impl std::fmt::Display) -> E {
    E::store(error.to_string())
}

#[derive(Debug, PartialEq, Eq)]
pub enum ImportOutcome {
    Done { events: usize },
    AlreadyDone,
}

pub(crate) type Decode<S, E> = fn(&mut S, &[u8], Position) -> Result<bool, E>;

pub(crate) async fn logged<S: Default, E: StoreError>(
    writer: &Writer,
    pool: &sql::Pool,
    decode_and_apply: Decode<S, E>,
) -> Result<(S, bool), E> {
    let log = writer.shared_log(pool);
    let mut from = Position::default();
    let mut state = S::default();
    loop {
        let batches = log.undecoded_from(from, BATCH_SIZE).await.map_err(failed)?;
        if batches.is_empty() {
            return Ok((state, false));
        }
        for batch in batches {
            let batch = batch.decode().map_err(failed)?;
            for (index, bytes) in batch.members().iter().enumerate() {
                // Every caller reads the state only while the import is incomplete. A
                // complete import ends the read here, so a boot does not decode the
                // history after it, which its snapshot already covers.
                if decode_and_apply(
                    &mut state,
                    bytes,
                    Position(batch.range().first.0 + index as u64),
                )? {
                    return Ok((state, true));
                }
            }
            from = batch.range().last;
        }
    }
}

// The payload is its own wire form; no mirror of the family's types is kept here.
pub(crate) fn imported_event<P>(payload: P, at: Timestamp) -> Event<P> {
    Event {
        written_at: Some(at),
        ..Event::new("", 0, None, payload)
    }
}

pub(crate) struct Family<S, E> {
    pub prefix: &'static str,
    pub decode_and_apply: Decode<S, E>,
    pub is_partial: fn(&S) -> Option<E>,
    #[cfg(test)]
    pub failure: Option<(usize, std::sync::Arc<std::sync::atomic::AtomicUsize>, E)>,
}

pub(crate) async fn activate<
    S: Default,
    E: StoreError,
    P: crate::family_codec::FamilyEvent + Clone,
>(
    writer: &Writer,
    pool: &sql::Pool,
    at: Timestamp,
    family: Family<S, E>,
    read_and_map: impl for<'a, 'b> FnOnce(
        &'a mut sqlx::Transaction<'b, sqlx::MySql>,
    ) -> BoxFuture<'a, Result<Vec<P>, E>>,
) -> Result<ImportOutcome, E> {
    let log = writer.shared_log(pool);
    let mut tx = pool.writer().begin().await.map_err(failed)?;
    log.settle_on(&mut tx).await.map_err(failed)?;
    let (before, completed) = logged(writer, pool, family.decode_and_apply).await?;
    if completed {
        return Ok(ImportOutcome::AlreadyDone);
    }
    if let Some(error) = (family.is_partial)(&before) {
        return Err(error);
    }
    let events = read_and_map(&mut tx).await?;
    let mut head = Position(log.head_in(&mut tx).await.map_err(failed)?);
    let mut staged = Vec::new();
    for (index, chunk) in events.chunks(BATCH_SIZE).enumerate() {
        let members = chunk
            .iter()
            .map(|event| {
                crate::family_codec::encode(&imported_event(event.clone(), at)).map_err(failed)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let batch = SealedBatch::seal(
            BatchId(format!("{}:{index}", family.prefix)),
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
        if let Some((limit, seen, _)) = &family.failure {
            let count = seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
            if count == *limit {
                return Err(family.failure.unwrap().2);
            }
        }
    }
    match sql::commit(tx).await {
        Ok(()) => {
            for batch in staged {
                batch.committed();
            }
            if let Some(seam) = writer.seam() {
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
}
