//! "Why can I not start this? Show me the picture, or say what you left out."
//!
//! The picture of unfinished work under one piece takes the room the rest of the
//! answer leaves. A long note on the piece takes that room away step by step.

use serde_json::{Value, json};

use super::dsl::Story;

const UNDER: usize = 24;
const CEILING: usize = 28_000;

/// **Whatever the room, the answer fits and says what it left out.** The picture
/// comes whole, then with fewer nodes, then not at all. With fewer nodes, every
/// piece of work is shown or listed as unread. With none, the answer counts the
/// pieces of work and what finishing this one unblocks.
#[tokio::test]
async fn a_picture_with_little_room_says_what_it_left_out() {
    let (_story, s) = Story::begin_with_session("bot:gamma").await;
    let work = |slug: &str, sets: Value| {
        json!({"kind": "work", "handle": slug, "name": slug, "source": "user-named",
               "parent": "project:atlas", "sets": sets})
    };
    s.add("project:atlas", "Atlas").await;
    let under: Vec<String> = (0..UNDER)
        .map(|n| format!("one-long-piece-of-work-number-{n}"))
        .collect();
    for slug in &under {
        s.call("add_entity", work(slug, json!({"status": "next"})))
            .await;
    }
    let needs: Vec<String> = under.iter().map(|slug| format!("work:{slug}")).collect();
    s.call(
        "add_entity",
        work(
            "alpha",
            json!({"status": "next", "depends_on": needs.join(", ")}),
        ),
    )
    .await;
    for slug in ["omega", "sigma"] {
        s.call(
            "add_entity",
            work(slug, json!({"status": "next", "depends_on": "work:alpha"})),
        )
        .await;
    }

    let (mut whole, mut trimmed, mut counted) = (false, false, false);
    let mut seen = Vec::new();
    let (mut step, mut piece) = (0, 500);
    while step < 200 && !(trimmed && counted) {
        let told = s
            .refusal_body(
                "capture",
                json!({"subject": "work:alpha", "content": "n", "provenance": "testimony",
                       "sets": {format!("p{step}"): "n".repeat(piece)}}),
            )
            .await;
        if told["status"] == "blocked" {
            // What is left takes only a smaller piece.
            assert_eq!(told["refusal_code"], "ClaimTooLarge", "{told}");
            if piece <= 20 {
                panic!("full at {step}: {seen:#?} {told}");
            }
            piece /= 2;
        }
        step += 1;
        let answer = s
            .call(
                "recall",
                json!({"view": "ready", "subject": "work:alpha", "reship": true}),
            )
            .await;
        assert!(answer.raw().len() <= CEILING, "step {step}");
        let body = answer.json();
        let picture = &body["dependencies"];
        seen.push(format!(
            "{step} len {} nodes {:?} unread {} left {}",
            answer.raw().len(),
            picture["nodes"].as_array().map(Vec::len),
            picture["unread"]["count"],
            picture["left_out"]
        ));
        if picture.is_null() {
            continue;
        }
        if let Some(nodes) = picture["nodes"].as_array() {
            let count = picture["unread"]["count"].as_u64().unwrap_or(0) as usize;
            let listed = picture["unread"]["handles"].as_array().map_or(0, Vec::len);
            assert_eq!(listed, count, "every unread piece is named: {picture}");
            assert_eq!(nodes.len() + count, UNDER + 1, "{picture}");
            whole |= nodes.len() == UNDER + 1;
            trimmed |= nodes.len() < UNDER + 1;
        }
        if picture.get("left_out").is_some() {
            assert!(picture.get("nodes").is_none(), "{picture}");
            // The pieces of work in the picture: this one and what it needs.
            assert_eq!(picture["left_out"]["count"], UNDER + 1, "{picture}");
            assert_eq!(picture["left_out"]["unblocks"], 2, "{picture}");
            counted = true;
        }
    }
    assert!(whole, "no answer had the whole picture: {seen:#?}");
    assert!(trimmed, "no room trimmed the picture: {seen:#?}");
    assert!(counted, "no room left the picture out: {seen:#?}");
}
