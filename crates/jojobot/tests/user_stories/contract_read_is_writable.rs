//! **Contract: whatever a read serves, the write that sets it accepts as served.**
//!
//! One world uses every write option once. Every claim and thing that any read
//! serves is copied into the write that sets it, and lands. Every key it serves is
//! a published argument of that write, a named rename, or named read-only: a key
//! that is none of these is a new mismatch, and the case names it.
use super::dsl::{Session, Story};
use super::lists::{a_list_on_the_trip, add_entry};
use serde_json::{Value, json};

/// **Both verbs answer from the one gate**: an edit naming a copied placement
/// key reports it dropped as a capture does, so the two cannot drift.
#[tokio::test]
async fn an_edit_and_a_capture_report_the_same_dropped_key() {
    let (_story, s) = Story::begin_with_session("bot:gamma").await;
    a_list_on_the_trip(&s, "packing", json!({"tick": "sink"})).await;
    let tent = add_entry(&s, "list:packing", "tent poles", None).await;

    let captured = s
        .call(
            "capture",
            json!({"subject": "list:packing", "content": "stove",
                   "provenance": "testimony", "fields": {"order": "n"}}),
        )
        .await
        .json();
    let edited = s
        .call(
            "update_fact",
            json!({"address": tent, "content": "tent repacked", "fields": {"order": "n"}}),
        )
        .await
        .json();
    assert_eq!(captured["dropped_keys"], json!(["order"]), "{captured}");
    assert_eq!(edited["dropped_keys"], captured["dropped_keys"], "{edited}");
    assert!(captured["dropped_keys_note"].is_string(), "{captured}");
    assert_eq!(
        edited["dropped_keys_note"], captured["dropped_keys_note"],
        "{edited}"
    );
}

/// Served keys the write names differently: (verb, served, written, retired by).
const RENAMED: &[(&str, &str, &str, &str)] = &[
    (
        "capture",
        "edge",
        "shape",
        "the release 10 relation model (rule 718)",
    ),
    (
        "capture",
        "text",
        "content",
        "the release 10 vocabulary pass",
    ),
    (
        "update_entity",
        "id",
        "handle",
        "the release 10 vocabulary pass",
    ),
    (
        "update_entity",
        "alternateName",
        "aliases",
        "the release 10 vocabulary pass",
    ),
    (
        "update_entity",
        "fields",
        "sets",
        "the release 10 vocabulary pass",
    ),
];

/// What a receipt reports about its own write.
const RECEIPT: &[&str] = &[
    "changed",
    "reached_the_thing",
    "stayed_on_the_record",
    "success",
    "id",
    "a_key_stayed_off_the_thing",
    "dropped_keys",
    "dropped_keys_note",
    "address",
    "derived",
    "possible_subject_note",
    "teaching",
    "alternateName_count",
    "foldedNames_count",
];

/// Keys the server writes itself: a copy of one is dropped and named. The domain
/// decides the whole set; these three are the floor this case holds it to.
const SERVER_KEYS: &[&str] = &["engine_record", "merged_from", "retracts"];

/// A server key sent ALONE beside a caller key, which no served record shows:
/// (key, value). Each is copied as a claim's fields and must land with the caller
/// key kept and the server key dropped.
const ALONE: &[(&str, &str)] = &[
    ("merged_from", "thing:kappa"),
    ("retracts", "thing:sigma#f12"),
];

/// Served keys no write sets: (verb, served keys, why).
const READ_ONLY: &[(&str, &[&str], &str)] = &[
    ("capture", RECEIPT, "a receipt reports its own write"),
    ("update_entity", RECEIPT, "a receipt reports its own write"),
    (
        "capture",
        &[
            "address",
            "inserted_at",
            "written_at",
            "nth",
            "run",
            "revised",
            "revision_count",
        ],
        "the store's own identity and stamps",
    ),
    (
        "capture",
        &["status", "stands_for", "hit", "parent", "state"],
        "set by another verb, or a search envelope",
    ),
    (
        "update_entity",
        &["type", "boot", "parent"],
        "fixed when add_entity creates the thing",
    ),
    (
        "update_entity",
        &[
            "as_of",
            "connected",
            "held",
            "fields_backing_note",
            "foldedNames",
            "record_history",
            "entries",
            "facts",
            "records",
            "ticked",
        ],
        "an answer worked out from the claims, which capture and update_fact write",
    ),
];

/// A world that uses every write option once, so the reads serve every form.
async fn a_world_that_uses_every_write_option(s: &Session) {
    for (handle, name) in [
        ("thing:sigma", "Sigma"),
        ("thing:omega", "Omega"),
        ("thing:theta", "Theta"),
        ("thing:kappa", "Kappa"),
        ("thing:lambda", "Lambda"),
        ("place:delta", "Delta"),
        ("org:epsilon", "Epsilon"),
        ("event:zeta", "Zeta"),
    ] {
        s.add(handle, name).await;
    }
    let first = s.fact("thing:sigma", "plain claim").await;
    let with = |extra: Value| {
        let mut args = json!({"subject": "thing:sigma", "content": "a claim",
                              "provenance": "testimony"});
        args.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        args
    };
    s.call(
        "capture",
        with(json!({"sets": {"size": "big"}, "fields": {"note": "own"}})),
    )
    .await;
    s.call(
        "capture",
        with(json!({"provenance": "inference", "derived_from": first})),
    )
    .await;
    s.call("capture", with(json!({"happened_at": "2026-01-02"})))
        .await;
    for (shape, object) in [
        ("location", "place:delta"),
        ("membership", "org:epsilon"),
        ("attendance", "event:zeta"),
        ("about", "thing:omega"),
        ("connection", "thing:omega"),
    ] {
        s.fact_about("thing:sigma", "an edge", shape, object).await;
    }
    s.hedged("thing:sigma", "unsure").await;
    let gone = s.fact("thing:sigma", "to archive").await;
    s.supersede(&gone).await;
    let wrong = s.fact("thing:sigma", "to retract").await;
    s.retract(&wrong, "never true").await;
    s.fact("thing:sigma", "mentions @thing:omega here").await;
    let revised = s.fact("thing:sigma", "first wording").await;
    s.correct(&revised, "second wording").await;
    a_list_on_the_trip(s, "packing", json!({"tick": "sink"})).await;
    add_entry(s, "list:packing", "tent poles", None).await;
    s.fact("thing:kappa", "will merge").await;
    s.merge_entities("thing:kappa", "thing:theta", "same thing", None)
        .await;
}

/// Every claim-shaped and thing-shaped object in a read, with the verb that sets it.
fn records_in(read: &Value, found: &mut Vec<(&'static str, Value)>) {
    match read {
        Value::Array(items) => items.iter().for_each(|item| records_in(item, found)),
        Value::Object(map) => {
            let claim = map.contains_key("provenance")
                && (map.contains_key("content") || map.contains_key("text"));
            if claim {
                found.push(("capture", read.clone()));
            } else if map.contains_key("id") && map.contains_key("source") {
                found.push(("update_entity", read.clone()));
            }
            map.values().for_each(|value| records_in(value, found));
        }
        _ => {}
    }
}

#[tokio::test]
async fn whatever_a_read_serves_the_write_that_sets_it_accepts_as_served() {
    let story = Story::begin("bot:gamma").await;
    let s = story.session().await.asking_whole();
    a_world_that_uses_every_write_option(&s).await;
    let mut reads = vec![
        s.call("search", json!({"query": "edge"})).await.json(),
        s.call("list_entities", json!({"kind": "thing"}))
            .await
            .json(),
        s.call(
            "recall",
            json!({"subject": "thing:sigma", "history_record": "thing:sigma#f15"}),
        )
        .await
        .json(),
    ];
    for subject in ["thing:sigma", "thing:theta", "list:packing"] {
        let facts = json!({"subject": subject, "facts": true, "details": true});
        reads.push(s.call("recall", facts).await.json());
    }
    assert!(
        SERVER_KEYS
            .iter()
            .all(|k| jojobot_domain::memory::copied_read_key(None, k))
    );
    let mut records = Vec::new();
    assert_eq!(reads.len(), 6, "all seeded read sources must be exercised");
    for (read, (source, claim, thing)) in reads.iter().zip([
        ("search", true, None),
        ("listing", false, Some("thing:sigma")),
        ("history", true, Some("thing:sigma")),
        ("sigma", true, Some("thing:sigma")),
        ("theta", true, Some("thing:theta")),
        ("list", true, Some("list:packing")),
    ]) {
        let first = records.len();
        records_in(read, &mut records);
        let served = &records[first..];
        if claim {
            assert!(
                served.iter().any(|(verb, _)| *verb == "capture"),
                "{source} must contribute a served claim before synthetic controls"
            );
        }
        if let Some(id) = thing {
            assert!(
                served
                    .iter()
                    .any(|(verb, record)| *verb == "update_entity" && record["id"] == id),
                "{source} must contribute the seeded thing {id} before synthetic controls"
            );
        }
    }
    for (key, value) in ALONE {
        let fields = json!({ (*key): *value, "source": "copied account" });
        let copy =
            json!({"content": format!("{key} alone"), "provenance": "testimony", "fields": fields});
        records.push(("capture", copy));
    }
    // Every served account is also copied with a caller key beside its server keys.
    let accounts: Vec<Value> = records
        .iter()
        .filter(|(verb, record)| {
            let fields = record["fields"].as_object();
            *verb == "capture"
                && fields.is_some_and(|f| {
                    f.keys()
                        .any(|k| jojobot_domain::memory::copied_read_key(None, k))
                })
        })
        .map(|(_, record)| {
            let mut copy = record.clone();
            copy["fields"]["source"] = json!("copied account");
            copy.as_object_mut().expect("a record").remove("address");
            copy
        })
        .collect();
    records.extend(accounts.into_iter().map(|copy| ("capture", copy)));
    assert!(
        RENAMED.iter().all(|row| !row.3.is_empty())
            && READ_ONLY.iter().all(|row| !row.2.is_empty())
    );

    // ── every served key is taken by its write, renamed, or read-only ────────
    let (mut unaccounted, mut landed) = (Vec::new(), Vec::new());
    for (verb, record) in &records {
        let mut args = serde_json::Map::new();
        for (key, value) in record.as_object().expect("a record is an object") {
            let rename = RENAMED.iter().find(|row| row.0 == *verb && row.1 == key);
            let written = rename.map_or(key.as_str(), |row| row.2);
            let read_only = READ_ONLY
                .iter()
                .any(|row| row.0 == *verb && row.1.contains(&key.as_str()));
            if key == "edge" {
                args.insert("shape".into(), value["type"].clone());
                args.insert("object".into(), value["object"].clone());
            } else if s.takes(verb, written).await {
                args.insert(written.into(), value.clone());
            } else if !read_only {
                unaccounted.push(format!("{verb}: {key}"));
            }
        }
        // A claim lands on another thing; a thing is written back onto itself.
        if *verb == "capture" && args.contains_key("content") {
            args.insert("subject".into(), json!("thing:lambda"));
        } else if *verb == "update_entity" {
            args.insert("handle".into(), record["id"].clone());
        } else {
            continue;
        }
        let receipt = s.attempt(verb, Value::Object(args.clone())).await;
        landed.push((*verb, args, receipt));
    }
    for (verb, _, receipt) in &landed {
        for key in receipt.as_object().expect("a receipt is an object").keys() {
            let read_only = READ_ONLY
                .iter()
                .any(|r| r.0 == *verb && r.1.contains(&key.as_str()));
            if !read_only && !s.takes(verb, key).await {
                unaccounted.push(format!("{verb} receipt: {key}"));
            }
        }
    }
    unaccounted.sort();
    unaccounted.dedup();
    assert!(unaccounted.is_empty(), "{unaccounted:#?}");

    // ── and what lands reads back as sent, unless the receipt named it dropped ─
    let mut changed = Vec::new();
    for (verb, args, receipt) in &landed {
        let held = if receipt["status"] == "blocked" {
            changed.push(format!("{verb} refused {args:?}: {receipt}"));
            continue;
        } else if *verb == "capture" {
            // The lambda claims are numbered in landing order: read the one page.
            let n = receipt["address"]
                .as_str()
                .and_then(|a| a.rsplit('f').next());
            let at = n.and_then(|n| n.parse::<u32>().ok()).unwrap_or(1) - 1;
            let page = json!({"subject": "thing:lambda", "facts": true, "details": true,
                              "offset": at, "limit": 1});
            s.call("recall", page).await.json()["objects"][0]["facts"][0].clone()
        } else {
            let thing = s
                .call("recall", json!({"subject": args["handle"]}))
                .await
                .json();
            thing["objects"][0].clone()
        };
        let dropped = receipt["dropped_keys"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        if *verb == "capture" {
            // The dropped keys are exactly the server keys sent, with the server's note.
            let mut sent: Vec<&str> = ["fields", "sets"]
                .iter()
                .filter_map(|bag| args.get(*bag)?.as_object())
                .flat_map(|bag| bag.keys().map(String::as_str))
                .filter(|k| jojobot_domain::memory::copied_read_key(None, k))
                .collect();
            let mut got: Vec<&str> = dropped.iter().filter_map(Value::as_str).collect();
            sent.sort();
            got.sort();
            let noted = receipt["dropped_keys_note"].as_str().unwrap_or("");
            if got != sent || (!got.is_empty() && !noted.contains("server")) {
                changed.push(format!(
                    "{verb} dropped {got:?} of {sent:?}, note {noted:?}"
                ));
            }
        }
        for (key, sent) in args {
            let renamed = RENAMED.iter().find(|row| row.0 == *verb && row.2 == key);
            let served = renamed.map_or(key.as_str(), |row| row.1);
            let served = if held.get(key).is_some() { key } else { served };
            let kept = match key.as_str() {
                "shape" => &held["edge"]["type"],
                "object" => &held["edge"]["object"],
                _ => &held[served],
            };
            let lost: Vec<String> = match sent
                .as_object()
                .filter(|_| key == "fields" || key == "sets")
            {
                // On a claim: a server key must be dropped, a dropped key must read
                // back absent, any other key as sent. A thing may already hold the
                // value, so a dropped key there is only not sent on.
                Some(bag) => bag
                    .iter()
                    .filter(|(k, v)| {
                        let gone = dropped.contains(&json!(k));
                        let server = jojobot_domain::memory::copied_read_key(None, k);
                        if *verb != "capture" {
                            return !gone && kept.get(k) != Some(v);
                        }
                        gone != server
                            || if gone {
                                kept.get(k).is_some()
                            } else {
                                kept.get(k) != Some(v)
                            }
                    })
                    .map(|(k, _)| k.clone())
                    .collect(),
                None if kept == sent || (sent == &json!([]) && kept.is_null()) => vec![],
                None => vec![key.clone()],
            };
            if !lost.is_empty() {
                changed.push(format!(
                    "{verb} sent {key} {sent} and read back {kept} in {held}"
                ));
            }
        }
    }
    // A copy of an account leaves the original account as it was.
    for (_, record) in records.iter().filter(|(verb, _)| *verb == "capture") {
        let (Some(address), Some(fields)) =
            (record["address"].as_str(), record["fields"].as_object())
        else {
            continue;
        };
        // A list serves its claims as entries, which a page of facts does not hold.
        if let (Some((subject, n)), true) = (
            address
                .split_once("#f")
                .filter(|(of, _)| !of.starts_with("list:")),
            fields
                .keys()
                .any(|k| jojobot_domain::memory::copied_read_key(None, k)),
        ) {
            let at = n.parse::<u32>().unwrap_or(1) - 1;
            let page = json!({"subject": subject, "facts": true, "details": true, "offset": at, "limit": 1});
            let held = s.call("recall", page).await.json()["objects"][0]["facts"][0].clone();
            if held["fields"] != record["fields"] {
                changed.push(format!(
                    "the account {address} changed after a copy: {held}"
                ));
            }
        }
    }
    assert!(changed.is_empty(), "{}", changed.join("\n"));
}
