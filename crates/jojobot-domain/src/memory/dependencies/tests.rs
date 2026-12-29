use super::*;
use crate::log::claims::Moment;
use crate::log::claims::tests::state_of;
use crate::memory::readiness::{Why, tests::holding};
use std::collections::BTreeMap;

/// A board of work items, by handle: status, what each depends on and what it waits on.
struct Board {
    named: BTreeMap<String, BTreeMap<String, String>>,
}

impl Board {
    fn new() -> Board {
        Board {
            named: BTreeMap::new(),
        }
    }

    /// A work item with its status and the handles it depends on.
    fn work(mut self, handle: &str, status: &str, needs: &[&str]) -> Board {
        let mut fields = BTreeMap::new();
        fields.insert("status".to_string(), status.to_string());
        if !needs.is_empty() {
            fields.insert("depends_on".to_string(), needs.join(", "));
        }
        self.named.insert(handle.to_string(), fields);
        self
    }

    fn waiting(mut self, handle: &str, on: &str) -> Board {
        self.named
            .get_mut(handle)
            .expect("the item exists")
            .insert("waiting_on".to_string(), on.to_string());
        self
    }

    fn moment(&self) -> Moment {
        let rows: Vec<_> = self
            .named
            .iter()
            .map(|(handle, fields)| {
                let sets: Vec<_> = fields
                    .iter()
                    .map(|(key, value)| (key.as_str(), value.as_str()))
                    .collect();
                (handle, sets)
            })
            .collect();
        let things: Vec<_> = rows
            .iter()
            .map(|(handle, sets)| holding(handle, sets))
            .collect();
        Moment::of_state(state_of(&things))
    }
}

fn picture(root: &str, board: &Board, bound: usize) -> Picture {
    let now = board.moment();
    super::picture(root, &mut |key| now.work_named(key).map(Rc::new), bound).unwrap()
}

fn unblocks(
    root: &str,
    board: &Board,
    reverse: &dyn Fn(&str) -> Vec<String>,
    bound: usize,
) -> Unblocks {
    let now = board.moment();
    super::unblocks(
        root,
        &mut |key| now.work_named(key).map(Rc::new),
        reverse,
        bound,
    )
    .unwrap()
}

fn handles(picture: &Picture) -> Vec<&str> {
    picture
        .nodes
        .iter()
        .map(|node| node.handle.as_str())
        .collect()
}

fn node<'a>(picture: &'a Picture, handle: &str) -> &'a Node {
    picture
        .nodes
        .iter()
        .find(|node| node.handle == handle)
        .unwrap_or_else(|| panic!("{handle} is in the picture: {picture:?}"))
}

/// **A chain of three whose root is blocked two hops down names both hops.** The root's own
/// blocker is its direct dependency; the picture carries the next hop under that dependency, and
/// the unmet leaf at the bottom.
#[test]
fn a_chain_of_three_names_both_hops_and_the_leaf() {
    let board = Board::new()
        .work("work:alpha", "now", &["work:beta"])
        .work("work:beta", "now", &["work:gamma"])
        .work("work:gamma", "now", &[]);
    let picture = picture("work:alpha", &board, 100);
    assert_eq!(handles(&picture), ["work:alpha", "work:beta", "work:gamma"]);
    assert_eq!(node(&picture, "work:alpha").needs, ["work:beta"]);
    assert_eq!(node(&picture, "work:beta").needs, ["work:gamma"]);
    assert!(node(&picture, "work:gamma").ready);
    assert!(!node(&picture, "work:alpha").ready);
    assert_eq!(
        node(&picture, "work:beta").blockers,
        [Blocker::Dependency {
            handle: "work:gamma".into(),
            why: Why::Unfinished
        }]
    );
    assert!(picture.unread.is_empty());
}

/// **Finished work is not in the picture, and does not block.**
#[test]
fn finished_work_leaves_the_picture() {
    let board = Board::new()
        .work("work:alpha", "now", &["work:beta", "work:gamma"])
        .work("work:beta", "done", &[])
        .work("work:gamma", "now", &[]);
    let picture = picture("work:alpha", &board, 100);
    assert_eq!(handles(&picture), ["work:alpha", "work:gamma"]);
    assert_eq!(node(&picture, "work:alpha").needs, ["work:gamma"]);
}

/// **`frees` counts the dependants that would become ready, and only those.** Delta needs zeta
/// and omega; epsilon needs zeta alone: zeta frees epsilon only. Once omega is finished, zeta
/// frees delta as well.
#[test]
fn frees_counts_only_the_dependants_that_would_be_ready() {
    let release = |omega: &str| {
        Board::new()
            .work("work:theta", "now", &["work:delta", "work:epsilon"])
            .work("work:delta", "now", &["work:zeta", "work:omega"])
            .work("work:epsilon", "now", &["work:zeta"])
            .work("work:zeta", "now", &[])
            .work("work:omega", omega, &[])
    };
    let before = picture("work:theta", &release("now"), 100);
    assert_eq!(node(&before, "work:zeta").frees, 1);
    assert_eq!(
        node(&before, "work:omega").frees,
        0,
        "delta still needs zeta, so omega alone frees nothing"
    );
    let after = picture("work:theta", &release("done"), 100);
    assert_eq!(node(&after, "work:zeta").frees, 2);
}

/// **A dependant that waits on something else is not freed.**
#[test]
fn a_dependant_that_still_waits_on_a_person_is_not_freed() {
    let board = Board::new()
        .work("work:alpha", "now", &["work:beta"])
        .work("work:beta", "now", &[])
        .waiting("work:alpha", "person:lisa");
    let picture = picture("work:alpha", &board, 100);
    assert_eq!(node(&picture, "work:beta").frees, 0);
}

/// **A shared join is listed once and is not a cycle; a loop is named as one.** Zeta is under
/// delta and under epsilon. Separately, beta and delta need each other.
#[test]
fn a_shared_join_is_once_and_a_loop_is_named() {
    let join = Board::new()
        .work("work:theta", "now", &["work:delta", "work:epsilon"])
        .work("work:delta", "now", &["work:zeta"])
        .work("work:epsilon", "now", &["work:zeta"])
        .work("work:zeta", "now", &[]);
    let joined = picture("work:theta", &join, 100);
    assert_eq!(
        joined
            .nodes
            .iter()
            .filter(|node| node.handle == "work:zeta")
            .count(),
        1
    );
    assert!(joined.cycles.is_empty(), "{joined:?}");

    let looped = Board::new()
        .work("work:theta", "now", &["work:beta"])
        .work("work:beta", "now", &["work:delta"])
        .work("work:delta", "now", &["work:beta"]);
    let looped = picture("work:theta", &looped, 100);
    assert_eq!(looped.cycles, [["work:beta", "work:delta"]]);
    assert_eq!(handles(&looped), ["work:theta", "work:beta", "work:delta"]);
}

/// **A bound leaves a pointer, not a total.** Four in a chain with room for two enters two and
/// names the next handle it did not enter.
#[test]
fn a_bound_names_what_it_did_not_enter() {
    let board = Board::new()
        .work("work:alpha", "now", &["work:beta"])
        .work("work:beta", "now", &["work:gamma"])
        .work("work:gamma", "now", &["work:delta"])
        .work("work:delta", "now", &[]);
    let picture = picture("work:alpha", &board, 2);
    assert_eq!(handles(&picture), ["work:alpha", "work:beta"]);
    assert_eq!(picture.unread, ["work:gamma"]);
}

/// **A piece of work that needs only itself frees nothing and is named as a loop.** Finishing it
/// makes it finished, not ready, and no other work waits on it.
#[test]
fn a_self_loop_frees_nothing_and_is_named() {
    let board = Board::new().work("work:alpha", "now", &["work:alpha"]);
    let picture = picture("work:alpha", &board, 100);
    assert_eq!(node(&picture, "work:alpha").frees, 0, "{picture:?}");
    assert_eq!(picture.cycles, [["work:alpha"]]);
}

/// The things that depend on a handle, in handle order: the reverse of `depends_on` over a board.
fn needed_by(board: &Board) -> impl Fn(&str) -> Vec<String> + '_ {
    move |handle| {
        board
            .named
            .iter()
            .filter(|(_, fields)| {
                fields
                    .get("depends_on")
                    .is_some_and(|held| held.split(',').any(|item| item.trim() == handle))
            })
            .map(|(name, _)| name.clone())
            .collect()
    }
}

fn dependants(unblocks: &Unblocks) -> Vec<(&str, usize, bool)> {
    unblocks
        .nodes
        .iter()
        .map(|node| (node.handle.as_str(), node.depth, node.freed))
        .collect()
}

/// **Finishing the root frees the first dependant only.** Beta needs the root and gamma needs
/// beta: finishing the root lets beta start, and gamma stays held by beta.
#[test]
fn finishing_the_root_frees_the_first_dependant_and_not_the_next() {
    let board = Board::new()
        .work("work:alpha", "now", &[])
        .work("work:beta", "now", &["work:alpha"])
        .work("work:gamma", "now", &["work:beta"]);
    let unblocks = unblocks("work:alpha", &board, &needed_by(&board), 100);
    assert_eq!(
        dependants(&unblocks),
        [("work:beta", 1, true), ("work:gamma", 2, false)]
    );
    assert!(unblocks.unread.is_empty());
}

/// **A dependant that waits on a second input is not freed.** Beta needs the root and another
/// unfinished thing; gamma needs the root and waits on a person; delta needs only the root.
#[test]
fn a_dependant_waiting_on_a_second_input_is_not_freed() {
    let board = Board::new()
        .work("work:alpha", "now", &[])
        .work("work:omega", "now", &[])
        .work("work:beta", "now", &["work:alpha", "work:omega"])
        .work("work:gamma", "now", &["work:alpha"])
        .waiting("work:gamma", "person:lisa")
        .work("work:delta", "now", &["work:alpha"]);
    let unblocks = unblocks("work:alpha", &board, &needed_by(&board), 100);
    assert_eq!(
        dependants(&unblocks),
        [
            ("work:beta", 1, false),
            ("work:delta", 1, true),
            ("work:gamma", 1, false)
        ]
    );
}

/// **Finished work is not unblocked, and a finished root unblocks nothing.**
#[test]
fn finished_work_unblocks_nothing_and_is_not_unblocked() {
    let board = Board::new()
        .work("work:alpha", "now", &[])
        .work("work:beta", "done", &["work:alpha"])
        .work("work:gamma", "now", &["work:alpha"]);
    let unblocks = unblocks("work:alpha", &board, &needed_by(&board), 100);
    assert_eq!(dependants(&unblocks), [("work:gamma", 1, true)]);
    let finished =
        Board::new()
            .work("work:alpha", "done", &[])
            .work("work:beta", "now", &["work:alpha"]);
    assert!(
        self::unblocks("work:alpha", &finished, &needed_by(&finished), 100)
            .nodes
            .is_empty()
    );
}

/// **A bound names what it did not enter, and a loop does not repeat a node.** Three dependants
/// in a row with room for two; and two things that need each other and the root.
#[test]
fn the_upward_walk_is_bounded_and_does_not_repeat() {
    let chain = Board::new()
        .work("work:alpha", "now", &[])
        .work("work:beta", "now", &["work:alpha"])
        .work("work:gamma", "now", &["work:beta"])
        .work("work:delta", "now", &["work:gamma"]);
    let cut = unblocks("work:alpha", &chain, &needed_by(&chain), 2);
    assert_eq!(
        dependants(&cut),
        [("work:beta", 1, true), ("work:gamma", 2, false)]
    );
    assert_eq!(cut.unread, ["work:delta"]);

    let looped = Board::new()
        .work("work:alpha", "now", &[])
        .work("work:beta", "now", &["work:alpha", "work:gamma"])
        .work("work:gamma", "now", &["work:beta"]);
    let looped = unblocks("work:alpha", &looped, &needed_by(&looped), 100);
    assert_eq!(looped.nodes.len(), 2, "{looped:?}");
}
