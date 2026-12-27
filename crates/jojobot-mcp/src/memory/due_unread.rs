//! **A write over an unreadable instance record stores the due day the readable path would, or is
//! refused** (rule 130, rule 598). The record maps the operator's status words, and a word it maps
//! to `done` finishes a work item, so a word it may map is not guessed at.

use super::*;
use crate::harness::with_args;
use crate::harness::*;
use crate::memory::testing::*;
use serde_json::json;

/// An instance that maps `shipped` to `done`, written through the healthy handler.
async fn an_instance_mapping_shipped_to_done(healthy: &Jojobot) {
    let _ = writing_as(healthy);
    healthy
        .call("add_entity", add_args("topic", "instance", "Instance"))
        .await
        .expect("add ok");
    capture_ok(
        healthy,
        with_args(capture_args("topic:instance", "maps shipped to done"), json!({"sets": {(format!("{}shipped", jojobot_domain::memory::kinds::STATUS_WORD)): "done"},"provenance": "testimony"})),
    )
    .await;
}

/// A piece of work made with a decision day and a status, through `jojobot`.
async fn made_with_status(jojobot: &Jojobot, slug: &str, status: &str) -> serde_json::Value {
    let made = jojobot
        .call("add_entity", with_args(add_args("work", slug, slug), json!({"sets": {"decide_by": "2031-11-01", "status": status.to_string()},"sid": writing_as(jojobot)})))
        .await
        .expect("add_entity call ok");
    let body = json_of(&made);
    assert_ne!(body["status"], "blocked", "{slug}: {body}");
    body
}

/// **A word the unread record may map makes nothing, and a shipped word, which the record cannot
/// change, makes the thing with the day the healthy path stores.**
/// Sabotage: treat a failed instance read as an empty status map when deriving due_on.
#[tokio::test]
async fn a_word_the_unread_record_may_map_makes_nothing_and_a_shipped_word_stores_its_day() {
    let (healthy, world) = handler_staged();
    an_instance_mapping_shipped_to_done(&healthy).await;
    made_with_status(&healthy, "tau", "shipped").await;
    assert_eq!(fields_of(&healthy, "work:tau").await.get("due_on"), None);

    world.damage_the_merge_chain_of("topic:instance");
    let zeta = with_args(
        add_args("work", "zeta", "zeta"),
        json!({"sets": {"decide_by": "2031-11-01", "status": "shipped"}}),
    );
    if let Ok(answered) = healthy.call("add_entity", zeta).await {
        assert_eq!(json_of(&answered)["wrote"], false, "{answered:?}");
    }
    let made = healthy
        .reads
        .scan_entity(&EntityId("work:zeta".into()))
        .expect("it reads");
    assert!(
        made.is_none_or(|scan| scan.entity.is_none()),
        "nothing was made"
    );
    let now = made_with_status(&healthy, "epsilon", "now").await;
    assert!(now.get("reads_left").is_none(), "{now}");
    assert_eq!(
        fields_of(&healthy, "work:epsilon").await["due_on"],
        "2031-11-01"
    );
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
                .call("add_entity", with_args(add_args(kind, slug, slug), json!({"sets": (sets.iter()
                            .map(|(key, value)| (key.to_string(), value.to_string()))
                            .collect::<std::collections::BTreeMap<_, _>>()),"sid": writing_as(&jojobot)})))
                .await
                .expect("add_entity call ok"),
        );
        assert!(receipt.get("reads_left").is_none(), "{slug}: {receipt}");
        let held = fields_of(&jojobot, &format!("{kind}:{slug}")).await;
        assert_eq!(held["due_on"], "2031-11-01", "{slug}: {held}");
    }
}
