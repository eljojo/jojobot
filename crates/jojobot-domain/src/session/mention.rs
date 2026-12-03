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

use crate::memory::mention;

use super::SessionError;

/// **The refusal a session's text gets when it carries the stored mark** (see
/// [`mention::forged_mark`]).
fn refuse_forged(text: &[&str]) -> Result<(), SessionError> {
    match text.iter().any(|part| mention::forged_mark(part)) {
        false => Ok(()),
        true => Err(SessionError::InvalidEntry(format!(
            "the text carries '{}' followed by a badge, which is how jojobot stores a link to a \
             thing, and only jojobot writes it. Write @kind:slug to link a thing, or \
             leave the '{}' off.",
            mention::MARK,
            mention::MARK,
        ))),
    }
}

/// **The text as the chronology reads it back once it is stored.** A mention in
/// it is resolved on the way in and rendered on the way out, so a handle that
/// names nothing reads back as `@handle (no such handle)` and a handle renamed
/// since reads back as the new one: the words come back different from the words
/// sent. A caller that must recognise an entry it wrote compares with this, made
/// of the two steps [`Mentioning`] takes on a write and on a read.
pub async fn as_read(
    reads: &crate::log::claims::Reads,
    text: &str,
) -> Result<String, SessionError> {
    let store = |e: crate::memory::MemoryError| SessionError::Store(e.to_string());
    let for_write = mention::roster_for_reads(reads, &[text])
        .await
        .map_err(store)?;
    let stored = mention::resolved(&for_write.kinds, text, &for_write.known)
        .map_err(|_| SessionError::KindsNeverLoaded)?;
    let for_read = mention::known_among_reads(reads, &[stored.as_str()])
        .await
        .map_err(store)?;
    Ok(mention::rendered(&for_write.kinds, &stored, &for_read))
}

/// **The roster of some texts, read off the claims State in one pass**, for the
/// callers that already hold the State (a closure over the family view).
fn roster_in(
    claims: &crate::log::claims::State,
    texts: &[&str],
) -> Result<mention::roster::Roster, SessionError> {
    let kinds = crate::memory::kinds::KindSet::new(claims.declared_kinds());
    let wanted = mention::roster::wanted_by(&kinds, texts);
    if wanted.is_empty() {
        return Ok(mention::roster::Roster {
            kinds,
            ..Default::default()
        });
    }
    let names = claims.names_read(&wanted);
    let mut known = names.known;
    known.extend(names.members);
    Ok(mention::roster::Roster {
        known,
        offers: names.offers,
        kinds,
    })
}

/// **The text as it is stored**: each mention resolved to the badge its row wears.
/// The twin of what [`Mentioning`] did on a write, over the claims State.
pub fn stored_in(claims: &crate::log::claims::State, text: &str) -> Result<String, SessionError> {
    refuse_forged(&[text])?;
    let roster = roster_in(claims, &[text])?;
    mention::resolved(&roster.kinds, text, &roster.known)
        .map_err(|_| SessionError::KindsNeverLoaded)
}

/// **The text as a reader sees it**: each stored mention becomes the handle its
/// badge answers to today. Text that fails to read is served as stored.
pub fn rendered_in(claims: &crate::log::claims::State, text: &str) -> String {
    match roster_in(claims, &[text]) {
        Ok(roster) => mention::rendered(&roster.kinds, text, &roster.known),
        Err(_) => text.to_string(),
    }
}

/// **A run as a reader sees it**: its focus and every entry rendered.
pub fn rendered_run(claims: &crate::log::claims::State, run: &mut crate::log::sessions::Run) {
    run.focus = rendered_in(claims, &run.focus);
    for entry in &mut run.entries {
        entry.text = rendered_in(claims, &entry.text);
    }
}
