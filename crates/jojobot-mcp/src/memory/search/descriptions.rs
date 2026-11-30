//! Named clauses in this verb.

macro_rules! description {
    () => {
        concat!(
            "The front door — use it first, and any time you do not already hold the exact handle or address. One ranked list over entities, claims, free prose AND mail you sent or in your own box and every bot's box below you on the reports_to chain (other mail above or beside you and the operator's box are excluded). `query` matches by stem, needing ",
            $crate::memory::search::descriptions::matching_threshold!(),
            " its terms, rounded up. It is optional when a filter narrows: kind, status (unset: active claims, then archived ones ranked below them, retracted ones left out; `active` is current truth only; `archived` reads the archive, retracted claims too), provenance, standing (`open` asks which claims are still in doubt), subject, edge {shape, object}, answers_type or fits_type (one of the two, never both; prefer answers_type, which names each thing's gaps). A call with neither a query nor one of those filters is refused, and include_mail is not a filter. kind + edge walks typed edges. A claim carries its matching passage and update_fact address; see details and include_links for more. A message hit carries its box, state (new, read or processed), sender and the id read_message takes, plus a snippet; section hits come grouped with a document block. MAIL IS OPT-IN: pass include_mail: true to search messages too. Read the `mail` and `memory` fields of the answer: searched: false means nothing there was searched, not the same as nothing matching; a `note` says which case. AN ANSWER IS CUT AT THE CEILING, never mid-hit: not_shown says how many it left out and the offset that returns them. Notes name default exclusions (left_out), what an empty search looked through (searched), and a page past the last hit (past_the_end). With sid, each note is taught once per session; anonymous searches keep their notes. A bot with setting_token_saving=on has a smaller optional-layer budget; results stay whole. Off is the default. If the setting cannot be read, the normal mode is served with a note. See each argument for details.",
        )
    };
}
pub(crate) use description;

macro_rules! matching_threshold {
    () => {
        "at least half"
    };
}
pub(crate) use matching_threshold;

#[cfg(test)]
pub(crate) const MATCHING_THRESHOLD: &str = matching_threshold!();
