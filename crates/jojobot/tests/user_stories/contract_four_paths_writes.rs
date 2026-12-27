//! **This file is a contract, not a story.**
//!
//! What the write verbs answer at their edges: an edit of a folded thing, a
//! write of copied read keys, a generated claim, a resent declaration, a merge
//! that widens a ceiling, and the notes a receipt carries.

use jojobot_domain::app::operations::OperationSpec;
use serde_json::{Value, json};

use super::dsl::{Session, Story};

/// The first object a recall of `handle` serves, with its claims.
async fn read(s: &Session, handle: &str) -> Value {
    s.call(
        "recall",
        json!({"subject": handle, "facts": true, "details": true,
               "review_marks": true, "reship": true}),
    )
    .await
    .json()["objects"][0]
        .clone()
}

/// What defrag's queue holds now.
async fn queue(defrag: &Session) -> Vec<String> {
    defrag
        .call("recall", json!({"unreviewed": true, "reship": true}))
        .await
        .ids()
}

/// The claims of a thing that carry a review stamp.
fn stamped(thing: &Value) -> Vec<Value> {
    thing["facts"]
        .as_array()
        .unwrap_or_else(|| panic!("the read serves claims: {thing}"))
        .iter()
        .filter(|fact| fact["fields"]["defragged_at"].is_string())
        .cloned()
        .collect()
}

/// **A folded handle takes no `sets` and no review mark**, and each refusal names
/// the survivor, which takes both.
#[tokio::test]
async fn sets_and_a_review_of_a_folded_thing_are_refused_naming_the_survivor() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("thing:kettle", "Kettle").await;
    s.add("thing:handcart", "Handcart").await;
    s.call(
        "merge_entities",
        json!({"duplicate": "thing:handcart", "survivor": "thing:kettle",
               "reason": "one thing, two names"}),
    )
    .await;
    let defrag = story.as_bot("bot:defrag").await;

    s.refused(
        "update_entity",
        json!({"handle": "thing:handcart", "sets": {"mood": "quiet"}}),
    )
    .await
    .says("thing:kettle");
    defrag
        .refused(
            "update_entity",
            json!({"handle": "thing:handcart", "reviewed": true}),
        )
        .await
        .says("thing:kettle");

    let untouched = read(&s, "thing:kettle").await;
    assert!(untouched["fields"]["mood"].is_null(), "{untouched}");
    assert!(queue(&defrag).await.contains(&"thing:kettle".to_string()));

    s.call(
        "update_entity",
        json!({"handle": "thing:kettle", "sets": {"mood": "quiet"}}),
    )
    .await;
    assert_eq!(read(&s, "thing:kettle").await["fields"]["mood"], "quiet");
    defrag
        .call(
            "update_entity",
            json!({"handle": "thing:kettle", "reviewed": true}),
        )
        .await;
    assert!(!queue(&defrag).await.contains(&"thing:kettle".to_string()));
}

/// **A review mark lands beside `sets` that hold only keys the server writes**,
/// which a caller copies from a read and which are dropped before the write.
#[tokio::test]
async fn a_review_sent_with_only_copied_read_keys_marks_the_thing() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("thing:kettle", "Kettle").await;
    s.add("thing:handcart", "Handcart").await;
    let defrag = story.as_bot("bot:defrag").await;
    defrag
        .call(
            "update_entity",
            json!({"handle": "thing:handcart", "reviewed": true}),
        )
        .await;
    let marks = stamped(&read(&defrag, "thing:handcart").await);
    let copied = marks[0]["fields"]["defragged_at"].clone();
    assert!(queue(&defrag).await.contains(&"thing:kettle".to_string()));

    defrag
        .call(
            "update_entity",
            json!({"handle": "thing:kettle", "reviewed": true,
                   "sets": {"defragged_at": copied}}),
        )
        .await;

    assert!(!queue(&defrag).await.contains(&"thing:kettle".to_string()));
    let kettle = read(&defrag, "thing:kettle").await;
    assert_eq!(stamped(&kettle).len(), 1, "{kettle}");
}

/// **A rename by defrag writes a claim that names no empty list of keys.**
#[tokio::test]
async fn a_label_edit_by_defrag_records_no_claim_of_keys_set() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("thing:kettle", "Kettle").await;
    let defrag = story.as_bot("bot:defrag").await;

    defrag
        .call(
            "update_entity",
            json!({"handle": "thing:kettle", "name": "Kettle Mk Two"}),
        )
        .await;

    let kettle = read(&defrag, "thing:kettle").await;
    assert_eq!(kettle["name"], "Kettle Mk Two", "{kettle}");
    let claims = stamped(&kettle);
    assert_eq!(claims.len(), 1, "{kettle}");
    let words = claims[0]["content"]
        .as_str()
        .unwrap_or_else(|| panic!("the claim has words: {kettle}"));
    assert!(words.contains("thing:kettle"), "{words:?}");
    assert!(!words.contains("  "), "{words:?}");
    assert!(!words.starts_with("Set "), "{words:?}");
}

/// **A declaration that changes nothing still spends its `request_id`**, so the
/// same call sent after a later declaration is a repeat and writes nothing.
#[tokio::test]
async fn a_declaration_that_changed_nothing_still_spends_its_request_id() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    let s = s.asking_whole();
    s.add("person:milhouse", "Milhouse").await;
    s.call(
        "capture",
        json!({"subject": "person:milhouse", "content": "counted",
               "provenance": "testimony", "sets": {"donuts": "1"}}),
    )
    .await;
    let narrow = json!({"name": "snacking", "fields": [{"key": "donuts"}]});
    let mut under_an_id = narrow.clone();
    under_an_id["request_id"] = json!("d1");
    let fitting = json!({"fits_type": "snacking", "kind": "person"});

    s.call("declare_type", narrow).await;
    let unchanged = s.call("declare_type", under_an_id.clone()).await.json();
    assert!(unchanged.get("repeat").is_none(), "{unchanged}");
    assert_eq!(
        s.call("recall", fitting.clone()).await.ids(),
        ["person:milhouse"]
    );

    s.call(
        "declare_type",
        json!({"name": "snacking", "fields": [{"key": "donuts"}, {"key": "buns"}]}),
    )
    .await;
    assert!(s.call("recall", fitting.clone()).await.ids().is_empty());

    let again = s.call("declare_type", under_an_id).await.json();
    assert_eq!(again["repeat"], true, "{again}");
    assert!(s.call("recall", fitting).await.ids().is_empty());
}

/// **A merge that would put a record ceiling on a thing is refused to a bot that
/// filled it**, when only the run of its earlier write says that it did.
#[tokio::test]
async fn a_merge_that_widens_a_ceiling_is_refused_to_a_filler_known_by_its_run() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:marge", "Marge").await;
    let earlier = story.as_bot("bot:marge").await;
    earlier
        .call(
            "add_entity",
            json!({"kind": "thread", "handle": "alpha", "name": "Alpha",
                   "source": "user-named", "root": true, "sets": {"mood": "quiet"}}),
        )
        .await;
    s.add("thread:beta", "Beta").await;
    s.call(
        "capture",
        json!({"subject": "thread:beta", "content": "how many notes it holds",
               "sets": {"record_capacity": "5"}}),
    )
    .await;
    let merge = json!({"duplicate": "thread:beta", "survivor": "thread:alpha",
                       "reason": "one line"});

    let later = story.as_bot("bot:marge").await;
    later
        .refused("merge_entities", merge.clone())
        .await
        .says("record_capacity");

    let assistant = story.as_bot("bot:assistant").await;
    assistant.call("merge_entities", merge).await;
    let alpha = read(&s, "thread:alpha").await;
    assert_eq!(alpha["fields"]["record_capacity"], "5", "{alpha}");
}

/// **An app's creation whose `sets` hold only copied read keys sets no key**, so
/// it is refused and the handle stays free.
#[tokio::test]
async fn an_app_creation_that_sets_only_copied_read_keys_makes_nothing() {
    const APP: &str = "springfield-maker";
    let grant: OperationSpec = serde_json::from_value(json!({
        "operation": "add_entity", "kinds": ["role"],
        "keys": ["watch_state", "settings_record"]
    }))
    .expect("a grant the server can hold");
    let (story, token) = Story::begin_serving_an_app("bot:marge", APP, vec![grant]).await;
    let creation = |sets: Value| {
        json!({"kind": "role", "handle": "delta", "name": "Delta",
               "source": "the maker", "sets": sets})
    };

    let (status, refused) = story
        .app_calls(
            &token,
            "add_entity",
            creation(json!({"settings_record": "true"})),
        )
        .await;
    assert_eq!(status, 409, "{refused}");
    assert_eq!(refused["refused"]["status"], "blocked", "{refused}");

    let (status, made) = story
        .app_calls(&token, "add_entity", creation(json!({"watch_state": "ok"})))
        .await;
    assert_eq!(status, 200, "{made}");
    assert_eq!(made["handle"], "role:delta", "{made}");
}

/// **A value equal to the build's default is no echo once the operator changed
/// the key**, because a reader is not served the default then.
#[tokio::test]
async fn a_default_written_over_a_changed_key_is_not_named_as_an_echo() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    let s = s.asking_whole();
    let shipped = read(&s, "bot:defrag").await["fields"]["one_liner"].clone();
    assert!(
        shipped.is_string(),
        "the build supplies a default: {shipped}"
    );
    let write = |value: Value| {
        json!({"subject": "bot:defrag", "content": "what it is for",
               "provenance": "testimony", "sets": {"one_liner": value}})
    };

    let echo = s.call("capture", write(shipped.clone())).await.json();
    assert!(echo["echoes_defaults"].is_array(), "{echo}");

    s.call("capture", write(json!("Keeps the shelves tidy")))
        .await;
    let back = s.call("capture", write(shipped.clone())).await.json();
    assert!(back.get("echoes_defaults").is_none(), "{back}");
    assert_eq!(read(&s, "bot:defrag").await["fields"]["one_liner"], shipped);
}

/// **A batch capture says what it stored differently from what was sent**: a due
/// moment computed onto an entry makes its provenance an inference.
#[tokio::test]
async fn a_batch_capture_reports_a_provenance_it_did_not_keep() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("list:alpha", "Alpha").await;
    let demoted = |answer: &Value| {
        answer["delta"].as_array().is_some_and(|all| {
            all.iter()
                .any(|d| d["field"] == "provenance" && d["stored"] == "inference")
        })
    };

    let kept = s
        .call(
            "capture",
            json!({"subject": "list:alpha", "entries": ["gamma"],
                   "provenance": "testimony"}),
        )
        .await
        .json();
    assert_eq!(kept["count"], 1, "{kept}");
    assert!(!demoted(&kept), "{kept}");

    let dated = s
        .call(
            "capture",
            json!({"subject": "list:alpha", "entries": ["omega"],
                   "provenance": "testimony", "sets": {"runs_out": "2027-06-01"}}),
        )
        .await
        .json();
    assert_eq!(dated["count"], 1, "{dated}");
    assert!(demoted(&dated), "{dated}");
}

/// **An unknown `check_in` word is a protocol error**, as every word of a closed
/// set that names nothing is.
#[tokio::test]
async fn an_unknown_check_in_word_is_a_protocol_error() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add_under("bot:otto", "rhythm:weekly-review", "Weekly review")
        .await;
    s.event_with(
        "rhythm:weekly-review",
        "every week",
        json!({"cadence_days": "7"}),
        &[],
    )
    .await;
    let turn = |word: &str| {
        json!({"subject": "rhythm:weekly-review", "content": "the review",
               "provenance": "testimony", "check_in": word})
    };

    let unknown = s.refusal_body("capture", turn("omega")).await;
    assert!(unknown["client_error"].is_string(), "{unknown}");

    let ran = s.call("capture", turn("ran")).await.json();
    assert!(ran["address"].is_string(), "{ran}");
}
