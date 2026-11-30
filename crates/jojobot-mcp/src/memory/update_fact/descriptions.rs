//! Named lessons in the arguments served by update_fact.

macro_rules! confirmation_is_trusted {
    () => {
        "The flag is trusted, not checked: nothing verifies that the operator said\nyes."
    };
}
pub(crate) use confirmation_is_trusted;

#[cfg(test)]
pub(crate) const CONFIRMATION_IS_TRUSTED: &str = confirmation_is_trusted!();

macro_rules! description {
    () => {
        concat!(
            "Edit one addressed claim in place — fix the source, never an addendum. It ",
            "changes `content`, `details`, `recorded_at` (the day the claim was MADE, never ",
            "the day you call), `status`, `provenance`, `standing`, `fields`, `sets`, ",
            "`stands_for` and the claim's edge. ",
            $crate::memory::clauses::claim_change_rule!(),
            " A rewrite keeps every earlier wording readable (recall with history_record: the",
            " address), so a claim you disagree with is safe to correct, except testimony ",
            "from an earlier session or an app's claim: TESTIMONY IS REWRITTEN IN PLACE ONLY ",
            "BY THE SESSION THAT WROTE IT, and any other is archived and replaced, with ",
            "derived_from naming the archived claim. Two moves are gated: anything to ",
            "testimony needs confirmed_by_user; open to settled needs a `receipt` (`check` or",
            " `confirmed`), which leaves provenance alone. A call naming no change is ",
            "refused; keep: true alone touches it. expected_revision (recall's ",
            "revision_count): a stale edit is refused with retry. find, replace, field ",
            "(content or details): change one span, if find occurs once. Naming an own key in",
            " `sets` moves it. An unknown address is blocked with candidates. `sets_add` and ",
            "`sets_remove` change a list key by its items. `after` moves a list entry ",
            "(`first`, `last`, an address) or a section. ",
            $crate::memory::clauses::receipt_read_back!(),
            "; `changed` lists what moved.",
        )
    };
}
pub(crate) use description;

macro_rules! status {
    () => {
        concat!(
            "`active` or `archived`. ",
            $crate::memory::clauses::claim_change_rule!(),
            " Rewriting `content` into its own denial (\"the club\ndoes NOT meet on Tuesdays\" ",
            "replacing \"the club meets on Tuesdays\") leaves a\nsentence about what is not so ",
            "where a claim about what is true belongs. A\nnegative stays an ordinary claim ",
            "when it is not correcting anything: \"the guest\ndid not attend\" stands on its ",
            "own, written with `capture` like any other\nclaim. The receipt of an archive ",
            "names the keys the thing lost, under\n`left_the_thing`.",
        )
    };
}
pub(crate) use status;
