//! What only the cases call.

use super::*;

/// **Place a new entry where the caller asked, and say what to write.** The same
/// placement a move makes, against the order the list reads now, so a new entry
/// goes behind the entry it names or at the end the list reads, and a done or
/// dropped entry holds no place to follow. `list` is the list's handle.
pub fn place_new(
    facts: &[Fact],
    setting: Setting,
    list: &super::EntityId,
    placement: &Placement,
) -> Result<Moved, PlaceError> {
    place_new_many(facts, setting, list, placement, 1).map(|mut places| places.remove(0))
}

/// **The state an entry reads as once this act is its newest tick**, on a list
/// with this setting. What a batch of ticks folds over the states a list reads,
/// so each tick of the batch is judged against the list as the ticks before it
/// leave it. [`view`] computes the same state from the ticks themselves, and a
/// case holds the two together.
pub fn state_after(setting: Setting, act: Act) -> &'static str {
    match (act, setting) {
        (Act::Done, Setting::Back) | (Act::Rotated, _) | (Act::Undone, _) => OPEN,
        (Act::Done, _) => DONE,
        (Act::Dropped, _) => DROPPED,
    }
}
