//! **An id the former writer left in parts is answered unfinished by every verb that
//! wrote its claim, its due clear or its schedule in parts.** Those writes are one
//! append now, so no later call finishes a part. The answer tells the caller to read
//! the thing back, and the call writes nothing.

use jojobot_domain::request::{self, Scope};
use rmcp::handler::server::wrapper::Parameters;
use std::sync::Arc;

use super::testing::*;
use super::*;
use crate::harness::*;

/// A world whose ledger keeps ids, and a handler over it.
fn handler_with_ledger() -> (Jojobot, Served) {
    let (jojobot, world) = handler_staged();
    (jojobot.with_requests(world.requests()), world)
}

/// The scope of a call under `id`, as the dispatch opens it.
async fn begin(
    jojobot: &Jojobot,
    verb: &str,
    arguments: serde_json::Value,
    sid: &str,
) -> Arc<Scope> {
    let params = rmcp::model::CallToolRequestParams::new(verb.to_string())
        .with_arguments(arguments.as_object().expect("arguments").clone());
    match jojobot
        .begin_request(&params, &jojobot.call_context(Some(sid), verb, false))
        .await
    {
        crate::request::Begun::Fresh(scope, _flight) => scope,
        _ => panic!("the id can run"),
    }
}

/// Store a claim as the part `part` of the call under `arguments`, as the former
/// writer did, and leave the id open.
async fn leave_part(
    jojobot: &Jojobot,
    verb: &str,
    arguments: serde_json::Value,
    sid: &str,
    part: &str,
    note: &str,
) {
    let scope = begin(jojobot, verb, arguments, sid).await;
    let stored = request::within(
        scope,
        request::armed_part(
            part,
            Some(note.to_string()),
            jojobot.writes.capture(NewFact::about(
                EntityId::person("thing:alpha"),
                "a claim the former writer stored",
                "2026-08-10".parse().unwrap(),
            )),
        ),
    )
    .await;
    assert!(stored.is_ok(), "{stored:?}");
}

/// What the thing holds: each claim's id and words, so an edit that changed a
/// claim without adding one is seen too.
async fn claims_held(world: &Served) -> Vec<(String, String)> {
    world
        .reads
        .recall(&EntityId::person("thing:alpha"))
        .unwrap()
        .into_iter()
        .map(|fact| (fact.id.0, fact.content))
        .collect()
}

fn assert_unfinished(answer: &serde_json::Value) {
    assert_eq!(answer["wrote"], false, "{answer}");
    assert_eq!(answer["fix_by"], "person", "{answer}");
    assert!(
        answer["how_to_proceed"]
            .as_str()
            .is_some_and(|how| how.contains("Read the thing back")),
        "{answer}"
    );
}

/// An edit of a claim under an id whose part `part` the former writer stored.
async fn an_edit_left_as(part: &str) {
    let (jojobot, world) = handler_with_ledger();
    ensure(&jojobot, "bot:otto").await;
    let sid = writing_as(&jojobot);
    let landed = capture_ok(&jojobot, capture_args("thing:alpha", "the first claim")).await;
    let address = address_of(&landed);
    let arguments = serde_json::json!({"address": address, "content": "the second words",
        "request_id": "edit-1"});
    leave_part(
        &jojobot,
        "update_fact",
        arguments.clone(),
        &sid,
        part,
        "clears_due_on",
    )
    .await;
    let before = claims_held(&world).await;

    let scope = begin(&jojobot, "update_fact", arguments, &sid).await;
    let answer = request::within(
        scope,
        jojobot.update_fact(Parameters(UpdateFactArgs {
            request_id: Some("edit-1".into()),
            content: Some("the second words".into()),
            sid: Some(sid),
            ..update_args(&address)
        })),
    )
    .await
    .expect("the verb answers");
    assert_unfinished(&json_of(&answer));
    assert_eq!(
        claims_held(&world).await,
        before,
        "the answer writes nothing"
    );
}

#[tokio::test]
async fn an_edit_of_a_claim_under_an_id_left_in_parts_is_answered_unfinished() {
    an_edit_left_as("claim").await;
}

#[tokio::test]
async fn an_edit_whose_archive_part_the_former_writer_left_is_answered_unfinished() {
    an_edit_left_as("archive").await;
}

#[tokio::test]
async fn an_edit_whose_due_clear_part_the_former_writer_left_is_answered_unfinished() {
    an_edit_left_as("clear_due").await;
}

#[tokio::test]
async fn an_edit_whose_review_mark_part_the_former_writer_left_is_answered_unfinished() {
    an_edit_left_as("review_mark").await;
}

/// A move the former writer began: the section part holds the plan in its note.
#[tokio::test]
async fn a_section_move_under_an_id_left_in_parts_is_answered_unfinished() {
    let (jojobot, world) = handler_with_ledger();
    ensure(&jojobot, "bot:otto").await;
    let sid = writing_as(&jojobot);
    let landed = capture_ok(&jojobot, capture_args("thing:alpha", "the first claim")).await;
    let address = address_of(&landed);
    let arguments = serde_json::json!({"address": address, "after": address,
        "request_id": "move-1"});
    leave_part(
        &jojobot,
        "update_fact",
        arguments.clone(),
        &sid,
        "section",
        r#"{"rest":[["thing:alpha#f1","W","order"]]}"#,
    )
    .await;
    let before = claims_held(&world).await;

    let scope = begin(&jojobot, "update_fact", arguments, &sid).await;
    let answer = request::within(
        scope,
        jojobot.update_fact(Parameters(UpdateFactArgs {
            request_id: Some("move-1".into()),
            after: Some(address.clone()),
            sid: Some(sid),
            ..update_args(&address)
        })),
    )
    .await
    .expect("the verb answers");
    assert_unfinished(&json_of(&answer));
    assert_eq!(
        claims_held(&world).await,
        before,
        "the answer writes nothing"
    );
}

#[tokio::test]
async fn an_edit_of_a_thing_under_an_id_left_in_parts_is_answered_unfinished() {
    let (jojobot, world) = handler_with_ledger();
    ensure(&jojobot, "bot:otto").await;
    ensure(&jojobot, "thing:alpha").await;
    let sid = writing_as(&jojobot);
    let arguments = serde_json::json!({"handle": "thing:alpha", "sets": {"ended": "kept"},
        "request_id": "edit-2"});
    leave_part(
        &jojobot,
        "update_entity",
        arguments.clone(),
        &sid,
        "claim",
        "clears_due_on",
    )
    .await;
    let before = claims_held(&world).await;

    let scope = begin(&jojobot, "update_entity", arguments, &sid).await;
    let answer = request::within(
        scope,
        jojobot.update_entity(Parameters(
            serde_json::from_value(serde_json::json!({
                "handle": "thing:alpha", "sets": {"ended": "kept"},
                "request_id": "edit-2", "sid": sid,
            }))
            .expect("the arguments"),
        )),
    )
    .await
    .expect("the verb answers");
    assert_unfinished(&json_of(&answer));
    assert_eq!(
        claims_held(&world).await,
        before,
        "the answer writes nothing"
    );
}

/// A capture under an id whose part `part` the former writer stored.
async fn a_capture_left_as(part: &str) {
    let (jojobot, world) = handler_with_ledger();
    ensure(&jojobot, "bot:otto").await;
    ensure(&jojobot, "thing:alpha").await;
    let sid = writing_as(&jojobot);
    let arguments = serde_json::json!({"subject": "thing:alpha", "content": "ran it",
        "request_id": "check-in-1"});
    leave_part(
        &jojobot,
        "capture",
        arguments.clone(),
        &sid,
        part,
        "check_in_schedule:{}",
    )
    .await;
    let before = claims_held(&world).await;

    let scope = begin(&jojobot, "capture", arguments, &sid).await;
    let answer = request::within(
        scope,
        jojobot.capture(Parameters(CaptureArgs {
            request_id: Some("check-in-1".into()),
            sid: Some(sid),
            ..capture_args("thing:alpha", "ran it")
        })),
    )
    .await
    .expect("the verb answers");
    assert_unfinished(&json_of(&answer));
    assert_eq!(
        claims_held(&world).await,
        before,
        "the answer writes nothing"
    );
}

#[tokio::test]
async fn a_check_in_under_an_id_left_in_parts_is_answered_unfinished() {
    a_capture_left_as("claim").await;
}

#[tokio::test]
async fn a_capture_whose_schedule_part_the_former_writer_left_is_answered_unfinished() {
    a_capture_left_as("check_in_schedule").await;
}

#[tokio::test]
async fn a_capture_whose_due_clear_part_the_former_writer_left_is_answered_unfinished() {
    a_capture_left_as("clear_due").await;
}
