//! **This file is a contract, not a story.** What the dispatch makes of an
//! argument by the way it was sent: absent, null, blank or false. Each case goes
//! through the served router, and pins the order of the gates that answer before
//! a verb runs.

use serde_json::{Value, json};

use super::dsl::{Session, Story};

const TOPIC: &str = "topic:widgets";

async fn a_topic() -> (Story, Session) {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add(TOPIC, "Widgets").await;
    (story, s)
}

fn capture(content: &str) -> Value {
    json!({"subject": TOPIC, "content": content})
}

fn with(mut args: Value, key: &str, value: Value) -> Value {
    args[key] = value;
    args
}

/// The claims the topic holds, as served.
async fn claims(s: &Session) -> Vec<Value> {
    let read = s
        .attempt(
            "recall",
            json!({"subject": TOPIC, "facts": true, "reship": true}),
        )
        .await;
    read["objects"][0]["facts"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

#[tokio::test]
async fn a_name_no_level_takes_is_refused_when_its_value_is_null_blank_or_false() {
    let (_story, s) = a_topic().await;
    let mut failed = Vec::new();
    for value in [json!(null), json!(""), json!(false)] {
        for (path, tool, args) in [
            (
                "zeta",
                "capture",
                with(capture("one"), "zeta", value.clone()),
            ),
            (
                "tick.zeta",
                "capture",
                json!({"subject": TOPIC,
                       "tick": {"entry": "list:kappa#f1", "act": "done", "zeta": value}}),
            ),
            (
                "entries[0].zeta",
                "capture",
                json!({"subject": TOPIC, "entries": [{"content": "one", "zeta": value}]}),
            ),
        ] {
            let answer = s.attempt(tool, args).await;
            let said = answer["how_to_proceed"].as_str().unwrap_or_default();
            if answer["refusal_code"] != "UnknownArgument"
                || !said.contains(&format!("does not implement {path} "))
            {
                failed.push(format!("{path} = {value}: {answer}"));
            }
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
    assert!(claims(&s).await.is_empty(), "nothing was written");
}

/// **A required argument sent as null is sent.** The missing-argument gate
/// answers an absent one, names it and names who can fix it. A null one passes
/// that gate, and the parser answers it with plain text and no code.
#[tokio::test]
async fn a_required_argument_sent_as_null_is_refused_by_the_parser_and_not_as_missing() {
    let (_story, s) = a_topic().await;
    let entry = |tick: Value| json!({"subject": TOPIC, "tick": tick});
    for (named, absent, null) in [
        (
            "subject",
            json!({"content": "one"}),
            json!({"subject": null, "content": "one"}),
        ),
        (
            "tick.act",
            entry(json!({"entry": "list:kappa#f1"})),
            entry(json!({"entry": "list:kappa#f1", "act": null})),
        ),
    ] {
        let absent = s.attempt("capture", absent).await;
        assert_eq!(absent["refusal_code"], "InvalidArguments", "{absent}");
        assert_eq!(absent["fix_by"], "change", "{absent}");
        assert!(
            absent["how_to_proceed"]
                .as_str()
                .is_some_and(|said| said.contains(&format!("needs {named} "))),
            "{absent}"
        );
        let null = s.attempt("capture", null).await;
        assert!(
            null["raw"]
                .as_str()
                .is_some_and(|said| said.starts_with("failed to deserialize parameters")),
            "{null}"
        );
    }
    assert!(claims(&s).await.is_empty(), "nothing was written");
}

/// **The argument gates and the secret check answer before the request id is
/// looked up.** A spent id resent with a fault is refused for the fault, and the
/// same call without it replays.
#[tokio::test]
async fn a_resend_of_a_spent_id_with_a_fault_is_refused_for_the_fault_and_not_replayed() {
    let (_story, s) = a_topic().await;
    let first = with(capture("one"), "request_id", json!("spent"));
    let landed = s.attempt("capture", first.clone()).await;
    assert_eq!(landed["success"], true, "{landed}");

    let unknown = s
        .attempt("capture", with(first.clone(), "zeta", json!(1)))
        .await;
    assert_eq!(unknown["refusal_code"], "UnknownArgument", "{unknown}");
    assert!(unknown.get("repeat").is_none(), "{unknown}");

    let mut missing = first.clone();
    missing
        .as_object_mut()
        .expect("arguments")
        .remove("subject");
    let missing = s.attempt("capture", missing).await;
    assert_eq!(missing["refusal_code"], "InvalidArguments", "{missing}");
    assert!(missing.get("repeat").is_none(), "{missing}");

    let secret = s
        .attempt(
            "capture",
            with(
                first.clone(),
                "content",
                json!(format!("a key {}", s.sid())),
            ),
        )
        .await;
    assert_eq!(secret["refusal_code"], "HandleDeclined", "{secret}");
    assert!(secret.get("repeat").is_none(), "{secret}");

    let again = s.attempt("capture", first).await;
    assert_eq!(again["repeat"], true, "the id was spent: {again}");
    assert_eq!(claims(&s).await.len(), 1);
}

/// **A receipt counts a key sent as null as a key the caller did not send.** A
/// capture names under `derived` each label the caller did not send. A null one
/// is stored as its default and is named.
#[tokio::test]
async fn a_capture_receipt_names_a_label_the_caller_sent_as_null() {
    let (_story, s) = a_topic().await;

    let absent = s.attempt("capture", capture("one")).await;
    for key in ["provenance", "standing", "recorded_at"] {
        assert!(!absent["derived"][key].is_null(), "{key}: {absent}");
    }
    let mut sent = capture("two");
    for key in ["provenance", "standing", "recorded_at"] {
        sent[key] = Value::Null;
    }
    let null = s.attempt("capture", sent).await;
    assert_eq!(null["success"], true, "{null}");
    for key in ["provenance", "standing", "recorded_at"] {
        assert_eq!(
            null["derived"][key], absent["derived"][key],
            "{key}: {null}"
        );
    }

    let stored = claims(&s).await;
    assert_eq!(stored.len(), 2);
    for key in ["provenance", "standing", "recorded_at"] {
        assert_eq!(stored[0][key], stored[1][key], "{key}: {stored:?}");
    }
}

/// **A batch is told by the value of `entries` or `ticks`, not by the name.** A
/// single capture that sends either as null gets the single-write receipt.
#[tokio::test]
async fn a_capture_that_sends_entries_as_null_gets_the_single_write_receipt() {
    let (_story, s) = a_topic().await;
    for name in ["entries", "ticks"] {
        let single = s
            .attempt("capture", capture(&format!("{name} absent")))
            .await;
        assert_eq!(single["success"], true, "{single}");
        assert!(single.get("content_head").is_none(), "{single}");
        let null = s
            .attempt(
                "capture",
                with(capture(&format!("{name} null")), name, Value::Null),
            )
            .await;
        assert_eq!(null["success"], true, "{name}: {null}");
        assert!(null["derived"].is_object(), "{name}: {null}");
        assert!(null.get("content_head").is_none(), "{name}: {null}");
    }
    assert_eq!(claims(&s).await.len(), 4);
}

/// **A bot's create is told the parent the server chose for it**, whether it
/// sent no `parent` or sent it as null.
#[tokio::test]
async fn an_add_is_told_the_parent_chosen_for_it_when_parent_is_absent_or_null() {
    let (_story, s) = a_topic().await;
    let add = |slug: &str, name: &str| json!({"kind": "thing", "handle": slug, "name": name, "source": "user-named"});

    let absent = s.attempt("add_entity", add("gamma", "Gamma")).await;
    assert_eq!(absent["derived"]["parent"], "bot:otto", "{absent}");
    let null = s
        .attempt(
            "add_entity",
            with(add("theta", "Theta"), "parent", Value::Null),
        )
        .await;
    assert_eq!(null["derived"]["parent"], "bot:otto", "{null}");
}
