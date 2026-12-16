//! **Where something went when its thing was merged away.**
//!
//! A merge gives each claim of the folded thing an address under the survivor,
//! and the merge event keeps the map. A survivor can be merged in its turn, so
//! an address from before the first merge is followed through every event that
//! moved it. **That walk is one rule, and every store applies it through this
//! module**: the store supplies the events that moved an address from where the
//! walk stands, and the walk decides which of them counts, when to stop and what
//! the answer is. A store that walked on its own would drift from the others.
//!
//! **Two questions, two walks.** [`follow_claim`] answers where a CLAIM ADDRESS
//! went. [`follow_thing`] answers where a THING went: the survivor a handle, a
//! pointer, a parent or a manager ended at. [`folded_into_walk`] asks the other
//! way, for every thing that was folded into one. No count of merges ends any of them; only a
//! repeat does, and a repeat is a [`MergeLoop`] every caller turns into the same
//! error.

use std::collections::HashSet;
use std::hash::Hash;

use super::{EntityId, FactId, MergeEvent};

/// **Merge events that lead back to where they began.** A merge cannot fold a
/// thing into itself, so none made here closes a loop; a store edited by hand
/// can. A walk that meets one stops and says so, because ending at any address on
/// the loop would serve a claim, a pointer or a manager at a place nobody put it.
/// The loop names the things in it, in the order the walk met them, so a person
/// can find the damage. Every store turns this one value into its one error,
/// [`MemoryError::StoredDamage`](super::MemoryError::StoredDamage).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("the merge events in the store lead back to where they began: {}", things.join(", "))]
pub struct MergeLoop {
    /// The things (or the claim addresses) the loop passes through, in the order
    /// the walk met them, as the store keys them.
    pub things: Vec<String>,
}

impl From<MergeLoop> for super::MemoryError {
    fn from(looped: MergeLoop) -> Self {
        super::MemoryError::StoredDamage {
            things: Vec::new(),
            what: looped.to_string(),
        }
    }
}

/// **One event that moved the claim the walk stands at**: the key it went to and
/// the id it was given there. `order` is the event's place among all merges, so
/// that the later of two events can be told from the earlier one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaimMove<K> {
    pub order: u64,
    pub survivor: K,
    pub survivor_id: FactId,
}

/// **Where a claim address went**, through every merge event that moved it.
/// `moved_from` answers the events that moved one address. The newest event wins:
/// a thing is merged once, and a store that holds two events for one address holds
/// the later merge's account of where it went. `None` when no event moved the
/// address, which is every address on a thing nobody merged and every address on a
/// thing merged before events were kept.
///
/// **No count of merges ends the walk; only an address it has already stood at
/// does.** A chain of merges has no length past which a claim is lost. A store
/// edited by hand can hold events that lead back to where they began: the walk
/// then answers [`MergeLoop`], naming the addresses on the loop.
pub fn follow_claim<K: Clone + Eq + Hash + std::fmt::Display, E: From<MergeLoop>>(
    home: K,
    local: FactId,
    mut moved_from: impl FnMut(&K, &FactId) -> Result<Vec<ClaimMove<K>>, E>,
) -> Result<Option<(K, FactId)>, E> {
    let mut passed = HashSet::from([(home.clone(), local.clone())]);
    let mut path = vec![(home, local)];
    loop {
        let (home, local) = path.last().expect("a walk holds its start");
        let candidates = moved_from(home, local)?;
        let Some(newest) = candidates.into_iter().max_by_key(|m| m.order) else {
            return Ok((path.len() > 1).then(|| path.swap_remove(path.len() - 1)));
        };
        let next = (newest.survivor, newest.survivor_id);
        if !passed.insert(next.clone()) {
            return Err(looped(&path, &next, |(home, local)| format!("{home}#{local}")).into());
        }
        path.push(next);
    }
}

/// **The survivor a THING ended at**: a handle, a pointer, a parent or a manager that
/// names a folded thing is served as the survivor, through a survivor that was folded
/// in its turn. `survivor_of` answers the survivor of one thing, `None` when nothing
/// folded it. The start when nothing folded it. Only a thing the walk has already
/// stood at ends it early, as a [`MergeLoop`].
pub fn follow_thing<K: Clone + Eq + Hash + std::fmt::Display, E: From<MergeLoop>>(
    start: K,
    mut survivor_of: impl FnMut(&K) -> Result<Option<K>, E>,
) -> Result<K, E> {
    let mut passed = HashSet::from([start.clone()]);
    let mut path = vec![start];
    loop {
        let Some(next) = survivor_of(path.last().expect("a walk holds its start"))? else {
            return Ok(path.swap_remove(path.len() - 1));
        };
        if !passed.insert(next.clone()) {
            return Err(looped(&path, &next, ToString::to_string).into());
        }
        path.push(next);
    }
}

/// The [`MergeLoop`] a walk met: the steps of its path from the one it came back to.
fn looped<T: PartialEq>(path: &[T], back_to: &T, named: impl Fn(&T) -> String) -> MergeLoop {
    let from = path.iter().position(|held| held == back_to).unwrap_or(0);
    MergeLoop {
        things: path[from..].iter().map(named).collect(),
    }
}

/// **The events that moved one claim address**, from a store that holds its merge
/// events whole. The position of an event among all of them is its order, so the
/// newest wins. This is what a store that holds its events whole hands [`follow_claim`].
pub fn moves_in(
    events: &[MergeEvent],
) -> impl Fn(&EntityId, &FactId) -> Result<Vec<ClaimMove<EntityId>>, MergeLoop> + '_ {
    |home, local| {
        Ok(events
            .iter()
            .enumerate()
            .filter(|(_, event)| &event.folded == home)
            .filter_map(|(order, event)| {
                event
                    .claims
                    .iter()
                    .find(|(was, _)| was == local)
                    .map(|(_, now)| ClaimMove {
                        order: order as u64,
                        survivor: event.survivor.clone(),
                        survivor_id: now.clone(),
                    })
            })
            .collect())
    }
}

/// **Every thing folded into one thing**, directly or through things folded into
/// those, found by asking `folded_into` what was folded into each in turn. Each thing
/// counts once and the start never counts. A thing folded into itself through the
/// things between is a [`MergeLoop`], found when a thing reaches one of the things it
/// was reached through.
pub fn folded_into_walk<K: Clone + Eq + Hash + std::fmt::Display>(
    survivor: K,
    mut folded_into: impl FnMut(&K) -> Vec<K>,
) -> Result<Vec<K>, MergeLoop> {
    let mut reached = HashSet::from([survivor.clone()]);
    let mut came_through: std::collections::HashMap<K, K> = std::collections::HashMap::new();
    let (mut found, mut pending, mut looped) = (Vec::new(), vec![survivor], None);
    while let Some(asked) = pending.pop() {
        for key in folded_into(&asked) {
            if reached.insert(key.clone()) {
                came_through.insert(key.clone(), asked.clone());
                found.push(key.clone());
                pending.push(key);
            } else if looped.is_none() {
                // The thing is reached again: a loop when it is one the asked-about
                // thing was reached through, itself included.
                let mut through = vec![asked.clone()];
                let mut at = asked.clone();
                while let Some(before) = came_through.get(&at) {
                    through.push(before.clone());
                    at = before.clone();
                }
                if let Some(from) = through.iter().position(|held| *held == key) {
                    let mut around: Vec<String> = through[..=from]
                        .iter()
                        .rev()
                        .map(ToString::to_string)
                        .collect();
                    around.dedup();
                    looped = Some(around);
                }
            }
        }
    }
    match looped {
        Some(things) => Err(MergeLoop { things }),
        None => Ok(found),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Events as `(order, folded, folded_id, survivor, survivor_id)`.
    type Event = (u64, &'static str, &'static str, &'static str, &'static str);

    fn moves<'a>(
        events: &'a [Event],
        home: &'a &'static str,
        local: &'a FactId,
    ) -> Vec<ClaimMove<&'static str>> {
        events
            .iter()
            .filter(|(_, folded, was, _, _)| folded == home && *was == local.as_str())
            .map(|(order, _, _, survivor, now)| ClaimMove {
                order: *order,
                survivor: *survivor,
                survivor_id: FactId((*now).into()),
            })
            .collect()
    }

    fn walk(events: &[Event], home: &'static str, local: &str) -> Option<(&'static str, String)> {
        follow_claim::<_, MergeLoop>(home, FactId(local.into()), |home, local| {
            Ok(moves(events, home, local))
        })
        .expect("the events read")
        .map(|(home, local)| (home, local.0))
    }

    #[test]
    fn an_address_no_event_moved_does_not_move() {
        let events = [(1, "a", "f1", "b", "f3")];
        assert_eq!(walk(&events, "a", "f9"), None);
        assert_eq!(walk(&events, "b", "f3"), None);
    }

    #[test]
    fn an_address_is_followed_through_every_merge_that_moved_it() {
        let events = [(1, "a", "f1", "b", "f3"), (2, "b", "f3", "c", "f7")];
        assert_eq!(walk(&events, "a", "f1"), Some(("c", "f7".into())));
        assert_eq!(walk(&events, "b", "f3"), Some(("c", "f7".into())));
    }

    #[test]
    fn the_newest_event_for_an_address_decides_where_it_went() {
        let events = [(1, "a", "f1", "b", "f3"), (2, "a", "f1", "c", "f4")];
        assert_eq!(walk(&events, "a", "f1"), Some(("c", "f4".into())));
        let reversed = [events[1], events[0]];
        assert_eq!(
            walk(&reversed, "a", "f1"),
            Some(("c", "f4".into())),
            "the order the store lists them in does not decide it"
        );
    }

    #[test]
    fn a_loop_in_the_events_is_a_merge_loop_after_each_address_is_asked_once() {
        let events = [(1, "a", "f1", "b", "f1"), (2, "b", "f1", "a", "f1")];
        let mut asked = 0;
        let end = follow_claim::<_, MergeLoop>("a", FactId("f1".into()), |home, local| {
            asked += 1;
            Ok(moves(&events, home, local))
        });
        assert_eq!(
            end,
            Err(MergeLoop {
                things: vec!["a#f1".into(), "b#f1".into()]
            }),
            "the loop is reported, naming the addresses in it, and not answered"
        );
        assert_eq!(asked, 2, "each address is asked once");
    }

    #[test]
    fn a_chain_longer_than_any_fixed_bound_is_followed_to_its_end() {
        let names: Vec<String> = (0..=200).map(|n| format!("h{n}")).collect();
        let end = follow_claim::<_, MergeLoop>(names[0].clone(), FactId("f1".into()), |home, _| {
            let at = names.iter().position(|n| n == home).expect("a name");
            Ok(names
                .get(at + 1)
                .map(|next| ClaimMove {
                    order: at as u64,
                    survivor: next.clone(),
                    survivor_id: FactId("f1".into()),
                })
                .into_iter()
                .collect())
        })
        .expect("the events read");
        assert_eq!(end, Some((names[200].clone(), FactId("f1".into()))));
    }

    fn survivors(
        pairs: &'static [(&'static str, &'static str)],
    ) -> impl Fn(&&'static str) -> Result<Option<&'static str>, MergeLoop> {
        move |thing| {
            Ok(pairs
                .iter()
                .find(|(folded, _)| folded == thing)
                .map(|(_, survivor)| *survivor))
        }
    }

    #[test]
    fn a_thing_nobody_folded_ends_where_it_started() {
        assert_eq!(follow_thing("a", survivors(&[("x", "y")])), Ok("a"));
    }

    #[test]
    fn a_thing_is_followed_through_every_survivor_that_was_folded_in_its_turn() {
        let chain: &'static [(&str, &str)] = &[("a", "b"), ("b", "c"), ("c", "d")];
        assert_eq!(follow_thing("a", survivors(chain)), Ok("d"));
        assert_eq!(follow_thing("c", survivors(chain)), Ok("d"));
    }

    #[test]
    fn a_chain_of_things_longer_than_any_fixed_bound_is_followed_to_its_end() {
        let names: Vec<String> = (0..=200).map(|n| format!("h{n}")).collect();
        let end = follow_thing::<_, MergeLoop>(names[0].clone(), |thing| {
            let at = names.iter().position(|n| n == thing).expect("a name");
            Ok(names.get(at + 1).cloned())
        });
        assert_eq!(end, Ok(names[200].clone()));
    }

    #[test]
    fn things_that_lead_back_to_where_they_began_are_a_merge_loop() {
        let looped: &'static [(&str, &str)] = &[("a", "b"), ("b", "c"), ("c", "a")];
        assert_eq!(
            follow_thing("a", survivors(looped)),
            Err(MergeLoop {
                things: vec!["a".into(), "b".into(), "c".into()]
            }),
            "the loop names the things in it"
        );
        let into_itself: &'static [(&str, &str)] = &[("a", "a")];
        assert_eq!(
            follow_thing("a", survivors(into_itself)),
            Err(MergeLoop {
                things: vec!["a".into()]
            })
        );
        let tail: &'static [(&str, &str)] = &[("x", "a"), ("a", "b"), ("b", "a")];
        assert_eq!(
            follow_thing("x", survivors(tail)),
            Err(MergeLoop {
                things: vec!["a".into(), "b".into()]
            }),
            "a thing that leads into a loop names the loop and not the way in"
        );
    }

    fn folded_in(
        pairs: &'static [(&'static str, &'static str)],
        survivor: &'static str,
    ) -> Result<Vec<&'static str>, MergeLoop> {
        folded_into_walk(survivor, |at| {
            pairs
                .iter()
                .filter(|(_, into)| into == at)
                .map(|(folded, _)| *folded)
                .collect()
        })
    }

    #[test]
    fn everything_folded_into_a_thing_is_found_through_what_was_folded_into_those() {
        let pairs: &'static [(&str, &str)] = &[("b", "a"), ("c", "b"), ("d", "b"), ("x", "y")];
        let mut found = folded_in(pairs, "a").expect("no loop");
        found.sort();
        assert_eq!(found, ["b", "c", "d"]);
        assert_eq!(
            folded_in(pairs, "c"),
            Ok(Vec::new()),
            "nothing was folded into c"
        );
    }

    #[test]
    fn a_loop_among_the_folded_things_is_a_merge_loop_naming_the_things_in_it() {
        let two: &'static [(&str, &str)] = &[("b", "a"), ("a", "b")];
        assert_eq!(
            folded_in(two, "a"),
            Err(MergeLoop {
                things: vec!["a".into(), "b".into()]
            }),
            "a thing folded into what was folded into it"
        );
        let beside: &'static [(&str, &str)] = &[("b", "a"), ("c", "b"), ("b", "c")];
        assert_eq!(
            folded_in(beside, "a"),
            Err(MergeLoop {
                things: vec!["b".into(), "c".into()]
            }),
            "a loop that does not pass through the start names only the loop"
        );
        let into_itself: &'static [(&str, &str)] = &[("a", "a")];
        assert_eq!(
            folded_in(into_itself, "a"),
            Err(MergeLoop {
                things: vec!["a".into()]
            }),
            "a thing folded into itself"
        );
        let twice: &'static [(&str, &str)] = &[("b", "a"), ("c", "a"), ("d", "b"), ("d", "c")];
        let mut found = folded_in(twice, "a").expect("a diamond is not a loop");
        found.sort();
        assert_eq!(found, ["b", "c", "d"], "a thing reached twice counts once");
    }
}
