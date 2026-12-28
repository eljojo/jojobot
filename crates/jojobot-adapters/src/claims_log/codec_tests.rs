use jojobot_domain::testing::*;
use std::collections::BTreeMap;

use jiff::civil::date;
use jojobot_domain::actor::Actor;
use jojobot_domain::app::{AppId, AppStamp};
use jojobot_domain::log::claims::{
    ClaimBody, ClaimEvent, FieldValue, KeyId, KindId, MovedRecord, MovedWrite, ObjectBody,
    ObjectSnapshot,
};
use jojobot_domain::log::{Event, ObjectId, RecordId, RequestId, RunId, SessionCardId};
use jojobot_domain::memory::types::{DeclaredType, Field, Fold, Kinds, Origin, ValueType};
use jojobot_domain::memory::{
    ClaimAttributes, EntityKind, FactStatus, Provenance, Receipt, Standing, WriteClass,
};

use crate::codec::{CodecError as DecodeError, encode_own as encode};

fn decode_own(bytes: &[u8]) -> Result<Option<Event<ClaimEvent>>, DecodeError> {
    crate::codec::decode_own(bytes)
}

fn decode(bytes: &[u8]) -> Result<Event<ClaimEvent>, DecodeError> {
    decode_own(bytes).map(|event| event.expect("a claims event"))
}

/// **Every shape the claims family stores.** A new shape is added here and to the enum.
const SHAPES: [&str; 16] = [
    "ObjectCreated",
    "ObjectRevised",
    "ObjectBaselined",
    "ObjectWriteObserved",
    "AddressBound",
    "AddressRetired",
    "ObjectsMerged",
    "ObjectRedirected",
    "MergeNumbersLeftEmpty",
    "ImportCompleted",
    "RecordCreated",
    "RecordRevised",
    "FieldWritten",
    "FieldRemoved",
    "TypeDeclared",
    "TypeWithdrawn",
];

/// **The shapes serde itself says `ClaimEvent` has**, read from the error it gives for a name it
/// does not know. A case holds [`SHAPES`] to this list, so a variant added to the enum and left
/// out of the inventory fails there instead of passing with every hand-kept list one short.
fn shapes_of_the_enum() -> Vec<String> {
    let error = serde_json::from_str::<ClaimEvent>(r#"{"shape":"NoSuchShape"}"#)
        .expect_err("a shape the enum does not have is refused")
        .to_string();
    error
        .split('`')
        .skip(3)
        .step_by(2)
        .map(str::to_string)
        .collect()
}

fn object(key: &str) -> ObjectId {
    ObjectId(key.to_string())
}

fn record(key: &str) -> RecordId {
    RecordId(key.to_string())
}

fn body() -> ObjectBody {
    ObjectBody {
        kind: KindId("person".into()),
        parent: Some(object("k0")),
        name: "person:homer".into(),
        source: "operator".into(),
        aliases: vec!["Homie".into()],
        boot: Some("on-demand".into()),
        metadata: BTreeMap::from([("crm".to_string(), "c7".to_string())]),
        archived: false,
        bound_to: AppId::parse("watchbot").ok(),
    }
}

fn snapshot() -> ObjectSnapshot {
    ObjectSnapshot {
        kind: "person".into(),
        name: "Homer".into(),
        source: "operator".into(),
        crm: Some("c7".into()),
        parent: Some(object("k0")),
        boot: "on-demand".into(),
        archived_reason: Some("moved".into()),
        archived_at: Some("2026-11-04".into()),
        merged_into: Some(object("k9")),
        aliases: vec!["Homie".into()],
        prose: "likes donuts".into(),
    }
}

fn claim() -> ClaimBody {
    build_claim_body("f1", object("k1"), "likes donuts", date(2026, 11, 5))
        .with_details(Some("since the wedding".into()))
        .with_provenance(Provenance::Testimony)
        .with_standing(Standing::Settled)
        .with_status(FactStatus::Active)
        .with_attributes(ClaimAttributes {
            happened_at: Some(date(2026, 11, 1)),
            happened_through: Some(date(2026, 11, 2)),
            stale_after: Some(date(2026, 12, 1)),
        })
        .with_edge(Some(("about".into(), object("k2"))))
        .with_derived_from(Some(record("r0")))
        .with_refs(vec![object("k3")])
        .with_stands_for(vec![record("r9")])
        .with_receipt(Some(Receipt::Confirmed {
            on: date(2026, 11, 5),
            at: "message m1".into(),
        }))
        .with_app(Some(AppStamp {
            app: "watchbot".into(),
            grant: "write".into(),
            received_at: "2026-11-05T01:00:00Z".into(),
        }))
        .with_inserted_at("2026-11-05T01:00:00Z".parse().ok())
}

fn declaration() -> DeclaredType {
    // A declaration's kinds are read back by the shipped kinds' names.
    DeclaredType {
        name: "tally".into(),
        fields: vec![
            Field {
                key: "visits".into(),
                holds: ValueType::Number,
                points_at: None,
                folds: Fold::Sum,
                required: true,
                list: false,
                one_of: None,
            },
            Field {
                key: "owner".into(),
                holds: ValueType::Reference,
                points_at: Kinds::any_of(&[EntityKind::PERSON, EntityKind::BOT]),
                folds: Fold::Newest,
                required: false,
                list: true,
                one_of: Some(vec!["a".into(), "b".into()]),
            },
        ],
        origin: Origin::Declared,
        must: Some("a tally counts".into()),
    }
}

/// One event of every kind the family has, each carrying a value in every field.
pub(crate) fn every_kind() -> Vec<ClaimEvent> {
    vec![
        ClaimEvent::ObjectCreated {
            object: object("k1"),
            body: body(),
        },
        ClaimEvent::ObjectRevised {
            object: object("k1"),
            body: body(),
        },
        ClaimEvent::ObjectBaselined {
            object: object("k1"),
            body: body(),
        },
        ClaimEvent::ObjectWriteObserved {
            object: object("k1"),
            filed_under: "person:homer".into(),
            ordinal: 3,
            snapshot: Some(snapshot()),
        },
        ClaimEvent::ObjectWriteObserved {
            object: object("k1"),
            filed_under: "person:homer".into(),
            ordinal: 4,
            snapshot: None,
        },
        ClaimEvent::AddressBound {
            object: object("k1"),
            address: "person:homer".into(),
        },
        ClaimEvent::AddressRetired {
            object: object("k1"),
            address: "person:marge".into(),
            day: date(2026, 3, 9),
        },
        ClaimEvent::ObjectsMerged {
            folded: object("k2"),
            survivor: object("k1"),
            records: vec![MovedRecord {
                record: record("r1"),
                label: "f4".into(),
            }],
            writes: vec![MovedWrite {
                record: record("r1"),
                key: KeyId("visits".into()),
                from_ordinal: 2,
                ordinal: 5,
            }],
        },
        ClaimEvent::ObjectRedirected {
            folded: object("k2"),
            survivor: object("k1"),
        },
        ClaimEvent::MergeNumbersLeftEmpty { count: 2 },
        ClaimEvent::ImportCompleted { events: 7 },
        ClaimEvent::RecordCreated {
            record: record("r1"),
            claim: claim(),
        },
        ClaimEvent::RecordRevised {
            record: record("r1"),
            claim: claim(),
        },
        ClaimEvent::FieldWritten {
            record: record("r1"),
            subject: object("k1"),
            key: KeyId("visits".into()),
            ordinal: 2,
            class: WriteClass::Sets,
            write: FieldValue::Set("3".into()),
            targets: vec![object("k3")],
        },
        ClaimEvent::FieldWritten {
            record: record("r1"),
            subject: object("k1"),
            key: KeyId("visits".into()),
            ordinal: 3,
            class: WriteClass::Stays,
            write: FieldValue::Clear,
            targets: Vec::new(),
        },
        ClaimEvent::FieldRemoved {
            record: record("r1"),
            subject: object("k1"),
            key: KeyId("visits".into()),
            ordinal: 4,
            class: WriteClass::Stays,
            targets: Vec::new(),
        },
        ClaimEvent::TypeDeclared {
            kind: object("k5"),
            declaration: declaration(),
        },
        ClaimEvent::TypeWithdrawn { kind: object("k5") },
    ]
}

pub(crate) fn enveloped(payload: ClaimEvent) -> Event<ClaimEvent> {
    Event {
        event_kind: "whatever the caller wrote".into(),
        meaning_version: 99,
        actor: Some(Actor::Operator),
        run: Some(RunId("run-a".into())),
        session_card: Some(SessionCardId("card-1".into())),
        request: Some(RequestId("request-1".into())),
        occurred_at: "2026-11-05T01:00:00Z".parse().ok(),
        written_at: "2026-11-05T01:00:01Z".parse().ok(),
        imported_source_time: "2026-10-01T00:00:00Z".parse().ok(),
        payload,
    }
}

/// **Retire a supplied view that carries the operator's name.** The State
/// replayed through the codec must equal the live one after the retirement. The
/// operator then renames the retired thing back to the shipped name and the build
/// supplies it again: no overlay left behind may return over that rename.
/// With `cleared`, a second claim clears the name before the retirement, so the
/// newest write of the key is not the claim that holds it.
fn retire_an_overlaid_view(cleared: bool) {
    use jojobot_domain::log::claims::{State, supplied};
    use jojobot_domain::memory::owned::{OVERLAY_NAME, Provision, Provisions};
    use jojobot_domain::memory::{Entity, EntityId, EntityKind};

    let provisions = Provisions::new(vec![Provision::record(
        Entity {
            id: EntityId("view:loops".into()),
            kind: EntityKind::VIEW,
            name: "Loops".into(),
            source: "shipped".into(),
            aliases: vec![],
            folded_names: vec![],
            parent: None,
            boot: Default::default(),
            badge: None,
            archived: None,
            merged_into: None,
            crm: None,
        },
        BTreeMap::new(),
    )]);
    let mut events = supplied::reconcile(&State::default(), &provisions, date(2026, 4, 1));
    let mut live = State::replay(&events);
    let identity = live.resolve("view:loops").expect("supplied handle").clone();
    let mut note = claim();
    note.home = identity.clone();
    note.edge = None;
    note.refs.clear();
    note.stands_for.clear();
    note.derived_from = None;
    let mut overlay = vec![
        enveloped(ClaimEvent::RecordCreated {
            record: record("operator-note"),
            claim: note,
        }),
        enveloped(ClaimEvent::FieldWritten {
            record: record("operator-note"),
            subject: identity.clone(),
            key: KeyId(OVERLAY_NAME.into()),
            ordinal: 1,
            class: WriteClass::Sets,
            write: FieldValue::Set("Weekly rounds".into()),
            targets: vec![],
        }),
    ];
    if cleared {
        let mut second = claim();
        second.label = "f2".into();
        second.home = identity.clone();
        second.edge = None;
        second.refs.clear();
        second.stands_for.clear();
        second.derived_from = None;
        overlay.push(enveloped(ClaimEvent::RecordCreated {
            record: record("second-note"),
            claim: second,
        }));
        overlay.push(enveloped(ClaimEvent::FieldWritten {
            record: record("second-note"),
            subject: identity,
            key: KeyId(OVERLAY_NAME.into()),
            ordinal: 2,
            class: WriteClass::Sets,
            write: FieldValue::Clear,
            targets: vec![],
        }));
    }
    for event in &overlay {
        live.apply(event);
    }
    events.extend(overlay);
    let retired = supplied::reconcile(&live, &Provisions::default(), date(2026, 4, 2));
    assert!(
        retired.iter().any(|event| matches!(
            &event.payload,
            ClaimEvent::FieldWritten { key, .. } if key.0 == OVERLAY_NAME
        )),
        "the retirement must take the overlay off"
    );
    for event in &retired {
        live.apply(event);
    }
    events.extend(retired);
    let stored: Vec<_> = events
        .iter()
        .map(|event| decode(&encode(event)).expect("stored event"))
        .collect();
    let replayed = State::replay(&stored);
    assert_eq!(
        serde_json::to_value(&replayed).unwrap(),
        serde_json::to_value(&live).unwrap(),
        "replay through the log codec must preserve the live State after removal"
    );
    let identity = live.resolve("view:loops").expect("retired handle").clone();
    let mut renamed = live.object(&identity).expect("the retired thing").clone();
    assert_eq!(renamed.name, "Weekly rounds", "retirement keeps the name");
    renamed.name = "Loops".into();
    live.apply(&enveloped(ClaimEvent::ObjectRevised {
        object: identity,
        body: renamed,
    }));
    for event in &supplied::reconcile(&live, &provisions, date(2026, 4, 3)) {
        live.apply(event);
    }
    let back = live
        .entity(&EntityId("view:loops".into()))
        .expect("the view is supplied again");
    assert_eq!(
        back.name, "Loops",
        "a retired overlay returned over the rename"
    );
}

#[test]
fn replay_after_supplied_overlay_removal_matches_the_live_state() {
    retire_an_overlaid_view(false);
}

#[test]
fn replay_matches_when_a_second_claim_cleared_the_overlay_before_retirement() {
    retire_an_overlaid_view(true);
}

/// **Every kind of claims event comes back as it went in**, the envelope's actor,
/// run and moments with it. The State reads those off the envelope, so a codec
/// that dropped one would change what the State says. The kind and the meaning
/// version are the codec's own: the caller's are replaced.
#[test]
fn every_kind_of_claims_event_round_trips_with_its_envelope() {
    for payload in every_kind() {
        let event = enveloped(payload);
        let stored = encode(&event);
        let read = decode(&stored).expect("a stored event reads back");
        assert_eq!(read.payload, event.payload, "{event:?}");
        assert_eq!(read.actor, event.actor);
        assert_eq!(read.run, event.run);
        assert_eq!(read.session_card, event.session_card);
        assert_eq!(read.request, event.request);
        assert_eq!(read.occurred_at, event.occurred_at);
        assert_eq!(read.written_at, event.written_at);
        assert_eq!(read.imported_source_time, event.imported_source_time);
        assert_eq!(read.meaning_version, 1);
        assert!(read.event_kind.starts_with("Claims"), "{}", read.event_kind);
        assert_eq!(
            decode_own(&stored).expect("own reads").expect("own kind"),
            read
        );
    }
}

#[test]
fn text_bytes_in_claim_events_keep_the_words_and_provenance() {
    for provenance in [Provenance::Testimony, Provenance::Inference] {
        let claim = claim()
            .with_content(r#"a|b café ❓ and c:\dir\file with a trailing \"#.into())
            .with_details(Some("First.\n\n    indented\r\nLast. \"quoted\" \\".into()))
            .with_provenance(provenance);
        for payload in [
            ClaimEvent::RecordCreated {
                record: record("r1"),
                claim: claim.clone(),
            },
            ClaimEvent::RecordRevised {
                record: record("r1"),
                claim,
            },
        ] {
            let event = enveloped(payload);
            assert_eq!(decode(&encode(&event)).unwrap().payload, event.payload);
        }
    }
}

/// **A stored claim that leaves an optional key out reads as one that stores it as null.**
/// A stored claim that leaves a list out does not read: the error says the build does
/// not know the event.
#[test]
fn a_stored_claim_may_leave_an_optional_key_out_and_may_not_leave_a_list_out() {
    let event = enveloped(ClaimEvent::RecordCreated {
        record: record("r1"),
        claim: build_claim_body("f1", object("k1"), "likes donuts", date(2026, 11, 5)),
    });
    let stored: serde_json::Value = serde_json::from_slice(&encode(&event)).expect("json");
    let without = |key: &str| {
        let mut omitted = stored.clone();
        omitted["payload"]["claim"]
            .as_object_mut()
            .expect("a claim")
            .remove(key)
            .expect("the key was stored");
        decode(&serde_json::to_vec(&omitted).expect("json"))
    };
    for key in [
        "app",
        "derived_from",
        "details",
        "edge",
        "happened_at",
        "happened_through",
        "inserted_at",
        "receipt",
        "stale_after",
    ] {
        let read = without(key).unwrap_or_else(|why| panic!("{key} left out: {why:?}"));
        assert_eq!(read.payload, event.payload, "{key} left out");
    }
    for key in ["refs", "stands_for"] {
        assert!(
            matches!(without(key), Err(DecodeError::Unreadable { .. })),
            "{key} left out"
        );
    }
}

/// **Each kind has a name of its own.** Two kinds that shared one could not be
/// told apart by a reader that looks only at the envelope.
#[test]
fn each_kind_names_itself_once() {
    let mut names: Vec<String> = every_kind()
        .into_iter()
        .map(|payload| {
            let stored = encode(&enveloped(payload));
            decode(&stored).expect("reads").event_kind
        })
        .collect();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), 16, "{names:?}");
}

/// **Another family's event is that family's to read**, and a claims kind this
/// build does not know is an error and never skipped.
#[test]
fn another_familys_kind_is_passed_over_and_an_unknown_claims_kind_is_an_error() {
    let teaching = br#"{"event_kind":"TeachingRecorded","meaning_version":1,"payload":{}}"#;
    assert!(
        decode_own(teaching)
            .expect("a kind of another family")
            .is_none()
    );

    let future = br#"{"event_kind":"ClaimsSomethingNew","meaning_version":1,"actor":null,"run":null,"session_card":null,"request":null,"part":null,"occurred_at":null,"written_at":null,"imported_source_time":null,"payload":{"shape":"SomethingNew"}}"#;
    assert!(matches!(
        decode_own(future),
        Err(DecodeError::Unreadable { kind, .. }) if kind == "ClaimsSomethingNew"
    ));

    let later = br#"{"event_kind":"ClaimsAddressBound","meaning_version":2,"actor":null,"run":null,"session_card":null,"request":null,"part":null,"occurred_at":null,"written_at":null,"imported_source_time":null,"payload":{}}"#;
    assert!(matches!(decode_own(later), Err(DecodeError::Unknown(_, 2))));
}

/// **A kind that does not match its payload is not read.**
#[test]
fn a_kind_that_does_not_match_its_payload_is_unknown() {
    let stored = encode(&enveloped(ClaimEvent::AddressBound {
        object: object("k1"),
        address: "person:homer".into(),
    }));
    let text = String::from_utf8(stored).expect("json is text");
    let forged = text.replace("ClaimsAddressBound", "ClaimsAddressRetired");
    assert!(matches!(
        decode(forged.as_bytes()),
        Err(DecodeError::Unknown(_, 1))
    ));
}

/// **A stored token this build cannot read is unreadable and the error names the token.** The
/// text reaches the replay's and the snapshot's refusals.
#[test]
fn a_stored_token_that_names_nothing_is_unreadable_and_named() {
    for (event, from, to, named) in [
        (
            ClaimEvent::TypeDeclared {
                kind: object("k5"),
                declaration: declaration(),
            },
            "\"holds\":\"number\"",
            "\"holds\":\"nonsense\"",
            "nonsense",
        ),
        (
            ClaimEvent::FieldRemoved {
                record: record("r1"),
                subject: object("k1"),
                key: KeyId("visits".into()),
                ordinal: 4,
                class: WriteClass::Stays,
                targets: vec![],
            },
            "\"class\":\"stays\"",
            "\"class\":\"nonsense\"",
            "nonsense",
        ),
        (
            ClaimEvent::FieldWritten {
                record: record("r1"),
                subject: object("k1"),
                key: KeyId("visits".into()),
                ordinal: 5,
                class: WriteClass::Sets,
                write: FieldValue::Set("3".into()),
                targets: vec![],
            },
            "\"class\":\"sets\"",
            "\"class\":\"nonsense\"",
            "nonsense",
        ),
    ] {
        let stored = String::from_utf8(encode(&enveloped(event))).expect("json is text");
        assert!(stored.contains(from), "{stored}");
        let forged = stored.replace(from, to);
        match decode(forged.as_bytes()) {
            Err(DecodeError::Unreadable { why, .. }) => assert!(why.contains(named), "{why}"),
            other => panic!("expected an unreadable event, got {other:?}"),
        }
    }
}

/// **The stored spelling is pinned.** Nothing outside this process declares the
/// kind names or the payload keys, and a record already in the log cannot fail a
/// test, so a renamed constant would move both sides of a round trip together and
/// leave every stored event unreadable. These literals are the spelling.
#[test]
fn the_stored_spelling_is_pinned() {
    let names: Vec<String> = every_kind()
        .into_iter()
        .map(|payload| {
            let stored = encode(&enveloped(payload));
            let value: serde_json::Value = serde_json::from_slice(&stored).expect("json");
            value["event_kind"].as_str().expect("a kind").to_string()
        })
        .collect();
    assert_eq!(
        names,
        [
            "ClaimsObjectCreated",
            "ClaimsObjectRevised",
            "ClaimsObjectBaselined",
            "ClaimsObjectWriteObserved",
            "ClaimsObjectWriteObserved",
            "ClaimsAddressBound",
            "ClaimsAddressRetired",
            "ClaimsObjectsMerged",
            "ClaimsObjectRedirected",
            "ClaimsMergeNumbersLeftEmpty",
            "ClaimsImportCompleted",
            "ClaimsRecordCreated",
            "ClaimsRecordRevised",
            "ClaimsFieldWritten",
            "ClaimsFieldWritten",
            "ClaimsFieldRemoved",
            "ClaimsTypeDeclared",
            "ClaimsTypeWithdrawn",
        ]
    );
    let written = encode(&enveloped(ClaimEvent::FieldWritten {
        record: record("r1"),
        subject: object("k1"),
        key: KeyId("visits".into()),
        ordinal: 2,
        class: WriteClass::Sets,
        write: FieldValue::Set("3".into()),
        targets: vec![object("k3")],
    }));
    let value: serde_json::Value = serde_json::from_slice(&written).expect("json");
    assert_eq!(
        value["payload"],
        serde_json::json!({
            "shape": "FieldWritten",
            "record": "r1",
            "subject": "k1",
            "key": "visits",
            "ordinal": 2,
            "class": "sets",
            "write": "3",
            "targets": ["k3"],
        })
    );
    assert_eq!(value["meaning_version"], 1);
}

/// **The stored payload of every shape is pinned by literal.** Each literal is the
/// payload a real event of that shape stores; a renamed key, tag or token moves
/// the stored form and every event already in the log with it, so none of these
/// may follow a rename. The shapes the family stores are the shape list, and the
/// events, the literals and that list all name the same sixteen.
#[test]
fn the_stored_payload_of_every_shape_is_pinned() {
    use serde_json::json;
    let body = json!({
        "aliases": ["Homie"], "archived": false, "boot": "on-demand", "bound_to": "watchbot",
        "kind": "person", "metadata": {"crm": "c7"}, "name": "person:homer",
        "parent": "k0", "source": "operator",
    });
    let snapshot = json!({
        "aliases": ["Homie"], "archived_at": "2026-11-04", "archived_reason": "moved",
        "boot": "on-demand", "crm": "c7", "kind": "person", "merged_into": "k9",
        "name": "Homer", "parent": "k0", "prose": "likes donuts", "source": "operator",
    });
    let claim = json!({
        "app": {"app": "watchbot", "grant": "write", "received_at": "2026-11-05T01:00:00Z"},
        "content": "likes donuts", "derived_from": "r0", "details": "since the wedding",
        "edge": ["about", "k2"], "happened_at": "2026-11-01", "happened_through": "2026-11-02",
        "home": "k1", "inserted_at": "2026-11-05T01:00:00Z", "label": "f1",
        "provenance": "testimony",
        "receipt": {"confirmed": {"at": "message m1", "on": "2026-11-05"}},
        "recorded_at": "2026-11-05", "refs": ["k3"], "stale_after": "2026-12-01",
        "standing": "settled", "stands_for": ["r9"], "status": "active",
    });
    let pinned = [
        json!({"shape": "ObjectCreated", "object": "k1", "body": body}),
        json!({"shape": "ObjectRevised", "object": "k1", "body": body}),
        json!({"shape": "ObjectBaselined", "object": "k1", "body": body}),
        json!({"shape": "ObjectWriteObserved", "object": "k1", "filed_under": "person:homer",
               "ordinal": 3, "snapshot": snapshot}),
        json!({"shape": "ObjectWriteObserved", "object": "k1", "filed_under": "person:homer",
               "ordinal": 4, "snapshot": null}),
        json!({"shape": "AddressBound", "object": "k1", "address": "person:homer"}),
        json!({"shape": "AddressRetired", "object": "k1", "address": "person:marge",
               "day": "2026-03-09"}),
        json!({"shape": "ObjectsMerged", "folded": "k2", "survivor": "k1",
               "records": [{"label": "f4", "record": "r1"}],
               "writes": [{"from_ordinal": 2, "key": "visits", "ordinal": 5, "record": "r1"}]}),
        json!({"shape": "ObjectRedirected", "folded": "k2", "survivor": "k1"}),
        json!({"shape": "MergeNumbersLeftEmpty", "count": 2}),
        json!({"shape": "ImportCompleted", "events": 7}),
        json!({"shape": "RecordCreated", "record": "r1", "claim": claim}),
        json!({"shape": "RecordRevised", "record": "r1", "claim": claim}),
        json!({"shape": "FieldWritten", "record": "r1", "subject": "k1", "key": "visits",
               "ordinal": 2, "class": "sets", "write": "3", "targets": ["k3"]}),
        json!({"shape": "FieldWritten", "record": "r1", "subject": "k1", "key": "visits",
               "ordinal": 3, "class": "stays", "write": null, "targets": []}),
        json!({"shape": "FieldRemoved", "record": "r1", "subject": "k1", "key": "visits",
               "ordinal": 4, "class": "stays", "targets": []}),
        json!({"shape": "TypeDeclared", "kind": "k5", "declaration": {
            "fields": [
                {"folds": "sum", "holds": "number", "key": "visits", "list": false,
                 "one_of": null, "points_at": null, "required": true},
                {"folds": "newest", "holds": "reference", "key": "owner", "list": true,
                 "one_of": ["a", "b"], "points_at": "person|bot", "required": false},
            ],
            "must": "a tally counts", "name": "tally", "origin": "declared"}}),
        json!({"shape": "TypeWithdrawn", "kind": "k5"}),
    ];
    let stored: Vec<serde_json::Value> = every_kind()
        .into_iter()
        .map(|payload| {
            let bytes = encode(&enveloped(payload));
            let value: serde_json::Value = serde_json::from_slice(&bytes).expect("json");
            value["payload"].clone()
        })
        .collect();
    assert_eq!(stored, pinned);

    let shapes_of = |values: &[serde_json::Value]| -> std::collections::BTreeSet<String> {
        values
            .iter()
            .map(|value| value["shape"].as_str().expect("a shape").to_string())
            .collect()
    };
    let listed: std::collections::BTreeSet<String> =
        SHAPES.iter().map(|shape| shape.to_string()).collect();
    assert_eq!(listed.len(), 16);
    assert_eq!(shapes_of(&stored), listed, "an event of every shape stored");
    assert_eq!(
        shapes_of(&pinned),
        listed,
        "a literal for every shape stored"
    );
}

/// **The inventory of shapes is the enum's own list.** The inventory and the events the cases
/// build are kept by hand; a variant added to the payload and left out of them would pass every
/// case that compares one hand-kept list with another. Serde names the variants it has, and the
/// inventory must be exactly those.
#[test]
fn the_shape_inventory_is_the_list_the_payload_enum_has() {
    let mut inventory: Vec<String> = SHAPES.iter().map(|shape| shape.to_string()).collect();
    let mut enum_has = shapes_of_the_enum();
    assert!(!enum_has.is_empty(), "serde named no shape");
    inventory.sort();
    enum_has.sort();
    assert_eq!(inventory, enum_has);
}

/// **The variants of `ClaimEvent` itself**, read from the enum's source in the domain crate. The
/// inventory above is held to the private wire enum, so a variant added to `ClaimEvent` and
/// encoded through a variant that already exists passed every case that compared the wire enum
/// with its own list. The enum's own variants are the list this reads, with nothing kept by hand.
fn claim_event_variants() -> Vec<String> {
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../jojobot-domain/src/log/claims.rs");
    let text = std::fs::read_to_string(source).expect("the domain source reads");
    let body = text
        .split("pub enum ClaimEvent {")
        .nth(1)
        .expect("the enum is in the source");
    variants_in(body)
}

/// The variant names at the top level of an enum body. A raw identifier (`r#Name`) is the
/// variant `Name`: serde spells it without the prefix.
fn variants_in(body: &str) -> Vec<String> {
    body.lines()
        .skip(1)
        .take_while(|line| *line != "}")
        .filter(|line| line.starts_with("    ") && !line.starts_with("     "))
        .map(|line| line.trim().trim_start_matches("r#"))
        .filter(|name| name.chars().next().is_some_and(char::is_uppercase))
        .map(|name| name.chars().take_while(|c| c.is_alphanumeric()).collect())
        .collect()
}

#[test]
fn a_raw_identifier_is_a_variant_under_its_plain_name() {
    let body = "{\n    Plain,\n    r#Raw { x: u8 },\n    // a comment\n}\n";
    assert_eq!(
        variants_in(body),
        vec!["Plain".to_string(), "Raw".to_string()]
    );
}

/// **Every variant of `ClaimEvent` is a shape the wire enum has under the same name.** A new event
/// encoded through an existing wire variant, or a wire variant renamed, makes the two lists differ.
#[test]
fn every_claim_event_variant_is_a_shape_of_its_own_on_the_wire() {
    let mut events = claim_event_variants();
    let mut wire = shapes_of_the_enum();
    assert_eq!(
        events.len(),
        16,
        "the variants read from the source: {events:?}"
    );
    events.sort();
    wire.sort();
    assert_eq!(events, wire);
}

/// **A stored claim keeps the order of its keys and spells a value nobody gave as
/// `null`.** The payload pin above compares parsed values, which sort their keys and
/// cannot tell an absent key from a `null` one. The optional values sit between
/// `recorded_at` and `edge`, each once.
#[test]
fn a_stored_claim_keeps_its_key_order_and_spells_an_unset_value_null() {
    let bare = build_claim_body("f1", object("k1"), "likes donuts", date(2026, 11, 5));
    let bytes = encode(&enveloped(ClaimEvent::RecordCreated {
        record: record("r1"),
        claim: bare,
    }));
    let stored = String::from_utf8(bytes).expect("stored events are text");
    let order = [
        "label",
        "home",
        "content",
        "details",
        "provenance",
        "standing",
        "status",
        "recorded_at",
        "happened_at",
        "happened_through",
        "stale_after",
        "edge",
        "derived_from",
        "refs",
        "stands_for",
        "receipt",
        "app",
        "inserted_at",
    ];
    let mut from = stored.find("\"claim\":").expect("the claim is stored");
    for key in order {
        let quoted = format!("\"{key}\":");
        let at = stored[from..]
            .find(&quoted)
            .unwrap_or_else(|| panic!("{key} is missing or out of order in {stored}"));
        from += at + quoted.len();
    }
    for key in ["happened_at", "happened_through", "stale_after"] {
        assert!(
            stored.contains(&format!("\"{key}\":null")),
            "{key} is not stored as null: {stored}"
        );
    }
}

/// **The whole stored bytes of every kind are pinned, byte for byte.** A stored event is read
/// back by later builds, so its bytes (key order, spelling and envelope) may not move with a
/// refactor of the code that writes them. Each literal is what the codec wrote for the event
/// of the same place in [`every_kind`]. Reading a literal and writing it again gives the same
/// bytes.
#[test]
fn the_stored_bytes_of_every_kind_are_pinned_byte_for_byte() {
    let events = every_kind();
    assert_eq!(events.len(), STORED_BYTES.len());
    for (payload, pinned) in events.into_iter().zip(STORED_BYTES) {
        let event = enveloped(payload);
        assert_eq!(String::from_utf8(encode(&event)).unwrap(), pinned);
        let read = decode(pinned.as_bytes()).expect("a pinned event reads");
        assert_eq!(read.payload, event.payload, "{pinned}");
        assert_eq!(encode(&read), pinned.as_bytes());
        // The build before wrote a part beside the request id. A log holds those bytes.
        let before = pinned.replace(r#""occurred_at""#, r#""part":"part-1","occurred_at""#);
        assert_ne!(before, pinned);
        assert_eq!(decode(before.as_bytes()).expect("older bytes read"), read);
    }
}

const STORED_BYTES: [&str; 18] = [
    r##"{"event_kind":"ClaimsObjectCreated","meaning_version":1,"actor":"Operator","run":"run-a","session_card":"card-1","request":"request-1","occurred_at":"2026-11-05T01:00:00Z","written_at":"2026-11-05T01:00:01Z","imported_source_time":"2026-10-01T00:00:00Z","payload":{"shape":"ObjectCreated","object":"k1","body":{"kind":"person","parent":"k0","name":"person:homer","source":"operator","aliases":["Homie"],"boot":"on-demand","metadata":{"crm":"c7"},"archived":false,"bound_to":"watchbot"}}}"##,
    r##"{"event_kind":"ClaimsObjectRevised","meaning_version":1,"actor":"Operator","run":"run-a","session_card":"card-1","request":"request-1","occurred_at":"2026-11-05T01:00:00Z","written_at":"2026-11-05T01:00:01Z","imported_source_time":"2026-10-01T00:00:00Z","payload":{"shape":"ObjectRevised","object":"k1","body":{"kind":"person","parent":"k0","name":"person:homer","source":"operator","aliases":["Homie"],"boot":"on-demand","metadata":{"crm":"c7"},"archived":false,"bound_to":"watchbot"}}}"##,
    r##"{"event_kind":"ClaimsObjectBaselined","meaning_version":1,"actor":"Operator","run":"run-a","session_card":"card-1","request":"request-1","occurred_at":"2026-11-05T01:00:00Z","written_at":"2026-11-05T01:00:01Z","imported_source_time":"2026-10-01T00:00:00Z","payload":{"shape":"ObjectBaselined","object":"k1","body":{"kind":"person","parent":"k0","name":"person:homer","source":"operator","aliases":["Homie"],"boot":"on-demand","metadata":{"crm":"c7"},"archived":false,"bound_to":"watchbot"}}}"##,
    r##"{"event_kind":"ClaimsObjectWriteObserved","meaning_version":1,"actor":"Operator","run":"run-a","session_card":"card-1","request":"request-1","occurred_at":"2026-11-05T01:00:00Z","written_at":"2026-11-05T01:00:01Z","imported_source_time":"2026-10-01T00:00:00Z","payload":{"shape":"ObjectWriteObserved","object":"k1","filed_under":"person:homer","ordinal":3,"snapshot":{"kind":"person","name":"Homer","source":"operator","crm":"c7","parent":"k0","boot":"on-demand","archived_reason":"moved","archived_at":"2026-11-04","merged_into":"k9","aliases":["Homie"],"prose":"likes donuts"}}}"##,
    r##"{"event_kind":"ClaimsObjectWriteObserved","meaning_version":1,"actor":"Operator","run":"run-a","session_card":"card-1","request":"request-1","occurred_at":"2026-11-05T01:00:00Z","written_at":"2026-11-05T01:00:01Z","imported_source_time":"2026-10-01T00:00:00Z","payload":{"shape":"ObjectWriteObserved","object":"k1","filed_under":"person:homer","ordinal":4,"snapshot":null}}"##,
    r##"{"event_kind":"ClaimsAddressBound","meaning_version":1,"actor":"Operator","run":"run-a","session_card":"card-1","request":"request-1","occurred_at":"2026-11-05T01:00:00Z","written_at":"2026-11-05T01:00:01Z","imported_source_time":"2026-10-01T00:00:00Z","payload":{"shape":"AddressBound","object":"k1","address":"person:homer"}}"##,
    r##"{"event_kind":"ClaimsAddressRetired","meaning_version":1,"actor":"Operator","run":"run-a","session_card":"card-1","request":"request-1","occurred_at":"2026-11-05T01:00:00Z","written_at":"2026-11-05T01:00:01Z","imported_source_time":"2026-10-01T00:00:00Z","payload":{"shape":"AddressRetired","object":"k1","address":"person:marge","day":"2026-03-09"}}"##,
    r##"{"event_kind":"ClaimsObjectsMerged","meaning_version":1,"actor":"Operator","run":"run-a","session_card":"card-1","request":"request-1","occurred_at":"2026-11-05T01:00:00Z","written_at":"2026-11-05T01:00:01Z","imported_source_time":"2026-10-01T00:00:00Z","payload":{"shape":"ObjectsMerged","folded":"k2","survivor":"k1","records":[{"record":"r1","label":"f4"}],"writes":[{"record":"r1","key":"visits","from_ordinal":2,"ordinal":5}]}}"##,
    r##"{"event_kind":"ClaimsObjectRedirected","meaning_version":1,"actor":"Operator","run":"run-a","session_card":"card-1","request":"request-1","occurred_at":"2026-11-05T01:00:00Z","written_at":"2026-11-05T01:00:01Z","imported_source_time":"2026-10-01T00:00:00Z","payload":{"shape":"ObjectRedirected","folded":"k2","survivor":"k1"}}"##,
    r##"{"event_kind":"ClaimsMergeNumbersLeftEmpty","meaning_version":1,"actor":"Operator","run":"run-a","session_card":"card-1","request":"request-1","occurred_at":"2026-11-05T01:00:00Z","written_at":"2026-11-05T01:00:01Z","imported_source_time":"2026-10-01T00:00:00Z","payload":{"shape":"MergeNumbersLeftEmpty","count":2}}"##,
    r##"{"event_kind":"ClaimsImportCompleted","meaning_version":1,"actor":"Operator","run":"run-a","session_card":"card-1","request":"request-1","occurred_at":"2026-11-05T01:00:00Z","written_at":"2026-11-05T01:00:01Z","imported_source_time":"2026-10-01T00:00:00Z","payload":{"shape":"ImportCompleted","events":7}}"##,
    r##"{"event_kind":"ClaimsRecordCreated","meaning_version":1,"actor":"Operator","run":"run-a","session_card":"card-1","request":"request-1","occurred_at":"2026-11-05T01:00:00Z","written_at":"2026-11-05T01:00:01Z","imported_source_time":"2026-10-01T00:00:00Z","payload":{"shape":"RecordCreated","record":"r1","claim":{"label":"f1","home":"k1","content":"likes donuts","details":"since the wedding","provenance":"testimony","standing":"settled","status":"active","recorded_at":"2026-11-05","happened_at":"2026-11-01","happened_through":"2026-11-02","stale_after":"2026-12-01","edge":["about","k2"],"derived_from":"r0","refs":["k3"],"stands_for":["r9"],"receipt":{"confirmed":{"on":"2026-11-05","at":"message m1"}},"app":{"app":"watchbot","grant":"write","received_at":"2026-11-05T01:00:00Z"},"inserted_at":"2026-11-05T01:00:00Z"}}}"##,
    r##"{"event_kind":"ClaimsRecordRevised","meaning_version":1,"actor":"Operator","run":"run-a","session_card":"card-1","request":"request-1","occurred_at":"2026-11-05T01:00:00Z","written_at":"2026-11-05T01:00:01Z","imported_source_time":"2026-10-01T00:00:00Z","payload":{"shape":"RecordRevised","record":"r1","claim":{"label":"f1","home":"k1","content":"likes donuts","details":"since the wedding","provenance":"testimony","standing":"settled","status":"active","recorded_at":"2026-11-05","happened_at":"2026-11-01","happened_through":"2026-11-02","stale_after":"2026-12-01","edge":["about","k2"],"derived_from":"r0","refs":["k3"],"stands_for":["r9"],"receipt":{"confirmed":{"on":"2026-11-05","at":"message m1"}},"app":{"app":"watchbot","grant":"write","received_at":"2026-11-05T01:00:00Z"},"inserted_at":"2026-11-05T01:00:00Z"}}}"##,
    r##"{"event_kind":"ClaimsFieldWritten","meaning_version":1,"actor":"Operator","run":"run-a","session_card":"card-1","request":"request-1","occurred_at":"2026-11-05T01:00:00Z","written_at":"2026-11-05T01:00:01Z","imported_source_time":"2026-10-01T00:00:00Z","payload":{"shape":"FieldWritten","record":"r1","subject":"k1","key":"visits","ordinal":2,"class":"sets","write":"3","targets":["k3"]}}"##,
    r##"{"event_kind":"ClaimsFieldWritten","meaning_version":1,"actor":"Operator","run":"run-a","session_card":"card-1","request":"request-1","occurred_at":"2026-11-05T01:00:00Z","written_at":"2026-11-05T01:00:01Z","imported_source_time":"2026-10-01T00:00:00Z","payload":{"shape":"FieldWritten","record":"r1","subject":"k1","key":"visits","ordinal":3,"class":"stays","write":null,"targets":[]}}"##,
    r##"{"event_kind":"ClaimsFieldRemoved","meaning_version":1,"actor":"Operator","run":"run-a","session_card":"card-1","request":"request-1","occurred_at":"2026-11-05T01:00:00Z","written_at":"2026-11-05T01:00:01Z","imported_source_time":"2026-10-01T00:00:00Z","payload":{"shape":"FieldRemoved","record":"r1","subject":"k1","key":"visits","ordinal":4,"class":"stays","targets":[]}}"##,
    r##"{"event_kind":"ClaimsTypeDeclared","meaning_version":1,"actor":"Operator","run":"run-a","session_card":"card-1","request":"request-1","occurred_at":"2026-11-05T01:00:00Z","written_at":"2026-11-05T01:00:01Z","imported_source_time":"2026-10-01T00:00:00Z","payload":{"shape":"TypeDeclared","kind":"k5","declaration":{"name":"tally","fields":[{"key":"visits","holds":"number","points_at":null,"folds":"sum","required":true,"list":false,"one_of":null},{"key":"owner","holds":"reference","points_at":"person|bot","folds":"newest","required":false,"list":true,"one_of":["a","b"]}],"origin":"declared","must":"a tally counts"}}}"##,
    r##"{"event_kind":"ClaimsTypeWithdrawn","meaning_version":1,"actor":"Operator","run":"run-a","session_card":"card-1","request":"request-1","occurred_at":"2026-11-05T01:00:00Z","written_at":"2026-11-05T01:00:01Z","imported_source_time":"2026-10-01T00:00:00Z","payload":{"shape":"TypeWithdrawn","kind":"k5"}}"##,
];
