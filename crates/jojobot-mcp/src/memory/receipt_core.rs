//! Final write-core construction from the input and the facts of the write.

use serde_json::{Map, Value, json};

struct Input<'a> {
    verb: &'a str,
    args: &'a Map<String, Value>,
}

pub(super) fn single(input: Option<&Map<String, Value>>) -> bool {
    input.is_some_and(|args| {
        !args.contains_key("entries")
            && !args.contains_key("ticks")
            && !args
                .get("handle")
                .and_then(Value::as_str)
                .is_some_and(|handle| handle.contains(','))
    })
}

pub(super) fn changes(
    body: &mut Value,
    layers: &mut Vec<crate::answer::compose::Layer>,
    changed: crate::changed::Changed,
    args: Option<&Map<String, Value>>,
) {
    let changed = changed.receipt();
    body["changed"] = changed.changed;
    if let Some(args) = args {
        let mut derived = body
            .as_object_mut()
            .expect("write core")
            .remove("derived")
            .and_then(|value| value.as_object().cloned())
            .unwrap_or_default();
        // Filter before grouping: a claim echo cannot replace the computed value on its thing.
        for (key, value) in changed.values {
            if sent(args, &key) != Some(&value) {
                derived.insert(key, value);
            }
        }
        if !derived.is_empty() {
            body["derived"] = derived.into();
        }
    }
    if changed.unread {
        layers.push(crate::answer::receipt_note(
            "changed_note",
            crate::changed::CHANGE_NOT_READ.into(),
        ));
    }
    if changed.left_out > 0 {
        body["changed_left_out"] = json!({"count":changed.left_out});
        // The cut list owns the shared recovery domain before the claim's general read route.
        layers.insert(
            0,
            crate::answer::receipt_note(
                "changed_left_out",
                json!({
                    "how_to_read":crate::changed::CHANGES_HOW_TO_READ,
                }),
            )
            .merged()
            .taught_once("receipt-note:how_to_read"),
        );
    }
}

pub(super) fn differences(
    body: &mut Value,
    layers: &mut Vec<crate::answer::compose::Layer>,
    args: Option<&Map<String, Value>>,
    differences: impl IntoIterator<Item = crate::answer::Difference>,
) {
    if !single(args) {
        layers.extend(crate::answer::delta_layers(differences));
        return;
    }
    let differences: Vec<_> = differences
        .into_iter()
        .map(|difference| {
            json!({
                "field":difference.field, "sent":difference.sent, "stored":difference.stored,
                "because":difference.because,
            })
        })
        .collect();
    if !differences.is_empty() {
        body["delta"] = differences.into();
    }
}

/// **The receipt of a call that finished what an earlier call began**: the marks of
/// the resume, and no account of what changed, since this call cannot name it.
pub(super) fn resumed(
    verb: &str,
    args: Option<&Map<String, Value>>,
    mut body: Value,
    mut layers: Vec<crate::answer::compose::Layer>,
) -> crate::Answer {
    layers.extend(crate::request::resumed_layers());
    changes(
        &mut body,
        &mut layers,
        crate::changed::Changed::not_read(),
        args,
    );
    answer(verb, args, body, layers)
}

pub(super) fn answer(
    verb: &str,
    args: Option<&Map<String, Value>>,
    mut core: Value,
    mut layers: Vec<crate::answer::compose::Layer>,
) -> crate::Answer {
    if single(args) && core["status"] != "blocked" {
        Input {
            verb,
            args: args.expect("a single write's input"),
        }
        .build(&mut core);
        if let Ok(explanation) =
            crate::settings::CALL_BUDGET.try_with(|setting| setting.explain_layers())
        {
            layers.extend(explanation);
        }
    }
    super::receipt::composed_receipt(core, layers)
}

fn sent<'a>(args: &'a Map<String, Value>, key: &str) -> Option<&'a Value> {
    args.get("sets")
        .and_then(|bag| bag.get(key))
        .or_else(|| args.get("fields").and_then(|bag| bag.get(key)))
        .or_else(|| args.get(key))
}

impl Input<'_> {
    fn build(&self, body: &mut Value) {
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
        derived.retain(|key, value| sent(self.args, key) != Some(value));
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
    map.retain(|key, _| !super::wire::is_attribute(key));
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
