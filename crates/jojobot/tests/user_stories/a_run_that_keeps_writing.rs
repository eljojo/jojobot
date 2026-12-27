//! "Does my journal say what I wrote?"
//!
//! An entry keeps its words and its lines, and loses the space around them.

use serde_json::json;

use super::dsl::Story;

#[tokio::test]
async fn an_entry_keeps_its_lines_and_loses_the_space_around_them() {
    let (_story, s) = Story::begin_with_session("bot:gamma").await;
    let read = json!({"subject": format!("session:{}", s.run()), "prose": true});

    s.journal("  swept the flue\r\nand the grate \n\n").await;
    let written = s.call("recall", read.clone()).await.json();
    assert_eq!(
        written["objects"][0]["prose"], "swept the flue\nand the grate",
        "{written}"
    );

    s.call(
        "amend_journal",
        json!({"entry": "\n  swept both\r\nand oiled the hinge  "}),
    )
    .await;
    let rewritten = s.call("recall", read).await.json();
    assert_eq!(
        rewritten["objects"][0]["prose"], "swept both\nand oiled the hinge",
        "{rewritten}"
    );
}
