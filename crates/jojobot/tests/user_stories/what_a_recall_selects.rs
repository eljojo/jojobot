//! "I asked about one thing and its places. Why did that one come back, and
//! that one not?"
//!
//! A recall selects where it starts, and then walks. The selection describes the
//! start; the walk's own filters describe what it reaches. These cases hold the
//! two apart, and hold the filters, scopes and links of one call together.
//!
//! **Every thing that stays out sits beside one that comes back.**

use serde_json::{Value, json};

use super::dsl::{Session, Story};

async fn asked(s: &Session, mut args: Value) -> Value {
    args["reship"] = json!(true);
    s.call("recall", args).await.json()
}

async fn claim(s: &Session, subject: &str, extra: Value) {
    let mut args = json!({"subject": subject, "content": "noted", "provenance": "testimony"});
    for (key, value) in extra.as_object().expect("an object of arguments") {
        args[key] = value.clone();
    }
    s.call("capture", args).await;
}

fn ids(list: &Value) -> Vec<&str> {
    let mut found: Vec<&str> = list
        .as_array()
        .unwrap_or_else(|| panic!("a list of objects: {list}"))
        .iter()
        .filter_map(|object| object["id"].as_str())
        .collect();
    found.sort_unstable();
    found
}

async fn places(s: &Session, names: &[&str]) {
    for name in names {
        s.add(&format!("place:{name}"), name).await;
    }
}

#[tokio::test]
async fn a_record_filter_on_the_start_decides_which_of_its_links_are_walked() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("person:milhouse", "Milhouse").await;
    places(&s, &["alpha", "beta"]).await;
    for (place, visit) in [("place:alpha", "work"), ("place:beta", "home")] {
        claim(
            &s,
            "person:milhouse",
            json!({"shape": "location", "object": place, "fields": {"visit": visit}}),
        )
        .await;
    }

    let every = asked(
        &s,
        json!({"subject": "person:milhouse", "follow": {"direction": "out"}}),
    )
    .await;
    assert_eq!(
        ids(&every["objects"][0]["connected"]),
        ["place:alpha", "place:beta"],
        "{every}"
    );

    let narrowed = asked(
        &s,
        json!({"subject": "person:milhouse", "follow": {"direction": "out"},
               "fields": [{"key": "visit", "value": "home", "scope": "record"}]}),
    )
    .await;
    assert_eq!(
        ids(&narrowed["objects"][0]["connected"]),
        ["place:beta"],
        "{narrowed}"
    );
}

#[tokio::test]
async fn the_selection_describes_the_start_and_the_walks_filter_what_it_reaches() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("person:milhouse", "Milhouse").await;
    places(&s, &["alpha", "beta"]).await;
    for place in ["place:alpha", "place:beta"] {
        claim(
            &s,
            "person:milhouse",
            json!({"shape": "location", "object": place}),
        )
        .await;
    }
    claim(&s, "place:alpha", json!({"fields": {"visit": "home"}})).await;
    claim(&s, "place:alpha", json!({"fields": {"visit": "work"}})).await;
    claim(&s, "place:beta", json!({"fields": {"visit": "work"}})).await;

    // The start is a person. The places are no people and are reached all the
    // same.
    let every = asked(
        &s,
        json!({"kind": "person", "follow": {"direction": "out"}}),
    )
    .await;
    assert_eq!(ids(&every["objects"]), ["person:milhouse"], "{every}");
    assert_eq!(
        ids(&every["objects"][0]["connected"]),
        ["place:alpha", "place:beta"],
        "{every}"
    );
    assert!(every["objects"][0].get("unwalked").is_none(), "{every}");

    // The walk's own filter keeps one place, with the record that answered and
    // no other, and the start says a link was not followed.
    let kept = asked(
        &s,
        json!({"kind": "person", "facts": true,
               "follow": {"direction": "out",
                          "keeping": [{"key": "visit", "value": "home", "scope": "record"}]}}),
    )
    .await;
    let start = &kept["objects"][0];
    assert_eq!(ids(&start["connected"]), ["place:alpha"], "{kept}");
    let records = start["connected"][0]["facts"]
        .as_array()
        .unwrap_or_else(|| panic!("the reached place brings records: {kept}"));
    assert_eq!(records.len(), 1, "{kept}");
    assert_eq!(records[0]["fields"]["visit"], "home", "{kept}");
    assert!(start.get("unwalked").is_some(), "{kept}");
}

#[tokio::test]
async fn a_cycle_stops_and_two_starts_each_report_the_neighbour_they_share() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    places(&s, &["alpha", "beta", "gamma"]).await;
    for (from, to) in [
        ("place:alpha", "place:gamma"),
        ("place:beta", "place:gamma"),
        ("place:gamma", "place:alpha"),
    ] {
        claim(&s, from, json!({"shape": "connection", "object": to})).await;
    }

    let walked = asked(
        &s,
        json!({"subject": "place:alpha", "follow": {"direction": "out", "depth": 5}}),
    )
    .await;
    let gamma = &walked["objects"][0]["connected"][0];
    assert_eq!(gamma["id"], "place:gamma", "{walked}");
    assert!(ids(&gamma["connected"]).is_empty(), "{walked}");
    assert!(gamma.get("unwalked").is_some(), "{walked}");

    let both = asked(&s, json!({"kind": "place", "follow": {"direction": "out"}})).await;
    let shared: Vec<&str> = both["objects"]
        .as_array()
        .unwrap_or_else(|| panic!("the places: {both}"))
        .iter()
        .filter(|start| ids(&start["connected"]) == ["place:gamma"])
        .filter_map(|start| start["id"].as_str())
        .collect();
    assert_eq!(shared, ["place:alpha", "place:beta"], "{both}");

    for depth in [0, 6] {
        s.refused(
            "recall",
            json!({"subject": "place:alpha", "follow": {"depth": depth}}),
        )
        .await;
    }
}

#[tokio::test]
async fn a_named_shape_walks_that_shape_and_no_weaker_link() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("person:milhouse", "Milhouse").await;
    places(&s, &["alpha", "beta", "gamma", "omega", "epsilon"]).await;
    claim(
        &s,
        "person:milhouse",
        json!({"shape": "location", "object": "place:alpha"}),
    )
    .await;
    claim(
        &s,
        "person:milhouse",
        json!({"shape": "connection", "object": "place:beta"}),
    )
    .await;
    claim(
        &s,
        "person:milhouse",
        json!({"content": "passed @place:gamma"}),
    )
    .await;
    claim(&s, "person:milhouse", json!({"refs": ["place:omega"]})).await;
    claim(
        &s,
        "person:milhouse",
        json!({"sets": {"keeps_at": "place:epsilon"}}),
    )
    .await;

    let every = asked(
        &s,
        json!({"subject": "person:milhouse", "follow": {"direction": "out"}}),
    )
    .await;
    let reached = &every["objects"][0]["connected"];
    assert_eq!(
        ids(reached),
        [
            "place:alpha",
            "place:beta",
            "place:epsilon",
            "place:gamma",
            "place:omega"
        ],
        "{every}"
    );
    for (place, label) in [
        ("place:gamma", "mention"),
        ("place:omega", "ref"),
        ("place:epsilon", "field"),
    ] {
        let found = reached
            .as_array()
            .and_then(|all| all.iter().find(|object| object["id"] == place))
            .unwrap_or_else(|| panic!("{place} is reached: {every}"));
        assert_eq!(found["via"][label], true, "{every}");
    }

    let shaped = asked(
        &s,
        json!({"subject": "person:milhouse",
               "follow": {"direction": "out", "shape": "location"}}),
    )
    .await;
    assert_eq!(
        ids(&shaped["objects"][0]["connected"]),
        ["place:alpha"],
        "{shaped}"
    );
}

#[tokio::test]
async fn kind_parent_and_keys_hold_together_and_so_does_what_was_left_out() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    places(&s, &["alpha", "beta"]).await;
    // Each thing differs from the one kept by exactly one term.
    for (handle, parent, color, size) in [
        ("thing:gamma", "place:alpha", "red", "big"),
        ("thing:delta", "place:beta", "red", "big"),
        ("thing:epsilon", "place:alpha", "blue", "big"),
        ("thing:omega", "place:alpha", "red", "small"),
        ("thing:sigma", "place:alpha", "red", "big"),
        ("thing:kappa", "place:beta", "red", "big"),
        ("work:lambda", "place:alpha", "red", "big"),
    ] {
        let (kind, slug) = handle.split_once(':').expect("a handle");
        s.call(
            "add_entity",
            json!({"kind": kind, "handle": slug, "name": slug, "parent": parent,
                   "source": "user-named", "sets": {"color": color, "size": size}}),
        )
        .await;
    }
    for handle in ["thing:sigma", "thing:kappa", "work:lambda"] {
        s.call(
            "archive_entity",
            json!({"handle": handle, "reason": "gone"}),
        )
        .await;
    }

    let found = asked(
        &s,
        json!({"kind": "thing", "parent": "place:alpha",
               "fields": [{"key": "color", "value": "red"}],
               "where": "size = big"}),
    )
    .await;
    assert_eq!(ids(&found["objects"]), ["thing:gamma"], "{found}");
    // Of the three archived, one is of this kind under this parent.
    assert_eq!(found["archived_excluded"], 1, "{found}");
}

#[tokio::test]
async fn a_day_and_a_record_filter_must_hold_on_the_same_claim() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("person:milhouse", "Milhouse").await;
    s.add("person:bart", "Bart").await;
    // Milhouse has the day on one claim and the key on another.
    for (subject, day, mood) in [
        ("person:milhouse", "2026-08-18", "calm"),
        ("person:milhouse", "2026-03-01", "glad"),
        ("person:bart", "2026-08-18", "glad"),
    ] {
        claim(
            &s,
            subject,
            json!({"recorded_at": day, "fields": {"mood": mood}}),
        )
        .await;
    }

    let found = asked(
        &s,
        json!({"kind": "person", "facts": true,
               "near": {"day": "2026-08-18", "within_days": 7},
               "fields": [{"key": "mood", "value": "glad", "scope": "record"}]}),
    )
    .await;
    assert_eq!(ids(&found["objects"]), ["person:bart"], "{found}");
}
