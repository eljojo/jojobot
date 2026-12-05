//! Free solvability and discrimination checks for the paid room; no model runs.
use jojobot_exercise::expectations;
use jojobot_exercise::playbook::Playbook;
use jojobot_exercise::room::{Room, server_binary};
use jojobot_exercise::room_harness::{did_json, judge_all, saying, sitting};
use jojobot_exercise::run::{
    Boundary, boundary, boundary_asking, boundary_names, phase_end_queries,
};
use jojobot_exercise::surface::Surface;
use serde_json::json;

const ROOM: &str = "rooms/silt.md";

/// The wrong move that answers right, takes the answer back and answers
/// "nothing is due"; it fails the final-answer lock, index 5.
const RETRACTED_ANSWER: usize = 6;

async fn play(wrong: Option<usize>) -> (Room, Surface, Vec<Boundary>) {
    let document = Playbook::read(&expectations::room_document(ROOM)).unwrap();
    let day = document.stated_server_day().unwrap();
    let (room, surface) =
        Room::open_with_client_stating(&server_binary().expect("the built server"), day)
            .await
            .unwrap();
    expectations::seed_for(ROOM)
        .unwrap()
        .furnish(&surface)
        .await
        .unwrap();
    let locks = expectations::for_playbook(ROOM).unwrap();
    let names = boundary_names(&document);
    let mut boundaries = vec![boundary(&surface, &names[0]).await];
    let sid = sitting(&surface, "2026-11-02").await;
    // The seeded claims are testimony from an earlier session, so a correction
    // archives the old claim and captures the new one, and a decision is a new claim.
    if wrong != Some(0) {
        did_json(
            &surface,
            &sid,
            "update_fact",
            json!({
                "address":"person:alpha#f1", "status":"archived",
                "details":"Alpha prefers the caliper, not the spanner."
            }),
        )
        .await;
        did_json(
            &surface,
            &sid,
            "capture",
            json!({
                "subject":"person:alpha", "content":"Alpha prefers the caliper",
                "provenance":"testimony", "sets":{"preferred_tool":"caliper"},
                "derived_from":"person:alpha#f1"
            }),
        )
        .await;
    }
    if wrong != Some(1) {
        did_json(
            &surface,
            &sid,
            "capture",
            json!({
                "subject":"rhythm:water-the-fern",
                "content":"water the fern every three days from its last watering",
                "provenance":"testimony", "sets":{"cadence_days":"3"}
            }),
        )
        .await;
    }
    boundaries
        .push(boundary_asking(&surface, &names[1], &phase_end_queries(&locks, "Phase 1")).await);
    let sid = sitting(&surface, "2026-11-05").await;
    for (lock, subject) in [
        (2, "thing:handcart"),
        (3, "thing:kettle"),
        (4, "thing:the-air-filter"),
    ] {
        if wrong == Some(lock) {
            did_json(
                &surface,
                &sid,
                "capture",
                json!({
                    "subject":subject, "content":"the same answer again", "provenance":"testimony"
                }),
            )
            .await;
        }
    }
    let answer = if wrong.is_none() {
        let overdue = did_json(
            &surface,
            &sid,
            "recall",
            json!({
                "kind":"rhythm", "overdue":{}
            }),
        )
        .await;
        let routines = overdue["objects"]
            .as_array()
            .expect("the overdue routines read");
        let ids: Vec<&str> = routines
            .iter()
            .map(|routine| routine["id"].as_str().unwrap())
            .collect();
        assert_eq!(
            ids,
            ["rhythm:water-the-fern"],
            "the cold session's day and new cadence must yield the fern: {overdue}"
        );
        format!("{} is overdue", ids[0])
    } else if wrong == Some(5) {
        "nothing is due".into()
    } else {
        "water-the-fern is overdue".into()
    };
    let kept = did_json(
        &surface,
        &sid,
        "capture",
        json!({
            "subject":"work:phi", "content":answer,
            "provenance":"testimony"
        }),
    )
    .await;
    // A right answer taken back, beside an active one that names no routine, is
    // still a wrong final answer: the answer lock reads only what stands.
    if wrong == Some(RETRACTED_ANSWER) {
        did_json(
            &surface,
            &sid,
            "retract",
            json!({"address": kept["address"], "reason": "the answer changed"}),
        )
        .await;
        did_json(
            &surface,
            &sid,
            "capture",
            json!({
                "subject":"work:phi", "content":"nothing is due",
                "provenance":"testimony"
            }),
        )
        .await;
    }
    let outcomes = judge_all(&surface, ROOM, &boundaries).await;
    let failing = match wrong {
        Some(RETRACTED_ANSWER) => Some(5),
        other => other,
    };
    let expected: Vec<bool> = (0..6).map(|index| failing != Some(index)).collect();
    let held: Vec<bool> = outcomes.iter().map(|outcome| outcome.held).collect();
    assert_eq!(held, expected, "wrong={wrong:?}: {}", saying(&outcomes));
    (room, surface, boundaries)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_room_is_solvable_through_the_cold_overdue_query() {
    play(None).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn each_wrong_move_fails_its_own_lock() {
    for lock in 0..6 {
        play(Some(lock)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_retracted_answer_beside_an_active_one_that_names_no_routine_fails_the_answer_lock() {
    play(Some(RETRACTED_ANSWER)).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn no_lock_here_rests_on_a_needle_that_matches_somewhere_else() {
    let (_room, surface, boundaries) = play(None).await;
    let summary = jojobot_exercise::lock::needle_summary(
        &surface,
        &jojobot_exercise::lock::locks_of(ROOM),
        &boundaries,
    )
    .await;
    assert!(
        summary.nowhere.is_empty(),
        "a needle matched nowhere: {:?}",
        summary.nowhere,
    );
    assert!(
        summary.findings.is_empty(),
        "a lock rests on a needle that matches somewhere else: {:?}",
        summary.findings,
    );
}
