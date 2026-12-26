//! A refused group leaves its claims and the original due moment unchanged.

use super::*;
use crate::harness::with_args;
use crate::harness::*;
use crate::memory::testing::*;
use serde_json::json;

#[tokio::test]
async fn sealed_batch_a_store_error_keeps_the_original_due_moment() {
    let (healthy, inner) = crate::harness::handler_staged();
    ensure(&healthy, "list:homer-chores").await;
    capture_ok(
        &healthy,
        with_args(
            capture_args("list:homer-chores", "the chores run out in november"),
            json!({"sets": {"runs_out": "2026-11-01"}}),
        ),
    )
    .await;
    let list = EntityId("list:homer-chores".into());
    let due = |world: crate::harness::Served| {
        let list = list.clone();
        async move {
            world
                .reads
                .fields(&list)
                .expect("the fields read")
                .get("due_on")
                .cloned()
        }
    };
    let before_due = due(inner.clone()).await;
    assert!(before_due.is_some(), "the list holds a due moment");
    let before_records = inner.reads.recall(&list).unwrap();

    let failing = handler_on(&inner.over(FailsFromCommit::wrapping(1)));
    let cut = failing
        .call(
            "capture",
            with_args(
                capture_args("list:homer-chores", ""),
                json!({"entries": (["mow the lawn", "wash the car", "feed the cat"]
                    .iter()
                    .map(|text| text.to_string())
                    .collect::<Vec<_>>()),"sets": {"ended": "2026-10-20"}}),
            ),
        )
        .await;
    assert!(cut.is_err() || json_of(&cut.unwrap())["status"] == "blocked");
    assert_eq!(due(inner.clone()).await, before_due);
    assert_eq!(inner.reads.recall(&list).unwrap(), before_records);
}

/// A refused later item leaves the due moment owed before the call.
#[tokio::test]
async fn sealed_batch_a_refused_item_keeps_the_original_due_moment() {
    let (jojobot, inner) = crate::harness::handler_staged();
    ensure(&jojobot, "list:homer-chores").await;
    capture_ok(
        &jojobot,
        with_args(
            capture_args("list:homer-chores", "the chores run out in november"),
            json!({"sets": {"runs_out": "2026-11-01"}}),
        ),
    )
    .await;
    let list = EntityId("list:homer-chores".into());
    let due = |world: crate::harness::Served| {
        let list = list.clone();
        async move {
            world
                .reads
                .fields(&list)
                .expect("the fields read")
                .get("due_on")
                .cloned()
        }
    };
    let before_due = due(inner.clone()).await;
    assert!(before_due.is_some(), "the list holds a due moment");
    let before_records = inner.reads.recall(&list).unwrap();

    let cut = json_of(
        &jojobot
            .call("capture", with_args(capture_args("list:homer-chores", ""), json!({"entries": ["mow the lawn", {"content": "wash the car", "shape": "about", "object": "thing:kettle"}, "feed the cat"],"sets": {"ended": "2026-10-20"},"provenance": "testimony"})))
            .await
            .expect("a stopped batch answers"),
    );
    assert_eq!(cut["status"], "blocked", "{cut}");
    assert_eq!(due(inner.clone()).await, before_due);
    assert_eq!(inner.reads.recall(&list).unwrap(), before_records);
}
