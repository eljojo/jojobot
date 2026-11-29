//! Contracts on the text this verb serves.

use crate::served::corpus::argument_description;
use crate::*;

/// **A validated constraint is stated where a caller reads it, not only where
/// it is refused.**
///
/// `subject` rides in the record and in the listing a reader sees before
/// opening anything, so it takes one plain line and refuses markup. Nothing
/// said so until the call was refused, and the parameter's own prose read as
/// style guidance — so a caller naming a tool or a field reached for backticks,
/// which every other prose surface here accepts, and paid a round-trip carrying
/// the whole body to find out.
///
/// **Both halves, because either alone is a lie of a different kind**: the
/// refusal happens through the verb a caller uses, and the constraint is on the
/// parameter a caller reads. A description stating a rule nothing enforces is
/// as wrong as a rule nothing states.
#[tokio::test]
async fn the_subject_constraint_is_refused_by_the_verb_and_stated_on_the_parameter() {
    use crate::harness::*;
    use crate::mailboxes::testing::*;
    use rmcp::handler::server::wrapper::Parameters;

    let jojobot = handler();
    make_box(&jojobot, "dev").await;
    let sid = as_bot(&jojobot, "gamma");

    // **The refusal is a blocked answer, not a raw protocol error** (rule 68):
    // a caller that cannot branch on the answer cannot act on it, and the
    // model on the other end gets a failure where it should get a next move.
    let refused = blocked(
        &jojobot
            .post_message(Parameters(PostMessageArgs {
                request_id: None,
                to: "dev".into(),
                body: "the shipment landed".into(),
                subject: Some("what `post_message` does with a title".into()),
                in_reply_to: None,
                sid: sid.clone(),
                supersedes: None,
            }))
            .await
            .expect("a subject carrying markup is an answer, not a protocol failure"),
    );
    let how = refused["how_to_proceed"]
        .as_str()
        .expect("a refusal says what to do instead");
    assert!(
        how.contains("subject"),
        "the refusal names the field it is about: {how}"
    );

    // **A second fault, through the same answer.** A subject can be refused
    // for more than one reason, and a refusal wired to one of them would send
    // the other back down the channel this card exists to close.
    let too_long = blocked(
        &jojobot
            .post_message(Parameters(PostMessageArgs {
                request_id: None,
                to: "dev".into(),
                body: "the shipment landed".into(),
                subject: Some("w".repeat(200)),
                in_reply_to: None,
                sid: sid.clone(),
                supersedes: None,
            }))
            .await
            .expect("an over-long subject is an answer too"),
    );
    assert!(
        too_long["how_to_proceed"]
            .as_str()
            .is_some_and(|how| how.contains("subject")),
        "{too_long}"
    );

    // …and the same message lands once the subject is one plain line, so the
    // refusal above is about the subject rather than about anything else in
    // the call.
    let posted = json_of(
        &jojobot
            .post_message(Parameters(PostMessageArgs {
                request_id: None,
                to: "dev".into(),
                body: "the shipment landed".into(),
                subject: Some("what post_message does with a title".into()),
                in_reply_to: None,
                sid,
                supersedes: None,
            }))
            .await
            .expect("post ok"),
    );
    assert_eq!(posted["subject"], "what post_message does with a title");

    // The constraint is on the parameter, where it is read before the call.
    let tools = Jojobot::tool_router().list_all();
    let post = tools
        .iter()
        .find(|t| t.name == "post_message")
        .expect("post_message is a tool");
    let subject = post
        .input_schema
        .get("properties")
        .and_then(|p| p.get("subject"))
        .and_then(|s| s.get("description"))
        .and_then(|d| d.as_str())
        .expect("the subject parameter is described");
    assert!(
        subject.contains("backtick"),
        "the trap a caller falls into must be named where they read: {subject}"
    );
    assert!(
        subject.contains("nothing is written"),
        "…and it must read as a validated contract rather than as advice: {subject}"
    );
}

/// **`post_message`'s body teaches quoting the operator by address, before the
/// first post.** One sentence in the argument a caller reads while writing the
/// message: the address of the claim that holds their words, `@kind:slug#fN`.
/// Paired with the post it describes: `quoting_the_operator` writes one and
/// reads the words back beside the citation.
#[test]
fn post_messages_body_teaches_quoting_the_operator_by_address() {
    let body = argument_description("post_message", "body");
    assert!(
        body.contains("@kind:slug#fN") && body.contains("quote the operator"),
        "post_message's body does not teach quoting the operator by address: {body}"
    );
}
