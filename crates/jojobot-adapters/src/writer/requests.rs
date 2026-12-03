//! A write spends its request id in the same SQL transaction as its events.

use crate::ledger_log::LedgerError;
use crate::ledger_seam::Pending;
use crate::writer::Writer;
pub(crate) use crate::writer::sql::commit as commit_native;
use jojobot_domain::clock::Clock;
#[cfg(any(test, feature = "testing"))]
use jojobot_domain::request::events::{NotSpent, RequestKey};
#[cfg(any(test, feature = "testing"))]
use jojobot_domain::request::{Reservation, take};
use sqlx::{MySql, Transaction};

/// **A call under an id that another call spent first.** The ledger holds one
/// row for an id, so a call that inserts a second is refused by the store as a
/// key held twice. That is not a rule the caller broke: the id is spent, and the
/// same call sent again finds the row and answers as a repeat. The error says
/// what the store says for a write that collided with another (SQLSTATE `40001`),
/// which every mapper of a store failure already tells apart and answers with a
/// retry.
#[cfg(any(test, feature = "testing"))]
#[derive(Debug)]
struct SpentByAnother;

#[cfg(any(test, feature = "testing"))]
impl std::fmt::Display for SpentByAnother {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the request id was spent by another call that committed first")
    }
}

#[cfg(any(test, feature = "testing"))]
impl std::error::Error for SpentByAnother {}

#[cfg(any(test, feature = "testing"))]
impl sqlx::error::DatabaseError for SpentByAnother {
    fn message(&self) -> &str {
        "the request id was spent by another call that committed first"
    }

    fn code(&self) -> Option<std::borrow::Cow<'_, str>> {
        Some("40001".into())
    }

    fn as_error(&self) -> &(dyn std::error::Error + Send + Sync + 'static) {
        self
    }

    fn as_error_mut(&mut self) -> &mut (dyn std::error::Error + Send + Sync + 'static) {
        self
    }

    fn into_error(self: Box<Self>) -> Box<dyn std::error::Error + Send + Sync + 'static> {
        self
    }

    fn kind(&self) -> sqlx::error::ErrorKind {
        sqlx::error::ErrorKind::Other
    }
}

/// **The claim a commit holds on the id of the call it is storing.** Empty when
/// the call carries no id.
///
/// Call [`Claim::committed`] after the transaction commits. A claim dropped any
/// other way (the commit failed, or an earlier step returned) leaves the id
/// unspent, because the ledger event went into the same transaction and the
/// transaction did not commit.
#[cfg(any(test, feature = "testing"))]
pub(crate) struct Claim {
    reservation: Option<Reservation>,
    /// What the store returned for a part, as the event holds it. Empty for the
    /// whole write.
    landed: String,
    /// The ledger event, staged in the transaction of the write.
    pending: Option<Pending>,
    key: Option<RequestKey>,
}

#[cfg(any(test, feature = "testing"))]
impl Claim {
    pub(crate) fn committed(mut self) {
        if let Some(pending) = self.pending.take() {
            pending.committed();
        }
        if let Some(reservation) = self.reservation.take() {
            reservation.spent_as(
                self.key.take().expect("a staged request has its key"),
                std::mem::take(&mut self.landed),
            );
        }
    }

    /// The COMMIT's outcome is not known. The id stays unspent for this call; the
    /// ledger settles from the log before anything else is built on it.
    fn unknown(mut self) {
        if let Some(pending) = self.pending.take() {
            pending.unknown();
        }
    }
}

#[cfg(any(test, feature = "testing"))]
impl Drop for Claim {
    fn drop(&mut self) {
        if let Some(reservation) = self.reservation.take() {
            reservation.failed();
        }
    }
}

fn ledger(e: LedgerError) -> sqlx::Error {
    sqlx::Error::Protocol(e.to_string())
}

/// **Stage the id's ledger event in the transaction that stores the write**, when
/// the call carries an id. `landed` says what the write returned, as JSON text,
/// and is only built for a call that carries one.
///
/// The ledger is the one the writer opened (see
/// [`crate::writer::Writer::ensure_seam`]); a commit that finds none fails and
/// never writes the old tables.
#[cfg(any(test, feature = "testing"))]
pub(crate) async fn claim(
    tx: &mut Transaction<'_, MySql>,
    clock: &Clock,
    landed: impl FnOnce() -> String,
) -> Result<Claim, sqlx::Error> {
    let claims = crate::writer::sql::take_emitted();
    let Some(reservation) = take() else {
        // **No id, but the writer may have emitted**: its events are a batch of
        // their own, in this transaction.
        let pending = match claims.is_empty() {
            true => None,
            false => Some(stage_claims(tx, clock, claims).await?),
        };
        return Ok(Claim {
            reservation: None,
            landed: String::new(),
            pending,
            key: None,
        });
    };
    // **Held by the claim from here on**, so every way out of this function that
    // is not the committed write hands the request back (see `Claim`'s drop).
    let mut claim = Claim {
        reservation: Some(reservation),
        landed: String::new(),
        pending: None,
        key: None,
    };
    let seam = Writer::current()
        .and_then(|writer| writer.seam())
        .ok_or_else(|| {
            sqlx::Error::Protocol(
                "the request ledger is not open on this writer; a write that carries a request \
                 id cannot commit without it"
                    .into(),
            )
        })?;
    if seam.behind() {
        seam.settle().await.map_err(ledger)?;
    }
    let now = clock.now();
    let whole_write = claim
        .reservation
        .as_ref()
        .expect("the claim was just made with one")
        .part()
        .is_none();
    // **The spend is the domain's one rule**: the bot's key from the claims State, the
    // generation and the spent test from the ledger, and the event with its key.
    let spent = seam
        .spend_id(
            claim
                .reservation
                .as_ref()
                .expect("the claim was just made with one"),
            landed(),
            now,
        )
        .map_err(|error| match error {
            NotSpent::Spent => sqlx::Error::Database(Box::new(SpentByAnother)),
            NotSpent::UnknownBot => sqlx::Error::RowNotFound,
        })?;
    claim.key = Some(spent.key);
    // What a part landed is what the commit says afterwards; the whole write's row
    // carries its own.
    if !whole_write {
        claim.landed = spent.landed;
    }
    claim.pending = Some(
        seam.stage_with(tx, vec![spent.event], claims, now)
            .await
            .map_err(ledger)?,
    );
    Ok(claim)
}

async fn stage_claims(
    tx: &mut Transaction<'_, MySql>,
    clock: &Clock,
    claims: Vec<jojobot_domain::log::Event<jojobot_domain::log::claims::ClaimEvent>>,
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
    seam.stage_with(tx, Vec::new(), claims, clock.now())
        .await
        .map_err(ledger)
}

/// **Commit a transaction that carries no request id, sealing the claim events
/// its writers emitted.** A write that spends no id (a role's renewal) commits
/// natively; when a companion claim written in the same transaction emitted
/// events, those events join the transaction and are applied when it commits,
/// as a covered write's are. With nothing emitted it is the native commit.
pub(crate) async fn commit_emitted(
    mut tx: Transaction<'_, MySql>,
    clock: &Clock,
) -> Result<(), sqlx::Error> {
    let claims = crate::writer::sql::take_emitted();
    if claims.is_empty() {
        return crate::writer::sql::commit(tx).await;
    }
    let pending = stage_claims(&mut tx, clock, claims).await?;
    match crate::writer::sql::commit(tx).await {
        Ok(()) => {
            pending.committed();
            Ok(())
        }
        Err(e) => {
            pending.unknown();
            Err(e)
        }
    }
}

/// **Commit the transaction that stores a write, with the id's ledger event in
/// it** when the call carries an id. This is the whole of what a covered write
/// does at its commit point.
#[cfg(any(test, feature = "testing"))]
pub(crate) async fn commit(
    mut tx: Transaction<'_, MySql>,
    clock: &Clock,
    landed: impl FnOnce() -> String,
) -> Result<(), sqlx::Error> {
    let claim = claim(&mut tx, clock, landed).await?;
    match crate::writer::sql::commit(tx).await {
        Ok(()) => {
            claim.committed();
            Ok(())
        }
        Err(e) => {
            claim.unknown();
            Err(e)
        }
    }
}
