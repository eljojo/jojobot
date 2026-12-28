//! **An id the former writer left in parts is answered unfinished at the door**, whatever verb
//! stored the part: every verb saves once, so no later call finishes it. The answer says that the
//! write may not be whole and to read the thing back, and the verb does not run.

use rmcp::model::CallToolRequestParams;
use serde_json::{Value, json};

use crate::harness::{Served, TEST_SID};
use crate::request::Begun;
use crate::request::old_build_tests::{booted_over, old_log};
use crate::session::testing::connection;

/// Each verb the former writer saved in parts, with a part it stored.
const LEFT_IN_PARTS: [(&str, &str); 15] = [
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
];

/// The arguments of a call under the id `alpha` about `subject`.
fn about(subject: &str) -> Value {
    json!({"subject": subject, "request_id": "alpha", "sid": TEST_SID})
}

/// The answer of the door to a call of `verb` with `arguments`.
async fn answered(jojobot: &crate::Jojobot, verb: &'static str, arguments: Value) -> Value {
    let params = CallToolRequestParams::new(verb)
        .with_arguments(arguments.as_object().expect("an object").clone());
    let context = jojobot.call_context(Some(TEST_SID), verb, false);
    let Begun::Repeat(answer) = jojobot.begin_request(&params, &context).await else {
        panic!("{verb} ran over an id the former writer left in parts");
    };
    serde_json::from_str(&answer.content[0].as_text().expect("text").text).expect("json")
}

/// **The same call, a call with other arguments and a call of another verb all get the
/// unfinished answer**, and the last two are told what differs.
#[tokio::test]
async fn an_id_left_in_parts_is_answered_unfinished_for_every_call_under_it() {
    for (verb, part) in LEFT_IN_PARTS {
        let log = old_log(verb, part, &about("bot:otto"), None).await;
        let jojobot = connection(Served::of(booted_over(&log).await));
        let another_verb = match verb {
            "capture" => "update_fact",
            _ => "capture",
        };
        for (sent_as, subject) in [
            (verb, "bot:otto"),
            (verb, "bot:gamma"),
            (another_verb, "bot:otto"),
        ] {
            let answer = answered(&jojobot, sent_as, about(subject)).await;
            let case = format!("{verb} {part}, sent as {sent_as} about {subject}: {answer}");
            assert_eq!(answer["repeat"], true, "{case}");
            assert_eq!(answer["landed"]["part"], part, "{case}");
            assert!(answer["landed"]["unfinished"].is_string(), "{case}");
            assert_eq!(
                answer["arguments_differed"] == true,
                subject != "bot:otto",
                "{case}"
            );
            assert_eq!(answer["first_verb"] == verb, sent_as != verb, "{case}");
        }
    }
}
