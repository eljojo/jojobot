//! "I added to the packing list, and the receipt did not blame me for what the
//! server wrote."
//!
//! A list write carries keys the server mints: the entry's place, the turn and
//! the count a move holds, and what a tick records. A caller never sends them,
//! so a receipt that says they were sent as the caller's own fields, and advises
//! `sets` for them, is wrong twice. A key the caller really did send as an own
//! field is still told apart.

use serde_json::json;

use super::dsl::{Answer, Session, Story};
use super::list_ticks::read_states;
use super::lists::{a_list_on_the_trip, add_entry, read_back};

/// The keys the server mints on a list write.
const MINTED: [&str; 6] = [
    "order",
    "held_turn",
    "held_since",
    "tick_entry",
    "tick_act",
    "tick_session",
];

/// **No minted key is named as stayed, and the receipt never says it was sent.**
/// The receipt always carries `stayed_on_the_record`, so it is read at its place
/// and must be there and empty: a receipt that dropped the list altogether is a
/// receipt that stopped saying what stayed. The words are read for the key names
/// and for the sentence that blames the caller.
fn names_no_minted_key(answer: &Answer) {
    let body = answer.json();
    let stayed = body["stayed_on_the_record"].as_array().unwrap_or_else(|| {
        panic!(
            "the receipt carries no stayed_on_the_record list: {}",
            answer.raw()
        )
    });
    assert!(
        stayed.is_empty(),
        "the server's own keys are named as stayed on the record: {}",
        answer.raw()
    );
    for key in MINTED {
        assert!(
            !answer.raw().contains(&format!("{key}, "))
                && !answer.raw().contains(&format!(" {key} stay")),
            "the receipt names {key} among keys that stayed: {}",
            answer.raw()
        );
    }
    assert!(
        !answer.raw().contains("sent as its own fields"),
        "the receipt says the caller sent an own field: {}",
        answer.raw()
    );
}

pub(super) async fn the_packing_list(s: &Session) {
    a_list_on_the_trip(s, "packing", json!({"tick": "sink"})).await;
}

#[tokio::test]
async fn a_capture_on_a_list_does_not_say_the_caller_sent_the_order() {
    let (_story, s) = Story::begin_with_session("bot:gamma").await;
    the_packing_list(&s).await;

    let plain = s
        .call(
            "capture",
            json!({"subject": "list:packing", "content": "tent", "provenance": "testimony"}),
        )
        .await;
    names_no_minted_key(&plain);
    assert_eq!(read_back(&s, "list:packing").await, ["tent"]);

    let first = s
        .call(
            "capture",
            json!({"subject": "list:packing", "content": "stove", "provenance": "testimony",
                   "after": "first"}),
        )
        .await;
    names_no_minted_key(&first);
    assert_eq!(
        read_back(&s, "list:packing").await,
        ["stove", "tent"],
        "the entry placed first reads first"
    );

    s.wrap("added two entries").await;
}

#[tokio::test]
async fn a_tick_does_not_say_the_caller_sent_what_the_server_recorded() {
    let (_story, s) = Story::begin_with_session("bot:gamma").await;
    the_packing_list(&s).await;
    let tent = add_entry(&s, "list:packing", "tent", None).await;

    let ticked = s
        .call(
            "capture",
            json!({"subject": "list:packing", "content": "done it", "provenance": "testimony",
                   "tick": {"entry": tent, "act": "done"}}),
        )
        .await;
    names_no_minted_key(&ticked);
    assert_eq!(
        read_states(&s, "list:packing").await,
        ["tent:done"],
        "the ticked entry reads done on a sink list"
    );

    s.wrap("ticked the tent").await;
}

#[tokio::test]
async fn a_move_does_not_say_the_caller_sent_what_the_server_held() {
    let (_story, s) = Story::begin_with_session("bot:gamma").await;
    the_packing_list(&s).await;
    add_entry(&s, "list:packing", "tent", None).await;
    let stove = add_entry(&s, "list:packing", "stove", None).await;

    let moved = s
        .call("update_fact", json!({"address": stove, "after": "first"}))
        .await;
    names_no_minted_key(&moved);
    assert_eq!(
        read_back(&s, "list:packing").await,
        ["stove", "tent"],
        "the moved entry reads first"
    );

    s.wrap("moved the stove").await;
}
