//! "Lisa's bot was folded into Marge's. Why did the next boot give it a
//! box again?"
//!
//! A bot folded into another is no identity, so a boot opens no box for it.
//! A bot that was never folded and lacks its box still gets one, and that
//! positive is what keeps the empty answer for the folded bot honest.

use serde_json::{Value, json};

use jojobot_domain::memory::{EntityId, NewEntity};

use super::box_as;
use super::dsl::Story;

/// A bot written to the store with no box, as a creation cut short leaves it.
pub(super) async fn without_a_box(story: &Story, handle: &str, name: &str) {
    story
        .writes()
        .add_entity(NewEntity::new(EntityId(handle.into()), name, "user-named"))
        .await
        .expect("the store takes the bot")
        .written()
        .expect("an empty roster blocks nothing");
}

#[tokio::test]
async fn a_boot_opens_no_box_for_a_folded_bot_and_one_for_an_unfolded_bot() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:marge", "Marge").await;
    without_a_box(&story, "bot:lisa", "Lisa").await;
    without_a_box(&story, "bot:delta", "Delta").await;
    s.merge_entities("bot:lisa", "bot:marge", "one bot, two records", None)
        .await;

    // The positive: a bot never folded gets the box it lacked.
    let (delta, _) = story
        .call("start_here", json!({"bot": "delta", "brief": true}))
        .await;
    let delta = delta.json();
    assert_eq!(
        delta["identity"]["owned_mailbox"]["healed"], true,
        "{delta}"
    );

    // The negative it keeps honest: the folded bot gets none, and its boot
    // still answers, as the answer a bot reads and not the mail store beneath.
    let (folded, _) = story
        .call("start_here", json!({"bot": "lisa", "brief": true}))
        .await;
    let folded = folded.json();
    assert_ne!(
        folded["status"], "blocked",
        "the folded bot still boots: {folded}"
    );
    assert_eq!(
        folded["identity"]["bot"]["id"], "bot:lisa",
        "the boot answers for the folded bot: {folded}"
    );
    let owned = &folded["identity"]["owned_mailbox"];
    assert!(
        owned["name"].is_null() && owned["healed"].is_null(),
        "no box is named or opened for a folded bot: {folded}"
    );
    assert_eq!(
        delta["identity"]["owned_mailbox"]["name"], "delta",
        "the unfolded bot's box is named, beside the folded bot's none: {delta}"
    );
    // The same read, as the folded bot's survivor sees the board: delta's box
    // exists and lisa's does not.
    assert_eq!(
        box_as::counts_as(&story, "bot:delta").await,
        (0, 0, 0),
        "delta's healed box is empty and readable"
    );
}

/// **A folded bot starts with its own charter and its survivor's rules, seats
/// and runs.** The survivor's eight seats carry six rules; the default is five.
#[tokio::test]
async fn a_folded_bot_boots_with_its_own_charter_and_the_survivors_rules_seats_and_runs() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:marge", "Marge").await;
    s.add("bot:lisa", "Lisa").await;
    for (bot, prose) in [
        ("bot:marge", "Tends the flue."),
        ("bot:lisa", "Tends the kiln."),
    ] {
        s.call("set_charter", json!({"bot": bot, "prose": prose}))
            .await;
    }
    s.event_with(
        "bot:marge",
        "marge has eight seats",
        json!({"rule_seats": "8"}),
        &[],
    )
    .await;
    for n in 0..6 {
        s.call(
            "capture",
            json!({
                "subject": "bot:marge", "content": format!("rule number {n}"),
                "provenance": "testimony", "fields": {"starred": "true"},
            }),
        )
        .await;
    }
    let marge = story.as_bot("bot:marge").await;
    marge
        .call(
            "journal",
            json!({"entry": "the work", "focus": "the damper"}),
        )
        .await;
    s.merge_entities("bot:lisa", "bot:marge", "one bot, two records", None)
        .await;

    let (folded, _) = story
        .call("start_here", json!({"bot": "lisa", "brief": true}))
        .await;
    let folded = folded.json();
    assert_eq!(folded["identity"]["bot"]["id"], "bot:lisa", "{folded}");
    assert_eq!(folded["identity"]["charter"], "Tends the kiln.", "{folded}");
    assert_eq!(
        folded["identity"]["rules"].as_array().map(Vec::len),
        Some(6),
        "{folded}"
    );
    assert!(
        folded["session"]["choices"]
            .as_array()
            .is_some_and(|runs| runs.iter().any(|run| run["run"] == marge.run())),
        "the survivor's run is offered: {folded}"
    );
}

/// **Mail to the folded bot's handle reaches the survivor**, and the receipt
/// says the fold. The folded bot has no box, so a post that did not follow the
/// fold would be refused for a missing box.
#[tokio::test]
async fn mail_to_a_folded_bot_reaches_the_survivor_and_the_receipt_names_the_fold() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:marge", "Marge").await;
    without_a_box(&story, "bot:lisa", "Lisa").await;
    s.merge_entities("bot:lisa", "bot:marge", "one bot, two records", None)
        .await;
    assert_eq!(box_as::counts_as(&story, "bot:marge").await, (0, 0, 0));

    let sent = s
        .call(
            "post_message",
            json!({"to": "bot:lisa", "body": "the damper is stuck"}),
        )
        .await
        .json();
    assert_eq!(sent["folded"]["sent_to"], "bot:lisa", "{sent}");
    assert_eq!(sent["folded"]["folded_into"], "bot:marge", "{sent}");
    assert_eq!(
        box_as::counts_as(&story, "bot:marge").await,
        (1, 0, 0),
        "the survivor polls its box and finds the post"
    );
    assert_eq!(story.box_counts_on_the_page("bot:marge").await, (1, 0, 0));
    story
        .page("bot:lisa")
        .await
        .says("<h1>Index of /bot:lisa/</h1>")
        .never_says("<h2>Mailbox ");
}

/// **Mail sent before a fold keeps its sender.** The folded bot's sent list
/// holds its own mail, and the survivor's holds only the survivor's.
#[tokio::test]
async fn a_folded_bot_keeps_the_mail_it_sent_apart_from_the_survivors() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:marge", "Marge").await;
    s.add("bot:lisa", "Lisa").await;
    let mut sent = Vec::new();
    for (from, body) in [
        ("bot:lisa", "the damper is stuck"),
        ("bot:marge", "the flue"),
    ] {
        let posted = story
            .as_bot(from)
            .await
            .call("post_message", json!({"to": "bot:otto", "body": body}))
            .await
            .json();
        sent.push(posted["id"].clone());
    }
    s.merge_entities("bot:lisa", "bot:marge", "one bot, two records", None)
        .await;

    let listed = |answer: Value| -> Vec<(Value, Value)> {
        let messages = answer["messages"].as_array().expect("a list of messages");
        messages
            .iter()
            .map(|m| (m["id"].clone(), m["sender"].clone()))
            .collect()
    };
    for (id, sender) in [(&sent[0], "bot:lisa"), (&sent[1], "bot:marge")] {
        let answer = s.call("list_sent", json!({"sender": sender})).await.json();
        assert_eq!(listed(answer), [(id.clone(), json!(sender))], "{sender}");
        let read = s
            .call("read_message", json!({"message_id": id}))
            .await
            .json();
        assert_eq!(read["sender"], sender, "{read}");
    }
    let own = story.as_bot("bot:marge").await;
    let answer = own.call("list_sent", json!({})).await.json();
    assert_eq!(listed(answer), [(sent[1].clone(), json!("bot:marge"))]);
}

/// **Mail that waits in a bot's box when the bot is folded is read by nobody.**
/// The folded bot's run acts as the survivor, and the survivor owns another box.
/// The post stays `new` for its sender.
#[tokio::test]
async fn mail_that_waits_in_a_folded_bots_box_is_read_by_nobody() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:marge", "Marge").await;
    s.add("bot:lisa", "Lisa").await;
    let waiting = s
        .call(
            "post_message",
            json!({"to": "bot:lisa", "body": "the damper is stuck"}),
        )
        .await
        .json();
    assert_eq!(box_as::counts_as(&story, "bot:lisa").await, (1, 0, 0));
    let old_run = story.as_bot("bot:lisa").await;
    s.merge_entities("bot:lisa", "bot:marge", "one bot, two records", None)
        .await;

    // A later post proves that both readers do take what reaches them.
    let later = s
        .call(
            "post_message",
            json!({"to": "bot:lisa", "body": "the flue is clear"}),
        )
        .await
        .json();
    let taken = |answer: Value| -> Vec<Value> {
        let messages = answer["messages"].as_array().expect("a list of messages");
        messages.iter().map(|m| m["id"].clone()).collect()
    };
    let by_old_run = old_run.call("read_mailbox", json!({})).await.json();
    assert_eq!(taken(by_old_run), [later["id"].clone()]);
    let by_survivor = story
        .as_bot("bot:marge")
        .await
        .call("read_mailbox", json!({"new_only": false}))
        .await
        .json();
    assert_eq!(taken(by_survivor), [later["id"].clone()]);

    let sent = s
        .call("list_sent", json!({"sender": "bot:otto"}))
        .await
        .json();
    let held = sent["messages"]
        .as_array()
        .expect("a list of messages")
        .iter()
        .find(|m| m["id"] == waiting["id"])
        .unwrap_or_else(|| panic!("the first post is still listed: {sent}"));
    assert_eq!(held["state"], "new", "{sent}");
}
