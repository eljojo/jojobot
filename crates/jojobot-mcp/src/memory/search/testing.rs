//! Gather search notes through the served verb.

use super::*;
use crate::harness::{handler, json_of};

/// A search as a booted session makes it: a call with no sid searches no mail.
pub(crate) async fn search_body(handler: &Jojobot, mut args: Value) -> Value {
    args["sid"] = json!(crate::harness::writing_as(handler));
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
    let mut found = Vec::new();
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
