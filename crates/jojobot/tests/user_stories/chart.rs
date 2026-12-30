//! "Who does this bot report to, and who may change it?"
//!
//! The chart is changed only by a superior. A bot with a manager changes it
//! through the bots above it; a bot with none takes the manager named by that
//! manager, or by a bot above it; and nobody is put under one of its own
//! reports. The four keys a bot cannot write about itself keep their own
//! relation, and the refusals name the bots that may make the write.

use serde_json::json;

use super::dsl::Story;

pub(super) fn reporting_to(subject: &str, manager: &str) -> serde_json::Value {
    json!({
        "subject": subject, "content": format!("{subject} reports to {manager}"),
        "provenance": "testimony", "sets": {"reports_to": manager},
    })
}

#[tokio::test]
async fn the_chart_is_changed_only_by_a_superior() {
    let story = Story::begin("bot:otto").await;
    let s = story.session().await.asking_whole();
    s.add("bot:omega", "Omega").await;
    s.add("bot:sigma", "Sigma").await;
    let omega = story.as_bot("bot:omega").await;
    let sigma = story.as_bot("bot:sigma").await;

    // ── a bot with no manager is adopted only by the head of the chart ──────
    //
    // Neither a stranger nor the manager named can place sigma under omega;
    // the assistant, the head of the chart, adopts it.
    s.refused("capture", reporting_to("bot:sigma", "bot:omega"))
        .await
        .says("\"wrote\":false")
        .says("bot:assistant");
    omega
        .refused("capture", reporting_to("bot:sigma", "bot:omega"))
        .await
        .says("\"wrote\":false")
        .says("bot:assistant");
    let assistant = story.as_bot("bot:assistant").await;
    assistant
        .call("capture", reporting_to("bot:sigma", "bot:omega"))
        .await;
    s.call("recall", json!({"subject": "bot:sigma"}))
        .await
        .says("\"reports_to\":\"bot:omega\"");

    // ── a bot cannot change who it reports to, and the refusal says who may ─
    let refused = sigma
        .refused("capture", reporting_to("bot:sigma", "bot:otto"))
        .await;
    refused.says("\"wrote\":false").says("bot:omega");
    refused.never_says("operator");
    s.call("recall", json!({"subject": "bot:sigma"}))
        .await
        .says("\"reports_to\":\"bot:omega\"");

    // ── its manager changes it, and it lands ────────────────────────────────
    omega
        .call("capture", reporting_to("bot:sigma", "bot:otto"))
        .await;
    s.call("recall", json!({"subject": "bot:sigma"}))
        .await
        .says("\"reports_to\":\"bot:otto\"");

    s.wrap("looked at who may change the chart").await;
}

/// "I made a new bot and said who it reports to. Does that count as placing it
/// in the chart?" It does, and the same licence applies as for a capture: a
/// creation naming a manager is judged on who is asking, so a stranger cannot
/// hang a new bot under a manager it does not own.
#[tokio::test]
async fn a_new_bot_is_placed_under_a_manager_only_by_whom_may_place_it() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:omega", "Omega").await;
    let omega = story.as_bot("bot:omega").await;
    let creating = || {
        json!({
            "kind": "bot", "handle": "sigma", "name": "Sigma", "source": "user-named",
            "sets": {"reports_to": "bot:omega"},
        })
    };

    // ── a stranger's creation naming omega as the manager is refused ────────
    s.refused("add_entity", creating())
        .await
        .says("\"wrote\":false")
        .says("bot:omega");
    s.call("list_entities", json!({"kind": "bot"}))
        .await
        .never_says("bot:sigma");

    // ── the manager's own creation lands, and the bot reads back under it ───
    omega.call("add_entity", creating()).await;
    s.call("recall", json!({"subject": "bot:sigma"}))
        .await
        .says("\"reports_to\":\"bot:omega\"");

    s.wrap("placed a new bot under its manager").await;
}

#[tokio::test]
async fn the_head_of_a_chart_places_itself() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    for (handle, name) in [
        ("bot:alpha", "Alpha"),
        ("bot:beta", "Beta"),
        ("bot:gamma", "Gamma"),
        ("bot:omega", "Omega"),
    ] {
        s.add(handle, name).await;
    }
    let alpha = story.as_bot("bot:alpha").await;
    let omega = story.as_bot("bot:omega").await;
    let assistant = story.as_bot("bot:assistant").await;

    // ── alpha heads a chart: beta reports to it, and alpha reports to none ──
    assistant
        .call("capture", reporting_to("bot:beta", "bot:alpha"))
        .await;
    s.call("recall", json!({"subject": "bot:beta"}))
        .await
        .says("\"reports_to\":\"bot:alpha\"");

    // ── a bot with no manager cannot name itself the head's manager ─────────
    //
    // Omega is the bot named, so adoption alone would allow it, and neither
    // side has a chain for the cycle check to read. The refusal names the head
    // as the one who may.
    omega
        .refused("capture", reporting_to("bot:alpha", "bot:omega"))
        .await
        .says("\"wrote\":false")
        .says("bot:alpha")
        .never_says("operator");
    s.call("recall", json!({"subject": "bot:alpha"}))
        .await
        .never_says("\"reports_to\":\"bot:omega\"");

    // ── a thing with no reports is adopted by the head of the chart ─────────
    assistant
        .call("capture", reporting_to("bot:gamma", "bot:omega"))
        .await;
    s.call("recall", json!({"subject": "bot:gamma"}))
        .await
        .says("\"reports_to\":\"bot:omega\"");

    // ── and the head places itself ──────────────────────────────────────────
    alpha
        .call("capture", reporting_to("bot:alpha", "bot:omega"))
        .await;
    s.call("recall", json!({"subject": "bot:alpha"}))
        .await
        .says("\"reports_to\":\"bot:omega\"");

    s.wrap("looked at who may place the head of a chart").await;
}

/// "Can I get around it by folding in a duplicate that holds a manager?" No: the
/// chart is guarded the same way through the merge. A stranger's merge is
/// refused, naming the bot that may; the manager's own lands, so a build that
/// refused every merge would not pass.
#[tokio::test]
async fn the_chart_is_guarded_the_same_through_a_merge() {
    let story = Story::begin("bot:otto").await;
    let s = story.session().await.asking_whole();
    for (handle, name) in [
        ("bot:omega", "Omega"),
        ("bot:epsilon", "Epsilon"),
        ("bot:psi", "Psi"),
    ] {
        s.add(handle, name).await;
    }
    let assistant = story.as_bot("bot:assistant").await;

    // Omega reports to the assistant, so the assistant is above epsilon too.
    assistant
        .call("capture", reporting_to("bot:omega", "bot:assistant"))
        .await;
    // Epsilon is the duplicate that will carry a manager into a merge.
    assistant
        .call("capture", reporting_to("bot:epsilon", "bot:omega"))
        .await;

    // ── folding in a duplicate that holds a manager ─────────────────────────
    s.refused(
        "merge_entities",
        json!({"duplicate": "bot:epsilon", "survivor": "bot:psi",
               "reason": "trying to place psi by merging"}),
    )
    .await
    .says("bot:assistant");
    s.call("recall", json!({"subject": "bot:psi"}))
        .await
        .never_says("\"reports_to\":\"bot:omega\"");

    // ── and it lands for the manager ────────────────────────────────────────
    assistant
        .call(
            "merge_entities",
            json!({"duplicate": "bot:epsilon", "survivor": "bot:psi",
                   "reason": "the same bot, filed twice"}),
        )
        .await;
    s.call("recall", json!({"subject": "bot:psi"}))
        .await
        .says("\"reports_to\":\"bot:omega\"");

    s.wrap("tried the other doors to the chart").await;
}

/// **The right to merge a bot is not the right to place one.** The bot that
/// heads the chart may merge both bots here, and the manager that the
/// duplicate carries does not sit below it, so the merge is refused for the
/// chart and writes nothing.
#[tokio::test]
async fn a_bot_that_may_merge_two_bots_is_still_held_to_who_may_place_the_survivor() {
    let story = Story::begin("bot:otto").await;
    let s = story.session().await.asking_whole();
    for (handle, name) in [
        ("bot:sigma", "Sigma"),
        ("bot:omega", "Omega"),
        ("bot:epsilon", "Epsilon"),
        ("bot:psi", "Psi"),
    ] {
        s.add(handle, name).await;
    }
    // Sigma heads the chart: the assistant reports to it.
    let sigma = story.as_bot("bot:sigma").await;
    let assistant = story.as_bot("bot:assistant").await;
    assistant
        .call("capture", reporting_to("bot:assistant", "bot:sigma"))
        .await;
    // Epsilon reports to omega, which sigma is not above.
    assistant
        .call("capture", reporting_to("bot:epsilon", "bot:omega"))
        .await;

    sigma
        .refused(
            "merge_entities",
            json!({"duplicate": "bot:epsilon", "survivor": "bot:psi",
                   "reason": "the same bot, filed twice"}),
        )
        .await
        .says("MergeCarriesGuardedKeys")
        .says("reports_to");
    s.call("recall", json!({"subject": "bot:psi"}))
        .await
        .never_says("\"reports_to\":\"bot:omega\"");
    s.call("recall", json!({"subject": "bot:epsilon"}))
        .await
        .never_says("\"status\":\"merged\"");
}

/// **A key a bot cannot write about itself is refused in the settings of an
/// update, as it is in a capture.** The settings of `update_entity` become a
/// claim about the thing, and a key that binds the thing is judged by the same
/// table whichever verb carries it. The same key from a different identity is
/// the control: it lands, so a build that refused every write would not pass.
#[tokio::test]
async fn a_ceiling_key_sent_as_a_setting_is_refused_as_a_capture_of_it_is() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:sigma", "Sigma").await;
    let sigma = story.as_bot("bot:sigma").await;

    sigma
        .refused(
            "update_entity",
            json!({"handle": "bot:sigma", "sets": {"rule_seats": "9"}}),
        )
        .await
        .says("rule_seats");
    s.call("recall", json!({"subject": "bot:sigma"}))
        .await
        .never_says("\"rule_seats\":\"9\"");

    // The same key from a different identity lands, so the refusal above was
    // about who asked and not about the key.
    s.call(
        "update_entity",
        json!({"handle": "bot:sigma", "sets": {"rule_seats": "9"}}),
    )
    .await;
    s.call("recall", json!({"subject": "bot:sigma"}))
        .await
        .says("\"rule_seats\":\"9\"");
}

/// "I wrote a manager that is no bot. Who do I ask?" Nobody: the value names no
/// bot, so there is no write for any bot to be licensed to make, and the head of
/// a chart is refused as much as a bot standing alone. The refusal says to send a
/// handle and sends nobody looking for a person, and the operator is never named.
/// Paired with the same two bots naming a bot, which land, so a build that refused
/// every write of the key would not pass.
#[tokio::test]
async fn a_write_that_names_no_manager_is_told_to_name_one_and_sends_nobody_looking() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    for (handle, name) in [
        ("bot:alpha", "Alpha"),
        ("bot:beta", "Beta"),
        ("bot:omega", "Omega"),
        ("bot:sigma", "Sigma"),
    ] {
        s.add(handle, name).await;
    }
    let alpha = story.as_bot("bot:alpha").await;
    let sigma = story.as_bot("bot:sigma").await;
    let assistant = story.as_bot("bot:assistant").await;

    // Alpha heads a chart, and sigma stands alone.
    assistant
        .call("capture", reporting_to("bot:beta", "bot:alpha"))
        .await;

    // ── a value that is no bot, from a bot standing alone and from the head ──
    for (who, subject, value) in [(&sigma, "bot:sigma", "nobody"), (&alpha, "bot:alpha", "")] {
        who.refused(
            "capture",
            json!({"subject": subject, "content": "who I report to",
                   "provenance": "testimony", "sets": {"reports_to": value}}),
        )
        .await
        .says("\"wrote\":false")
        .says("handle")
        .never_says("whoever")
        .never_says("operator");
        s.call("recall", json!({"subject": subject}))
            .await
            .never_says("\"reports_to\":");
    }

    // ── the same two bots naming a bot: sigma is adopted, the head places itself
    assistant
        .call("capture", reporting_to("bot:sigma", "bot:omega"))
        .await;
    s.call("recall", json!({"subject": "bot:sigma"}))
        .await
        .says("\"reports_to\":\"bot:omega\"");
    alpha
        .call("capture", reporting_to("bot:alpha", "bot:omega"))
        .await;
    s.call("recall", json!({"subject": "bot:alpha"}))
        .await
        .says("\"reports_to\":\"bot:omega\"");

    s.wrap("looked at a write that names no manager").await;
}

/// "Can a stranger take another bot's team by folding that bot into itself?"
/// No. A merge of a bot takes the right to archive both bots.
#[tokio::test]
async fn a_stranger_cannot_take_a_bots_reports_with_a_merge() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    for (handle, name) in [
        ("bot:alpha", "Alpha"),
        ("bot:beta", "Beta"),
        ("bot:omega", "Omega"),
    ] {
        s.add(handle, name).await;
    }
    let omega = story.as_bot("bot:omega").await;
    let assistant = story.as_bot("bot:assistant").await;
    assistant
        .call("capture", reporting_to("bot:beta", "bot:alpha"))
        .await;
    let taking = || {
        json!({"duplicate": "bot:alpha", "survivor": "bot:omega",
               "reason": "trying to take the team"})
    };

    omega
        .refused("merge_entities", taking())
        .await
        .says("\"wrote\":false")
        .says("merge it");
    s.call("recall", json!({"subject": "bot:beta"}))
        .await
        .says("\"reports_to\":\"bot:alpha\"");

    // ── the assistant, who may archive both, makes the same merge ──────────
    assistant.call("merge_entities", taking()).await;
    s.call("recall", json!({"subject": "bot:beta"}))
        .await
        .says("\"reports_to\":\"bot:omega\"");

    s.wrap("tried to take a team").await;
}

/// "I hired somebody to report to me. Does that put me in charge of the whole
/// instance?" No. The instance has one head, at the top of the assistant's
/// chain.
#[tokio::test]
async fn a_bot_that_makes_its_own_report_does_not_head_the_instance() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:omega", "Omega").await;
    let omega = story.as_bot("bot:omega").await;
    let assistant = story.as_bot("bot:assistant").await;
    s.add("bot:marge", "Marge").await;
    s.add("person:lisa", "Lisa").await;
    assistant
        .call(
            "capture",
            json!({"subject": "topic:instance", "content": "who the operator is",
                   "provenance": "testimony", "sets": {"operator": "person:lisa"}}),
        )
        .await;
    story
        .call(
            "start_here",
            json!({"bot": "marge", "brief": true, "claim": "dinners", "resume": "new"}),
        )
        .await;
    omega
        .call(
            "add_entity",
            json!({"kind": "bot", "handle": "delta", "name": "Delta",
                   "source": "user-named", "sets": {"reports_to": "bot:omega"}}),
        )
        .await;
    let posting = || {
        json!({"subject": "topic:instance", "content": "who may page the operator",
               "provenance": "testimony", "sets": {"operator_posters": "bot:omega"}})
    };

    omega
        .refused("capture", posting())
        .await
        .says("\"wrote\":false")
        .says("bot:assistant");
    omega
        .refused(
            "post_message",
            json!({"to": "person:lisa", "body": "the kiln is hot"}),
        )
        .await
        .says("\"wrote\":false");
    omega
        .refused(
            "archive_entity",
            json!({"handle": "role:dinners", "reason": "i want it"}),
        )
        .await
        .says("bot:assistant");
    assistant.call("capture", posting()).await;

    s.wrap("tried to head the instance").await;
}
