//! **A move that stopped partway ends in the state a clean move leaves, whether
//! or not the resend names its `request_id`.** The section's own place is the
//! first write and the rest of the plan follows it: the chunks that carry it on,
//! the leads of the neighbours the move joined, and what the edit ended.

use super::*;
use crate::harness::*;
use crate::memory::testing::*;
use jojobot_adapters::testing::log_harness::LogHarness;
use std::sync::Arc;

/// A handler whose store takes the first edit and refuses every one after it.
fn stops_after_the_first_edit(world: &jojobot_adapters::testing::TestStore) -> Jojobot {
    let rail = world.folded.writer();
    let stopped = FailsFromCommit::wrapping(2)(rail.family_port());
    Jojobot::new(
        crate::MemoryPorts {
            reads: world.reads.clone(),
            writes: jojobot_domain::log::claims::Writes::over_log(
                stopped,
                jojobot_domain::clock::Clock::Real,
            )
            .serialised_by(rail.serial()),
            sessions: world.mail.door("sessions"),
            counting: Arc::new(jojobot_adapters::counting::Counting::new(
                world.mail.door("sessions"),
                jojobot_domain::clock::Clock::Real,
            )),
        },
        Arc::new(SpySearch::default()),
        Arc::new(
            jojobot_domain::log::mail::Mail::over_log(
                world.writer().family_port(),
                jojobot_domain::clock::Clock::Real,
            )
            .serialised_by(world.writer().serial()),
        ),
        Arc::new(jojobot_domain::teaching::testing::InMemoryTeachings::new()),
        seeded_registry(),
    )
}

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

/// **A forward move resent without an id writes the leads the first call
/// planned.** Sections written with no blank line between them: moving one past
/// the next joins two neighbours, and the plan mends the lead of the one that
/// follows. The store stops after the section's own place, so that mend is in
/// the part that did not land.
#[tokio::test]
async fn a_forward_move_resent_without_an_id_writes_the_leads_the_first_call_planned() {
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
    let expected = text_of(&clean_handler).await;
    assert_eq!(expected, MOVED, "the clean move reads as the literal does");

    let store = crate::session::testing::FaultsAppendsNaming::new();
    let healthy = crate::session::testing::handler_over_store(store.clone()).await;
    assert_eq!(
        stalled_then_resent(
            &healthy,
            &healthy,
            || { store.refuse_after("document:alpha", 1) },
            || store.lift()
        )
        .await,
        expected
    );
}

/// The sections of the move cases, written with no blank line between them.
const GLUED: &str = "# Alpha\nfirst\n# Beta\nsecond\n# Gamma\nthird\n# Delta\nfourth\n";

/// What a clean move of Beta behind Gamma leaves, read from a store that took
/// every write.
const MOVED: &str = "# Alpha\nfirst\n# Gamma\nthird\n\n# Beta\nsecond\n\n# Delta\nfourth\n";

/// **The same case over the real store.** The wrapper that stops the store forwards
/// to Dolt, so the stop is a store that took the section's place and refused
/// the rest, as a lost connection leaves it. The expected text is the one a clean
/// move leaves in the fake above.
#[tokio::test]
async fn over_dolt_a_forward_move_resent_without_an_id_writes_the_leads_the_first_call_planned() {
    struct Scratch(std::path::PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let scratch = Scratch(jojobot_adapters::testing::scratch_path(
        "jojobot-mcp-resend-move-over-dolt",
    ));
    std::fs::create_dir_all(&scratch.0).expect("a scratch directory");
    let store =
        jojobot_adapters::dolt::Dolt::start(&scratch.0, jojobot_adapters::testing::free_port())
            .await
            .expect("the real store comes up");
    jojobot_adapters::dolt::migrate::run(store.pool())
        .await
        .expect("the schema");
    // An edit is decided over the State a writer holds, so the store writes through one.
    let world = jojobot_adapters::testing::TestStore::open(store.pool()).await;
    let healthy = Jojobot::new(
        crate::MemoryPorts {
            reads: world.reads.clone(),
            writes: world.writes.clone(),
            sessions: world.mail.door("sessions"),
            counting: Arc::new(jojobot_adapters::counting::Counting::new(
                world.mail.door("sessions"),
                jojobot_domain::clock::Clock::Real,
            )),
        },
        Arc::new(SpySearch::default()),
        Arc::new(
            jojobot_domain::log::mail::Mail::over_log(
                world.writer().family_port(),
                jojobot_domain::clock::Clock::Real,
            )
            .serialised_by(world.writer().serial()),
        ),
        Arc::new(jojobot_domain::teaching::testing::InMemoryTeachings::new()),
        seeded_registry(),
    );
    let stopped = stops_after_the_first_edit(&world);
    assert_eq!(
        stalled_then_resent(&healthy, &stopped, || {}, || {}).await,
        MOVED
    );
}

/// Puts [`GLUED`], moves Beta behind Gamma through a store that stops after the
/// first edit, sends the same move again through `healthy`, and reads the
/// document.
async fn stalled_then_resent(
    healthy: &Jojobot,
    stopping: &Jojobot,
    stop: impl FnOnce(),
    resume: impl FnOnce(),
) -> String {
    put_text(healthy, GLUED).await;
    let beta = address_of(healthy, "# Beta").await;
    let gamma = address_of(healthy, "# Gamma").await;
    stop();
    let stopped = stopping
        .update_fact(Parameters(UpdateFactArgs {
            after: Some(gamma.clone()),
            ..update_args(&beta)
        }))
        .await;
    assert!(stopped.is_err(), "the store stopped after the heading");
    resume();

    healthy
        .update_fact(Parameters(UpdateFactArgs {
            after: Some(gamma),
            ..update_args(&beta)
        }))
        .await
        .expect("the resend answers");
    text_of(healthy).await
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
/// off when the resend finishes it.** The edit sets `ended` beside the document's
/// `runs_out`, held by another section; the store stops after the section's own
/// place, so the clear that follows the move did not run.
#[tokio::test]
async fn a_move_that_ended_what_was_owed_and_stopped_takes_the_due_moment_off_on_the_resend() {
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
    // The store takes the section's own place and stops before the rest.
    store.refuse_after("document:alpha", 1);
    let stopped = healthy.clone();
    let cut = json_of(
        &sent_under_an_id(&stopped, ending())
            .await
            .expect("the first call answers"),
    );
    assert_eq!(cut["fix_by"], "retry", "{cut}");
    store.lift();
    assert_eq!(
        fields_of(&healthy, "document:alpha").await["due_on"],
        "2026-12-01",
        "the stopped call took it off"
    );

    let resent = json_of(
        &sent_under_an_id(&healthy, ending())
            .await
            .expect("the resend answers"),
    );
    assert_eq!(resent["repeat"], true, "{resent}");
    let after = fields_of(&healthy, "document:alpha").await;
    assert_eq!(after["ended"], "2026-10-01", "the edit landed: {after}");
    assert!(
        after.get("due_on").is_none(),
        "the resend finished the move and left the due moment: {after}"
    );
}
