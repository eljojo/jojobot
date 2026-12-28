//! "I renamed the project. Does the view I saved for it still list its work?"

use serde_json::json;

use super::dsl::Story;

/// A view that names a thing as its `parent` reaches it after a rename.
#[tokio::test]
async fn a_view_that_names_its_parent_still_lists_its_work_after_a_rename() {
    let (_story, s) = Story::begin_with_session("bot:gamma").await;
    s.add("project:atlas", "Atlas").await;
    s.call(
        "add_entity",
        json!({"kind": "work", "handle": "omega", "name": "omega", "parent": "project:atlas",
               "source": "user-named", "sets": {"status": "next"}}),
    )
    .await;
    s.call(
        "add_entity",
        json!({"kind": "view", "root": true, "handle": "atlas-children", "name": "Atlas children",
               "source": "user-named", "sets": {"parent": "project:atlas"}}),
    )
    .await;
    s.call(
        "rename_entity",
        json!({"handle": "project:atlas", "to": "project:sigma"}),
    )
    .await;

    s.call("recall", json!({"view": "atlas-children"}))
        .await
        .says("work:omega");
}
