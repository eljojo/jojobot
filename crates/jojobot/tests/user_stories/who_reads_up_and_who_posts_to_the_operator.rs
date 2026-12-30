//! "Who may read what is above them, and who may write to the operator?"
//!
//! A bot reads down the chart and never up it. The operator's record says who
//! may post to the operator, and it says who the operator is: a change to either
//! holds on the very next call.

use serde_json::{Value, json};

use super::dsl::{Session, Story};

/// The head of the chart writes it: who reports to whom is the head's to say.
async fn reports_to(head: &Session, bot: &str, manager: &str) {
    head.event_with(
        bot,
        "who manages this bot",
        json!({"reports_to": manager}),
        &[],
    )
    .await;
}

async fn on_the_instance(s: &Session, sets: Value) {
    s.event_with("topic:instance", "how this instance runs", sets, &[])
        .await;
}

async fn may_not_page(bot: &Session, operator: &str) {
    let refused = bot
        .refused(
            "post_message",
            json!({"to": operator, "body": "kilnreport"}),
        )
        .await
        .json();
    assert_eq!(
        refused["refusal_code"], "OperatorPostNotAllowed",
        "{refused}"
    );
}

#[tokio::test]
async fn a_bot_asking_by_id_for_a_message_above_it_is_given_nothing_of_it() {
    let (story, s) = Story::begin_without_posting_permission("bot:otto").await;
    s.add("bot:marge", "Marge").await;
    s.add("bot:sigma", "Sigma").await;
    let head = story.as_bot("bot:assistant").await;
    reports_to(&head, "bot:marge", "bot:otto").await;
    let sigma = story.as_bot("bot:sigma").await;
    let marge = story.as_bot("bot:marge").await;
    let id = sigma.post("bot:otto", "the figure", "wiggum").await;

    let before = story.log_events().await;
    for history in [false, true] {
        let refused = marge
            .refused(
                "read_message",
                json!({"message_id": id, "history": history}),
            )
            .await;
        let refused = refused.never_says("wiggum").json();
        assert_eq!(refused["refusal_code"], "NotYours", "{refused}");
    }
    assert_eq!(story.log_events().await, before, "a refused read wrote");

    // ── the positive: the one it was left for reads it ──────────────────────
    s.call("read_message", json!({"message_id": id}))
        .await
        .says("wiggum");
}

/// Only the head of the chart says who may post: a bot under it can neither write the list
/// nor blank it.
async fn may_not_change_who_posts(bot: &Session) {
    for posters in ["bot:marge", ""] {
        bot.refused(
            "capture",
            json!({"subject": "topic:instance", "content": "who may post to the operator",
                   "sets": {"operator_posters": posters}}),
        )
        .await;
    }
}

#[tokio::test]
async fn the_operators_record_says_who_may_post_to_the_operator() {
    let (story, s) = Story::begin_without_posting_permission("bot:otto").await;
    s.add("bot:marge", "Marge").await;
    let head = story.as_bot("bot:assistant").await;
    reports_to(&head, "bot:otto", "bot:assistant").await;
    reports_to(&head, "bot:marge", "bot:otto").await;
    s.names_lisa_the_operator().await;
    let marge = story.as_bot("bot:marge").await;

    // ── no list: the head of the chart, and nobody else ─────────────────────
    may_not_change_who_posts(&marge).await;
    let refused = marge
        .refused(
            "post_message",
            json!({"to": "person:lisa", "body": "kilnreport"}),
        )
        .await
        .json();
    assert_eq!(refused["wrote"], false, "{refused}");
    assert_eq!(
        refused["refusal_code"], "OperatorPostNotAllowed",
        "{refused}"
    );
    assert!(
        refused["how_to_proceed"]
            .as_str()
            .is_some_and(|how| how.contains("bot:otto")),
        "the refusal names the manager: {refused}"
    );
    // ── the report goes through the manager, who gets it ────────────────────
    let report = marge.post("bot:otto", "Kiln", "kilnreport").await;
    let inbox = s.call("read_mailbox", json!({})).await.json();
    assert!(
        inbox["messages"].as_array().is_some_and(|messages| messages
            .iter()
            .any(|message| message["id"] == report && message["body"] == "kilnreport")),
        "{inbox}"
    );
    may_not_page(&s, "person:lisa").await;
    head.post("person:lisa", "from the head", "kilnreport")
        .await;
    assert_eq!(story.mail_held_by("person:lisa").await, (1, 0, 0));

    // ── a list: the bots on it, the head no longer among them ───────────────
    story.permit_operator_posts("bot:marge").await;
    marge
        .post("person:lisa", "from the listed", "kilnreport")
        .await;
    may_not_page(&head, "person:lisa").await;
    story.page("person:lisa").await.says("from the listed");

    // ── taken off the list: refused on the next call ────────────────────────
    s.add("bot:sigma", "Sigma").await;
    story.permit_operator_posts("bot:sigma").await;
    may_not_change_who_posts(&marge).await;
    may_not_page(&marge, "person:lisa").await;
    let sigma = story.as_bot("bot:sigma").await;
    sigma
        .post("person:lisa", "the list stands", "kilnreport")
        .await;

    // ── an empty list: nobody ───────────────────────────────────────────────
    on_the_instance(&head, json!({"operator_posters": ""})).await;
    may_not_page(&head, "person:lisa").await;
    may_not_page(&marge, "person:lisa").await;
    assert_eq!(story.mail_held_by("person:lisa").await, (3, 0, 0));
}

#[tokio::test]
async fn a_new_operator_gets_the_new_mail_and_the_old_one_keeps_theirs() {
    let (story, s) = Story::begin_without_posting_permission("bot:otto").await;
    s.add("person:milhouse", "Milhouse").await;
    s.names_lisa_the_operator().await;
    story.permit_operator_posts("bot:otto").await;
    s.post("person:lisa", "the first", "kilnreport").await;
    assert_eq!(story.mail_held_by("person:lisa").await, (1, 0, 0));

    let head = story.as_bot("bot:assistant").await;
    on_the_instance(&head, json!({"operator": "person:milhouse"})).await;

    let refused = s
        .refused(
            "post_message",
            json!({"to": "person:lisa", "body": "kilnreport"}),
        )
        .await
        .json();
    assert_eq!(refused["refusal_code"], "OperatorsBox", "{refused}");
    s.post("person:milhouse", "the second", "kilnreport").await;
    assert_eq!(story.mail_held_by("person:lisa").await, (1, 0, 0));
    assert_eq!(story.mail_held_by("person:milhouse").await, (1, 0, 0));
    story
        .page("person:milhouse")
        .await
        .says("the second")
        .never_says("the first");

    // ── the first operator again: what they were left is still theirs ───────
    on_the_instance(&head, json!({"operator": "person:lisa"})).await;
    story
        .page("person:lisa")
        .await
        .says("the first")
        .never_says("the second");
}
