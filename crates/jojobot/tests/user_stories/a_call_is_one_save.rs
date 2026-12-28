//! "The write said it failed. Can I send it again and have all of it?"
//!
//! **A call is one save, however much it writes.** One that failed left nothing, the same call
//! sent again under its `request_id` writes all of it, and a third send answers from the
//! receipt of the second.

use serde_json::json;

use super::dsl::Story;

/// How many versions the thing's own row has.
async fn row_versions(s: &super::dsl::Session, handle: &str) -> i64 {
    s.shape("the versions of a row", json!({ "history_record": handle }))
        .await
        .json()["objects"][0]["entity_history"]["count"]
        .as_i64()
        .expect("a count of versions")
}

<<<<<<< aaac18b7bf:crates/jojobot/tests/user_stories/a_call_is_one_save.rs
||||||| edb7deb7bf:crates/jojobot/tests/user_stories/request_ids_in_parts.rs
#[tokio::test]
async fn a_charter_whose_change_record_failed_is_finished_by_sending_it_again() {
    let (story, gamma) = Story::begin_with_session("bot:gamma").await;
    gamma.add("bot:delta", "Delta").await;
    let delta = story.as_bot("bot:delta").await;
    let args = json!({ "bot": "bot:gamma", "prose": CHARTER, "request_id": "charter-1" });
    let before = row_versions(&delta, "bot:gamma").await;

    // ── the charter lands, and the note of the change does not ──────────────
    story.fails_the_next_commit_of("charter_change");
    let first = delta.refused("set_charter", args.clone()).await;
    first.holds_at("/fix_by", "retry");
    first.says("charter");
    let held = gamma
        .call("recall", json!({ "subject": "bot:gamma", "prose": true }))
        .await;
    // The positive the negative rests on: the first part is there.
    assert_eq!(
        held.json()["objects"][0]["prose"],
        CHARTER,
        "{}",
        held.raw()
    );
    assert_eq!(
        charter_notice(&held),
        Value::Null,
        "the second part did not land: {}",
        held.raw()
    );

    // ── the same call again finishes it, and writes the charter once ────────
    let finished = delta.call("set_charter", args.clone()).await.json();
    assert_eq!(finished["repeat"], true, "{finished}");
    assert_eq!(
        finished["parts_already_written"],
        json!(["charter"]),
        "{finished}"
    );
    let told = gamma.call("list_entities", json!({ "kind": "bot" })).await;
    assert_eq!(charter_notice(&told)["by"], "bot:delta", "{}", told.raw());
    assert_eq!(
        row_versions(&delta, "bot:gamma").await,
        before + 1,
        "the charter was written once, though the call was sent twice"
    );

    // ── a third send answers from the finished write ────────────────────────
    let third = delta.call("set_charter", args).await.json();
    assert_eq!(third["repeat"], true, "{third}");
    assert!(third.get("parts_already_written").is_none(), "{third}");
}

#[tokio::test]
async fn a_restart_between_the_two_calls_still_finishes_the_write() {
    let (story, gamma) = Story::begin_with_session("bot:gamma").await;
    gamma.add("bot:delta", "Delta").await;
    let delta = story.as_bot("bot:delta").await;
    let args = json!({ "bot": "bot:gamma", "prose": CHARTER, "request_id": "charter-2" });

    story.fails_the_next_commit_of("charter_change");
    delta.refused("set_charter", args.clone()).await;

    let restarted = story.restarted().await;
    let delta = restarted.as_bot("bot:delta").await;
    let finished = delta.call("set_charter", args).await.json();
    assert_eq!(
        finished["parts_already_written"],
        json!(["charter"]),
        "{finished}"
    );
    let gamma = restarted.as_bot("bot:gamma").await;
    let told = gamma.call("list_entities", json!({ "kind": "bot" })).await;
    assert_eq!(charter_notice(&told)["by"], "bot:delta", "{}", told.raw());
}

#[tokio::test]
async fn an_id_sent_with_other_arguments_before_the_write_finished_is_turned_back() {
    let (story, gamma) = Story::begin_with_session("bot:gamma").await;
    gamma.add("bot:delta", "Delta").await;
    let delta = story.as_bot("bot:delta").await;

    story.fails_the_next_commit_of("charter_change");
    delta
        .refused(
            "set_charter",
            json!({ "bot": "bot:gamma", "prose": CHARTER, "request_id": "charter-3" }),
        )
        .await;
    let other = delta
        .refused(
            "set_charter",
            json!({ "bot": "bot:gamma", "prose": "Another text.", "request_id": "charter-3" }),
        )
        .await;
    other.holds_at("/fix_by", "change");
    // The charter that stands is the first call's.
    let held = gamma
        .call("recall", json!({ "subject": "bot:gamma", "prose": true }))
        .await;
    assert_eq!(
        held.json()["objects"][0]["prose"],
        CHARTER,
        "{}",
        held.raw()
    );
}

#[tokio::test]
async fn a_restore_whose_commit_failed_shows_neither_half_and_is_finished_by_sending_it_again() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("person:milhouse", "Milhouse").await;
    s.call(
        "archive_entity",
        json!({ "handle": "person:milhouse", "reason": "listed twice" }),
    )
    .await;
    let args = json!({
        "handle": "person:milhouse", "reason": "it was real", "restore": true,
        "request_id": "restore-1",
    });
    let claims = |answer: &Answer| answer.json()["objects"][0]["facts"].clone();

    // ── the commit fails: the restore and the claim that records it are one act ──
    story.fails_the_next_commit_of("restore");
    let first = s.refused("archive_entity", args.clone()).await;
    first.holds_at("/fix_by", "retry");
    // The positive the negative rests on: the entity was archived to begin with.
    let listed = s.list("person").await;
    assert!(
        !listed.raw().contains("person:milhouse"),
        "the restore alone is visible: {}",
        listed.raw()
    );
    let held = s
        .shape(
            "what Milhouse holds",
            json!({ "subject": "person:milhouse", "facts": true }),
        )
        .await;
    assert_eq!(
        claims(&held).as_array().map_or(0, Vec::len),
        0,
        "{}",
        held.raw()
    );

    // ── the same call again writes both, once, with the reason it was archived ──
    let finished = s.call("archive_entity", args.clone()).await.json();
    assert_eq!(finished["restored"], true, "{finished}");
    assert!(
        finished["recorded_as"]
            .as_str()
            .is_some_and(|address| address.starts_with("person:milhouse#")),
        "{finished}"
    );
    s.list("person").await.says("person:milhouse");
    let held = s
        .shape(
            "what Milhouse holds",
            json!({ "subject": "person:milhouse", "facts": true }),
        )
        .await;
    assert_eq!(
        claims(&held).as_array().map_or(0, Vec::len),
        1,
        "{}",
        held.raw()
    );
    held.says("listed twice").says("it was real");

    // ── a third send answers from the finished write ────────────────────────
    let third = s.call("archive_entity", args).await.json();
    assert_eq!(third["repeat"], true, "{third}");
    assert!(third.get("parts_already_written").is_none(), "{third}");
}

#[tokio::test]
async fn a_rename_of_a_bot_whose_save_failed_moves_nothing_and_is_sent_again() {
    let (story, gamma) = Story::begin_with_session("bot:gamma").await;
    gamma.add("bot:delta", "Delta").await;
    gamma
        .post("delta", "for the new name", "mail that has to follow")
        .await;
    let args = json!({ "handle": "bot:delta", "to": "bot:epsilon", "request_id": "rename-1" });

    // ── the save fails, and neither the handle nor the box moves ────────────
    story.fails_the_next_whole_commit();
    let first = gamma.refused("rename_entity", args.clone()).await;
    first.holds_at("/fix_by", "retry");
    gamma.recall("bot:delta").await.says("Delta");
    assert_eq!(story.mail_held_by("bot:delta").await, (1, 0, 0));
    assert!(has_a_box(&story, "delta").await);
    assert!(!has_a_box(&story, "epsilon").await);

    // ── the same call again moves both, once ────────────────────────────────
    let made = gamma.call("rename_entity", args.clone()).await.json();
    assert!(made.get("repeat").is_none(), "{made}");
    assert_eq!(made["mailbox"], "epsilon", "{made}");
    assert!(has_a_box(&story, "epsilon").await);
    assert!(!has_a_box(&story, "delta").await);
    assert_eq!(story.mail_held_by("bot:epsilon").await, (1, 0, 0));
    assert_eq!(
        row_versions(&gamma, "bot:epsilon").await,
        2,
        "the creation and one rename"
    );

    // ── a third send answers from the finished write ────────────────────────
    let third = gamma.call("rename_entity", args).await.json();
    assert_eq!(third["repeat"], true, "{third}");
    assert_eq!(third["mailbox"], "epsilon", "{third}");
}

#[tokio::test]
async fn a_numbered_rename_moves_the_thing_and_its_box_in_one_save() {
    let story = Story::begin("bot:gamma").await;
    let gamma = story.session().await.asking_whole();
    gamma
        .call(
            "add_entity",
            json!({"kind": "topic", "handle": "alpha", "name": "Alpha",
                   "source": "user-named", "sets": {"numbers_by": "number"}}),
        )
        .await;
    gamma
        .call(
            "add_entity",
            json!({"kind": "bot", "handle": "delta", "name": "Delta",
                   "source": "user-named", "parent": "topic:alpha", "sets": {"number": "2"}}),
        )
        .await;
    let message = gamma
        .post("delta", "for the new name", "mail that has to follow")
        .await;
    let args = json!({"handle": "topic:alpha/2", "to": "bot:epsilon", "request_id": "rename-1"});

    story.fails_the_next_whole_commit();
    let first = gamma.refused("rename_entity", args.clone()).await;
    first.holds_at("/fix_by", "retry");
    let unmoved = gamma
        .call("recall", json!({"subject": "topic:alpha/2"}))
        .await
        .json();
    assert_eq!(unmoved["objects"][0]["id"], "bot:delta", "{unmoved}");
    assert!(has_a_box(&story, "delta").await);
    assert!(!has_a_box(&story, "epsilon").await);

    let finished = gamma.call("rename_entity", args.clone()).await.json();
    assert_eq!(finished["id"], "bot:epsilon", "{finished}");
    assert_eq!(finished["mailbox"], "epsilon", "{finished}");
    let epsilon = story.as_bot("bot:epsilon").await;
    let moved = epsilon
        .call("read_message", json!({"message_id": message}))
        .await
        .json();
    assert_eq!(moved["id"], message, "{moved}");
    assert_eq!(moved["mailbox"], "epsilon", "{moved}");
    assert_eq!(moved["body"], "mail that has to follow", "{moved}");

    let third = gamma.call("rename_entity", args).await.json();
    assert_eq!(third["repeat"], true, "{third}");
    for key in ["id", "mailbox", "changed"] {
        assert_eq!(
            third[key], finished[key],
            "receipt changed at {key}: {third}"
        );
    }
}

#[tokio::test]
async fn a_rename_whose_commit_failed_shows_neither_half_and_is_finished_by_sending_it_again() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("org:moes-tavern", "Moes Tavern").await;
    s.add("place:moes", "Moe's").await;
    s.add("place:gorge-spot", "The back room").await;
    let call = json!({"handle": "place:gorge-spot", "to": "place:moes-tavern"});
    let token = s
        .refused("rename_entity", call.clone())
        .await
        .advised("override_token");
    let args = json!({
        "handle": "place:gorge-spot", "to": "place:moes-tavern",
        "override_token": token,
        "override_reason": "the back room became its own premises",
        "request_id": "rename-2",
    });

    // ── the commit fails: the rename and the reason that let it through are one act ──
    story.fails_the_next_whole_commit();
    let first = s.refused("rename_entity", args.clone()).await;
    first.holds_at("/fix_by", "retry");
    // The positive the negative rests on: the thing is there, under the handle it had.
    s.recall("place:gorge-spot").await.says("back room");
    s.list("place").await.never_says("moes-tavern");

    // ── the same call again writes both, once ────────────────────────────────
    let finished = s.call("rename_entity", args).await.json();
    assert_eq!(finished["id"], "place:moes-tavern", "{finished}");
    let renamed = s.recall("place:moes-tavern").await;
    renamed.says("back room");
    renamed.says("premises");
    assert_eq!(
        row_versions(&s, "place:moes-tavern").await,
        2,
        "the creation and one rename"
    );
}

=======
#[tokio::test]
async fn a_charter_whose_change_record_failed_is_finished_by_sending_it_again() {
    let (story, gamma) = Story::begin_with_session("bot:gamma").await;
    gamma.add("bot:delta", "Delta").await;
    let delta = story.as_bot("bot:delta").await;
    let args = json!({ "bot": "bot:gamma", "prose": CHARTER, "request_id": "charter-1" });
    let before = row_versions(&delta, "bot:gamma").await;

    // ── the charter lands, and the note of the change does not ──────────────
    story.fails_the_next_commit_of("charter_change");
    let first = delta.refused("set_charter", args.clone()).await;
    first.holds_at("/fix_by", "retry");
    first.says("charter");
    let held = gamma
        .call("recall", json!({ "subject": "bot:gamma", "prose": true }))
        .await;
    // The positive the negative rests on: the first part is there.
    assert_eq!(
        held.json()["objects"][0]["prose"],
        CHARTER,
        "{}",
        held.raw()
    );
    assert_eq!(
        charter_notice(&held),
        Value::Null,
        "the second part did not land: {}",
        held.raw()
    );

    // ── the same call again finishes it, and writes the charter once ────────
    let finished = delta.call("set_charter", args.clone()).await.json();
    assert_eq!(finished["repeat"], true, "{finished}");
    assert_eq!(
        finished["parts_already_written"],
        json!(["charter"]),
        "{finished}"
    );
    let told = gamma.call("list_entities", json!({ "kind": "bot" })).await;
    assert_eq!(charter_notice(&told)["by"], "bot:delta", "{}", told.raw());
    assert_eq!(
        row_versions(&delta, "bot:gamma").await,
        before + 1,
        "the charter was written once, though the call was sent twice"
    );

    // ── a third send answers from the finished write ────────────────────────
    let third = delta.call("set_charter", args).await.json();
    assert_eq!(third["repeat"], true, "{third}");
    assert!(third.get("parts_already_written").is_none(), "{third}");
}

#[tokio::test]
async fn a_restart_between_the_two_calls_still_finishes_the_write() {
    let (story, gamma) = Story::begin_with_session("bot:gamma").await;
    gamma.add("bot:delta", "Delta").await;
    let delta = story.as_bot("bot:delta").await;
    let args = json!({ "bot": "bot:gamma", "prose": CHARTER, "request_id": "charter-2" });

    story.fails_the_next_commit_of("charter_change");
    delta.refused("set_charter", args.clone()).await;

    let restarted = story.restarted().await;
    let delta = restarted.as_bot("bot:delta").await;
    let finished = delta.call("set_charter", args).await.json();
    assert_eq!(
        finished["parts_already_written"],
        json!(["charter"]),
        "{finished}"
    );
    let gamma = restarted.as_bot("bot:gamma").await;
    let told = gamma.call("list_entities", json!({ "kind": "bot" })).await;
    assert_eq!(charter_notice(&told)["by"], "bot:delta", "{}", told.raw());
}

#[tokio::test]
async fn an_id_sent_with_other_arguments_before_the_write_finished_is_turned_back() {
    let (story, gamma) = Story::begin_with_session("bot:gamma").await;
    gamma.add("bot:delta", "Delta").await;
    let delta = story.as_bot("bot:delta").await;

    story.fails_the_next_commit_of("charter_change");
    delta
        .refused(
            "set_charter",
            json!({ "bot": "bot:gamma", "prose": CHARTER, "request_id": "charter-3" }),
        )
        .await;
    let other = delta
        .refused(
            "set_charter",
            json!({ "bot": "bot:gamma", "prose": "Another text.", "request_id": "charter-3" }),
        )
        .await;
    other.holds_at("/fix_by", "change");
    // The charter that stands is the first call's.
    let held = gamma
        .call("recall", json!({ "subject": "bot:gamma", "prose": true }))
        .await;
    assert_eq!(
        held.json()["objects"][0]["prose"],
        CHARTER,
        "{}",
        held.raw()
    );
}

#[tokio::test]
async fn a_restore_whose_commit_failed_shows_neither_half_and_is_finished_by_sending_it_again() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("person:milhouse", "Milhouse").await;
    s.call(
        "archive_entity",
        json!({ "handle": "person:milhouse", "reason": "listed twice" }),
    )
    .await;
    let args = json!({
        "handle": "person:milhouse", "reason": "it was real", "restore": true,
        "request_id": "restore-1",
    });
    let claims = |answer: &Answer| answer.json()["objects"][0]["facts"].clone();

    // ── the commit fails: the restore and the claim that records it are one act ──
    story.fails_the_next_whole_commit();
    let first = s.refused("archive_entity", args.clone()).await;
    first.holds_at("/fix_by", "retry");
    // The positive the negative rests on: the entity was archived to begin with.
    let listed = s.list("person").await;
    assert!(
        !listed.raw().contains("person:milhouse"),
        "the restore alone is visible: {}",
        listed.raw()
    );
    let held = s
        .shape(
            "what Milhouse holds",
            json!({ "subject": "person:milhouse", "facts": true }),
        )
        .await;
    assert_eq!(
        claims(&held).as_array().map_or(0, Vec::len),
        0,
        "{}",
        held.raw()
    );

    // ── the same call again writes both, once, with the reason it was archived ──
    let finished = s.call("archive_entity", args.clone()).await.json();
    assert_eq!(finished["restored"], true, "{finished}");
    assert!(
        finished["recorded_as"]
            .as_str()
            .is_some_and(|address| address.starts_with("person:milhouse#")),
        "{finished}"
    );
    s.list("person").await.says("person:milhouse");
    let held = s
        .shape(
            "what Milhouse holds",
            json!({ "subject": "person:milhouse", "facts": true }),
        )
        .await;
    assert_eq!(
        claims(&held).as_array().map_or(0, Vec::len),
        1,
        "{}",
        held.raw()
    );
    held.says("listed twice").says("it was real");

    // ── a third send answers from the finished write ────────────────────────
    let third = s.call("archive_entity", args).await.json();
    assert_eq!(third["repeat"], true, "{third}");
    assert!(third.get("parts_already_written").is_none(), "{third}");
}

#[tokio::test]
async fn a_rename_of_a_bot_whose_save_failed_moves_nothing_and_is_sent_again() {
    let (story, gamma) = Story::begin_with_session("bot:gamma").await;
    gamma.add("bot:delta", "Delta").await;
    gamma
        .post("delta", "for the new name", "mail that has to follow")
        .await;
    let args = json!({ "handle": "bot:delta", "to": "bot:epsilon", "request_id": "rename-1" });

    // ── the save fails, and neither the handle nor the box moves ────────────
    story.fails_the_next_whole_commit();
    let first = gamma.refused("rename_entity", args.clone()).await;
    first.holds_at("/fix_by", "retry");
    gamma.recall("bot:delta").await.says("Delta");
    assert_eq!(story.mail_held_by("bot:delta").await, (1, 0, 0));
    assert!(has_a_box(&story, "delta").await);
    assert!(!has_a_box(&story, "epsilon").await);

    // ── the same call again moves both, once ────────────────────────────────
    let made = gamma.call("rename_entity", args.clone()).await.json();
    assert!(made.get("repeat").is_none(), "{made}");
    assert_eq!(made["mailbox"], "epsilon", "{made}");
    assert!(has_a_box(&story, "epsilon").await);
    assert!(!has_a_box(&story, "delta").await);
    assert_eq!(story.mail_held_by("bot:epsilon").await, (1, 0, 0));
    assert_eq!(
        row_versions(&gamma, "bot:epsilon").await,
        2,
        "the creation and one rename"
    );

    // ── a third send answers from the finished write ────────────────────────
    let third = gamma.call("rename_entity", args).await.json();
    assert_eq!(third["repeat"], true, "{third}");
    assert_eq!(third["mailbox"], "epsilon", "{third}");
}

#[tokio::test]
async fn a_numbered_rename_moves_the_thing_and_its_box_in_one_save() {
    let story = Story::begin("bot:gamma").await;
    let gamma = story.session().await.asking_whole();
    gamma
        .call(
            "add_entity",
            json!({"kind": "topic", "handle": "alpha", "name": "Alpha",
                   "source": "user-named", "sets": {"numbers_by": "number"}}),
        )
        .await;
    gamma
        .call(
            "add_entity",
            json!({"kind": "bot", "handle": "delta", "name": "Delta",
                   "source": "user-named", "parent": "topic:alpha", "sets": {"number": "2"}}),
        )
        .await;
    let message = gamma
        .post("delta", "for the new name", "mail that has to follow")
        .await;
    let args = json!({"handle": "topic:alpha/2", "to": "bot:epsilon", "request_id": "rename-1"});

    story.fails_the_next_whole_commit();
    let first = gamma.refused("rename_entity", args.clone()).await;
    first.holds_at("/fix_by", "retry");
    let unmoved = gamma
        .call("recall", json!({"subject": "topic:alpha/2"}))
        .await
        .json();
    assert_eq!(unmoved["objects"][0]["id"], "bot:delta", "{unmoved}");
    assert!(has_a_box(&story, "delta").await);
    assert!(!has_a_box(&story, "epsilon").await);

    let finished = gamma.call("rename_entity", args.clone()).await.json();
    assert_eq!(finished["id"], "bot:epsilon", "{finished}");
    assert_eq!(finished["mailbox"], "epsilon", "{finished}");
    let epsilon = story.as_bot("bot:epsilon").await;
    let moved = epsilon
        .call("read_message", json!({"message_id": message}))
        .await
        .json();
    assert_eq!(moved["id"], message, "{moved}");
    assert_eq!(moved["mailbox"], "epsilon", "{moved}");
    assert_eq!(moved["body"], "mail that has to follow", "{moved}");

    let third = gamma.call("rename_entity", args).await.json();
    assert_eq!(third["repeat"], true, "{third}");
    for key in ["id", "mailbox", "changed"] {
        assert_eq!(
            third[key], finished[key],
            "receipt changed at {key}: {third}"
        );
    }
}

#[tokio::test]
async fn a_rename_whose_commit_failed_shows_neither_half_and_is_finished_by_sending_it_again() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("org:moes-tavern", "Moes Tavern").await;
    s.add("place:moes", "Moe's").await;
    s.add("place:gorge-spot", "The back room").await;
    let call = json!({"handle": "place:gorge-spot", "to": "place:moes-tavern"});
    let token = s
        .refused("rename_entity", call.clone())
        .await
        .advised("override_token");
    let args = json!({
        "handle": "place:gorge-spot", "to": "place:moes-tavern",
        "override_token": token,
        "override_reason": "the back room became its own premises",
        "request_id": "rename-2",
    });

    // ── the commit fails: the rename and the reason that let it through are one act ──
    story.fails_the_next_whole_commit();
    let first = s.refused("rename_entity", args.clone()).await;
    first.holds_at("/fix_by", "retry");
    // The positive the negative rests on: the thing is there, under the handle it had.
    s.recall("place:gorge-spot").await.says("back room");
    s.list("place").await.never_says("moes-tavern");

    // ── the same call again writes both, once ────────────────────────────────
    let finished = s.call("rename_entity", args).await.json();
    assert_eq!(finished["id"], "place:moes-tavern", "{finished}");
    let renamed = s.recall("place:moes-tavern").await;
    renamed.says("back room");
    renamed.says("premises");
    assert_eq!(
        row_versions(&s, "place:moes-tavern").await,
        2,
        "the creation and one rename"
    );
}

>>>>>>> 7fc296b069:crates/jojobot/tests/user_stories/request_ids_in_parts.rs
/// Whether the board holds a box of this name.
async fn has_a_box(story: &Story, name: &str) -> bool {
    use jojobot_domain::mailbox::box_name;
    story.mail_store().ask(|post| {
        post.owners()
            .into_iter()
            .any(|owner| box_name(&post.count(owner).owner) == name)
    })
}

#[tokio::test]
async fn a_bot_whose_save_failed_is_made_whole_by_sending_it_again() {
    let (story, gamma) = Story::begin_with_session("bot:gamma").await;
    let args = json!({
        "kind": "bot", "handle": "delta", "name": "Delta", "source": "user-named",
        "request_id": "bot-1",
    });

    // ── the save fails, and neither the bot nor its box is there ────────────
    story.fails_the_next_whole_commit();
    let first = gamma.refused("add_entity", args.clone()).await;
    first.holds_at("/fix_by", "retry");
    gamma.list("bot").await.never_says("bot:delta");
    assert!(!has_a_box(&story, "delta").await, "the box did not open");

    // ── the same call again makes both, once ────────────────────────────────
    let made = gamma.call("add_entity", args.clone()).await.json();
    assert!(made.get("repeat").is_none(), "{made}");
    assert_eq!(made["mailbox"], "delta", "{made}");
    assert!(has_a_box(&story, "delta").await);
    assert_eq!(
        row_versions(&gamma, "bot:delta").await,
        1,
        "the bot was made once"
    );

    // ── a third send answers from the finished write ────────────────────────
    let third = gamma.call("add_entity", args).await.json();
    assert_eq!(third["repeat"], true, "{third}");
    assert!(third.get("parts_already_written").is_none(), "{third}");
}

#[tokio::test]
async fn a_capture_that_ends_what_is_owed_is_written_whole_by_sending_it_again() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    let s = s.asking_whole();
    async fn due(s: &super::dsl::Session) -> serde_json::Value {
        let read = s
            .call(
                "recall",
                json!({"subject":"thing:standing-desk", "keys":["due_on"]}),
            )
            .await
            .json();
        let objects = read["objects"].as_array().expect("recall returns objects");
        assert_eq!(objects.len(), 1, "{read}");
        assert_eq!(objects[0]["id"], "thing:standing-desk", "{read}");
        assert!(objects[0]["fields"].is_object(), "{read}");
        objects[0]["fields"]["due_on"].clone()
    }
    s.add("thing:standing-desk", "Standing desk").await;
    s.call(
        "capture",
        json!({"subject": "thing:standing-desk", "content": "Return window runs out in March.",
               "provenance": "inference", "recorded_at": "2026-02-08",
               "sets": {"runs_out": "2026-03-08"}}),
    )
    .await;
    let owed = || {
        s.call(
            "recall",
            json!({"fields": [{"key": "due_on"}], "overdue": {"as_of": "2026-12-06"}}),
        )
    };
    s.add("thing:omega", "Omega").await;
    s.call(
        "capture",
        json!({"subject": "thing:omega", "content": "Return window runs out in March.",
               "provenance": "inference", "recorded_at": "2026-02-08",
               "sets": {"runs_out": "2026-03-08"}}),
    )
    .await;
    owed().await.says("thing:standing-desk");
    owed().await.says("thing:omega");
    assert_eq!(due(&s).await, "2026-03-08");
    let args = json!({
        "subject": "thing:standing-desk", "content": "The operator keeps the desk.",
        "provenance": "testimony", "recorded_at": "2026-03-15",
        "sets": {"ended": "kept"}, "request_id": "capture-1",
    });

    // ── the commit fails: no claim, and the stored due moment stays ─────────
    story.fails_the_next_whole_commit();
    let first = s.refused("capture", args.clone()).await;
    first.holds_at("/fix_by", "retry");
    s.recall("thing:standing-desk")
        .await
        .never_says("The operator keeps the desk.");
    assert_eq!(due(&s).await, "2026-03-08");

    // ── the same call again writes the claim and takes the moment off ───────
    let finished = s.call("capture", args.clone()).await.json();
    assert!(finished["address"].is_string(), "{finished}");
    assert!(
        finished.get("parts_already_written").is_none(),
        "{finished}"
    );
    owed().await.never_says("thing:standing-desk");
    owed().await.says("thing:omega");
    assert_eq!(due(&s).await, serde_json::Value::Null);
    let held = s
        .shape(
            "what the desk holds",
            json!({ "subject": "thing:standing-desk", "facts": true }),
        )
        .await;
    assert_eq!(
        held.json()["objects"][0]["facts"]
            .as_array()
            .map_or(0, Vec::len),
        2,
        "the claim was written once: {}",
        held.raw()
    );

    // ── a third send answers from the finished write ────────────────────────
    let third = s.call("capture", args).await.json();
    assert_eq!(third["repeat"], true, "{third}");
    assert!(third.get("parts_already_written").is_none(), "{third}");
}

const MANUAL: &str = "# Fryer manual\n\nRead this before the first shift.\n\n## Opening\n\nSwitch the fryer on at six.\n\n## Closing\n\nDrain the oil and wipe the lid.\n";

/// A failed document commit leaves no section. Retrying its id writes the whole file once.
#[tokio::test]
async fn sealed_batch_story_a_failed_document_group_retries_all_sections_once() {
    let (story, s) = Story::begin_with_session("bot:gamma").await;
    s.add("document:homer", "Fryer manual").await;
    let args = json!({"document": "document:homer", "markdown": MANUAL, "request_id": "put-1"});
    story.fails_the_next_whole_commit();
    s.refused("put_document", args.clone())
        .await
        .holds_at("/fix_by", "retry");
    let empty = s
        .call("read_document", json!({"document": "document:homer"}))
        .await
        .json();
    assert_eq!(empty["markdown"], "", "{empty}");
    let finished = s.call("put_document", args.clone()).await.json();
    assert_eq!(finished["sections"], 3, "{finished}");
    assert!(
        finished.get("parts_already_written").is_none(),
        "{finished}"
    );
    let read = s
        .call("read_document", json!({"document": "document:homer"}))
        .await
        .json();
    assert_eq!(read["markdown"], MANUAL, "{read}");
    let held = s.recall("document:homer").await.json();
    assert_eq!(
        held["objects"][0]["facts"].as_array().map(Vec::len),
        Some(3),
        "{held}"
    );
    let repeated = s.call("put_document", args).await.json();
    assert_eq!(repeated["repeat"], true, "{repeated}");
    assert_eq!(repeated["addresses"], finished["addresses"]);
    assert!(
        repeated.get("parts_already_written").is_none(),
        "{repeated}"
    );
}

/// "The store saved my manual and the answer never came. I sent it again; is it
/// there twice?" A put whose outcome is unknown asks for the same call again,
/// and that call writes nothing more.
#[tokio::test]
async fn a_put_with_an_unknown_outcome_sent_again_writes_the_manual_once() {
    let (story, s) = Story::begin_with_session("bot:gamma").await;
    s.add("document:homer", "Fryer manual").await;
    let manual = "# Fryer\n\nSwitch it on.\n\n## Closing\n\nDrain the oil.\n";
    let args = json!({"document": "document:homer", "markdown": manual, "request_id": "put-9"});

    use jojobot_domain::log::testing::{Fault, FaultLog};
    story.log().inject(Fault::LandedWithNoFence).await;
    let lost = s.refused("put_document", args.clone()).await;
    lost.holds_at("/refusal_code", "Indeterminate");
    let again = s.call("put_document", args).await.json();
    assert_eq!(again["repeat"], true, "{again}");

    let read = s
        .call("read_document", json!({"document": "document:homer"}))
        .await
        .json();
    assert_eq!(read["markdown"], manual, "{read}");
    // The answer of the first call was lost, and the receipt saved with the
    // manual names every section it wrote.
    assert_eq!(
        read["addresses"].as_array().map(Vec::len),
        Some(2),
        "{read}"
    );
    assert_eq!(again["landed"]["addresses"], read["addresses"], "{again}");
}

/// A failed group after an anchor changes no neighbour; retry preserves the requested order.
#[tokio::test]
async fn sealed_batch_story_a_failed_put_after_an_anchor_keeps_neighbors_until_retry() {
    let (story, s) = Story::begin_with_session("bot:gamma").await;
    s.add("document:homer", "Fryer manual").await;
    let original = "# Intro\n\nHello.\n\n# Outro\n\nBye.\n";
    s.call(
        "put_document",
        json!({"document": "document:homer", "markdown": original}),
    )
    .await;
    let intro = s.recall("document:homer").await.json()["objects"][0]["facts"][0]["address"]
        .as_str()
        .expect("a section has an address")
        .to_string();
    let args = json!({"document": "document:homer", "after": intro, "request_id": "put-2",
        "markdown": "# Middle\n\nIn between.\n\n## Deeper\n\nDeep.\n\n## Deepest\n\nBottom.\n"});
    story.fails_the_next_whole_commit();
    s.refused("put_document", args.clone())
        .await
        .holds_at("/fix_by", "retry");
    let unchanged = s
        .call("read_document", json!({"document": "document:homer"}))
        .await
        .json();
    assert_eq!(unchanged["markdown"], original, "{unchanged}");
    let finished = s.call("put_document", args.clone()).await.json();
    assert_eq!(finished["sections"], 3, "{finished}");
    let read = s
        .call("read_document", json!({"document": "document:homer"}))
        .await
        .json();
    assert_eq!(
        read["markdown"],
        "# Intro\n\nHello.\n\n# Middle\n\nIn between.\n\n## Deeper\n\nDeep.\n\n## Deepest\n\nBottom.\n\n# Outro\n\nBye.\n",
        "{read}"
    );
    let repeated = s.call("put_document", args).await.json();
    assert_eq!(repeated["repeat"], true, "{repeated}");
    assert_eq!(repeated["addresses"], finished["addresses"]);
}

/// A paragraph of about a thousand characters, ending in a blank line.
fn paragraph() -> String {
    format!("{}\n\n", "word ".repeat(200).trim_end())
}

/// A failed long-section group writes no pieces. Retry links every chunk to its heading.
#[tokio::test]
async fn sealed_batch_story_a_failed_long_section_retries_with_every_chunk_linked() {
    let (story, s) = Story::begin_with_session("bot:gamma").await;
    s.add("document:homer", "Fryer manual").await;
    let mut text = String::from("# Big\n\n");
    for _ in 0..60 {
        text.push_str(&paragraph());
    }
    let args = json!({"document": "document:homer", "markdown": text, "request_id": "put-3"});
    story.fails_the_next_whole_commit();
    s.refused("put_document", args.clone())
        .await
        .holds_at("/fix_by", "retry");
    let empty = s
        .call("read_document", json!({"document": "document:homer"}))
        .await
        .json();
    assert_eq!(empty["markdown"], "", "{empty}");
    let finished = s.call("put_document", args.clone()).await.json();
    assert!(
        finished["cut_for_size"].as_u64().is_some_and(|n| n >= 1),
        "{finished}"
    );
    assert!(
        finished.get("parts_already_written").is_none(),
        "{finished}"
    );
    let held = s.recall("document:homer").await.json();
    let facts = held["objects"][0]["facts"]
        .as_array()
        .expect("the cut pieces");
    assert!(facts.len() >= 2, "{held}");
    let heading = facts[0]["address"]
        .as_str()
        .unwrap()
        .rsplit('#')
        .next()
        .unwrap();
    assert!(facts[0]["fields"].get("continues").is_none(), "{held}");
    assert!(
        facts[1..]
            .iter()
            .all(|f| f["fields"]["continues"] == heading),
        "{held}"
    );
    let mut read = String::new();
    let mut offset = 0;
    loop {
        let part = s
            .call(
                "read_document",
                json!({"document": "document:homer", "offset": offset}),
            )
            .await
            .json();
        read.push_str(part["markdown"].as_str().expect("a part has markdown"));
        match part["next_offset"].as_u64() {
            Some(next) => offset = next,
            None => break,
        }
    }
    assert_eq!(read, text, "the document reads back byte for byte");
    let repeated = s.call("put_document", args).await.json();
    assert_eq!(repeated["repeat"], true, "{repeated}");
    assert_eq!(repeated["addresses"], finished["addresses"]);
}

#[tokio::test]
async fn a_section_moved_with_its_cut_pieces_lands_whole_when_the_resend_follows_a_refused_append()
{
    let (story, s) = Story::begin_with_session("bot:gamma").await;
    s.add("document:homer", "Fryer manual").await;
    let mut text = String::from("# A\n\nalpha.\n\n# B\n\n");
    for _ in 0..60 {
        text.push_str(&paragraph());
    }
    text.push_str("# C\n\ngamma.\n");
    s.call(
        "put_document",
        json!({ "document": "document:homer", "markdown": text }),
    )
    .await;
    let held = s.recall("document:homer").await.json();
    let facts = held["objects"][0]["facts"]
        .as_array()
        .expect("sections")
        .clone();
    let address_of = |heading: &str| {
        facts
            .iter()
            .find(|fact| fact["content"] == heading)
            .and_then(|fact| fact["address"].as_str())
            .unwrap_or_else(|| panic!("no section {heading}: {held}"))
            .to_string()
    };
    assert!(facts.len() > 3, "B is cut into pieces: {held}");
    let args = json!({
        "address": address_of("# B"), "after": address_of("# C"), "request_id": "move-1",
    });

    // ── the whole commit is refused: the section stays where it was ─────────
    story.fails_the_next_whole_commit();
    let first = s.refused("update_fact", args.clone()).await;
    first.holds_at("/fix_by", "retry");

    // ── the same call again makes the whole move in one append ──────────────
    let finished = s.call("update_fact", args.clone()).await.json();
    assert!(
        finished.get("parts_already_written").is_none(),
        "{finished}"
    );
    let mut read = String::new();
    let mut offset = 0;
    loop {
        let part = s
            .call(
                "read_document",
                json!({"document": "document:homer", "offset": offset}),
            )
            .await
            .json();
        read.push_str(part["markdown"].as_str().expect("a part has markdown"));
        match part["next_offset"].as_u64() {
            Some(next) => offset = next,
            None => break,
        }
    }
    let b_at = read.find("# B").expect("B is there");
    let c_at = read.find("# C").expect("C is there");
    assert!(
        read.starts_with("# A\n\nalpha.\n\n# C"),
        "A then C: {read:.80}"
    );
    assert!(c_at < b_at, "B moved behind C");
    assert!(
        read[b_at..].contains(&"word ".repeat(200).trim_end().to_string()),
        "B was not cut off from its pieces"
    );
    // The move joins B to the section it now follows with one more line feed, and
    // nothing else changes: no byte is lost or doubled.
    assert_eq!(read.len(), text.len() + 1, "nothing was lost or doubled");

    // ── a third send answers from the finished write ────────────────────────
    let third = s.call("update_fact", args).await.json();
    assert_eq!(third["repeat"], true, "{third}");
    assert!(third.get("parts_already_written").is_none(), "{third}");
}

/// **An entry, the focus it moves and what the bot says it works on are one save.** One that
/// fails writes none of the three, and the same call sent again writes them once.
#[tokio::test]
async fn a_beat_whose_save_failed_wrote_nothing_and_the_same_call_writes_it_whole() {
    let (story, s) = Story::begin_with_session("bot:gamma").await;
    s.add("work:sigma", "Sigma").await;
    s.journal("opened the run").await;
    let reader = story.as_bot("bot:assistant").await;
    let handle = format!("session:{}", s.run());
    let args = json!({
        "entry": "found the cause", "focus": "writing the fix", "working_on": "work:sigma",
        "request_id": "beat-1",
    });
    let run = || async { s.recall(&handle).await.json()["objects"][0]["fields"].clone() };
    let working_on = || async {
        reader
            .call("recall", json!({"subject": "bot:gamma"}))
            .await
            .json()["objects"][0]["fields"]["working_on"]
            .clone()
    };

    let before = run().await;
    story.fails_the_next_whole_commit();
    s.refused("journal", args.clone())
        .await
        .holds_at("/fix_by", "retry");
    assert_eq!(run().await, before, "no part of it landed");
    assert!(working_on().await.is_null());

    let landed = s.call("journal", args.clone()).await.json();
    assert!(landed.get("repeat").is_none(), "{landed}");
    assert_eq!(landed["focus"], "writing the fix", "{landed}");
    assert_ne!(run().await["beats"], before["beats"], "the entry landed");
    assert_eq!(working_on().await, "work:sigma");

    let after = run().await;
    let again = s.call("journal", args).await.json();
    assert_eq!(again["repeat"], true, "{again}");
    assert_eq!(run().await, after, "and it landed once");
}

#[tokio::test]
async fn a_compaction_report_whose_save_failed_is_sent_again_and_marks_the_run_once() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:gamma", "Gamma").await;
    let run = story.as_bot("bot:gamma").await;
    run.journal("opened the run").await;
    let handle = format!("session:{}", run.run());
    let marks = || async {
        run.call("recall", json!({"subject": &handle, "prose": true}))
            .await
            .json()["objects"][0]["prose"]
            .as_str()
            .unwrap_or_default()
            .matches("reported that its context was compacted")
            .count()
    };
    let args = json!({ "compacted": true, "brief": true, "request_id": "compaction-1" });

    story.fails_the_next_whole_commit();
    run.refused("start_here", args.clone())
        .await
        .holds_at("/fix_by", "retry");
    assert_eq!(marks().await, 0, "no part of the report landed");

    let finished = run.call("start_here", args.clone()).await.json();
    assert!(
        finished["orientation"]
            .as_str()
            .is_some_and(|essay| !essay.is_empty()),
        "{finished}"
    );
    assert_eq!(marks().await, 1, "the mark was written once");

    // ── a third send answers from the finished report ───────────────────────
    let third = run.call("start_here", args).await.json();
    assert_eq!(third["repeat"], true, "{third}");
    assert_eq!(marks().await, 1);
}

/// The report's answer hands the run its own key. The id stores the answer, so
/// the key must not be in what it stores.
#[tokio::test]
async fn a_stored_compaction_answer_holds_no_key() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:gamma", "Gamma").await;
    let run = story.as_bot("bot:gamma").await;
    run.journal("opened the run").await;
    let args = json!({ "compacted": true, "brief": true, "request_id": "compaction-1" });

    let first = run.call("start_here", args.clone()).await.json();
    let key = first["session"]["sid"]
        .as_str()
        .expect("the caller is handed its key")
        .to_string();

    let (log, snapshot) = story.stored_text().await;
    // What the absences rest on: both texts hold the stored answer's id.
    assert!(log.contains("compaction-1"), "the log holds the id");
    assert!(
        snapshot.contains("compaction-1"),
        "the snapshot holds the id"
    );
    assert!(!log.contains(&key), "the log holds the key {key}");
    assert!(!snapshot.contains(&key), "the snapshot holds the key {key}");

    // The run that sent the id and another run of the same bot are both answered
    // from what is stored.
    let other = story.as_bot("bot:gamma").await;
    for sender in [&run, &other] {
        let answer = sender.call("start_here", args.clone()).await;
        let repeat = answer.json();
        assert_eq!(repeat["repeat"], true, "{repeat}");
        assert_eq!(
            repeat["session"]["run"], first["session"]["run"],
            "{repeat}"
        );
        assert!(repeat["session"]["sid"].is_null(), "{repeat}");
        assert!(!repeat.to_string().contains(&key), "{repeat}");
    }
}

#[tokio::test]
async fn an_edit_that_ends_what_is_owed_is_written_whole_by_sending_it_again() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    let s = s.asking_whole();
    s.add("thing:standing-desk", "Standing desk").await;
    let carrier = s
        .call(
            "capture",
            json!({"subject": "thing:standing-desk", "content": "Return window runs out in March.",
                   "provenance": "inference", "recorded_at": "2026-02-08",
                   "sets": {"runs_out": "2026-03-08"}}),
        )
        .await
        .field("address");
    // The stored due moment the thing holds: the read of what is owed leaves a
    // finished thing out whatever is stored, so the moment itself is read.
    let stored = || {
        s.call(
            "recall",
            json!({"subject": "thing:standing-desk", "keys": ["due_on"]}),
        )
    };
    stored().await.says("2026-03-08");
    let args = json!({
        "address": carrier, "sets": {"ended": "kept"}, "request_id": "edit-1",
    });

    // ── the commit fails: nothing is stored ─────────────────────────────────
    story.fails_the_next_whole_commit();
    let first = s.refused("update_fact", args.clone()).await;
    first.holds_at("/fix_by", "retry");
    stored().await.says("2026-03-08");

    // ── the same call again takes it off, and writes the edit once ──────────
    let finished = s.call("update_fact", args.clone()).await.json();
    assert!(finished["address"].is_string(), "{finished}");
    assert!(
        finished.get("parts_already_written").is_none(),
        "{finished}"
    );
    stored().await.never_says("2026-03-08");

    // ── a third send answers from the finished write ────────────────────────
    let third = s.call("update_fact", args).await.json();
    assert_eq!(third["repeat"], true, "{third}");
    assert!(third.get("parts_already_written").is_none(), "{third}");
}

#[tokio::test]
async fn an_entity_edit_that_ends_what_is_owed_is_written_whole_by_sending_it_again() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    let s = s.asking_whole();
    s.add("thing:standing-desk", "Standing desk").await;
    s.call(
        "capture",
        json!({"subject": "thing:standing-desk", "content": "Return window runs out in March.",
               "provenance": "inference", "recorded_at": "2026-02-08",
               "sets": {"runs_out": "2026-03-08"}}),
    )
    .await;
    // The stored due moment the thing holds: the read of what is owed leaves a
    // finished thing out whatever is stored, so the moment itself is read.
    let stored = || {
        s.call(
            "recall",
            json!({"subject": "thing:standing-desk", "keys": ["due_on"]}),
        )
    };
    stored().await.says("2026-03-08");
    let args = json!({
        "handle": "thing:standing-desk", "sets": {"ended": "kept"}, "request_id": "edit-2",
    });

    story.fails_the_next_whole_commit();
    let first = s.refused("update_entity", args.clone()).await;
    first.holds_at("/fix_by", "retry");
    stored().await.says("2026-03-08");

    let finished = s.call("update_entity", args.clone()).await.json();
    assert!(finished["id"].is_string(), "{finished}");
    assert!(
        finished.get("parts_already_written").is_none(),
        "{finished}"
    );
    stored().await.never_says("2026-03-08");

    let third = s.call("update_entity", args).await.json();
    assert_eq!(third["repeat"], true, "{third}");
    assert!(third.get("parts_already_written").is_none(), "{third}");
}

/// **A call is one save.** Whatever it writes, a save that fails wrote none of it, the same call
/// sent again writes all of it, and a third gets the second one's receipt.
#[tokio::test]
async fn a_call_whose_save_failed_wrote_nothing_and_lands_whole_when_sent_again() {
    let (story, s) = Story::begin_with_session("bot:gamma").await;
    s.names_lisa_the_operator().await;
    story.permit_operator_posts("bot:gamma").await;
    s.add("bot:delta", "Delta").await;
    s.add("topic:flea", "Flea").await;
    s.numbers_its_members("topic:flea").await;
    let calls = [
        (
            "set_charter",
            json!({"bot": "bot:delta", "prose": "Tends the kiln."}),
        ),
        (
            "post_message",
            json!({"to": "bot:delta", "subject": "Kiln", "body": "It is hot."}),
        ),
        (
            "post_message",
            json!({"to": "person:lisa", "subject": "Kiln", "body": "It is hot."}),
        ),
        (
            "rename_entity",
            json!({"handle": "topic:flea", "to": "topic:tarps"}),
        ),
        (
            "rename_entity",
            json!({"handle": "bot:delta", "to": "bot:moe"}),
        ),
        (
            "add_entity",
            json!({"kind": "bot", "handle": "patty", "name": "Patty", "source": "user-named"}),
        ),
    ];
    for (at, (verb, mut args)) in calls.into_iter().enumerate() {
        args["request_id"] = json!(format!("call-{at}"));
        let held = story.log_events().await;
        story.fails_the_next_whole_commit();
        s.refused(verb, args.clone())
            .await
            .holds_at("/fix_by", "retry");
        assert_eq!(
            story.log_events().await,
            held,
            "{verb}: no part of it landed"
        );

        let landed = s.call(verb, args.clone()).await.json();
        assert!(landed.get("repeat").is_none(), "{verb}: {landed}");
        let held = story.log_events().await;
        assert!(!held.is_empty(), "{verb}: it landed");
        let again = s.call(verb, args).await.json();
        assert_eq!(again["repeat"], true, "{verb}: {again}");
        assert_eq!(story.log_events().await, held, "{verb}: and it landed once");
    }
}
