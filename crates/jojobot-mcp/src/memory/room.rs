//! **What a read says of a bot's room.** What counts in it is the memory's to say
//! ([`Room`]), so a read, a receipt and the check that admits a thought cannot count it two ways.

use jojobot_domain::log::{ObjectId, claims::Moment, claims::Room};
use jojobot_domain::memory::{AGES_AFTER_RUNS, THOUGHT_AGES_AFTER_RUNS};

/// **The block a room read carries.** Sent when a thought has gone quiet or
/// the room is over its ceiling, so a session reads either from the answer it
/// already has. When one is quiet, it also says the call that brings it back.
pub(crate) fn block(now: &Moment, bot: &ObjectId, room: &Room) -> Option<serde_json::Value> {
    if room.quiet.is_empty() && !room.over() {
        return None;
    }
    let own = now.limit(bot, THOUGHT_AGES_AFTER_RUNS, 1);
    let mut block = serde_json::json!({
        "capacity": room.limit,
        "live": room.live.len(),
        "aged_out": room.quiet.len(),
        "ages_after_runs": own.unwrap_or(AGES_AFTER_RUNS),
        "ages_after_from": own.map_or("default", |_| THOUGHT_AGES_AFTER_RUNS),
    });
    if room.over() {
        block["over"] = true.into();
    }
    if !room.quiet.is_empty() {
        block["bring_back"] = "update_fact with keep: true on the address of a quiet thought \
                               brings it back. A room already at its ceiling refuses it \
                               until a live thought is archived."
            .into();
    }
    Some(block)
}
