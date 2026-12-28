//! "A write that the release refused is still refused, and one that named a thing another way
//! still reaches it."

use serde_json::{Value, json};

use super::dsl::{Session, Story};

async fn written(s: &Session, subject: &str, content: &str, extra: Value) -> String {
    let mut args = json!({"subject": subject, "content": content, "provenance": "testimony"});
    for (key, value) in extra.as_object().into_iter().flatten() {
        args[key] = value.clone();
    }
    s.call("capture", args).await.field("address")
}

async fn held(s: &Session, subject: &str) -> Value {
    s.call("recall", json!({"subject": subject, "reship": true}))
        .await
        .json()["objects"][0]["fields"]
        .clone()
}

/// An archive that sends the day again would still take it off the promise.
#[tokio::test]
async fn an_archive_that_would_take_a_promise_day_off_is_refused() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.call(
        "add_entity",
        json!({"kind": "promise", "handle": "alpha", "name": "Alpha", "source": "user-named",
               "parent": "bot:otto", "sets": {"promised_by": "2027-03-01"}}),
    )
    .await;
    let before = held(&s, "promise:alpha").await;

    s.refused(
        "update_fact",
        json!({"address": "promise:alpha#f1", "status": "archived",
               "sets": {"promised_by": "2027-03-01"}}),
    )
    .await;
    assert_eq!(held(&s, "promise:alpha").await, before);
}

/// An archive that uncovers `done` finishes the thing, and its list still has an open entry.
#[tokio::test]
async fn an_archive_that_uncovers_done_over_an_open_entry_is_refused() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("project:alpha", "Alpha").await;
    written(
        &s,
        "project:alpha",
        "was finished",
        json!({"sets": {"status": "done"}}),
    )
    .await;
    let next = written(
        &s,
        "project:alpha",
        "opened again",
        json!({"sets": {"status": "next"}}),
    )
    .await;
    s.call(
        "add_entity",
        json!({"kind": "list", "handle": "packing", "name": "Packing", "source": "user-named",
               "parent": "project:alpha", "sets": {"tick": "sink"}}),
    )
    .await;
    written(&s, "list:packing", "tent", json!({})).await;
    let before = held(&s, "project:alpha").await;

    s.refused(
        "update_fact",
        json!({"address": next, "status": "archived", "sets": {"status": "next"}}),
    )
    .await;
    assert_eq!(held(&s, "project:alpha").await, before);
}

/// A bot does not write its own ceiling, not even with the value it already has, nor clear it.
#[tokio::test]
async fn a_bot_does_not_send_its_own_ceiling_even_unchanged() {
    for key in ["rule_seats", "thought_capacity", "record_capacity"] {
        let (story, s) = Story::begin_with_session("bot:otto").await;
        s.add("bot:delta", "Delta").await;
        let mut ceiling = json!({});
        ceiling[key] = json!("3");
        written(
            &s,
            "bot:delta",
            "has room for three",
            json!({"sets": ceiling}),
        )
        .await;
        let delta = story.as_bot("bot:delta").await;
        let own = written(&delta, "bot:delta", "a note of its own", json!({})).await;
        let before = held(&delta, "bot:delta").await;

        delta
            .refused("update_fact", json!({"address": own, "sets": ceiling}))
            .await;
        delta
            .refused(
                "update_fact",
                json!({"address": own, "clear_fields": [key]}),
            )
            .await;
        assert_eq!(held(&delta, "bot:delta").await, before, "{key}");
    }
}

/// A new claim is held as an edit is: the value that already stands is refused too.
#[tokio::test]
async fn a_bot_does_not_capture_its_own_ceiling_at_the_value_that_stands() {
    for key in ["rule_seats", "thought_capacity", "record_capacity"] {
        let (story, s) = Story::begin_with_session("bot:otto").await;
        s.add("bot:delta", "Delta").await;
        let mut ceiling = json!({});
        ceiling[key] = json!("3");
        written(
            &s,
            "bot:delta",
            "has room for three",
            json!({"sets": ceiling}),
        )
        .await;
        let delta = story.as_bot("bot:delta").await;
        let before = held(&delta, "bot:delta").await;

        delta
            .refused(
                "capture",
                json!({"subject": "bot:delta", "content": "has room for three", "sets": ceiling}),
            )
            .await;
        assert_eq!(held(&delta, "bot:delta").await, before, "{key}");
    }
}

/// Two marks made one at a time, then both in one call under one request id.
#[tokio::test]
async fn a_bulk_review_under_a_request_id_marks_every_thing() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("topic:alpha", "Alpha").await;
    s.add("topic:beta", "Beta").await;
    written(&s, "topic:alpha", "a note", json!({})).await;
    written(&s, "topic:beta", "a note", json!({})).await;
    let defrag = story.as_bot("bot:defrag").await;
    for handle in ["topic:alpha", "topic:beta"] {
        defrag
            .call("update_entity", json!({"handle": handle, "reviewed": true}))
            .await;
    }
    let both = json!({"handle": "topic:alpha,topic:beta", "reviewed": true,
                      "request_id": "review-both"});
    let first = defrag.call("update_entity", both.clone()).await.json();
    assert_eq!(first["reviewed"]["count"], 2, "{first}");
    assert!(!first.to_string().contains("blocked"), "{first}");
}

async fn numbered(s: &Session) {
    s.add("topic:rules-springfield", "Springfield rules").await;
    written(
        s,
        "topic:rules-springfield",
        "numbers its rules",
        json!({"sets": {"numbers_by": "number"}}),
    )
    .await;
}

/// A thing named by its number is taken off a list key.
#[tokio::test]
async fn a_numbered_name_is_taken_off_a_list_key() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    numbered(&s).await;
    s.call(
        "add_entity",
        json!({"kind": "decision", "handle": "springfield-12", "name": "Leads",
               "source": "user-named", "parent": "topic:rules-springfield",
               "sets": {"number": "12"}}),
    )
    .await;
    s.add("work:alpha", "Alpha").await;
    let need = written(
        &s,
        "work:alpha",
        "waits",
        json!({"sets": {"depends_on": "decision:springfield-12"}}),
    )
    .await;

    s.call(
        "update_fact",
        json!({"address": need,
               "sets_remove": {"depends_on": "topic:rules-springfield/12"}}),
    )
    .await;
    let fields = held(&s, "work:alpha").await;
    assert!(
        !fields.to_string().contains("springfield-12"),
        "the need is off: {fields}"
    );

    s.add("work:beta", "Beta").await;
    written(
        &s,
        "work:beta",
        "waits",
        json!({"sets": {"depends_on": "decision:springfield-12"}}),
    )
    .await;
    written(
        &s,
        "work:beta",
        "waits no more",
        json!({"sets_remove": {"depends_on": "topic:rules-springfield/12"}}),
    )
    .await;
    let fields = held(&s, "work:beta").await;
    assert!(
        !fields.to_string().contains("springfield-12"),
        "the need is off: {fields}"
    );
}

/// An entry goes after one named by the number of its list.
#[tokio::test]
async fn an_entry_goes_after_one_named_by_a_list_number() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    numbered(&s).await;
    s.call(
        "add_entity",
        json!({"kind": "list", "handle": "packing", "name": "Packing", "source": "user-named",
               "parent": "topic:rules-springfield",
               "sets": {"number": "20", "tick": "sink", "numbers_by": "number"}}),
    )
    .await;
    let tent = written(&s, "list:packing", "tent", json!({})).await;
    written(&s, "list:packing", "stove", json!({})).await;
    let local = tent.split_once('#').expect("an address").1;

    s.call(
        "capture",
        json!({"subject": "list:packing", "content": "map",
               "after": format!("topic:rules-springfield/20#{local}")}),
    )
    .await;
    assert_eq!(
        super::lists::read_back(&s, "list:packing").await,
        ["tent", "map", "stove"]
    );
}

/// The receipt of an edit of a claim an app wrote still says the app wrote it.
#[tokio::test]
async fn an_archive_of_an_app_claim_says_the_app_wrote_it() {
    let (story, token) =
        Story::begin_with_an_app("bot:marge", "alpha-deployer", "thread:alpha", &["host"]).await;
    let s = story.session().await;
    s.add("thread:alpha", "Deploys of the alpha service").await;
    let body = json!({"attempt_id": "attempt-1", "fields": {"host": "springfield-ci"}});
    let (status, landed) = story.app_posts(&token, body).await;
    assert_eq!(status, 201, "{landed}");

    let archived = s
        .call(
            "update_fact",
            json!({"address": landed["address"], "status": "archived"}),
        )
        .await
        .json();
    assert_eq!(
        archived["recorded_by"]["app"], "alpha-deployer",
        "{archived}"
    );
}

/// Two spellings of one key that differ only in space are refused, not merged into one.
#[tokio::test]
async fn a_key_sent_twice_with_and_without_space_is_refused() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("thing:alpha", "Alpha").await;

    s.refused(
        "capture",
        json!({"subject": "thing:alpha", "content": "painted",
               "sets": {"color": "red", "color ": "blue"}}),
    )
    .await;
    let held = written(&s, "thing:alpha", "kept", json!({})).await;
    s.refused(
        "update_fact",
        json!({"address": held, "sets": {"color": "red", "color ": "blue"}}),
    )
    .await;
}

/// Only a bot above the writers of a thing sets how many records it takes.
#[tokio::test]
async fn a_bot_does_not_set_the_record_ceiling_of_a_bot_that_wrote_on_itself() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:nelson", "Nelson").await;
    s.add("bot:gamma", "Gamma").await;
    let nelson = story.as_bot("bot:nelson").await;
    written(&nelson, "bot:nelson", "a note of its own", json!({})).await;
    let gamma = story.as_bot("bot:gamma").await;

    gamma
        .refused(
            "capture",
            json!({"subject": "bot:nelson", "content": "takes three",
                   "sets": {"record_capacity": "3"}}),
        )
        .await;
}

/// A claim's own label names a manager, and that manager closes a loop.
#[tokio::test]
async fn a_manager_does_not_label_a_report_as_its_own_manager() {
    let (_story, s) = Story::begin_with_session("bot:alpha").await;
    s.call(
        "add_entity",
        json!({"kind": "bot", "handle": "beta", "name": "Beta", "source": "user-named",
               "sets": {"reports_to": "bot:alpha"}}),
    )
    .await;

    s.refused(
        "capture",
        json!({"subject": "bot:beta", "content": "Beta manages Beta.",
               "provenance": "testimony", "fields": {"reports_to": "bot:beta"}}),
    )
    .await;
}

/// A bot request by the assistant for a bot whose manager was taken off after.
async fn a_request_for_an_unmanaged_bot() -> (Story, Session) {
    let story = Story::begin("bot:otto").await;
    let (booted, s) = story
        .call(
            "start_here",
            json!({"bot": "assistant", "resume": "new", "brief": true}),
        )
        .await;
    let s = s.unwrap_or_else(|| panic!("the assistant boots: {}", booted.json()));
    s.call(
        "add_entity",
        json!({"kind": "bot", "handle": "homer", "name": "Homer", "source": "user-named",
               "sets": {"reports_to": "bot:assistant"}}),
    )
    .await;
    s.add("machine:theta", "Theta").await;
    s.call(
        "add_entity",
        json!({"kind": "bot-request", "handle": "alpha", "name": "Homer runs",
               "source": "user-named",
               "sets": {"target_bot": "bot:homer", "desired": "running",
                        "machine": "machine:theta", "model": "model-a", "bound_app": "beta"}}),
    )
    .await;
    s.call(
        "update_fact",
        json!({"address": "bot:homer#f1", "clear_fields": ["reports_to"]}),
    )
    .await;
    assert!(held(&s, "bot:homer").await.get("reports_to").is_none());
    (story, s)
}

/// A request has no manager of its own, so none is set on it.
#[tokio::test]
async fn a_request_is_not_given_a_manager() {
    let (_story, s) = a_request_for_an_unmanaged_bot().await;
    let before = held(&s, "bot-request:alpha").await;

    s.refused(
        "capture",
        json!({"subject": "bot-request:alpha", "content": "Alpha has a manager.",
               "provenance": "testimony", "sets": {"reports_to": "bot:homer"}}),
    )
    .await;
    assert_eq!(held(&s, "bot-request:alpha").await, before);
}

/// jojobot counts the number of a request, so no caller takes it off by name.
#[tokio::test]
async fn a_request_number_is_not_cleared_through_another_claim() {
    let (_story, s) = a_request_for_an_unmanaged_bot().await;
    let note = written(&s, "bot-request:alpha", "A note.", json!({})).await;
    let before = held(&s, "bot-request:alpha").await;

    s.refused(
        "update_fact",
        json!({"address": note, "clear_fields": ["generation"]}),
    )
    .await;
    assert_eq!(held(&s, "bot-request:alpha").await, before);
}

/// Nelson and gamma both wrote on nelson, which takes nine records.
async fn a_thing_two_bots_wrote_on() -> (Story, Session, Session, String) {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:nelson", "Nelson").await;
    s.add("bot:gamma", "Gamma").await;
    written(
        &s,
        "bot:nelson",
        "takes nine",
        json!({"sets": {"record_capacity": "9"}}),
    )
    .await;
    let nelson = story.as_bot("bot:nelson").await;
    let note = written(
        &nelson,
        "bot:nelson",
        "a note of its own",
        json!({"provenance": "inference"}),
    )
    .await;
    let gamma = story.as_bot("bot:gamma").await;
    written(&gamma, "bot:nelson", "a note by gamma", json!({})).await;
    (story, s, gamma, note)
}

/// A bot that writes into a thing does not name how many records it takes.
#[tokio::test]
async fn a_writer_does_not_name_the_record_number_on_a_claim() {
    let (_story, _s, gamma, note) = a_thing_two_bots_wrote_on().await;
    let before = held(&gamma, "bot:nelson").await;

    for edit in [
        json!({"address": note, "fields": {"record_capacity": "8"}}),
        json!({"address": note, "clear_fields": ["record_capacity"]}),
    ] {
        let refused = gamma.refused("update_fact", edit).await;
        assert_eq!(refused.json()["refusal_code"], "KeyNotYours");
    }
    assert_eq!(held(&gamma, "bot:nelson").await, before);
}

/// The number that stands moves nothing, and neither does taking off a number nothing holds.
#[tokio::test]
async fn a_writer_sends_the_record_number_that_stands() {
    let (_story, s, gamma, note) = a_thing_two_bots_wrote_on().await;

    gamma
        .call(
            "update_fact",
            json!({"address": note, "fields": {"record_capacity": "9"}}),
        )
        .await;
    s.add("project:alpha", "Alpha").await;
    let other = written(&gamma, "project:alpha", "a note", json!({})).await;
    gamma
        .call(
            "update_fact",
            json!({"address": other, "clear_fields": ["record_capacity"]}),
        )
        .await;
    assert_eq!(held(&gamma, "bot:nelson").await["record_capacity"], "9");
}

/// The older name of a manager is another word than the one held, and it is judged as written.
#[tokio::test]
async fn a_bot_does_not_set_a_manager_by_the_name_it_wore_before() {
    let (story, s) = Story::begin_with_session("bot:alpha").await;
    s.add("bot:gamma", "Gamma").await;
    s.call(
        "add_entity",
        json!({"kind": "bot", "handle": "beta", "name": "Beta", "source": "user-named",
               "sets": {"reports_to": "bot:alpha"}}),
    )
    .await;
    s.call(
        "rename_entity",
        json!({"handle": "bot:alpha", "to": "bot:kappa"}),
    )
    .await;
    let gamma = story.as_bot("bot:gamma").await;
    let note = written(&gamma, "bot:beta", "a note by gamma", json!({})).await;

    gamma
        .refused(
            "update_fact",
            json!({"address": note, "sets": {"reports_to": "bot:alpha"}}),
        )
        .await;
}

/// An archive names no status, so it finishes no work, whatever it uncovers.
#[tokio::test]
async fn an_archive_that_uncovers_done_over_an_open_entry_lands() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("project:alpha", "Alpha").await;
    written(
        &s,
        "project:alpha",
        "was finished",
        json!({"sets": {"status": "done"}}),
    )
    .await;
    let next = written(
        &s,
        "project:alpha",
        "opened again",
        json!({"sets": {"status": "next"}}),
    )
    .await;
    s.call(
        "add_entity",
        json!({"kind": "list", "handle": "packing", "name": "Packing", "source": "user-named",
               "parent": "project:alpha", "sets": {"tick": "sink"}}),
    )
    .await;
    written(&s, "list:packing", "tent", json!({})).await;

    s.call(
        "update_fact",
        json!({"address": next, "status": "archived"}),
    )
    .await;
    assert_eq!(held(&s, "project:alpha").await["status"], "done");
}

/// The same for a need that is not met.
#[tokio::test]
async fn an_archive_that_uncovers_done_over_an_unmet_need_lands() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("work:alpha", "Alpha").await;
    s.add("work:beta", "Beta").await;
    written(
        &s,
        "work:alpha",
        "was finished",
        json!({"sets": {"status": "done"}}),
    )
    .await;
    let next = written(
        &s,
        "work:alpha",
        "opened again",
        json!({"sets": {"status": "next"}}),
    )
    .await;
    written(
        &s,
        "work:alpha",
        "needs beta",
        json!({"sets": {"depends_on": "work:beta"}}),
    )
    .await;

    s.call(
        "update_fact",
        json!({"address": next, "status": "archived"}),
    )
    .await;
    assert_eq!(held(&s, "work:alpha").await["status"], "done");
}
