//! **One dependency picture of a piece of work**, computed once from what things hold now.
//!
//! The picture is the work and everything under it that is not finished, each once, with what
//! stops it, which of those are the unmet leaves, how many other pieces of work finishing it
//! would let start (`frees`) and the loops among them. It reads the same `depends_on` and the
//! same readiness predicate as [`super::readiness`]; nothing here has a second idea of ready.

use super::completion::{Completion, completion};
use super::filter::Lookup;
use super::kinds::STATUS;
use super::readiness::{Blocker, DEPENDS_ON, WAITING_ON, Why, blocked_by};
use super::types::list_items;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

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

/// **Walk the dependencies of `root` and answer the picture**, entering at most `bound` nodes.
///
/// The walk is breadth first over `depends_on` and reads each node once, so the cost is the
/// nodes and the edges between them, never a read per question. A dependency that is finished is
/// not a node; one that names nothing is no node either, and the dependant's blockers say so.
pub fn picture(root: &str, lookup: &dyn Lookup, bound: usize) -> Picture {
    let mut picture = Picture {
        root: root.to_string(),
        ..Picture::default()
    };
    let mut seen: BTreeSet<String> = BTreeSet::from([root.to_string()]);
    let mut queue: VecDeque<String> = VecDeque::from([root.to_string()]);
    while let Some(handle) = queue.pop_front() {
        let Some(subject) = lookup.thing(&handle) else {
            continue;
        };
        if picture.nodes.len() >= bound {
            picture.unread.push(handle);
            continue;
        }
        let mut needs = Vec::new();
        let held = subject.fields.get(DEPENDS_ON).map_or("", String::as_str);
        for dependency in list_items(held) {
            let Some(named) = lookup.thing(dependency) else {
                continue;
            };
            if completion(named.kind, named.fields, lookup.instance()) == Completion::Met {
                continue;
            }
            needs.push(dependency.to_string());
            if seen.insert(dependency.to_string()) {
                queue.push_back(dependency.to_string());
            }
        }
        let blockers = blocked_by(&subject, lookup);
        picture.nodes.push(Node {
            handle,
            ready: blockers.is_empty(),
            blockers,
            status: subject.fields.get(STATUS).cloned(),
            waiting_on: subject.fields.get(WAITING_ON).cloned(),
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
    picture
}

/// **How many nodes would be ready if `handle` were finished now**: those that need it and are
/// stopped by nothing else. One predicate with readiness: the node's own blockers, as
/// [`blocked_by`] answers them, are exactly that dependency and no other.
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
/// the root and the root is the only thing holding it: its blockers, as [`blocked_by`] answers
/// them, are exactly that dependency.
pub fn unblocks(
    root: &str,
    lookup: &dyn Lookup,
    needed_by: &dyn Fn(&str) -> Vec<String>,
    bound: usize,
) -> Unblocks {
    let mut found = Unblocks {
        root: root.to_string(),
        ..Unblocks::default()
    };
    let Some(top) = lookup.thing(root) else {
        return found;
    };
    if completion(top.kind, top.fields, lookup.instance()) == Completion::Met {
        return found;
    }
    let mut seen: BTreeSet<String> = BTreeSet::from([root.to_string()]);
    let mut queue: VecDeque<(String, usize)> = VecDeque::from([(root.to_string(), 0)]);
    while let Some((handle, depth)) = queue.pop_front() {
        for dependant in needed_by(&handle) {
            if !seen.insert(dependant.clone()) {
                continue;
            }
            let Some(subject) = lookup.thing(&dependant) else {
                continue;
            };
            if completion(subject.kind, subject.fields, lookup.instance()) == Completion::Met {
                continue;
            }
            if found.nodes.len() >= bound {
                found.unread.push(dependant);
                continue;
            }
            let freed = depth == 0 && {
                let blockers = blocked_by(&subject, lookup);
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
    found
}

#[cfg(test)]
mod tests;
