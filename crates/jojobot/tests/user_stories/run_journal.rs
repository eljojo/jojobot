//! "What can change in the record of my own run, and what stays as it was?"
//!
//! A run writes entries and keeps one focus line. A refused call changes
//! neither. A rewrite reaches the newest entry the run wrote itself, and no
//! line jojobot wrote and no entry of another run.

use serde_json::{Value, json};

use super::dsl::{Session, Story};

/// The run `run`, as `recall` serves it to `reader` with its chronology.
async fn run_record(reader: &Session, run: &str) -> Value {
    let read = reader
        .call(
            "recall",
            json!({"subject": format!("session:{run}"), "prose": true}),
        )
        .await
        .json();
    read["objects"][0].clone()
}

/// The entries of the run's chronology, oldest first.
async fn entries(reader: &Session, run: &str) -> Vec<String> {
    let record = run_record(reader, run).await;
    record["prose"]
        .as_str()
        .unwrap_or_else(|| panic!("a run answers with its chronology: {record}"))
        .split("\n\n")
        .map(str::to_string)
        .collect()
}

#[tokio::test]
async fn a_focus_stays_until_a_good_one_replaces_it() {
    let (_story, s) = Story::begin_with_session("bot:gamma").await;
    s.call(
        "journal",
        json!({"entry": "found the leak", "focus": "the damper"}),
    )
    .await;

    // ── an entry with no focus leaves the focus alone ───────────────────────
    s.journal("still looking").await;
    assert_eq!(run_record(&s, s.run()).await["name"], "the damper");

    // ── a focus that is too long, or marked up, writes nothing at all ───────
    for focus in ["x".repeat(201), "the `flue`".to_string()] {
        s.refused("journal", json!({"entry": "not kept", "focus": focus}))
            .await
            .says("\"wrote\":false");
        assert_eq!(
            entries(&s, s.run()).await,
            ["found the leak", "still looking"]
        );
        assert_eq!(run_record(&s, s.run()).await["name"], "the damper");
    }

    // The positive beside the refusal: one character shorter is taken.
    let longest = "x".repeat(200);
    s.call("journal", json!({"entry": "a long look", "focus": longest}))
        .await;
    assert_eq!(run_record(&s, s.run()).await["name"], longest.as_str());
}

#[tokio::test]
async fn a_rewrite_reaches_the_newest_entry_of_its_own_run_and_no_other() {
    let (story, setup) = Story::begin_with_session("bot:otto").await;
    setup.add("bot:gamma", "Gamma").await;
    let first = story.as_bot("bot:gamma").await;
    let second = story.as_bot("bot:gamma").await;
    first.journal("opened the flue").await;
    first.journal("swept it").await;
    second.journal("oiled the hinge").await;

    first
        .call("amend_journal", json!({"entry": "swept it twice"}))
        .await;
    assert_eq!(
        entries(&first, first.run()).await,
        ["opened the flue", "swept it twice"]
    );
    assert_eq!(entries(&first, second.run()).await, ["oiled the hinge"]);

    // ── a run that wrote nothing has nothing to rewrite ─────────────────────
    let third = story.as_bot("bot:gamma").await;
    third
        .refused("amend_journal", json!({"entry": "not mine"}))
        .await
        .says("\"wrote\":false");
    assert_eq!(
        entries(&first, first.run()).await,
        ["opened the flue", "swept it twice"]
    );
    assert_eq!(entries(&first, second.run()).await, ["oiled the hinge"]);
}

#[tokio::test]
async fn a_blank_rewrite_is_refused_and_a_good_one_is_still_there_after_a_restart() {
    let (story, s) = Story::begin_with_session("bot:gamma").await;
    s.journal("plan A").await;

    s.refused("amend_journal", json!({"entry": "  "}))
        .await
        .says("\"wrote\":false");
    assert_eq!(entries(&s, s.run()).await, ["plan A"]);

    s.call("amend_journal", json!({"entry": "plan B"})).await;
    let run = s.run().to_string();
    let restarted = story.restarted().await;
    let reader = restarted.as_bot("bot:gamma").await;
    assert_eq!(entries(&reader, &run).await, ["plan B"]);
}

#[tokio::test]
async fn after_a_compaction_the_run_rewrites_its_own_entry_and_the_mark_stays() {
    let (_story, s) = Story::begin_with_session("bot:gamma").await;
    s.journal("plan A").await;
    s.call("start_here", json!({"compacted": true, "brief": true}))
        .await;
    let before = entries(&s, s.run()).await;
    assert_eq!(before.len(), 2, "the entry and the mark: {before:?}");
    assert!(before[1].contains("compacted"), "{before:?}");

    s.call("amend_journal", json!({"entry": "plan B"})).await;
    assert_eq!(
        entries(&s, s.run()).await,
        ["plan B".to_string(), before[1].clone()]
    );
}

#[tokio::test]
async fn a_compaction_reported_before_any_write_leaves_a_record_with_only_the_mark() {
    let (_story, s) = Story::begin_with_session("bot:gamma").await;
    s.call("start_here", json!({"compacted": true, "brief": true}))
        .await;

    let marked = entries(&s, s.run()).await;
    assert_eq!(marked.len(), 1, "{marked:?}");
    assert!(marked[0].contains("compacted"), "{marked:?}");
    // The mark is jojobot's line, so the run has nothing of its own to rewrite.
    s.refused("amend_journal", json!({"entry": "plan B"}))
        .await
        .says("\"wrote\":false");
    assert_eq!(entries(&s, s.run()).await, marked);
}
