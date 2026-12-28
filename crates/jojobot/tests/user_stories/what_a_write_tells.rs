//! "What does a write tell me that no other story asks about?"
//!
//! Each case holds one rule of the writing verbs that was served and that no
//! story met: a tick off a list or with an act nobody knows, a receipt with more
//! changes than it lists, a key that stays because another claim holds it, and
//! the notes that say what to read or write next.

use serde_json::{Value, json};

use super::dsl::{Session, Story};

fn said(subject: &str, extra: Value) -> Value {
    let mut args = json!({"subject": subject, "content": "Homer said so.",
                          "provenance": "testimony"});
    let extra = extra.as_object().expect("an object").clone();
    args.as_object_mut().expect("an object").extend(extra);
    args
}

async fn a_list(s: &Session) -> String {
    s.add("list:homer-chores", "Chores").await;
    let entry = s
        .call(
            "capture",
            json!({"subject": "list:homer-chores", "content": "mow", "provenance": "testimony",
                   "after": ""}),
        )
        .await;
    entry.text_at("/address")
}

/// **A tick needs a list**, and nothing is written on the thing that is none.
#[tokio::test]
async fn a_tick_on_a_thing_that_is_no_list_is_refused() {
    let (_story, s) = Story::begin_with_session("bot:gamma").await;
    let entry = a_list(&s).await;
    s.add("thing:boots", "Boots").await;
    let tick = json!({"content": "", "tick": {"entry": entry, "act": "done"}});
    let refused = s.refused("capture", said("thing:boots", tick)).await;
    refused.says("thing:boots").says("\"wrote\":false");
    let held = s.recall("thing:boots").await;
    held.never_says("thing:boots#f1");
}

/// **A tick act is one of the known words**, and the refusal names them.
#[tokio::test]
async fn an_act_nobody_knows_is_refused_with_the_acts_there_are() {
    let (_story, s) = Story::begin_with_session("bot:gamma").await;
    let entry = a_list(&s).await;
    let tick = json!({"content": "", "tick": {"entry": entry, "act": "finished"}});
    let refused = s.refused("capture", said("list:homer-chores", tick)).await;
    refused
        .says("finished")
        .says("undone")
        .says("\"wrote\":false");
}

/// **A receipt lists twenty changes and counts the rest.**
#[tokio::test]
async fn a_batch_with_more_changes_than_a_receipt_lists_counts_the_rest() {
    let (_story, s) = Story::begin_with_session("bot:gamma").await;
    s.add("list:homer-chores", "Chores").await;
    let entries: Vec<_> = (1..=23)
        .map(|at| json!({"content": format!("chore {at}")}))
        .collect();
    let answer = s
        .call(
            "capture",
            json!({"subject": "list:homer-chores", "provenance": "testimony",
                   "entries": entries}),
        )
        .await;
    let answer = answer.json();
    assert_eq!(
        answer["changed"].as_array().map(Vec::len),
        Some(20),
        "{answer}"
    );
    assert_eq!(answer["changed_left_out"]["count"], 3, "{answer}");
}

/// **A key taken off one claim stays while another claim holds it**, and the
/// receipt names that claim.
#[tokio::test]
async fn a_cleared_key_that_another_claim_holds_stays_and_says_who_holds_it() {
    let (_story, s) = Story::begin_with_session("bot:gamma").await;
    s.add("thing:boots", "Boots").await;
    for colour in ["brown", "black"] {
        let sets = json!({"sets": {"colour": colour}});
        s.call("capture", said("thing:boots", sets)).await;
    }
    let edited = s
        .call(
            "update_fact",
            json!({"address": "thing:boots#f1", "clear_fields": ["colour"]}),
        )
        .await;
    edited.holds_at("/warnings/0", "thing:boots#f2");
    let held = s.recall("thing:boots").await.json();
    assert_eq!(held["objects"][0]["fields"]["colour"], "black", "{held}");
}

/// **A view that narrows nothing says so** while its keys can still be added.
#[tokio::test]
async fn a_view_made_with_nothing_to_narrow_it_says_so() {
    let (_story, s) = Story::begin_with_session("bot:gamma").await;
    for (handle, sets, told) in [
        ("alpha", json!({"shows": "facts"}), true),
        ("beta", json!({"selects": "thing"}), false),
    ] {
        let made = s
            .call(
                "add_entity",
                json!({"kind": "view", "handle": handle, "name": handle, "root": true,
                       "source": "user-named", "sets": sets}),
            )
            .await
            .json();
        assert_eq!(made.get("narrows_nothing_note").is_some(), told, "{made}");
    }
}

/// **A record that stands for nothing, written beside three unstars, is taught
/// that nothing leads to what was unstarred.**
#[tokio::test]
async fn a_record_beside_three_unstars_is_told_that_nothing_leads_to_them() {
    let (_story, s) = Story::begin_with_session("bot:gamma").await;
    s.add("bot:sigma", "Sigma").await;
    let starred = json!({"fields": {"starred": "true"}});
    let told = |answer: Value| answer.to_string().contains("start_here skill: organizing");
    for at in 1..=3 {
        let rule = s.call("capture", said("bot:sigma", starred.clone())).await;
        let address = rule.text_at("/address");
        let plain = s.call("capture", said("bot:sigma", json!({}))).await;
        assert!(!told(plain.json()), "before unstar {at}: {}", plain.raw());
        s.call(
            "update_fact",
            json!({"address": address, "clear_fields": ["starred"]}),
        )
        .await;
    }
    let after = s.call("capture", said("bot:sigma", json!({}))).await;
    assert!(told(after.json()), "{}", after.raw());
}

/// **Work that names what it needs is told how to read it, and work that needs
/// nothing is told how to join the tree**: each once in a session.
#[tokio::test]
async fn work_is_told_once_how_needs_are_read_and_joined() {
    let (_story, s) = Story::begin_with_session("bot:gamma").await;
    let work = |handle: &str| {
        json!({"kind": "work", "handle": handle, "name": handle, "root": true,
               "source": "user-named"})
    };
    // The lesson on joining names `needed_by`, and the lesson on reading names the
    // view that answers what is in the way.
    let told = |answer: &Value, word: &str| answer["teaching"].to_string().contains(word);
    let first = s.call("add_entity", work("sigma")).await.json();
    assert!(told(&first, "needed_by"), "{first}");
    let second = s.call("add_entity", work("phi")).await.json();
    assert!(!told(&second, "needed_by"), "{second}");
    let needs = json!({"sets": {"depends_on": "work:sigma"}});
    let first = s
        .call("capture", said("work:phi", needs.clone()))
        .await
        .json();
    assert!(told(&first, "blocked_by"), "{first}");
    let second = s.call("capture", said("work:phi", needs)).await.json();
    assert!(!told(&second, "blocked_by"), "{second}");
}

/// **The verbs that make and edit a thing offer no way past an unmet need**: the
/// refusal hands back no token, because neither verb takes one.
#[tokio::test]
async fn making_or_editing_work_as_done_over_an_open_need_offers_no_token() {
    let (_story, s) = Story::begin_with_session("bot:gamma").await;
    s.add("work:sigma", "Sigma").await;
    let sets = json!({"status": "done", "depends_on": "work:sigma"});
    let made = s
        .refused(
            "add_entity",
            json!({"kind": "work", "handle": "phi", "name": "Phi", "root": true,
                   "source": "user-named", "sets": sets}),
        )
        .await;
    made.says("work:sigma").never_says("override_token: \\\"");
    s.add("work:phi", "Phi").await;
    let edited = s
        .refused("update_entity", json!({"handle": "work:phi", "sets": sets}))
        .await;
    edited.says("work:sigma").never_says("override_token: \\\"");
}

/// **A key the server places with a move is not told as the caller's**: a section
/// that moves with its cut pieces is written with its edges, and the receipt gives
/// no advice about a key nobody sent.
#[tokio::test]
async fn a_moved_section_gives_no_advice_about_the_keys_the_server_placed() {
    let (_story, s) = Story::begin_with_session("bot:gamma").await;
    s.add("document:homer", "Fryer manual").await;
    let mut text = String::from("# A\n\nalpha.\n\n# B\n\n");
    for _ in 0..60 {
        text.push_str(&format!("{}\n\n", "word ".repeat(200).trim_end()));
    }
    text.push_str("# C\n\ngamma.\n");
    let put = json!({"document": "document:homer", "markdown": text});
    let put = s.call("put_document", put).await.json();
    let sections = put["addresses"].as_array().expect("sections").clone();
    assert!(sections.len() > 3, "B is cut into pieces: {put}");
    let moved = s
        .call(
            "update_fact",
            json!({"address": sections[1], "after": sections.last()}),
        )
        .await;
    moved.holds_at("/changed/0/keys/0", "edges");
    let answer = moved.json();
    assert!(
        answer.get("a_key_stayed_off_the_thing").is_none(),
        "{answer}"
    );
}

/// **The day a thing falls due moves with what the thing holds, and each day it
/// had can be read back**: by the filter, and in the history of the key.
#[tokio::test]
async fn a_moved_due_day_is_filtered_by_and_its_earlier_days_can_be_read() {
    let (_story, s) = Story::begin_with_session("bot:gamma").await;
    s.add("thing:boots", "Boots").await;
    let due = async |on: &str| {
        let filter = json!({"fields": [{"key": "due_on", "value": on}], "reship": true});
        s.call("recall", filter).await.ids()
    };
    for (last, day) in [("", "2026-03-08"), ("2026-03-08", "2026-04-02")] {
        let sets = json!({"provenance": "inference", "sets": {"runs_out": day}});
        s.call("capture", said("thing:boots", sets)).await;
        assert_eq!(due(day).await, ["thing:boots"]);
        assert!(
            last.is_empty() || due(last).await.is_empty(),
            "it left {last}"
        );
    }
    let asked = json!({"subject": "thing:boots", "history": "due_on"});
    let history = s.call("recall", asked).await;
    history.says("2026-03-08").says("2026-04-02");
}

/// **A claim that is archived and set in one call moves no due day**: what it
/// sets is stored with it, and no day is worked out from it.
#[tokio::test]
async fn a_claim_archived_with_a_date_in_the_same_call_makes_nothing_fall_due() {
    let (story, s) = Story::begin_with_session("bot:gamma").await;
    s.add("thing:boots", "Boots").await;
    s.call("capture", said("thing:boots", json!({}))).await;
    let named = async |key: &str| story.stored_text().await.0.matches(key).count();
    let (dates, days) = (named("runs_out").await, named("due_on").await);
    s.call(
        "update_fact",
        json!({"address": "thing:boots#f1", "status": "archived", "details": "sold",
               "sets": {"runs_out": "2026-03-08"}}),
    )
    .await;
    assert!(named("runs_out").await > dates, "the date is stored");
    assert_eq!(named("due_on").await, days, "and no day is worked out");
}

/// **A note that needs a thing nobody can read is named as left out**, and the
/// write lands: a word of status over a board that cannot be read is not called
/// unknown.
#[tokio::test]
async fn a_status_word_over_a_board_nobody_can_read_lands_and_says_what_was_left() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("project:atlas", "Atlas").await;
    s.add("project:theta", "Theta").await;
    s.add_under("project:atlas", "work:phi", "Phi").await;
    let review = json!({"sets": {"status": "review"}});
    let told = s
        .call("capture", said("work:phi", review.clone()))
        .await
        .json();
    assert!(told.get("status_word_note").is_some(), "{told}");
    assert!(told.get("reads_left").is_none(), "{told}");

    story.merge_loop("project:atlas", "project:theta").await;
    let told = s.call("capture", said("work:phi", review)).await.json();
    assert!(told.get("status_word_note").is_none(), "{told}");
    let left = told["reads_left"]["not_worked_out"].as_array();
    let left = left.unwrap_or_else(|| panic!("nothing is named as left out: {told}"));
    assert!(
        left.iter().any(|one| one["what"] == "status_word_note"),
        "{told}"
    );
}

/// **A role's lease is moved by the start of a run and by no claim**, new or
/// edited.
#[tokio::test]
async fn a_role_lease_is_written_by_neither_verb_of_a_claim() {
    let (_story, s) = Story::begin_with_session("bot:gamma").await;
    s.add("role:dev-dispatch", "Dispatch").await;
    let claim = s
        .call("capture", said("role:dev-dispatch", json!({})))
        .await;
    for key in ["holder", "claimed_at"] {
        let sets = json!({"sets": {key: "someone"}});
        let refused = s.refused("capture", said("role:dev-dispatch", sets)).await;
        assert_eq!(refused.json()["refusal_code"], "RoleFieldGuarded");
        let edit = json!({"address": claim.text_at("/address"), "sets": {key: "someone"}});
        let refused = s.refused("update_fact", edit).await;
        assert_eq!(refused.json()["refusal_code"], "RoleFieldGuarded");
    }
}
