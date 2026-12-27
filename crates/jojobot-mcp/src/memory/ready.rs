//! **What stops a piece of work from being started**, as an answer carries it. The question
//! is the domain's ([`jojobot_domain::memory::readiness`]).

use jojobot_domain::memory::readiness::{Blocker, Why};

/// **The most characters one object's blockers may take**, whole entries only.
/// A piece of work can name hundreds of dependencies, and an answer that listed
/// every one would be its largest object; what is left out is counted, and the
/// work's own `depends_on` already lists every dependency. The first blocker is
/// always kept, because an object that names none says it is ready.
pub const BLOCKED_BY_ROOM: usize = 3_000;

/// **One blocker as the answer carries it.**
fn blocker_json(blocker: &Blocker) -> serde_json::Value {
    match blocker {
        Blocker::Finished => serde_json::json!({ "blocker": "finished" }),
        Blocker::Archived => serde_json::json!({ "blocker": "archived" }),
        Blocker::WaitingOn(handle) => {
            serde_json::json!({ "blocker": "waiting_on", "handle": handle })
        }
        Blocker::Dependency { handle, why } => serde_json::json!({
            "blocker": "dependency",
            "handle": handle,
            "why": match why {
                Why::Unfinished => "unfinished",
                Why::Archived => "archived",
                Why::Dangling => "dangling",
                Why::UnmappedStatus => "unmapped_status",
                Why::Never => "never",
            },
        }),
    }
}

/// **The count of blockers left out, and the keys that hold them.** `waiting_on` is last.
fn left_out_marker(count: usize, waits: bool) -> serde_json::Value {
    let held_in: &[&str] = match (waits, count) {
        (true, 1) => &["waiting_on"],
        (true, _) => &["depends_on", "waiting_on"],
        (false, _) => &["depends_on"],
    };
    serde_json::json!({
        "count": count,
        "held_in": held_in,
        "how_to_read": "this object's `held_in` keys list them; recall any dependency \
                        to read whether it is finished",
    })
}

/// **The characters one entry takes, with a separator.** One extra character
/// accounts for both brackets after the final separator is removed.
fn cost_of(entry: &serde_json::Value) -> usize {
    entry.to_string().len() + 1
}

/// **Write the readiness of one object onto its rendered form**: `ready`, and
/// when it is not, the blockers up to [`BLOCKED_BY_ROOM`] characters, and a
/// count of the rest with the way to read them.
pub fn render(rendered: &mut serde_json::Value, blockers: &[Blocker], room: usize) {
    rendered["ready"] = blockers.is_empty().into();
    if blockers.is_empty() {
        return;
    }
    let mut spent = 1usize;
    let shown: Vec<serde_json::Value> = blockers
        .iter()
        .map(blocker_json)
        .take_while(|entry| {
            let first = spent == 1;
            spent += cost_of(entry);
            first || spent <= room.min(BLOCKED_BY_ROOM)
        })
        .collect();
    let left_out = blockers.len() - shown.len();
    rendered["blocked_by"] = shown.into();
    if left_out > 0 {
        let waits = matches!(blockers.last(), Some(Blocker::WaitingOn(_)));
        rendered["blocked_by_left_out"] = left_out_marker(left_out, waits);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **Every shape a blocker takes, rendered, uses the listed words and no
    /// others.** A shape added without a word in the list, or a word left in the
    /// list that no shape writes, fails here before a skill teaches it.
    #[test]
    fn the_listed_blocker_words_are_the_ones_an_answer_carries() {
        let every_shape = [
            Blocker::Finished,
            Blocker::Archived,
            Blocker::WaitingOn("person:milhouse".into()),
            Blocker::Dependency {
                handle: "work:sigma".into(),
                why: Why::Unfinished,
            },
            Blocker::Dependency {
                handle: "work:sigma".into(),
                why: Why::Archived,
            },
            Blocker::Dependency {
                handle: "work:sigma".into(),
                why: Why::Dangling,
            },
            Blocker::Dependency {
                handle: "work:sigma".into(),
                why: Why::UnmappedStatus,
            },
            Blocker::Dependency {
                handle: "person:homer".into(),
                why: Why::Never,
            },
        ];
        let mut written = std::collections::BTreeSet::new();
        for blocker in &every_shape {
            let rendered = blocker_json(blocker);
            for key in ["blocker", "why"] {
                if let Some(word) = rendered[key].as_str() {
                    written.insert(word.to_string());
                }
            }
        }
        let listed: std::collections::BTreeSet<String> = super::testing::BLOCKER_WORDS
            .iter()
            .map(|word| word.to_string())
            .collect();
        assert_eq!(written, listed);
    }
    /// **The marker names every key that holds an entry it left out**: the
    /// dependencies alone, or with them what the work waits on.
    #[test]
    fn the_left_out_marker_names_each_key_that_holds_a_left_out_entry() {
        let mut blockers: Vec<_> = (0..60)
            .map(|n| Blocker::Dependency {
                handle: format!("work:{}", "d".repeat(60 + n % 7)),
                why: Why::Unfinished,
            })
            .collect();
        let held_in = |blockers: &[Blocker]| {
            let mut object = serde_json::json!({});
            render(&mut object, blockers, BLOCKED_BY_ROOM);
            object["blocked_by_left_out"]["held_in"].clone()
        };
        assert_eq!(held_in(&blockers), serde_json::json!(["depends_on"]));
        blockers.push(Blocker::WaitingOn("person:milhouse".into()));
        assert_eq!(
            held_in(&blockers),
            serde_json::json!(["depends_on", "waiting_on"])
        );
    }
}

#[cfg(test)]
pub(crate) mod testing;
