//! "Somebody who had no business with a bot archived it."
//!
//! A bot is put away, and brought back, by itself, by a bot above it or by the
//! head of the chart. Anybody else is told who may.
//!
//! The roster names are the cast: Otto and bots named by greek letters. Omega
//! reports to lambda, lambda and kappa report to otto. The assistant reports to
//! otto too, so otto heads the chart. Sigma is in no line.

use serde_json::{Value, json};

use super::chart::reporting_to;
use super::dsl::{Session, Story};

async fn cast() -> (Story, Session) {
    let story = Story::begin("bot:otto").await;
    let s = story.session().await;
    s.add("bot:lambda", "Lambda").await;
    s.add("bot:kappa", "Kappa").await;
    s.add("bot:sigma", "Sigma").await;
    s.add("bot:omega", "Omega").await;
    let assistant = story.as_bot("bot:assistant").await;
    for (bot, manager) in [
        ("bot:lambda", "bot:otto"),
        ("bot:kappa", "bot:otto"),
        ("bot:omega", "bot:lambda"),
        ("bot:assistant", "bot:otto"),
    ] {
        assistant.call("capture", reporting_to(bot, manager)).await;
    }
    (story, s)
}

fn archive(handle: &str) -> Value {
    json!({"handle": handle, "reason": "no longer wanted"})
}

fn restore(handle: &str) -> Value {
    json!({"handle": handle, "restore": true, "reason": "wanted after all"})
}

async fn moves(who: &Session, call: Value, to: &str) {
    let answer = who.call("archive_entity", call).await.json();
    assert_eq!(answer["changed"][0]["to"], to, "{answer}");
}

#[tokio::test]
async fn a_bot_beside_the_line_is_told_who_may_archive_or_restore() {
    let (story, _s) = cast().await;
    let lambda = story.as_bot("bot:lambda").await;
    let kappa = story.as_bot("bot:kappa").await;

    kappa
        .refused("archive_entity", archive("bot:omega"))
        .await
        .says("bot:lambda")
        .says("bot:otto");
    moves(&lambda, archive("bot:omega"), "archived").await;
    kappa
        .refused("archive_entity", restore("bot:omega"))
        .await
        .says("bot:lambda");
    moves(&lambda, restore("bot:omega"), "active").await;
}

#[tokio::test]
async fn a_bot_archives_itself() {
    let (story, _s) = cast().await;
    let kappa = story.as_bot("bot:kappa").await;
    moves(&kappa, archive("bot:kappa"), "archived").await;
}

#[tokio::test]
async fn a_bot_in_no_line_is_put_away_by_the_head_of_the_chart() {
    let (story, s) = cast().await;
    let kappa = story.as_bot("bot:kappa").await;
    kappa
        .refused("archive_entity", archive("bot:sigma"))
        .await
        .says("bot:assistant");
    moves(&s, archive("bot:sigma"), "archived").await;
    let assistant = story.as_bot("bot:assistant").await;
    moves(&assistant, restore("bot:sigma"), "active").await;
}

#[tokio::test]
async fn the_assistant_can_put_away_a_bot_with_no_manager() {
    let story = Story::begin("bot:otto").await;
    let s = story.session().await;
    s.add("bot:sigma", "Sigma").await;
    s.add("bot:kappa", "Kappa").await;
    let kappa = story.as_bot("bot:kappa").await;
    let assistant = story.as_bot("bot:assistant").await;

    // Give the assistant a manager so the chart-head licence cannot apply.
    assistant
        .call("capture", reporting_to("bot:assistant", "bot:otto"))
        .await;
    s.call("recall", json!({"subject": "bot:assistant"}))
        .await
        .says("\"reports_to\":\"bot:otto\"");
    moves(&assistant, archive("bot:sigma"), "archived").await;
    moves(&assistant, restore("bot:sigma"), "active").await;

    kappa
        .refused("archive_entity", archive("bot:sigma"))
        .await
        .says("bot:assistant");
}
