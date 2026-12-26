//! **A post to an operator who owns more than one box says the sentence the
//! operator's page says.** One function renders it, so the verb and the page cannot
//! tell a caller different things (rule 498).

use super::testing::*;
use crate::harness::json_of;
use crate::harness::with_args;
use jojobot_domain::mailbox::MailboxName;
use serde_json::json;

async fn posters(jojobot: &crate::Jojobot, sid: &str, value: &str) {
    crate::memory::testing::capture_ok(
        jojobot,
        with_args(
            crate::memory::testing::capture_args("topic:instance", "who may post to the operator"),
            json!({"sid": sid,"sets": {"operator_posters": value}}),
        ),
    )
    .await;
}

async fn post(jojobot: &crate::Jojobot, sid: &str) -> serde_json::Value {
    json_of(
        &jojobot
            .call(
                "post_message",
                json!({"to": "person:milhouse","body": "the report","sid": sid}),
            )
            .await
            .expect("a post answers"),
    )
}

#[tokio::test]
async fn operator_post_policy_uses_the_instance_list_and_routes_other_bots_to_their_manager() {
    let jojobot = crate::harness::handler();
    let alpha = owning(&jojobot, "alpha").await;
    let gamma = owning(&jojobot, "gamma").await;
    let manager = owning(&jojobot, "em").await;
    owning(&jojobot, "assistant").await;
    name_the_operator(&jojobot, "milhouse").await;
    crate::memory::testing::capture_ok(
        &jojobot,
        with_args(crate::memory::testing::capture_args("bot:gamma", "who receives the report"), json!({"sid": crate::harness::as_bot(&jojobot, "assistant"),"sets": {"reports_to": "bot:em"}})),
    )
    .await;
    posters(&jojobot, &manager, "bot:alpha").await;

    let refused = post(&jojobot, &gamma).await;
    assert_eq!(refused["status"], "blocked", "{refused}");
    assert_eq!(refused["wrote"], false, "{refused}");
    assert_eq!(
        refused["refusal_code"], "OperatorPostNotAllowed",
        "{refused}"
    );
    assert!(
        refused["how_to_proceed"]
            .as_str()
            .unwrap()
            .contains("bot:em"),
        "{refused}"
    );
    assert!(boxes_owned_by(&jojobot, "person:milhouse").await.is_empty());

    let allowed = post(&jojobot, &alpha).await;
    assert!(allowed["id"].is_string(), "{allowed}");
    let box_name = boxes_owned_by(&jojobot, "person:milhouse").await.remove(0);
    assert_eq!(store_counts(&jojobot, &box_name).await, (1, 0, 0));

    posters(&jojobot, &manager, "bot:gamma").await;
    assert!(post(&jojobot, &gamma).await["id"].is_string());
    assert_eq!(post(&jojobot, &alpha).await["status"], "blocked");
    posters(&jojobot, &manager, "").await;
    assert_eq!(post(&jojobot, &gamma).await["status"], "blocked");
    assert_eq!(store_counts(&jojobot, &box_name).await, (2, 0, 0));
}

#[tokio::test]
async fn operator_post_policy_with_no_list_allows_only_the_chart_head() {
    let jojobot = crate::harness::handler();
    let head = owning(&jojobot, "em").await;
    let report = owning(&jojobot, "gamma").await;
    let leaf = owning(&jojobot, "alpha").await;
    owning(&jojobot, "assistant").await;
    crate::memory::testing::ensure(&jojobot, "person:milhouse").await;
    crate::memory::testing::capture_ok(
        &jojobot,
        with_args(
            crate::memory::testing::capture_args("topic:instance", "who the operator is"),
            json!({"sets": {"operator": "person:milhouse"}}),
        ),
    )
    .await;
    crate::memory::testing::capture_ok(
        &jojobot,
        with_args(crate::memory::testing::capture_args("bot:gamma", "who receives the report"), json!({"sid": crate::harness::as_bot(&jojobot, "assistant"),"sets": {"reports_to": "bot:em"}})),
    )
    .await;
    assert_eq!(post(&jojobot, &report).await["status"], "blocked");
    assert_eq!(post(&jojobot, &leaf).await["status"], "blocked");
    assert!(boxes_owned_by(&jojobot, "person:milhouse").await.is_empty());
    assert!(post(&jojobot, &head).await["id"].is_string());
}

#[tokio::test]
async fn a_post_to_an_operator_owning_two_boxes_says_the_shared_sentence() {
    let jojobot = mailbox_handler();
    let sender = owning(&jojobot, "epsilon").await;
    name_the_operator(&jojobot, "milhouse").await;
    // The healthy post first: one box, and it lands.
    let landed = send(&jojobot, "person:milhouse", "epsilon", "the first note").await;
    assert_ne!(landed["status"], "blocked", "{landed}");

    jojobot
        .mailboxes
        .create_mailbox(
            &MailboxName("milhouse-spare".to_string()),
            &jojobot_domain::memory::EntityId("person:milhouse".to_string()),
            None,
        )
        .await
        .expect("a second box is written straight to the store");
    let names: Vec<String> = boxes_owned_by(&jojobot, "person:milhouse")
        .await
        .iter()
        .map(|name| name.as_str().to_string())
        .collect();
    assert_eq!(names.len(), 2, "{names:?}");

    let refused = json_of(
        &jojobot
            .call(
                "post_message",
                json!({"to": "person:milhouse","body": "the second note","sid": sender}),
            )
            .await
            .expect("a refusal is an answer"),
    );
    assert_eq!(refused["status"], "blocked", "{refused}");
    assert_eq!(refused["fix_by"], "person", "{refused}");
    let how = refused["how_to_proceed"].as_str().expect("a way forward");
    assert!(
        how.contains(&crate::orientation::instance_zone::operator_owns_several_boxes(&names)),
        "the verb says the shared sentence: {how}"
    );
}

#[tokio::test]
async fn operator_post_policy_list_requires_the_head_for_its_first_write_and_later_changes() {
    let jojobot = crate::harness::handler();
    let head = owning(&jojobot, "em").await;
    let leaf = owning(&jojobot, "gamma").await;
    crate::memory::testing::ensure(&jojobot, "topic:instance").await;
    owning(&jojobot, "assistant").await;
    crate::memory::testing::capture_ok(
        &jojobot,
        with_args(crate::memory::testing::capture_args("bot:gamma", "who manages this bot"), json!({"sid": crate::harness::as_bot(&jojobot, "assistant"),"sets": {"reports_to": "bot:em"}})),
    )
    .await;
    for value in ["bot:gamma", ""] {
        let refused = json_of(
            &jojobot
                .call(
                    "capture",
                    with_args(
                        crate::memory::testing::capture_args(
                            "topic:instance",
                            "posting permission",
                        ),
                        json!({"sid": leaf.clone(),"sets": {"operator_posters": value}}),
                    ),
                )
                .await
                .expect("a refusal answers"),
        );
        assert_eq!(refused["status"], "blocked", "{refused}");
        assert!(
            !jojobot
                .instance_fields()
                .await
                .unwrap()
                .contains_key("operator_posters")
        );
    }
    posters(&jojobot, &head, "bot:gamma").await;
    let refused = json_of(
        &jojobot
            .call(
                "capture",
                with_args(
                    crate::memory::testing::capture_args(
                        "topic:instance",
                        "remove posting permission",
                    ),
                    json!({"sid": leaf,"sets": {"operator_posters": ""}}),
                ),
            )
            .await
            .expect("a refusal answers"),
    );
    assert_eq!(refused["status"], "blocked", "{refused}");
    assert_eq!(
        jojobot.instance_fields().await.unwrap()["operator_posters"],
        "bot:gamma"
    );
    posters(&jojobot, &head, "").await;
    assert_eq!(
        jojobot.instance_fields().await.unwrap()["operator_posters"],
        ""
    );
}
