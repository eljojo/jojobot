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
    let (story, _s) = world(&[("bot:gamma", "Gamma"), ("bot:omega", "Omega")]).await;
    let omega = story.as_bot("bot:omega").await;
    let retype = renaming("bot:gamma", "topic:gamma");
    let head = story.as_bot("bot:assistant").await;
    for who in [&omega, &head] {
        let code = "MailboxRenameWouldChangeWhoMayRead";
        stays(&story, who, "rename_entity", retype.clone(), code).await;
    }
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
async fn a_bot_with_more_rules_than_seats_keeps_them_and_takes_no_new_one() {
    let (story, s) = world(&[("bot:gamma", "Gamma"), ("bot:omega", "Omega")]).await;
    let head = story.as_bot("bot:assistant").await;
    sets(&head, "bot:gamma", json!({"rule_seats": "1"})).await;
    stars(&s, "bot:gamma", 1).await;
    stars(&s, "bot:omega", 1).await;
    let fold = folding("bot:omega", "bot:gamma");
    head.call("merge_entities", fold).await;
    let rule = json!({"subject": "bot:gamma", "content": "one more rule",
                      "fields": {"starred": "true"}});
    stays(&story, &s, "capture", rule, "SeatsFull").await;

    s.add("topic:kappa", "Kappa").await;
    stars(&s, "topic:kappa", 6).await;
    let into = renaming("topic:kappa", "bot:kappa");
    s.call("rename_entity", into).await;
}

#[tokio::test]
async fn a_document_with_sections_may_change_its_kind() {
    let (_story, s) = world(&[]).await;
    s.add("document:theta", "Theta").await;
    let out = renaming("document:theta", "topic:theta");
    s.call(
        "put_document",
        json!({"document": "document:theta", "markdown": "# Kiln\n\nThe flue is cold.\n"}),
    )
    .await;
    s.call("rename_entity", out).await;
    let page = s
        .call(
            "recall",
            json!({"subject": "topic:theta", "facts": true, "details": true}),
        )
        .await;
    page.says("The flue is cold.");
}

/// **A rule asks no more of a rename, a merge, an edit or a resend than the release before did.**
/// Each of these calls landed on release 9.3.6.
#[tokio::test]
async fn what_the_release_before_let_through_still_lands() {
    let (story, s) = world(&[("bot:delta", "Delta")]).await;
    let head = story.as_bot("bot:assistant").await;

    s.add("thing:alpha", "Alpha").await;
    s.add("topic:beta", "Beta").await;
    sets(&s, "thing:alpha", json!({"waiting_on": "topic:beta"})).await;
    s.call("rename_entity", renaming("thing:alpha", "work:alpha"))
        .await;

    s.add("thing:fern", "Fern").await;
    s.add_under("thing:fern", "rhythm:gamma", "Gamma").await;
    sets(&s, "rhythm:gamma", json!({"cadence_days": "7"})).await;
    let note = s.fact("rhythm:gamma", "a note").await;
    let label = json!({"address": note, "fields": {"cadence_days": "weekly"}});
    s.call("update_fact", label).await;
    let recalled = json!({"subject": "rhythm:gamma"});
    let held = s.call("recall", recalled).await.json();
    assert_eq!(held["objects"][0]["fields"]["cadence_days"], "7", "{held}");
    let sent = json!({"address": note, "sets": {"cadence_days": "weekly"}});
    stays(&story, &s, "update_fact", sent, "BreaksType").await;

    let ceilings = ["rule_seats", "thought_capacity", "thought_body_cap"];
    let delta = story.as_bot("bot:delta").await;
    for key in ceilings {
        let own = |value: &str| {
            let mut own = json!({"one_liner": format!("sent with {key}")});
            own[key] = value.into();
            own
        };
        sets(&head, "bot:delta", own("30")).await;
        sets(&delta, "bot:delta", own("30")).await;
        let label = json!({"subject": "bot:delta", "content": "a note", "fields": {key: "30"}});
        delta.call("capture", label).await;
        let whole = json!({"handle": "bot:delta", "sets": own("30")});
        delta.call("update_entity", whole).await;
        let more = json!({"subject": "bot:delta", "content": "more", "sets": own("31")});
        stays(&story, &delta, "capture", more, "KeyNotYours").await;
    }
}

/// **The reserve lets one claim into an exactly full thing**, and a batch spends none of it.
#[tokio::test]
async fn a_batch_does_not_borrow_past_a_record_ceiling() {
    let (story, s) = world(&[]).await;
    let head = story.as_bot("bot:assistant").await;
    s.add("list:kappa", "Kappa").await;
    sets(&head, "list:kappa", json!({"record_capacity": "4"})).await;
    s.fact("list:kappa", "tent").await;
    let batch = |entries: &[&str], borrow: bool| json!({"subject": "list:kappa", "entries": entries, "borrow": borrow});
    let three = ["stove", "kettle", "lantern"];
    for borrow in [false, true] {
        let past = batch(&three, borrow);
        stays(&story, &s, "capture", past.clone(), "OverCapacity").await;
        let said = s.refused("capture", past).await.json();
        assert_eq!(
            said["records"].as_array().map(Vec::len),
            Some(2),
            "what it holds rides along: {said}"
        );
    }
    s.call("capture", batch(&three[..2], true)).await;
    let full = batch(&three[2..], false);
    stays(&story, &s, "capture", full, "OverCapacity").await;
    s.call("capture", batch(&three[2..], true)).await;
    let over = json!({"subject": "list:kappa", "content": "rope", "borrow": true});
    stays(&story, &s, "capture", over, "OverCapacity").await;
}

/// **No merge goes past a ceiling**: not the one that the thing that stays had, nor the one it has
/// after. Of two record ceilings the lower one counts, whichever was written last. The keys come
/// from the program, so a new ceiling has to say here what a merge does with it.
#[tokio::test]
async fn a_merge_goes_past_no_ceiling() {
    use jojobot_domain::memory::{Writer, kinds};
    let ceilings = kinds::every_row().filter(|row| matches!(row.writer, Writer::Ceiling(_)));
    for key in ceilings.map(|row| row.key) {
        let (small, large, code) = match key {
            "record_capacity" => ("3", "9", "OverCapacity"),
            "thought_capacity" => ("1", "10", "MergeOverfillsRoom"),
            "thought_body_cap" => ("9", "90", "MergeThoughtTooLong"),
            // The rules past the seats stay, and a boot carries as many as it has seats.
            "rule_seats" => continue,
            // It bounds how long a thought counts, and not how many a thing holds.
            "thought_ages_after_runs" => continue,
            // These two are no numbers: they say how a bot boots.
            "claims_role" | "requires_agent" => continue,
            new => panic!("say what a merge does with {new}"),
        };
        let (gamma, omega) = ("thread:gamma", "thread:omega");
        for (numbers, lands) in [
            ([(gamma, small), (omega, large)], false),
            ([(gamma, large), (omega, small)], false),
            ([(omega, small), (gamma, large)], key != "record_capacity"),
        ] {
            let (story, s) = world(&[]).await;
            let head = story.as_bot("bot:assistant").await;
            head.call("capture", reporting_to("bot:otto", "bot:assistant"))
                .await;
            s.add("thing:fern", "Fern").await;
            for thread in [gamma, omega] {
                s.add(thread, thread).await;
                let thought = json!({"subject": thread, "content": "it wants a new needle",
                                     "shape": "connection", "object": "thing:fern"});
                s.call("capture", thought).await;
            }
            for (thread, value) in numbers {
                let mut own = json!({"record_capacity": "9"});
                own[key] = value.into();
                sets(&head, thread, own).await;
            }
            let fold = folding(omega, gamma);
            match lands {
                true => drop(head.call("merge_entities", fold).await),
                false => stays(&story, &head, "merge_entities", fold, code).await,
            }
        }
    }
}

/// **A loop of needs that a merge made comes undone one need at a time**, and an edit makes none.
#[tokio::test]
async fn a_standing_loop_of_needs_can_be_edited_out() {
    let (_story, s) = world(&[]).await;
    for work in ["alpha", "beta", "omega", "gamma", "kappa"] {
        s.add(&format!("work:{work}"), work).await;
    }
    let needs = |work: &str, needs: &str| json!({"subject": work, "content": "it waits", "sets": {"depends_on": needs}});
    let alpha = needs("work:alpha", "work:gamma,work:kappa");
    let held = s.call("capture", alpha).await.json()["address"].clone();
    s.call("capture", needs("work:beta", "work:alpha")).await;
    s.call("capture", needs("work:omega", "work:alpha")).await;
    let edit = |change: Value| json!({"address": held, "sets_add": change});
    let said = s.refused("update_fact", edit(json!({"depends_on": "work:beta"})));
    said.await.says("would close a loop of needs");

    s.call("merge_entities", folding("work:gamma", "work:beta"))
        .await;
    s.call("merge_entities", folding("work:kappa", "work:omega"))
        .await;
    for need in ["work:beta", "work:omega"] {
        let off = json!({"address": held, "sets_remove": {"depends_on": need}});
        s.call("update_fact", off).await;
    }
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
    // Another person is put away, and a new handle of the operator stays open.
    s.add("person:bart", "Bart").await;
    let away = json!({"handle": "person:bart", "reason": "a mistaken write"});
    s.call("archive_entity", away).await;
    s.call("rename_entity", renaming("person:lisa", "person:marge"))
        .await;
}
