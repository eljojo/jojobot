//! Shared argument definitions, expanded into each tool's own schema.

macro_rules! sid_clause {
    () => {
        "Your session id from start_here; pass it on every call, reads included, to identify the bot asking; reads are attributed, never journalled."
    };
}
pub(crate) use sid_clause;

macro_rules! request_id_clause {
    () => {
        "A name of your choosing for this write, up to 128 bytes; send it on the first call with sid, then reuse it for the same call after a lost reply or partial failure so landed parts are not written again; a completed write returns its first receipt marked repeat, and a call that wrote nothing spends no id."
    };
}
pub(crate) use request_id_clause;

macro_rules! reship_clause {
    () => {
        "Send true to be served in full what you already hold; an unchanged entity or claim served earlier in this session otherwise comes back as its handle or address alone."
    };
}
pub(crate) use reship_clause;

macro_rules! limit_clause {
    () => {
        "The size of a page, counting what offset counts; the answer ceiling can return fewer items, and the answer names how to read on."
    };
}
pub(crate) use limit_clause;

macro_rules! offset_clause {
    () => {
        "How many items you have already read, starting at 0 by default; repeat the same call with the returned continuation to read on."
    };
}
pub(crate) use offset_clause;
