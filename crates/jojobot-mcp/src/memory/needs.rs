//! **The dependency picture of one piece of work, read from the State and shaped as an answer.**
//!
//! The picture itself is the domain's ([`jojobot_domain::memory::dependencies`]); what this adds
//! is the lookup it walks over. The walk reads each thing it reaches once, from the claims State,
//! in the order the domain enters them, so a release of N pieces of work costs about N reads and
//! never one per question asked of a node.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use jojobot_domain::log::claims::Reads;
use jojobot_domain::memory::completion::{Completion, completion};
use jojobot_domain::memory::dependencies::{self, Picture, Unblocks};
use jojobot_domain::memory::filter::{Lookup, Subject};
use jojobot_domain::memory::readiness::DEPENDS_ON;
use jojobot_domain::memory::types::list_items;
use jojobot_domain::memory::{EntityId, MemoryError};

use crate::orientation::instance_zone::instance_fields_of;

/// **The most pieces of work one picture enters.** What the walk reached beyond it is named under
/// `unread`, with the call that reads on.
pub const BOUND: usize = 40;

/// **The things the walk reached**, each by the handle the dependant wrote.
struct Loaded {
    named: BTreeMap<String, (String, BTreeMap<String, String>, bool)>,
    instance: BTreeMap<String, String>,
}

impl Lookup for Loaded {
    fn thing(&self, handle: &str) -> Option<Subject<'_>> {
        self.named
            .get(handle)
            .map(|(kind, fields, archived)| Subject {
                kind,
                fields,
                archived: *archived,
            })
    }

    fn instance(&self) -> &BTreeMap<String, String> {
        &self.instance
    }
}

/// **Read what the domain's walk will ask for**: the root, and every dependency of each piece of
/// work the walk will enter. Finished work is read to learn that it is finished and is not walked
/// through. The expansion stops where the domain's does, at `bound` pieces of work.
async fn load(reads: &Reads, root: &EntityId, bound: usize) -> Result<Loaded, MemoryError> {
    let instance = instance_fields_of(reads).await?;
    let mut named = BTreeMap::new();
    let mut seen = BTreeSet::from([root.0.clone()]);
    let mut queue = VecDeque::from([root.0.clone()]);
    let mut entered = 0usize;
    while let Some(handle) = queue.pop_front() {
        let Some(scan) = reads.scan_entity(&EntityId(handle.clone())).await? else {
            continue;
        };
        let Some(entity) = scan.entity else {
            continue;
        };
        let kind = entity.kind.as_token().to_string();
        let finished = completion(&kind, &scan.fields, &instance) == Completion::Met;
        let held = scan.fields.get(DEPENDS_ON).cloned().unwrap_or_default();
        named.insert(
            handle.clone(),
            (kind, scan.fields, entity.archived.is_some()),
        );
        if (finished && handle != root.0) || entered >= bound {
            continue;
        }
        entered += 1;
        for dependency in list_items(&held) {
            if seen.insert(dependency.to_string()) {
                queue.push_back(dependency.to_string());
            }
        }
    }
    Ok(Loaded { named, instance })
}

/// **The picture of one piece of work**, or `None` when the handle names nothing.
pub async fn picture_of(
    reads: &Reads,
    root: &EntityId,
    bound: usize,
) -> Result<Option<Picture>, MemoryError> {
    let loaded = load(reads, root, bound).await?;
    if loaded.thing(&root.0).is_none() {
        return Ok(None);
    }
    Ok(Some(dependencies::picture(&root.0, &loaded, bound)))
}

/// How a caller reads on past the nodes of a picture the bound or the room left out.
const PICTURE_HOW_TO_READ: &str = "recall the ready view with subject set to one of these \
                                   handles; `frees` counts only inside the nodes listed here, \
                                   so it is a lower bound while this key is present";

/// How a caller reads on past the dependants of an `unblocks` block that were left out.
const UNBLOCKS_HOW_TO_READ: &str = "recall the ready view with subject set to one of these handles";

/// **The picture as an answer carries it**: each node's handle, its recorded status, whether it
/// is ready and, when it is not, what stops it, what it waits on, how many pieces of work finishing
/// it frees and what it still needs; the leaves nothing else holds up;
/// the loops; and, when the bound cut the walk, the handles it did not enter with the way to read
/// on.
pub fn render(picture: &Picture) -> serde_json::Value {
    let nodes: Vec<serde_json::Value> = picture
        .nodes
        .iter()
        .map(|node| {
            let mut rendered = serde_json::json!({
                "handle": node.handle,
                "frees": node.frees,
                "needs": node.needs,
            });
            if let Some(status) = &node.status {
                rendered["status"] = status.clone().into();
            }
            if let Some(waiting_on) = &node.waiting_on {
                rendered["waiting_on"] = waiting_on.clone().into();
            }
            super::ready::render(
                &mut rendered,
                &super::ready::Verdict {
                    ready: node.ready,
                    blockers: node.blockers.clone(),
                },
            );
            rendered
        })
        .collect();
    let leaves: Vec<&str> = picture
        .nodes
        .iter()
        .filter(|node| node.needs.is_empty())
        .map(|node| node.handle.as_str())
        .collect();
    let mut block = serde_json::json!({
        "root": picture.root,
        "nodes": nodes,
        "leaves": leaves,
        "cycles": picture.cycles,
    });
    if !picture.unread.is_empty() {
        block["unread"] = serde_json::json!({
            "count": picture.unread.len(),
            "handles": picture.unread,
            "how_to_read": PICTURE_HOW_TO_READ,
        });
    }
    block
}

/// **Read a thing once**: put it in `loaded` unless it is there, and say whether it is finished.
/// `None` when the handle names nothing.
async fn ensure(
    reads: &Reads,
    loaded: &mut Loaded,
    handle: &str,
) -> Result<Option<bool>, MemoryError> {
    if let Some((kind, fields, _)) = loaded.named.get(handle) {
        return Ok(Some(
            completion(kind, fields, &loaded.instance) == Completion::Met,
        ));
    }
    let Some(scan) = reads.scan_entity(&EntityId(handle.to_string())).await? else {
        return Ok(None);
    };
    let Some(entity) = scan.entity else {
        return Ok(None);
    };
    let kind = entity.kind.as_token().to_string();
    let finished = completion(&kind, &scan.fields, &loaded.instance) == Completion::Met;
    loaded.named.insert(
        handle.to_string(),
        (kind, scan.fields, entity.archived.is_some()),
    );
    Ok(Some(finished))
}

/// **What finishing one piece of work lets start**, or `None` when the handle names nothing.
///
/// The walk goes up from the root through the State's reverse index (one read per piece of work
/// that is entered), and reads each dependant and what it depends on once, to know what else
/// holds it. It stops where the domain's walk stops, at `bound` dependants. The cost follows the
/// dependants, never the size of the corpus.
pub async fn unblocks_of(
    reads: &Reads,
    root: &EntityId,
    bound: usize,
) -> Result<Option<Unblocks>, MemoryError> {
    let mut loaded = Loaded {
        named: BTreeMap::new(),
        instance: instance_fields_of(reads).await?,
    };
    match ensure(reads, &mut loaded, &root.0).await? {
        None => return Ok(None),
        // Finishing finished work lets nothing start, so its dependants are not read.
        Some(true) => {
            return Ok(Some(dependencies::unblocks(
                &root.0,
                &loaded,
                &|_| Vec::new(),
                bound,
            )));
        }
        Some(false) => {}
    }
    let mut needed: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut seen = BTreeSet::from([root.0.clone()]);
    let mut queue = VecDeque::from([root.0.clone()]);
    let mut entered = 0usize;
    while let Some(handle) = queue.pop_front() {
        let dependants: Vec<String> = reads
            .needed_by(&EntityId(handle.clone()))
            .await?
            .into_iter()
            .map(|id| id.0)
            .collect();
        for dependant in &dependants {
            if !seen.insert(dependant.clone()) {
                continue;
            }
            match ensure(reads, &mut loaded, dependant).await? {
                None | Some(true) => continue,
                Some(false) => {}
            }
            if entered >= bound {
                continue;
            }
            entered += 1;
            let held = loaded
                .named
                .get(dependant)
                .and_then(|(_, fields, _)| fields.get(DEPENDS_ON))
                .cloned()
                .unwrap_or_default();
            for dependency in list_items(&held) {
                ensure(reads, &mut loaded, dependency).await?;
            }
            queue.push_back(dependant.clone());
        }
        needed.insert(handle, dependants);
    }
    Ok(Some(dependencies::unblocks(
        &root.0,
        &loaded,
        &|handle| needed.get(handle).cloned().unwrap_or_default(),
        bound,
    )))
}

/// **What finishing the root lets start, as an answer carries it**: each dependant with its
/// depth and whether it would be ready, the ones that would, and, when the bound cut the walk,
/// the handles it did not enter.
pub fn render_unblocks(found: &Unblocks) -> serde_json::Value {
    let freed: Vec<&str> = found
        .nodes
        .iter()
        .filter(|node| node.freed)
        .map(|node| node.handle.as_str())
        .collect();
    let nodes: Vec<serde_json::Value> = found
        .nodes
        .iter()
        .map(|node| {
            serde_json::json!({
                "handle": node.handle,
                "depth": node.depth,
                "freed": node.freed,
            })
        })
        .collect();
    let mut block = serde_json::json!({ "nodes": nodes, "freed": freed });
    if !found.unread.is_empty() {
        block["unread"] = serde_json::json!({
            "count": found.unread.len(),
            "handles": found.unread,
            "how_to_read": UNBLOCKS_HOW_TO_READ,
        });
    }
    block
}

/// **Take the last entry of a list in a block and count it under `unread`**, which is made the
/// way the block makes it when the bound cuts the walk. `false` when the list holds no more than
/// `keep` entries.
fn cut_last(
    block: &mut serde_json::Value,
    list: &str,
    keep: usize,
    how_to_read: &'static str,
) -> bool {
    let Some(entries) = block[list].as_array_mut() else {
        return false;
    };
    if entries.len() <= keep {
        return false;
    }
    let cut = entries
        .pop()
        .expect("a list longer than keep holds an entry");
    let handle = cut["handle"].as_str().unwrap_or_default().to_string();
    let mut handles: Vec<serde_json::Value> = block["unread"]["handles"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    handles.push(handle.into());
    let count = block["unread"]["count"].as_u64().unwrap_or(0) + 1;
    block["unread"] = serde_json::json!({
        "count": count,
        "handles": handles,
        "how_to_read": how_to_read,
    });
    true
}

/// What an `unread` says once its list of handles is shorter than its count.
const TRIMMED_HOW_TO_READ: &str = "these handles are some of the ones left out, and the count \
                                   says how many there are: send the same call narrowed with \
                                   `keys`, so the picture has room to name them all";

/// **Take the last handle off an `unread` list**, keeping its count and at least one handle, and
/// say that the list is some of them. `false` when only one is left.
fn trim_unread(block: &mut serde_json::Value) -> bool {
    let Some(handles) = block["unread"]["handles"].as_array_mut() else {
        return false;
    };
    if handles.len() <= 1 {
        return false;
    }
    handles.pop();
    block["unread"]["how_to_read"] = TRIMMED_HOW_TO_READ.into();
    true
}

/// **Cut a `dependencies` block into `room` characters, as it is served under its key.** What
/// finishing the work unblocks goes first, then the nodes of the picture from the end, each
/// counted under `unread` with the call that reads on, as the bound counts them. The root stays.
/// A picture that fits is left as it is. **A block that is placed always fits `room`**: when
/// not even the root does, the block says how many pieces of work it held, then says that and
/// nothing else, and when not even that fits nothing is placed and this answers `false`.
pub fn fit_into_room(block: &mut serde_json::Value, room: usize) -> bool {
    let size = |block: &serde_json::Value| crate::answer::under_key("dependencies", block);
    if size(block) <= room {
        return true;
    }
    while size(block) > room
        && block
            .get_mut("unblocks")
            .is_some_and(|unblocks| cut_last(unblocks, "nodes", 0, UNBLOCKS_HOW_TO_READ))
    {
        let freed: Vec<serde_json::Value> = block["unblocks"]["nodes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|node| node["freed"] == true)
            .map(|node| node["handle"].clone())
            .collect();
        block["unblocks"]["freed"] = freed.into();
    }
    while size(block) > room && cut_last(block, "nodes", 1, PICTURE_HOW_TO_READ) {}
    // The handles an `unread` lists are the way to read on: the list is cut to one, the
    // count says how many there are, and the list says it names only some.
    while size(block) > room && block.get_mut("unblocks").is_some_and(trim_unread) {}
    while size(block) > room && trim_unread(block) {}
    if size(block) > room {
        // **What this answer holds of the thing fills it**, and leaves no room for the root's
        // own needs. The block then says only that the picture was left out and how many
        // pieces of work it held, the dependants of what finishing the work unblocks as well.
        let held_in = |block: &serde_json::Value| {
            block["nodes"].as_array().map_or(0, Vec::len)
                + block["unread"]["count"].as_u64().unwrap_or(0) as usize
        };
        let mut left_out = serde_json::json!({ "count": held_in(block) });
        if let Some(unblocks) = block.get("unblocks") {
            left_out["unblocks"] = held_in(unblocks).into();
        }
        let mut with_pointer = left_out.clone();
        with_pointer["how_to_read"] = serde_json::json!(
            "what this answer holds of the thing fills it: send the same call narrowed with \
             `keys`, so the picture has room"
        );
        for candidate in [with_pointer, left_out] {
            let candidate = serde_json::json!({ "left_out": candidate });
            if size(&candidate) <= room {
                *block = candidate;
                return true;
            }
        }
        return false;
    }
    let leaves: Vec<serde_json::Value> = block["nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|node| node["needs"].as_array().is_none_or(Vec::is_empty))
        .map(|node| node["handle"].clone())
        .collect();
    block["leaves"] = leaves.into();
    true
}

/// **The `dependencies` block for a question about one named piece of work**, or `None` when the
/// handle names nothing: the picture of what is under it, and `unblocks`, what finishing it lets
/// start.
pub async fn block_of(
    reads: &Reads,
    root: &EntityId,
) -> Result<Option<serde_json::Value>, MemoryError> {
    let Some(picture) = picture_of(reads, root, BOUND).await? else {
        return Ok(None);
    };
    let mut block = render(&picture);
    if let Some(found) = unblocks_of(reads, root, BOUND).await? {
        block["unblocks"] = render_unblocks(&found);
    }
    Ok(Some(block))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAMES: [&str; 10] = [
        "alpha", "beta", "gamma", "delta", "epsilon", "zeta", "eta", "theta", "iota", "kappa",
    ];

    /// A chain of ten pieces of work, each needing the next, with two dependants of the root.
    fn chain() -> serde_json::Value {
        let handle = |at: usize| format!("work:{}", NAMES[at]);
        let nodes: Vec<serde_json::Value> = (0..NAMES.len())
            .map(|at| {
                let needs: Vec<String> = if at + 1 < NAMES.len() {
                    vec![handle(at + 1)]
                } else {
                    Vec::new()
                };
                serde_json::json!({
                    "handle": handle(at), "ready": false, "frees": 0, "needs": needs,
                })
            })
            .collect();
        serde_json::json!({
            "root": handle(0),
            "nodes": nodes,
            "leaves": [handle(NAMES.len() - 1)],
            "cycles": [],
            "unblocks": {
                "nodes": (0..NAMES.len())
                    .map(|at| serde_json::json!({
                        "handle": handle(at), "depth": 1, "freed": at % 2 == 0,
                    }))
                    .collect::<Vec<_>>(),
                "freed": (0..NAMES.len()).step_by(2).map(handle).collect::<Vec<_>>(),
            },
        })
    }

    fn size(block: &serde_json::Value) -> usize {
        crate::answer::under_key("dependencies", block)
    }

    /// **A picture that fits is left as it is.**
    #[test]
    fn a_picture_that_fits_is_not_cut() {
        let mut block = chain();
        let before = block.clone();
        fit_into_room(&mut block, size(&before));
        assert_eq!(block, before);
    }

    /// **What finishing the work unblocks is cut before the picture, and counted.** The room is
    /// a little under the whole block, so cutting dependants is enough and no node of the
    /// picture goes. Every dependant is either kept or counted, and `freed` names only those
    /// that remain.
    #[test]
    fn the_unblocked_dependants_go_before_the_nodes_of_the_picture() {
        let mut block = chain();
        let room = size(&block) - 100;
        fit_into_room(&mut block, room);
        assert!(size(&block) <= room, "{block}");
        assert_eq!(block["nodes"].as_array().map(Vec::len), Some(NAMES.len()));
        assert!(block.get("unread").is_none(), "{block}");
        let unblocks = &block["unblocks"];
        let kept = unblocks["nodes"].as_array().expect("nodes").len();
        assert_eq!(
            kept as u64 + unblocks["unread"]["count"].as_u64().expect("a count"),
            NAMES.len() as u64,
            "{unblocks}"
        );
        for freed in unblocks["freed"].as_array().expect("freed") {
            assert!(
                unblocks["nodes"]
                    .as_array()
                    .expect("nodes")
                    .iter()
                    .any(|node| node["handle"] == *freed && node["freed"] == true),
                "{freed} is freed and shown: {unblocks}"
            );
        }
    }

    /// **A picture cut to a room keeps its root, counts every node it left out, and names a
    /// handle to read on from.** The leaves are those of the nodes that remain.
    #[test]
    fn a_picture_cut_to_its_room_counts_each_node_it_left_out() {
        let mut block = chain();
        let room = size(&block) * 3 / 4;
        fit_into_room(&mut block, room);
        assert!(size(&block) <= room, "{block}");
        let kept = block["nodes"].as_array().expect("nodes").len();
        assert!((1..NAMES.len()).contains(&kept), "{block}");
        assert_eq!(block["nodes"][0]["handle"], "work:alpha", "{block}");
        assert_eq!(
            kept as u64 + block["unread"]["count"].as_u64().expect("a count"),
            NAMES.len() as u64,
            "{block}"
        );
        assert!(
            block["unread"]["handles"]
                .as_array()
                .is_some_and(|handles| !handles.is_empty()),
            "{block}"
        );
        let leaves = block["leaves"].as_array().expect("leaves");
        for leaf in leaves {
            let node = block["nodes"]
                .as_array()
                .and_then(|nodes| nodes.iter().find(|node| node["handle"] == *leaf))
                .expect("a leaf is a node that remains");
            assert!(node["needs"].as_array().is_none_or(Vec::is_empty));
        }
    }

    /// **A picture that fit before the node carried its status and its blockers is cut now.**
    /// Ten pieces of work, each waiting on the next, are given exactly the room the nodes took
    /// with only a handle, readiness, `frees` and `needs`: those nodes fit whole, and the same
    /// picture rendered with each node's status and `blocked_by` does not, so the words the node
    /// gained cost nodes the answer used to hold.
    /// Sabotage: leave the blockers off the rendered node.
    #[test]
    fn the_words_a_node_carries_can_cut_a_picture_that_fit_without_them() {
        use jojobot_domain::memory::dependencies::Node;
        use jojobot_domain::memory::readiness::{Blocker, Why};
        let handle = |at: usize| format!("work:{}", NAMES[at]);
        let nodes: Vec<Node> = (0..NAMES.len())
            .map(|at| {
                let last = at + 1 == NAMES.len();
                Node {
                    handle: handle(at),
                    ready: last,
                    blockers: if last {
                        Vec::new()
                    } else {
                        vec![Blocker::Dependency {
                            handle: handle(at + 1),
                            why: Why::Unfinished,
                        }]
                    },
                    status: Some("next".into()),
                    waiting_on: None,
                    needs: if last {
                        Vec::new()
                    } else {
                        vec![handle(at + 1)]
                    },
                    frees: 0,
                }
            })
            .collect();
        let picture = Picture {
            root: handle(0),
            nodes,
            cycles: Vec::new(),
            unread: Vec::new(),
        };
        let mut new = render(&picture);
        let mut old = new.clone();
        for node in old["nodes"].as_array_mut().expect("nodes") {
            let node = node.as_object_mut().expect("a node");
            node.remove("status");
            node.remove("blocked_by");
        }
        let room = size(&old);
        assert!(fit_into_room(&mut old, room));
        assert!(
            old.get("unread").is_none(),
            "the old nodes fit whole: {old}"
        );
        assert_eq!(old["nodes"].as_array().expect("nodes").len(), NAMES.len());

        assert!(fit_into_room(&mut new, room));
        assert_eq!(new["unread"]["count"], 8, "{new}");
        assert_eq!(new["nodes"].as_array().expect("nodes").len(), 2, "{new}");
        assert_eq!(new["nodes"][0]["handle"], "work:alpha", "{new}");
    }

    /// **A row that leaves no room at all leaves the picture out and says how many pieces of
    /// work it holds.**
    #[test]
    fn a_picture_with_no_room_is_left_out_and_counted() {
        let mut block = chain();
        assert!(fit_into_room(&mut block, 400));
        assert!(size(&block) <= 400, "{block}");
        assert!(block.get("nodes").is_none(), "{block}");
        assert_eq!(block["left_out"]["count"], NAMES.len(), "{block}");
        assert!(block["left_out"]["how_to_read"].is_string(), "{block}");
    }

    /// The block as `fit_into_room` leaves it for `room`, or `None` when it places none.
    fn placed(room: usize) -> Option<serde_json::Value> {
        let mut block = chain();
        fit_into_room(&mut block, room).then_some(block)
    }

    /// **When the handles an `unread` lists are fewer than its count, it says it lists some**
    /// and names the call that gives the room to list them all, so a caller is never told the
    /// handles it holds are the way to every piece of work that was left out.
    #[test]
    fn a_trimmed_unread_says_it_lists_only_some_and_how_to_read_them_all() {
        let full = size(&chain());
        let mut trimmed = None;
        for room in (0..full).rev() {
            let Some(block) = placed(room) else { continue };
            let unread = &block["unread"];
            if block.get("nodes").is_some()
                && unread["handles"].as_array().map(Vec::len)
                    < unread["count"].as_u64().map(|n| n as usize)
                && unread["count"].is_number()
            {
                trimmed = Some(block);
                break;
            }
        }
        let block = trimmed.expect("some room trims the handles a picture lists");
        let how = block["unread"]["how_to_read"]
            .as_str()
            .expect("a way to read");
        // The partial-list text, and not the one an untrimmed list carries: a caller told the
        // handles are the way to read on from every piece of work left out would be misled.
        assert_eq!(how, TRIMMED_HOW_TO_READ, "{block}");
        assert_ne!(how, PICTURE_HOW_TO_READ, "{block}");
        assert!(how.contains("keys"), "{block}");
    }

    /// **A picture left out counts the dependants it held too**, beside the pieces of work in
    /// the picture, so nothing the block held is dropped from the count.
    #[test]
    fn a_picture_left_out_counts_what_finishing_the_work_unblocks_as_well() {
        let block = placed(400).expect("a block");
        assert!(
            block.get("nodes").is_none(),
            "room for the count only: {block}"
        );
        assert_eq!(block["left_out"]["count"], NAMES.len(), "{block}");
        assert_eq!(block["left_out"]["unblocks"], NAMES.len(), "{block}");
    }

    /// **Whatever the room, a block that is placed fits it**, down to the least a block can
    /// say; below that nothing is placed. The count is never dropped to fit.
    #[test]
    fn a_block_placed_never_takes_more_than_its_room() {
        let mut smallest = None;
        for room in 0..=900 {
            match placed(room) {
                Some(block) => {
                    assert!(size(&block) <= room, "room {room}: {block}");
                    smallest.get_or_insert(room);
                    if block.get("left_out").is_some() {
                        assert_eq!(block["left_out"]["count"], NAMES.len(), "{block}");
                    }
                }
                None => assert!(
                    smallest.is_none(),
                    "room {room} places nothing though a smaller room placed a block"
                ),
            }
        }
        let smallest = smallest.expect("some room places a block");
        assert!(smallest > 0, "a block takes room");
        assert!(placed(0).is_none(), "no room places no block");
        assert!(
            placed(60).is_some(),
            "a room under the full block still holds a block that fits it"
        );
    }
}
