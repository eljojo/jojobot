//! **The run a stored record names** (rule 498). A write keeps the run's public
//! name in its session. A run the boot minted has its name for its card id, so
//! a lookup by id finds it. A run from before the boot minted names has a card id
//! that is not its name, so the same lookup misses it and the record would name
//! no run. [`find_among`] is the one lookup every caller uses: by id, else by name.

/// **The run `stored` names among summaries already read**: a card id first, then a
/// public name. A reader that holds a bot's runs asks
/// them this, so the rule has one owner.
pub fn find_among<'a>(
    summaries: &'a [crate::log::sessions::Summary],
    stored: &str,
) -> Option<&'a crate::log::sessions::Summary> {
    summaries
        .iter()
        .find(|summary| summary.id.0 == stored)
        .or_else(|| {
            summaries
                .iter()
                .filter(|summary| summary.sid.as_deref() == Some(stored))
                .max_by_key(|summary| summary.started_at)
        })
}
