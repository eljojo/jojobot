//! "My worker holds the role and is busy reading what I sent. Don't hand the
//! role to somebody else under it."
//!
//! A bot that reads a message of its own box is at work, so the read renews the
//! lease of the role its run holds, though the read writes no claim of its own.

use std::time::Duration;

use serde_json::json;

use super::dsl::{Session, Story};

async fn claimed_at(who: &Session) -> jiff::Timestamp {
    let role = who
        .call("recall", json!({"subject": "role:carpool", "reship": true}))
        .await
        .json();
    role["objects"][0]["fields"]["claimed_at"]
        .as_str()
        .and_then(|at| at.parse().ok())
        .unwrap_or_else(|| panic!("the role says when it was claimed: {role}"))
}

#[tokio::test]
async fn reading_one_message_of_its_own_box_renews_the_role_the_run_holds() {
    let minutes = |n: u64| Duration::from_secs(n * 60);
    let story = Story::begin_on_the_real_lease("bot:otto").await;
    let s = story.session().await;
    s.add("bot:gamma", "Gamma").await;
    s.add("bot:delta", "Delta").await;
    let message = s.post("gamma", "The route", "Take the long way.").await;

    let (booted, holder) = story
        .call(
            "start_here",
            json!({"bot": "gamma", "brief": true, "claim": "carpool"}),
        )
        .await;
    assert_eq!(
        booted.json()["session"]["claim"]["status"],
        "taken",
        "{}",
        booted.raw()
    );
    let holder = holder.expect("the boot hands back a run");
    // Delivery is taken now, so the read below changes no message.
    holder.call("read_mailbox", json!({})).await;

    // Ten minutes on, past the age at which a renewal is due.
    let later = story
        .restarted_on_a_lease_of_a_clock_ahead_by(minutes(45), minutes(10))
        .await;
    let holder = later.session_carried_from(&holder).await;
    let watcher = later.as_bot("bot:delta").await;
    let before = claimed_at(&watcher).await;

    holder
        .call("read_message", json!({"message_id": &message}))
        .await
        .says("Take the long way.");

    // The renewal runs after the answer, so the read of the role waits for it.
    let mut after = claimed_at(&watcher).await;
    for _ in 0..100 {
        if after > before {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
        after = claimed_at(&watcher).await;
    }
    assert!(
        after.duration_since(before) >= jiff::SignedDuration::from_mins(9),
        "the read renewed the lease: {before} then {after}"
    );
}
