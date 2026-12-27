//! Native candidates, call-end selection and served delivery contracts.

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
}

pub(super) fn composed(answer: &crate::Answer) -> Value {
    crate::answer::compose::compose(answer, crate::settings::budget(), &Default::default()).served
}

pub(super) async fn served(handler: &crate::Jojobot, verb: &str, args: Value) -> Value {
    let body = served_either(handler, verb, args).await;
    assert_ne!(body["status"], "blocked", "{body}");
    body
}

pub(super) async fn served_either(handler: &crate::Jojobot, verb: &str, mut args: Value) -> Value {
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
    let reply = serde_json::to_value(reply).expect("a JSON response");
    serde_json::from_str(
        reply["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or_else(|| panic!("an answer: {reply}")),
    )
    .expect("an answer body")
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
    assert_eq!(run.served_chars, body.to_string().chars().count() as u64);
}

#[tokio::test]
async fn a_served_handler_panic_fails_at_the_reply_wait() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    let handler = crate::harness::handler();
    ensure(&handler, "document:alpha").await;
    let reached = Arc::new(AtomicBool::new(false));
    let saw_read = reached.clone();
    let reads = handler
        .reads
        .clone()
        .with_subject_fault(move |read, subject| {
            if read == "scan_entity" && subject == "document:alpha" {
                saw_read.store(true, Ordering::SeqCst);
                panic!("SERVED-HANDLER-PANIC");
            }
            Ok(())
        });
    let handler = handler.with_reads(reads);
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

/// A served handler gives the call native parts for one final selection.
#[tokio::test]
async fn s7_a_served_ping_composes_its_answer_once() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let mut handler = crate::harness::handler();
    let count = Box::leak(Box::new(AtomicUsize::new(0)));
    handler.compositions = Some(count);
    let body = served(&handler, "ping", json!({})).await;

    assert_eq!(body["status"], "ok", "{body}");
    assert_eq!(body["server"], crate::SERVER_NAME, "{body}");
    assert_eq!(count.load(Ordering::SeqCst), 1, "{body}");
}

/// A successful code request leaves its challenge native until the served call selects it.
#[tokio::test]
async fn s7_a_served_code_request_composes_its_answer_once() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let (mut handler, _) = crate::mailboxes::testing::mailbox_world();
    crate::harness::make_bot(&handler, "gamma").await;
    crate::mailboxes::testing::name_the_operator(&handler, "milhouse").await;
    let count = Box::leak(Box::new(AtomicUsize::new(0)));
    handler.compositions = Some(count);
    let body = served(
        &handler,
        "start_here",
        json!({"sid":null, "bot":"gamma", "ask_for_code":true}),
    )
    .await;

    assert!(
        body["challenge"]["handle"]
            .as_str()
            .is_some_and(|handle| handle.starts_with("challenge:")),
        "{body}",
    );
    assert_eq!(count.load(Ordering::SeqCst), 1, "{body}");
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

async fn alias_write_native(count: usize, folded: bool) {
    use crate::harness::json_of;
    use crate::mailboxes::testing::{mailbox_world, owning};
    use jojobot_domain::memory::{EntityId, NewEntity};

    let (handler, _) = mailbox_world();
    let reader = owning(&handler, "otto").await;
    // Stored rows can predate the read-size guard. The writer emits the row
    // that archive reads, without constructing a receipt by hand.
    let mut new = NewEntity::new(EntityId::person("thing:alpha"), "Alpha", "fixture");
    new.aliases = (0..count)
        .map(|at| format!("{at} {}", "alpha".repeat(30)))
        .collect();
    let created = handler
        .writes
        .add_entity(new)
        .await
        .unwrap()
        .written()
        .expect("the writer emits the stored row");
    if folded {
        let duplicate = handler
            .writes
            .add_entity(NewEntity::new(
                EntityId::person("thing:beta"),
                "Beta",
                "fixture",
            ))
            .await
            .unwrap()
            .written()
            .unwrap();
        let caller = handler.caller(Some(&reader)).unwrap().unwrap();
        handler
            .writes
            .merge(
                &duplicate.id,
                &created.id,
                Some("fixture"),
                jiff::civil::date(2026, 12, 8),
                &caller.bot,
                Some(&reader),
            )
            .await
            .unwrap();
    }
    let stored = handler
        .reads
        .scan_entity(&created.id)
        .unwrap()
        .unwrap()
        .entity
        .unwrap();
    assert_eq!(stored.aliases, created.aliases);
    assert_eq!(stored.aliases.len(), count);
    assert_eq!(stored.folded_names.len(), if folded { 1 } else { 0 });
    let row = crate::memory::wire::entity_json(&stored);
    assert_eq!(
        crate::answer::served_len(&row) > jojobot_domain::text::ANSWER_CEILING,
        count > 3,
        "the paired rows must straddle the real answer ceiling"
    );
    let expected = json!(stored.aliases);
    let folded_names = json!(stored.folded_names);
    let args = json!({"sid": reader, "handle": stored.id.as_str(), "reason": "done"});
    let request: CallToolRequestParams = serde_json::from_value(json!({
        "name": "archive_entity", "arguments": args,
    }))
    .unwrap();
    let body = async {
        let result = handler.call("archive_entity", args).await.unwrap();
        let candidates = result.candidates();
        assert_ne!(candidates["status"], "blocked", "{candidates}");
        assert_eq!(candidates["id"], stored.id.as_str(), "{candidates}");
        assert_eq!(candidates["archived"]["reason"], "done", "{candidates}");
        assert_eq!(
            candidates["alternateName"].as_array().map(Vec::len),
            Some(count),
            "native alias count: {candidates}"
        );
        assert!(
            candidates["alternateName"] == expected,
            "native aliases differ from the stored row"
        );
        if folded {
            assert_eq!(candidates["foldedNames"], folded_names, "{candidates}");
        }
        assert!(
            candidates.get("alternateName_elided").is_none(),
            "{candidates}"
        );
        let answered = result;

        let answered = finished(&handler, answered, &request, Some(&reader)).await;
        let crate::CallToolResponse::Complete(result) = answered else {
            panic!("the archive completes");
        };
        json_of(&result)
    }
    .await;
    assert_eq!(body["id"], stored.id.as_str(), "{body}");
    assert_eq!(body["archived"]["reason"], "done", "{body}");
    assert!(body.get("alternateName_count").is_none(), "{body}");
    assert!(body.get("alternateName_elided").is_none(), "{body}");
    assert!(body.get("foldedNames_elided").is_none(), "{body}");
    assert!(body.get("how_to_read").is_none(), "{body}");
    if folded {
        assert!(body.get("foldedNames_count").is_none(), "{body}");
    }
    if count > 3 {
        assert!(body.get("alternateName").is_none(), "{body}");
        assert!(body.get("foldedNames").is_none(), "{body}");
        assert_eq!(body["left_out"][0]["layer"], "aliases", "{body}");
        assert_eq!(body["left_out"][0]["call"], "recall", "{body}");
    } else {
        assert_eq!(body["alternateName"], expected, "{body}");
        if folded {
            assert_eq!(body["foldedNames"], folded_names, "{body}");
        }
        assert!(body.get("left_out").is_none(), "{body}");
    }
    assert!(
        crate::answer::served_len(&body) <= jojobot_domain::text::ANSWER_CEILING,
        "{body}"
    );
    let after = handler
        .reads
        .scan_entity(&stored.id)
        .unwrap()
        .unwrap()
        .entity
        .unwrap();
    assert_eq!(json!(after.aliases), expected);
    assert_eq!(json!(after.folded_names), folded_names);
    assert_eq!(after.archived.unwrap().reason, "done");
}

#[tokio::test]
async fn s6_alias_write_keeps_small_native_aliases_until_final_selection() {
    alias_write_native(3, false).await;
}

#[tokio::test]
async fn s6_alias_write_keeps_large_native_aliases_until_final_selection() {
    alias_write_native(300, false).await;
}

#[tokio::test]
async fn s6_alias_write_keeps_small_native_folded_names_until_final_selection() {
    alias_write_native(3, true).await;
}

#[tokio::test]
async fn s6_alias_write_keeps_large_native_folded_names_until_final_selection() {
    alias_write_native(300, true).await;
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
            assert_eq!(body.get(name).is_some(), layers > 0, "{name}: {body}");
            if layers == 0 {
                assert!(
                    body["left_out"]["layers"]
                        .as_array()
                        .unwrap_or_else(|| panic!("zero-layer account names its layers: {body}"))
                        .iter()
                        .any(|omitted| omitted == name),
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

#[tokio::test]
async fn s5_a_cut_recall_reserves_its_keys_note() {
    use crate::answer::compose::Budget;
    use crate::mailboxes::testing::{mailbox_world, owning};
    let (handler, _) = mailbox_world();
    let reader = owning(&handler, "otto").await;
    ensure(&handler, "person:ralph").await;
    for part in ["Alpha", "Beta", "Gamma"] {
        served(
            &handler,
            "capture",
            json!({
                "sid": reader, "subject": "person:ralph",
                "content": format!("{part} holds the rack. {}", "The part is ready. ".repeat(30)),
                "fields": {"purpose": "rack"},
            }),
        )
        .await;
    }
    let args = json!({"sid": reader, "subject": "person:ralph", "facts": true,
        "keys": ["purpose"], "reship": true});
    // The first read spends the notes a session is told once, so both reads
    // measured below carry the same ones.
    s5_recall_with_budget(
        &handler,
        args.clone(),
        Budget {
            layers: 2400,
            ceiling: jojobot_domain::text::ANSWER_CEILING,
        },
    )
    .await;
    let whole = s5_recall_with_budget(
        &handler,
        args.clone(),
        Budget {
            layers: 2400,
            ceiling: jojobot_domain::text::ANSWER_CEILING,
        },
    )
    .await;
    assert!(whole["keys_note"].is_string(), "{whole}");
    assert_eq!(
        whole["objects"][0]["facts"].as_array().unwrap().len(),
        3,
        "{whole}"
    );
    let ceiling = crate::answer::served_len(&whole) - 1;
    let cut = s5_recall_with_budget(
        &handler,
        args,
        Budget {
            layers: 2400,
            ceiling,
        },
    )
    .await;
    assert!(
        cut["keys_note"].is_string(),
        "the cut keeps the disclosure: {cut}"
    );
    let kept = cut["objects"][0]["facts"].as_array().unwrap().len();
    assert!(kept > 0 && kept < 3, "a real fact prefix is cut: {cut}");
    assert!(crate::answer::served_len(&cut) <= ceiling, "{cut}");
}

#[tokio::test]
async fn s6_document_keeps_native_sections_until_final_selection() {
    use crate::answer::compose::Budget;
    use crate::harness::json_of;
    use crate::mailboxes::testing::{mailbox_world, owning};
    use crate::settings::{CALL_BUDGET, TokenSaving};

    let (handler, _) = mailbox_world();
    let reader = owning(&handler, "otto").await;
    ensure(&handler, "document:alpha").await;
    let parts = ["# Alpha\n\nfirst\n\n", "# Beta\n\nsecond\n"];
    let markdown = parts.concat();
    served(
        &handler,
        "put_document",
        json!({"sid": reader, "document": "document:alpha", "markdown": markdown}),
    )
    .await;
    let observed = served(
        &handler,
        "read_document",
        json!({"sid": reader, "document": "document:alpha"}),
    )
    .await;
    assert_eq!(observed["markdown"], markdown, "{observed}");
    let addresses = observed["addresses"].as_array().unwrap();
    assert_eq!(addresses.len(), 2, "{observed}");
    for offset in 0..parts.len() {
        let args = json!({"sid": reader, "document": "document:alpha", "offset": offset});
        let request: CallToolRequestParams = serde_json::from_value(json!({
            "name": "read_document", "arguments": args,
        }))
        .unwrap();
        let body = async {
            CALL_BUDGET
                .scope(
                    TokenSaving::with_budget(Budget {
                        layers: 0,
                        ceiling: 1,
                    }),
                    async {
                        let result = handler.call("read_document", args).await.unwrap();
                        let candidates = result.candidates();
                        assert_eq!(
                            candidates["addresses"],
                            json!(&addresses[offset..]),
                            "native document candidates: {candidates}"
                        );
                        assert_eq!(candidates["markdown"], parts[offset..].concat());
                        assert!(candidates.get("over_budget").is_none(), "{candidates}");
                        let answered = result;

                        let answered = finished(&handler, answered, &request, Some(&reader)).await;
                        let crate::CallToolResponse::Complete(result) = answered else {
                            panic!("the document completes");
                        };
                        json_of(&result)
                    },
                )
                .await
        }
        .await;
        assert_eq!(body["addresses"], json!([addresses[offset]]), "{body}");
        assert_eq!(body["markdown"], parts[offset], "{body}");
        if offset == 0 {
            assert_eq!(body["next_offset"], 1, "{body}");
            assert_eq!(body["not_shown"]["offset"], 1, "{body}");
            assert_eq!(body["not_shown"]["count"], 1, "{body}");
        } else {
            assert!(body.get("next_offset").is_none(), "{body}");
            assert!(body.get("not_shown").is_none(), "{body}");
        }
        let mut counted = body.clone();
        let over = counted.as_object_mut().unwrap().remove("over_budget");
        assert_eq!(
            over,
            Some(crate::answer::served_len(&counted).into()),
            "{body}"
        );
    }
}

async fn retirement_native_core(batch: bool) {
    use crate::answer::compose::Budget;
    use crate::harness::json_of;
    use crate::mailboxes::testing::{mailbox_world, owning, send};
    use crate::settings::{CALL_BUDGET, TokenSaving};

    let (handler, _) = mailbox_world();
    let reader = owning(&handler, "otto").await;
    owning(&handler, "gamma").await;
    let mut ids = Vec::new();
    for content in ["alpha", "beta"] {
        let sent = send(&handler, "otto", "gamma", content).await;
        ids.push(sent["id"].as_str().unwrap().to_string());
    }
    let delivered = served(&handler, "read_mailbox", json!({"sid": reader})).await;
    assert_eq!(delivered["count"], 2, "{delivered}");
    let mut args = json!({"sid": reader, "notes": "done"});
    if batch {
        args["message_ids"] = json!(ids);
    } else {
        args["message_id"] = ids[0].clone().into();
    }
    let request: CallToolRequestParams = serde_json::from_value(json!({
        "name": "mark_processed", "arguments": args,
    }))
    .unwrap();
    let body = async {
        CALL_BUDGET
            .scope(
                TokenSaving::with_budget(Budget {
                    layers: 0,
                    ceiling: 1,
                }),
                async {
                    let result = handler.call("mark_processed", args).await.unwrap();
                    let candidates = result.candidates();
                    if batch {
                        assert_eq!(candidates["processed"], 2, "{candidates}");
                    } else {
                        assert_eq!(candidates["state"], "processed", "{candidates}");
                    }
                    assert!(
                        candidates.get("over_budget").is_none(),
                        "native retirement candidates: {candidates}"
                    );
                    let answered = result;

                    let answered = finished(&handler, answered, &request, Some(&reader)).await;
                    let crate::CallToolResponse::Complete(result) = answered else {
                        panic!("the retirement completes");
                    };
                    json_of(&result)
                },
            )
            .await
    }
    .await;
    let mut counted = body.clone();
    let over = counted.as_object_mut().unwrap().remove("over_budget");
    assert_eq!(
        over,
        Some(crate::answer::served_len(&counted).into()),
        "{body}"
    );
    let retired = if batch { &ids[..] } else { &ids[..1] };
    for id in retired {
        let read = served(
            &handler,
            "read_message",
            json!({
                "sid": reader, "message_id": id,
            }),
        )
        .await;
        assert_eq!(read["state"], "processed", "{read}");
        assert_eq!(read["notes"], "done", "{read}");
    }
}

#[tokio::test]
async fn s6_retirement_single_keeps_native_core_until_final_selection() {
    retirement_native_core(false).await;
}

#[tokio::test]
async fn s6_retirement_batch_keeps_native_core_until_final_selection() {
    retirement_native_core(true).await;
}

#[tokio::test]
async fn s6_mail_poll_keeps_native_core_until_final_selection() {
    use crate::answer::compose::Budget;
    use crate::harness::json_of;
    use crate::mailboxes::testing::{mailbox_world, owning};
    use crate::settings::{CALL_BUDGET, TokenSaving};

    let (handler, _) = mailbox_world();
    let reader = owning(&handler, "otto").await;
    let args = json!({"sid": reader, "counts_only": true});
    let request: CallToolRequestParams = serde_json::from_value(json!({
        "name": "read_mailbox", "arguments": args,
    }))
    .unwrap();
    let body = async {
        CALL_BUDGET
            .scope(
                TokenSaving::with_budget(Budget {
                    layers: 0,
                    ceiling: 1,
                }),
                async {
                    let result = handler.call("read_mailbox", args).await.unwrap();
                    let candidates = result.candidates();
                    assert_eq!(candidates["counts"]["new"], 0, "{candidates}");
                    assert!(
                        candidates.get("over_budget").is_none(),
                        "native poll candidates: {candidates}"
                    );
                    let answered = result;

                    let answered = finished(&handler, answered, &request, Some(&reader)).await;
                    let crate::CallToolResponse::Complete(result) = answered else {
                        panic!("the poll completes");
                    };
                    json_of(&result)
                },
            )
            .await
    }
    .await;
    let mut counted = body.clone();
    let over = counted.as_object_mut().unwrap().remove("over_budget");
    assert_eq!(
        over,
        Some(crate::answer::served_len(&counted).into()),
        "{body}"
    );
}

#[tokio::test]
async fn s6_recall_held_finish_spends_the_declared_ceiling() {
    use crate::answer::compose::Budget;
    use crate::harness::json_of;
    use crate::mailboxes::testing::{mailbox_world, owning};
    use crate::settings::{CALL_BUDGET, TokenSaving};

    async fn recall(handler: &crate::Jojobot, reader: &str, budget: Budget, reship: bool) -> Value {
        let args = json!({"sid": reader, "kind": "thing", "reship": reship});
        let request: CallToolRequestParams = serde_json::from_value(json!({
            "name": "recall", "arguments": args,
        }))
        .unwrap();
        async {
            CALL_BUDGET
                .scope(TokenSaving::with_budget(budget), async {
                    let answered = handler.call("recall", args).await.unwrap();

                    let answered = finished(handler, answered, &request, Some(reader)).await;
                    let crate::CallToolResponse::Complete(result) = answered else {
                        panic!("the recall completes");
                    };
                    json_of(&result)
                })
                .await
        }
        .await
    }

    let (handler, _) = mailbox_world();
    let reader = owning(&handler, "otto").await;
    for slug in ["alpha", "beta"] {
        served(
            &handler,
            "add_entity",
            json!({
                "sid": reader, "kind": "thing", "handle": slug,
                "name": slug, "source": "x".repeat(200),
            }),
        )
        .await;
    }
    let budget = Budget {
        layers: 0,
        ceiling: jojobot_domain::text::ANSWER_CEILING,
    };
    let whole = recall(&handler, &reader, budget, true).await;
    assert_eq!(
        whole["objects"].as_array().map(Vec::len),
        Some(2),
        "{whole}"
    );
    for object in whole["objects"].as_array().unwrap() {
        assert_eq!(object["source"].as_str().map(str::len), Some(200));
    }
    let held = recall(&handler, &reader, budget, false).await;
    assert_eq!(held["held_collapsed"]["count"], 2, "{held}");
    let ceiling = crate::answer::served_len(&held);
    assert!(ceiling < crate::answer::served_len(&whole));
    let selected = recall(&handler, &reader, Budget { layers: 0, ceiling }, false).await;
    assert_eq!(
        selected["objects"].as_array().map(Vec::len),
        Some(2),
        "{selected}"
    );
    assert_eq!(selected["count"], 2, "{selected}");
    assert_eq!(selected["held_collapsed"]["count"], 2, "{selected}");
    assert!(selected.get("not_shown").is_none(), "{selected}");
    assert!(selected.get("over_budget").is_none(), "{selected}");
    assert!(
        crate::answer::served_len(&selected) <= ceiling,
        "{selected}"
    );
    let ids: Vec<_> = selected["objects"]
        .as_array()
        .unwrap()
        .iter()
        .map(|object| object["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["thing:alpha", "thing:beta"]);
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
            assert!(handler.reads.scan_entity(&id).unwrap().is_none());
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
    let bar = handler
        .status_bar_candidate(handler.caller(Some(&reader)).unwrap().as_ref())
        .await;
    let mut layers = bar.layers(&std::collections::BTreeSet::from([
        crate::status_bar::MAIL_PILE_DOMAIN.to_string(),
    ]));
    assert_eq!(layers.len(), 1);
    let status = layers.pop().unwrap().body;
    assert_eq!(status["mail_waiting"], 1, "{status}");
    assert_eq!(status["mail_pile"]["read_and_not_closed"], 20, "{status}");
    assert_eq!(status["charter_changed"]["by"], author_handle, "{status}");
    assert_eq!(
        status["charter_changed"]["read_with"]["arguments"]["subject"],
        caller_handle
    );
    let width = crate::answer::under_key("status_bar", &status);
    assert!(
        width <= crate::status_bar::widest_status_bar(),
        "status width {width}: {status}"
    );
}

#[tokio::test]
async fn s6_records_keep_native_candidates_until_final_selection() {
    use crate::answer::compose::Budget;
    use crate::harness::json_of;
    use crate::mailboxes::testing::{mailbox_world, owning};
    use crate::settings::{CALL_BUDGET, TokenSaving};

    let (handler, _) = mailbox_world();
    let writer = owning(&handler, "gamma").await;
    let reader = owning(&handler, "otto").await;
    let mut addresses = Vec::new();
    for slug in ["alpha", "beta"] {
        let made = served(
            &handler,
            "add_entity",
            json!({
                "sid": writer, "kind": "thing", "handle": slug, "name": slug, "source": "fixture",
            }),
        )
        .await;
        let captured = served(
            &handler,
            "capture",
            json!({
                "sid": writer, "subject": made["id"], "content": slug.repeat(80),
            }),
        )
        .await;
        addresses.push(captured["address"].as_str().unwrap().to_string());
    }
    let args = json!({"sid": reader, "records": addresses, "reship": true});
    let request: CallToolRequestParams =
        serde_json::from_value(json!({"name": "recall", "arguments": args})).unwrap();
    let body = async {
        CALL_BUDGET
            .scope(
                TokenSaving::with_budget(Budget {
                    layers: 0,
                    ceiling: 1,
                }),
                async {
                    let result = handler.call("recall", args).await.unwrap();
                    let candidates = result.candidates();
                    assert_eq!(
                        candidates["records"].as_array().map(Vec::len),
                        Some(2),
                        "{candidates}"
                    );
                    let answered = result;

                    let answered = finished(&handler, answered, &request, Some(&reader)).await;
                    let crate::CallToolResponse::Complete(result) = answered else {
                        panic!("the records delivery completes");
                    };
                    json_of(&result)
                },
            )
            .await
    }
    .await;
    assert_eq!(body["records"].as_array().map(Vec::len), Some(1), "{body}");
    assert_eq!(body["records"][0]["address"], addresses[0], "{body}");
    assert_eq!(body["not_shown"]["offset"], 1, "{body}");
    let mut floor = body.clone();
    let over = floor.as_object_mut().unwrap().remove("over_budget");
    assert_eq!(
        over,
        Some(crate::answer::served_len(&floor).into()),
        "{body}"
    );
}

#[tokio::test]
async fn s6_search_keeps_native_candidates_until_final_selection() {
    use crate::answer::compose::Budget;
    use crate::harness::json_of;
    use crate::mailboxes::testing::{mailbox_world, owning};
    use crate::settings::{CALL_BUDGET, TokenSaving};
    use jojobot_adapters::search::Retrieval;

    let (mut handler, world) = mailbox_world();
    let reader = owning(&handler, "otto").await;
    let mut addresses = std::collections::BTreeSet::new();
    for subject in ["thing:alpha", "thing:beta"] {
        ensure(&handler, subject).await;
        let claim = capture_ok(
            &handler,
            with_args(
                capture_args(subject, &format!("kiln {}", "x".repeat(400))),
                json!({"sid": reader.clone()}),
            ),
        )
        .await;
        addresses.insert(claim["address"].as_str().unwrap().to_string());
    }
    let indexed = world.indexed().await;
    handler.search = Arc::new(Retrieval::new(indexed.index(), vec![indexed]));
    let teachings = Arc::new(jojobot_adapters::counted_rails::CountedTeachings::new(
        handler.teachings.clone(),
    ));
    handler.teachings = teachings.clone();
    let args = json!({
        "sid": reader, "query": "kiln", "kind": "thing", "status": "active",
        "limit": 2, "reship": true,
    });
    let observed = served(&handler, "search", args.clone()).await;
    assert_eq!(teachings.calls.seen().get("select_contacts"), Some(&1));
    let results = observed["results"].as_array().expect("real indexed claims");
    assert_eq!(results.len(), 2, "{observed}");
    let observed_addresses: std::collections::BTreeSet<_> = results
        .iter()
        .map(|hit| hit["address"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(observed_addresses, addresses, "{observed}");
    let request: CallToolRequestParams = serde_json::from_value(json!({
        "name": "search", "arguments": args,
    }))
    .unwrap();
    let body = async {
        CALL_BUDGET
            .scope(
                TokenSaving::with_budget(Budget {
                    layers: 0,
                    ceiling: 1,
                }),
                async {
                    let result = handler.call("search", args).await.unwrap();
                    let candidates = result.candidates();
                    assert_eq!(
                        candidates["results"].as_array().map(Vec::len),
                        Some(2),
                        "native search candidates: {candidates}"
                    );
                    assert!(candidates.get("over_budget").is_none(), "{candidates}");
                    let answered = result;

                    let answered = finished(&handler, answered, &request, Some(&reader)).await;
                    let crate::CallToolResponse::Complete(result) = answered else {
                        panic!("the search completes");
                    };
                    json_of(&result)
                },
            )
            .await
    }
    .await;
    assert_eq!(body["results"].as_array().map(Vec::len), Some(1), "{body}");
    assert_eq!(body["not_shown"]["count"], 1, "{body}");
    let mut counted = body.clone();
    let over = counted.as_object_mut().unwrap().remove("over_budget");
    assert_eq!(
        over,
        Some(crate::answer::served_len(&counted).into()),
        "{body}"
    );
    assert_eq!(teachings.calls.seen().get("select_contacts"), Some(&2));
}

#[tokio::test]
async fn s6_inventory_fits_native_candidates_after_collapse() {
    use crate::answer::compose::Budget;
    use crate::harness::json_of;
    use crate::mailboxes::testing::{mailbox_world, owning};
    use crate::settings::{CALL_BUDGET, TokenSaving};

    async fn inventory(
        handler: &crate::Jojobot,
        reader: &str,
        budget: Budget,
        reship: bool,
    ) -> Value {
        let args = json!({"sid": reader, "kind": "thing", "reship": reship});
        let request: CallToolRequestParams = serde_json::from_value(json!({
            "name": "list_entities", "arguments": args,
        }))
        .unwrap();
        async {
            CALL_BUDGET
                .scope(TokenSaving::with_budget(budget), async {
                    let answered = handler.call("list_entities", args).await.unwrap();

                    let answered = finished(handler, answered, &request, Some(reader)).await;
                    let crate::CallToolResponse::Complete(result) = answered else {
                        panic!("the inventory completes");
                    };
                    json_of(&result)
                })
                .await
        }
        .await
    }

    let (handler, _) = mailbox_world();
    let reader = owning(&handler, "otto").await;
    for slug in ["alpha", "beta"] {
        served(
            &handler,
            "add_entity",
            json!({
                "sid": reader, "kind": "thing", "handle": slug,
                "name": slug, "source": "x".repeat(200),
            }),
        )
        .await;
    }
    let whole = inventory(&handler, &reader, crate::settings::budget(), true).await;
    assert_eq!(
        whole["entities"].as_array().map(Vec::len),
        Some(2),
        "{whole}"
    );
    for entity in whole["entities"].as_array().unwrap() {
        assert_eq!(entity["source"].as_str().map(str::len), Some(200));
    }
    let held = inventory(&handler, &reader, crate::settings::budget(), false).await;
    assert_eq!(held["held_collapsed"]["count"], 2, "{held}");
    let ceiling = crate::answer::served_len(&held);
    assert!(ceiling < crate::answer::served_len(&whole));

    for reship in [false, true] {
        let body = inventory(&handler, &reader, Budget { layers: 0, ceiling }, reship).await;
        if reship {
            assert_eq!(body["entities"].as_array().map(Vec::len), Some(1), "{body}");
            assert_eq!(
                body["entities"][0]["source"].as_str().map(str::len),
                Some(200)
            );
            assert!(body.get("held_collapsed").is_none(), "{body}");
            let mut counted = body.clone();
            let over = counted.as_object_mut().unwrap().remove("over_budget");
            assert_eq!(
                over,
                Some(crate::answer::served_len(&counted).into()),
                "{body}"
            );
        } else {
            assert_eq!(body["entities"].as_array().map(Vec::len), Some(2), "{body}");
            assert_eq!(body["count"], 2, "{body}");
            assert_eq!(body["held_collapsed"]["count"], 2, "{body}");
            assert!(body.get("not_shown").is_none(), "{body}");
            assert!(body.get("over_budget").is_none(), "{body}");
            assert!(crate::answer::served_len(&body) <= ceiling, "{body}");
            let ids: Vec<_> = body["entities"]
                .as_array()
                .unwrap()
                .iter()
                .map(|entity| entity["id"].as_str().unwrap())
                .collect();
            assert_eq!(ids, ["thing:alpha", "thing:beta"]);
        }
    }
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
async fn s6_mail_notice_is_measured_and_acknowledged_with_the_final_answer() {
    use crate::answer::compose::Budget;
    use crate::harness::json_of;
    use crate::mailboxes::testing::{mailbox_world, owning, send};
    use crate::seen::{Held, Version};
    use crate::settings::{CALL_BUDGET, TokenSaving};

    let (mut handler, world) = mailbox_world();
    let reader = owning(&handler, "otto").await;
    let recipient = owning(&handler, "gamma").await;
    let sent = send(&handler, "gamma", "otto", "an errand").await;
    let id = sent["id"].as_str().unwrap();
    served(&handler, "list_sent", json!({"sid": reader})).await;
    let processed = handler
        .call(
            "mark_processed",
            json!({"sid": recipient, "message_id": id}),
        )
        .await
        .unwrap();
    assert_eq!(json_of(&processed)["state"], "processed");
    let run = handler.caller(Some(&reader)).unwrap().unwrap().sid;
    assert!(
        handler
            .registry
            .held_by(run.as_str())
            .iter()
            .any(|(what, version)| {
                what == &Held::Message(id.into()) && version == &Version::Message("new".into())
            })
    );
    let teachings = Arc::new(jojobot_adapters::counted_rails::CountedTeachings::new(
        Arc::new(
            jojobot_adapters::teaching_log::LoggedTeachings::open(Arc::new(
                jojobot_domain::log::testing::InMemoryLog::default(),
            ))
            .await
            .unwrap()
            .with_writer(world.writer()),
        ),
    ));
    handler.teachings = teachings.clone();
    let mail_reads = crate::mailboxes::testing::MailFaults::over(&world);
    handler.mailboxes = crate::mailboxes::testing::mail_with_faults(&world, mail_reads.clone());
    let args = json!({"sid": reader, "counts_only": true});
    let request: CallToolRequestParams = serde_json::from_value(json!({
        "name": "read_mailbox", "arguments": args,
    }))
    .unwrap();
    let body = async {
        let answered = handler.call("read_mailbox", args).await.unwrap();
        let before = mail_reads.reads();
        let answered = CALL_BUDGET
            .scope(
                TokenSaving::with_budget(Budget {
                    layers: 0,
                    ceiling: 1,
                }),
                finished(&handler, answered, &request, Some(&reader)),
            )
            .await;
        assert_eq!(
            mail_reads.reads() - before,
            3,
            "one status read, one held-message batch, and one moved-message history",
        );
        let crate::CallToolResponse::Complete(result) = answered else {
            panic!("the poll completes");
        };
        json_of(&result)
    }
    .await;
    assert_eq!(body["held_changed"][0]["message"], id, "{body}");
    assert_eq!(body["held_changed"][0]["state"], "processed", "{body}");
    assert_eq!(teachings.calls.seen().get("select_contacts"), Some(&1));
    let mut counted = body.clone();
    counted.as_object_mut().unwrap().remove("over_budget");
    assert_eq!(
        body["over_budget"].as_u64(),
        Some(crate::answer::served_len(&counted) as u64),
        "{body}"
    );
    assert!(
        handler
            .registry
            .held_by(run.as_str())
            .iter()
            .any(|(what, version)| {
                what == &Held::Message(id.into())
                    && version == &Version::Message("processed".into())
            })
    );
    let next = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        served(
            &handler,
            "read_mailbox",
            json!({"sid": reader, "counts_only": true}),
        ),
    )
    .await
    .expect("the quiet follow-up poll completes");
    assert!(next.get("held_changed").is_none(), "{next}");
}

#[tokio::test]
async fn s6_mail_notice_holds_only_the_selected_delivery_candidates() {
    use crate::answer::compose::Budget;
    use crate::harness::json_of;
    use crate::mailboxes::testing::{mailbox_world, owning, send};
    use crate::seen::{Held, Version};
    use crate::settings::{CALL_BUDGET, TokenSaving};

    let (mut handler, world) = mailbox_world();
    let reader = owning(&handler, "otto").await;
    owning(&handler, "gamma").await;
    let first = send(&handler, "otto", "gamma", &"a".repeat(1_000)).await;
    let second = send(&handler, "otto", "gamma", &"b".repeat(1_000)).await;
    let ids = [
        first["id"].as_str().unwrap(),
        second["id"].as_str().unwrap(),
    ];
    let run = handler.caller(Some(&reader)).unwrap().unwrap().sid;
    for id in ids {
        assert!(
            !handler
                .registry
                .held_by(run.as_str())
                .iter()
                .any(|(what, _)| { what == &Held::Message(id.into()) })
        );
    }
    handler.teachings = Arc::new(
        jojobot_adapters::teaching_log::LoggedTeachings::open(Arc::new(
            jojobot_domain::log::testing::InMemoryLog::default(),
        ))
        .await
        .unwrap()
        .with_writer(world.writer()),
    );
    let args = json!({"sid": reader});
    let request: CallToolRequestParams = serde_json::from_value(json!({
        "name": "read_mailbox", "arguments": args,
    }))
    .unwrap();
    let body = async {
        let result = handler.call("read_mailbox", args).await.unwrap();
        let candidates = result.candidates();
        assert_eq!(candidates["messages"].as_array().map(Vec::len), Some(2));
        let answered = result;
        let answered = CALL_BUDGET
            .scope(
                TokenSaving::with_budget(Budget {
                    layers: 0,
                    ceiling: 1,
                }),
                finished(&handler, answered, &request, Some(&reader)),
            )
            .await;
        let crate::CallToolResponse::Complete(result) = answered else {
            panic!("the delivery completes");
        };
        json_of(&result)
    }
    .await;
    assert_eq!(body["count"], 1);
    assert_eq!(body["messages"].as_array().map(Vec::len), Some(1), "{body}");
    assert!(body.get("held_changed").is_none(), "{body}");
    let selected = body["messages"][0]["id"].as_str().unwrap();
    assert!(ids.contains(&selected));
    let held = handler.registry.held_by(run.as_str());
    for id in ids {
        assert_eq!(
            held.iter()
                .find(|(what, _)| what == &Held::Message(id.into()))
                .map(|(_, version)| version),
            (id == selected)
                .then_some(Version::Message("read".into()))
                .as_ref(),
            "only the emitted candidate is held: {body}; {held:?}",
        );
    }
}

#[tokio::test]
async fn s6_interface_alias_teaching_preserves_the_core_field_with_its_name() {
    use crate::mailboxes::testing::{mailbox_world, owning, send};

    let (mut handler, world) = mailbox_world();
    owning(&handler, "otto").await;
    owning(&handler, "gamma").await;
    let sent = send(&handler, "otto", "gamma", "alpha").await;
    let teachings = Arc::new(jojobot_adapters::counted_rails::CountedTeachings::new(
        Arc::new(
            jojobot_adapters::teaching_log::LoggedTeachings::open(Arc::new(
                jojobot_domain::log::testing::InMemoryLog::default(),
            ))
            .await
            .unwrap()
            .with_writer(world.writer()),
        ),
    ));
    handler.teachings = teachings.clone();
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
    assert_eq!(teachings.calls.seen().get("select_contacts"), Some(&3));
}

async fn s6_read_message_native(history: bool, peek: bool) {
    use crate::answer::compose::Budget;
    use crate::harness::json_of;
    use crate::mailboxes::testing::{mailbox_world, owning, send};
    use crate::settings::{CALL_BUDGET, TokenSaving};

    let (mut handler, world) = mailbox_world();
    let author = owning(&handler, "otto").await;
    let owner = owning(&handler, "gamma").await;
    let sent = send(&handler, "gamma", "otto", "alpha").await;
    let reader = if peek { author } else { owner };
    let teachings = Arc::new(jojobot_adapters::counted_rails::CountedTeachings::new(
        Arc::new(
            jojobot_adapters::teaching_log::LoggedTeachings::open(Arc::new(
                jojobot_domain::log::testing::InMemoryLog::default(),
            ))
            .await
            .unwrap()
            .with_writer(world.writer()),
        ),
    ));
    handler.teachings = teachings.clone();
    let args = json!({"sid": reader, "message_id": sent["id"], "history": history});
    let request: CallToolRequestParams = serde_json::from_value(json!({
        "name": "read_message", "arguments": args,
    }))
    .unwrap();
    let body = async {
        CALL_BUDGET
            .scope(
                TokenSaving::with_budget(Budget {
                    layers: 0,
                    ceiling: 1,
                }),
                async {
                    let result = handler.call("read_message", args).await.unwrap();
                    let preview = result.candidates();
                    assert_ne!(preview["status"], "blocked", "{preview}");
                    assert_eq!(preview["id"], sent["id"], "{preview}");
                    assert!(
                        preview.get("over_budget").is_none(),
                        "the call owner must receive an unfitted message: {preview}",
                    );
                    let candidates = result.candidates();
                    assert_eq!(candidates["id"], sent["id"]);
                    assert!(candidates.get("over_budget").is_none());
                    assert!(!teachings.calls.seen().contains_key("select_contacts"));
                    let answered = result;
                    let answered = finished(&handler, answered, &request, Some(&reader)).await;
                    let crate::CallToolResponse::Complete(result) = answered else {
                        panic!("the message completes");
                    };
                    json_of(&result)
                },
            )
            .await
    }
    .await;
    assert_eq!(body["id"], sent["id"], "{body}");
    if history {
        assert!(body["history"]["events"].is_array(), "{body}");
        assert!(body.get("body").is_none(), "{body}");
        assert_eq!(body["taken"], false);
    } else {
        assert_eq!(body["body"], "alpha", "{body}");
        if peek {
            assert_eq!(body["taken"], false);
        }
    }
    let stored = handler
        .mailboxes
        .message_by_id(&jojobot_domain::mailbox::MessageId(
            sent["id"].as_str().unwrap().into(),
        ))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        stored.state.as_token(),
        if history || peek { "new" } else { "read" },
    );
    let mut counted = body.clone();
    counted.as_object_mut().unwrap().remove("over_budget");
    assert_eq!(
        body["over_budget"].as_u64(),
        Some(crate::answer::served_len(&counted) as u64),
        "{body}",
    );
    assert_eq!(teachings.calls.seen().get("select_contacts"), Some(&1));
}

#[tokio::test]
async fn s6_read_message_delivery_stays_native_until_final_selection() {
    s6_read_message_native(false, false).await;
}

#[tokio::test]
async fn s6_read_message_history_stays_native_until_final_selection() {
    s6_read_message_native(true, false).await;
}

#[tokio::test]
async fn s6_read_message_sender_peek_stays_native_until_final_selection() {
    s6_read_message_native(false, true).await;
}

#[test]
fn s6_interface_an_alias_teaching_cannot_replace_its_core_slot() {
    let layers =
        crate::arguments::aliases::teaching_layers(&[("read_message", "id", "message_id")]);
    assert!(
        std::panic::catch_unwind(|| crate::answer::compose::Answer::new(
            json!({"teaching": []}),
            layers,
        ))
        .is_err()
    );
}

async fn charter_selection(keep: bool) {
    use crate::answer::compose::Budget;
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
    let candidates = native.candidates();
    let objects = candidates["objects"]
        .as_array()
        .expect("the requested bots");
    let at = objects
        .iter()
        .position(|object| object["id"] == "bot:otto")
        .expect("the own bot is requested");
    assert!(
        at > 0,
        "the own charter can be cut after another object: {candidates}"
    );
    assert!(
        objects[at]["charter"].is_string(),
        "the actual read produced its charter: {candidates}"
    );
    let read_at = native
        .charter_read_at
        .expect("the charter candidate's read time");
    assert_eq!(
        handler.run_opened(&reader).unwrap().charter_told,
        before,
        "a native handler does not acknowledge an unselected candidate"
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
    let crate::CallToolResponse::Complete(answer) = answer else {
        panic!("the recall completes");
    };
    let body = crate::harness::json_of(&answer);
    let selected = body["objects"].as_array().expect("the selected bots");
    assert_eq!(
        selected.iter().any(|object| object["id"] == "bot:otto"),
        keep,
        "{body}"
    );
    assert_eq!(
        handler.run_opened(&reader).unwrap().charter_told,
        if keep { read_at } else { before },
        "{body}"
    );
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
            "revision",
            "revision_note",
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
        !handler
            .teachings
            .has_contact(&caller.sid, "claims")
            .await
            .unwrap(),
        "a bulk mark teaches nothing: {body}"
    );
    assert!(
        !handler
            .teachings
            .has_contact(&caller.sid, "receipt-note:revision_note")
            .await
            .unwrap(),
        "an unsent single-claim note stays unspent: {body}"
    );
}

/// A search that writes the page of one thing while the answer waits on it.
struct WritesMeanwhile {
    writes: jojobot_domain::log::claims::Writes,
    to: &'static str,
    wrote_at: std::sync::Mutex<Option<jiff::Timestamp>>,
}

#[async_trait::async_trait]
impl jojobot_domain::memory::search::Search for WritesMeanwhile {
    async fn related(
        &self,
        _: &jojobot_domain::memory::EntityId,
    ) -> Result<Vec<jojobot_domain::memory::search::EntityRef>, jojobot_domain::memory::MemoryError>
    {
        *self.wrote_at.lock().unwrap() = Some(jiff::Timestamp::now());
        self.writes
            .set_prose(
                &jojobot_domain::memory::EntityId(self.to.into()),
                "Newer words.",
                None,
            )
            .await?;
        Ok(Vec::new())
    }

    async fn search_page(
        &self,
        _: &jojobot_domain::memory::search::SearchQuery,
    ) -> Result<jojobot_domain::memory::search::RankedPage, jojobot_domain::memory::MemoryError>
    {
        unreachable!("a recall asks for what is related and for no page")
    }

    fn mail_coverage(&self) -> jojobot_domain::memory::search::Coverage {
        unreachable!()
    }

    fn memory_coverage(&self) -> jojobot_domain::memory::search::Coverage {
        unreachable!()
    }

    fn session_coverage(&self) -> jojobot_domain::memory::search::Coverage {
        unreachable!()
    }
}

/// **A charter is read when its words were read.** One written while the answer still waited is
/// newer than the read, so the reader is told of it.
#[tokio::test]
async fn a_charter_written_during_its_read_is_newer_than_the_read() {
    let world = crate::harness::Served::bare();
    let search = Arc::new(WritesMeanwhile {
        writes: world.writes.clone(),
        to: "bot:otto",
        wrote_at: None.into(),
    });
    let handler = crate::Jojobot::new(
        world.ports(),
        search.clone(),
        world.mail.clone(),
        world.teachings(),
        crate::harness::seeded_registry(),
    );
    let reader = crate::mailboxes::testing::owning(&handler, "otto").await;
    let args = json!({"sid": reader, "subject": "bot:otto", "charter": true, "reship": true});
    let answer = handler.call("recall", args).await.expect("recall answers");
    let read_at = answer.charter_read_at.expect("the charter was read");
    let wrote_at = search
        .wrote_at
        .lock()
        .unwrap()
        .expect("the search was asked");
    assert!(
        read_at <= wrote_at,
        "read at {read_at}, written at {wrote_at}"
    );
}

/// **What an answer shows is held as the answer read it.** The answer walks from Alpha to Homer
/// and Marge, and while it waits on its last part somebody writes Homer's page. The next answer
/// names Homer, whom the reader was shown as he was before, and not Marge, who did not change.
#[tokio::test]
async fn a_change_that_lands_while_a_walk_is_answered_is_told_next_and_alone() {
    let world = crate::harness::Served::bare();
    let plain = crate::harness::handler_on(&world);
    for who in ["person:homer", "person:marge"] {
        let link = json!({"shape": "connection", "object": "thing:alpha"});
        capture_ok(&plain, with_args(capture_args(who, "knows it"), link)).await;
    }
    let search = Arc::new(WritesMeanwhile {
        writes: world.writes.clone(),
        to: "person:homer",
        wrote_at: None.into(),
    });
    let handler = crate::Jojobot::new(
        world.ports(),
        search,
        world.mail.clone(),
        world.teachings(),
        crate::harness::seeded_registry(),
    );
    let reader = crate::mailboxes::testing::owning(&handler, "otto").await;
    let walk = json!({"sid": reader, "subject": "thing:alpha", "follow": {"direction": "in"}});
    let walked = served(&handler, "recall", walk).await;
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
