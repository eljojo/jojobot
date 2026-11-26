//! A refused group leaves its claims and the original due moment unchanged.

use super::*;
use crate::harness::*;
use crate::memory::testing::*;

#[tokio::test]
async fn sealed_batch_a_store_error_keeps_the_original_due_moment() {
    let (healthy, inner) = crate::harness::handler_staged();
    ensure(&healthy, "list:homer-chores").await;
    capture_ok(
        &healthy,
        CaptureArgs {
            sets: Some([("runs_out".to_string(), "2026-11-01".to_string())].into()),
            ..capture_args("list:homer-chores", "the chores run out in november")
        },
    )
    .await;
    let list = EntityId("list:homer-chores".into());
    let due = |world: crate::harness::Served| {
        let list = list.clone();
        async move {
            world
                .reads
                .fields(&list)
                .await
                .expect("the fields read")
                .get("due_on")
                .cloned()
        }
    };
    let before_due = due(inner.clone()).await;
    assert!(before_due.is_some(), "the list holds a due moment");
    let before_records = inner.reads.recall(&list).await.unwrap();

    let failing = handler_on(&inner.over(FailsFromCommit::wrapping(1)));
    let cut = failing
        .capture(Parameters(CaptureArgs {
            entries: Some(
                ["mow the lawn", "wash the car", "feed the cat"]
                    .iter()
                    .map(|text| crate::memory::capture::EntryItem::Text(text.to_string()))
                    .collect(),
            ),
            sets: Some([("ended".to_string(), "2026-10-20".to_string())].into()),
            ..capture_args("list:homer-chores", "")
        }))
        .await;
    assert!(cut.is_err() || json_of(&cut.unwrap())["status"] == "blocked");
    assert_eq!(due(inner.clone()).await, before_due);
    assert_eq!(inner.reads.recall(&list).await.unwrap(), before_records);
}

/// A refused later item leaves the due moment owed before the call.
#[tokio::test]
async fn sealed_batch_a_refused_item_keeps_the_original_due_moment() {
    let (jojobot, inner) = crate::harness::handler_staged();
    ensure(&jojobot, "list:homer-chores").await;
    capture_ok(
        &jojobot,
        CaptureArgs {
            sets: Some([("runs_out".to_string(), "2026-11-01".to_string())].into()),
            ..capture_args("list:homer-chores", "the chores run out in november")
        },
    )
    .await;
    let list = EntityId("list:homer-chores".into());
    let due = |world: crate::harness::Served| {
        let list = list.clone();
        async move {
            world
                .reads
                .fields(&list)
                .await
                .expect("the fields read")
                .get("due_on")
                .cloned()
        }
    };
    let before_due = due(inner.clone()).await;
    assert!(before_due.is_some(), "the list holds a due moment");
    let before_records = inner.reads.recall(&list).await.unwrap();

    let cut = json_of(
        &jojobot
            .capture(Parameters(CaptureArgs {
                entries: Some(vec![
                    crate::memory::capture::EntryItem::Text("mow the lawn".into()),
                    crate::memory::capture::EntryItem::Full {
                        content: "wash the car".into(),
                        details: None,
                        shape: Some("about".into()),
                        object: Some("thing:kettle".into()),
                    },
                    crate::memory::capture::EntryItem::Text("feed the cat".into()),
                ]),
                sets: Some([("ended".to_string(), "2026-10-20".to_string())].into()),
                provenance: Some("testimony".into()),
                ..capture_args("list:homer-chores", "")
            }))
            .await
            .expect("a stopped batch answers"),
    );
    assert_eq!(cut["status"], "blocked", "{cut}");
    assert_eq!(due(inner.clone()).await, before_due);
    assert_eq!(inner.reads.recall(&list).await.unwrap(), before_records);
}
