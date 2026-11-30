//! Named lessons in the served description.

macro_rules! description {
    () => {
        concat!(
            "Move a handle — a new slug, a new kind (a retype), a new parent, or any two together in one call, since the handle is one string and a retype is a rename. What follows automatically, with nothing rewritten anywhere: a mention written as @kind:slug, an edge, a reference-typed field value, every claim's own home, a journal beat and a mailbox message all keep resolving under the new handle. Every entity naming this one as its parent is repointed in the same write, and a box follows its owner to the owner's new name. What does NOT follow: a handle written as free prose that never used @kind:slug, and a thing renamed and later folded into another resolves one hop short of the survivor. A rename that moves an owner across the person line (a bot into a person, a person into a bot, or the operator out of the person kind) is refused, because a person's box is private. ",
            $crate::memory::rename_entity::descriptions::central_role_gate!(),
            " The display name stays as it was: update_entity's name changes it. `to` is always `kind:slug`, fully qualified: a bare slug is refused rather than guessed at. The destination faces the same near-miss guard a creation does: a collision with something that resembles it comes back status: blocked with candidates, liftable with override_token unless the collision is an exact handle, which can never be forced; a collision on the name alone also needs override_reason, shown beside the name. A `handle` that names nothing jojobot ever held is blocked with the nearest handles; one that named something BEFORE an earlier rename moved it is told what it is called now. The receipt's `changed` lists changes, or is `nothing` or `not_read`.",
        )
    };
}
pub(crate) use description;

macro_rules! central_role_gate {
    () => {
        "A role object (kind role) is renamed, retyped or reparented only by the bot it belongs to or a bot heading the chart; anyone else is refused and told who may."
    };
}
pub(crate) use central_role_gate;

#[cfg(test)]
pub(crate) const ROLE_GATE: &str = central_role_gate!();
