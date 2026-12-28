//! **A handle written into a journal beat is a link, not a spelling** — the
//! same mechanism [`crate::memory::mention`] gives a claim's words, carried
//! onto the session world.
//!
//! A session's focus and every entry a session writes into its own
//! chronology are free text, exactly as a claim's content is. A write
//! resolves an `@kind:slug` written into either into the badge its row
//! wears, so a rename that moves the handle reaches the journal too — a beat
//! written before a rename still reads under the thing's current name when
//! the chronology is read after one.
//!
//! **Resolved on the way in, rendered on the way out, and nothing else.**
//! A mention here is never screened, the same treatment a thing's own prose
//! already gets: a journal entry is not a claim about the thing it names.

use crate::log::claims::Written;
use crate::memory::mention;

use super::no_entry_to_keep;
use crate::memory::MemoryError;

/// **The refusal a session's text gets when it carries the stored mark** (see
/// [`mention::forged_refusal`]).
fn refuse_forged(text: &[&str]) -> Result<(), MemoryError> {
    mention::forged_refusal(text).map_or(Ok(()), |told| Err(no_entry_to_keep(told)))
}

/// **The text as the chronology reads it back once it is stored.** A mention in
/// it is resolved on the way in and rendered on the way out, so a handle that
/// names nothing reads back as `@handle (no such handle)` and a handle renamed
/// since reads back as the new one: the words come back different from the words
/// sent. A caller that must recognise an entry it wrote compares with this, made
/// of the two steps the session verbs take on a write and on a read.
pub fn as_read(reads: &crate::log::claims::Reads, text: &str) -> Result<String, MemoryError> {
    reads
        .at(|claims| {
            let kinds = claims.kind_set();
            let stored = mention::resolved(&kinds, text, &Written(claims))
                .map_err(|_| MemoryError::KindsNeverLoaded { attempted: None })?;
            Ok(mention::rendered(&kinds, &stored, claims))
        })
        .and_then(|read| read)
}

/// **The text as it is stored**: each mention resolved to the badge its row wears.
pub fn stored_in(claims: &crate::log::claims::State, text: &str) -> Result<String, MemoryError> {
    refuse_forged(&[text])?;
    mention::resolved(&claims.kind_set(), text, &Written(claims))
        .map_err(|_| MemoryError::KindsNeverLoaded { attempted: None })
}

/// **The text as a reader sees it**: each stored mention becomes the handle its
/// badge answers to today. Text that fails to read is served as stored.
pub fn rendered_in(claims: &crate::log::claims::State, text: &str) -> String {
    // A beat keeps a number nobody held as typed, so a read asks what holds it now.
    mention::rendered(&claims.kind_set(), text, &Written(claims))
}
