//! **The dependency picture of one piece of work, read from the State and shaped as an answer.**
//!
//! The picture itself is the domain's ([`jojobot_domain::memory::dependencies`]); what this adds
//! is the lookup it walks over. The walk reads each thing it reaches once, from the claims State,
//! in the order the domain enters them, so a release of N pieces of work costs about N reads and
//! never one per question asked of a node.

use std::collections::BTreeMap;
use std::rc::Rc;

use jojobot_domain::log::claims::Moment;
use jojobot_domain::memory::completion::{Completion, completion};
use jojobot_domain::memory::dependencies::{self, Picture, Unblocks};
use jojobot_domain::memory::filter::Subject;
use jojobot_domain::memory::readiness::{DEPENDS_ON, Work};
use jojobot_domain::memory::{EntityId, EntityKind, Fact, MemoryError};

use super::written::Landed;
use crate::answer::compose::Layer;
use crate::teaching::*;

/// **The most pieces of work one picture enters.** What the walk reached beyond it is named under
/// `unread`, with the call that reads on.
pub const BOUND: usize = 40;

/// Keep only the answers a join may need again. The document matters here.
fn reader<'a>(
    now: &'a Moment,
    instance: &'a BTreeMap<String, String>,
) -> impl FnMut(&str) -> Result<Option<Rc<Work>>, MemoryError> + 'a {
    let mut seen = BTreeMap::<String, Rc<Work>>::new();
    move |handle| {
        if let Some(known) = seen.get(handle) {
            return Ok(Some(known.clone()));
        }
        let Some(thing) = now.found(&EntityId(handle.to_string()))? else {
            return Ok(None);
        };
        let fields = thing.fields()?;
        let work = Rc::new(Work::of(
            Subject {
                kind: thing.row.kind.as_token(),
                fields: &fields,
                archived: thing.row.archived.is_some(),
            },
            instance,
        ));
        seen.insert(handle.to_string(), work.clone());
        Ok(Some(work))
    }
}

/// **The picture of one piece of work**, or `None` when the handle names nothing.
pub fn picture_of(
    now: &Moment,
    root: &EntityId,
    bound: usize,
) -> Result<Option<Picture>, MemoryError> {
    dependencies::picture(&root.0, &mut reader(now, now.instance()?), bound)
}

impl Landed<'_> {
    /// **Name the reads a dependency makes useful, on the first write in a
    /// session that sets `depends_on`**, beside the hint about a dependency
    /// that can never finish. Gated on the write setting the key on a
    /// project's work, never on the verb: a write that sets other keys spends
    /// nothing, and the four verbs that take `sets` share one ledger row.
    pub(super) fn depends_on(&self, fact: &Fact) -> Vec<Layer> {
        let held = names_a_need(fact).then(|| fact.fields[DEPENDS_ON].as_str());
        let hint = held.map(|held| self.never_finishes(held));
        let hint = hint.and_then(|hint| self.or_left("hint", hint));
        let read = held.is_some() && is_project_work(fact.subject.kind());
        let read = read.then(|| {
            let (lesson, text) = (DEPENDS_ON_READ_DOMAIN, DEPENDS_ON_READ_TEACHING);
            Layer::lesson("depends_on_read_note", lesson, text)
        });
        hint.into_iter().chain(read).collect()
    }

    /// **Tell new work that needs nothing, and that nothing needs, how to join
    /// the tree**, once a session. Gated on the work and on its needs: a write
    /// that names a need says it already, and a project is not a piece of work to
    /// finish.
    pub(super) fn needs_join(&self, made: &EntityId, first: Option<&Fact>) -> Option<Layer> {
        let alone = made.kind() == Some(EntityKind::WORK) && !first.is_some_and(names_a_need);
        (alone && self.now.needed_by(made).is_empty())
            .then(|| Layer::lesson("needs_join_note", NEEDS_JOIN_DOMAIN, NEEDS_JOIN_TEACHING))
    }

    /// **Name each dependency among `held` that can never finish.** The
    /// stored value is kept: the work lands and stays blocked. One that cannot be read is left
    /// out alone.
    fn never_finishes(&self, held: &str) -> Result<Option<Layer>, MemoryError> {
        let instance = self.now.instance()?;
        let never_of = |handle: &str| {
            let Some(thing) = self.now.found(&EntityId(handle.to_string()))? else {
                return Ok(false);
            };
            let finishes = completion(thing.row.kind.as_token(), &thing.fields()?, instance);
            Ok(finishes == Completion::Never)
        };
        let mut never = jojobot_domain::memory::types::list_items(held);
        never.retain(|handle| self.or_left("hint", never_of(handle)));
        Ok((!never.is_empty()).then(|| {
            crate::answer::hint(format!(
                "{} can never finish, so this work is never ready on it. To wait on a person, \
                 write their handle under `waiting_on`.",
                never.join(", ")
            ))
        }))
    }
}

/// Whether a claim sets what its thing depends on.
fn names_a_need(fact: &Fact) -> bool {
    let held = fact.fields.get(DEPENDS_ON);
    fact.sets.contains(DEPENDS_ON) && held.is_some_and(|held| !held.trim().is_empty())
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
                "needs": &node.needs[..node.needs.len().min(BOUND)],
            });
            if node.needs.len() > BOUND {
                rendered["needs_left_out"] = serde_json::json!({
                    "count": node.needs.len() - BOUND,
                    "how_to_read": "recall this handle: its depends_on names them all",
                });
            }
            if let Some(status) = &node.status {
                rendered["status"] = status.clone().into();
            }
            if let Some(waiting_on) = &node.waiting_on {
                rendered["waiting_on"] = waiting_on.clone().into();
            }
            super::ready::render(&mut rendered, &node.blockers, super::ready::BLOCKED_BY_ROOM);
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
            "handles": &picture.unread[..picture.unread.len().min(BOUND)],
            "how_to_read": PICTURE_HOW_TO_READ,
        });
    }
    block
}

/// **What finishing one piece of work lets start**, or `None` when the handle names nothing.
///
/// The walk goes up from the root through the State's reverse index (one read per piece of work
/// that is entered), and reads each dependant and what it depends on once, to know what else
/// holds it. It stops where the domain's walk stops, at `bound` dependants. The cost follows the
/// dependants, never the size of the corpus.
pub fn unblocks_of(
    now: &Moment,
    root: &EntityId,
    bound: usize,
) -> Result<Option<Unblocks>, MemoryError> {
    dependencies::unblocks(
        &root.0,
        &mut reader(now, now.instance()?),
        &|handle| {
            now.needed_by(&EntityId(handle.into()))
                .into_iter()
                .map(|id| id.0)
                .collect()
        },
        bound,
    )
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
            "handles": &found.unread[..found.unread.len().min(BOUND)],
            "how_to_read": UNBLOCKS_HOW_TO_READ,
        });
    }
    block
}

/// The most characters a picture may take of an answer. One that is larger is asked for again
/// with a smaller bound, which names what it left out.
const ROOM: usize = 12_000;

/// **The `dependencies` block for a question about one named piece of work**, or `None` when the
/// handle names nothing: the picture of what is under it, and `unblocks`, what finishing it lets
/// start. One that does not fit even with a single piece of work says so and how large it is.
pub fn block_of(
    now: &Moment,
    root: &EntityId,
    room: usize,
) -> Result<Option<serde_json::Value>, MemoryError> {
    let mut bound = BOUND;
    loop {
        let Some(picture) = picture_of(now, root, bound)? else {
            return Ok(None);
        };
        let mut block = render(&picture);
        if let Some(found) = unblocks_of(now, root, bound)? {
            block["unblocks"] = render_unblocks(&found);
        }
        if crate::answer::served_len(&block) <= room.min(ROOM) {
            return Ok(Some(block));
        }
        if bound == 1 {
            let whole = picture_of(now, root, BOUND)?.map_or(0, |whole| whole.nodes.len());
            let freed = unblocks_of(now, root, BOUND)?.map_or(0, |found| found.nodes.len());
            return Ok(Some(serde_json::json!({
                "root": picture.root,
                "left_out": {
                    "count": whole,
                    "unblocks": freed,
                    "how_to_read": "this answer has no room for the picture: ask again with keys \
                                    naming only depends_on, which leaves room for it",
                },
            })));
        }
        bound /= 2;
    }
}
