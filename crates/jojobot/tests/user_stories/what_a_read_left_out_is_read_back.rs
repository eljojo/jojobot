//! "It says it left some out. How do I get them?"
//!
//! A walk, a list and a comparison each say what they could not give. Each
//! story makes the call the answer names and reads back what was left out.

use serde_json::{Value, json};

use super::dsl::{Session, Story};

async fn read(who: &Session, args: Value) -> Value {
    who.call("recall", args).await.json()
}

fn handles(objects: &Value) -> Vec<String> {
    let mut found: Vec<String> = objects
        .as_array()
        .map(|all| {
            all.iter()
                .map(|one| one["id"].as_str().expect("a handle").to_string())
                .collect()
        })
        .unwrap_or_default();
    found.sort();
    found
}

/// **A walk too wide to fit says how many it left out, and narrowing it with
/// `keeping` reaches one of those.** The ones shown and the number left out
/// add up to every neighbour.
#[tokio::test]
async fn a_walk_narrowed_with_keeping_reaches_what_it_left_out() {
    let story = Story::begin("bot:otto").await;
    let s = story.session().await.asking_whole();
    s.add("place:leftorium", "Leftorium").await;
    let names = [
        "alpha", "gamma", "epsilon", "lambda", "omicron", "theta", "sigma", "omega",
    ];
    let mut all = Vec::new();
    for name in names {
        let handle = format!("thing:{name}");
        s.add(&handle, name).await;
        s.call(
            "capture",
            json!({"subject": handle, "content": "is kept at the shop",
                   "shape": "about", "object": "place:leftorium",
                   "sets": {"note": "left handed ".repeat(350)}}),
        )
        .await;
        all.push(handle);
    }
    all.sort();
    let walk = |keeping: Option<&str>| {
        let mut follow = json!({"shape": "about", "direction": "in"});
        if let Some(keeping) = keeping {
            follow["keeping"] = keeping.into();
        }
        json!({"subject": "place:leftorium", "follow": follow})
    };

    let cut = read(&s, walk(None)).await;
    let shown = handles(&cut["objects"][0]["connected"]);
    let left_out: usize = cut["objects"][0]["connected_left_out"]
        .as_str()
        .and_then(|said| said.split_whitespace().next())
        .and_then(|count| count.parse().ok())
        .unwrap_or_else(|| panic!("the walk counts what it left out: {cut}"));
    assert_eq!(shown.len() + left_out, all.len(), "{cut}");
    let hidden = all
        .iter()
        .find(|handle| !shown.contains(handle))
        .expect("one was left out");

    s.call(
        "capture",
        json!({"subject": hidden, "content": "is teal", "sets": {"colour": "teal"}}),
    )
    .await;
    let narrowed = read(&s, walk(Some("colour = teal"))).await;
    assert_eq!(
        handles(&narrowed["objects"][0]["connected"]),
        std::slice::from_ref(hidden),
        "{narrowed}"
    );
    assert!(
        narrowed["objects"][0].get("connected_left_out").is_none(),
        "{narrowed}"
    );
}

/// **A list too long for a browse says so, and reading that list alone by
/// `offset` returns every entry once, in order.**
#[tokio::test]
async fn a_cut_list_read_alone_by_offset_returns_every_entry_once() {
    let story = Story::begin("bot:otto").await;
    let s = story.session().await.asking_whole();
    s.add("list:errands", "Errands").await;
    s.add("list:gamma", "Gamma").await;
    s.call(
        "capture",
        json!({"subject": "list:gamma", "content": "buy glue", "provenance": "testimony"}),
    )
    .await;
    let written: Vec<String> = (0..400).map(|n| format!("errand number {n}")).collect();
    for batch in written.chunks(50) {
        s.call(
            "capture",
            json!({"subject": "list:errands", "entries": batch, "provenance": "testimony"}),
        )
        .await;
    }

    let browse = read(&s, json!({"kind": "list"})).await;
    assert!(
        browse["objects"][0]["entries_not_shown"]["count"]
            .as_u64()
            .is_some_and(|count| count > 0),
        "{browse}"
    );

    let mut served = Vec::new();
    let mut offset = 0;
    for _ in 0..20 {
        let part = read(&s, json!({"subject": "list:errands", "offset": offset})).await;
        served.extend(
            part["objects"][0]["entries"]
                .as_array()
                .unwrap_or_else(|| panic!("entries: {part}"))
                .iter()
                .map(|entry| entry["text"].as_str().expect("text").to_string()),
        );
        match part["not_shown"]["offset"].as_u64() {
            Some(next) => offset = next,
            None => break,
        }
    }
    assert_eq!(served, written);
}

/// **A comparison that leaves a kind out counts it, and the declaration it
/// asks for brings it back.**
#[tokio::test]
async fn declaring_a_type_brings_back_what_a_comparison_left_out() {
    let story = Story::begin("bot:otto").await;
    let s = story.session().await.asking_whole();
    s.add("thing:alpha", "Alpha").await;
    s.call(
        "add_entity",
        json!({"kind": "rhythm", "handle": "delta", "name": "Delta",
               "source": "user-named", "parent": "thing:alpha"}),
    )
    .await;
    for handle in ["rhythm:delta", "thing:alpha"] {
        s.call(
            "capture",
            json!({"subject": handle, "content": "every week",
                   "sets": {"cadence_days": "7", "counts_from": "2026-01-01"}}),
        )
        .await;
    }
    let ask = json!({"where": "cadence_days > 1"});

    let first = read(&s, ask.clone()).await;
    assert_eq!(handles(&first["objects"]), ["rhythm:delta"], "{first}");
    let left = &first["left_out_unlicensed"];
    assert_eq!(left[0]["kind"], "thing", "{first}");
    assert_eq!(left[0]["count"], 1, "{first}");
    assert!(
        left[0]["because"].to_string().contains("declare_type"),
        "{first}"
    );

    s.call(
        "declare_type",
        json!({"name": "swept", "fields": [{"key": "cadence_days", "holds": "number"}]}),
    )
    .await;

    let second = read(&s, ask).await;
    assert_eq!(
        handles(&second["objects"]),
        ["rhythm:delta", "thing:alpha"],
        "{second}"
    );
    assert!(second.get("left_out_unlicensed").is_none(), "{second}");
}
