//! Named lessons in the served description.

macro_rules! description {
    () => {
        concat!(
            "Leave a message for someone who is not in this conversation. ",
            $crate::mailboxes::post_message::descriptions::central_operator_address!(),
            " A name no colleague answers to, or a colleague whose mail is missing or doubled, comes back status: blocked with nothing written, and the answer says which. A post to a folded bot goes to the bot it was folded into; the receipt's `folded` block says so. Give it a one-line `subject`, which a reader sees on a listing before opening anything. A body too long to be handed to its reader whole is refused with nothing written: split it, or put the text on a document (put_document) and send its address. To correct or withdraw a message you sent, post again to the same box with `supersedes` set to its id: the reader is handed the new one, and the old one, if unread, becomes superseded, a final state. IT ANSWERS WITH A RECEIPT, NOT THE MESSAGE: the id that list_sent shows and `supersedes` names, the state as it stands (`read` already is success), body_bytes and body_elided: true. Your body is not echoed back; list_sent with include_bodies returns it, taking no delivery. POSTING ALSO DELIVERS: mail in YOUR OWN box that no read has handed you yet rides back under your_mail, out of `new` and yours to finish. Mail an earlier read already handed you is not listed again: it is counted under your_mail.leftovers and still owed, and mail replaced before you read it is superseded, a final state, and no post or read names it; read_message returns it by id. The sender is the bot behind the `sid` you pass, never one you declare, and a sid jojobot is not holding comes back status: blocked with nothing written. The receipt's `changed` lists what moved.",
        )
    };
}
pub(crate) use description;

macro_rules! central_operator_address {
    () => {
        "`to` must come down to exactly one box jojobot can read: a bot by name or handle, or the operator by their person handle (`person:` and the slug; a first post or code request opens their box and no bot reads it back)."
    };
}
pub(crate) use central_operator_address;

#[cfg(test)]
pub(crate) const OPERATOR_ADDRESS: &str = central_operator_address!();

macro_rules! subject_contract {
    () => {
        "What this message is about, in one line — a title, not a summary.\nOptional, and worth giving: it is what a reader sees in a listing and on\na search hit before they open anything. Do NOT also repeat it as the\nbody's first line.\n\n**Validated, not styled: one plain line of unformatted text.** It is\nshown as a title rather than rendered, so a line break, a backtick or\nany other control character is refused and nothing is written — name a\ntool or a field in plain words, even though every other prose surface\nhere takes markdown. A title over 120 characters is refused rather than\ncut, because shortening your own title is yours to do. Carries\n`@kind:slug` mentions exactly as `body` does."
    };
}
pub(crate) use subject_contract;

#[cfg(test)]
pub(crate) const SUBJECT_CONTRACT: &str = subject_contract!();

macro_rules! quote_operator {
    () => {
        "The message itself. Prose: paragraphs are fine.\n\nWrite `@kind:slug` to link to something that already exists, e.g.\n`@person:milhouse`, or `@<collection>/<N>` for its numbered member.\nMissing numbers are kept as written and marked unresolved on read; links keep the\nname that does not move and serve today's handle, even after a rename. Text inside\nbackticks or a fenced block is literal, kept as written and never becomes a link.\n\nTo quote the operator, write the address of the claim that holds their\nwords, `@kind:slug#fN`: jojobot writes those words in beside it, and\nrefuses a claim they did not say themselves."
    };
}
pub(crate) use quote_operator;

#[cfg(test)]
pub(crate) const QUOTE_OPERATOR: &str = quote_operator!();
