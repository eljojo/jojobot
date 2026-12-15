//! **A contract, not a story: what the served verb text says.**
//!
//! These cases read the text a client is served for a verb, its description and
//! the schema of its arguments, and call no verb for a result. They hold the
//! surface's shape, and a feature is not reached by them, so they are not
//! stories. The two real stories of refusals that name real routes are in
//! `refusals_name_real_routes.rs`.

use serde_json::json;

use super::dsl::Story;

/// **The served description of `post_message` and of its `to` argument say,
/// before the post, that a post to a folded bot goes to the survivor and that
/// the receipt's `folded` block says so.** The positive the texts promise is
/// `mail_to_a_folded_bot_reaches_the_survivor_and_the_receipt_names_the_fold`,
/// which reads that block off a real receipt.
#[tokio::test]
async fn post_message_says_before_the_post_that_a_folded_bots_mail_goes_to_its_survivor() {
    let (_story, s) = Story::begin_with_session("bot:gamma").await;
    for text in [
        s.description("post_message").await,
        s.argument_description("post_message", "to").await,
    ] {
        assert!(text.contains("`folded`"), "{text}");
    }
}

/// **A key a served answer carries is named in the text of the verb that
/// carries it.** `list_runs` lists a run whose row cannot be read with
/// `unreadable` and `fix_by`; the four write verbs carry `reads_left` when a read
/// failed under their receipt. A client learns each from the text the verb is
/// served with, its description or its arguments', or not at all.
#[tokio::test]
async fn the_description_of_a_verb_names_the_keys_its_answer_can_carry() {
    let (_story, s) = Story::begin_with_session("bot:gamma").await;
    let list_runs = s.served_text("list_runs").await;
    for key in ["unreadable", "fix_by"] {
        assert!(
            list_runs.contains(key),
            "list_runs names {key}: {list_runs}"
        );
    }
    for verb in ["capture", "update_fact", "update_entity", "add_entity"] {
        let description = s.served_text(verb).await;
        assert!(
            description.contains("reads_left"),
            "{verb} names reads_left: {description}"
        );
    }
}

/// **An override argument is published by the verbs whose refusal carries a token.**
/// `capture` and `update_fact` are among them: a write that finishes work while what
/// it needs is unfinished is refused with one (rule 769). A verb that no refusal of
/// carries one for does not publish it, and a call that sends one there is refused
/// for it. A write that needs no override and sends one lands, unchanged by it.
#[tokio::test]
async fn the_verbs_whose_refusal_carries_a_token_publish_the_override_arguments() {
    let (_story, s) = Story::begin_with_session("bot:gamma").await;
    for argument in ["override_token", "override_reason"] {
        let publishing = s.verbs_publishing(argument).await;
        for verb in [
            "capture",
            "update_fact",
            "add_entity",
            "update_entity",
            "rename_entity",
            "declare_type",
        ] {
            assert!(
                publishing.iter().any(|name| name == verb),
                "{verb} publishes {argument}: {publishing:?}"
            );
        }
        assert!(
            !publishing.iter().any(|name| name == "recall"),
            "recall publishes {argument}: {publishing:?}"
        );
    }
    let refused = s
        .refused(
            "recall",
            json!({"subject": "bot:gamma", "override_token": "t"}),
        )
        .await;
    assert_eq!(
        refused.json()["refusal_code"],
        "UnknownArgument",
        "{}",
        refused.raw()
    );
    refused.says("override_token");
    let mut call = json!({"subject": "bot:gamma", "content": "a note", "provenance": "inference"});
    call["override_token"] = json!("t");
    call["override_reason"] = json!("r");
    s.call("capture", call).await;
    s.recall("bot:gamma").await.says("a note");
}

/// **A capability arrives as an argument on a verb that exists, and the document
/// verbs are the served exception.** `view` is an argument of `recall` and no
/// verb is named for a view; `read_document` and `put_document` are verbs.
#[tokio::test]
async fn a_capability_arrives_as_an_argument_and_the_document_verbs_are_served_verbs() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;

    // The argument a view arrives as is published by the verb that reads.
    let view = s.argument_description("recall", "view").await;
    assert!(!view.trim().is_empty(), "recall publishes view");
    // The negative: no verb is named for a view, and the verbs beside it are
    // there, so the list that was read is the whole list.
    s.has_no_verb_containing("view", &["recall", "search"])
        .await;
    // The exception: a document is read and written whole, by verbs.
    let served = s.served_verbs().await;
    for verb in ["read_document", "put_document"] {
        assert!(
            served.iter().any(|v| v == verb),
            "{verb} is a served verb: {served:?}"
        );
    }
}

/// **The `reviewed` argument names the resend route for a list a store failure cut.**
#[tokio::test]
async fn the_reviewed_argument_names_the_route_for_a_cut_list() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    let described = s.argument_description("update_entity", "reviewed").await;
    assert!(described.contains("request_id"), "{described}");
}
