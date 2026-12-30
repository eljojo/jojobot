//! Call-end selection and served delivery contracts.

use crate::harness::TEST_SID;
use crate::harness::with_args;
use crate::memory::testing::{capture_args, capture_ok, ensure};
use rmcp::model::CallToolRequestParams;
use rmcp::model::{ClientCapabilities, ClientInfo, Implementation, ProtocolVersion};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::sync::Arc;

pub(super) async fn finished(
    handler: &crate::Jojobot,
    answer: crate::Answer,
    request: &CallToolRequestParams,
    sid: Option<&str>,
) -> crate::CallToolResponse {
    let reship = request
        .arguments
        .as_ref()
        .and_then(|args| args.get("reship"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    handler
        .finish_answer(
            answer,
            &handler.call_context(sid, request.name.as_ref(), reship),
        )
        .await
        .into()
}

pub(super) fn composed(answer: &crate::Answer) -> Value {
    crate::answer::compose::compose(answer, crate::settings::budget(), &Default::default(), None)
        .served
}

pub(super) async fn served(handler: &crate::Jojobot, verb: &str, args: Value) -> Value {
    let body = served_either(handler, verb, args).await;
    assert_ne!(body["status"], "blocked", "{body}");
    body
}

pub(super) async fn served_either(handler: &crate::Jojobot, verb: &str, args: Value) -> Value {
    let reply = replied(handler, verb, args).await;
    serde_json::from_str(
        reply["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or_else(|| panic!("an answer: {reply}")),
    )
    .expect("an answer body")
}

/// The reply to a call as it goes out, a protocol error included.
async fn replied(handler: &crate::Jojobot, verb: &str, mut args: Value) -> Value {
    args.as_object_mut()
        .expect("tool arguments")
        .entry("sid")
        .or_insert_with(|| TEST_SID.into());
    let request = serde_json::from_value(json!({
        "jsonrpc":"2.0", "id":1, "method":"tools/call",
        "params":{"name":verb, "arguments":args}
    }))
    .expect("a tool request");
    let (transport, mut replies) =
        rmcp::transport::OneshotTransport::<rmcp::RoleServer>::new(request);
    let mut info = ClientInfo::new(
        ClientCapabilities::default(),
        Implementation::new("receipt-case", "0.0.1"),
    );
    info.protocol_version = ProtocolVersion::V_2024_11_05;
    let server = rmcp::service::serve_directly(handler.clone(), transport, Some(info));
    // A handler panic can leave the transport open without sending a reply.
    let reply = tokio::time::timeout(std::time::Duration::from_secs(10), replies.recv())
        .await
        .expect("SERVED-REPLY-TIMEOUT: the tool reply did not arrive within 10 seconds")
        .expect("a tool response");
    server.waiting().await.expect("the request ends");
    serde_json::to_value(reply).expect("a JSON response")
}

/// A write under the id `alpha`, on a store that does not answer: the caller is told so, in the
/// words of `code`.
async fn ends_as(handler: &crate::Jojobot, code: &str) {
    let reply = replied(handler, "capture", under_alpha()).await;
    assert_eq!(reply["error"]["data"]["refusal_code"], code, "{reply}");
}

fn under_alpha() -> Value {
    json!({"subject":"person:alpha", "content":"plays chess", "request_id":"alpha"})
}

/// The write under `alpha` is on the thing that `read` serves, once.
fn written_once(read: &Value) {
    let written = read.to_string().matches("plays chess").count();
    assert_eq!(written, 1, "{read}");
}

/// **A store that says nothing holds up no answer.** A read is answered from the memory, with its
/// lesson. A write that waits behind another is refused, and is not written once the store speaks:
/// its caller sends it again. What the read told is noted by then, and is not told again.
#[tokio::test]
async fn a_store_that_says_nothing_holds_up_no_answer() {
    use jojobot_domain::log::projection::Keeper;
    let world = crate::harness::Served::plain();
    let handler = crate::harness::handler_on(&world);
    crate::harness::make_bot(&handler, "otto").await;
    ensure(&handler, "person:alpha").await;
    capture_ok(&handler, capture_args("person:alpha", "rides a bike")).await;
    let lessons = &world.beneath().lessons;
    lessons
        .forget(crate::harness::TEST_RUN)
        .await
        .expect("forgotten");
    let (release, waits) = tokio::sync::oneshot::channel::<()>();
    let stuck = world.writer().queued(Box::pin(async move {
        let _ = waits.await;
    }));

    let recall = json!({"handle":"person:alpha", "facts":true});
    let asked = std::time::Instant::now();
    let read = served(&handler, "recall", recall.clone()).await;
    assert!(
        asked.elapsed() < std::time::Duration::from_secs(1),
        "{read}"
    );
    assert_eq!(read["objects"][0]["id"], "person:alpha", "{read}");
    assert!(read["teaching"].is_array(), "{read}");
    ends_as(&handler, "Store").await;

    release.send(()).expect("the write waits");
    stuck.await;
    let still = served(&handler, "recall", recall.clone()).await;
    assert!(!still.to_string().contains("plays chess"), "{still}");
    served(&handler, "capture", under_alpha()).await;
    let next = served(&handler, "recall", recall).await;
    assert!(next.get("teaching").is_none(), "{next}");
    written_once(&next);
}

/// **A store that dies with a write in it holds up no answer.** The write is in the log and nobody
/// was told so: the caller is told that its end is unknown, and after the next start the same
/// request id says that it landed.
#[tokio::test]
async fn a_store_that_dies_with_a_write_holds_up_no_answer() {
    use jojobot_domain::log::testing::{Fault, FaultLog};
    let world = crate::harness::Served::plain();
    let handler = crate::harness::handler_on(&world);
    crate::harness::make_bot(&handler, "otto").await;
    ensure(&handler, "person:alpha").await;
    let log = world.beneath().log();
    log.inject(Fault::CancelledAcknowledgement).await;
    ends_as(&handler, "Indeterminate").await;

    let started = crate::request::old_build_tests::booted_over(log).await;
    let handler = crate::harness::handler_on(&crate::harness::Served::of(started));
    let landed = served(&handler, "capture", under_alpha()).await;
    assert_eq!(landed["repeat"], true, "{landed}");
    let recall = json!({"handle":"person:alpha", "facts":true});
    written_once(&served(&handler, "recall", recall).await);
}

/// **A write that lands after its caller was answered ends as any other.** Its call goes on, so the
/// same request id gives back the receipt of the first try.
#[tokio::test]
async fn a_write_that_lands_late_keeps_its_receipt() {
    let gate = Arc::new(crate::memory::testing::ListingPause::default());
    let world = crate::harness::Served::plain()
        .over(crate::harness::HoldsTheNextCommit::wrapping(gate.clone()));
    let handler = crate::harness::handler_on(&world);
    crate::harness::make_bot(&handler, "otto").await;
    ensure(&handler, "person:alpha").await;
    gate.arm();
    ends_as(&handler, "Indeterminate").await;
    gate.release();

    let landed = served(&handler, "capture", under_alpha()).await;
    assert_eq!(landed["repeat"], true, "{landed}");
    assert!(landed.get("receipt_kept").is_none(), "{landed}");
    let recall = json!({"handle":"person:alpha", "facts":true});
    written_once(&served(&handler, "recall", recall).await);
}

/// **A wrap that has begun answers its caller, however late.** Its receipt carries the only copy
/// of the code that reopens the run, and the wrap retires the key the caller could ask with.
#[tokio::test]
async fn a_wrap_that_lands_late_still_hands_out_its_code() {
    let gate = Arc::new(crate::memory::testing::ListingPause::default());
    let world = crate::harness::Served::plain()
        .over(crate::harness::HoldsTheNextCommit::wrapping(gate.clone()));
    let handler = crate::harness::handler_on(&world);
    crate::harness::make_bot(&handler, "otto").await;
    let sid = crate::harness::booted(&handler, "otto").await;
    served(&handler, "journal", json!({"entry": "started", "sid": sid})).await;
    gate.arm();
    let wrapping = {
        let handler = handler.clone();
        tokio::spawn(async move {
            let args = json!({"story": "done for today", "sid": sid});
            served(&handler, "wrap_session", args).await
        })
    };
    gate.reached().await;
    // Longer than a call waits for its answer.
    tokio::time::sleep(std::time::Duration::from_secs(7)).await;
    gate.release();

    let receipt = wrapping.await.expect("the wrap ran");
    let code = receipt["wrap_code"].as_str().expect("the code of the wrap");
    let reopened = crate::harness::boot_answering(&handler, "otto", code).await;
    assert!(crate::harness::sid_of(&reopened).is_some(), "{reopened}");
}

/// **A wrap that waits behind another write ends as any write does.** It has not begun, so it
/// is refused and the run stays open.
#[tokio::test]
async fn a_wrap_that_cannot_begin_in_time_writes_nothing() {
    let gate = Arc::new(crate::memory::testing::ListingPause::default());
    let world = crate::harness::Served::plain()
        .over(crate::harness::HoldsTheNextCommit::wrapping(gate.clone()));
    let handler = crate::harness::handler_on(&world);
    crate::harness::make_bot(&handler, "otto").await;
    let sid = crate::harness::booted(&handler, "otto").await;
    served(&handler, "journal", json!({"entry": "started", "sid": sid})).await;
    ensure(&handler, "person:alpha").await;
    gate.arm();
    let holding = {
        let handler = handler.clone();
        tokio::spawn(async move { replied(&handler, "capture", under_alpha()).await })
    };
    gate.reached().await;

    let args = json!({"story": "done for today", "sid": sid});
    let refused = replied(&handler, "wrap_session", args).await;
    gate.release();
    holding.await.expect("the capture ran");

    assert!(refused["error"].is_object(), "{refused}");
    let after = served(
        &handler,
        "journal",
        json!({"entry": "still here", "sid": sid}),
    )
    .await;
    assert!(after["wrap_code"].is_null(), "{after}");
}

/// **The answer to a run's first write is charged to the run.** The write opens
/// the run's card, so the caller that was resolved before the verb has none.
#[tokio::test]
async fn the_answer_to_the_write_that_opens_a_run_is_charged_to_it() {
    let jojobot = crate::harness::handler();
    let sid = crate::harness::writing_as(&jojobot);
    crate::session::testing::stand_up_the_bot_of(&jojobot, &sid).await;
    let before = jojobot.caller(Some(&sid)).unwrap().unwrap();
    assert!(before.card.is_none(), "the run has written nothing yet");
    let body = served(
        &jojobot,
        "journal",
        json!({"entry": "first beat", "sid": sid}),
    )
    .await;
    jojobot.counting.settle().await;
    let run = crate::session::testing::run_named(&jojobot, before.sid.as_str());
    assert_eq!(run.served, body.to_string().chars().count() as u64);
}

#[tokio::test]
async fn a_served_handler_panic_fails_at_the_reply_wait() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    let store = crate::session::testing::FaultsAppendsNaming::new();
    let handler = crate::session::testing::handler_over_store(store.clone()).await;
    ensure(&handler, "document:alpha").await;
    let reached = Arc::new(AtomicBool::new(false));
    store.arm(
        "document:alpha",
        crate::session::testing::Fault::Panic {
            reached: reached.clone(),
        },
    );
    let mut call = tokio::spawn(async move {
        served(
            &handler,
            "put_document",
            json!({"document": "document:alpha", "markdown": "words"}),
        )
        .await
    });
    let outcome = tokio::time::timeout(Duration::from_secs(15), &mut call).await;
    let joined = match outcome {
        Ok(joined) => joined,
        Err(_) => {
            call.abort();
            let _ = call.await;
            assert!(
                reached.load(Ordering::SeqCst),
                "the served handler must panic"
            );
            panic!("the served reply wait did not fail within its bound");
        }
    };
    assert!(
        reached.load(Ordering::SeqCst),
        "the served handler must panic"
    );
    let caught = joined.expect_err("the helper must fail after the handler panics");
    assert!(caught.is_panic(), "{caught}");
    let payload = caught.into_panic();
    let message = payload
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| payload.downcast_ref::<&str>().copied())
        .expect("a reply-phase failure");
    assert!(message.contains("SERVED-REPLY-TIMEOUT"), "{message}");
}

/// **The teaching about unstarred rules stays ahead of the ranked notes** on
/// a capture that earns both it and a note of a higher tier.
#[tokio::test]
async fn the_unstars_teaching_stays_ahead_of_the_ranked_notes_of_a_capture() {
    let handler = crate::harness::handler();
    crate::harness::make_bot(&handler, "gamma").await;
    for rule in ["first rule", "second rule", "third rule"] {
        let made = served(
            &handler,
            "capture",
            json!({"subject":"bot:gamma", "content":rule, "fields":{"starred":"true"}}),
        )
        .await;
        served(
            &handler,
            "update_fact",
            json!({"address":made["address"], "fields":{"starred":"false"}}),
        )
        .await;
    }
    let body = served(
        &handler,
        "capture",
        json!({"subject":"bot:gamma", "content":"a note", "fields":{"status":"open"}}),
    )
    .await;
    let said = body["teaching"].as_array().expect("teaching notes");
    let at = |text: &str| said.iter().position(|line| line == text);
    let unstars = at(crate::memory::starred::UNSTARS_WITHOUT_A_SUMMARY);
    let shadow = at(&crate::teaching::field_shadows_argument_teaching(
        "status",
        "update_fact",
    ));
    assert!(
        unstars.is_some() && shadow.is_some() && unstars < shadow,
        "{body}"
    );
}

#[tokio::test]
async fn s6_alias_write_single_write_normalization_adds_no_counts() {
    use crate::mailboxes::testing::{mailbox_world, owning};
    use jojobot_domain::memory::EntityId;

    let (handler, _) = mailbox_world();
    let reader = owning(&handler, "otto").await;
    let created = served(
        &handler,
        "add_entity",
        json!({
            "sid": reader, "kind": "thing", "handle": "thing:alpha", "name": "Alpha",
            "aliases": ["Beta", "Gamma"], "source": "fixture",
        }),
    )
    .await;
    assert!(created.get("alternateName_count").is_none(), "{created}");
    assert!(created.get("foldedNames_count").is_none(), "{created}");
    assert!(created.get("alternateName").is_none(), "{created}");
    let updated = served(
        &handler,
        "update_entity",
        json!({"sid": reader, "handle": "thing:alpha", "aliases": ["Delta"]}),
    )
    .await;
    assert!(updated.get("alternateName_count").is_none(), "{updated}");
    assert!(updated.get("foldedNames_count").is_none(), "{updated}");
    assert!(updated.get("alternateName").is_none(), "{updated}");
    let stored = handler
        .reads
        .scan_entity(&EntityId::person("thing:alpha"))
        .unwrap()
        .entity
        .unwrap();
    assert_eq!(stored.aliases, vec!["Delta".to_string()]);
}

#[tokio::test]
async fn s5_recall_body_notes_obey_the_layer_budget() {
    use crate::answer::compose::Budget;
    use crate::mailboxes::testing::{mailbox_world, owning};

    let (handler, _) = mailbox_world();
    let reader = owning(&handler, "otto").await;
    served(
        &handler,
        "add_entity",
        json!({
            "sid": reader, "kind": "person", "handle": "ralph",
            "name": "Ralph", "source": "fixture",
        }),
    )
    .await;
    served(
        &handler,
        "capture",
        json!({
            "sid": reader, "subject": "person:ralph", "content": "The rack is ready.",
            "fields": {"mood": "happy"},
        }),
    )
    .await;
    for (handle, name) in [("lisa", "Lisa"), ("bart", "Bart")] {
        served(
            &handler,
            "add_entity",
            json!({
                "sid": reader, "kind": "person", "handle": handle,
                "name": name, "source": "fixture",
            }),
        )
        .await;
    }
    for (subject, rank) in [("person:ralph", "10"), ("person:lisa", "2")] {
        served(
            &handler,
            "capture",
            json!({
                "sid": reader, "subject": subject, "content": "The rack has a place.",
                "sets": {"rack_order": rank},
            }),
        )
        .await;
    }
    served(
        &handler,
        "archive_entity",
        json!({
            "sid": reader, "handle": "person:bart", "reason": "finished",
        }),
    )
    .await;
    ensure(&handler, "work:alpha").await;
    let gamma = owning(&handler, "gamma").await;
    served(
        &handler,
        "journal",
        json!({
            "sid": gamma, "entry": "Read the rack.", "working_on": "work:alpha",
        }),
    )
    .await;
    served(
        &handler,
        "wrap_session",
        json!({
            "sid": gamma, "story": "The rack is read.",
        }),
    )
    .await;
    let cases = [
        (
            "scope_note",
            json!({"sid": reader, "kind": "person",
            "fields": [{"key": "mood", "value": "happy"}]}),
        ),
        (
            "keys_note",
            json!({"sid": reader, "subject": "person:ralph",
            "facts": true, "keys": ["purpose"]}),
        ),
        (
            "order_note",
            json!({"sid": reader, "kind": "person",
            "order": {"key": "rack_order"}}),
        ),
        ("excluded_note", json!({"sid": reader, "kind": "person"})),
        ("withheld_note", json!({"sid": null, "kind": "session"})),
        (
            "working_on_note",
            json!({"sid": reader, "subject": "bot:gamma"}),
        ),
    ];
    for (name, mut args) in cases {
        args["reship"] = true.into();
        for layers in [2400, 0] {
            let body = s5_recall_with_budget(
                &handler,
                args.clone(),
                Budget {
                    layers,
                    ceiling: jojobot_domain::text::ANSWER_CEILING,
                },
            )
            .await;
            assert!(body["count"].is_number(), "{name}: {body}");
            if name == "scope_note" {
                assert_eq!(body["count"], 0, "{body}");
                assert!(
                    body["searched"].is_string(),
                    "the empty population stays: {body}"
                );
            }
            let always = [
                "scope_note",
                "excluded_note",
                "withheld_note",
                "keys_note",
                "working_on_note",
            ]
            .contains(&name);
            assert_eq!(
                body.get(name).is_some(),
                always || layers > 0,
                "{name}: {body}"
            );
            if layers == 0 && !always {
                assert!(
                    body["left_out"]
                        .as_array()
                        .unwrap_or_else(|| panic!("zero-layer account names its layers: {body}"))
                        .iter()
                        .any(|omitted| omitted["layer"] == name
                            || omitted["layers"]
                                .as_array()
                                .is_some_and(|layers| layers.iter().any(|one| one == name))),
                    "{name}: {body}"
                );
            }
        }
    }
}

async fn s5_recall_with_budget(
    handler: &crate::Jojobot,
    args: Value,
    budget: crate::answer::compose::Budget,
) -> Value {
    use crate::harness::json_of;
    use crate::settings::{CALL_BUDGET, TokenSaving};
    let request: CallToolRequestParams =
        serde_json::from_value(json!({"name": "recall", "arguments": args})).unwrap();
    async {
        CALL_BUDGET
            .scope(TokenSaving::with_budget(budget), async {
                let answered = handler.call("recall", args.clone()).await.unwrap();
                let answered = finished(handler, answered, &request, args["sid"].as_str()).await;
                let crate::CallToolResponse::Complete(result) = answered else {
                    panic!("recall completes");
                };
                json_of(&result)
            })
            .await
    }
    .await
}

async fn s6_slug_minting_boundary(rename: bool) {
    use crate::harness::{json_of, writing_as};

    for width in [64, 65] {
        let handler = crate::harness::handler();
        let sid = writing_as(&handler);
        let prefix = "contract-";
        let slug = format!("{prefix}{}", "a".repeat(width - prefix.len()));
        let target = format!("thing:{slug}");
        let result = if rename {
            ensure(&handler, "thing:alpha").await;
            handler
                .call(
                    "rename_entity",
                    json!({
                        "sid": sid, "handle": "thing:alpha", "to": target,
                    }),
                )
                .await
                .unwrap()
        } else {
            handler
                .call(
                    "add_entity",
                    json!({
                        "sid": sid, "kind": "thing", "handle": slug,
                        "name": "Alpha", "source": "fixture",
                    }),
                )
                .await
                .unwrap()
        };
        let body = json_of(&result);
        if width == 64 {
            assert_eq!(body["id"], target, "{body}");
        } else {
            assert_eq!(body["status"], "blocked", "{body}");
            assert!(body.to_string().contains("64"), "{body}");
            let id = jojobot_domain::memory::EntityId(target);
            assert!(handler.reads.scan_entity(&id).is_none());
            assert!(jojobot_domain::memory::validate_form(&id).is_ok());
        }
    }
}

#[tokio::test]
async fn s6_slug_add_entity_accepts_64_and_refuses_65() {
    s6_slug_minting_boundary(false).await;
}

#[tokio::test]
async fn s6_slug_rename_entity_accepts_64_and_refuses_65() {
    s6_slug_minting_boundary(true).await;
}

#[tokio::test]
async fn s6_status_widest_covers_all_entrants_at_the_slug_limit() {
    use crate::harness::json_of;
    use crate::mailboxes::testing::{mailbox_world, owning, send};

    let (handler, _) = mailbox_world();
    let prefix = "contract-";
    let caller = format!("{prefix}{}", "a".repeat(64 - prefix.len()));
    let manager = format!("{prefix}{}", "b".repeat(64 - prefix.len()));
    let author = format!("{prefix}{}", "c".repeat(64 - prefix.len()));
    let reader = owning(&handler, &caller).await;
    owning(&handler, &manager).await;
    let writer = owning(&handler, &author).await;
    let chart_writer = owning(&handler, "assistant").await;
    let caller_handle = format!("bot:{caller}");
    let manager_handle = format!("bot:{manager}");
    let author_handle = format!("bot:{author}");
    for (subject, reports_to) in [
        (&manager_handle, &author_handle),
        (&caller_handle, &manager_handle),
    ] {
        served(
            &handler,
            "capture",
            json!({
                "sid": chart_writer,
                "subject": subject, "content": "reports", "sets": {"reports_to": reports_to},
            }),
        )
        .await;
    }
    served(
        &handler,
        "set_charter",
        json!({
            "sid": writer, "bot": caller_handle, "prose": "Holds alpha.",
        }),
    )
    .await;
    for _ in 0..20 {
        send(&handler, &caller, &author, "alpha").await;
    }
    let delivered = handler
        .call(
            "read_mailbox",
            json!({
                "sid": reader,
            }),
        )
        .await
        .unwrap();
    assert_eq!(json_of(&delivered)["count"], 20);
    send(&handler, &caller, &author, "beta").await;
    let asking = handler.caller(Some(&reader)).unwrap().unwrap();
    let bar = handler.status_bar(&asking);
    let body = composed(&crate::answer::compose::Answer::new(json!({}), bar));
    let status = body["status_bar"].clone();
    assert_eq!(status["mail_waiting"], 1, "{status}");
    assert_eq!(status["mail_pile"]["read_and_not_closed"], 20, "{status}");
    assert_eq!(status["charter_changed"]["by"], author_handle, "{status}");
    assert_eq!(
        status["charter_changed"]["read_with"]["arguments"]["subject"],
        caller_handle
    );
    let width = crate::answer::served_len(&json!({"status_bar": status}));
    assert!(
        width <= crate::status_bar::widest_status_bar(),
        "status width {width}: {status}"
    );
}

#[tokio::test]
async fn s6_inventory_dispatch_marks_reach_final_selection() {
    use crate::mailboxes::testing::{mailbox_world, owning};

    let (handler, _) = mailbox_world();
    let reader = owning(&handler, "otto").await;
    served(
        &handler,
        "add_entity",
        json!({
            "sid": reader, "kind": "thing", "handle": "alpha",
            "name": "alpha", "source": "x".repeat(200),
        }),
    )
    .await;
    let args = json!({"sid": reader, "kind": "thing"});
    let mut reship = args.clone();
    reship["reship"] = true.into();
    let whole = served(&handler, "list_entities", reship.clone()).await;
    assert_eq!(
        whole["entities"].as_array().map(Vec::len),
        Some(1),
        "{whole}"
    );
    assert_eq!(
        whole["entities"][0]["source"].as_str().map(str::len),
        Some(200)
    );
    let held = served(&handler, "list_entities", args).await;
    assert_eq!(held["held_collapsed"]["count"], 1, "{held}");
    assert_eq!(held["entities"][0]["id"], "thing:alpha", "{held}");
    assert!(held["entities"][0].get("source").is_none(), "{held}");
    let whole_again = served(&handler, "list_entities", reship).await;
    assert_eq!(
        whole_again["entities"][0]["source"].as_str().map(str::len),
        Some(200)
    );
    assert!(whole_again.get("held_collapsed").is_none(), "{whole_again}");
}

#[tokio::test]
async fn s6_interface_alias_teaching_preserves_the_core_field_with_its_name() {
    use crate::mailboxes::testing::{mailbox_world, owning, send};

    let (handler, world) = mailbox_world();
    owning(&handler, "otto").await;
    owning(&handler, "gamma").await;
    let sent = send(&handler, "otto", "gamma", "alpha").await;
    world
        .beneath()
        .lessons
        .forget(crate::harness::TEST_RUN)
        .await
        .expect("forgotten");
    let canonical = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        served(&handler, "read_message", json!({"message_id": sent["id"]})),
    )
    .await
    .expect("the canonical native answer completes");
    assert_eq!(canonical["id"], sent["id"]);
    assert_eq!(canonical["body"], "alpha");
    for first in [true, false] {
        let alias = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            served(&handler, "read_message", json!({"id": sent["id"]})),
        )
        .await
        .expect("the aliased native answer completes");
        assert_eq!(alias["id"], canonical["id"]);
        assert_eq!(alias["body"], canonical["body"]);
        if first {
            assert_eq!(alias["teaching"].as_array().map(Vec::len), Some(1));
            assert!(alias["teaching"].to_string().contains("message_id"));
        } else {
            assert!(alias.get("teaching").is_none(), "{alias}");
        }
    }
}

async fn charter_selection(keep: bool) {
    use crate::answer::compose::{Budget, compose};
    use crate::mailboxes::testing::{mailbox_world, owning};
    use crate::settings::{CALL_BUDGET, TokenSaving};

    let (handler, _) = mailbox_world();
    let reader = owning(&handler, "otto").await;
    let writer = owning(&handler, "gamma").await;
    for (subject, sequence) in [("bot:gamma", "1"), ("bot:otto", "2")] {
        served(
            &handler,
            "capture",
            json!({
                "sid": writer, "subject": subject, "content": "Read order.",
                "sets": {"answer_sequence": sequence},
            }),
        )
        .await;
    }
    served(
        &handler,
        "set_charter",
        json!({
            "sid": writer, "bot": "bot:otto", "prose": "Keep the assigned work current.",
        }),
    )
    .await;
    let caller = handler.caller(Some(&reader)).unwrap().unwrap();
    let before = caller.charter_told;
    let mut budget = Budget::of_setting(false);
    if !keep {
        budget.ceiling = 1;
    }
    let setting = TokenSaving::with_budget(budget);
    let args = serde_json::from_value(json!({
        "sid": reader, "kind": "bot", "charter": true,
        "order": {"key": "answer_sequence"},
    }))
    .expect("recall arguments");
    let native = CALL_BUDGET
        .scope(setting, handler.call("recall", args))
        .await
        .expect("recall answers");
    let read_by = handler.clock().now();
    let unlimited = Budget {
        layers: usize::MAX,
        ceiling: usize::MAX,
    };
    let whole = compose(&native, unlimited, &Default::default(), None).served;
    let objects = whole["objects"].as_array().expect("the requested bots");
    let at = objects
        .iter()
        .position(|object| object["id"] == "bot:otto")
        .expect("the own bot is requested");
    assert!(
        at > 0,
        "the own charter can be cut after another object: {whole}"
    );
    assert!(
        objects[at]["charter"].is_string(),
        "the actual read produced its charter: {whole}"
    );
    assert_eq!(
        handler.run_opened(&reader).unwrap().charter_told,
        before,
        "a native handler does not acknowledge an unselected charter"
    );
    let answer = CALL_BUDGET
        .scope(
            setting,
            handler.finish_answer(
                native,
                &handler.call_context(Some(&reader), "recall", false),
            ),
        )
        .await;
    let body = crate::harness::json_of(&answer);
    let selected = body["objects"].as_array().expect("the selected bots");
    assert_eq!(
        selected.iter().any(|object| object["id"] == "bot:otto"),
        keep,
        "{body}"
    );
    let told = handler.run_opened(&reader).unwrap().charter_told;
    if keep {
        assert!(
            told > before && told <= read_by,
            "the charter is acknowledged at its read, {told}: {body}"
        );
    } else {
        assert_eq!(told, before, "{body}");
    }
    let next = served(&handler, "ping", json!({"sid": reader})).await;
    if keep {
        assert!(body["status_bar"]["charter_changed"].is_null(), "{body}");
        assert!(next["status_bar"]["charter_changed"].is_null(), "{next}");
    } else {
        assert_eq!(
            body["status_bar"]["charter_changed"]["by"], "bot:gamma",
            "{body}"
        );
        assert_eq!(
            next["status_bar"]["charter_changed"]["by"], "bot:gamma",
            "{next}"
        );
    }
}

#[tokio::test]
async fn s7_a_selected_charter_ends_its_notice() {
    charter_selection(true).await;
}

#[tokio::test]
async fn s7_a_dropped_charter_does_not_end_its_notice() {
    charter_selection(false).await;
}

fn assert_receipt_keys(body: &Value, expected: &[&str]) {
    assert_eq!(
        body.as_object()
            .expect("a receipt object")
            .keys()
            .map(String::as_str)
            .collect::<BTreeSet<_>>(),
        expected.iter().copied().collect::<BTreeSet<_>>(),
        "{body}"
    );
}

fn entity_edit_receipt(body: &Value, id: &str, address: &Value) {
    assert_receipt_keys(
        body,
        &[
            "address",
            "changed",
            "derived",
            "id",
            "reached_the_thing",
            "revision",
            "revision_note",
            "stayed_on_the_record",
            "success",
        ],
    );
    assert_eq!(body["success"], true, "{body}");
    assert_eq!(body["id"], id, "{body}");
    assert_eq!(&body["address"], address, "{body}");
    assert_eq!(body["derived"]["revision"], 2, "{body}");
}

/// Reusing a setting record keeps the entity verb's receipt contract.
#[tokio::test]
async fn s7_entity_receipt_repeated_sets_keep_the_entity_core() {
    let handler = crate::harness::handler();
    crate::harness::make_bot(&handler, "gamma").await;
    ensure(&handler, "work:alpha").await;
    let sid = crate::harness::writing_as_bot(&handler, "bot:gamma");
    let first = served(
        &handler,
        "update_entity",
        json!({"handle":"work:alpha", "sets":{"colour":"red"}, "sid":sid}),
    )
    .await;
    assert_eq!(first["success"], true, "{first}");
    assert!(first["address"].is_string(), "{first}");
    let second = served(
        &handler,
        "update_entity",
        json!({"handle":"work:alpha", "sets":{"colour":"blue"}, "sid":sid}),
    )
    .await;
    let address =
        jojobot_domain::memory::FactAddress::parse(first["address"].as_str().unwrap()).unwrap();
    assert_eq!(handler.reads.claim_history(&address).unwrap().len(), 2);
    entity_edit_receipt(&second, "work:alpha", &first["address"]);
}

/// **A repeated entity edit is a claim edit, so its revision advice names the claim
/// tool and the claim's address**, and the guarded edit the advice describes reaches
/// that tool: `update_entity` has no `expected_revision` of its own.
#[tokio::test]
async fn a_delegated_entity_edit_names_the_claim_tool() {
    let handler = crate::harness::handler();
    crate::harness::make_bot(&handler, "gamma").await;
    ensure(&handler, "work:alpha").await;
    let sid = crate::harness::writing_as_bot(&handler, "bot:gamma");
    for colour in ["red", "blue"] {
        let edited = served(
            &handler,
            "update_entity",
            json!({"handle":"work:alpha", "sets":{"colour":colour}, "sid":sid}),
        )
        .await;
        assert_eq!(edited["success"], true, "{edited}");
        if colour == "red" {
            continue;
        }
        let advice = edited["revision_note"]
            .as_str()
            .expect("the advice is served");
        let address = edited["address"].as_str().expect("the claim address");
        for named in ["update_fact", "expected_revision", address] {
            assert!(advice.contains(named), "{named} missing: {edited}");
        }
        let guarded = served(
            &handler,
            "update_fact",
            json!({
                "address": address, "sets": {"colour": "green"}, "sid": sid,
                "expected_revision": edited["revision"],
            }),
        )
        .await;
        assert_eq!(guarded["success"], true, "{guarded}");
    }
}

/// Re-marking rewrites one standing claim but serves an entity receipt.
#[tokio::test]
async fn s7_entity_receipt_repeated_review_keeps_the_entity_core() {
    let handler = crate::harness::handler();
    crate::harness::make_bot(&handler, "defrag").await;
    ensure(&handler, "person:homer").await;
    let sid = crate::harness::writing_as_bot(&handler, "bot:defrag");
    let args = json!({"handle":"person:homer", "reviewed":true, "sid":sid});
    let first = served(&handler, "update_entity", args.clone()).await;
    assert_eq!(first["success"], true, "{first}");
    assert!(first["address"].is_string(), "{first}");
    let second = served(&handler, "update_entity", args).await;
    let address =
        jojobot_domain::memory::FactAddress::parse(first["address"].as_str().unwrap()).unwrap();
    assert_eq!(handler.reads.claim_history(&address).unwrap().len(), 2);
    entity_edit_receipt(&second, "person:homer", &first["address"]);
}

fn bulk_review_receipt(body: &Value, keys: &[&str]) {
    assert_receipt_keys(body, keys);
    assert_eq!(body["reviewed"]["count"], 2, "{body}");
    assert_eq!(
        body["reviewed"]["handles"],
        json!(["person:homer", "person:bart"]),
        "{body}"
    );
}

/// A bulk mark names its subjects in its list, never as one joined identity.
#[tokio::test]
async fn s7_entity_receipt_first_bulk_review_keeps_only_the_bulk_core() {
    let handler = crate::harness::handler();
    crate::harness::make_bot(&handler, "defrag").await;
    for handle in ["person:homer", "person:bart"] {
        ensure(&handler, handle).await;
    }
    let sid = crate::harness::writing_as_bot(&handler, "bot:defrag");
    let body = served(
        &handler,
        "update_entity",
        json!({"handle":"person:homer,person:bart", "reviewed":true, "sid":sid}),
    )
    .await;
    bulk_review_receipt(&body, &["changed", "postcondition", "reviewed"]);
}

/// **A bulk mark over an archived entity serves the list and no entity's own
/// account**: the archive reason and moment belong to one entity, so they are not a
/// note of the whole call. The archived entity is first in the list, because a note
/// folds into the first value a key held and an active entity's `archived` is null.
#[tokio::test]
async fn s7_entity_receipt_bulk_review_over_an_archived_entity_serves_no_archive_account() {
    let handler = crate::harness::handler();
    crate::harness::make_bot(&handler, "defrag").await;
    for handle in ["person:bart", "person:homer"] {
        ensure(&handler, handle).await;
    }
    let sid = crate::harness::writing_as_bot(&handler, "bot:defrag");
    let archived = served(
        &handler,
        "archive_entity",
        json!({"sid": sid, "handle": "person:bart", "reason": "finished"}),
    )
    .await;
    assert_ne!(archived["status"], "blocked", "{archived}");
    let body = served(
        &handler,
        "update_entity",
        json!({"handle":"person:bart,person:homer", "reviewed":true, "sid":sid}),
    )
    .await;
    assert_eq!(body["reviewed"]["count"], 2, "{body}");
    assert!(body.get("archived").is_none(), "{body}");
}

/// Repeated bulk marks expose no single claim's revision or read route, and
/// they teach nothing.
#[tokio::test]
async fn s7_entity_receipt_repeated_bulk_review_keeps_only_the_bulk_core() {
    let handler = crate::harness::handler();
    crate::harness::make_bot(&handler, "defrag").await;
    let sid = crate::harness::writing_as_bot(&handler, "bot:defrag");
    for handle in ["person:homer", "person:bart"] {
        ensure(&handler, handle).await;
        let first = served(
            &handler,
            "update_entity",
            json!({"handle":handle, "reviewed":true, "sid":sid}),
        )
        .await;
        assert_eq!(first["success"], true, "{first}");
    }
    let body = served(
        &handler,
        "update_entity",
        json!({"handle":"person:homer,person:bart", "reviewed":true, "sid":sid}),
    )
    .await;
    bulk_review_receipt(&body, &["changed", "postcondition", "reviewed"]);
    let caller = handler.caller(Some(&sid)).unwrap().unwrap();
    assert!(
        handler.untaught("claims", &caller),
        "a bulk mark teaches nothing: {body}"
    );
    assert!(
        handler.untaught("receipt-note:revision_note", &caller),
        "an unsent single-claim note stays unspent: {body}"
    );
}

/// Write `words` as the page of `of`, as somebody else does while an answer is on its way.
async fn write_the_page(world: &crate::harness::Served, of: &str) {
    world
        .writes
        .set_prose(
            &jojobot_domain::memory::EntityId(of.into()),
            "Newer words.",
            None,
        )
        .await
        .expect("the page is written");
}

/// **A charter is read when its words were read.** One written after the read and before the
/// answer is handed over is newer than the read, so the reader is told of it.
#[tokio::test]
async fn a_charter_written_before_its_answer_is_handed_over_is_newer_than_the_read() {
    let world = crate::harness::Served::bare();
    let handler = crate::harness::handler_on(&world);
    let reader = crate::mailboxes::testing::owning(&handler, "otto").await;
    let writer = crate::mailboxes::testing::owning(&handler, "gamma").await;
    let args = json!({"sid": reader, "subject": "bot:otto", "charter": true, "reship": true});
    let answer = handler.call("recall", args).await.expect("recall answers");
    let page = json!({"sid": writer, "bot": "bot:otto", "prose": "Newer words."});
    served(&handler, "set_charter", page).await;
    crate::harness::delivered(&handler, answer, Some(&reader), "recall").await;
    let next = served(&handler, "recall", json!({"sid": reader, "kind": "bot"})).await;
    assert!(next["status_bar"]["charter_changed"].is_object(), "{next}");
}

/// **What an answer shows is held as the answer read it.** The answer walks from Alpha to Homer
/// and Marge, and somebody writes Homer's page before it is handed over. The next answer names
/// Homer, whom the reader was shown as he was before, and not Marge, who did not change.
#[tokio::test]
async fn a_change_that_lands_before_a_walk_is_handed_over_is_told_next_and_alone() {
    let world = crate::harness::Served::bare();
    let handler = crate::harness::handler_on(&world);
    for who in ["person:homer", "person:marge"] {
        let link = json!({"shape": "connection", "object": "thing:alpha"});
        capture_ok(&handler, with_args(capture_args(who, "knows it"), link)).await;
    }
    let reader = crate::mailboxes::testing::owning(&handler, "otto").await;
    let walk = json!({"sid": reader, "subject": "thing:alpha", "follow": {"direction": "in"}});
    let answer = handler.call("recall", walk).await.expect("recall answers");
    write_the_page(&world, "person:homer").await;
    let walked = crate::harness::delivered(&handler, answer, Some(&reader), "recall").await;
    let reached = walked["objects"][0]["connected"].as_array().map(Vec::len);
    assert_eq!(reached, Some(2), "{walked}");
    let next = served(&handler, "recall", json!({"sid": reader, "kind": "bot"})).await;
    let told: Vec<&Value> = next["held_changed"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|news| &news["handle"])
        .collect();
    assert_eq!(told, ["person:homer"], "{next}");
}
