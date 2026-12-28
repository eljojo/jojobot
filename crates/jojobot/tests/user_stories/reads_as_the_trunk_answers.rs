//! "I ask the same question after the upgrade. Do I get the same answer?"
//!
//! Each case holds one read as the server answers it. A case that fails on
//! another build names one answer that the build changed.

use serde_json::{Value, json};

use super::dsl::{Session, Story};

async fn asked(s: &Session, mut args: Value) -> Value {
    args["reship"] = json!(true);
    s.call("recall", args).await.json()
}

async fn set(s: &Session, subject: &str, sets: Value) -> String {
    s.call(
        "capture",
        json!({"subject": subject, "content": "noted", "provenance": "testimony",
               "sets": sets}),
    )
    .await
    .field("address")
}

#[tokio::test]
async fn a_working_on_of_a_wrapped_run_leaves_no_facts_key() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("work:alpha", "Alpha").await;
    s.call(
        "journal",
        json!({"entry": "on it", "working_on": "work:alpha"}),
    )
    .await;
    s.call("wrap_session", json!({"story": "done for now"}))
        .await;
    let reader = story.as_bot("bot:assistant").await;

    let read = asked(&reader, json!({"subject": "bot:otto"})).await;

    let object = read["objects"][0].as_object().expect("an object");
    assert!(object.get("facts").is_none(), "{read}");
    assert!(read["working_on_note"].is_string(), "{read}");
}

async fn linked(s: &Session, from: &str, to: &str) {
    s.call(
        "capture",
        json!({"subject": from, "content": "beside it", "provenance": "testimony",
               "shape": "connection", "object": to}),
    )
    .await;
}

/// Three writes of one key on one thing.
async fn painted(s: &Session) -> String {
    s.add("thing:alpha", "Alpha").await;
    let mut last = String::new();
    for colour in ["red", "green", "blue"] {
        last = set(s, "thing:alpha", json!({"colour": colour})).await;
    }
    last
}

#[tokio::test]
async fn a_cut_key_history_names_the_offset() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    painted(&s).await;

    let read = asked(
        &s,
        json!({"subject": "thing:alpha", "history": "colour", "history_most": 1}),
    )
    .await;

    let history = &read["objects"][0]["history"];
    assert_eq!(history["not_shown"]["offset"], 1, "{read}");
}

#[tokio::test]
async fn a_key_filter_over_runs_does_not_change_what_is_withheld() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.journal("working").await;
    let other = story.as_bot("bot:assistant").await;
    other.journal("working").await;

    let every = asked(&s, json!({"kind": "session"})).await;
    let none = asked(
        &s,
        json!({"kind": "session", "fields": [{"key": "focus", "value": "zebrafish"}]}),
    )
    .await;

    assert!(every["withheld"].as_u64() > Some(0), "{every}");
    assert_eq!(every["withheld"], none["withheld"], "{every}\n{none}");
}

#[tokio::test]
async fn an_unknown_key_in_a_where_over_runs_is_refused() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.journal("working").await;

    s.refused(
        "recall",
        json!({"kind": "session", "where": "zebrafish = 1"}),
    )
    .await;
}

#[tokio::test]
async fn overdue_on_one_thing_that_owes_nothing_gives_the_reason() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("thing:alpha", "Alpha").await;

    let read = asked(&s, json!({"subject": "thing:alpha", "overdue": {}})).await;

    assert_eq!(read["count"], 0, "{read}");
    assert!(read["overdue_excluded_because"].is_object(), "{read}");
}

#[tokio::test]
async fn a_folded_piece_of_work_says_merged_and_not_whether_it_is_ready() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("work:alpha", "Alpha").await;
    s.add("work:omega", "Omega").await;
    s.merge_entities("work:alpha", "work:omega", "filed twice", None)
        .await;

    let read = asked(&s, json!({"subject": "work:alpha"})).await;

    assert_eq!(read["objects"][0]["status"], "merged", "{read}");
    assert!(read["objects"][0].get("ready").is_none(), "{read}");
}

/// A history of no writes is refused as a page of nothing is, with its own argument named.
#[tokio::test]
async fn a_history_of_zero_writes_is_refused_as_a_limit_of_zero_is() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    painted(&s).await;
    let how = async |args: Value| {
        let refused = s.refused("recall", args).await.json();
        refused["how_to_proceed"].as_str().unwrap().to_string()
    };

    let history =
        how(json!({"subject": "thing:alpha", "history": "colour", "history_most": 0})).await;
    let limit = how(json!({"subject": "thing:alpha", "facts": true, "limit": 0})).await;

    assert_eq!(history.replace("history_most", "limit"), limit);
}

#[tokio::test]
async fn a_history_beside_facts_is_one_sequence_with_the_claims_first() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    painted(&s).await;
    let page = async |offset: u64| {
        asked(
            &s,
            json!({"subject": "thing:alpha", "history": "colour", "facts": true,
                   "limit": 1, "offset": offset}),
        )
        .await
    };

    let first = page(0).await;
    let object = &first["objects"][0];
    assert_eq!(object["facts"].as_array().map(Vec::len), Some(1), "{first}");
    assert_eq!(object["history"]["shown"], 0, "{first}");
    assert_eq!(first["not_shown"]["offset"], 1, "{first}");

    let past_the_claims = page(3).await;
    let object = &past_the_claims["objects"][0];
    assert_eq!(
        object["facts"].as_array().map(Vec::len),
        Some(0),
        "{past_the_claims}"
    );
    assert_eq!(object["history"]["shown"], 1, "{past_the_claims}");
}

#[tokio::test]
async fn a_review_mark_on_a_walked_thing_is_left_out_and_counted_there() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("thing:alpha", "Alpha").await;
    s.add("thing:omega", "Omega").await;
    linked(&s, "thing:alpha", "thing:omega").await;
    story
        .as_bot("bot:defrag")
        .await
        .call(
            "update_entity",
            json!({"handle": "thing:omega", "reviewed": true}),
        )
        .await;

    let read = asked(
        &s,
        json!({"subject": "thing:alpha", "facts": true, "follow": {"direction": "out"}}),
    )
    .await;

    let walked = &read["objects"][0]["connected"][0];
    assert_eq!(walked["id"], "thing:omega", "{read}");
    assert_eq!(walked["review_marks_left_out"]["count"], 1, "{read}");
    assert_eq!(walked["facts"].as_array().map(Vec::len), Some(0), "{read}");
}

#[tokio::test]
async fn a_cut_history_of_a_thing_row_names_the_offset_that_reads_the_rest() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("thing:alpha", "Alpha").await;
    for name in ["Kappa", "Sigma"] {
        s.call(
            "update_entity",
            json!({"handle": "thing:alpha", "name": name}),
        )
        .await;
    }

    let read = asked(
        &s,
        json!({"history_record": "thing:alpha", "history_most": 1}),
    )
    .await;

    let history = &read["objects"][0]["entity_history"];
    assert_eq!(history["not_shown"]["offset"], 1, "{read}");
    assert!(history.get("older").is_none(), "{read}");
}

#[tokio::test]
async fn the_ready_question_by_a_former_name_answers_as_by_the_name_worn_today() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("work:alpha", "Alpha").await;
    s.call(
        "rename_entity",
        json!({"handle": "work:alpha", "to": "work:sigma"}),
    )
    .await;
    let by = async |subject: &str| {
        s.call(
            "recall",
            json!({"view": "ready", "subject": subject, "reship": true}),
        )
        .await
        .json()
    };

    let former = by("work:alpha").await;
    let worn = by("work:sigma").await;

    assert_eq!(former["dependencies"]["root"], "work:sigma", "{former}");
    assert_eq!(former["dependencies"], worn["dependencies"]);
}

/// A page behind the oldest write says so, and still counts the writes there are.
#[tokio::test]
async fn a_history_read_from_behind_its_oldest_write_says_nothing_is_left() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    painted(&s).await;

    let read = asked(
        &s,
        json!({"subject": "thing:alpha", "history": "colour", "offset": 10}),
    )
    .await;

    assert!(read["past_the_end"].is_string(), "{read}");
    assert!(read.get("not_shown").is_none(), "{read}");
    let history = &read["objects"][0]["history"];
    assert_eq!(history["count"], 3, "{read}");
    assert_eq!(history["shown"], 0, "{read}");
    assert!(history.get("not_shown").is_none(), "{read}");
}

/// The walk stops where its room does, and the room is of what is served: a key that holds
/// nothing takes none of it.
#[tokio::test]
async fn a_walk_serves_as_many_neighbours_as_its_room_holds() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("project:alpha", "The shed").await;
    for n in 10..50 {
        s.call(
            "add_entity",
            json!({"kind": "thing", "handle": format!("thing:contract-series-{n}"), "name": format!("Plank {n}"),
                   "source": "user-named",
                   "sets": {"beside": "project:alpha", "words": "k".repeat(600)}}),
        )
        .await;
    }

    let read = asked(
        &s,
        json!({"subject": "project:alpha", "follow": {"direction": "in"}}),
    )
    .await;

    let near = read["objects"][0]["connected"].as_array().expect("a walk");
    let size = |thing: &Value| thing.to_string().chars().count();
    let served: usize = near.iter().map(size).sum();
    let room = jojobot_domain::text::CONNECTED_CONTEXT.room();
    assert!(served <= room, "{served} characters");
    assert!(
        served + size(&near[0]) > room,
        "{} neighbours take {served} of {room} characters, and one more fits",
        near.len()
    );
}

async fn made(s: &Session, handle: &str, sets: Value) {
    let (kind, name) = handle.split_once(':').expect("a handle");
    s.call(
        "add_entity",
        json!({"kind": kind, "handle": handle, "name": name, "source": "user-named",
               "root": true, "sets": sets}),
    )
    .await;
}

#[tokio::test]
async fn a_folded_view_asks_what_the_view_it_went_into_asks() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    made(&s, "work:theta", json!({"status": "next"})).await;
    made(&s, "work:sigma", json!({"status": "now"})).await;
    made(&s, "view:beta", json!({"selects": "thing"})).await;
    let next = json!({"selects": "work", "where": "status = next"});
    made(&s, "view:gamma", next).await;
    s.merge_entities("view:beta", "view:gamma", "one question", None)
        .await;

    for args in [
        json!({"view": "beta"}),
        json!({"view": "beta", "kind": "work"}),
    ] {
        assert_eq!(s.call("recall", args).await.ids(), ["work:theta"]);
    }
    let itself = asked(&s, json!({"subject": "view:beta"})).await;
    assert_eq!(itself["objects"][0]["status"], "merged", "{itself}");
}

/// `lists` takes an input called `under`, and the walk is the caller's own.
#[tokio::test]
async fn a_walk_beside_a_view_keeps_the_filter_the_call_gave_it() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("list:packing", "Packing").await;
    made(&s, "thing:alpha", json!({"colour": "red"})).await;
    linked(&s, "list:packing", "thing:alpha").await;
    let near = async |line: &str| {
        let walk = json!({"view": "lists", "subject": "list:packing", "follow": {"keeping": line}});
        let read = asked(&s, walk).await;
        let near = read["objects"][0]["connected"].as_array().map(Vec::len);
        near.unwrap_or_default()
    };

    assert_eq!(near("colour = red").await, 1);
    assert_eq!(near("colour = $under").await, 0);
}

#[tokio::test]
async fn a_scope_beside_a_view_whose_line_says_nothing_is_refused() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    made(&s, "work:theta", json!({"status": "next"})).await;
    let view = json!({"selects": "work", "where": "status = $q", "inputs": "q: text?"});
    made(&s, "view:gamma", view).await;

    let bound = json!({"view": "gamma", "scope": "record", "inputs": {"q": "next"}});
    assert_eq!(s.call("recall", bound).await.ids(), ["work:theta"]);
    s.refused("recall", json!({"view": "gamma", "scope": "record"}))
        .await
        .says("this call has no where");
}

/// A view that an older build stored, with these keys on one of its claims.
async fn old_view(story: &Story, s: &Session, keys: &[(&str, &str)]) {
    s.add("view:gamma", "Gamma").await;
    made(s, "work:theta", json!({"status": "done"})).await;
    // A journal entry, so the run the old claim names is one jojobot keeps.
    s.journal("on gamma").await;
    story
        .old_claim_of_run(s.run(), "view:gamma", "what it asks", keys)
        .await;
}

#[tokio::test]
async fn a_saved_filter_that_cannot_be_asked_gives_way_to_the_filters_of_the_call() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    let beyond = [("key", "status"), ("value", "next"), ("compare", "beyond")];
    old_view(&story, &s, &beyond).await;

    let own =
        json!({"view": "gamma", "kind": "work", "fields": [{"key": "status", "value": "done"}]});
    assert_eq!(s.call("recall", own).await.ids(), ["work:theta"]);
    s.refused("recall", json!({"view": "gamma", "kind": "work"}))
        .await
        .says("view:gamma")
        .says("beyond");
}

#[tokio::test]
async fn a_saved_day_that_cannot_be_read_gives_way_to_the_day_of_the_call() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    let owed = [("selects", "work"), ("asks", "overdue"), ("as_of", "bad")];
    old_view(&story, &s, &owed).await;

    let own = json!({"view": "gamma", "overdue": {}});
    assert_eq!(s.call("recall", own).await.json()["count"], 0);
    s.refused("recall", json!({"view": "gamma"}))
        .await
        .says("bad");
}

/// The page lists what a view selects and draws no walk from it.
#[tokio::test]
async fn a_page_runs_a_view_whose_walk_nothing_declares() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    let walks = [("selects", "work"), ("follow_relation", "zebrafish")];
    old_view(&story, &s, &walks).await;

    let page = story.page("view:gamma").await;

    page.never_says("cannot be run").says("work:theta");
}

#[tokio::test]
async fn a_saved_line_that_does_not_read_is_named_with_its_view_and_its_repairs() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    let broken = [("selects", "work"), ("where", "status == next")];
    old_view(&story, &s, &broken).await;

    let refused = s.refused("recall", json!({"view": "gamma"})).await;

    refused
        .says("AskedByName")
        .says("view:gamma")
        .says("sets")
        .says("update_fact")
        .says("`where` of your own");
}

#[tokio::test]
async fn a_search_page_past_the_end_of_nothing_says_so() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;

    let args = json!({"query": "zebrafish", "limit": 20, "offset": 50});
    let read = s.call("search", args).await.json();

    assert!(read["past_the_end"].is_string(), "{read}");
    assert!(read.get("searched").is_none(), "{read}");
}

#[tokio::test]
async fn a_parent_of_no_shape_a_handle_has_is_refused_for_its_shape() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;

    s.refused("list_entities", json!({"parent": "person:alpha|beta"}))
        .await
        .says("is no handle");
}

#[tokio::test]
async fn two_ways_to_ask_for_a_type_are_refused_with_the_types_there_are() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;

    let both = json!({"answers_type": "zebrafish", "fits_type": "zebrafish"});
    s.refused("search", both).await.says("rhythm");
}
