//! "I set the work done while the work it needs was still open, and the write
//! told me which."
//!
//! Done is always strict. Setting work done, whether by capture or by an edit,
//! is refused while anything it needs is unfinished. The refusal names each
//! unmet need and hands back a token. The same call with the token and a
//! written reason lands, and the claim keeps the reason (rule 769).

use serde_json::json;

use super::dsl::Story;

/// The token a refusal names, read out of its advice as a caller has to.
fn token_in(refusal: &serde_json::Value) -> String {
    refusal["how_to_proceed"]
        .as_str()
        .and_then(|advice| advice.split("override_token: \"").nth(1))
        .and_then(|rest| rest.split('"').next())
        .expect("the advice names the token")
        .to_string()
}

async fn status_of(s: &super::dsl::Session, handle: &str) -> serde_json::Value {
    // A repeat read of a thing the session already read answers "unchanged since served"
    // unless it asks for the whole again.
    s.call(
        "recall",
        json!({"subject": handle, "facts": true, "reship": true}),
    )
    .await
    .json()["objects"][0]["fields"]["status"]
        .clone()
}

#[tokio::test]
async fn done_is_refused_over_an_open_need_and_lands_with_the_token_and_a_reason() {
    let (_story, s) = Story::begin_with_session("bot:gamma").await;
    s.add("work:sigma", "Sigma").await;
    s.add("work:phi", "Phi").await;
    s.call(
        "capture",
        json!({"subject": "work:sigma", "content": "sigma is under way",
               "provenance": "testimony", "sets": {"status": "now"}}),
    )
    .await;
    s.call(
        "capture",
        json!({"subject": "work:phi", "content": "phi waits on sigma",
               "provenance": "testimony",
               "sets": {"status": "now", "depends_on": "work:sigma"}}),
    )
    .await;

    // ── done by capture is refused, names the open need and mints a token ───
    let finish = |extra: serde_json::Value| {
        let mut args = json!({"subject": "work:phi", "content": "phi is done",
                              "provenance": "testimony", "sets": {"status": "done"}});
        args.as_object_mut()
            .expect("an object")
            .extend(extra.as_object().expect("an object").clone());
        args
    };
    let refused = s.refused("capture", finish(json!({}))).await;
    refused.says("work:sigma").says("override_token");
    let token = token_in(&refused.json());
    assert_eq!(
        status_of(&s, "work:phi").await,
        "now",
        "a refused write changed nothing"
    );

    // ── a token alone is not enough: the reason is owed ─────────────────────
    let owed = s
        .refused("capture", finish(json!({"override_token": token})))
        .await;
    assert_eq!(status_of(&s, "work:phi").await, "now", "{}", owed.json());

    // ── the token and a reason land it, and the reason reads back ───────────
    s.call(
        "capture",
        finish(json!({"override_token": token,
                      "override_reason": "sigma is covered by the vendor"})),
    )
    .await;
    assert_eq!(status_of(&s, "work:phi").await, "done");
    let held = s
        .call(
            "recall",
            json!({"subject": "work:phi", "facts": true, "reship": true}),
        )
        .await
        .json();
    assert!(
        held.to_string().contains("sigma is covered by the vendor"),
        "the claim keeps the reason: {held}"
    );

    // ── a need that is met lets done through with no token ──────────────────
    s.add("work:tau", "Tau").await;
    s.call(
        "capture",
        json!({"subject": "work:tau", "content": "tau waits on phi",
               "provenance": "testimony",
               "sets": {"status": "now", "depends_on": "work:phi"}}),
    )
    .await;
    s.call(
        "capture",
        json!({"subject": "work:tau", "content": "tau is done",
               "provenance": "testimony", "sets": {"status": "done"}}),
    )
    .await;
    assert_eq!(status_of(&s, "work:tau").await, "done");
}

#[tokio::test]
async fn an_edit_that_finishes_work_over_an_open_need_is_held_the_same_way() {
    let (_story, s) = Story::begin_with_session("bot:gamma").await;
    s.add("work:sigma", "Sigma").await;
    s.add("work:phi", "Phi").await;
    s.call(
        "capture",
        json!({"subject": "work:sigma", "content": "sigma is under way",
               "provenance": "testimony", "sets": {"status": "now"}}),
    )
    .await;
    let written = s
        .call(
            "capture",
            json!({"subject": "work:phi", "content": "phi waits on sigma",
                   "provenance": "inference",
                   "sets": {"status": "now", "depends_on": "work:sigma"}}),
        )
        .await
        .json();
    let address = written["address"].as_str().expect("an address").to_string();

    let refused = s
        .refused(
            "update_fact",
            json!({"address": address, "sets": {"status": "done"}}),
        )
        .await;
    refused.says("work:sigma");
    let token = token_in(&refused.json());
    s.call(
        "update_fact",
        json!({"address": address, "sets": {"status": "done"},
               "override_token": token, "override_reason": "sigma was dropped"}),
    )
    .await;
    assert_eq!(status_of(&s, "work:phi").await, "done");
}
