//! **An id the former writer left in parts is answered unfinished at the door**, for every verb:
//! every verb saves once, so no later call finishes a part. The call is refused and writes
//! nothing, the answer names the parts that landed and says to read the thing back, and the verb
//! does not run.

use rmcp::model::CallToolRequestParams;
use serde_json::{Value, json};

use crate::harness::{Served, TEST_SID, json_of};
use crate::request::Begun;
use crate::request::old_build_tests::{booted_over, old_log};
use crate::session::testing::connection;

/// The arguments of a call under the id `alpha` about `subject`.
fn about(subject: &str) -> Value {
    json!({"subject": subject, "request_id": "alpha", "sid": TEST_SID})
}

/// The refusal of the door to a call of `verb` with `arguments`.
async fn refused(jojobot: &crate::Jojobot, verb: &'static str, arguments: Value) -> Value {
    let params = CallToolRequestParams::new(verb)
        .with_arguments(arguments.as_object().expect("an object").clone());
    let context = jojobot.call_context(Some(TEST_SID), verb, false);
    let Begun::Refused(answer) = jojobot.begin_request(&params, &context).await else {
        panic!("{verb} was not refused over an id the former writer left in parts");
    };
    json_of(&answer)
}

/// The answer says that nothing was written, that a person has to read the thing back, and
/// which parts landed.
fn names_what_landed(answer: &Value, parts: &[&str], case: &str) {
    assert_eq!(answer["wrote"], false, "{case}: {answer}");
    assert_eq!(answer["fix_by"], "person", "{case}: {answer}");
    let how = answer["how_to_proceed"].as_str().unwrap_or_default();
    assert!(how.contains("Read the thing back"), "{case}: {answer}");
    assert!(
        !how.contains('\n') && !how.contains("  "),
        "{case}: {answer}"
    );
    for part in parts {
        assert!(how.contains(part), "{case}: {part} is not named: {answer}");
    }
}

#[tokio::test]
async fn a_verb_that_saves_once_answers_an_id_left_in_parts_unfinished() {
    for (verb, part) in [
        ("capture", "claim"),
        ("capture", "check_in_schedule"),
        ("capture", "clear_due"),
        ("update_fact", "claim"),
        ("update_fact", "archive"),
        ("update_fact", "section"),
        ("update_fact", "review_mark"),
        ("update_entity", "claim"),
        ("add_entity", "entity"),
        ("rename_entity", "rename"),
        ("archive_entity", "restore"),
        ("journal", "entry"),
        ("start_here", "mark"),
        ("post_message", "post"),
        ("set_charter", "charter"),
    ] {
        let log = old_log(verb, &[part], &about("bot:otto"), None).await;
        let jojobot = connection(Served::of(booted_over(&log).await));
        let another_verb = match verb {
            "capture" => "update_fact",
            _ => "capture",
        };
        // The id is not finished by the same call, nor by another one.
        for (sent_as, subject) in [
            (verb, "bot:otto"),
            (verb, "bot:gamma"),
            (another_verb, "bot:otto"),
        ] {
            let answer = refused(&jojobot, sent_as, about(subject)).await;
            let case = format!("{verb} {part}, sent as {sent_as} about {subject}");
            names_what_landed(&answer, &[part], &case);
        }
    }
}

/// **Every part of one id is named**, not the last one alone.
#[tokio::test]
async fn an_id_left_in_two_parts_names_both() {
    let parts = ["review_mark", "archive"];
    let log = old_log("update_fact", &parts, &about("bot:otto"), None).await;
    let jojobot = connection(Served::of(booted_over(&log).await));

    let answer = refused(&jojobot, "update_fact", about("bot:otto")).await;

    names_what_landed(&answer, &parts, "two parts");
}
