//! "The write said it failed. Can I send it again and have all of it?"
//!
//! **A call is one save, however much it writes.** One that failed left nothing, the same call
//! sent again under its `request_id` writes all of it, and a third send answers from the
//! receipt of the second.

use serde_json::json;

use super::dsl::{Answer, Story};

/// How many versions the thing's own row has.
async fn row_versions(s: &super::dsl::Session, handle: &str) -> i64 {
    s.shape("the versions of a row", json!({ "history_record": handle }))
        .await
        .json()["objects"][0]["entity_history"]["count"]
        .as_i64()
        .expect("a count of versions")
}

#[tokio::test]
async fn a_restore_whose_commit_failed_shows_neither_half_and_is_finished_by_sending_it_again() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("person:milhouse", "Milhouse").await;
    s.call(
        "archive_entity",
        json!({ "handle": "person:milhouse", "reason": "listed twice" }),
    )
    .await;
    let args = json!({
        "handle": "person:milhouse", "reason": "it was real", "restore": true,
        "request_id": "restore-1",
    });
    let claims = |answer: &Answer| answer.json()["objects"][0]["facts"].clone();

    // ── the commit fails: the restore and the claim that records it are one act ──
    story.fails_the_next_whole_commit();
    let first = s.refused("archive_entity", args.clone()).await;
    first.holds_at("/fix_by", "retry");
    // The positive the negative rests on: the entity was archived to begin with.
    let listed = s.list("person").await;
    assert!(
        !listed.raw().contains("person:milhouse"),
        "the restore alone is visible: {}",
        listed.raw()
    );
    let held = s
        .shape(
            "what Milhouse holds",
            json!({ "subject": "person:milhouse", "facts": true }),
        )
        .await;
    assert_eq!(
        claims(&held).as_array().map_or(0, Vec::len),
        0,
        "{}",
        held.raw()
    );

    // ── the same call again writes both, once, with the reason it was archived ──
    let finished = s.call("archive_entity", args.clone()).await.json();
    assert_eq!(finished["restored"], true, "{finished}");
    assert!(
        finished["recorded_as"]
            .as_str()
            .is_some_and(|address| address.starts_with("person:milhouse#")),
        "{finished}"
    );
    s.list("person").await.says("person:milhouse");
    let held = s
        .shape(
            "what Milhouse holds",
            json!({ "subject": "person:milhouse", "facts": true }),
        )
        .await;
    assert_eq!(
        claims(&held).as_array().map_or(0, Vec::len),
        1,
        "{}",
        held.raw()
    );
    held.says("listed twice").says("it was real");

    // ── a third send answers from the finished write ────────────────────────
    let third = s.call("archive_entity", args).await.json();
    assert_eq!(third["repeat"], true, "{third}");
    assert!(third.get("parts_already_written").is_none(), "{third}");
}

/// Whether the board holds a box of this name.
async fn has_a_box(story: &Story, name: &str) -> bool {
    use jojobot_domain::mailbox::box_name;
    story.mail_store().ask(|post| {
        post.owners()
            .into_iter()
            .any(|owner| box_name(&post.count(owner).owner) == name)
    })
}

#[tokio::test]
async fn a_bot_whose_save_failed_is_made_whole_by_sending_it_again() {
    let (story, gamma) = Story::begin_with_session("bot:gamma").await;
    let args = json!({
        "kind": "bot", "handle": "delta", "name": "Delta", "source": "user-named",
        "request_id": "bot-1",
    });

    // ── the save fails, and neither the bot nor its box is there ────────────
    story.fails_the_next_whole_commit();
    let first = gamma.refused("add_entity", args.clone()).await;
    first.holds_at("/fix_by", "retry");
    gamma.list("bot").await.never_says("bot:delta");
    assert!(!has_a_box(&story, "delta").await, "the box did not open");

    // ── the same call again makes both, once ────────────────────────────────
    let made = gamma.call("add_entity", args.clone()).await.json();
    assert!(made.get("repeat").is_none(), "{made}");
    assert_eq!(made["mailbox"], "delta", "{made}");
    assert!(has_a_box(&story, "delta").await);
    assert_eq!(
        row_versions(&gamma, "bot:delta").await,
        1,
        "the bot was made once"
    );

    // ── a third send answers from the finished write ────────────────────────
    let third = gamma.call("add_entity", args).await.json();
    assert_eq!(third["repeat"], true, "{third}");
    assert!(third.get("parts_already_written").is_none(), "{third}");
}

#[tokio::test]
async fn a_capture_that_ends_what_is_owed_is_written_whole_by_sending_it_again() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    let s = s.asking_whole();
    async fn due(s: &super::dsl::Session) -> serde_json::Value {
        let read = s
            .call(
                "recall",
                json!({"subject":"thing:standing-desk", "keys":["due_on"]}),
            )
            .await
            .json();
        let objects = read["objects"].as_array().expect("recall returns objects");
        assert_eq!(objects.len(), 1, "{read}");
        assert_eq!(objects[0]["id"], "thing:standing-desk", "{read}");
        assert!(objects[0]["fields"].is_object(), "{read}");
        objects[0]["fields"]["due_on"].clone()
    }
    s.add("thing:standing-desk", "Standing desk").await;
    s.call(
        "capture",
        json!({"subject": "thing:standing-desk", "content": "Return window runs out in March.",
               "provenance": "inference", "recorded_at": "2026-02-08",
               "sets": {"runs_out": "2026-03-08"}}),
    )
    .await;
    let owed = || {
        s.call(
            "recall",
            json!({"fields": [{"key": "due_on"}], "overdue": {"as_of": "2026-12-06"}}),
        )
    };
    s.add("thing:omega", "Omega").await;
    s.call(
        "capture",
        json!({"subject": "thing:omega", "content": "Return window runs out in March.",
               "provenance": "inference", "recorded_at": "2026-02-08",
               "sets": {"runs_out": "2026-03-08"}}),
    )
    .await;
    owed().await.says("thing:standing-desk");
    owed().await.says("thing:omega");
    assert_eq!(due(&s).await, "2026-03-08");
    let args = json!({
        "subject": "thing:standing-desk", "content": "The operator keeps the desk.",
        "provenance": "testimony", "recorded_at": "2026-03-15",
        "sets": {"ended": "kept"}, "request_id": "capture-1",
    });

    // ── the commit fails: no claim, and the stored due moment stays ─────────
    story.fails_the_next_whole_commit();
    let first = s.refused("capture", args.clone()).await;
    first.holds_at("/fix_by", "retry");
    s.recall("thing:standing-desk")
        .await
        .never_says("The operator keeps the desk.");
    assert_eq!(due(&s).await, "2026-03-08");

    // ── the same call again writes the claim and takes the moment off ───────
    let finished = s.call("capture", args.clone()).await.json();
    assert!(finished["address"].is_string(), "{finished}");
    assert!(
        finished.get("parts_already_written").is_none(),
        "{finished}"
    );
    owed().await.never_says("thing:standing-desk");
    owed().await.says("thing:omega");
    assert_eq!(due(&s).await, serde_json::Value::Null);
    let held = s
        .shape(
            "what the desk holds",
            json!({ "subject": "thing:standing-desk", "facts": true }),
        )
        .await;
    assert_eq!(
        held.json()["objects"][0]["facts"]
            .as_array()
            .map_or(0, Vec::len),
        2,
        "the claim was written once: {}",
        held.raw()
    );

    // ── a third send answers from the finished write ────────────────────────
    let third = s.call("capture", args).await.json();
    assert_eq!(third["repeat"], true, "{third}");
    assert!(third.get("parts_already_written").is_none(), "{third}");
}

const MANUAL: &str = "# Fryer manual\n\nRead this before the first shift.\n\n## Opening\n\nSwitch the fryer on at six.\n\n## Closing\n\nDrain the oil and wipe the lid.\n";

/// A failed document commit leaves no section. Retrying its id writes the whole file once.
#[tokio::test]
async fn sealed_batch_story_a_failed_document_group_retries_all_sections_once() {
    let (story, s) = Story::begin_with_session("bot:gamma").await;
    s.add("document:homer", "Fryer manual").await;
    let args = json!({"document": "document:homer", "markdown": MANUAL, "request_id": "put-1"});
    story.fails_the_next_whole_commit();
    s.refused("put_document", args.clone())
        .await
        .holds_at("/fix_by", "retry");
    let empty = s
        .call("read_document", json!({"document": "document:homer"}))
        .await
        .json();
    assert_eq!(empty["markdown"], "", "{empty}");
    let finished = s.call("put_document", args.clone()).await.json();
    assert_eq!(finished["sections"], 3, "{finished}");
    assert!(
        finished.get("parts_already_written").is_none(),
        "{finished}"
    );
    let read = s
        .call("read_document", json!({"document": "document:homer"}))
        .await
        .json();
    assert_eq!(read["markdown"], MANUAL, "{read}");
    let held = s.recall("document:homer").await.json();
    assert_eq!(
        held["objects"][0]["facts"].as_array().map(Vec::len),
        Some(3),
        "{held}"
    );
    let repeated = s.call("put_document", args).await.json();
    assert_eq!(repeated["repeat"], true, "{repeated}");
    assert_eq!(repeated["addresses"], finished["addresses"]);
    assert!(
        repeated.get("parts_already_written").is_none(),
        "{repeated}"
    );
}

/// "The store saved my manual and the answer never came. I sent it again; is it
/// there twice?" A put whose outcome is unknown ends the server and asks for the
/// same call again, and that call writes nothing more on the server that starts next.
#[tokio::test]
async fn a_put_with_an_unknown_outcome_sent_again_writes_the_manual_once() {
    let (story, s) = Story::begin_with_session("bot:gamma").await;
    s.add("document:homer", "Fryer manual").await;
    let manual = "# Fryer\n\nSwitch it on.\n\n## Closing\n\nDrain the oil.\n";
    let args = json!({"document": "document:homer", "markdown": manual, "request_id": "put-9"});

    let fault = jojobot_domain::log::testing::Fault::LandedWithNoFence;
    story.next_save_meets(fault).await;
    let lost = s.refused("put_document", args.clone()).await;
    lost.holds_at("/refusal_code", "Indeterminate");
    let next = story.restarted().await;
    let s = next.session_carried_from(&s).await;
    let again = s.call("put_document", args).await.json();
    assert_eq!(again["repeat"], true, "{again}");

    let read = s
        .call("read_document", json!({"document": "document:homer"}))
        .await
        .json();
    assert_eq!(read["markdown"], manual, "{read}");
    // The answer of the first call was lost, and the receipt saved with the
    // manual names every section it wrote.
    assert_eq!(
        read["addresses"].as_array().map(Vec::len),
        Some(2),
        "{read}"
    );
    assert_eq!(again["landed"]["addresses"], read["addresses"], "{again}");
}

/// A failed group after an anchor changes no neighbour; retry preserves the requested order.
#[tokio::test]
async fn sealed_batch_story_a_failed_put_after_an_anchor_keeps_neighbors_until_retry() {
    let (story, s) = Story::begin_with_session("bot:gamma").await;
    s.add("document:homer", "Fryer manual").await;
    let original = "# Intro\n\nHello.\n\n# Outro\n\nBye.\n";
    s.call(
        "put_document",
        json!({"document": "document:homer", "markdown": original}),
    )
    .await;
    let intro = s.recall("document:homer").await.json()["objects"][0]["facts"][0]["address"]
        .as_str()
        .expect("a section has an address")
        .to_string();
    let args = json!({"document": "document:homer", "after": intro, "request_id": "put-2",
        "markdown": "# Middle\n\nIn between.\n\n## Deeper\n\nDeep.\n\n## Deepest\n\nBottom.\n"});
    story.fails_the_next_whole_commit();
    s.refused("put_document", args.clone())
        .await
        .holds_at("/fix_by", "retry");
    let unchanged = s
        .call("read_document", json!({"document": "document:homer"}))
        .await
        .json();
    assert_eq!(unchanged["markdown"], original, "{unchanged}");
    let finished = s.call("put_document", args.clone()).await.json();
    assert_eq!(finished["sections"], 3, "{finished}");
    let read = s
        .call("read_document", json!({"document": "document:homer"}))
        .await
        .json();
    assert_eq!(
        read["markdown"],
        "# Intro\n\nHello.\n\n# Middle\n\nIn between.\n\n## Deeper\n\nDeep.\n\n## Deepest\n\nBottom.\n\n# Outro\n\nBye.\n",
        "{read}"
    );
    let repeated = s.call("put_document", args).await.json();
    assert_eq!(repeated["repeat"], true, "{repeated}");
    assert_eq!(repeated["addresses"], finished["addresses"]);
}

/// A paragraph of about a thousand characters, ending in a blank line.
fn paragraph() -> String {
    format!("{}\n\n", "word ".repeat(200).trim_end())
}

/// A failed long-section group writes no pieces. Retry links every chunk to its heading.
#[tokio::test]
async fn sealed_batch_story_a_failed_long_section_retries_with_every_chunk_linked() {
    let (story, s) = Story::begin_with_session("bot:gamma").await;
    s.add("document:homer", "Fryer manual").await;
    let mut text = String::from("# Big\n\n");
    for _ in 0..60 {
        text.push_str(&paragraph());
    }
    let args = json!({"document": "document:homer", "markdown": text, "request_id": "put-3"});
    story.fails_the_next_whole_commit();
    s.refused("put_document", args.clone())
        .await
        .holds_at("/fix_by", "retry");
    let empty = s
        .call("read_document", json!({"document": "document:homer"}))
        .await
        .json();
    assert_eq!(empty["markdown"], "", "{empty}");
    let finished = s.call("put_document", args.clone()).await.json();
    assert!(
        finished["cut_for_size"].as_u64().is_some_and(|n| n >= 1),
        "{finished}"
    );
    assert!(
        finished.get("parts_already_written").is_none(),
        "{finished}"
    );
    let held = s.recall("document:homer").await.json();
    let facts = held["objects"][0]["facts"]
        .as_array()
        .expect("the cut pieces");
    assert!(facts.len() >= 2, "{held}");
    let heading = facts[0]["address"]
        .as_str()
        .unwrap()
        .rsplit('#')
        .next()
        .unwrap();
    assert!(facts[0]["fields"].get("continues").is_none(), "{held}");
    assert!(
        facts[1..]
            .iter()
            .all(|f| f["fields"]["continues"] == heading),
        "{held}"
    );
    let mut read = String::new();
    let mut offset = 0;
    loop {
        let part = s
            .call(
                "read_document",
                json!({"document": "document:homer", "offset": offset}),
            )
            .await
            .json();
        read.push_str(part["markdown"].as_str().expect("a part has markdown"));
        match part["next_offset"].as_u64() {
            Some(next) => offset = next,
            None => break,
        }
    }
    assert_eq!(read, text, "the document reads back byte for byte");
    let repeated = s.call("put_document", args).await.json();
    assert_eq!(repeated["repeat"], true, "{repeated}");
    assert_eq!(repeated["addresses"], finished["addresses"]);
}

#[tokio::test]
async fn a_section_moved_with_its_cut_pieces_lands_whole_when_the_resend_follows_a_refused_append()
{
    let (story, s) = Story::begin_with_session("bot:gamma").await;
    s.add("document:homer", "Fryer manual").await;
    let mut text = String::from("# A\n\nalpha.\n\n# B\n\n");
    for _ in 0..60 {
        text.push_str(&paragraph());
    }
    text.push_str("# C\n\ngamma.\n");
    s.call(
        "put_document",
        json!({ "document": "document:homer", "markdown": text }),
    )
    .await;
    let held = s.recall("document:homer").await.json();
    let facts = held["objects"][0]["facts"]
        .as_array()
        .expect("sections")
        .clone();
    let address_of = |heading: &str| {
        facts
            .iter()
            .find(|fact| fact["content"] == heading)
            .and_then(|fact| fact["address"].as_str())
            .unwrap_or_else(|| panic!("no section {heading}: {held}"))
            .to_string()
    };
    assert!(facts.len() > 3, "B is cut into pieces: {held}");
    let args = json!({
        "address": address_of("# B"), "after": address_of("# C"), "request_id": "move-1",
    });

    // ── the whole commit is refused: the section stays where it was ─────────
    story.fails_the_next_whole_commit();
    let first = s.refused("update_fact", args.clone()).await;
    first.holds_at("/fix_by", "retry");

    // ── the same call again makes the whole move in one append ──────────────
    let finished = s.call("update_fact", args.clone()).await.json();
    assert!(
        finished.get("parts_already_written").is_none(),
        "{finished}"
    );
    let mut read = String::new();
    let mut offset = 0;
    loop {
        let part = s
            .call(
                "read_document",
                json!({"document": "document:homer", "offset": offset}),
            )
            .await
            .json();
        read.push_str(part["markdown"].as_str().expect("a part has markdown"));
        match part["next_offset"].as_u64() {
            Some(next) => offset = next,
            None => break,
        }
    }
    let b_at = read.find("# B").expect("B is there");
    let c_at = read.find("# C").expect("C is there");
    assert!(
        read.starts_with("# A\n\nalpha.\n\n# C"),
        "A then C: {read:.80}"
    );
    assert!(c_at < b_at, "B moved behind C");
    assert!(
        read[b_at..].contains(&"word ".repeat(200).trim_end().to_string()),
        "B was not cut off from its pieces"
    );
    // The move joins B to the section it now follows with one more line feed, and
    // nothing else changes: no byte is lost or doubled.
    assert_eq!(read.len(), text.len() + 1, "nothing was lost or doubled");

    // ── a third send answers from the finished write ────────────────────────
    let third = s.call("update_fact", args).await.json();
    assert_eq!(third["repeat"], true, "{third}");
    assert!(third.get("parts_already_written").is_none(), "{third}");
}

/// **An entry, the focus it moves and what the bot says it works on are one save.** One that
/// fails writes none of the three, and the same call sent again writes them once.
#[tokio::test]
async fn a_beat_whose_save_failed_wrote_nothing_and_the_same_call_writes_it_whole() {
    let (story, s) = Story::begin_with_session("bot:gamma").await;
    s.add("work:sigma", "Sigma").await;
    s.journal("opened the run").await;
    let reader = story.as_bot("bot:assistant").await;
    let handle = format!("session:{}", s.run());
    let args = json!({
        "entry": "found the cause", "focus": "writing the fix", "working_on": "work:sigma",
        "request_id": "beat-1",
    });
    let run = || async { s.recall(&handle).await.json()["objects"][0]["fields"].clone() };
    let working_on = || async {
        reader
            .call("recall", json!({"subject": "bot:gamma"}))
            .await
            .json()["objects"][0]["fields"]["working_on"]
            .clone()
    };

    let before = run().await;
    story.fails_the_next_whole_commit();
    s.refused("journal", args.clone())
        .await
        .holds_at("/fix_by", "retry");
    assert_eq!(run().await, before, "no part of it landed");
    assert!(working_on().await.is_null());

    let landed = s.call("journal", args.clone()).await.json();
    assert!(landed.get("repeat").is_none(), "{landed}");
    assert_eq!(landed["focus"], "writing the fix", "{landed}");
    assert_ne!(run().await["beats"], before["beats"], "the entry landed");
    assert_eq!(working_on().await, "work:sigma");

    let after = run().await;
    let again = s.call("journal", args).await.json();
    assert_eq!(again["repeat"], true, "{again}");
    assert_eq!(run().await, after, "and it landed once");
}

#[tokio::test]
async fn a_compaction_report_whose_save_failed_is_sent_again_and_marks_the_run_once() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:gamma", "Gamma").await;
    let run = story.as_bot("bot:gamma").await;
    run.journal("opened the run").await;
    let handle = format!("session:{}", run.run());
    let marks = || async {
        run.call("recall", json!({"subject": &handle, "prose": true}))
            .await
            .json()["objects"][0]["prose"]
            .as_str()
            .unwrap_or_default()
            .matches("reported that its context was compacted")
            .count()
    };
    let args = json!({ "compacted": true, "brief": true, "request_id": "compaction-1" });

    story.fails_the_next_whole_commit();
    run.refused("start_here", args.clone())
        .await
        .holds_at("/fix_by", "retry");
    assert_eq!(marks().await, 0, "no part of the report landed");

    let finished = run.call("start_here", args.clone()).await.json();
    assert!(
        finished["orientation"]
            .as_str()
            .is_some_and(|essay| !essay.is_empty()),
        "{finished}"
    );
    assert_eq!(marks().await, 1, "the mark was written once");

    // ── a third send answers from the finished report ───────────────────────
    let third = run.call("start_here", args).await.json();
    assert_eq!(third["repeat"], true, "{third}");
    assert_eq!(marks().await, 1);
}

/// The report's answer hands the run its own key. The id stores the answer, so
/// the key must not be in what it stores.
#[tokio::test]
async fn a_stored_compaction_answer_holds_no_key() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:gamma", "Gamma").await;
    let run = story.as_bot("bot:gamma").await;
    run.journal("opened the run").await;
    let args = json!({ "compacted": true, "brief": true, "request_id": "compaction-1" });

    let first = run.call("start_here", args.clone()).await.json();
    let key = first["session"]["sid"]
        .as_str()
        .expect("the caller is handed its key")
        .to_string();

    let (log, snapshot) = story.stored_text().await;
    // What the absences rest on: both texts hold the stored answer's id.
    assert!(log.contains("compaction-1"), "the log holds the id");
    assert!(
        snapshot.contains("compaction-1"),
        "the snapshot holds the id"
    );
    assert!(!log.contains(&key), "the log holds the key {key}");
    assert!(!snapshot.contains(&key), "the snapshot holds the key {key}");

    // The run that sent the id and another run of the same bot are both answered
    // from what is stored.
    let other = story.as_bot("bot:gamma").await;
    for sender in [&run, &other] {
        let answer = sender.call("start_here", args.clone()).await;
        let repeat = answer.json();
        assert_eq!(repeat["repeat"], true, "{repeat}");
        assert_eq!(
            repeat["session"]["run"], first["session"]["run"],
            "{repeat}"
        );
        assert!(repeat["session"]["sid"].is_null(), "{repeat}");
        assert!(!repeat.to_string().contains(&key), "{repeat}");
    }
}

#[tokio::test]
async fn an_edit_that_ends_what_is_owed_is_written_whole_by_sending_it_again() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    let s = s.asking_whole();
    s.add("thing:standing-desk", "Standing desk").await;
    let carrier = s
        .call(
            "capture",
            json!({"subject": "thing:standing-desk", "content": "Return window runs out in March.",
                   "provenance": "inference", "recorded_at": "2026-02-08",
                   "sets": {"runs_out": "2026-03-08"}}),
        )
        .await
        .field("address");
    // The stored due moment the thing holds: the read of what is owed leaves a
    // finished thing out whatever is stored, so the moment itself is read.
    let stored = || {
        s.call(
            "recall",
            json!({"subject": "thing:standing-desk", "keys": ["due_on"]}),
        )
    };
    stored().await.says("2026-03-08");
    let args = json!({
        "address": carrier, "sets": {"ended": "kept"}, "request_id": "edit-1",
    });

    // ── the commit fails: nothing is stored ─────────────────────────────────
    story.fails_the_next_whole_commit();
    let first = s.refused("update_fact", args.clone()).await;
    first.holds_at("/fix_by", "retry");
    stored().await.says("2026-03-08");

    // ── the same call again takes it off, and writes the edit once ──────────
    let finished = s.call("update_fact", args.clone()).await.json();
    assert!(finished["address"].is_string(), "{finished}");
    assert!(
        finished.get("parts_already_written").is_none(),
        "{finished}"
    );
    stored().await.never_says("2026-03-08");

    // ── a third send answers from the finished write ────────────────────────
    let third = s.call("update_fact", args).await.json();
    assert_eq!(third["repeat"], true, "{third}");
    assert!(third.get("parts_already_written").is_none(), "{third}");
}

#[tokio::test]
async fn an_entity_edit_that_ends_what_is_owed_is_written_whole_by_sending_it_again() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    let s = s.asking_whole();
    s.add("thing:standing-desk", "Standing desk").await;
    s.call(
        "capture",
        json!({"subject": "thing:standing-desk", "content": "Return window runs out in March.",
               "provenance": "inference", "recorded_at": "2026-02-08",
               "sets": {"runs_out": "2026-03-08"}}),
    )
    .await;
    // The stored due moment the thing holds: the read of what is owed leaves a
    // finished thing out whatever is stored, so the moment itself is read.
    let stored = || {
        s.call(
            "recall",
            json!({"subject": "thing:standing-desk", "keys": ["due_on"]}),
        )
    };
    stored().await.says("2026-03-08");
    let args = json!({
        "handle": "thing:standing-desk", "sets": {"ended": "kept"}, "request_id": "edit-2",
    });

    story.fails_the_next_whole_commit();
    let first = s.refused("update_entity", args.clone()).await;
    first.holds_at("/fix_by", "retry");
    stored().await.says("2026-03-08");

    let finished = s.call("update_entity", args.clone()).await.json();
    assert!(finished["id"].is_string(), "{finished}");
    assert!(
        finished.get("parts_already_written").is_none(),
        "{finished}"
    );
    stored().await.never_says("2026-03-08");

    let third = s.call("update_entity", args).await.json();
    assert_eq!(third["repeat"], true, "{third}");
    assert!(third.get("parts_already_written").is_none(), "{third}");
}

/// **A call is one save.** Whatever it writes, a save that fails wrote none of it, the same call
/// sent again writes all of it, and a third gets the second one's receipt.
#[tokio::test]
async fn a_call_whose_save_failed_wrote_nothing_and_lands_whole_when_sent_again() {
    let (story, s) = Story::begin_with_session("bot:gamma").await;
    s.names_lisa_the_operator().await;
    story.permit_operator_posts("bot:gamma").await;
    s.add("bot:delta", "Delta").await;
    s.add("topic:flea", "Flea").await;
    s.numbers_its_members("topic:flea").await;
    let calls = [
        (
            "set_charter",
            json!({"bot": "bot:delta", "prose": "Tends the kiln."}),
        ),
        (
            "post_message",
            json!({"to": "bot:delta", "subject": "Kiln", "body": "It is hot."}),
        ),
        (
            "post_message",
            json!({"to": "person:lisa", "subject": "Kiln", "body": "It is hot."}),
        ),
        (
            "rename_entity",
            json!({"handle": "topic:flea", "to": "topic:tarps"}),
        ),
        (
            "rename_entity",
            json!({"handle": "bot:delta", "to": "bot:moe"}),
        ),
        (
            "add_entity",
            json!({"kind": "bot", "handle": "patty", "name": "Patty", "source": "user-named"}),
        ),
    ];
    for (at, (verb, mut args)) in calls.into_iter().enumerate() {
        args["request_id"] = json!(format!("call-{at}"));
        let held = story.log_events().await;
        story.fails_the_next_whole_commit();
        s.refused(verb, args.clone())
            .await
            .holds_at("/fix_by", "retry");
        assert_eq!(
            story.log_events().await,
            held,
            "{verb}: no part of it landed"
        );

        let landed = s.call(verb, args.clone()).await.json();
        assert!(landed.get("repeat").is_none(), "{verb}: {landed}");
        let held = story.log_events().await;
        assert!(!held.is_empty(), "{verb}: it landed");
        let again = s.call(verb, args).await.json();
        assert_eq!(again["repeat"], true, "{verb}: {again}");
        assert_eq!(story.log_events().await, held, "{verb}: and it landed once");
    }
}

/// **"We both corrected it at once. Which words did mine get?"** Two bots edit one claim in the
/// same moment. Each receipt names the revision that its own save made, and the history holds
/// the words of each bot under that revision.
#[tokio::test]
async fn a_receipt_tells_of_its_own_save_when_two_edits_land_together() {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    otto.add("bot:marge", "Marge").await;
    otto.add("person:milhouse", "Milhouse").await;
    let guess = json!({"subject": "person:milhouse", "content": "Owns a radio."});
    let claim = otto.call("capture", guess).await.field("address");
    let marge = story.as_bot("bot:marge").await;
    let edit = async |bot: &super::dsl::Session, words: String| {
        let args = json!({"address": claim, "content": words});
        let receipt = bot.call("update_fact", args).await.json();
        let revision = receipt["revision"].as_u64().expect("a revision");
        (revision as usize, words)
    };
    let mut told = Vec::new();
    for round in 0..20 {
        let (mine, hers) = tokio::join!(
            edit(&otto, format!("Owns {round} radios.")),
            edit(&marge, format!("Sold {round} radios.")),
        );
        told.extend([mine, hers]);
    }
    let history = json!({"history_record": claim, "history_most": 50});
    let history = otto.call("recall", history).await.json();
    let writes = &history["objects"][0]["record_history"]["writes"];
    for (revision, words) in told {
        assert_eq!(
            writes[revision - 1]["content"],
            words,
            "{revision}: {writes}"
        );
    }
}

/// **A write whose save failed lands when it is sent again after a restart**, under
/// the same request id, and the bot is told of it.
#[tokio::test]
async fn a_restart_between_the_two_calls_still_finishes_the_write() {
    let (story, gamma) = Story::begin_with_session("bot:gamma").await;
    gamma.add("bot:delta", "Delta").await;
    let delta = story.as_bot("bot:delta").await;
    let args = json!({ "bot": "bot:gamma", "prose": "Holds the plan and does not implement.", "request_id": "charter-2" });

    story.fails_the_next_whole_commit();
    delta.refused("set_charter", args.clone()).await;

    let restarted = story.restarted().await;
    let delta = restarted.as_bot("bot:delta").await;
    let finished = delta.call("set_charter", args).await.json();
    assert!(finished.get("repeat").is_none(), "{finished}");
    let gamma = restarted.as_bot("bot:gamma").await;
    let told = gamma.call("list_entities", json!({ "kind": "bot" })).await;
    assert_eq!(
        told.json()["status_bar"]["charter_changed"]["by"],
        "bot:delta",
        "{}",
        told.raw()
    );
}
