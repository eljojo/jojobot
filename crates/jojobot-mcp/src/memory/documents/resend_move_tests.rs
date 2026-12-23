//! **A move is one append: the section's place, the chunks that carry it on and
//! the leads of the neighbours it joined land together or not at all.** A refused
//! append leaves the document as it was, and the same call again makes the whole
//! move.

use super::*;
use crate::harness::*;
use crate::memory::testing::*;
use jojobot_adapters::testing::log_harness::LogHarness;

async fn put_text(jojobot: &Jojobot, text: &str) {
    ensure(jojobot, "document:alpha").await;
    let put = json_of(
        &jojobot
            .put_document(Parameters(PutDocumentArgs {
                request_id: None,
                document: "document:alpha".into(),
                markdown: Some(text.into()),
                restore_to: None,
                confirmed_by_user: None,
                after: None,
                provenance: None,
                source: None,
                source_ref: None,
                recorded_at: None,
                sid: Some(TEST_SID.into()),
            }))
            .await
            .expect("put_document answers"),
    );
    assert_ne!(put["status"], "blocked", "{put}");
}

/// An edit that must answer without a refusal.
async fn update_ok(jojobot: &Jojobot, args: UpdateFactArgs) {
    let body = json_of(
        &jojobot
            .update_fact(Parameters(args))
            .await
            .expect("update_fact answers"),
    );
    assert_ne!(body["status"], "blocked", "{body}");
}

/// The address of the record of the document whose words are `first_line`.
async fn address_of(jojobot: &Jojobot, first_line: &str) -> String {
    let mut offset = 0;
    loop {
        let body = json_of(
            &jojobot
                .recall(Parameters(RecallArgs {
                    offset: Some(offset),
                    ..recall_args("document:alpha")
                }))
                .await
                .expect("recall answers"),
        );
        if let Some(fact) = body["objects"][0]["facts"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|fact| fact["content"] == first_line)
        {
            return fact["address"].as_str().expect("an address").to_string();
        }
        match body["not_shown"]["offset"].as_u64() {
            Some(next) => offset = next as u32,
            None => panic!("no section headed {first_line}"),
        }
    }
}

/// The whole document, read in as many parts as it takes.
async fn text_of(jojobot: &Jojobot) -> String {
    let mut text = String::new();
    let mut offset = None;
    loop {
        let part = json_of(
            &jojobot
                .read_document(Parameters(ReadDocumentArgs {
                    document: "document:alpha".into(),
                    offset,
                    as_of: None,
                    sid: Some(TEST_SID.into()),
                }))
                .await
                .expect("read_document answers"),
        );
        text.push_str(part["markdown"].as_str().expect("a part carries markdown"));
        match part["next_offset"].as_u64() {
            Some(next) => offset = Some(next as usize),
            None => return text,
        }
    }
}

/// The sections of the move cases, written with no blank line between them.
const GLUED: &str = "# Alpha\nfirst\n# Beta\nsecond\n# Gamma\nthird\n# Delta\nfourth\n";

/// What a clean move of Beta behind Gamma leaves, read from a store that took
/// every write.
const MOVED: &str = "# Alpha\nfirst\n# Gamma\nthird\n\n# Beta\nsecond\n\n# Delta\nfourth\n";

/// **A refused append moves nothing, and the resend writes the leads the plan
/// holds.** Sections written with no blank line between them: moving one past the
/// next joins two neighbours, and the plan mends the lead of the one that follows.
#[tokio::test]
async fn a_refused_move_changes_nothing_and_the_resend_makes_the_whole_move() {
    let clean_handler = handler();
    put_text(&clean_handler, GLUED).await;
    let beta = address_of(&clean_handler, "# Beta").await;
    let gamma = address_of(&clean_handler, "# Gamma").await;
    clean_handler
        .update_fact(Parameters(UpdateFactArgs {
            after: Some(gamma),
            ..update_args(&beta)
        }))
        .await
        .expect("a clean move answers");
    assert_eq!(
        text_of(&clean_handler).await,
        MOVED,
        "the clean move reads as the literal does"
    );

    let store = crate::session::testing::FaultsAppendsNaming::new();
    let healthy = crate::session::testing::handler_over_store(store.clone()).await;
    put_text(&healthy, GLUED).await;
    let beta = address_of(&healthy, "# Beta").await;
    let gamma = address_of(&healthy, "# Gamma").await;
    store.refuse_after("document:alpha", 0);
    let refused = healthy
        .update_fact(Parameters(UpdateFactArgs {
            after: Some(gamma.clone()),
            ..update_args(&beta)
        }))
        .await;
    assert!(refused.is_err(), "the store refused the append");
    store.lift();
    assert_eq!(text_of(&healthy).await, GLUED, "no part of the move landed");
    healthy
        .update_fact(Parameters(UpdateFactArgs {
            after: Some(gamma),
            ..update_args(&beta)
        }))
        .await
        .expect("the resend answers");
    assert_eq!(text_of(&healthy).await, MOVED);
}

/// An edit sent the way the dispatch sends a call that carries a `request_id`:
/// the id is looked up, the verb runs inside the scope that lookup made, and the
/// answer is handed back to the ledger.
async fn sent_under_an_id(
    jojobot: &Jojobot,
    args: UpdateFactArgs,
) -> Result<rmcp::model::CallToolResult, McpError> {
    let id = args.request_id.clone().expect("the call carries an id");
    let params = rmcp::model::CallToolRequestParams::new("update_fact").with_arguments(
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
    let answer =
        jojobot_domain::request::within(scope.clone(), jojobot.update_fact(Parameters(args)))
            .await?;
    let complete = jojobot
        .answer_call(
            answer,
            &jojobot.call_context(Some(TEST_SID), "update_fact", false),
        )
        .await;
    let _ = jojobot.end_request(&scope, &complete).await;
    let rmcp::model::CallToolResponse::Complete(result) = complete else {
        panic!("the call completes");
    };
    Ok(result)
}

/// **A move that also ended what the document owed takes the stored due moment
/// off in the same append.** The edit sets `ended` beside the document's
/// `runs_out`, held by another section; the store refuses the append, so neither
/// the move nor the clear landed, and the resend lands both.
#[tokio::test]
async fn a_move_that_ended_what_was_owed_takes_the_due_moment_off_in_the_same_append() {
    let text = "# Alpha\nfirst\n# Beta\nsecond\n# Gamma\nthird\n# Delta\nfourth\n";
    let store = crate::session::testing::FaultsAppendsNaming::new();
    let world = Served::of(LogHarness::bare_over_store(store.clone()).await);
    let healthy = handler_on(&world).with_requests(world.requests());
    // A request is a bot's: the ledger refuses a spend by a bot the world does not hold.
    make_bot(&healthy, "otto").await;
    put_text(&healthy, text).await;
    let beta = address_of(&healthy, "# Beta").await;
    let gamma = address_of(&healthy, "# Gamma").await;
    let alpha = address_of(&healthy, "# Alpha").await;
    update_ok(
        &healthy,
        UpdateFactArgs {
            sets: Some(
                [("runs_out".to_string(), "2026-12-01".to_string())]
                    .into_iter()
                    .collect(),
            ),
            ..update_args(&alpha)
        },
    )
    .await;
    assert_eq!(
        fields_of(&healthy, "document:alpha").await["due_on"],
        "2026-12-01",
        "the moment this case takes off has to be stored first"
    );

    let ending = || UpdateFactArgs {
        request_id: Some("end-and-move".into()),
        after: Some(gamma.clone()),
        sets: Some(
            [("ended".to_string(), "2026-10-01".to_string())]
                .into_iter()
                .collect(),
        ),
        sid: Some(TEST_SID.into()),
        ..update_args(&beta)
    };
    store.refuse_after("document:alpha", 0);
    let cut = sent_under_an_id(&healthy, ending())
        .await
        .expect_err("the first call is refused");
    assert_eq!(
        cut.data.expect("the refusal carries data")["fix_by"],
        "retry"
    );
    store.lift();
    let held = fields_of(&healthy, "document:alpha").await;
    assert_eq!(held["due_on"], "2026-12-01", "nothing landed: {held}");
    assert_eq!(text_of(&healthy).await, text, "the sections did not move");

    let resent = json_of(
        &sent_under_an_id(&healthy, ending())
            .await
            .expect("the resend answers"),
    );
    assert_ne!(resent["status"], "blocked", "{resent}");
    let after = fields_of(&healthy, "document:alpha").await;
    assert_eq!(after["ended"], "2026-10-01", "the edit landed: {after}");
    assert!(after.get("due_on").is_none(), "{after}");
    assert_eq!(text_of(&healthy).await, MOVED);
}
