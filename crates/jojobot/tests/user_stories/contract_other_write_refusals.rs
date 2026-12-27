//! **A contract, not a story: what `put_document`, `set_charter`,
//! `declare_type`, `journal` and `amend_journal` refuse writes nothing.**
//!
//! Each case makes the call after the run has written once, and holds that the
//! log gains no event and the thing reads as before.

use serde_json::{Value, json};

use super::dsl::{Session, Story};

const MANUAL: &str = "# Fryer\n\nLight it at six.\n";

/// The call is refused and the log gains no event.
async fn writes_nothing(story: &Story, s: &Session, tool: &str, args: Value) -> Value {
    let before = story.log_events().await;
    let refusal = s.refused(tool, args.clone()).await.json();
    assert_eq!(
        story.log_events().await,
        before,
        "{tool} {args} was refused and wrote: {refusal}"
    );
    refusal
}

#[tokio::test]
async fn a_put_that_is_refused_writes_nothing() {
    let (story, s) = Story::begin_with_session("bot:gamma").await;
    s.add("document:homer", "Fryer manual").await;
    s.add("person:milhouse", "Milhouse").await;
    s.call(
        "put_document",
        json!({"document": "document:homer", "markdown": MANUAL}),
    )
    .await;
    let read = async || {
        s.call("read_document", json!({"document": "document:homer"}))
            .await
            .json()["markdown"]
            .clone()
    };
    assert_eq!(read().await, MANUAL);
    let first = s
        .call(
            "recall",
            json!({"subject": "document:homer", "facts": true}),
        )
        .await
        .json()["objects"][0]["facts"][0]["address"]
        .clone();
    let more = "## More\n\nText.\n";

    for args in [
        // Onto a document with sections and no `after`.
        json!({"document": "document:homer", "markdown": more}),
        // `after` names no section of this document.
        json!({"document": "document:homer", "markdown": more, "after": "document:homer#f999"}),
        // Both ways of writing, and neither.
        json!({"document": "document:homer", "markdown": more, "after": first,
               "restore_to": "2026-01-01"}),
        json!({"document": "document:homer"}),
        // Nothing to put.
        json!({"document": "document:homer", "markdown": "", "after": first}),
        // Not a document.
        json!({"document": "person:milhouse", "markdown": more}),
        // A handle in the words that names nothing, in the second section.
        json!({"document": "document:homer", "after": first,
               "markdown": "## Good\n\nText.\n\n## Bad\n\nAsk @person:nelson.\n"}),
        // An observation with no source.
        json!({"document": "document:homer", "markdown": more, "after": first,
               "provenance": "observation"}),
        json!({"document": "document:homer", "markdown": more, "after": first,
               "provenance": "hearsay"}),
        json!({"document": "document:homer", "markdown": more, "after": first,
               "recorded_at": "yesterday-ish"}),
    ] {
        writes_nothing(&story, &s, "put_document", args).await;
    }
    assert_eq!(read().await, MANUAL);

    // A document nobody made is not made by putting onto it.
    let missing = writes_nothing(
        &story,
        &s,
        "put_document",
        json!({"document": "document:sigma", "markdown": more}),
    )
    .await;
    assert!(missing.to_string().contains("add_entity"), "{missing}");
}

#[tokio::test]
async fn a_charter_that_is_refused_writes_nothing() {
    let (story, s) = Story::begin_with_session("bot:gamma").await;
    s.add("document:homer", "Fryer manual").await;
    s.journal("about to write charters").await;
    for bot in ["bot:sigma", "document:homer"] {
        writes_nothing(
            &story,
            &s,
            "set_charter",
            json!({"bot": bot, "prose": "Holds the plan."}),
        )
        .await;
    }
}

#[tokio::test]
async fn a_declaration_that_is_refused_declares_nothing() {
    let (story, s) = Story::begin_with_session("bot:gamma").await;
    s.add("thing:kettle", "Kettle").await;
    s.call(
        "capture",
        json!({"subject": "thing:kettle", "content": "three visits",
               "provenance": "testimony", "sets": {"visits": "3"}}),
    )
    .await;
    let tally = |field: Value| json!({"name": "tally", "fields": [field]});

    for args in [
        tally(json!({"key": "visits", "folds": "median"})),
        tally(json!({"key": "visits", "holds": "colour"})),
        tally(json!({"key": "visits", "holds": "reference:spaceship"})),
        tally(json!({"key": "visits", "holds": "date", "folds": "sum"})),
        tally(json!({"key": "subject"})),
        tally(json!({"key": "read_from"})),
        tally(json!({"key": "mood", "one_of": []})),
        tally(json!({"key": "mood", "one_of": ["calm", "calm"]})),
        tally(json!({"key": "mood", "one_of": ["calm,glad"]})),
        json!({"name": "  ", "fields": [{"key": "mood"}]}),
    ] {
        writes_nothing(&story, &s, "declare_type", args).await;
    }

    // The token a refusal hands out lifts nothing without a reason, and lifts
    // no declaration but the one it was handed for.
    let counting = tally(json!({"key": "visits", "holds": "number", "folds": "sum"}));
    let asked = writes_nothing(&story, &s, "declare_type", counting.clone()).await;
    let token = asked["how_to_proceed"]
        .as_str()
        .and_then(|advice| advice.split("override_token: \"").nth(1))
        .and_then(|rest| rest.split('"').next())
        .expect("the advice names the token")
        .to_string();
    let mut unreasoned = counting.clone();
    unreasoned["override_token"] = json!(token);
    writes_nothing(&story, &s, "declare_type", unreasoned).await;
    let mut other = json!({"name": "tally", "fields": [
        {"key": "visits", "holds": "number", "folds": "sum"},
        {"key": "mood"},
    ]});
    other["override_token"] = json!(token);
    other["override_reason"] = json!("the kettle really is a counter");
    writes_nothing(&story, &s, "declare_type", other).await;

    // No type of that name stands.
    let asked = s
        .refused("recall", json!({"answers_type": "tally"}))
        .await
        .json();
    assert!(asked.to_string().contains("tally"), "{asked}");
}

#[tokio::test]
async fn a_beat_that_is_refused_adds_no_entry_and_moves_no_focus() {
    let (story, s) = Story::begin_with_session("bot:gamma").await;
    s.add("person:milhouse", "Milhouse").await;
    s.call(
        "journal",
        json!({"entry": "lit the kiln", "focus": "watching the kiln"}),
    )
    .await;
    let run = async || {
        s.call(
            "recall",
            json!({"subject": format!("session:{}", s.run()), "prose": true, "reship": true}),
        )
        .await
        .json()["objects"][0]
            .clone()
    };
    let before = run().await;

    for args in [
        json!({"entry": "  "}),
        json!({"entry": "a beat", "focus": " "}),
        json!({"entry": "a beat", "focus": "two\nlines"}),
        json!({"entry": "a beat", "focus": "a `ticked` focus"}),
        json!({"entry": "a beat", "focus": "k".repeat(201)}),
        json!({"entry": "a beat", "working_on": "sigma"}),
        json!({"entry": "a beat", "working_on": "work:sigma"}),
    ] {
        writes_nothing(&story, &s, "journal", args).await;
    }
    writes_nothing(&story, &s, "amend_journal", json!({"entry": "  "})).await;
    assert_eq!(run().await, before);
}
