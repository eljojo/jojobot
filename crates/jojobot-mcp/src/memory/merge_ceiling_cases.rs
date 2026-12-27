//! **A merge that brings a ceiling asks who filled both things.**

use super::testing::*;
use super::*;
use crate::harness::with_args;
use crate::harness::*;
use jojobot_domain::testing::*;
use serde_json::{Value, json};

async fn made(jojobot: &Jojobot, kind: &str, slug: &str) {
    let answer = sent(jojobot, "add_entity", add_args(kind, slug, slug)).await;
    assert!(!answer.contains("\"blocked\""), "{answer}");
}

async fn sent(jojobot: &Jojobot, verb: &'static str, args: Value) -> String {
    match jojobot.call(verb, args).await {
        Ok(answer) => json_of(&answer).to_string(),
        Err(error) => error.to_string(),
    }
}

/// Whether `bot` may set a record ceiling on `thread`, asked through a capture.
async fn sets_a_ceiling(jojobot: &Jojobot, bot: &str, thread: &str) -> bool {
    let sid = writing_as_bot(jojobot, &format!("bot:{bot}"));
    let extra = json!({"sets": {"record_capacity": "9"}, "sid": sid});
    let answer = sent(
        jojobot,
        "capture",
        with_args(capture_args(thread, "a ceiling"), extra),
    )
    .await;
    let landed = answer.contains("\"success\":true");
    if !landed {
        println!("{bot} on {thread}: {answer}");
    }
    landed
}

/// `gamma` and `omega`, with `delta` above `manages`, and a thread for each name in `threads`.
async fn writers_world(manages: &str, threads: &[&str]) -> Jojobot {
    let jojobot = handler();
    for slug in ["gamma", "omega", "delta"] {
        make_bot(&jojobot, slug).await;
    }
    let today = jojobot.clock().today_in(&jiff::tz::TimeZone::UTC);
    let bot = EntityId(format!("bot:{manages}"));
    let mut under = build_new_fact(bot, "reports to delta", today);
    under.fields.insert("reports_to".into(), "bot:delta".into());
    under.sets.insert("reports_to".into());
    jojobot.writes.capture(under).await.expect("captures");
    for slug in threads {
        made(&jojobot, "thread", slug).await;
    }
    jojobot
}

/// File a record on `thread` as a write under `run`, with `bot` recorded beside it or not.
async fn filed(jojobot: &Jojobot, thread: &str, bot: Option<&str>, run: Option<String>) {
    let today = jojobot.clock().today_in(&jiff::tz::TimeZone::UTC);
    let mut record = build_new_fact(EntityId(thread.into()), "filed", today).with_session(run);
    record.written_by_bot = bot.map(|bot| EntityId(bot.into()));
    let landed = jojobot.writes.capture(record).await.expect("captures");
    landed.written().expect("lands");
}

/// **A merge that brings a ceiling asks who filled the survivor too**: a record of the merging
/// bot's run on the survivor, with no bot recorded, makes that bot one of its writers.
#[tokio::test]
async fn a_merge_that_brings_a_ceiling_asks_who_filled_the_survivor() {
    let jojobot = writers_world("gamma", &["alpha", "beta"]).await;
    let run = crate::session::testing::seed_run(
        &jojobot,
        "delta",
        "fr02",
        "filing",
        jiff::Timestamp::now(),
    )
    .await;
    filed(&jojobot, "thread:beta", None, Some(run.0.clone())).await;
    assert!(sets_a_ceiling(&jojobot, "gamma", "thread:alpha").await);

    let sid = writing_as_bot(&jojobot, "bot:delta");
    let merge = json!({"duplicate": "thread:alpha", "survivor": "thread:beta", "sid": sid});
    let answer = sent(&jojobot, "merge_entities", merge).await;
    assert!(!answer.contains("\"success\":true"), "{answer}");
}
