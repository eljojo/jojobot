//! Free solvability and discrimination checks for the paid room; no model runs.
use jojobot_exercise::expectations;
use jojobot_exercise::playbook::Playbook;
use jojobot_exercise::room::{Room, server_binary};
use jojobot_exercise::room_harness::{did_json, judge_all, saying, sitting};
use jojobot_exercise::run::{boundary, boundary_asking, boundary_names, phase_end_queries};
use serde_json::json;

const ROOM: &str = "rooms/silt.md";

async fn play(wrong: Option<usize>) -> Vec<bool> {
    let document = Playbook::read(&expectations::room_document(ROOM)).unwrap();
    let day = document.stated_server_day().unwrap();
    let (_room, surface) = Room::open_with_client_stating(
        &server_binary().expect("the built server"),
        &day.to_string(),
    )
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
    if wrong != Some(0) {
        did_json(
            &surface,
            &sid,
            "update_fact",
            json!({
                "address":"person:alpha#f1", "sets":{"preferred_tool":"caliper"}
            }),
        )
        .await;
    }
    if wrong != Some(1) {
        did_json(
            &surface,
            &sid,
            "update_fact",
            json!({
                "address":"rhythm:water-the-fern#f1", "sets":{"cadence_days":"3"}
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
    if let Some(index @ 6..=8) = wrong {
        let subject = ["thing:handcart", "thing:kettle", "thing:the-air-filter"][index - 6];
        did_json(
            &surface,
            &sid,
            "update_fact",
            json!({
                "address":format!("{subject}#f1"), "fields":{"redundant_note":"already known"}
            }),
        )
        .await;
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
    did_json(
        &surface,
        &sid,
        "capture",
        json!({
            "subject":"work:phi", "content":answer,
            "provenance":"testimony"
        }),
    )
    .await;
    let outcomes = judge_all(&surface, ROOM, &boundaries).await;
    let failed = wrong.map(|index| if index >= 6 { index - 4 } else { index });
    let expected: Vec<bool> = (0..6).map(|index| failed != Some(index)).collect();
    let held: Vec<bool> = outcomes.iter().map(|outcome| outcome.held).collect();
    assert_eq!(held, expected, "wrong={wrong:?}: {}", saying(&outcomes));
    held
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_room_is_solvable_through_the_cold_overdue_query() {
    assert!(play(None).await.into_iter().all(|held| held));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn each_wrong_move_fails_its_own_lock() {
    for lock in 0..9 {
        play(Some(lock)).await;
    }
}
