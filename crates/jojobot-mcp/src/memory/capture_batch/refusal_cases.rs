//! **What a batch says when one of its items is refused**: the reason the item
//! was refused, without the prefix the domain's error puts before it.

use super::*;
use crate::harness::*;
use crate::memory::testing::*;

/// **An item the guard refuses as an invalid claim is told by its reason alone.**
/// The domain's refusal reads `bad claim: <reason>`; the batch names the item and
/// says the reason after its own words, so the prefix would stand inside them.
#[tokio::test]
async fn an_item_refused_as_a_bad_claim_is_told_by_its_reason_without_the_prefix() {
    let jojobot = crate::harness::handler();
    ensure(&jojobot, "list:homer-chores").await;

    let refused = blocked(
        &jojobot
            .capture(Parameters(CaptureArgs {
                entries: Some(vec![
                    crate::memory::capture::EntryItem::Text("mow the lawn".into()),
                    crate::memory::capture::EntryItem::Full {
                        content: "".into(),
                        details: None,
                        shape: None,
                        object: None,
                    },
                ]),
                provenance: Some("testimony".into()),
                ..capture_args("list:homer-chores", "")
            }))
            .await
            .expect("a refused batch answers"),
    );
    let said = refused["how_to_proceed"].as_str().unwrap_or_default();
    assert!(
        said.contains("item 2 of 2"),
        "the refusal names the item: {refused}"
    );
    assert!(
        !said.contains("nothing was written: bad claim"),
        "the item's reason is told without the domain's prefix: {refused}"
    );
}

#[tokio::test]
async fn capture_preflight_uses_domain_admission_without_writing() {
    let jojobot = handler();
    ensure(&jojobot, "list:homer-chores").await;
    let check = jojobot
        .capture_one(
            capture_args("list:homer-chores", "rake"),
            crate::memory::capture::Mode {
                check_only: true,
                ..Default::default()
            },
            None,
        )
        .await
        .expect("preflight answers");
    assert_eq!(json_of(&check)["checked"], true);
    assert!(
        jojobot
            .reads
            .recall(&jojobot_domain::memory::EntityId::person(
                "list:homer-chores"
            ))
            .await
            .expect("read claims")
            .is_empty()
    );

    capture_ok(
        &jojobot,
        CaptureArgs {
            sets: Some([("record_capacity".into(), "1".into())].into()),
            ..capture_args("list:homer-chores", "the list holds one")
        },
    )
    .await;
    let refused = jojobot
        .capture_one(
            capture_args("list:homer-chores", "rake"),
            crate::memory::capture::Mode {
                check_only: true,
                ..Default::default()
            },
            None,
        )
        .await
        .expect("preflight refuses");
    assert_eq!(json_of(&refused)["status"], "blocked", "{refused:?}");
    assert_eq!(
        jojobot
            .reads
            .recall(&jojobot_domain::memory::EntityId::person(
                "list:homer-chores"
            ))
            .await
            .expect("read claims")
            .len(),
        1
    );
}
