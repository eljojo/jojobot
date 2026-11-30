//! Named lessons in this verb's served description.

macro_rules! renew_role {
    () => {
        concat!(
            "IF YOUR SESSION HOLDS A CLAIMED ROLE, this beat renews it, under the same rule ",
            "as any other write — the lease is not journal's alone to keep fresh.",
        )
    };
}
pub(crate) use renew_role;

#[cfg(test)]
pub(crate) const RENEW_ROLE: &str = renew_role!();

macro_rules! description {
    () => {
        concat!(
            $crate::session::journal::descriptions::central_journal_tone!(),
            $crate::session::journal::descriptions::central_resume_note!(),
            " Work that must move to another agent now is a wrap, not a note. Not every tool call, not every file: a reader months from now wants the story, and a firehose buries it. `focus` rewrites what your session says it is working on RIGHT NOW, in place — the chronology is history, the focus is the present, and they answer different questions. The first journal entry (or the first write of any kind) is what brings your session's record into being; a boot alone keeps only a note of its key. PASS `sid` — the session id the boot door gave you — ON EVERY CALL; it is the only address, and it is what tells jojobot which bot is writing. A `sid` whose session is closed comes back status: blocked: a closed session takes no more entries, whichever end it reached — except a wrapped run whose wrap window is open, which still takes them. The two ends part company on what comes NEXT — a run that stopped without being wrapped up is offered back at your next boot for {{offer}}, and resuming it continues this same record, while a wrapped one is the last word — its story is told and nothing appends to it except through the wrap_code its wrap handed back, so carrying on means a fresh session. IT ANSWERS WITH A RECEIPT, NOT YOUR BEAT: the id the entry was given, when it was stamped, the run it landed in, the byte count of what was stored and a digest of about 120 characters. You wrote the entry; a resume through start_here returns the newest entries and says how many older ones it left out. ",
            $crate::session::journal::descriptions::renew_role!(),
            " The receipt's `changed` lists changes, or is `nothing` or `not_read`.",
        )
    };
}
pub(crate) use description;

macro_rules! central_journal_tone {
    () => {
        "Record ONE beat in your session's chronology — a literal journal, not a log."
    };
}
pub(crate) use central_journal_tone;

#[cfg(test)]
pub(crate) const JOURNAL_TONE: &str = central_journal_tone!();

macro_rules! central_resume_note {
    () => {
        " High-level: what you did, what you found, what went wrong — except a resume note, left in case this run goes quiet without wrapping, which is dense and specific."
    };
}
pub(crate) use central_resume_note;

#[cfg(test)]
pub(crate) const RESUME_NOTE: &str = central_resume_note!();
