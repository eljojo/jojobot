//! **What stops a piece of work from being started**, asked of the store.
//!
//! The question is the domain's ([`jojobot_domain::memory::readiness`]); what
//! this adds is the lookup it needs. A dependency is another thing, so the
//! things a batch of work names are read once, with the instance's own status
//! words, and every piece of work is asked against that one picture. Nothing
//! here is read for a call that did not ask the `ready` question.

use std::collections::{BTreeMap, BTreeSet};

use jojobot_domain::log::claims::Reads;
use jojobot_domain::memory::MemoryError;
use jojobot_domain::memory::done_gate::NeedsRead;
use jojobot_domain::memory::filter::Subject;
use jojobot_domain::memory::readiness::{self, Blocker, Why};
use jojobot_domain::memory::types::list_items;

use crate::answer::budget;
use crate::orientation::instance_zone::instance_fields_of;

/// **The most characters one object's blockers may take**, whole entries only.
/// A piece of work can name hundreds of dependencies, and an answer that listed
/// every one would be its largest object; what is left out is counted, and the
/// work's own `depends_on` already lists every dependency. The first blocker is
/// always kept, because an object that names none says it is ready. **This is
/// a bound beside the ceiling, not a share of it**: [`fit_under_ceiling`] cuts
/// further when the rest of the answer leaves less.
pub const BLOCKED_BY_ROOM: usize = 3_000;

/// **A piece of work as the question sees it.**
pub struct Asked<'a> {
    /// The kind token.
    pub kind: &'a str,
    /// The folded fields.
    pub fields: &'a BTreeMap<String, String>,
    /// Whether it is archived.
    pub archived: bool,
}

pub use jojobot_query_api::Verdict;

/// **The verdict on each piece of work, in the order they were given.**
pub async fn verdicts_of(reads: &Reads, asked: &[Asked<'_>]) -> Result<Vec<Verdict>, MemoryError> {
    let wanted: BTreeSet<&str> = asked
        .iter()
        .filter_map(|work| work.fields.get(readiness::DEPENDS_ON))
        .flat_map(|held| list_items(held))
        .collect();
    let mut named = BTreeMap::new();
    if !wanted.is_empty() {
        for entity in reads.list_entities(None)? {
            if wanted.contains(entity.id.as_str()) {
                let fields = reads.fields(&entity.id)?;
                named.insert(
                    entity.id.to_string(),
                    (
                        entity.kind.as_token().to_string(),
                        fields,
                        entity.archived.is_some(),
                    ),
                );
            }
        }
    }
    let referents = NeedsRead {
        named,
        instance: instance_fields_of(reads).await?,
    };
    Ok(asked
        .iter()
        .map(|work| {
            let subject = Subject {
                kind: work.kind,
                fields: work.fields,
                archived: work.archived,
            };
            let blockers = readiness::blocked_by(&subject, &referents);
            Verdict {
                ready: blockers.is_empty(),
                blockers,
            }
        })
        .collect())
}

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
pub fn render(rendered: &mut serde_json::Value, verdict: &Verdict) {
    rendered["ready"] = verdict.ready.into();
    let blockers = &verdict.blockers;
    if verdict.ready {
        return;
    }
    let mut spent = 1usize;
    let shown: Vec<serde_json::Value> = blockers
        .iter()
        .map(blocker_json)
        .take_while(|entry| {
            let first = spent == 1;
            spent += cost_of(entry);
            first || spent <= BLOCKED_BY_ROOM
        })
        .collect();
    let left_out = blockers.len() - shown.len();
    rendered["blocked_by"] = shown.into();
    if left_out > 0 {
        let waits = matches!(blockers.last(), Some(Blocker::WaitingOn(_)));
        rendered["blocked_by_left_out"] = left_out_marker(left_out, waits);
    }
}

/// **Take the blockers' room out of the answer ceiling.** Run on the finished
/// answer, once the rest of it can be counted: each object's blockers keep the
/// smaller of [`BLOCKED_BY_ROOM`] and what is left under the ceiling after the
/// rest of the answer and the object's own row, with room kept for the marker
/// that counts what was cut. The first blocker is always kept. What this cuts
/// is added to what [`render`] already left out.
pub fn fit_under_ceiling(
    body: &mut serde_json::Value,
    measure: &dyn Fn(&serde_json::Value) -> usize,
) {
    // The dependency picture takes what the row and its blockers leave.
    let picture = body
        .as_object_mut()
        .and_then(|fields| fields.remove("dependencies"));
    fit_objects(body, measure);
    if let Some(mut picture) = picture {
        let reserve = crate::answer::widest_not_shown("objects");
        let room = budget().ceiling.saturating_sub(measure(body) + reserve);
        if crate::memory::needs::fit_into_room(&mut picture, room) {
            let mut trial = body.clone();
            trial["dependencies"] = picture;
            if measure(&trial) + reserve <= budget().ceiling {
                *body = trial;
            }
        }
    }
}

/// Each object's blockers share its complete finished envelope.
fn fit_objects(body: &mut serde_json::Value, measure: &dyn Fn(&serde_json::Value) -> usize) {
    let Some(mut objects) = body
        .get_mut("objects")
        .and_then(|objects| objects.as_array_mut())
        .map(std::mem::take)
    else {
        return;
    };
    let reserve = crate::answer::widest_not_shown("objects");
    for object in &mut objects {
        let Some(blockers) = object
            .get_mut("blocked_by")
            .and_then(|blockers| blockers.as_array_mut())
            .map(std::mem::take)
        else {
            continue;
        };
        let already_left_out =
            object["blocked_by_left_out"]["count"].as_u64().unwrap_or(0) as usize;
        let waits = blockers
            .last()
            .is_some_and(|last| last["blocker"] == "waiting_on")
            || (object["blocked_by_left_out"]["held_in"].as_array())
                .is_some_and(|keys| keys.contains(&"waiting_on".into()));
        object
            .as_object_mut()
            .expect("a ready object")
            .remove("blocked_by_left_out");
        let render = |kept: usize| {
            let mut object = object.clone();
            object["blocked_by"] = blockers[..kept].to_vec().into();
            let left = already_left_out + blockers.len() - kept;
            if left > 0 {
                object["blocked_by_left_out"] = left_out_marker(left, waits);
            }
            object
        };
        let fits = |kept: usize| {
            let object = render(kept);
            let within_own_room =
                kept == 1 || crate::answer::served_len(&object["blocked_by"]) <= BLOCKED_BY_ROOM;
            let mut trial = body.clone();
            trial["objects"] = serde_json::json!([object]);
            within_own_room && measure(&trial) + reserve <= budget().ceiling
        };
        let kept = if fits(blockers.len()) {
            blockers.len()
        } else {
            let more = (2..=blockers.len()).take_while(|&count| fits(count));
            blockers.len().min(1) + more.count()
        };
        *object = render(kept);
    }
    body["objects"] = objects.into();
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
        let mut verdict = Verdict {
            ready: false,
            blockers: (0..60)
                .map(|n| Blocker::Dependency {
                    handle: format!("work:{}", "d".repeat(60 + n % 7)),
                    why: Why::Unfinished,
                })
                .collect(),
        };
        let held_in = |verdict: &Verdict| {
            let mut object = serde_json::json!({});
            render(&mut object, verdict);
            object["blocked_by_left_out"]["held_in"].clone()
        };
        assert_eq!(held_in(&verdict), serde_json::json!(["depends_on"]));
        verdict
            .blockers
            .push(Blocker::WaitingOn("person:milhouse".into()));
        assert_eq!(
            held_in(&verdict),
            serde_json::json!(["depends_on", "waiting_on"])
        );
    }

    /// **The room the cut keeps for its marker is the marker as it rides the
    /// answer, key included.** A read whose other content leaves the blockers
    /// less than their own bound is cut to what is left, and the marker that
    /// counts the rest is spent from the same room. Swept over how much else the
    /// answer carries, because the edge of the room falls in a different place
    /// for each size, and a marker counted short only shows where an entry ends
    /// within its shortfall of the edge.
    #[test]
    fn a_cut_answer_keeps_room_for_its_marker_under_its_key() {
        let verdict = Verdict {
            ready: false,
            blockers: (0..60)
                .map(|n| Blocker::Dependency {
                    handle: format!("work:{}", "d".repeat(20 + n % 7)),
                    why: Why::Unfinished,
                })
                .collect(),
        };
        let mut object = serde_json::json!({"id": "work:phi", "name": "phi"});
        render(&mut object, &verdict);
        assert!(
            object["blocked_by_left_out"]["count"].as_u64().unwrap_or(0) > 0,
            "the case needs a list cut at its own bound: {object}"
        );
        let measured = {
            let mut bare = serde_json::json!({"objects": [object.clone()]});
            bare["objects"][0]["blocked_by"] = serde_json::json!([]);
            bare["objects"][0]
                .as_object_mut()
                .map(|fields| fields.remove("blocked_by_left_out"));
            crate::answer::served_len(&bare)
        };
        let reserved = crate::answer::widest_not_shown("objects");
        // Other content that leaves the blockers about 1,000 characters.
        let base = jojobot_domain::text::ANSWER_CEILING - reserved - measured - 1_000;
        let rendered_whole = object["blocked_by"].as_array().map_or(0, Vec::len);
        let mut cut_by_the_room = 0;
        for other in base..base + 400 {
            let mut body = serde_json::json!({
                "objects": [object.clone()],
                "other": "x".repeat(other),
            });
            fit_under_ceiling(&mut body, &crate::answer::served_len);
            let served = crate::answer::served_len(&body) + reserved;
            assert!(
                served <= jojobot_domain::text::ANSWER_CEILING,
                "{other}: the answer is {served} of {} with its status bar and the block a \
                 fill would add",
                jojobot_domain::text::ANSWER_CEILING
            );
            let kept = body["objects"][0]["blocked_by"]
                .as_array()
                .map_or(0, Vec::len);
            if kept < rendered_whole {
                cut_by_the_room += 1;
            }
        }
        assert_eq!(
            cut_by_the_room, 400,
            "the room, not the bound, did the cutting"
        );
    }
}

#[cfg(test)]
pub(crate) mod testing;
