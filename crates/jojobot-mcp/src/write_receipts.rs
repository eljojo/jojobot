//! Receipts for the four ordinary memory writes, before accounting and replay storage.

use rmcp::model::{CallToolRequestParams, CallToolResponse, ContentBlock};
use serde_json::{Map, Value, json};

tokio::task_local! {
    pub(crate) static TOKEN_SAVING: Option<crate::settings::TokenSaving>;
    pub(crate) static SINGLE_WRITE: Option<Call>;
}

pub(crate) fn single_write() -> bool {
    SINGLE_WRITE.try_with(Option::is_some).unwrap_or(false)
}

pub(crate) fn derived_value(key: &str, value: &Value) -> bool {
    SINGLE_WRITE
        .try_with(|call| {
            call.as_ref()
                .is_some_and(|call| call.sent(key) != Some(value))
        })
        .unwrap_or(false)
}

pub(crate) fn saving() -> bool {
    TOKEN_SAVING
        .try_with(|setting| setting.as_ref().is_some_and(|setting| setting.on))
        .unwrap_or(false)
}

/// Apply receipt mode before accounting and notices; lean leaves notices pending.
/// An unreadable setting keeps normal mode and says why.
// TEMPORARY(9.3.6) `q-936-answer-path` off the composer, add_entity/capture/update_fact/update_entity.
pub(crate) fn compact(answered: &mut CallToolResponse) -> bool {
    if !TOKEN_SAVING.try_with(Option::is_some).unwrap_or(false) {
        return false;
    }
    let CallToolResponse::Complete(result) = answered else {
        return false;
    };
    if result.is_error == Some(true) {
        return false;
    }
    let Some(block) = result.content.first_mut() else {
        return false;
    };
    let Some(text) = block.as_text() else {
        return false;
    };
    let Ok(mut body) = serde_json::from_str::<Value>(&text.text) else {
        return false;
    };
    if body["status"] == "blocked" {
        return false;
    }
    let Some(id) = body.get("id").cloned() else {
        return false;
    };
    if !saving() {
        TOKEN_SAVING.with(|setting| {
            if let Some(setting) = setting {
                setting.explain(&mut body);
            }
        });
        *block = ContentBlock::text(body.to_string());
        return false;
    }
    let mut derived = body
        .get("derived")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    if let Some(revision) = body.get("revision") {
        derived.insert("revision".into(), revision.clone());
    }
    let mut lean = json!({"id":id});
    if !derived.is_empty() {
        lean["derived"] = derived.into();
    }
    *block = ContentBlock::text(lean.to_string());
    true
}

#[derive(Clone)]
pub(crate) struct Call {
    verb: String,
    args: Map<String, Value>,
}

impl Call {
    pub(crate) fn from_request(request: &CallToolRequestParams) -> Option<Self> {
        if request
            .arguments
            .as_ref()
            .is_some_and(|args| args.contains_key("entries") || args.contains_key("ticks"))
        {
            return None;
        }
        matches!(
            request.name.as_ref(),
            "add_entity" | "capture" | "update_fact" | "update_entity"
        )
        .then(|| Self {
            verb: request.name.to_string(),
            args: request.arguments.clone().unwrap_or_default(),
        })
    }

    // TEMPORARY(9.3.6) `q-936-answer-path` off the composer, add_entity/capture/update_fact/update_entity.
    pub(crate) fn finish(&self, answered: &mut CallToolResponse) {
        let CallToolResponse::Complete(result) = answered else {
            return;
        };
        if result.is_error == Some(true) {
            return;
        }
        let Some(block) = result.content.first_mut() else {
            return;
        };
        let Some(text) = block.as_text() else {
            return;
        };
        let Ok(mut body) = serde_json::from_str::<Value>(&text.text) else {
            return;
        };
        if body["status"] == "blocked" {
            return;
        }
        let Some(id) = body.get("id").or_else(|| body.get("subject")).cloned() else {
            return;
        };
        let address = body
            .get("address")
            .or_else(|| body.pointer("/first_claim/address"))
            .or_else(|| body.pointer("/claim/address"))
            .cloned();
        body["success"] = true.into();
        body["id"] = id;
        if let Some(address) = address {
            body["address"] = address;
        }
        self.keep_new_information(&mut body);
        for key in ["first_claim", "claim"] {
            if let Some(claim) = body.as_object_mut().and_then(|body| body.remove(key))
                && body.get("how_to_read").is_none()
                && let Some(how) = claim.get("how_to_read")
            {
                body["how_to_read"] = how.clone();
            }
        }
        *block = ContentBlock::text(body.to_string());
    }

    fn sent(&self, key: &str) -> Option<&Value> {
        self.args
            .get("sets")
            .and_then(|bag| bag.get(key))
            .or_else(|| self.args.get("fields").and_then(|bag| bag.get(key)))
            .or_else(|| self.args.get(key))
    }

    fn keep_new_information(&self, body: &mut Value) {
        let mut derived = body
            .as_object_mut()
            .and_then(|body| body.remove("derived"))
            .and_then(|value| value.as_object().cloned())
            .unwrap_or_default();
        for key in ["first_claim", "claim"] {
            if let Some(values) = body[key]["derived"].as_object() {
                derived.extend(values.clone());
            }
        }
        for (argument, returned) in [
            ("name", "name"),
            ("aliases", "alternateName"),
            ("source", "source"),
            ("crm", "crm"),
            ("parent", "parent"),
        ] {
            if let (Some(sent), Some(stored)) = (self.args.get(argument), body.get(returned))
                && sent != stored
            {
                derived.insert(argument.into(), stored.clone());
            }
        }
        // **A parent the server chose is new information too**: the caller sent
        // none, so the check above has nothing to compare, and the placement would
        // be lost with the `parent_defaulted` block.
        if let Some(chosen) = body
            .pointer("/parent_defaulted/parent")
            .filter(|v| v.is_string())
            && !self.args.contains_key("parent")
            && saving()
        {
            derived.insert("parent".into(), chosen.clone());
        }
        if self.verb == "capture" {
            for key in ["provenance", "standing", "recorded_at"] {
                if !self.args.contains_key(key)
                    && let Some(value) = body.get(key)
                {
                    derived.insert(key.into(), value.clone());
                }
            }
        }
        if let Some(differences) = body.get("delta").and_then(Value::as_array) {
            let mut reasons = Vec::new();
            for difference in differences {
                if let (Some(key), Some(stored)) =
                    (difference["field"].as_str(), difference.get("stored"))
                {
                    derived.insert(key.into(), stored.clone());
                }
                if let Some(reason) = difference.get("because").filter(|v| !v.is_null()) {
                    reasons.push(reason.clone());
                }
            }
            if !reasons.is_empty() {
                warnings(body, reasons);
            }
        }
        let words_changed = body["changed"].as_array().is_some_and(|changes| {
            changes.iter().any(|change| {
                change["on"] == body["address"] && change["what"] == crate::changed::WORDS
            })
        });
        if let Some(changes) = body.get("changed").and_then(Value::as_array) {
            let mut grouped: std::collections::BTreeMap<String, Value> =
                std::collections::BTreeMap::new();
            for change in changes {
                let Some(on) = change["on"].as_str() else {
                    continue;
                };
                let group = grouped
                    .entry(on.into())
                    .or_insert_with(|| json!({"on": on}));
                if let Some(key) = change["key"].as_str() {
                    let keys = group
                        .as_object_mut()
                        .expect("a change group")
                        .entry("keys")
                        .or_insert_with(|| json!([]))
                        .as_array_mut()
                        .expect("keys are a list");
                    if !keys.iter().any(|held| held == key) {
                        keys.push(key.into());
                    }
                }
                if !matches!(change["what"].as_str(), Some("key" | "field")) {
                    let what = group
                        .as_object_mut()
                        .expect("a change group")
                        .entry("what")
                        .or_insert_with(|| json!([]))
                        .as_array_mut()
                        .expect("changes are a list");
                    if !what.contains(&change["what"]) {
                        what.push(change["what"].clone());
                    }
                }
            }
            body["changed"] = grouped.into_values().collect::<Vec<_>>().into();
        }
        // A changed value the call did not supply is the result of
        // the write's arithmetic or normalisation, rather than an echo.
        derived.retain(|key, value| self.sent(key) != Some(value));
        if saving() {
            for key in ["dropped_keys", "dropped_keys_note"] {
                if let Some(value) = body.get(key) {
                    derived.insert(key.into(), value.clone());
                }
            }
        }
        if derived.contains_key("due_on") {
            body["falls_due"] = true.into();
        }
        // New words require a label decision only when the caller supplied
        // neither label; edits to other parts merely keep stored state.
        let decided: Vec<_> = if self.verb == "update_fact"
            && words_changed
            && !self.args.contains_key("provenance")
            && !self.args.contains_key("standing")
        {
            ["provenance", "standing"]
                .into_iter()
                .filter_map(|key| body.get(key).cloned().map(|value| (key, value)))
                .collect()
        } else {
            Vec::new()
        };
        trim_record(body);
        for (key, value) in decided {
            body[key] = value;
        }
        for key in ["first_claim", "claim"] {
            if let Some(claim) = body.get_mut(key) {
                trim_record(claim);
            }
        }
        if !derived.is_empty() {
            body["derived"] = derived.into();
        }
    }
}

fn trim_record(body: &mut Value) {
    let Some(map) = body.as_object_mut() else {
        return;
    };
    for key in [
        "name",
        "alternateName",
        "alternateName_elided",
        "alternateName_count",
        "type",
        "source",
        "crm",
        "boot",
        "parent",
        "subject",
        "content",
        "details",
        "content_head",
        "details_head",
        "content_bytes",
        "details_bytes",
        "content_elided",
        "details_elided",
        "fields",
        "sets",
        "fields_count",
        "sets_count",
        "fields_elided",
        "sets_elided",
        "inserted_at",
        "provenance",
        "standing",
        "status",
        "recorded_at",
        "happened_at",
        "happened_through",
        "stale_after",
        "derived_from",
        "refs",
        "stands_for",
        "edge",
        "receipt",
        "postcondition",
        "delta",
        "delta_note",
    ] {
        map.remove(key);
    }
}

/// Keep independent warnings when a write has more than one consequence.
pub(crate) fn warnings(body: &mut Value, lines: impl IntoIterator<Item = Value>) {
    let held = body
        .as_object_mut()
        .expect("a receipt object")
        .entry("warnings")
        .or_insert_with(|| json!([]))
        .as_array_mut()
        .expect("warnings are a list");
    held.extend(lines);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::TEST_SID;
    use crate::memory::testing::{capture_args, capture_ok, ensure};
    use rmcp::model::{ClientCapabilities, ClientInfo, Implementation, ProtocolVersion};

    async fn served(handler: &crate::Jojobot, verb: &str, mut args: Value) -> Value {
        args["sid"] = TEST_SID.into();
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
        let reply = replies.recv().await.expect("a tool response");
        server.waiting().await.expect("the request ends");
        let reply = serde_json::to_value(reply).expect("a JSON response");
        let body: Value = serde_json::from_str(
            reply["result"]["content"][0]["text"]
                .as_str()
                .unwrap_or_else(|| panic!("an answer: {reply}")),
        )
        .expect("an answer body");
        assert_ne!(body["status"], "blocked", "{body}");
        body
    }

    #[tokio::test]
    async fn parentless_placement_is_said_once_in_each_receipt_mode() {
        for lean in [false, true] {
            let handler = crate::harness::handler();
            ensure(&handler, "bot:otto").await;
            served(
                &handler,
                "capture",
                json!({"subject":"bot:otto", "content":"Choose receipt mode",
                    "sets":{"setting_token_saving":if lean { "on" } else { "off" }}}),
            )
            .await;
            let made = served(
                &handler,
                "add_entity",
                json!({"kind":"thing", "handle":"delta", "name":"Delta", "source":"user-named"}),
            )
            .await;
            assert_eq!(made["id"], "thing:delta", "{made}");
            if lean {
                assert_eq!(made["derived"]["parent"], "bot:otto", "{made}");
                assert!(made.get("parent_defaulted").is_none(), "{made}");
            } else {
                assert_eq!(made["parent_defaulted"]["parent"], "bot:otto", "{made}");
                assert!(made["derived"].get("parent").is_none(), "{made}");
            }
            let rooted = served(
                &handler,
                "add_entity",
                json!({"kind":"thing", "handle":"epsilon", "name":"Epsilon",
                    "source":"user-named", "root":true}),
            )
            .await;
            assert_eq!(rooted["id"], "thing:epsilon", "{rooted}");
            // **A thing created at the root has no parent in either receipt mode.** The
            // lean receipt names a chosen parent under `derived` and the full one under
            // `parent_defaulted`, so each mode's own place is asked, as the first thing
            // is: asking only `derived` passes in the full mode whatever was chosen.
            assert!(
                rooted["derived"].get("parent").is_none(),
                "lean {lean}: {rooted}"
            );
            assert!(
                rooted.get("parent_defaulted").is_none(),
                "lean {lean}: {rooted}"
            );
        }
    }

    /// A caller copying a served account learns which keys the server ignored.
    #[tokio::test]
    async fn read_keys_written_back_lean_receipt_names_the_copy() {
        let handler = crate::harness::handler();
        ensure(&handler, "bot:otto").await;
        ensure(&handler, "thing:kettle").await;
        served(
            &handler,
            "update_entity",
            json!({"handle":"thing:kettle", "sets":{"colour":"blue"}}),
        )
        .await;
        let read = served(
            &handler,
            "recall",
            json!({"subject":"thing:kettle", "facts":true}),
        )
        .await;
        let fields = &read["objects"][0]["facts"][0]["fields"];
        assert_eq!(fields["settings_record"], "true", "{read}");
        served(
            &handler,
            "capture",
            json!({"subject":"bot:otto", "content":"Use lean receipts", "sets":{"setting_token_saving":"on"}}),
        )
        .await;
        let copied = served(
            &handler,
            "capture",
            json!({"subject":"thing:kettle", "content":"The kettle is blue", "fields":fields}),
        )
        .await;
        assert_eq!(
            copied["derived"]["dropped_keys"],
            json!(["settings_record"]),
            "{copied}"
        );
        let note = copied["derived"]["dropped_keys_note"]
            .as_str()
            .expect("why the key was dropped");
        assert!(
            !note.is_empty() && !note.contains(['\n', '\r']) && !note.contains("  "),
            "{note}"
        );
        assert!(
            copied.get("success").is_none(),
            "the receipt is lean: {copied}"
        );
        let read = served(
            &handler,
            "recall",
            json!({"subject":"thing:kettle", "facts":true}),
        )
        .await;
        let claim = read["objects"][0]["facts"]
            .as_array()
            .expect("claims")
            .iter()
            .find(|claim| claim["content"] == "The kettle is blue")
            .expect("copied words landed");
        assert!(claim["fields"].get("settings_record").is_none(), "{claim}");
    }

    async fn counter_derivation(lean: bool) {
        let handler = crate::harness::handler();
        ensure(&handler, "person:homer").await;
        served(
            &handler,
            "declare_type",
            json!({
                "name":"donut-counter", "fields":[{"key":"donuts", "holds":"number", "folds":"sum"}]
            }),
        )
        .await;
        served(
            &handler,
            "capture",
            json!({
                "subject":"person:homer", "content":"ate seven donuts", "sets":{"donuts":"7"}
            }),
        )
        .await;
        let second = served(
            &handler,
            "capture",
            json!({
                "subject":"person:homer", "content":"ate two donuts", "sets":{"donuts":"2"}
            }),
        )
        .await;
        if lean {
            capture_ok(
                &handler,
                crate::memory::capture::CaptureArgs {
                    sets: Some([("setting_token_saving".into(), "on".into())].into()),
                    ..capture_args("bot:otto", "Use lean receipts")
                },
            )
            .await;
        }
        let receipt = served(
            &handler,
            "update_fact",
            json!({
                "address":second["address"], "sets":{"donuts":"3"}
            }),
        )
        .await;
        let recalled = served(&handler, "recall", json!({"subject":"person:homer"})).await;
        assert_eq!(
            recalled["objects"][0]["fields"]["donuts"], "12",
            "{recalled}"
        );
        assert_eq!(receipt["derived"]["donuts"], "12", "{receipt}");
        if lean {
            assert!(
                receipt
                    .as_object()
                    .expect("a receipt")
                    .keys()
                    .all(|key| matches!(key.as_str(), "id" | "derived")),
                "{receipt}"
            );
        } else {
            assert_eq!(receipt["success"], true, "{receipt}");
        }
    }

    #[tokio::test]
    async fn normal_receipts_keep_a_counter_total_when_a_claim_echoes_the_input() {
        counter_derivation(false).await;
    }

    #[tokio::test]
    async fn lean_receipts_keep_a_counter_total_when_a_claim_echoes_the_input() {
        counter_derivation(true).await;
    }

    /// The body of the receipt `handler` answers a served `capture` with, or `None`
    /// when the call was refused.
    async fn served_capture_body(handler: crate::Jojobot) -> Option<Value> {
        let request = serde_json::from_value(json!({
            "jsonrpc":"2.0", "id":1, "method":"tools/call",
            "params":{"name":"capture", "arguments":{
                "subject":"person:alpha", "content":"Reads the map", "sid":TEST_SID
            }}
        }))
        .expect("a tool request");
        let (transport, mut replies) =
            rmcp::transport::OneshotTransport::<rmcp::RoleServer>::new(request);
        let mut info = ClientInfo::new(
            ClientCapabilities::default(),
            Implementation::new("receipt-case", "0.0.1"),
        );
        info.protocol_version = ProtocolVersion::V_2024_11_05;
        let server = rmcp::service::serve_directly(handler, transport, Some(info));
        let reply = replies.recv().await.expect("a tool response");
        server.waiting().await.expect("the request ends");
        let reply = serde_json::to_value(reply).expect("a JSON response");
        let text = reply["result"]["content"][0]["text"].as_str()?;
        Some(serde_json::from_str(text).expect("a receipt body"))
    }

    /// **A lean receipt over a State that cannot read the setting says so.** The
    /// setting is read once the write has landed; with the State uncertain from
    /// that one read, the write lands, the receipt is normal and names the setting
    /// as not read. Each count of reads is tried over a store of its own, and a write
    /// refused for a failed guard read is not the case.
    #[tokio::test]
    async fn lean_receipts_explain_an_unreadable_setting_over_the_served_tools() {
        use crate::memory::testing::healthy_and_blind_at;
        let mut explained = false;
        for reads in 0..64 {
            let (healthy, blind) = healthy_and_blind_at(reads);
            ensure(&healthy, "person:alpha").await;
            capture_ok(
                &healthy,
                crate::memory::capture::CaptureArgs {
                    sets: Some([("setting_token_saving".into(), "on".into())].into()),
                    ..capture_args("bot:otto", "Use lean receipts")
                },
            )
            .await;
            if reads == 0 {
                let readable = served_capture_body(healthy.clone())
                    .await
                    .expect("a receipt over a State that answers");
                assert_eq!(readable["id"], "person:alpha", "{readable}");
                assert!(
                    readable
                        .as_object()
                        .expect("a receipt")
                        .keys()
                        .all(|key| matches!(key.as_str(), "id" | "derived")),
                    "{readable}"
                );
            }
            let Some(body) = served_capture_body(blind).await else {
                continue;
            };
            if body["token_saving"]["setting_read"] != false {
                continue;
            }
            assert_eq!(body["id"], "person:alpha", "{body}");
            assert_eq!(body["success"], true, "{body}");
            assert_eq!(body["token_saving"]["mode"], "normal", "{body}");
            let note = body["token_saving"]["note"]
                .as_str()
                .expect("an explanation");
            assert!(!note.is_empty() && !note.contains('\n') && !note.contains("  "));
            explained = true;
            break;
        }
        assert!(
            explained,
            "no count of reads lands the write and leaves only the setting unread"
        );
    }
    /// **A lean receipt replays over a State that cannot read the setting, and a readable State
    /// replays its receipt whole.** A write sent under a request id and sent again answers the
    /// first receipt: over a readable State the lean receipt is the same both times; over a
    /// State that cannot read the setting both answers are normal receipts that name the setting
    /// as not read, and the second says it is a repeat. Each request id writes once.
    /// Judge PORT: lean_receipts_replay_a_faulted_setting_with_a_readable_control.
    /// Sabotage: serve the replay of a request id as a new write, or drop the repeat mark.
    #[tokio::test]
    async fn lean_receipts_replay_an_unreadable_setting_with_a_readable_control() {
        let world = crate::harness::Served::plain();
        let healthy = crate::harness::handler_on(&world).with_requests(world.requests());
        ensure(&healthy, "person:alpha").await;
        capture_ok(
            &healthy,
            crate::memory::capture::CaptureArgs {
                sets: Some([("setting_token_saving".into(), "on".into())].into()),
                ..capture_args("bot:otto", "Use lean receipts")
            },
        )
        .await;
        let blind = healthy
            .clone()
            .with_reads(world.reads.clone().with_read_fault(|read| match read {
                "image_field" => Err(jojobot_domain::memory::MemoryError::Store(
                    "the setting cannot be read".into(),
                )),
                _ => Ok(()),
            }));
        for (readable, handler) in [(true, &healthy), (false, &blind)] {
            let args = json!({
                "request_id":format!("setting-replay-{readable}"),
                "subject":"person:alpha", "content":format!("Reads the map, readable={readable}")
            });
            let first = served(handler, "capture", args.clone()).await;
            let replayed = served(handler, "capture", args).await;
            assert_eq!(replayed["id"], "person:alpha", "{replayed}");
            if readable {
                assert_eq!(first, replayed, "a lean replay preserves its receipt");
                assert!(
                    replayed
                        .as_object()
                        .expect("a receipt")
                        .keys()
                        .all(|key| matches!(key.as_str(), "id" | "derived")),
                    "{replayed}"
                );
            } else {
                for receipt in [&first, &replayed] {
                    assert_eq!(receipt["success"], true, "{receipt}");
                    assert_eq!(receipt["token_saving"]["mode"], "normal", "{receipt}");
                    assert_eq!(receipt["token_saving"]["setting_read"], false, "{receipt}");
                }
                assert_eq!(replayed["repeat"], true, "{replayed}");
            }
        }
        let read = served(
            &healthy,
            "recall",
            json!({"subject":"person:alpha", "facts":true}),
        )
        .await;
        assert_eq!(
            read["objects"][0]["facts"].as_array().map(Vec::len),
            Some(2),
            "each request id writes once: {read}"
        );
    }
}
