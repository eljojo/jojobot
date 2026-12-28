//! **Whether a piece of work can be started, and what stops it if it cannot.**
//!
//! Work is ready when it is not itself finished, every thing it `depends_on` is
//! finished, and nothing is held under `waiting_on`. [`blocked_by`] answers the
//! question and says what stops the work: which dependency, or what it waits on.
//! Work is ready exactly when nothing stops it. The cases check that answer
//! against a second statement of the rule.
//!
//! **One hop.** A dependency is finished or it is not. What stops the
//! dependency is its own record's business, so a cycle reads as blocked on both
//! sides and no walk can loop.

use super::EntityId;
use super::completion::{Completion, completion};
use super::types::list_items;
use std::collections::BTreeMap;

/// **A thing as this question sees it**: what kind it is, what it holds, and whether
/// it was archived.
#[derive(Debug, Clone, Copy)]
pub struct Subject<'a> {
    /// The kind token, for the questions that depend on it.
    pub kind: &'a str,
    /// The thing's folded fields.
    pub fields: &'a BTreeMap<String, String>,
    /// Whether the thing is archived.
    pub archived: bool,
}

/// **The things a reference list can name, and the instance's own record.**
pub trait Lookup {
    /// The thing this handle names now, or `None` when it names nothing.
    fn thing(&self, handle: &str) -> Option<Subject<'_>>;
    /// The instance's own fields: what its status words mean.
    fn instance(&self) -> &BTreeMap<String, String>;
}

/// The key a piece of work holds the things it needs finished first under.
pub const DEPENDS_ON: &str = "depends_on";

/// The key a thing is read to hold what needs it under: `depends_on` seen from
/// the input's end. Nothing writes it before release 10.
pub const NEEDED_BY: &str = "needed_by";

/// The value [`NEEDED_BY`] is served as.
pub(crate) fn needed_by_words(needing: &[EntityId]) -> String {
    needing
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

/// The key a piece of work holds what it is waiting on under.
pub const WAITING_ON: &str = "waiting_on";

/// **The ask a view names to get this question.**
pub const ASK: &str = "ready";

/// **The ask a view names to get a whole plan**: every piece of work that is not
/// finished, each with whether it is ready and, when it is not, what stops it.
pub const ASK_PLAN: &str = "plan";

/// **What a view asks about readiness.** Both asks run the same readiness
/// question on each piece of work; they differ in which pieces they keep.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    /// Only the work that can be started now.
    Ready,
    /// All the work that is not finished, ready or not.
    Plan,
}

impl Ask {
    /// Every ask there is.
    pub const ALL: [Ask; 2] = [Ask::Ready, Ask::Plan];

    /// The ask a view's `asks` key names, when it names this question.
    pub fn named(word: &str) -> Option<Ask> {
        match word {
            ASK => Some(Ask::Ready),
            ASK_PLAN => Some(Ask::Plan),
            _ => None,
        }
    }

    /// **Whether work with this verdict stays in the answer.** A ready ask keeps
    /// what is ready. A plan keeps everything the work itself has not ended: a
    /// piece of work that is finished or archived is not part of the plan.
    pub fn keeps(self, ready: bool, blockers: &[Blocker]) -> bool {
        match self {
            Ask::Ready => ready,
            Ask::Plan => !blockers
                .iter()
                .any(|blocker| matches!(blocker, Blocker::Finished | Blocker::Archived)),
        }
    }
}

/// **Why one dependency does not let the work start.**
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// The dependency exists and is not finished.
    Unfinished,
    /// The dependency is archived. An archived thing is not finished.
    Archived,
    /// The handle names nothing.
    Dangling,
    /// The dependency holds a status the instance maps to no shipped word, so it
    /// is not finished.
    UnmappedStatus,
    /// Nothing about the dependency can ever finish it: its kind holds no
    /// status and no carrier ends it. Waiting on a person is `waiting_on`.
    Never,
}

/// **One thing that stops the work.**
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Blocker {
    /// The work is itself finished, so there is nothing to start.
    Finished,
    /// The work is itself archived. Archived work is not started, however it is
    /// named.
    Archived,
    /// A dependency, by the handle the work holds, and why it blocks.
    Dependency { handle: String, why: Why },
    /// What the work waits on, as it is held.
    WaitingOn(String),
}

/// **Everything that stops this work, in the order the work names it**: that
/// it is finished, then the dependencies, then what it waits on. Empty exactly
/// when the work can be started.
pub fn blocked_by(subject: &Subject<'_>, lookup: &dyn Lookup) -> Vec<Blocker> {
    let instance = lookup.instance();
    Work::of(*subject, instance)
        .blockers::<std::convert::Infallible>(|handle| {
            Ok(lookup
                .thing(handle)
                .map_or(Some(Why::Dangling), |s| Work::of(s, instance).why))
        })
        .expect("an in-memory lookup cannot return a read error")
}

/// The answer at one end of an edge. An archived thing can have a finished
/// status. It still blocks a dependant, but the walk stops there.
pub struct Work {
    pub(super) why: Option<Why>,
    pub(super) finished: bool,
    pub(super) status: Option<String>,
    pub(super) waiting: Option<String>,
    pub(super) needs: String,
}

impl Work {
    pub fn of(subject: Subject<'_>, instance: &BTreeMap<String, String>) -> Self {
        let fields = subject.fields;
        let result = completion(subject.kind, fields, instance);
        let why = match result {
            _ if subject.archived => Some(Why::Archived),
            Completion::Met => None,
            Completion::Open => Some(Why::Unfinished),
            Completion::UnmappedStatus(_) => Some(Why::UnmappedStatus),
            Completion::Never => Some(Why::Never),
        };
        Self {
            why,
            finished: result == Completion::Met,
            status: fields.get(super::kinds::STATUS).cloned(),
            waiting: fields.get(WAITING_ON).cloned(),
            needs: fields.get(DEPENDS_ON).cloned().unwrap_or_default(),
        }
    }

    pub(super) fn blockers<E>(
        &self,
        mut check: impl FnMut(&str) -> Result<Option<Why>, E>,
    ) -> Result<Vec<Blocker>, E> {
        let mut blockers = Vec::new();
        if self.why == Some(Why::Archived) {
            blockers.push(Blocker::Archived);
        } else if self.finished {
            blockers.push(Blocker::Finished);
        }
        for handle in list_items(&self.needs) {
            if let Some(why) = check(handle)? {
                blockers.push(Blocker::Dependency {
                    handle: handle.to_string(),
                    why,
                });
            }
        }
        if let Some(waiting) = &self.waiting {
            blockers.push(Blocker::WaitingOn(waiting.clone()));
        }
        Ok(blockers)
    }
}

/// **The loop a write of needs would close**, or none. `forward` answers what
/// a thing needs under a key now; the write adds `subject` needing each of
/// `targets`. The answer is the shortest loop, from `subject` through the
/// things between and back to `subject`. It walks the answers of `forward` and
/// nothing else, so it asks no store (rule 767). The key is handed to
/// `forward` so a relation other than `depends_on` can use the same function.
pub fn closes_a_loop<N: Clone + Ord>(
    key: &str,
    subject: &N,
    targets: &[N],
    forward: impl Fn(&N, &str) -> std::collections::BTreeSet<N>,
) -> Option<Vec<N>> {
    use std::collections::{BTreeMap, VecDeque};
    // Each thing reached, with the thing it was reached from. A target has no
    // parent: the walk starts there.
    let mut came_from: BTreeMap<N, Option<N>> = BTreeMap::new();
    let mut queue: VecDeque<N> = VecDeque::new();
    for target in targets {
        if target == subject {
            return Some(vec![subject.clone(), subject.clone()]);
        }
        if came_from.insert(target.clone(), None).is_none() {
            queue.push_back(target.clone());
        }
    }
    while let Some(thing) = queue.pop_front() {
        for needed in forward(&thing, key) {
            if &needed == subject {
                let mut path = vec![subject.clone()];
                let mut at = Some(thing.clone());
                let mut walked = Vec::new();
                while let Some(step) = at {
                    at = came_from.get(&step).cloned().flatten();
                    walked.push(step);
                }
                path.extend(walked.into_iter().rev());
                path.push(subject.clone());
                return Some(path);
            }
            if !came_from.contains_key(&needed) {
                came_from.insert(needed.clone(), Some(thing.clone()));
                queue.push_back(needed);
            }
        }
    }
    None
}

#[cfg(test)]
pub(super) mod tests;
