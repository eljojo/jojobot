//! **An id the former writer left in parts is answered unfinished at the door**, for every verb
//! that saves once now: no later call finishes a part. The answer tells the caller to read the
//! thing back, and the verb does not run. A verb that still writes in parts goes on.

use jojobot_domain::request;
use jojobot_domain::testing::build_new_fact;
use serde_json::json;

use super::testing::*;
use super::*;
use crate::harness::*;
use crate::request::Begun;

/// The answer of the door to `verb` under an id whose part `part` the former writer stored,
/// sent again about `subject`; the first call was about `thing:alpha`.
async fn sent_again_over(verb: &str, part: &str, subject: &str) -> Begun {
    let (jojobot, world) = handler_staged();
    let jojobot = jojobot.with_requests(world.requests());
    ensure(&jojobot, "bot:otto").await;
    ensure(&jojobot, "thing:alpha").await;
    let sid = writing_as(&jojobot);
    let sent = |subject: &str| {
        rmcp::model::CallToolRequestParams::new(verb.to_string()).with_arguments(
            json!({"subject": subject, "request_id": "left-1"})
                .as_object()
                .expect("arguments")
                .clone(),
        )
    };
    let call = sent("thing:alpha");
    let context = jojobot.call_context(Some(&sid), verb, false);
    let Begun::Fresh(scope, flight) = jojobot.begin_request(&call, &context).await else {
        panic!("the first call of {verb} runs");
    };
    let claim = build_new_fact(
        EntityId::person("thing:alpha"),
        "a claim the former writer stored",
        "2026-08-10".parse().unwrap(),
    );
    let stored = request::armed_part(part, None, jojobot.writes.capture(claim));
    let stored = request::within(scope, stored).await;
    assert!(stored.is_ok(), "{stored:?}");
    drop(flight);
    jojobot.begin_request(&sent(subject), &context).await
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
    ] {
        // The id is not finished by the same call, nor by another one.
        for subject in ["thing:alpha", "thing:omega"] {
            let Begun::Refused(answer) = sent_again_over(verb, part, subject).await else {
                panic!("{verb} ran over the part {part} of a former build");
            };
            let answer = json_of(&answer);
            assert_eq!(answer["wrote"], false, "{verb} {part}: {answer}");
            assert_eq!(
                answer["fix_by"], "person",
                "{verb} {part} about {subject}: {answer}"
            );
            assert!(
                answer["how_to_proceed"]
                    .as_str()
                    .is_some_and(|how| how.contains("Read the thing back")),
                "{verb} {part} about {subject}: {answer}"
            );
        }
    }
}

/// The pair of the case above: a door that refused every id with parts fails here.
#[tokio::test]
async fn a_verb_that_still_writes_in_parts_goes_on_over_them() {
    for (verb, part) in [("capture", "chunk-1")] {
        assert!(
            matches!(
                sent_again_over(verb, part, "thing:alpha").await,
                Begun::Fresh(..)
            ),
            "{verb} was refused over its own part {part}"
        );
    }
}
