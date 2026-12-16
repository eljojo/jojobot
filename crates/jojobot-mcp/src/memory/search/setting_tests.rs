//! The caller's setting selects the answer shape, without a per-call switch.

use super::*;
/// Judge PORT: search_lean_setting_unavailable_image_serves_normal_and_says_why.
/// Sabotage: treat an unavailable setting image as a readable enabled setting.
#[tokio::test]
async fn search_lean_setting_unavailable_image_serves_normal_and_says_why() {
    let mut jojobot = indexed(vec![hit(fact("damper result", None))]);
    let sid = as_bot(&jojobot, "otto");
    set_mode(&jojobot, &sid, "bot:otto", "on").await;
    let faulted = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = faulted.clone();
    jojobot = jojobot
        .clone()
        .with_reads(jojobot.reads.clone().with_read_fault(move |read| {
            if read == "image_field" {
                counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                return Err(jojobot_domain::memory::MemoryError::Store(
                    "setting image unavailable".into(),
                ));
            }
            Ok(())
        }));
    let body = answer(&jojobot, "damper", Some(sid)).await;
    assert_eq!(body["results"].as_array().unwrap().len(), 1, "{body}");
    assert!(body["matching"].is_object(), "{body}");
    assert_eq!(body["token_saving"]["mode"], "normal", "{body}");
    assert_eq!(body["token_saving"]["setting_read"], false, "{body}");
    assert!(body["token_saving"]["note"].is_string(), "{body}");
    assert!(
        faulted.load(std::sync::atomic::Ordering::SeqCst) > 0,
        "search reached the unavailable setting image"
    );
}

#[tokio::test]
async fn a4_strict_search_keeps_core_and_does_not_spend_an_omitted_note() {
    let jojobot = indexed(vec![hit(fact("damper result", None))]);
    let sid = as_bot(&jojobot, "otto");
    set_mode(&jojobot, &sid, "bot:otto", "on").await;
    let strict = answer(&jojobot, "damper", Some(sid.clone())).await;
    assert_eq!(strict["results"].as_array().unwrap().len(), 1, "{strict}");
    assert_eq!(strict["total"], 1, "{strict}");
    assert!(
        strict["left_out"].is_array() || strict["left_out"].is_object(),
        "{strict}"
    );
    assert!(strict["mail"]["note"].is_null(), "{strict}");
    let omitted = &strict["left_out"];
    let recovery = if let Some(items) = omitted.as_array() {
        items
            .iter()
            .find(|item| {
                item["layer"] == "mail"
                    || item["layers"]
                        .as_array()
                        .is_some_and(|layers| layers.iter().any(|layer| layer == "mail"))
            })
            .and_then(|item| item["call"].as_str().or_else(|| item["calls"].as_str()))
            .unwrap_or_else(|| panic!("the omitted mail note names its recovery call: {strict}"))
    } else {
        assert!(
            omitted["layers"]
                .as_array()
                .unwrap()
                .iter()
                .any(|layer| layer == "mail"),
            "{strict}"
        );
        omitted["calls"].as_str().unwrap()
    };
    for identifier in ["capture", "sets", "setting_token_saving=off", "search"] {
        assert!(recovery.contains(identifier), "{recovery}");
    }
    let repeated = answer(&jojobot, "damper", Some(sid.clone())).await;
    assert!(repeated["mail"]["note"].is_null(), "{repeated}");
    let key = crate::teaching::ledger_key(
        crate::teaching::SEARCH_CAVEATS_DOMAIN,
        mail_coverage(&MailExcluded::NotAsked.query(), Coverage::Loaded)["note"]
            .as_str()
            .unwrap(),
    );
    assert!(
        !jojobot
            .teachings
            .has_contact(&jojobot.caller(Some(&sid)).unwrap().unwrap().sid, &key)
            .await
            .unwrap()
    );
    let request = serde_json::from_value(serde_json::json!({
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": "capture", "arguments": {
            "subject": "bot:otto", "content": "Token saving is off",
            "sets": {"setting_token_saving": "off"}, "sid": sid
        }}
    }))
    .expect("a capture request");
    let (transport, mut replies) =
        rmcp::transport::OneshotTransport::<rmcp::RoleServer>::new(request);
    let mut info = rmcp::model::ClientInfo::new(
        rmcp::model::ClientCapabilities::default(),
        rmcp::model::Implementation::new("search-setting-case", "0.0.1"),
    );
    info.protocol_version = rmcp::model::ProtocolVersion::V_2024_11_05;
    let server = rmcp::service::serve_directly(jojobot.clone(), transport, Some(info));
    let reply = replies.recv().await.expect("a capture response");
    server.waiting().await.expect("the capture request ends");
    let reply = serde_json::to_value(reply).expect("a JSON response");
    let changed: serde_json::Value = serde_json::from_str(
        reply["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or_else(|| panic!("a capture receipt: {reply}")),
    )
    .expect("a capture receipt body");
    assert_eq!(changed["success"], true, "{changed}");
    let normal = answer(&jojobot, "damper", Some(sid)).await;
    assert!(normal["mail"]["note"].is_string(), "{normal}");
}

/// The layer and recovery call of every layer the answer left out. A plain
/// string in the account is an exclusion of the question, not an omitted layer.
fn omissions(body: &serde_json::Value) -> Vec<(String, String)> {
    let entries = match &body["left_out"] {
        serde_json::Value::Array(entries) => entries.clone(),
        entry => vec![entry.clone()],
    };
    entries
        .iter()
        .filter(|entry| entry.is_object())
        .flat_map(|entry| {
            let call = entry["call"]
                .as_str()
                .or_else(|| entry["calls"].as_str())
                .unwrap_or_else(|| panic!("an omission names its call: {body}"));
            let layers = entry["layers"]
                .as_array()
                .cloned()
                .unwrap_or_else(|| vec![entry["layer"].clone()]);
            layers.into_iter().map(move |layer| {
                let layer = layer.as_str().expect("a layer name").to_string();
                (layer, call.to_string())
            })
        })
        .collect()
}

#[tokio::test]
async fn a4_strict_search_names_the_setting_write_for_every_omitted_note() {
    let jojobot = indexed(vec![hit(fact("damper result", None))]);
    let sid = as_bot(&jojobot, "otto");
    set_mode(&jojobot, &sid, "bot:otto", "on").await;
    let strict = answer(&jojobot, "damper", Some(sid)).await;
    assert_recovery_writes_the_setting(&strict, &["matching", "claims_note"]);
}

#[tokio::test]
async fn a_normal_search_that_omits_a_note_names_search_alone() {
    let jojobot = indexed(vec![hit(fact("damper result", None))]);
    let whole = searched_under(&jojobot, jojobot_domain::text::ANSWER_CEILING).await;
    // Normal mode, with the ceiling lowered until the page leaves no room for
    // the mail note.
    let mut ceiling = crate::answer::served_len(&whole);
    let body = loop {
        ceiling = ceiling
            .checked_sub(20)
            .expect("a ceiling omits the mail note");
        let body = searched_under(&jojobot, ceiling).await;
        if omissions(&body).iter().any(|(layer, _)| layer == "mail") {
            break body;
        }
    };
    for (layer, call) in &omissions(&body) {
        assert_eq!(call, "search", "{layer}: {body}");
    }
}

/// **Each named note was left out under token saving, and every omission names
/// the setting write.** The wrong layers are listed together.
fn assert_recovery_writes_the_setting(body: &serde_json::Value, notes: &[&str]) {
    let omitted = omissions(body);
    for note in notes {
        assert!(
            omitted.iter().any(|(layer, _)| layer == note),
            "{note} is not among the omissions: {body}"
        );
    }
    let wrong: Vec<_> = omitted
        .iter()
        .filter(|(_, call)| !call.contains("setting_token_saving=off"))
        .map(|(layer, _)| layer)
        .collect();
    assert!(wrong.is_empty(), "{wrong:?}: {body}");
}

/// An empty search under a type has three notes a search with a hit never has.
#[tokio::test]
async fn a4_strict_empty_typed_search_names_the_setting_write_for_its_notes() {
    use jojobot_domain::memory::types::{DeclaredType, Field, ValueType};
    let jojobot = indexed(vec![]);
    let sid = as_bot(&jojobot, "otto");
    set_mode(&jojobot, &sid, "bot:otto", "on").await;
    jojobot
        .writes
        .declare_type(
            DeclaredType::new(
                "roster",
                vec![Field::new("shift_lead", ValueType::Reference)],
            ),
            None,
        )
        .await
        .expect("the caller's own declaration lands");
    jojobot
        .writes
        .declare_type(
            DeclaredType::shipped("roster", vec![Field::new("starts", ValueType::Date)]),
            None,
        )
        .await
        .expect("the software's own write replaces a caller's");
    let body = answer_args(
        &jojobot,
        SearchArgs {
            answers_type: Some("roster".into()),
            sid: Some(sid),
            ..search_args()
        },
    )
    .await;
    assert_recovery_writes_the_setting(
        &body,
        &["type_displaced_answers", "empty_type_note", "searched"],
    );
}

/// A hit on a section of a document carries the note that says how to read it.
#[tokio::test]
async fn a4_strict_document_hit_names_the_setting_write_for_its_note() {
    use jojobot_domain::memory::document;
    let section = document::split("# Damper\n\nThe damper stays open.\n")
        .unwrap()
        .remove(0);
    let home = EntityId("document:alpha".into());
    let mut record = fact(&section.first_line, Some(section.body.clone()));
    record.home = home.clone();
    record.subject = home.clone();
    record.fields = document::record_fields(&section, "V");
    let jojobot = indexed_on(vec![hit(record)], home);
    let sid = as_bot(&jojobot, "otto");
    set_mode(&jojobot, &sid, "bot:otto", "on").await;
    let body = answer(&jojobot, "damper", Some(sid)).await;
    assert_recovery_writes_the_setting(&body, &["read_the_document"]);
}

/// One anonymous search in normal mode, served under `ceiling`.
async fn searched_under(jojobot: &Jojobot, ceiling: usize) -> serde_json::Value {
    let budget = crate::answer::compose::Budget {
        ceiling,
        ..crate::answer::compose::Budget::of_setting(false)
    };
    let body = crate::settings::CALL_BUDGET
        .scope(crate::settings::TokenSaving::with_budget(budget), async {
            let answer = jojobot
                .search(Parameters(SearchArgs {
                    query: Some("damper".into()),
                    ..search_args()
                }))
                .await
                .expect("search ok");
            jojobot
                .finish_answer(answer, &jojobot.call_context(None, "search", false))
                .await
        })
        .await;
    let crate::CallToolResponse::Complete(body) = body else {
        panic!("a complete search answer")
    };
    json_of(&body)
}

pub(super) async fn set_mode(jojobot: &Jojobot, _sid: &str, bot: &str, value: &str) {
    ensure(jojobot, bot).await;
    // Seed the setting without teaching the searching session through a write receipt.
    jojobot
        .writes
        .capture(jojobot_domain::memory::testing::contract::state(
            jojobot_domain::memory::NewFact {
                fields: [("setting_token_saving".into(), value.into())].into(),
                ..jojobot_domain::memory::NewFact::about(
                    EntityId(bot.into()),
                    "Token saving for this bot",
                    jiff::civil::date(2026, 7, 1),
                )
            },
        ))
        .await
        .unwrap()
        .written()
        .unwrap();
}

#[tokio::test]
async fn search_lean_setting_on_tightens_layers_and_off_keeps_unspent_notes() {
    let jojobot = indexed(vec![hit(fact("damper result", None))]);
    let sid = as_bot(&jojobot, "otto");
    set_mode(&jojobot, &sid, "bot:otto", "on").await;
    let lean = answer(&jojobot, "damper", Some(sid.clone())).await;
    assert!(lean["total"].is_number(), "{lean}");
    assert!(
        lean["left_out"].is_array() || lean["left_out"].is_object(),
        "{lean}"
    );
    assert_eq!(lean["results"].as_array().unwrap().len(), 1, "{lean}");
    set_mode(&jojobot, &sid, "bot:otto", "off").await;
    let normal = answer(&jojobot, "damper", Some(sid)).await;
    assert!(normal["matching"].is_object(), "{normal}");
    assert!(
        normal["mail"]["note"].is_string(),
        "the lean call spent no note: {normal}"
    );
    assert_eq!(normal["results"], lean["results"]);
}

#[tokio::test]
async fn search_lean_setting_belongs_to_the_calling_bot_and_defaults_off() {
    let jojobot = indexed(vec![hit(fact("damper result", None))]);
    let otto = as_bot(&jojobot, "otto");
    let gamma = as_bot(&jojobot, "gamma");
    set_mode(&jojobot, &gamma, "bot:gamma", "on").await;
    let normal = answer(&jojobot, "damper", Some(otto)).await;
    assert!(normal["matching"].is_object(), "{normal}");
    let anonymous = answer(&jojobot, "damper", None).await;
    assert!(anonymous["matching"].is_object(), "{anonymous}");
    let lean = answer(&jojobot, "damper", Some(gamma)).await;
    assert!(lean["total"].is_number(), "{lean}");
    assert!(
        lean["left_out"].is_array() || lean["left_out"].is_object(),
        "{lean}"
    );
}

#[test]
fn search_lean_setting_replaces_the_published_argument_and_refuses_it() {
    let jojobot = handler();
    let tools = Jojobot::tool_router().list_all();
    let search = tools.iter().find(|tool| tool.name == "search").unwrap();
    assert!(
        search.input_schema["properties"]
            .get("token_saving")
            .is_none()
    );
    let request = rmcp::model::CallToolRequestParams::new("search".to_string()).with_arguments(
        serde_json::json!({"query": "damper", "token_saving": true})
            .as_object()
            .unwrap()
            .clone(),
    );
    let refused = json_of(
        &jojobot
            .unimplemented_arguments(&request)
            .expect("the old argument is unknown"),
    );
    assert_eq!(refused["status"], "blocked");
    assert!(
        refused["how_to_proceed"]
            .as_str()
            .unwrap()
            .contains("token_saving")
    );
}
