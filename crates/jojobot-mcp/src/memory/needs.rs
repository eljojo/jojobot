//! **The dependency picture of one piece of work, read from the State and shaped as an answer.**
//!
//! The picture itself is the domain's ([`jojobot_domain::memory::dependencies`]); what this adds
//! is the lookup it walks over. The walk reads each thing it reaches once, from the claims State,
//! in the order the domain enters them, so a release of N pieces of work costs about N reads and
//! never one per question asked of a node.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use jojobot_domain::log::claims::Reads;
use jojobot_domain::memory::completion::{Completion, completion};
use jojobot_domain::memory::dependencies::{self, Picture};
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

/// **The picture as an answer carries it**: each node's handle, whether it is ready, how many
/// pieces of work finishing it frees and what it still needs; the leaves nothing else holds up;
/// the loops; and, when the bound cut the walk, the handles it did not enter with the way to read
/// on.
pub fn render(picture: &Picture) -> serde_json::Value {
    let nodes: Vec<serde_json::Value> = picture
        .nodes
        .iter()
        .map(|node| {
            serde_json::json!({
                "handle": node.handle,
                "ready": node.ready,
                "frees": node.frees,
                "needs": node.needs,
            })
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
            "how_to_read": "recall the ready view with subject set to one of these handles; \
                            `frees` counts only inside the nodes listed here, so it is a lower \
                            bound while this key is present",
        });
    }
    block
}

/// **The `dependencies` block for a question about one named piece of work**, or `None` when the
/// handle names nothing.
pub async fn block_of(
    reads: &Reads,
    root: &EntityId,
) -> Result<Option<serde_json::Value>, MemoryError> {
    Ok(picture_of(reads, root, BOUND)
        .await?
        .map(|picture| render(&picture)))
}
