//! Named lessons in the served description.

macro_rules! description {
    () => {
        concat!(
            "Merge a duplicate into the thing it duplicates — the repair for one thing named twice. A deliberate act rather than a flag on an edit, because there is no way back. The survivor answers for the duplicate's claims, the edges drawn at it, the history under its keys, and its names, listed as `foldedNames`; its prose stays behind. A dated claim of the merge lands beside them. NOTHING IS DELETED: the duplicate's handle keeps answering, so a handle written down anywhere still resolves, but a recall of it comes back with status merged, names the survivor in merged_into and holds nothing of its own. It does not answer as the survivor: recall the survivor to read everything. USE IT WHEN TWO HANDLES ARE ONE THING. It does not ask whether they really are: that is your judgement, so putting two unrelated things together is allowed and is recorded exactly as legibly. If you are unsure, read both with recall first. THE SURVIVOR SERVES THE DUPLICATE'S CLAIMS UNDER ITS OWN HANDLE, each under a new address. An address you were holding for one of them still names it: update_fact, retract and recall with history_record act on the claim where it is now. The answer's claims_moved counts the claims the survivor serves under its own handle now. TWO DOCUMENTS MERGE INTO ONE: the duplicate's sections follow the survivor's last. A document and a thing do not merge. ",
            $crate::memory::merge_entities::descriptions::central_role_gate!(),
            " The receipt's `changed` lists changes, or is `nothing` or `not_read`.",
        )
    };
}
pub(crate) use description;

macro_rules! central_role_gate {
    () => {
        "A refusal is status: blocked with nothing moved, and the answer says why and who may; among them: one handle named as both sides; a thing folded into its own descendant; a handle already merged away; a role object merged by anyone but its owner or a bot heading the chart; a thought room or thought ceiling the merge would break; a number the merge would lose; or a result that could not be read back whole in one answer."
    };
}
pub(crate) use central_role_gate;

#[cfg(test)]
pub(crate) const ROLE_GATE: &str = central_role_gate!();

macro_rules! central_merge_own_thought {
    () => {
        "the survivor's own bot wrote"
    };
}
pub(crate) use central_merge_own_thought;

#[cfg(test)]
pub(crate) const MERGE_OWN_THOUGHT: &str = central_merge_own_thought!();

macro_rules! central_merge_no_seat {
    () => {
        "takes no seat"
    };
}
pub(crate) use central_merge_no_seat;

#[cfg(test)]
pub(crate) const MERGE_NO_SEAT: &str = central_merge_no_seat!();

macro_rules! duplicate {
    () => {
        concat!(
            "**The handle that stops being a thing of its own** — the duplicate.\nThe survivor answers for everything it holds, and the handle itself goes\non resolving.\n\nA handle already merged away is refused, and the answer names the handle\nto use instead. A role object (kind role), on either side, is merged only\nby the bot it belongs to or a bot heading the chart, and the answer tells\nyou who may.\n\nA merge into your own bot is refused when the duplicate carries a key a bot\ncannot set about itself (thought_capacity, thought_body_cap,\nthought_ages_after_runs, record_capacity, rule_seats, claims_role,\nreports_to), because the merge would set it on you: have a different\nidentity merge it, or archive the claim that sets the key on the duplicate\nfirst, with update_fact and status archived (taking the key off with\nclear_fields is not enough: the merge reads what the duplicate wrote). A connection claim ",
            $crate::memory::merge_entities::descriptions::central_merge_own_thought!(),
            " counts\nas its thought, and a claim another bot wrote arrives as an ordinary claim\nthat ",
            $crate::memory::merge_entities::descriptions::central_merge_no_seat!(),
            ". A merge that would leave a room over its capacity\n(every thought that counts is held, none ages out), or bring a thought over\nits body cap, is refused with nothing moved: archive thoughts, or shorten\nthe one named, with update_fact, then merge again.",
        )
    };
}
pub(crate) use duplicate;
