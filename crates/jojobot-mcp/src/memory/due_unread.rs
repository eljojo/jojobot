//! **A write over an unreadable instance record stores the due day the readable
//! path would, or none and says so** (rule 130, rule 598). The record maps the
//! operator's status words, and a word it maps to `done` finishes a work item.
//! Healthy controls run before the instance record suffers merge-chain damage.
//! Later creations use the same State with that record unreadable.

use super::*;
use crate::harness::*;
use crate::memory::testing::*;

/// An instance that maps `shipped` to `done`, written through the healthy handler.
async fn an_instance_mapping_shipped_to_done(healthy: &Jojobot) {
    let _ = writing_as(healthy);
    healthy
        .add_entity(Parameters(add_args("topic", "instance", "Instance")))
        .await
        .expect("add ok");
    capture_ok(
        healthy,
        CaptureArgs {
            sets: Some(std::collections::BTreeMap::from([(
                format!("{}shipped", jojobot_domain::memory::kinds::STATUS_WORD),
                "done".to_string(),
            )])),
            provenance: Some("testimony".into()),
            ..capture_args("topic:instance", "maps shipped to done")
        },
    )
    .await;
}

/// A piece of work made with a decision day and a status, through `jojobot`.
async fn made_with_status(jojobot: &Jojobot, slug: &str, status: &str) -> serde_json::Value {
    let made = jojobot
        .add_entity(Parameters(AddEntityArgs {
            sets: Some(std::collections::BTreeMap::from([
                ("decide_by".to_string(), "2031-11-01".to_string()),
                ("status".to_string(), status.to_string()),
            ])),
            sid: Some(writing_as(jojobot)),
            ..add_args("work", slug, slug)
        }))
        .await
        .expect("add_entity call ok");
    let body = json_of(&made);
    assert_ne!(body["status"], "blocked", "{slug}: {body}");
    body
}

/// Sabotage: treat a failed instance read as an empty status map when deriving due_on.
/// **A word the unread record may map to done stores no day, and the receipt
/// says so; a shipped word, which the record cannot change, stores the day the
/// healthy path stores.** On the healthy handler `shipped` means done, so the
/// work item owes nothing and holds no due day; the blind handler cannot know,
/// and used to store the decision day on a work item the operator's words had
/// finished. A work item at the shipped word `now` is paired: both handlers
/// store its day, and the blind receipt says nothing about the record.
#[tokio::test]
async fn a_word_the_unread_record_may_map_stores_no_due_day_and_a_shipped_word_stores_it() {
    // The world that declares the shipped kinds with their keys: a decision day is derived only
    // from the keys a kind declares.
    let (healthy, world) = handler_staged();
    an_instance_mapping_shipped_to_done(&healthy).await;

    let healthy_receipt = made_with_status(&healthy, "tau", "shipped").await;
    assert!(
        healthy_receipt.get("reads_left").is_none(),
        "{healthy_receipt}"
    );
    made_with_status(&healthy, "phi", "now").await;
    world.damage_the_merge_chain_of("topic:instance");
    let blind_receipt = made_with_status(&healthy, "zeta", "shipped").await;
    assert_eq!(
        fields_of(&healthy, "work:tau").await.get("due_on"),
        None,
        "a work item the operator's word finished holds no day"
    );
    assert_eq!(
        fields_of(&healthy, "work:zeta").await.get("due_on"),
        None,
        "the blind write stores the day the healthy one does: none"
    );
    // The former block is gone; the due-day account travels under reads_left.
    assert!(
        blind_receipt.get("instance_unread").is_none(),
        "the blind receipt carries no instance_unread block: {blind_receipt}"
    );
    assert!(
        blind_receipt["reads_left"]["not_worked_out"]
            .as_array()
            .is_some_and(|left| {
                left.contains(&serde_json::json!({"what": "due_on", "read": "instance_fields"}))
            }),
        "the unread due-day calculation is named: {blind_receipt}"
    );

    let blind_now = made_with_status(&healthy, "epsilon", "now").await;
    for slug in ["phi", "epsilon"] {
        assert_eq!(
            fields_of(&healthy, &format!("work:{slug}")).await["due_on"],
            "2031-11-01",
            "a shipped word is judged the same blind or healthy"
        );
    }
    assert!(
        blind_now.get("instance_unread").is_none(),
        "nothing was left unworked: {blind_now}"
    );
    assert!(blind_now.get("reads_left").is_none(), "{blind_now}");
}

/// **The unread record withholds a day only from a thing its words can finish.** A work
/// item with no status has no word to look up, and a thing of another kind is never finished
/// by its status, so each stores its day with the record unread and its receipt names nothing.
/// Sabotage: leave the day off a work item with no status, or off every kind.
#[tokio::test]
async fn a_thing_the_unread_words_cannot_finish_stores_its_due_day() {
    let (jojobot, world) = handler_staged();
    an_instance_mapping_shipped_to_done(&jojobot).await;
    world.damage_the_merge_chain_of("topic:instance");

    for (kind, slug, sets) in [
        ("work", "theta", vec![("decide_by", "2031-11-01")]),
        (
            "thing",
            "iota",
            vec![("runs_out", "2031-11-01"), ("status", "shipped")],
        ),
    ] {
        let receipt = json_of(
            &jojobot
                .add_entity(Parameters(AddEntityArgs {
                    sets: Some(
                        sets.iter()
                            .map(|(key, value)| (key.to_string(), value.to_string()))
                            .collect(),
                    ),
                    sid: Some(writing_as(&jojobot)),
                    ..add_args(kind, slug, slug)
                }))
                .await
                .expect("add_entity call ok"),
        );
        assert!(receipt.get("reads_left").is_none(), "{slug}: {receipt}");
        let held = fields_of(&jojobot, &format!("{kind}:{slug}")).await;
        assert_eq!(held["due_on"], "2031-11-01", "{slug}: {held}");
    }
}
