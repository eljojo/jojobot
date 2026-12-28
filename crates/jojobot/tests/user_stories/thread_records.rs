//! "The moving thread keeps getting another note, and nobody ever retires an
//! old one. Can it just hold three?"
//!
//! A thread is bounded on purpose: it holds three live records unless it sets
//! its own number, and a write that would add one more is refused with nothing
//! written, so the writer has to choose what gives. **A thread over its number
//! still reads, edits and archives**, and the bots that write into it never raise
//! its number themselves.

use serde_json::json;

use super::dsl::{Session, Story};

const THREAD: &str = "thread:milhouse-moves";

/// **Marge reports to Otto**, so Otto is above Marge and is not one of the bots
/// that fill a thread.
async fn marge_reports_to_otto(story: &Story) {
    story
        .as_bot("bot:assistant")
        .await
        .call(
            "capture",
            json!({
                "subject": "bot:marge", "content": "marge reports up",
                "provenance": "testimony", "sets": {"reports_to": "bot:otto"},
            }),
        )
        .await;
}

async fn note(s: &Session, content: &str) -> String {
    s.call(
        "capture",
        json!({"subject": THREAD, "content": content, "provenance": "testimony"}),
    )
    .await
    .field("address")
}

#[tokio::test]
async fn a_fourth_live_record_on_a_thread_is_refused() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add(THREAD, "Milhouse moves").await;

    // ── three land ───────────────────────────────────────────────────────────
    note(&s, "the first quote from the movers").await;
    note(&s, "the second quote from the movers").await;
    note(&s, "the third quote from the movers").await;

    // ── the fourth is refused, with the count, the ceiling and the routes ────
    let refused = s
        .refused(
            "capture",
            json!({
                "subject": THREAD, "content": "the fourth quote from the movers",
                "provenance": "testimony",
            }),
        )
        .await;
    refused
        .says("\"wrote\":false")
        .number("/live", 3)
        .number("/ceiling", 3);
    // Nothing was written: the fourth is nowhere on the thread.
    s.call(
        "recall",
        json!({"subject": THREAD, "facts": true, "status": "active"}),
    )
    .await
    .never_says("the fourth quote from the movers")
    .says("the third quote from the movers");
}

#[tokio::test]
async fn a_full_thread_borrows_one_record_once_and_archiving_repays_it() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add(THREAD, "Milhouse moves").await;
    let first = note(&s, "the first quote from the movers").await;
    note(&s, "the second quote from the movers").await;
    note(&s, "the third quote from the movers").await;

    // ── an explicit borrow admits one over the ceiling ───────────────────────
    s.call(
        "capture",
        json!({
            "subject": THREAD, "content": "the borrowed quote from the movers",
            "provenance": "testimony", "borrow": true,
        }),
    )
    .await;

    // ── and the second is refused, borrow or not ─────────────────────────────
    let again = s
        .refused(
            "capture",
            json!({
                "subject": THREAD, "content": "a second borrowed note",
                "provenance": "testimony", "borrow": true,
            }),
        )
        .await;
    again.number("/live", 4).number("/ceiling", 3);
    // The reserve is spent, so the way forward does not offer it again.
    assert!(
        !again.json()["how_to_proceed"]
            .as_str()
            .expect("a way forward")
            .contains("borrow: true"),
        "{}",
        again.raw()
    );

    // ── archiving back to the ceiling repays it: the reserve is there again ──
    s.call(
        "update_fact",
        json!({"address": first, "status": "archived", "details": "repaying the borrow"}),
    )
    .await;
    s.call(
        "capture",
        json!({
            "subject": THREAD, "content": "borrowing again, once repaid",
            "provenance": "testimony", "borrow": true,
        }),
    )
    .await;
}

/// **A ceiling somebody set is the ceiling they meant, or the write says why
/// not.** A number that is not a whole number of one or more used to be stored
/// and then read as no setting at all, so the thread stayed at its default with
/// nothing to say so.
#[tokio::test]
async fn a_ceiling_that_is_not_a_whole_number_of_one_or_more_is_refused_on_every_verb() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add(THREAD, "Milhouse moves").await;
    // The record that sets the number is not a note filling the thread, so the
    // bot that wrote it may set the number again.
    let first = s
        .call(
            "capture",
            json!({
                "subject": THREAD, "content": "the first quote from the movers",
                "provenance": "testimony", "sets": {"record_capacity": "4"},
            }),
        )
        .await
        .field("address");

    let bad = "three";
    let sets = json!({"record_capacity": bad});
    let refusals = [
        s.refused(
            "capture",
            json!({"subject": THREAD, "content": "x", "provenance": "testimony", "sets": sets}),
        )
        .await,
        s.refused("update_fact", json!({"address": first, "sets": sets}))
            .await,
        s.refused("update_entity", json!({"handle": THREAD, "sets": sets}))
            .await,
    ];
    // The refusal quotes the value it judged.
    for refusal in &refusals {
        refusal
            .says(&format!("'{bad}' is not one"))
            .holds_at("/fix_by", "change");
    }
    // Nothing was written by any refusal: the thread still holds its one note.
    let held = s
        .call("recall", json!({"subject": THREAD, "facts": true}))
        .await
        .json();
    let records = held["objects"][0]["facts"].as_array().expect("facts");
    assert_eq!(records.len(), 1, "{held}");

    // ── the positive: a whole number lands and bounds the thread ────────────
    s.call(
        "update_entity",
        json!({"handle": THREAD, "sets": {"record_capacity": "5"}}),
    )
    .await;
    for n in 3..=5 {
        note(&s, &format!("quote number {n} from the movers")).await;
    }
    s.refused(
        "capture",
        json!({"subject": THREAD, "content": "a sixth note", "provenance": "testimony"}),
    )
    .await
    .number("/live", 5)
    .number("/ceiling", 5)
    // The claims it lists carry their links under the names they wear.
    .never_says("@#");
}

/// Three live notes on a thread, so it holds its number.
async fn a_full_thread(s: &Session, handle: &str, name: &str) {
    s.add(handle, name).await;
    for n in 1..=3 {
        s.call(
            "capture",
            json!({
                "subject": handle, "content": format!("note {n} on {name}"),
                "provenance": "testimony",
            }),
        )
        .await;
    }
}

/// **A write jojobot makes on its own behalf never strands the call that asked
/// for it.** Restoring a thread that held its three records brings it back as it
/// was, and the claim that records the restore is not a fourth note: it lands,
/// with or without a request id, and the thread still holds three.
#[tokio::test]
async fn a_thread_at_its_number_is_restored_with_the_record_of_the_restore() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    for (handle, name, request_id) in [
        (THREAD, "Milhouse moves", Some("restore-1")),
        ("thread:simpson-kitchen", "Simpson kitchen", None),
    ] {
        a_full_thread(&s, handle, name).await;
        s.call(
            "archive_entity",
            json!({"handle": handle, "reason": "the line has ended"}),
        )
        .await;
        let mut args = json!({"handle": handle, "reason": "the line is on again", "restore": true});
        if let Some(id) = request_id {
            args["request_id"] = json!(id);
        }

        // ── the restore finishes: the row is back and its record is written ──
        let restored = s.call("archive_entity", args).await.json();
        assert_eq!(restored["restored"], true, "{restored}");
        let recorded = restored["recorded_as"].as_str().expect("an address");
        assert!(recorded.starts_with(&format!("{handle}#")), "{restored}");
        s.call("recall", json!({"subject": handle, "facts": true}))
            .await
            .says(recorded)
            .says("the line has ended");

        // ── and the thread still holds three: the record took no slot ────────
        s.refused(
            "capture",
            json!({"subject": handle, "content": "a fourth note", "provenance": "testimony"}),
        )
        .await
        .number("/live", 3)
        .number("/ceiling", 3);
    }
}

/// **The same for a rename that keeps the reason it was let through.** The reason
/// is a claim jojobot writes about the renamed thread; on a thread at its number
/// it lands, and a resend under the id finishes nothing twice.
#[tokio::test]
async fn a_thread_at_its_number_is_renamed_with_the_reason_it_was_let_through() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    a_full_thread(&s, THREAD, "Milhouse moves").await;
    s.add("thread:simpson-kitchen", "Simpson kitchen").await;
    let call = json!({"handle": THREAD, "to": "thread:kitchen"});
    let token = s
        .refused("rename_entity", call)
        .await
        .advised("override_token");
    let args = json!({
        "handle": THREAD, "to": "thread:kitchen", "override_token": token,
        "override_reason": "the move is in the kitchen, a line of its own",
        "request_id": "rename-1",
    });

    // ── the rename finishes, and the reason that let it through is kept ──────
    let renamed = s.call("rename_entity", args.clone()).await.json();
    assert_eq!(renamed["id"], "thread:kitchen", "{renamed}");
    assert!(renamed.get("reason_not_kept").is_none(), "{renamed}");
    s.recall("thread:kitchen")
        .await
        .says("the move is in the kitchen");

    // ── and the thread still holds three: the reason took no slot ────────────
    s.refused(
        "capture",
        json!({"subject": "thread:kitchen", "content": "a fourth note", "provenance": "testimony"}),
    )
    .await
    .number("/live", 3)
    .number("/ceiling", 3);
}

/// **A bot is a writer of a container for the records it chose to write.** The
/// record of a restore says what jojobot did, so a bot that only restored a
/// thread did not fill it and may raise its number.
#[tokio::test]
async fn a_bot_that_only_restored_a_thread_did_not_fill_it() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:marge", "Marge").await;
    let marge = story.as_bot("bot:marge").await;
    s.add(THREAD, "Milhouse moves").await;
    let number = s
        .call(
            "capture",
            json!({
                "subject": THREAD, "content": "how many notes alpha holds",
                "sets": {"record_capacity": "3"},
            }),
        )
        .await
        .field("address");
    marge
        .call(
            "archive_entity",
            json!({"handle": THREAD, "reason": "the line has ended"}),
        )
        .await;
    marge
        .call(
            "archive_entity",
            json!({"handle": THREAD, "reason": "the line is on again", "restore": true}),
        )
        .await;
    marge
        .call(
            "update_fact",
            json!({"address": number, "sets": {"record_capacity": "6"}}),
        )
        .await;
    s.call("recall", json!({"subject": THREAD}))
        .await
        .says("\"record_capacity\":\"6\"");
}

/// **The address of the record that set `key` on `subject`**, as a caller finds
/// it before clearing the key there.
pub(super) async fn the_record_setting(s: &Session, subject: &str, key: &str) -> String {
    let read = s
        .call("recall", json!({"subject": subject, "facts": true}))
        .await
        .json();
    read["objects"][0]["facts"]
        .as_array()
        .and_then(|facts| facts.iter().find(|fact| fact["sets"][key].is_string()))
        .and_then(|fact| fact["address"].as_str())
        .unwrap_or_else(|| panic!("a record sets {key} on {subject}: {read}"))
        .to_string()
}

/// marge keeps a thought about `thread`, so marge is one of its writers.
async fn marge_writes_into(marge: &Session, thread: &str) {
    marge
        .call(
            "capture",
            json!({
                "subject": "bot:marge", "content": format!("marge follows {thread}"),
                "shape": "connection", "object": thread,
            }),
        )
        .await;
}

/// **A merge refusal names a clear only to a caller the clear would let
/// through.** marge writes into the duplicate, so a clear of its thought
/// ceiling there is refused to marge, and the refusal for marge's merge names
/// otto, above marge, and no clear. A thought ceiling, because a merge that
/// would move a record ceiling is refused earlier, by the guard that names who
/// may write it, which names no clear. Paired: marge may archive the claim on a
/// duplicate that marge does not write into, and that route is named and
/// followed to a merge that lands. Each route a refusal names is followed to the end.
#[tokio::test]
async fn a_merge_refusal_names_the_archive_route_only_to_a_caller_who_may_make_it() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:marge", "Marge").await;
    let marge = story.as_bot("bot:marge").await;
    marge_reports_to_otto(&story).await;
    s.add(THREAD, "Milhouse moves").await;
    marge_writes_into(&marge, THREAD).await;
    for (duplicate, name) in [
        ("thread:simpson-kitchen", "Simpson kitchen"),
        ("thread:krusty-telethon", "Krusty telethon"),
    ] {
        s.add(duplicate, name).await;
        s.call(
            "capture",
            json!({
                "subject": duplicate, "content": "how many thoughts it holds",
                "sets": {"thought_capacity": "5"},
            }),
        )
        .await;
    }
    marge_writes_into(&marge, "thread:simpson-kitchen").await;
    let merge = |duplicate: &str| json!({"duplicate": duplicate, "survivor": THREAD, "reason": "one line under two names"});

    // ── marge writes into the duplicate: no clear is named, otto is ──────────
    let refused = marge
        .refused("merge_entities", merge("thread:simpson-kitchen"))
        .await;
    refused.says("thought_capacity").says("bot:otto");
    refused.never_says("clear_fields");
    // The assistant's exemption is a record ceiling, never a thought ceiling.
    story
        .as_bot("bot:assistant")
        .await
        .refused("merge_entities", merge("thread:simpson-kitchen"))
        .await
        .says("thought_capacity");
    // ── the pair: a duplicate marge does not write into, and archiving lands ─
    marge
        .refused("merge_entities", merge("thread:krusty-telethon"))
        .await
        .says("archived")
        .never_says("clear_fields");
    let address = the_record_setting(&s, "thread:krusty-telethon", "thought_capacity").await;
    marge
        .call(
            "update_fact",
            json!({"address": address, "status": "archived"}),
        )
        .await;
    marge
        .call("merge_entities", merge("thread:krusty-telethon"))
        .await;
    s.call("recall", json!({"subject": "thread:krusty-telethon"}))
        .await
        .says(THREAD);
}

/// **Marge makes a thread with a setting and writes nothing else**, so the run is
/// all that says Marge wrote it: a creation keeps its writer on the run alone.
async fn marge_makes_a_thread(marge: &Session) -> String {
    marge
        .call(
            "add_entity",
            json!({
                "kind": "thread", "handle": "milhouse-moves", "name": "Milhouse moves",
                "source": "the movers", "sets": {"colour": "blue"},
            }),
        )
        .await;
    the_record_setting(marge, THREAD, "colour").await
}

/// What the thread holds under `key`, read whole each time: an unchanged thing
/// read again in one session comes back as its handle alone.
async fn holds(s: &Session, key: &str) -> Option<String> {
    let read = s
        .call("recall", json!({"subject": THREAD, "reship": true}))
        .await
        .json();
    read["objects"][0]["fields"][key]
        .as_str()
        .map(str::to_string)
}

/// **A writer known only through its run does not set a thread's ceilings**, by a
/// new claim as by an edit. Otto, above Marge, does.
#[tokio::test]
async fn a_bot_known_only_by_its_run_does_not_set_the_ceilings_of_the_thread_it_made() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:marge", "Marge").await;
    marge_reports_to_otto(&story).await;
    let marge = story.as_bot("bot:marge").await;
    let made = marge_makes_a_thread(&marge).await;

    for key in [
        "thought_capacity",
        "thought_ages_after_runs",
        "record_capacity",
    ] {
        let sets = json!({key: "50"});
        for (tool, args) in [
            (
                "capture",
                json!({"subject": THREAD, "content": "marge sets the room", "sets": sets}),
            ),
            ("update_fact", json!({"address": made, "sets": sets})),
        ] {
            marge.refused(tool, args).await.says(key).says("bot:otto");
        }
        assert_eq!(holds(&s, key).await, None);
    }
    s.call("recall", json!({"subject": THREAD, "facts": true}))
        .await
        .never_says("marge sets the room");

    s.call(
        "capture",
        json!({
            "subject": THREAD, "content": "otto allows more",
            "sets": {"thought_capacity": "50", "thought_ages_after_runs": "50"},
        }),
    )
    .await;
    for key in ["thought_capacity", "thought_ages_after_runs"] {
        assert_eq!(holds(&s, key).await.as_deref(), Some("50"));
    }
}

/// **An archived bot writes nothing, so its old thought holds no one back.**
/// Homer's thought makes Homer a writer of the thread, and Marge, who is not
/// above Homer, may not set its number. Once Homer is archived the thread has no
/// writer, and Marge sets it.
#[tokio::test]
async fn the_thought_of_an_archived_bot_does_not_hold_the_number_of_a_thread() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:homer", "Homer").await;
    s.add("bot:marge", "Marge").await;
    s.add(THREAD, "Milhouse moves").await;
    let homer = story.as_bot("bot:homer").await;
    homer
        .call(
            "capture",
            json!({
                "subject": "bot:homer", "content": "the move needs a van",
                "shape": "connection", "object": THREAD,
            }),
        )
        .await;
    let marge = story.as_bot("bot:marge").await;
    let number = json!({
        "subject": THREAD, "content": "how many notes the move holds",
        "sets": {"record_capacity": "5"},
    });

    marge
        .refused("capture", number.clone())
        .await
        .says("record_capacity");

    let assistant = story.as_bot("bot:assistant").await;
    assistant
        .call(
            "archive_entity",
            json!({"handle": "bot:homer", "reason": "the bot is retired"}),
        )
        .await;

    marge.call("capture", number).await;
    s.call("recall", json!({"subject": THREAD}))
        .await
        .says("\"record_capacity\":\"5\"");
}
