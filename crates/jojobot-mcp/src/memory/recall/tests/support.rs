//! Shared recall arguments and strict served-answer lookups.
use super::*;
use crate::harness::with_args;
use serde_json::json;

/// The whole-page query for a `view`, spelled once: no subject, no facts —
/// the view supplies what the call asks for a query of its own.
pub(super) fn by_view(name: &str) -> serde_json::Value {
    with_args(
        recall_args("unused"),
        json!({"view": name,"subject": null,"facts": null}),
    )
}

pub(super) fn no_follow() -> serde_json::Value {
    json!({})
}

/// A call naming nothing at all — the base every case above varies.
pub(super) fn of_nothing() -> serde_json::Value {
    json!({})
}

/// A recall that selects nothing: the caller sets what it wants to test.
pub(super) fn bare_recall(sid: &str) -> serde_json::Value {
    with_args(
        of_nothing(),
        json!({"subject": null,"facts": null,"sid": sid}),
    )
}

// Refusals are JSON answers too; each case decides which status it expects.
pub(super) async fn recall_json(jojobot: &Jojobot, args: serde_json::Value) -> serde_json::Value {
    json_of(&jojobot.call("recall", args).await.expect("recall ok"))
}

/// The object an answer lists under a handle.
pub(super) fn listed_object<'a>(
    body: &'a serde_json::Value,
    handle: &str,
) -> &'a serde_json::Value {
    body["objects"]
        .as_array()
        .and_then(|objects| objects.iter().find(|object| object["id"] == handle))
        .unwrap_or_else(|| panic!("{handle} is not listed: {body}"))
}

/// The call that reads records by address: no subject, no facts, only the list.
pub(super) fn of_records(addresses: &[&str]) -> serde_json::Value {
    with_args(
        recall_args("alpha"),
        json!({"subject": null,"facts": null,"records": addresses
                .iter()
                .map(|address| address.to_string())
                .collect::<Vec<_>>()}),
    )
}
