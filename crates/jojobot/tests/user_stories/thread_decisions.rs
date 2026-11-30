//! "The kitchen renovation has been going for months. When I ask my assistant
//! where it stands, does it say what we decided, or what it found out?"
//!
//! A thread collects research, and good research rarely says what was chosen. A
//! session that reads the research first comes away well informed and
//! confidently wrong. **A decision is its own child of the thread, of the
//! `decision` kind, and reading the thread puts its standing decisions first**,
//! whatever else the answer holds. A decision that changes is never reworded: a
//! new decision names the one it replaces, and the old one is archived with its
//! reason.

use serde_json::{Value, json};

use super::dsl::{Session, Story};

pub(super) const KITCHEN: &str = "thread:simpson-kitchen";

/// The handles of an answer's objects, in the order they came back.
pub(super) fn handles(answer: &Value) -> Vec<String> {
    answer["objects"]
        .as_array()
        .map(|all| {
            all.iter()
                .filter_map(|o| o["id"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// The object of this handle in an answer.
pub(super) fn the_object<'a>(answer: &'a Value, handle: &str) -> &'a Value {
    answer["objects"]
        .as_array()
        .and_then(|all| all.iter().find(|o| o["id"] == handle))
        .unwrap_or_else(|| panic!("{handle} is in the answer: {answer}"))
}

/// The kitchen thread, two standing decisions under it and ten small pieces of
/// research on the thread itself.
pub(super) async fn a_kitchen_with_two_decisions_and_ten_findings(s: &Session) {
    s.add(KITCHEN, "The Simpsons' kitchen renovation").await;
    s.add_under(KITCHEN, "decision:cabinets-oak", "Cabinets in oak")
        .await;
    s.fact(
        "decision:cabinets-oak",
        "Marge decided the cabinets are oak, not painted pine",
    )
    .await;
    s.add_under(KITCHEN, "decision:floor-tile", "Floor in tile")
        .await;
    s.fact(
        "decision:floor-tile",
        "Homer decided the floor is slate tile, not vinyl",
    )
    .await;
    for finding in 1..=10 {
        let content =
            format!("finding {finding}: a contractor quoted a different price for the work");
        if finding == 1 {
            // A thread holds three live records unless it sets its own number, so
            // the first finding gives the kitchen room for the research.
            s.call(
                "capture",
                json!({
                    "subject": KITCHEN, "content": content, "provenance": "testimony",
                    "sets": {"record_capacity": "20"},
                }),
            )
            .await;
        } else {
            s.fact(KITCHEN, &content).await;
        }
    }
}

/// **A cold read of the thread shows what was decided before what was found.**
/// The decisions are children, with their words, ahead of the thread itself and
/// its ten findings, and nobody asked for records.
#[tokio::test]
async fn a_cold_read_of_a_thread_puts_its_decisions_before_its_research() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    a_kitchen_with_two_decisions_and_ten_findings(&s).await;

    let read = s.call("recall", json!({"subject": KITCHEN})).await;
    let answer = read.json();
    assert_eq!(
        handles(&answer),
        vec!["decision:cabinets-oak", "decision:floor-tile", KITCHEN],
        "the standing decisions come first, then the thread: {answer}"
    );
    for (decision, words) in [
        ("decision:cabinets-oak", "oak"),
        ("decision:floor-tile", "slate"),
    ] {
        let facts = the_object(&answer, decision)["facts"]
            .as_array()
            .unwrap_or_else(|| panic!("{decision} carries its words unasked: {answer}"))
            .clone();
        assert!(
            facts[0]["content"].as_str().unwrap_or("").contains(words),
            "{decision} says what was decided: {facts:?}"
        );
    }
    // The positive the next lines rest on: the thread is in the same answer, and
    // its research is behind the pointer rather than in front of the decisions.
    let thread = the_object(&answer, KITCHEN);
    assert!(
        thread.get("facts").is_none(),
        "the research was not asked for: {thread}"
    );
    read.never_says("finding 3");
}

/// **A thread nobody decided anything under answers as it always did**: itself,
/// alone, with nothing added in front of it.
#[tokio::test]
async fn a_thread_with_no_decisions_answers_alone() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add(KITCHEN, "The Simpsons' kitchen renovation").await;
    s.fact(KITCHEN, "finding 1: the old cabinets are rotten")
        .await;
    s.add("project:atlas", "Atlas").await;
    s.add_under("project:atlas", "work:phi", "Phi").await;
    s.add_under("project:atlas", "decision:sink-copper", "Sink")
        .await;
    s.fact("decision:sink-copper", "the sink is copper").await;

    let thread = s.call("recall", json!({"subject": KITCHEN})).await.json();
    assert_eq!(handles(&thread), vec![KITCHEN], "{thread}");
    // A decision is a thread's child. What sits under anything else is not pulled
    // in front of its parent.
    let project = s
        .call("recall", json!({"subject": "project:atlas"}))
        .await
        .json();
    assert_eq!(handles(&project), vec!["project:atlas"], "{project}");
}

/// **A decision that changes is never reworded.** The new decision is a child of
/// its own whose record names the old one; the old child is archived with its
/// reason. The thread then shows only the replacement first, says what it left
/// out, and the old decision still reads, as archived, by its own handle.
#[tokio::test]
async fn a_superseded_decision_reads_as_archived_and_its_replacement_leads() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    a_kitchen_with_two_decisions_and_ten_findings(&s).await;
    let old = s
        .call(
            "recall",
            json!({"subject": "decision:cabinets-oak", "facts": true}),
        )
        .await
        .json();
    let old_record = old["objects"][0]["facts"][0]["address"]
        .as_str()
        .expect("the old decision's record has an address")
        .to_string();

    s.add_under(KITCHEN, "decision:cabinets-walnut", "Cabinets in walnut")
        .await;
    s.call(
        "capture",
        json!({
            "subject": "decision:cabinets-walnut",
            "content": "Marge decided the cabinets are walnut after the oak went over budget",
            "provenance": "testimony",
            "derived_from": old_record,
        }),
    )
    .await;
    s.call(
        "archive_entity",
        json!({
            "handle": "decision:cabinets-oak",
            "reason": "replaced by decision:cabinets-walnut once the oak went over budget",
        }),
    )
    .await;

    let read = s.call("recall", json!({"subject": KITCHEN})).await;
    let answer = read.json();
    assert_eq!(
        handles(&answer),
        vec!["decision:cabinets-walnut", "decision:floor-tile", KITCHEN],
        "only the replacement leads, beside the decision nobody changed: {answer}"
    );
    let replacement = the_object(&answer, "decision:cabinets-walnut");
    assert_eq!(
        replacement["facts"][0]["derived_from"], old_record,
        "the replacement points at the record it replaces: {replacement}"
    );
    assert!(
        answer["decisions_archived"]
            .to_string()
            .contains("decision:cabinets-oak"),
        "the answer names the decision it left out: {answer}"
    );

    // The old decision is still there, as it was said, and reads as archived.
    let gone = s
        .call(
            "recall",
            json!({"subject": "decision:cabinets-oak", "facts": true}),
        )
        .await;
    gone.says("oak");
    gone.says("replaced by decision:cabinets-walnut");
}
