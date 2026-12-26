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

use super::SessionError;

/// **The refusal a session's text gets when it carries the stored mark** (see
/// [`mention::forged_refusal`]).
fn refuse_forged(text: &[&str]) -> Result<(), SessionError> {
    mention::forged_refusal(text).map_or(Ok(()), |told| Err(SessionError::InvalidEntry(told)))
}

/// **The text as the chronology reads it back once it is stored.** A mention in
/// it is resolved on the way in and rendered on the way out, so a handle that
/// names nothing reads back as `@handle (no such handle)` and a handle renamed
/// since reads back as the new one: the words come back different from the words
/// sent. A caller that must recognise an entry it wrote compares with this, made
/// of the two steps the session verbs take on a write and on a read.
pub fn as_read(reads: &crate::log::claims::Reads, text: &str) -> Result<String, SessionError> {
    let store = |e: crate::memory::MemoryError| SessionError::Store(e.to_string());
    reads
        .at(|claims| {
            let kinds = claims.kind_set();
            let stored = mention::resolved(&kinds, text, &Written(claims))
                .map_err(|_| SessionError::KindsNeverLoaded)?;
            Ok(mention::rendered(&kinds, &stored, claims))
        })
        .map_err(store)?
}

/// **The text as it is stored**: each mention resolved to the badge its row wears.
pub fn stored_in(claims: &crate::log::claims::State, text: &str) -> Result<String, SessionError> {
    refuse_forged(&[text])?;
    mention::resolved(&claims.kind_set(), text, &Written(claims))
        .map_err(|_| SessionError::KindsNeverLoaded)
}

/// **The text as a reader sees it**: each stored mention becomes the handle its
/// badge answers to today. Text that fails to read is served as stored.
pub fn rendered_in(claims: &crate::log::claims::State, text: &str) -> String {
    // A beat keeps a number nobody held as typed, so a read asks what holds it now.
    mention::rendered(&claims.kind_set(), text, &Written(claims))
}

/// **A run as a reader sees it**: its focus and every entry rendered.
pub fn rendered_run(claims: &crate::log::claims::State, run: &mut crate::log::sessions::Run) {
    run.focus = rendered_in(claims, &run.focus);
    for entry in &mut run.entries {
        entry.text = rendered_in(claims, &entry.text);
    }
}
