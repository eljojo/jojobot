//! "Gamma's assistant says which agent holds the role every time it boots.
//! Why does the role end up with a record for each boot?"
//!
//! A bot that sets again the keys its own earlier "Set ... on" record holds,
//! and that nothing else holds, rewrites that record in place. Any other write
//! appends, as it always did.

use serde_json::{Value, json};

use super::dsl::{Session, Story};

/// The active records of `handle` that say which keys they set.
async fn set_records(s: &Session, handle: &str) -> Vec<Value> {
    let read = s.recall(handle).await.json();
    read["objects"][0]["facts"]
        .as_array()
        .expect("a recall with facts lists them")
        .iter()
        .filter(|fact| {
            fact["status"] == "active"
                && fact["content"]
                    .as_str()
                    .is_some_and(|words| words.starts_with("Set "))
        })
        .cloned()
        .collect()
}

/// A bot booted with its role claimed, and the colleague that writes beside it.
async fn gamma_and_marge(story: &Story) -> (Session, Session) {
    let s = story.session().await.asking_whole();
    s.add("bot:gamma", "Gamma").await;
    s.add("bot:marge", "Marge").await;
    let (_, gamma) = story
        .call(
            "start_here",
            json!({"bot": "gamma", "brief": true, "claim": "gamma"}),
        )
        .await;
    let marge = story.as_bot("bot:marge").await;
    (gamma.expect("gamma boots").asking_whole(), marge)
}

async fn set_agent(s: &Session, handle: &str, agent: &str) -> Value {
    s.call(
        "update_entity",
        json!({"handle": handle, "sets": {"agent": agent}}),
    )
    .await
    .json()
}

/// **Three writes in the writer's queue, in a fixed order, with no timer.** A write
/// held after it landed keeps the queue; `theirs` is admitted behind it and has not
/// landed; `ours` then reads what is true so far and is admitted behind `theirs`.
/// The writer counts each write it admits, and the held write is let go only once
/// both have been counted, so `ours` selected before `theirs` landed.
async fn ours_selects_before_theirs_lands<T>(
    story: &Story,
    store: &super::dsl::Blindable,
    held: impl std::future::Future<Output = String>,
    theirs: impl std::future::Future<Output = T>,
    ours: impl std::future::Future<Output = Value>,
) -> Value {
    let writer = story.writer.clone();
    let gate = store.holds_the_next_write();
    let theirs_may_start = tokio::sync::Notify::new();
    let ours_may_start = tokio::sync::Notify::new();
    let admitted = |count: u64| {
        let writer = writer.clone();
        async move {
            while writer.submitted_jobs() < count {
                tokio::task::yield_now().await;
            }
        }
    };
    let order = async {
        gate.reached().await;
        let holding = writer.submitted_jobs();
        theirs_may_start.notify_one();
        admitted(holding + 1).await;
        ours_may_start.notify_one();
        admitted(holding + 2).await;
        gate.release();
    };
    let theirs = async {
        theirs_may_start.notified().await;
        theirs.await
    };
    let ours = async {
        ours_may_start.notified().await;
        ours.await
    };
    let (_, _, written, ()) = tokio::join!(held, theirs, ours, order);
    written
}

#[tokio::test]
async fn a_bot_setting_the_same_key_again_rewrites_its_own_record() {
    let story = Story::begin("bot:otto").await;
    let (gamma, _) = gamma_and_marge(&story).await;

    set_agent(&gamma, "role:gamma", "a1").await;
    let second = set_agent(&gamma, "role:gamma", "a2").await;
    assert_ne!(second["status"], "blocked", "{second}");

    let records = set_records(&gamma, "role:gamma").await;
    assert_eq!(records.len(), 1, "one record holds the agent: {records:?}");
    assert_eq!(records[0]["sets"]["agent"], "a2", "{records:?}");
    let read = gamma.recall("role:gamma").await.json();
    assert_eq!(read["objects"][0]["fields"]["agent"], "a2", "{read}");

    let address = records[0]["address"]
        .as_str()
        .expect("an address")
        .to_string();
    let history = gamma
        .call("recall", json!({"history_record": address}))
        .await
        .json();
    let writes = history["objects"][0]["record_history"]["writes"]
        .as_array()
        .expect("a record's history lists its writes");
    assert_eq!(writes.len(), 2, "both writes stay readable: {history}");
    let trail = gamma
        .call(
            "recall",
            json!({"subject": "role:gamma", "history": "agent"}),
        )
        .await
        .json();
    let seen = trail.to_string();
    assert!(seen.contains("a1") && seen.contains("a2"), "{trail}");
}

/// Another bot's write can land while the image still holds the bot's own
/// record. Setting again must append after that write, preserving both values.
#[tokio::test]
async fn a_set_selected_before_another_bots_edit_appends_instead_of_rewriting_it() {
    let (story, store) = Story::begin_over_a_store_that_can_go_away("bot:otto").await;
    let (gamma, marge) = gamma_and_marge(&story).await;
    set_agent(&gamma, "role:gamma", "a1").await;
    let before = set_records(&gamma, "role:gamma").await;
    let address = before[0]["address"].as_str().expect("an address");

    ours_selects_before_theirs_lands(
        &story,
        &store,
        marge.fact("bot:marge", "a note that holds the queue"),
        marge.call(
            "update_fact",
            json!({"address": address, "sets": {"agent": "a2"}}),
        ),
        set_agent(&gamma, "role:gamma", "a3"),
    )
    .await;

    let records = set_records(&gamma, "role:gamma").await;
    assert_eq!(records.len(), 2, "the stale selection appends: {records:?}");
    let original = records
        .iter()
        .find(|r| r["address"] == address)
        .expect("the original");
    assert_eq!(original["sets"]["agent"], "a2", "{records:?}");
    let appended = records
        .iter()
        .find(|r| r["address"] != address)
        .expect("the new claim");
    assert_eq!(appended["sets"]["agent"], "a3", "{records:?}");
    let read = gamma.recall("role:gamma").await.json();
    assert_eq!(read["objects"][0]["fields"]["agent"], "a3", "{read}");
}

/// Another bot's `update_entity` appends a newer claim that backs the key. The
/// bot's own record, selected before it, still reads revision 1, so a guard on
/// that record alone would rewrite it. Setting again must append after the
/// newer claim and leave the old record as it was.
#[tokio::test]
async fn a_set_selected_before_another_bots_newer_claim_on_the_key_appends() {
    let (story, store) = Story::begin_over_a_store_that_can_go_away("bot:otto").await;
    let (gamma, marge) = gamma_and_marge(&story).await;
    set_agent(&gamma, "role:gamma", "a1").await;
    let before = set_records(&gamma, "role:gamma").await;
    let address = before[0]["address"].as_str().expect("an address");

    ours_selects_before_theirs_lands(
        &story,
        &store,
        marge.fact("bot:marge", "a note that holds the queue"),
        set_agent(&marge, "role:gamma", "a2"),
        set_agent(&gamma, "role:gamma", "a3"),
    )
    .await;

    let records = set_records(&gamma, "role:gamma").await;
    assert_eq!(records.len(), 3, "the newer claim stays: {records:?}");
    let original = records
        .iter()
        .find(|r| r["address"] == address)
        .expect("the original");
    assert_eq!(original["sets"]["agent"], "a1", "{records:?}");
    let value_of = |agent: &str| {
        records
            .iter()
            .filter(|r| r["address"] != address && r["sets"]["agent"] == agent)
            .count()
    };
    assert_eq!(
        value_of("a2"),
        1,
        "the other bot's claim stands: {records:?}"
    );
    assert_eq!(
        value_of("a3"),
        1,
        "the new set is a claim of its own: {records:?}"
    );
    let read = gamma.recall("role:gamma").await.json();
    assert_eq!(read["objects"][0]["fields"]["agent"], "a3", "{read}");
}

#[tokio::test]
async fn a_record_another_bot_edited_since_is_not_rewritten() {
    let story = Story::begin("bot:otto").await;
    let (gamma, marge) = gamma_and_marge(&story).await;

    set_agent(&gamma, "role:gamma", "a1").await;
    let records = set_records(&gamma, "role:gamma").await;
    let address = records[0]["address"].as_str().expect("an address");
    marge
        .call(
            "update_fact",
            json!({"address": address, "sets": {"agent": "a2"}}),
        )
        .await;

    set_agent(&gamma, "role:gamma", "a3").await;
    let after = set_records(&gamma, "role:gamma").await;
    assert_eq!(after.len(), 2, "marge's edit stays readable: {after:?}");
}

/// The stored due moment of a thing, when it holds one.
async fn due_on(s: &Session, handle: &str) -> Option<String> {
    let read = s
        .call("recall", json!({"subject": handle, "keys": ["due_on"]}))
        .await
        .json();
    read["objects"][0]["fields"]["due_on"]
        .as_str()
        .map(str::to_string)
}

/// **A rewrite that finishes a thing and the taking off of its stored due moment
/// commit as one write.** Gamma's own "Set status" record is rewritten to `done`,
/// which ends what the work owes. The commit fails once: nothing of it is stored,
/// and the call says to send it again. The resend, with the same `request_id`,
/// writes the status and takes the due moment off in one append.
#[tokio::test]
async fn a_failed_rewrite_that_ends_what_is_owed_is_written_whole_by_the_same_call_again() {
    let story = Story::begin("bot:otto").await;
    let (gamma, _) = gamma_and_marge(&story).await;
    gamma.add("work:handcart", "Handcart").await;
    gamma
        .call(
            "capture",
            json!({"subject": "work:handcart", "content": "the handcart is due",
                   "provenance": "testimony", "sets": {"runs_out": "2099-12-01"}}),
        )
        .await;
    assert_eq!(
        due_on(&gamma, "work:handcart").await.as_deref(),
        Some("2099-12-01")
    );
    gamma
        .call(
            "update_entity",
            json!({"handle": "work:handcart", "sets": {"status": "next"}}),
        )
        .await;
    let before = set_records(&gamma, "work:handcart").await;
    let own = before
        .iter()
        .find(|r| r["sets"].get("status").is_some())
        .unwrap_or_else(|| panic!("gamma's status record: {before:?}"));
    let own_address = own["address"].as_str().expect("an address").to_string();

    let ending = json!({"handle": "work:handcart", "sets": {"status": "done"},
                        "request_id": "s1"});
    story.fails_the_next_whole_commit();
    let stopped = gamma.refused("update_entity", ending.clone()).await.json();
    assert_eq!(stopped["fix_by"], "retry", "{stopped}");
    assert_eq!(
        due_on(&gamma, "work:handcart").await.as_deref(),
        Some("2099-12-01"),
        "the failed commit stored nothing"
    );
    assert_eq!(
        set_records(&gamma, "work:handcart").await[0]["sets"]["status"],
        "next",
        "the failed commit stored nothing"
    );

    let finished = gamma.call("update_entity", ending).await.json();
    assert_ne!(finished["status"], "blocked", "{finished}");
    assert_eq!(
        due_on(&gamma, "work:handcart").await,
        None,
        "the resend took the stored due moment off"
    );
    let after = set_records(&gamma, "work:handcart").await;
    assert_eq!(
        after.len(),
        1,
        "the status record was rewritten once: {after:?}"
    );
    assert_eq!(after[0]["address"], json!(own_address), "{after:?}");
    assert_eq!(after[0]["sets"]["status"], "done", "{after:?}");
}
