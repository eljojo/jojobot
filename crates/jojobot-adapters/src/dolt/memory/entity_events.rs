//! **The claims events of a kind declaration or withdrawal**, emitted into the
//! transaction's batch. Entity writes carry the events decided by the claims
//! State; boot row repairs emit nothing, so they cannot make the import skip.

use jojobot_domain::log::ObjectId;
use jojobot_domain::log::claims::type_change::{type_declaration_events, type_withdrawal_events};
use jojobot_domain::memory::types::DeclaredType;

use super::*;

/// **Whether a store takes part in the event log**, asked once by each emitter.
/// A bare store (a boot pass, a seed, a direct-store case) writes its rows and
/// emits nothing. A journaled store (the one the server serves) emits into the
/// writer job's batch and **refuses** a write that reaches it with no job: the
/// error is `emit`'s, and the caller drops the transaction, so the write leaves
/// nothing behind. Nothing is skipped silently.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Journal {
    Bare,
    Journaled,
}

impl Journal {
    /// Whether the emitter goes on; the error is the refusal of a journaled store
    /// that was written with no writer job.
    pub(super) fn takes_part(self) -> Result<bool, MemoryError> {
        match self {
            Journal::Bare => Ok(false),
            Journal::Journaled => crate::writer::sql::emit(Vec::new())
                .map(|()| true)
                .map_err(store),
        }
    }
}

/// **Emit `TypeDeclared` when `declared` differs from the declaration the State
/// holds for its name.** A declaration the State already holds adds no event, so
/// a seed run over a log that holds the shipped types leaves the log as it was.
/// A bare store emits nothing; a journaled one refuses a write with no writer job,
/// and one whose writer has not opened the claims state.
pub(super) fn emit_type_declared(
    declared: &DeclaredType,
    clock: &Clock,
    journal: Journal,
    session: Option<&str>,
) -> Result<(), MemoryError> {
    if !journal.takes_part()? {
        return Ok(());
    }
    let kind = ObjectId(declared.name.clone());
    let Some(held) = crate::writer::sql::read_claims(|state| state.declared(&kind).cloned()) else {
        return Err(store(not_open()));
    };
    let events = type_declaration_events(
        held.as_ref(),
        declared,
        clock.now(),
        session.map(str::to_string),
    );
    if events.is_empty() {
        return Ok(());
    }
    crate::writer::sql::emit(events).map_err(store)
}

/// **Emit the change one kind write made to the State's kind objects**: the origin the
/// row holds after the write, or `None` once it is gone. A bare store emits nothing.
pub(super) fn emit_kind_object(
    token: &str,
    held: Option<Origin>,
    journal: Journal,
) -> Result<(), MemoryError> {
    if !journal.takes_part()? {
        return Ok(());
    }
    let Some(events) = crate::writer::sql::read_claims(|state| {
        jojobot_domain::log::claims::import::kind_object_events(state, token, held)
    }) else {
        return Err(store(not_open()));
    };
    if events.is_empty() {
        return Ok(());
    }
    crate::writer::sql::emit(events).map_err(store)
}

/// **Commit a kind writer's transaction.** A kind writer commits natively, which
/// seals nothing, so a transaction that emitted goes through the request commit
/// that seals its events into the batch. One that emitted nothing (a seed, a
/// repeat of what the State holds) commits as it always did.
pub(super) async fn commit_kind_write(
    tx: Transaction<'_, MySql>,
    token: &str,
    clock: &Clock,
) -> Result<(), MemoryError> {
    if crate::writer::sql::has_emitted() {
        super::super::requests::commit(tx, clock, || {
            serde_json::json!({ "kind": token }).to_string()
        })
        .await
        .map_err(store)
    } else {
        super::super::requests::commit_native(tx)
            .await
            .map_err(store)
    }
}

/// **Emit the withdrawal of the kind's declaration** the domain chooses, with the
/// declaration the State holds. A bare store emits nothing; a journaled one refuses
/// a write with no writer job, and one whose writer has not opened the claims state.
pub(super) fn emit_type_withdrawn(
    token: &str,
    clock: &Clock,
    journal: Journal,
    session: Option<&str>,
) -> Result<(), MemoryError> {
    if !journal.takes_part()? {
        return Ok(());
    }
    let kind = ObjectId(token.to_string());
    let Some(held) = crate::writer::sql::read_claims(|state| state.declared(&kind).cloned()) else {
        return Err(store(not_open()));
    };
    let events = type_withdrawal_events(
        &kind,
        held.as_ref(),
        clock.now(),
        session.map(str::to_string),
    );
    if events.is_empty() {
        return Ok(());
    }
    crate::writer::sql::emit(events).map_err(store)
}

/// The refusal of a journaled store whose writer has not opened the claims state.
fn not_open() -> sqlx::Error {
    sqlx::Error::Protocol(
        "a journaled store was written before its writer opened the claims state".into(),
    )
}
