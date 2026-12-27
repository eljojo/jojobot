//! "The server came back up. Is what I wrote still there, and can I carry on?"
//!
//! A manual, a charter, a type and a run's own notes are written, the server
//! starts again over what it stored, and each one reads as it did. The next
//! write lands on top of it.

use serde_json::{Value, json};

use super::dsl::{Session, Story};

const MANUAL: &str = "# Fryer\n\nRead this first.\n\n## Opening\n\nLight it at six.\n";

async fn manual(s: &Session) -> Value {
    s.call("read_document", json!({"document": "document:homer"}))
        .await
        .json()
}

#[tokio::test]
async fn a_manual_reads_the_same_after_a_restart_and_takes_a_new_part() {
    let (story, s) = Story::begin_with_session("bot:gamma").await;
    s.add("document:homer", "Fryer manual").await;
    let put = s
        .call(
            "put_document",
            json!({"document": "document:homer", "markdown": MANUAL}),
        )
        .await
        .json();
    assert_eq!(put["sections"], 2, "{put}");
    let written = manual(&s).await;
    assert_eq!(written["markdown"], MANUAL, "{written}");

    let later = story.restarted().await;
    let s = later.as_bot("bot:gamma").await;
    let read = manual(&s).await;
    assert_eq!(read["markdown"], MANUAL, "{read}");
    assert_eq!(read["name"], "Fryer manual", "{read}");

    // The address the first server handed out still names the last part.
    let added = s
        .call(
            "put_document",
            json!({"document": "document:homer", "after": put["last"],
                   "markdown": "## Closing\n\nTurn it off.\n"}),
        )
        .await
        .json();
    assert_eq!(added["sections"], 1, "{added}");
    let grown = manual(&s).await["markdown"].clone();
    assert_eq!(
        grown,
        format!("{MANUAL}\n## Closing\n\nTurn it off.\n"),
        "the new part follows the old ones"
    );
}

#[tokio::test]
async fn a_rewritten_charter_is_the_one_a_boot_hands_over_after_a_restart() {
    let (story, s) = Story::begin_with_session("bot:gamma").await;
    s.add("bot:delta", "Delta").await;
    for prose in ["Holds the plan.", "Holds the ledger."] {
        let receipt = s
            .call("set_charter", json!({"bot": "bot:delta", "prose": prose}))
            .await
            .json();
        assert_eq!(receipt["bot"], "bot:delta", "{receipt}");
        assert_eq!(receipt["charter_bytes"], prose.len(), "{receipt}");
    }

    let later = story.restarted().await;
    let s = later.as_bot("bot:gamma").await;
    let read = s
        .call("recall", json!({"subject": "bot:delta", "prose": true}))
        .await
        .json();
    assert_eq!(read["objects"][0]["prose"], "Holds the ledger.", "{read}");
    let boot = later
        .call("start_here", json!({"bot": "delta"}))
        .await
        .0
        .json();
    assert_eq!(boot["identity"]["charter"], "Holds the ledger.", "{boot}");
}

async fn kettle_visits(s: &Session) -> Value {
    s.call("recall", json!({"subject": "thing:kettle", "reship": true}))
        .await
        .json()["objects"][0]["fields"]["visits"]
        .clone()
}

async fn visit(s: &Session, count: &str) {
    s.call(
        "capture",
        json!({"subject": "thing:kettle", "content": format!("visited {count} more"),
               "provenance": "testimony", "sets": {"visits": count}}),
    )
    .await;
}

#[tokio::test]
async fn a_declared_counter_still_counts_after_a_restart() {
    let (story, s) = Story::begin_with_session("bot:gamma").await;
    let declared = s
        .call(
            "declare_type",
            json!({"name": "tally",
                   "fields": [{"key": "visits", "holds": "number", "folds": "sum"}]}),
        )
        .await
        .json();
    assert_eq!(declared["type"]["name"], "tally", "{declared}");
    s.add("thing:kettle", "Kettle").await;
    visit(&s, "3").await;
    visit(&s, "5").await;
    assert_eq!(kettle_visits(&s).await, "8");

    let later = story.restarted().await;
    let s = later.as_bot("bot:gamma").await;
    assert_eq!(kettle_visits(&s).await, "8");
    visit(&s, "2").await;
    assert_eq!(kettle_visits(&s).await, "10", "the key still adds up");
    let fits = s.call("recall", json!({"answers_type": "tally"})).await;
    fits.says("thing:kettle");
}

/// The chronology of a run, as `recall` serves it with prose.
async fn chronology(s: &Session, run: &str) -> String {
    let read = s
        .call(
            "recall",
            json!({"subject": format!("session:{run}"), "prose": true}),
        )
        .await
        .json();
    read["objects"][0]["prose"]
        .as_str()
        .unwrap_or_else(|| panic!("a run answers with its chronology: {read}"))
        .to_string()
}

/// What the run says it is on, as the list of the bot's runs shows it.
async fn focus_of(s: &Session, run: &str) -> Value {
    let listed = s.call("list_runs", json!({})).await.json();
    listed["runs"]
        .as_array()
        .expect("runs are a list")
        .iter()
        .find(|held| held["run"] == run)
        .unwrap_or_else(|| panic!("the run is listed: {listed}"))["working_on"]
        .clone()
}

#[tokio::test]
async fn a_runs_notes_its_focus_and_its_work_read_the_same_after_a_restart() {
    let (story, s) = Story::begin_with_session("bot:gamma").await;
    s.add("work:sigma", "Sigma").await;
    let beat = s
        .call(
            "journal",
            json!({"entry": "lit the kiln", "focus": "watching the kiln",
                   "working_on": "work:sigma"}),
        )
        .await
        .json();
    assert_eq!(beat["focus"], "watching the kiln", "{beat}");
    // A beat that sends no focus and no work keeps both.
    s.call("journal", json!({"entry": "the kiln is warm"}))
        .await;
    s.call("amend_journal", json!({"entry": "the kiln is hot"}))
        .await;
    let written = chronology(&s, s.run()).await;
    assert!(written.contains("lit the kiln"), "{written}");
    assert!(written.contains("the kiln is hot"), "{written}");
    assert!(!written.contains("the kiln is warm"), "{written}");

    let later = story.restarted().await;
    let reader = later.as_bot("bot:gamma").await;
    assert_eq!(chronology(&reader, s.run()).await, written);
    assert_eq!(focus_of(&reader, s.run()).await, "watching the kiln");
    let bot = reader
        .call("recall", json!({"subject": "bot:gamma"}))
        .await
        .json();
    assert_eq!(
        bot["objects"][0]["fields"]["working_on"], "work:sigma",
        "{bot}"
    );
}

/// An empty `working_on` takes the work off the bot.
#[tokio::test]
async fn a_bot_that_stops_working_on_a_thing_holds_no_work() {
    let (story, s) = Story::begin_with_session("bot:gamma").await;
    s.add("work:sigma", "Sigma").await;
    let work = async |s: &Session| {
        s.call("recall", json!({"subject": "bot:gamma", "reship": true}))
            .await
            .json()["objects"][0]["fields"]["working_on"]
            .clone()
    };
    s.call(
        "journal",
        json!({"entry": "starting", "working_on": "work:sigma"}),
    )
    .await;
    assert_eq!(work(&s).await, "work:sigma");
    s.call("journal", json!({"entry": "done", "working_on": ""}))
        .await;
    assert_eq!(work(&s).await, Value::Null);

    let later = story.restarted().await;
    let s = later.as_bot("bot:gamma").await;
    assert_eq!(work(&s).await, Value::Null);
}

/// A beat may name a thing nobody made. The entry is kept and says so.
#[tokio::test]
async fn a_note_naming_a_thing_nobody_made_is_kept_and_marked() {
    let (story, s) = Story::begin_with_session("bot:gamma").await;
    s.call("journal", json!({"entry": "asked @person:nelson"}))
        .await;
    let written = chronology(&s, s.run()).await;
    assert!(
        written.contains("@person:nelson (no such handle)"),
        "{written}"
    );
    s.call("amend_journal", json!({"entry": "told @person:nelson"}))
        .await;
    let amended = chronology(&s, s.run()).await;
    assert!(
        amended.contains("told @person:nelson (no such handle)"),
        "{amended}"
    );

    let later = story.restarted().await;
    let reader = later.as_bot("bot:gamma").await;
    assert_eq!(chronology(&reader, s.run()).await, amended);
}
