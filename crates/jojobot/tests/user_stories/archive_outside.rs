//! "I took it out of the list. Is it still out tomorrow, can I still find my
//! way to it, and did a refused attempt leave anything behind?"
//!
//! An archive and a restore hold over a restart, a refusal writes nothing, and
//! a link to an archived thing still reads.

use serde_json::{Value, json};

use super::dsl::{Session, Story};

async fn thing(s: &Session, handle: &str) -> Value {
    s.call(
        "recall",
        json!({"subject": handle, "facts": true, "reship": true}),
    )
    .await
    .json()["objects"][0]
        .clone()
}

async fn listed(s: &Session) -> String {
    s.list("thing").await.raw().to_string()
}

#[tokio::test]
async fn an_archive_and_a_restore_say_why_and_when_and_a_restart_keeps_both() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("thing:alpha", "Alpha").await;
    s.add("thing:omega", "Omega").await;

    let receipt = s
        .call(
            "archive_entity",
            json!({"handle": "thing:alpha", "reason": "cracked"}),
        )
        .await
        .json();
    assert_eq!(receipt["id"], "thing:alpha", "{receipt}");
    assert_eq!(receipt["archived"]["reason"], "cracked", "{receipt}");
    let at = receipt["archived"]["at"].clone();
    assert!(at.is_string(), "{receipt}");

    let again = story.restarted().await;
    let s = again.as_bot("bot:otto").await;
    let listing = listed(&s).await;
    assert!(!listing.contains("thing:alpha"), "{listing}");
    assert!(listing.contains("thing:omega"), "{listing}");
    let held = thing(&s, "thing:alpha").await;
    assert_eq!(held["archived"]["reason"], "cracked", "{held}");
    assert_eq!(held["archived"]["at"], at, "{held}");

    let restored = s
        .call(
            "archive_entity",
            json!({"handle": "thing:alpha", "reason": "mended", "restore": true}),
        )
        .await
        .json();
    let recorded = restored["recorded_as"].clone();
    assert_eq!(restored["restored"], true, "{restored}");

    let third = again.restarted().await;
    let s = third.as_bot("bot:otto").await;
    let listing = listed(&s).await;
    assert!(listing.contains("thing:alpha"), "{listing}");
    let held = thing(&s, "thing:alpha").await;
    assert!(held["archived"].is_null(), "{held}");
    let claim = &held["facts"][0];
    assert_eq!(claim["address"], recorded, "{held}");
    assert_eq!(claim["provenance"], "inference", "{held}");
    let words = claim["content"].as_str().unwrap_or_default();
    assert!(
        words.contains("mended") && words.contains("cracked"),
        "{held}"
    );
}

#[tokio::test]
async fn a_refused_archive_or_restore_writes_nothing() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("thing:alpha", "Alpha").await;
    s.add("thing:omega", "Omega").await;

    let long = "cracked ".repeat(26);
    for reason in ["   ", long.as_str(), "cracked\nand bent", "cracked `badly`"] {
        s.refused(
            "archive_entity",
            json!({"handle": "thing:alpha", "reason": reason}),
        )
        .await
        .says("\"wrote\":false");
    }
    for restore in [false, true] {
        s.refused(
            "archive_entity",
            json!({"handle": "thing:theta", "reason": "cracked", "restore": restore}),
        )
        .await
        .says("\"wrote\":false")
        .says("thing:theta");
    }
    s.refused(
        "archive_entity",
        json!({"handle": "thing:alpha", "reason": "never left", "restore": true}),
    )
    .await
    .says("\"wrote\":false");
    let held = thing(&s, "thing:alpha").await;
    assert!(held["archived"].is_null(), "{held}");
    assert_eq!(held["facts"].as_array().map_or(0, Vec::len), 0, "{held}");

    // A second archive leaves the first reason and moment standing.
    s.call(
        "archive_entity",
        json!({"handle": "thing:alpha", "reason": "cracked"}),
    )
    .await;
    let first = thing(&s, "thing:alpha").await["archived"].clone();
    s.refused(
        "archive_entity",
        json!({"handle": "thing:alpha", "reason": "lost"}),
    )
    .await
    .says("\"wrote\":false");
    assert_eq!(thing(&s, "thing:alpha").await["archived"], first);

    // A restore is one act with the claim that records it: a reason that the
    // claim cannot hold leaves the thing archived.
    s.refused(
        "archive_entity",
        json!({"handle": "thing:alpha", "reason": "mended\nand straight", "restore": true}),
    )
    .await
    .says("\"wrote\":false");
    let held = thing(&s, "thing:alpha").await;
    assert_eq!(held["archived"], first, "{held}");
    assert_eq!(held["facts"].as_array().map_or(0, Vec::len), 0, "{held}");

    // A thing folded into another is not archived in its own name, and the
    // refusal names the thing it was folded into.
    s.add("thing:beta", "Beta").await;
    s.call(
        "merge_entities",
        json!({"duplicate": "thing:beta", "survivor": "thing:omega"}),
    )
    .await;
    s.refused(
        "archive_entity",
        json!({"handle": "thing:beta", "reason": "cracked"}),
    )
    .await
    .says("\"wrote\":false")
    .says("thing:omega");
    let survivor = thing(&s, "thing:omega").await;
    assert!(survivor["archived"].is_null(), "{survivor}");
}

#[tokio::test]
async fn an_archived_thing_leaves_search_and_stays_at_the_end_of_its_links() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("thing:alpha", "Kettle").await;
    s.add("thing:omega", "Stove").await;
    s.call(
        "capture",
        json!({"subject": "thing:omega", "content": "heats it", "provenance": "testimony",
               "shape": "connection", "object": "thing:alpha"}),
    )
    .await;
    let found = async || {
        let body = s
            .call("search", json!({"query": "Kettle", "reship": true}))
            .await
            .json();
        body["results"]
            .as_array()
            .expect("results")
            .iter()
            .any(|hit| hit["id"] == "thing:alpha")
    };
    assert!(found().await);

    s.call(
        "archive_entity",
        json!({"handle": "thing:alpha", "reason": "cracked"}),
    )
    .await;

    assert!(!found().await);
    let stove = thing(&s, "thing:omega").await;
    assert!(
        stove["facts"][0].to_string().contains("thing:alpha"),
        "{stove}"
    );
    // The thing still takes a claim.
    s.call(
        "capture",
        json!({"subject": "thing:alpha", "content": "in the shed", "provenance": "testimony"}),
    )
    .await;
    let held = thing(&s, "thing:alpha").await;
    assert_eq!(held["facts"][0]["content"], "in the shed", "{held}");

    s.call(
        "archive_entity",
        json!({"handle": "thing:alpha", "reason": "mended", "restore": true}),
    )
    .await;
    assert!(found().await);
}

#[tokio::test]
async fn a_bare_handle_is_a_person_and_a_former_handle_is_refused() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("person:apu", "Apu").await;
    s.add("thing:alpha", "Alpha").await;

    let bare = s
        .call(
            "archive_entity",
            json!({"handle": "apu", "reason": "filed twice"}),
        )
        .await
        .json();
    assert_eq!(bare["id"], "person:apu", "{bare}");
    assert_eq!(bare["delta"][0]["field"], "handle", "{bare}");
    assert_eq!(bare["delta"][0]["stored"], "person:apu", "{bare}");

    s.call(
        "rename_entity",
        json!({"handle": "thing:alpha", "to": "thing:kettle"}),
    )
    .await;
    s.refused(
        "archive_entity",
        json!({"handle": "thing:alpha", "reason": "cracked"}),
    )
    .await
    .says("\"wrote\":false")
    .says("thing:kettle");
    let held = thing(&s, "thing:kettle").await;
    assert!(held["archived"].is_null(), "{held}");
}

#[tokio::test]
async fn an_archived_loop_is_not_overdue_until_it_is_restored() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("pet:snowball", "Snowball").await;
    s.add_under("pet:snowball", "rhythm:worming", "Worming")
        .await;
    s.event_with(
        "rhythm:worming",
        "gave the tablet",
        json!({"name": "Worming", "counts_from": "2026-04-01", "cadence_days": "30",
               "advances_from": "due_date"}),
        &[],
    )
    .await;
    let due = async || {
        s.call(
            "recall",
            json!({"kind": "rhythm", "overdue": {"as_of": "2026-07-05"}, "reship": true}),
        )
        .await
        .json()
    };
    let before = due().await;
    assert_eq!(before["count"], 1, "{before}");

    s.call(
        "archive_entity",
        json!({"handle": "rhythm:worming", "reason": "the dog moved out"}),
    )
    .await;
    let during = due().await;
    assert_eq!(during["count"], 0, "{during}");
    assert_eq!(during["archived_excluded"], 1, "{during}");

    s.call(
        "archive_entity",
        json!({"handle": "rhythm:worming", "reason": "back home", "restore": true}),
    )
    .await;
    let after = due().await;
    assert_eq!(after["count"], 1, "{after}");
}

/// **Each handle that only jojobot writes, and each thing that stands for another, is turned back
/// both ways**, and a near miss is offered what it may have meant.
#[tokio::test]
async fn what_cannot_be_archived_cannot_be_restored_either() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("place:springfield-mall", "Springfield Mall").await;
    s.add("thing:beta", "Beta").await;
    s.add("thing:omega", "Omega").await;
    s.call(
        "merge_entities",
        json!({"duplicate": "thing:beta", "survivor": "thing:omega"}),
    )
    .await;

    for restore in [false, true] {
        for (handle, named) in [
            ("voucher:theta", "ask_for_code"),
            ("challenge:theta", "ask_for_code"),
            ("session:theta", "wrap_session"),
            ("usage:theta", "usage:theta"),
            ("view:ready", "view:ready"),
            ("thing:beta", "thing:omega"),
            ("place:springfield", "place:springfield-mall"),
        ] {
            s.refused(
                "archive_entity",
                json!({"handle": handle, "reason": "cracked", "restore": restore}),
            )
            .await
            .says("\"wrote\":false")
            .says(named);
        }
    }
}

/// **A number names the member that holds it**, to archive it and to restore it.
#[tokio::test]
async fn a_member_is_archived_and_restored_by_its_number() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    let collection = "topic:contract-ordinances-story";
    let member = "decision:contract-ordinance-story-leaves";
    s.add(collection, "Town ordinances").await;
    s.call(
        "capture",
        json!({"subject": collection, "content": "numbers its members by number",
               "provenance": "testimony", "sets": {"numbers_by": "number"}}),
    )
    .await;
    s.call(
        "add_entity",
        json!({"kind": "decision", "handle": "contract-ordinance-story-leaves",
               "name": "Leaf burning", "source": "user-named", "parent": collection,
               "sets": {"number": "3"}}),
    )
    .await;

    let number = format!("{collection}/3");
    let archived = s
        .call(
            "archive_entity",
            json!({"handle": number, "reason": "repealed"}),
        )
        .await
        .json();
    assert_eq!(archived["id"], member, "{archived}");
    assert_eq!(thing(&s, member).await["archived"]["reason"], "repealed");

    let restored = s
        .call(
            "archive_entity",
            json!({"handle": number, "reason": "reinstated", "restore": true}),
        )
        .await
        .json();
    assert_eq!(restored["id"], member, "{restored}");
    assert!(thing(&s, member).await["archived"].is_null());
}

/// **A reason is kept as a claim keeps words**: trimmed, and a handle in it follows the thing it
/// named. A handle that names nothing does not refuse the archive.
#[tokio::test]
async fn a_reason_is_trimmed_and_follows_a_rename() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("thing:alpha", "Alpha").await;
    s.add("thing:omega", "Omega").await;

    let archived = s
        .call(
            "archive_entity",
            json!({"handle": "thing:alpha", "reason": "  swapped for @thing:omega  "}),
        )
        .await
        .json();
    assert_eq!(
        archived["archived"]["reason"], "swapped for @thing:omega",
        "{archived}"
    );
    s.call(
        "rename_entity",
        json!({"handle": "thing:omega", "to": "thing:kappa"}),
    )
    .await;
    let held = thing(&s, "thing:alpha").await;
    assert_eq!(
        held["archived"]["reason"], "swapped for @thing:kappa",
        "{held}"
    );

    s.call(
        "archive_entity",
        json!({"handle": "thing:alpha", "reason": "mended", "restore": true}),
    )
    .await;
    let held = thing(&s, "thing:alpha").await;
    let words = held["facts"][0]["content"].as_str().unwrap_or_default();
    assert!(words.contains("thing:kappa"), "{held}");

    s.call(
        "archive_entity",
        json!({"handle": "thing:alpha", "reason": "beside @thing:theta"}),
    )
    .await;
    let held = thing(&s, "thing:alpha").await;
    assert_eq!(
        held["archived"]["reason"], "beside @thing:theta (no such handle)",
        "{held}"
    );
}

/// **The receipt says what moved, and the run's chronology counts each act.**
#[tokio::test]
async fn an_archive_and_a_restore_say_what_moved_and_are_counted() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("thing:alpha", "Alpha").await;

    let archived = s
        .call(
            "archive_entity",
            json!({"handle": "thing:alpha", "reason": "cracked"}),
        )
        .await
        .json();
    assert_eq!(
        archived["changed"],
        json!([{"what": "status", "on": "thing:alpha", "from": "active", "to": "archived"}]),
        "{archived}"
    );
    let restored = s
        .call(
            "archive_entity",
            json!({"handle": "thing:alpha", "reason": "mended", "restore": true}),
        )
        .await
        .json();
    assert_eq!(
        restored["changed"],
        json!([
            {"what": "status", "on": "thing:alpha", "from": "archived", "to": "active"},
            {"what": "created", "on": "thing:alpha#f1"},
        ]),
        "{restored}"
    );

    let run = format!("session:{}", s.run());
    let chronology = s
        .call("recall", json!({"subject": run, "prose": true}))
        .await
        .json()
        .to_string();
    assert!(
        chronology.contains("archived entities: thing:alpha, … (2)"),
        "{chronology}"
    );
}

/// **The claim tells both days in the zone of the run that restores.** The two zones are a day
/// apart at every hour, so one of them is not the day UTC is having.
#[tokio::test]
async fn a_restore_tells_both_days_in_the_restoring_runs_zone() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    for (handle, name, zone) in [
        ("thing:alpha", "Alpha", "Pacific/Kiritimati"),
        ("thing:omega", "Omega", "Pacific/Pago_Pago"),
    ] {
        s.add(handle, name).await;
        s.call(
            "archive_entity",
            json!({"handle": handle, "reason": "cracked"}),
        )
        .await;
        let there = story.session_in(zone, Some("new")).await;
        there
            .call(
                "archive_entity",
                json!({"handle": handle, "reason": "mended", "restore": true}),
            )
            .await;
        let claim = thing(&s, handle).await["facts"][0].clone();
        let words = claim["content"].as_str().unwrap_or_default();
        let day = claim["recorded_at"].as_str().unwrap_or_default();
        let day = day.get(..10).expect("a claim carries its day");
        assert_eq!(words.matches(day).count(), 2, "{claim}");
    }
}
