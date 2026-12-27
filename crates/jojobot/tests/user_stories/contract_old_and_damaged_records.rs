//! **What a reader is served over a record that is old or damaged.** Each case
//! plants the record past the verbs, which write none of these shapes, and asks
//! through the served surface.

use serde_json::{Value, json};

use super::dsl::{Session, Story};

/// Otto keeps a status word of the operator's own, and a piece of work holds
/// it. Then the record that keeps the word is damaged: two merges lead it back
/// to itself.
async fn the_record_of_the_words_is_damaged() -> (Story, Session) {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    otto.event_with(
        "topic:instance",
        "how this instance names its columns",
        json!({
            "columns": "someday, next, now, waiting, done, review",
            "status_word/review": "done",
        }),
        &[],
    )
    .await;
    otto.add("project:sigma", "Sigma").await;
    otto.call(
        "add_entity",
        json!({"kind": "work", "handle": "gamma", "name": "Gamma", "parent": "project:sigma",
               "source": "user-named", "sets": {"status": "review"}}),
    )
    .await;
    otto.add("topic:theta", "Theta").await;
    story.merge_loop("topic:instance", "topic:theta").await;
    // The damage is there: a read of the damaged record says it cannot read it.
    let read = otto
        .call("recall", json!({"subject": "topic:instance"}))
        .await
        .json();
    assert_eq!(read["unreadable"][0]["handle"], "topic:instance", "{read}");
    (story, otto)
}

/// Which of `reads` the server refused, each with its answer.
async fn refused_among(otto: &Session, reads: &[(&str, Value)]) -> Vec<String> {
    let mut refused = Vec::new();
    for (tool, args) in reads {
        let body = otto.refusal_body(tool, args.clone()).await;
        if body["status"] == "blocked" {
            refused.push(format!("{tool} {args}: {body}"));
        }
    }
    refused
}

/// **A read that asks nothing of the operator's status words is answered** over
/// a damaged record of them: a thing, a filter on the status as it is written,
/// a search, a list and a boot.
#[tokio::test]
async fn a_damaged_record_of_the_status_words_leaves_other_reads_answered() {
    let (story, otto) = the_record_of_the_words_is_damaged().await;

    let refused = refused_among(
        &otto,
        &[
            ("recall", json!({"subject": "work:gamma", "facts": true})),
            ("recall", json!({"kind": "work"})),
            (
                "recall",
                json!({"kind": "work", "where": "status = review"}),
            ),
            ("search", json!({"query": "Gamma"})),
            ("list_entities", json!({"kind": "work"})),
        ],
    )
    .await;
    assert_eq!(refused, Vec::<String>::new());

    story.as_bot("bot:assistant").await;
}

/// **A question that uses the operator's status words never answers in
/// silence** over a damaged record of them: it refuses, or it answers and names
/// the record it could not read. Either way the answer carries that record's
/// handle.
#[tokio::test]
async fn a_damaged_record_of_the_status_words_is_named_by_every_status_question() {
    let (_story, otto) = the_record_of_the_words_is_damaged().await;
    let inputs = json!({"project": "project:sigma"});

    let mut silent = Vec::new();
    for question in [
        json!({"view": "ready"}),
        json!({"view": "due"}),
        json!({"view": "board", "inputs": inputs}),
        json!({"view": "plan", "inputs": inputs}),
    ] {
        let body = otto.refusal_body("recall", question.clone()).await;
        if !body.to_string().contains("topic:instance") {
            silent.push(format!("recall {question}: {body}"));
        }
    }
    assert_eq!(silent, Vec::<String>::new());
}

/// **A claim of a folded thing that no merge lists is named** by a read of the
/// thing it was folded into, so it is not lost without a word.
#[tokio::test]
async fn a_claim_that_no_merge_lists_is_named() {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    otto.add("thing:gamma", "Gamma").await;
    otto.add("thing:theta", "Theta").await;
    otto.event_with("thing:gamma", "a thing said of gamma", json!({}), &[])
        .await;
    story
        .merge_listing_no_claims("thing:gamma", "thing:theta")
        .await;

    let read = otto
        .call("recall", json!({"subject": "thing:theta", "facts": true}))
        .await
        .json();
    let left_out = &read["objects"][0]["claims_left_out"];
    assert_eq!(left_out["count"], 1, "{read}");
    assert_eq!(left_out["claims"][0]["address"], "thing:gamma#f1", "{read}");
}

/// What the bot holds under `working_on` as a reader sees it, or none.
async fn working_on(reader: &Session, bot: &str) -> Option<String> {
    let read = reader.call("recall", json!({"subject": bot})).await;
    read.json()["objects"][0]["fields"]["working_on"]
        .as_str()
        .map(str::to_string)
}

/// **An old `working_on` whose write names no run takes the run of its claim**:
/// it shows while that run is live and not after the run wraps.
#[tokio::test]
async fn an_old_working_on_without_a_run_takes_the_run_of_its_claim() {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    otto.add("work:gamma", "Gamma").await;
    // A journal entry, so the run the old claim names is one jojobot keeps.
    otto.call("journal", json!({"entry": "on gamma"})).await;
    let reader = story.as_bot("bot:assistant").await;
    story
        .old_claim_of_run(
            otto.run(),
            "bot:otto",
            "on gamma",
            &[("working_on", "work:gamma")],
        )
        .await;

    let read = reader
        .call("recall", json!({"subject": "bot:otto", "facts": true}))
        .await
        .json();
    assert_eq!(
        read["objects"][0]["fields"]["working_on"], "work:gamma",
        "{read}"
    );

    otto.call("wrap_session", json!({"story": "done for now"}))
        .await;
    assert_eq!(working_on(&reader, "bot:otto").await, None);
}
