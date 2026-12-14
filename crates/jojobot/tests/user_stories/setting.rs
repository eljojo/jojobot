//! "Record that the handcart was repainted, and set its colour, in one call."
//!
//! **A claim carries two bags.** Its own fields say things about the claim, and
//! what it sets says things about the thing the claim is about. One call writes
//! the claim and sets the thing, from capture and from an edit, and the thing
//! holds what was set. A key stays in the bag it was first written under, and
//! the refusal that says so names the way to move it.

use serde_json::json;

use super::dsl::Story;

/// **A refusal of a setting named as an own field is one the caller changes.**
/// Read as structure: it names the key it turned back, says nothing was written
/// and says the call itself must change.
fn names_the_key_and_the_change(refusal: &super::dsl::Answer, key: &str) {
    let body = refusal.json();
    assert_eq!(body["attempted"], key, "the refusal names the key: {body}");
    assert_eq!(body["wrote"], false, "nothing was written: {body}");
    assert_eq!(body["fix_by"], "change", "the call must change: {body}");
}

/// **One capture records the claim and sets the thing.** The thing holds the key
/// that was set and the claim carries it beside its own.
#[tokio::test]
async fn one_capture_records_a_claim_and_sets_the_thing() {
    let (_story, s) = Story::begin_with_session("bot:gamma").await;
    s.add("thing:handcart", "The Handcart").await;

    let claim = s
        .call(
            "capture",
            json!({
                "subject": "thing:handcart", "content": "repainted after the winter",
                "provenance": "testimony",
                "fields": {"painter": "a neighbour"},
                "sets": {"colour": "red"},
            }),
        )
        .await
        .json();
    let claim = claim["address"]
        .as_str()
        .or_else(|| claim["fact"]["address"].as_str())
        .expect("a capture hands back its address")
        .to_string();

    // The thing holds what the claim set on it.
    s.shape(
        "what the handcart holds",
        json!({"subject": "thing:handcart"}),
    )
    .await
    .says("\"colour\":\"red\"");
    // And the claim carries both, so it still says who painted it.
    s.recall("thing:handcart")
        .await
        .claim(&claim)
        .says("\"colour\":\"red\"")
        .says("\"painter\":\"a neighbour\"");
}

/// **An edit sets the thing too, and a key stays in its bag.** The setting is
/// corrected through `sets` and the claim's own field through `fields`. Naming a
/// setting as an own field is refused by name with the way to move it, and the
/// way works: take it off, then write it under the other bag.
#[tokio::test]
async fn an_edit_sets_the_thing_and_a_key_stays_in_its_bag() {
    let (_story, s) = Story::begin_with_session("bot:gamma").await;
    s.add("thing:handcart", "The Handcart").await;
    let claim = s
        .call(
            "capture",
            json!({
                "subject": "thing:handcart", "content": "repainted",
                "provenance": "testimony",
                "fields": {"painter": "a neighbour"}, "sets": {"colour": "red"},
            }),
        )
        .await
        .json();
    let claim = claim["address"]
        .as_str()
        .or_else(|| claim["fact"]["address"].as_str())
        .expect("a capture hands back its address")
        .to_string();

    s.call(
        "update_fact",
        json!({"address": claim, "sets": {"colour": "blue"}, "fields": {"painter": "the owner"}}),
    )
    .await;
    let held = s
        .shape(
            "what the handcart holds",
            json!({"subject": "thing:handcart"}),
        )
        .await;
    // The claim's own field stays on the claim: the thing does not hold it, and
    // the record does.
    held.says("\"colour\":\"blue\"")
        .never_says("\"painter\":\"the owner\"");
    s.shape(
        "what the record holds",
        json!({"subject": "thing:handcart", "facts": true}),
    )
    .await
    .says("\"painter\":\"the owner\"");

    // A setting named as one of the claim's own fields.
    let refusal = s
        .refused(
            "update_fact",
            json!({"address": claim, "fields": {"colour": "green"}}),
        )
        .await;
    refusal.says("blocked").says("colour").says("clear_fields");
    names_the_key_and_the_change(&refusal, "colour");
    // **The route it names works**: the same call with the key under `sets`
    // lands, and the thing reads it back.
    s.call(
        "update_fact",
        json!({"address": claim, "sets": {"colour": "green"}}),
    )
    .await;
    s.shape(
        "what the handcart holds",
        json!({"subject": "thing:handcart"}),
    )
    .await
    .says("\"colour\":\"green\"");
    // A key named in both bags of one call.
    s.refused(
        "update_fact",
        json!({"address": claim, "fields": {"painter": "x"}, "sets": {"painter": "x"}}),
    )
    .await
    .says("painter");
    // A key that only labels the claim is never set on the thing.
    s.refused(
        "capture",
        json!({
            "subject": "thing:handcart", "content": "read it off the plate",
            "provenance": "testimony", "sets": {"read_from": "the plate"},
        }),
    )
    .await
    .says("read_from");

    // The way: take it off, then write it under the other bag.
    s.call(
        "update_fact",
        json!({"address": claim, "clear_fields": ["painter"]}),
    )
    .await;
    s.call(
        "update_fact",
        json!({"address": claim, "sets": {"painter": "now a property of the cart"}}),
    )
    .await;
    s.shape(
        "what the handcart holds",
        json!({"subject": "thing:handcart"}),
    )
    .await
    .says("\"painter\":\"now a property of the cart\"");
}

/// **A thing is made with its settings, and they are settings.** The claim
/// `add_entity` writes carries them in the setting bag, so an edit that names one
/// as one of the claim's own fields is refused by name.
#[tokio::test]
async fn a_thing_made_with_settings_holds_them_as_settings() {
    let (_story, s) = Story::begin_with_session("bot:gamma").await;

    let made = s
        .call(
            "add_entity",
            json!({
                "kind": "thing", "handle": "kettle", "name": "The Kettle",
                "source": "user-named", "sets": {"colour": "white"},
            }),
        )
        .await
        .json();
    assert!(made.get("first_claim").is_none(), "{made}");
    let claim = made["address"]
        .as_str()
        .expect("the creation hands back its first claim's address")
        .to_string();
    s.shape("what the kettle holds", json!({"subject": "thing:kettle"}))
        .await
        .says("\"colour\":\"white\"");

    let refusal = s
        .refused(
            "update_fact",
            json!({"address": claim, "fields": {"colour": "black"}}),
        )
        .await;
    refusal.says("colour");
    names_the_key_and_the_change(&refusal, "colour");
    s.call(
        "update_fact",
        json!({"address": claim, "sets": {"colour": "black"}}),
    )
    .await;
    s.shape("what the kettle holds", json!({"subject": "thing:kettle"}))
        .await
        .says("\"colour\":\"black\"");
}

/// **An edit and the settings written with it are one act.** One call renames the
/// thing and sets a key on it, and the answer carries the claim it wrote. A
/// setting a guard refuses takes the rename back with it, and the settings ride in
/// the setting bag.
#[tokio::test]
async fn an_edit_and_its_settings_are_made_whole_or_not_at_all() {
    let story = Story::begin("bot:gamma").await;
    let s = story.session().await.asking_whole();
    s.add("thing:handcart", "The Handcart").await;

    let edited = s
        .call(
            "update_entity",
            json!({"handle": "thing:handcart", "name": "The Red Handcart", "sets": {"colour": "red"}}),
        )
        .await
        .json();
    assert!(edited.get("name").is_none(), "{edited}");
    assert!(edited.get("claim").is_none(), "{edited}");
    let claim = edited["address"]
        .as_str()
        .expect("the edit hands back the claim it wrote")
        .to_string();
    s.shape(
        "what the handcart holds",
        json!({"subject": "thing:handcart"}),
    )
    .await
    .says("\"colour\":\"red\"")
    .says("The Red Handcart");

    // The key is a setting: naming it as one of the claim's own fields is refused.
    s.refused(
        "update_fact",
        json!({"address": claim, "fields": {"colour": "blue"}}),
    )
    .await
    .says("colour");

    // **A setting a guard refuses takes the rename back with it.**
    s.refused(
        "update_entity",
        json!({
            "handle": "thing:handcart", "name": "The Blue Handcart",
            "sets": {"blocks": "work:contract-claimed-nobody"},
        }),
    )
    .await;
    s.shape(
        "what the handcart is called",
        json!({"subject": "thing:handcart"}),
    )
    .await
    .says("The Red Handcart")
    .never_says("The Blue Handcart");

    // A call that sends only settings leaves the entity's own row alone.
    s.call(
        "update_entity",
        json!({"handle": "thing:handcart", "sets": {"size": "large"}}),
    )
    .await;
    s.shape(
        "what the handcart holds",
        json!({"subject": "thing:handcart"}),
    )
    .await
    .says("\"size\":\"large\"")
    .says("The Red Handcart");
}

/// **The receipt says what reached the thing apart from what stayed on the
/// record, and says which of the claim's own keys the thing's kind reads.**
///
/// A claim writes a key the work kind declares as one of its own fields and
/// another one as a setting, and labels itself with a key that only describes
/// it. The receipt names both lists: the own field the kind reads stayed on the
/// claim with the label. It also says, once, that the key the kind reads did not
/// reach the thing and belongs in `sets` — and says nothing of the key already
/// there.
/// **Paired with a call that sends everything in `sets`**, which gets no hint.
#[tokio::test]
async fn the_receipt_splits_what_reached_the_thing_from_what_stayed_and_hints_at_sets() {
    let (_story, s) = Story::begin_with_session("bot:gamma").await;
    s.add("project:atlas", "The Campaign").await;
    s.add_under("project:atlas", "work:phi", "The Wiring").await;
    s.past_first_contact().await;

    let receipt = s
        .call(
            "capture",
            json!({
                "subject": "work:phi", "content": "the wiring is under way",
                "provenance": "testimony",
                "fields": {"status": "now", "purpose": "a progress note"},
                "sets": {"decide_by": "2026-11-01"},
            }),
        )
        .await
        .json();
    let list = |key: &str| -> Vec<String> {
        receipt[key]
            .as_array()
            .unwrap_or_else(|| panic!("the receipt names {key}: {receipt}"))
            .iter()
            .map(|v| v.as_str().expect("a key").to_string())
            .collect()
    };
    let mut reached = list("reached_the_thing");
    reached.sort();
    // `due_on` is jojobot's own arithmetic from the decide-by day, kept as one of
    // the claim's own fields, and it reaches the thing like the setting. `status`
    // was sent as an own field and stays on the claim beside the label.
    assert_eq!(reached, ["decide_by", "due_on"], "{receipt}");
    let mut stayed = list("stayed_on_the_record");
    stayed.sort();
    assert_eq!(stayed, ["purpose", "status"], "{receipt}");
    let hint = receipt["hint"]
        .as_str()
        .unwrap_or_else(|| panic!("a kind-read key sent as an own field is hinted: {receipt}"));
    assert!(hint.contains("status"), "the hint names the key: {hint}");
    assert!(
        !hint.contains("decide_by") && !hint.contains("purpose"),
        "and only the key that needs moving: {hint}",
    );

    // **An edit's receipt says the same**, about the claim it edited.
    let address = receipt["address"].as_str().expect("an address").to_string();
    let edited = s
        .call(
            "update_fact",
            json!({"address": address, "fields": {"status": "waiting"}}),
        )
        .await
        .json();
    assert!(
        edited["reached_the_thing"]
            .as_array()
            .is_some_and(|reached| reached.iter().all(|key| key != "status")),
        "an edit's receipt does not name an own field as reaching the thing: {edited}",
    );
    let mut stayed: Vec<String> = edited["stayed_on_the_record"]
        .as_array()
        .expect("the edit names what stayed")
        .iter()
        .map(|v| v.as_str().expect("a key").to_string())
        .collect();
    stayed.sort();
    assert_eq!(stayed, ["purpose", "status"], "{edited}");
    assert!(
        edited["hint"]
            .as_str()
            .is_some_and(|hint| hint.contains("status")),
        "an edit sending a kind-read key as an own field is hinted too: {edited}",
    );

    // Everything in the setting bag: both lists still, and no hint.
    let settled = s
        .call(
            "capture",
            json!({
                "subject": "work:phi", "content": "the wiring is done",
                "provenance": "testimony",
                "sets": {"status": "done"},
            }),
        )
        .await
        .json();
    assert!(
        settled.get("hint").is_none_or(|hint| hint.is_null()),
        "nothing to move, so nothing to hint: {settled}",
    );
    assert_eq!(settled["reached_the_thing"], json!(["status"]), "{settled}");
}

/// **Every receipt lists the named things that received no key, and the session
/// is told what that means once.** The list has one shape on the first receipt
/// and on a later one.
#[tokio::test]
async fn a_session_is_told_once_that_a_named_thing_received_no_key() {
    let (_story, s) = Story::begin_with_session("bot:gamma").await;
    s.add("thing:the-furnace", "The Furnace").await;
    s.add("thing:kettle", "The Kettle").await;
    s.add("org:mr-plow", "Mr Plow").await;

    let capture = |named: &str| {
        json!({
            "subject": "org:mr-plow", "content": "the plan lapses in March",
            "provenance": "testimony",
            "refs": [named],
            "sets": {"runs_out": "2027-03-01"},
        })
    };
    let first = s.call("capture", capture("thing:the-furnace")).await.json();
    assert_eq!(
        first["a_named_thing_did_not_receive_them"],
        json!(["thing:the-furnace"]),
        "{first}"
    );
    let said = first["keys_missed_note"]
        .as_str()
        .unwrap_or_else(|| panic!("the first receipt says it in a sentence: {first}"));
    assert!(
        said.contains("thing:the-furnace") && said.contains("runs_out"),
        "{said}"
    );

    let second = s.call("capture", capture("thing:kettle")).await.json();
    assert_eq!(
        second["a_named_thing_did_not_receive_them"],
        json!(["thing:kettle"]),
        "{second}"
    );
    assert!(second.get("keys_missed_note").is_none(), "{second}");
}

/// **The due moment jojobot works out does not move a setting between bags.** A
/// piece of work is made with its decide-by day as a setting, and jojobot keeps the
/// due moment beside it as one of the claim's own fields. Moving the day, as a
/// setting again, has to move the due moment too without the two disagreeing about
/// a bag.
#[tokio::test]
async fn the_due_moment_follows_a_setting_that_moves_without_changing_bag() {
    let (_story, s) = Story::begin_with_session("bot:gamma").await;
    s.add("project:atlas", "The Campaign").await;

    let made = s
        .call(
            "add_entity",
            json!({
                "kind": "work", "handle": "sigma", "name": "The Rigging",
                "source": "user-named", "parent": "project:atlas",
                "sets": {"decide_by": "2026-11-01"},
            }),
        )
        .await
        .json();
    assert!(made.get("first_claim").is_none(), "{made}");
    let claim = made["address"]
        .as_str()
        .expect("the creation hands back its first claim's address")
        .to_string();
    s.shape("what the rigging holds", json!({"subject": "work:sigma"}))
        .await
        .says("\"due_on\":\"2026-11-01\"");

    s.call(
        "update_fact",
        json!({"address": claim, "sets": {"decide_by": "2026-12-15"}}),
    )
    .await;
    s.shape("what the rigging holds", json!({"subject": "work:sigma"}))
        .await
        .says("\"decide_by\":\"2026-12-15\"")
        .says("\"due_on\":\"2026-12-15\"");
}

/// **A day sent as the claim's own field does not make the thing fall due.** A
/// decide-by day is a key the work kind reads off the THING. Sent in `sets` it
/// reaches the thing and jojobot works the due moment out from it. Sent in `fields`
/// it stays on the claim, so the thing is not owed and the receipt does not say
/// jojobot set a due moment. **Paired**, on a capture and on an edit, in one story.
#[tokio::test]
async fn a_day_sent_as_an_own_field_does_not_make_the_thing_fall_due() {
    let (_story, s) = Story::begin_with_session("bot:gamma").await;
    s.add("project:atlas", "The Campaign").await;
    s.add_under("project:atlas", "work:sigma", "The Rigging")
        .await;
    s.add_under("project:atlas", "work:phi", "The Wiring").await;
    s.add_under("project:atlas", "work:tau", "The Anchors")
        .await;
    let owed = || {
        s.call(
            "recall",
            json!({"fields": [{"key": "due_on"}], "overdue": {"as_of": "2027-01-01"}}),
        )
    };

    // Positive: the day under `sets` reaches the thing, and the thing falls due.
    let set = s
        .call(
            "capture",
            json!({
                "subject": "work:sigma", "content": "the rigging is decided by November",
                "provenance": "testimony",
                "sets": {"decide_by": "2026-11-01"},
            }),
        )
        .await
        .json();
    assert_eq!(
        set["reached_the_thing"],
        json!(["decide_by", "due_on"]),
        "{set}"
    );
    owed().await.says("work:sigma");

    // Negative: the same day under `fields` stays on the claim. Nothing reaches
    // the thing, no due moment is stored and the thing is not owed.
    let own = s
        .call(
            "capture",
            json!({
                "subject": "work:phi", "content": "the wiring is decided by November",
                "provenance": "testimony",
                "fields": {"decide_by": "2026-11-01"},
            }),
        )
        .await
        .json();
    assert!(
        own["reached_the_thing"]
            .as_array()
            .is_none_or(|reached| reached.is_empty()),
        "an own field reaches nothing, and neither does a day worked out from it: {own}",
    );
    assert_eq!(own["stayed_on_the_record"], json!(["decide_by"]), "{own}");
    s.call("recall", json!({"subject": "work:phi"}))
        .await
        .never_says("due_on");
    owed().await.never_says("work:phi");

    // The same pair on an edit: a claim with no day, edited to carry one.
    let claim = s
        .call(
            "capture",
            json!({
                "subject": "work:tau", "content": "the anchors need a decision",
                "provenance": "testimony",
            }),
        )
        .await
        .json();
    let address = claim["address"].as_str().expect("an address").to_string();
    let edited = s
        .call(
            "update_fact",
            json!({"address": address, "fields": {"decide_by": "2026-11-01"}}),
        )
        .await
        .json();
    assert!(
        edited["reached_the_thing"]
            .as_array()
            .is_none_or(|reached| reached.is_empty()),
        "{edited}",
    );
    s.call("recall", json!({"subject": "work:tau"}))
        .await
        .never_says("due_on");
    owed().await.never_says("work:tau");
    s.call(
        "update_fact",
        json!({"address": address, "clear_fields": ["decide_by"]}),
    )
    .await;
    let set_by_edit = s
        .call(
            "update_fact",
            json!({"address": address, "sets": {"decide_by": "2026-11-01"}}),
        )
        .await
        .json();
    assert_eq!(
        set_by_edit["reached_the_thing"],
        json!(["decide_by", "due_on"]),
        "{set_by_edit}",
    );
    owed().await.says("work:tau");
}

/// **A role record that holds `agent` as a setting is edited through `sets`.**
/// The refusal for naming it under `fields` tells the caller so, with the key,
/// and the same call with the key under `sets` lands. The reverse is not a
/// refusal: an own field named under `sets` moves, as it always has.
#[tokio::test]
async fn a_role_holding_agent_as_a_setting_is_edited_through_sets() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:gamma", "Gamma").await;
    story
        .call(
            "start_here",
            json!({"bot": "gamma", "brief": true, "claim": "gamma"}),
        )
        .await;
    let held = s
        .call(
            "capture",
            json!({
                "subject": "role:gamma", "content": "held by an agent",
                "provenance": "inference", "sets": {"agent": "agent-one"},
                "fields": {"seat": "front"},
            }),
        )
        .await
        .json();
    let claim = held["address"]
        .as_str()
        .or_else(|| held["fact"]["address"].as_str())
        .expect("a capture hands back its address")
        .to_string();

    let refusal = s
        .refused(
            "update_fact",
            json!({"address": claim, "fields": {"agent": "agent-two"}}),
        )
        .await;
    refusal.says("agent");
    names_the_key_and_the_change(&refusal, "agent");

    s.call(
        "update_fact",
        json!({"address": claim, "sets": {"agent": "agent-two"}}),
    )
    .await;
    s.shape("what the role holds", json!({"subject": "role:gamma"}))
        .await
        .says("\"agent\":\"agent-two\"");

    // The other direction is unchanged: an own field named under `sets` moves.
    s.call(
        "update_fact",
        json!({"address": claim, "sets": {"seat": "front, now a property"}}),
    )
    .await;
    s.shape("what the role holds", json!({"subject": "role:gamma"}))
        .await
        .says("\"seat\":\"front, now a property\"");
}
