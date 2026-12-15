//! "Why does my bot's page list a row of note ids I never wrote?"
//!
//! **A thing's page leaves out jojobot's bookkeeping keys exactly as `recall`
//! does**, decided by the one function `recall` asks (rule 598): the release
//! notes a bot was told and the stamp defrag sets on a thing it touched. Each case
//! reads the Fields table of the page, and each is paired with an ordinary key on
//! the same thing, which the table still shows. The keys are written by the
//! code that writes them in production: a bot made through the surface, a bot an
//! older build made and the start sends the notes, and a thing defrag marks.

use serde_json::json;

use super::dsl::Story;

/// **A thing defrag marked reviewed shows no `defragged_at` row.** The stamp is
/// set by defrag's own write, and a read that names it proves the thing holds it.
/// The paired positive is an ordinary key on the same thing, which the table shows.
#[tokio::test]
async fn a_page_shows_no_row_for_the_stamp_defrag_leaves() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("person:homer", "Homer").await;
    s.call(
        "capture",
        json!({"subject": "person:homer", "content": "likes donuts",
               "provenance": "testimony", "sets": {"favourite_colour": "green"}}),
    )
    .await;
    let defrag = story.as_bot("bot:defrag").await;
    defrag
        .call(
            "update_entity",
            json!({"handle": "person:homer", "reviewed": true}),
        )
        .await;
    let held = s
        .call(
            "recall",
            json!({"subject": "person:homer", "keys": ["defragged_at"]}),
        )
        .await
        .json();
    assert!(
        held["objects"][0]["fields"]["defragged_at"].is_string(),
        "homer holds the stamp the page must not show: {held}"
    );

    let fields = story.page("person:homer").await.section("fields");
    fields.says("favourite_colour");
    fields.never_says("defragged_at");
}
