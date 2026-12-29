//! Gather search notes through the served verb.

use super::*;
use crate::harness::{handler, json_of};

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
    found
}
