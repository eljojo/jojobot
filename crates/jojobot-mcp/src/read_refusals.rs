//! **A refusal a read verb can earn does not say a write was skipped.**
//!
//! `recall`, `search`, `list_entities`, `list_sent` and `read_message` write
//! nothing, so "Nothing was written" tells their caller about work it never
//! asked for. The gates and builders these verbs share with the write verbs
//! open with what is true of every verb that reaches them: the call did not
//! run. Every refusal here is earned through the verb a caller uses.
//!
//! **Paired with a write verb's own refusal**, which still says it: a build
//! that rewrote every opening would pass the reads alone.

use crate::harness::with_args;
use crate::harness::*;
use crate::memory::testing::*;
use serde_json::json;

fn advice(result: &crate::Answer) -> String {
    blocked(result)["how_to_proceed"]
        .as_str()
        .expect("a refusal says what to do")
        .to_string()
}

#[tokio::test]
async fn a_refusal_a_read_verb_earns_does_not_say_a_write_was_skipped() {
    let jojobot = handler();
    let sid = writing_as(&jojobot);
    let mut refusals: Vec<(&str, String)> = Vec::new();

    refusals.push((
        "recall, a subject nobody holds",
        advice(
            &jojobot
                .call(
                    "recall",
                    with_args(recall_args("person:milhouse"), json!({"sid": sid.clone()})),
                )
                .await
                .expect("an answer"),
        ),
    ));
    refusals.push((
        "recall, a malformed sid",
        advice(
            &jojobot
                .call(
                    "recall",
                    with_args(recall_args("person:milhouse"), json!({"sid": "!!"})),
                )
                .await
                .expect("an answer"),
        ),
    ));
    refusals.push((
        "recall, a sid nothing holds",
        advice(
            &jojobot
                .call(
                    "recall",
                    with_args(recall_args("person:milhouse"), json!({"sid": "zzzz"})),
                )
                .await
                .expect("an answer"),
        ),
    ));
    refusals.push((
        "search, nothing to narrow by",
        advice(
            &jojobot
                .call(
                    "search",
                    with_args(search_args(), json!({"sid": sid.clone()})),
                )
                .await
                .expect("an answer"),
        ),
    ));
    refusals.push((
        "list_entities, a parent nobody holds",
        advice(
            &jojobot
                .call(
                    "list_entities",
                    json!({"parent": "person:milhouse","sid": sid.clone()}),
                )
                .await
                .expect("an answer"),
        ),
    ));
    refusals.push((
        "list_sent, no sid",
        advice(
            &jojobot
                .call("list_sent", json!({}))
                .await
                .expect("an answer"),
        ),
    ));
    refusals.push((
        "read_message, an id nobody holds",
        advice(
            &jojobot
                .call(
                    "read_message",
                    json!({"message_id": "nope99","sid": sid.clone()}),
                )
                .await
                .expect("an answer"),
        ),
    ));
    refusals.push((
        "recall, an argument it does not implement",
        advice(
            &jojobot
                .unimplemented_arguments(
                    &rmcp::model::CallToolRequestParams::new("recall").with_arguments(
                        serde_json::json!({"subject": "person:milhouse", "flavour": "x"})
                            .as_object()
                            .expect("an object")
                            .clone(),
                    ),
                )
                .expect("the gate turns it back"),
        ),
    ));

    for (what, said) in &refusals {
        assert!(
            !said.contains("written"),
            "{what} says a write was skipped, and the verb writes nothing: {said}"
        );
    }

    // The positive: a verb that writes still says so where it is true.
    let capture = jojobot
        .call(
            "capture",
            with_args(
                capture_args("person:milhouse", "a claim about nobody"),
                json!({"sid": sid}),
            ),
        )
        .await
        .expect("an answer");
    assert!(
        advice(&capture).contains("written"),
        "a capture refused for an unknown subject says nothing was written"
    );
}

/// **The reader of a quarantined message is told what is true of a read.**
/// `read_message` takes delivery and writes nothing, and the refusal for a
/// message somebody quarantined is shared with the verb that quarantines.
#[tokio::test]
async fn a_quarantined_message_read_by_id_does_not_say_a_write_was_skipped() {
    use crate::mailboxes::testing::*;
    let jojobot = mailbox_handler();
    let sid = owning(&jojobot, "otto").await;
    let posted = send(&jojobot, "otto", "epsilon", "something to set aside").await;
    let id = posted["id"].as_str().expect("an id").to_string();
    jojobot
        .call("mark_processed", json!({"message_id": id.clone(),"sid": sid.clone(),"quarantine": "set aside on purpose"}))
        .await
        .expect("the quarantine lands");

    let refused = jojobot
        .call("read_message", json!({"message_id": id,"sid": sid}))
        .await
        .expect("an answer");
    let said = advice(&refused);
    assert!(
        said.contains("set aside on purpose"),
        "it is the quarantine's own refusal that was reached: {said}"
    );
    assert!(!said.contains("written"), "{said}");
}
