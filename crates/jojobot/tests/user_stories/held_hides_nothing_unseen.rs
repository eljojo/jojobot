//! "It says I have this already. Did I ever see it?"
//!
//! A read may leave out what the session was served before, and only that. Each case asks one
//! thing two ways in a row, every way after every other, and looks for each value of the second
//! answer, asked whole, in the two answers the session was handed.

use std::collections::BTreeSet;

use serde_json::{Value, json};

use super::dsl::{Session, Story};

/// How a search frames what it found, which is nothing of the thing.
const FRAME: &str = "/hit";

/// The words of a claim. A search shows them as one passage, cut from the claim and its note, and
/// every other read as two keys, so each paragraph counts by itself.
const WORDS: [&str; 2] = ["/content", "/details"];

/// Each value of an answer, with the thing or the claim that says it and the keys that lead to
/// it there.
fn values(answer: &Value, of: &str, at: &str, out: &mut BTreeSet<String>) {
    match answer {
        Value::Object(fields) => {
            let named = ["address", "id"].map(|key| fields.get(key).and_then(Value::as_str));
            let (of, at) = match named.into_iter().flatten().next() {
                Some(named) => (named, ""),
                None => (of, at),
            };
            for (key, value) in fields {
                values(value, of, &format!("{at}/{key}"), out);
            }
        }
        Value::Array(items) => items.iter().for_each(|item| values(item, of, at, out)),
        _ if of.is_empty() || at == FRAME => {}
        Value::String(words) if WORDS.contains(&at) => {
            out.extend(words.split("\n\n").map(|said| format!("{of} says {said}")));
        }
        value => drop(out.insert(format!("{of}{at} = {value}"))),
    }
}

/// Asks each of `reads` after each of them, as a session that was shown nothing before.
async fn hides_nothing_unseen(s: &Session, reads: &[(&str, Value)]) {
    let (mut whole, mut shortened) = (Vec::new(), 0);
    for (verb, args) in reads {
        let mut args = args.clone();
        args["reship"] = json!(true);
        let mut all = BTreeSet::new();
        values(&s.call(verb, args).await.json(), "", "", &mut all);
        assert!(!all.is_empty(), "{verb} says nothing");
        whole.push(all);
    }
    for (first, before) in reads {
        for ((second, after), all) in reads.iter().zip(&whole) {
            s.call("start_here", json!({"compacted": true})).await;
            let mut seen = BTreeSet::new();
            for (verb, args) in [(first, before), (second, after)] {
                let answer = s.call(verb, args.clone()).await.json();
                shortened += usize::from(answer.get("held_collapsed").is_some());
                values(&answer, "", "", &mut seen);
            }
            let unseen: Vec<_> = all.difference(&seen).collect();
            assert!(
                unseen.is_empty(),
                "after {first} {before}, {second} {after} hid {unseen:#?}"
            );
        }
    }
    assert!(
        shortened >= reads.len(),
        "nothing was left out, so nothing was asked"
    );
}

#[tokio::test]
async fn no_read_of_a_thing_hides_a_value_the_session_was_not_served() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("project:atlas", "Atlas").await;
    s.add("person:homer", "Homer").await;
    s.add_under("project:atlas", "thing:kettle", "The Kettle")
        .await;
    s.call(
        "update_entity",
        json!({"handle": "thing:kettle", "aliases": ["The Boiler"]}),
    )
    .await;
    let mut claim = String::new();
    for colour in ["red", "green"] {
        claim = s
            .call(
                "capture",
                json!({"subject": "thing:kettle", "content": format!("painted {colour}"),
                       "details": format!("the {colour} tin"), "provenance": "testimony",
                       "shape": "connection", "object": "person:homer",
                       "sets": {"colour": colour}}),
            )
            .await
            .field("address");
    }
    let archived = s.fact("thing:kettle", "leaks at the spout").await;
    s.call(
        "update_fact",
        json!({"address": archived, "status": "archived", "details": "it was mended"}),
    )
    .await;
    s.correct(&claim, "painted green twice").await;
    story
        .as_bot("bot:defrag")
        .await
        .call(
            "update_entity",
            json!({"handle": "thing:kettle", "reviewed": true}),
        )
        .await;

    let of = |more: Value| {
        let mut args = json!({"subject": "thing:kettle"});
        let more = more.as_object().expect("arguments").clone();
        args.as_object_mut().expect("arguments").extend(more);
        ("recall", args)
    };
    // Two passages of one claim, each too far from the other to be served with it.
    let far = "and then the shelf was swept, ".repeat(40);
    s.fact(
        "thing:kettle",
        &format!("the marmalade boiled over, {far}and the cinnamon burned"),
    )
    .await;
    let reads = [
        of(json!({})),
        of(json!({"facts": true})),
        of(json!({"facts": true, "details": true})),
        of(json!({"facts": true, "status": "active"})),
        of(json!({"facts": true, "review_marks": true})),
        of(json!({"backing": true})),
        of(json!({"counted": true})),
        of(json!({"keys": ["colour"]})),
        of(json!({"history": "colour"})),
        of(json!({"follow": {"direction": "out"}, "facts": true})),
        ("recall", json!({"history_record": claim})),
        ("recall", json!({"history_record": "thing:kettle"})),
        ("recall", json!({"records": [claim]})),
        ("recall", json!({"kind": "thing"})),
        ("list_entities", json!({"kind": "thing"})),
        ("search", json!({"query": "kettle"})),
        (
            "search",
            json!({"query": "painted", "details": true, "include_links": true}),
        ),
        ("search", json!({"query": "marmalade"})),
        ("search", json!({"query": "cinnamon"})),
    ];
    hides_nothing_unseen(&s, &reads).await;
}

/// Key by key, because two that are new together would hide each other.
#[tokio::test]
async fn no_read_of_one_key_of_a_claim_hides_it_from_a_session_that_was_not_served_it() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("person:homer", "Homer").await;
    s.add("thing:kettle", "The Kettle").await;
    let claim = s
        .call(
            "capture",
            json!({"subject": "thing:kettle", "content": "painted green", "details": "the tin",
                   "provenance": "testimony", "shape": "connection", "object": "person:homer",
                   "sets": {"colour": "green"}}),
        )
        .await
        .field("address");
    s.correct(&claim, "painted green twice").await;

    let keys = "standing status recorded_at revision_count edge sets details";
    let one_key = |key| {
        let shown =
            json!({"subject": "thing:kettle", "record_keys": ["content", "provenance", key]});
        ("recall", shown)
    };
    let reads: Vec<_> = keys.split(' ').map(one_key).collect();
    hides_nothing_unseen(&s, &reads).await;
}

#[tokio::test]
async fn no_read_of_a_bot_a_list_or_a_piece_of_work_hides_a_value_the_session_was_not_served() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.call(
        "set_charter",
        json!({"bot": "bot:otto", "prose": "Tends the kiln."}),
    )
    .await;
    s.fact("bot:otto", "is slow in the morning").await;
    s.add("list:packing", "Packing").await;
    for entry in ["the tent", "the lamp"] {
        s.fact("list:packing", entry).await;
    }
    s.call(
        "capture",
        json!({"subject": "list:packing", "content": "packed",
               "tick": {"entry": "list:packing#f1", "act": "done"}}),
    )
    .await;
    s.add("work:sigma", "Sigma").await;
    s.add("work:omega", "Omega").await;
    s.call(
        "capture",
        json!({"subject": "work:sigma", "content": "it waits", "provenance": "testimony",
               "sets": {"depends_on": "work:omega"}}),
    )
    .await;

    for (subject, more) in [
        (
            "bot:otto",
            vec![json!({"charter": true}), json!({"prose": true})],
        ),
        ("list:packing", vec![json!({"ticks": true})]),
        (
            "work:sigma",
            vec![json!({"view": "ready"}), json!({"view": "plan"})],
        ),
    ] {
        let ways = [json!({}), json!({"facts": true})].into_iter().chain(more);
        let reads: Vec<_> = ways
            .map(|mut args| {
                args["subject"] = json!(subject);
                ("recall", args)
            })
            .collect();
        hides_nothing_unseen(&s, &reads).await;
    }
}
