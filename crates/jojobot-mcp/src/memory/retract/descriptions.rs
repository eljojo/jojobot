//! Named lessons in this verb's served description.

macro_rules! description {
    () => {
        concat!(
            "Take back a claim — one way, never reversed, and a deliberate act rather than a ",
            "flag on an edit. ",
            $crate::memory::clauses::claim_change_rule!(),
            " Nothing is removed: the claim keeps its address, its words and its place and is",
            " marked archived, and beside it lands a dated claim of the retraction itself, ",
            "naming what it takes back and the reason if you give one. The two read as one ",
            "story. The receipt names the keys the thing lost under left_the_thing. recall ",
            "returns claims of every status unless you ask it for one, so a retracted claim ",
            "is out of a default search, not out of a recall. Nothing edits an archived ",
            "claim, a status flip back included, so if you are unsure, capture what is so now",
            " instead. A refusal is an answer with status: blocked and nothing written. ",
            "Retracting a retraction is refused: it is the last word on what it takes back. ",
            "Retracting a claim that is already archived is refused too, and says so, because",
            " the state you asked for is the state jojobot holds. An address that names no ",
            "claim is refused with the addresses that do exist. The receipt's `changed` lists",
            " changes, or is `nothing` or `not_read`.",
        )
    };
}
pub(crate) use description;
