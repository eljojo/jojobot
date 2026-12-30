//! "These two were one thing. Who moved what, and what did each of them say
//! before they were one?"
//!
//! **A merge says two things were one, and the history of the survivor has to
//! say so too.** A reader asking what a thing used to be called, or which run
//! changed it, gets the writes of the thing it absorbed along with its own, and
//! each write names the thing that made it. A child the fold moved under the
//! survivor shows the move as a version of its own, with the run that made it.

use serde_json::{Value, json};

use super::dsl::Story;

/// The versions an entity's history answers with.
fn versions_of(answer: &super::dsl::Answer) -> Vec<Value> {
    answer.json()["objects"][0]["entity_history"]["versions"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

/// **A child under a folded thing is served under the survivor, and its history
/// says which run moved it.**
#[tokio::test]
async fn a_merge_shows_in_the_history_of_a_child_it_moved() {
    let story = Story::begin("bot:otto").await;

    // ── Spring · a child under the thing that will be folded ──────────────────
    let spring = story.session_on("2026-04-14", None).await;
    spring.add("thing:commuter-bike", "Commuter bike").await;
    spring.add("thing:red-bike", "Red bike").await;
    spring
        .add_under("thing:commuter-bike", "thing:brass-bell", "Brass bell")
        .await;
    let spring_run = spring.run().to_string();
    spring.wrap("made the three").await;

    // ── Autumn · another run folds the parent into the other thing ────────────
    let autumn = story.session_on("2026-09-15", Some("new")).await;
    autumn
        .merge_entities(
            "thing:commuter-bike",
            "thing:red-bike",
            "the same bike entered twice",
            None,
        )
        .await;
    let autumn_run = autumn.run().to_string();
    assert_ne!(
        spring_run, autumn_run,
        "two runs, or the story proves nothing"
    );

    // ── Winter · the question ─────────────────────────────────────────────────
    let winter = story.session_on("2026-12-20", Some("new")).await;
    let now = winter.recall("thing:brass-bell").await;
    assert_eq!(
        now.json()["objects"][0]["parent"],
        "thing:red-bike",
        "{}",
        now.raw()
    );

    let asked = winter
        .shape(
            "who moved it under the survivor?",
            json!({"history_record": "thing:brass-bell"}),
        )
        .await;
    let versions = versions_of(&asked);
    assert_eq!(
        versions.len(),
        2,
        "the creation and the move are two versions: {}",
        asked.raw()
    );
    assert_eq!(versions[0]["parent"], "thing:commuter-bike");
    assert_eq!(versions[0]["run"], spring_run.as_str());
    assert_eq!(
        versions[1]["parent"],
        "thing:red-bike",
        "the move is not in the child's history: {}",
        asked.raw()
    );
    assert_eq!(
        versions[1]["run"],
        autumn_run.as_str(),
        "the move does not name the run that made it: {}",
        asked.raw()
    );
}

/// **The survivor's history holds the folded thing's versions**, each marked
/// with the handle of the thing that wrote it, in the order they happened.
/// A thing nothing was folded into shows only its own.
#[tokio::test]
async fn the_history_of_a_survivor_holds_the_versions_of_the_thing_folded_into_it() {
    let story = Story::begin("bot:otto").await;

    // ── Spring · two things, each written twice, their writes interleaved ──────
    let spring = story.session_on("2026-04-14", None).await;
    spring.add("thing:red-bike", "Red bike").await;
    spring.add("thing:commuter-bike", "Commuter bike").await;
    spring
        .call(
            "update_entity",
            json!({"handle": "thing:red-bike", "name": "Red bike with a basket"}),
        )
        .await;
    spring
        .call(
            "update_entity",
            json!({"handle": "thing:commuter-bike", "name": "Commuter bike with a basket"}),
        )
        .await;
    spring.add("thing:brass-bell", "Brass bell").await;
    spring.wrap("made them").await;

    // ── Autumn · they are one thing ───────────────────────────────────────────
    let autumn = story.session_on("2026-09-15", Some("new")).await;
    autumn
        .merge_entities(
            "thing:commuter-bike",
            "thing:red-bike",
            "the same bike entered twice",
            None,
        )
        .await;
    let autumn_run = autumn.run().to_string();

    // ── Winter · the question ─────────────────────────────────────────────────
    let winter = story.session_on("2026-12-20", Some("new")).await;
    let asked = winter
        .shape(
            "what did both of them say?",
            json!({"history_record": "thing:red-bike"}),
        )
        .await;
    let versions = versions_of(&asked);
    let seen: Vec<(String, String)> = versions
        .iter()
        .map(|v| {
            (
                v["thing"].as_str().unwrap_or("-").to_string(),
                v["name"].as_str().unwrap_or("-").to_string(),
            )
        })
        .collect();
    let expected: Vec<(String, String)> = [
        ("thing:red-bike", "Red bike"),
        ("thing:commuter-bike", "Commuter bike"),
        ("thing:red-bike", "Red bike with a basket"),
        ("thing:commuter-bike", "Commuter bike with a basket"),
        ("thing:commuter-bike", "Commuter bike with a basket"),
    ]
    .iter()
    .map(|(thing, name)| (thing.to_string(), name.to_string()))
    .collect();
    assert_eq!(
        seen,
        expected,
        "the survivor's history is not both things in time order: {}",
        asked.raw()
    );
    let nth: Vec<u64> = versions.iter().filter_map(|v| v["nth"].as_u64()).collect();
    assert_eq!(nth, vec![1, 2, 3, 4, 5], "{}", asked.raw());
    assert_eq!(
        versions[4]["run"],
        autumn_run.as_str(),
        "the fold's own version does not name its run: {}",
        asked.raw()
    );

    // A thing nothing was folded into shows only its own, and marks none.
    let alone = winter
        .shape(
            "and one never merged?",
            json!({"history_record": "thing:brass-bell"}),
        )
        .await;
    let alone = versions_of(&alone);
    assert_eq!(alone.len(), 1);
    assert!(
        alone[0].get("thing").is_none(),
        "a thing that was never merged marks its versions: {}",
        alone[0]
    );
}

/// **A merge never hands mail to other readers.** Mail left for a bot keeps the bot from being
/// folded into a person or a thing. The operator is never folded into anything, with mail or
/// without. The pairs are a bot folded into a bot, whose mail goes along, and a person entered
/// twice, who is folded into the operator.
#[tokio::test]
async fn a_merge_that_would_hand_mail_to_other_readers_is_refused() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    for (handle, name) in [
        ("person:milhouse", "Milhouse"),
        ("person:lisa", "Lisa"),
        ("bot:marge", "Marge"),
        ("bot:theta", "Theta"),
        ("thing:gamma", "Gamma"),
    ] {
        s.add(handle, name).await;
    }
    s.call(
        "capture",
        json!({"subject": "topic:instance", "content": "who runs this",
               "sets": {"operator": "person:milhouse"}}),
    )
    .await;
    story.permit_operator_posts("bot:otto").await;
    s.call(
        "post_message",
        json!({"to": "person:milhouse", "body": "for you alone"}),
    )
    .await;
    s.call(
        "post_message",
        json!({"to": "bot:marge", "body": "the flue is cold"}),
    )
    .await;

    let (unseats, hands_over) = (
        "MergeWouldUnseatTheOperator",
        "MergeWouldChangeWhoMayReadMail",
    );
    for (duplicate, survivor, code) in [
        ("person:milhouse", "bot:theta", hands_over),
        ("person:milhouse", "person:lisa", unseats),
        ("bot:marge", "person:milhouse", hands_over),
        ("bot:marge", "thing:gamma", hands_over),
    ] {
        let merge =
            json!({"duplicate": duplicate, "survivor": survivor, "reason": "entered twice"});
        let refused = s.refused("merge_entities", merge).await;
        let said = refused.json();
        assert_eq!(said["refusal_code"], code, "{said}");
    }
    let theta = story.as_bot("bot:theta").await;
    let read = theta.call("read_mailbox", json!({})).await;
    assert_eq!(read.json()["count"], 0, "{}", read.raw());

    let head = story.as_bot("bot:assistant").await;
    head.merge_entities("bot:marge", "bot:theta", "the same bot entered twice", None)
        .await;
    let read = theta.call("read_mailbox", json!({})).await;
    assert!(read.raw().contains("the flue is cold"), "{}", read.raw());
    s.merge_entities("person:lisa", "person:milhouse", "entered twice", None)
        .await;
}

/// **The settings record stays where it is.** Who may write the operator is read from it, so no
/// bot, the assistant included, gets one of these through.
async fn the_settings_record_refuses(calls: &[(&str, Value)]) {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("topic:theta", "Theta").await;
    let head = story.as_bot("bot:assistant").await;

    for caller in [&s, &head] {
        for (tool, args) in calls {
            let said = caller.refused(tool, args.clone()).await.json();
            assert_eq!(said["refusal_code"], "SettingsRecordStays", "{said}");
        }
    }
}

#[tokio::test]
async fn the_settings_record_is_not_renamed() {
    the_settings_record_refuses(&[
        (
            "rename_entity",
            json!({"handle": "topic:instance", "to": "topic:kappa"}),
        ),
        (
            "rename_entity",
            json!({"handle": "topic:instance", "to": "thing:kappa"}),
        ),
    ])
    .await;
}

#[tokio::test]
async fn the_settings_record_is_not_moved_under_a_thing() {
    the_settings_record_refuses(&[(
        "rename_entity",
        json!({"handle": "topic:instance", "to": "topic:instance", "parent": "topic:theta"}),
    )])
    .await;
}

#[tokio::test]
async fn the_settings_record_is_not_merged_away() {
    the_settings_record_refuses(&[(
        "merge_entities",
        json!({"duplicate": "topic:instance", "survivor": "topic:theta", "reason": "entered twice"}),
    )])
    .await;
}

#[tokio::test]
async fn nothing_is_merged_into_the_settings_record() {
    the_settings_record_refuses(&[(
        "merge_entities",
        json!({"duplicate": "topic:theta", "survivor": "topic:instance", "reason": "entered twice"}),
    )])
    .await;
}

#[tokio::test]
async fn the_settings_record_is_not_archived() {
    the_settings_record_refuses(&[(
        "archive_entity",
        json!({"handle": "topic:instance", "reason": "a mistaken write"}),
    )])
    .await;
}

/// **A log that already holds a rename of the settings record keeps its guards.**
#[tokio::test]
async fn a_renamed_settings_record_stays_guarded() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("topic:omega", "Omega").await;
    story
        .rename_past_the_guard("topic:instance", "topic:kappa")
        .await;

    let write = json!({"subject": "topic:kappa", "content": "who posts",
                       "sets": {"operator_posters": "bot:otto"}});
    let said = s.refused("capture", write).await.json();
    assert_eq!(said["refusal_code"], "KeyNotYours", "{said}");

    let merge =
        json!({"duplicate": "topic:kappa", "survivor": "topic:omega", "reason": "entered twice"});
    let said = s.refused("merge_entities", merge).await.json();
    assert_eq!(said["refusal_code"], "SettingsRecordStays", "{said}");
}

/// **A log that already holds a merge of the settings record guards the survivor.**
#[tokio::test]
async fn a_merged_settings_record_stays_guarded() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("topic:theta", "Theta").await;
    story
        .merge_listing_no_claims("topic:instance", "topic:theta")
        .await;

    let write = json!({"subject": "topic:theta", "content": "who posts",
                       "sets": {"operator_posters": "bot:otto"}});
    let said = s.refused("capture", write).await.json();
    assert_eq!(said["refusal_code"], "KeyNotYours", "{said}");
}

/// **Folding a bot away takes the right to archive it**, and the same right over the bot that
/// stays. A colleague beside it has neither, so it gets no mail that way.
#[tokio::test]
async fn a_merge_of_bots_takes_the_right_to_archive_both() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:marge", "Marge").await;
    s.add("bot:sigma", "Sigma").await;
    let head = story.as_bot("bot:assistant").await;
    s.post("bot:sigma", "the figure", "kilnreport").await;
    let marge = story.as_bot("bot:marge").await;

    let before = story.log_events().await;
    for (duplicate, survivor) in [("bot:sigma", "bot:marge"), ("bot:marge", "bot:sigma")] {
        let merge =
            json!({"duplicate": duplicate, "survivor": survivor, "reason": "entered twice"});
        let said = marge.refused("merge_entities", merge).await.json();
        assert_eq!(said["refusal_code"], "HandleDeclined", "{said}");
    }
    assert_eq!(story.log_events().await, before, "a refused merge wrote");
    marge
        .call("read_mailbox", json!({"new_only": false}))
        .await
        .never_says("kilnreport");

    head.merge_entities("bot:sigma", "bot:marge", "entered twice", None)
        .await;
}
