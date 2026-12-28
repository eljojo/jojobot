//! **This file is a contract, not a story.** What the `contract_refusals_*`
//! tables do not hold about a refusal: which one answers a call with two faults,
//! a boot that succeeds beside a refused box, and a refusal that wrote under a
//! request id.

use serde_json::json;

use super::dsl::{Session, Story};

const AS_A_PERSONS_BOX: &str = "person-milhouse";

async fn an_operator(story: &Story, one: &Session) {
    one.call(
        "add_entity",
        json!({"kind": "person", "handle": "milhouse", "name": "Milhouse",
               "source": "user-named", "root": true}),
    )
    .await;
    one.call(
        "capture",
        json!({"subject": "topic:instance", "content": "who the operator is",
               "sets": {"operator": "person:milhouse"}}),
    )
    .await;
    story.permit_operator_posts("bot:otto").await;
}

/// **A call with two faults is answered for one of them**, and these are the
/// ones that answer.
#[tokio::test]
async fn a_call_with_two_faults_is_answered_for_the_one_that_comes_first() {
    let (_story, one) = Story::begin_with_session("bot:otto").await;
    let mut failed = Vec::new();
    for (why, tool, args, code) in [
        (
            "no sid, and a subject nothing wears",
            "capture",
            json!({"subject": "thing:gamma", "content": "one", "sid": null}),
            "SessionUnbound",
        ),
        (
            "an unknown argument, and no sid",
            "capture",
            json!({"subject": "thing:gamma", "content": "one", "zeta": 1, "sid": null}),
            "UnknownArgument",
        ),
        (
            "an unknown argument, and a required one left out",
            "capture",
            json!({"content": "one", "zeta": 1}),
            "UnknownArgument",
        ),
        (
            "an observation with no source, on a subject nothing wears",
            "capture",
            json!({"subject": "thing:gamma", "content": "one", "provenance": "observation"}),
            "UnsourcedObservation",
        ),
    ] {
        let answer = one.attempt(tool, args).await;
        if answer["refusal_code"] != code {
            failed.push(format!("{why}: {answer}"));
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// **A box whose name is taken does not fail the boot.** The bot gets its
/// session, and the session writes. The refusal is in the block of the box.
#[tokio::test]
async fn a_boot_beside_a_taken_box_name_hands_out_a_session_that_writes() {
    let (story, one) = Story::begin_with_session("bot:otto").await;
    an_operator(&story, &one).await;
    one.add("bot:marge", "Marge").await;
    // A former build moved the thing in one save and its box in another. The
    // writer's rename moves the thing alone, which is that half-done state.
    story
        .writes()
        .rename_entity(
            &jojobot_domain::memory::EntityId("bot:marge".into()),
            &jojobot_domain::memory::EntityId(format!("bot:{AS_A_PERSONS_BOX}")),
            None,
            jiff::civil::date(2026, 6, 6),
            jojobot_domain::memory::Override::none(),
            None,
        )
        .await
        .expect("the rename is admitted")
        .written()
        .expect("the rename lands");
    one.call(
        "post_message",
        json!({"to": "person:milhouse", "body": "the kiln is cold"}),
    )
    .await;

    let booted = one
        .attempt(
            "start_here",
            json!({"bot": AS_A_PERSONS_BOX, "brief": true, "sid": null}),
        )
        .await;
    assert_eq!(
        booted["identity"]["owned_mailbox"]["refusal_code"], "NameTaken",
        "{booted}"
    );
    assert!(booted.get("status").is_none(), "{booted}");
    let sid = booted["session"]["sid"]
        .as_str()
        .unwrap_or_else(|| panic!("the boot hands out a session: {booted}"));
    let beat = one
        .attempt("journal", json!({"entry": "the kiln is hot", "sid": sid}))
        .await;
    assert!(beat["entry"]["id"].is_string(), "{beat}");
}

/// **A refusal that wrote does not spend its request id.** A refused blank entry
/// starts the record of the run. The same id sent again, after a restart too, is
/// judged again and refused again, and an entry sent under it then lands.
#[tokio::test]
async fn a_refused_entry_sent_again_after_a_restart_is_judged_again() {
    let (story, one) = Story::begin_with_session("bot:otto").await;
    let blank = json!({"entry": "  ", "request_id": "beat-1"});

    let first = one.attempt("journal", blank.clone()).await;
    assert_eq!(first["refusal_code"], "InvalidEntry", "{first}");
    let again = one.attempt("journal", blank.clone()).await;
    assert_eq!(again["refusal_code"], "InvalidEntry", "{again}");
    assert!(again.get("repeat").is_none(), "{again}");

    let later = story.restarted().await;
    let other = later.as_bot("bot:otto").await;
    let after = other.attempt("journal", blank).await;
    assert_eq!(after["refusal_code"], "InvalidEntry", "{after}");
    assert!(after.get("repeat").is_none(), "{after}");

    let landed = other
        .attempt(
            "journal",
            json!({"entry": "the kiln is cold", "request_id": "beat-1"}),
        )
        .await;
    assert!(landed["entry"]["id"].is_string(), "{landed}");
    assert!(landed.get("repeat").is_none(), "{landed}");
}
