use super::*;
use crate::harness::with_args;
use serde_json::json;

use jojobot_domain::memory::types::{DeclaredType, Field, ValueType};

/// **A call naming no kind judges each object by its own kind's type, and counts what a
/// kind without a licence left out.** The world declares a date for `due` on the type of
/// `place` and on no other kind. A call that names no kind and asks `due < 2026-10-15`
/// matches the place and leaves the person out, and says so by kind with the
/// declaration that would keep it. **Paired with the licensed half in the same answer**:
/// the place is listed beside the count, so a count that dropped the match would fail.
///
/// A caller cannot declare a type named for a kind (a shipped type is closed to callers),
/// so the world is declared as the build declares it.
#[tokio::test]
async fn a_call_naming_no_kind_counts_what_a_kind_without_a_licence_left_out() {
    let jojobot = crate::harness::handler_declaring(&[DeclaredType::new(
        "place",
        vec![Field::new("due", ValueType::Date)],
    )]);
    let sid = writing_as(&jojobot);
    for handle in ["place:daredevil-gorge", "person:milhouse"] {
        ensure(&jojobot, handle).await;
        capture_ok(
            &jojobot,
            with_args(
                capture_args(handle, "due long ago"),
                json!({"sid": sid.clone(),"sets": {"due": "2026-10-01"}}),
            ),
        )
        .await;
    }

    let answer = recall_json(
        &jojobot,
        json!({"sid": sid.clone(),"where": "due < 2026-10-15"}),
    )
    .await;

    let place = listed_object(&answer, "place:daredevil-gorge");
    assert_eq!(place["fields"]["due"], "2026-10-01", "{answer}");
    let left_out = &answer["left_out_unlicensed"];
    assert_eq!(left_out[0]["kind"], "person", "{answer}");
    assert_eq!(left_out[0]["count"], 1, "{answer}");
    assert!(
        left_out[0]["because"]
            .as_str()
            .is_some_and(|because| because.contains("declare_type")),
        "the count names the declaration that would keep it: {answer}"
    );
}

/// **An answer of one thing read in parts counts what a kind without a licence left out.**
/// One place matches and its claims are asked for, so the answer is read by its records.
#[tokio::test]
async fn an_answer_of_one_thing_counts_what_a_kind_without_a_licence_left_out() {
    let jojobot = crate::harness::handler_declaring(&[DeclaredType::new(
        "place",
        vec![Field::new("due", ValueType::Date)],
    )]);
    let sid = writing_as(&jojobot);
    for handle in ["place:daredevil-gorge", "person:milhouse"] {
        ensure(&jojobot, handle).await;
        capture_ok(
            &jojobot,
            with_args(
                capture_args(handle, "due long ago"),
                json!({"sid": sid.clone(),"sets": {"due": "2026-10-01"}}),
            ),
        )
        .await;
    }

    let answer = recall_json(
        &jojobot,
        json!({"sid": sid.clone(),"where": "due < 2026-10-15","facts": true}),
    )
    .await;

    assert!(
        listed_object(&answer, "place:daredevil-gorge")["facts"].is_array(),
        "{answer}"
    );
    let left_out = &answer["left_out_unlicensed"];
    assert_eq!(left_out[0]["kind"], "person", "{answer}");
    assert_eq!(left_out[0]["count"], 1, "{answer}");
}

/// **A walk's `keeping` counts what a kind without a licence dropped, as a `where` does.**
/// The things that name `person:milhouse` as their owner are reached inbound; the one whose
/// kind licenses a date on `due` is kept, and the one whose kind does not is left out and
/// counted by kind. Paired in the same answer, so a walk that dropped both would fail.
#[tokio::test]
async fn a_walks_keeping_counts_what_a_kind_without_a_licence_dropped() {
    let jojobot = crate::harness::handler_declaring(&[DeclaredType::new(
        "place",
        vec![Field::new("due", ValueType::Date)],
    )]);
    let sid = writing_as(&jojobot);
    ensure(&jojobot, "person:milhouse").await;
    for handle in ["place:daredevil-gorge", "thing:sweep-the-porch"] {
        ensure(&jojobot, handle).await;
        capture_ok(
            &jojobot,
            with_args(capture_args(handle, "owned, due long ago"), json!({"sid": sid.clone(),"sets": {"due": "2026-10-01", "owner": "person:milhouse"}})),
        )
        .await;
    }

    let walked = recall_json(
        &jojobot,
        with_args(of_nothing(), json!({"sid": sid.clone(),"subject": "person:milhouse","follow": {"direction": "in","keeping": "due < 2026-10-15"}})),
    )
    .await;

    let kept = walked.to_string();
    assert!(kept.contains("place:daredevil-gorge"), "{walked}");
    assert!(
        !kept.contains("\"id\":\"thing:sweep-the-porch\""),
        "{walked}"
    );
    let left_out = &walked["left_out_unlicensed"];
    assert_eq!(left_out[0]["kind"], "thing", "{walked}");
    assert_eq!(left_out[0]["count"], 1, "{walked}");
}

/// **The browse's licence count is the same on every page.** Two people hold a date that
/// no declaration licenses for their kind. A page of one and a page past the end count
/// both, as the whole answer does.
#[tokio::test]
async fn the_licence_count_is_the_same_on_every_page() {
    let jojobot = crate::harness::handler_declaring(&[DeclaredType::new(
        "place",
        vec![Field::new("due", ValueType::Date)],
    )]);
    let sid = writing_as(&jojobot);
    for handle in ["place:daredevil-gorge", "person:milhouse", "person:bart"] {
        ensure(&jojobot, handle).await;
        capture_ok(
            &jojobot,
            with_args(
                capture_args(handle, "due long ago"),
                json!({"sid": sid.clone(),"sets": {"due": "2026-10-01"}}),
            ),
        )
        .await;
    }

    for page in [json!({}), json!({"limit": 1}), json!({"offset": 50})] {
        let mut call = json!({"sid": sid.clone(),"where": "due < 2026-10-15"});
        for (key, value) in page.as_object().expect("a page is an object") {
            call[key] = value.clone();
        }
        let answer = recall_json(&jojobot, call).await;
        let left_out = &answer["left_out_unlicensed"];
        assert_eq!(left_out[0]["kind"], "person", "{page}: {answer}");
        assert_eq!(left_out[0]["count"], 2, "{page}: {answer}");
    }
}

/// **A walk's licence count is of distinct things.** One thing is owned by two people and
/// a second by one of them. Both roots reach the first, and the count is two things, not
/// three arrivals.
#[tokio::test]
async fn a_walks_licence_count_takes_a_thing_two_roots_reach_once() {
    let jojobot = crate::harness::handler_declaring(&[DeclaredType::new(
        "place",
        vec![Field::new("due", ValueType::Date)],
    )]);
    let sid = writing_as(&jojobot);
    for person in ["person:milhouse", "person:bart"] {
        ensure(&jojobot, person).await;
    }
    for (handle, owner) in [
        ("thing:epsilon", "person:milhouse,person:bart"),
        ("thing:sweep-the-porch", "person:bart"),
    ] {
        ensure(&jojobot, handle).await;
        capture_ok(
            &jojobot,
            with_args(
                capture_args(handle, "owned, due long ago"),
                json!({"sid": sid.clone(),"sets": {"due": "2026-10-01", "owner": owner}}),
            ),
        )
        .await;
    }

    let walked = recall_json(
        &jojobot,
        json!({"sid": sid.clone(),"kind": "person","follow": {"direction": "in","keeping": "due < 2026-10-15"}}),
    )
    .await;

    let left_out = &walked["left_out_unlicensed"];
    assert_eq!(left_out[0]["kind"], "thing", "{walked}");
    assert_eq!(left_out[0]["count"], 2, "{walked}");
}
