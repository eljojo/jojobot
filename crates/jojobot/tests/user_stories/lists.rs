//! "I keep a packing list for the camping trip, and I want it in order."
//!
//! **A list is an ordered set of short entries hung on the thing it is about.**
//! One kind serves a checklist, a queue and a rotation, and its `tick` setting
//! says which. A list may say which day or ISO week it covers. Entries are
//! claims on the list, placed by the server at the end, after a named entry or
//! at the front, and read back in that order.
//!
//! The roster names are the cast: a camping trip, a tent, a packing list.

use serde_json::json;

use super::dsl::{Session, Story};

/// A list on the camping trip, created with the settings given.
pub(super) async fn a_list_on_the_trip(s: &Session, handle: &str, sets: serde_json::Value) {
    s.add("thing:springfield-camping", "Springfield camping")
        .await;
    s.call(
        "add_entity",
        json!({"kind": "list", "handle": handle, "name": "Packing",
               "source": "user-named", "parent": "thing:springfield-camping",
               "sets": sets}),
    )
    .await;
}

/// The texts of a list's open entries, in the order `recall` serves them.
pub(super) async fn read_back(s: &Session, list: &str) -> Vec<String> {
    // `reship`: a second read of an unchanged list is otherwise collapsed.
    let answer = s
        .call("recall", json!({"subject": list, "reship": true}))
        .await;
    answer.json()["objects"][0]["entries"]
        .as_array()
        .unwrap_or_else(|| panic!("a list answers with its entries: {}", answer.raw()))
        .iter()
        .map(|entry| entry["text"].as_str().unwrap_or_default().to_string())
        .collect()
}

/// One entry captured on a list, with where it goes.
pub(super) async fn add_entry(s: &Session, list: &str, text: &str, after: Option<&str>) -> String {
    let mut args = json!({"subject": list, "content": text, "provenance": "testimony"});
    if let Some(after) = after {
        args["after"] = json!(after);
    }
    let answer = s.call("capture", args).await;
    answer.json()["address"]
        .as_str()
        .unwrap_or_else(|| panic!("a capture answers with the address: {}", answer.raw()))
        .to_string()
}

/// **A checklist reads back in the order its entries were added**, and an entry
/// placed after the first sits second. The empty list reads back empty first, so
/// the order is the entries' and not the read's.
#[tokio::test]
async fn entries_read_back_in_the_order_added_and_one_placed_after_the_first_sits_second() {
    let (_story, s) = Story::begin_with_session("bot:gamma").await;
    a_list_on_the_trip(&s, "packing", json!({"tick": "sink"})).await;
    assert_eq!(read_back(&s, "list:packing").await, Vec::<String>::new());

    let tent = add_entry(&s, "list:packing", "tent poles", None).await;
    add_entry(&s, "list:packing", "sleeping bags", None).await;
    add_entry(&s, "list:packing", "stove", None).await;
    assert_eq!(
        read_back(&s, "list:packing").await,
        ["tent poles", "sleeping bags", "stove"]
    );

    add_entry(&s, "list:packing", "lantern", Some(&tent)).await;
    assert_eq!(
        read_back(&s, "list:packing").await,
        ["tent poles", "lantern", "sleeping bags", "stove"]
    );

    // `after` must name an open entry: an unknown one, a done one and a word
    // that is no place are each refused, and nothing lands.
    s.call(
        "capture",
        json!({"subject": "list:packing", "content": "packed",
               "provenance": "testimony", "tick": {"entry": tent, "act": "done"}}),
    )
    .await;
    let held = read_back(&s, "list:packing").await;
    for after in ["list:packing#f99", tent.as_str(), "banana"] {
        s.refused(
            "capture",
            json!({"subject": "list:packing", "content": "kettle",
                   "provenance": "testimony", "after": after}),
        )
        .await
        .says("\"wrote\":false");
    }
    assert_eq!(read_back(&s, "list:packing").await, held);
}

/// **An entry may be a claim with an edge to a thing, and it reads back with the
/// link.** Its neighbour, a plain text entry, reads back with none.
#[tokio::test]
async fn an_entry_with_an_edge_reads_back_with_the_link() {
    let (_story, s) = Story::begin_with_session("bot:gamma").await;
    a_list_on_the_trip(&s, "packing", json!({"tick": "sink"})).await;
    s.add("work:bart-tent", "Bart's tent").await;
    add_entry(&s, "list:packing", "stove", None).await;
    s.call(
        "capture",
        json!({"subject": "list:packing", "content": "pitch the tent",
               "provenance": "testimony", "shape": "about", "object": "work:bart-tent"}),
    )
    .await;

    let answer = s.call("recall", json!({"subject": "list:packing"})).await;
    let entries = answer.json()["objects"][0]["entries"].clone();
    assert_eq!(entries[0]["text"], "stove");
    assert!(entries[0].get("link").is_none(), "{entries}");
    assert_eq!(entries[1]["text"], "pitch the tent");
    assert_eq!(entries[1]["link"]["object"], "work:bart-tent", "{entries}");
    assert_eq!(entries[1]["state"], "open");
}

/// **`after` on a subject that is not a list is refused naming the list kind.**
/// The paired positive is the same words captured with no `after`.
#[tokio::test]
async fn after_on_a_subject_that_is_not_a_list_is_refused() {
    let (_story, s) = Story::begin_with_session("bot:gamma").await;
    s.add("thing:springfield-camping", "Springfield camping")
        .await;

    s.refused(
        "capture",
        json!({"subject": "thing:springfield-camping", "content": "the trip is on",
               "provenance": "testimony", "after": "first"}),
    )
    .await
    .holds_at("/fix_by", "change")
    .says("\"wrote\":false");
    s.call(
        "capture",
        json!({"subject": "thing:springfield-camping", "content": "the trip is on",
               "provenance": "testimony"}),
    )
    .await
    .says("thing:springfield-camping");
}

/// **An entry carries its own words only, in search.** The list's name is on the
/// list, which is found by it; an entry that holds nothing asked for is not a hit
/// because it sits on a list with that name. The paired positive is a search for
/// the entry's own words, which finds it.
#[tokio::test]
async fn an_entry_is_found_by_its_own_words_and_not_by_the_name_of_its_list() {
    let (_story, s) = Story::begin_with_session("bot:gamma").await;
    s.add("thing:springfield-camping", "Springfield camping")
        .await;
    s.call(
        "add_entity",
        json!({"kind": "list", "handle": "packing", "name": "Campsite kit",
               "source": "user-named", "parent": "thing:springfield-camping"}),
    )
    .await;
    let stove = add_entry(&s, "list:packing", "kerosene stove", None).await;

    let by_words = s.call("search", json!({"query": "kerosene"})).await;
    by_words.says(&stove);

    let by_list_name = s.call("search", json!({"query": "Campsite"})).await;
    by_list_name.says("list:packing");
    by_list_name.never_says(&stove);
}
