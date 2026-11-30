//! Named lessons in this verb's served description.

macro_rules! poll_owes_nothing {
    () => {
        concat!(
            "ONLY CHECKING WHETHER ANYTHING IS WAITING? Pass counts_only: true: you get the ",
            "per-state counts and the unreadable report, nothing moves out of `new` and ",
            "nothing becomes yours to finish, so a poll that finds an empty box costs nothing",
            " and owes nothing.",
        )
    };
}
pub(crate) use poll_owes_nothing;

#[cfg(test)]
pub(crate) const POLL_OWES_NOTHING: &str = poll_owes_nothing!();

macro_rules! description {
    () => {
        concat!(
            "Take delivery of everything unprocessed in YOUR OWN mailbox, oldest first, ",
            "moving each message from `new` to `read`. There is no peek: reading IS taking ",
            "delivery, and every message delivered is yours to finish — act on it, then call ",
            "mark_processed. WHICH BOX IS NOT AN ARGUMENT: the `sid` says which bot is ",
            "asking, and a bot reads the box it owns. To reach another box, post_message. ",
            $crate::mailboxes::read_mailbox::descriptions::poll_owes_nothing!(),
            " By default you get the messages nobody has taken yet, whole. Messages a ",
            "previous read already handed you are LEFTOVERS, still owed: they are counted ",
            "under `leftovers` with the five oldest ids (`ids_left_out` counts the rest) and ",
            "not shipped again, read_message returns one by id, and new_only: false returns ",
            "every message whole, flagged seen_before (the read for a crash that lost what it",
            " was given). Either way it changes what is shipped, never what is owed. The ",
            "answer stops at the ceiling and takes every message anyway: a body that does not",
            " fit is flagged body_elided, and a message that does not fit even so is named ",
            "under not_shown. No box to open comes back status: blocked and delivers nothing.",
            " Reading your own box with your own sid, a poll included, renews a role claim ",
            "your session holds, so a session that only polls does not go stale. Mail its ",
            "sender replaced before anyone read it is superseded, a final state like ",
            "processed: it is never delivered or listed, the counts carry it under superseded",
            " beside new, and read_message returns it by id, naming what replaced it. Mail ",
            "from the sender `jojobot` is a release note, which lists what a deploy changed: ",
            "act on it and mark it processed like any other. `jojobot` has no box, so a post ",
            "to it is refused and writes nothing. An empty delivery names what it looked ",
            "through, as searched.",
        )
    };
}
pub(crate) use description;
