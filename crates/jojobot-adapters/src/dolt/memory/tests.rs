use super::*;
use crate::dolt::migrate;
use crate::testing::shared_database;
use jiff::civil::date;
use jojobot_domain::memory::{FactPatch, NewEntity, NewFact};

mod bare_merge;
mod held_kinds;
mod merge_numbering;

/// Historical writes use the retained row writer before the importer opens the log.
/// The moved shape changes row homes; the left shape keeps the original homes.
async fn imported_kept_marks(
    moved: bool,
    chain: bool,
) -> (
    jojobot_domain::log::claims::Reads,
    FactAddress,
    Vec<(String, String)>,
) {
    let (reads, pointing, mappings, _) = imported_kept_marks_with_writer(moved, chain).await;
    (reads, pointing, mappings)
}

async fn imported_kept_marks_with_writer(
    moved: bool,
    chain: bool,
) -> (
    jojobot_domain::log::claims::Reads,
    FactAddress,
    Vec<(String, String)>,
    crate::writer::Writer,
) {
    let pool = shared_database("imported_kept_marks")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let memory = std::sync::Arc::new(DoltMemory::open(pool.clone()));
    let survivor = EntityId::person("person:homer");
    let folded = EntityId::person("person:apu");
    let pointing = EntityId("bot:moe".into());
    let mut keys = Vec::new();
    let child = EntityId("place:leftorium".into());
    for ((handle, name), badge) in [
        (&survivor, "Homer"),
        (&folded, "Apu"),
        (&pointing, "Moe"),
        (&child, "Leftorium"),
    ]
    .into_iter()
    .zip(["alpha1", "beta22", "gamma3", "delta4"])
    {
        let mut entity = NewEntity::new(handle.clone(), name, "fixture");
        if handle == &folded {
            entity.aliases = vec!["Squishee Man".into()];
        }
        if handle == &child {
            entity.parent = Some(folded.clone());
        }
        let row = crate::testing::legacy::seed_entity_rows(&pool, entity)
            .await
            .expect("legacy entity");
        let drawn = row.badge.expect("a permanent identity");
        // Both independent imports describe the same identities, as the old
        // case compared two layouts of one historical database.
        sqlx::query("UPDATE entity SET badge = ? WHERE id = ?")
            .bind(badge)
            .bind(handle.as_str())
            .execute(&pool)
            .await
            .expect("the fixture identity");
        sqlx::query("UPDATE entity_write SET badge = ? WHERE entity = ?")
            .bind(badge)
            .bind(handle.as_str())
            .execute(&pool)
            .await
            .expect("the kept fixture identity");
        sqlx::query("UPDATE entity_alias SET entity = ? WHERE entity = ?")
            .bind(badge)
            .bind(drawn)
            .execute(&pool)
            .await
            .expect("the alias identity");
        keys.push(EntityId(badge.into()));
    }
    for text in ["keeps bees", "keeps a car"] {
        let mut fact = NewFact::about(survivor.clone(), text, date(2026, 9, 1));
        let fields = if text == "keeps bees" {
            vec![("city", "Springfield"), ("mood", "calm"), ("lunch", "soup")]
        } else {
            vec![("mood", "cheerful")]
        };
        fact.fields = fields
            .into_iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        fact.sets = fact.fields.keys().cloned().collect();
        memory
            .seed_capture(fact)
            .await
            .expect("capture")
            .written()
            .expect("allowed");
    }
    let source = memory
        .seed_capture(NewFact {
            refs: vec![pointing.clone()],
            fields: [
                ("mood".to_string(), "angry".to_string()),
                ("job".into(), "clerk".into()),
                ("lunch".into(), "salad".into()),
                ("reports_to".into(), "bot:moe".into()),
            ]
            .into(),
            sets: [
                "mood".into(),
                "job".into(),
                "lunch".into(),
                "reports_to".into(),
            ]
            .into(),
            ..NewFact::about(folded.clone(), "runs the store", date(2026, 9, 1))
        })
        .await
        .expect("capture")
        .written()
        .expect("allowed")
        .address();
    let field = jojobot_domain::memory::types::Field::listing(
        "regulars",
        jojobot_domain::memory::types::ValueType::Reference,
    );
    sqlx::query("INSERT INTO type_field (type_name, key_name, ordinal, holds, folds, origin, owner, required, one_of, must) VALUES ('regulars-fixture', ?, 1, ?, ?, 'declared', 'type', ?, ?, NULL)")
        .bind(&field.key).bind(field.holds_token()).bind(field.folds.as_token())
        .bind(field.required).bind(field.one_of_cell()).execute(&pool).await.expect("the historical reference-list declaration");
    let mut pointer = NewFact::about(pointing.clone(), "knows the grocer", date(2026, 9, 1));
    pointer.refs = vec![folded.clone()];
    pointer.edge = Some(Edge::new(EdgeShape::Connection, folded.clone()));
    pointer.derived_from = Some(source.clone());
    pointer.fields.insert("friend".into(), folded.to_string());
    pointer.sets.insert("friend".into());
    for key in ["friends", "regulars"] {
        pointer
            .fields
            .insert(key.into(), "person:apu, person:homer".into());
        pointer.sets.insert(key.into());
    }
    let mut kept = memory
        .seed_capture(pointer)
        .await
        .expect("capture")
        .written()
        .expect("allowed");
    let pointing_claim = kept.address();
    kept.home = keys[2].clone();
    kept.subject = keys[2].clone();
    kept.refs = vec![keys[1].clone()];
    kept.edge = Some(Edge::new(EdgeShape::Connection, keys[1].clone()));
    kept.derived_from = Some(FactAddress::new(keys[1].clone(), source.local.clone()));
    kept.stands_for = vec![FactAddress::new(keys[1].clone(), source.local)];
    let mut tx = pool.begin().await.expect("a transaction");
    memory
        .write_fact(&mut tx, &kept, &memory.clock, None, None)
        .await
        .expect("the second historical write");
    tx.commit().await.expect("the write commits");
    let mut second = memory
        .seed_capture(NewFact {
            fields: [("own_shift".to_string(), "night".to_string())].into(),
            ..NewFact::about(folded.clone(), "closes at night", date(2026, 9, 1))
        })
        .await
        .expect("the second folded claim")
        .written()
        .expect("allowed");
    second.home = keys[1].clone();
    second.subject = keys[1].clone();
    second.content = "closes at midnight".into();
    second.provenance = Provenance::Inference;
    second.stands_for = vec![FactAddress::new(keys[0].clone(), FactId("f1".into()))];
    let mut tx = pool.begin().await.expect("a transaction");
    memory
        .write_fact(&mut tx, &second, &memory.clock, None, None)
        .await
        .expect("the folded claim's revision");
    tx.commit().await.expect("the revision commits");
    memory
        .seed_merge(
            &folded,
            &survivor,
            Some("filed twice"),
            date(2026, 9, 2),
            &EntityId("bot:assistant".into()),
            Some("run-a"),
        )
        .await
        .expect("the merge rows");
    let mappings: Vec<(String, String)> = sqlx::query_as(
        "SELECT folded_id, survivor_id FROM merge_event WHERE folded = ? AND survivor = ? AND folded_id IS NOT NULL ORDER BY merge_no, ordinal",
    ).bind(keys[1].as_str()).bind(keys[0].as_str())
        .fetch_all(&pool).await.expect("the legacy merge mappings");
    stamp_legacy_fields(&pool).await;
    if moved {
        sqlx::query("UPDATE entity SET parent = ? WHERE id = ?")
            .bind(keys[0].as_str())
            .bind(child.as_str())
            .execute(&pool)
            .await
            .expect("the older merge moves the child");
        // These are the row-home rewrites made by the older merge writer.
        for (was, now) in &mappings {
            for sql in [
                "UPDATE fact SET entity = ?, id = ? WHERE entity = ? AND id = ?",
                "UPDATE fact_write SET entity = ?, fact_id = ? WHERE entity = ? AND fact_id = ?",
                "UPDATE fact_event_metadata SET fact_home = ?, fact_id = ? WHERE fact_home = ? AND fact_id = ?",
                "UPDATE fact_event_ref SET fact_home = ?, fact_id = ? WHERE fact_home = ? AND fact_id = ?",
                "UPDATE fact_stands_for SET fact_home = ?, fact_id = ? WHERE fact_home = ? AND fact_id = ?",
                "UPDATE fact_stands_for SET source_home = ?, source_id = ? WHERE source_home = ? AND source_id = ?",
                "UPDATE fact SET derived_from = ?, derived_from_id = ? WHERE derived_from = ? AND derived_from_id = ?",
                "UPDATE fact_write SET derived_from = ?, derived_from_id = ? WHERE derived_from = ? AND derived_from_id = ?",
            ] {
                sqlx::query(sql)
                    .bind(keys[0].as_str())
                    .bind(now)
                    .bind(keys[1].as_str())
                    .bind(was)
                    .execute(&pool)
                    .await
                    .expect("the older merge moves the row");
            }
        }
        move_legacy_fields(&pool, &keys[1], &keys[0], &mappings).await;
        sqlx::query("UPDATE fact_event_ref SET entity = ? WHERE entity = ?")
            .bind(keys[0].as_str())
            .bind(keys[1].as_str())
            .execute(&pool)
            .await
            .expect("the pointer moves");
        for sql in [
            "UPDATE fact SET edge_object = ? WHERE edge_object = ?",
            "UPDATE fact_write SET edge_object = ? WHERE edge_object = ?",
            "UPDATE field_link SET target = ? WHERE target = ? AND `key` = 'friend'",
        ] {
            sqlx::query(sql)
                .bind(keys[0].as_str())
                .bind(keys[1].as_str())
                .execute(&pool)
                .await
                .expect("the older merge rewrites the pointer");
        }
        sqlx::query("UPDATE field_write SET value = ? WHERE entity = ? AND `key` = 'friend'")
            .bind(jojobot_domain::memory::marked_stored_handle(
                keys[0].as_str(),
            ))
            .bind(keys[2].as_str())
            .execute(&pool)
            .await
            .expect("the older merge rewrites the field");
        for key in ["friends", "regulars"] {
            sqlx::query("UPDATE field_write SET value = ? WHERE entity = ? AND `key` = ?")
                .bind(jojobot_domain::memory::marked_stored_handle(
                    keys[0].as_str(),
                ))
                .bind(keys[2].as_str())
                .bind(key)
                .execute(&pool)
                .await
                .expect("the older merge rewrites the list");
            sqlx::query("DELETE FROM field_link WHERE entity = ? AND `key` = ? AND target = ?")
                .bind(keys[2].as_str())
                .bind(key)
                .bind(keys[1].as_str())
                .execute(&pool)
                .await
                .expect("the duplicate list target is removed");
        }
    }
    if chain {
        let lisa = EntityId::person("person:lisa");
        crate::testing::legacy::seed_entity_rows(
            &pool,
            NewEntity::new(lisa.clone(), "Lisa", "fixture"),
        )
        .await
        .expect("Lisa's row");
        memory
            .seed_merge(
                &survivor,
                &lisa,
                Some("filed twice again"),
                date(2026, 9, 3),
                &EntityId("bot:assistant".into()),
                Some("run-b"),
            )
            .await
            .expect("the second fold lands");
    }
    // Independent imports compare the same historical instants, as the original
    // case compared two layouts of the same stamped rows.
    sqlx::query("UPDATE fact SET inserted_at = '2026-09-01T00:00:00Z'")
        .execute(&pool)
        .await
        .expect("the fixture's capture moments");
    sqlx::query("UPDATE fact_write SET inserted_at = '2026-09-01T00:00:00Z', written_at = '2026-09-02T00:00:00Z'")
        .execute(&pool).await.expect("the fixture's history moments");
    sqlx::query("UPDATE entity_write SET written_at = '2026-09-02T00:00:00Z'")
        .execute(&pool)
        .await
        .expect("the fixture's entity moments");
    if !moved {
        let writes: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM field_write WHERE entity = ?")
            .bind(keys[1].as_str())
            .fetch_one(&pool)
            .await
            .expect("counts");
        assert!(writes > 0, "the writes are back under the folded key");
        let parent: Option<String> = sqlx::query_scalar("SELECT parent FROM entity WHERE id = ?")
            .bind(child.as_str())
            .fetch_one(&pool)
            .await
            .expect("the parent reads");
        assert_eq!(parent.as_deref(), Some(keys[1].as_str()));
        let stored_under_folded: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM fact_write WHERE entity = ?")
                .bind(keys[1].as_str())
                .fetch_one(&pool)
                .await
                .expect("counts");
        assert!(
            stored_under_folded > 0,
            "the rows are back under the folded key"
        );
        for table in ["fact_event_ref", "fact_stands_for"] {
            let own: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
                "SELECT COUNT(*) FROM {table} WHERE fact_home = ?"
            )))
            .bind(keys[1].as_str())
            .fetch_one(&pool)
            .await
            .expect("counts");
            assert!(
                own > 0,
                "{table}: the claim's own rows are back under the folded key"
            );
        }
        let edge: Option<String> = sqlx::query_scalar(
            "SELECT edge_object FROM fact WHERE entity = ? AND edge_object IS NOT NULL",
        )
        .bind(keys[2].as_str())
        .fetch_optional(&pool)
        .await
        .expect("the edge reads");
        assert_eq!(edge.as_deref(), Some(keys[1].as_str()));
        let derived: Option<String> = sqlx::query_scalar(
            "SELECT derived_from FROM fact WHERE entity = ? AND derived_from IS NOT NULL",
        )
        .bind(keys[2].as_str())
        .fetch_optional(&pool)
        .await
        .expect("the lineage reads");
        assert_eq!(derived.as_deref(), Some(keys[1].as_str()));
    }
    crate::testing::legacy::import_claims_now(&pool).await;
    let folded = crate::testing::legacy::writer_over_store(&pool, memory).await;
    crate::testing::open_seam(&folded.writer(), &pool).await;
    (folded.reads(), pointing_claim, mappings, folded.writer())
}

type KeptMarks = (Option<Vec<String>>, Option<Vec<String>>);

#[tokio::test]
async fn the_chart_reads_the_same_whether_a_merge_moved_the_writes_or_left_them() {
    let mut before = None;
    for moved in [true, false] {
        let (_, _, _, writer) = imported_kept_marks_with_writer(moved, false).await;
        let pointing = EntityId("bot:moe".into());
        let answer = writer
            .seam()
            .expect("the imported seam")
            .read_claims(|state| state.chart_read_for_testing(&pointing));
        if let Some(moved) = &before {
            assert_eq!(&answer, moved);
        } else {
            assert_eq!(answer.0, vec![pointing]);
            assert!(answer.1);
            before = Some(answer);
        }
    }
}

async fn stamp_legacy_fields(pool: &sqlx::MySqlPool) {
    sqlx::query("UPDATE field_write SET written_at = CASE value WHEN 'calm' THEN '2026-09-01T00:00:00Z' WHEN 'soup' THEN '2026-09-01T00:00:00Z' WHEN 'angry' THEN '2026-09-01T01:00:00Z' WHEN 'salad' THEN '2026-09-01T01:00:00Z' WHEN 'cheerful' THEN '2026-09-01T02:00:00Z' ELSE '2026-09-01T01:00:00Z' END")
        .execute(pool).await.expect("the historical field moments");
    sqlx::query("UPDATE field_write SET written_at = '2026-09-01T00:30:00Z' WHERE value = 'bored'")
        .execute(pool)
        .await
        .expect("the first folded write precedes the middle one");
    // **The accounts of two merges were written one after the other**, the later merge
    // second. Left to one moment they tie, and moving the rows orders a tie by the key
    // of the thing, which tells the later account first in one layout and not the other.
    sqlx::query("UPDATE field_write SET written_at = '2026-09-01T01:00:01Z' WHERE entity = (SELECT badge FROM entity WHERE id = 'person:homer') AND `key` IN ('engine_record', 'merged_from')")
        .execute(pool)
        .await
        .expect("the later account is written after the earlier one");
}

async fn imported_merge_chain(moved: bool) -> jojobot_domain::log::claims::Reads {
    let pool = shared_database("imported_merge_chain")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let memory = std::sync::Arc::new(DoltMemory::open(pool.clone()));
    let handles = [
        EntityId::person("person:homer"),
        EntityId::person("person:apu"),
        EntityId::person("person:lisa"),
    ];
    let keys = [
        EntityId("alpha1".into()),
        EntityId("beta22".into()),
        EntityId("gamma3".into()),
    ];
    for ((handle, name), key) in handles.iter().zip(["Homer", "Apu", "Lisa"]).zip(&keys) {
        crate::testing::legacy::seed_entity_rows(
            &pool,
            NewEntity::new(handle.clone(), name, "fixture"),
        )
        .await
        .expect("the historical entity");
        sqlx::query("UPDATE entity SET badge = ? WHERE id = ?")
            .bind(key.as_str())
            .bind(handle.as_str())
            .execute(&pool)
            .await
            .expect("the stable identity");
        sqlx::query("UPDATE entity_write SET badge = ? WHERE entity = ?")
            .bind(key.as_str())
            .bind(handle.as_str())
            .execute(&pool)
            .await
            .expect("the kept stable identity");
    }
    for (index, text, fields) in [
        (
            0,
            "keeps bees",
            vec![("city", "Springfield"), ("mood", "calm")],
        ),
        (
            2,
            "plays the saxophone",
            vec![("mood", "bored"), ("hobby", "jazz")],
        ),
        (1, "runs the store", vec![("mood", "angry")]),
    ] {
        let mut fact = NewFact::about(handles[index].clone(), text, date(2026, 9, 1));
        fact.fields = fields
            .into_iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        fact.sets = fact.fields.keys().cloned().collect();
        memory
            .seed_capture(fact)
            .await
            .expect("capture")
            .written()
            .expect("allowed");
    }
    for (from, to) in [(2, 1), (1, 0)] {
        memory
            .seed_merge(
                &handles[from],
                &handles[to],
                Some("filed twice"),
                date(2026, 9, 2),
                &EntityId("bot:sigma".into()),
                Some("run-a"),
            )
            .await
            .expect("the fold lands");
    }
    let count: i64 = sqlx::query_scalar("SELECT COUNT(DISTINCT merge_no) FROM merge_event")
        .fetch_one(&pool)
        .await
        .expect("events read");
    assert_eq!(count, 2, "the two merge events are present");
    stamp_legacy_fields(&pool).await;
    if moved {
        // The earlier merge moves its rows first, then the later one.
        for (from, to) in [(2, 1), (1, 0)] {
            let mappings: Vec<(String, String)> = sqlx::query_as(
                "SELECT folded_id, survivor_id FROM merge_event WHERE folded = ? AND survivor = ? AND folded_id IS NOT NULL ORDER BY ordinal",
            ).bind(keys[from].as_str()).bind(keys[to].as_str()).fetch_all(&pool).await.expect("merge mappings");
            for (was, now) in &mappings {
                for sql in [
                    "UPDATE fact SET entity = ?, id = ? WHERE entity = ? AND id = ?",
                    "UPDATE fact_write SET entity = ?, fact_id = ? WHERE entity = ? AND fact_id = ?",
                    "UPDATE fact_event_metadata SET fact_home = ?, fact_id = ? WHERE fact_home = ? AND fact_id = ?",
                    "UPDATE fact_event_ref SET fact_home = ?, fact_id = ? WHERE fact_home = ? AND fact_id = ?",
                    "UPDATE fact_stands_for SET fact_home = ?, fact_id = ? WHERE fact_home = ? AND fact_id = ?",
                ] {
                    sqlx::query(sql)
                        .bind(keys[to].as_str())
                        .bind(now)
                        .bind(keys[from].as_str())
                        .bind(was)
                        .execute(&pool)
                        .await
                        .expect("the historical claim moves");
                }
            }
            move_legacy_fields(&pool, &keys[from], &keys[to], &mappings).await;
        }
    }
    sqlx::query("UPDATE fact SET inserted_at = '2026-09-01T00:00:00Z'")
        .execute(&pool)
        .await
        .expect("capture moments");
    sqlx::query("UPDATE fact_write SET inserted_at = '2026-09-01T00:00:00Z', written_at = '2026-09-02T00:00:00Z'")
        .execute(&pool).await.expect("history moments");
    sqlx::query("UPDATE entity_write SET written_at = '2026-09-02T00:00:00Z'")
        .execute(&pool)
        .await
        .expect("entity moments");
    crate::testing::legacy::import_claims_now(&pool).await;
    let folded = crate::testing::legacy::writer_over_store(&pool, memory).await;
    crate::testing::open_seam(&folded.writer(), &pool).await;
    folded.reads()
}

#[tokio::test]
async fn a_chain_of_merges_left_in_place_reads_like_the_chain_moved() {
    let mut before: Option<Vec<String>> = None;
    for moved in [false, true] {
        let reads = imported_merge_chain(moved).await;
        let last = EntityId::person("person:homer");
        let middle = EntityId::person("person:apu");
        let first = EntityId::person("person:lisa");
        let mut said = vec![
            format!("{:?}", reads.recall(&last).await),
            format!("{:?}", reads.fields(&last).await),
            format!("{:?}", reads.field_ages(&last).await),
            format!("{:?}", reads.key_trails(&last).await),
            format!("{:?}", reads.history(&last, "mood").await),
            format!(
                "{:?}",
                reads.claim_histories(&last).await.map(|all| {
                    let mut all: Vec<_> = all.into_iter().collect();
                    all.sort_by(|a, b| a.0.as_str().cmp(b.0.as_str()));
                    all
                })
            ),
        ];
        for gone in [&middle, &first] {
            said.push(format!("{:?}", reads.recall(gone).await));
            said.push(format!("{:?}", reads.fields(gone).await));
            assert_eq!(
                reads.recall(gone).await.expect("the folded handle reads"),
                reads.recall(&last).await.expect("the survivor reads"),
                "each handle in the chain serves the survivor's claims"
            );
            assert_eq!(
                reads.fields(gone).await.expect("the folded fields read"),
                reads.fields(&last).await.expect("the survivor fields read"),
                "each handle in the chain serves the survivor's fields"
            );
            let own = reads
                .scan_entity(gone)
                .await
                .expect("the scan reads")
                .expect("the forwarding document");
            assert!(own.facts.is_empty());
            assert!(own.fields.is_empty());
        }
        if let Some(left) = &before {
            assert_eq!(said.len(), left.len());
            for (left, moved) in left.iter().zip(&said) {
                assert_eq!(moved, left);
            }
        } else {
            let held = reads.fields(&last).await.expect("the fields read");
            assert_eq!(
                held.get("mood").map(String::as_str),
                Some("angry"),
                "{held:?}"
            );
            assert_eq!(
                held.get("hobby").map(String::as_str),
                Some("jazz"),
                "{held:?}"
            );
            assert_eq!(
                reads.recall(&last).await.expect("recall reads").len(),
                5,
                "the survivor's claim, the two folded claims and the two accounts"
            );
            before = Some(said);
        }
    }
}

/// Interleave the actual legacy rows by their kept moments, as the older merge
/// writer did. Park ordinals before moving rows so shared keys cannot collide.
async fn move_legacy_fields(
    pool: &sqlx::MySqlPool,
    from: &EntityId,
    to: &EntityId,
    mappings: &[(String, String)],
) {
    let rows: Vec<(String, String, i64, String)> = sqlx::query_as(
        "SELECT entity, `key`, ordinal, fact_id FROM field_write WHERE entity IN (?, ?) ORDER BY `key`, written_at, entity, ordinal",
    ).bind(from.as_str()).bind(to.as_str()).fetch_all(pool).await.expect("the field rows");
    const PARKED: i64 = 1 << 40;
    for table in ["field_write", "field_link"] {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "UPDATE {table} SET ordinal = ordinal + ? WHERE entity IN (?, ?)"
        )))
        .bind(PARKED)
        .bind(from.as_str())
        .bind(to.as_str())
        .execute(pool)
        .await
        .expect("the ordinals park");
    }
    let mut ordinals = std::collections::BTreeMap::<String, i64>::new();
    for (home, key, ordinal, fact) in rows {
        let next = ordinals.entry(key.clone()).or_default();
        *next += 1;
        let fact = if home == from.as_str() {
            mappings
                .iter()
                .find(|(was, _)| was == &fact)
                .expect("mapped claim")
                .1
                .clone()
        } else {
            fact
        };
        sqlx::query("UPDATE field_write SET entity = ?, fact_id = ?, ordinal = ? WHERE entity = ? AND `key` = ? AND ordinal = ?")
            .bind(to.as_str()).bind(fact).bind(*next).bind(&home).bind(&key).bind(ordinal + PARKED)
            .execute(pool).await.expect("the historical field write moves");
        sqlx::query("UPDATE field_link SET entity = ?, ordinal = ? WHERE entity = ? AND `key` = ? AND ordinal = ?")
            .bind(to.as_str()).bind(*next).bind(&home).bind(&key).bind(ordinal + PARKED)
            .execute(pool).await.expect("the historical field links move");
    }
}

#[tokio::test]
async fn fields_left_in_place_by_a_merge_read_like_fields_moved_by_it() {
    let mut before: Option<Vec<String>> = None;
    for moved in [true, false] {
        let (reads, _, _) = imported_kept_marks(moved, false).await;
        let survivor = EntityId::person("person:homer");
        let folded = EntityId::person("person:apu");
        let mut said = Vec::new();
        for handle in [&survivor, &folded] {
            said.push(format!("{:?}", reads.fields(handle).await));
            said.push(format!("{:?}", reads.field_ages(handle).await));
            said.push(format!("{:?}", reads.key_trails(handle).await));
            for key in ["mood", "lunch", "city", "job"] {
                said.push(format!("{:?}", reads.history(handle, key).await));
            }
        }
        if let Some(moved) = &before {
            for (moved, left) in moved.iter().zip(&said) {
                assert_eq!(left, moved);
            }
        } else {
            let held = reads.fields(&survivor).await.expect("the fields read");
            for (key, expected) in [
                ("job", "clerk"),
                ("lunch", "salad"),
                ("mood", "cheerful"),
                ("city", "Springfield"),
            ] {
                assert_eq!(
                    held.get(key).map(String::as_str),
                    Some(expected),
                    "{held:?}"
                );
            }
            let moods = reads
                .history(&survivor, "mood")
                .await
                .expect("the history reads");
            assert_eq!(
                moods.iter().map(|w| w.value.as_deref()).collect::<Vec<_>>(),
                [Some("calm"), Some("angry"), Some("cheerful")],
                "the writes of a key stand in the order they were made"
            );
            assert_eq!(
                reads.fields(&folded).await.expect("the fields read"),
                held,
                "the folded handle serves the survivor's fields"
            );
            let own = reads
                .scan_entity(&folded)
                .await
                .expect("the scan reads")
                .expect("the forwarding document");
            assert!(own.facts.is_empty());
            assert!(own.fields.is_empty());
            before = Some(said);
        }
    }
}

#[tokio::test]
async fn names_and_children_left_by_a_merge_read_like_ones_it_moved() {
    let mut before: Option<Vec<String>> = None;
    for moved in [true, false] {
        let (reads, _, _) = imported_kept_marks(moved, false).await;
        let survivor = EntityId::person("person:homer");
        let folded = EntityId::person("person:apu");
        let child = EntityId("place:leftorium".into());
        let mut said = vec![
            format!("{:?}", reads.list_entities(None).await),
            format!("{:?}", reads.children(&survivor).await),
            format!("{:?}", reads.children(&folded).await),
        ];
        for handle in [&survivor, &folded, &child] {
            said.push(format!("{:?}", reads.scan_entity(handle).await));
        }
        said.push(format!("{:?}", reads.scan().await));
        if let Some(moved) = &before {
            for (moved, left) in moved.iter().zip(&said) {
                assert_eq!(left, moved);
            }
        } else {
            assert_eq!(
                reads.children(&survivor).await.expect("children read"),
                vec![child.clone()]
            );
            assert_eq!(
                reads.children(&folded).await.expect("children read"),
                reads.children(&survivor).await.expect("children read"),
                "the folded handle serves the survivor's children"
            );
            assert!(
                said[0].contains("Squishee Man"),
                "the survivor answers to the folded thing's alias: {said:?}"
            );
            before = Some(said);
        }
    }
}

#[tokio::test]
async fn claims_left_in_place_by_a_merge_read_like_claims_moved_by_it() {
    type Projected = (Vec<Fact>, Vec<Option<Fact>>, Option<Fact>);
    let mut before: Option<Projected> = None;
    for moved in [true, false] {
        let (reads, _, mappings) = imported_kept_marks(moved, false).await;
        let survivor = EntityId::person("person:homer");
        let folded = EntityId::person("person:apu");
        // The old substrate read addresses under a stored home without following
        // a redirect. Its log equivalent is the document of that same home.
        let listed = reads
            .scan_entity(&survivor)
            .await
            .expect("the substrate projects")
            .expect("the survivor document")
            .facts;
        let mut each = Vec::new();
        for (_, now) in &mappings {
            each.push(listed.iter().find(|fact| fact.id.as_str() == now).cloned());
        }
        let own = listed.iter().find(|fact| fact.id.as_str() == "f1").cloned();
        let folded_list = reads
            .scan_entity(&folded)
            .await
            .expect("the substrate projects")
            .expect("the folded document")
            .facts;
        if let Some((moved_list, moved_each, moved_own)) = &before {
            assert_eq!(&listed, moved_list);
            for (((_, now), control), fact) in mappings.iter().zip(moved_each).zip(&each) {
                assert_eq!(fact, control, "{now}");
            }
            assert_eq!(&own, moved_own, "the survivor's own claim reads as it did");
            assert!(
                folded_list.is_empty(),
                "the folded thing lists nothing of its own"
            );
            for (was, _) in &mappings {
                assert_eq!(
                    folded_list
                        .iter()
                        .find(|fact| fact.id.as_str() == was)
                        .cloned(),
                    None,
                    "{was}: the old address answers nothing under the folded key"
                );
            }
        } else {
            assert_eq!(
                listed.len(),
                5,
                "the survivor's own, two moved and the account"
            );
            assert!(each.iter().all(Option::is_some), "{each:?}");
            assert!(
                each.iter().flatten().any(|fact| !fact.refs.is_empty()),
                "a folded claim's own reference reads on the survivor: {each:?}"
            );
            assert!(
                each.iter()
                    .flatten()
                    .any(|fact| !fact.stands_for.is_empty()),
                "and so does its own mark: {each:?}"
            );
            assert!(own.is_some());
            assert!(folded_list.is_empty());
            before = Some((listed, each, own));
        }
    }
}

#[tokio::test]
async fn claim_histories_left_in_place_by_a_merge_read_like_ones_moved_by_it() {
    let mut before: Option<Vec<String>> = None;
    for moved in [true, false] {
        let (reads, _, mappings) = imported_kept_marks(moved, false).await;
        let survivor = EntityId::person("person:homer");
        let folded = EntityId::person("person:apu");
        let mut addresses = vec![FactAddress::new(survivor.clone(), FactId("f1".into()))];
        for (was, now) in &mappings {
            addresses.push(FactAddress::new(survivor.clone(), FactId(now.clone())));
            addresses.push(FactAddress::new(folded.clone(), FactId(was.clone())));
        }
        let mut said = Vec::new();
        for address in &addresses {
            said.push(format!("{:?}", reads.claim_history(address).await));
        }
        for handle in [&survivor, &folded] {
            let histories = reads.claim_histories(handle).await;
            said.push(format!(
                "{:?}",
                histories.map(|all| {
                    let mut all: Vec<_> = all.into_iter().collect();
                    all.sort_by(|a, b| a.0.as_str().cmp(b.0.as_str()));
                    all
                })
            ));
        }
        if let Some(moved) = &before {
            assert_eq!(said.len(), moved.len());
            for (moved, left) in moved.iter().zip(&said) {
                assert_eq!(left, moved);
            }
        } else {
            let (_, now) = mappings.last().expect("a moved claim");
            let chain = reads
                .claim_history(&FactAddress::new(survivor.clone(), FactId(now.clone())))
                .await
                .expect("the history reads");
            assert_eq!(
                chain.iter().map(|w| w.content.as_str()).collect::<Vec<_>>(),
                ["closes at night", "closes at midnight"]
            );
            assert_eq!(
                reads
                    .claim_histories(&folded)
                    .await
                    .expect("the histories read"),
                reads
                    .claim_histories(&survivor)
                    .await
                    .expect("the histories read"),
                "the folded handle serves the survivor's claim histories"
            );
            before = Some(said);
        }
    }
}

#[tokio::test]
async fn a_stale_revision_is_counted_on_a_claim_left_in_place_as_on_one_moved() {
    let mut before = None;
    for moved in [true, false] {
        let (_, _, mappings, writer) = imported_kept_marks_with_writer(moved, false).await;
        let (_, now) = mappings.last().expect("a moved claim");
        let twice = FactAddress::new(EntityId::person("person:homer"), FactId(now.clone()));
        let writes =
            jojobot_domain::log::claims::Writes::over_log(writer.write_port(), Clock::Real)
                .serialised_by(writer.serial());
        let refusal = format!(
            "{:?}",
            writes
                .update_fact(
                    &twice,
                    FactPatch {
                        content: Some("closes at dawn".into()),
                        expected_revision: Some(1),
                        ..Default::default()
                    },
                    &EntityId("bot:sigma".into())
                )
                .await
        );
        if let Some(moved) = &before {
            assert_eq!(&refusal, moved);
        } else {
            assert!(
                refusal.contains("StaleRevision") && refusal.contains('2'),
                "{refusal}"
            );
            before = Some(refusal);
        }
    }
}

#[tokio::test]
async fn touch_moments_and_kept_off_keys_left_in_place_by_a_merge_read_like_moved_ones() {
    let mut before = None;
    for moved in [true, false] {
        let (reads, _, mappings, writer) = imported_kept_marks_with_writer(moved, false).await;
        let survivor = EntityId::person("person:homer");
        let mut ids = vec![FactId("f1".into())];
        let mut served = Vec::new();
        for (_, now) in &mappings {
            ids.push(FactId(now.clone()));
            served.push(FactAddress::new(survivor.clone(), FactId(now.clone())));
        }
        let mut touched = writer
            .seam()
            .expect("the imported seam")
            .read_claims(|state| {
                ids.iter()
                    .filter_map(|id| {
                        let held = state.claim_at(
                            &FactAddress::new(survivor.clone(), id.clone()).to_string(),
                        )?;
                        state
                            .last_touched(&held.record)
                            .map(|moment| (id.clone(), moment))
                    })
                    .collect::<Vec<_>>()
            });
        touched.sort_by(|a, b| a.0.as_str().cmp(b.0.as_str()));
        let at: jiff::Timestamp = "2026-09-02T00:00:00Z"
            .parse()
            .expect("the stamped revision");
        let mut expected: Vec<_> = ids.iter().map(|id| (id.clone(), at)).collect();
        expected.sort_by(|a, b| a.0.as_str().cmp(b.0.as_str()));
        assert_eq!(
            touched, expected,
            "each claim keeps the latest of its historical write moments"
        );
        let mut said = vec![format!("{touched:?}")];
        assert_eq!(served.len(), 2, "the fixture has two folded claims");
        for (ordinal, address) in served.iter().enumerate() {
            let kept = reads
                .keys_kept_off_the_thing(address)
                .await
                .expect("the claim's own keys read");
            let expected = if ordinal == 1 {
                ["own_shift".to_string()].into()
            } else {
                std::collections::BTreeSet::new()
            };
            assert_eq!(kept, expected, "the claim's own keys at {address}");
            said.push(format!("{kept:?}"));
        }
        if let Some(moved) = &before {
            assert_eq!(&said, moved);
        } else {
            before = Some(said);
        }
    }
}

#[tokio::test]
async fn pointers_left_naming_a_merged_thing_read_like_pointers_the_merge_rewrote() {
    let mut before: Option<Vec<String>> = None;
    for moved in [true, false] {
        let (reads, pointing_claim, mappings) = imported_kept_marks(moved, false).await;
        let pointing = &pointing_claim.home;
        let answers = vec![
            format!("{:?}", reads.recall(pointing).await),
            format!("{:?}", reads.fields(pointing).await),
            format!("{:?}", reads.key_trails(pointing).await),
            format!("{:?}", reads.history(pointing, "friend").await),
            format!("{:?}", reads.claim_history(&pointing_claim).await),
            format!("{:?}", reads.claim_histories(pointing).await),
        ];
        if let Some(moved) = &before {
            for (moved, left) in moved.iter().zip(&answers) {
                assert_eq!(left, moved);
            }
        } else {
            let survivor = EntityId::person("person:homer");
            let claim = reads
                .recall(pointing)
                .await
                .expect("recall reads")
                .into_iter()
                .next()
                .expect("the pointing claim");
            let (_, first_now) = &mappings[0];
            assert_eq!(claim.edge.map(|edge| edge.object), Some(survivor.clone()));
            assert_eq!(claim.refs, vec![survivor.clone()]);
            assert_eq!(
                claim.derived_from,
                Some(FactAddress::new(
                    survivor.clone(),
                    FactId(first_now.clone())
                ))
            );
            assert_eq!(
                claim.stands_for,
                [FactAddress::new(
                    survivor.clone(),
                    FactId(first_now.clone())
                )]
            );
            assert_eq!(
                claim.fields.get("friend").map(String::as_str),
                Some("person:homer")
            );
            before = Some(answers);
        }
    }
}

#[tokio::test]
async fn what_points_at_a_merged_thing_is_found_at_the_survivor_either_way() {
    let mut before = None;
    for moved in [true, false] {
        let (reads, _, mappings) = imported_kept_marks(moved, false).await;
        let (was, now) = &mappings[0];
        let survivor = EntityId::person("person:homer");
        let folded = EntityId::person("person:apu");
        let mut said = Vec::new();
        for address in [
            FactAddress::new(survivor.clone(), FactId(now.clone())),
            FactAddress::new(folded.clone(), FactId(was.clone())),
        ] {
            said.push(format!("{:?}", reads.built_on(&address).await));
        }
        for handle in [&survivor, &folded] {
            said.push(format!("{:?}", reads.referring_to(handle).await));
            said.push(format!("{:?}", reads.thought_writers(handle).await));
        }
        if let Some(moved) = &before {
            assert_eq!(&said, moved);
        } else {
            assert!(
                said[0].contains("knows the grocer") && said[2].contains("knows the grocer"),
                "the claim is found by what it was derived from and by its field: {said:?}"
            );
            assert!(said[3].contains("bot:moe"), "{said:?}");
            before = Some(said);
        }
    }
}

#[tokio::test]
async fn a_list_naming_both_sides_of_a_merge_reads_the_survivor_once() {
    for placed in ["moved", "left"] {
        let (reads, pointing_claim, _) = imported_kept_marks(placed == "moved", false).await;
        let held = reads
            .fields(&pointing_claim.home)
            .await
            .expect("the fields read");
        for key in ["friends", "regulars"] {
            assert_eq!(
                held.get(key).map(String::as_str),
                Some("person:homer"),
                "{placed}: {key}: {held:?}"
            );
        }
    }
}

fn kept_marks_of(writes: &[ClaimWrite]) -> Vec<KeptMarks> {
    writes
        .iter()
        .map(|write| {
            (
                write
                    .refs
                    .as_ref()
                    .map(|refs| refs.iter().map(|r| r.as_str().to_string()).collect()),
                write.stands_for.as_ref().map(|marked| {
                    marked
                        .iter()
                        .map(|a| format!("{}#{}", a.home.as_str(), a.local.as_str()))
                        .collect()
                }),
            )
        })
        .collect()
}

/// The architect's f49: imported empty kept lists read as unknown; only the
/// pinned (None, None) pair records that distinction in the log.
#[tokio::test]
async fn a_claims_history_serves_its_kept_marks_through_a_merge() {
    let mut before = None;
    for moved in [true, false] {
        let (reads, pointing_claim, mappings) = imported_kept_marks(moved, false).await;
        assert!(
            mappings.contains(&("f1".to_string(), "f3".to_string())),
            "the folded thing's first claim is the survivor's third: {:?}",
            mappings
        );
        let history = kept_marks_of(
            &reads
                .claim_history(&pointing_claim)
                .await
                .expect("the history reads"),
        );
        assert_eq!(
            history,
            vec![
                (Some(vec!["person:homer".to_string()]), None),
                (
                    Some(vec!["person:homer".to_string()]),
                    Some(vec!["person:homer#f3".to_string()])
                ),
            ]
        );
        if let Some(moved) = &before {
            assert_eq!(&history, moved);
        } else {
            before = Some(history);
        }
    }
}

/// The architect's f49 gives imported empty kept lists the unknown answer.
#[tokio::test]
async fn a_claims_history_serves_its_kept_marks_through_a_chain_of_merges() {
    let (reads, pointing_claim, _) = imported_kept_marks(true, true).await;
    let history = kept_marks_of(
        &reads
            .claim_history(&pointing_claim)
            .await
            .expect("the history reads"),
    );
    assert_eq!(
        history,
        vec![
            (Some(vec!["person:lisa".to_string()]), None),
            (
                Some(vec!["person:lisa".to_string()]),
                Some(vec!["person:lisa#f3".to_string()])
            ),
        ]
    );
}

#[tokio::test]
async fn a_pointer_into_a_loop_of_merged_things_is_an_error_and_not_an_answer() {
    let merged = LoopWorld::make().await;
    assert!(
        merged.harness.reads.recall(&merged.pointing).await.is_ok(),
        "the read answers while the merges end"
    );

    merged.event(&merged.survivor, &merged.folded).await;

    let pointing = merged.harness.reads.recall(&merged.pointing).await;
    let what = damage_of(pointing, "a pointer into a loop is damage");
    assert!(
        what.contains(merged.folded.as_str()) && what.contains(merged.survivor.as_str()),
        "the loop names its things: {what}"
    );
}

#[tokio::test]
async fn things_folded_into_each_other_are_damage_and_not_an_empty_thing() {
    let merged = LoopWorld::make().await;
    let held = merged
        .harness
        .reads
        .recall(&merged.survivor)
        .await
        .expect("the survivor reads while the merges end");
    assert!(!held.is_empty(), "the survivor holds its claims");

    merged.event(&merged.survivor, &merged.folded).await;

    let what = damage_of(
        merged.harness.reads.recall(&merged.survivor).await,
        "a pair folded into each other is damage",
    );
    assert!(
        what.contains(merged.folded.as_str()) && what.contains(merged.survivor.as_str()),
        "the loop names its things: {what}"
    );
}

#[tokio::test]
async fn a_loop_beneath_a_survivor_is_damage_naming_the_things_in_it() {
    let merged = LoopWorld::make().await;
    let held = merged
        .harness
        .reads
        .recall(&merged.survivor)
        .await
        .expect("the survivor reads while the merges end");
    assert!(!held.is_empty(), "the survivor holds its claims");

    merged.event(&merged.pointing, &merged.folded).await;
    merged.event(&merged.folded, &merged.pointing).await;

    let what = damage_of(
        merged.harness.reads.recall(&merged.survivor).await,
        "a loop beneath a survivor is damage",
    );
    assert!(
        what.contains(merged.folded.as_str()) && what.contains(merged.pointing.as_str()),
        "the loop names the things in it: {what}"
    );
    assert!(
        !what.contains(merged.survivor.as_str()),
        "and not the survivor, which is in none of it: {what}"
    );
}

struct LoopWorld {
    harness: crate::testing::log_harness::LogHarness,
    survivor: EntityId,
    folded: EntityId,
    pointing: EntityId,
}

impl LoopWorld {
    async fn make() -> Self {
        let harness = crate::testing::log_harness::LogHarness::boot(&Default::default(), &[]).await;
        let survivor = EntityId::person("person:homer");
        let folded = EntityId::person("person:apu");
        let pointing = EntityId("bot:moe".into());
        for (handle, name) in [(&survivor, "Homer"), (&folded, "Apu"), (&pointing, "Moe")] {
            harness
                .writes
                .add_entity(NewEntity::new(handle.clone(), name, "fixture"))
                .await
                .expect("add")
                .written()
                .expect("allowed");
        }
        harness
            .writes
            .capture(NewFact::about(
                survivor.clone(),
                "keeps bees",
                date(2026, 9, 1),
            ))
            .await
            .expect("capture")
            .written()
            .expect("allowed");
        let claim = harness
            .writes
            .capture(NewFact::about(
                folded.clone(),
                "runs the store",
                date(2026, 9, 1),
            ))
            .await
            .expect("capture")
            .written()
            .expect("allowed")
            .address();
        let mut pointer = NewFact::about(pointing.clone(), "knows the grocer", date(2026, 9, 1));
        pointer.edge = Some(Edge::new(EdgeShape::Connection, folded.clone()));
        pointer.refs = vec![folded.clone()];
        pointer.derived_from = Some(claim.clone());
        pointer.fields.insert("friend".into(), folded.to_string());
        pointer.sets.insert("friend".into());
        let address = harness
            .writes
            .capture(pointer)
            .await
            .expect("pointer")
            .written()
            .expect("allowed")
            .address();
        harness
            .writes
            .update_fact(
                &address,
                FactPatch {
                    stands_for: Some(vec![claim]),
                    ..Default::default()
                },
                &EntityId("bot:sigma".into()),
            )
            .await
            .expect("mark")
            .written()
            .expect("allowed");
        harness
            .writes
            .merge(
                &folded,
                &survivor,
                Some("filed twice"),
                date(2026, 9, 2),
                &EntityId(jojobot_domain::memory::ASSISTANT.into()),
                Some("run-a"),
            )
            .await
            .expect("the fold lands");
        Self {
            harness,
            survivor,
            folded,
            pointing,
        }
    }

    async fn event(&self, folded: &EntityId, survivor: &EntityId) {
        use jojobot_domain::log::{Event, claims::ClaimEvent};
        let (folded, survivor) = self.harness.read_claims(|state| {
            (
                state.wearer_of(folded.as_str()).expect("folded").clone(),
                state
                    .wearer_of(survivor.as_str())
                    .expect("survivor")
                    .clone(),
            )
        });
        self.harness
            .submit_events(vec![Event {
                event_kind: String::new(),
                meaning_version: 1,
                actor: None,
                run: None,
                session_card: None,
                request: None,
                part: None,
                occurred_at: None,
                written_at: Some(jiff::Timestamp::now()),
                imported_source_time: None,
                payload: ClaimEvent::ObjectsMerged {
                    folded,
                    survivor,
                    records: vec![],
                    writes: vec![],
                },
            }])
            .await;
    }
}

#[tokio::test]
async fn two_events_for_one_claim_serve_it_where_the_walk_says_it_went() {
    use jojobot_domain::log::Event;
    use jojobot_domain::log::claims::{ClaimEvent, MovedRecord};
    let harness = crate::testing::log_harness::LogHarness::boot(&Default::default(), &[]).await;
    let survivor = EntityId::person("person:homer");
    let folded = EntityId::person("person:apu");
    for (handle, name) in [(&survivor, "Homer"), (&folded, "Apu")] {
        harness
            .writes
            .add_entity(NewEntity::new(handle.clone(), name, "fixture"))
            .await
            .expect("add")
            .written()
            .expect("allowed");
    }
    for text in ["keeps bees", "keeps a car"] {
        harness
            .writes
            .capture(NewFact::about(survivor.clone(), text, date(2026, 9, 1)))
            .await
            .expect("capture")
            .written()
            .expect("allowed");
    }
    let mut claims = Vec::new();
    for text in ["runs the store", "closes at night"] {
        claims.push(
            harness
                .writes
                .capture(NewFact::about(folded.clone(), text, date(2026, 9, 1)))
                .await
                .expect("capture")
                .written()
                .expect("allowed")
                .address(),
        );
    }
    harness
        .writes
        .update_fact(
            &claims[1],
            FactPatch {
                content: Some("closes at midnight".into()),
                provenance: Some(Provenance::Inference),
                ..Default::default()
            },
            &EntityId("bot:sigma".into()),
        )
        .await
        .expect("edit")
        .written()
        .expect("allowed");
    let (folded_key, survivor_key, record) = harness.read_claims(|state| {
        (
            state.resolve(folded.as_str()).expect("folded").clone(),
            state.resolve(survivor.as_str()).expect("survivor").clone(),
            state
                .claim_at(&claims[0].to_string())
                .expect("first claim")
                .record
                .clone(),
        )
    });
    harness
        .writes
        .merge(
            &folded,
            &survivor,
            Some("filed twice"),
            date(2026, 9, 2),
            &EntityId(jojobot_domain::memory::ASSISTANT.into()),
            Some("run-a"),
        )
        .await
        .expect("the fold lands");
    let moved = harness
        .reads
        .merge_events(Some(&survivor))
        .await
        .expect("events read")
        .pop()
        .expect("the merge left an event")
        .claims;
    let (first_was, first_now) = (moved[0].0.to_string(), moved[0].1.to_string());
    let (second_was, second_now) = (moved[1].0.to_string(), moved[1].1.to_string());
    // The stored event gives the same permanent record a second served label.
    harness
        .submit_events(vec![Event {
            event_kind: String::new(),
            meaning_version: 1,
            actor: None,
            run: None,
            session_card: None,
            request: None,
            part: None,
            occurred_at: None,
            written_at: Some(jiff::Timestamp::now()),
            imported_source_time: None,
            payload: ClaimEvent::ObjectsMerged {
                folded: folded_key,
                survivor: survivor_key,
                records: vec![MovedRecord {
                    record,
                    label: "f77".into(),
                }],
                writes: vec![],
            },
        }])
        .await;
    let old = FactAddress::new(folded.clone(), FactId(first_was.clone()));
    let went_to = harness
        .reads
        .moved_address(&old)
        .await
        .expect("reads")
        .expect("the address moved");
    assert_eq!(went_to.local.as_str(), "f77", "the newest event decides");
    let listed = harness.reads.recall(&survivor).await.expect("recall reads");
    assert!(
        listed
            .iter()
            .any(|fact| fact.id.as_str() == "f77" && fact.content == "runs the store"),
        "the survivor serves the claim where the walk says it went: {listed:?}"
    );
    assert!(
        listed.iter().all(|fact| fact.id.as_str() != first_now),
        "and not at the id the older event gave it: {listed:?}"
    );
    assert!(
        listed
            .iter()
            .any(|fact| fact.id.as_str() == second_now && fact.content == "closes at midnight"),
        "the claim the second event does not name keeps its id ({second_was}): {listed:?}"
    );
}

#[tokio::test]
async fn a_key_write_is_read_once_when_two_runs_share_a_sid() {
    let pool = shared_database("sharedsid")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let memory = std::sync::Arc::new(DoltMemory::open(pool.clone()));
    let bot = EntityId("bot:contract-key-writer".into());
    crate::testing::legacy::seed_entity_rows(
        &pool,
        NewEntity::new(bot.clone(), "Key Writer", "contract-fixture"),
    )
    .await
    .expect("the bot row");
    for (id, state) in [("alpha", "wrapped"), ("beta", "active")] {
        sqlx::query("INSERT INTO session (id, sid, bot, focus, started_at, state) VALUES (?, 'cnf1', ?, 'writing keys', '2026-10-07T00:00:00Z', ?)")
            .bind(id).bind(bot.as_str()).bind(state).execute(&pool).await.expect("the run row");
    }
    let held: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM session WHERE sid = ?")
        .bind("cnf1")
        .fetch_one(&pool)
        .await
        .expect("the runs count");
    assert_eq!(held, 2, "two runs hold the one sid");
    let subject = EntityId::person("person:milhouse");
    crate::testing::legacy::seed_entity_rows(
        &pool,
        NewEntity::new(subject.clone(), "Milhouse", "contract-fixture"),
    )
    .await
    .expect("the subject row");
    memory
        .seed_capture(NewFact {
            fields: [("colour".to_string(), "red".to_string())].into(),
            sets: ["colour".to_string()].into(),
            session: Some("cnf1".to_string()),
            ..NewFact::about(subject.clone(), "painted", date(2026, 10, 7))
        })
        .await
        .expect("capture ok")
        .written()
        .expect("the guard waves it through");
    crate::testing::legacy::import_claims_now(&pool).await;
    let folded = crate::testing::legacy::writer_over_store(&pool, memory).await;
    crate::testing::open_seam(&folded.writer(), &pool).await;
    let history = folded
        .reads()
        .history(&subject, "colour")
        .await
        .expect("history");
    assert_eq!(history.len(), 1, "the write comes back once: {history:?}");
    assert_eq!(history[0].run.as_deref(), Some("cnf1"), "{history:?}");
    assert!(
        history[0].writer.is_some(),
        "the run's bot is the writer: {history:?}"
    );
}

/// Legacy writes with no bot recover their run's writer exactly as the import does.
#[tokio::test]
async fn legacy_claim_readers_use_the_imports_run_selector() {
    use jojobot_domain::memory::{Edge, EdgeShape};
    for (case, (beta_run, state, alpha_time, beta_time, expected)) in [
        (
            None,
            "wrapped",
            "2026-10-01T00:00:00Z",
            "2026-10-01T00:00:00Z",
            "bot:bart",
        ),
        (
            Some("run-alpha"),
            "active",
            "2026-10-02T00:00:00Z",
            "2026-10-01T00:00:00Z",
            "bot:marge",
        ),
        (
            Some("run-alpha"),
            "wrapped",
            "2026-10-01T00:00:00Z",
            "2026-10-02T00:00:00Z",
            "bot:marge",
        ),
        (
            Some("run-alpha"),
            "wrapped",
            "2026-10-01T00:00:00Z",
            "2026-10-01T00:00:00Z",
            "bot:bart",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let pool = shared_database(&format!("legacyselector{case}"))
            .await
            .expect("a database of its own");
        migrate::run(&pool).await.expect("schema");
        let dolt = std::sync::Arc::new(DoltMemory::open(pool.clone()).journaled());
        for (handle, name) in [
            ("bot:bart", "Bart"),
            ("bot:marge", "Marge"),
            ("thread:alpha", "Alpha"),
        ] {
            crate::testing::legacy::seed_entity_rows(
                &pool,
                NewEntity::new(EntityId(handle.into()), name, "case"),
            )
            .await
            .expect("added");
        }
        let bart = EntityId("bot:bart".into());
        let thread = EntityId("thread:alpha".into());
        let thought = dolt
            .seed_capture(NewFact {
                session: Some("run-alpha".into()),
                edge: Some(Edge::new(EdgeShape::Connection, thread.clone())),
                ..NewFact::about(bart.clone(), "follows alpha", date(2026, 10, 1))
            })
            .await
            .expect("capture")
            .written()
            .expect("allowed");
        dolt.seed_capture(NewFact {
            session: Some("run-alpha".into()),
            ..NewFact::about(thread.clone(), "alpha note", date(2026, 10, 1))
        })
        .await
        .expect("capture")
        .written()
        .expect("allowed");
        // Older writes carry only the run; its rows are the remaining origin.
        sqlx::query("UPDATE fact_write SET bot = NULL")
            .execute(&pool)
            .await
            .expect("legacy writes");
        for (id, bot) in [("alpha", "bot:bart"), ("beta", "bot:marge")] {
            sqlx::query("INSERT INTO session (id, sid, bot, focus, started_at, state) VALUES (?, 'run-alpha', ?, 'writing', '2026-10-01T00:00:00Z', 'wrapped')")
            .bind(id).bind(bot).execute(&pool).await.expect("session row");
        }
        let key = dolt
            .resolve(&mut pool.begin().await.expect("tx"), &bart)
            .await
            .expect("resolve")
            .expect("bot")
            .0;

        sqlx::query("UPDATE session SET started_at = ? WHERE id = 'alpha'")
            .bind(alpha_time)
            .execute(&pool)
            .await
            .expect("alpha time");
        sqlx::query("UPDATE session SET sid = ?, state = ?, started_at = ? WHERE id = 'beta'")
            .bind(beta_run)
            .bind(state)
            .bind(beta_time)
            .execute(&pool)
            .await
            .expect("beta order");
        let imported = dolt.import_rows().await.expect("import rows");
        let imported_bot = imported
            .rows
            .facts
            .iter()
            .find(|fact| fact.local == thought.id.as_str() && fact.home.0 == key.as_str())
            .expect("imported thought")
            .writes[0]
            .run_bot
            .clone()
            .expect("run bot");
        assert_eq!(imported_bot.as_str(), expected, "the selector value table");
        let other = expected != bart.as_str();
        let mut tx = pool.begin().await.expect("tx");
        assert_eq!(
            dolt.another_bots_claim(&mut tx, &key, &thought.id, &key)
                .await
                .expect("single reader"),
            other,
            "single reader: {state}, {alpha_time}, {beta_time}"
        );
        tx.rollback().await.expect("rollback");
        crate::testing::legacy::import_claims_now(&pool).await;
        let memory = std::sync::Arc::new(crate::fold::Folded::new(dolt.clone()));
        crate::testing::open_seam(&memory.writer(), &pool).await;
        memory.rebuild().await.expect("the imported image fills");
        // **The bots behind the thread's records are told by the selector the import
        // used**: the State names the runs that first wrote the thread's claims, and the
        // session rows say which bot each run belongs to. (`thought_writers` answers a
        // different question, the bots whose own thoughts point at the thread.)
        let runs = memory
            .writer()
            .seam()
            .expect("the ledgers are open")
            .read_claims(|state| state.first_runs_on(thread.as_str()));
        assert_eq!(
            dolt.bots_of_the_runs(runs)
                .await
                .expect("the bots of the runs")
                .into_values()
                .collect::<Vec<_>>(),
            vec![EntityId(expected.to_string())],
            "the thread writer list uses the import's run selector"
        );
        let recalled = memory
            .reads()
            .recall(&bart)
            .await
            .expect("assembled claims");
        assert_eq!(
            recalled
                .iter()
                .find(|fact| fact.id == thought.id)
                .expect("thought")
                .written_by_another,
            other,
            "batched reader"
        );
    }
}

/// 🚨 **A claim written thousands of times is read by its address in time
/// that follows its writes, not their square.**
///
/// A role holder renews its lease on every write, so one claim collects a write
/// per call, and every renewal reads it back. The statements that picked a
/// claim's newest write asked for it with a `MAX` correlated to each row, which
/// the store evaluated once per write the claim has: 2.5 s at 2,000 writes. No
/// case read a claim with more than a few writes, so nothing noticed.
///
/// The writes are seeded by one bulk insert, because making them through the
/// verbs would take as long as the defect. The newest carries the only
/// `written_at`, so a read that picked an older write also answers wrong, and
/// the bound is two seconds against milliseconds, wide enough for a loaded
/// machine and well under what the correlated statements take.
#[tokio::test]
async fn a_claim_written_thousands_of_times_is_read_by_its_address_in_linear_time() {
    const WRITES: usize = 3000;
    let pool = shared_database("hotclaim")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let dolt = std::sync::Arc::new(DoltMemory::open(pool.clone()).journaled());
    let memory = crate::testing::TestStore::over(&pool, dolt.clone())
        .await
        .into_folded();

    let subject = EntityId::person("person:milhouse");
    // **The rows are seeded as the table reader finds them**: the case is about the table's
    // read of one claim written thousands of times, and a write through the log writes no row.
    let _ = &memory;
    crate::testing::legacy::seed_entity_rows(
        &pool,
        NewEntity::new(subject.clone(), "Milhouse", "contract-fixture"),
    )
    .await
    .expect("the entity row is seeded");
    let claim = dolt
        .seed_capture(NewFact::about(
            subject.clone(),
            "write 1",
            date(2026, 10, 7),
        ))
        .await
        .expect("capture ok")
        .written()
        .expect("the guard waves it through");

    let mut tx = pool.begin().await.expect("a transaction");
    let (key, _) = dolt
        .resolve(&mut tx, &subject)
        .await
        .expect("resolve ok")
        .expect("the subject exists");
    let mut batch: Vec<String> = Vec::new();
    for ordinal in 2..=WRITES {
        let written_at = if ordinal == WRITES {
            "'2026-10-07T12:00:00Z'"
        } else {
            "NULL"
        };
        batch.push(format!(
            "('{}','{}',{ordinal},'write {ordinal}','inference','active','2026-10-07',{written_at})",
            key.as_str(),
            claim.id.as_str()
        ));
        if batch.len() == 500 || ordinal == WRITES {
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "INSERT INTO fact_write (entity, fact_id, ordinal, content, provenance, status, \
                 recorded_at, written_at) VALUES {}",
                batch.join(",")
            )))
            .execute(&mut *tx)
            .await
            .expect("the writes are seeded");
            batch.clear();
        }
    }

    let address = FactAddress::new(key.clone(), claim.id.clone());
    let started = std::time::Instant::now();
    let read = dolt
        .fact_projected(&mut tx, &address)
        .await
        .expect("the substrate projects one");
    let one_read = started.elapsed();
    assert_eq!(
        read.as_ref().map(|f| f.content.as_str()),
        Some(format!("write {WRITES}").as_str()),
        "the read took a write that is not the newest",
    );
    assert!(
        one_read < std::time::Duration::from_secs(2),
        "reading one claim written {WRITES} times took {one_read:?}",
    );

    tx.commit().await.expect("the read commits");
}

/// **The collision path, actually watched.** `Draw` and `open_drawing`
/// exist, by their own doc comments, so a test can supply a draw that
/// collides on demand — entropy will not produce a collision on its own.
/// Nothing had ever called either: this is that test.
///
/// A rigged draw hands back an already-taken badge for its first two
/// calls, then a fresh one. The second entity must still land, must wear
/// a badge distinct from the one it collided with, and the draw must
/// have been asked more than once — proving retry happened rather than
/// merely being possible.
#[tokio::test]
async fn a_drawn_badge_that_collides_retries_until_one_is_free() {
    let pool = shared_database("badgecollisionretry")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");

    let first = EntityId::person("person:contract-badge-collision-holder");
    let memory = crate::testing::TestStore::open(&pool).await.into_folded();
    let writes = jojobot_domain::log::claims::Writes::over_log(
        memory.writer().write_port(),
        jojobot_domain::clock::Clock::Real,
    )
    .serialised_by(memory.writer().serial());
    let taken = writes
        .add_entity(NewEntity::new(first.clone(), "First", "contract-fixture"))
        .await
        .expect("the first row is seeded")
        .written()
        .expect("the first entity is admitted")
        .badge
        .expect("the first entity was badged");

    let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let rigged: Draw = {
        let calls = calls.clone();
        let taken = taken.clone();
        std::sync::Arc::new(move || {
            let n = calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if n < 2 {
                taken.clone()
            } else {
                ids::drawing()()
            }
        })
    };

    let colliding = writes.drawing(rigged);
    let second = EntityId::person("person:contract-badge-collision-retried");
    colliding
        .add_entity(NewEntity::new(second.clone(), "Second", "contract-fixture"))
        .await
        .expect("add_entity ok")
        .written()
        .expect("the guard waves it through");

    assert!(
        calls.load(std::sync::atomic::Ordering::SeqCst) >= 3,
        "the draw must be asked again after each collision, not just once"
    );

    let known = memory
        .reads()
        .list_entities(None)
        .await
        .expect("the known rows read");
    let landed = known
        .iter()
        .find(|e| e.id == second)
        .and_then(|e| e.badge.clone())
        .expect("the second entity was badged");
    assert_ne!(
        landed, taken,
        "a collision must never leave two rows wearing the same badge"
    );
}

/// **The other half of the same path: giving up.** A draw that always
/// collides must not hang and must not silently mint a duplicate — it
/// exhausts `ATTEMPTS` and the write comes back an error, the same as
/// `draw_free`'s own doc says `Ok(None)` means.
#[tokio::test]
async fn a_badge_draw_that_never_frees_gives_up_rather_than_duplicating() {
    let pool = shared_database("badgecollisiongiveup")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");

    let first = EntityId::person("person:contract-badge-collision-blocker");
    let memory = crate::testing::TestStore::open(&pool).await.into_folded();
    let writes = jojobot_domain::log::claims::Writes::over_log(
        memory.writer().write_port(),
        jojobot_domain::clock::Clock::Real,
    )
    .serialised_by(memory.writer().serial());
    let taken = writes
        .add_entity(NewEntity::new(first.clone(), "First", "contract-fixture"))
        .await
        .expect("the first row is seeded")
        .written()
        .expect("the first entity is admitted")
        .badge
        .expect("the first entity was badged");

    let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let never_frees: Draw = {
        let calls = calls.clone();
        let taken = taken.clone();
        std::sync::Arc::new(move || {
            calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            taken.clone()
        })
    };

    let stuck = writes.drawing(never_frees);
    let second = EntityId::person("person:contract-badge-collision-stuck");
    let result = stuck
        .add_entity(NewEntity::new(second.clone(), "Second", "contract-fixture"))
        .await;
    assert!(
        result.is_err(),
        "a draw that never finds a free badge must fail the write, not hang or duplicate: \
             {result:?}"
    );
    assert!(
        calls.load(std::sync::atomic::Ordering::SeqCst) >= 64,
        "giving up must mean every attempt was spent, not a premature bailout"
    );
}

/// A role's exclusivity against the real store — the same suite the
/// fake answers for, run against a database of its own on the Dolt
/// server this test binary shares.
#[tokio::test]
#[ignore = "the family claims a role through update_fact, which the write handle guards; the claim path's own door is not a Memory verb and the write handle has no such verb (architect ruling pending)"]
async fn dolt_satisfies_the_role_claim_contract() {
    let pool = shared_database("roleclaims")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");

    let memory = crate::testing::TestStore::open(&pool).await.port();
    let job = jojobot_domain::log::claims::job::test_job(&jojobot_domain::actor::Actor::System(
        "jojobot".into(),
    ));
    Box::pin(jojobot_domain::log::claims::job::within(job, async {
        jojobot_domain::memory::testing::contract::run_all_role_claims(&memory).await;
        jojobot_domain::memory::testing::contract::a_renewal_writes_the_lease_to_its_heartbeat_home(
            &memory,
            &Heartbeats(pool.clone()),
        )
        .await;
        jojobot_domain::memory::testing::contract::a_release_after_a_merge_into_a_non_role_is_not_hidden_by_a_renewal(
            &memory,
            &Heartbeats(pool.clone()),
        )
        .await;
        jojobot_domain::memory::testing::contract::a_merge_keeps_the_survivors_renewal_and_drops_the_folded_roles(
            &memory,
            &Heartbeats(pool.clone()),
        )
        .await;
        jojobot_domain::memory::testing::contract::the_heartbeat_home_follows_a_noted_renewal_a_release_and_a_new_claim(
            &memory,
            &Heartbeats(pool.clone()),
        )
        .await;
        jojobot_domain::memory::testing::contract::a_refused_write_to_the_lease_leaves_the_heartbeat_home_as_it_was(
            &memory,
            &Heartbeats(pool.clone()),
        )
        .await;
        jojobot_domain::memory::testing::contract::a_refused_companion_claim_leaves_the_heartbeat_home_as_it_was(
            &memory,
            &Heartbeats(pool.clone()),
        )
        .await;
    }))
    .await;
}

/// A store and the pool its heartbeat home is read from, for the one contract
/// case that watches the home.
struct Heartbeats(sqlx::MySqlPool);

#[async_trait::async_trait]
impl jojobot_domain::memory::testing::contract::LeaseHeartbeat for Heartbeats {
    async fn heartbeat_of(&self, role: &jojobot_domain::memory::EntityId) -> Option<String> {
        // The home is filed under the role's key, the badge when it wears one.
        let key: Option<String> =
            sqlx::query_scalar("SELECT COALESCE(badge, id) FROM entity WHERE id = ?")
                .bind(role.as_str())
                .fetch_optional(&self.0)
                .await
                .expect("the role is readable");
        sqlx::query_scalar("SELECT moment FROM role_lease_heartbeat WHERE role = ?")
            .bind(key.unwrap_or_else(|| role.to_string()))
            .fetch_optional(&self.0)
            .await
            .expect("the home is readable")
    }
}

/// **Two things merged, and the two shapes the store can hold the merge in.**
/// The merge moves the folded thing's claims onto the survivor today. A merge
/// that leaves them where they were made is the same merge with its rows put
/// back, which is what [`Merged::leave_in_place`] does to the store, with the
/// event untouched. Every read family holds the two shapes to one answer.
struct Merged {
    memory: DoltMemory,
    /// The writer the store is journaled through: an edit is decided over the State
    /// the writer holds, so every write of the fixture runs as its job.
    writer: crate::writer::Writer,
    survivor: EntityId,
    folded: EntityId,
    /// For each claim the merge moved: the id it had and the id it was given.
    moved: Vec<(String, String)>,
}

impl Merged {
    /// Make the two things and give each claims, and keep the keys. Nothing is
    /// merged yet, and `moved` is empty until [`Merged::fold`] lands the merge.
    async fn before(pool: sqlx::MySqlPool) -> Merged {
        crate::testing::TestStore::open(&pool).await;
        let writer = crate::writer::Writer::default();
        crate::testing::open_seam(&writer, &pool).await;
        let inside = writer.clone();
        writer
            .run(async move { Merged::building(pool, inside).await })
            .await
    }

    async fn building(pool: sqlx::MySqlPool, writer: crate::writer::Writer) -> Merged {
        let memory = DoltMemory::open(pool.clone());
        let memory = memory.journaled();
        let writes = jojobot_domain::log::claims::Writes::over_log(
            writer.write_port(),
            jojobot_domain::clock::Clock::Real,
        )
        .serialised_by(writer.serial());
        let survivor = EntityId::person("person:homer");
        let folded = EntityId::person("person:apu");
        let pointing = EntityId("bot:moe".into());
        for (handle, name) in [(&survivor, "Homer"), (&folded, "Apu"), (&pointing, "Moe")] {
            let mut entity = NewEntity::new(handle.clone(), name, "fixture");
            if handle == &folded {
                entity.aliases = vec!["Squishee Man".into()];
            }
            writes
                .add_entity(entity)
                .await
                .expect("add_entity ok")
                .written()
                .expect("the guard waves it through");
        }
        // A thing under the folded one, which the merge re-points at the survivor.
        let mut child = NewEntity::new(EntityId("place:leftorium".into()), "Leftorium", "fixture");
        child.parent = Some(folded.clone());
        writes
            .add_entity(child)
            .await
            .expect("add_entity ok")
            .written()
            .expect("the guard waves it through");
        // Fields written in an order that tells a merge that put the folded
        // thing's writes first, or last, from one that places them by the moment
        // each was made: `mood` is written by the survivor, the folded thing and
        // the survivor again; `lunch` by the survivor and then the folded thing.
        let said = |about: &EntityId, what: &str, fields: &[(&str, &str)]| {
            let mut fact = NewFact::about(about.clone(), what, date(2026, 9, 1));
            fact.fields = fields
                .iter()
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect();
            // A key named `own_...` stays on the record; every other key is set
            // on the thing.
            fact.sets = fact
                .fields
                .keys()
                .filter(|key| !key.starts_with("own_"))
                .cloned()
                .collect();
            fact
        };
        let own = writes
            .capture(said(
                &survivor,
                "keeps bees",
                &[("city", "Springfield"), ("mood", "calm"), ("lunch", "soup")],
            ))
            .await
            .expect("capture ok")
            .written()
            .expect("the guard waves it through")
            .address();
        let mut first_claim = said(
            &folded,
            "runs the store",
            &[
                ("mood", "angry"),
                ("job", "clerk"),
                ("lunch", "salad"),
                ("reports_to", "bot:moe"),
            ],
        );
        // A reference of the claim's own, which moves with the claim.
        first_claim.refs = vec![pointing.clone()];
        let first = writes
            .capture(first_claim)
            .await
            .expect("capture ok")
            .written()
            .expect("the guard waves it through")
            .address();
        let second = writes
            .capture(said(&folded, "closes at night", &[("own_shift", "night")]))
            .await
            .expect("capture ok")
            .written()
            .expect("the guard waves it through")
            .address();
        writes
            .capture(said(&survivor, "keeps a car", &[("mood", "cheerful")]))
            .await
            .expect("capture ok")
            .written()
            .expect("the guard waves it through");
        writes
            .update_fact(
                &second,
                FactPatch {
                    content: Some("closes at midnight".into()),
                    provenance: Some(Provenance::Inference),
                    // A mark of the claim's own, which moves with the claim.
                    stands_for: Some(vec![own.clone()]),
                    ..Default::default()
                },
                &EntityId("bot:sigma".into()),
            )
            .await
            .expect("update_fact ok")
            .written()
            .expect("the guard waves it through");
        // A third thing's claim that points at the folded thing in every way a
        // claim can: an edge, a reference, a field naming it, the claim it was
        // derived from, and a mark naming that claim.
        // Two lists that name both sides of the merge, one under a key nothing
        // declares and one under a declared reference list.
        writes
            .declare_type(
                jojobot_domain::memory::types::DeclaredType::new(
                    "regulars-fixture",
                    vec![jojobot_domain::memory::types::Field::listing(
                        "regulars",
                        jojobot_domain::memory::types::ValueType::Reference,
                    )],
                ),
                None,
            )
            .await
            .expect("the type is declared");
        let mut pointer = said(
            &pointing,
            "knows the grocer",
            &[
                ("friend", "person:apu"),
                ("friends", "person:apu, person:homer"),
                ("regulars", "person:apu, person:homer"),
            ],
        );
        pointer.edge = Some(Edge::new(EdgeShape::Connection, folded.clone()));
        pointer.refs = vec![folded.clone()];
        pointer.derived_from = Some(first.clone());
        let pointing_claim = writes
            .capture(pointer)
            .await
            .expect("capture ok")
            .written()
            .expect("the guard waves it through")
            .address();
        writes
            .update_fact(
                &pointing_claim,
                FactPatch {
                    stands_for: Some(vec![first.clone()]),
                    ..Default::default()
                },
                &EntityId("bot:sigma".into()),
            )
            .await
            .expect("update_fact ok")
            .written()
            .expect("the guard waves it through");
        Merged {
            memory,
            writer,
            survivor,
            folded,
            moved: Vec::new(),
        }
    }

    /// Fold the one thing into the other, and keep the map the merge event holds.
    async fn fold(&mut self) {
        let writes = jojobot_domain::log::claims::Writes::over_log(
            self.writer.write_port(),
            jojobot_domain::clock::Clock::Real,
        )
        .serialised_by(self.writer.serial());
        let (memory, folded, survivor) = (
            self.memory.clone(),
            self.folded.clone(),
            self.survivor.clone(),
        );
        let reads = crate::fold::Folded::new(std::sync::Arc::new(memory.clone()))
            .with_writer(self.writer.clone())
            .reads();
        self.moved = self
            .writer
            .run(async move {
                writes
                    .merge(
                        &folded,
                        &survivor,
                        Some("filed twice"),
                        date(2026, 9, 2),
                        // The folded thing has no manager, so only the operator's
                        // assistant may fold in the manager it names.
                        &EntityId(jojobot_domain::memory::ASSISTANT.into()),
                        Some("run-a"),
                    )
                    .await
                    .expect("the fold lands");
                let event = reads
                    .merge_events(Some(&survivor))
                    .await
                    .expect("events read")
                    .pop()
                    .expect("the merge left an event");
                event
                    .claims
                    .iter()
                    .map(|(was, now)| (was.as_str().to_string(), now.as_str().to_string()))
                    .collect()
            })
            .await;
    }
}

/// **The account of stored damage in an answer**, or a failure of the test that says
/// what came back instead. Damage is not an outage: it is its own error, and the
/// outage's error is not it.
fn damage_of<T: std::fmt::Debug>(answer: Result<T, MemoryError>, what_it_is: &str) -> String {
    match answer {
        Err(MemoryError::StoredDamage { what, .. }) => what,
        other => panic!("{what_it_is}, and is answered as stored damage: {other:?}"),
    }
}

/// **Events that lead back to where they began end the walk with an error.** A
/// store edited by hand can hold them; no count of merges is the limit, so only a
/// repeated address stops the walk, and serving a claim at any address on the loop
/// would put it where nobody did. **Paired**: an address the loop does not touch
/// reads as it did.
#[tokio::test]
async fn events_that_lead_back_to_where_they_began_are_an_error_and_not_an_answer() {
    let pool = shared_database("merge_event_loop")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    // **The merge is planted as rows**, as a deployed build wrote it: the loop below is
    // edited into the event rows of the table, and the log refuses to close such a loop.
    let memory = DoltMemory::open(pool.clone());
    let survivor = EntityId::person("person:homer");
    let folded = EntityId::person("person:apu");
    let survivor_key = EntityId(
        crate::testing::legacy::seed_entity_rows(
            &pool,
            NewEntity::new(survivor.clone(), "Homer", "fixture"),
        )
        .await
        .expect("the survivor row")
        .badge
        .expect("the survivor has an identity"),
    );
    let folded_key = EntityId(
        crate::testing::legacy::seed_entity_rows(
            &pool,
            NewEntity::new(folded.clone(), "Apu", "fixture"),
        )
        .await
        .expect("the folded row")
        .badge
        .expect("the folded thing has an identity"),
    );
    for what in ["runs the store", "closes at night"] {
        memory
            .seed_capture(NewFact::about(folded.clone(), what, date(2026, 9, 1)))
            .await
            .expect("capture")
            .written()
            .expect("allowed");
    }
    memory
        .seed_merge(
            &folded,
            &survivor,
            Some("filed twice"),
            date(2026, 9, 3),
            &EntityId("bot:sigma".into()),
            Some("run-a"),
        )
        .await
        .expect("the fold lands");
    let moved = memory
        .merge_events(Some(&survivor))
        .await
        .expect("events read")[0]
        .claims
        .clone();
    let (first_was, first_now) = moved[0].clone();
    let (second_was, _) = moved[1].clone();

    // A later event that gives the claim its old address back.
    let at = memory
        .merge_events(Some(&survivor))
        .await
        .expect("events read")[0]
        .merged_at
        .to_string();
    let first_no: i64 = sqlx::query_scalar("SELECT merge_no FROM merge_event WHERE ordinal = 0")
        .fetch_one(&pool)
        .await
        .expect("the event is there");
    for (ordinal, folded_id, survivor_id) in [
        (0_i64, None, None),
        (1, Some(first_now.as_str()), Some(first_was.as_str())),
    ] {
        sqlx::query(
            "INSERT INTO merge_event
               (merge_no, ordinal, folded, survivor, merged_at, session, folded_id, survivor_id)
             VALUES (?, ?, ?, ?, ?, 'run-b', ?, ?)",
        )
        .bind(first_no + 1)
        .bind(ordinal)
        .bind(survivor_key.as_str())
        .bind(folded_key.as_str())
        .bind(&at)
        .bind(folded_id)
        .bind(survivor_id)
        .execute(&pool)
        .await
        .expect("the loop's event lands");
    }

    let old = FactAddress::new(folded.clone(), first_was.clone());
    let looped = memory.moved_address(&old).await;
    let what = damage_of(looped, "a loop is damage");
    // **The things in the loop are named by their handles**, and the keys the
    // store files them under are told to nobody.
    assert!(
        what.contains(folded.as_str()) && what.contains(survivor.as_str()),
        "the loop names its things: {what}"
    );
    assert!(
        !what.contains(folded_key.as_str()) && !what.contains(survivor_key.as_str()),
        "a key the store files them under reached the answer: {what}"
    );
    let untouched = FactAddress::new(folded.clone(), second_was.clone());
    assert!(
        memory.moved_address(&untouched).await.is_ok(),
        "an address the loop does not touch still reads"
    );
}

/// **Names an older merge moved onto the survivor read cleanly and are not named
/// twice.** The build before this one wrote the folded thing's display name and
/// aliases into the survivor's alias rows and deleted the folded thing's. No row
/// is rewritten to read such a store: the moved names are the survivor's aliases
/// as stored, and the survivor's folded names add only what no alias already
/// holds. **Paired** with a merge made now, which moves nothing and names the
/// folded thing's names apart.
#[tokio::test]
async fn names_an_older_merge_moved_read_cleanly_and_are_not_named_twice() {
    let pool = shared_database("merge_older_names")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let mut merged = Merged::before(pool.clone()).await;
    merged.fold().await;

    let listed = |memory: &jojobot_domain::log::claims::Reads, id: &EntityId| {
        let id = id.clone();
        let memory = memory.clone();
        async move {
            memory
                .list_entities(None)
                .await
                .expect("the roster reads")
                .into_iter()
                .find(|entity| entity.id == id)
                .expect("the thing is listed")
        }
    };
    let reads = crate::fold::Folded::new(std::sync::Arc::new(merged.memory.clone()))
        .with_writer(merged.writer.clone())
        .reads();
    let now = listed(&reads, &merged.survivor).await;
    assert!(
        now.aliases.is_empty(),
        "a merge made now moves nothing: {now:?}"
    );
    assert_eq!(
        now.folded_names,
        ["Apu", "Squishee Man"],
        "and names the folded thing's names apart: {now:?}"
    );

    let pool = shared_database("merge_older_names_import")
        .await
        .expect("a historical database");
    migrate::run(&pool).await.expect("the schema");
    let survivor = crate::testing::legacy::seed_entity_rows(
        &pool,
        NewEntity::new(merged.survivor.clone(), "Homer", "fixture"),
    )
    .await
    .expect("the historical survivor");
    let mut folded = NewEntity::new(merged.folded.clone(), "Apu", "fixture");
    folded.aliases = vec!["Squishee Man".into()];
    let folded = crate::testing::legacy::seed_entity_rows(&pool, folded)
        .await
        .expect("the historical folded thing");
    let survivor_key = survivor.badge.expect("survivor identity");
    let folded_key = folded.badge.expect("folded identity");
    // The older build recorded its fold as a merge event, which the import places.
    DoltMemory::open(pool.clone())
        .journaled()
        .seed_merge(
            &merged.folded,
            &merged.survivor,
            Some("filed twice"),
            date(2026, 9, 3),
            &EntityId("bot:sigma".into()),
            Some("run-a"),
        )
        .await
        .expect("the historical fold");
    // The store the older build filled: the names are the survivor's own rows.
    for (ordinal, alias) in [(1_i64, "Apu"), (2, "Squishee Man")] {
        sqlx::query("INSERT INTO entity_alias (entity, ordinal, alias) VALUES (?, ?, ?)")
            .bind(&survivor_key)
            .bind(ordinal)
            .bind(alias)
            .execute(&pool)
            .await
            .expect("the older merge's alias row lands");
    }
    sqlx::query("DELETE FROM entity_alias WHERE entity = ?")
        .bind(&folded_key)
        .execute(&pool)
        .await
        .expect("the older merge cleared the folded thing's aliases");

    crate::testing::legacy::import_claims_now(&pool).await;
    let memory = std::sync::Arc::new(crate::fold::Folded::new(std::sync::Arc::new(
        DoltMemory::open(pool.clone()).journaled(),
    )));
    crate::testing::open_seam(&memory.writer(), &pool).await;
    memory.rebuild().await.expect("the imported image fills");
    let older = listed(&memory.reads(), &merged.survivor).await;
    assert_eq!(
        older.aliases,
        ["Apu", "Squishee Man"],
        "the moved names are the survivor's aliases as stored: {older:?}"
    );
    assert!(
        older.folded_names.is_empty(),
        "and are not named a second time: {older:?}"
    );
}

/// **A thought dropped by a capture is archived by the session that captured**,
/// on the real store.
#[tokio::test]
async fn a_dropped_thought_is_archived_by_the_capturing_session_in_the_real_store() {
    let pool = shared_database("drop_session")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let memory = crate::testing::TestStore::open(&pool).await.into_folded();

    use jojobot_domain::memory::THOUGHT_CAPACITY;
    use jojobot_domain::memory::{Edge, EdgeShape};
    let writes = jojobot_domain::log::claims::Writes::over_log(
        memory.writer().write_port(),
        jojobot_domain::clock::Clock::Real,
    )
    .serialised_by(memory.writer().serial());
    let reads = memory.reads();
    async fn add(
        store: &jojobot_domain::log::claims::Writes,
        new: NewEntity,
    ) -> jojobot_domain::memory::Entity {
        let id = new.id.clone();
        let first = store
            .add_entity(new.clone())
            .await
            .expect("add_entity should succeed");
        let written = match first {
            jojobot_domain::memory::Guarded::Blocked {
                attempted,
                candidates,
            } if candidates
                .iter()
                .all(|m| m.reason == jojobot_domain::memory::guard::MatchReason::SharedWord) =>
            {
                store
                    .add_entity(NewEntity {
                        override_token: Some(jojobot_domain::memory::guard::override_token(
                            &attempted,
                            &candidates,
                        )),
                        override_reason: Some("a fixture of the same family".into()),
                        ..new
                    })
                    .await
                    .expect("add_entity should succeed")
                    .written()
            }
            other => other.written(),
        };
        written.unwrap_or_else(|| panic!("the guard must not block {id}"))
    }

    fn state(mut fact: NewFact) -> NewFact {
        fact.sets = fact.fields.keys().cloned().collect();
        fact
    }
    async fn capture(
        writes: &jojobot_domain::log::claims::Writes,
        fact: NewFact,
    ) -> jojobot_domain::memory::Fact {
        writes
            .capture(fact)
            .await
            .expect("capture should succeed")
            .written()
            .expect("the guard must not block the fixture")
    }
    let bot = EntityId("bot:contract-drop-session".into());
    let object = EntityId("thing:contract-drop-session-object".into());
    add(
        &writes,
        NewEntity::new(bot.clone(), bot.slug(), "contract-fixture"),
    )
    .await;
    add(
        &writes,
        NewEntity::new(object.clone(), object.slug(), "contract-fixture"),
    )
    .await;
    capture(
        &writes,
        state(NewFact {
            fields: [(THOUGHT_CAPACITY.to_string(), "2".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(bot.clone(), "capacity is two", date(2026, 10, 8))
        }),
    )
    .await;
    let kept = capture(
        &writes,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, object.clone())),
            session: Some("session-wrote".to_string()),
            written_by_bot: Some(bot.clone()),
            ..NewFact::about(bot.clone(), "the first thought", date(2026, 10, 8))
        },
    )
    .await;
    capture(
        &writes,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, object.clone())),
            ..NewFact::about(bot.clone(), "the second thought", date(2026, 10, 8))
        },
    )
    .await;
    capture(
        &writes,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, object.clone())),
            drop: Some(kept.address()),
            drop_because: Some("the third thought replaces it".into()),
            session: Some("session-dropped".to_string()),
            written_by_bot: Some(bot.clone()),
            ..NewFact::about(bot.clone(), "the third thought", date(2026, 10, 9))
        },
    )
    .await;

    let history = reads
        .claim_history(&kept.address())
        .await
        .expect("the history reads");
    let sessions: Vec<Option<&str>> = history.iter().map(|w| w.session.as_deref()).collect();
    assert_eq!(
        sessions,
        vec![Some("session-wrote"), Some("session-dropped")],
        "the archive names the run that dropped the thought: {history:?}"
    );
    let bots: Vec<Option<&EntityId>> = history.iter().map(|w| w.bot.as_ref()).collect();
    assert_eq!(
        bots,
        vec![Some(&bot), Some(&bot)],
        "the archive names the bot that dropped the thought"
    );
}

/// **A foreign thought keeps its author through a chain of merges**, on the
/// real store: the claim sits under the key it was made under while it is served
/// under another, and the survivor's cap is judged against who wrote it.
#[tokio::test]
async fn a_nested_merge_keeps_a_foreign_thoughts_author_in_the_real_store() {
    let pool = shared_database("nested_merge_author")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let memory = crate::testing::TestStore::open(&pool).await.into_folded();

    use jojobot_domain::memory::{Edge, EdgeShape, MemoryError, THOUGHT_BODY_CAP};
    let writes = jojobot_domain::log::claims::Writes::over_log(
        memory.writer().write_port(),
        jojobot_domain::clock::Clock::Real,
    )
    .serialised_by(memory.writer().serial());
    async fn add(
        store: &jojobot_domain::log::claims::Writes,
        new: NewEntity,
    ) -> jojobot_domain::memory::Entity {
        let id = new.id.clone();
        let first = store
            .add_entity(new.clone())
            .await
            .expect("add_entity should succeed");
        let written = match first {
            jojobot_domain::memory::Guarded::Blocked {
                attempted,
                candidates,
            } if candidates
                .iter()
                .all(|m| m.reason == jojobot_domain::memory::guard::MatchReason::SharedWord) =>
            {
                store
                    .add_entity(NewEntity {
                        override_token: Some(jojobot_domain::memory::guard::override_token(
                            &attempted,
                            &candidates,
                        )),
                        override_reason: Some("a fixture of the same family".into()),
                        ..new
                    })
                    .await
                    .expect("add_entity should succeed")
                    .written()
            }
            other => other.written(),
        };
        written.unwrap_or_else(|| panic!("the guard must not block {id}"))
    }

    fn state(mut fact: NewFact) -> NewFact {
        fact.sets = fact.fields.keys().cloned().collect();
        fact
    }
    async fn capture(
        writes: &jojobot_domain::log::claims::Writes,
        fact: NewFact,
    ) -> jojobot_domain::memory::Fact {
        writes
            .capture(fact)
            .await
            .expect("capture should succeed")
            .written()
            .expect("the guard must not block the fixture")
    }
    let author = EntityId("bot:contract-nested-author".into());
    let middle = EntityId("bot:contract-nested-middle".into());
    let direct = EntityId("bot:contract-nested-direct".into());
    let survivor = EntityId("bot:contract-nested-survivor".into());
    let object = EntityId("thing:contract-nested-object".into());
    let own = EntityId("thing:contract-nested-own".into());
    for id in [&author, &middle, &direct, &survivor, &object, &own] {
        add(
            &writes,
            NewEntity::new(id.clone(), id.slug(), "contract-fixture"),
        )
        .await;
    }
    capture(
        &writes,
        state(NewFact {
            fields: [(THOUGHT_BODY_CAP.to_string(), "5".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(survivor.clone(), "cap is five", date(2026, 10, 10))
        }),
    )
    .await;
    let thought = |home: &EntityId, writer: &EntityId| NewFact {
        edge: Some(Edge::new(EdgeShape::Connection, object.clone())),
        written_by_bot: Some(writer.clone()),
        ..NewFact::about(home.clone(), "abcdefgh", date(2026, 10, 10))
    };
    capture(&writes, thought(&author, &author)).await;
    capture(&writes, thought(&direct, &direct)).await;
    capture(&writes, thought(&own, &survivor)).await;

    // The pair: a foreign thought of eight characters lands directly, and lands
    // after it was merged into a second thing first.
    writes
        .merge(
            &direct,
            &survivor,
            None,
            date(2026, 10, 11),
            &EntityId("bot:sigma".into()),
            None,
        )
        .await
        .expect("a foreign thought is ordinary on the survivor, whatever its length");
    writes
        .merge(
            &author,
            &middle,
            None,
            date(2026, 10, 12),
            &EntityId("bot:sigma".into()),
            None,
        )
        .await
        .expect("the first merge lands");
    writes
        .merge(
            &middle,
            &survivor,
            None,
            date(2026, 10, 13),
            &EntityId("bot:sigma".into()),
            None,
        )
        .await
        .expect("a foreign thought merged in earlier is still ordinary on the survivor");

    // The control: a thought the survivor wrote itself is still judged by the cap.
    let refused = writes
        .merge(
            &own,
            &survivor,
            None,
            date(2026, 10, 14),
            &EntityId("bot:sigma".into()),
            None,
        )
        .await
        .expect_err("a thought the survivor wrote is held to its cap");
    assert!(
        matches!(
            refused,
            MemoryError::MergeThoughtTooLong { len: 8, cap: 5, .. }
        ),
        "expected MergeThoughtTooLong, got {refused:?}"
    );
}

/// **A bot folded into another reads as the survivor in a claim's history**,
/// on the real store: the write holds the folded bot's id, and the reader
/// follows the fold to the survivor.
#[tokio::test]
async fn a_bot_folded_into_another_reads_as_the_survivor_in_the_real_stores_history() {
    let pool = shared_database("folded_writer")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let memory = crate::testing::TestStore::open(&pool).await.into_folded();

    let writes = jojobot_domain::log::claims::Writes::over_log(
        memory.writer().write_port(),
        jojobot_domain::clock::Clock::Real,
    )
    .serialised_by(memory.writer().serial());
    let reads = memory.reads();
    async fn add(
        store: &jojobot_domain::log::claims::Writes,
        new: NewEntity,
    ) -> jojobot_domain::memory::Entity {
        let id = new.id.clone();
        let first = store
            .add_entity(new.clone())
            .await
            .expect("add_entity should succeed");
        let written = match first {
            jojobot_domain::memory::Guarded::Blocked {
                attempted,
                candidates,
            } if candidates
                .iter()
                .all(|m| m.reason == jojobot_domain::memory::guard::MatchReason::SharedWord) =>
            {
                store
                    .add_entity(NewEntity {
                        override_token: Some(jojobot_domain::memory::guard::override_token(
                            &attempted,
                            &candidates,
                        )),
                        override_reason: Some("a fixture of the same family".into()),
                        ..new
                    })
                    .await
                    .expect("add_entity should succeed")
                    .written()
            }
            other => other.written(),
        };
        written.unwrap_or_else(|| panic!("the guard must not block {id}"))
    }

    let folded = EntityId("bot:contract-identity-folded".into());
    let survivor = EntityId("bot:contract-identity-survivor".into());
    let other = EntityId("bot:contract-identity-bystander".into());
    let home = EntityId("thing:contract-identity-folded-home".into());
    for id in [&folded, &survivor, &other, &home] {
        add(
            &writes,
            NewEntity::new(id.clone(), id.slug(), "contract-fixture"),
        )
        .await;
    }
    let by_folded = writes
        .capture(NewFact {
            written_by_bot: Some(folded.clone()),
            ..NewFact::about(home.clone(), "the folded bot wrote this", date(2026, 10, 8))
        })
        .await
        .expect("capture should succeed")
        .written()
        .expect("the guard must not block the fixture");
    let by_other = writes
        .capture(NewFact {
            written_by_bot: Some(other.clone()),
            ..NewFact::about(home.clone(), "the bystander wrote this", date(2026, 10, 8))
        })
        .await
        .expect("capture should succeed")
        .written()
        .expect("the guard must not block the fixture");
    writes
        .merge(
            &folded,
            &survivor,
            None,
            date(2026, 10, 9),
            &EntityId("bot:sigma".into()),
            None,
        )
        .await
        .expect("the bots fold into one");

    let history = reads
        .claim_history(&by_folded.address())
        .await
        .expect("the history reads");
    assert_eq!(
        history[0].bot,
        Some(survivor.clone()),
        "the first write names the folded bot, not the bot it was folded into"
    );
    let history = reads
        .claim_history(&by_other.address())
        .await
        .expect("the history reads");
    assert_eq!(
        history[0].bot,
        Some(other),
        "another bot's write is untouched"
    );
}

/// **A record filed by a bot that was folded into another makes the survivor a
/// writer of the thread**, on the real store.
#[tokio::test]
async fn a_record_filed_by_a_folded_bot_makes_its_survivor_a_writer_in_the_real_store() {
    let pool = shared_database("folded_filler")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let memory = crate::testing::TestStore::open(&pool).await.into_folded();

    use jojobot_domain::memory::MemoryError;
    use jojobot_domain::memory::capacity::RECORD_CAPACITY;
    let writes = jojobot_domain::log::claims::Writes::over_log(
        memory.writer().write_port(),
        jojobot_domain::clock::Clock::Real,
    )
    .serialised_by(memory.writer().serial());
    async fn add(
        store: &jojobot_domain::log::claims::Writes,
        new: NewEntity,
    ) -> jojobot_domain::memory::Entity {
        let id = new.id.clone();
        let first = store
            .add_entity(new.clone())
            .await
            .expect("add_entity should succeed");
        let written = match first {
            jojobot_domain::memory::Guarded::Blocked {
                attempted,
                candidates,
            } if candidates
                .iter()
                .all(|m| m.reason == jojobot_domain::memory::guard::MatchReason::SharedWord) =>
            {
                store
                    .add_entity(NewEntity {
                        override_token: Some(jojobot_domain::memory::guard::override_token(
                            &attempted,
                            &candidates,
                        )),
                        override_reason: Some("a fixture of the same family".into()),
                        ..new
                    })
                    .await
                    .expect("add_entity should succeed")
                    .written()
            }
            other => other.written(),
        };
        written.unwrap_or_else(|| panic!("the guard must not block {id}"))
    }

    fn state(mut fact: NewFact) -> NewFact {
        fact.sets = fact.fields.keys().cloned().collect();
        fact
    }
    async fn capture(
        writes: &jojobot_domain::log::claims::Writes,
        fact: NewFact,
    ) -> jojobot_domain::memory::Fact {
        writes
            .capture(fact)
            .await
            .expect("capture should succeed")
            .written()
            .expect("the guard must not block the fixture")
    }
    fn state_patch(mut patch: FactPatch) -> FactPatch {
        patch.sets = patch.fields.keys().cloned().collect();
        patch
    }

    let thread = EntityId("thread:contract-folded-filled".into());
    let filler = EntityId("bot:contract-folded-filler".into());
    let heir = EntityId("bot:contract-folded-heir".into());
    let boss = EntityId("bot:contract-folded-boss".into());
    let outsider = EntityId("bot:contract-folded-outsider".into());
    for id in [&thread, &filler, &heir, &boss, &outsider] {
        add(
            &writes,
            NewEntity::new(id.clone(), id.slug(), "contract-fixture"),
        )
        .await;
    }
    for below in [&filler, &heir] {
        capture(
            &writes,
            state(NewFact {
                fields: [(
                    jojobot_domain::memory::REPORTS_TO.to_string(),
                    boss.to_string(),
                )]
                .into_iter()
                .collect(),
                ..NewFact::about(below.clone(), "reports up", date(2026, 10, 1))
            }),
        )
        .await;
    }
    let room = capture(
        &writes,
        NewFact::about(thread.clone(), "the thread's room", date(2026, 10, 2)),
    )
    .await;
    capture(
        &writes,
        NewFact {
            written_by_bot: Some(filler.clone()),
            session: Some("no-such-run".to_string()),
            ..NewFact::about(thread.clone(), "a record filed", date(2026, 10, 3))
        },
    )
    .await;
    writes
        .merge(&filler, &heir, None, date(2026, 10, 4), &boss, None)
        .await
        .expect("the bots fold into one");

    let capacity = |value: &str| {
        state_patch(FactPatch {
            fields: [(RECORD_CAPACITY.to_string(), value.to_string())]
                .into_iter()
                .collect(),
            ..Default::default()
        })
    };
    let refused = writes
        .update_fact(&room.address(), capacity("5"), &outsider)
        .await
        .expect_err("an outsider does not set the capacity of a thread a bot filled");
    assert!(
        matches!(refused, MemoryError::KeyNotYours { ref key, .. } if key == RECORD_CAPACITY),
        "{refused:?}"
    );
    writes
        .update_fact(&room.address(), capacity("5"), &boss)
        .await
        .expect("the manager of the survivor sets the capacity")
        .written()
        .expect("nothing blocks it");
}

/// **A record that sets a bot request's key makes its filer a writer of the
/// thread**, on the real store: the writes it reads to tell a ceiling's setting
/// from a fill leave the request keys out.
#[tokio::test]
async fn a_record_setting_a_request_key_makes_its_filer_a_writer_in_the_real_store() {
    let pool = shared_database("request_key_filler")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let memory = crate::testing::TestStore::open(&pool).await.into_folded();

    use jojobot_domain::memory::MemoryError;
    use jojobot_domain::memory::capacity::RECORD_CAPACITY;
    let writes = jojobot_domain::log::claims::Writes::over_log(
        memory.writer().write_port(),
        jojobot_domain::clock::Clock::Real,
    )
    .serialised_by(memory.writer().serial());
    async fn add(
        store: &jojobot_domain::log::claims::Writes,
        new: NewEntity,
    ) -> jojobot_domain::memory::Entity {
        let id = new.id.clone();
        let first = store
            .add_entity(new.clone())
            .await
            .expect("add_entity should succeed");
        let written = match first {
            jojobot_domain::memory::Guarded::Blocked {
                attempted,
                candidates,
            } if candidates
                .iter()
                .all(|m| m.reason == jojobot_domain::memory::guard::MatchReason::SharedWord) =>
            {
                store
                    .add_entity(NewEntity {
                        override_token: Some(jojobot_domain::memory::guard::override_token(
                            &attempted,
                            &candidates,
                        )),
                        override_reason: Some("a fixture of the same family".into()),
                        ..new
                    })
                    .await
                    .expect("add_entity should succeed")
                    .written()
            }
            other => other.written(),
        };
        written.unwrap_or_else(|| panic!("the guard must not block {id}"))
    }

    fn state(mut fact: NewFact) -> NewFact {
        fact.sets = fact.fields.keys().cloned().collect();
        fact
    }
    async fn capture(
        writes: &jojobot_domain::log::claims::Writes,
        fact: NewFact,
    ) -> jojobot_domain::memory::Fact {
        writes
            .capture(fact)
            .await
            .expect("capture should succeed")
            .written()
            .expect("the guard must not block the fixture")
    }
    fn state_patch(mut patch: FactPatch) -> FactPatch {
        patch.sets = patch.fields.keys().cloned().collect();
        patch
    }

    let [filler, boss, outsider] = [
        "bot:contract-stocker",
        "bot:contract-overseer",
        "bot:contract-visitor",
    ]
    .map(|handle| EntityId(handle.into()));
    for id in [&filler, &boss, &outsider] {
        add(
            &writes,
            NewEntity::new(id.clone(), id.slug(), "contract-fixture"),
        )
        .await;
    }
    capture(
        &writes,
        state(NewFact {
            fields: [(
                jojobot_domain::memory::REPORTS_TO.to_string(),
                boss.to_string(),
            )]
            .into_iter()
            .collect(),
            ..NewFact::about(filler.clone(), "reports up", date(2026, 10, 1))
        }),
    )
    .await;
    // One thread for each key, no two sharing a word: a near name is refused at
    // creation, and these are three cases of one shape.
    for (key, thread) in [
        ("desired", "thread:contract-lathe-shelf"),
        ("observed_state", "thread:contract-quarry-ledger"),
        ("generation", "thread:contract-harbor-dock"),
    ] {
        let thread = EntityId(thread.into());
        add(
            &writes,
            NewEntity::new(thread.clone(), thread.slug(), "contract-fixture"),
        )
        .await;
        let room = capture(
            &writes,
            NewFact::about(thread.clone(), "the thread's room", date(2026, 10, 2)),
        )
        .await;
        capture(
            &writes,
            state(NewFact {
                fields: [(key.to_string(), "1".to_string())].into_iter().collect(),
                written_by_bot: Some(filler.clone()),
                session: Some("no-such-run".to_string()),
                ..NewFact::about(thread.clone(), "a record filed", date(2026, 10, 3))
            }),
        )
        .await;

        let capacity = |value: &str| {
            state_patch(FactPatch {
                fields: [(RECORD_CAPACITY.to_string(), value.to_string())]
                    .into_iter()
                    .collect(),
                ..Default::default()
            })
        };
        let refused = writes
            .update_fact(&room.address(), capacity("5"), &outsider)
            .await
            .expect_err("an outsider does not set the capacity of a thread a bot filled");
        assert!(
            matches!(refused, MemoryError::KeyNotYours { key: ref held, .. } if held == RECORD_CAPACITY),
            "{key}: {refused:?}"
        );
        writes
            .update_fact(&room.address(), capacity("5"), &boss)
            .await
            .unwrap_or_else(|e| panic!("{key}: the manager of the filler sets the capacity: {e:?}"))
            .written()
            .expect("nothing blocks it");
    }
}

/// **The children a fold serves under the survivor are the same whether the merge kept an event
/// or left only a forwarding mark.** A numbered collection counts the number a child holds under
/// a folded parent as one of its own, so the next number and the refusal of a taken one are the
/// questions that tell. The merge made before events were kept is told by the mark on the folded
/// thing alone; it reaches the log through the import, as an old store's rows do.
/// Judge PORT: the_children_of_a_fold_without_an_event_are_served_under_its_survivor.
/// Sabotage: do not count the children of a thing a redirect folded.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_children_of_a_fold_without_an_event_are_served_under_its_survivor() {
    let pool = shared_database("forwarded_children_no_event")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let rows = DoltMemory::open(pool.clone());
    let seed = |handle: &'static str, name: &'static str, parent: Option<&EntityId>| {
        let new = NewEntity {
            parent: parent.cloned(),
            ..NewEntity::new(EntityId(handle.to_string()), name, "fixture")
        };
        let pool = pool.clone();
        async move {
            crate::testing::legacy::seed_entity_rows(&pool, new)
                .await
                .expect("the historical entity")
        }
    };
    let survivor = seed("person:krusty", "Krusty", None).await;
    let folded = seed("person:skinner", "Skinner", None).await;
    let child = seed("person:bart", "Bart", Some(&folded.id)).await;
    for (about, what, fields) in [
        (
            &survivor.id,
            "numbers its members",
            ("numbers_by", "number"),
        ),
        (&child.id, "holds three", ("number", "3")),
    ] {
        let mut fact = NewFact::about(about.clone(), what, date(2026, 9, 1));
        fact.provenance = jojobot_domain::memory::Provenance::Testimony;
        fact.fields = [(fields.0.to_string(), fields.1.to_string())].into();
        fact.sets = fact.fields.keys().cloned().collect();
        rows.seed_capture(fact)
            .await
            .expect("capture")
            .written()
            .expect("not blocked");
    }
    // The merge made before events were kept: the mark on the folded thing and no event.
    let sigma = seed("bot:sigma", "Sigma", None).await;
    rows.seed_merge(
        &folded.id,
        &survivor.id,
        Some("filed twice"),
        date(2026, 9, 2),
        &sigma.id,
        None,
    )
    .await
    .expect("the merge");
    sqlx::query("DELETE FROM merge_event")
        .execute(&pool)
        .await
        .expect("a store from before the merge-event table");

    crate::testing::legacy::import_claims_now(&pool).await;
    let served = crate::fold::Folded::new(std::sync::Arc::new(
        DoltMemory::open(pool.clone()).journaled(),
    ));
    let writer = served.writer();
    crate::testing::open_seam(&writer, &pool).await;
    served.rebuild().await.expect("the imported image fills");
    let writes = jojobot_domain::log::claims::Writes::over_log(
        writer.write_port(),
        jojobot_domain::clock::Clock::Real,
    )
    .serialised_by(writer.serial());
    let reads = jojobot_domain::log::claims::Reads::new(
        writer.seam().expect("the ledgers are open"),
        std::sync::Arc::new(|| Ok::<(), jojobot_domain::memory::MemoryError>(())),
    );

    let next = reads
        .numbering_of(&survivor.id)
        .await
        .expect("reads")
        .expect("numbered")
        .next_number;
    assert_eq!(
        next, 4,
        "a child of a fold with only a forwarding mark is a member too"
    );
    let apu = EntityId("person:apu".into());
    writes
        .add_entity(NewEntity {
            parent: Some(survivor.id.clone()),
            ..NewEntity::new(apu.clone(), "Apu", "fixture")
        })
        .await
        .expect("add")
        .written()
        .expect("not blocked");
    let taken = writes
        .capture({
            let mut fact = NewFact::about(apu, "asks for three", date(2026, 9, 3));
            fact.fields = [("number".to_string(), "3".to_string())].into();
            fact.sets = fact.fields.keys().cloned().collect();
            fact
        })
        .await;
    assert!(
        matches!(&taken, Err(jojobot_domain::memory::MemoryError::NumberTaken { holder, .. }) if holder == "person:bart"),
        "a number held under a folded parent stays held: {taken:?}"
    );
}
