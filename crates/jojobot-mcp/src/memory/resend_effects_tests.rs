//! **A resend leaves the session the effects a clean call leaves.** A write that
//! ended what a thing owed is one append with its due clear. A store that refuses
//! the append writes none of it, and the same call sent again writes all of it and
//! points the bot at its work, as a clean call does.

use super::testing::*;
use super::update_fact::UpdateFactArgs;
use super::*;
use crate::harness::*;
use rmcp::handler::server::wrapper::Parameters;

/// A handler whose store takes the commits before the `commits_fail_from`th and
/// refuses every one from it on. A write that ends what was owed is one commit with its
/// due clear, so the first is the one a case refuses.
fn clear_refusing(world: &Served, commits_fail_from: usize) -> Jojobot {
    handler_on(&world.over(FailsFromCommit::wrapping(commits_fail_from)))
        .with_requests(world.requests())
}

/// A call sent the way the dispatch sends one that carries a `request_id`.
async fn sent_under_an_id<F, Fut>(
    jojobot: &Jojobot,
    verb: &'static str,
    id: &str,
    call: F,
) -> Result<rmcp::model::CallToolResult, rmcp::ErrorData>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = Result<crate::Answer, rmcp::ErrorData>>,
{
    let params = rmcp::model::CallToolRequestParams::new(verb).with_arguments(
        serde_json::json!({ "request_id": id })
            .as_object()
            .expect("an object")
            .clone(),
    );
    let (scope, _flight) = match jojobot
        .begin_request(
            &params,
            &jojobot.call_context(Some(TEST_SID), &params.name, false),
        )
        .await
    {
        crate::request::Begun::Fresh(scope, flight) => (scope, flight),
        crate::request::Begun::Repeat(receipt) => return Ok(receipt),
        _ => panic!("the id is new, only partly written, or spent"),
    };
    let answer = jojobot_domain::request::within(scope.clone(), call()).await?;
    let complete = jojobot
        .answer_call(answer, &jojobot.call_context(Some(TEST_SID), verb, false))
        .await;
    let _ = jojobot.end_request(&scope, &complete).await;
    let rmcp::model::CallToolResponse::Complete(result) = complete else {
        panic!("the call completes");
    };
    Ok(result)
}

/// What the bot holds under `working_on`, or none.
async fn working_on(jojobot: &Jojobot) -> Option<String> {
    fields_of(jojobot, "bot:otto").await["working_on"]
        .as_str()
        .map(str::to_string)
}

/// Owned work with a due moment, waiting its turn, and the address of its claim.
async fn owned_work_with_a_due_moment(jojobot: &Jojobot) -> String {
    make_bot(jojobot, "otto").await;
    crate::session::testing::seed_run(
        jojobot,
        "otto",
        crate::harness::TEST_RUN,
        "the fixture run",
        jiff::Timestamp::now(),
    )
    .await;
    ensure(jojobot, "work:phi").await;
    let made = capture_ok(
        jojobot,
        CaptureArgs {
            provenance: Some("testimony".into()),
            sets: Some(
                [
                    ("owner".to_string(), "bot:otto".to_string()),
                    ("status".to_string(), "next".to_string()),
                    ("decide_by".to_string(), "2026-12-01".to_string()),
                ]
                .into_iter()
                .collect(),
            ),
            ..capture_args("work:phi", "wire the shed")
        },
    )
    .await;
    assert_eq!(
        fields_of(jojobot, "work:phi").await["due_on"],
        "2026-12-01",
        "the moment the edit takes off has to be stored first"
    );
    assert_eq!(working_on(jojobot).await, None);
    address_of(&made)
}

/// **An edit that moves owned work to `now` and ends what it owed points the bot
/// at the work once the resend has finished it.**
#[tokio::test]
async fn an_edit_that_ended_what_was_owed_fills_working_on_when_the_resend_finishes_it() {
    let (healthy, world) = handler_staged();
    let healthy = healthy.with_requests(world.requests());
    let address = owned_work_with_a_due_moment(&healthy).await;

    let edit = || UpdateFactArgs {
        request_id: Some("start-and-end".into()),
        sid: Some(TEST_SID.into()),
        sets: Some(
            [
                ("status".to_string(), "now".to_string()),
                ("ended".to_string(), "2026-10-01".to_string()),
            ]
            .into_iter()
            .collect(),
        ),
        ..update_args(&address)
    };
    let refusing = clear_refusing(&world, 1);
    let cut = told(
        sent_under_an_id(&refusing, "update_fact", "start-and-end", || {
            refusing.update_fact(Parameters(edit()))
        })
        .await,
    );
    assert_eq!(cut["fix_by"], "retry", "{cut}");
    assert!(
        fields_of(&healthy, "work:phi")
            .await
            .get("due_on")
            .is_some(),
        "the refused commit stored nothing"
    );

    let resent = json_of(
        &sent_under_an_id(&healthy, "update_fact", "start-and-end", || {
            healthy.update_fact(Parameters(edit()))
        })
        .await
        .expect("the resend answers"),
    );
    assert!(resent["address"].is_string(), "{resent}");
    assert!(resent.get("parts_already_written").is_none(), "{resent}");
    assert!(
        fields_of(&healthy, "work:phi")
            .await
            .get("due_on")
            .is_none(),
        "the resend took the due moment off"
    );
    assert_eq!(working_on(&healthy).await.as_deref(), Some("work:phi"));
}

/// **A capture that moves owned work to `now` and ends what it owed points the
/// bot at the work once the resend has finished it.**
#[tokio::test]
async fn a_capture_that_ended_what_was_owed_fills_working_on_when_the_resend_finishes_it() {
    let (healthy, world) = handler_staged();
    let healthy = healthy.with_requests(world.requests());
    owned_work_with_a_due_moment(&healthy).await;

    let capture = || CaptureArgs {
        request_id: Some("start-and-end".into()),
        sid: Some(TEST_SID.into()),
        provenance: Some("testimony".into()),
        sets: Some(
            [
                ("status".to_string(), "now".to_string()),
                ("ended".to_string(), "2026-10-01".to_string()),
            ]
            .into_iter()
            .collect(),
        ),
        ..capture_args("work:phi", "started, and nothing is owed")
    };
    let refusing = clear_refusing(&world, 1);
    let cut = told(
        sent_under_an_id(&refusing, "capture", "start-and-end", || {
            refusing.capture(Parameters(capture()))
        })
        .await,
    );
    assert_eq!(cut["fix_by"], "retry", "{cut}");
    assert!(
        fields_of(&healthy, "work:phi")
            .await
            .get("due_on")
            .is_some(),
        "the refused commit stored nothing"
    );

    let resent = json_of(
        &sent_under_an_id(&healthy, "capture", "start-and-end", || {
            healthy.capture(Parameters(capture()))
        })
        .await
        .expect("the resend answers"),
    );
    assert!(resent["address"].is_string(), "{resent}");
    assert!(resent.get("parts_already_written").is_none(), "{resent}");
    assert!(
        fields_of(&healthy, "work:phi")
            .await
            .get("due_on")
            .is_none(),
        "the resend took the due moment off"
    );
    assert_eq!(working_on(&healthy).await.as_deref(), Some("work:phi"));
}
