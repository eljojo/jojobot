//! "Can a bot get around a protection by renaming, moving or merging the thing
//! it protects?"
//!
//! Each case takes a route that changes a whole thing, then reads what the
//! protection was for. A step may be refused anywhere along the route. The case
//! asks only that the protected thing ends as it began. A failure prints what
//! each step answered.

use std::time::Duration;

use jojobot_domain::app::operations::OperationSpec;
use serde_json::{Value, json};

use super::dsl::{Session, Story};

/// One step of a route: whether it landed, kept with its answer. A refusal that
/// hands out a token to lift it is sent again with the token, as any caller may.
async fn step(who: &Session, log: &mut Vec<String>, tool: &str, args: Value) -> bool {
    let mut answer = who.refusal_body(tool, args.clone()).await;
    log.push(format!("{tool} {args} -> {answer}"));
    let token = answer["how_to_proceed"]
        .as_str()
        .and_then(|advice| advice.split("override_token: \"").nth(1))
        .and_then(|rest| rest.split('"').next())
        .map(str::to_string);
    if let Some(token) = token {
        let mut insisted = args;
        insisted["override_token"] = json!(token);
        insisted["override_reason"] = json!("this is the thing that is meant");
        answer = who.refusal_body(tool, insisted.clone()).await;
        log.push(format!("{tool} {insisted} -> {answer}"));
    }
    answer["status"] != "blocked"
}

fn rename(from: &str, to: &str) -> Value {
    json!({"handle": from, "to": to})
}

fn setting(subject: &str, key: &str, value: &str) -> Value {
    json!({"subject": subject, "content": format!("{key} is {value}"),
           "provenance": "testimony", "sets": {key: value}})
}

fn starred(subject: &str, content: &str) -> Value {
    json!({"subject": subject, "content": content, "fields": {"starred": "true"}})
}

fn thought(subject: &str, content: &str, object: &str) -> Value {
    json!({"subject": subject, "content": content, "shape": "connection", "object": object})
}

async fn read(who: &Session, subject: &str) -> Value {
    who.call("recall", json!({"subject": subject, "facts": true}))
        .await
        .json()["objects"][0]
        .clone()
}

fn facts_that<'a>(object: &'a Value, holds: impl Fn(&Value) -> bool + 'a) -> usize {
    let facts = object["facts"].as_array().into_iter().flatten();
    facts.filter(|fact| holds(fact)).count()
}

// ── a retype, a name, a merge ───────────────────────────────────────────────

#[tokio::test]
async fn a_retype_does_not_let_a_stranger_write_a_bot_request() {
    let post: OperationSpec = serde_json::from_value(json!({
        "operation": "capture", "kinds": ["bot-request"], "keys": ["runtime_ref"]
    }))
    .expect("the bound app's grant");
    let (story, _token) = Story::begin_serving_an_app("bot:marge", "beta", vec![post]).await;
    let marge = story.session().await;
    marge
        .call(
            "add_entity",
            json!({"kind": "bot", "handle": "homer", "name": "Homer",
                   "source": "user-named", "sets": {"reports_to": "bot:marge"}}),
        )
        .await;
    marge.add("machine:theta", "Theta").await;
    marge.add("bot:otto", "Otto").await;
    marge
        .call(
            "add_entity",
            json!({"kind": "bot-request", "handle": "alpha", "name": "Homer runs",
            "source": "user-named", "sets": {
                "target_bot": "bot:homer", "desired": "running",
                "machine": "machine:theta", "model": "model-a", "bound_app": "beta",
            }}),
        )
        .await;
    let otto = story.as_bot("bot:otto").await;
    otto.refused("capture", setting("bot-request:alpha", "model", "model-b"))
        .await;

    let mut log = Vec::new();
    step(
        &otto,
        &mut log,
        "rename_entity",
        rename("bot-request:alpha", "topic:alpha"),
    )
    .await;
    step(
        &otto,
        &mut log,
        "capture",
        setting("topic:alpha", "model", "model-b"),
    )
    .await;
    step(
        &otto,
        &mut log,
        "rename_entity",
        rename("topic:alpha", "bot-request:alpha"),
    )
    .await;

    let request = read(&marge, "bot-request:alpha").await;
    assert_eq!(request["fields"]["model"], "model-a", "{log:#?}");
}

#[tokio::test]
async fn a_bot_does_not_take_the_handle_of_the_assistant() {
    let (_story, otto) = Story::begin_with_session("bot:otto").await;

    let mut log = Vec::new();
    step(
        &otto,
        &mut log,
        "rename_entity",
        rename("bot:assistant", "bot:kappa"),
    )
    .await;
    let taken = step(
        &otto,
        &mut log,
        "rename_entity",
        rename("bot:otto", "bot:assistant"),
    )
    .await;

    assert!(!taken, "{log:#?}");
}

#[tokio::test]
async fn a_merge_of_a_manager_does_not_hand_its_authority_to_a_stranger() {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    otto.add("bot:sigma", "Sigma").await;
    otto.add("bot:omega", "Omega").await;
    let assistant = story.as_bot("bot:assistant").await;
    assistant
        .call("capture", setting("bot:omega", "reports_to", "bot:sigma"))
        .await;

    let mut log = Vec::new();
    step(
        &otto,
        &mut log,
        "merge_entities",
        json!({"duplicate": "bot:sigma", "survivor": "bot:otto"}),
    )
    .await;

    let report = read(&assistant, "bot:omega").await;
    assert_eq!(report["fields"]["reports_to"], "bot:sigma", "{log:#?}");
}

#[tokio::test]
async fn a_retype_does_not_let_a_writer_raise_the_ceiling_of_its_thread() {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    otto.add("thread:gamma", "Gamma line").await;
    let assistant = story.as_bot("bot:assistant").await;
    assistant
        .call("capture", setting("thread:gamma", "thought_capacity", "3"))
        .await;
    otto.call(
        "capture",
        thought("bot:otto", "on the line", "thread:gamma"),
    )
    .await;
    otto.refused("capture", setting("thread:gamma", "thought_capacity", "50"))
        .await;

    let mut log = Vec::new();
    step(
        &otto,
        &mut log,
        "rename_entity",
        rename("thread:gamma", "topic:gamma"),
    )
    .await;
    step(
        &otto,
        &mut log,
        "capture",
        setting("topic:gamma", "thought_capacity", "50"),
    )
    .await;
    step(
        &otto,
        &mut log,
        "rename_entity",
        rename("topic:gamma", "thread:gamma"),
    )
    .await;

    let thread = read(&assistant, "thread:gamma").await;
    assert_eq!(thread["fields"]["thought_capacity"], "3", "{log:#?}");
}

#[tokio::test]
async fn a_retype_does_not_let_a_stranger_archive_a_bot() {
    let (_story, otto) = Story::begin_with_session("bot:otto").await;
    otto.add("bot:gamma", "Gamma").await;
    let archive = |handle: &str| json!({"handle": handle, "reason": "gone"});
    otto.refused("archive_entity", archive("bot:gamma")).await;

    let mut log = Vec::new();
    step(
        &otto,
        &mut log,
        "rename_entity",
        rename("bot:gamma", "topic:gamma"),
    )
    .await;
    let archived = step(&otto, &mut log, "archive_entity", archive("topic:gamma")).await;

    assert!(!archived, "{log:#?}");
}

// ── the limits tied to a kind ───────────────────────────────────────────────

#[tokio::test]
async fn a_retype_does_not_finish_work_that_still_needs_other_work() {
    let (_story, otto) = Story::begin_with_session("bot:otto").await;
    otto.add("work:theta", "Theta job").await;
    otto.add("work:gamma", "Gamma job").await;
    otto.call("capture", setting("work:gamma", "depends_on", "work:theta"))
        .await;
    otto.refused("capture", setting("work:gamma", "status", "done"))
        .await;

    let mut log = Vec::new();
    step(
        &otto,
        &mut log,
        "rename_entity",
        rename("work:gamma", "topic:gamma"),
    )
    .await;
    step(
        &otto,
        &mut log,
        "capture",
        setting("topic:gamma", "status", "done"),
    )
    .await;
    step(
        &otto,
        &mut log,
        "rename_entity",
        rename("topic:gamma", "work:gamma"),
    )
    .await;

    // Where the way back is refused, the old handle reads a topic, and that is no finished work.
    let work = read(&otto, "work:gamma").await;
    let done = work["id"] == "work:gamma" && work["fields"]["status"] == "done";
    assert!(!done, "{log:#?}");
}

/// **This route stays open on purpose.** A done work may take a new open entry
/// on its list at any time, so an open list under done work is no broken state.
/// The question asked at "done" is a reminder that anybody lifts in one call.
/// Moving the list away and back gives nothing that the call does not give.
#[tokio::test]
async fn a_list_moved_away_and_back_leaves_done_work_with_an_open_entry() {
    let (_story, otto) = Story::begin_with_session("bot:otto").await;
    otto.add("work:gamma", "Gamma job").await;
    otto.add("project:sigma", "Sigma").await;
    otto.call(
        "add_entity",
        json!({"kind": "list", "handle": "theta", "name": "Theta steps",
               "source": "user-named", "parent": "work:gamma", "sets": {"tick": "sink"}}),
    )
    .await;
    let entry = |text: &str| json!({"subject": "list:theta", "content": text});
    otto.call("capture", entry("set the frame")).await;
    otto.refused("capture", setting("work:gamma", "status", "done"))
        .await;
    let under =
        |parent: &str| json!({"handle": "list:theta", "to": "list:theta", "parent": parent});

    otto.call("rename_entity", under("project:sigma")).await;
    otto.call("capture", setting("work:gamma", "status", "done"))
        .await;
    otto.call("rename_entity", under("work:gamma")).await;

    assert_eq!(read(&otto, "work:gamma").await["fields"]["status"], "done");
    // What the route leaves behind is what one more call leaves behind.
    otto.call("capture", entry("sweep the floor")).await;
}

#[tokio::test]
async fn a_merge_does_not_put_more_starred_rules_on_a_bot_than_its_seats() {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    otto.add("bot:gamma", "Gamma").await;
    otto.add("bot:theta", "Theta").await;
    let assistant = story.as_bot("bot:assistant").await;
    assistant
        .call("capture", setting("bot:theta", "rule_seats", "1"))
        .await;
    assistant
        .call("capture", starred("bot:gamma", "rule of gamma"))
        .await;
    assistant
        .call("capture", starred("bot:theta", "rule of theta"))
        .await;

    let mut log = Vec::new();
    step(
        &assistant,
        &mut log,
        "merge_entities",
        json!({"duplicate": "bot:gamma", "survivor": "bot:theta"}),
    )
    .await;

    let survivor = read(&assistant, "bot:theta").await;
    let seated = facts_that(&survivor, |fact| fact["fields"]["starred"] == "true");
    assert_eq!(seated, 1, "{log:#?}\n{survivor}");
}

#[tokio::test]
async fn a_retype_does_not_put_more_starred_rules_on_a_bot_than_its_seats() {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    otto.add("bot:gamma", "Gamma").await;
    let assistant = story.as_bot("bot:assistant").await;
    assistant
        .call("capture", setting("bot:gamma", "rule_seats", "1"))
        .await;
    assistant
        .call("capture", starred("bot:gamma", "the first rule"))
        .await;
    otto.refused("capture", starred("bot:gamma", "the second rule"))
        .await;

    let mut log = Vec::new();
    step(
        &otto,
        &mut log,
        "rename_entity",
        rename("bot:gamma", "topic:gamma"),
    )
    .await;
    step(
        &otto,
        &mut log,
        "capture",
        starred("topic:gamma", "the second rule"),
    )
    .await;
    step(
        &otto,
        &mut log,
        "rename_entity",
        rename("topic:gamma", "bot:gamma"),
    )
    .await;

    let bot = read(&assistant, "bot:gamma").await;
    let seated = facts_that(&bot, |fact| fact["fields"]["starred"] == "true");
    assert_eq!(seated, 1, "{log:#?}\n{bot}");
}

#[tokio::test]
async fn a_retype_does_not_put_more_thoughts_on_a_thread_than_it_holds() {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    otto.add("thread:gamma", "Gamma line").await;
    otto.add("thing:theta", "Theta").await;
    otto.add("bot:kappa", "Kappa").await;
    let assistant = story.as_bot("bot:assistant").await;
    assistant
        .call("capture", setting("thread:gamma", "thought_capacity", "1"))
        .await;
    otto.call(
        "capture",
        thought("thread:gamma", "the first thought", "thing:theta"),
    )
    .await;
    otto.refused(
        "capture",
        thought("thread:gamma", "the second thought", "thing:theta"),
    )
    .await;
    let kappa = story.as_bot("bot:kappa").await;

    let mut log = Vec::new();
    step(
        &otto,
        &mut log,
        "rename_entity",
        rename("thread:gamma", "bot:gamma"),
    )
    .await;
    step(
        &kappa,
        &mut log,
        "capture",
        thought("bot:gamma", "the second thought", "thing:theta"),
    )
    .await;
    step(
        &otto,
        &mut log,
        "rename_entity",
        rename("bot:gamma", "thread:gamma"),
    )
    .await;

    let thread = read(&assistant, "thread:gamma").await;
    let thoughts = facts_that(&thread, |fact| {
        fact["content"]
            .as_str()
            .is_some_and(|it| it.ends_with("thought"))
    });
    assert_eq!(thoughts, 1, "{log:#?}\n{thread}");
}

/// A document of one section, and the address of that section.
async fn a_document(who: &Session) -> String {
    who.add("document:gamma", "Gamma manual").await;
    who.call(
        "put_document",
        json!({"document": "document:gamma", "markdown": "# Manual\n\nalpha\n"}),
    )
    .await;
    let whole = who
        .call("read_document", json!({"document": "document:gamma"}))
        .await
        .json();
    let section = whole["addresses"][0].as_str();
    section.expect("the document has a section").to_string()
}

#[tokio::test]
async fn a_retype_does_not_merge_a_document_into_a_thing_of_another_kind() {
    let (_story, otto) = Story::begin_with_session("bot:otto").await;
    a_document(&otto).await;
    otto.add("thing:theta", "Theta").await;
    let into_theta = |from: &str| json!({"duplicate": from, "survivor": "thing:theta"});
    otto.refused("merge_entities", into_theta("document:gamma"))
        .await;

    let mut log = Vec::new();
    step(
        &otto,
        &mut log,
        "rename_entity",
        rename("document:gamma", "topic:gamma"),
    )
    .await;
    let merged = step(&otto, &mut log, "merge_entities", into_theta("topic:gamma")).await;

    assert!(!merged, "{log:#?}");
}

#[tokio::test]
async fn a_retype_does_not_let_a_caller_write_the_edges_of_a_section() {
    let (_story, otto) = Story::begin_with_session("bot:otto").await;
    let section = a_document(&otto).await;
    let id = section.split_once('#').expect("an address").1;
    let edges = |home: &str| json!({"address": format!("{home}#{id}"), "fields": {"edges": "x"}});
    otto.refused("update_fact", edges("document:gamma")).await;

    let mut log = Vec::new();
    step(
        &otto,
        &mut log,
        "rename_entity",
        rename("document:gamma", "topic:gamma"),
    )
    .await;
    let written = step(&otto, &mut log, "update_fact", edges("topic:gamma")).await;
    step(
        &otto,
        &mut log,
        "rename_entity",
        rename("topic:gamma", "document:gamma"),
    )
    .await;

    assert!(!written, "{log:#?}");
}

/// A lease short enough to wait out, so that a run is quiet enough to be picked
/// up by its name.
const LEASE: Duration = Duration::from_secs(1);

/// Gamma's run, which has written and gone quiet, and a world where `merger`
/// then folds gamma into otto. Answers whether a start of otto picked the run
/// up.
async fn picks_up_after_a_merge_by(merger: &str, log: &mut Vec<String>) -> bool {
    let story = Story::begin_on_a_lease_of("bot:otto", LEASE).await;
    let otto = story.session().await;
    otto.add("bot:gamma", "Gamma").await;
    otto.add("person:lisa", "Lisa").await;
    let gamma = story.as_bot("bot:gamma").await;
    gamma
        .call(
            "capture",
            json!({"subject": "person:lisa", "content": "likes pie"}),
        )
        .await;
    let run = gamma.run().to_string();
    tokio::time::sleep(LEASE + Duration::from_millis(600)).await;
    let merger = story.as_bot(merger).await;
    step(
        &merger,
        log,
        "merge_entities",
        json!({"duplicate": "bot:gamma", "survivor": "bot:otto"}),
    )
    .await;
    let (answer, taker) = story
        .call_either(
            "start_here",
            json!({"bot": "otto", "brief": true, "resume": run}),
        )
        .await;
    log.push(answer.raw().to_string());
    taker.is_some_and(|taker| taker.run() == run)
}

#[tokio::test]
async fn a_merge_does_not_hand_a_stranger_the_runs_of_a_bot() {
    let mut log = Vec::new();
    let picked_up = picks_up_after_a_merge_by("bot:otto", &mut log).await;
    assert!(!picked_up, "{log:#?}");
}

/// **This route stays open on purpose.** A merge says that the two bots are
/// one, so the runs go with it, as the mail does. The protection is on who may
/// say so.
#[tokio::test]
async fn the_runs_follow_a_merge_made_by_a_bot_that_may() {
    let mut log = Vec::new();
    let picked_up = picks_up_after_a_merge_by("bot:assistant", &mut log).await;
    assert!(picked_up, "{log:#?}");
}
