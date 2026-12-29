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
    story.merge_loop("topic:theta", "topic:instance").await;
    // The damage is there: the record says so of itself, beside what it holds.
    let read = otto
        .call("recall", json!({"subject": "topic:instance"}))
        .await
        .json();
    let record = &read["objects"][0];
    assert!(record["fields"]["merge_loop"].is_string(), "{read}");
    assert_eq!(record["fields"]["status_word/review"], "done", "{read}");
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

/// **A question that uses the operator's status words is answered with them** over
/// a damaged record of them: work that their word calls done is on the board and
/// is neither ready nor due.
#[tokio::test]
async fn a_damaged_record_of_the_status_words_still_answers_every_status_question() {
    let (_story, otto) = the_record_of_the_words_is_damaged().await;
    let inputs = json!({"project": "project:sigma"});

    for (question, held) in [
        (json!({"view": "ready"}), false),
        (json!({"view": "due"}), false),
        (json!({"view": "board", "inputs": inputs}), true),
        (json!({"view": "plan", "inputs": inputs}), false),
    ] {
        let found = otto.call("recall", question.clone()).await.json();
        assert_eq!(
            found["objects"].to_string().contains("work:gamma"),
            held,
            "{question}: {found}"
        );
    }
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
    let derived = json!({"subject": "thing:theta", "content": "worked out from it",
                         "derived_from": "thing:gamma#f1"});
    otto.call("capture", derived).await;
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

    // Its address answers its own history and what was worked out from it. An edit by it is
    // told where the thing went.
    let history = json!({"history_record": "thing:gamma#f1"});
    otto.call("recall", history)
        .await
        .says("a thing said of gamma");
    let edit = json!({"address": "thing:gamma#f1", "content": "another thing said"});
    otto.refused("update_fact", edit).await.says("thing:theta");
    let built_on = json!({"built_on": "thing:gamma#f1"});
    let built_on = otto.call("recall", built_on).await.json();
    let claims = &built_on["built_on"]["claims"];
    assert_eq!(claims[0]["address"], "thing:theta#f1", "{built_on}");
}

/// **A view whose stored `where` does not read answers a call that brings its
/// own**, which runs in its place. A call that brings none is refused, and the
/// refusal names the view and that way on.
#[tokio::test]
async fn a_view_whose_stored_line_does_not_read_answers_a_call_that_brings_its_own() {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    otto.add("view:gamma", "Gamma").await;
    otto.call(
        "add_entity",
        json!({"kind": "work", "handle": "theta", "name": "Theta", "source": "user-named",
               "sets": {"status": "next"}}),
    )
    .await;
    // A journal entry, so the run the old claim names is one jojobot keeps.
    otto.call("journal", json!({"entry": "on gamma"})).await;
    let old = [("selects", "work"), ("where", "status == next")];
    story
        .old_claim_of_run(otto.run(), "view:gamma", "work that is next", &old)
        .await;

    otto.refused("recall", json!({"view": "gamma"}))
        .await
        .says("gamma")
        .says("==")
        .says("where");
    let own = json!({"view": "gamma", "where": "status = next"});
    assert_eq!(otto.call("recall", own).await.ids(), ["work:theta"]);
}

/// **A view that holds a filter this build cannot read is refused by its name**,
/// because the caller wrote none of the filter.
#[tokio::test]
async fn a_view_that_holds_a_filter_nobody_can_read_is_refused_by_its_name() {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    otto.add("view:gamma", "Gamma").await;
    otto.call("journal", json!({"entry": "on gamma"})).await;
    let old = [("key", "status"), ("value", "next"), ("compare", "beyond")];
    story
        .old_claim_of_run(otto.run(), "view:gamma", "work past next", &old)
        .await;

    otto.refused("recall", json!({"view": "gamma", "kind": "work"}))
        .await
        .says("gamma")
        .says("beyond");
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

/// **The date in an old claim of the operator is moved only by the session that wrote the claim.** The
/// date reaches the thing, so the day it falls due follows. Another session is refused, and moves
/// nothing.
#[tokio::test]
async fn another_session_does_not_move_the_date_in_an_old_claim_of_the_operator() {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    otto.add("thing:gamma", "Gamma").await;
    // A journal entry, so the run the old claim names is one jojobot keeps.
    otto.call("journal", json!({"entry": "on gamma"})).await;
    let old = [("runs_out", "2027-03-01")];
    let claim = story
        .old_claim_of_run(otto.run(), "thing:gamma", "the permit ends", &old)
        .await;
    let said = json!({"address": claim, "provenance": "testimony", "confirmed_by_user": true});
    otto.call("update_fact", said).await;
    let other = story.as_bot("bot:assistant").await;
    let held = async || {
        let read = json!({"subject": "thing:gamma", "facts": true, "reship": true});
        other.call("recall", read).await.json()["objects"][0].clone()
    };

    let before = held().await;
    assert_eq!(before["facts"][0]["provenance"], "testimony", "{before}");
    let edit = json!({"address": claim, "fields": {"runs_out": "2027-04-01"}});
    let refused = other.refused("update_fact", edit.clone()).await;
    refused.says("TestimonyRewritten");
    assert_eq!(held().await, before);

    otto.call("update_fact", edit).await;
    let after = held().await;
    assert_eq!(after["fields"]["due_on"], "2027-04-01", "{after}");
}

/// **A damaged thing that a claim names is told of in the receipt as any other**: it
/// received none of the claim's keys.
#[tokio::test]
async fn a_receipt_names_a_damaged_thing_that_did_not_receive_the_keys() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("org:mr-plow", "Mr. Plow").await;
    s.add("thing:gamma", "The bent wheel").await;
    s.add("thing:theta", "The spare tarp").await;
    s.add("thing:the-furnace", "The Furnace").await;
    story.merge_loop("thing:gamma", "thing:theta").await;

    let landed = s
        .call(
            "capture",
            json!({"subject": "org:mr-plow", "provenance": "testimony",
                   "content": "the plan for the bent wheel and the furnace lapses in March",
                   "sets": {"runs_out": "2027-03-01"}}),
        )
        .await
        .json();

    assert_eq!(
        landed["a_named_thing_did_not_receive_them"],
        json!(["thing:gamma", "thing:the-furnace"]),
        "{landed}"
    );
}

#[tokio::test]
async fn a_need_that_can_never_finish_is_named_beside_a_damaged_one() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("work:alpha", "Alpha").await;
    s.add("work:gamma", "The bent wheel").await;
    s.add("work:theta", "The spare tarp").await;
    s.add("person:milhouse", "Milhouse").await;
    s.call(
        "capture",
        json!({"subject": "work:alpha", "content": "it waits", "provenance": "testimony",
               "sets": {"depends_on": "work:gamma"}}),
    )
    .await;
    story.merge_loop("work:gamma", "work:theta").await;

    let landed = s
        .call(
            "capture",
            json!({"subject": "work:alpha", "content": "it waits on two", "provenance": "testimony",
                   "sets_add": {"depends_on": "person:milhouse"}}),
        )
        .await
        .json();

    let hint = landed["hint"].to_string();
    assert!(hint.contains("person:milhouse"), "{landed}");
}
