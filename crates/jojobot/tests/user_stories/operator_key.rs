//! "Whose mail is it? Can one of my helper assistants quietly point it at
//! somebody else?"
//!
//! The `operator` key on the instance's record decides whose box operator mail
//! lands in: the person the assistants work for. A bot that could point it at
//! somebody else could misdirect that mail, so the key is guarded, but not
//! closed: an instance needs one somehow, and a wrong first write needs a fix.
//!
//! **While nobody is named, any bot may name the operator. Once somebody is,
//! only the bot that heads the chart may change it or take it off.** The head is
//! the topmost bot on the assistant's own `reports_to` chain that is not
//! archived, and the assistant itself with no such bot above it.
//!
//! **Every refusal here sits beside the positive it depends on**, in the same
//! story: the same call from the head lands, so a build that refused every write
//! of the key would not pass. The routes that reach the key are each tried: a
//! capture, an edit of the record, the settings of an update, taking the key off
//! and a merge that carries it.

use serde_json::json;

use super::chart::reporting_to;
use super::dsl::Story;

fn naming(operator: &str) -> serde_json::Value {
    json!({
        "subject": "topic:instance", "content": "who the operator is",
        "provenance": "testimony", "sets": {"operator": operator},
    })
}

#[tokio::test]
async fn the_operator_is_named_by_any_bot_and_changed_only_by_the_head_of_the_chart() {
    let story = Story::begin("bot:otto").await;
    let s = story.session().await.asking_whole();
    s.add("topic:widgets", "Widgets").await;
    s.add("person:lisa", "Lisa").await;
    s.add("person:milhouse", "Milhouse").await;
    for bot in ["marge", "patty", "nelson", "ralph"] {
        s.add(&format!("bot:{bot}"), bot).await;
    }
    let marge = story.as_bot("bot:marge").await;
    let nelson = story.as_bot("bot:nelson").await;
    let ralph = story.as_bot("bot:ralph").await;

    // ── nobody is named yet: any bot may name the operator ──────────────────
    let address = ralph
        .call("capture", naming("person:lisa"))
        .await
        .field("address");
    s.call("recall", json!({"subject": "topic:instance"}))
        .await
        .says("\"operator\":\"person:lisa\"");

    // ── named: the assistant heads the chart, so only it changes it ──────────
    nelson
        .refused("capture", naming("person:milhouse"))
        .await
        .says("\"wrote\":false")
        .says("operator")
        .says("bot:assistant");
    s.call("recall", json!({"subject": "topic:instance"}))
        .await
        .says("\"operator\":\"person:lisa\"");

    // ── marge takes the head: the assistant reports to marge ────────────────
    let assistant = story.as_bot("bot:assistant").await;
    assistant
        .call(
            "capture",
            json!({
                "subject": "bot:patty", "content": "patty reports to marge",
                "provenance": "testimony", "sets": {"reports_to": "bot:marge"},
            }),
        )
        .await;

    // ── a bot with reports and a manager above it is not the head ───────────
    //
    // Patty has a report of its own now, and still has marge above it.
    let patty = story.as_bot("bot:patty").await;
    assistant
        .call(
            "capture",
            json!({
                "subject": "bot:ralph", "content": "ralph reports to patty",
                "provenance": "testimony", "sets": {"reports_to": "bot:patty"},
            }),
        )
        .await;
    assistant
        .call("capture", reporting_to("bot:assistant", "bot:marge"))
        .await;
    patty
        .refused("capture", naming("person:milhouse"))
        .await
        .says("operator")
        .says("bot:marge");

    // ── every route a bot that is not the head might take is refused ────────
    nelson
        .refused("capture", naming("person:milhouse"))
        .await
        .says("\"wrote\":false")
        .says("operator")
        .says("bot:marge");
    nelson
        .refused(
            "update_fact",
            json!({"address": address, "sets": {"operator": "person:milhouse"}}),
        )
        .await
        .says("operator")
        .says("bot:marge");
    nelson
        .refused(
            "update_entity",
            json!({"handle": "topic:instance", "sets": {"operator": "person:milhouse"}}),
        )
        .await
        .says("\"wrote\":false")
        .says("operator")
        .says("bot:marge");
    nelson
        .refused(
            "update_fact",
            json!({"address": address, "clear_fields": ["operator"]}),
        )
        .await
        .says("operator")
        .says("bot:marge");
    s.call("recall", json!({"subject": "topic:instance"}))
        .await
        .says("\"operator\":\"person:lisa\"");

    // ── the head changes it, and still names a person ───────────────────────
    marge
        .refused("capture", naming("bot:nelson"))
        .await
        .says("operator");
    marge.call("capture", naming("person:milhouse")).await;
    s.call("recall", json!({"subject": "topic:instance"}))
        .await
        .says("\"operator\":\"person:milhouse\"");
    // The settings of an update land for the head too, which the refusal above
    // is paired with. The head then names the operator again by a capture, so
    // the record taken off below is the newest write of the key.
    marge
        .call(
            "update_entity",
            json!({"handle": "topic:instance", "sets": {"operator": "person:lisa"}}),
        )
        .await;
    s.call("recall", json!({"subject": "topic:instance"}))
        .await
        .says("\"operator\":\"person:lisa\"");
    let current = marge
        .call("capture", naming("person:milhouse"))
        .await
        .field("address");
    s.call("recall", json!({"subject": "topic:instance"}))
        .await
        .says("\"operator\":\"person:milhouse\"");

    // ── a resend of the value it holds is not a change, by either door ──────
    //
    // A bot that heads nothing sends the operator the record already names. The
    // fold does not move, so nothing is asked of the chart, whether the resend
    // arrives as a new claim or as an edit of the claim that holds it. The pair:
    // the same bot naming somebody else is still refused.
    nelson
        .call("capture", naming("person:milhouse"))
        .await
        .field("address");
    nelson
        .call(
            "update_fact",
            json!({"address": current, "sets": {"operator": "person:milhouse"}}),
        )
        .await;
    nelson
        .refused("capture", naming("person:lisa"))
        .await
        .says("operator")
        .says("bot:marge");
    s.call("recall", json!({"subject": "topic:instance"}))
        .await
        .says("\"operator\":\"person:milhouse\"");

    // ── the head takes it off, and then any bot may name it again ───────────
    marge
        .call(
            "update_fact",
            json!({"address": current, "clear_fields": ["operator"]}),
        )
        .await;
    s.call("recall", json!({"subject": "topic:instance"}))
        .await
        .never_says("\"operator\":");
    nelson.call("capture", naming("person:lisa")).await;
    s.call("recall", json!({"subject": "topic:instance"}))
        .await
        .says("\"operator\":\"person:lisa\"");

    // ── the settings record takes no merge, from the head either ────────────
    nelson
        .call(
            "capture",
            json!({
                "subject": "topic:widgets", "content": "who the operator is",
                "provenance": "testimony", "sets": {"operator": "person:lisa"},
            }),
        )
        .await;
    for bot in [&nelson, &marge] {
        let said = bot
            .refused(
                "merge_entities",
                json!({"duplicate": "topic:widgets", "survivor": "topic:instance"}),
            )
            .await
            .json();
        assert_eq!(said["refusal_code"], "SettingsRecordStays", "{said}");
    }

    // ── on an ordinary record the key is nobody's business ──────────────────
    //
    // The same word may mean something else on another thing, such as who runs a
    // machine. It is named, then changed by a bot that heads nothing, in an
    // instance that has a head. **Written as an inference**, because the edit is
    // another session's and a testimony claim is held to the session that wrote it.
    s.add("thing:handcart", "The Handcart").await;
    let runs = nelson
        .call(
            "capture",
            json!({
                "subject": "thing:handcart", "content": "who runs it",
                "provenance": "inference", "sets": {"operator": "person:lisa"},
            }),
        )
        .await
        .field("address");
    ralph
        .call(
            "update_fact",
            json!({"address": runs, "sets": {"operator": "person:milhouse"}}),
        )
        .await;
    s.call("recall", json!({"subject": "thing:handcart"}))
        .await
        .says("\"operator\":\"person:milhouse\"");
}

/// **An assistant that no bot reports to is still the head**: it changes the operator and takes
/// the key off. A bot with no report does neither, nor does one with a report that the assistant
/// does not answer to, and a refused write changes nothing.
#[tokio::test]
async fn an_assistant_with_no_reports_changes_the_operator_and_no_other_bot_does() {
    let story = Story::begin("bot:otto").await;
    let s = story.session().await.asking_whole();
    s.add("person:lisa", "Lisa").await;
    s.add("person:milhouse", "Milhouse").await;
    for bot in ["marge", "ralph"] {
        s.add(&format!("bot:{bot}"), bot).await;
    }
    s.call("capture", naming("person:lisa")).await;
    let ralph = story.as_bot("bot:ralph").await;
    let marge = story.as_bot("bot:marge").await;
    let assistant = story.as_bot("bot:assistant").await;
    // The one bot that reports to the assistant of a new instance goes to marge.
    assistant
        .call("capture", reporting_to("bot:defrag", "bot:marge"))
        .await;
    let bots = s.call("recall", json!({"kind": "bot"})).await;
    bots.never_says("\"reports_to\":\"bot:assistant\"");

    let changes = [
        ("person:milhouse", json!("person:milhouse")),
        ("", json!(null)),
    ];
    for (to, held) in changes {
        let before = story.log_events().await;
        for bot in [&ralph, &marge] {
            let said = bot.refused("capture", naming(to)).await.json();
            assert_eq!(said["refusal_code"], "KeyNotYours", "{said}");
        }
        assert_eq!(story.log_events().await, before, "{to}");
        assistant.call("capture", naming(to)).await;
        let read = s.call("recall", json!({"subject": "topic:instance"})).await;
        assert_eq!(read.json()["objects"][0]["fields"]["operator"], held);
    }
}

/// **An archived bot at the top still heads the chart for the operator**: the live bots under it
/// neither change who the operator is nor write to the operator, and each refusal names the head.
/// Once it is restored it does both. With a live bot above it the assistant is not the head,
/// whether a bot reports to it or not.
#[tokio::test]
async fn an_archived_head_still_holds_who_the_operator_is() {
    let (story, s) = Story::begin_without_posting_permission("bot:otto").await;
    let s = s.asking_whole();
    s.add("person:lisa", "Lisa").await;
    s.add("person:milhouse", "Milhouse").await;
    for bot in ["marge", "patty"] {
        s.add(&format!("bot:{bot}"), bot).await;
    }
    s.call("capture", naming("person:lisa")).await;
    let assistant = story.as_bot("bot:assistant").await;
    let marge = story.as_bot("bot:marge").await;
    let patty = story.as_bot("bot:patty").await;
    let places = |bot: &str, to: &str| {
        json!({
            "subject": bot, "content": "who it reports to",
            "provenance": "testimony", "sets": {"reports_to": to},
        })
    };
    for (bot, to) in [
        ("bot:marge", "bot:patty"),
        ("bot:assistant", "bot:marge"),
        ("bot:defrag", "bot:marge"),
    ] {
        assistant.call("capture", places(bot, to)).await;
    }

    let post = json!({"to": "person:lisa", "body": "The dinners are planned."});
    for archived in [false, true] {
        if archived {
            let gone = json!({"handle": "bot:patty", "reason": "retired"});
            assistant.call("archive_entity", gone).await;
        }
        for bot in [&assistant, &marge] {
            for to in ["person:milhouse", ""] {
                let said = bot.refused("capture", naming(to)).await;
                assert_eq!(said.json()["refusal_code"], "KeyNotYours");
                said.says("bot:patty");
            }
            let mut posters = naming("person:lisa");
            posters["sets"] = json!({"operator_posters": "bot:marge"});
            let said = bot.refused("capture", posters).await;
            assert_eq!(said.json()["refusal_code"], "KeyNotYours");
            let said = bot.refused("post_message", post.clone()).await;
            assert_eq!(said.json()["refusal_code"], "OperatorPostNotAllowed");
        }
        s.call("recall", json!({"subject": "topic:instance"}))
            .await
            .says("\"operator\":\"person:lisa\"");
    }

    let back = json!({"handle": "bot:patty", "restore": true, "reason": "back at work"});
    assistant.call("archive_entity", back).await;
    patty.call("post_message", post).await;
    patty.call("capture", naming("person:milhouse")).await;
    s.call("recall", json!({"subject": "topic:instance"}))
        .await
        .says("\"operator\":\"person:milhouse\"");
}

/// **An assistant whose only report is archived still changes the operator**, and a bot with no
/// report does not.
#[tokio::test]
async fn an_assistant_whose_only_report_is_archived_changes_the_operator() {
    let story = Story::begin("bot:otto").await;
    let s = story.session().await.asking_whole();
    s.add("person:lisa", "Lisa").await;
    s.add("person:milhouse", "Milhouse").await;
    s.add("bot:ralph", "Ralph").await;
    s.call("capture", naming("person:lisa")).await;
    let ralph = story.as_bot("bot:ralph").await;
    let assistant = story.as_bot("bot:assistant").await;
    let gone = json!({"handle": "bot:defrag", "reason": "retired"});
    assistant.call("archive_entity", gone).await;

    for (to, held) in [
        ("person:milhouse", json!("person:milhouse")),
        ("", json!(null)),
    ] {
        let said = ralph.refused("capture", naming(to)).await;
        assert_eq!(said.json()["refusal_code"], "KeyNotYours");
        assistant.call("capture", naming(to)).await;
        let read = s.call("recall", json!({"subject": "topic:instance"})).await;
        assert_eq!(read.json()["objects"][0]["fields"]["operator"], held);
    }
}
