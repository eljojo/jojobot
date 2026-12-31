//! "Smithers runs the household and Marge's assistant keeps the weekly dinner
//! plan. After a night when a finished sitting's agent booted again and took
//! the dinner plan, Smithers marks Marge's assistant as one whose role claims
//! name an agent. Can it still claim the dinner plan without saying which
//! agent it is?"
//!
//! A bot that carries `requires_agent` beside `claims_role` has its role claims
//! refused when they name no agent, and the refusal says to send the value of
//! `$PASEO_AGENT_ID`. The bot cannot write that mark on itself: a different
//! identity does.

use serde_json::json;

use super::dsl::Story;

fn marking(bot: &str, value: &str) -> serde_json::Value {
    json!({
        "subject": bot, "content": format!("{bot} claims its role only with an agent"),
        "provenance": "testimony", "sets": {"requires_agent": value},
    })
}

/// **The start does not follow a rename, and it asks the name first.** A former
/// handle is refused as no bot, also after the renamed bot is marked as needing
/// an agent.
#[tokio::test]
async fn a_former_handle_is_unknown_at_the_start_before_the_renamed_bots_agent_gate() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:marge", "Marge").await;
    s.call(
        "rename_entity",
        json!({"handle": "bot:marge", "to": "bot:epsilon"}),
    )
    .await;
    let former = json!({"bot": "marge", "brief": true});

    let unknown = story
        .refused_at_the_door("start_here", former.clone())
        .await
        .json();
    assert_eq!(unknown["attempted"], "bot:marge", "{unknown}");
    assert!(
        unknown["bots"]
            .as_array()
            .is_some_and(|bots| bots.contains(&json!("bot:epsilon"))),
        "{unknown}"
    );

    s.call("capture", marking("bot:epsilon", "true")).await;
    let marked = story.refused_at_the_door("start_here", former).await.json();
    assert_eq!(marked["attempted"], "bot:marge", "{marked}");
    assert!(marked["bots"].is_array(), "{marked}");

    // An agent changes nothing: the name is refused as no bot again.
    let passed = story
        .refused_at_the_door(
            "start_here",
            json!({"bot": "marge", "brief": true, "agent": "agent-marge-1"}),
        )
        .await
        .json();
    assert_eq!(passed["attempted"], "bot:marge", "{passed}");
}

#[tokio::test]
async fn a_bot_marked_as_needing_an_agent_has_its_role_claim_refused_when_it_names_none() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:marge", "Marge").await;
    s.add("bot:smithers", "Smithers").await;
    let marge = story.as_bot("bot:marge").await;
    let smithers = story.as_bot("bot:smithers").await;

    // ── the bot cannot mark itself, and a different identity can ────────────
    marge.refused("capture", marking("bot:marge", "true")).await;
    smithers.call("capture", marking("bot:marge", "true")).await;
    s.call("recall", json!({"subject": "bot:marge"}))
        .await
        .says("\"requires_agent\":\"true\"");

    // ── a fresh boot that names no agent is refused, and nothing is held ────
    // **A boot with no sid is the failure this key is for**: `story.call` carries
    // none, where a running session's call would ride its own.
    for agent in [None, Some("$PASEO_AGENT_ID")] {
        let (bare, _) = story
            .call(
                "start_here",
                json!({"bot": "marge", "brief": true, "claim": "dinners", "resume": "new", "agent": agent}),
            )
            .await;
        let bare = bare.json();
        let claim = &bare["session"]["claim"];
        assert_eq!(claim["status"], "refused", "{bare}");
        assert_eq!(claim["fix_by"], "change", "{bare}");
        assert!(
            claim["how_to_proceed"]
                .as_str()
                .is_some_and(|way| way.contains("PASEO_AGENT_ID")),
            "the refusal says which value to send: {bare}"
        );
        s.list("role").await.never_says("role:dinners");
    }

    // ── a running session's claim with no agent is refused as well ──────────
    let again = marge
        .call(
            "start_here",
            json!({"bot": "marge", "brief": true, "claim": "dinners"}),
        )
        .await
        .json();
    assert_eq!(again["session"]["claim"]["status"], "refused", "{again}");

    // ── a fresh boot naming an agent is taken, and the role keeps it ────────
    let (named, _) = story
        .call(
            "start_here",
            json!({
                "bot": "marge", "brief": true, "claim": "dinners",
                "agent": "agent-marge-1", "resume": "new"
            }),
        )
        .await;
    let named = named.json();
    assert_eq!(named["session"]["claim"]["status"], "taken", "{named}");
    s.call("recall", json!({"subject": "role:dinners"}))
        .await
        .says("\"agent\":\"agent-marge-1\"");

    marge.wrap("claimed the dinner plan with its agent").await;
}

/// **A marked bot that boots with no agent and no claim is refused**, and is handed no key. The bot carries no role here, so nothing but the mark refuses.
#[tokio::test]
async fn a_bot_marked_as_needing_an_agent_is_refused_a_plain_boot_that_names_none() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:marge", "Marge").await;
    s.add("bot:smithers", "Smithers").await;
    let smithers = story.as_bot("bot:smithers").await;
    smithers.call("capture", marking("bot:marge", "true")).await;

    let (plain, key) = story
        .call(
            "start_here",
            json!({"bot": "marge", "brief": true, "resume": "new"}),
        )
        .await;
    let plain = plain.json();
    assert!(key.is_none(), "no key is handed out: {plain}");
    assert_eq!(plain["session"]["claim"]["status"], "refused", "{plain}");

    let (named, _) = story
        .call(
            "start_here",
            json!({"bot": "marge", "brief": true, "resume": "new", "agent": "agent-marge-1"}),
        )
        .await;
    let named = named.json();
    assert!(named["session"]["sid"].is_string(), "{named}");
}

/// **A caller that lost its key names its agent too.** Refused, it is told no run and no key; with
/// the agent it reports the compaction, and still gets no key back.
#[tokio::test]
async fn a_compaction_reported_without_a_key_names_the_agent_too() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:marge", "Marge").await;
    let marge = story.as_bot("bot:marge").await;
    marge.journal("plans the dinners").await;
    s.call("capture", marking("bot:marge", "true")).await;

    let lost = json!({"bot": "marge", "compacted": true});
    let before = story.log_events().await;
    let (refused, _) = story.call("start_here", lost.clone()).await;
    refused.says("PASEO_AGENT_ID");
    let refused = refused.json().to_string();
    for told in [marge.run(), marge.sid()] {
        assert!(!refused.contains(told), "{refused}");
    }
    assert_eq!(story.log_events().await, before);

    // Once the run has an agent, a caller that names none is answered for by it.
    let hosted = json!({"sid": marge.sid(), "bot": "marge", "compacted": true,
                        "agent": "agent-marge-1"});
    story.call("start_here", hosted).await;
    let mut named = lost.clone();
    named["agent"] = json!("agent-marge-1");
    for asked in [named, lost] {
        let (reported, _) = story.call("start_here", asked.clone()).await;
        let reported = reported.json();
        assert_eq!(
            reported["session"]["run"],
            marge.run(),
            "{asked}: {reported}"
        );
        assert!(reported["session"]["sid"].is_null(), "{asked}: {reported}");
    }
}

/// **A wrap code beside a compaction without a key asks for no agent and takes no role.** The code
/// reopens nothing: the live run is the one that is answered. Beside a key it changes nothing.
#[tokio::test]
async fn a_wrap_code_beside_a_compaction_without_a_key_asks_for_no_agent() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:marge", "Marge").await;
    let told = story.as_bot("bot:marge").await;
    told.journal("plans the dinners").await;
    let wrapped = told
        .call("wrap_session", json!({"story": "The dinners are planned."}))
        .await;
    let code = wrapped.field("wrap_code");
    let marge = story.as_bot("bot:marge").await;
    marge.journal("plans the lunches").await;
    s.call("capture", marking("bot:marge", "true")).await;

    let lost = json!({"bot": "marge", "compacted": true});
    let mut coded = lost.clone();
    coded["resume"] = json!(code);
    coded["claim"] = json!("dev-dispatch");
    let mut held = coded.clone();
    held["sid"] = json!(marge.sid());
    for report in [lost, held] {
        let (refused, _) = story.call("start_here", report.clone()).await;
        assert_eq!(refused.json()["session"]["available"], false, "{report}");
    }
    let (reported, _) = story.call("start_here", coded).await;
    let reported = reported.json();
    let session = &reported["session"];
    assert_eq!(session["run"], marge.run(), "{reported}");
    assert!(session["shown_and_taught"].is_string(), "{reported}");
    for absent in ["sid", "claim", "bound_request"] {
        assert!(session[absent].is_null(), "{absent}: {reported}");
    }
    assert!(reported["orientation"].is_string(), "{reported}");
    marge.journal("plans the breakfasts").await;
}

/// **A report refused for its agent forgets nothing**, and a run name beside a report changes
/// nothing: the agent of the live run answers for it, whatever run the name is of.
#[tokio::test]
async fn a_report_refused_for_its_agent_leaves_the_run_as_it_was() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:marge", "Marge").await;
    s.add("person:lisa", "Lisa").await;
    let marge = story.as_bot("bot:marge").await;
    let writes = json!({"subject": "person:lisa", "content": "orders the pie",
                        "provenance": "testimony"});
    assert!(
        !marge
            .call("capture", writes.clone())
            .await
            .teachings()
            .is_empty()
    );
    s.call("capture", marking("bot:marge", "true")).await;

    let lost = json!({"bot": "marge", "compacted": true, "resume": s.run()});
    let held = json!({"bot": "marge", "compacted": true, "sid": marge.sid()});
    for report in [lost.clone(), held.clone()] {
        let (refused, _) = story.call("start_here", report).await;
        assert_eq!(refused.json()["session"]["available"], false);
    }
    let mut more = writes;
    more["content"] = json!("orders the donut");
    let again = marge.call("capture", more).await;
    assert!(again.teachings().is_empty(), "nothing was forgotten");

    let mut hosted = held;
    hosted["agent"] = json!("agent-marge-1");
    story.call("start_here", hosted).await;
    let (reported, _) = story.call("start_here", lost).await;
    assert_eq!(reported.json()["session"]["run"], marge.run());
}
