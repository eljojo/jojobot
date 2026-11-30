//! Named lessons in the served wrap description.

macro_rules! second_wrap_answer {
    () => {
        "A second wrap's answer carries no `wrap_code`."
    };
}
pub(crate) use second_wrap_answer;

#[cfg(test)]
pub(crate) const SECOND_WRAP_ANSWER: &str = second_wrap_answer!();

macro_rules! description {
    () => {
        concat!(
            "End your session and tell its story. Two things happen together: the story is recorded in your chronology as its final entry, and the session moves to `wrapped` — terminal both ways: nothing appends to it or reopens it except through the wrap_code below, and a later journal, amend_journal or wrap_session on that id comes back blocked unless its wrap window is open. A retried wrap finishes the first one. The next boot of this identity is handed the story as the handover, so it is not private. A session that stops without wrapping is not lost: the next boot sweeps it to `abandoned` after a day (two stated days if it states them) and offers it back to resume for {{offer}}; its story was never told. Wrapping is also how you ",
            $crate::session::wrap_session::descriptions::central_rotate_anchor!(),
            " a long run (wrap, then a NEW runtime agent boots fresh) and how work moves to another agent NOW: the wrap frees your role at once (a role still held is in the answer's `roles`, with `held_until` and the reason), and the next agent boots fresh and reads your story. A wrap ends every voucher your run holds, and so does picking a run up by name with start_here's resume; a session that needs one again asks for a code with start_here's ask_for_code. ",
            $crate::session::wrap_session::descriptions::central_resume_note!(),
            " THE FIRST WRAP ALSO HANDS BACK A `wrap_code`: start_here with it as resume reopens the run for {{wrap}} hours as a normal session, any write and the closing story included, with no second wrap needed; a second wrap or a newer run ends it early. ",
            $crate::session::wrap_session::descriptions::second_wrap_answer!(),
            " THE ANSWER IS A RECEIPT: it omits the story; the chronology it hands back is the newest of the record, story included (`entry_count` is the whole length; `chronology_elided` and `entries_omitted` say how much is not here, and nothing was dropped). `closing_focus` holds the focus, unless the story repeats it. The receipt's `changed` lists changes, or is `nothing` or `not_read`. Pass your `sid`.",
        )
    };
}
pub(crate) use description;

macro_rules! central_resume_note {
    () => {
        "A resume note in `journal` is for a run that goes quiet; it is picked up by name once the lease has passed, and a key never travels."
    };
}
pub(crate) use central_resume_note;

#[cfg(test)]
pub(crate) const RESUME_NOTE: &str = central_resume_note!();

macro_rules! central_rotate_anchor {
    () => {
        "ROTATE"
    };
}
pub(crate) use central_rotate_anchor;

#[cfg(test)]
pub(crate) const ROTATE_ANCHOR: &str = central_rotate_anchor!();
