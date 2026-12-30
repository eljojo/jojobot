//! **The bot request: a manager asks for a bot, and only the app bound to the
//! request reports on it** (rules 525, 579, 731).
//!
//! A request is a memory record of the `bot-request` kind. Its spec says what
//! should run; its status says what runs. Who may write each is an arm of the one
//! rule in `log/claims/who.rs`, never a route.

use super::ways::{Say, Ways};
use crate::memory::Writer::*;

crate::memory::keys::keys! {
    // The ones that no bot writes come first, because one of them bars whoever may write the rest.
    /// What the bound app saw running.
    OBSERVED_STATE = "observed_state", BoundApp;
    /// The generation the bound app last acted on.
    OBSERVED_GENERATION = "observed_generation", BoundApp;
    /// The app's own reference to what it started.
    RUNTIME_REF = "runtime_ref", BoundApp;
    /// How the app's last attempt ended.
    LAST_RESULT = "last_result", BoundApp;
    /// **The generation of the spec**, worked out by jojobot and never sent. A write
    /// of any spec key raises it.
    GENERATION = "generation", Generation;
    /// The bot the request is for. Fixed once the request exists.
    TARGET_BOT = "target_bot", Spec, names BOT;
    /// Whether the bot should run: `running` or `stopped`.
    DESIRED = "desired", Spec;
    /// The machine the bot should run on.
    MACHINE = "machine", Spec;
    /// The model the bot should run with.
    MODEL = "model", Spec;
    /// The name of the one app that reports on the request.
    BOUND_APP = "bound_app", Spec;
}

pub static WAYS: Ways = Ways {
    keys: KEYS,
    // A request has no manager of its own: the chain that judges its spec is the target bot's.
    stands_for: Some(TARGET_BOT),
    bound_by: Some(BOUND_APP),
    expects: |fields| {
        let held = |key| fields.get(key).map(|value| value.trim());
        let runtime = held(RUNTIME_REF).filter(|value| !value.is_empty());
        runtime.filter(|_| held(DESIRED) == Some("running"))
    },
    says,
    guide: "\
`bot-request` asks for a bot to run: a bot above the target writes
  `target_bot`, `desired`, `machine`, `model` and `bound_app`; only the
  bound app writes what it observed.",
};

fn says(say: Say<'_>) -> String {
    match say {
        Say::Whose(row, request, listed) => match row.writer {
            Generation => format!(
                "no one writes it: jojobot works it out from each write of the spec of '{request}'"
            ),
            BoundApp => format!(
                "no bot writes it: only the app named in the bound_app of '{request}' does, \
                 through its own grant"
            ),
            Spec if listed => format!("only a bot above the target of '{request}' may write it"),
            Spec => format!(
                "no bot is recorded above the target of '{request}' to write it, or the request \
                 already holds its target_bot, which is fixed once set. Name a target_bot that has \
                 a manager recorded, or place that bot under a manager first"
            ),
            _ => String::new(),
        },
        Say::StaysPut(from, to, keys) => format!(
            "'{from}' is a bot request and carries {keys}, which no bot may move onto '{to}': its \
             target_bot is fixed, jojobot writes its generation and the bound app its status. \
             Leave '{from}' where it is, or make a new request for the bot"
        ),
        Say::AnotherApp(key) => format!(
            "the key {key:?} is the status of a bot request, which only the app named in its \
             bound_app writes"
        ),
        Say::NoApp(key) => format!(
            "the key {key:?} is the spec of a bot request, which only a manager above its target \
             writes"
        ),
        Say::AnotherAgent => "The boot agent does not match the request's runtime_ref.".to_string(),
    }
}

#[cfg(test)]
mod binding_tests {
    use super::super::request_binding;
    use crate::memory::EntityId;

    #[test]
    fn request_binding_table() {
        let id = EntityId("bot-request:alpha".into());
        for (desired, runtime, agent, expected) in [
            ("running", "rt-1", Some("rt-1"), Ok(Some(id.clone()))),
            ("running", "rt-1", Some("rt-2"), Err(id.clone())),
            ("running", "rt-1", None, Err(id.clone())),
            ("stopped", "rt-1", Some("rt-2"), Ok(None)),
            ("running", "  ", None, Ok(None)),
            ("running", " rt-1 ", Some(" rt-1 "), Ok(Some(id.clone()))),
        ] {
            let fields = [
                ("desired".into(), desired.into()),
                ("runtime_ref".into(), runtime.into()),
            ]
            .into();
            assert_eq!(
                request_binding(&[(id.clone(), fields)], agent),
                expected,
                "{desired}/{runtime}/{agent:?}"
            );
        }
        assert_eq!(request_binding(&[], Some("rt-1")), Ok(None));
        let requests = [
            (
                id.clone(),
                [
                    ("desired".into(), "running".into()),
                    ("runtime_ref".into(), "rt-2".into()),
                ]
                .into(),
            ),
            (
                EntityId("bot-request:beta".into()),
                [
                    ("desired".into(), "running".into()),
                    ("runtime_ref".into(), "rt-1".into()),
                ]
                .into(),
            ),
        ];
        assert_eq!(
            request_binding(&requests, Some("rt-1")),
            Ok(Some(EntityId("bot-request:beta".into())))
        );
    }
}
