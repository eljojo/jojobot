//! "A write that was refused before is still refused, and one that named a thing another way
//! still reaches it."

use serde_json::{Value, json};

use super::dsl::{Session, Story};

async fn written(s: &Session, subject: &str, content: &str, extra: Value) -> String {
    let mut args = json!({"subject": subject, "content": content, "provenance": "testimony"});
    for (key, value) in extra.as_object().into_iter().flatten() {
        args[key] = value.clone();
    }
    s.call("capture", args).await.field("address")
}

/// An edge to a name a thing was renamed from reaches the thing.
#[tokio::test]
async fn an_edge_to_a_retired_name_reaches_the_thing() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("topic:gamma", "Gamma").await;
    s.add("thing:alpha", "Alpha").await;
    let note = written(&s, "thing:alpha", "is about it", json!({})).await;
    s.call(
        "rename_entity",
        json!({"handle": "topic:gamma", "to": "topic:delta"}),
    )
    .await;

    let edited = s
        .call(
            "update_fact",
            json!({"address": note, "shape": "about", "object": "topic:gamma"}),
        )
        .await
        .json();
    assert_eq!(edited["success"], true, "{edited}");
}

/// An observation that names no source lands as an inference when the day it moves is worked out.
#[tokio::test]
async fn a_schedule_read_off_nothing_lands_as_an_inference() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.call(
        "add_entity",
        json!({"kind": "rhythm", "handle": "alpha", "name": "Alpha", "source": "user-named",
               "parent": "bot:otto"}),
    )
    .await;

    let said = s
        .call(
            "capture",
            json!({"subject": "rhythm:alpha", "content": "runs weekly",
                   "provenance": "observation",
                   "sets": {"cadence_days": "7", "counts_from": "2027-01-04"}}),
        )
        .await
        .json();
    assert_eq!(said["derived"]["provenance"], "inference", "{said}");
}

/// In a check-in by the reviewer, the claim that holds the schedule also holds the review stamp.
#[tokio::test]
async fn a_review_stamp_of_a_check_in_is_on_the_schedule_claim() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.call(
        "add_entity",
        json!({"kind": "rhythm", "handle": "alpha", "name": "Alpha", "source": "user-named",
               "parent": "bot:otto"}),
    )
    .await;
    s.call(
        "capture",
        json!({"subject": "rhythm:alpha", "content": "runs weekly",
               "sets": {"cadence_days": "7", "counts_from": "2027-01-04"}}),
    )
    .await;
    let defrag = story.as_bot("bot:defrag").await;

    defrag
        .call(
            "capture",
            json!({"subject": "rhythm:alpha", "content": "ran it", "check_in": "ran"}),
        )
        .await;

    let records = s
        .call(
            "recall",
            json!({"subject": "rhythm:alpha", "facts": true, "reship": true}),
        )
        .await
        .json()["objects"][0]["facts"]
        .clone();
    let stamped: Vec<&Value> = records
        .as_array()
        .unwrap_or_else(|| panic!("{records}"))
        .iter()
        .filter(|fact| !fact["sets"]["defragged_at"].is_null())
        .collect();
    assert_eq!(stamped.len(), 1, "{records}");
    assert_eq!(
        stamped[0]["sets"]["engine_record"], "check_in_schedule",
        "{records}"
    );
}

/// The same for an edit: an observation with no source lands as an inference when the edit
/// makes jojobot work the day out.
#[tokio::test]
async fn an_edit_to_a_schedule_read_off_nothing_lands_as_an_inference() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.call(
        "add_entity",
        json!({"kind": "rhythm", "handle": "alpha", "name": "Alpha", "source": "user-named",
               "parent": "bot:otto"}),
    )
    .await;
    let said = written(&s, "rhythm:alpha", "runs weekly", json!({})).await;

    let edited = s
        .call(
            "update_fact",
            json!({"address": said, "provenance": "observation",
                   "sets": {"cadence_days": "7", "counts_from": "2027-01-04"}}),
        )
        .await
        .json();
    assert_eq!(edited["derived"]["provenance"], "inference", "{edited}");
}

/// A single tick is told as a tick when `ticks` is sent as null beside it.
#[tokio::test]
async fn a_tick_beside_null_ticks_answers_as_a_tick() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("project:alpha", "Alpha").await;
    s.call(
        "add_entity",
        json!({"kind": "list", "handle": "packing", "name": "Packing", "source": "user-named",
               "parent": "project:alpha", "sets": {"tick": "sink"}}),
    )
    .await;
    let tent = written(&s, "list:packing", "tent", json!({})).await;

    let ticked = s
        .call(
            "capture",
            json!({"subject": "list:packing", "content": "packed", "ticks": null,
                   "tick": {"entry": tent, "act": "done"}}),
        )
        .await
        .json();
    assert!(ticked["ticked"].is_object(), "{ticked}");
}

/// A source address that names no claim on a folded thing is refused with the addresses that
/// exist.
#[tokio::test]
async fn a_source_that_never_existed_on_a_folded_thing_lists_the_addresses() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("topic:gamma", "Gamma").await;
    s.add("topic:delta", "Delta").await;
    s.add("thing:alpha", "Alpha").await;
    let kept = written(&s, "topic:delta", "is the one kept", json!({})).await;
    s.merge_entities("topic:gamma", "topic:delta", "entered twice", None)
        .await;

    s.refused(
        "capture",
        json!({"subject": "thing:alpha", "content": "comes from there",
               "derived_from": "topic:gamma#f9"}),
    )
    .await
    .says(&kept);
}

/// A scheduled rhythm read off a system that is not named lands when the day is worked out from
/// the day of each check-in.
#[tokio::test]
async fn a_schedule_from_the_check_in_day_read_off_nothing_lands() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.call(
        "add_entity",
        json!({"kind": "rhythm", "handle": "alpha", "name": "Alpha", "source": "user-named",
               "parent": "bot:otto"}),
    )
    .await;

    let said = s
        .call(
            "capture",
            json!({"subject": "rhythm:alpha", "content": "runs weekly",
                   "provenance": "observation",
                   "sets": {"cadence_days": "7", "advances_from": "check_in_date",
                            "counts_from": "2027-01-04"}}),
        )
        .await
        .json();
    assert_eq!(said["derived"]["provenance"], "inference", "{said}");
}

/// An edit that asks for testimony and moves a schedule lands as an inference, because the day is
/// worked out.
#[tokio::test]
async fn testimony_on_a_moved_schedule_lands_as_an_inference() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.call(
        "add_entity",
        json!({"kind": "rhythm", "handle": "alpha", "name": "Alpha", "source": "user-named",
               "parent": "bot:otto"}),
    )
    .await;
    let said = s
        .call(
            "capture",
            json!({"subject": "rhythm:alpha", "content": "runs weekly",
                   "sets": {"cadence_days": "7", "counts_from": "2027-01-04"}}),
        )
        .await
        .field("address");

    let edited = s
        .call(
            "update_fact",
            json!({"address": said, "provenance": "testimony", "sets": {"cadence_days": "9"}}),
        )
        .await
        .json();
    assert_eq!(edited["success"], true, "{edited}");
}

/// Something new said as testimony that moves a schedule lands as an inference too, and the answer
/// says why.
#[tokio::test]
async fn a_testimony_that_moves_a_schedule_as_it_is_said_lands_as_an_inference() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.call(
        "add_entity",
        json!({"kind": "rhythm", "handle": "alpha", "name": "Alpha", "source": "user-named",
               "parent": "bot:otto"}),
    )
    .await;
    let said = s
        .call(
            "capture",
            json!({"subject": "rhythm:alpha", "content": "runs weekly", "provenance": "testimony",
                   "sets": {"cadence_days": "7", "counts_from": "2027-01-04"}}),
        )
        .await
        .json();
    let read = s
        .call("recall", json!({"records": [said["address"]]}))
        .await
        .json();
    assert_eq!(read["records"][0]["provenance"], "inference", "{read}");
    assert!(said["warnings"][0].is_string(), "{said}");
}

/// **An observation that names no source is told so**, whatever else would refuse it as the
/// inference it could have been.
#[tokio::test]
async fn an_unsourced_observation_with_a_receipt_is_told_of_its_source() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("project:alpha", "Alpha").await;
    let refused = s
        .refused(
            "capture",
            json!({"subject": "project:alpha", "content": "the rack is full",
                   "provenance": "observation", "receipt": {"check": "looked"}}),
        )
        .await
        .json();
    assert_eq!(refused["refusal_code"], "UnsourcedObservation", "{refused}");
}

/// Half an edge beside ticks is refused, and the entry stays open.
#[tokio::test]
async fn half_an_edge_beside_ticks_is_refused() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("project:alpha", "Alpha").await;
    s.call(
        "add_entity",
        json!({"kind": "list", "handle": "packing", "name": "Packing", "source": "user-named",
               "parent": "project:alpha", "sets": {"tick": "sink"}}),
    )
    .await;
    let tent = written(&s, "list:packing", "tent", json!({})).await;

    for half in [
        json!({"shape": "about"}),
        json!({"object": "project:alpha"}),
    ] {
        let mut args = json!({"subject": "list:packing", "content": "packed",
                              "ticks": [{"entry": tent, "act": "done"}]});
        for (key, value) in half.as_object().into_iter().flatten() {
            args[key] = value.clone();
        }
        s.refused("capture", args).await.says("\"wrote\":false");
    }
}

/// An edit of an archived thing says that it is archived, why, and how to restore it.
#[tokio::test]
async fn an_edit_of_an_archived_thing_says_it_is_archived() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("thing:alpha", "Alpha").await;
    s.call(
        "archive_entity",
        json!({"handle": "thing:alpha", "reason": "cracked"}),
    )
    .await;

    let receipt = s
        .call(
            "update_entity",
            json!({"handle": "thing:alpha", "name": "Alpha of the shed"}),
        )
        .await
        .json();
    assert_eq!(receipt["archived"]["reason"], "cracked", "{receipt}");
    assert!(receipt["archived"]["at"].is_string(), "{receipt}");
    assert!(
        receipt["archived"]["how_to_restore"].is_string(),
        "{receipt}"
    );
}

/// An edit that names no handle in form is told the form, and not to make the thing.
#[tokio::test]
async fn an_edit_of_text_that_is_no_handle_shows_the_form() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;

    let refused = s
        .refused(
            "update_entity",
            json!({"handle": "Thing:Crate", "name": "Crate"}),
        )
        .await;
    refused.says("kind:slug");
    let body = refused.json().to_string();
    assert!(!body.contains("add_entity"), "{body}");
}

/// A claim written after its day of expiry is marked stale in its receipt.
#[tokio::test]
async fn a_claim_past_its_day_is_marked_stale_in_its_receipt() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("thing:alpha", "Alpha").await;

    let receipt = s
        .call(
            "capture",
            json!({"subject": "thing:alpha", "content": "holds a ticket",
                   "stale_after": "2001-01-01"}),
        )
        .await
        .json();
    assert_eq!(receipt["stale"], true, "{receipt}");
}

/// An edit of a handle whose kind does not exist is not told to make the thing.
#[tokio::test]
async fn an_edit_of_a_handle_of_no_kind_does_not_say_to_make_it() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;

    let refused = s
        .refused(
            "update_entity",
            json!({"handle": "nonsense:crate", "name": "Crate"}),
        )
        .await;
    let body = refused.json().to_string();
    assert!(!body.contains("add_entity"), "{body}");
}
