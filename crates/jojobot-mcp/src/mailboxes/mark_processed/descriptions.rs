//! Named lessons in this verb's served description.

macro_rules! crash_contract {
    () => {
        concat!(
            "THE CRASH CONTRACT: call this ONLY AFTER you have acted on the message. Mark ",
            "first and then fail, and the message is gone from every future delivery with ",
            "nobody the wiser; act first and crash before marking, and the next read_mailbox ",
            "hands it back as a leftover — recoverable.",
        )
    };
}
pub(crate) use crash_contract;

#[cfg(test)]
pub(crate) const CRASH_CONTRACT: &str = crash_contract!();

macro_rules! reading_is_acting {
    () => {
        concat!(
            "When a message asks nothing of you, READING IT IS THE ACTING: process it with a ",
            "note and move on.",
        )
    };
}
pub(crate) use reading_is_acting;

#[cfg(test)]
pub(crate) const READING_IS_ACTING: &str = reading_is_acting!();

macro_rules! description {
    () => {
        concat!(
            "Retire a message once it has been handled — terminal, an archive, never a ",
            "deletion — optionally recording the outcome in `notes`. ",
            $crate::mailboxes::mark_processed::descriptions::crash_contract!(),
            " A FAILURE IS DATA, NOT A STATE: record it in notes (and reply with a new ",
            "message if someone needs to know); there is no failed status, because a message ",
            "whose handling failed has still been handled. ",
            $crate::mailboxes::mark_processed::descriptions::reading_is_acting!(),
            " A message can be processed straight from `new`. TO CLOSE MANY AT ONCE send ",
            "`message_ids` instead of `message_id`; its description says how a refusal and a ",
            "failure part-way read. A reply you post with in_reply_to closes the message it ",
            "answers only in your own box. The answer confirms the move (for many: processed,",
            " ids, already_processed, notes) without echoing the body, which read_message ",
            "returns unchanged for a processed message. A superseded message is final: ",
            "nothing is written, none is counted processed, and `message_ids` names it under ",
            "`superseded`. A refusal is an answer with status: blocked and nothing written, ",
            "in three kinds: an id that names nothing (use one read_mailbox or post_message ",
            "handed you); an item jojobot cannot read, which says why (no retry helps: a ",
            "person has to repair it, and until then treat what it carried as unhandled and ",
            "say so); and a message that is not yours to retire — one in another bot's box, ",
            "or in the operator's, which no bot reads. TO QUARANTINE A MESSAGE INSTEAD OF ",
            "RETIRING IT — a decision, not damage — pass `quarantine` with your reason and ",
            "leave `notes` unset; there is no verb that lifts a quarantine. The receipt's ",
            "`changed` lists changes, or is `nothing` or `not_read`.",
        )
    };
}
pub(crate) use description;
