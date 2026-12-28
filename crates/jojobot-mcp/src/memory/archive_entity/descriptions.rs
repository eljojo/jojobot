//! Named lessons in the served description.

macro_rules! description {
    () => {
        concat!(
            "Take an entity out of every default read — list_entities excludes it, and everything that browses rather than names a handle stops seeing it. Nothing is deleted: the entity survives, a link's far end still resolves to it, and recalling it by its own handle serves it whole, including the reason and when it was archived. TO UNDO IT send restore: true with the same handle and a reason: the entity returns to every default read, and a claim on it records when it was archived, why, and why it came back. ",
            $crate::memory::archive_entity::descriptions::central_role_gate!(),
            " A bot is archived or restored only by itself, a bot above it or a head of the chart (by the assistant too where no bot is above it); anyone else is refused and told who may.",
            " Archiving one does not free its name: a role claim at boot on an archived role object is refused until it is restored. THIS IS FOR SOMETHING THAT SHOULD NOT BE SURFACED BY DEFAULT ANY MORE — a mistaken write, one that should not have happened, somebody not relevant at all. It does not touch the entity's claims or edges, which stand exactly as recorded: archiving says the SUBJECT is out of scope, never that anything said about it was wrong. FOR A DUPLICATE THAT HOLDS CLAIMS THIS IS THE WRONG VERB: it leaves the claims on a thing no default read shows, and merge_entities is the verb that carries them to the thing it duplicates. AN ARCHIVED LOOP DROPS OUT OF overdue READS, and the read counts it in archived_excluded. Archiving something already archived comes back blocked, saying the entity is already in the state you asked for — that answer means jojobot holds what you wanted, not that nothing happened. Restoring something that is not archived says the same. A handle that names nothing comes back blocked with the nearest handles. The receipt's `changed` lists changes, or is `nothing` or `not_read`.",
        )
    };
}
pub(crate) use description;

macro_rules! central_role_gate {
    () => {
        "A role object (kind role) is archived or restored only by the bot it belongs to or a bot heading the chart; anyone else is refused and told who may."
    };
}
pub(crate) use central_role_gate;

#[cfg(test)]
pub(crate) mod pins;
