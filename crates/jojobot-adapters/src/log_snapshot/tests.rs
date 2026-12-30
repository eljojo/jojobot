use super::*;
use std::sync::Mutex;

use jojobot_domain::log::projection::Member;
use jojobot_domain::log::testing::InMemoryLog;
use jojobot_domain::log::{Append, BatchId, ObjectId, RequestId, RunId, SealedBatch};
use jojobot_domain::request::events::{
    AppAttempt, AppKey, Commit, LedgerEvent, Request, RequestKey,
};
use jojobot_domain::teaching::events::TeachingEvent;

fn request() -> Request {
    Request {
        key: RequestKey {
            actor: ObjectId("alpha".into()),
            id: RequestId("beta".into()),
            generation: 2,
        },
        verb: "capture".into(),
        digest: "alpha".into(),
    }
}

async fn append(log: &dyn LogStore, id: &str, members: Vec<Vec<u8>>) {
    let head = log
        .read_from(Position(0), 256)
        .await
        .unwrap()
        .last()
        .map_or(Position(0), |batch| batch.range().last);
    let batch = SealedBatch::seal(
        BatchId(id.into()),
        head,
        jiff::Timestamp::UNIX_EPOCH,
        1,
        members,
    )
    .unwrap();
    assert_eq!(
        log.append(head, &batch).await.unwrap(),
        Append::Committed(batch.range())
    );
}

/// A mail member that this build cannot interpret must stop boot rather than disappear.
#[tokio::test]
async fn an_unknown_mail_meaning_refuses_boot() {
    let log = InMemoryLog::default();
    let event = jojobot_domain::log::Event {
        event_kind: String::new(),
        meaning_version: 0,
        actor: None,
        run: None,
        session_card: None,
        request: None,
        occurred_at: None,
        written_at: Some(jiff::Timestamp::UNIX_EPOCH),
        imported_source_time: None,
        payload: jojobot_domain::log::mail::MailEvent::MailImportCompleted,
    };
    let bytes = crate::codec::encode_own(&event);
    let mut stored: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    stored["meaning_version"] = 2.into();
    append(
        &log,
        "mail-alpha",
        vec![serde_json::to_vec(&stored).unwrap()],
    )
    .await;

    let refused = boot(&log).await.err();
    let refused = refused.expect("an unknown mail meaning was skipped");
    assert!(
        matches!(&refused, LogError::Store(why) if why.contains("position 1")),
        "the refusal names where it stands: {refused:?}"
    );
}

/// The snapshot must keep mail's completion marker and whose each old box was.
#[tokio::test]
async fn mail_survives_full_replay_and_snapshot_boot() {
    use jojobot_domain::log::mail::{MailEvent, Unreadable};
    use jojobot_domain::mailbox::MessageId;
    let log = InMemoryLog::default();
    let mut members = Vec::new();
    for payload in [
        MailEvent::MailboxCreated {
            box_id: "alpha".into(),
            owner: ObjectId("beta".into()),
        },
        MailEvent::UnreadableImported(Box::new(Unreadable {
            card: MessageId("u1".into()),
            box_id: Some("alpha".into()),
            raw: Vec::new(),
            why: "no body".into(),
        })),
        MailEvent::MailImportCompleted,
    ] {
        members.push(crate::codec::encode_own(&jojobot_domain::log::Event {
            event_kind: String::new(),
            meaning_version: 0,
            actor: None,
            run: None,
            session_card: None,
            request: None,
            occurred_at: None,
            written_at: Some(jiff::Timestamp::UNIX_EPOCH),
            imported_source_time: None,
            payload,
        }));
    }
    append(&log, "mail-alpha", members).await;
    let replayed = boot(&log).await.unwrap();
    let serialized = serde_json::to_value(&replayed.0).unwrap();
    let mail: jojobot_domain::log::mail::State = serde_json::from_value(
        serialized
            .get("mail")
            .cloned()
            .expect("the snapshot carries mail"),
    )
    .unwrap();
    assert!(mail.import_completed());
    assert_eq!(
        mail.left_for(&MessageId("u1".into())),
        Some(&ObjectId("beta".into()))
    );

    take_snapshot(&log, jiff::Timestamp::UNIX_EPOCH)
        .await
        .unwrap();
    assert_eq!(reason_of(&log).await, None, "the snapshot is used");
    let restored = boot(&log).await.unwrap();
    assert_eq!(serde_json::to_value(&restored.0).unwrap(), serialized);
}

async fn prefix(log: &dyn LogStore, run: &str) {
    append(
        log,
        "alpha",
        vec![
            crate::codec::encode(&jojobot_domain::log::projection::Member::Teaching(
                TeachingEvent::Recorded {
                    run: RunId(run.into()),
                    domain: "claims".into(),
                    taught_at: jiff::Timestamp::UNIX_EPOCH,
                },
            )),
            crate::codec::encode(&jojobot_domain::log::projection::Member::Ledger(
                LedgerEvent::RequestCommitted(Commit {
                    request: request(),
                    landed: "alpha".into(),
                    receipt: Some(run.into()),
                    written_at: jiff::Timestamp::UNIX_EPOCH,
                    expires_at: jiff::Timestamp::from_second(10_000).unwrap(),
                }),
            )),
            crate::codec::encode(&jojobot_domain::log::projection::Member::Ledger(
                LedgerEvent::AppAttemptCommitted(AppAttempt {
                    key: AppKey {
                        app_id: "springfield-watch".into(),
                        event_key: "alpha".into(),
                    },
                    digest: "alpha".into(),
                    landed: run.into(),
                    written_at: jiff::Timestamp::UNIX_EPOCH,
                }),
            )),
        ],
    )
    .await;
}

async fn tail(log: &dyn LogStore) {
    append(
        log,
        "beta",
        vec![
            crate::codec::encode(&jojobot_domain::log::projection::Member::Teaching(
                TeachingEvent::Cleared {
                    run: RunId("homer".into()),
                },
            )),
            crate::codec::encode(&jojobot_domain::log::projection::Member::Teaching(
                TeachingEvent::Recorded {
                    run: RunId("marge".into()),
                    domain: "mail".into(),
                    taught_at: jiff::Timestamp::from_second(1).unwrap(),
                },
            )),
            crate::codec::encode(&jojobot_domain::log::projection::Member::Ledger(
                LedgerEvent::RequestReceiptRecorded {
                    key: request().key,
                    receipt: "beta".into(),
                },
            )),
        ],
    )
    .await;
}

#[derive(Default)]
struct ReadLog {
    log: InMemoryLog,
    positions: Mutex<Vec<Position>>,
    fail_snapshot: bool,
}

#[async_trait::async_trait]
impl LogStore for ReadLog {
    async fn validity(&self) -> Result<Validity, LogError> {
        self.log.validity().await
    }
    async fn append(&self, head: Position, batch: &SealedBatch) -> Result<Append, LogError> {
        self.log.append(head, batch).await
    }
    async fn read_from(
        &self,
        position: Position,
        bound: usize,
    ) -> Result<Vec<SealedBatch>, LogError> {
        self.positions.lock().unwrap().push(position);
        self.log.read_from(position, bound).await
    }
    async fn load_snapshot(&self) -> Result<Option<ValidatedSnapshot>, LogError> {
        self.log.load_snapshot().await
    }
    async fn store_snapshot(&self, snapshot: &ValidatedSnapshot) -> Result<(), LogError> {
        if self.fail_snapshot {
            return Err(LogError::Store("snapshot write refused".into()));
        }
        self.log.store_snapshot(snapshot).await
    }
}

fn projection(state: &Memory) -> Vec<u8> {
    serde_json::to_vec(state).unwrap()
}

#[tokio::test]
async fn compressed_snapshots_restore_and_replay_when_damaged() {
    let _counting = FINGERPRINT_SKIPS.lock().await;
    let log = InMemoryLog::default();
    prefix(&log, "homer").await;
    let replayed = boot(&log).await.unwrap();
    let expected = projection(&replayed.0);
    // Both replay publication and publication from the serving State use the format.
    for serving in [false, true] {
        if serving {
            take_snapshot(&log, jiff::Timestamp::UNIX_EPOCH)
                .await
                .unwrap();
        }
        let good = log.load_snapshot().await.unwrap().unwrap();
        assert!(
            good.blob.len() < expected.len(),
            "snapshot is not compressed"
        );
        assert_eq!(good.snapshot_format_version, 2);
        assert_eq!(reason_of(&log).await, None, "the snapshot is used");
        let restored = boot(&log).await.unwrap();
        assert_eq!(projection(&restored.0), expected);

        for (damage, reason) in [
            (0, Skip::Length),
            (1, Skip::Checksum),
            (2, Skip::Unreadable),
            (3, Skip::Unreadable),
        ] {
            let mut broken = good.clone();
            if damage == 0 || damage == 3 {
                broken.blob.truncate(broken.blob.len() / 2);
            } else {
                broken.blob[0] ^= 0xff;
            }
            if damage >= 2 {
                broken.serialized_length = broken.blob.len() as u64;
                broken.checksum = Sha256::digest(&broken.blob).into();
            }
            log.replace_snapshot(Some(broken));
            assert_eq!(reason_of(&log).await, Some(reason));
            let recovered = boot(&log).await.unwrap();
            assert_eq!(projection(&recovered.0), expected);
        }
        log.replace_snapshot(Some(good));
    }
}

#[tokio::test]
async fn snapshot_format_levels_keep_shape_changes_and_damage_distinct() {
    use tracing::instrument::WithSubscriber;
    let _counting = FINGERPRINT_SKIPS.lock().await;
    let log = InMemoryLog::default();
    prefix(&log, "homer").await;
    let expected = projection(&boot(&log).await.unwrap().0);
    let good = log.load_snapshot().await.unwrap().unwrap();
    for (format, fingerprint, reason, level) in [
        (1, PROJECTION_FINGERPRINT ^ 1, "fingerprint", "INFO"),
        (FORMAT + 1, PROJECTION_FINGERPRINT, "format", "WARN"),
        (0, 0, "format", "WARN"),
    ] {
        let mut snapshot = good.clone();
        snapshot.snapshot_format_version = format;
        snapshot.projection_version = fingerprint;
        log.replace_snapshot(Some(snapshot));
        let captured = crate::log_capture::Captured::default();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_writer(captured.clone())
            .with_max_level(tracing::Level::INFO)
            .finish();
        let replayed = boot(&log).with_subscriber(subscriber).await.unwrap();
        assert!(captured.text().contains("from_snapshot=false"));
        assert_eq!(projection(&replayed.0), expected);
        let said = captured.text();
        let reasons: Vec<_> = said
            .lines()
            .filter(|line| line.contains("reason="))
            .collect();
        assert_eq!(reasons.len(), 1, "{said}");
        assert!(
            reasons[0].contains(reason) && reasons[0].contains(level),
            "{said}"
        );
    }
}

/// Actual snapshots from two different prefixes make accepting a bad snapshot
/// observably wrong. Every refusal row must replay the whole log, while the
/// valid row must skip its prefix and preserve both families and their tail.
#[tokio::test]
async fn snapshot_boot_agrees_with_full_replay_and_discards_each_bad_snapshot() {
    let _counting = FINGERPRINT_SKIPS.lock().await;
    let log = InMemoryLog::default();
    prefix(&log, "homer").await;
    take_snapshot(&log, jiff::Timestamp::UNIX_EPOCH)
        .await
        .unwrap();
    let good = log.load_snapshot().await.unwrap().unwrap();
    let original = log.validity().await.unwrap();
    tail(&log).await;
    log.replace_snapshot(None);
    let no_snapshot = ReadLog {
        log: log.clone(),
        ..ReadLog::default()
    };
    let full = boot(&no_snapshot).await.unwrap();
    assert_eq!(
        no_snapshot.positions.lock().unwrap().first(),
        Some(&Position(0))
    );
    assert!(!full.0.teaching.told(&RunId("homer".into()), "claims"));
    assert!(full.0.teaching.told(&RunId("marge".into()), "mail"));
    assert_eq!(
        full.0
            .ledger
            .lookup(
                &request().key.actor,
                &request().key.id,
                jiff::Timestamp::UNIX_EPOCH
            )
            .unwrap()
            .receipt
            .as_deref(),
        Some("beta")
    );
    let expected = projection(&full.0);
    let wire: serde_json::Value =
        serde_json::from_slice(&zstd::stream::decode_all(&good.blob[..]).unwrap()).unwrap();
    assert!(
        wire["ledger"].get("history").is_none(),
        "the ledger's old event copy is not a projection"
    );

    log.replace_snapshot(Some(good.clone()));
    let read = ReadLog {
        log: log.clone(),
        ..ReadLog::default()
    };
    let from_snapshot = boot(&read).await.unwrap();
    assert_eq!(projection(&from_snapshot.0), expected);
    assert_eq!(from_snapshot.0.position, full.0.position);
    assert_eq!(
        read.positions.lock().unwrap()[..2],
        [Position(good.covered_position.0 - 1), good.covered_position]
    );
    assert!(
        !read.positions.lock().unwrap().contains(&Position(0)),
        "a valid snapshot skips the prefix"
    );

    let alternate = InMemoryLog::default();
    prefix(&alternate, "bart").await;
    take_snapshot(&alternate, jiff::Timestamp::UNIX_EPOCH)
        .await
        .unwrap();
    let alternate = alternate.load_snapshot().await.unwrap().unwrap();
    let mut different = good.clone();
    different.blob = alternate.blob;
    different.serialized_length = different.blob.len() as u64;
    different.checksum = Sha256::digest(&different.blob).into();

    for row in [
        "format",
        "projection",
        "identity",
        "representation",
        "erasure",
        "future_erasure",
        "checksum",
        "length",
        "boundary",
        "batch",
        "decode",
    ] {
        let mut bad = different.clone();
        let mut validity = original.clone();
        match row {
            "format" => bad.snapshot_format_version += 1,
            "projection" => bad.projection_version = bad.projection_version.wrapping_add(1),
            "identity" => bad.log_identity = "another-log".into(),
            "representation" => bad.representation_epoch += 1,
            "erasure" => {
                validity.erasure_epoch += 1;
                validity.earliest_affected_position = Some(good.covered_position);
            }
            "future_erasure" => bad.erasure_epoch += 1,
            "checksum" => bad.checksum[0] ^= 1,
            "length" => bad.serialized_length += 1,
            "boundary" => bad.covered_position.0 -= 1,
            "batch" => bad.batch_checksum[0] ^= 1,
            "decode" => {
                bad.blob = b"{".to_vec();
                bad.serialized_length = 1;
                bad.checksum = Sha256::digest(&bad.blob).into();
            }
            _ => unreachable!(),
        }
        log.set_validity(validity);
        log.replace_snapshot(Some(bad));
        let read = ReadLog {
            log: log.clone(),
            ..ReadLog::default()
        };
        let restored = boot(&read).await.unwrap();
        assert_eq!(projection(&restored.0), expected, "discard row {row}");
        assert!(
            read.positions.lock().unwrap().contains(&Position(0)),
            "discard row {row} must replay"
        );
    }

    // A snapshot strictly before the erasure's first affected position survives.
    let mut after = original.clone();
    after.erasure_epoch = 1;
    after.earliest_affected_position = Some(Position(good.covered_position.0 + 1));
    log.set_validity(after);
    log.replace_snapshot(Some(good.clone()));
    let read = ReadLog {
        log: log.clone(),
        ..ReadLog::default()
    };
    assert_eq!(projection(&boot(&read).await.unwrap().0), expected);
    assert!(!read.positions.lock().unwrap().contains(&Position(0)));
    assert_eq!(
        log.store_snapshot(&good).await,
        Err(LogError::Conflict),
        "an older serializer cannot publish"
    );
}

#[tokio::test]
async fn snapshot_bytes_are_deterministic_and_an_empty_log_round_trips() {
    let log = InMemoryLog::default();
    take_snapshot(&log, jiff::Timestamp::UNIX_EPOCH)
        .await
        .unwrap();
    assert_eq!(boot(&log).await.unwrap().0.position, Position(0));
    prefix(&log, "homer").await;
    take_snapshot(&log, jiff::Timestamp::UNIX_EPOCH)
        .await
        .unwrap();
    let first = log.load_snapshot().await.unwrap().unwrap();
    take_snapshot(&log, jiff::Timestamp::UNIX_EPOCH)
        .await
        .unwrap();
    let second = log.load_snapshot().await.unwrap().unwrap();
    assert_eq!(first, second);

    let mut projections = Vec::new();
    for reverse in [false, true] {
        let mut state = Memory::default();
        let mut keys: Vec<_> = (0..16).collect();
        if reverse {
            keys.reverse();
        }
        for key in keys {
            let mut request = request();
            request.key.id = RequestId(format!("item-{key}"));
            state
                .apply(
                    &Member::Ledger(LedgerEvent::RequestCommitted(Commit {
                        request,
                        landed: "alpha".into(),
                        receipt: None,
                        written_at: jiff::Timestamp::UNIX_EPOCH,
                        expires_at: jiff::Timestamp::from_second(10_000).unwrap(),
                    })),
                    Position(0),
                )
                .unwrap();
        }
        projections.push(projection(&state));
    }
    assert_eq!(
        projections[0], projections[1],
        "map insertion and hash iteration do not change the bytes"
    );
}

/// **A snapshot says what it cost**: the bytes it encoded to and how long the encode took. The
/// memory report reads both from the server's own log.
#[tokio::test]
async fn a_snapshot_says_its_size_and_the_time_its_encode_took() {
    use tracing::instrument::WithSubscriber;
    // With the scoped subscriber as the only one, a case on another thread that reaches the
    // line first caches it as disabled.
    crate::log_capture::log_sink();
    let captured = crate::log_capture::Captured::default();
    let subscriber = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_writer(captured.clone())
        .with_max_level(tracing::Level::INFO)
        .finish();
    let log = InMemoryLog::default();
    take_snapshot(&log, jiff::Timestamp::UNIX_EPOCH)
        .with_subscriber(subscriber)
        .await
        .unwrap();
    let said = captured.text();
    let stored = log.load_snapshot().await.unwrap().unwrap();
    let size = format!("encoded_bytes={} ", stored.serialized_length);
    assert!(
        said.contains(&size) && said.contains("encode_ms="),
        "{said}"
    );
}

/// The same snapshot path stores and restores through the real writer/log port.
#[tokio::test]
async fn snapshot_boot_restores_both_families_from_the_real_store() {
    use crate::dolt::Dolt;
    use crate::dolt_log::DoltLog;
    use crate::testing::{Scratch, free_port, migrated_database};

    let scratch = Scratch::new("snapshot-boot");
    let mut server = Dolt::start(&scratch.0, free_port()).await.unwrap();
    let pool = migrated_database(&server, "alpha").await.unwrap();
    let log = DoltLog::open(pool.clone()).await.unwrap();
    prefix(&log, "homer").await;
    take_snapshot(&log, jiff::Timestamp::UNIX_EPOCH)
        .await
        .unwrap();
    tail(&log).await;
    drop(log);
    let reopened = DoltLog::open(pool).await.unwrap();
    let restored = boot(&reopened).await.unwrap();
    let mut full = Memory::default();
    for batch in reopened.read_from(Position(0), 256).await.unwrap() {
        crate::writer::read_into(&mut full, &batch).unwrap();
    }
    assert_eq!(projection(&restored.0), projection(&full));
    assert!(restored.0.teaching.told(&RunId("marge".into()), "mail"));
    assert_eq!(
        restored
            .0
            .ledger
            .lookup(
                &request().key.actor,
                &request().key.id,
                jiff::Timestamp::UNIX_EPOCH
            )
            .unwrap()
            .receipt
            .as_deref(),
        Some("beta")
    );
    drop(reopened);
    server.stop().await;
}

/// What `restored` says of the snapshot the log holds now: none when it is used.
/// **A log that ends before its own snapshot refuses the start**, and keeps the snapshot: a
/// restore from a backup of the log leaves the newer snapshot beside it. A snapshot of another
/// shape is a snapshot all the same. A snapshot of another generation of the log says nothing
/// about where this one ended, so the start reads the log as it does for any snapshot it skips.
#[tokio::test]
async fn a_log_shorter_than_its_snapshot_refuses_the_start_and_keeps_the_snapshot() {
    let _counting = FINGERPRINT_SKIPS.lock().await;
    let longer = InMemoryLog::default();
    prefix(&longer, "homer").await;
    tail(&longer).await;
    let covered = take_snapshot(&longer, jiff::Timestamp::UNIX_EPOCH)
        .await
        .unwrap();
    let held = longer.load_snapshot().await.unwrap().unwrap();
    let validity = longer.validity().await.unwrap();
    let shorter = InMemoryLog::default();
    prefix(&shorter, "homer").await;
    let end = boot(&shorter).await.unwrap().0.position;
    assert!(end < covered);

    type Break = fn(&mut ValidatedSnapshot, &mut Validity);
    let table: [(&str, Break, bool); 7] = [
        ("as taken", |_, _| {}, true),
        (
            "another shape",
            |snapshot, _| snapshot.projection_version ^= 1,
            true,
        ),
        (
            "another format",
            |snapshot, _| snapshot.snapshot_format_version += 1,
            true,
        ),
        ("damaged", |snapshot, _| snapshot.blob[0] ^= 1, true),
        (
            "another log",
            |snapshot, _| snapshot.log_identity.push('x'),
            false,
        ),
        (
            "another epoch",
            |_, validity| validity.representation_epoch += 1,
            false,
        ),
        (
            "erased",
            |_, validity| {
                validity.erasure_epoch += 1;
                validity.earliest_affected_position = Some(Position(1));
            },
            false,
        ),
    ];
    for (row, broken, refuses) in table {
        let (mut snapshot, mut validity) = (held.clone(), validity.clone());
        broken(&mut snapshot, &mut validity);
        shorter.set_validity(validity);
        shorter.replace_snapshot(Some(snapshot.clone()));
        let started = boot(&shorter).await;
        let kept = shorter.load_snapshot().await.unwrap();
        if !refuses {
            assert_eq!(started.unwrap().0.position, end, "{row} starts");
            continue;
        }
        let Err(LogError::Store(why)) = started else {
            panic!("{row}: a shortened log started");
        };
        for position in [end, covered] {
            let said = format!("position {}", position.0);
            assert!(why.contains(&said), "{row}: {why}");
        }
        assert_eq!(kept, Some(snapshot), "{row}: the snapshot is kept");
    }
}

async fn reason_of(log: &InMemoryLog) -> Option<Skip> {
    let validity = log.validity().await.unwrap();
    let held = log.load_snapshot().await.unwrap();
    restored(log, &validity, held.as_ref()).await.unwrap().err()
}

/// **A snapshot of a State that holds a declaration of a retired kind is read
/// back.** The kind is in no loaded set, so the field's token is kept as written
/// and the snapshot carries it; a boot that could not read it would replay the
/// whole log and publish another snapshot it could not read.
#[tokio::test]
async fn a_snapshot_holding_a_declaration_of_a_retired_kind_is_used() {
    use jojobot_domain::log::Event;
    use jojobot_domain::log::claims::ClaimEvent;
    use jojobot_domain::memory::types::{DeclaredType, Field, Fold, Kinds, Origin, ValueType};

    let declaration = Event {
        event_kind: String::new(),
        meaning_version: 1,
        actor: None,
        run: Some(jojobot_domain::log::RunId("run-a".into())),
        session_card: None,
        request: None,
        occurred_at: None,
        written_at: Some(jiff::Timestamp::UNIX_EPOCH),
        imported_source_time: None,
        payload: ClaimEvent::TypeDeclared {
            kind: ObjectId("k5".into()),
            declaration: DeclaredType {
                name: "tally".into(),
                fields: vec![Field {
                    key: "owner".into(),
                    holds: ValueType::Reference,
                    points_at: Kinds::of_logged_token("retired-lemur|retired-stoat"),
                    folds: Fold::Newest,
                    required: false,
                    list: false,
                    one_of: None,
                }],
                origin: Origin::Declared,
                must: None,
            },
        },
    };
    let log = InMemoryLog::default();
    append(&log, "alpha", vec![crate::codec::encode_own(&declaration)]).await;
    take_snapshot(&log, jiff::Timestamp::UNIX_EPOCH)
        .await
        .expect("a snapshot of the State is published");
    let validity = log.validity().await.unwrap();
    let held = log.load_snapshot().await.unwrap();
    let restored = restored(&log, &validity, held.as_ref())
        .await
        .unwrap()
        .expect("the snapshot is used");
    let declarations = restored.0.claims.declared_types();
    assert_eq!(
        declarations,
        vec![DeclaredType {
            name: "tally".into(),
            fields: vec![Field {
                key: "owner".into(),
                holds: ValueType::Reference,
                points_at: Kinds::of_logged_token("retired-lemur|retired-stoat"),
                folds: Fold::Newest,
                required: false,
                list: false,
                one_of: None,
            }],
            origin: Origin::Declared,
            must: None,
        }]
    );
    assert_eq!(
        declarations[0].fields[0]
            .points_at
            .as_ref()
            .unwrap()
            .as_token(),
        "retired-lemur|retired-stoat"
    );
}

/// **One defect, one named reason.** The control is a good snapshot and a good
/// validity; each row breaks exactly one thing, and the function that decides says
/// which. A row that is not a defect (an erasure after the snapshot's last
/// position) names nothing.
#[tokio::test]
async fn each_defect_of_a_snapshot_has_its_own_named_reason() {
    let log = InMemoryLog::default();
    prefix(&log, "homer").await;
    take_snapshot(&log, jiff::Timestamp::UNIX_EPOCH)
        .await
        .unwrap();
    let good = log.load_snapshot().await.unwrap().unwrap();
    let validity = log.validity().await.unwrap();
    assert_eq!(refusal(&good, &validity), None, "the control is usable");

    type Break = fn(&mut ValidatedSnapshot, &mut Validity);
    //   (the row, what it breaks, the reason named)
    let table: [(&str, Break, Option<Skip>); 8] = [
        (
            "format",
            |snapshot, _| snapshot.snapshot_format_version += 1,
            Some(Skip::Format),
        ),
        (
            "fingerprint",
            |snapshot, _| snapshot.projection_version ^= 1,
            Some(Skip::Fingerprint),
        ),
        (
            "identity",
            |snapshot, _| snapshot.log_identity.push('x'),
            Some(Skip::Identity),
        ),
        (
            "epoch",
            |_, validity| validity.representation_epoch += 1,
            Some(Skip::Epoch),
        ),
        (
            "erasure over the snapshot",
            |_, validity| {
                validity.erasure_epoch += 1;
                validity.earliest_affected_position = Some(Position(0));
            },
            Some(Skip::Erasure),
        ),
        (
            "erasure after the snapshot",
            |snapshot, validity| {
                validity.erasure_epoch += 1;
                validity.earliest_affected_position =
                    Some(Position(snapshot.covered_position.0 + 1));
            },
            None,
        ),
        (
            "length",
            |snapshot, _| snapshot.serialized_length += 1,
            Some(Skip::Length),
        ),
        (
            "checksum",
            |snapshot, _| snapshot.blob[0] ^= 1,
            Some(Skip::Checksum),
        ),
    ];
    for (row, broken, reason) in table {
        let (mut snapshot, mut validity) = (good.clone(), validity.clone());
        broken(&mut snapshot, &mut validity);
        assert_eq!(refusal(&snapshot, &validity), reason, "{row}");
    }

    // The three reasons that need the log: none held, a snapshot not tied to a
    // batch, and a blob that is not this build's State.
    log.replace_snapshot(None);
    assert_eq!(reason_of(&log).await, Some(Skip::NoneHeld));
    let mut untied = good.clone();
    untied.batch_checksum[0] ^= 1;
    log.replace_snapshot(Some(untied));
    assert_eq!(reason_of(&log).await, Some(Skip::Boundary));
    let mut unreadable = good.clone();
    unreadable.blob = zstd::stream::encode_all(&b"not a state"[..], 1).unwrap();
    unreadable.serialized_length = unreadable.blob.len() as u64;
    unreadable.checksum = Sha256::digest(&unreadable.blob).into();
    log.replace_snapshot(Some(unreadable));
    assert_eq!(reason_of(&log).await, Some(Skip::Unreadable));
    // A blob that parses as this build's State but keeps the position zero, which no batch
    // holds, is unreadable too.
    fn zero_first(value: &mut serde_json::Value) -> bool {
        match value {
            serde_json::Value::Object(fields) => {
                if fields
                    .get("position")
                    .is_some_and(serde_json::Value::is_u64)
                {
                    fields.insert("position".into(), serde_json::json!(0));
                    return true;
                }
                fields.values_mut().any(zero_first)
            }
            serde_json::Value::Array(items) => items.iter_mut().any(zero_first),
            _ => false,
        }
    }
    use jojobot_domain::log::claims::{ClaimEvent, KindId, ObjectBody};
    let claiming = InMemoryLog::default();
    append(
        &claiming,
        "claims",
        vec![crate::codec::encode_own(&jojobot_domain::log::Event {
            event_kind: String::new(),
            meaning_version: 1,
            actor: None,
            run: None,
            session_card: None,
            request: None,
            occurred_at: None,
            written_at: None,
            imported_source_time: None,
            payload: ClaimEvent::ObjectCreated {
                object: ObjectId("k1".into()),
                body: ObjectBody {
                    kind: KindId("person".into()),
                    parent: None,
                    name: "person:homer".into(),
                    source: "operator".into(),
                    aliases: Vec::new(),
                    boot: None,
                    metadata: Default::default(),
                    archived: false,
                    bound_to: None,
                },
            },
        })],
    )
    .await;
    take_snapshot(&claiming, jiff::Timestamp::UNIX_EPOCH)
        .await
        .unwrap();
    let good = claiming.load_snapshot().await.unwrap().unwrap();
    let mut parsed: serde_json::Value =
        serde_json::from_slice(&zstd::stream::decode_all(&good.blob[..]).unwrap()).unwrap();
    assert!(
        zero_first(&mut parsed["claims"]),
        "the control State keeps a claims position to zero"
    );
    let mut zeroed = good.clone();
    zeroed.blob = zstd::stream::encode_all(&serde_json::to_vec(&parsed).unwrap()[..], 1).unwrap();
    zeroed.serialized_length = zeroed.blob.len() as u64;
    zeroed.checksum = Sha256::digest(&zeroed.blob).into();
    claiming.replace_snapshot(Some(zeroed));
    assert_eq!(reason_of(&claiming).await, Some(Skip::Unreadable));
}

/// **A boot that skips a snapshot counts the skip under its reason.** The count is
/// the one /metrics serves, so a deploy that replays from zero is seen.
#[tokio::test]
async fn a_boot_that_skips_a_snapshot_counts_it_by_reason() {
    let _counting = FINGERPRINT_SKIPS.lock().await;
    let count = |name: &str| {
        skip_counts()
            .into_iter()
            .find(|(each, _)| *each == name)
            .map(|(_, count)| count)
            .expect("every reason has a count")
    };
    let log = InMemoryLog::default();
    prefix(&log, "homer").await;
    take_snapshot(&log, jiff::Timestamp::UNIX_EPOCH)
        .await
        .unwrap();
    let mut stale = log.load_snapshot().await.unwrap().unwrap();
    stale.projection_version ^= 1;
    log.replace_snapshot(Some(stale));
    let before = count("fingerprint");
    boot(&log).await.unwrap();
    assert_eq!(
        count("fingerprint"),
        before + 1,
        "a fingerprint skip is counted once"
    );
}

/// **The ten reasons are served under these names.** The boot line and the
/// `reason` label of `jojobot_snapshot_skips` carry them, and a scraper, a
/// dashboard or an alert reads them from outside this process, so the spellings
/// are written out here and not taken from the list they are checked against.
#[test]
fn the_skip_reasons_are_served_under_these_ten_names() {
    let served: Vec<&str> = Skip::ALL.iter().map(|skip| skip.name()).collect();
    assert_eq!(
        served,
        [
            "none_held",
            "format",
            "fingerprint",
            "identity",
            "epoch",
            "erasure",
            "length",
            "checksum",
            "boundary",
            "unreadable",
        ]
    );
}

/// **Each reason counts at its own place in the list**, so the count a scrape
/// serves under a name is the count of that reason and of no other.
#[test]
fn every_reason_counts_at_its_own_place_in_the_list() {
    for (at, skip) in Skip::ALL.iter().enumerate() {
        assert_eq!(skip.index(), at, "{}", skip.name());
    }
}

/// A missing snapshot is expected only when the log has no history.
#[tokio::test]
async fn snapshot_none_held_levels_follow_history() {
    use tracing::instrument::WithSubscriber;
    let _counting = FINGERPRINT_SKIPS.lock().await;
    for (history, level) in [(false, "INFO"), (true, "WARN")] {
        let log = InMemoryLog::default();
        if history {
            prefix(&log, "homer").await;
        }
        let captured = crate::log_capture::Captured::default();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_writer(captured.clone())
            .with_max_level(tracing::Level::INFO)
            .finish();
        boot(&log).with_subscriber(subscriber).await.unwrap();
        let said = captured.text();
        let lines: Vec<_> = said
            .lines()
            .filter(|line| line.contains("reason="))
            .collect();
        assert_eq!(lines.len(), 1, "{said}");
        assert!(
            lines[0].contains("none_held") && lines[0].contains(level),
            "{said}"
        );
    }
}

#[tokio::test]
async fn snapshot_publication_failure_keeps_the_replayed_boot() {
    use tracing::instrument::WithSubscriber;
    let log = ReadLog {
        fail_snapshot: true,
        ..ReadLog::default()
    };
    prefix(&log, "homer").await;
    tail(&log).await;
    let mut expected = Memory::default();
    for batch in log.read_from(Position(0), 256).await.unwrap() {
        crate::writer::read_into(&mut expected, &batch).unwrap();
    }
    let captured = crate::log_capture::Captured::default();
    let subscriber = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_writer(captured.clone())
        .with_max_level(tracing::Level::INFO)
        .finish();
    let boot = boot(&log).with_subscriber(subscriber).await.unwrap();
    assert_eq!(projection(&boot.0), projection(&expected));
    assert_eq!(boot.0.position, Position(6));
    assert_eq!(boot.1, Position(0));
    assert!(log.load_snapshot().await.unwrap().is_none());
    let said = captured.text();
    assert!(
        said.lines()
            .any(|line| line.contains("WARN") && line.contains("snapshot write refused")),
        "{said}"
    );
}

/// A log that holds batches and refuses to hand over a member: only a checksum can be read.
struct ChecksumsOnly(InMemoryLog);

#[async_trait::async_trait]
impl LogStore for ChecksumsOnly {
    async fn validity(&self) -> Result<Validity, LogError> {
        self.0.validity().await
    }
    async fn append(&self, head: Position, batch: &SealedBatch) -> Result<Append, LogError> {
        self.0.append(head, batch).await
    }
    async fn read_from(&self, _: Position, _: usize) -> Result<Vec<SealedBatch>, LogError> {
        Err(LogError::Store("a member was read".into()))
    }
    async fn checksum_ending_at(&self, position: Position) -> Result<Option<[u8; 32]>, LogError> {
        self.0.checksum_ending_at(position).await
    }
    async fn load_snapshot(&self) -> Result<Option<ValidatedSnapshot>, LogError> {
        self.0.load_snapshot().await
    }
    async fn store_snapshot(&self, snapshot: &ValidatedSnapshot) -> Result<(), LogError> {
        self.0.store_snapshot(snapshot).await
    }
}

/// **The boundary check ties a snapshot to its batch through a checksum alone.** Over a log
/// that refuses every member read, a good snapshot is restored, and one tied to another batch
/// is refused as a boundary.
#[tokio::test]
async fn the_boundary_check_asks_for_a_checksum_and_reads_no_member() {
    let log = InMemoryLog::default();
    prefix(&log, "homer").await;
    take_snapshot(&log, jiff::Timestamp::UNIX_EPOCH)
        .await
        .unwrap();
    let good = log.load_snapshot().await.unwrap().unwrap();
    assert_ne!(good.covered_position, Position(0));
    let log = ChecksumsOnly(log);
    let validity = log.validity().await.unwrap();
    let held = Some(good.clone());
    let skipped = restored(&log, &validity, held.as_ref()).await.unwrap();
    assert_eq!(skipped.err(), None);
    let mut untied = good;
    untied.batch_checksum[0] ^= 1;
    assert_eq!(
        restored(&log, &validity, Some(&untied))
            .await
            .unwrap()
            .err(),
        Some(Skip::Boundary)
    );
}

/// A log that lost the batch starting at one position.
struct Without(InMemoryLog, Position);

#[async_trait::async_trait]
impl LogStore for Without {
    async fn validity(&self) -> Result<Validity, LogError> {
        self.0.validity().await
    }
    async fn append(&self, head: Position, batch: &SealedBatch) -> Result<Append, LogError> {
        self.0.append(head, batch).await
    }
    async fn read_from(
        &self,
        position: Position,
        bound: usize,
    ) -> Result<Vec<SealedBatch>, LogError> {
        let mut batches = self.0.read_from(position, bound).await?;
        batches.retain(|batch| batch.range().first != self.1);
        Ok(batches)
    }
    async fn load_snapshot(&self) -> Result<Option<ValidatedSnapshot>, LogError> {
        self.0.load_snapshot().await
    }
    async fn store_snapshot(&self, snapshot: &ValidatedSnapshot) -> Result<(), LogError> {
        self.0.store_snapshot(snapshot).await
    }
}

/// **A start that meets a missing batch stops, names the positions and writes no snapshot.** Each
/// batch here applies by itself, so only its place in the log shows the loss.
#[tokio::test]
async fn a_missing_batch_stops_the_start_and_no_snapshot_is_written() {
    let log = InMemoryLog::default();
    for run in ["homer", "lisa", "marge"] {
        let taught = Member::Teaching(TeachingEvent::Recorded {
            run: RunId(run.into()),
            domain: "claims".into(),
            taught_at: jiff::Timestamp::UNIX_EPOCH,
        });
        append(&log, run, vec![crate::codec::encode(&taught)]).await;
    }
    let holed = Without(log, Position(2));

    let refused = boot(&holed).await.err();

    let refused = refused.expect("the start passed over a missing batch");
    assert!(
        matches!(&refused, LogError::Store(why) if why.contains("positions 2 to 2")),
        "the refusal names what is missing: {refused:?}"
    );
    assert_eq!(holed.0.load_snapshot().await.unwrap(), None);
}
