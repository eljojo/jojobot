//! **One dependency picture of a piece of work**, computed once from what things hold now.
//!
//! The picture is the work and everything under it that is not finished, each once, with what
//! stops it, which of those are the unmet leaves, how many other pieces of work finishing it
//! would let start (`frees`) and the loops among them. It reads the same `depends_on` and the
//! same readiness predicate as [`super::readiness`]; nothing here has a second idea of ready.

use super::MemoryError;
use super::readiness::{Blocker, Why, Work};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::rc::Rc;

/// **One unfinished piece of work in the picture.**
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub handle: String,
    /// Whether the work can be started now (the readiness tree holds).
    pub ready: bool,
    /// Everything that stops it, as [`super::readiness::blocked_by`] answers.
    pub blockers: Vec<Blocker>,
    /// The status the work holds, as recorded.
    pub status: Option<String>,
    /// What the work is waiting on, as it is held.
    pub waiting_on: Option<String>,
    /// The unfinished things it depends on, by handle, in the order it names them.
    pub needs: Vec<String>,
    /// How many other pieces of work in the picture would be ready if this one were finished now.
    pub frees: usize,
}

/// **The picture.**
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Picture {
    pub root: String,
    /// The work, breadth first from the root, each once.
    pub nodes: Vec<Node>,
    /// Each loop among the nodes, by the handles in it, sorted.
    pub cycles: Vec<Vec<String>>,
    /// Handles the walk reached and did not enter because of the bound. Empty means the picture is whole.
    pub unread: Vec<String>,
}

/// One read per reached thing, including a join under two parents.
/// Keep only what answers the walk. A dangling handle is not a read failure.
type Read<'a> = dyn FnMut(&str) -> Result<Option<Rc<Work>>, MemoryError> + 'a;

/// **Walk the dependencies breadth first.** A finished or missing dependency
/// is not a node. It can still block the work that names it.
pub fn picture(
    root: &str,
    read: &mut Read<'_>,
    bound: usize,
) -> Result<Option<Picture>, MemoryError> {
    let Some(top) = read(root)? else {
        return Ok(None);
    };
    let mut picture = Picture {
        root: root.to_string(),
        ..Picture::default()
    };
    let mut seen: BTreeSet<String> = BTreeSet::from([root.to_string()]);
    let mut queue = VecDeque::from([(root.to_string(), top)]);
    while let Some((handle, subject)) = queue.pop_front() {
        if picture.nodes.len() >= bound {
            picture.unread.push(handle);
            continue;
        }
        let mut needs = Vec::new();
        let blockers = subject.blockers::<MemoryError>(|dependency| {
            let Some(named) = read(dependency)? else {
                return Ok(Some(Why::Dangling));
            };
            if !named.finished {
                needs.push(dependency.to_string());
                if seen.insert(dependency.to_string()) {
                    queue.push_back((dependency.to_string(), named.clone()));
                }
            }
            Ok(named.why)
        })?;
        picture.nodes.push(Node {
            handle,
            ready: blockers.is_empty(),
            blockers,
            status: subject.status.clone(),
            waiting_on: subject.waiting.clone(),
            needs,
            frees: 0,
        });
    }
    let freed: Vec<usize> = picture
        .nodes
        .iter()
        .map(|node| frees(&picture.nodes, &node.handle))
        .collect();
    for (node, freed) in picture.nodes.iter_mut().zip(freed) {
        node.frees = freed;
    }
    picture.cycles = cycles(&picture.nodes);
    Ok(Some(picture))
}

/// **How many nodes would be ready if `handle` were finished now**: those that need it and are
/// stopped by nothing else. One predicate with readiness: the node's own blockers, as
/// [`super::readiness::blocked_by`] answers them, are exactly that dependency and no other.
fn frees(nodes: &[Node], handle: &str) -> usize {
    nodes
        .iter()
        // A node that needs itself is held by itself: finishing it ends it and frees no one.
        .filter(|dependant| dependant.handle != handle)
        .filter(|dependant| dependant.needs.iter().any(|need| need == handle))
        .filter(|dependant| {
            dependant.blockers.iter().all(|blocker| {
                matches!(
                    blocker,
                    Blocker::Dependency { handle: held, why: Why::Unfinished } if held == handle
                )
            })
        })
        .count()
}

/// **The loops among the nodes**: each strongly connected set of more than one node, or of one
/// that needs itself, by its handles in order. Tarjan's walk, once over the nodes and edges.
fn cycles(nodes: &[Node]) -> Vec<Vec<String>> {
    struct Walk<'a> {
        edges: BTreeMap<&'a str, &'a [String]>,
        index: BTreeMap<&'a str, usize>,
        low: BTreeMap<&'a str, usize>,
        on_stack: BTreeSet<&'a str>,
        stack: Vec<&'a str>,
        found: Vec<Vec<String>>,
    }
    impl<'a> Walk<'a> {
        fn visit(&mut self, at: &'a str) {
            let number = self.index.len();
            self.index.insert(at, number);
            self.low.insert(at, number);
            self.stack.push(at);
            self.on_stack.insert(at);
            let needs = self.edges.get(at).copied().unwrap_or(&[]);
            for next in needs {
                let next = next.as_str();
                if !self.edges.contains_key(next) {
                    continue;
                }
                if !self.index.contains_key(next) {
                    self.visit(next);
                    let low = self.low[at].min(self.low[next]);
                    self.low.insert(at, low);
                } else if self.on_stack.contains(next) {
                    let low = self.low[at].min(self.index[next]);
                    self.low.insert(at, low);
                }
            }
            if self.low[at] == self.index[at] {
                let mut members = Vec::new();
                while let Some(top) = self.stack.pop() {
                    self.on_stack.remove(top);
                    members.push(top.to_string());
                    if top == at {
                        break;
                    }
                }
                let alone_and_free =
                    members.len() == 1 && !self.edges[at].iter().any(|need| need.as_str() == at);
                if !alone_and_free {
                    members.sort();
                    self.found.push(members);
                }
            }
        }
    }
    let mut walk = Walk {
        edges: nodes
            .iter()
            .map(|node| (node.handle.as_str(), node.needs.as_slice()))
            .collect(),
        index: BTreeMap::new(),
        low: BTreeMap::new(),
        on_stack: BTreeSet::new(),
        stack: Vec::new(),
        found: Vec::new(),
    };
    for node in nodes {
        if !walk.index.contains_key(node.handle.as_str()) {
            walk.visit(node.handle.as_str());
        }
    }
    walk.found.sort();
    walk.found
}

/// **One piece of work that needs the root, directly or through others.**
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dependant {
    pub handle: String,
    /// How many `depends_on` steps lie between it and the root.
    pub depth: usize,
    /// Whether it would be ready if the root were finished now.
    pub freed: bool,
}

/// **What finishing the root lets start.**
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Unblocks {
    pub root: String,
    /// The unfinished things that need the root, breadth first, each once.
    pub nodes: Vec<Dependant>,
    /// Handles the walk reached and did not enter because of the bound.
    pub unread: Vec<String>,
}

/// **Walk up from `root` over the things that need it**, entering at most `bound` of them.
/// `needed_by` answers who depends on a handle. A dependant is `freed` when it is one step from
/// the root and the root is the only thing holding it: its blockers, as [`super::readiness::blocked_by`] answers
/// them, are exactly that dependency.
pub fn unblocks(
    root: &str,
    read: &mut Read<'_>,
    needed_by: &dyn Fn(&str) -> Vec<String>,
    bound: usize,
) -> Result<Option<Unblocks>, MemoryError> {
    let mut found = Unblocks {
        root: root.to_string(),
        ..Unblocks::default()
    };
    let Some(top) = read(root)? else {
        return Ok(None);
    };
    if top.finished {
        return Ok(Some(found));
    }
    let mut seen: BTreeSet<String> = BTreeSet::from([root.to_string()]);
    let mut queue: VecDeque<(String, usize)> = VecDeque::from([(root.to_string(), 0)]);
    while let Some((handle, depth)) = queue.pop_front() {
        for dependant in needed_by(&handle) {
            if !seen.insert(dependant.clone()) {
                continue;
            }
            let Some(subject) = read(&dependant)? else {
                continue;
            };
            if subject.finished {
                continue;
            }
            if found.nodes.len() >= bound {
                found.unread.push(dependant);
                continue;
            }
            // Side inputs of indirect dependants can fail too. Only a direct
            // dependant can be freed, but every entered node owes this check.
            let blockers = subject.blockers::<MemoryError>(|key| {
                Ok(read(key)?.map_or(Some(Why::Dangling), |w| w.why))
            })?;
            let freed = depth == 0 && {
                !blockers.is_empty() && blockers.iter().all(|blocker| {
                    matches!(
                        blocker,
                        Blocker::Dependency { handle: held, why: Why::Unfinished } if held == root
                    )
                })
            };
            found.nodes.push(Dependant {
                handle: dependant.clone(),
                depth: depth + 1,
                freed,
            });
            queue.push_back((dependant, depth + 1));
        }
    }
    Ok(Some(found))
}

#[cfg(test)]
mod tests;
