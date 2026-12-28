//! **What a caller sees of a run from its start to its wrap.**

use serde_json::json;

use super::chain_of_trust::{an_instance_with_an_operator, ask_and_read};
use super::dsl::Story;

/// An entry refused for what it says it works on, on a run that never wrote, leaves no record.
#[tokio::test]
async fn four_paths_a_refused_first_entry_leaves_no_record() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:gamma", "Gamma").await;
    let quiet = story.as_bot("bot:gamma").await;
    quiet
        .refused(
            "journal",
            json!({"entry": "one beat", "working_on": "work:theta"}),
        )
        .await;
    let runs = quiet
        .call("recall", json!({"kind": "session"}))
        .await
        .json();
    assert_eq!(runs["count"], 0, "{runs}");
}

/// With a limit of two runs, which later run first reads the thought as aged.
#[tokio::test]
async fn four_paths_a_thought_is_aged_at_the_second_later_run() {
    let (story, _s) = Story::begin_with_session("bot:otto").await;
    let owner = story.as_bot("bot:assistant").await;
    owner.add("bot:gamma", "Gamma").await;
    owner.add("thread:theta", "Theta line").await;
    owner
        .call(
            "capture",
            json!({"subject": "bot:gamma", "content": "how long a thought lasts",
                   "sets": {"thought_capacity": "3", "thought_ages_after_runs": "2"}}),
        )
        .await;
    let first = story.as_bot("bot:gamma").await;
    first
        .call(
            "capture",
            json!({"subject": "bot:gamma", "content": "the move is open",
                   "shape": "connection", "object": "thread:theta"}),
        )
        .await;
    first.wrap("wrote one thought").await;
    let mut aged = Vec::new();
    for beat in ["a second run", "a third run"] {
        let later = story.as_bot("bot:gamma").await;
        later.call("journal", json!({"entry": beat})).await;
        let read = later
            .call("recall", json!({"subject": "bot:gamma", "facts": true}))
            .await
            .json();
        aged.push(read["objects"][0]["room"]["aged_out"].as_u64());
        later.wrap("one beat").await;
    }
    assert_eq!(aged, [None, Some(1)]);
}

/// Asking for a code leaves the mail that waits for the asking bot as new.
#[tokio::test]
async fn four_paths_asking_for_a_code_leaves_the_bots_mail_new() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    an_instance_with_an_operator(&s).await;
    s.post("marge", "a job", "Count the chairs.").await;
    assert_eq!(story.mail_held_by("bot:marge").await, (1, 0, 0));
    ask_and_read(&story, "marge").await;
    assert_eq!(story.mail_held_by("bot:marge").await, (1, 0, 0));
}

/// A lost context reported by a wrapped run that its wrap code reopened.
#[tokio::test]
async fn four_paths_a_reopened_run_that_reports_compaction_is_answered_as_that_run() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:gamma", "Gamma").await;
    let first = story.as_bot("bot:gamma").await;
    let run = first.run().to_string();
    let wrapped = first
        .call("wrap_session", json!({"story": "the first sitting"}))
        .await;
    let code = wrapped.field("wrap_code");
    let (reopened, again) = story
        .call(
            "start_here",
            json!({"bot": "gamma", "resume": code, "brief": true}),
        )
        .await;
    let again = again.unwrap_or_else(|| panic!("the code reopens: {}", reopened.raw()));
    let reported = again
        .call("start_here", json!({"compacted": true, "brief": true}))
        .await
        .json();
    assert_eq!(reported["session"]["run"], run, "{reported}");
}
