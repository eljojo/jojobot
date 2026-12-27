//! "I wrapped. What is over, and what goes on?"

use serde_json::{Value, json};

use super::dsl::{Session, Story};

/// The holder `role:<name>` reads now.
async fn holder(reader: &Session, name: &str) -> Value {
    reader
        .call(
            "recall",
            json!({"subject": format!("role:{name}"), "reship": true}),
        )
        .await
        .json()["objects"][0]["fields"]["holder"]
        .clone()
}

/// **An agent whose run wrapped starts no other run**, as any bot and after a
/// restart. Its wrap code still reopens the wrapped run, and another agent
/// boots the bot and is handed the story.
#[tokio::test]
async fn an_agent_that_wrapped_starts_no_other_run() {
    let story = Story::begin("bot:otto").await;
    let s = story.session().await.asking_whole();
    s.add("bot:gamma", "Gamma").await;
    s.add("bot:marge", "Marge").await;
    let boot = |bot: &str, agent: &str| json!({"bot": bot, "brief": true, "agent": agent, "resume": "new"});

    let (_, first) = story.call("start_here", boot("gamma", "agent-alpha")).await;
    let first = first.expect("a run");
    let wrapped = first
        .call("wrap_session", json!({"story": "parked the sleigh"}))
        .await
        .json();
    let code = wrapped["wrap_code"].as_str().expect("a code").to_string();

    for bot in ["gamma", "marge"] {
        story
            .refused_at_the_door("start_here", boot(bot, "agent-alpha"))
            .await
            .says(first.run());
    }

    let again = story.restarted().await;
    for bot in ["gamma", "marge"] {
        again
            .refused_at_the_door("start_here", boot(bot, "agent-alpha"))
            .await
            .says(first.run());
    }

    // ── the code is the one way back for the agent that wrapped ─────────────
    let (_, reopened) = again
        .call(
            "start_here",
            json!({"bot": "gamma", "resume": code, "agent": "agent-alpha"}),
        )
        .await;
    assert_eq!(reopened.expect("the wrapped run").run(), first.run());

    // ── another agent starts a run of its own and reads the story ───────────
    let (answer, next) = again.call("start_here", boot("gamma", "agent-beta")).await;
    assert_ne!(next.expect("a new run").run(), first.run());
    answer.says("parked the sleigh");
}

/// **A wrap names each role it released**, and a role another run holds stays
/// held.
#[tokio::test]
async fn a_wrap_names_each_role_it_released_and_leaves_the_others() {
    let story = Story::begin("bot:otto").await;
    let s = story.session().await.asking_whole();
    s.add("bot:gamma", "Gamma").await;
    s.add("bot:marge", "Marge").await;
    let boot = |bot: &str, role: &str| json!({"bot": bot, "brief": true, "claim": role});

    let (_, both) = story.call("start_here", boot("gamma", "carpool")).await;
    let both = both.expect("a run");
    let second = both
        .call("start_here", boot("gamma", "dinners"))
        .await
        .json();
    assert_eq!(second["session"]["claim"]["status"], "taken", "{second}");
    let (_, other) = story.call("start_here", boot("marge", "laundry")).await;
    let other = other.expect("a run");

    let wrapped = both
        .call("wrap_session", json!({"story": "cooked and drove"}))
        .await
        .json();
    let mut released: Vec<(String, bool)> = wrapped["roles"]
        .as_array()
        .unwrap_or_else(|| panic!("the roles of the wrap: {wrapped}"))
        .iter()
        .map(|line| {
            (
                line["role"].as_str().unwrap_or_default().to_string(),
                line["released"] == true,
            )
        })
        .collect();
    released.sort();
    assert_eq!(
        released,
        [("carpool".to_string(), true), ("dinners".to_string(), true)],
        "{wrapped}"
    );

    let again = story.restarted().await;
    let reader = again.session_carried_from(&s).await;
    for name in ["carpool", "dinners"] {
        let held = holder(&reader, name).await;
        assert!(held.is_null(), "{name}: {held}");
    }
    assert_eq!(holder(&reader, "laundry").await, other.run());
}
