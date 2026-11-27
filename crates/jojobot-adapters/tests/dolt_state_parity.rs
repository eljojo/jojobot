//! Imported reads agree with independent folds of the historical stored writes.

use jiff::civil::date;
use jojobot_adapters::dolt::{memory::DoltMemory, migrate};
use jojobot_adapters::testing::{TestStore, legacy, shared_database};
use jojobot_domain::log::{
    ObjectId,
    claims::{FieldValue, import::Rows},
};
use jojobot_domain::memory::*;
use std::collections::BTreeMap;
use std::sync::Arc;

struct Written {
    memory: TestStore,
    rows: Rows,
    standing: Vec<EntityId>,
    handles: BTreeMap<String, EntityId>,
}

async fn say(
    bare: &DoltMemory,
    who: &EntityId,
    words: &str,
    pairs: &[(&str, &str)],
    day: i8,
    sets: bool,
) -> Fact {
    let mut fact = NewFact::about(who.clone(), words, date(2026, 9, day));
    fact.fields = pairs
        .iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect();
    if sets {
        fact.sets = fact.fields.keys().cloned().collect();
    }
    bare.seed_capture(fact)
        .await
        .expect("the historical claim")
        .written()
        .expect("the claim lands")
}

async fn written(label: &str) -> Written {
    let pool = shared_database(label).await.expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let [homer, marge, bart, lisa, nelson, krusty] = [
        "person:homer",
        "person:marge",
        "person:bart",
        "person:lisa",
        "person:nelson",
        "person:krusty",
    ]
    .map(|id| EntityId(id.into()));
    for (id, name) in [
        (&homer, "Homer"),
        (&marge, "Marge"),
        (&bart, "Bart"),
        (&lisa, "Lisa"),
        (&nelson, "Nelson"),
        (&krusty, "Krusty"),
    ] {
        legacy::seed_entity_rows(&pool, NewEntity::new(id.clone(), name, "fixture"))
            .await
            .expect("the historical entity");
    }
    sqlx::query("UPDATE entity_write SET written_at = '2026-09-01T00:00:00Z'")
        .execute(&pool)
        .await
        .expect("the historical creation moments");
    let bare = DoltMemory::open(pool.clone())
        .on_clock(jojobot_domain::clock::Clock::stating(date(2026, 9, 2)));
    let eats = say(&bare, &homer, "eats donuts", &[("mood", "happy")], 1, true).await;
    say(
        &bare,
        &homer,
        "is married",
        &[("spouse", "person:marge")],
        2,
        true,
    )
    .await;
    say(&bare, &homer, "is grumpy", &[("mood", "grumpy")], 3, true).await;
    say(&bare, &homer, "wears a hat", &[("hat", "blue")], 3, false).await;
    say(
        &bare,
        &marge,
        "keeps the house",
        &[("hair", "blue")],
        1,
        true,
    )
    .await;
    let mut connection = pool.acquire().await.expect("a connection");
    for statement in [
        "CREATE TEMPORARY TABLE parity_rewrite AS SELECT * FROM fact_write WHERE content = 'keeps the house'",
        "UPDATE parity_rewrite SET ordinal = 2, content = 'keeps the house tidy'",
        "INSERT INTO fact_write SELECT * FROM parity_rewrite",
        "DROP TEMPORARY TABLE parity_rewrite",
        "UPDATE fact SET content = 'keeps the house tidy' WHERE content = 'keeps the house'",
    ] {
        sqlx::query(statement)
            .execute(&mut *connection)
            .await
            .expect("the historical rewrite");
    }
    drop(connection);
    bare.seed_capture(NewFact {
        provenance: Provenance::Testimony,
        edge: Some(Edge::new(EdgeShape::Connection, homer.clone())),
        refs: vec![homer.clone()],
        derived_from: Some(eats.address()),
        ..NewFact::about(marge.clone(), "is married to Homer", date(2026, 9, 3))
    })
    .await
    .expect("the historical pointers")
    .written()
    .expect("the claim lands");
    say(&bare, &bart, "skates", &[("mood", "mischievous")], 1, true).await;
    say(&bare, &bart, "stops skating", &[("mood", "")], 4, true).await;
    sqlx::query("UPDATE field_write SET value = NULL WHERE fact_id IN (SELECT id FROM fact WHERE content = 'stops skating') AND entity IN (SELECT badge FROM entity WHERE id = 'person:bart') AND `key` = 'mood'")
        .execute(&pool).await.expect("the historical removal");
    say(
        &bare,
        &lisa,
        "plays the saxophone",
        &[("instrument", "saxophone")],
        1,
        true,
    )
    .await;
    say(&bare, &nelson, "teases", &[("mood", "smug")], 1, true).await;
    say(&bare, &krusty, "hosts a show", &[("show", "late")], 1, true).await;
    bare.seed_merge(
        &lisa,
        &bart,
        Some("filed twice"),
        date(2026, 9, 3),
        &EntityId("bot:sigma".into()),
        Some("run-a"),
    )
    .await
    .expect("the historical merge");
    let renamed = EntityId("person:ralph".into());
    let key: String = sqlx::query_scalar("SELECT badge FROM entity WHERE id = ?")
        .bind(nelson.as_str())
        .fetch_one(&pool)
        .await
        .expect("the renamed identity");
    sqlx::query("INSERT INTO entity_former_handle (former_handle, ordinal, badge, changed_at) VALUES (?, 1, ?, '2026-09-04')").bind(nelson.as_str()).bind(&key).execute(&pool).await.expect("the historical former handle");
    sqlx::query("UPDATE entity SET id = ? WHERE badge = ?")
        .bind(renamed.as_str())
        .bind(&key)
        .execute(&pool)
        .await
        .expect("the historical rename");
    sqlx::query("INSERT INTO entity_write (entity, ordinal, written_at, kind, name, source, crm, parent, boot, aliases, prose, badge) SELECT id, 1, '2026-09-04T00:00:00Z', kind, name, source, crm, parent, boot, '[]', prose, badge FROM entity WHERE badge = ?").bind(&key).execute(&pool).await.expect("the renamed snapshot");
    sqlx::query("UPDATE entity SET archived_reason = 'off the air', archived_at = '2026-09-04T00:00:00Z' WHERE id = ?").bind(krusty.as_str()).execute(&pool).await.expect("the historical archive");
    let read = bare.import_rows().await.expect("the raw row reader");
    assert!(read.findings.is_empty(), "{:?}", read.findings);
    let handles = read
        .rows
        .entities
        .iter()
        .map(|row| (row.key.0.clone(), EntityId(row.handle.clone())))
        .collect();
    legacy::import_claims_now(&pool).await;
    let memory = TestStore::over_begun_log(&pool, Arc::new(bare.journaled())).await;
    Written {
        memory,
        rows: read.rows,
        standing: vec![homer, marge, bart, renamed, krusty],
        handles,
    }
}

impl Written {
    fn key(&self, handle: &EntityId) -> ObjectId {
        ObjectId(
            self.handles
                .iter()
                .find(|(_, held)| *held == handle)
                .expect("the stored identity")
                .0
                .clone(),
        )
    }

    fn expected(
        &self,
        handle: &EntityId,
    ) -> (FieldAges, BTreeMap<String, FieldBacking>, KeyTrails) {
        // This oracle folds the raw row reader's inputs. It never reads State,
        // decodes log events, or calls the importing transformation.
        let key = self.key(handle);
        // **The things folded into this one, through however many merges**: a merge leaves the
        // field writes of the thing it folded keyed under it, and they are the survivor's.
        let mut members = std::collections::BTreeSet::from([key.clone()]);
        while let Some(folded) = self
            .rows
            .entities
            .iter()
            .find(|row| {
                !members.contains(&row.key)
                    && row
                        .merged_into
                        .as_ref()
                        .is_some_and(|into| members.contains(into))
            })
            .map(|row| row.key.clone())
        {
            members.insert(folded);
        }
        let mut writes = self
            .rows
            .field_writes
            .iter()
            .filter(|row| members.contains(&row.entity))
            .collect::<Vec<_>>();
        writes.sort_by_key(|row| row.ordinal);
        let mut reaching = Vec::new();
        let mut trails = KeyTrails::default();
        let mut held = BTreeMap::new();
        let mut newest = self
            .rows
            .entity_writes
            .iter()
            .filter(|row| row.thing == key)
            .filter_map(|row| row.written_at)
            .max();
        for fact in self.rows.facts.iter().filter(|fact| fact.home == key) {
            newest = newest.max(
                fact.writes
                    .iter()
                    .filter_map(|write| write.written_at)
                    .max(),
            );
        }
        for row in writes {
            let fact = self
                .rows
                .facts
                .iter()
                .find(|fact| fact.home == row.fact_home && fact.local == row.fact_local)
                .expect("the carrying claim row");
            let mut value = match &row.write {
                FieldValue::Set(value) => Some(value.clone()),
                _ => None,
            };
            if let Some(value) = &mut value {
                for (key, handle) in &self.handles {
                    *value = value.replace(&format!("@#{key}"), handle.as_str());
                }
            }
            // **A claim a merge moved is known by the id the merge gave it under the survivor**,
            // which the merge's own rows say; the claim row itself is found by the id it had.
            let local = FactId(
                self.rows
                    .merges
                    .iter()
                    .filter(|merge| merge.folded == row.fact_home)
                    .find_map(|merge| {
                        merge
                            .claims
                            .iter()
                            .find(|(was, _)| *was == row.fact_local)
                            .map(|(_, now)| now.clone())
                    })
                    .unwrap_or_else(|| row.fact_local.clone()),
            );
            if value.is_some() {
                held.insert((local.clone(), row.key.0.clone()), row.class);
            } else {
                held.remove(&(local.clone(), row.key.0.clone()));
            }
            newest = newest.max(row.written_at);
            if !reaches_the_thing(row.class) {
                trails.record_writes.push(RecordFieldWrite {
                    fact: local,
                    key: row.key.0.clone(),
                    ordinal: row.ordinal,
                    value,
                    written_at: row.written_at,
                });
                continue;
            }
            let origin = row
                .fact_write_ordinal
                .and_then(|ordinal| fact.writes.iter().find(|write| write.ordinal == ordinal));
            let writer = origin.and_then(|write| write.bot.clone()).map(|bot| {
                jojobot_domain::actor::Actor::Bot(
                    self.handles.get(bot.as_str()).cloned().unwrap_or(bot),
                )
            });
            let run = origin.and_then(|write| write.run.clone());
            reaching.push(KeyWrite {
                key: row.key.0.clone(),
                ordinal: row.ordinal,
                value: value.clone(),
                removed: value.is_none(),
                fact: local.clone(),
                status: fact.head.status,
                provenance: fact.head.provenance,
                standing: fact.head.standing,
                note: fact.head.details.clone(),
                recorded_by: fact.head.app.clone(),
                writer: writer.clone(),
                run: run.clone(),
                written_at: row.written_at,
            });
            trails
                .history
                .entry(row.key.0.clone())
                .or_default()
                .push(FieldWrite {
                    written_at: row.written_at,
                    value,
                    fact: FactAddress::new(self.handles[&key.0].clone(), local),
                    recorded_at: fact.head.recorded_at,
                    status: fact.head.status,
                    provenance: fact.head.provenance,
                    standing: fact.head.standing,
                    note: fact.head.details.clone(),
                    recorded_by: fact.head.app.clone(),
                    writer,
                    run,
                });
        }
        for ((fact, key), class) in held {
            if !reaches_the_thing(class) {
                trails.kept_off.entry(fact).or_default().insert(key);
            }
        }
        trails
            .record_writes
            .sort_by(|a, b| (&a.key, a.ordinal).cmp(&(&b.key, b.ordinal)));
        let declared = self
            .rows
            .type_writes
            .iter()
            .map(|row| row.declaration.clone())
            .collect::<Vec<_>>();
        (
            FieldAges {
                newest,
                keys: folded_ages(&reaching, &declared),
            },
            folded_backing(&reaching, &declared),
            trails,
        )
    }
}

#[tokio::test]
async fn the_state_gives_the_ages_the_store_gives() {
    // Sabotage: omit one imported field moment; the independent stored-write
    // fold must differ even when live Reads and cold State agree with each other.
    let world = written("parity_ages").await;
    for handle in &world.standing {
        let stored = world.expected(handle).0;
        assert!(
            !stored.keys.is_empty(),
            "{handle}: the store holds the moment of at least one key"
        );
        let served = world
            .memory
            .reads
            .field_ages(handle)
            .await
            .expect("the imported ages");
        assert_eq!(
            served.keys, stored.keys,
            "{handle}: the moment each key's value was taken in"
        );
        assert_eq!(
            served.newest, stored.newest,
            "{handle}: the newest write of any kind"
        );
    }
}

#[tokio::test]
async fn the_state_gives_the_backing_the_store_gives() {
    // Sabotage: use an older claim's backing at import; the raw-row oracle
    // must identify the retained newest value's actual carrying claim.
    let world = written("parity_backing").await;
    for handle in &world.standing {
        let stored = world.expected(handle).1;
        assert!(
            !stored.is_empty(),
            "{handle}: the store names who backs at least one key"
        );
        assert_eq!(
            world
                .memory
                .reads
                .backing(handle)
                .await
                .expect("the imported backing"),
            stored,
            "{handle}: who backs each key"
        );
    }
}

#[tokio::test]
async fn the_state_gives_the_key_trails_the_store_gives() {
    // Sabotage: drop record-only writes or the merged instrument trail at
    // import; full structured equality and the nonempty controls must fail.
    let world = written("parity_trails").await;
    for handle in &world.standing {
        let stored = world.expected(handle).2;
        let served = world
            .memory
            .reads
            .key_trails(handle)
            .await
            .expect("the imported trails");
        assert_eq!(served, stored, "{handle}: the writes of each key");
        if handle.as_str() == "person:bart" {
            assert!(
                stored.history.contains_key("instrument"),
                "the history of Bart carries the key the merged Lisa wrote"
            );
        }
        if handle.as_str() == "person:homer" {
            assert!(
                !stored.record_writes.is_empty(),
                "a key stays on its record"
            );
            assert!(!stored.kept_off.is_empty(), "a key is kept off the thing");
        }
    }
}
