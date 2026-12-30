//! "I keep a manual as one markdown file. I want to put it in whole, read it back
//! whole, and change one part without touching the rest."
//!
//! **A document is held by section.** `put_document` splits a file at its
//! headings and stores each heading with what sits under it as one claim, so a
//! part can be edited, cited and read the history of on its own. `read_document`
//! returns the file byte for byte.
//!
//! **The negatives are the half that makes the positive mean something.** An
//! edit to one part leaves every other part's bytes where they were, and a second
//! put with no place to go is refused rather than writing the text twice.

use serde_json::json;

use super::dsl::{Session, Story};

const MANUAL: &str = "# Fryer manual\n\nRead this before the first shift.\n\n## Opening\n\nSwitch the fryer on at six.\n\n## Closing\n\nDrain the oil and wipe the lid.\n";

/// **The file put is the file read, and one edited part moves alone.**
#[tokio::test]
async fn a_manual_put_whole_is_read_back_whole_and_an_edit_moves_one_part() {
    let (_story, session) = Story::begin_with_session("bot:gamma").await;
    session.add("document:homer", "Fryer manual").await;

    let put = session
        .call(
            "put_document",
            json!({"document": "document:homer", "markdown": MANUAL}),
        )
        .await
        .json();
    assert_eq!(put["sections"], 3, "{put}");

    let read = session
        .call("read_document", json!({"document": "document:homer"}))
        .await
        .json();
    assert_eq!(read["markdown"], MANUAL, "{read}");
    assert_eq!(read["name"], "Fryer manual");

    // The second section is the opening. Its address is what a claim cites and
    // what an edit goes through.
    let recalled = session.recall("document:homer").await;
    let address = recalled.json()["objects"][0]["facts"][1]["address"]
        .as_str()
        .expect("a section has an address")
        .to_string();
    session
        .call(
            "update_fact",
            json!({
                "address": address, "field": "details",
                "find": "at six", "replace": "at five",
            }),
        )
        .await;

    let edited = session
        .call("read_document", json!({"document": "document:homer"}))
        .await
        .json();
    assert_eq!(
        edited["markdown"],
        MANUAL.replace("at six", "at five"),
        "only the opening changed: {edited}"
    );
}

/// **A part moves to where it belongs, and the rest of the manual does not
/// move.** One call names the section it should follow; the page reads in the
/// new order and the sections that stayed are the ones put.
#[tokio::test]
async fn a_part_is_moved_behind_another_with_one_call() {
    let (_story, session) = Story::begin_with_session("bot:gamma").await;
    session.add("document:homer", "Fryer manual").await;
    session
        .call(
            "put_document",
            json!({"document": "document:homer", "markdown": MANUAL}),
        )
        .await;
    let facts = session.recall("document:homer").await.json();
    let address_of = |n: usize| {
        facts["objects"][0]["facts"][n]["address"]
            .as_str()
            .expect("a section has an address")
            .to_string()
    };
    let closing = address_of(2);

    session
        .call(
            "update_fact",
            json!({"address": closing, "after": address_of(0)}),
        )
        .await;
    let read = session
        .call("read_document", json!({"document": "document:homer"}))
        .await
        .json();
    // **One blank line stands between "wipe the lid." and "## Opening"**: the
    // section that closed the manual ended on one line feed, so the move gives the
    // section that now follows it the other, on that section's lead. The opening
    // still ends the document with the blank line it had in the middle.
    assert_eq!(
        read["markdown"],
        "# Fryer manual\n\nRead this before the first shift.\n\n## Closing\n\nDrain the oil and wipe the lid.\n\n## Opening\n\nSwitch the fryer on at six.\n\n",
    );
}

/// **A search for a word in a manual lands on the part that holds it, and says
/// which manual that is.** Two parts of one manual match, each naming the
/// document.
#[tokio::test]
async fn a_search_lands_on_a_part_and_names_the_manual() {
    let (_story, session) = Story::begin_with_session("bot:gamma").await;
    session.add("document:homer", "Fryer manual").await;
    session
        .call(
            "put_document",
            json!({"document": "document:homer", "markdown": MANUAL}),
        )
        .await;
    // An ordinary claim about the manual, which is not part of its text: it keeps
    // the manual's name, so asking by that name still reaches it.
    session
        .fact("document:homer", "reviewed by a colleague")
        .await;
    let found = session
        .call("search", json!({"query": "fryer"}))
        .await
        .json();
    let results = found["results"].as_array().expect("results");
    assert!(
        results
            .iter()
            .any(|hit| hit["content"] == "reviewed by a colleague"),
        "a claim about the manual is found by the manual's name: {found}"
    );
    let parts: Vec<&serde_json::Value> = results
        .iter()
        .filter(|hit| hit["document"]["handle"] == "document:homer")
        .collect();
    // **Both parts that hold the word are asserted**: the title part and the
    // opening. Grouping is a claim about more than one hit, so a search that found
    // one part and named its manual would pass a check that the manual was named.
    let contents: Vec<&str> = parts
        .iter()
        .filter_map(|hit| hit["content"].as_str())
        .collect();
    for held in [
        "# Fryer manual\n\nRead this before the first shift.",
        "## Opening\n\nSwitch the fryer on at six.",
    ] {
        assert!(
            contents.contains(&held),
            "{held} mentions the fryer and was found: {found}"
        );
    }
    // The closing part says nothing of the fryer, so it is not a hit.
    assert!(
        !contents.iter().any(|text| text.starts_with("## Closing")),
        "the closing part holds nothing asked for: {found}"
    );
    assert!(
        results
            .iter()
            .any(|hit| hit["hit"] == "entity" && hit["id"] == "document:homer"),
        "the manual itself is found by its name: {found}"
    );
    assert!(
        parts
            .iter()
            .all(|hit| hit["document"]["name"] == "Fryer manual"),
        "{found}"
    );
}

/// **A handle in a fence that opens a section is not linked, and the same handle
/// in a sentence after the fence is.** A rename leaves the fenced text as it was
/// written and moves the sentence's, and a walk in from the thing reaches the
/// document that mentions it in a sentence and not one that names it only inside a
/// fence.
#[tokio::test]
async fn a_section_that_opens_with_a_code_fence_keeps_what_is_inside_it_literal() {
    let (_story, session) = Story::begin_with_session("bot:gamma").await;
    session.add("document:homer", "Fryer manual").await;
    session.add("person:milhouse", "Milhouse").await;
    let markdown = "```text\nrun @person:milhouse and @person:nelson\n```\n\n## Notes\n\nask @person:milhouse about it\n";

    session
        .call(
            "put_document",
            json!({"document": "document:homer", "markdown": markdown}),
        )
        .await;

    session
        .call(
            "rename_entity",
            json!({"handle": "person:milhouse", "to": "person:bart"}),
        )
        .await;
    let renamed = session
        .call("read_document", json!({"document": "document:homer"}))
        .await
        .json();
    assert_eq!(
        renamed["markdown"],
        markdown.replace("ask @person:milhouse", "ask @person:bart"),
        "the fenced handle stays as written and the one in the notes follows the rename: {renamed}"
    );

    // A walk in from the thing reaches the document that mentions it in a
    // sentence and not one that names it only inside a fence.
    session.add("document:marge", "Griddle manual").await;
    session.add("person:ned-flanders", "Ned").await;
    session
        .call(
            "put_document",
            json!({
                "document": "document:marge",
                "markdown": "```\n@person:bart\n```\n\nplain words for @person:ned-flanders\n",
            }),
        )
        .await;
    session
        .call(
            "recall",
            json!({"subject": "person:bart", "follow": {"direction": "in"}}),
        )
        .await
        .says("document:homer")
        .never_says("document:marge");
    // …and the walk out from a document reaches what its sentences name and not
    // what its fence holds.
    session
        .call(
            "recall",
            json!({"subject": "document:homer", "follow": {"direction": "out"}}),
        )
        .await
        .says("person:bart");
    session
        .call(
            "recall",
            json!({"subject": "document:marge", "follow": {"direction": "out"}}),
        )
        .await
        .says("person:ned-flanders")
        .never_says("person:bart");
}

/// A paragraph of about a thousand characters, ending in a blank line.
fn paragraph() -> String {
    format!("{}\n\n", "word ".repeat(200).trim_end())
}

// --- a document as it stood on a day ------------------------------------------
//
// "What did the manual say before the last edit?" `read_document` takes `as_of`,
// a day or an instant, and answers with the sections as they stood then. Every
// story below writes on two different days, because a story that wrote on one
// day could not tell a read as of a day from a read of today.

const AUGUST: &str = "2026-08-03";
const SEPTEMBER: &str = "2026-09-15";
const OCTOBER: &str = "2026-10-08";

/// The addresses of the sections of [`MANUAL`], in the order they were put.
async fn manual_addresses(session: &super::dsl::Session) -> Vec<String> {
    let facts = session.recall("document:homer").await.json();
    facts["objects"][0]["facts"]
        .as_array()
        .expect("the document's records")
        .iter()
        .map(|fact| fact["address"].as_str().expect("an address").to_string())
        .collect()
}

/// **A section edited on a later day reads, as of the earlier day, as it was
/// then, and today's read is unchanged.** Three reads of one document: as of the
/// day it was put, as of a day between the two writes, and as of the day after the
/// edit. The pair is the point: the read as of the day before the edit and the
/// read of today differ, so the argument is doing something.
#[tokio::test]
async fn a_document_as_of_a_day_reads_that_days_wording_and_today_is_unchanged() {
    let (story, clock) = Story::begin_on_a_store_clock_that_moves("bot:gamma", AUGUST).await;
    let session = story.session().await;
    session.add("document:homer", "Fryer manual").await;
    session
        .call(
            "put_document",
            json!({"document": "document:homer", "markdown": MANUAL}),
        )
        .await;
    let opening = manual_addresses(&session).await[1].clone();

    clock.stating(OCTOBER.parse().expect("a day"));
    session
        .call(
            "update_fact",
            json!({
                "address": opening, "field": "details",
                "find": "at six", "replace": "at five",
            }),
        )
        .await;
    let edited = MANUAL.replace("at six", "at five");

    let today = session
        .call("read_document", json!({"document": "document:homer"}))
        .await
        .json();
    assert_eq!(today["markdown"], edited, "today reads the edit: {today}");
    assert!(
        today.get("as_of").is_none(),
        "a read with no as_of names no moment: {today}"
    );

    for day in [AUGUST, SEPTEMBER] {
        let then = session
            .call(
                "read_document",
                json!({"document": "document:homer", "as_of": day}),
            )
            .await
            .json();
        assert_eq!(
            then["markdown"], MANUAL,
            "as of {day} the wording is the one put in August: {then}"
        );
        assert_eq!(
            then["as_of"]["asked"], day,
            "the answer echoes the ask: {then}"
        );
        assert!(
            then["as_of"]["moment"]
                .as_str()
                .is_some_and(|moment| moment.starts_with(&format!("{day}T23:59:59"))),
            "a day means the end of that day, and the answer names the instant: {then}"
        );
    }

    let after = session
        .call(
            "read_document",
            json!({"document": "document:homer", "as_of": OCTOBER}),
        )
        .await
        .json();
    assert_eq!(
        after["markdown"], edited,
        "as of the day of the edit the edit is there: {after}"
    );
}

/// **A section made later is absent as of the earlier day, and one archived later
/// is present.** Paired in one document: the section put in October is not in the
/// August read, and the section archived in October is.
#[tokio::test]
async fn a_section_made_later_is_absent_and_one_archived_later_is_present() {
    let (story, clock) = Story::begin_on_a_store_clock_that_moves("bot:gamma", AUGUST).await;
    let session = story.session().await;
    session.add("document:homer", "Fryer manual").await;
    session
        .call(
            "put_document",
            json!({"document": "document:homer", "markdown": MANUAL}),
        )
        .await;
    let addresses = manual_addresses(&session).await;
    let (closing, opening) = (addresses[2].clone(), addresses[1].clone());

    clock.stating(OCTOBER.parse().expect("a day"));
    session
        .call(
            "put_document",
            json!({
                "document": "document:homer", "after": closing,
                "markdown": "## Cleaning\n\nWipe the fryer down each night.\n",
            }),
        )
        .await;
    session
        .call(
            "update_fact",
            json!({"address": opening, "status": "archived"}),
        )
        .await;

    let today = session
        .call("read_document", json!({"document": "document:homer"}))
        .await
        .json();
    let today_text = today["markdown"].as_str().expect("text");
    assert!(
        today_text.contains("Cleaning") && !today_text.contains("Opening"),
        "today has the new section and not the archived one: {today}"
    );

    let then = session
        .call(
            "read_document",
            json!({"document": "document:homer", "as_of": SEPTEMBER}),
        )
        .await
        .json();
    assert_eq!(
        then["markdown"], MANUAL,
        "as of September the manual is as it was put: the archived section is there and the later one is not: {then}"
    );
    assert!(
        then["archived_sections_left_out"].is_null(),
        "nothing had been archived yet, so nothing is counted as left out: {then}"
    );
}

/// **A section moved later reads, as of the earlier day, in the place it had.**
#[tokio::test]
async fn a_section_moved_later_reads_in_its_old_place_as_of_the_earlier_day() {
    let (story, clock) = Story::begin_on_a_store_clock_that_moves("bot:gamma", AUGUST).await;
    let session = story.session().await;
    session.add("document:homer", "Fryer manual").await;
    session
        .call(
            "put_document",
            json!({"document": "document:homer", "markdown": MANUAL}),
        )
        .await;
    let addresses = manual_addresses(&session).await;

    clock.stating(OCTOBER.parse().expect("a day"));
    session
        .call(
            "update_fact",
            json!({"address": addresses[2], "after": addresses[0]}),
        )
        .await;

    let today = session
        .call("read_document", json!({"document": "document:homer"}))
        .await
        .json();
    assert_ne!(
        today["markdown"], MANUAL,
        "the move changed today's read, or this story proves nothing: {today}"
    );
    let then = session
        .call(
            "read_document",
            json!({"document": "document:homer", "as_of": SEPTEMBER}),
        )
        .await
        .json();
    assert_eq!(
        then["markdown"], MANUAL,
        "as of September the closing is still last: {then}"
    );
    // The pair: as of a day after the move the section is in its new place.
    let after = session
        .call(
            "read_document",
            json!({"document": "document:homer", "as_of": OCTOBER}),
        )
        .await
        .json();
    assert_eq!(
        after["markdown"], today["markdown"],
        "as of the day of the move the closing has moved: {after}"
    );
}

// --- a document restored to a day --------------------------------------------
//
// "Put the manual back the way it was in September." `put_document` takes
// `restore_to`, a day or an instant, and writes that state back as new versions.
// History is never rewritten: a section that still stands is edited, a section
// archived since comes back as a new record that names the archived one in
// `derived_from`, and a section made since is archived.

/// The active record of a document whose words are `heading`, as recall serves it.
async fn active_section(session: &super::dsl::Session, heading: &str) -> serde_json::Value {
    let facts = session.recall("document:homer").await.json();
    facts["objects"][0]["facts"]
        .as_array()
        .expect("the document's records")
        .iter()
        .find(|fact| fact["content"] == heading && fact["status"] == "active")
        .unwrap_or_else(|| panic!("an active section {heading}: {facts}"))
        .clone()
}

/// Build the document the restore stories share: put on a day in August, then on a
/// day in October the opening is edited, a section is made and the closing is
/// archived. Answers the story, the clock, the session and the opening's and the
/// closing's addresses.
async fn manual_changed_in_october() -> (
    Story,
    jojobot_domain::memory::testing::ClockHandle,
    super::dsl::Session,
    String,
    String,
) {
    let (story, clock) = Story::begin_on_a_store_clock_that_moves("bot:gamma", AUGUST).await;
    let session = story.session().await;
    session.add("document:homer", "Fryer manual").await;
    session
        .call(
            "put_document",
            json!({"document": "document:homer", "markdown": MANUAL}),
        )
        .await;
    let addresses = manual_addresses(&session).await;
    let (opening, closing) = (addresses[1].clone(), addresses[2].clone());

    clock.stating(OCTOBER.parse().expect("a day"));
    session
        .call(
            "update_fact",
            json!({
                "address": opening, "field": "details",
                "find": "at six", "replace": "at five",
            }),
        )
        .await;
    session
        .call(
            "put_document",
            json!({
                "document": "document:homer", "after": closing,
                "markdown": "## Cleaning\n\nWipe the fryer down each night.\n",
            }),
        )
        .await;
    session
        .call(
            "update_fact",
            json!({"address": closing, "status": "archived"}),
        )
        .await;
    (story, clock, session, opening, closing)
}

/// **A restore puts the document back as the read of that day showed it, byte for
/// byte, and every earlier version stays readable.** The opening was edited, the
/// closing archived and a section made since: after the restore the whole read is
/// the September read; the opening has its edit and its restoration in its own
/// history; the closing is a NEW record naming the archived one; the section made
/// since is archived. A second restore to the same day changes nothing.
#[tokio::test]
async fn a_restore_puts_the_document_back_as_a_day_read_it_and_keeps_every_version() {
    let (_story, _clock, session, opening, closing) = manual_changed_in_october().await;
    let then = session
        .call(
            "read_document",
            json!({"document": "document:homer", "as_of": SEPTEMBER}),
        )
        .await
        .json();
    assert_eq!(then["markdown"], MANUAL, "the September read: {then}");
    let today = session
        .call("read_document", json!({"document": "document:homer"}))
        .await
        .json();
    assert_ne!(
        today["markdown"], then["markdown"],
        "the document moved since, or this story proves nothing: {today}"
    );

    session
        .call(
            "put_document",
            json!({"document": "document:homer", "restore_to": SEPTEMBER}),
        )
        .await;

    let now = session
        .call("read_document", json!({"document": "document:homer"}))
        .await
        .json();
    assert_eq!(
        now["markdown"], then["markdown"],
        "the whole read is the September read, byte for byte: {now}"
    );

    // The opening still stands, on its own address, with every version.
    let history = session
        .call(
            "recall",
            json!({"history_record": opening, "details": true}),
        )
        .await
        .json();
    let writes = history["objects"][0]["record_history"]["writes"]
        .as_array()
        .unwrap_or_else(|| panic!("the opening's writes: {history}"));
    let said = |needle: &str| writes.iter().any(|w| w.to_string().contains(needle));
    assert!(
        writes.len() >= 3 && said("at six") && said("at five"),
        "put, edit and restoration are all there: {history}"
    );

    // The closing was archived, so it comes back as a new record that names it.
    let back = active_section(&session, "## Closing").await;
    assert_ne!(
        back["address"], closing,
        "an archived claim has no un-archive, so the section is a new record: {back}"
    );
    assert_eq!(
        back["derived_from"], closing,
        "…and it names the one it restores: {back}"
    );

    // A second restore to the same day finds nothing to do.
    let again = session
        .call(
            "put_document",
            json!({"document": "document:homer", "restore_to": SEPTEMBER}),
        )
        .await
        .json();
    let after_again = session
        .call("read_document", json!({"document": "document:homer"}))
        .await
        .json();
    assert_eq!(
        after_again["markdown"], MANUAL,
        "a restore to the same day twice leaves the same page: {after_again}"
    );
    assert_eq!(
        again["restored"]["changed"], 0,
        "…and says it changed nothing: {again}"
    );
}

/// **A section that comes back after it was archived has the days of the moment it is restored
/// to**: the day after which it stops being good, and the day the thing in it happened. Days
/// that a later edit gave it stay with the archived record.
#[tokio::test]
async fn a_restored_section_has_the_days_of_that_moment() {
    let (story, clock) = Story::begin_on_a_store_clock_that_moves("bot:gamma", AUGUST).await;
    let session = story.session().await;
    session.add("document:homer", "Fryer manual").await;
    let put = json!({"document": "document:homer", "markdown": MANUAL});
    session.call("put_document", put).await;
    let closing = manual_addresses(&session).await[2].clone();
    let days = json!({
        "address": closing, "stale_after": "2027-01-31", "happened_at": "2026-08-02",
    });
    session.call("update_fact", days).await;

    clock.stating(OCTOBER.parse().expect("a day"));
    let later = json!({
        "address": closing, "stale_after": "2027-06-30", "happened_at": "2026-10-01",
    });
    session.call("update_fact", later).await;
    let archive = json!({"address": closing, "status": "archived"});
    session.call("update_fact", archive).await;
    let restore = json!({"document": "document:homer", "restore_to": SEPTEMBER});
    session.call("put_document", restore).await;

    let back = active_section(&session, "## Closing").await;
    assert_eq!(back["derived_from"], closing, "a new record: {back}");
    assert_eq!(back["stale_after"], "2027-01-31", "{back}");
    assert_eq!(back["happened_at"], "2026-08-02", "{back}");
}

/// **A restore that is refused at one of its writes leaves none of the others.**
/// The document is capped at the claims it holds, so the edited opening could be
/// put back and the closing could not come back as a new record. The log does
/// not grow and the page reads as it did before the call.
#[tokio::test]
async fn a_restore_refused_at_a_later_write_writes_nothing() {
    let (story, _clock, session, _opening, _closing) = manual_changed_in_october().await;
    // Only a bot above the writers may set the cap.
    story
        .as_bot("assistant")
        .await
        .call(
            "capture",
            json!({
                "subject": "document:homer", "content": "Keep this manual short",
                "sets": {"record_capacity": "4"},
            }),
        )
        .await;
    let today = session
        .call("read_document", json!({"document": "document:homer"}))
        .await
        .json();
    let events = story.log_events().await;

    let refused = session
        .refused(
            "put_document",
            json!({"document": "document:homer", "restore_to": SEPTEMBER}),
        )
        .await
        .json();

    assert!(
        refused.to_string().contains("record_capacity"),
        "the cap is what refuses it: {refused}"
    );
    assert_eq!(story.log_events().await, events, "{refused}");
    let after = session
        .call("read_document", json!({"document": "document:homer"}))
        .await
        .json();
    assert_eq!(after["markdown"], today["markdown"], "{after}");
}

/// **A restore that would change a section whose wording is testimony is refused
/// whole unless the call carries `confirmed_by_user`**, naming the sections and
/// the flag, and nothing is written. With the flag the testimony section comes
/// back as a new record that is still testimony and names the version restored.
#[tokio::test]
async fn a_restore_over_testimony_needs_the_operators_confirmation_or_changes_nothing() {
    let (story, clock) = Story::begin_on_a_store_clock_that_moves("bot:gamma", AUGUST).await;
    let session = story.session().await;
    session.add("document:homer", "Fryer manual").await;
    session
        .call(
            "put_document",
            json!({
                "document": "document:homer", "markdown": MANUAL,
                "provenance": "testimony",
            }),
        )
        .await;
    let opening = manual_addresses(&session).await[1].clone();
    clock.stating(OCTOBER.parse().expect("a day"));
    session
        .call(
            "update_fact",
            json!({
                "address": opening, "field": "details",
                "find": "at six", "replace": "at five",
            }),
        )
        .await;
    let edited = MANUAL.replace("at six", "at five");

    session
        .refused(
            "put_document",
            json!({"document": "document:homer", "restore_to": SEPTEMBER}),
        )
        .await
        .says("confirmed_by_user")
        .says(&opening);
    let unchanged = session
        .call("read_document", json!({"document": "document:homer"}))
        .await
        .json();
    assert_eq!(
        unchanged["markdown"], edited,
        "a refused restore wrote nothing: {unchanged}"
    );

    session
        .call(
            "put_document",
            json!({
                "document": "document:homer", "restore_to": SEPTEMBER,
                "confirmed_by_user": true,
            }),
        )
        .await;
    let restored = session
        .call("read_document", json!({"document": "document:homer"}))
        .await
        .json();
    assert_eq!(restored["markdown"], MANUAL, "{restored}");
    let back = active_section(&session, "## Opening").await;
    assert_eq!(
        back["provenance"], "testimony",
        "the restored wording keeps the provenance it had: {back}"
    );
    assert_eq!(
        back["derived_from"], opening,
        "…and names the version restored: {back}"
    );
}

/// The whole read of `document:homer`, taken in as many parts as it comes in.
async fn read_the_whole_manual(session: &super::dsl::Session) -> String {
    let mut read = String::new();
    let mut offset = 0;
    loop {
        let part = session
            .call(
                "read_document",
                json!({"document": "document:homer", "offset": offset}),
            )
            .await
            .json();
        read.push_str(part["markdown"].as_str().expect("a part has markdown"));
        match part["next_offset"].as_u64() {
            Some(next) => offset = next,
            None => return read,
        }
    }
}

/// "I restored the fryer manual to September and the end of the long section was
/// missing. Does restoring again bring it back?" A section too long for one
/// record is a heading and chunks that carry it on. The section is archived and
/// restored, and then the chunk that holds its last line is archived by hand: the
/// state a restore that stopped before its last write leaves. The same restore
/// sent again must bring that last line back where it is read, not write it
/// under the archived heading it copied.
///
/// **Paired**: the first restore reads whole, so the loss is the hand-archive and
/// not a cut that never worked; and a third restore writes nothing, so the second
/// brought back a section that stays.
#[tokio::test]
async fn a_restore_sent_again_after_a_chunk_was_lost_brings_back_every_chunk() {
    let (story, clock) = Story::begin_on_a_store_clock_that_moves("bot:gamma", AUGUST).await;
    let session = story.session().await;
    session.add("document:homer", "Fryer manual").await;
    let mut manual = String::from("# Big\n\n");
    for _ in 0..40 {
        manual.push_str(&paragraph());
    }
    manual.push_str("The tail ends here.\n");
    let put = session
        .call(
            "put_document",
            json!({"document": "document:homer", "markdown": manual}),
        )
        .await
        .json();
    assert!(
        put["cut_for_size"].as_u64().is_some_and(|n| n >= 1),
        "the section is cut into chunks: {put}"
    );
    assert_eq!(read_the_whole_manual(&session).await, manual, "put whole");

    // October: the heading is archived, which takes the section off the page.
    clock.stating(OCTOBER.parse().expect("a day"));
    let heading = manual_addresses(&session).await[0].clone();
    session
        .call(
            "update_fact",
            json!({"address": heading, "status": "archived"}),
        )
        .await;
    assert_ne!(
        read_the_whole_manual(&session).await,
        manual,
        "the section is gone, or this story proves nothing"
    );

    let restore = || {
        session.call(
            "put_document",
            json!({"document": "document:homer", "restore_to": SEPTEMBER}),
        )
    };
    restore().await;
    assert_eq!(
        read_the_whole_manual(&session).await,
        manual,
        "the first restore reads whole"
    );

    // The chunk that holds the last line, as the restore wrote it, is lost.
    // Recall serves the large chunks a few at a time, so read every page. The
    // first section's own chunks still stand under its archived heading; the
    // restore wrote its copy of the last line after them, so the newest record
    // holding the line is the restored one.
    let mut holding: Vec<(String, String)> = Vec::new();
    let mut offset = 0;
    loop {
        let page = session
            .call(
                "recall",
                json!({"subject": "document:homer", "facts": true, "details": true, "offset": offset}),
            )
            .await
            .json();
        let facts = page["objects"][0]["facts"]
            .as_array()
            .unwrap_or_else(|| panic!("a page of records: {page}"));
        holding.extend(
            facts
                .iter()
                .filter(|fact| {
                    fact["status"] == "active"
                        && ["content", "details"].iter().any(|part| {
                            fact[*part]
                                .as_str()
                                .is_some_and(|text| text.contains("The tail ends here."))
                        })
                })
                .map(|fact| {
                    (
                        fact["inserted_at"].as_str().unwrap_or_default().to_string(),
                        fact["address"].as_str().expect("an address").to_string(),
                    )
                }),
        );
        match page["not_shown"]["offset"].as_u64() {
            Some(next) => offset = next,
            None => break,
        }
    }
    let lost = holding.into_iter().max().map(|(_, address)| address);
    let lost = lost.expect("the restored chunk that holds the last line");
    session
        .call(
            "update_fact",
            json!({"address": lost, "status": "archived"}),
        )
        .await;
    assert_ne!(
        read_the_whole_manual(&session).await,
        manual,
        "the last line is gone, or this story proves nothing"
    );

    let second = restore().await.json();
    assert_eq!(
        read_the_whole_manual(&session).await,
        manual,
        "the restore sent again brings the last line back: {second}"
    );

    let third = restore().await.json();
    assert_eq!(
        third["restored"]["changed"], 0,
        "…and a further repeat writes nothing: {third}"
    );
}

/// "The manual is one very long line. I took the section off the page by
/// mistake; can I have it back?" A put cuts the line into records as large as
/// one answer carries. A restore gives each of them back.
#[tokio::test]
async fn a_restore_brings_back_a_section_that_was_cut_inside_one_line() {
    let (story, clock) = Story::begin_on_a_store_clock_that_moves("bot:gamma", AUGUST).await;
    let session = story.session().await;
    session.add("document:homer", "Fryer manual").await;
    let manual = format!("# Big\n\n{}The tail ends here.\n", "word ".repeat(8000));
    let put = session
        .call(
            "put_document",
            json!({"document": "document:homer", "markdown": manual}),
        )
        .await
        .json();
    assert!(
        put["cut_for_size"].as_u64().is_some_and(|n| n >= 1),
        "the line is cut: {put}"
    );

    clock.stating(OCTOBER.parse().expect("a day"));
    let heading = manual_addresses(&session).await[0].clone();
    session
        .call(
            "update_fact",
            json!({"address": heading, "status": "archived"}),
        )
        .await;
    assert_ne!(read_the_whole_manual(&session).await, manual);

    session
        .call(
            "put_document",
            json!({"document": "document:homer", "restore_to": SEPTEMBER}),
        )
        .await;
    assert_eq!(read_the_whole_manual(&session).await, manual);
}

/// "My manual names who to call. They changed their handle; does the manual
/// still name them?" A put stores a mention as a link to the thing, so a read
/// serves the handle the thing wears now.
#[tokio::test]
async fn a_manual_names_the_new_handle_of_a_thing_it_mentions() {
    let (_story, session) = Story::begin_with_session("bot:gamma").await;
    session.add("document:homer", "Fryer manual").await;
    session.add("person:lenny", "Lenny").await;
    session
        .call(
            "put_document",
            json!({"document": "document:homer",
                   "markdown": "# Fryer\n\nCall @person:lenny.\n"}),
        )
        .await;
    session
        .call(
            "rename_entity",
            json!({"handle": "person:lenny", "to": "person:milhouse"}),
        )
        .await;

    let read = read_the_whole_manual(&session).await;
    assert!(read.contains("person:milhouse"), "{read}");
    assert!(!read.contains("person:lenny"), "{read}");
}

/// Every record of `document:homer` that stands, across the pages recall serves
/// them in.
async fn standing_records(session: &super::dsl::Session) -> Vec<serde_json::Value> {
    let mut found = Vec::new();
    let mut offset = 0;
    loop {
        let page = session
            .call(
                "recall",
                json!({"subject": "document:homer", "facts": true, "details": true, "offset": offset}),
            )
            .await
            .json();
        let facts = page["objects"][0]["facts"]
            .as_array()
            .unwrap_or_else(|| panic!("a page of records: {page}"));
        found.extend(facts.iter().filter(|f| f["status"] == "active").cloned());
        match page["not_shown"]["offset"].as_u64() {
            Some(next) => offset = next,
            None => return found,
        }
    }
}

/// "I restored the closing, then fixed a word in it. If I restore September
/// again, do I get a second closing?" The closing is archived and restored, and
/// the restored closing is then edited. A restore sent again finds that copy by
/// the version it says it reproduces and puts its wording back on the SAME
/// record; it does not archive the copy and write a third closing.
///
/// **Paired in one read**: the page is the September page and the closing stands
/// on the address the first restore gave it, still saying which version it
/// reproduces.
#[tokio::test]
async fn an_edited_restored_copy_is_found_by_its_mark_and_put_back_in_place() {
    let (story, clock) = Story::begin_on_a_store_clock_that_moves("bot:gamma", AUGUST).await;
    let session = story.session().await;
    session.add("document:homer", "Fryer manual").await;
    session
        .call(
            "put_document",
            json!({"document": "document:homer", "markdown": MANUAL}),
        )
        .await;
    let closing = manual_addresses(&session).await[2].clone();
    clock.stating(OCTOBER.parse().expect("a day"));
    session
        .call(
            "update_fact",
            json!({"address": closing, "status": "archived"}),
        )
        .await;
    let restore = || {
        session.call(
            "put_document",
            json!({"document": "document:homer", "restore_to": SEPTEMBER}),
        )
    };
    restore().await;
    let copy = standing_records(&session)
        .await
        .into_iter()
        .find(|fact| fact["content"] == "## Closing")
        .expect("the restored closing");
    assert_eq!(copy["fields"]["restored_from"], closing, "{copy}");
    session
        .call(
            "update_fact",
            json!({
                "address": copy["address"], "field": "details",
                "find": "wipe the lid", "replace": "wipe the hood",
            }),
        )
        .await;
    assert_ne!(
        read_the_whole_manual(&session).await,
        MANUAL,
        "the copy was edited, or this story proves nothing"
    );

    let again = restore().await.json();
    assert_eq!(
        read_the_whole_manual(&session).await,
        MANUAL,
        "the September page: {again}"
    );
    let standing = standing_records(&session).await;
    let closings: Vec<_> = standing
        .iter()
        .filter(|fact| fact["content"] == "## Closing")
        .collect();
    assert_eq!(closings.len(), 1, "one closing stands: {standing:?}");
    assert_eq!(
        closings[0]["address"], copy["address"],
        "the copy was put back in place, not replaced: {again}"
    );
    assert_eq!(closings[0]["fields"]["restored_from"], closing);
}

/// **A restore sent again after the document was renamed finds the copy the
/// first one made.** The closing is archived and restored under the name the
/// document wore then; the document is renamed and the same restore is sent under
/// the new name. The copy names the version it reproduces by an address that
/// carries the old name, and the second restore has to read that address as the
/// version it stands for now. **Paired**: the first restore wrote, so the second
/// writing nothing is the rename being read and not a restore with nothing to do.
#[tokio::test]
async fn a_restore_sent_again_after_a_rename_finds_the_copy_it_made() {
    let (story, clock) = Story::begin_on_a_store_clock_that_moves("bot:gamma", AUGUST).await;
    let session = story.session().await;
    session.add("document:homer", "Fryer manual").await;
    session
        .call(
            "put_document",
            json!({"document": "document:homer", "markdown": MANUAL}),
        )
        .await;
    let closing = manual_addresses(&session).await[2].clone();
    clock.stating(OCTOBER.parse().expect("a day"));
    session
        .call(
            "update_fact",
            json!({"address": closing, "status": "archived"}),
        )
        .await;
    let first = session
        .call(
            "put_document",
            json!({"document": "document:homer", "restore_to": SEPTEMBER}),
        )
        .await
        .json();
    assert_eq!(first["restored"]["changed"], 1, "{first}");

    clock.stating("2026-11-02".parse().expect("a day"));
    session
        .call(
            "rename_entity",
            json!({"handle": "document:homer", "to": "document:marge"}),
        )
        .await;
    let again = session
        .call(
            "put_document",
            json!({"document": "document:marge", "restore_to": SEPTEMBER}),
        )
        .await
        .json();
    assert_eq!(
        again["restored"]["changed"], 0,
        "the copy was found, so nothing is written: {again}"
    );
    let read = session
        .call("read_document", json!({"document": "document:marge"}))
        .await
        .json();
    assert_eq!(read["markdown"], MANUAL, "{read}");
}

/// **A heading captured onto a document is a claim about it and no section, and
/// the refusals on the way name the verb that works.** The capture lands and the
/// document reads as before.
#[tokio::test]
async fn a_heading_captured_onto_a_document_points_to_put_document() {
    let (_story, session) = Story::begin_with_session("bot:gamma").await;
    session.past_first_contact().await;
    session.add("document:homer", "Fryer manual").await;
    session
        .call(
            "put_document",
            json!({"document": "document:homer", "markdown": MANUAL}),
        )
        .await;
    let before = session
        .call("read_document", json!({"document": "document:homer"}))
        .await
        .json();

    let captured = session
        .call(
            "capture",
            json!({"subject": "document:homer", "content": "## Cleaning",
                   "provenance": "testimony"}),
        )
        .await
        .json();
    let after = session
        .call("read_document", json!({"document": "document:homer"}))
        .await
        .json();
    assert_eq!(after["markdown"], before["markdown"], "{after}");

    assert!(
        captured["hint"]
            .as_str()
            .is_some_and(|hint| hint.contains("put_document")),
        "{captured}"
    );
    let loose = captured["address"].as_str().expect("the claim's address");
    let section =
        session.recall("document:homer").await.json()["objects"][0]["facts"][1]["address"]
            .as_str()
            .expect("a section has an address")
            .to_string();
    let placed = session
        .refused(
            "capture",
            json!({"subject": "document:homer", "content": "Wipe it",
                   "provenance": "testimony", "after": section}),
        )
        .await;
    placed.says("put_document");
    let moved_loose = session
        .refused("update_fact", json!({"address": loose, "after": section}))
        .await;
    moved_loose.says("put_document");
    let moved_behind_loose = session
        .refused("update_fact", json!({"address": section, "after": loose}))
        .await;
    moved_behind_loose.says("put_document");
}

/// What each live section of `document` sits at, by its first line.
async fn places(s: &Session, document: &str) -> Vec<(String, String)> {
    let recalled = s.recall(document).await.json();
    recalled["objects"][0]["facts"]
        .as_array()
        .expect("sections")
        .iter()
        .map(|fact| {
            (
                fact["content"].as_str().expect("a first line").to_string(),
                fact["fields"]["order"]
                    .as_str()
                    .expect("a place")
                    .to_string(),
            )
        })
        .collect()
}

/// The first lines of the sections as the page reads them, and that no two of them share a place.
async fn page_in_places_of_their_own(s: &Session, document: &str) -> Vec<String> {
    let held = places(s, document).await;
    let distinct: std::collections::BTreeSet<&String> = held.iter().map(|(_, at)| at).collect();
    assert_eq!(
        distinct.len(),
        held.len(),
        "two sections share a place: {held:?}"
    );
    let page = s
        .call("read_document", json!({"document": document}))
        .await
        .json();
    page["markdown"]
        .as_str()
        .expect("the page")
        .lines()
        .filter(|line| line.starts_with('#'))
        .map(str::to_string)
        .collect()
}

/// **Send `first`, hold its write, send `second` and let it finish, then let `first` go.**
/// `first` has made every read it makes outside the writer when `second` lands.
async fn one_lands_while_the_other_is_held<A, B>(
    story: &Story,
    first: impl std::future::Future<Output = A>,
    second: impl std::future::Future<Output = B>,
) {
    let held = story.holds_the_next_write();
    tokio::join!(first, async {
        held.reached().await;
        second.await;
        held.release();
    });
}

/// **Two people add to one manual at the same moment, and both additions stay.**
#[tokio::test]
async fn two_puts_at_once_keep_every_section_in_places_of_their_own() {
    let (story, session) = Story::begin_with_session("bot:gamma").await;
    session.add("document:homer", "Fryer manual").await;
    let put = session
        .call(
            "put_document",
            json!({"document": "document:homer", "markdown": "# Top\n\nfirst\n\n# End\n\nlast\n"}),
        )
        .await
        .json();
    let top = put["first"].clone();

    one_lands_while_the_other_is_held(
        &story,
        session.call(
            "put_document",
            json!({"document": "document:homer", "markdown": "# Alpha\n\na\n\n", "after": top}),
        ),
        session.call(
            "put_document",
            json!({"document": "document:homer", "markdown": "# Beta\n\nb\n\n", "after": top}),
        ),
    )
    .await;

    let mut lines = page_in_places_of_their_own(&session, "document:homer").await;
    lines.sort();
    assert_eq!(lines, ["# Alpha", "# Beta", "# End", "# Top"]);
}

/// **A section is added while another is moved to the same place, and neither is lost.** Both
/// orders of the two calls are asked, each on a manual of its own.
#[tokio::test]
async fn a_put_beside_a_move_keeps_every_section_in_places_of_their_own() {
    let (story, session) = Story::begin_with_session("bot:gamma").await;
    for (document, name, move_first) in [
        ("document:homer", "Fryer manual", true),
        ("document:marge", "Kitchen manual", false),
    ] {
        session.add(document, name).await;
        let put = session
            .call(
                "put_document",
                json!({"document": document,
                       "markdown": "# One\n\n1\n\n# Two\n\n2\n\n# Three\n\n3\n\n"}),
            )
            .await
            .json();
        let (one, three) = (put["first"].clone(), put["last"].clone());
        let moving = session.call("update_fact", json!({"address": three, "after": one}));
        let adding = session.call(
            "put_document",
            json!({"document": document, "markdown": "# Four\n\n4\n\n", "after": one}),
        );
        if move_first {
            one_lands_while_the_other_is_held(&story, moving, adding).await;
        } else {
            one_lands_while_the_other_is_held(&story, adding, moving).await;
        }

        let mut lines = page_in_places_of_their_own(&session, document).await;
        assert_eq!(
            lines.first().map(String::as_str),
            Some("# One"),
            "{lines:?}"
        );
        lines.sort();
        assert_eq!(lines, ["# Four", "# One", "# Three", "# Two"]);
    }
}
