//! Shared argument definitions, expanded into each tool's own schema.

macro_rules! sid_clause {
    (read) => {
        concat!($crate::arguments::clauses::sid_clause!(), " Reads are attributed, never journalled.")
    };
    () => {
        "Your session id, exactly as the boot door returned it from start_here; pass it on every call, reads included, to identify the bot asking."
    };
}
pub(crate) use sid_clause;

macro_rules! request_id_clause {
    () => {
        "A name of your choosing for this write, up to 128 bytes; send it on the first call of the write, because a call sent without one cannot be repeated safely. It needs a `sid`; reuse it for the same call after a lost reply or partial failure so landed parts are not written again; a completed write returns its first receipt marked repeat, and a call that wrote nothing spends no id."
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
        "The size of a page: at most this many items, counting what offset counts; the answer ceiling can make a page shorter, so a short page alone does not mean the end; the answer names how to read on."
    };
}
pub(crate) use limit_clause;

macro_rules! offset_clause {
    () => {
        "How many items you have already read, starting at 0 by default; repeat the same call with the `offset` the answer names to read on."
    };
}
pub(crate) use offset_clause;
