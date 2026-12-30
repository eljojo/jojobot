//! "Can somebody get around a rule by renaming the thing, giving it another kind, or folding it
//! into another?" No. What an act on a whole thing did is asked once, whichever verb did it.

use serde_json::{Value, json};

use super::chart::reporting_to;
use super::dsl::{Session, Story};

const OWNS: &str = "HandleDeclined";
const TAKEN: &str = "FormerNameOfABot";
const KEYS: &str = "RetypeCarriesGuardedKeys";
const LOST: &str = "MergeCarriesGuardedKeys";

fn renaming(from: &str, to: &str) -> Value {
    json!({"handle": from, "to": to})
}

fn folding(duplicate: &str, survivor: &str) -> Value {
    json!({"duplicate": duplicate, "survivor": survivor, "reason": "entered twice"})
}

async fn sets(s: &Session, subject: &str, sets: Value) {
    let write = json!({"subject": subject, "content": "what it holds", "sets": sets});
    s.call("capture", write).await;
}

/// The act is refused for `code`, and the log is as it was.
async fn stays(story: &Story, by: &Session, tool: &str, args: Value, code: &str) {
    let before = story.log_events().await;
    let said = by.refused(tool, args.clone()).await.json();
    assert_eq!(said["refusal_code"], code, "{tool} {args}: {said}");
    assert_eq!(
        story.log_events().await,
        before,
        "a refused {tool} wrote: {args}"
    );
}

/// Otto and the bots of a story, none with a manager.
async fn world(bots: &[(&str, &str)]) -> (Story, Session) {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    for (handle, name) in bots {
        s.add(handle, name).await;
    }
    (story, s)
}

#[tokio::test]
async fn a_bot_is_not_ended_by_giving_it_another_kind() {
    let (story, s) = world(&[("bot:gamma", "Gamma"), ("bot:omega", "Omega")]).await;
    let omega = story.as_bot("bot:omega").await;
    let retype = renaming("bot:gamma", "topic:gamma");
    stays(&story, &omega, "rename_entity", retype.clone(), OWNS).await;

    let head = story.as_bot("bot:assistant").await;
    head.call("rename_entity", retype).await;
    s.call("recall", json!({"subject": "topic:gamma"})).await;
}

#[tokio::test]
async fn a_request_does_not_leave_its_kind_to_be_rewritten() {
    let (story, s) = world(&[("bot:omega", "Omega")]).await;
    let head = story.as_bot("bot:assistant").await;
    head.add("bot:homer", "Homer").await;
    s.add("machine:theta", "Theta").await;
    head.call("capture", reporting_to("bot:homer", "bot:otto"))
        .await;
    let spec = json!({"target_bot": "bot:homer", "desired": "running", "machine": "machine:theta",
                      "model": "model-a", "bound_app": "beta"});
    s.call(
        "add_entity",
        json!({"kind": "bot-request", "handle": "alpha", "name": "Homer runs",
               "source": "user-named", "sets": spec}),
    )
    .await;

    let omega = story.as_bot("bot:omega").await;
    let out = renaming("bot-request:alpha", "topic:alpha");
    for by in [&omega, &s] {
        stays(&story, by, "rename_entity", out.clone(), KEYS).await;
    }

    omega.add("topic:kappa", "Kappa").await;
    sets(&omega, "topic:kappa", spec).await;
    let into = renaming("topic:kappa", "bot-request:kappa");
    stays(&story, &omega, "rename_entity", into, KEYS).await;
}

#[tokio::test]
async fn the_bots_that_the_software_ships_keep_their_handles() {
    let (story, s) = world(&[]).await;
    let head = story.as_bot("bot:assistant").await;
    for by in [&s, &head] {
        for (from, to) in [("bot:assistant", "bot:kappa"), ("bot:defrag", "bot:kappa")] {
            let rename = renaming(from, to);
            stays(
                &story,
                by,
                "rename_entity",
                rename,
                "ShippedBotKeepsItsHandle",
            )
            .await;
        }
    }
}

#[tokio::test]
async fn a_name_that_a_bot_has_had_goes_to_nothing_else() {
    let (story, s) = world(&[("bot:gamma", "The Original"), ("bot:omega", "Omega")]).await;
    s.add("topic:theta", "Theta").await;
    s.call("rename_entity", renaming("bot:gamma", "bot:epsilon"))
        .await;

    for (tool, args) in [
        ("rename_entity", renaming("bot:omega", "bot:gamma")),
        ("rename_entity", renaming("topic:theta", "bot:gamma")),
        (
            "add_entity",
            json!({"kind": "bot", "handle": "gamma", "name": "The Spare", "source": "user-named"}),
        ),
    ] {
        stays(&story, &s, tool, args, TAKEN).await;
    }

    // The bot itself takes its old name back, and the name of a bot that was folded into it.
    s.call("rename_entity", renaming("bot:epsilon", "bot:gamma"))
        .await;
    let head = story.as_bot("bot:assistant").await;
    head.call("merge_entities", folding("bot:omega", "bot:gamma"))
        .await;
    s.call("rename_entity", renaming("bot:gamma", "bot:omega"))
        .await;
}

#[tokio::test]
async fn a_writer_of_a_thread_does_not_raise_its_ceiling_as_a_topic() {
    let (story, s) = world(&[("bot:beta", "Beta")]).await;
    let head = story.as_bot("bot:assistant").await;
    head.call("capture", reporting_to("bot:otto", "bot:beta"))
        .await;
    s.add("thread:theta", "Theta").await;
    s.fact("thread:theta", "a note").await;
    let beta = story.as_bot("bot:beta").await;

    // A thread with no ceiling may leave its kind, and does not come back with one a writer set.
    s.call("rename_entity", renaming("thread:theta", "topic:theta"))
        .await;
    sets(&s, "topic:theta", json!({"thought_capacity": "9"})).await;
    let back = renaming("topic:theta", "thread:theta");
    stays(&story, &s, "rename_entity", back.clone(), KEYS).await;

    // A bot above the writer brings it back, and then no writer takes it out.
    beta.call("rename_entity", back).await;
    let out = renaming("thread:theta", "topic:theta");
    stays(&story, &s, "rename_entity", out, KEYS).await;

    // Nor does the writer fold it into a thread that it made wider.
    let wider = json!({"kind": "thread", "handle": "delta", "name": "Delta",
                       "source": "user-named", "sets": {"thought_capacity": "50"}});
    s.call("add_entity", wider).await;
    let fold = folding("thread:theta", "thread:delta");
    stays(&story, &s, "merge_entities", fold.clone(), LOST).await;
    beta.call("merge_entities", fold).await;
}

#[tokio::test]
async fn a_lease_of_a_role_does_not_come_along() {
    let (story, s) = world(&[]).await;
    s.add_under("bot:otto", "role:kappa", "Kappa").await;
    s.add("topic:theta", "Theta").await;
    sets(&s, "topic:theta", json!({"holder": "bot:otto"})).await;
    let lease = "RoleFieldGuarded";
    let fold = folding("topic:theta", "role:kappa");
    stays(&story, &s, "merge_entities", fold, lease).await;
    let into = json!({"handle": "topic:theta", "to": "role:theta", "parent": "bot:otto"});
    stays(&story, &s, "rename_entity", into, lease).await;

    // A blank does not end the lease of the run that holds the role.
    let claim = json!({"bot": "otto", "brief": true, "claim": "kappa", "resume": "new"});
    let (held, _) = story.call("start_here", claim).await;
    let held = held.json();
    assert_eq!(held["session"]["claim"]["status"], "taken", "{held}");
    s.add("topic:sigma", "Sigma").await;
    let blank = json!({"holder": "", "claimed_at": ""});
    sets(&s, "topic:sigma", blank).await;
    let fold = folding("topic:sigma", "role:kappa");
    stays(&story, &s, "merge_entities", fold, lease).await;
}

#[tokio::test]
async fn work_is_not_finished_under_another_kind() {
    let (_story, s) = world(&[]).await;
    s.add("work:sigma", "Sigma").await;
    s.add("work:phi", "Phi").await;
    sets(&s, "work:sigma", json!({"status": "now"})).await;
    let waits = json!({"status": "now", "depends_on": "work:sigma"});
    sets(&s, "work:phi", waits).await;

    s.call("rename_entity", renaming("work:phi", "topic:phi"))
        .await;
    sets(&s, "topic:phi", json!({"status": "done"})).await;
    let back = renaming("topic:phi", "work:phi");
    let said = s.refused("rename_entity", back.clone()).await;
    said.says("work:sigma");

    sets(&s, "topic:phi", json!({"status": "now"})).await;
    s.call("rename_entity", back).await;
}

#[tokio::test]
async fn a_list_moved_away_does_not_hold_its_work_open() {
    let (_story, s) = world(&[]).await;
    s.add("work:phi", "Phi").await;
    s.add("topic:theta", "Theta").await;
    s.add_under("work:phi", "list:kappa", "Kappa").await;
    s.call(
        "capture",
        json!({"subject": "list:kappa", "content": "sweep the flue"}),
    )
    .await;
    let to = |parent: &str| json!({"handle": "list:kappa", "to": "list:kappa", "parent": parent});
    s.call("rename_entity", to("topic:theta")).await;
    sets(&s, "work:phi", json!({"status": "done"})).await;
    // A done thing may take an open entry at any time, so the way back is open.
    s.call("rename_entity", to("work:phi")).await;
}

/// A rule of a bot, and one that takes a seat at its boot.
async fn stars(s: &Session, subject: &str, rules: usize) {
    for number in 0..rules {
        let rule = json!({"subject": subject, "content": format!("rule {number} of {subject}"),
                          "fields": {"starred": "true"}});
        s.call("capture", rule).await;
    }
}

#[tokio::test]
async fn nobody_gets_more_seats_than_it_has() {
    let (story, s) = world(&[("bot:gamma", "Gamma"), ("bot:omega", "Omega")]).await;
    let head = story.as_bot("bot:assistant").await;
    sets(&head, "bot:gamma", json!({"rule_seats": "1"})).await;
    stars(&s, "bot:gamma", 1).await;
    stars(&s, "bot:omega", 1).await;
    let seats = "SeatsFull";
    let fold = folding("bot:omega", "bot:gamma");
    stays(&story, &head, "merge_entities", fold, seats).await;

    // A thing that is no bot has no seats, and does not become a bot with too many.
    s.add("topic:kappa", "Kappa").await;
    stars(&s, "topic:kappa", 6).await;
    let into = renaming("topic:kappa", "bot:kappa");
    stays(&story, &s, "rename_entity", into, seats).await;
}

#[tokio::test]
async fn claims_of_others_do_not_become_too_many_thoughts() {
    let (story, s) = world(&[("bot:gamma", "Gamma"), ("bot:omega", "Omega")]).await;
    let head = story.as_bot("bot:assistant").await;
    s.add("topic:theta", "Theta").await;
    sets(&head, "bot:gamma", json!({"thought_capacity": "2"})).await;
    let link = |words: &str| {
        json!({"subject": "bot:gamma", "content": words, "shape": "connection",
               "object": "topic:theta"})
    };
    // What another bot connects to a bot is an ordinary claim, and on a topic it is a thought.
    s.call("capture", link(&"a long line ".repeat(30))).await;
    let out = renaming("bot:gamma", "topic:gamma");
    let long = "ThoughtTooLong";
    stays(&story, &head, "rename_entity", out.clone(), long).await;
    for words in ["one", "two", "three"] {
        s.call("capture", link(words)).await;
    }
    sets(&head, "bot:gamma", json!({"thought_body_cap": "900"})).await;
    stays(&story, &head, "rename_entity", out, "RoomFull").await;
}

#[tokio::test]
async fn a_document_with_sections_stays_a_document() {
    let (story, s) = world(&[]).await;
    s.add("document:theta", "Theta").await;
    let out = renaming("document:theta", "topic:theta");
    s.call(
        "put_document",
        json!({"document": "document:theta", "markdown": "# Kiln\n\nThe flue is cold.\n"}),
    )
    .await;
    stays(&story, &s, "rename_entity", out, "DocumentKeepsItsKind").await;
    s.add("document:kappa", "Kappa").await;
    s.call("rename_entity", renaming("document:kappa", "topic:kappa"))
        .await;
}

#[tokio::test]
async fn the_runs_of_a_folded_bot_go_with_it() {
    let (story, _s) = world(&[("bot:gamma", "Gamma"), ("bot:omega", "Omega")]).await;
    let gamma = story.as_bot("bot:gamma").await;
    gamma.journal("a private errand").await;
    let omega = story.as_bot("bot:omega").await;
    let fold = folding("bot:gamma", "bot:omega");
    stays(&story, &omega, "merge_entities", fold.clone(), OWNS).await;

    let head = story.as_bot("bot:assistant").await;
    head.call("merge_entities", fold).await;
    let listed = omega.call("list_runs", json!({})).await;
    listed.says(gamma.run());
}

#[tokio::test]
async fn nobody_puts_the_operator_away() {
    let (story, s) = world(&[]).await;
    s.names_lisa_the_operator().await;
    let head = story.as_bot("bot:assistant").await;
    for by in [&s, &head] {
        let away = json!({"handle": "person:lisa", "reason": "a mistaken write"});
        let code = "ArchiveWouldUnseatTheOperator";
        stays(&story, by, "archive_entity", away, code).await;
    }
    // A new handle of a person stays open.
    s.call("rename_entity", renaming("person:lisa", "person:marge"))
        .await;
}
