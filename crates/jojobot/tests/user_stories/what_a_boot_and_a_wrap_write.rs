//! "I booted, and later I wrapped. What did each one write, and what does a
//! later read show?"
//!
//! A story's restart serves the same State again: it does not replay a log.

use serde_json::{Value, json};

use super::dsl::{Session, Story};
use super::folded_bot_box::without_a_box;

/// The fields `role:carpool` reads now.
async fn role(reader: &Session) -> Value {
    reader
        .call("recall", json!({"subject": "role:carpool", "reship": true}))
        .await
        .json()["objects"][0]["fields"]
        .clone()
}

/// **A claim writes the holder, the agent and the moment on the role.** A
/// refused claim changes none of them, a restart keeps them, and the holder's
/// wrap takes the holder off.
#[tokio::test]
async fn a_claim_is_written_with_its_agent_and_a_wrap_takes_it_off() {
    let story = Story::begin("bot:otto").await;
    let s = story.session().await.asking_whole();
    s.add("bot:gamma", "Gamma").await;
    let claim = |agent: &str| {
        json!({"bot": "gamma", "brief": true, "claim": "carpool", "agent": agent,
               "resume": "new"})
    };

    let (_, holder) = story.call("start_here", claim("agent-alpha")).await;
    let holder = holder.expect("a run");
    let held = role(&s).await;
    assert_eq!(held["holder"], holder.run(), "{held}");
    assert_eq!(held["agent"], "agent-alpha", "{held}");
    assert!(held["claimed_at"].is_string(), "{held}");

    holder.journal("holding").await;
    let (second, _) = story.call("start_here", claim("agent-beta")).await;
    assert_eq!(second.json()["session"]["claim"]["status"], "refused");
    let after = role(&s).await;
    for key in ["holder", "agent"] {
        assert_eq!(after[key], held[key], "{key}: {after}");
    }

    let again = story.restarted().await;
    let reader = again.session_carried_from(&s).await;
    let kept = role(&reader).await;
    for key in ["holder", "agent", "claimed_at"] {
        assert_eq!(kept[key], after[key], "{key}: {kept}");
    }

    let holder = again.session_carried_from(&holder).await;
    holder.wrap("done with the car").await;
    let freed = role(&reader).await;
    assert!(freed["holder"].is_null(), "{freed}");
    assert!(freed["agent"].is_null(), "{freed}");
}

/// **A pick-up writes the new agent on the role and starts no second run.**
#[tokio::test]
async fn a_pick_up_writes_the_new_agent_on_the_same_run() {
    let story = Story::begin("bot:otto").await;
    let s = story.session().await.asking_whole();
    s.add("bot:gamma", "Gamma").await;
    let (_, first) = story
        .call(
            "start_here",
            json!({"bot": "gamma", "brief": true, "claim": "carpool",
                   "agent": "agent-alpha"}),
        )
        .await;
    let first = first.expect("a run");
    first.journal("holding").await;

    let (answer, picked) = story
        .call(
            "start_here",
            json!({"bot": "gamma", "brief": true, "claim": "carpool",
                   "agent": "agent-beta", "resume": first.run()}),
        )
        .await;
    let picked = picked.expect("the pick-up hands back a key");
    assert_eq!(answer.json()["session"]["claim"]["status"], "taken");
    let held = role(&s).await;
    assert_eq!(held["holder"], first.run(), "{held}");
    assert_eq!(held["agent"], "agent-beta", "{held}");

    let listed = picked.call("list_runs", json!({})).await.json();
    let runs = listed["runs"].as_array().expect("the runs");
    assert_eq!(runs.len(), 1, "{listed}");
    assert_eq!(runs[0]["state"], "active", "{listed}");
}

/// **A wrap answers with what it changed**, and the closed run and its story
/// read the same after a restart. A run that had written nothing is created by
/// its wrap.
#[tokio::test]
async fn a_wrap_says_what_it_changed_and_the_story_stays() {
    let story = Story::begin("bot:otto").await;
    let s = story.session().await.asking_whole();
    s.add("bot:gamma", "Gamma").await;
    let wrote = story.as_bot("bot:gamma").await;
    wrote.journal("working").await;
    let silent = story
        .call(
            "start_here",
            json!({"bot": "gamma", "brief": true, "resume": "new"}),
        )
        .await
        .1
        .expect("a run");
    let (wrote_name, silent_name) = (wrote.run().to_string(), silent.run().to_string());

    let receipt = wrote
        .call("wrap_session", json!({"story": "counted the spokes"}))
        .await
        .json();
    let changed = receipt["changed"].to_string();
    assert!(changed.contains("\"wrapped\""), "{receipt}");
    assert!(changed.contains("\"entry\""), "{receipt}");
    assert_eq!(receipt["session"]["state"], "wrapped", "{receipt}");

    let created = silent
        .call("wrap_session", json!({"story": "nothing to count"}))
        .await
        .json();
    assert!(
        created["changed"].to_string().contains("created"),
        "{created}"
    );

    let again = story.restarted().await;
    let reader = again
        .call(
            "start_here",
            json!({"bot": "gamma", "brief": true, "resume": "new"}),
        )
        .await
        .1
        .expect("a run");
    for (run, told) in [(wrote_name, "spokes"), (silent_name, "nothing to count")] {
        let read = reader
            .call(
                "recall",
                json!({"subject": format!("session:{run}"), "prose": true, "reship": true}),
            )
            .await
            .json();
        let record = &read["objects"][0];
        assert_eq!(record["fields"]["state"], "wrapped", "{read}");
        assert!(record["prose"].to_string().contains(told), "{read}");
    }
}

/// **A box a boot had to open is opened once.** The next boot says nothing of a
/// repair, and mail posted to the box is there after a restart.
#[tokio::test]
async fn a_box_a_boot_opened_is_not_repaired_again_and_takes_mail() {
    let story = Story::begin("bot:otto").await;
    let s = story.session().await.asking_whole();
    without_a_box(&story, "bot:gamma", "Gamma").await;

    let (first, run) = story
        .call("start_here", json!({"bot": "gamma", "brief": true}))
        .await;
    let first = first.json();
    assert_eq!(
        first["identity"]["owned_mailbox"]["healed"], true,
        "{first}"
    );
    run.expect("a run").journal("working").await;
    s.call(
        "post_message",
        json!({"to": "bot:gamma", "body": "the spokes are counted"}),
    )
    .await;

    let again = story.restarted().await;
    let (second, run) = again
        .call(
            "start_here",
            json!({"bot": "gamma", "brief": true, "resume": "new"}),
        )
        .await;
    let second = second.json();
    let owned = &second["identity"]["owned_mailbox"];
    assert!(owned["healed"].is_null(), "{second}");
    run.expect("a run")
        .call("read_mailbox", json!({}))
        .await
        .says("the spokes are counted");
}

/// **A wrapped run is not picked up by its name.** The refusal writes nothing,
/// and the code its wrap handed back still reopens the run.
#[tokio::test]
async fn a_wrapped_run_refused_by_its_name_is_left_as_it_was() {
    let story = Story::begin("bot:otto").await;
    let s = story.session().await.asking_whole();
    s.add("bot:gamma", "Gamma").await;
    let run = story.as_bot("bot:gamma").await;
    run.journal("working").await;
    let name = run.run().to_string();
    let code = run
        .call("wrap_session", json!({"story": "counted the spokes"}))
        .await
        .json()["wrap_code"]
        .as_str()
        .expect("a code")
        .to_string();
    let written = story.log_events().await;

    s.refused(
        "start_here",
        json!({"bot": "gamma", "resume": name, "sid": null}),
    )
    .await
    .says("\"wrote\":false");
    assert_eq!(
        story.log_events().await,
        written,
        "a refusal writes nothing"
    );

    let (_, reopened) = story
        .call("start_here", json!({"bot": "gamma", "resume": code}))
        .await;
    assert_eq!(reopened.expect("the code hands back a key").run(), name);
}
