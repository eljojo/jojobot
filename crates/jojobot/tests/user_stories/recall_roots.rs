//! "Where does the tree start?"
//!
//! The assistant asks recall for the roots: the things that sit under nothing
//! standing. A thing filed under a standing parent is not one. A thing whose
//! parent was archived is, because nothing standing answers to that parent any
//! more, and it comes back to the tree the day the parent does.

use serde_json::json;

use super::dsl::Story;

const BOARD: &str = "project:atlas";
const CARD: &str = "work:sigma";
const CHILD_CARD: &str = "work:tau";
const LOOSE_CARD: &str = "work:upsilon";

#[tokio::test]
async fn the_roots_are_the_things_under_nothing_standing() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add(BOARD, "Roots story board").await;
    s.add(LOOSE_CARD, "Roots story loose card").await;
    for (handle, parent) in [(CARD, BOARD), (CHILD_CARD, CARD)] {
        let (kind, slug) = handle.split_once(':').expect("a handle");
        s.call(
            "add_entity",
            json!({"kind": kind, "handle": slug, "name": handle, "source": "user-named",
                   "parent": parent}),
        )
        .await;
    }

    let found = s.call("recall", json!({"roots": true})).await.ids();
    assert!(found.contains(&BOARD.to_string()), "{found:?}");
    assert!(
        !found.contains(&CARD.to_string()) && !found.contains(&CHILD_CARD.to_string()),
        "a child of a standing thing is not a root: {found:?}"
    );

    // The board is archived, so nothing standing answers to it, and its card is
    // a root. The card's own child still sits under a standing thing.
    s.call(
        "archive_entity",
        json!({"handle": BOARD, "reason": "story: the parent goes"}),
    )
    .await;
    let after = s.call("recall", json!({"roots": true})).await.ids();
    assert!(after.contains(&CARD.to_string()), "{after:?}");
    assert!(!after.contains(&BOARD.to_string()), "{after:?}");
    assert!(!after.contains(&CHILD_CARD.to_string()), "{after:?}");
}

/// "I put the board under its own card's card by mistake." **A thing is not moved
/// under what sits under it**: the three would leave the tree together, under no root.
/// The refusal names each thing on the way up and the call to make first. **Paired**:
/// nothing moved, and with that call made the same move lands.
#[tokio::test]
async fn a_thing_moved_under_its_own_descendant_is_refused_and_keeps_its_root() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add(BOARD, "Atlas").await;
    s.add(LOOSE_CARD, "Upsilon").await;
    s.add_under(BOARD, CARD, "Sigma").await;
    s.add_under(CARD, CHILD_CARD, "Tau").await;
    let same =
        |handle: &str, parent: &str| json!({"handle": handle, "to": handle, "parent": parent});

    let refused = s.refused("rename_entity", same(BOARD, CHILD_CARD)).await;
    for named in [CHILD_CARD, CARD, BOARD, "rename_entity"] {
        refused.says(named);
    }
    let roots = s.call("recall", json!({"roots": true})).await.ids();
    assert!(roots.contains(&BOARD.to_string()), "{roots:?}");

    s.call("rename_entity", same(CHILD_CARD, LOOSE_CARD)).await;
    s.call("rename_entity", same(BOARD, CHILD_CARD)).await;
    let roots = s.call("recall", json!({"roots": true})).await.ids();
    assert!(
        roots.contains(&LOOSE_CARD.to_string()) && !roots.contains(&BOARD.to_string()),
        "the board sits under the card that left it: {roots:?}"
    );
}
