//! **This file is a contract, not a story.** Which gate answers a call before a
//! verb runs, and what the entry reads from the arguments every verb shares. Each
//! case goes through the served router.

use serde_json::{Value, json};

use super::dsl::{Session, Story};

const TOPIC: &str = "topic:widgets";

async fn two_topics() -> (Story, Session) {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add(TOPIC, "Widgets").await;
    s.add("topic:sigma", "Sigma").await;
    (story, s)
}

fn capture(content: &str) -> Value {
    json!({"subject": TOPIC, "content": content})
}

fn with(mut args: Value, key: &str, value: Value) -> Value {
    args[key] = value;
    args
}

fn unread(answer: &Value) -> bool {
    answer["raw"]
        .as_str()
        .is_some_and(|said| said.starts_with("failed to deserialize parameters"))
}

async fn claim_count(s: &Session) -> usize {
    let read = s
        .attempt(
            "recall",
            json!({"subject": TOPIC, "facts": true, "reship": true}),
        )
        .await;
    read["objects"][0]["facts"].as_array().map_or(0, Vec::len)
}

/// **The entry reads `sid`, `request_id` and `reship` before the parser does, and
/// a value of the wrong type still reaches the parser.** The retry with a good
/// value lands.
#[tokio::test]
async fn a_shared_argument_of_the_wrong_type_is_refused_by_the_parser() {
    let (_story, s) = two_topics().await;
    let mut failed = Vec::new();
    for (tool, args) in [
        ("capture", with(capture("one"), "sid", json!(7))),
        ("capture", with(capture("one"), "request_id", json!(7))),
        ("recall", json!({"subject": TOPIC, "reship": "yes"})),
    ] {
        let answer = s.attempt(tool, args.clone()).await;
        if !unread(&answer) {
            failed.push(format!("{args}: {answer}"));
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
    assert_eq!(claim_count(&s).await, 0);
    let landed = s
        .attempt("capture", with(capture("one"), "request_id", json!("r1")))
        .await;
    assert_eq!(landed["success"], true, "{landed}");
}

/// **A dead key does not answer first.** A live secret, an unknown argument, a
/// missing one and a wrong type are each answered before the key is judged.
#[tokio::test]
async fn a_dead_key_beside_another_fault_is_answered_for_the_other_fault() {
    let (story, s) = two_topics().await;
    let other = story.as_bot("bot:otto").await;
    s.call("wrap_session", json!({"story": "done"})).await;

    let dead = s.attempt("capture", capture("one")).await;
    let dead_code = dead["refusal_code"].clone();
    assert_eq!(dead["status"], "blocked", "{dead}");
    assert!(dead_code.is_string(), "{dead}");

    let mut failed = Vec::new();
    for (why, args, code) in [
        (
            "a live secret",
            capture(&format!("a key {}", other.sid())),
            "HandleDeclined",
        ),
        (
            "an unknown argument",
            with(capture("one"), "zeta", json!(1)),
            "UnknownArgument",
        ),
        (
            "a required one left out",
            json!({"content": "one"}),
            "InvalidArguments",
        ),
    ] {
        let answer = s.attempt("capture", args).await;
        if answer["refusal_code"] != code {
            failed.push(format!("{why}: {answer}"));
        }
    }
    let typed = s
        .attempt("capture", with(capture("one"), "content", json!(17)))
        .await;
    if !unread(&typed) {
        failed.push(format!("a wrong type: {typed}"));
    }
    // The code of the dead key alone is none of the four above.
    for code in ["UnknownArgument", "InvalidArguments"] {
        assert_ne!(dead_code, code, "{dead}");
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
    assert_eq!(claim_count(&other).await, 0, "nothing was written");
}

/// **A batch is checked for its caller before its form and its subject.** With no
/// session, a bad batch and a good one are answered for the session. With one, a
/// bad batch is answered for the batch.
#[tokio::test]
async fn a_batch_is_judged_on_its_caller_before_its_shape() {
    let (_story, s) = two_topics().await;
    s.add("list:kappa", "Kappa").await;
    let mut failed = Vec::new();
    for (why, args, code) in [
        (
            "words beside entries",
            json!({"subject": "list:kappa", "content": "x", "entries": [{"content": "y"}]}),
            "InvalidFact",
        ),
        (
            "a subject that is no list",
            json!({"subject": TOPIC, "entries": [{"content": "y"}]}),
            "InvalidFact",
        ),
        (
            "no entry",
            json!({"subject": "list:kappa", "entries": []}),
            "InvalidFact",
        ),
        (
            "a good batch",
            json!({"subject": "list:kappa", "entries": [{"content": "y"}]}),
            "SessionUnbound",
        ),
    ] {
        let nobody = with(args.clone(), "sid", Value::Null);
        let answer = s.attempt("capture", nobody).await;
        if answer["refusal_code"] != "SessionUnbound" {
            failed.push(format!("{why}: {answer}"));
        }
        if code != "SessionUnbound" {
            let answer = s.attempt("capture", args).await;
            if answer["refusal_code"] != code {
                failed.push(format!("{why}, with a session: {answer}"));
            }
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// **A missing required argument is named in the order of the schema, and the
/// arguments a level takes are listed sorted.**
#[tokio::test]
async fn the_advice_names_missing_arguments_in_schema_order_and_takes_sorted() {
    let (_story, s) = two_topics().await;
    let empty = s.attempt("post_message", json!({})).await;
    assert!(
        empty["how_to_proceed"]
            .as_str()
            .is_some_and(|said| said.contains("needs to, body ")),
        "{empty}"
    );

    let unknown = s.attempt("post_message", json!({"zeta": 1})).await;
    let said = unknown["how_to_proceed"].as_str().unwrap_or_default();
    let takes: Vec<&str> = said
        .split_once("takes: ")
        .and_then(|(_, rest)| rest.split_once('.'))
        .map(|(list, _)| list.split(", ").collect())
        .unwrap_or_default();
    assert!(takes.len() > 3, "{unknown}");
    let mut sorted = takes.clone();
    sorted.sort_unstable();
    assert_eq!(takes, sorted, "{unknown}");
}

/// A refusal names unknown and missing arguments together. An unknown argument
/// determines the refusal code even when another argument is missing.
#[tokio::test]
async fn a_refusal_names_unknown_and_missing_arguments_together() {
    let (_story, s) = two_topics().await;
    let mut failed = Vec::new();
    for (path, tool, args) in [
        (
            "tick.zeta",
            "capture",
            json!({"content": "x",
                   "tick": {"entry": "list:kappa#f1", "act": "done", "zeta": 1}}),
        ),
        (
            "entries[1].zeta",
            "capture",
            json!({"entries": [{"content": "a"}, {"content": "b", "zeta": 1}]}),
        ),
        (
            "follow.zeta",
            "recall",
            json!({"subject": TOPIC, "follow": {"zeta": 1}}),
        ),
        (
            "follow.keeping[0].zeta",
            "recall",
            json!({"subject": TOPIC, "follow": {"keeping": [{"zeta": 1}]}}),
        ),
        (
            "fields[1].zeta",
            "recall",
            json!({"fields": [{"key": "a"}, {"zeta": 1}]}),
        ),
    ] {
        let answer = s.attempt(tool, args).await;
        let said = answer["how_to_proceed"].as_str().unwrap_or_default();
        if answer["refusal_code"] != "UnknownArgument"
            || !said.contains(&format!("does not implement {path} "))
        {
            failed.push(format!("{path}: {answer}"));
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));

    let mixed = s
        .attempt(
            "capture",
            json!({"content": "x", "ticks": [
                {"entry": "list:kappa#f1"},
                {"entry": "list:kappa#f2", "act": "done", "zeta": 1}
            ]}),
        )
        .await;
    assert_eq!(mixed["refusal_code"], "UnknownArgument", "{mixed}");
    let advice = mixed["how_to_proceed"].as_str().expect("refusal advice");
    assert_eq!(mixed["wrote"], false, "{mixed}");
    for name in ["subject", "ticks[0].act", "ticks[1].zeta"] {
        assert!(advice.contains(name), "{advice}");
    }

    let nullable = s
        .attempt("recall", json!({"subject": TOPIC, "follow": null}))
        .await;
    assert_eq!(nullable["objects"][0]["id"], TOPIC, "{nullable}");
}

/// **The same id with a list in another order, or with a null where the first
/// call sent nothing, is told the arguments differed.** It writes nothing.
#[tokio::test]
async fn a_repeat_with_another_list_order_or_an_added_null_says_the_arguments_differed() {
    let (_story, s) = two_topics().await;
    let refs = |order: [&str; 2]| {
        with(
            with(capture("two"), "refs", json!(order)),
            "request_id",
            json!("list"),
        )
    };
    s.call("capture", refs([TOPIC, "topic:sigma"])).await;
    let same = s.attempt("capture", refs([TOPIC, "topic:sigma"])).await;
    assert_eq!(same["repeat"], true, "{same}");
    assert!(same.get("arguments_differed").is_none(), "{same}");
    let turned = s.attempt("capture", refs(["topic:sigma", TOPIC])).await;
    assert_eq!(turned["arguments_differed"], true, "{turned}");

    let one = with(capture("one"), "request_id", json!("null"));
    s.call("capture", one.clone()).await;
    let nulled = s
        .attempt("capture", with(one, "details", Value::Null))
        .await;
    assert_eq!(nulled["repeat"], true, "{nulled}");
    assert_eq!(nulled["arguments_differed"], true, "{nulled}");
    assert_eq!(claim_count(&s).await, 2);
}

/// **An alias and its canonical name are one call under a request id.** The
/// second send replays, and is not told its arguments differed.
#[tokio::test]
async fn an_alias_and_its_canonical_name_are_one_call_under_a_request_id() {
    let (_story, s) = two_topics().await;
    let add = |name_of_handle: &str| {
        let mut args = json!({"kind": "thing", "name": "Gamma", "source": "user-named",
                              "request_id": "alias"});
        args[name_of_handle] = json!("gamma");
        args
    };
    s.call("add_entity", add("slug")).await;
    let again = s.attempt("add_entity", add("handle")).await;
    assert_eq!(again["repeat"], true, "{again}");
    assert!(again.get("arguments_differed").is_none(), "{again}");
}

/// **A blank `sid` on a read is a call with no key.** The read is served.
#[tokio::test]
async fn a_blank_sid_on_a_read_is_served_as_a_call_with_no_key() {
    let (_story, s) = two_topics().await;
    let answer = s
        .attempt("recall", json!({"subject": TOPIC, "sid": ""}))
        .await;
    assert_eq!(answer["objects"][0]["id"], TOPIC, "{answer}");
}

/// **A spent request id does not replay under a dead key.** The call is answered
/// with the refusal the dead key gets without one.
#[tokio::test]
async fn a_dead_key_with_a_spent_request_id_is_answered_for_the_key() {
    let (_story, s) = two_topics().await;
    let sent = with(capture("one"), "request_id", json!("r1"));
    let landed = s.attempt("capture", sent.clone()).await;
    assert_eq!(landed["success"], true, "{landed}");
    s.call("wrap_session", json!({"story": "done"})).await;

    let alone = s.attempt("capture", capture("one")).await;
    assert_eq!(alone["status"], "blocked", "{alone}");
    let spent = s.attempt("capture", sent).await;
    assert_eq!(spent, alone, "{spent}");
}
