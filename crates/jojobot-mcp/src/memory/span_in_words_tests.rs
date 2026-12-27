use super::*;
use crate::harness::with_args;
use crate::harness::*;
use crate::memory::span_in_words::names_a_span;
use crate::memory::testing::*;
use serde_json::json;

const SPAN_WORDS: &str = "Started the course: six Tuesday evenings, 6 October to 10 November 2026";

async fn capture_on_project(jojobot: &Jojobot, args: serde_json::Value) -> serde_json::Value {
    ensure(jojobot, "project:backyard-shed").await;
    let sid = args["sid"].as_str().map(str::to_string);
    let answer = jojobot.call("capture", args).await.expect("capture ok");
    let receipt = delivered(jojobot, answer, sid.as_deref(), "capture").await;
    assert!(
        receipt["address"].is_string(),
        "the capture must land: {receipt}"
    );
    receipt
}

fn taught(receipt: &serde_json::Value) -> bool {
    receipt["teaching"].as_array().is_some_and(|lines| {
        lines.iter().any(|line| {
            line.as_str()
                .is_some_and(|t| t.contains("happened_through"))
        })
    })
}

/// **A span written as text is told where a span goes**, on the project write the
/// vault run made. The project-work offer beside it names neither key.
#[tokio::test]
async fn a_span_written_as_text_is_taught_the_span_keys() {
    let jojobot = handler();
    let receipt =
        capture_on_project(&jojobot, capture_args("project:backyard-shed", SPAN_WORDS)).await;
    assert!(taught(&receipt), "{receipt}");
}

/// **A single date is not a span**, and neither are two days joined by "and".
#[tokio::test]
async fn a_single_date_or_two_days_joined_by_and_are_not_taught() {
    let jojobot = handler();
    let single = capture_on_project(
        &jojobot,
        capture_args(
            "project:backyard-shed",
            "The inspection is on 6 October 2026",
        ),
    )
    .await;
    assert!(!taught(&single), "{single}");
    let two_days = capture_on_project(
        &jojobot,
        capture_args(
            "project:backyard-shed",
            "Visits are on 6 October and again on 13 October",
        ),
    )
    .await;
    assert!(!taught(&two_days), "{two_days}");
}

/// **A write that sent the span keys is not taught them.**
#[tokio::test]
async fn a_write_that_sent_the_span_keys_is_not_taught() {
    let jojobot = handler();
    let receipt = capture_on_project(
        &jojobot,
        with_args(
            capture_args("project:backyard-shed", SPAN_WORDS),
            json!({"happened_at": "2026-10-06","happened_through": "2026-11-10"}),
        ),
    )
    .await;
    assert!(!taught(&receipt), "{receipt}");
}

/// **The line is said once a session**, and a numeric span is read too.
#[tokio::test]
async fn the_line_is_said_once_and_a_numeric_span_is_read() {
    let jojobot = handler();
    let first = capture_on_project(
        &jojobot,
        capture_args("project:backyard-shed", "Open 2026-10-06 to 2026-11-10"),
    )
    .await;
    assert!(taught(&first), "{first}");
    let second =
        capture_on_project(&jojobot, capture_args("project:backyard-shed", SPAN_WORDS)).await;
    assert!(!taught(&second), "{second}");
}

/// **A write that gave no span does not spend the session's one line**: a single
/// date first, a span second, and the span is still taught.
#[tokio::test]
async fn a_write_with_no_span_leaves_the_line_for_the_next_one() {
    let jojobot = handler();
    let single = capture_on_project(
        &jojobot,
        capture_args("project:backyard-shed", "Inspection on 6 October 2026"),
    )
    .await;
    assert!(!taught(&single), "{single}");
    let span =
        capture_on_project(&jojobot, capture_args("project:backyard-shed", SPAN_WORDS)).await;
    assert!(taught(&span), "{span}");
}

/// A start day suppresses the pair. An end without a start is refused before teaching.
#[tokio::test]
async fn a_write_that_sent_one_span_key_is_not_taught() {
    let jojobot = handler();
    let receipt = capture_on_project(
        &jojobot,
        with_args(
            capture_args("project:backyard-shed", SPAN_WORDS),
            json!({"happened_at": "2026-10-06"}),
        ),
    )
    .await;
    assert!(!taught(&receipt), "{receipt}");
}

#[test]
fn the_reader_takes_the_ways_a_span_is_written() {
    for yes in [
        "6 October to 10 November",
        "October 6 through November 10",
        "6th October - 10th November 2026",
        "2026-10-06 until 2026-11-10",
        "6 October 2026 to 10 November 2026",
        "6 Oct \u{2013} 10 Nov",
    ] {
        assert!(names_a_span(yes), "{yes}");
    }
    for no in [
        "6 October 2026",
        "6 October and 10 November",
        "From 6 October, then 10 November",
        "Room 6 to 10 is free",
        "in October 2026",
        "You may 6 to 10 November",
    ] {
        assert!(!names_a_span(no), "{no}");
    }
}

#[test]
fn the_reader_takes_may_only_capitalised_and_other_months_in_any_case() {
    for (text, span) in [
        ("May 6 to 10 November", true),
        ("6 May thru 10 November", true),
        ("6 may to 10 November", false),
        ("MAY 6 to 10 November", false),
        ("6 OCTOBER To 10 NOVEMBER", true),
        ("Sept 6 to Sept 10", false),
    ] {
        assert_eq!(names_a_span(text), span, "{text}");
    }
}

#[test]
fn the_reader_reads_past_repeated_punctuation_and_wider_characters() {
    for text in [
        "6 October -- 10 November",
        "6 October \u{2014} 10 November",
        "6 October,, to... 10 November",
        "Caf\u{e9} \u{754c}: 6 October until 10 November",
        "\u{754c} 6 October to 10 November",
    ] {
        assert!(names_a_span(text), "{text}");
    }
}
