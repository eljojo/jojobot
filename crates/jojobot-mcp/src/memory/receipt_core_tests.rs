use crate::harness::TEST_SID;
use rmcp::handler::server::wrapper::Parameters;
use serde_json::{Value, json};

/// **The body a single write hands over, and the answer composed from it.**
async fn write_parts(handler: &crate::Jojobot, verb: &str, mut args: Value) -> (Value, Value) {
    args["sid"] = TEST_SID.into();
    let input = args.as_object().unwrap().clone();
    let answer = match verb {
        "add_entity" => {
            let mut parsed: crate::memory::add_entity::AddEntityArgs =
                serde_json::from_value(args.clone()).expect("arguments");
            parsed.receipt_input = Some(input);
            handler.add_entity(Parameters(parsed)).await
        }
        "capture" => {
            let mut parsed: crate::memory::capture::CaptureArgs =
                serde_json::from_value(args.clone()).expect("arguments");
            parsed.receipt_input = Some(input);
            handler.capture(Parameters(parsed)).await
        }
        "update_fact" => {
            let mut parsed: crate::memory::update_fact::UpdateFactArgs =
                serde_json::from_value(args.clone()).expect("arguments");
            parsed.receipt_input = Some(input);
            handler.update_fact(Parameters(parsed)).await
        }
        "update_entity" => {
            let mut parsed: crate::memory::update_entity::UpdateEntityArgs =
                serde_json::from_value(args.clone()).expect("arguments");
            parsed.receipt_input = Some(input);
            handler.update_entity(Parameters(parsed)).await
        }
        _ => panic!("the case names a write"),
    }
    .expect("the write answers");
    let handed = answer.core();
    assert_eq!(handed["success"], true, "{handed}");
    let served =
        crate::answer::compose::compose(&answer, crate::settings::budget(), &Default::default())
            .served;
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
        write_parts(&handler, "add_entity", args).await;
    }

    let (handed, served) = write_parts(
        &handler,
        "add_entity",
        json!({"kind": "work", "handle": "delta", "name": "delta", "source": "t",
               "parent": "project:alpha",
               "sets": {"status": "stuck"}}),
    )
    .await;
    is_a_layer(&handed, &served, &["status_word_note"]);

    let (handed, served) = write_parts(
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
        "keys_missed_note",
        "hint",
    ];
    is_a_layer(&handed, &served, &notes);
    // The teaching lines are layers too, the dependency read's among them.
    is_a_layer(&handed, &served, &["teaching"]);

    let (handed, served) = write_parts(
        &handler,
        "update_fact",
        json!({"address": handed_address(&handed), "refs": ["thing:beta"],
               "fields": {"height": "3"},
               "sets": {"status": "stuck", "depends_on": "thing:beta"}}),
    )
    .await;
    is_a_layer(&handed, &served, &notes);

    let (handed, served) = write_parts(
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
