use super::*;
use crate::memory::filter::Subject;
use crate::memory::readiness::Why;
use std::collections::BTreeMap;

/// A board of work items, by handle: status, what each depends on and what it waits on.
struct Board {
    named: BTreeMap<String, BTreeMap<String, String>>,
    instance: BTreeMap<String, String>,
}

impl Board {
    fn new() -> Board {
        Board {
            named: BTreeMap::new(),
            instance: BTreeMap::new(),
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
}

impl Lookup for Board {
    fn thing(&self, handle: &str) -> Option<Subject<'_>> {
        self.named.get(handle).map(|fields| Subject {
            kind: "work",
            fields,
            archived: false,
        })
    }

    fn instance(&self) -> &BTreeMap<String, String> {
        &self.instance
    }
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
