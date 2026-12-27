//! "Fix what the handcart is called, and keep what else you know about it."
//!
//! An edit of a thing changes the labels the call names and no other. What it
//! takes reads back after a restart. A call it turns down changes nothing.

use serde_json::{Value, json};

use super::dsl::{Session, Story};

const CART: &str = "thing:handcart";

/// **The thing as a read serves it**: its labels and keys, and its claims.
async fn thing(s: &Session, handle: &str) -> Value {
    s.call(
        "recall",
        json!({"subject": handle, "facts": true, "details": true, "reship": true}),
    )
    .await
    .json()["objects"][0]
        .clone()
}

/// **Every write of the thing and of its claims.** A call that writes nothing
/// leaves both as they were.
async fn written(s: &Session, handle: &str) -> (Value, Value) {
    let writes = s
        .call("recall", json!({"history_record": handle, "reship": true}))
        .await
        .json();
    let versions = writes["objects"][0]["entity_history"]["versions"].clone();
    assert!(versions.is_array(), "{writes}");
    (versions, thing(s, handle).await)
}

/// The keys an edit's receipt names as changed on `handle`.
fn changed(receipt: &Value, handle: &str) -> Vec<String> {
    let mut what: Vec<String> = receipt["changed"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|change| change["on"] == handle)
        .flat_map(|change| change["what"].as_array().into_iter().flatten())
        .filter_map(|key| key.as_str().map(str::to_string))
        .collect();
    what.sort();
    what
}

#[tokio::test]
async fn an_edit_trims_what_it_takes_leaves_the_rest_and_lasts_a_restart() {
    let (story, s) = Story::begin_with_session("bot:gamma").await;
    s.add(CART, "The Handcart").await;

    let edited = s
        .call(
            "update_entity",
            json!({
                "handle": CART, "name": "  The Red Handcart  ",
                "aliases": ["  barrow ", "trolley"],
                "source": "  delivery-note ", "crm": "  card-12 ",
            }),
        )
        .await
        .json();
    assert_eq!(edited["id"], CART, "{edited}");
    assert_eq!(
        changed(&edited, CART),
        ["aliases", "crm", "name", "source"],
        "{edited}"
    );
    let held = thing(&s, CART).await;
    assert_eq!(held["name"], "The Red Handcart", "{held}");
    assert_eq!(
        held["alternateName"],
        json!(["barrow", "trolley"]),
        "{held}"
    );
    assert_eq!(held["source"], "delivery-note", "{held}");
    assert_eq!(held["crm"], "card-12", "{held}");

    // An edit of one label leaves the others.
    let narrow = s
        .call(
            "update_entity",
            json!({"handle": CART, "source": "shed-list"}),
        )
        .await
        .json();
    assert_eq!(changed(&narrow, CART), ["source"], "{narrow}");
    let held = thing(&s, CART).await;
    assert_eq!(held["name"], "The Red Handcart", "{held}");
    assert_eq!(
        held["alternateName"],
        json!(["barrow", "trolley"]),
        "{held}"
    );
    assert_eq!(held["crm"], "card-12", "{held}");
    assert_eq!(held["source"], "shed-list", "{held}");

    s.wrap("relabelled the handcart").await;
    let restarted = story.restarted().await;
    let again = restarted.session().await;
    let after = thing(&again, CART).await;
    for label in ["name", "alternateName", "source", "crm"] {
        assert_eq!(after[label], held[label], "{label}: {after}");
    }
    again.find("trolley").await.says(CART);

    // An empty list takes every alias off, and the old alias finds nothing.
    let cleared = again
        .call("update_entity", json!({"handle": CART, "aliases": []}))
        .await
        .json();
    assert_eq!(changed(&cleared, CART), ["aliases"], "{cleared}");
    let held = thing(&again, CART).await;
    assert_eq!(
        held["alternateName"].as_array().map_or(0, Vec::len),
        0,
        "{held}"
    );
    assert_eq!(held["name"], "The Red Handcart", "{held}");
    again.find("trolley").await.never_says(CART);
}

/// **A label a thing cannot wear is refused, and the whole call with it.** Each
/// row names the label at fault. The name sent beside the last one is fine on
/// its own, and neither it nor the setting lands.
#[tokio::test]
async fn a_label_a_thing_cannot_wear_refuses_the_whole_call() {
    let (_story, s) = Story::begin_with_session("bot:gamma").await;
    s.add(CART, "The Handcart").await;
    let before = written(&s, CART).await;

    let long = "a".repeat(201);
    let rows = [
        ("name", json!({"name": "   "})),
        ("name", json!({"name": long})),
        ("name", json!({"name": "two\nlines"})),
        ("name", json!({"name": "a `quoted` cart"})),
        ("alias", json!({"aliases": ["barrow, the second"]})),
        ("alias", json!({"aliases": ["barrow", " "]})),
        ("source", json!({"source": ""})),
        ("source", json!({"source": "two\nlines"})),
        ("crm", json!({"crm": "card 12"})),
        ("crm", json!({"crm": "card-12,card-13"})),
        ("crm", json!({"crm": " "})),
        (
            "crm",
            json!({"name": "The Blue Handcart", "crm": "card 12", "sets": {"colour": "blue"}}),
        ),
    ];
    for (label, mut args) in rows {
        args["handle"] = json!(CART);
        let refusal = s.refused("update_entity", args.clone()).await;
        refusal.holds_at("/fix_by", "change").says(label);
        assert_eq!(refusal.json()["wrote"], false, "{args}: {}", refusal.raw());
        assert_eq!(written(&s, CART).await, before, "{args}");
    }

    // The limit itself is a name a thing can wear.
    let longest = "a".repeat(200);
    s.call("update_entity", json!({"handle": CART, "name": longest}))
        .await;
    assert_eq!(thing(&s, CART).await["name"], longest.as_str());
}

/// **An edit reaches the thing that wears the handle now.** A handle nothing
/// wears, and the one a renamed thing left behind, are refused with the handle
/// to use, and no thing is made.
#[tokio::test]
async fn an_edit_of_a_handle_nothing_wears_names_the_one_to_use() {
    let (_story, s) = Story::begin_with_session("bot:gamma").await;
    s.add(CART, "The Handcart").await;
    let before = written(&s, CART).await;

    let refusal = s
        .refused(
            "update_entity",
            json!({"handle": "thing:handcart-lost", "name": "The Blue Handcart", "sets": {"colour": "blue"}}),
        )
        .await;
    refusal.says(CART);
    assert_eq!(refusal.json()["wrote"], false, "{}", refusal.raw());
    assert_eq!(written(&s, CART).await, before);
    s.refused("recall", json!({"subject": "thing:handcart-lost"}))
        .await;

    s.call(
        "rename_entity",
        json!({"handle": CART, "to": "thing:handcart-2"}),
    )
    .await;
    let renamed = written(&s, "thing:handcart-2").await;
    let stale = s
        .refused(
            "update_entity",
            json!({"handle": CART, "name": "The Blue Handcart"}),
        )
        .await;
    stale.says("thing:handcart-2");
    assert_eq!(written(&s, "thing:handcart-2").await, renamed);

    // A bare handle is read as a person, and the receipt says it was.
    s.add("person:homer", "Homer").await;
    let bare = s
        .call(
            "update_entity",
            json!({"handle": "homer", "source": "kitchen-note"}),
        )
        .await
        .json();
    assert_eq!(bare["id"], "person:homer", "{bare}");
    assert_eq!(bare["derived"]["handle"], "person:homer", "{bare}");
}

#[tokio::test]
async fn an_edit_of_an_archived_thing_lands_and_leaves_it_archived() {
    let (story, s) = Story::begin_with_session("bot:gamma").await;
    s.add(CART, "The Handcart").await;
    s.call(
        "archive_entity",
        json!({"handle": CART, "reason": "sold in the spring"}),
    )
    .await;

    s.call(
        "update_entity",
        json!({"handle": CART, "name": "The Sold Handcart", "sets": {"colour": "red"}}),
    )
    .await;

    s.wrap("edited it").await;
    let restarted = story.restarted().await;
    let after = restarted.session().await;
    let held = thing(&after, CART).await;
    assert_eq!(held["name"], "The Sold Handcart", "{held}");
    assert_eq!(held["fields"]["colour"], "red", "{held}");
    assert_eq!(held["archived"]["reason"], "sold in the spring", "{held}");
}

/// **A setting with a blank value takes the key off the thing**, and a counter
/// key adds each value to what the thing holds.
#[tokio::test]
async fn an_edit_takes_a_key_off_with_a_blank_and_adds_to_a_counter() {
    let (story, s) = Story::begin_with_session("bot:gamma").await;
    s.add("person:homer", "Homer").await;
    s.call(
        "declare_type",
        json!({"name": "snacking", "fields": [{"key": "donuts", "folds": "sum"}]}),
    )
    .await;
    for sets in [
        json!({"mood": "hungry", "donuts": "2"}),
        json!({"donuts": "3"}),
        json!({"mood": ""}),
    ] {
        s.call(
            "update_entity",
            json!({"handle": "person:homer", "sets": sets}),
        )
        .await;
    }

    s.wrap("edited it").await;
    let restarted = story.restarted().await;
    let after = restarted.session().await;
    let held = thing(&after, "person:homer").await;
    assert_eq!(held["fields"]["donuts"], "5", "{held}");
    assert!(held["fields"].get("mood").is_none(), "{held}");
    assert_eq!(held["name"], "Homer", "{held}");
}

/// **A reason given to tell two names apart is kept beside the one the thing
/// already holds**, and a reason sent with no token is no override.
#[tokio::test]
async fn an_edit_keeps_each_override_reason_and_no_reason_sent_alone() {
    let (story, s) = Story::begin_with_session("bot:gamma").await;
    s.add("org:moes-tavern", "Moe's Tavern").await;
    s.add("org:moes-taproom", "Moe's Taproom").await;
    s.add("place:gorge-spot", "The back room").await;

    s.call(
        "update_entity",
        json!({
            "handle": "place:gorge-spot", "name": "The side room",
            "override_reason": "nothing to tell apart",
        }),
    )
    .await;
    let held = thing(&s, "place:gorge-spot").await;
    assert!(held["fields"].get("told_apart_by").is_none(), "{held}");

    for (name, reason) in [
        ("Moe's Tavern", "the room, not the bar"),
        ("Moe's Taproom", "it moved next door"),
    ] {
        let mut call = json!({"handle": "place:gorge-spot", "name": name});
        let refusal = s.refused("update_entity", call.clone()).await;
        assert_eq!(refusal.json()["wrote"], false, "{}", refusal.raw());
        call["override_token"] = json!(refusal.advised("override_token"));
        call["override_reason"] = json!(reason);
        s.call("update_entity", call).await;
    }

    s.wrap("edited it").await;
    let restarted = story.restarted().await;
    let after = restarted.session().await;
    let held = thing(&after, "place:gorge-spot").await;
    assert_eq!(held["name"], "Moe's Taproom", "{held}");
    let kept = held["fields"]["told_apart_by"].as_str().unwrap_or_default();
    assert!(kept.contains("the room, not the bar"), "{held}");
    assert!(kept.contains("it moved next door"), "{held}");
}

/// **A list of handles that cannot be marked whole marks nothing**, and a
/// handle written twice is one thing.
#[tokio::test]
async fn a_list_of_marks_is_judged_whole_before_the_first_mark() {
    let (story, dev) = Story::begin_with_session("bot:otto").await;
    dev.add("person:homer", "Homer").await;
    dev.add("person:bart", "Bart").await;
    let defrag = story.as_bot("bot:defrag").await;
    let homer = written(&defrag, "person:homer").await;

    let too_many = (0..51)
        .map(|n| format!("thing:{n}"))
        .collect::<Vec<_>>()
        .join(",");
    for (needle, args) in [
        (
            "empty",
            json!({"handle": "person:homer,,person:bart", "reviewed": true}),
        ),
        ("50", json!({"handle": too_many, "reviewed": true})),
        (
            "reviewed",
            json!({"handle": "person:homer,person:bart", "reviewed": false}),
        ),
        (
            "reviewed",
            json!({"handle": "person:homer", "reviewed": false}),
        ),
    ] {
        let refusal = defrag.refused("update_entity", args.clone()).await;
        refusal.says(needle);
        assert_eq!(refusal.json()["wrote"], false, "{args}: {}", refusal.raw());
        assert_eq!(written(&defrag, "person:homer").await, homer, "{args}");
    }

    let marked = defrag
        .call(
            "update_entity",
            json!({"handle": "person:homer,person:homer,person:bart", "reviewed": true}),
        )
        .await
        .json();
    assert_eq!(marked["reviewed"]["count"], 2, "{marked}");
    assert_eq!(
        marked["reviewed"]["handles"],
        json!(["person:homer", "person:bart"]),
        "{marked}"
    );
}
