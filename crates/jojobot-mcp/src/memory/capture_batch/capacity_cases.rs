//! **A batch is judged against the list's record ceiling as a whole** (rule 498).

use crate::harness::with_args;
use crate::harness::*;
use crate::memory::testing::*;
use serde_json::json;

/// **Five entries on a list that holds three are refused together and none lands.**
/// The check pass of a batch must see the ceiling the write path enforces, or the
/// first three entries land and the call fails on the fourth.
#[tokio::test]
async fn a_batch_past_the_lists_record_ceiling_lands_nothing() {
    let jojobot = handler();
    ensure(&jojobot, "list:homer-chores").await;
    let ceiling = capture_ok(
        &jojobot,
        with_args(
            capture_args("list:homer-chores", "the list holds three"),
            json!({"sets": {"record_capacity": "3"}}),
        ),
    )
    .await;
    assert_ne!(ceiling["status"], "blocked", "{ceiling}");

    let answer = json_of(
        &jojobot
            .call("capture", with_args(capture_args("list:homer-chores", ""), json!({"content": String::new(),"entries": (["mow", "rake", "weed", "prune", "water"]
                        .iter()
                        .map(|text| text.to_string())
                        .collect::<Vec<_>>())})))
            .await
            .expect("capture answers"),
    );
    assert_eq!(answer["status"], "blocked", "{answer}");
    assert_eq!(answer["wrote"], false, "{answer}");

    let read = json_of(
        &jojobot
            .call(
                "recall",
                with_args(recall_args("list:homer-chores"), json!({"facts": true})),
            )
            .await
            .expect("recall ok"),
    );
    let live = read["objects"][0]["facts"]
        .as_array()
        .map_or(0, |facts| facts.len());
    assert_eq!(live, 1, "only the ceiling claim stands: {read}");
}
