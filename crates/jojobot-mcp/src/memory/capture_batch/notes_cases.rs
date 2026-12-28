//! **A batch's receipt carries every note its items earned** (rules 130, 598).
//!
//! The items of a batch are written by the one path a single entry is written
//! by, so a note that path can put on a receipt is a note the batch carries.

use super::*;
use crate::harness::with_args;
use crate::harness::*;
use crate::memory::possible_subject::testing::note_of;
use crate::memory::testing::*;
use serde_json::json;

async fn capture_delivered(jojobot: &Jojobot, args: serde_json::Value) -> serde_json::Value {
    let sid = args["sid"].as_str().map(str::to_string);
    let answer = jojobot
        .call("capture", args)
        .await
        .expect("capture answers");
    let answer = jojobot
        .finish_answer(
            answer,
            &jojobot.call_context(sid.as_deref(), "capture", false),
        )
        .await;
    json_of(&answer)
}

/// Two entries, each naming its own thing in words, under one `sets`.
async fn batch_naming_two_things(jojobot: &Jojobot) -> serde_json::Value {
    capture_delivered(
        jojobot,
        with_args(
            capture_args("list:homer-chores", ""),
            json!({"provenance": "testimony","sets": {"runs_out": "2027-03-01"},"entries": ([
                    "The furnace's service is due in March",
                    "The kettle is descaled in March",
                ]
                .into_iter()
                .map(|text| text.to_string())
                .collect::<Vec<_>>())}),
        ),
    )
    .await
}

/// The receipt lists both things and its sentence names each of them.
fn says_both_missed(receipt: &serde_json::Value) {
    assert_eq!(
        receipt["a_named_thing_did_not_receive_them"],
        serde_json::json!(["thing:the-furnace", "thing:kettle"]),
        "{receipt}"
    );
    let said = receipt["keys_missed_note"]
        .as_str()
        .unwrap_or_else(|| panic!("the sentence ships: {receipt}"));
    assert!(said.contains("thing:the-furnace"), "{said}");
    assert!(said.contains("thing:kettle"), "{said}");
}

/// **A batch joins the sentence of each item**, and a session that was told it
/// once is handed the things alone.
#[tokio::test]
async fn a_batch_says_what_each_item_named_and_missed_once_a_session() {
    let jojobot = handler();
    for thing in ["list:homer-chores", "thing:the-furnace", "thing:kettle"] {
        ensure(&jojobot, thing).await;
    }
    let first = batch_naming_two_things(&jojobot).await;
    says_both_missed(&first);

    let later = batch_naming_two_things(&jojobot).await;
    assert_eq!(
        later["a_named_thing_did_not_receive_them"],
        serde_json::json!(["thing:the-furnace", "thing:kettle"]),
        "{later}"
    );
    assert!(later.get("keys_missed_note").is_none(), "{later}");
}

/// The lesson the product tells for a note that names `handle`.
fn lesson_of(jojobot: &Jojobot, handle: &str) -> String {
    let held = jojobot.reads.scan_entity(&EntityId::person(handle));
    let entity = held.unwrap().unwrap().entity.unwrap();
    let badge = entity.badge.unwrap();
    crate::teaching::ledger_key(super::super::possible_subject::NOTED_DOMAIN, &badge)
}

/// Two people, a list, and a session past its first-contact teaching, which is outside the
/// budget and crowds a suggestion out of a receipt.
async fn two_people_and_a_list() -> Jojobot {
    let jojobot = handler();
    ensure(&jojobot, "list:homer-chores").await;
    ensure(&jojobot, "person:marge").await;
    ensure(&jojobot, "person:lisa").await;
    capture_delivered(&jojobot, capture_args("person:marge", "plays go")).await;
    jojobot
}

/// One batch of two entries, the first naming marge and the second lisa.
async fn a_batch_naming_both(jojobot: &Jojobot) -> serde_json::Value {
    let entries = json!({"provenance": "testimony","entries": ["call marge", "email lisa"]});
    let args = with_args(capture_args("list:homer-chores", ""), entries);
    capture_delivered(jojobot, args).await
}

/// **Two answers at one moment name a thing in common: the second goes without its note, and
/// nothing of it is kept**, so the next write names what only the second would have named.
///
/// Both notes are made before either answer is told, so both start from the same lessons.
#[tokio::test]
async fn a_note_that_shares_a_thing_with_one_being_told_is_left_whole_for_later() {
    let jojobot = two_people_and_a_list().await;
    let caller = jojobot.caller(Some(TEST_SID)).unwrap().unwrap();
    let marge = lesson_of(&jojobot, "person:marge");
    let lisa = lesson_of(&jojobot, "person:lisa");
    let call = jojobot.call_context(Some(TEST_SID), "capture", false);
    let answer = |things: &[(&str, &str)]| {
        Answer::new(json!({"list": "list:homer-chores"}), Vec::new()).with_layers([note_of(things)])
    };
    let alone = answer(&[("person:marge", &marge)]);
    let both = answer(&[("person:marge", &marge), ("person:lisa", &lisa)]);

    let (first, second) = tokio::join!(
        jojobot.answered(alone, &call),
        jojobot.answered(both, &call),
    );

    let note = first["possible_subject_note"].as_str().expect("the note");
    assert!(note.contains("person:marge"), "{note}");
    assert!(second.get("possible_subject_note").is_none(), "{second}");
    assert!(!jojobot.untaught(&marge, &caller).await);
    assert!(jojobot.untaught(&lisa, &caller).await, "{second}");

    let next = a_batch_naming_both(&jojobot).await;
    let note = next["possible_subject_note"].as_str().expect("the note");
    assert!(note.contains("person:lisa"), "{note}");
    assert!(!note.contains("person:marge"), "{note}");
}

/// **A thing the run was told of is left out of a batch's note**, and the things nobody was
/// told of are named and kept as told.
#[tokio::test]
async fn a_batch_leaves_out_the_thing_the_run_was_told_of() {
    let jojobot = two_people_and_a_list().await;
    let caller = jojobot.caller(Some(TEST_SID)).unwrap().unwrap();
    let lisa = lesson_of(&jojobot, "person:lisa");
    let marge = lesson_of(&jojobot, "person:marge");
    assert!(jojobot.first_contact(&marge, &caller).await);

    let batch = a_batch_naming_both(&jojobot).await;

    let note = batch["possible_subject_note"].as_str().expect("the note");
    assert!(note.contains("person:lisa"), "{note}");
    assert!(!note.contains("person:marge"), "{note}");
    assert!(!jojobot.untaught(&lisa, &caller).await);
}
