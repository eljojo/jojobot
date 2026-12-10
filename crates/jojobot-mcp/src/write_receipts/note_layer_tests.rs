use super::*;
use crate::harness::TEST_SID;
use rmcp::handler::server::wrapper::Parameters;

/// **The body a single write hands over, and the answer composed from it.**
async fn single_write(handler: &crate::Jojobot, verb: &str, mut args: Value) -> (Value, Value) {
    args["sid"] = TEST_SID.into();
    let request = serde_json::from_value(json!({"name": verb, "arguments": args.clone()}))
        .expect("a tool request");
    let call = Call::from_request(&request).expect("a call");
    SINGLE_WRITE
        .scope(Some(call.clone()), async {
            match verb {
                "add_entity" => {
                    handler
                        .add_entity(Parameters(serde_json::from_value(args).expect("arguments")))
                        .await
                }
                "capture" => {
                    handler
                        .capture(Parameters(serde_json::from_value(args).expect("arguments")))
                        .await
                }
                "update_fact" => {
                    handler
                        .update_fact(Parameters(serde_json::from_value(args).expect("arguments")))
                        .await
                }
                _ => {
                    handler
                        .update_entity(Parameters(serde_json::from_value(args).expect("arguments")))
                        .await
                }
            }
        })
        .await
        .expect("the write answers");
    let handed = call
        .pending
        .lock()
        .expect("a write receipt is poisoned")
        .body
        .clone()
        .expect("the verb handed a body over");
    assert_eq!(handed["success"], true, "{handed}");
    let (selection, _) = call.take_selection(None).expect("a composition");
    let served = selection.untracked();
    (handed, served)
}

/// The note is composed with the answer, which serves it or names it as left
/// out, and was never in the body.
fn is_a_layer(handed: &Value, served: &Value, notes: &[&str]) {
    for note in notes {
        let left_out = served["left_out"]
            .to_string()
            .contains(&format!("\"{note}\""));
        assert!(
            served.get(note).is_some() || left_out,
            "{note} is served or named: {served}"
        );
        assert!(
            handed.get(note).is_none(),
            "{note} reaches the composer as a layer: {handed}"
        );
    }
}

/// **A write verb's notes reach the composer as layers**, so none of them is in
/// the body the composer starts from.
#[tokio::test]
async fn the_notes_of_a_single_write_are_layers_and_not_body() {
    let handler = crate::harness::handler();
    for (kind, handle, parent) in [
        ("project", "alpha", None),
        ("thing", "beta", None),
        ("work", "gamma", Some("project:alpha")),
    ] {
        let mut args = json!({"kind": kind, "handle": handle, "name": handle, "source": "t"});
        if let Some(parent) = parent {
            args["parent"] = parent.into();
        }
        single_write(&handler, "add_entity", args).await;
    }

    let (handed, served) = single_write(
        &handler,
        "add_entity",
        json!({"kind": "work", "handle": "delta", "name": "delta", "source": "t",
               "parent": "project:alpha",
               "sets": {"status": "stuck"}}),
    )
    .await;
    is_a_layer(&handed, &served, &["status_word_note"]);

    let (handed, served) = single_write(
        &handler,
        "capture",
        json!({"subject": "work:gamma", "content": "waits on the gadget",
               "refs": ["thing:beta"], "fields": {"weight": "2"},
               "sets": {"status": "stuck", "depends_on": "thing:beta"}}),
    )
    .await;
    let notes = [
        "status_word_note",
        "reached_the_thing",
        "stayed_on_the_record",
        "a_key_stayed_off_the_thing",
        "a_named_thing_did_not_receive_them",
        "hint",
    ];
    is_a_layer(&handed, &served, &notes);
    // The teaching lines are layers too, the dependency read's among them.
    is_a_layer(&handed, &served, &["teaching"]);

    let (handed, served) = single_write(
        &handler,
        "update_fact",
        json!({"address": handed_address(&handed), "refs": ["thing:beta"],
               "fields": {"height": "3"},
               "sets": {"status": "stuck", "depends_on": "thing:beta"}}),
    )
    .await;
    is_a_layer(&handed, &served, &notes);

    let (handed, served) = single_write(
        &handler,
        "update_entity",
        json!({"handle": "work:gamma",
               "sets": {"status": "stuck"}}),
    )
    .await;
    is_a_layer(&handed, &served, &["status_word_note"]);
}

fn handed_address(handed: &Value) -> Value {
    handed["address"].clone()
}
