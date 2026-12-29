//! The stored spelling of the ledger's events.

use jiff::Timestamp;
use jojobot_domain::log::{Event, ObjectId, RequestId};
use jojobot_domain::request::events::{
    AppAttempt, AppKey, Commit, LedgerEvent, Request, RequestKey,
};
use jojobot_domain::request::parts_left;

/// The ledger's side of the one codec.
mod codec {
    use jojobot_domain::log::projection::Member;
    use jojobot_domain::request::events::LedgerEvent;

    pub(super) use crate::codec::CodecError as DecodeError;

    pub(super) fn encode(event: &LedgerEvent) -> Vec<u8> {
        crate::codec::encode(&Member::Ledger(event.clone()))
    }

    pub(super) fn decode_own(bytes: &[u8]) -> Result<Option<LedgerEvent>, DecodeError> {
        Ok(match crate::codec::decode(bytes)? {
            Member::Ledger(event) => Some(event),
            _ => None,
        })
    }

    pub(super) fn decode(bytes: &[u8]) -> Result<LedgerEvent, DecodeError> {
        decode_own(bytes).map(|event| event.expect("a ledger event"))
    }
}

pub(crate) fn at(second: i64) -> Timestamp {
    Timestamp::from_second(1_700_000_000 + second).expect("a moment")
}

fn actor() -> ObjectId {
    ObjectId("bot:homer".into())
}

fn id() -> RequestId {
    RequestId("alpha".into())
}

fn key(generation: u64) -> RequestKey {
    RequestKey {
        actor: actor(),
        id: id(),
        generation,
    }
}

fn request(generation: u64) -> Request {
    Request {
        key: key(generation),
        verb: "capture".into(),
        digest: "digest-alpha".into(),
    }
}

fn commit(generation: u64) -> Commit {
    Commit {
        request: request(generation),
        landed: "{\"address\":\"topic:alpha#f1\"}".into(),
        receipt: None,
        written_at: at(0),
        expires_at: at(10),
    }
}

fn app() -> AppAttempt {
    AppAttempt {
        key: AppKey {
            app_id: "homer".into(),
            event_key: "alpha".into(),
        },
        digest: "app-digest".into(),
        landed: "app-result".into(),
        written_at: at(0),
    }
}

/// Every event shape of the family.
pub(crate) fn every_event() -> Vec<LedgerEvent> {
    vec![
        LedgerEvent::RequestCommitted(commit(1)),
        LedgerEvent::RequestReceiptRecorded {
            key: key(1),
            receipt: "receipt-one".into(),
        },
        LedgerEvent::AppAttemptCommitted(app()),
    ]
}

/// **The stored spelling is pinned.** The kinds and the version are written into
/// the log and nothing outside this process declares them, so a rename here
/// leaves every stored record unreadable.
#[test]
fn the_stored_spelling_is_pinned() {
    let kinds: Vec<String> = every_event()
        .iter()
        .map(|event| {
            let stored = String::from_utf8(codec::encode(event)).unwrap();
            assert!(stored.contains("\"meaning_version\":1"), "{stored}");
            stored
        })
        .collect();
    for (stored, kind) in kinds.iter().zip([
        "LedgerRequestCommitted",
        "LedgerRequestReceiptRecorded",
        "LedgerAppAttemptCommitted",
    ]) {
        assert!(
            stored.contains(&format!("\"event_kind\":\"{kind}\"")),
            "{kind}: {stored}"
        );
    }
}

/// **An event survives its stored encoding**, whichever of the three shapes it is.
#[test]
fn every_event_survives_its_encoding() {
    for event in every_event() {
        let bytes = codec::encode(&event);
        assert_eq!(codec::decode(&bytes).unwrap(), event);
        assert_eq!(codec::decode_own(&bytes).unwrap(), Some(event));
    }
}

fn stored(kind: &str, version: u32) -> Vec<u8> {
    serde_json::to_vec(&Event {
        event_kind: kind.to_string(),
        meaning_version: version,
        actor: None,
        run: None,
        session_card: None,
        request: None,
        occurred_at: None,
        written_at: None,
        imported_source_time: None,
        payload: serde_json::json!({}),
    })
    .unwrap()
}

/// **An unknown kind or version of the ledger's own family is refused rather
/// than skipped**, a kind of another family is left to its reader, and bytes
/// that are no envelope are unreadable.
#[test]
fn an_unknown_own_kind_or_version_is_refused_and_a_foreign_kind_is_left_alone() {
    assert!(matches!(
        codec::decode_own(&stored("LedgerSomethingNew", 1)),
        Err(codec::DecodeError::Unknown(kind, 1)) if kind == "LedgerSomethingNew"
    ));
    assert!(matches!(
        codec::decode_own(&stored("LedgerRequestCommitted", 2)),
        Err(codec::DecodeError::Unknown(kind, 2)) if kind == "LedgerRequestCommitted"
    ));
    // A teaching event as the release at `deploy-9.3.6.1` stored it.
    let foreign = r##"{"event_kind":"TeachingCleared","meaning_version":1,"actor":null,"run":"homer","session_card":null,"request":null,"part":null,"occurred_at":null,"written_at":null,"imported_source_time":null,"payload":{}}"##;
    assert_eq!(codec::decode_own(foreign.as_bytes()).unwrap(), None);
    assert!(matches!(
        codec::decode_own(b"not an envelope"),
        Err(codec::DecodeError::Unreadable { .. })
    ));
}

/// **The stored payload spelling is pinned, key by key.** The keys of a payload and the
/// envelope's request are stored, and nothing outside this process declares them. Encode then
/// decode passes under any consistent rename, so each shape is asserted against a literal
/// written out here, not one the codec made.
#[test]
fn the_stored_payload_spelling_is_pinned() {
    use serde_json::{Value, json};
    let landed = "{\"address\":\"topic:alpha#f1\"}";
    let (t0, t10) = ("2023-11-14T22:13:20Z", "2023-11-14T22:13:30Z");
    let expected = [
        (
            Some("alpha"),
            json!({
                "request": {
                    "key": {"actor": "bot:homer", "id": "alpha", "generation": 1},
                    "verb": "capture",
                    "digest": "digest-alpha",
                },
                "landed": landed, "receipt": null,
                "written_at": t0, "expires_at": t10,
            }),
        ),
        (
            Some("alpha"),
            json!({
                "key": {"actor": "bot:homer", "id": "alpha", "generation": 1},
                "receipt": "receipt-one",
            }),
        ),
        (
            None,
            json!({
                "app_id": "homer", "event_key": "alpha", "digest": "app-digest",
                "landed": "app-result", "written_at": t0,
            }),
        ),
    ];
    assert_eq!(
        every_event().len(),
        expected.len(),
        "every shape needs its literal"
    );
    for (event, (request, payload)) in every_event().iter().zip(expected) {
        let stored: Value = serde_json::from_slice(&codec::encode(event)).unwrap();
        assert_eq!(stored["payload"], payload, "{event:?}");
        assert_eq!(stored["request"], json!(request), "{event:?}");
    }
}

/// **The whole stored bytes of every event are pinned, byte for byte.** A stored event is read
/// back by later builds, so its bytes may not move with a refactor of the code that writes
/// them. Each literal is what the codec writes for the event of the same place in
/// [`every_event`]. Reading a literal and writing it again gives the same bytes.
#[test]
fn the_stored_bytes_of_every_event_are_pinned_byte_for_byte() {
    let events = every_event();
    assert_eq!(events.len(), STORED_BYTES.len());
    for (event, pinned) in events.into_iter().zip(STORED_BYTES) {
        assert_eq!(String::from_utf8(codec::encode(&event)).unwrap(), pinned);
        let read = codec::decode(pinned.as_bytes()).expect("a pinned event reads");
        assert_eq!(read, event, "{pinned}");
        assert_eq!(codec::encode(&read), pinned.as_bytes());
    }
}

/// **What the build before this one stored still reads.** A write it saved in parts reads as a
/// write that says it is not whole, the event that closed it reads as the whole write, and an
/// imported row reads as the event of its shape.
#[test]
fn what_the_build_before_stored_reads_as_the_events_of_this_one() {
    let read = |pinned: &str| codec::decode(pinned.as_bytes()).expect("a stored event reads");
    let unfinished = |event: LedgerEvent| {
        let LedgerEvent::RequestCommitted(commit) = event else {
            panic!("a commit, not {event:?}");
        };
        let parts = parts_left(&commit.landed).expect("left in parts");
        assert_eq!(parts.len(), 1, "{parts:?}");
        assert_eq!(parts[0].0, "entity", "{parts:?}");
        (parts[0].1.to_string(), commit)
    };

    let (landed, part) = unfinished(read(BEFORE_PART));
    assert_eq!(landed, "entity");
    assert_eq!(part.request, request(1));
    assert_eq!(part.expires_at, at(10));

    let completed = read(BEFORE_COMPLETED);
    assert_eq!(completed, LedgerEvent::RequestCommitted(commit(2)));

    let LedgerEvent::RequestCommitted(receipt) = read(BEFORE_IMPORTED_RECEIPT) else {
        panic!("an imported receipt reads as a commit");
    };
    assert_eq!(receipt.request.key, key(3));
    assert_eq!(receipt.landed, "{}");
    assert_eq!(receipt.receipt.as_deref(), Some("receipt"));
    assert_eq!(receipt.written_at, at(1));

    let (landed, part) = unfinished(read(BEFORE_IMPORTED_PART));
    assert_eq!(landed, "{}");
    assert_eq!(part.request.key, key(3));
    assert_eq!(part.written_at, at(2));

    let LedgerEvent::AppAttemptCommitted(attempt) = read(BEFORE_IMPORTED_APP) else {
        panic!("an imported app write reads as an app attempt");
    };
    assert_eq!(attempt.key, app().key);
    assert_eq!(attempt.written_at, at(3));
}

/// **A request id that the build before left half written stays spent.** A start over a log
/// that holds one part of the write keeps the id, with the part and what it returned.
#[tokio::test]
async fn an_id_that_the_build_before_left_half_written_stays_spent_with_its_part() {
    use std::sync::Arc;

    use jojobot_domain::log::projection::Keeper;
    use jojobot_domain::log::testing::InMemoryLog;
    use jojobot_domain::log::{BatchId, LogStore, Position, SealedBatch};

    let log = InMemoryLog::default();
    let batch = SealedBatch::seal(
        BatchId("the-build-before".into()),
        Position(0),
        at(1),
        1,
        vec![BEFORE_PART.as_bytes().to_vec()],
    )
    .expect("a batch");
    log.append(Position(0), &batch)
        .await
        .expect("the batch appends");

    let writer = crate::writer::Writer::open(Arc::new(log), None)
        .await
        .expect("the start reads the old part");
    let now = writer.now();
    let spent = now
        .ledger
        .lookup(&actor(), &id(), at(1))
        .expect("the id stays spent");

    assert_eq!(
        parts_left(&spent.landed),
        Some(vec![("entity", "entity")]),
        "{}",
        spent.landed
    );
}

const STORED_BYTES: [&str; 3] = [
    r##"{"event_kind":"LedgerRequestCommitted","meaning_version":1,"actor":null,"run":null,"session_card":null,"request":"alpha","occurred_at":null,"written_at":null,"imported_source_time":null,"payload":{"expires_at":"2023-11-14T22:13:30Z","landed":"{\"address\":\"topic:alpha#f1\"}","receipt":null,"request":{"digest":"digest-alpha","key":{"actor":"bot:homer","generation":1,"id":"alpha"},"verb":"capture"},"written_at":"2023-11-14T22:13:20Z"}}"##,
    r##"{"event_kind":"LedgerRequestReceiptRecorded","meaning_version":1,"actor":null,"run":null,"session_card":null,"request":"alpha","occurred_at":null,"written_at":null,"imported_source_time":null,"payload":{"key":{"actor":"bot:homer","generation":1,"id":"alpha"},"receipt":"receipt-one"}}"##,
    r##"{"event_kind":"LedgerAppAttemptCommitted","meaning_version":1,"actor":null,"run":null,"session_card":null,"request":null,"occurred_at":null,"written_at":null,"imported_source_time":null,"payload":{"app_id":"homer","digest":"app-digest","event_key":"alpha","landed":"app-result","written_at":"2023-11-14T22:13:20Z"}}"##,
];

const BEFORE_PART: &str = r##"{"event_kind":"LedgerRequestPartCommitted","meaning_version":1,"actor":null,"run":null,"session_card":null,"request":"alpha","part":"entity","occurred_at":null,"written_at":null,"imported_source_time":null,"payload":{"expires_at":"2023-11-14T22:13:30Z","landed":"entity","name":"entity","note":"frozen-plan","request":{"digest":"digest-alpha","key":{"actor":"bot:homer","generation":1,"id":"alpha"},"verb":"capture"},"written_at":"2023-11-14T22:13:20Z"}}"##;
const BEFORE_COMPLETED: &str = r##"{"event_kind":"LedgerRequestCompleted","meaning_version":1,"actor":null,"run":null,"session_card":null,"request":"alpha","part":null,"occurred_at":null,"written_at":null,"imported_source_time":null,"payload":{"commit":{"expires_at":"2023-11-14T22:13:30Z","landed":"{\"address\":\"topic:alpha#f1\"}","receipt":null,"request":{"digest":"digest-alpha","key":{"actor":"bot:homer","generation":2,"id":"alpha"},"verb":"capture"},"written_at":"2023-11-14T22:13:20Z"},"required_parts":["entity","claim"]}}"##;
const BEFORE_IMPORTED_RECEIPT: &str = r##"{"event_kind":"LedgerImported","meaning_version":1,"actor":null,"run":null,"session_card":null,"request":null,"part":null,"occurred_at":null,"written_at":null,"imported_source_time":"2023-11-14T22:13:21Z","payload":{"generation":3,"row":{"args_digest":"digest-alpha","bot_key":"bot:homer","landed":"{}","receipt":"receipt","request_id":"alpha","shape":"RequestReceipt","verb":"capture","written_at":"2023-11-14T22:13:21Z"}}}"##;
const BEFORE_IMPORTED_PART: &str = r##"{"event_kind":"LedgerImported","meaning_version":1,"actor":null,"run":null,"session_card":null,"request":null,"part":null,"occurred_at":null,"written_at":null,"imported_source_time":"2023-11-14T22:13:22Z","payload":{"generation":3,"row":{"args_digest":"digest-alpha","bot_key":"bot:homer","landed":"{}","note":null,"part":"entity","request_id":"alpha","shape":"RequestPart","verb":"capture","written_at":"2023-11-14T22:13:22Z"}}}"##;
const BEFORE_IMPORTED_APP: &str = r##"{"event_kind":"LedgerImported","meaning_version":1,"actor":null,"run":null,"session_card":null,"request":null,"part":null,"occurred_at":null,"written_at":null,"imported_source_time":"2023-11-14T22:13:23Z","payload":{"generation":1,"row":{"app_id":"homer","digest":"app-digest","event_key":"alpha","landed":"app-result","shape":"AppWrite","written_at":"2023-11-14T22:13:23Z"}}}"##;

#[test]
fn a_stored_request_expiry_reads_as_a_ledger_event() {
    let bytes = br#"{"event_kind":"LedgerRequestExpired","meaning_version":1,"actor":null,"run":null,"session_card":null,"request":"alpha","part":null,"occurred_at":null,"written_at":null,"imported_source_time":null,"payload":{"key":{"actor":"bot:homer","generation":1,"id":"alpha"}}}"#;
    let event = codec::decode_own(bytes)
        .expect("a stored expiry decodes")
        .expect("a stored expiry belongs to the ledger");
    assert_eq!(event, LedgerEvent::RequestExpired { key: key(1) });
}
