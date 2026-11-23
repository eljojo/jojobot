//! A refused group leaves its claims and the original due moment unchanged.

use super::*;
use crate::harness::*;
use crate::memory::testing::*;
use std::sync::Arc;

#[tokio::test]
async fn sealed_batch_a_store_error_keeps_the_original_due_moment() {
    let inner = Arc::new(jojobot_domain::memory::testing::InMemoryMemory::seeded());
    let healthy = handler_over(inner.clone());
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
    let due = |memory: Arc<jojobot_domain::memory::testing::InMemoryMemory>| {
        let list = list.clone();
        async move {
            jojobot_domain::memory::testing::reads_of(&*memory)
                .fields(&list)
                .await
                .expect("the fields read")
                .get("due_on")
                .cloned()
        }
    };
    let before_due = due(inner.clone()).await;
    assert!(before_due.is_some(), "the list holds a due moment");
    let before_records = inner.recall(&list).await.unwrap();

    let failing = Jojobot::new(
        Arc::new(FailsOnCapture {
            inner: inner.clone(),
            fails_from: 2,
            seen: Default::default(),
            edits_fail_from: usize::MAX,
            edits_seen: Default::default(),
        }),
        Arc::new(SpySearch::default()),
        Arc::new(jojobot_domain::mailbox::testing::InMemoryMailboxes::knowing_any_owner()),
        Arc::new(jojobot_domain::session::testing::InMemorySessions::new()),
        Arc::new(jojobot_domain::teaching::testing::InMemoryTeachings::new()),
        seeded_registry(),
    );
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
    assert_eq!(inner.recall(&list).await.unwrap(), before_records);
}

/// A refused later item leaves the due moment owed before the call.
#[tokio::test]
async fn sealed_batch_a_refused_item_keeps_the_original_due_moment() {
    let inner = Arc::new(jojobot_domain::memory::testing::InMemoryMemory::seeded());
    let jojobot = handler_over(inner.clone());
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
    let due = |memory: Arc<jojobot_domain::memory::testing::InMemoryMemory>| {
        let list = list.clone();
        async move {
            jojobot_domain::memory::testing::reads_of(&*memory)
                .fields(&list)
                .await
                .expect("the fields read")
                .get("due_on")
                .cloned()
        }
    };
    let before_due = due(inner.clone()).await;
    assert!(before_due.is_some(), "the list holds a due moment");
    let before_records = inner.recall(&list).await.unwrap();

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
    assert_eq!(inner.recall(&list).await.unwrap(), before_records);
}
