//! **Who may post to the operator, and who may change that list.**

use super::testing::*;
use crate::harness::json_of;
use crate::harness::with_args;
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
    // The assistant reports to em, so em heads the chart.
    crate::memory::testing::capture_ok(
        &jojobot,
        with_args(
            crate::memory::testing::capture_args("bot:assistant", "who heads the chart"),
            json!({"sid": crate::harness::as_bot(&jojobot, "assistant"),"sets": {"reports_to": "bot:em"}}),
        ),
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
                .reads
                .instance_fields()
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
        jojobot.reads.instance_fields()["operator_posters"],
        "bot:gamma"
    );
    posters(&jojobot, &head, "").await;
    assert_eq!(jojobot.reads.instance_fields()["operator_posters"], "");
}
