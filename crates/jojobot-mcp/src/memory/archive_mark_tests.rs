//! **An archive by defrag and the review mark it earns land in one append, or
//! neither lands.** The mark is a companion of the archive: with the store
//! refusing the append, the archive is not written either, and a resend under
//! the same `request_id` writes both once.

use super::testing::*;
use super::update_fact::UpdateFactArgs;
use super::*;
use crate::harness::*;
use rmcp::handler::server::wrapper::Parameters;

/// A handler over `world`, keeping the ids it is sent in `ledger`.
fn healthy(world: Served) -> Jojobot {
    let ledger = world.requests();
    handler_on(&world).with_requests(ledger)
}

/// **A handler whose store refuses every commit**: the archive and its mark are one
/// append, so neither lands.
fn append_refusing(world: Served) -> Jojobot {
    let ledger = world.requests();
    handler_on(&world.over(FailsFromCommit::wrapping(1))).with_requests(ledger)
}

/// A thread holding one claim, and that claim's address, in a store whose writes
/// are kept in `ledger`.
async fn a_thread_with_a_claim(world: &Served) -> String {
    let writer = healthy(world.clone());
    make_bot(&writer, "defrag").await;
    ensure(&writer, "thread:alpha").await;
    let landed = capture_ok(
        &writer,
        capture_args("thread:alpha", "the bus leaves at eight"),
    )
    .await;
    address_of(&landed)
}

/// Defrag's archive of `address`, sent as the dispatch sends a call that carries
/// a `request_id`: the id is looked up, the verb runs inside the scope that lookup
/// made, and the answer is handed back to the ledger.
async fn defrag_archives(
    jojobot: &Jojobot,
    address: &str,
    request_id: Option<&str>,
) -> Result<rmcp::model::CallToolResult, rmcp::ErrorData> {
    defrag_archives_after(jojobot, address, request_id, None).await
}

/// [`defrag_archives`] that also moves the claim behind `after`.
async fn defrag_archives_after(
    jojobot: &Jojobot,
    address: &str,
    request_id: Option<&str>,
    after: Option<&str>,
) -> Result<rmcp::model::CallToolResult, rmcp::ErrorData> {
    let sid = as_bot(jojobot, "defrag");
    let args = UpdateFactArgs {
        status: Some("archived".into()),
        details: Some("folded into the timetable".into()),
        sid: Some(sid.clone()),
        request_id: request_id.map(str::to_string),
        after: after.map(str::to_string),
        ..update_args(address)
    };
    let Some(id) = request_id else {
        let answer = jojobot.update_fact(Parameters(args)).await?;
        let rmcp::model::CallToolResponse::Complete(result) = jojobot
            .answer_call(
                answer,
                &jojobot.call_context(Some(&sid), "update_fact", false),
            )
            .await
        else {
            panic!("the call completes");
        };
        return Ok(result);
    };
    let params = rmcp::model::CallToolRequestParams::new("update_fact").with_arguments(
        serde_json::json!({ "request_id": id })
            .as_object()
            .expect("an object")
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
        // A spent id answers with the receipt it stored.
        crate::request::Begun::Repeat(receipt) => return Ok(receipt),
        _ => panic!("the id is new, only partly written, or spent"),
    };
    let answer =
        jojobot_domain::request::within(scope.clone(), jojobot.update_fact(Parameters(args)))
            .await?;
    let complete = jojobot
        .answer_call(
            answer,
            &jojobot.call_context(Some(&sid), "update_fact", false),
        )
        .await;
    let _ = jojobot.end_request(&scope, &complete).await;
    let rmcp::model::CallToolResponse::Complete(result) = complete else {
        panic!("the call completes");
    };
    Ok(result)
}

/// The things defrag has not reviewed, by handle.
async fn the_queue(jojobot: &Jojobot) -> Vec<String> {
    the_queue_of(jojobot, "thread:alpha").await
}

/// [`the_queue`] asked through `subject`.
async fn the_queue_of(jojobot: &Jojobot, subject: &str) -> Vec<String> {
    let read = json_of(
        &jojobot
            .recall(Parameters(RecallArgs {
                unreviewed: Some(true),
                ..recall_args(subject)
            }))
            .await
            .expect("recall ok"),
    );
    read["objects"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|object| object["id"].as_str().map(str::to_string))
        .collect()
}

/// **An archive by defrag marks the thing reviewed, and the receipt says so.** The
/// thing leaves the queue. Paired with a refused mark in the next case.
#[tokio::test]
async fn an_archive_by_defrag_marks_the_thing_and_the_receipt_says_so() {
    let memory = Served::plain();
    let address = a_thread_with_a_claim(&memory).await;
    let jojobot = healthy(memory.clone());
    assert!(
        the_queue(&jojobot)
            .await
            .contains(&"thread:alpha".to_string()),
        "the thing waits before the archive"
    );

    let answered = json_of(
        &defrag_archives(&jojobot, &address, None)
            .await
            .expect("the archive answers"),
    );
    assert_eq!(answered["reviewed"], true, "{answered}");
    assert!(answered.get("review_mark_not_made").is_none(), "{answered}");
    assert!(
        !the_queue(&jojobot)
            .await
            .contains(&"thread:alpha".to_string()),
        "the archive was a review"
    );
}

/// **With the append refused, neither the archive nor its mark lands.** The thing
/// stays in the queue and the claim stays active.
#[tokio::test]
async fn a_refused_append_writes_neither_the_archive_nor_the_mark() {
    let memory = Served::plain();
    let address = a_thread_with_a_claim(&memory).await;
    let refusing = append_refusing(memory.clone());

    let answered = told(defrag_archives(&refusing, &address, None).await);
    assert_eq!(answered["fix_by"], "retry", "{answered}");
    assert!(answered.get("reviewed").is_none(), "{answered}");

    let reading = healthy(memory.clone());
    assert!(
        the_queue(&reading)
            .await
            .contains(&"thread:alpha".to_string()),
        "the thing still waits"
    );
    let held = json_of(
        &reading
            .recall(Parameters(RecallArgs {
                facts: Some(true),
                ..recall_args("thread:alpha")
            }))
            .await
            .expect("recall ok"),
    );
    assert!(
        !held.to_string().contains("\"status\":\"archived\""),
        "the archive did not land: {held}"
    );
}

/// **A call under a `request_id` whose append was refused writes nothing, and the
/// same call sent again writes the archive and the mark once.** The first answer
/// says to retry; the resend, with the store back, archives the claim and marks
/// the thing.
#[tokio::test]
async fn a_resend_under_the_same_id_makes_the_mark_once() {
    let memory = Served::plain();
    let address = a_thread_with_a_claim(&memory).await;
    let refusing = append_refusing(memory.clone());

    let first = told(defrag_archives(&refusing, &address, Some("archive-1")).await);
    assert_eq!(first["fix_by"], "retry", "{first}");

    let back = healthy(memory.clone());
    let resent = json_of(
        &defrag_archives(&back, &address, Some("archive-1"))
            .await
            .expect("the resend answers"),
    );
    assert_eq!(resent["reviewed"], true, "{resent}");
    assert!(!the_queue(&back).await.contains(&"thread:alpha".to_string()));

    // The mark exists once, and the claim was archived once.
    let facts = json_of(
        &back
            .recall(Parameters(RecallArgs {
                facts: Some(true),
                review_marks: Some(true),
                ..recall_args("thread:alpha")
            }))
            .await
            .expect("recall ok"),
    );
    let text = facts.to_string();
    assert_eq!(text.matches("review_mark").count(), 1, "{text}");
}

/// **An archive by defrag under a `request_id`, on a thing defrag already marked,
/// answers and leaves one mark.** The mark is a rewrite of the standing mark, which
/// is an edit of its own inside the archive's call; that edit is not the finish of
/// the archive. The call is bounded, so a mark that re-enters itself reads as a
/// failure rather than a hang.
#[tokio::test]
async fn an_archive_under_an_id_on_a_thing_already_marked_answers_and_marks_once() {
    let memory = Served::plain();
    let address = a_thread_with_a_claim(&memory).await;
    let jojobot = healthy(memory.clone());
    let marked = json_of(
        &jojobot
            .update_entity(Parameters(super::update_entity::UpdateEntityArgs {
                receipt_input: None,
                handle: "thread:alpha".into(),
                reviewed: Some(true),
                sid: Some(as_bot(&jojobot, "defrag")),
                request_id: None,
                name: None,
                aliases: None,
                source: None,
                crm: None,
                sets: None,
                override_token: None,
                override_reason: None,
            }))
            .await
            .expect("the first mark answers"),
    );
    assert_ne!(marked["status"], "blocked", "{marked}");
    let marks = |memory: Served| async move {
        memory
            .reads
            .recall(&EntityId("thread:alpha".into()))
            .expect("recall ok")
            .into_iter()
            .filter(|fact| {
                fact.status == FactStatus::Active
                    && jojobot_domain::memory::review::is_review_mark(&fact.fields)
            })
            .count()
    };
    assert_eq!(
        marks(memory.clone()).await,
        1,
        "the thing holds a standing mark"
    );

    let answered = tokio::time::timeout(
        std::time::Duration::from_secs(20),
        defrag_archives(&jojobot, &address, Some("archive-marked")),
    )
    .await
    .expect("the archive answers in time")
    .expect("the archive answers");
    let answered = json_of(&answered);
    assert_eq!(answered["reviewed"], true, "{answered}");
    assert_eq!(marks(memory).await, 1, "the mark is made once");
    assert!(
        !the_queue(&jojobot)
            .await
            .contains(&"thread:alpha".to_string())
    );
}

/// **Defrag can archive a thing's own review mark record.** The archive lands,
/// and the thing is left with one standing mark, which is a new one.
#[tokio::test]
async fn an_archive_of_the_review_mark_itself_lands_and_marks_once() {
    let memory = Served::plain();
    let address = a_thread_with_a_claim(&memory).await;
    let jojobot = healthy(memory.clone());
    defrag_archives(&jojobot, &address, None)
        .await
        .expect("the first archive marks the thing");
    let standing_marks = || {
        memory
            .reads
            .recall(&EntityId("thread:alpha".into()))
            .expect("recall ok")
            .into_iter()
            .filter(|fact| {
                fact.status == FactStatus::Active
                    && jojobot_domain::memory::review::is_review_mark(&fact.fields)
            })
            .map(|fact| fact.address().to_string())
            .collect::<Vec<_>>()
    };
    let before = standing_marks();
    assert_eq!(before.len(), 1, "the thing holds a standing mark");

    let answered = json_of(
        &defrag_archives(&jojobot, &before[0], None)
            .await
            .expect("the archive of the mark answers"),
    );
    assert_eq!(answered["reviewed"], true, "{answered}");
    let after = standing_marks();
    assert_eq!(after.len(), 1, "one standing mark: {after:?}");
    assert_ne!(after, before, "the archived mark no longer stands");
    assert!(
        !the_queue(&jojobot)
            .await
            .contains(&"thread:alpha".to_string())
    );
}

/// **A section a defrag archive moves is marked in the section's append.** The
/// archive of a document section behind another is a move; its review mark commits
/// with the section, before any chunk that follows it.
#[tokio::test]
async fn an_archive_that_also_moves_a_section_marks_the_thing() {
    let memory = Served::plain();
    let writer = healthy(memory.clone());
    make_bot(&writer, "defrag").await;
    ensure(&writer, "document:alpha").await;
    let put = json_of(
        &writer
            .put_document(Parameters(super::put_document::PutDocumentArgs {
                request_id: None,
                document: "document:alpha".into(),
                markdown: Some("# One\n\none\n\n# Two\n\ntwo\n\n# Three\n\nthree\n".into()),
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
    let read = json_of(
        &writer
            .recall(Parameters(RecallArgs {
                facts: Some(true),
                ..recall_args("document:alpha")
            }))
            .await
            .expect("recall ok"),
    );
    let address_of_heading = |heading: &str| {
        read["objects"][0]["facts"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|fact| fact["content"] == heading)
            .map(address_of)
            .unwrap_or_else(|| panic!("no section {heading}: {read}"))
    };
    let (one, three) = (address_of_heading("# One"), address_of_heading("# Three"));

    let back = healthy(memory.clone());
    let answered = json_of(
        &defrag_archives_after(&back, &one, Some("archive-moved"), Some(&three))
            .await
            .expect("the archive answers"),
    );
    assert_eq!(answered["reviewed"], true, "{answered}");
    assert!(
        !the_queue_of(&back, "document:alpha")
            .await
            .contains(&"document:alpha".to_string())
    );
}

/// **An append a rule refused is told to change, and a resend under the same id
/// meets the same refusal.** The store answered and said no, so the answer is not a
/// promise that sending the call again writes; the paired outage case is
/// `a_resend_under_the_same_id_makes_the_mark_once`.
#[tokio::test]
async fn an_append_refused_by_a_rule_is_told_to_change_and_the_resend_meets_it_again() {
    let memory = Served::plain();
    let address = a_thread_with_a_claim(&memory).await;
    let jojobot = handler_on(&memory.over(FailsFromCommit::wrapping_for(
        1,
        Cause::Refusal("the rule says no"),
    )))
    .with_requests(memory.requests());

    for send in 0..2 {
        let said = told(defrag_archives(&jojobot, &address, Some("archive-9")).await);
        assert_eq!(said["fix_by"], "change", "send {send}: {said}");
        assert!(said.to_string().contains("the rule says no"), "{said}");
    }
    // The positive the negative rests on: the archive did not land.
    let reading = healthy(memory.clone());
    let held = json_of(
        &reading
            .recall(Parameters(RecallArgs {
                facts: Some(true),
                ..recall_args("thread:alpha")
            }))
            .await
            .expect("recall ok"),
    );
    assert!(
        !held.to_string().contains("\"status\":\"archived\""),
        "the archive did not land: {held}"
    );
}

/// **An archive by defrag of a note on a bot request finishes and marks the
/// request.** The mark that follows the archive edits the same request, so a
/// lock kept past the store edit would make the mark wait for the edit that is
/// waiting for it. The answer comes inside the bound, and the request leaves the
/// queue.
#[tokio::test]
async fn an_archive_by_defrag_of_a_note_on_a_request_finishes_and_marks_it() {
    let memory = Served::plain();
    let writer = healthy(memory.clone());
    make_bot(&writer, "defrag").await;
    ensure(&writer, "bot-request:theta").await;
    let landed = capture_ok(&writer, capture_args("bot-request:theta", "a note")).await;
    let address = address_of(&landed);
    let jojobot = healthy(memory.clone());
    assert!(
        the_queue_of(&jojobot, "bot-request:theta")
            .await
            .contains(&"bot-request:theta".to_string()),
        "the request waits before the archive"
    );

    let answered = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        defrag_archives(&jojobot, &address, None),
    )
    .await
    .expect("the archive finishes and does not wait on its own lock")
    .expect("the archive answers");
    assert_ne!(json_of(&answered)["status"], "blocked", "{answered:?}");
    assert!(
        !the_queue_of(&jojobot, "bot-request:theta")
            .await
            .contains(&"bot-request:theta".to_string()),
        "the request is marked reviewed"
    );
}

/// **The same archive that also changes a list by item finishes and marks the
/// request.** An edit that changes a list holds the thing's placement lock from
/// the read of the list to the write. The review mark that follows edits the
/// request again, so any lock kept past the store edit makes the mark wait for the edit
/// that is waiting for it. The list item is added, the answer comes inside the
/// bound, and the request leaves the queue.
#[tokio::test]
async fn an_archive_by_defrag_that_adds_a_list_item_to_a_request_finishes_and_marks_it() {
    let memory = Served::plain();
    let writer = healthy(memory.clone());
    make_bot(&writer, "defrag").await;
    ensure(&writer, "bot-request:theta").await;
    // A list key of its own, declared on no kind: any thing may carry it.
    let declared = json_of(
        &writer
            .declare_type(Parameters(super::declare_type::DeclareTypeArgs {
                must: None,
                request_id: None,
                override_token: None,
                override_reason: None,
                name: "sightings".into(),
                fields: vec![super::declare_type::FieldArgs {
                    key: "seen_items".into(),
                    holds: Some("list:text".into()),
                    folds: None,
                    required: false,
                    one_of: None,
                }],
                sid: Some(as_bot(&writer, "defrag")),
            }))
            .await
            .expect("declare_type answers"),
    );
    assert_ne!(declared["status"], "blocked", "{declared}");
    let landed = capture_ok(&writer, capture_args("bot-request:theta", "a note")).await;
    let address = address_of(&landed);
    let jojobot = healthy(memory.clone());

    let sid = as_bot(&jojobot, "defrag");
    let args = UpdateFactArgs {
        status: Some("archived".into()),
        details: Some("folded into the timetable".into()),
        sets_add: Some(
            [("seen_items".to_string(), "alpha".to_string())]
                .into_iter()
                .collect(),
        ),
        sid: Some(sid),
        ..update_args(&address)
    };
    let answered = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        jojobot.update_fact(Parameters(args)),
    )
    .await
    .expect("the archive finishes and does not wait on its own lock")
    .expect("the archive answers");
    assert_ne!(json_of(&answered)["status"], "blocked", "{answered:?}");
    // The item rides the archived claim, whose keys do not reach the thing; the
    // case is about the edit finishing and the mark landing.
    assert!(
        !the_queue_of(&jojobot, "bot-request:theta")
            .await
            .contains(&"bot-request:theta".to_string()),
        "the request is marked reviewed"
    );
}
