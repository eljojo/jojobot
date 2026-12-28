//! Gather search notes through the served verb.

use super::*;
use crate::harness::{handler, handler_staged, json_of};

pub(crate) async fn search_body(handler: &Jojobot, args: Value) -> Value {
    json_of(&handler.call("search", args).await.expect("search answers"))
}

/// Each exclusion uses a call that reaches that reason. The first reason that applies is served.
pub(super) fn mail_exclusions() -> [(&'static str, Value, &'static str); 4] {
    [
        (
            "NotAsked",
            json!({"query": "damper", "include_mail": false}),
            "include_mail",
        ),
        (
            "FactScoped",
            json!({"query": "damper", "include_mail": true, "status": "active"}),
            "status",
        ),
        (
            "TypeFiltered",
            json!({"query": "damper", "include_mail": true, "answers_type": "trip"}),
            "answers_type",
        ),
        (
            "KindFiltered",
            json!({"query": "damper", "include_mail": true, "kind": "person"}),
            "kind",
        ),
    ]
}

pub(crate) async fn coverage_notes() -> Vec<(String, String)> {
    let mut found = vec![(
        "search's unreadable token-saving setting".into(),
        crate::settings::SETTING_UNREADABLE.to_string(),
    )];
    let healthy = handler();
    for (reason, args, _) in mail_exclusions() {
        let answered = search_body(&healthy, args).await;
        found.push((
            format!("search's mail note ({reason})"),
            answered["mail"].to_string(),
        ));
    }
    let args = json!({"query": "damper", "include_mail": true});
    let answered = search_body(&healthy, args).await;
    found.push((
        "search's mail note (searched)".into(),
        answered["mail"].to_string(),
    ));

    let (unsettled, world) = handler_staged();
    // A queued job can settle a real append before search reads its coverage.
    world.writer().set_behind(true);
    let answered = search_body(&unsettled, json!({"query": "damper"})).await;
    world.writer().set_behind(false);
    assert_eq!(answered["memory"]["behind"], "unsettled", "{answered}");
    assert!(answered["memory"]["note"].is_string(), "{answered}");
    found.push((
        "search's memory note (unsettled)".into(),
        answered["memory"].to_string(),
    ));
    found
}
