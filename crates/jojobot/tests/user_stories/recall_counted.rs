//! "How much sits under each of these, and when was each last written?"
//!
//! The assistant asks recall to count a selection. Each object then says how many
//! live things sit directly under it, how many were archived, and how many stand
//! anywhere below it, and the instant of its newest write. A call that does not ask
//! gets neither.

use serde_json::{Value, json};

use super::dsl::{Session, Story};

const BOARD: &str = "project:atlas";
const CARD: &str = "work:sigma";
const CHILD_CARD: &str = "work:tau";
const GONE_CARD: &str = "work:omega";

fn object<'a>(answer: &'a Value, handle: &str) -> &'a Value {
    answer["objects"]
        .as_array()
        .unwrap_or_else(|| panic!("the answer lists objects: {answer}"))
        .iter()
        .find(|object| object["id"] == handle)
        .unwrap_or_else(|| panic!("{handle} is in the answer: {answer}"))
}

/// The instant an object says its newest write happened.
fn instant(object: &Value) -> jiff::Timestamp {
    object["written_at"]
        .as_str()
        .and_then(|at| at.parse().ok())
        .unwrap_or_else(|| panic!("written_at is an instant: {object}"))
}

#[tokio::test]
async fn a_counted_selection_says_what_sits_under_each_object_and_when_it_was_written() {
    let story = Story::begin("bot:otto").await;
    let s = story.session().await.asking_whole();
    s.add(BOARD, "Counted story board").await;
    for (handle, parent) in [(CARD, BOARD), (CHILD_CARD, CARD), (GONE_CARD, BOARD)] {
        let (kind, slug) = handle.split_once(':').expect("a handle");
        s.call(
            "add_entity",
            json!({"kind": kind, "handle": slug, "name": handle, "source": "user-named",
                   "parent": parent}),
        )
        .await;
    }
    s.call(
        "archive_entity",
        json!({"handle": GONE_CARD, "reason": "story: one child goes"}),
    )
    .await;
    let before_the_capture = jiff::Timestamp::now();
    s.call(
        "capture",
        json!({"subject": CHILD_CARD, "content": "The card was written to.",
               "provenance": "observation",
               "fields": {"read_from": "the story", "read_ref": "a capture"}}),
    )
    .await;
    let after_the_capture = jiff::Timestamp::now();

    let plain = s.call("recall", json!({"roots": true})).await.json();
    let board = object(&plain, BOARD);
    assert!(
        board.get("children").is_none() && board.get("written_at").is_none(),
        "an uncounted call carries neither: {board}"
    );

    let counted = s
        .call("recall", json!({"roots": true, "counted": true}))
        .await
        .json();
    let board = object(&counted, BOARD);
    assert_eq!(board["children"]["count"], 1, "{board}");
    assert_eq!(board["children"]["archived"], 1, "{board}");
    assert_eq!(board["children"]["subtree"], 2, "{board}");
    let board_written = instant(board);
    assert!(
        board_written < before_the_capture,
        "the board was last written before the capture: {board}"
    );

    let by_kind = s
        .call("recall", json!({"kind": "work", "counted": true}))
        .await
        .json();
    let leaf = object(&by_kind, CHILD_CARD);
    assert!(leaf.get("children").is_none(), "a leaf has none: {leaf}");
    let leaf_written = instant(leaf);
    assert!(
        before_the_capture <= leaf_written && leaf_written <= after_the_capture,
        "the leaf's instant is its capture's, not its creation: {leaf} (taken between \
         {before_the_capture} and {after_the_capture})"
    );
    assert!(
        board_written < leaf_written,
        "a later write to the leaf does not move the board's instant: {board} against {leaf}"
    );
}

/// The answer to one question on the first page, on a page of one, and past the end.
async fn on_every_page(s: &Session, question: Value) -> [Value; 3] {
    let mut answers = Vec::new();
    for page in [json!({}), json!({"limit": 1}), json!({"offset": 50})] {
        let mut asked = question.clone();
        for (name, value) in page.as_object().expect("a page is named arguments") {
            asked[name] = value.clone();
        }
        answers.push(s.call("recall", asked).await.json());
    }
    answers.try_into().expect("three pages")
}

/// A project with three live cards, two archived ones and one merged away.
/// One live card says which day its claim happened; the others do not. The claim of that
/// card and of one archived card says a mood; the other archived card says none.
async fn a_board_with_cards_left_out(s: &Session) {
    s.add(BOARD, "Counted story board").await;
    for (handle, colour) in [
        (CARD, "red"),
        (CHILD_CARD, "red"),
        ("work:gamma", "red"),
        (GONE_CARD, "red"),
        ("work:delta", "blue"),
        ("work:epsilon", "red"),
    ] {
        let (kind, slug) = handle.split_once(':').expect("a handle");
        s.call(
            "add_entity",
            json!({"kind": kind, "handle": slug, "name": handle, "source": "user-named",
                   "parent": BOARD}),
        )
        .await;
        let mut claim = json!({"subject": handle, "content": "The card has a colour.",
                               "provenance": "testimony", "sets": {"colour": colour}});
        if handle == CARD {
            claim["happened_at"] = json!("2026-10-10");
        }
        if handle == CARD || handle == GONE_CARD {
            claim["fields"] = json!({"mood": "glad"});
        }
        s.call("capture", claim).await;
    }
    for gone in [GONE_CARD, "work:delta"] {
        s.call(
            "archive_entity",
            json!({"handle": gone, "reason": "story: it goes"}),
        )
        .await;
    }
    s.call(
        "merge_entities",
        json!({"duplicate": "work:epsilon", "survivor": CARD, "reason": "one card twice"}),
    )
    .await;
}

#[tokio::test]
async fn what_a_browse_left_out_is_counted_the_same_on_every_page() {
    let story = Story::begin("bot:otto").await;
    let s = story.session().await.asking_whole();
    a_board_with_cards_left_out(&s).await;
    let cards = json!({"kind": "work", "parent": BOARD});

    for answer in on_every_page(&s, cards.clone()).await {
        assert_eq!(answer["archived_excluded"], 2, "{answer}");
        assert_eq!(answer["merged_excluded"], 1, "{answer}");
    }

    let mut red = cards.clone();
    red["where"] = json!("colour = red");
    for answer in on_every_page(&s, red).await {
        assert_eq!(answer["archived_excluded"], 1, "{answer}");
    }

    let mut glad = cards.clone();
    glad["fields"] = json!([{"key": "mood", "value": "glad", "scope": "record"}]);
    for answer in on_every_page(&s, glad).await {
        assert_eq!(
            answer["archived_excluded"], 1,
            "the archived card with an answering claim is counted, and the other is not: {answer}"
        );
    }

    let mut near = cards;
    near["near"] = json!({"day": "2026-10-10", "clock": "happened_at"});
    // The two claims with no day, the merged card's claim and the merge's own record.
    for answer in on_every_page(&s, near).await {
        assert_eq!(answer["near_unplaced"], 4, "{answer}");
    }
}

#[tokio::test]
async fn another_bots_runs_are_withheld_the_same_on_every_page() {
    let story = Story::begin("bot:otto").await;
    let s = story.session().await.asking_whole();
    let runs = json!({"kind": "session"});
    let before = s.call("recall", runs.clone()).await.json()["withheld"]
        .as_u64()
        .expect("a count");
    s.add("bot:alpha", "Alpha").await;
    let alpha = story.as_bot("bot:alpha").await;
    alpha.add("thing:epsilon", "Epsilon").await;

    let mut none_match = runs.clone();
    none_match["fields"] = json!([{"key": "colour", "value": "green"}]);
    for question in [runs, none_match] {
        for answer in on_every_page(&s, question).await {
            assert_eq!(answer["withheld"], before + 1, "{answer}");
        }
    }
}
