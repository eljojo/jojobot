//! What a read past the last item answers, and what a cut dependency picture says it did not
//! enter.

use super::*;
use crate::harness::with_args;
use serde_json::json;

/// The note an answer carries for an offset past its end.
fn note(answer: &serde_json::Value) -> &str {
    answer["past_the_end"]
        .as_str()
        .unwrap_or_else(|| panic!("an offset past the end says so: {answer}"))
}

async fn read(jojobot: &Jojobot, subject: &str, args: serde_json::Value) -> serde_json::Value {
    recall_json(jojobot, with_args(recall_args(subject), args)).await
}

#[tokio::test]
async fn an_offset_past_one_things_claims_says_how_many_it_holds() {
    let jojobot = handler();
    capture_ok(&jojobot, capture_args("person:alpha", "is painted green")).await;
    capture_ok(&jojobot, capture_args("person:alpha", "has a dented flag")).await;

    let inside = read(&jojobot, "person:alpha", json!({"offset": 1})).await;
    assert_eq!(
        inside["objects"][0]["facts"].as_array().map(Vec::len),
        Some(1),
        "{inside}"
    );
    assert!(inside.get("past_the_end").is_none(), "{inside}");

    let past = read(&jojobot, "person:alpha", json!({"offset": 2})).await;
    assert!(note(&past).contains("2 facts"), "{past}");
    assert_eq!(
        past["objects"][0]["facts"].as_array().map(Vec::len),
        Some(0),
        "{past}"
    );
}

#[tokio::test]
async fn an_offset_past_a_lists_entries_says_how_many_it_holds() {
    let jojobot = handler();
    ensure(&jojobot, "list:homer-chores").await;
    for step in ["sweep the shed", "oil the gate"] {
        capture_ok(&jojobot, capture_args("list:homer-chores", step)).await;
    }

    let past = read(
        &jojobot,
        "list:homer-chores",
        json!({"facts": null,"offset": 5}),
    )
    .await;
    assert!(note(&past).contains("2 entries"), "{past}");
    assert_eq!(
        past["objects"][0]["entries"].as_array().map(Vec::len),
        Some(0),
        "{past}"
    );
}

/// The ticks of a list are a part of their own: past the last one the page is empty, the total
/// stands, and nothing says there is more to read.
#[tokio::test]
async fn a_ticks_offset_past_the_last_tick_serves_an_empty_page_and_the_total() {
    let jojobot = handler();
    ensure(&jojobot, "list:homer-chores").await;
    capture_ok(
        &jojobot,
        capture_args("list:homer-chores", "sweep the shed"),
    )
    .await;
    for act in ["done", "undone"] {
        capture_ok(
            &jojobot,
            with_args(
                capture_args("list:homer-chores", ""),
                json!({"tick": {"entry": "list:homer-chores#f1","act": act}}),
            ),
        )
        .await;
    }

    let past = read(
        &jojobot,
        "list:homer-chores",
        json!({"facts": null,"ticks": true,"ticks_offset": 9}),
    )
    .await;
    let list = &past["objects"][0];
    assert_eq!(list["ticks"], json!([]), "{past}");
    assert_eq!(list["ticks_total"], 2, "{past}");
    assert!(list.get("ticks_left_out").is_none(), "{past}");
    assert!(past.get("past_the_end").is_none(), "{past}");
}

#[tokio::test]
async fn an_offset_past_a_selection_of_several_things_says_how_many_it_selected() {
    let jojobot = handler();
    ensure(&jojobot, "thing:kettle").await;
    ensure(&jojobot, "thing:ladder").await;

    let past = read(
        &jojobot,
        "person:alpha",
        json!({"subject": null,"kind": "thing","facts": null,"offset": 7}),
    )
    .await;
    assert!(note(&past).contains("2 objects"), "{past}");
    assert_eq!(past["objects"], json!([]), "{past}");
}

/// A thread read with a standing decision in front of it counts its own claims, so an offset
/// past them answers about the thread and leaves the decision out.
#[tokio::test]
async fn an_offset_past_a_threads_claims_answers_about_the_thread_alone() {
    let jojobot = handler();
    ensure(&jojobot, "thread:simpson-kitchen").await;
    ensure(&jojobot, "decision:paint-it-yellow").await;
    let filed = jojobot
        .call(
            "update_entity",
            json!({"handle": "decision:paint-it-yellow","parent": "thread:simpson-kitchen",
                   "sid": writing_as(&jojobot)}),
        )
        .await
        .expect("the update answers");
    assert_ne!(json_of(&filed)["status"], "blocked", "{}", json_of(&filed));
    capture_ok(
        &jojobot,
        capture_args("thread:simpson-kitchen", "the paint is bought"),
    )
    .await;

    let first = read(&jojobot, "thread:simpson-kitchen", json!({})).await;
    assert_eq!(first["count"], 2, "the decision and the thread: {first}");

    let past = read(&jojobot, "thread:simpson-kitchen", json!({"offset": 3})).await;
    assert!(note(&past).contains("1 facts"), "{past}");
    assert_eq!(past["count"], 1, "{past}");
    assert_eq!(past["objects"][0]["id"], "thread:simpson-kitchen", "{past}");
}

/// A picture that entered its bound names how many pieces of work it did not enter, which ones,
/// and how to read them.
#[tokio::test]
async fn a_cut_dependency_picture_serves_the_work_it_did_not_enter() {
    let jojobot = crate::harness::handler_shipped();
    let leaves: Vec<String> = (0..45_u64)
        .map(|n| {
            let mut state = 0x9e37_79b9_u64.wrapping_mul(n + 1);
            (0..16)
                .map(|_| {
                    state = state
                        .wrapping_mul(6364136223846793005)
                        .wrapping_add(1442695040888963407);
                    char::from(b'a' + ((state >> 33) % 26) as u8)
                })
                .collect()
        })
        .collect();
    for leaf in &leaves {
        work_with(&jojobot, &format!("work:{leaf}"), &[("status", "next")]).await;
    }
    let needs = leaves
        .iter()
        .map(|leaf| format!("work:{leaf}"))
        .collect::<Vec<_>>()
        .join(", ");
    work_with(
        &jojobot,
        "work:theta",
        &[("status", "next"), ("depends_on", &needs)],
    )
    .await;

    let answer = read(
        &jojobot,
        "work:theta",
        json!({"view": "ready","facts": null,"keys": ["status"],"sid": writing_as(&jojobot)}),
    )
    .await;
    let picture = &answer["objects"][0]["dependencies"];
    let entered = picture["nodes"].as_array().map_or(0, Vec::len);
    let unread = picture["unread"]["handles"]
        .as_array()
        .unwrap_or_else(|| panic!("the cut picture names what it left: {answer}"));
    assert_eq!(picture["unread"]["count"], unread.len(), "{answer}");
    assert_eq!(entered + unread.len(), 46, "{answer}");
    assert!(picture["unread"]["how_to_read"].is_string(), "{answer}");
}
