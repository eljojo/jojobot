//! **The defining clauses shared by memory verbs.**
//!
//! `capture` and `update_fact` both take `stale_after` and `happened_at`, and
//! each described them in its own words, which drifted. The clause that
//! DEFINES the argument is written here once and spliced into both. **Only the
//! definition is shared**: what a verb teaches around it (when to leave the day
//! off, what learning it late means) stays in that verb's own description.
//!
//! A clause is a macro that expands to a string literal, so `concat!` can splice
//! it into an argument's `#[schemars(description = ...)]` attribute; an argument
//! written as a doc comment cannot take a spliced text. The const beside each
//! macro is the same text for a test to name.

/// The defining clause of `stale_after`.
macro_rules! stale_after_clause {
    () => {
        concat!(
            "**The day after which this reading stops being good**, `YYYY-MM-DD`.\n\n",
            "It is a claim about jojobot's knowledge, not the world: a\n",
            "pass that runs out on a date is a claim about the world and belongs in\n",
            "the content. Past the day a read SAYS SO and **nothing else happens**:\n",
            "no sweep, no reminder, nobody is coming to check it."
        )
    };
}
pub(crate) use stale_after_clause;

/// The defining clause of `happened_at`.
macro_rules! happened_at_clause {
    () => {
        concat!(
            "**The day the thing this claim is about HAPPENED**, `YYYY-MM-DD` \u{2014}\n",
            "a different question from `recorded_at`, which is about the claim."
        )
    };
}
pub(crate) use happened_at_clause;

/// [`stale_after_clause!`] as a value, for a test to name.
#[cfg(test)]
pub(crate) const STALE_AFTER_CLAUSE: &str = stale_after_clause!();

/// [`happened_at_clause!`] as a value, for a test to name.
#[cfg(test)]
pub(crate) const HAPPENED_AT_CLAUSE: &str = happened_at_clause!();

/// The one rule for changing or taking back a claim, at every decision point.
macro_rules! claim_change_rule {
    () => {
        concat!(
            "ARCHIVE, RETRACT OR REWRITE — one rule, stated the same in update_fact, its ",
            "status argument and retract. A claim that was true and has changed, or that was ",
            "never true: archive it with update_fact (status: archived, the reason in ",
            "details) and capture the replacement, naming the old claim in derived_from. A ",
            "claim about a past EVENT that turned out never to have happened: retract it, ",
            "which also leaves a dated claim of the retraction. A mistyped or reworded claim:",
            " rewrite it. Archiving and retracting are one-way for a claim: nothing edits an ",
            "archived claim, status included, so there is no un-archive (an archived ENTITY ",
            "comes back with restore: true).",
        )
    };
}
pub(crate) use claim_change_rule;

#[cfg(test)]
pub(crate) const CLAIM_CHANGE_RULE: &str = claim_change_rule!();

/// A receipt reports the write returned by the store, not a verified world fact.
macro_rules! receipt_read_back {
    () => {
        "The receipt is read back from the store"
    };
}
pub(crate) use receipt_read_back;

#[cfg(test)]
pub(crate) const RECEIPT_READ_BACK: &str = receipt_read_back!();
