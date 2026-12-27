//! **A bot's room, counted the one way.**
//!
//! The receipt of a write, the room read and the check that admits a thought
//! all say how full a room is. They take the answer from here, which takes it
//! from [`count_room`], so none of them can count a quiet thought as live while
//! another leaves it out.

use super::*;
use jojobot_domain::log::claims::{Moment, Reads};
use jojobot_domain::memory::{RoomCount, THOUGHT_CAPACITY, count_room, thought_room};

/// A counted room, and the threshold that decided what is quiet.
pub(crate) struct RoomView {
    pub(crate) count: RoomCount,
    /// The runs a thought may go untouched, and whether the bot's own setting
    /// said so (else the default did).
    pub(crate) ages_after: usize,
    pub(crate) from_setting: bool,
}

impl RoomView {
    /// **The block a room read carries.** Sent when a thought has gone quiet or
    /// the room is over its ceiling, so a session reads either from the answer it
    /// already has. When one is quiet, it also says the call that brings it back.
    pub(crate) fn block(&self) -> serde_json::Value {
        let mut block = serde_json::json!({
            "capacity": self.count.capacity,
            "live": self.count.live.len(),
            "aged_out": self.count.aged_out.len(),
            "ages_after_runs": self.ages_after,
            "ages_after_from": if self.from_setting {
                jojobot_domain::memory::THOUGHT_AGES_AFTER_RUNS
            } else {
                "default"
            },
        });
        if self.count.over() {
            block["over"] = true.into();
        }
        if !self.count.aged_out.is_empty() {
            block["bring_back"] = "update_fact with keep: true on the address of a quiet thought \
                                   brings it back. A room already at its ceiling refuses it \
                                   until a live thought is archived."
                .into();
        }
        block
    }
}

/// **Count the room `bot` holds**, from its claims and its fields. `None` for a bot with no
/// capacity or no thought in it.
pub(crate) fn room_of(
    now: &Moment,
    bot: &EntityId,
    facts: &[Fact],
    fields: &std::collections::BTreeMap<String, String>,
) -> Option<RoomView> {
    let capacity = fields.get(THOUGHT_CAPACITY)?.trim().parse::<usize>().ok()?;
    let nominal = thought_room(facts);
    if nominal.is_empty() {
        return None;
    }
    // A thought whose history cannot be read counts as untouched, so it may age out.
    let touched = nominal.iter().filter_map(|fact| {
        let chain = Reads::claim_history_from(now, &fact.address()).ok()?;
        Some((fact.id.clone(), chain.last()?.written_at?))
    });
    let touched = touched.collect();
    let runs =
        jojobot_domain::log::sessions::run_starts(now.view().sessions, now.resolve(bot.as_str()));
    let setting = jojobot_domain::memory::ages_after_runs_setting(fields);
    let ages_after = setting.unwrap_or(jojobot_domain::memory::AGES_AFTER_RUNS);
    let starts = jojobot_domain::session::history::start_moments(&runs);
    let cutoff = jojobot_domain::memory::aging_cutoff(&starts, ages_after);
    Some(RoomView {
        count: count_room(nominal, &touched, cutoff, capacity),
        ages_after,
        from_setting: setting.is_some(),
    })
}
