//! **The bot request: a manager asks for a bot, and only the app bound to the
//! request reports on it** (rules 525, 579, 731).
//!
//! A request is a memory record of the `bot-request` kind. Its spec says what
//! should run; its status says what runs. Who may write each is an arm of the one
//! rule in `log/claims/who.rs`, never a route.

/// **The kind of a request**, as it spells in a handle. A handle is stored and
/// nothing outside this process declares the spelling, so a case pins the
/// literal.
pub const KIND: &str = "bot-request";

/// The bot the request is for. Fixed once the request exists.
pub const TARGET_BOT: &str = "target_bot";
/// Whether the bot should run: `running` or `stopped`.
pub const DESIRED: &str = "desired";
/// The machine the bot should run on.
pub const MACHINE: &str = "machine";
/// The model the bot should run with.
pub const MODEL: &str = "model";
/// The name of the one app that reports on the request.
pub const BOUND_APP: &str = "bound_app";
/// **The generation of the spec**, worked out by jojobot and never sent. A write
/// of any spec key raises it.
pub const GENERATION: &str = "generation";

/// What the bound app saw running.
pub const OBSERVED_STATE: &str = "observed_state";
/// The generation the bound app last acted on.
pub const OBSERVED_GENERATION: &str = "observed_generation";
/// The app's own reference to what it started.
pub const RUNTIME_REF: &str = "runtime_ref";
/// How the app's last attempt ended.
pub const LAST_RESULT: &str = "last_result";

/// The keys a manager above the target writes.
pub const SPEC_KEYS: [&str; 5] = [TARGET_BOT, DESIRED, MACHINE, MODEL, BOUND_APP];

/// The keys only the bound app writes.
pub const STATUS_KEYS: [&str; 4] = [
    OBSERVED_STATE,
    OBSERVED_GENERATION,
    RUNTIME_REF,
    LAST_RESULT,
];

/// **Whether a subject is a bot request**, read off its handle. The handle is
/// what the stores hand the check, and a case without the loaded kind set can
/// build one.
pub fn is_request(subject: &super::EntityId) -> bool {
    subject
        .as_str()
        .strip_prefix(KIND)
        .is_some_and(|rest| rest.starts_with(':'))
}

/// **Where the walk up the chart starts for `subject`.** A request has no
/// manager of its own: the chain that judges its spec is the target bot's. So a
/// request that holds a target starts there, and anything else starts at itself.
/// `fold` is the subject's fold with its links served as handles.
pub fn chain_start(
    subject: &super::EntityId,
    fold: &std::collections::BTreeMap<String, String>,
) -> super::EntityId {
    if !is_request(subject) {
        return subject.clone();
    }
    fold.get(TARGET_BOT)
        .and_then(|value| super::manager_in(value))
        .unwrap_or_else(|| subject.clone())
}

/// **Whether a claim's own keys are the generation and nothing else**, the
/// label that marks a generated record aside. Such a claim is the one jojobot
/// writes beside an act that took a spec claim off; it holds no spec.
pub fn sets_only_the_generation(fields: &std::collections::BTreeMap<String, String>) -> bool {
    let mut keys = fields
        .keys()
        .filter(|key| key.as_str() != super::review::SETTINGS_RECORD);
    keys.next().is_some_and(|key| key == GENERATION) && keys.next().is_none()
}

/// **Whether a value of a spec key is the one the request holds**, spaces around
/// either aside. The one comparison of a held value with a written one: the
/// generation reads a resend through it, and the app permit reads the app a
/// request binds through it, so the two never disagree about a padded value.
pub fn same_value(held: Option<&str>, written: &str) -> bool {
    held.map(str::trim) == Some(written.trim())
}

/// **The spec a fold holds**: the spec keys it carries, spaces around a value
/// aside, and none that is blank.
pub fn spec_of(
    fold: &std::collections::BTreeMap<String, String>,
) -> std::collections::BTreeMap<String, String> {
    SPEC_KEYS
        .iter()
        .filter_map(|key| {
            let value = fold.get(*key)?.trim();
            (!value.is_empty()).then(|| (key.to_string(), value.to_string()))
        })
        .collect()
}

/// The request whose runtime matches a boot, or the request that refuses it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RequestBinding {
    Bound(super::EntityId),
    Mismatch(super::EntityId),
    Unbound,
}

/// Match the boot's agent against the running requests for its bot.
pub fn request_binding(
    requests: &[(super::EntityId, std::collections::BTreeMap<String, String>)],
    agent: Option<&str>,
) -> RequestBinding {
    let mut mismatch = None;
    for (request, fields) in requests {
        let running = fields
            .get(DESIRED)
            .is_some_and(|value| value.trim() == "running");
        let runtime = fields
            .get(RUNTIME_REF)
            .map(|value| value.trim())
            .filter(|value| !value.is_empty());
        if !running || runtime.is_none() {
            continue;
        }
        if runtime == agent.map(str::trim) {
            return RequestBinding::Bound(request.clone());
        }
        mismatch.get_or_insert_with(|| request.clone());
    }
    mismatch.map_or(RequestBinding::Unbound, RequestBinding::Mismatch)
}

#[cfg(test)]
mod binding_tests {
    use super::*;

    #[test]
    fn request_binding_table() {
        let id = super::super::EntityId("bot-request:alpha".into());
        for (desired, runtime, agent, expected) in [
            (
                "running",
                "rt-1",
                Some("rt-1"),
                RequestBinding::Bound(id.clone()),
            ),
            (
                "running",
                "rt-1",
                Some("rt-2"),
                RequestBinding::Mismatch(id.clone()),
            ),
            (
                "running",
                "rt-1",
                None,
                RequestBinding::Mismatch(id.clone()),
            ),
            ("stopped", "rt-1", Some("rt-2"), RequestBinding::Unbound),
            ("running", "  ", None, RequestBinding::Unbound),
            (
                "running",
                " rt-1 ",
                Some(" rt-1 "),
                RequestBinding::Bound(id.clone()),
            ),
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
        assert_eq!(request_binding(&[], Some("rt-1")), RequestBinding::Unbound);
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
                super::super::EntityId("bot-request:beta".into()),
                [
                    ("desired".into(), "running".into()),
                    ("runtime_ref".into(), "rt-1".into()),
                ]
                .into(),
            ),
        ];
        assert_eq!(
            request_binding(&requests, Some("rt-1")),
            RequestBinding::Bound(super::super::EntityId("bot-request:beta".into()))
        );
    }
}
