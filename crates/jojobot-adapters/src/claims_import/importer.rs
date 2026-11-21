//! **The import of stored rows, kept for the cases that still drive it.** Gated
//! behind `cfg(test)` and the `testing` feature: no production build holds it.
//! It reads every row the claims import names ([`DoltMemory::import_rows`]), maps
//! them to events and appends them through [`super::stage_the_import`].

use jiff::Timestamp;
use jojobot_domain::log::claims::import::{import, import_completed, unexplained_merge_numbers};
use jojobot_domain::memory::owned::Provisions;
use sqlx::MySqlPool;

use super::{
    ClaimsImportError, Imported, log_holds_an_import, refuse_two_records_with_one_first_handle,
    stage_the_import,
};
use crate::dolt::memory::DoltMemory;
use crate::writer::{Writer, sql};

/// **Import today's claims once.** Appends nothing when the log already holds a
/// claims event.
pub async fn import_claims_once(
    writer: &Writer,
    pool: &MySqlPool,
    supplied: &Provisions,
    at: Timestamp,
) -> Result<Imported, ClaimsImportError> {
    refuse_two_records_with_one_first_handle(supplied)?;
    let pool = sql::Pool::from(pool.clone());
    let owner = writer.clone();
    let supplied = supplied.clone();
    writer
        .run(async move { import_in_job(&owner, &pool, supplied, at).await })
        .await
}

async fn import_in_job(
    writer: &Writer,
    pool: &sql::Pool,
    supplied: Provisions,
    at: Timestamp,
) -> Result<Imported, ClaimsImportError> {
    if log_holds_an_import(writer, pool).await? {
        return Ok(Imported::AlreadyDone);
    }

    let read = DoltMemory::open((**pool).clone())
        .knowing(supplied)
        .import_rows()
        .await
        .map_err(|e| ClaimsImportError::Store(e.to_string()))?;
    if !read.findings.is_empty() {
        return Err(ClaimsImportError::Findings {
            count: read.findings.len(),
            rows: read
                .findings
                .iter()
                .map(|finding| format!("{} {}: {}", finding.table, finding.row, finding.what))
                .collect::<Vec<_>>()
                .join("; "),
        });
    }
    let events = import(&read.rows).map_err(|e| ClaimsImportError::Unmappable(e.to_string()))?;
    let empty_merge_numbers = unexplained_merge_numbers(&read.rows)
        .map_err(|e| ClaimsImportError::Unmappable(e.to_string()))?;
    // **The last member says the import ran to its end**, and it is the only member
    // when the store held nothing to map, so a log that holds a completed import is
    // told from one that holds none by this event.
    let mapped = events.len();
    let mut events = events;
    events.push(import_completed(mapped));
    stage_the_import(writer, pool, events, at).await?;
    Ok(Imported::Done {
        events: mapped,
        empty_merge_numbers,
        skipped_homes: read.skipped_homes,
        dangling_pointers: read.dangling_pointers,
        skipped_key_writes: read.skipped_key_writes,
    })
}
