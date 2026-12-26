use super::*;

use jojobot_adapters::family_codec::FamilyEvent;
use jojobot_adapters::testing::TestStore;
use jojobot_domain::log::mail::MailEvent;
use jojobot_domain::log::sessions::{Begin, Counted, SessionEvent};
use jojobot_domain::log::{Append, Event, RunId};
use jojobot_domain::mailbox::{Acting, MailboxName, MessageId, NewMessage};
use jojobot_domain::usage::{CallKey, CallOutcome};

/// The recorder's seed is emitted by the real writer, with no legacy claim rows.
/// Scaling must retain that seed and grow the claims, revisions and key trails
/// that a later boot serves, rather than skip their empty tables.
#[tokio::test]
async fn scale_to_grows_the_retained_log_population() {
    let scratch = Scratch::new("scale-retained-log");
    let mut store = scaling_store(&scratch).await;
    let pool = store.pool().clone();
    seed_a_recording(&pool).await;
    let target = Scale {
        things: 1,
        claims: 4,
        fact_writes: 7,
        field_writes: 20,
        messages: 1_201,
        run_calls: 7,
        tool_calls: 11,
    };
    let prefix = {
        let writer = Writer::default();
        let log = DoltLog::open(pool.clone(), writer.clone())
            .await
            .expect("the seed log opens");
        let held = log
            .read_from(Position(0), 100_000)
            .await
            .expect("the seed log reads");
        drop(log);
        writer.drain().await;
        held
    };
    let counts = scale_to(&pool, &target).await;
    let writer = Writer::default();
    let log = DoltLog::open(pool.clone(), writer.clone())
        .await
        .expect("the grown log opens");
    let batches = log
        .read_from(Position(0), 100_000)
        .await
        .expect("the log reads");
    assert_eq!(
        &batches[..prefix.len()],
        prefix.as_slice(),
        "the retained prefix stays byte-for-byte"
    );
    let state = claims_state_from(&writer);
    let home = state
        .resolve("thing:kettle")
        .expect("the original thing remains");
    let records = state.active_records(home);
    assert_eq!(
        records.len(),
        4,
        "scale_to did not grow the retained claims: {counts}"
    );
    assert_eq!(
        records
            .iter()
            .map(|id| state.claim_history(id).len())
            .sum::<usize>(),
        7,
        "scale_to must grow real revisions, not only new claims"
    );
    let trails = state.key_trails(home);
    assert_eq!(
        trails.history.values().map(Vec::len).sum::<usize>(),
        20,
        "copies and revisions must grow the field writes"
    );
    let addresses: std::collections::BTreeSet<_> = records
        .iter()
        .map(|id| {
            state
                .fact(id)
                .expect("the claim reads")
                .address()
                .to_string()
        })
        .collect();
    assert_eq!(
        addresses.len(),
        4,
        "copies must have distinct served addresses"
    );
    assert!(
        state.claim_at("thing:kettle#f1").is_some(),
        "the seed address stays bound"
    );
    assert_eq!(
        claims_counts(&batches).1,
        1,
        "scaling keeps the original import"
    );
    for n in 0..SETS_PER_CLAIM {
        let key_name = format!("load_key_{n}");
        let trail = &trails.history[&key_name];
        let ordinals: Vec<_> = batches
            .iter()
            .flat_map(|batch| batch.members())
            .filter_map(|member| jojobot_adapters::claims_log::codec::decode_own(member).unwrap())
            .filter_map(|event| match event.payload {
                jojobot_domain::log::claims::ClaimEvent::FieldWritten {
                    subject,
                    key,
                    ordinal,
                    ..
                } if &subject == home && key.0 == key_name => Some(ordinal),
                _ => None,
            })
            .collect();
        assert_eq!(ordinals, vec![1, 2, 3, 4, 5]);
        assert!(
            trail
                .iter()
                .all(|write| write.value.as_deref() == Some(format!("shelf {n}").as_str()))
        );
    }
    drop(log);
    writer.drain().await;
    // The writer's connection holds the log's lock until the writer is gone.
    drop(writer);
    // **The mail and the calls reach the State a boot folds**, not only the log.
    let served = TestStore::over_begun_log(&pool).await;
    let messages = served.mail.scan_messages().await.expect("the mail reads");
    assert_eq!(
        messages.len(),
        1_201,
        "scale_to did not grow the mail: {counts}"
    );
    assert_eq!(
        messages
            .iter()
            .filter(|message| message.body.len() as i64 == PRODUCTION_MAIL_BYTES)
            .count(),
        1_200,
        "every copy carries production's mail bytes"
    );
    assert_eq!(messages_in_the_log(&batches), 1_201);
    assert!(
        counts.ends_with("messages=1201 sessions=0 tool_calls=11 run_calls=7"),
        "{counts}"
    );
    served.writer().drain().await;
    drop(served);
    store.stop().await;
}

/// One of each thing the scaler copies, written through the real writer.
async fn seed_a_recording(pool: &sqlx::MySqlPool) {
    use jojobot_domain::memory::{EntityId, FactPatch, NewEntity, NewFact};

    // This build opens a session only over a log that says the session import
    // is complete, and a fresh test log does not say it.
    {
        TestStore::open(pool).await.writer().drain().await;
        let writer = Writer::default();
        let log = DoltLog::open(pool.clone(), writer.clone())
            .await
            .expect("the seed log opens");
        let complete = Event {
            written_at: Some(jiff::Timestamp::now()),
            ..Event::new("", 0, None, SessionEvent::SessionsImportCompleted)
        };
        append(
            &log,
            vec![jojobot_adapters::family_codec::encode(&complete).expect("the marker encodes")],
        )
        .await;
        drop(log);
        writer.drain().await;
    }
    let fixture = TestStore::over_begun_log(pool).await;
    let home = EntityId("thing:kettle".into());
    fixture
        .writes
        .add_entity(NewEntity::new(home.clone(), "Kettle", "fixture"))
        .await
        .expect("the seed thing lands")
        .written()
        .expect("not blocked");
    let mut new = NewFact::about(
        home,
        "Load kettle sits on shelf 1 of aisle 1",
        jiff::civil::date(2026, 7, 1),
    );
    for n in 0..SETS_PER_CLAIM {
        let key = format!("load_key_{n}");
        new.fields.insert(key.clone(), format!("shelf {n}"));
        new.sets.insert(key);
    }
    let fact = fixture
        .writes
        .capture(new)
        .await
        .expect("the seed claim lands")
        .written()
        .expect("not blocked");
    fixture
        .writes
        .update_fact(
            &fact.address(),
            FactPatch {
                content: Some("Load kettle sits on shelf 2 of aisle 1".into()),
                ..Default::default()
            },
            &EntityId("bot:sigma".into()),
        )
        .await
        .expect("a real revision lands")
        .written()
        .expect("not blocked");
    let bot = EntityId("bot:sigma".into());
    fixture
        .writes
        .add_entity(NewEntity::new(bot.clone(), "Sigma", "fixture"))
        .await
        .expect("the seed bot lands")
        .written()
        .expect("not blocked");
    let inbox = MailboxName("sigma".into());
    fixture
        .mail
        .create_mailbox(&inbox, &bot, None)
        .await
        .expect("the seed box opens")
        .written()
        .expect("not blocked");
    let now = jiff::Timestamp::now();
    fixture
        .mail
        .post(
            NewMessage {
                mailbox: inbox,
                body: "The kettle sits on shelf 1".into(),
                subject: None,
                sender: bot.to_string(),
                sent_at: now,
                in_reply_to: None,
                supersedes: None,
                sender_mail_waiting_at_send: None,
                posted_by_session: None,
            },
            Acting {
                session: None,
                at: now,
            },
        )
        .await
        .expect("the seed message lands")
        .written()
        .expect("not blocked");
    let sessions = fixture.mail.sessions();
    let run = sessions
        .begin(
            Begin {
                run: RunId("abc123".into()),
                bot: bot.clone(),
                focus: "Load the kettle".into(),
                started_at: now,
                timezone: None,
                started_on: None,
                charter_told: None,
            },
            now,
        )
        .await
        .expect("the seed run begins");
    let refused = sessions
        .count(
            vec![Counted::Call(CallKey {
                bot: Some(bot),
                day: jiff::civil::date(2026, 7, 1),
                verb: "capture".into(),
                outcome: CallOutcome::Landed,
                run: Some(run.0),
            })],
            now,
        )
        .await
        .expect("the seed call is counted");
    assert!(refused.is_empty(), "{refused:?}");
    fixture.writer().drain().await;
}

/// **No claim batch the scaler appends outgrows the loader.** The store's client
/// refuses a statement above its packet limit, and one batch is one row.
#[tokio::test]
async fn scale_to_appends_claims_in_bounded_batches() {
    let scratch = Scratch::new("scale-bounded-batches");
    let mut store = scaling_store(&scratch).await;
    let pool = store.pool().clone();
    seed_a_recording(&pool).await;
    let target = Scale {
        things: 1,
        claims: 200,
        fact_writes: 400,
        field_writes: 1_600,
        messages: 1,
        run_calls: 1,
        tool_calls: 1,
    };
    let counts = scale_to(&pool, &target).await;
    let writer = Writer::default();
    let log = DoltLog::open(pool.clone(), writer.clone())
        .await
        .expect("the grown log opens");
    let batches = every_batch(&log).await;
    let largest = batches.iter().map(|batch| batch.members().len()).max();
    assert!(
        largest.is_some_and(|members| members <= CLAIM_BATCH_MEMBERS),
        "a batch holds {largest:?} members: {counts}"
    );
    let state = claims_state_from(&writer);
    let home = state.resolve("thing:kettle").expect("the thing remains");
    assert_eq!(state.active_records(home).len(), 200, "{counts}");
    drop(log);
    writer.drain().await;
    store.stop().await;
}

/// The messages a log holds.
pub(super) fn messages_in_the_log(batches: &[SealedBatch]) -> i64 {
    of_family::<MailEvent>(batches)
        .iter()
        .filter(|event| matches!(event.payload, MailEvent::MessagePosted(_)))
        .count() as i64
}

fn of_family<P: FamilyEvent>(batches: &[SealedBatch]) -> Vec<Event<P>> {
    batches
        .iter()
        .flat_map(|batch| batch.members())
        .filter_map(|member| {
            jojobot_adapters::family_codec::decode_own(member).expect("the event decodes")
        })
        .collect()
}

/// The calls a log counts, and the ones it counts under a run.
fn calls_in_the_log(batches: &[SealedBatch]) -> (i64, i64) {
    let (mut calls, mut run_calls) = (0, 0);
    for event in of_family::<SessionEvent>(batches) {
        match event.payload {
            SessionEvent::UsageCounted { key, increments } => {
                calls += increments as i64;
                if key.run.is_some() {
                    run_calls += increments as i64;
                }
            }
            SessionEvent::RunUsageImported(usage) => run_calls += usage.calls as i64,
            _ => {}
        }
    }
    (calls, run_calls)
}

/// Copies of the posted messages, up to `target`, each a new message of
/// production's bytes that stays unread.
fn copied_mail(batches: &[SealedBatch], target: i64) -> Vec<Vec<u8>> {
    let missing = (target - messages_in_the_log(batches)).max(0) as usize;
    let posted: Vec<_> = of_family::<MailEvent>(batches)
        .into_iter()
        .filter(|event| matches!(event.payload, MailEvent::MessagePosted(_)))
        .collect();
    assert!(
        missing == 0 || !posted.is_empty(),
        "the recorder holds a message to copy"
    );
    let padding = filler(PRODUCTION_MAIL_BYTES);
    (0..missing)
        .map(|index| {
            let mut copy = posted[index % posted.len()].clone();
            if let MailEvent::MessagePosted(message) = &mut copy.payload {
                let id = MessageId(format!("{}c{}", message.message.0, index + 1));
                message.message = id.clone();
                message.thread_root = id;
                message.in_reply_to = None;
                message.supersedes = None;
                let short = (PRODUCTION_MAIL_BYTES as usize).saturating_sub(message.body.len());
                message.body.push_str(&padding[..short]);
            }
            jojobot_adapters::family_codec::encode(&copy).expect("a message encodes")
        })
        .collect()
}

/// The counts that bring the log to `tool_calls`, `run_calls` of them under a run.
/// A count is a sum, so one event carries each difference.
fn added_calls(batches: &[SealedBatch], tool_calls: i64, run_calls: i64) -> Vec<Vec<u8>> {
    let (calls, in_runs) = calls_in_the_log(batches);
    let under_run = (run_calls - in_runs).max(0);
    let under_none = (tool_calls - calls - under_run).max(0);
    if under_run == 0 && under_none == 0 {
        return Vec::new();
    }
    let seed = of_family::<SessionEvent>(batches)
        .into_iter()
        .find(|event| {
            matches!(&event.payload,
            SessionEvent::UsageCounted { key, .. } if key.run.is_some())
        })
        .expect("the recorder counts a call of a run");
    [(under_run, true), (under_none, false)]
        .into_iter()
        .filter(|(more, _)| *more > 0)
        .map(|(more, of_run)| {
            let mut count = seed.clone();
            if let SessionEvent::UsageCounted { key, increments } = &mut count.payload {
                if !of_run {
                    key.run = None;
                }
                *increments = more as u64;
            }
            jojobot_adapters::family_codec::encode(&count).expect("a count encodes")
        })
        .collect()
}

async fn every_batch(log: &DoltLog) -> Vec<SealedBatch> {
    log.read_from(Position(0), 1_000_000)
        .await
        .expect("the population log reads")
}

async fn append(log: &DoltLog, members: Vec<Vec<u8>>) {
    let head = log.head().expect("the population head reads");
    let batch = SealedBatch::seal(
        BatchId(format!("boot-population-{}", head.0)),
        head,
        jiff::Timestamp::now(),
        1,
        members,
    )
    .expect("the population batch seals");
    assert!(matches!(
        log.append(head, &batch)
            .await
            .expect("the population appends"),
        Append::Committed(_)
    ));
}

/// The members of one claim batch at most: the size of the batches that hold
/// production's imported claims.
const CLAIM_BATCH_MEMBERS: usize = 128;

/// Add one claim's events to the pending batch, and append the batch first when
/// they do not fit in it.
async fn push_claim(log: &DoltLog, pending: &mut Vec<Vec<u8>>, claim: Vec<Vec<u8>>) {
    if !pending.is_empty() && pending.len() + claim.len() > CLAIM_BATCH_MEMBERS {
        append(log, std::mem::take(pending)).await;
    }
    pending.extend(claim);
}

/// Retain the recorder's prefix and append copies through its log writer. The
/// log is the only record of what the recorder wrote.
pub(super) async fn scale_log_to(pool: &sqlx::MySqlPool, target: &Scale) -> [i64; 7] {
    use jojobot_domain::log::claims::ClaimEvent;
    use jojobot_domain::log::{ObjectId, RecordId};
    use std::collections::BTreeMap;

    async fn events(log: &DoltLog) -> Vec<Event<ClaimEvent>> {
        log.read_from(Position(0), 1_000_000)
            .await
            .expect("the population log reads")
            .iter()
            .flat_map(|batch| batch.members())
            .filter_map(|member| {
                jojobot_adapters::claims_log::codec::decode_own(member)
                    .expect("the population event decodes")
            })
            .collect()
    }

    fn dimensions(events: &[Event<ClaimEvent>]) -> [i64; 4] {
        let mut objects = std::collections::BTreeSet::new();
        let mut records = std::collections::BTreeSet::new();
        let (mut writes, mut fields) = (0, 0);
        for event in events {
            match &event.payload {
                ClaimEvent::ObjectCreated { object, .. }
                | ClaimEvent::ObjectBaselined { object, .. } => {
                    objects.insert(object);
                }
                ClaimEvent::RecordCreated { record, .. }
                | ClaimEvent::RecordRevised { record, .. } => {
                    records.insert(record);
                    writes += 1;
                }
                ClaimEvent::FieldWritten { .. } => fields += 1,
                _ => {}
            }
        }
        [objects.len() as i64, records.len() as i64, writes, fields]
    }

    fn copy_fields(
        fields: &[Event<ClaimEvent>],
        record: &RecordId,
        ordinals: &mut BTreeMap<(ObjectId, jojobot_domain::log::claims::KeyId), u64>,
        limit: usize,
    ) -> Vec<Vec<u8>> {
        fields
            .iter()
            .take(limit)
            .map(|source| {
                let mut event = source.clone();
                if let ClaimEvent::FieldWritten {
                    record: at,
                    subject,
                    key,
                    ordinal,
                    ..
                } = &mut event.payload
                {
                    *at = record.clone();
                    let next = ordinals.entry((subject.clone(), key.clone())).or_default();
                    *next += 1;
                    *ordinal = *next;
                }
                jojobot_adapters::claims_log::codec::encode(&event)
            })
            .collect()
    }

    let writer = Writer::default();
    let log = DoltLog::open(pool.clone(), writer.clone())
        .await
        .expect("the population log opens");
    let original = events(&log).await;
    let mut held = dimensions(&original);
    let mut records = BTreeMap::new();
    let mut fields = BTreeMap::<RecordId, Vec<Event<ClaimEvent>>>::new();
    let mut ordinals = BTreeMap::new();
    for event in &original {
        match &event.payload {
            ClaimEvent::RecordCreated { record, .. } | ClaimEvent::RecordRevised { record, .. } => {
                records.insert(record.clone(), event.clone());
            }
            ClaimEvent::FieldWritten {
                record,
                subject,
                key,
                ordinal,
                ..
            } => {
                fields
                    .entry(record.clone())
                    .or_default()
                    .push(event.clone());
                let last = ordinals.entry((subject.clone(), key.clone())).or_insert(0);
                *last = (*last).max(*ordinal);
            }
            _ => {}
        }
    }
    let seeds: Vec<_> = records
        .into_iter()
        .filter(|(_, event)| {
            matches!(&event.payload,
            ClaimEvent::RecordCreated { claim, .. } | ClaimEvent::RecordRevised { claim, .. }
                if claim.content.starts_with("Load ") && claim.content.contains(" sits on shelf"))
        })
        .collect();
    assert!(!seeds.is_empty(), "the recorder holds a load claim to copy");
    let mut members = Vec::new();
    for index in 0..(target.claims - held[1]).max(0) as usize {
        let (source, event) = &seeds[index % seeds.len()];
        let mut copy = event.clone();
        let mut claim = match copy.payload {
            ClaimEvent::RecordCreated { claim, .. } | ClaimEvent::RecordRevised { claim, .. } => {
                claim
            }
            _ => unreachable!(),
        };
        let record = RecordId(format!("{}x{}", source.0, index + 1));
        claim.label = format!("{}x{}", claim.label, index + 1);
        copy.payload = ClaimEvent::RecordCreated {
            record: record.clone(),
            claim,
        };
        let mut claim_events = vec![jojobot_adapters::claims_log::codec::encode(&copy)];
        let copied = copy_fields(&fields[source], &record, &mut ordinals, usize::MAX);
        held[3] += copied.len() as i64;
        claim_events.extend(copied);
        push_claim(&log, &mut members, claim_events).await;
        held[1] += 1;
        held[2] += 1;
    }
    let mut index = 0;
    while held[2] < target.fact_writes || held[3] < target.field_writes {
        let (record, event) = &seeds[index % seeds.len()];
        let mut revision = event.clone();
        let claim = match revision.payload {
            ClaimEvent::RecordCreated { claim, .. } | ClaimEvent::RecordRevised { claim, .. } => {
                claim
            }
            _ => unreachable!(),
        };
        revision.payload = ClaimEvent::RecordRevised {
            record: record.clone(),
            claim,
        };
        let mut claim_events = vec![jojobot_adapters::claims_log::codec::encode(&revision)];
        held[2] += 1;
        let copied = copy_fields(
            &fields[record],
            record,
            &mut ordinals,
            (target.field_writes - held[3]).max(0) as usize,
        );
        assert!(
            !copied.is_empty() || held[3] >= target.field_writes,
            "a load claim has no field writes to copy"
        );
        held[3] += copied.len() as i64;
        claim_events.extend(copied);
        push_claim(&log, &mut members, claim_events).await;
        index += 1;
    }
    if !members.is_empty() {
        append(&log, members).await;
    }
    let held = every_batch(&log).await;
    // Mail lands in batches of the size a busy day writes, so no one batch carries
    // the whole mailbox.
    for chunk in copied_mail(&held, target.messages).chunks(500) {
        append(&log, chunk.to_vec()).await;
    }
    let calls = added_calls(&held, target.tool_calls, target.run_calls);
    if !calls.is_empty() {
        append(&log, calls).await;
    }
    let held = every_batch(&log).await;
    let [things, claims, fact_writes, field_writes] = dimensions(&events(&log).await);
    let (tool_calls, run_calls) = calls_in_the_log(&held);
    // The next reader of this store opens the log for itself.
    drop(log);
    writer.drain().await;
    [
        things,
        claims,
        fact_writes,
        field_writes,
        messages_in_the_log(&held),
        tool_calls,
        run_calls,
    ]
}

/// Copy the rows of `table` that `filter` selects, once, with the columns in
/// `replace` computed instead of copied. The column list is read from the store,
/// so a column a later migration adds is copied too.
pub(super) async fn copy_rows(
    pool: &sqlx::MySqlPool,
    table: &str,
    replace: &[(&str, String)],
    filter: &str,
) {
    use sqlx::Row;
    let columns: Vec<String> =
        sqlx::query(sqlx::AssertSqlSafe(format!("SHOW COLUMNS FROM {table}")))
            .fetch_all(pool)
            .await
            .expect("the columns read")
            .iter()
            .map(|row| row.get::<String, _>("Field"))
            .collect();
    let names = columns
        .iter()
        .map(|column| format!("`{column}`"))
        .collect::<Vec<_>>()
        .join(", ");
    let values = columns
        .iter()
        .map(|column| {
            replace.iter().find(|(name, _)| name == column).map_or_else(
                || format!("`{column}`"),
                |(_, expression)| expression.clone(),
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    let statement =
        format!("INSERT INTO {table} ({names}) SELECT {values} FROM {table} WHERE {filter}");
    sqlx::query(sqlx::AssertSqlSafe(statement.clone()))
        .execute(pool)
        .await
        .unwrap_or_else(|e| panic!("copying rows failed on:\n{statement}\n{e}"));
}

pub(super) async fn count_of(pool: &sqlx::MySqlPool, what: &str) -> i64 {
    sqlx::query_scalar::<_, i64>(sqlx::AssertSqlSafe(format!(
        "SELECT CAST({what} AS SIGNED)"
    )))
    .fetch_one(pool)
    .await
    .unwrap_or_else(|e| panic!("counting {what} failed: {e}"))
}

/// The baseline omits these families' old tables. A profiling fixture can hold
/// their recorded shape, but an absent table contributes no rows or bytes.
pub(super) async fn legacy_count_of(pool: &sqlx::MySqlPool, table: &str, what: &str) -> i64 {
    let held: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM information_schema.tables
         WHERE table_schema = DATABASE() AND table_name = ?",
    )
    .bind(table)
    .fetch_one(pool)
    .await
    .expect("the legacy table's presence reads");
    if held == 0 {
        0
    } else {
        count_of(pool, what).await
    }
}
