use super::*;
use crate::harness::with_args;
use crate::harness::*;
use crate::memory::testing::*;
use serde_json::json;

/// A `thing` retyped to a `list`: the stored kind is list, and the handle it
/// wore before is `thing:delta`.
async fn a_list_that_used_to_be_a_thing(jojobot: &Jojobot) {
    ensure(jojobot, "thing:delta").await;
    let renamed = json_of(
        &jojobot
            .call("rename_entity", json!({"handle": "thing:delta","to": "list:homer-chores","sid": crate::harness::TEST_SID}))
            .await
            .expect("rename ok"),
    );
    assert_ne!(renamed["status"], "blocked", "{renamed}");
}

/// **A tick sent to the handle a list used to wear is still a tick on a list.**
/// The kind the tick gate judges is the one the store holds, not the one the
/// caller's spelling carries.
#[tokio::test]
async fn a_tick_through_a_lists_former_handle_ticks_the_entry() {
    let jojobot = handler();
    a_list_that_used_to_be_a_thing(&jojobot).await;
    let entry = capture_ok(&jojobot, capture_args("list:homer-chores", "pay the bill")).await;
    let address = address_of(&entry);

    let ticked = json_of(
        &jojobot
            .call(
                "capture",
                with_args(
                    capture_args("thing:delta", "done"),
                    json!({"tick": {"entry": address,"act": "done"}}),
                ),
            )
            .await
            .expect("capture ok"),
    );
    assert_ne!(ticked["status"], "blocked", "{ticked}");
    assert_eq!(ticked["ticked"]["act"], "done", "{ticked}");
}

/// **A batch of ticks sent to a former handle is judged on the stored kind too.**
#[tokio::test]
async fn a_batch_of_ticks_through_a_lists_former_handle_ticks_the_entries() {
    let jojobot = handler();
    a_list_that_used_to_be_a_thing(&jojobot).await;
    let entry = capture_ok(&jojobot, capture_args("list:homer-chores", "pay the bill")).await;
    let address = address_of(&entry);

    let ticked = json_of(
        &jojobot
            .call(
                "capture",
                with_args(
                    capture_args("thing:delta", ""),
                    json!({"content": String::new(),"ticks": [{"entry": address,"act": "done"}]}),
                ),
            )
            .await
            .expect("capture ok"),
    );
    assert_ne!(ticked["status"], "blocked", "{ticked}");
}

/// **An empty-worded capture through a list's former handle is told the four ways
/// to write to a list**, not the plain refusal for empty words: the gate reads the
/// stored kind.
#[tokio::test]
async fn empty_words_through_a_lists_former_handle_are_told_the_list_routes() {
    let jojobot = handler();
    a_list_that_used_to_be_a_thing(&jojobot).await;
    let refused = json_of(
        &jojobot
            .call("capture", capture_args("thing:delta", ""))
            .await
            .expect("a refusal is an answer"),
    );
    assert_eq!(refused["status"], "blocked", "{refused}");
    assert!(
        refused["how_to_proceed"]
            .as_str()
            .is_some_and(|how| how.contains("entries")),
        "{refused}"
    );
}

fn a_tick_batch(subject: &str, address: &str, acts: &[&str]) -> serde_json::Value {
    with_args(
        capture_args(subject, ""),
        json!({"content": String::new(),"ticks": acts.iter()
                .map(|act| json!({"entry": address,"act": (*act)}))
                .collect::<Vec<_>>()}),
    )
}

/// **A batch through a former handle is judged in order, as through the current
/// one.** Two `done` ticks on one entry cannot stand, so the batch is refused whole
/// and nothing lands; `done` then `undone` can, and lands.
#[tokio::test]
async fn a_batch_through_a_lists_former_handle_is_judged_in_order() {
    for subject in ["list:homer-chores", "thing:delta"] {
        let jojobot = handler();
        a_list_that_used_to_be_a_thing(&jojobot).await;
        let entry = capture_ok(&jojobot, capture_args("list:homer-chores", "pay the bill")).await;
        let address = address_of(&entry);

        let twice = json_of(
            &jojobot
                .call(
                    "capture",
                    a_tick_batch(subject, &address, &["done", "done"]),
                )
                .await
                .expect("a refusal is an answer"),
        );
        assert_eq!(twice["status"], "blocked", "{subject}: {twice}");
        assert_eq!(twice["wrote"], false, "{subject}: {twice}");

        let there_and_back = json_of(
            &jojobot
                .call(
                    "capture",
                    a_tick_batch(subject, &address, &["done", "undone"]),
                )
                .await
                .expect("capture ok"),
        );
        assert_ne!(
            there_and_back["status"], "blocked",
            "{subject}: {there_and_back}"
        );
    }
}
