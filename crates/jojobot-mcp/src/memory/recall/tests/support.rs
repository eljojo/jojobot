//! Shared recall arguments and strict served-answer lookups.
use super::*;

/// The whole-page query for a `view`, spelled once: no subject, no facts —
/// the view supplies what the call asks for a query of its own.
pub(super) fn by_view(name: &str) -> RecallArgs {
    RecallArgs {
        view: Some(name.into()),
        subject: None,
        facts: None,
        ..recall_args("unused")
    }
}

pub(super) fn no_follow() -> FollowArgs {
    FollowArgs {
        shape: None,
        relation: None,
        direction: None,
        depth: None,
        keeping: None,
        fits_type: None,
    }
}

/// A call naming nothing at all — the base every case above varies.
pub(super) fn of_nothing() -> RecallArgs {
    RecallArgs {
        ..Default::default()
    }
}

/// A recall that selects nothing: the caller sets what it wants to test.
pub(super) fn bare_recall(sid: &str) -> RecallArgs {
    RecallArgs {
        subject: None,
        facts: None,
        sid: Some(sid.into()),
        ..of_nothing()
    }
}

// Refusals are JSON answers too; each case decides which status it expects.
pub(super) async fn recall_json(jojobot: &Jojobot, args: RecallArgs) -> serde_json::Value {
    json_of(&jojobot.recall(Parameters(args)).await.expect("recall ok"))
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
pub(super) fn of_records(addresses: &[&str]) -> RecallArgs {
    RecallArgs {
        subject: None,
        facts: None,
        records: Some(
            addresses
                .iter()
                .map(|address| address.to_string())
                .collect(),
        ),
        ..recall_args("alpha")
    }
}
