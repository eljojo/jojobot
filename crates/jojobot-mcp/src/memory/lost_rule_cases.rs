//! **Rules an edit and a capture keep**, asked through the tool calls.

use super::testing::*;
use super::*;
use crate::harness::with_args;
use crate::harness::*;
use serde_json::{Value, json};

async fn sent(jojobot: &Jojobot, verb: &'static str, args: Value) -> String {
    match jojobot.call(verb, args).await {
        Ok(answer) => json_of(&answer).to_string(),
        Err(error) => error.to_string(),
    }
}

async fn made(jojobot: &Jojobot, kind: &str, slug: &str) {
    let answer = sent(jojobot, "add_entity", add_args(kind, slug, slug)).await;
    assert!(!answer.contains("\"blocked\""), "{answer}");
}

/// Run a call under its request id, lose its receipt, and answer what a resend is told landed.
async fn told_after_a_lost_receipt(jojobot: &Jojobot, verb: &'static str, args: Value) -> Value {
    let sid = args["sid"].as_str().expect("a sid").to_string();
    let params = rmcp::model::CallToolRequestParams::new(verb)
        .with_arguments(args.as_object().expect("arguments").clone());
    let crate::request::Begun::Fresh(scope, flight) = jojobot
        .begin_request(&params, &jojobot.call_context(Some(&sid), verb, false))
        .await
    else {
        panic!("the id can run");
    };
    let answer = jojobot_domain::request::within(scope, sent(jojobot, verb, args)).await;
    drop(flight);
    let crate::request::Begun::Repeat(repeat) = jojobot
        .begin_request(&params, &jojobot.call_context(Some(&sid), verb, false))
        .await
    else {
        panic!("the write spent the id: {answer}");
    };
    let repeat = json_of(&repeat);
    repeat["landed"].clone()
}

/// A handler that keeps request ids, with the bot it writes as.
async fn keeping_ids() -> (Jojobot, String) {
    let (jojobot, world) = handler_staged();
    let jojobot = jojobot.with_requests(world.requests());
    ensure(&jojobot, "bot:otto").await;
    let sid = writing_as(&jojobot);
    (jojobot, sid)
}

/// **A resend of an edit or a retraction named by an old address answers where the record is.**
#[tokio::test]
async fn a_lost_receipt_of_a_write_by_an_old_address_names_the_record_where_it_is() {
    let (jojobot, sid) = keeping_ids().await;
    made(&jojobot, "topic", "gamma").await;
    for said in ["first", "second"] {
        capture_ok(&jojobot, capture_args("topic:gamma", said)).await;
    }
    let renamed = json!({"handle": "topic:gamma", "to": "topic:delta", "sid": sid});
    sent(&jojobot, "rename_entity", renamed).await;

    for (verb, args) in [
        (
            "update_fact",
            json!({"address": "topic:gamma#f1", "content": "first, again", "request_id": "old-1"}),
        ),
        (
            "retract",
            json!({"address": "topic:gamma#f2", "reason": "said twice", "request_id": "old-2"}),
        ),
    ] {
        let args = with_args(args, json!({"sid": sid}));
        let landed = told_after_a_lost_receipt(&jojobot, verb, args).await;
        let address = landed["address"].as_str().unwrap_or_default();
        assert!(address.starts_with("topic:delta#"), "{verb}: {landed}");
    }
}
