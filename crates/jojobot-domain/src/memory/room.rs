//! The thought room of a bot: what counts toward its capacity, what has aged out, and the refusals at its ceiling.

use super::seats::ORGANIZING_POINTER;
use super::*;

/// **A thought over the cap of the thing that holds it**: its words and its details are `len`
/// characters together.
pub fn thought_too_long(home: &EntityId, len: usize, cap: usize) -> Box<Declined> {
    let say = format!(
        "'{home}' holds a thought whose content and details are {len} characters together, over \
         its cap of {cap}. Capture the substance onto the thing it points at, and send the thought \
         again as a pointer at or under {cap} characters. A thought that already stands is \
         shortened in place with update_fact, except over another session's testimony; or archive \
         it (status: archived) and capture the pointer with the old one as its derived_from. \
         {CAP_IS_DELIBERATE}"
    );
    decline("ThoughtTooLong", home, say)
}

/// Why a thought's cap does not move.
pub const CAP_IS_DELIBERATE: &str = "The cap is deliberate, because a thought is a pointer: do \
    not ask for a bigger cap or spread the text over several thoughts";

/// What a room that must give up `archive` thoughts first says.
pub fn make_room(subject: &EntityId, capacity: usize, archive: usize) -> String {
    match capacity {
        0 => format!(
            "The room has a capacity of 0, so there is none to give up: a different identity has \
             to give '{subject}' a thought_capacity above 0 first. Ask another bot, or the \
             operator, then send this call again."
        ),
        _ => format!(
            "Archive {archive} of the thoughts above with update_fact (status: archived, and \
             details saying why it no longer earns its slot), then send this call again."
        ),
    }
}

/// **A full room takes no thought until one is given up.** Nothing is pushed out unasked: the
/// room rides on the refusal, so choosing costs no second read. An edit names no drop and borrows
/// nothing, and a room that a borrow left over its capacity lends nothing more.
pub fn room_is_full(
    subject: &EntityId,
    room: Vec<Fact>,
    capacity: usize,
    aged_out: usize,
    edit: bool,
    borrow: bool,
) -> Box<Declined> {
    let (live, archive) = (room.len(), room.len() + 1 - capacity);
    let must = edit || live > capacity;
    let mut way = match must || capacity == 0 {
        true => make_room(subject, capacity, archive),
        false => "Send this call again naming drop (one of the addresses above) and drop_because \
                  (why it no longer earns its slot), or let this one go unwritten for now."
            .to_string(),
    };
    if borrow && !edit && live > capacity {
        way += " A borrow is not on offer while the room is over its capacity.";
    }
    way += match (edit, live == capacity) {
        (false, true) => " Or, once and only once, borrow: true lands this one over the ceiling.",
        (true, true) if capacity > 0 => {
            " Or write this thought through capture, which can give one up as it writes this one."
        }
        _ => "",
    };
    if capacity > 0 {
        way += " The room's size is deliberate: choosing what to give up is the work.";
    }
    let say =
        format!("'{subject}'s room already holds {live} of {capacity}. {way} {ORGANIZING_POINTER}");
    let mut refused = decline("RoomFull", subject, say)
        .showing("room", Shown::Claims(room))
        .showing("aged_out", Shown::Count(aged_out));
    if must && capacity > 0 {
        refused = refused.showing("archive_needed", Shown::Count(archive));
    }
    refused
}

/// **A role's holder and claim moment are the claim's to write, never an
/// ordinary capture or edit's.**
///
/// Checked against a set of field KEYS rather than a `NewFact`/`FactPatch`,
/// so the same call covers a write naming them (`fields`) and a write
/// dropping them (`clear_fields`) alike — the two halves of the same
/// mistake.
///
/// On a role object, the keys `holder` and `claimed_at` are the role's own; the
/// role is named by the object's handle. The same keys on anything else are
/// ordinary, and so are the `role/<role>/...` keys an older build kept on a bot:
/// no start leaves one, and nothing reads one as a lease. The agent key and a
/// watcher's marks on a role object are plain keys and are not caught.
///
/// The claim path (`orientation::orient::decide_role_claim`) and the
/// renewal path write these fields in the turn a call decides,
/// never through this call — it guards the ordinary, caller-facing surface
/// only.
pub fn refuses_role_fields<'a>(
    subject: &EntityId,
    keys: impl IntoIterator<Item = &'a String>,
) -> Option<MemoryError> {
    let role = role_named_by(subject)?;
    keys.into_iter()
        .find(|key| *key == crate::session::ROLE_HOLDER || *key == crate::session::ROLE_CLAIMED_AT)
        .map(|key| {
            let say = format!(
                "'{key}' is a role's lease field. Claim the {role} role with \
                 start_here's claim argument, or let whoever holds it now renew it"
            );
            decline("RoleFieldGuarded", key, say).into()
        })
}

/// Whether an edge is the one a thought draws. A bot's claim that draws it is its thought, unless
/// another bot wrote the claim; either way it is no rule of the bot.
pub fn is_connection(edge: Option<&Edge>) -> bool {
    edge.is_some_and(|edge| edge.shape == EdgeShape::Connection)
}

/// **Which claims on a bot are rules currently binding it** — active and drawing
/// no `connection` edge, so another bot's connection claim is neither this bot's
/// rule nor its thought.
pub fn rules_in_force(recalled: &[Fact]) -> Vec<Fact> {
    recalled
        .iter()
        // Engine bookkeeping shares the bot's records, never its rules.
        .filter(|rule| review::is_rule(rule))
        .cloned()
        .collect()
}

/// **The one route that changes a rule's star.** `starred` describes its
/// claim and never folds onto the bot, so `update_entity`, which writes only a
/// thing's keys, cannot reach it. Every message that tells a caller to star or
/// unstar a rule says this, so the route is spelled once.
pub const STAR_ROUTE: &str = "A star is changed with update_fact on the rule's address and \
    fields {starred: \"true\"} or {starred: \"false\"}; update_entity cannot, because starred \
    stays on its claim.";

/// **How many runs a bot's own thought may go untouched before it ages out
/// of the room a capacity write counts against, when the bot carries no
/// setting of its own.**
///
/// The default is twenty: the PM decided it on 10-04 and the decision stands.
pub const AGES_AFTER_RUNS: usize = 20;
