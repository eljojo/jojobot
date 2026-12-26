use super::*;

/// The recorder's seed is emitted by the real writer, with no legacy claim rows.
/// Scaling must retain that seed and grow the claims, revisions and key trails
/// that a later boot serves, rather than skip their empty tables.
#[tokio::test]
async fn scale_to_grows_the_retained_log_population() {
    use jojobot_domain::memory::{EntityId, FactPatch, NewEntity, NewFact};

    let scratch = Scratch::new("scale-retained-log");
    let mut store = scaling_store(&scratch).await;
    let pool = store.pool().clone();
    {
        let fixture = jojobot_adapters::testing::TestStore::open(&pool).await;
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
        fixture.writer().drain().await;
    }
    for table in ["fact", "fact_write", "field_write"] {
        assert_eq!(
            count_of(&pool, &format!("(SELECT COUNT(*) FROM {table})")).await,
            0,
            "the recorder keeps {table} in the log alone"
        );
    }
    let target = Scale {
        things: 1,
        messages: 0,
        claims: 4,
        fact_writes: 7,
        field_writes: 20,
        tool_calls: 0,
        run_calls: 0,
    };
    let prefix = {
        let log = DoltLog::open(pool.clone(), Writer::default())
            .await
            .expect("the seed log opens");
        log.read_from(Position(0), 100_000)
            .await
            .expect("the seed log reads")
    };
    let counts = scale_to(&pool, &target).await;
    let legacy_tables: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM information_schema.tables
         WHERE table_schema = DATABASE()
           AND table_name IN ('message', 'session', 'journal_entry', 'tool_call_count', 'run_call_count')",
    )
    .fetch_one(&pool)
    .await
    .expect("the profiling world's table names read");
    assert_eq!(legacy_tables, 0, "the log fixture keeps no legacy tables");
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
    store.stop().await;
}

/// The members of one claim batch at most: the size of the batches that hold
/// production's imported claims.
const CLAIM_BATCH_MEMBERS: usize = 128;

async fn append(log: &DoltLog, members: Vec<Vec<u8>>) {
    use jojobot_domain::log::Append;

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

/// Add one claim's events to the pending batch, and append the batch first when
/// they do not fit in it. The store's client refuses a statement above its
/// packet limit, and one batch is one row.
async fn push_claim(log: &DoltLog, pending: &mut Vec<Vec<u8>>, claim: Vec<Vec<u8>>) {
    if !pending.is_empty() && pending.len() + claim.len() > CLAIM_BATCH_MEMBERS {
        append(log, std::mem::take(pending)).await;
    }
    pending.extend(claim);
}

/// Retain the recorder's prefix and append copies through its log writer. The
/// SQL scaler cannot see claims that the deployed recorder keeps only here.
pub(super) async fn scale_log_to(pool: &sqlx::MySqlPool, target: &Scale) -> [i64; 4] {
    use jojobot_domain::log::claims::ClaimEvent;
    use jojobot_domain::log::{Event, ObjectId, RecordId};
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

    let log = DoltLog::open(pool.clone(), Writer::default())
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
    dimensions(&events(&log).await)
}
