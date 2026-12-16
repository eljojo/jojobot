//! **The claims events a test adds to the transaction now open**, and the batch
//! they are staged in. No production writer emits: each stages its own events.

use jojobot_domain::clock::Clock;
use jojobot_domain::log::Event;
use jojobot_domain::log::claims::ClaimEvent;
use jojobot_domain::log::projection::Member;
use sqlx::{MySql, Transaction};

use super::NATIVE;
use crate::ledger_seam::Pending;
use crate::writer::Writer;

/// **Add claims events to the batch of the transaction now open.** The commit
/// seals them with the request's ledger event (see `requests::commit`), so a
/// writer never stages a batch of its own. Outside a writer job there is no
/// batch to join, and the call fails.
pub(crate) fn emit(events: Vec<Event<ClaimEvent>>) -> Result<(), sqlx::Error> {
    NATIVE
        .try_with(|native| native.borrow_mut().emitted.extend(events))
        .map_err(|_| {
            sqlx::Error::Protocol("claims events were emitted outside a writer job".into())
        })
}

/// The events emitted since the transaction began, handed over once.
pub(crate) fn take_emitted() -> Vec<Event<ClaimEvent>> {
    NATIVE
        .try_with(|native| std::mem::take(&mut native.borrow_mut().emitted))
        .unwrap_or_default()
}

/// **Stage emitted events as a batch of their own** in the open transaction, for a
/// write that carries no request id.
pub(crate) async fn stage_claims(
    tx: &mut Transaction<'_, MySql>,
    clock: &Clock,
    claims: Vec<Event<ClaimEvent>>,
) -> Result<Pending, sqlx::Error> {
    let seam = Writer::current()
        .and_then(|writer| writer.seam())
        .ok_or_else(|| {
            sqlx::Error::Protocol(
                "the event log is not open on this writer; a write that emits events cannot \
                 commit without it"
                    .into(),
            )
        })?;
    seam.stage_members(
        tx,
        claims.into_iter().map(Member::Claims).collect(),
        clock.now(),
    )
    .await
    .map_err(|e| sqlx::Error::Protocol(e.to_string()))
}
