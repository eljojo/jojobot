//! **A start reads a declaration whose field points at kinds**: a kind no loaded set holds
//! is kept as its token, narrows nothing, and narrows once the kind loads. A member that no
//! build can read stops the start and names its position.
//!
//! Each case names kinds of its own, because the kind set is the process's and the
//! cases run side by side.

use std::sync::Arc;

use jojobot_domain::log::claims::ClaimEvent;
use jojobot_domain::log::projection::Keeper;
use jojobot_domain::log::{
    BatchId, Event, LogError, LogStore, ObjectId, Position, RunId, SealedBatch,
};
use jojobot_domain::memory::EntityKind;
use jojobot_domain::memory::types::{DeclaredType, Field, Fold, Kinds, Origin, ValueType};

use super::at;
use crate::testing::log_harness::LogHarness;
use crate::writer::Writer;

/// **One case at a time in this module**: each loads or replaces the process-wide kind
/// set, which the others read.
static KINDS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn declaration_event() -> Event<ClaimEvent> {
    Event {
        event_kind: String::new(),
        meaning_version: 1,
        actor: None,
        run: Some(RunId("run-a".into())),
        session_card: None,
        request: None,
        occurred_at: None,
        written_at: Some(at(0)),
        imported_source_time: None,
        payload: ClaimEvent::TypeDeclared {
            kind: ObjectId("k5".into()),
            declaration: DeclaredType {
                name: "tally".into(),
                fields: vec![Field {
                    key: "owner".into(),
                    holds: ValueType::Reference,
                    points_at: Kinds::any_of(&[EntityKind::PERSON, EntityKind::BOT]),
                    folds: Fold::Newest,
                    required: false,
                    list: false,
                    one_of: None,
                }],
                origin: Origin::Declared,
                must: None,
            },
        },
    }
}

/// The stored member of a declaration whose field points at `person` and `bot`.
fn declaration_member() -> Vec<u8> {
    crate::codec::encode_own(&declaration_event())
}

/// The same declaration, pointing at the two kinds in `pair` (`first|second`).
fn declaration_naming(pair: &str) -> Vec<u8> {
    let stored = String::from_utf8(declaration_member()).expect("json is text");
    assert!(stored.contains("person|bot"), "{stored}");
    stored.replace("person|bot", pair).into_bytes()
}

/// The same declaration with a fold no build names, which no kind set can repair.
fn declaration_unreadable() -> Vec<u8> {
    let stored = String::from_utf8(declaration_member()).expect("json is text");
    assert!(stored.contains("\"folds\":\"newest\""), "{stored}");
    stored
        .replace("\"folds\":\"newest\"", "\"folds\":\"unheard\"")
        .into_bytes()
}

/// A start over a log that already holds `member` after the boot's own batches.
async fn open_over(member: Vec<u8>) -> Result<Writer, LogError> {
    let harness = LogHarness::boot(&Default::default(), &[]).await;
    let log = harness.log();
    let held = log
        .read_from(Position(0), 10_000)
        .await
        .expect("the log reads");
    let head = held.last().map_or(Position(0), |batch| batch.range().last);
    let batch = SealedBatch::seal(BatchId("preset".into()), head, at(1), 1, vec![member])
        .expect("the batch seals");
    log.append(head, &batch).await.expect("the log takes it");
    Writer::open(Arc::new(log.clone()), None).await
}

/// The kinds the field of the declaration `k5` points at.
fn points_at(writer: &Writer) -> Option<Kinds> {
    let memory = writer.now();
    let declared = memory.claims.declared(&ObjectId("k5".into()))?;
    declared.fields[0].points_at.clone()
}

/// **A declaration of kinds the process holds starts, and the State holds the
/// declaration with the narrowing it was written with.** The control for the cases below.
#[tokio::test]
async fn a_declaration_of_held_kinds_starts_with_the_declaration_held() {
    let _kinds = KINDS.lock().await;
    let writer = open_over(declaration_member())
        .await
        .expect("a declaration of kinds the process holds starts");
    assert_eq!(
        points_at(&writer),
        Kinds::any_of(&[EntityKind::PERSON, EntityKind::BOT])
    );
}

/// **A declaration of kinds no set holds still decodes.** A committed log member
/// always reads: a build that stopped shipping a kind must not stop the start. The
/// field keeps the token as written, and it narrows nothing while no set holds the kinds.
#[tokio::test]
async fn a_declaration_of_kinds_no_set_holds_starts_with_its_token() {
    let _kinds = KINDS.lock().await;
    let writer = open_over(declaration_naming("lemur|stoat"))
        .await
        .expect("the start does not fail");
    let kinds = points_at(&writer).expect("the field keeps its reference");
    assert_eq!(kinds.as_token(), "lemur|stoat");
    assert!(
        kinds.contains(EntityKind::PERSON),
        "a kind that is not held narrows nothing"
    );
}

/// **The narrowing applies from the moment the kinds load.** The declaration was
/// read while no set held them; once the set holds them the same field accepts
/// only those kinds.
#[tokio::test]
async fn an_unresolved_declaration_narrows_once_its_kinds_load() {
    let _kinds = KINDS.lock().await;
    let writer = open_over(declaration_naming("otter|badger"))
        .await
        .expect("the start does not fail");
    let kinds = points_at(&writer).expect("the declaration is in the State");
    // **Both answers are read while the kinds are really loaded.** The kind set
    // is the process's, and a test elsewhere in the crate that loads the shipped
    // kinds replaces it, so the load and the reads are tried together a few times.
    // The registry reads are not atomic, so the two answers need not have seen one
    // registry version; a narrowing that is consistently wrong still fails every try.
    let mut answers = (false, true);
    for _ in 0..20 {
        jojobot_domain::memory::kinds::intern_declared(["otter", "badger"]);
        let accepts_otter =
            EntityKind::from_token("otter").is_some_and(|otter| kinds.contains(otter));
        answers = (accepts_otter, kinds.contains(EntityKind::PERSON));
        if answers == (true, false) {
            break;
        }
    }
    assert!(answers.0, "a held kind of the set is accepted");
    assert!(!answers.1, "a held set refuses a kind outside it");
}

/// **A member that no build can read stops the start, which names its position**: a claim
/// with a fold no build names, and a ledger kind no build has. No State that lacks it is
/// served, and no write is taken over one.
#[tokio::test]
async fn a_member_that_cannot_be_read_stops_the_start_and_names_its_position() {
    let _kinds = KINDS.lock().await;
    let unknown_ledger = br#"{"event_kind":"LedgerFuture","meaning_version":1}"#.to_vec();
    for member in [declaration_unreadable(), unknown_ledger] {
        let refused = open_over(member).await.map(drop);
        assert!(
            matches!(&refused, Err(why) if why.to_string().contains("position")),
            "{refused:?}"
        );
    }
}
