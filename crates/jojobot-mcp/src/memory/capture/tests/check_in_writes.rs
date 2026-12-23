use super::*;
use jojobot_domain::request::RequestId;

/// The same request boundary the dispatch uses: its ledger remains open until
/// both records land, and a spent request answers with its stored receipt.
async fn capture_under_id(jojobot: &Jojobot, mut args: CaptureArgs) -> serde_json::Value {
    let sid = writing_as(jojobot);
    args.sid = Some(sid.clone());
    let params = rmcp::model::CallToolRequestParams::new("capture").with_arguments(
        serde_json::json!({
            "request_id": args.request_id,
            "subject": args.subject,
            "content": args.content,
            "check_in": args.check_in,
            "recorded_at": args.recorded_at,
        })
        .as_object()
        .expect("arguments")
        .clone(),
    );
    let (scope, _flight) = match jojobot
        .begin_request(
            &params,
            &jojobot.call_context(Some(&sid), &params.name, false),
        )
        .await
    {
        crate::request::Begun::Fresh(scope, flight) => (scope, flight),
        crate::request::Begun::Repeat(receipt) => return json_of(&receipt),
        _ => panic!("the request can run or repeat"),
    };
    let answer = jojobot_domain::request::within(scope.clone(), jojobot.capture(Parameters(args)))
        .await
        .expect("capture answers");
    let complete = jojobot
        .answer_call(answer, &jojobot.call_context(Some(&sid), "capture", false))
        .await;
    let _ = jojobot.end_request(&scope, &complete).await;
    let rmcp::model::CallToolResponse::Complete(result) = complete else {
        panic!("the call completes");
    };
    json_of(&result)
}

/// A check-in commits its claim and its schedule in one append, so a store that
/// refuses every commit after the first has nothing to refuse.
#[tokio::test]
async fn a_check_in_lands_its_claim_and_its_schedule_in_one_append() {
    let (healthy, served) = crate::harness::handler_staged();
    a_weekly_rhythm(&healthy, "descale", "2026-08-01", "check_in_date").await;
    let one_commit =
        crate::harness::handler_on(&served.over(crate::harness::FailsFromCommit::wrapping(2)));
    let body = json_of(
        &one_commit
            .capture(Parameters(CaptureArgs {
                sid: Some(writing_as(&one_commit)),
                check_in: Some("ran".into()),
                provenance: Some("observation".into()),
                fields: Some([("read_from".to_string(), "the kiln log".to_string())].into()),
                recorded_at: Some("2026-08-10".into()),
                ..capture_args("rhythm:descale", "the turn was completed")
            }))
            .await
            .expect("the write answers"),
    );
    assert!(body["address"].is_string(), "{body}");
    assert_eq!(body["provenance"], "observation", "{body}");
    assert!(body.get("schedule_not_written").is_none(), "{body}");
    let held = fields_of(&healthy, "rhythm:descale").await;
    assert_eq!(held["counts_from"], "2026-08-10", "{held}");
    let facts = served
        .reads
        .recall(&EntityId::person("rhythm:descale"))
        .await
        .unwrap();
    let source = facts
        .iter()
        .find(|fact| fact.content == "the turn was completed")
        .unwrap();
    assert_eq!(source.fields["read_from"], "the kiln log");
    assert_eq!(
        facts
            .iter()
            .filter(|fact| fact.derived_from == Some(source.address()))
            .count(),
        1,
        "the schedule record names the claim it came from"
    );
}

/// A check-in under an id is stored whole: the same call again answers from the
/// stored receipt and writes neither record twice.
#[tokio::test]
async fn a_check_in_sent_again_under_its_id_writes_neither_record_twice() {
    let (jojobot, world) = crate::harness::handler_staged();
    let jojobot = jojobot.with_requests(world.requests());
    ensure(&jojobot, "bot:otto").await;
    a_weekly_rhythm(&jojobot, "descale", "2026-08-01", "due_date").await;
    let args = CaptureArgs {
        request_id: Some("check-in-1".into()),
        check_in: Some("ran".into()),
        provenance: Some("testimony".into()),
        recorded_at: Some("2026-08-10".into()),
        ..capture_args("rhythm:descale", "the turn was completed")
    };
    let first = capture_under_id(&jojobot, args.clone()).await;
    assert!(first["address"].is_string(), "{first}");
    let repeated = capture_under_id(&jojobot, args).await;
    assert_eq!(repeated["address"], first["address"], "{repeated}");
    assert_eq!(repeated["repeat"], true, "{repeated}");
    let facts = world
        .reads
        .recall(&EntityId::person("rhythm:descale"))
        .unwrap();
    assert_eq!(
        facts
            .iter()
            .filter(|fact| fact.content == "the turn was completed")
            .count(),
        1
    );
    assert_eq!(
        facts
            .iter()
            .filter(|fact| fact.derived_from.is_some())
            .count(),
        1
    );
}

/// An id whose claim the former writer stored as a part was begun before the
/// claim and its schedule became one append. No later call finishes it: the
/// caller reads the thing back before it sends anything.
#[tokio::test]
async fn an_id_the_former_writer_left_in_parts_is_answered_unfinished() {
    let (jojobot, world) = crate::harness::handler_staged();
    let ledger = world.requests();
    let jojobot = jojobot.with_requests(ledger.clone());
    ensure(&jojobot, "bot:otto").await;
    a_weekly_rhythm(&jojobot, "descale", "2026-08-01", "due_date").await;
    let sid = writing_as(&jojobot);
    let args = CaptureArgs {
        request_id: Some("check-in-1".into()),
        check_in: Some("ran".into()),
        provenance: Some("testimony".into()),
        recorded_at: Some("2026-08-10".into()),
        ..capture_args("rhythm:descale", "the turn was completed")
    };
    let params = rmcp::model::CallToolRequestParams::new("capture").with_arguments(
        serde_json::json!({
            "request_id": args.request_id,
            "subject": args.subject,
            "content": args.content,
            "check_in": args.check_in,
            "recorded_at": args.recorded_at,
        })
        .as_object()
        .expect("arguments")
        .clone(),
    );
    let crate::request::Begun::Fresh(scope, _flight) = jojobot
        .begin_request(&params, &jojobot.call_context(Some(&sid), "capture", false))
        .await
    else {
        panic!("the request can run");
    };
    // The former writer's first part: the claim, with its plan kept as a note.
    let first = jojobot_domain::request::within(
        scope,
        jojobot_domain::request::armed_part(
            "claim",
            Some("check_in_schedule:{}".into()),
            jojobot.writes.capture(NewFact::about(
                EntityId::person("rhythm:descale"),
                "the turn was completed",
                "2026-08-10".parse().unwrap(),
            )),
        ),
    )
    .await;
    assert!(first.is_ok(), "{first:?}");
    let before = world
        .reads
        .recall(&EntityId::person("rhythm:descale"))
        .await
        .unwrap()
        .len();
    let answer = capture_under_id(&jojobot, args).await;
    assert_eq!(answer["wrote"], false, "{answer}");
    assert_eq!(answer["fix_by"], "person", "{answer}");
    assert!(
        answer["resolution"].to_string().contains("Read"),
        "{answer}"
    );
    assert_eq!(
        world
            .reads
            .recall(&EntityId::person("rhythm:descale"))
            .await
            .unwrap()
            .len(),
        before,
        "the answer writes nothing"
    );
}

#[tokio::test]
async fn an_observed_check_in_without_read_from_refuses_before_either_record() {
    let jojobot = handler();
    a_weekly_rhythm(&jojobot, "descale", "2026-08-01", "check_in_date").await;
    let body = json_of(
        &jojobot
            .capture(Parameters(CaptureArgs {
                check_in: Some("ran".into()),
                provenance: Some("observation".into()),
                sid: Some(writing_as(&jojobot)),
                ..capture_args("rhythm:descale", "the turn was completed")
            }))
            .await
            .expect("the refusal answers"),
    );
    assert_eq!(body["status"], "blocked", "{body}");
    assert_eq!(body["wrote"], false, "{body}");
    let read = json_of(
        &jojobot
            .recall(Parameters(recall_args("rhythm:descale")))
            .await
            .unwrap(),
    );
    assert_eq!(read["objects"][0]["facts"].as_array().unwrap().len(), 1);
    assert_eq!(read["objects"][0]["fields"]["counts_from"], "2026-08-01");
}

#[tokio::test]
async fn a_check_in_schedule_takes_no_extra_slot_but_the_next_caller_claim_is_refused() {
    let jojobot = handler();
    a_weekly_rhythm(&jojobot, "descale", "2026-08-01", "check_in_date").await;
    capture_ok(
        &jojobot,
        CaptureArgs {
            sets: Some([("record_capacity".to_string(), "3".to_string())].into()),
            ..capture_args("rhythm:descale", "three caller claims fit")
        },
    )
    .await;
    let check_in = capture_ok(
        &jojobot,
        CaptureArgs {
            check_in: Some("ran".into()),
            provenance: Some("testimony".into()),
            recorded_at: Some("2026-08-10".into()),
            ..capture_args("rhythm:descale", "the turn was completed")
        },
    )
    .await;
    assert!(check_in["schedule_not_written"].is_null(), "{check_in}");
    assert_eq!(
        fields_of(&jojobot, "rhythm:descale").await["counts_from"],
        "2026-08-10"
    );
    let refused = json_of(
        &jojobot
            .capture(Parameters(capture_args(
                "rhythm:descale",
                "one claim too many",
            )))
            .await
            .unwrap(),
    );
    assert_eq!(refused["status"], "blocked", "{refused}");
    assert_eq!(refused["wrote"], false, "{refused}");
}

async fn a_refused_check_in_leaves_neither_record(cause: Cause, word: &str) {
    let (healthy, world) = crate::harness::handler_staged();
    a_weekly_rhythm(&healthy, "descale", "2026-08-01", "check_in_date").await;
    let refusing = crate::harness::handler_on(
        &world.over(crate::harness::FailsFromCommit::wrapping_for(1, cause)),
    );
    let body = json_of(
        &refusing
            .capture(Parameters(CaptureArgs {
                sid: Some(writing_as(&refusing)),
                check_in: Some("ran".into()),
                ..capture_args("rhythm:descale", "the turn was completed")
            }))
            .await
            .expect("the refusal answers"),
    );
    assert_eq!(body["fix_by"], word, "{body}");
    assert!(body["address"].is_null(), "{body}");
    let facts = world
        .reads
        .recall(&EntityId::person("rhythm:descale"))
        .await
        .unwrap();
    assert_eq!(facts.len(), 1, "only the rhythm's own first claim is held");
    assert_eq!(
        fields_of(&healthy, "rhythm:descale").await["counts_from"],
        "2026-08-01"
    );
}

#[tokio::test]
async fn a_check_in_whose_append_hits_an_outage_wears_retry_and_writes_nothing() {
    a_refused_check_in_leaves_neither_record(Cause::Outage, "retry").await;
}

#[tokio::test]
async fn a_check_in_whose_append_is_refused_wears_change_and_writes_nothing() {
    a_refused_check_in_leaves_neither_record(Cause::Refusal("the schedule is refused"), "change")
        .await;
}
