//! "What is next, and what is waiting on whom?"
//!
//! A bot's own work lives in jojobot on keys the software ships, so no bot
//! invents its own. A session that was told nothing asks what is next and what
//! waits on whom, and gets both from the keys on the work: the status says
//! where a piece of work stands, `waiting_on` says whose move it is, and
//! `depends_on` lists what stands behind what — a record is found from every
//! item in that list, not only the first. A project may add columns of its own
//! beside the five, and the work filed under it moves through those.

use serde_json::json;

use super::dsl::Story;

#[tokio::test]
async fn a_cold_session_finds_what_is_next_and_what_waits_on_whom_from_the_keys() {
    let (story, s) = Story::begin_with_session("bot:otto").await;

    s.add("project:atlas", "Atlas").await;
    s.add_under("project:atlas", "work:phi", "Phi").await;
    s.add("work:sigma", "Sigma").await;
    s.add("person:ned-flanders", "Ned").await;

    s.event_with(
        "work:phi",
        "the next piece, ready to start",
        json!({"status": "next"}),
        &[],
    )
    .await;
    s.event_with(
        "work:sigma",
        "cannot start until sign-off, and needs two others first",
        json!({
            "status": "waiting", "waiting_on": "person:ned-flanders",
        }),
        &[],
    )
    .await;
    // ── a cold session, told nothing, asks ──────────────────────────────────
    let cold = story.as_bot("bot:assistant").await;

    let next = cold
        .shape(
            "what is next",
            json!({"kind": "work", "fields": [{"key": "status", "value": "next"}]}),
        )
        .await;
    next.says("work:phi");
    next.never_selects("work:sigma");

    let waiting = cold
        .shape(
            "what is waiting, and on whom",
            json!({"kind": "work", "fields": [{"key": "waiting_on"}]}),
        )
        .await;
    waiting.says("work:sigma");
    waiting.says("person:ned-flanders");
    waiting.number("/count", 1);

    s.wrap("work laid down on the shipped keys").await;
}

/// "What is behind this?" — the question asked of a thing, with no key named.
///
/// `depends_on` lists what stands behind a piece of work, and a list that names
/// two things names both. A reader who walks IN from either one, or searches
/// for what points at it, finds the work, the same as the relation walk does by
/// the key's own name (decision log 374: a link is any field that names another
/// thing). In a list with an item that is not a handle, each item that is a
/// handle still links (rule 646): the work holding it is found from that one.
#[tokio::test]
async fn a_work_item_depending_on_two_things_is_found_from_each_of_them() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("work:phi", "Phi").await;
    s.add("work:sigma", "Sigma").await;
    s.add("work:first-mix", "First mix").await;
    s.add("work:loop-check-in", "Loop check-in").await;
    s.event_with(
        "work:first-mix",
        "waits on two things",
        json!({"depends_on": "work:phi, work:sigma"}),
        &[],
    )
    .await;
    s.event_with(
        "work:loop-check-in",
        "mentions one thing and something undecided",
        // An undeclared key: `depends_on` is declared to hold references, and
        // a write putting a non-handle in it is refused.
        json!({"see_also": "work:phi, not yet decided"}),
        &[],
    )
    .await;

    // ── an unscoped walk in, from each of the two ───────────────────────────
    for behind in ["work:phi", "work:sigma"] {
        s.call(
            "recall",
            json!({"subject": behind, "follow": {"direction": "in"}}),
        )
        .await
        .says("work:first-mix");
    }
    // …and the list with an item that is not a handle links the handle in it,
    // so the work holding it is found from the one thing it names.
    s.call(
        "recall",
        json!({"subject": "work:phi", "follow": {"direction": "in"}}),
    )
    .await
    .says("work:loop-check-in");

    // ── the search edge, by the other end of the list ───────────────────────
    s.call(
        "search",
        json!({"edge": {"object": "work:sigma", "shape": "connection"}}),
    )
    .await
    .says("work:first-mix");

    s.wrap("looked behind two things and found the work that waits on both")
        .await;
}

/// "The orientation said no write is ever blocked by a type, and the project
/// told me my status was outside its words." The essay a cold session reads says
/// which key a kind holds to a named set and where that set is extended, and the
/// session that follows the note the essay prepared it for ends with a write
/// that no longer needs one.
#[tokio::test]
async fn a_cold_session_taught_by_the_essay_follows_a_status_note_to_a_write_that_needs_none() {
    let story = Story::begin("bot:otto").await;

    // ── the session writes a status the project does not list ───────────────
    let s = story.session().await;
    s.add("project:atlas", "Atlas").await;
    let write = json!({
        "subject": "project:atlas", "content": "where it stands",
        "provenance": "testimony", "fields": {"status": "considering"},
    });
    let landed = s.call("capture", write.clone()).await;
    // The answer names the project that holds the list, as the essay said it would.
    landed.holds_at("/status_word_note", "project:atlas");
    landed.holds_at("/status_word_note", "columns");
    s.recall("project:atlas")
        .await
        .says("\"status\":\"considering\"");

    // ── it follows the note: columns on that project, then the same write ───
    s.event_with(
        "project:atlas",
        "the board's columns",
        json!({"columns": "considering, someday, next, now, waiting, done"}),
        &[],
    )
    .await;
    let quiet = s.call("capture", write).await.json();
    assert!(quiet.get("status_word_note").is_none(), "{quiet}");
}
