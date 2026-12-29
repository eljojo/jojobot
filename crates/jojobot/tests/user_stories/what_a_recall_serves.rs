//! "I asked for two keys. What else came, what did not, and what was counted?"
//!
//! A recall that names what it wants still has to be honest about the rest: the
//! values it reads are the ones things hold now, the things it left out are the
//! ones the question was about, and a narrowed object brings its backing and its
//! holders only for what was asked.
//!
//! **Every thing that stays out sits beside one that comes back.**

use serde_json::{Value, json};

use super::dsl::{Session, Story};

async fn asked(s: &Session, mut args: Value) -> Value {
    args["reship"] = json!(true);
    s.call("recall", args).await.json()
}

async fn made(s: &Session, handle: &str, parent: &str, sets: Value) {
    let (kind, slug) = handle.split_once(':').expect("a handle");
    s.call(
        "add_entity",
        json!({"kind": kind, "handle": slug, "name": slug, "parent": parent,
               "source": "user-named", "sets": sets}),
    )
    .await;
}

fn ids(answer: &Value) -> Vec<&str> {
    let mut found: Vec<&str> = answer["objects"]
        .as_array()
        .unwrap_or_else(|| panic!("a list of objects: {answer}"))
        .iter()
        .filter_map(|object| object["id"].as_str())
        .collect();
    found.sort_unstable();
    found
}

#[tokio::test]
async fn the_values_in_use_are_what_the_selected_things_hold_now() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("place:alpha", "alpha").await;
    s.add("place:beta", "beta").await;
    made(&s, "thing:gamma", "place:alpha", json!({"color": "green"})).await;
    made(&s, "thing:epsilon", "place:alpha", json!({"color": "red"})).await;
    made(&s, "thing:omega", "place:alpha", json!({"color": "red"})).await;
    made(&s, "thing:kappa", "place:beta", json!({"color": "black"})).await;
    // Written twice by one thing, and once replaced.
    for color in ["blue", "red"] {
        s.call(
            "capture",
            json!({"subject": "thing:gamma", "content": "painted",
                   "provenance": "testimony", "sets": {"color": color}}),
        )
        .await;
    }

    let found = asked(&s, json!({"parent": "place:alpha", "values": "color"})).await;
    assert_eq!(
        found["values"]["in_use"],
        json!([{"value": "red", "things": 3}]),
        "{found}"
    );
    assert_eq!(found["values"]["distinct"], 1, "{found}");

    // The other parent holds its own value.
    let other = asked(&s, json!({"parent": "place:beta", "values": "color"})).await;
    assert_eq!(
        other["values"]["in_use"],
        json!([{"value": "black", "things": 1}]),
        "{other}"
    );

    // A key nobody wrote is an answer and no refusal.
    let none = asked(&s, json!({"parent": "place:alpha", "values": "weight"})).await;
    assert_eq!(none["values"]["distinct"], 0, "{none}");
}

#[tokio::test]
async fn a_key_filter_counts_as_left_out_only_what_the_question_was_about() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("place:alpha", "alpha").await;
    s.add("place:beta", "beta").await;
    for (handle, parent) in [
        ("thing:gamma", "place:alpha"),
        ("thing:epsilon", "place:alpha"),
        ("thing:omega", "place:beta"),
        ("work:lambda", "place:alpha"),
        ("thing:sigma", "place:alpha"),
        ("thing:kappa", "place:beta"),
    ] {
        made(&s, handle, parent, json!({"color": "red"})).await;
    }
    for handle in ["thing:epsilon", "thing:omega", "work:lambda"] {
        s.call(
            "archive_entity",
            json!({"handle": handle, "reason": "gone"}),
        )
        .await;
    }
    for (duplicate, survivor) in [
        ("thing:sigma", "thing:gamma"),
        ("thing:kappa", "thing:gamma"),
    ] {
        s.merge_entities(duplicate, survivor, "one thing, filed twice", None)
            .await;
    }

    let found = asked(
        &s,
        json!({"kind": "thing", "parent": "place:alpha",
               "fields": [{"key": "color", "value": "red"}]}),
    )
    .await;
    assert_eq!(ids(&found), ["thing:gamma"], "{found}");
    assert_eq!(found["archived_excluded"], 1, "{found}");

    // A folded thing's keys moved to its survivor, so the count of the folded is
    // asked without a key.
    let all = asked(&s, json!({"kind": "thing", "parent": "place:alpha"})).await;
    assert_eq!(ids(&all), ["thing:gamma"], "{all}");
    assert_eq!(all["archived_excluded"], 1, "{all}");
    assert_eq!(all["merged_excluded"], 1, "{all}");

    // The listing under the same parent counts the same.
    let listed = s
        .call(
            "list_entities",
            json!({"kind": "thing", "parent": "place:alpha", "reship": true}),
        )
        .await
        .json();
    let named: Vec<&Value> = listed["entities"]
        .as_array()
        .unwrap_or_else(|| panic!("a list of things: {listed}"))
        .iter()
        .map(|thing| &thing["id"])
        .collect();
    assert_eq!(named, ["thing:gamma"], "{listed}");
    assert_eq!(listed["archived_excluded"], 1, "{listed}");
    assert_eq!(listed["merged_excluded"], 1, "{listed}");
}

#[tokio::test]
async fn a_read_that_names_keys_brings_holders_and_backing_only_as_asked() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("person:bart", "Bart").await;
    s.add("place:alpha", "alpha").await;
    s.call(
        "capture",
        json!({"subject": "place:alpha", "content": "described", "provenance": "testimony",
               "sets": {"color": "red", "size": "big"}}),
    )
    .await;
    s.call(
        "capture",
        json!({"subject": "person:bart", "content": "goes there", "provenance": "testimony",
               "sets": {"admits": "place:alpha"}}),
    )
    .await;

    let narrow = asked(&s, json!({"subject": "place:alpha", "keys": ["color"]})).await;
    let object = &narrow["objects"][0];
    assert_eq!(object["fields"]["color"], "red", "{narrow}");
    assert!(object["fields"].get("size").is_none(), "{narrow}");
    assert!(object.get("held").is_none(), "{narrow}");
    assert!(object.get("fields_backing").is_none(), "{narrow}");

    let with = asked(
        &s,
        json!({"subject": "place:alpha", "keys": ["color"], "held": true, "backing": true}),
    )
    .await;
    let object = &with["objects"][0];
    assert_eq!(object["held"]["count"], 1, "{with}");
    let backed: Vec<&str> = object["fields_backing"]
        .as_object()
        .unwrap_or_else(|| panic!("backing was asked for: {with}"))
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(backed, ["color"], "{with}");
    assert!(object["fields"].get("size").is_none(), "{with}");
}

/// **The history of a key names a thing by the handle it wears now**, as the thing that holds the
/// value does, for the write that stands and for the one it replaced.
#[tokio::test]
async fn the_history_of_a_key_names_a_thing_as_the_value_does() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    for handle in ["place:alpha", "place:beta"] {
        made(&s, handle, "bot:otto", json!({})).await;
    }
    s.add("person:bart", "Bart").await;
    for place in ["place:alpha", "place:beta"] {
        s.call(
            "capture",
            json!({"subject": "person:bart", "content": "Bart goes there",
                   "provenance": "testimony", "sets": {"admits": place}}),
        )
        .await;
    }
    s.call(
        "rename_entity",
        json!({"handle": "place:alpha", "to": "place:gamma"}),
    )
    .await;

    let read = asked(&s, json!({"subject": "person:bart", "history": "admits"})).await;
    let held = &read["objects"][0];
    let writes = held["history"]["writes"].as_array();
    let writes: Vec<&Value> = (writes.expect("the writes").iter())
        .map(|write| &write["value"])
        .collect();
    assert_eq!(writes, ["place:gamma", "place:beta"], "{read}");
    assert_eq!(held["fields"]["admits"], "place:beta", "{read}");
}
