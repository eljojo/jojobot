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
    story
        .as_bot_merger()
        .await
        .merge_entities("bot:lisa", "bot:marge", "one bot, two records", None)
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
    story
        .as_bot_merger()
        .await
        .merge_entities("bot:lisa", "bot:marge", "one bot, two records", None)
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
    story
        .as_bot_merger()
        .await
        .merge_entities("bot:lisa", "bot:marge", "one bot, two records", None)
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

/// **Mail left for a folded bot belongs to the bot that stays.** The letter that waited
/// for Lisa and a later one are both Marge's, and a run under either name reads the same
/// two.
#[tokio::test]
async fn the_bot_that_stays_reads_the_mail_left_for_the_folded_bot() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:marge", "Marge").await;
    without_a_box(&story, "bot:lisa", "Lisa").await;
    let waited = s
        .call(
            "post_message",
            json!({"to": "bot:lisa", "body": "the damper is stuck"}),
        )
        .await
        .json();
    story
        .as_bot_merger()
        .await
        .merge_entities("bot:lisa", "bot:marge", "one bot, two records", None)
        .await;
    let later = s
        .call(
            "post_message",
            json!({"to": "bot:lisa", "body": "the flue is cold"}),
        )
        .await
        .json();

    for name in ["bot:marge", "bot:lisa"] {
        let box_read = story
            .as_bot(name)
            .await
            .call("read_mailbox", json!({"new_only": false}))
            .await
            .json();
        let ids: Vec<&Value> = box_read["messages"]
            .as_array()
            .unwrap_or_else(|| panic!("{name} reads a list of messages: {box_read}"))
            .iter()
            .map(|message| &message["id"])
            .collect();
        assert_eq!(ids, [&waited["id"], &later["id"]], "{name}: {box_read}");
    }
}

/// **The bot that stays finds what the folded bot sent.** It can read that message by id, so
/// a search for its words finds it too.
#[tokio::test]
async fn the_bot_that_stays_finds_by_search_the_mail_the_folded_bot_sent() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:marge", "Marge").await;
    s.add("bot:lisa", "Lisa").await;
    let sent = story
        .as_bot("bot:lisa")
        .await
        .call(
            "post_message",
            json!({"to": "bot:otto", "body": "the damper is stuck"}),
        )
        .await
        .json();
    story
        .as_bot_merger()
        .await
        .merge_entities("bot:lisa", "bot:marge", "one bot, two records", None)
        .await;

    let found = story
        .as_bot("bot:marge")
        .await
        .call("search", json!({"query": "damper", "include_mail": true}))
        .await
        .json();
    let results = found["results"]
        .as_array()
        .unwrap_or_else(|| panic!("a list of results: {found}"));
    assert!(
        results.iter().any(|hit| hit["id"] == sent["id"]),
        "the sent message is among the results: {found}"
    );
}

/// **The bot that stays may take the folded bot's name, and loses none of its mail.** What
/// was left for Lisa is still Marge's, and what Lisa sent has a sender with a name.
#[tokio::test]
async fn the_bot_that_stays_keeps_the_mail_when_it_takes_the_folded_name() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:marge", "Marge").await;
    s.add("bot:lisa", "Lisa").await;
    let post = |to: &str| json!({"to": to, "body": "the damper is stuck"});
    let lisa = story.as_bot("bot:lisa").await;
    let sent = lisa.call("post_message", post("bot:otto")).await.json();
    let left = story.as_bot("bot:marge").await;
    let left = left.call("post_message", post("bot:lisa")).await.json();
    let head = story.as_bot("bot:assistant").await;
    head.merge_entities("bot:lisa", "bot:marge", "one bot, two records", None)
        .await;
    head.call(
        "rename_entity",
        json!({"handle": "bot:marge", "to": "bot:lisa"}),
    )
    .await;

    assert_eq!(box_as::counts_as(&story, "bot:lisa").await, (1, 0, 0));
    let own = story.as_bot("bot:lisa").await;
    let read = own.call("read_mailbox", json!({})).await.json();
    assert_eq!(read["messages"][0]["id"], left["id"], "{read}");
    let read = s.call("read_mailbox", json!({})).await.json();
    assert_eq!(read["messages"][0]["id"], sent["id"], "{read}");
    assert_eq!(read["messages"][0]["sender"], "bot:lisa", "{read}");
    let found = own
        .call("search", json!({"query": "damper", "include_mail": true}))
        .await
        .json();
    let found = found["results"].as_array().expect("a list of results");
    assert_eq!(found.len(), 2, "both letters are found: {found:?}");
    let listed = s
        .call("list_sent", json!({"sender": "bot:lisa"}))
        .await
        .json();
    let mut listed = listed["messages"].as_array().expect("a list").iter();
    assert!(listed.any(|message| message["id"] == sent["id"]));
}

/// **What a thing of another kind sent is not that bot's.** Lisa sent a letter as a bot, became a
/// person and was folded into one. The person that stays takes the name and becomes a bot.
#[tokio::test]
async fn a_bot_does_not_list_what_was_sent_by_a_person_folded_into_it() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:lisa", "Lisa").await;
    s.add("person:marge", "Marge").await;
    let lisa = story.as_bot("bot:lisa").await;
    lisa.call(
        "post_message",
        json!({"to": "bot:otto", "body": "the damper is stuck"}),
    )
    .await;
    let head = story.as_bot("bot:assistant").await;
    let rename = async |from: &str, to: &str| {
        head.call("rename_entity", json!({"handle": from, "to": to}))
            .await;
    };
    // No verb gives a bot another kind now. A log of an older build can hold it.
    story.rename_past_the_guard("bot:lisa", "person:lisa").await;
    head.merge_entities("person:lisa", "person:marge", "one, twice", None)
        .await;
    rename("person:marge", "person:lisa").await;
    rename("person:lisa", "bot:kappa").await;

    let listed = s.call("list_sent", json!({"sender": "bot:kappa"})).await;
    assert_eq!(listed.json()["messages"], json!([]));
}

/// **What was left for a thing of another kind is not that bot's either**, in a state that a log
/// written before the guards can hold: a rename to another kind is refused now while there is mail.
#[tokio::test]
async fn a_bot_does_not_read_what_was_left_for_a_person_folded_into_it() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:lisa", "Lisa").await;
    s.add("person:marge", "Marge").await;
    let letter = json!({"to": "bot:lisa", "body": "the damper is stuck"});
    s.call("post_message", letter).await;
    story.rename_past_the_guard("bot:lisa", "person:lisa").await;
    s.merge_entities("person:lisa", "person:marge", "one, twice", None)
        .await;
    for (from, to) in [
        ("person:marge", "person:lisa"),
        ("person:lisa", "bot:kappa"),
    ] {
        story.rename_past_the_guard(from, to).await;
    }

    assert_eq!(box_as::counts_as(&story, "bot:kappa").await, (0, 0, 0));
    let own = story.as_bot("bot:kappa").await;
    let read = own.call("read_mailbox", json!({})).await.json();
    assert_eq!(read["messages"], json!([]), "{read}");
    let asked = json!({"query": "damper", "include_mail": true});
    let found = own.call("search", asked).await.json();
    assert_eq!(found["results"], json!([]), "{found}");
}

/// **A folded bot gets no box, and a bot that was never folded has one**,
/// when the store held neither box.
#[tokio::test]
async fn a_boot_opens_no_box_for_a_folded_bot_and_one_for_an_unfolded_bot() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:marge", "Marge").await;
    without_a_box(&story, "bot:lisa", "Lisa").await;
    without_a_box(&story, "bot:delta", "Delta").await;
    story
        .as_bot_merger()
        .await
        .merge_entities("bot:lisa", "bot:marge", "one bot, two records", None)
        .await;

    // The positive: a bot never folded gets the box it lacked.
    let (delta, _) = story
        .call("start_here", json!({"bot": "delta", "brief": true}))
        .await;
    let delta = delta.json();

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

/// **A letter waits for a bot that the store held with no box.** The bot starts
/// later and takes delivery of it.
#[tokio::test]
async fn a_bot_the_store_held_with_no_box_starts_later_and_reads_what_waited() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    without_a_box(&story, "bot:lisa", "Lisa").await;
    let id = s.post("lisa", "the damper", "the damper is stuck").await;

    let lisa = story.as_bot("bot:lisa").await;
    lisa.drain().await.says("the damper is stuck").says(&id);
}

/// **A bot gains no rights by a merge that it may not make.** A session of a merged bot acts as the
/// bot that stays, so a bot merges neither itself nor a bot below it into a bot it has no right
/// over, and the refusal writes nothing. The head makes the same merge.
#[tokio::test]
async fn a_bot_merges_nothing_into_a_bot_it_has_no_right_over() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    for bot in ["gamma", "delta", "sigma", "tau"] {
        s.add(&format!("bot:{bot}"), bot).await;
    }
    let assistant = story.as_bot("bot:assistant").await;
    for (bot, to) in [("bot:tau", "bot:gamma"), ("bot:sigma", "bot:delta")] {
        let placed = json!({
            "subject": bot, "content": "who it reports to",
            "provenance": "testimony", "sets": {"reports_to": to},
        });
        assistant.call("capture", placed).await;
    }
    let gamma = story.as_bot("bot:gamma").await;
    let tau = story.as_bot("bot:tau").await;
    let mail = s.post("bot:sigma", "the figure", "wiggum").await;
    let below = json!({"message_id": mail});

    let before = story.log_events().await;
    for (bot, merged) in [(&gamma, "gamma"), (&gamma, "tau"), (&tau, "tau")] {
        for survivor in ["bot:delta", "bot:assistant"] {
            let merge = json!({"duplicate": format!("bot:{merged}"), "survivor": survivor});
            let said = bot.refused("merge_entities", merge).await.json();
            assert_eq!(said["refusal_code"], "HandleDeclined", "{said}");
        }
    }
    gamma.refused("read_message", below.clone()).await;
    assert_eq!(story.log_events().await, before);

    let merge = json!({"duplicate": "bot:gamma", "survivor": "bot:delta"});
    assistant.call("merge_entities", merge).await;
    gamma.call("read_message", below).await;
}
