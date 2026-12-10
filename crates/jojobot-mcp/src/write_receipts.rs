//! Native answer selection before accounting and replay storage.

use rmcp::model::CallToolRequestParams;
use serde_json::{Map, Value, json};
use std::sync::{Arc, Mutex};

use crate::answer::compose::{Layer, Tier};
use crate::memory::receipt_owner::{CaptureSelection, TeachingSelection};

tokio::task_local! {
    pub(crate) static SINGLE_WRITE: Option<Call>;
}

pub(crate) fn single_write() -> bool {
    SINGLE_WRITE
        .try_with(|call| call.as_ref().is_some_and(|call| call.memory_write))
        .unwrap_or(false)
}

/// Run a write that the call in flight reads for its status only, such as the
/// mark an archive makes. Nobody is served its answer, so it hands the call no
/// layers and records no teaching.
pub(crate) async fn unserved<F: std::future::Future>(write: F) -> F::Output {
    let held = crate::teaching::BATCH_SPENDS.scope(Arc::default(), write);
    SINGLE_WRITE.scope(None, held).await
}

#[cfg(test)]
pub(crate) fn active() -> bool {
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

/// Retain the native answer and normalize only ordinary memory-write receipts.
pub(crate) fn native_receipt(body: &Value) -> std::borrow::Cow<'_, Value> {
    SINGLE_WRITE
        .try_with(|call| match call {
            Some(call) if !call.delivered() => {
                let mut body = body.clone();
                if call.memory_write {
                    call.finish_body(&mut body);
                }
                let mut pending = call.pending.lock().expect("a write receipt is poisoned");
                if call.memory_write && body["success"] == true {
                    pending.layers.extend(receipt_layers(&mut body));
                }
                pending.body = Some(body.clone());
                std::borrow::Cow::Owned(body)
            }
            _ => std::borrow::Cow::Borrowed(body),
        })
        .unwrap_or(std::borrow::Cow::Borrowed(body))
}

#[derive(Clone)]
pub(crate) struct Call {
    verb: String,
    args: Map<String, Value>,
    memory_write: bool,
    spends: Arc<Mutex<Vec<String>>>,
    pending: Arc<Mutex<Pending>>,
}

#[derive(Default)]
struct Pending {
    body: Option<Value>,
    capture: Option<CaptureSelection>,
    selection: Option<TeachingSelection>,
    layers: Vec<Layer>,
    delivered: bool,
    caller: Option<crate::caller::Caller>,
}

pub(crate) fn defer_selection(selection: TeachingSelection) -> bool {
    SINGLE_WRITE
        .try_with(|call| {
            let Some(call) = call else { return false };
            call.pending
                .lock()
                .expect("a write receipt is poisoned")
                .selection = Some(selection);
            true
        })
        .unwrap_or(false)
}

pub(crate) fn defer_capture(receipt: CaptureSelection) {
    SINGLE_WRITE.with(|call| {
        call.as_ref()
            .expect("a declared memory write")
            .pending
            .lock()
            .expect("a write receipt is poisoned")
            .capture = Some(receipt);
    });
}

pub(crate) fn defer_possible(possible: crate::memory::possible_subject::PossibleSubject) {
    SINGLE_WRITE.with(|call| {
        call.as_ref()
            .expect("a declared memory write")
            .pending
            .lock()
            .expect("a write receipt is poisoned")
            .capture
            .get_or_insert_with(|| CaptureSelection::core(Value::Null))
            .set_possible(possible);
    });
}

/// Hand a single write the layers its last composition serves. Outside one
/// there are none to hand.
pub(crate) fn defer_layers(layers: Vec<Layer>) {
    let _ = SINGLE_WRITE.try_with(|call| {
        if let Some(call) = call {
            call.add_layers(layers);
        }
    });
}

pub(crate) fn defer_layer(layer: &Layer, caller: Option<&crate::caller::Caller>) -> bool {
    if layer.domain.is_none() {
        return false;
    }
    SINGLE_WRITE
        .try_with(|call| {
            let Some(call) = call else { return false };
            let mut pending = call.pending.lock().expect("a write receipt is poisoned");
            if let Some(caller) = caller {
                pending.caller = Some(caller.clone());
            }
            pending.layers.push(layer.clone());
            true
        })
        .unwrap_or(false)
}

pub(crate) fn teaching(body: &mut Value, domain: &'static str, text: &str) {
    let layer = crate::answer::teaching_layer(domain, Tier::Medium, "recall", text)
        .taught_once(domain)
        .outside_the_budget();
    if !defer_layer(&layer, None) {
        crate::answer::note_teaching(body, text);
    }
}

impl crate::Jojobot {
    pub(crate) async fn select_call_answer(
        &self,
        answered: &mut crate::CallToolResponse,
        sid: Option<&str>,
    ) {
        let crate::CallToolResponse::Complete(result) = answered else {
            return;
        };
        let Some(call) = SINGLE_WRITE.try_with(Clone::clone).ok().flatten() else {
            return;
        };
        let in_flight = self.in_flight_candidate(result, sid).await;
        let Some((selection, selected_caller)) = call.take_selection(in_flight) else {
            return;
        };
        let mut selection = selection.with_status(self.status_bar_candidate(sid).await);
        let caller = selected_caller.or_else(|| self.caller(sid).ok().flatten());
        let body = if let Some(caller) = caller {
            let marks = crate::held::take_marks(result);
            let receipt = if let Some(candidates) = selection.candidates() {
                let (finish, receipt) = self
                    .sample_held_changed(&candidates, caller.sid.as_str(), marks)
                    .await
                    .finish();
                selection = selection.with_finish(finish);
                Some(receipt)
            } else {
                None
            };
            let body = self.deliver_teaching_selection(selection, &caller).await;
            if let Some(receipt) = receipt {
                receipt
                    .lock()
                    .expect("a held delivery is poisoned")
                    .take()
                    .expect("the final finish retains its delivery")
                    .acknowledge(self, caller.sid.as_str());
            }
            body
        } else {
            selection.untracked()
        };
        if matches!(call.verb.as_str(), "recall" | "list_entities" | "search")
            && let Ok(Some(caller)) = self.caller(sid)
        {
            self.registry.note_shown(caller.sid.as_str(), &body);
        }
        result.content = vec![rmcp::model::ContentBlock::text(body.to_string())];
    }
}

fn receipt_layers(body: &mut Value) -> Vec<Layer> {
    use crate::answer::compose::Kind;
    let mut layers = Vec::new();
    // This nested explanation preceded the root key in the old ledger walk.
    if let Some(map) = body
        .get_mut("changed_left_out")
        .and_then(Value::as_object_mut)
        && map.get("how_to_read").is_some_and(Value::is_string)
        && let Some(how) = map.remove("how_to_read")
    {
        layers.push(
            Layer::new(
                "changed_left_out",
                Kind::Note,
                Tier::Medium,
                "recall",
                json!({"how_to_read": how}),
            )
            .merged()
            .taught_once("receipt-note:how_to_read")
            .outside_the_budget(),
        );
    }
    for key in ["changed_note", "how_to_read", "revision_note", "stale_note"] {
        if body.get(key).is_some_and(Value::is_string)
            && let Some(note) = body.as_object_mut().and_then(|body| body.remove(key))
        {
            layers.push(
                Layer::new(key, Kind::Note, Tier::Medium, "recall", note)
                    .taught_once(format!("receipt-note:{key}"))
                    .outside_the_budget(),
            );
        }
    }
    layers
}

impl Call {
    pub(crate) fn from_request(request: &CallToolRequestParams) -> Option<Self> {
        // A list of handles marks several things, each through the single verb.
        // As one write, every mark would hand its layers to the one answer.
        let bulk = request.arguments.as_ref().is_some_and(|args| {
            args.contains_key("entries")
                || args.contains_key("ticks")
                || args
                    .get("handle")
                    .and_then(Value::as_str)
                    .is_some_and(|handle| handle.contains(','))
        });
        let memory_write = !bulk
            && matches!(
                request.name.as_ref(),
                "add_entity" | "capture" | "update_fact" | "update_entity"
            );
        Some(Self {
            verb: request.name.to_string(),
            args: request.arguments.clone().unwrap_or_default(),
            memory_write,
            spends: Arc::default(),
            pending: Arc::default(),
        })
    }

    pub(crate) fn spends(&self) -> Arc<Mutex<Vec<String>>> {
        self.spends.clone()
    }

    fn delivered(&self) -> bool {
        self.pending
            .lock()
            .expect("a write receipt is poisoned")
            .delivered
    }

    pub(crate) fn add_layers(&self, layers: Vec<Layer>) {
        self.pending
            .lock()
            .expect("a write receipt is poisoned")
            .layers
            .extend(layers);
    }

    pub(crate) fn take_selection(
        &self,
        in_flight: Option<crate::orientation::in_flight::InFlight>,
    ) -> Option<(TeachingSelection, Option<crate::caller::Caller>)> {
        let mut pending = self.pending.lock().expect("a write receipt is poisoned");
        let body = pending.body.take()?;
        let layers = std::mem::take(&mut pending.layers);
        let selection = if let Some(in_flight) = in_flight {
            TeachingSelection::answer(in_flight.answer(body)).with_layers(layers)
        } else if let Some(selection) = pending.selection.take() {
            selection.with_layers(layers)
        } else if self.memory_write && body["success"] == true {
            let mut receipt = pending
                .capture
                .take()
                .unwrap_or_else(|| CaptureSelection::core(body.clone()));
            receipt.set_body(body);
            receipt.add_layers(layers);
            receipt.into_selection()
        } else {
            TeachingSelection::core(body).with_layers(layers)
        };
        pending.delivered = true;
        Some((selection, pending.caller.take()))
    }

    fn finish_body(&self, body: &mut Value) {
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
        self.keep_new_information(body);
        body.as_object_mut()
            .expect("a write receipt")
            .remove("parent_defaulted");
        for key in ["first_claim", "claim"] {
            if let Some(claim) = body.as_object_mut().and_then(|body| body.remove(key))
                && body.get("how_to_read").is_none()
                && let Some(how) = claim.get("how_to_read")
            {
                body["how_to_read"] = how.clone();
            }
        }
        let _ = crate::settings::CALL_BUDGET
            .try_with(|setting| crate::answer::write_legacy_layers(body, setting.explain_layers()));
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
        for key in ["dropped_keys", "dropped_keys_note", "revision"] {
            if let Some(value) = body.get(key) {
                derived.insert(key.into(), value.clone());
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
mod note_layer_tests;
#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::TEST_SID;
    use crate::memory::testing::{capture_args, capture_ok, ensure};
    use rmcp::model::{ClientCapabilities, ClientInfo, Implementation, ProtocolVersion};

    async fn served(handler: &crate::Jojobot, verb: &str, mut args: Value) -> Value {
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
        use rmcp::handler::server::wrapper::Parameters;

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
            .await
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
        let request = serde_json::from_value(json!({
            "name": "archive_entity", "arguments": args,
        }))
        .unwrap();
        let body = SINGLE_WRITE
            .scope(Call::from_request(&request), async {
                let result = handler
                    .archive_entity(Parameters(serde_json::from_value(args).unwrap()))
                    .await
                    .unwrap();
                let candidates = json_of(&result);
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
                let mut answered = result.into();
                crate::held::mark_call(&mut answered, "archive_entity", false);
                handler.finish(&mut answered, Some(&reader), false).await;
                let crate::CallToolResponse::Complete(result) = answered else {
                    panic!("the archive completes");
                };
                json_of(&result)
            })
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
            .await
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
            .await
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
                            .unwrap_or_else(|| panic!(
                                "zero-layer account names its layers: {body}"
                            ))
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
        use rmcp::handler::server::wrapper::Parameters;
        let request = serde_json::from_value(json!({"name": "recall", "arguments": args})).unwrap();
        SINGLE_WRITE
            .scope(Call::from_request(&request), async {
                CALL_BUDGET
                    .scope(TokenSaving::with_budget(budget), async {
                        let mut answered = handler
                            .recall(Parameters(serde_json::from_value(args.clone()).unwrap()))
                            .await
                            .unwrap()
                            .into();
                        handler
                            .finish(&mut answered, args["sid"].as_str(), false)
                            .await;
                        let crate::CallToolResponse::Complete(result) = answered else {
                            panic!("recall completes");
                        };
                        json_of(&result)
                    })
                    .await
            })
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
            served(&handler, "capture", json!({
                "sid": reader, "subject": "person:ralph",
                "content": format!("{part} holds the rack. {}", "The part is ready. ".repeat(30)),
                "fields": {"purpose": "rack"},
            })).await;
        }
        let args = json!({"sid": reader, "subject": "person:ralph", "facts": true,
            "keys": ["purpose"], "reship": true});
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
        use rmcp::handler::server::wrapper::Parameters;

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
            let request = serde_json::from_value(json!({
                "name": "read_document", "arguments": args,
            }))
            .unwrap();
            let body = SINGLE_WRITE
                .scope(Call::from_request(&request), async {
                    CALL_BUDGET
                        .scope(
                            TokenSaving::with_budget(Budget {
                                layers: 0,
                                ceiling: 1,
                            }),
                            async {
                                let result = handler
                                    .read_document(Parameters(
                                        serde_json::from_value(args).unwrap(),
                                    ))
                                    .await
                                    .unwrap();
                                let candidates = json_of(&result);
                                assert_eq!(
                                    candidates["addresses"],
                                    json!(&addresses[offset..]),
                                    "native document candidates: {candidates}"
                                );
                                assert_eq!(candidates["markdown"], parts[offset..].concat());
                                assert!(candidates.get("over_budget").is_none(), "{candidates}");
                                let mut answered = result.into();
                                crate::held::mark_call(&mut answered, "read_document", false);
                                handler.finish(&mut answered, Some(&reader), false).await;
                                let crate::CallToolResponse::Complete(result) = answered else {
                                    panic!("the document completes");
                                };
                                json_of(&result)
                            },
                        )
                        .await
                })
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
        use rmcp::handler::server::wrapper::Parameters;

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
        let request = serde_json::from_value(json!({
            "name": "mark_processed", "arguments": args,
        }))
        .unwrap();
        let body = SINGLE_WRITE
            .scope(Call::from_request(&request), async {
                CALL_BUDGET
                    .scope(
                        TokenSaving::with_budget(Budget {
                            layers: 0,
                            ceiling: 1,
                        }),
                        async {
                            let result = handler
                                .mark_processed(Parameters(serde_json::from_value(args).unwrap()))
                                .await
                                .unwrap();
                            let candidates = json_of(&result);
                            if batch {
                                assert_eq!(candidates["processed"], 2, "{candidates}");
                            } else {
                                assert_eq!(candidates["state"], "processed", "{candidates}");
                            }
                            assert!(
                                candidates.get("over_budget").is_none(),
                                "native retirement candidates: {candidates}"
                            );
                            let mut answered = result.into();
                            crate::held::mark_call(&mut answered, "mark_processed", false);
                            handler.finish(&mut answered, Some(&reader), false).await;
                            let crate::CallToolResponse::Complete(result) = answered else {
                                panic!("the retirement completes");
                            };
                            json_of(&result)
                        },
                    )
                    .await
            })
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
        use rmcp::handler::server::wrapper::Parameters;

        let (handler, _) = mailbox_world();
        let reader = owning(&handler, "otto").await;
        let args = json!({"sid": reader, "counts_only": true});
        let request = serde_json::from_value(json!({
            "name": "read_mailbox", "arguments": args,
        }))
        .unwrap();
        let body = SINGLE_WRITE
            .scope(Call::from_request(&request), async {
                CALL_BUDGET
                    .scope(
                        TokenSaving::with_budget(Budget {
                            layers: 0,
                            ceiling: 1,
                        }),
                        async {
                            let result = handler
                                .read_mailbox(Parameters(serde_json::from_value(args).unwrap()))
                                .await
                                .unwrap();
                            let candidates = json_of(&result);
                            assert_eq!(candidates["counts"]["new"], 0, "{candidates}");
                            assert!(
                                candidates.get("over_budget").is_none(),
                                "native poll candidates: {candidates}"
                            );
                            let mut answered = result.into();
                            crate::held::mark_call(&mut answered, "read_mailbox", false);
                            handler.finish(&mut answered, Some(&reader), false).await;
                            let crate::CallToolResponse::Complete(result) = answered else {
                                panic!("the poll completes");
                            };
                            json_of(&result)
                        },
                    )
                    .await
            })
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
        use rmcp::handler::server::wrapper::Parameters;

        async fn recall(
            handler: &crate::Jojobot,
            reader: &str,
            budget: Budget,
            reship: bool,
        ) -> Value {
            let args = json!({"sid": reader, "kind": "thing", "reship": reship});
            let request = serde_json::from_value(json!({
                "name": "recall", "arguments": args,
            }))
            .unwrap();
            SINGLE_WRITE
                .scope(Call::from_request(&request), async {
                    CALL_BUDGET
                        .scope(TokenSaving::with_budget(budget), async {
                            let mut answered = handler
                                .recall(Parameters(serde_json::from_value(args).unwrap()))
                                .await
                                .unwrap()
                                .into();
                            crate::held::mark_call(&mut answered, "recall", reship);
                            handler.finish(&mut answered, Some(reader), false).await;
                            let crate::CallToolResponse::Complete(result) = answered else {
                                panic!("the recall completes");
                            };
                            json_of(&result)
                        })
                        .await
                })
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
        use rmcp::handler::server::wrapper::Parameters;

        for width in [64, 65] {
            let handler = crate::harness::handler();
            let sid = writing_as(&handler);
            let prefix = "contract-";
            let slug = format!("{prefix}{}", "a".repeat(width - prefix.len()));
            let target = format!("thing:{slug}");
            let result = if rename {
                ensure(&handler, "thing:alpha").await;
                handler
                    .rename_entity(Parameters(
                        serde_json::from_value(json!({
                            "sid": sid, "handle": "thing:alpha", "to": target,
                        }))
                        .unwrap(),
                    ))
                    .await
                    .unwrap()
            } else {
                handler
                    .add_entity(Parameters(
                        serde_json::from_value(json!({
                            "sid": sid, "kind": "thing", "handle": slug,
                            "name": "Alpha", "source": "fixture",
                        }))
                        .unwrap(),
                    ))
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
                assert!(handler.reads.scan_entity(&id).await.unwrap().is_none());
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
        use rmcp::handler::server::wrapper::Parameters;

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
            .read_mailbox(Parameters(
                serde_json::from_value(json!({
                    "sid": reader,
                }))
                .unwrap(),
            ))
            .await
            .unwrap();
        assert_eq!(json_of(&delivered)["count"], 20);
        send(&handler, &caller, &author, "beta").await;
        let bar = handler.status_bar_candidate(Some(&reader)).await;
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
        use rmcp::handler::server::wrapper::Parameters;

        let (handler, _) = mailbox_world();
        let writer = owning(&handler, "gamma").await;
        let reader = owning(&handler, "otto").await;
        let mut addresses = Vec::new();
        for slug in ["alpha", "beta"] {
            let made = served(&handler, "add_entity", json!({
                "sid": writer, "kind": "thing", "handle": slug, "name": slug, "source": "fixture",
            })).await;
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
        let request = serde_json::from_value(json!({"name": "recall", "arguments": args})).unwrap();
        let body = SINGLE_WRITE
            .scope(Call::from_request(&request), async {
                CALL_BUDGET
                    .scope(
                        TokenSaving::with_budget(Budget {
                            layers: 0,
                            ceiling: 1,
                        }),
                        async {
                            let result = handler
                                .recall(Parameters(serde_json::from_value(args).unwrap()))
                                .await
                                .unwrap();
                            let candidates = json_of(&result);
                            assert_eq!(
                                candidates["records"].as_array().map(Vec::len),
                                Some(2),
                                "{candidates}"
                            );
                            let mut answered = result.into();
                            crate::held::mark_call(&mut answered, "recall", true);
                            handler.finish(&mut answered, Some(&reader), false).await;
                            let crate::CallToolResponse::Complete(result) = answered else {
                                panic!("the records delivery completes");
                            };
                            json_of(&result)
                        },
                    )
                    .await
            })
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
        use rmcp::handler::server::wrapper::Parameters;

        let (mut handler, world) = mailbox_world();
        let reader = owning(&handler, "otto").await;
        let mut addresses = std::collections::BTreeSet::new();
        for subject in ["thing:alpha", "thing:beta"] {
            ensure(&handler, subject).await;
            let claim = capture_ok(
                &handler,
                crate::CaptureArgs {
                    sid: Some(reader.clone()),
                    ..capture_args(subject, &format!("kiln {}", "x".repeat(400)))
                },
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
        let request = serde_json::from_value(json!({
            "name": "search", "arguments": args,
        }))
        .unwrap();
        let body = SINGLE_WRITE
            .scope(Call::from_request(&request), async {
                CALL_BUDGET
                    .scope(
                        TokenSaving::with_budget(Budget {
                            layers: 0,
                            ceiling: 1,
                        }),
                        async {
                            let result = handler
                                .search(Parameters(serde_json::from_value(args).unwrap()))
                                .await
                                .unwrap();
                            let candidates = json_of(&result);
                            assert_eq!(
                                candidates["results"].as_array().map(Vec::len),
                                Some(2),
                                "native search candidates: {candidates}"
                            );
                            assert!(candidates.get("over_budget").is_none(), "{candidates}");
                            let mut answered = result.into();
                            crate::held::mark_call(&mut answered, "search", true);
                            handler.finish(&mut answered, Some(&reader), false).await;
                            let crate::CallToolResponse::Complete(result) = answered else {
                                panic!("the search completes");
                            };
                            json_of(&result)
                        },
                    )
                    .await
            })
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
        use rmcp::handler::server::wrapper::Parameters;

        async fn inventory(
            handler: &crate::Jojobot,
            reader: &str,
            budget: Budget,
            reship: bool,
        ) -> Value {
            let args = json!({"sid": reader, "kind": "thing", "reship": reship});
            let request = serde_json::from_value(json!({
                "name": "list_entities", "arguments": args,
            }))
            .unwrap();
            SINGLE_WRITE
                .scope(Call::from_request(&request), async {
                    CALL_BUDGET
                        .scope(TokenSaving::with_budget(budget), async {
                            let mut answered = handler
                                .list_entities(Parameters(serde_json::from_value(args).unwrap()))
                                .await
                                .unwrap()
                                .into();
                            crate::held::mark_call(&mut answered, "list_entities", reship);
                            handler.finish(&mut answered, Some(reader), false).await;
                            let crate::CallToolResponse::Complete(result) = answered else {
                                panic!("the inventory completes");
                            };
                            json_of(&result)
                        })
                        .await
                })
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
        use rmcp::handler::server::wrapper::Parameters;

        let (mut handler, world) = mailbox_world();
        let reader = owning(&handler, "otto").await;
        let recipient = owning(&handler, "gamma").await;
        let sent = send(&handler, "gamma", "otto", "an errand").await;
        let id = sent["id"].as_str().unwrap();
        served(&handler, "list_sent", json!({"sid": reader})).await;
        let processed = handler
            .mark_processed(Parameters(
                serde_json::from_value(json!({"sid": recipient, "message_id": id})).unwrap(),
            ))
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
                jojobot_adapters::teaching_log::LoggedTeachings::open(
                    Arc::new(jojobot_domain::log::testing::InMemoryLog::default()),
                    &[],
                )
                .await
                .unwrap()
                .with_writer(world.writer()),
            ),
        ));
        handler.teachings = teachings.clone();
        let mail_reads = crate::mailboxes::testing::MailFaults::over(&world);
        handler.mailboxes = crate::mailboxes::testing::mail_with_faults(&world, mail_reads.clone());
        let args = json!({"sid": reader, "counts_only": true});
        let request = serde_json::from_value(json!({
            "name": "read_mailbox", "arguments": args,
        }))
        .unwrap();
        let body = SINGLE_WRITE
            .scope(Call::from_request(&request), async {
                let mut answered = handler
                    .read_mailbox(Parameters(serde_json::from_value(args).unwrap()))
                    .await
                    .unwrap()
                    .into();
                let before = mail_reads.reads();
                CALL_BUDGET
                    .scope(
                        TokenSaving::with_budget(Budget {
                            layers: 0,
                            ceiling: 1,
                        }),
                        handler.finish(&mut answered, Some(&reader), false),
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
            })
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
        use rmcp::handler::server::wrapper::Parameters;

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
            jojobot_adapters::teaching_log::LoggedTeachings::open(
                Arc::new(jojobot_domain::log::testing::InMemoryLog::default()),
                &[],
            )
            .await
            .unwrap()
            .with_writer(world.writer()),
        );
        let args = json!({"sid": reader});
        let request = serde_json::from_value(json!({
            "name": "read_mailbox", "arguments": args,
        }))
        .unwrap();
        let body = SINGLE_WRITE
            .scope(Call::from_request(&request), async {
                let result = handler
                    .read_mailbox(Parameters(serde_json::from_value(args).unwrap()))
                    .await
                    .unwrap();
                let candidates = json_of(&result);
                assert_eq!(candidates["messages"].as_array().map(Vec::len), Some(2));
                let mut answered = result.into();
                CALL_BUDGET
                    .scope(
                        TokenSaving::with_budget(Budget {
                            layers: 0,
                            ceiling: 1,
                        }),
                        handler.finish(&mut answered, Some(&reader), false),
                    )
                    .await;
                let crate::CallToolResponse::Complete(result) = answered else {
                    panic!("the delivery completes");
                };
                json_of(&result)
            })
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
                jojobot_adapters::teaching_log::LoggedTeachings::open(
                    Arc::new(jojobot_domain::log::testing::InMemoryLog::default()),
                    &[],
                )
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
        use rmcp::handler::server::wrapper::Parameters;

        let (mut handler, world) = mailbox_world();
        let author = owning(&handler, "otto").await;
        let owner = owning(&handler, "gamma").await;
        let sent = send(&handler, "gamma", "otto", "alpha").await;
        let reader = if peek { author } else { owner };
        let teachings = Arc::new(jojobot_adapters::counted_rails::CountedTeachings::new(
            Arc::new(
                jojobot_adapters::teaching_log::LoggedTeachings::open(
                    Arc::new(jojobot_domain::log::testing::InMemoryLog::default()),
                    &[],
                )
                .await
                .unwrap()
                .with_writer(world.writer()),
            ),
        ));
        handler.teachings = teachings.clone();
        let args = json!({"sid": reader, "message_id": sent["id"], "history": history});
        let request = serde_json::from_value(json!({
            "name": "read_message", "arguments": args,
        }))
        .unwrap();
        let call = Call::from_request(&request).unwrap();
        let body = SINGLE_WRITE
            .scope(Some(call.clone()), async {
                CALL_BUDGET
                    .scope(
                        TokenSaving::with_budget(Budget {
                            layers: 0,
                            ceiling: 1,
                        }),
                        async {
                            let result = handler
                                .read_message(Parameters(serde_json::from_value(args).unwrap()))
                                .await
                                .unwrap();
                            let preview = json_of(&result);
                            assert_ne!(preview["status"], "blocked", "{preview}");
                            assert_eq!(preview["id"], sent["id"], "{preview}");
                            assert!(
                                preview.get("over_budget").is_none(),
                                "the call owner must receive an unfitted message: {preview}",
                            );
                            let selection = call
                                .pending
                                .lock()
                                .unwrap()
                                .selection
                                .clone()
                                .expect("the message retains a native answer");
                            let candidates = selection.candidates().unwrap();
                            assert_eq!(candidates["id"], sent["id"]);
                            assert!(candidates.get("over_budget").is_none());
                            assert!(!teachings.calls.seen().contains_key("select_contacts"));
                            let mut answered = result.into();
                            handler.finish(&mut answered, Some(&reader), false).await;
                            let crate::CallToolResponse::Complete(result) = answered else {
                                panic!("the message completes");
                            };
                            json_of(&result)
                        },
                    )
                    .await
            })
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

    async fn native_answer_teaching_once(joined: bool) {
        use crate::answer::compose::{Answer, Budget, Tier};
        use crate::harness::json_of;
        use crate::mailboxes::testing::{mailbox_world, owning};
        use rmcp::handler::server::wrapper::Parameters;

        let (mut handler, world) = mailbox_world();
        let reader = owning(&handler, "otto").await;
        let core = json_of(
            &handler
                .read_mailbox(Parameters(
                    serde_json::from_value(json!({"sid": reader, "counts_only": true})).unwrap(),
                ))
                .await
                .unwrap(),
        );
        assert_eq!(core["delivered"], false);
        let caller = handler.caller(Some(&reader)).unwrap().unwrap();
        let teachings = std::sync::Arc::new(
            jojobot_adapters::counted_rails::CountedTeachings::new(std::sync::Arc::new(
                jojobot_adapters::teaching_log::LoggedTeachings::open(
                    std::sync::Arc::new(jojobot_domain::log::testing::InMemoryLog::default()),
                    &[],
                )
                .await
                .unwrap()
                .with_writer(world.writer()),
            )),
        );
        handler.teachings = teachings.clone();
        let native = crate::answer::teaching_layer(
            "claims_note",
            Tier::Medium,
            "recall",
            crate::teaching::CLAIMS_TEACHING,
        )
        .taught_once(crate::teaching::CLAIMS_DOMAIN);
        let expected = native.body.clone();
        let following = crate::answer::teaching_layer(
            "following_claims_note",
            Tier::High,
            "recall",
            core["note"].as_str().unwrap(),
        )
        .taught_once(crate::teaching::CLAIMS_DOMAIN);
        assert_ne!(native.body, following.body);
        assert!(native.cost + following.cost <= Budget::of_setting(false).layers);
        let selection = TeachingSelection::answer(Answer::new(core, vec![native]));
        let selection = if joined {
            selection.with_layers(vec![following])
        } else {
            selection
        };
        let first = handler
            .deliver_teaching_selection(selection.clone(), &caller)
            .await;
        let second = handler.deliver_teaching_selection(selection, &caller).await;
        assert_eq!(teachings.calls.seen().get("select_contacts"), Some(&2));
        assert_eq!(first["teaching"].as_array().map(Vec::len), Some(1));
        assert_eq!(first["teaching"], json!([expected]));
        assert!(second.get("teaching").is_none(), "{second}");
        assert!(second.get("left_out").is_none(), "{second}");
        assert!(
            !handler
                .untaught(crate::teaching::CLAIMS_DOMAIN, &caller)
                .await
        );
    }

    #[tokio::test]
    async fn s6_interface_spends_native_answer_teaching_once() {
        native_answer_teaching_once(false).await;
    }

    #[tokio::test]
    async fn s6_interface_spends_joined_native_and_following_teaching_once() {
        native_answer_teaching_once(true).await;
    }

    #[tokio::test]
    async fn s6_interface_counts_the_joined_status_in_the_final_floor() {
        use crate::answer::compose::Budget;
        use crate::harness::json_of;
        use crate::mailboxes::testing::{mailbox_world, owning, send};
        use crate::settings::{CALL_BUDGET, TokenSaving};
        use rmcp::handler::server::wrapper::Parameters;

        let (mut handler, world) = mailbox_world();
        let reader = owning(&handler, "otto").await;
        send(&handler, "otto", "epsilon", "an errand").await;
        let result = handler
            .read_mailbox(Parameters(
                serde_json::from_value(json!({"sid": reader, "counts_only": true})).unwrap(),
            ))
            .await
            .unwrap();
        let core = json_of(&result);
        assert_eq!(core["counts"]["new"], 1, "{core}");
        let caller = handler.caller(Some(&reader)).unwrap().unwrap();
        let selection = TeachingSelection::core(core)
            .with_status(handler.status_bar_candidate(Some(&reader)).await);
        let teachings = std::sync::Arc::new(
            jojobot_adapters::counted_rails::CountedTeachings::new(std::sync::Arc::new(
                jojobot_adapters::teaching_log::LoggedTeachings::open(
                    std::sync::Arc::new(jojobot_domain::log::testing::InMemoryLog::default()),
                    &[],
                )
                .await
                .unwrap()
                .with_writer(world.writer()),
            )),
        );
        handler.teachings = teachings.clone();
        let body = CALL_BUDGET
            .scope(
                TokenSaving::with_budget(Budget {
                    layers: 0,
                    ceiling: 1,
                }),
                handler.deliver_teaching_selection(selection, &caller),
            )
            .await;
        assert_eq!(teachings.calls.seen().get("select_contacts"), Some(&1));
        assert_eq!(body["counts"]["new"], 1, "{body}");
        assert_eq!(body["delivered"], false, "{body}");
        assert_eq!(body["status_bar"]["mail_waiting"], 1, "{body}");
        let mut floor = body.clone();
        let measured = floor.as_object_mut().unwrap().remove("over_budget");
        assert_eq!(
            measured,
            Some(crate::answer::served_len(&floor).into()),
            "the writer must compose the core and joined status at the caller's ceiling: {body}",
        );
    }

    #[test]
    fn s6_interface_keeps_an_earlier_floor_account() {
        use crate::answer::compose::{Answer, Budget, Kind, Layer, Tier, compose};
        let earlier = compose(
            &Answer::new(
                json!({"status": "ok"}),
                vec![Layer::new(
                    "detail",
                    Kind::Detail,
                    Tier::Low,
                    "recall",
                    json!("x".repeat(200)),
                )],
            ),
            Budget {
                layers: 0,
                ceiling: 1,
            },
            &Default::default(),
        )
        .served;
        assert!(
            earlier["left_out"].is_object(),
            "the composer emitted its floor account: {earlier}"
        );
        let selected = TeachingSelection::core(earlier.clone()).untracked();
        assert_eq!(selected["status"], "ok");
        assert_eq!(selected["left_out"], earlier["left_out"]);
        assert!(
            selected.get("over_budget").is_none(),
            "the final budget fits this core: {selected}"
        );
    }

    #[tokio::test]
    async fn s6_interface_keeps_native_page_forms_until_layers_join() {
        s6_interface_native_page(false).await;
    }

    #[tokio::test]
    async fn s6_interface_counts_a_nested_native_page_under_its_parent() {
        s6_interface_native_page(true).await;
    }

    async fn s6_interface_native_page(nested: bool) {
        use crate::answer::compose::{Answer, Budget, Kind, Layer, Page, PageItem, Tier};
        use crate::harness::json_of;
        use crate::mailboxes::testing::{mailbox_world, owning, send};
        use crate::settings::{CALL_BUDGET, TokenSaving};
        use jojobot_domain::mailbox::MessageId;
        use rmcp::handler::server::wrapper::Parameters;

        let (mut handler, world) = mailbox_world();
        let reader = owning(&handler, "otto").await;
        owning(&handler, "epsilon").await;
        let sent = send(&handler, "otto", "epsilon", &"x".repeat(1_000)).await;
        let id = MessageId(sent["id"].as_str().unwrap().into());
        let result = if nested {
            handler
                .post_message(Parameters(
                    serde_json::from_value(json!({
                        "sid": reader, "to": "epsilon", "body": "reporting in",
                    }))
                    .unwrap(),
                ))
                .await
                .unwrap()
        } else {
            handler
                .read_mailbox(Parameters(
                    serde_json::from_value(json!({"sid": reader})).unwrap(),
                ))
                .await
                .unwrap()
        };
        let mut core = json_of(&result);
        assert_ne!(core["status"], "blocked", "{core}");
        let emitted = core.clone();
        let ceiling = crate::answer::served_len(&core);
        let fields = if nested {
            &mut core["your_mail"]
        } else {
            &mut core
        };
        let rows = fields.as_object_mut().unwrap().remove("messages").unwrap();
        fields.as_object_mut().unwrap().remove("count");
        let rows = rows.as_array().unwrap();
        assert_eq!(rows.len(), 1, "{core}");
        assert_eq!(rows[0]["body"].as_str().map(str::len), Some(1_000));
        let stored = handler
            .mailboxes
            .messages_by_id(std::slice::from_ref(&id))
            .await
            .unwrap();
        let mut smaller = rows[0].clone();
        crate::mailboxes::wire::elide_body(&mut smaller, &stored[0]);
        let page = Page {
            items: vec![PageItem::new(rows[0].clone()).degrade(smaller)],
            what: "messages",
            offset: 0,
            limit: 1,
            total: 1,
            not_shown: "not_shown",
            by_id: None,
        };
        let messages = Layer::items("messages", Kind::Core, Tier::High, "read_mailbox", page)
            .with_frame(|fields, selected| {
                fields.insert("count".into(), selected.len().into());
            });
        let messages = if nested {
            messages.under_object("your_mail")
        } else {
            messages
        };
        let selection = TeachingSelection::answer(Answer::new(core, vec![messages]));
        let full_candidate = selection.clone();
        send(&handler, "otto", "epsilon", "another errand").await;
        let selection = selection.with_status(handler.status_bar_candidate(Some(&reader)).await);
        let caller = handler.caller(Some(&reader)).unwrap().unwrap();
        let teachings = std::sync::Arc::new(
            jojobot_adapters::counted_rails::CountedTeachings::new(std::sync::Arc::new(
                jojobot_adapters::teaching_log::LoggedTeachings::open(
                    std::sync::Arc::new(jojobot_domain::log::testing::InMemoryLog::default()),
                    &[],
                )
                .await
                .unwrap()
                .with_writer(world.writer()),
            )),
        );
        handler.teachings = teachings.clone();
        let body = CALL_BUDGET
            .scope(
                TokenSaving::with_budget(Budget { layers: 0, ceiling }),
                handler.deliver_teaching_selection(selection, &caller),
            )
            .await;
        assert_eq!(teachings.calls.seen().get("select_contacts"), Some(&1));
        assert_eq!(body["status_bar"]["mail_waiting"], 1, "{body}");
        assert!(
            crate::answer::served_len(&body) <= ceiling,
            "the joined native page exceeds its observed {ceiling}-character ceiling: {body}",
        );
        let page = if nested { &body["your_mail"] } else { &body };
        assert_eq!(page["messages"][0]["id"], id.as_str(), "{body}");
        assert_eq!(page["messages"][0]["body_elided"], true, "{body}");
        assert_eq!(page["messages"][0].get("body"), Some(&Value::Null));
        assert_eq!(page["count"], 1, "{body}");
        assert_eq!(full_candidate.untracked().to_string(), emitted.to_string());
    }

    #[tokio::test]
    async fn s6_a_full_status_bar_and_delivery_share_the_served_ceiling() {
        use crate::harness::{as_bot, json_of};
        use crate::mailboxes::testing::{mailbox_handler, owning, send};
        use rmcp::handler::server::wrapper::Parameters;

        for slug in ["otto".to_string(), format!("alpha{}", "x".repeat(59))] {
            let handler = mailbox_handler();
            let reader = owning(&handler, &slug).await;
            for n in 0..19 {
                send(&handler, &slug, "epsilon", &format!("earlier {n}")).await;
            }
            handler
                .read_mailbox(Parameters(crate::ReadMailboxArgs {
                    counts_only: None,
                    new_only: None,
                    sid: Some(reader.clone()),
                }))
                .await
                .expect("the earlier mail is taken");
            let refused = json_of(
                &handler
                    .post_message(Parameters(crate::PostMessageArgs {
                        request_id: None,
                        to: slug.clone(),
                        sid: as_bot(&handler, "epsilon"),
                        subject: None,
                        body: "x".repeat(40_000),
                        in_reply_to: None,
                        supersedes: None,
                    }))
                    .await
                    .expect("the size guard answers"),
            );
            let room: usize = refused["how_to_proceed"]
                .as_str()
                .and_then(|said| said.split("about ").nth(1))
                .and_then(|rest| {
                    rest.chars()
                        .take_while(char::is_ascii_digit)
                        .collect::<String>()
                        .parse()
                        .ok()
                })
                .expect("the guard names the accepted body size");
            let posted = send(&handler, &slug, "epsilon", &"x".repeat(room)).await;
            handler
                .set_charter(Parameters(
                    serde_json::from_value(json!({
                        "bot": format!("bot:{slug}"),
                        "prose": "Holds the plan.",
                        "sid": as_bot(&handler, "epsilon"),
                    }))
                    .expect("charter arguments"),
                ))
                .await
                .expect("another bot changes the charter");

            let body = served(&handler, "read_mailbox", json!({"sid": reader})).await;
            assert_eq!(body["status_bar"]["mail_pile"]["read_and_not_closed"], 20);
            assert!(body["status_bar"]["charter_changed"].is_object());
            assert_eq!(body["messages"][0]["id"], posted["id"]);
            let size = crate::answer::served_len(&body);
            assert!(
                size <= jojobot_domain::text::ANSWER_CEILING,
                "a {}-character bot handle served {size} characters",
                slug.len() + 4,
            );
            let message = &body["messages"][0];
            if message["body_elided"] == true {
                assert!(
                    body["how_to_read"]
                        .as_str()
                        .is_some_and(|how| how.contains("read_message"))
                );
                let read = served(
                    &handler,
                    "read_message",
                    json!({"sid": reader, "message_id": posted["id"]}),
                )
                .await;
                assert_eq!(read["body"].as_str().map(str::len), Some(room));
            } else {
                assert_eq!(message["body"].as_str().map(str::len), Some(room));
            }
        }
    }

    #[tokio::test]
    async fn s6_delivery_and_status_use_the_call_owners_actual_budget() {
        use crate::answer::compose::Budget;
        use crate::harness::json_of;
        use crate::mailboxes::testing::{mailbox_world, owning, send};
        use crate::settings::{CALL_BUDGET, TokenSaving};
        use rmcp::handler::server::wrapper::Parameters;

        let (mut handler, world) = mailbox_world();
        let reader = owning(&handler, "otto").await;
        for n in 0..19 {
            send(&handler, "otto", "epsilon", &format!("earlier {n}")).await;
        }
        let read = || crate::ReadMailboxArgs {
            counts_only: None,
            new_only: None,
            sid: Some(reader.clone()),
        };
        handler.read_mailbox(Parameters(read())).await.unwrap();
        let posted = send(&handler, "otto", "epsilon", &"x".repeat(1_000)).await;
        let teachings = Arc::new(jojobot_adapters::counted_rails::CountedTeachings::new(
            Arc::new(
                jojobot_adapters::teaching_log::LoggedTeachings::open(
                    Arc::new(jojobot_domain::log::testing::InMemoryLog::default()),
                    &[],
                )
                .await
                .unwrap()
                .with_writer(world.writer()),
            ),
        ));
        handler.teachings = teachings.clone();
        let request = serde_json::from_value(json!({
            "name": "read_mailbox", "arguments": {"sid": reader},
        }))
        .expect("the native call owner reads the request");
        let (body, ceiling) = SINGLE_WRITE
            .scope(Call::from_request(&request), async {
                let result = handler
                    .read_mailbox(Parameters(read()))
                    .await
                    .expect("the delivery answers");
                let preview = json_of(&result);
                assert_eq!(
                    preview["messages"][0]["body"].as_str().map(str::len),
                    Some(1_000)
                );
                let ceiling = crate::answer::served_len(&preview);
                let mut answered = result.into();
                let body = CALL_BUDGET
                    .scope(
                        TokenSaving::with_budget(Budget {
                            layers: ceiling,
                            ceiling,
                        }),
                        async {
                            crate::held::mark_call(&mut answered, "read_mailbox", false);
                            handler.finish(&mut answered, Some(&reader), false).await;
                            let crate::CallToolResponse::Complete(result) = answered else {
                                panic!("the call completed");
                            };
                            json_of(&result)
                        },
                    )
                    .await;
                (body, ceiling)
            })
            .await;
        assert_eq!(body["status_bar"]["mail_pile"]["read_and_not_closed"], 20);
        assert_eq!(body["count"], 1);
        assert_eq!(body["messages"][0]["id"], posted["id"]);
        assert_eq!(teachings.calls.seen().get("select_contacts"), Some(&1));
        assert!(
            crate::answer::served_len(&body) <= ceiling,
            "the final call has {} characters, above its declared ceiling",
            crate::answer::served_len(&body),
        );
        assert_eq!(body["messages"][0]["body_elided"], true);
        assert!(
            body["how_to_read"]
                .as_str()
                .is_some_and(|how| how.contains("read_message"))
        );
    }

    #[tokio::test]
    async fn s6_list_runs_keeps_candidates_until_the_final_status_bar() {
        use crate::answer::compose::Budget;
        use crate::harness::json_of;
        use crate::mailboxes::testing::{mailbox_world, owning, send};
        use crate::session::testing::{fixture_sid, seed_run};
        use crate::settings::{CALL_BUDGET, TokenSaving};
        use rmcp::handler::server::wrapper::Parameters;

        let (mut handler, world) = mailbox_world();
        let reader = owning(&handler, "otto").await;
        owning(&handler, "epsilon").await;
        send(&handler, "otto", "epsilon", "an errand").await;
        for nth in 0..3 {
            seed_run(
                &handler,
                "otto",
                fixture_sid(nth).as_str(),
                &"x".repeat(200),
                jiff::Timestamp::now() - jiff::SignedDuration::from_hours(48)
                    + jiff::SignedDuration::from_secs(i64::from(nth)),
            )
            .await;
        }
        let teachings = Arc::new(jojobot_adapters::counted_rails::CountedTeachings::new(
            Arc::new(
                jojobot_adapters::teaching_log::LoggedTeachings::open(
                    Arc::new(jojobot_domain::log::testing::InMemoryLog::default()),
                    &[],
                )
                .await
                .unwrap()
                .with_writer(world.writer()),
            ),
        ));
        handler.teachings = teachings.clone();
        let args = json!({"sid": reader, "limit": 20});
        let request = serde_json::from_value(json!({
            "name": "list_runs", "arguments": args,
        }))
        .unwrap();
        let (body, ceiling, ids) = SINGLE_WRITE
            .scope(Call::from_request(&request), async {
                let result = handler
                    .list_runs(Parameters(serde_json::from_value(args).unwrap()))
                    .await
                    .unwrap();
                let preview = json_of(&result);
                let runs = preview["runs"].as_array().expect("actual listed runs");
                assert_eq!(runs.len(), 4, "{preview}");
                let ids: Vec<_> = runs.iter().map(|run| run["run"].clone()).collect();
                let ceiling = crate::answer::served_len(&preview);
                let mut answered = result.into();
                let body = CALL_BUDGET
                    .scope(
                        TokenSaving::with_budget(Budget { layers: 0, ceiling }),
                        async {
                            handler.finish(&mut answered, Some(&reader), false).await;
                            let crate::CallToolResponse::Complete(result) = answered else {
                                panic!("the run list completed");
                            };
                            json_of(&result)
                        },
                    )
                    .await;
                (body, ceiling, ids)
            })
            .await;
        assert_eq!(teachings.calls.seen().get("select_contacts"), Some(&1));
        assert_eq!(body["status_bar"]["mail_waiting"], 1, "{body}");
        assert!(
            crate::answer::served_len(&body) <= ceiling,
            "the final run list exceeds its {ceiling}-character ceiling: {body}",
        );
        let runs = body["runs"].as_array().expect("selected runs");
        assert!((1..4).contains(&runs.len()), "{body}");
        assert_eq!(body["count"], runs.len(), "{body}");
        assert_eq!(body["runs_total"], 4, "{body}");
        assert_eq!(body["not_shown"]["offset"], runs.len(), "{body}");
        assert_eq!(body["not_shown"]["count"], 4 - runs.len(), "{body}");
        assert_eq!(
            runs.iter()
                .map(|run| run["run"].clone())
                .collect::<Vec<_>>(),
            ids[..runs.len()],
        );
    }

    #[tokio::test]
    async fn s6_list_sent_counts_only_the_final_prefix_and_pointer() {
        s6_sent_page_with_status(false).await;
    }

    #[tokio::test]
    async fn s6_list_sent_degrades_bodies_only_at_final_selection() {
        s6_sent_page_with_status(true).await;
    }

    async fn s6_sent_page_with_status(include_bodies: bool) {
        use crate::answer::compose::Budget;
        use crate::harness::json_of;
        use crate::mailboxes::testing::{a_persons_box, mailbox_world, owning, send, send_titled};
        use crate::settings::{CALL_BUDGET, TokenSaving};
        use rmcp::handler::server::wrapper::Parameters;

        let (mut handler, world) = mailbox_world();
        let reader = owning(&handler, "otto").await;
        owning(&handler, "epsilon").await;
        a_persons_box(&handler, "milhouse").await;
        let ordinary = send(&handler, "epsilon", "otto", &"x".repeat(2000)).await;
        let private = send_titled(&handler, "person:milhouse", "otto", Some("beta"), "kappa").await;
        send(&handler, "otto", "epsilon", "an errand").await;
        let teachings = Arc::new(jojobot_adapters::counted_rails::CountedTeachings::new(
            Arc::new(
                jojobot_adapters::teaching_log::LoggedTeachings::open(
                    Arc::new(jojobot_domain::log::testing::InMemoryLog::default()),
                    &[],
                )
                .await
                .unwrap()
                .with_writer(world.writer()),
            ),
        ));
        let args = json!({"sid": reader, "limit": 20, "include_bodies": include_bodies});
        let request = serde_json::from_value(json!({
            "name": "list_sent", "arguments": args,
        }))
        .unwrap();
        let full = SINGLE_WRITE
            .scope(Call::from_request(&request), async {
                let mut answered = handler
                    .list_sent(Parameters(serde_json::from_value(args.clone()).unwrap()))
                    .await
                    .unwrap()
                    .into();
                handler.finish(&mut answered, Some(&reader), false).await;
                let crate::CallToolResponse::Complete(result) = answered else {
                    panic!("the full sent list completed");
                };
                json_of(&result)
            })
            .await;
        assert_eq!(full["messages"].as_array().map(Vec::len), Some(2), "{full}");
        let ceiling = crate::answer::served_len(&full) - 1;
        handler.teachings = teachings.clone();
        let (body, ceiling) = SINGLE_WRITE
            .scope(Call::from_request(&request), async {
                let result = handler
                    .list_sent(Parameters(serde_json::from_value(args).unwrap()))
                    .await
                    .unwrap();
                let preview = json_of(&result);
                let messages = preview["messages"]
                    .as_array()
                    .expect("actual sent messages");
                assert_eq!(messages.len(), 2, "{preview}");
                assert_eq!(messages[0]["id"], private["id"], "{preview}");
                assert_eq!(messages[1]["id"], ordinary["id"], "{preview}");
                if include_bodies {
                    assert_eq!(messages[1]["body"].as_str().map(str::len), Some(2000));
                }
                let mut answered = result.into();
                let body = CALL_BUDGET
                    .scope(
                        TokenSaving::with_budget(Budget { layers: 0, ceiling }),
                        async {
                            handler.finish(&mut answered, Some(&reader), false).await;
                            let crate::CallToolResponse::Complete(result) = answered else {
                                panic!("the sent list completed");
                            };
                            json_of(&result)
                        },
                    )
                    .await;
                (body, ceiling)
            })
            .await;
        assert_eq!(teachings.calls.seen().get("select_contacts"), Some(&1));
        assert_eq!(body["status_bar"]["mail_waiting"], 1, "{body}");
        assert!(
            crate::answer::served_len(&body) <= ceiling,
            "the final sent list exceeds its {ceiling}-character ceiling: {body}",
        );
        let messages = body["messages"].as_array().expect("selected messages");
        assert_eq!(messages[0]["id"], private["id"], "{body}");
        assert_eq!(messages[0]["private"], true, "{body}");
        assert!(!body.to_string().contains("kappa"), "{body}");
        assert_eq!(body["count"], messages.len(), "{body}");
        assert_eq!(body["sent_total"], 2, "{body}");
        if include_bodies {
            assert_eq!(messages.len(), 2, "{body}");
            assert_eq!(messages[1]["id"], ordinary["id"], "{body}");
            assert_eq!(messages[1]["body_elided"], true, "{body}");
            assert!(messages[1]["body"].is_null(), "{body}");
            assert!(body["not_shown"].is_null(), "{body}");
            assert!(body["how_to_read"].is_null(), "{body}");
        } else {
            assert_eq!(messages.len(), 1, "{body}");
            assert_eq!(body["not_shown"]["offset"], 1, "{body}");
            assert_eq!(body["not_shown"]["count"], 1, "{body}");
            let pointer = body["how_to_read"].as_str().expect("selected body pointer");
            assert!(!pointer.contains("include_bodies"), "{body}");
        }
    }

    #[tokio::test]
    async fn s6_native_candidates_keep_the_unfitted_requested_page() {
        use crate::answer::compose::Budget;
        use crate::harness::json_of;
        use crate::mailboxes::testing::{a_persons_box, mailbox_world, owning, send, send_titled};
        use crate::settings::{CALL_BUDGET, TokenSaving};
        use rmcp::handler::server::wrapper::Parameters;

        let (handler, _) = mailbox_world();
        let reader = owning(&handler, "otto").await;
        owning(&handler, "epsilon").await;
        a_persons_box(&handler, "milhouse").await;
        let older = send(&handler, "epsilon", "otto", "gamma").await;
        let ordinary = send(&handler, "epsilon", "otto", &"x".repeat(2000)).await;
        let private = send_titled(&handler, "person:milhouse", "otto", Some("beta"), "kappa").await;
        let args = json!({"sid": reader, "limit": 2, "include_bodies": true});
        let expected = json_of(
            &handler
                .list_sent(Parameters(serde_json::from_value(args.clone()).unwrap()))
                .await
                .unwrap(),
        );
        assert_eq!(expected["messages"].as_array().map(Vec::len), Some(2));
        assert_eq!(expected["messages"][0]["id"], private["id"]);
        assert_eq!(expected["messages"][1]["id"], ordinary["id"]);
        assert_ne!(expected["messages"][1]["id"], older["id"]);
        assert_eq!(
            expected["messages"][1]["body"].as_str().map(str::len),
            Some(2000)
        );
        assert!(!expected.to_string().contains("kappa"));

        let request = serde_json::from_value(json!({
            "name": "list_sent", "arguments": args,
        }))
        .unwrap();
        let call = Call::from_request(&request).unwrap();
        let candidates = SINGLE_WRITE
            .scope(Some(call.clone()), async {
                CALL_BUDGET
                    .scope(
                        TokenSaving::with_budget(Budget {
                            layers: 0,
                            ceiling: 1,
                        }),
                        async {
                            let result = handler
                                .list_sent(Parameters(serde_json::from_value(args).unwrap()))
                                .await
                                .unwrap();
                            let preview = json_of(&result);
                            assert_eq!(preview["messages"], expected["messages"]);
                            let (selection, _) = call.take_selection(None).unwrap();
                            let selection = selection
                                .with_layers(Vec::new())
                                .with_status(handler.status_bar_candidate(Some(&reader)).await);
                            let fitted = selection.untracked();
                            assert_eq!(fitted["messages"].as_array().map(Vec::len), Some(1));
                            selection
                                .candidates()
                                .expect("the native answer stays owned")
                        },
                    )
                    .await
            })
            .await;
        assert_eq!(candidates["messages"], expected["messages"]);
        assert_eq!(candidates["count"], 2);
        assert_eq!(candidates["sent_total"], 3);
        assert_eq!(candidates["not_shown"]["offset"], 2);
        assert_eq!(candidates["not_shown"]["count"], 1);
        assert!(candidates.get("over_budget").is_none());
        assert!(!candidates.to_string().contains("kappa"));
    }

    #[test]
    fn s6_an_earlier_floor_account_survives_final_selection() {
        use crate::answer::compose::{Answer, Budget, Kind, Layer, Tier, compose};
        let earlier = compose(
            &Answer::new(
                json!({"status": "ok"}),
                vec![Layer::new(
                    "detail",
                    Kind::Detail,
                    Tier::Low,
                    "recall",
                    json!("x".repeat(200)),
                )],
            ),
            Budget {
                layers: 0,
                ceiling: 1,
            },
            &Default::default(),
        )
        .served;
        assert!(
            earlier["left_out"].is_object(),
            "the composer emitted its floor account: {earlier}"
        );
        let selected = TeachingSelection::core(earlier.clone()).untracked();
        assert_eq!(selected["status"], "ok");
        assert_eq!(selected["left_out"], earlier["left_out"]);
        assert!(
            selected.get("over_budget").is_none(),
            "the final budget fits this core: {selected}"
        );
    }

    #[tokio::test]
    async fn s6_a_post_budgets_its_collected_mail_with_the_status_bar() {
        use crate::answer::compose::Budget;
        use crate::harness::json_of;
        use crate::mailboxes::testing::{mailbox_world, owning, send};
        use crate::settings::{CALL_BUDGET, TokenSaving};
        use rmcp::handler::server::wrapper::Parameters;

        let (mut handler, world) = mailbox_world();
        let reader = owning(&handler, "otto").await;
        owning(&handler, "epsilon").await;
        for n in 0..19 {
            send(&handler, "otto", "epsilon", &format!("earlier {n}")).await;
        }
        handler
            .read_mailbox(Parameters(
                serde_json::from_value(json!({"sid": reader})).unwrap(),
            ))
            .await
            .unwrap();
        let fresh = send(&handler, "otto", "epsilon", &"x".repeat(1_000)).await;
        let teachings = Arc::new(jojobot_adapters::counted_rails::CountedTeachings::new(
            Arc::new(
                jojobot_adapters::teaching_log::LoggedTeachings::open(
                    Arc::new(jojobot_domain::log::testing::InMemoryLog::default()),
                    &[],
                )
                .await
                .unwrap()
                .with_writer(world.writer()),
            ),
        ));
        handler.teachings = teachings.clone();
        let args = json!({"sid": reader, "to": "epsilon", "body": "reporting in"});
        let request = serde_json::from_value(json!({
            "name": "post_message", "arguments": args,
        }))
        .unwrap();
        let (body, ceiling) = SINGLE_WRITE
            .scope(Call::from_request(&request), async {
                let result = handler
                    .post_message(Parameters(serde_json::from_value(args).unwrap()))
                    .await
                    .unwrap();
                let preview = json_of(&result);
                assert_ne!(preview["status"], "blocked", "{preview}");
                assert_eq!(
                    preview["your_mail"]["messages"][0]["body"]
                        .as_str()
                        .map(str::len),
                    Some(1_000),
                    "{preview}",
                );
                let ceiling = crate::answer::served_len(&preview);
                let mut answered = result.into();
                let body = CALL_BUDGET
                    .scope(
                        TokenSaving::with_budget(Budget {
                            layers: ceiling,
                            ceiling,
                        }),
                        async {
                            handler.finish(&mut answered, Some(&reader), false).await;
                            let crate::CallToolResponse::Complete(result) = answered else {
                                panic!("the post completed");
                            };
                            json_of(&result)
                        },
                    )
                    .await;
                (body, ceiling)
            })
            .await;
        assert_eq!(body["status_bar"]["mail_pile"]["read_and_not_closed"], 20);
        assert_eq!(body["your_mail"]["count"], 1);
        assert_eq!(body["your_mail"]["messages"][0]["id"], fresh["id"]);
        assert_eq!(teachings.calls.seen().get("select_contacts"), Some(&1));
        assert!(
            crate::answer::served_len(&body) <= ceiling,
            "the complete post has {} characters above its declared ceiling {ceiling}",
            crate::answer::served_len(&body),
        );
        assert_eq!(body["your_mail"]["messages"][0]["body_elided"], true);
        assert!(
            body["your_mail"]["how_to_read"]
                .as_str()
                .is_some_and(|how| how.contains("read_message"))
        );
    }

    #[tokio::test]
    async fn s6_an_ended_keys_run_list_is_inside_the_final_floor() {
        s6_ended_key_floor(true).await;
    }

    #[tokio::test]
    async fn s6_a_direct_ended_key_refusal_keeps_its_run_list_and_floor() {
        s6_ended_key_floor(false).await;
    }

    async fn s6_ended_key_floor(native: bool) {
        use crate::answer::compose::Budget;
        use crate::harness::json_of;
        use crate::mailboxes::testing::{mailbox_handler, owning};
        use crate::settings::{CALL_BUDGET, TokenSaving};
        use rmcp::handler::server::wrapper::Parameters;

        let handler = mailbox_handler().quiet_after(jiff::SignedDuration::ZERO);
        let old = owning(&handler, "epsilon").await;
        let entry = serde_json::from_value(json!({
            "sid": old, "entry": "read the hand-off", "focus": "the dispatch",
        }))
        .unwrap();
        let written = json_of(&handler.journal(Parameters(entry)).await.unwrap());
        assert_ne!(written["status"], "blocked", "{written}");
        let run = handler.registry.lookup_key(&old).unwrap().name;
        let resume = serde_json::from_value(json!({
            "bot": "epsilon", "resume": run.as_str(), "brief": true,
        }))
        .unwrap();
        let resumed = json_of(&handler.start_here(Parameters(resume)).await.unwrap());
        assert_eq!(resumed["session"]["resumed"], true, "{resumed}");
        assert!(handler.registry.retired(&old).is_some());

        let request = serde_json::from_value(json!({
            "name": "read_mailbox", "arguments": {"sid": old},
        }))
        .unwrap();
        let call = if native {
            Call::from_request(&request)
        } else {
            None
        };
        let body = SINGLE_WRITE
            .scope(call, async {
                CALL_BUDGET
                    .scope(
                        TokenSaving::with_budget(Budget {
                            layers: 0,
                            ceiling: 1,
                        }),
                        async {
                            let args = serde_json::from_value(json!({"sid": old})).unwrap();
                            let result = handler.read_mailbox(Parameters(args)).await.unwrap();
                            let mut answered = result.into();
                            handler.finish(&mut answered, Some(&old), false).await;
                            let crate::CallToolResponse::Complete(result) = answered else {
                                panic!("the refusal completed");
                            };
                            assert!(result.meta.is_none());
                            json_of(&result)
                        },
                    )
                    .await
            })
            .await;
        assert_eq!(body["status"], "blocked", "{body}");
        assert_eq!(body["in_flight"]["next_call"]["tool"], "start_here");
        assert!(body.get("ended_key").is_none());
        let mut floor = body.clone();
        let measured = floor.as_object_mut().unwrap().remove("over_budget");
        assert_eq!(
            measured,
            Some(crate::answer::served_len(&floor).into()),
            "the complete refusal, including its run list, is the measured floor: {body}",
        );
    }

    async fn s3_fetch_core(key: &str, name: &str) {
        use crate::answer::compose::Budget;
        use crate::settings::{CALL_BUDGET, TokenSaving};
        let handler = crate::harness::handler();
        let args = serde_json::from_value(json!({key: name})).expect("fetch arguments");
        let reply = CALL_BUDGET
            .scope(
                TokenSaving::with_budget(Budget {
                    layers: 10,
                    ceiling: 10,
                }),
                handler.start_here(rmcp::handler::server::wrapper::Parameters(args)),
            )
            .await
            .expect("the fetch answers");
        let body = crate::harness::json_of(&reply);
        assert_eq!(body[key]["name"], name, "{body}");
        assert!(
            body[key]["body"].as_str().is_some_and(|s| !s.is_empty()),
            "{body}"
        );
        assert!(
            body["over_budget"].as_u64().is_some_and(|n| n > 10),
            "the {key} fetch core passes through the composer: {body}"
        );
    }

    #[tokio::test]
    async fn s3_start_here_skill_fetch_composes_its_mandatory_core() {
        s3_fetch_core("skill", "evidence").await;
    }

    #[tokio::test]
    async fn s3_start_here_section_fetch_composes_its_mandatory_core() {
        s3_fetch_core("section", "opening").await;
    }

    #[tokio::test]
    async fn s3_served_oversized_boot_keeps_both_ceiling_notices() {
        use jojobot_domain::memory::{EntityId, Guarded, NewFact};
        let handler = crate::harness::handler();
        crate::harness::make_bot(&handler, "gamma").await;
        let ordinary = served(
            &handler,
            "start_here",
            json!({"bot":"gamma","resume":"new"}),
        )
        .await;
        assert!(ordinary["session"]["sid"].is_string(), "{ordinary}");
        assert_eq!(
            ordinary["session"]["trust"]["gate"], "ungated",
            "{ordinary}"
        );
        assert_eq!(ordinary["timezone"]["zone"], "UTC", "{ordinary}");
        assert_eq!(ordinary["timezone"]["from"], "default", "{ordinary}");
        let operator = ordinary["operator"].as_str().expect("operator guidance");
        assert!(!operator.is_empty());
        assert!(!operator.contains(['\n', '\r']) && !operator.contains("  "));
        assert!(ordinary.get("over_budget").is_none(), "{ordinary}");
        assert!(ordinary.get("over_the_ceiling").is_none(), "{ordinary}");
        // The writer emits the stored rule shape that a build before the floor guard could keep.
        let mut rule = NewFact::about(
            EntityId("bot:gamma".into()),
            "x".repeat(jojobot_domain::text::ANSWER_CEILING),
            handler.clock().today_in(&jiff::tz::TimeZone::UTC),
        );
        rule.fields.insert("starred".into(), "true".into());
        let written = handler.writes.capture(rule).await.expect("the stored rule");
        assert!(
            matches!(written, Guarded::Written(_)),
            "the oversized fixture was written"
        );
        let body = served(
            &handler,
            "start_here",
            json!({"bot":"gamma","resume":"new"}),
        )
        .await;
        assert!(body["session"]["sid"].is_string(), "{body}");
        assert!(body["identity"]["rules"].is_array(), "{body}");
        assert!(
            body["over_the_ceiling"]["floor"]
                .as_u64()
                .is_some_and(|n| n > jojobot_domain::text::ANSWER_CEILING as u64),
            "the actual served boot is oversized: {body}"
        );
        assert_eq!(
            body["timezone"], ordinary["timezone"],
            "the boot keeps its zone: {body}"
        );
        assert_eq!(
            body["operator"], ordinary["operator"],
            "the boot keeps its operator: {body}"
        );
        assert_eq!(
            body["session"]["trust"], ordinary["session"]["trust"],
            "the boot keeps its trust: {body}"
        );
        assert!(
            body["over_budget"]
                .as_u64()
                .is_some_and(|n| n > jojobot_domain::text::ANSWER_CEILING as u64),
            "the oversized boot carries the composer floor marker: {body}"
        );
    }

    #[tokio::test]
    async fn a6c_served_batch_metadata_survives_selection_and_replay() {
        let world = crate::harness::Served::plain();
        let handler = crate::harness::handler_on(&world).with_requests(world.requests());
        ensure(&handler, "bot:otto").await;
        ensure(&handler, "list:homer-chores").await;
        let args = json!({
            "subject":"list:homer-chores", "entries":["tent", "stove"],
            "provenance":"testimony", "request_id":"epsilon",
        });
        let first = served(&handler, "capture", args.clone()).await;
        let replayed = served(&handler, "capture", args).await;
        assert_eq!(first["count"], 2, "{first}");
        assert_eq!(replayed["repeat"], true, "{replayed}");
        for body in [&first, &replayed] {
            assert!(
                body["changed"]
                    .as_array()
                    .is_some_and(|changes| !changes.is_empty()),
                "batch changes survive selection and replay: {body}"
            );
            let postcondition = body["postcondition"]
                .as_str()
                .expect("the batch postcondition survives");
            assert!(postcondition.contains("list:homer-chores"), "{body}");
            assert!(
                !postcondition.contains('\n') && !postcondition.contains("  "),
                "{body}"
            );
        }
        assert_eq!(first["changed"], replayed["changed"]);
        assert_eq!(first["postcondition"], replayed["postcondition"]);
    }

    #[tokio::test]
    async fn a6c_served_ping_keeps_mail_waiting_and_mail_pile() {
        use jojobot_domain::log::{LogStore, Position};
        let world = crate::harness::Served::plain();
        let mut handler = crate::harness::handler_on(&world);
        crate::mailboxes::testing::owning(&handler, "otto").await;
        crate::mailboxes::testing::owning(&handler, "gamma").await;
        ensure(&handler, "person:alpha").await;
        for _ in 0..20 {
            crate::mailboxes::testing::send(&handler, "otto", "gamma", "the shipment landed").await;
        }
        handler
            .read_mailbox(rmcp::handler::server::wrapper::Parameters(
                crate::ReadMailboxArgs {
                    counts_only: None,
                    new_only: None,
                    sid: Some(TEST_SID.into()),
                },
            ))
            .await
            .expect("read mail");
        crate::mailboxes::testing::send(&handler, "otto", "gamma", "the next shipment landed")
            .await;
        let log = Arc::new(jojobot_domain::log::testing::InMemoryLog::default());
        let teachings = Arc::new(jojobot_adapters::counted_rails::CountedTeachings::new(
            Arc::new(
                jojobot_adapters::teaching_log::LoggedTeachings::open(log.clone(), &[])
                    .await
                    .unwrap()
                    .with_writer(world.writer()),
            ),
        ));
        handler.teachings = teachings.clone();
        let body = served(&handler, "ping", json!({})).await;
        assert_eq!(body["status"], "ok", "{body}");
        assert_eq!(body["status_bar"]["mail_waiting"], 1, "{body}");
        assert_eq!(
            body["status_bar"]["mail_pile"]["read_and_not_closed"], 20,
            "{body}"
        );
        assert_eq!(
            teachings.calls.writes(),
            1,
            "ping and mail pile share one selection: {:?}; {body}",
            teachings.calls.seen()
        );
        assert_eq!(teachings.calls.seen().get("select_contacts"), Some(&1));
        assert_eq!(log.read_from(Position(0), 10).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a6c_a_served_recall_selects_primary_and_alias_teachings_once() {
        use jojobot_domain::log::{LogStore, Position};
        let world = crate::harness::Served::plain();
        let mut handler = crate::harness::handler_on(&world);
        capture_ok(&handler, capture_args("person:alpha", "plays chess")).await;
        let log = Arc::new(jojobot_domain::log::testing::InMemoryLog::default());
        let teachings = Arc::new(jojobot_adapters::counted_rails::CountedTeachings::new(
            Arc::new(
                jojobot_adapters::teaching_log::LoggedTeachings::open(log.clone(), &[])
                    .await
                    .unwrap()
                    .with_writer(world.writer()),
            ),
        ));
        handler.teachings = teachings.clone();
        let body = served(
            &handler,
            "recall",
            json!({"handle":"person:alpha", "facts":true}),
        )
        .await;
        assert_eq!(body["objects"][0]["id"], "person:alpha", "{body}");
        assert!(
            body["teaching"]
                .as_array()
                .is_some_and(|notes| !notes.is_empty()),
            "{body}"
        );
        assert_eq!(
            teachings.calls.writes(),
            1,
            "primary and alias teachings share one selection: {:?}; {body}",
            teachings.calls.seen()
        );
        assert_eq!(teachings.calls.seen().get("select_contacts"), Some(&1));
        assert_eq!(log.read_from(Position(0), 10).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a6c_a_served_receipt_and_mail_pile_share_one_selection() {
        use jojobot_domain::log::{LogStore, Position};
        let world = crate::harness::Served::plain();
        let mut handler = crate::harness::handler_on(&world);
        crate::mailboxes::testing::owning(&handler, "otto").await;
        crate::mailboxes::testing::owning(&handler, "gamma").await;
        ensure(&handler, "person:alpha").await;
        for _ in 0..20 {
            crate::mailboxes::testing::send(&handler, "otto", "gamma", "the shipment landed").await;
        }
        handler
            .read_mailbox(rmcp::handler::server::wrapper::Parameters(
                crate::ReadMailboxArgs {
                    counts_only: None,
                    new_only: None,
                    sid: Some(TEST_SID.into()),
                },
            ))
            .await
            .expect("read mail");
        let log = Arc::new(jojobot_domain::log::testing::InMemoryLog::default());
        let teachings = Arc::new(jojobot_adapters::counted_rails::CountedTeachings::new(
            Arc::new(
                jojobot_adapters::teaching_log::LoggedTeachings::open(log.clone(), &[])
                    .await
                    .unwrap()
                    .with_writer(world.writer()),
            ),
        ));
        handler.teachings = teachings.clone();
        let body = served(
            &handler,
            "capture",
            json!({"subject":"person:alpha", "content":"plays chess"}),
        )
        .await;
        assert!(
            body["address"]
                .as_str()
                .is_some_and(|address| address.starts_with("person:alpha#")),
            "{body}"
        );
        assert_eq!(
            body["status_bar"]["mail_pile"]["read_and_not_closed"], 20,
            "{body}"
        );
        assert_eq!(
            teachings.calls.writes(),
            1,
            "receipt and mail pile share one selection: {:?}; {body}",
            teachings.calls.seen()
        );
        assert_eq!(teachings.calls.seen().get("select_contacts"), Some(&1));
        assert_eq!(log.read_from(Position(0), 10).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a6c_concurrent_recalls_teach_each_domain_once() {
        use jojobot_domain::log::{LogStore, Position};
        let world = crate::harness::Served::plain();
        let mut handler = crate::harness::handler_on(&world);
        capture_ok(&handler, capture_args("person:alpha", "plays chess")).await;
        let log = Arc::new(jojobot_domain::log::testing::InMemoryLog::default());
        let teachings = Arc::new(jojobot_adapters::counted_rails::CountedTeachings::new(
            Arc::new(
                jojobot_adapters::teaching_log::LoggedTeachings::open(log.clone(), &[])
                    .await
                    .unwrap()
                    .with_writer(world.writer()),
            ),
        ));
        handler.teachings = teachings.clone();
        let args = json!({"handle":"person:alpha", "facts":true});
        let (left, right) = tokio::join!(
            served(&handler, "recall", args.clone()),
            served(&handler, "recall", args),
        );
        for body in [&left, &right] {
            assert_eq!(body["objects"][0]["id"], "person:alpha", "{body}");
        }
        let notes = |body: &Value| body["teaching"].as_array().map_or(0, Vec::len);
        assert_eq!(notes(&left) + notes(&right), 2, "{left}; {right}");
        assert_eq!(teachings.calls.seen().get("select_contacts"), Some(&2));
        assert_eq!(teachings.calls.writes(), 2, "{:?}", teachings.calls.seen());
        assert_eq!(log.read_from(Position(0), 10).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a6b_a_served_batch_spends_its_delivered_domains_once() {
        use jojobot_domain::log::{LogStore, Position};
        let world = crate::harness::Served::plain();
        let mut handler = crate::harness::handler_on(&world);
        ensure(&handler, "list:homer-chores").await;
        let log = Arc::new(jojobot_domain::log::testing::InMemoryLog::default());
        let teachings = Arc::new(jojobot_adapters::counted_rails::CountedTeachings::new(
            Arc::new(
                jojobot_adapters::teaching_log::LoggedTeachings::open(log.clone(), &[])
                    .await
                    .unwrap()
                    .with_writer(world.writer()),
            ),
        ));
        handler.teachings = teachings.clone();
        let body = served(&handler, "capture", json!({"subject":"list:homer-chores", "provenance":"testimony", "entries":["tent", "stove"]})).await;
        assert_eq!(body["count"], 2, "{body}");
        assert!(
            body["teaching"]
                .as_array()
                .is_some_and(|notes| !notes.is_empty()),
            "{body}"
        );
        assert_eq!(
            teachings.calls.writes(),
            1,
            "{:?}; {body}",
            teachings.calls.seen()
        );
        assert_eq!(teachings.calls.seen().get("select_contacts"), Some(&1));
        assert_eq!(log.read_from(Position(0), 10).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a6b_stored_receipt_and_alias_domains_stay_taught() {
        let handler = crate::harness::handler();
        ensure(&handler, "person:alpha").await;
        let caller = handler.caller(Some(TEST_SID)).unwrap().unwrap();
        for domain in [
            "receipt-note:how_to_read",
            "receipt-note:revision_note",
            "argument-name:add_entity:slug",
        ] {
            handler
                .teachings
                .first_contact(&caller.sid, domain, handler.clock().now())
                .await
                .unwrap();
        }
        let captured = served(
            &handler,
            "capture",
            json!({"subject":"person:alpha", "content":"plays chess"}),
        )
        .await;
        assert!(captured.get("how_to_read").is_none(), "{captured}");
        let edited = served(
            &handler,
            "update_fact",
            json!({"address":captured["address"], "content":"plays go"}),
        )
        .await;
        assert!(edited.get("revision_note").is_none(), "{edited}");
        let created = served(
            &handler,
            "add_entity",
            json!({"kind":"person", "slug":"beta", "name":"Beta", "source":"fixture"}),
        )
        .await;
        assert!(created.get("teaching").is_none(), "{created}");
    }

    #[tokio::test]
    async fn a4_strict_write_keeps_success_address_and_derivation() {
        let handler = crate::harness::handler();
        ensure(&handler, "bot:otto").await;
        ensure(&handler, "person:alpha").await;
        served(
            &handler,
            "capture",
            json!({
                "subject":"bot:otto", "content":"Use a strict layer budget",
                "sets":{"setting_token_saving":"on"}
            }),
        )
        .await;
        let receipt = served(
            &handler,
            "capture",
            json!({
                "subject":"person:alpha", "content":"Reads the map"
            }),
        )
        .await;
        assert_eq!(receipt["success"], true, "{receipt}");
        assert_eq!(receipt["id"], "person:alpha", "{receipt}");
        assert!(
            receipt["address"]
                .as_str()
                .is_some_and(|address| address.starts_with("person:alpha#")),
            "{receipt}"
        );
        assert!(receipt["derived"].is_object(), "{receipt}");
        assert!(receipt["derived"]["recorded_at"].is_string(), "{receipt}");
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
            assert_eq!(made["derived"]["parent"], "bot:otto", "{made}");
            assert!(made.get("parent_defaulted").is_none(), "{made}");
            let rooted = served(
                &handler,
                "add_entity",
                json!({"kind":"thing", "handle":"epsilon", "name":"Epsilon",
                    "source":"user-named", "root":true}),
            )
            .await;
            assert_eq!(rooted["id"], "thing:epsilon", "{rooted}");
            // A root creation has no derived placement in either budget.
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
        assert_eq!(copied["success"], true, "{copied}");
        assert!(copied["address"].is_string(), "{copied}");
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
        assert_eq!(receipt["success"], true, "{receipt}");
        assert_eq!(receipt["address"], second["address"], "{receipt}");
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
                assert_eq!(readable["success"], true, "{readable}");
                assert!(readable["address"].is_string(), "{readable}");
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
                let mut kept = replayed.clone();
                for key in ["repeat", "repeat_note"] {
                    kept.as_object_mut().unwrap().remove(key);
                }
                assert_eq!(first, kept, "the stored receipt is preserved");
                assert_eq!(replayed["repeat"], true, "{replayed}");
                assert_eq!(replayed["success"], true, "{replayed}");
                assert!(replayed["address"].is_string(), "{replayed}");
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

    #[tokio::test]
    async fn s3_ping_handler_keeps_its_core_and_marks_a_composer_floor() {
        let day = "2026-06-01".parse().expect("a stated day");
        let handler =
            crate::harness::handler().on_clock(jojobot_domain::clock::Clock::stating(day));
        let reply = crate::settings::CALL_BUDGET
            .scope(
                crate::settings::TokenSaving::with_budget(crate::answer::compose::Budget {
                    layers: 10,
                    ceiling: 10,
                }),
                handler.ping(rmcp::handler::server::wrapper::Parameters(
                    crate::orientation::ping::PingArgs {
                        sid: Some(TEST_SID.into()),
                    },
                )),
            )
            .await
            .expect("the handler answers");
        let body = crate::harness::json_of(&reply);
        assert_eq!(body["server"], "jojobot", "{body}");
        assert_eq!(body["carried_session"], "held", "{body}");
        assert_eq!(body["clock"]["stated_day"], "2026-06-01", "{body}");
        assert!(
            body["over_budget"].as_u64().is_some_and(|size| size > 10),
            "the ping handler core passes through the composer: {body}"
        );
    }

    #[tokio::test]
    async fn s3_served_ping_keeps_the_composed_clock_and_session() {
        let day = "2026-06-01".parse().expect("a stated day");
        let handler =
            crate::harness::handler().on_clock(jojobot_domain::clock::Clock::stating(day));
        let body = served(&handler, "ping", json!({})).await;
        assert_eq!(body["server"], "jojobot", "{body}");
        assert_eq!(body["carried_session"], "held", "{body}");
        assert_eq!(body["clock"]["stated_day"], "2026-06-01", "{body}");
        assert!(body.get("over_budget").is_none(), "{body}");
    }
}
