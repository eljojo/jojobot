//! **The import reader keeps every row of a real store, and leaves what it
//! cannot place as a finding.** A store written through the port in every shape
//! the import names (a rename, a merge, an archive, a claim rewritten, a key that
//! points at another thing, a declaration) is read once. Each table's row count
//! must equal the store's (counting shared entity writes once), the rows must map
//! through the import with no error, and the legacy shapes an older build left
//! must read as they were stored.

use std::collections::BTreeSet;

use jiff::civil::date;
use jojobot_adapters::dolt::memory::DoltMemory;
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::testing::shared_database;
use jojobot_domain::log::ObjectId;
use jojobot_domain::log::claims::FieldValue;
use jojobot_domain::log::claims::State;
use jojobot_domain::log::claims::import;
use jojobot_domain::memory::WriteClass;
use jojobot_domain::memory::types::{DeclaredType, Field, ValueType};
use jojobot_domain::memory::{
    Edge, EdgeShape, EntityId, EntityPatch, FactAddress, Guarded, Memory, NewEntity, NewFact,
    Override, Provenance, guard,
};

async fn thing(pool: &sqlx::MySqlPool, handle: &str, name: &str) -> EntityId {
    let id = EntityId(handle.to_string());
    jojobot_adapters::testing::legacy::seed_entity_rows(
        pool,
        NewEntity::new(id.clone(), name, "fixture"),
    )
    .await
    .expect("legacy entity rows");
    id
}

async fn current_thing(memory: &dyn Memory, handle: &str, name: &str) -> EntityId {
    let id = EntityId(handle.to_string());
    let new = NewEntity::new(id.clone(), name, "fixture");
    match memory.add_entity(new.clone()).await.expect("add") {
        // Things of one family share words, and the guard asks to be told apart.
        Guarded::Blocked {
            attempted,
            candidates,
        } => {
            memory
                .add_entity(NewEntity {
                    override_token: Some(guard::override_token(&attempted, &candidates)),
                    override_reason: Some("a fixture of the same family".into()),
                    ..new
                })
                .await
                .expect("add again")
                .written()
                .expect("not blocked twice");
        }
        other => {
            other.written().expect("written");
        }
    }
    id
}

fn claim(about: &EntityId, what: &str, fields: &[(&str, &str)], day: i8) -> NewFact {
    let mut fact = NewFact::about(about.clone(), what, date(2026, 9, day));
    fact.provenance = Provenance::Inference;
    fact.fields = fields
        .iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect();
    fact.sets = fact.fields.keys().cloned().collect();
    fact
}

/// A claim planted as rows on a store no writer has opened.
async fn say_rows(
    memory: &DoltMemory,
    about: &EntityId,
    what: &str,
    fields: &[(&str, &str)],
    day: i8,
) -> FactAddress {
    memory
        .seed_capture(claim(about, what, fields, day))
        .await
        .expect("seeded")
        .written()
        .expect("not blocked")
        .address()
}

async fn stored(pool: &sqlx::MySqlPool, table: &str) -> i64 {
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT COUNT(*) FROM {table}")))
        .fetch_one(pool)
        .await
        .expect("a count")
}

/// **A row of the one table the import refuses is read with its claim and refused by
/// name.** The current writer emits no event metadata, so the row is the shape an older
/// build left: a key and a value for one claim. The reader keeps it, and the import
/// names it and never drops it.
#[tokio::test]
async fn a_metadata_row_is_read_with_its_claim_and_the_import_refuses_it_by_name() {
    let pool = shared_database("importmetadata")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let memory = DoltMemory::open(pool.clone());
    jojobot_domain::memory::kinds::seed(&memory)
        .await
        .expect("the kinds are seeded");
    let homer = thing(&pool, "person:homer", "Homer").await;
    say_rows(&memory, &homer, "eats donuts", &[("mood", "happy")], 1).await;
    sqlx::query(
        "INSERT INTO fact_event_metadata (fact_home, fact_id, `key`, value) \
         SELECT entity, id, 'kind', 'note' FROM fact WHERE content = 'eats donuts'",
    )
    .execute(&pool)
    .await
    .expect("a metadata row");

    let read = memory.import_rows().await.expect("the reader reads");
    assert!(
        read.findings.is_empty(),
        "the row is placed: {:?}",
        read.findings
    );
    assert_eq!(read.rows.metadata.len(), 1, "{:?}", read.rows.metadata);
    let row = &read.rows.metadata[0];
    assert_eq!((row.key.as_str(), row.value.as_str()), ("kind", "note"));
    assert_eq!(stored(&pool, "fact_event_metadata").await, 1);
    assert!(
        matches!(
            import::import(&read.rows),
            Err(import::ImportError::MetadataHeld { ref key, .. }) if key == "kind"
        ),
        "the import refuses the row by name"
    );
}

#[tokio::test]
async fn a_shared_stored_row_keeps_both_former_owners_histories() {
    let pool = shared_database("sharedwrite")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let memory = DoltMemory::open(pool.clone());
    jojobot_domain::memory::kinds::seed(&memory)
        .await
        .expect("the kinds are seeded");

    // These rows predate snapshots. Later writes reuse their handles and append
    // new ordinals; the old rows cannot identify which wearer wrote them.
    for (handle, at) in [
        ("person:bart", "2026-01-01T00:00:00Z"),
        ("person:nelson", "2026-01-02T00:00:00Z"),
        ("person:marge", "2026-01-03T00:00:00Z"),
    ] {
        sqlx::query("INSERT INTO entity_write (entity, ordinal, written_at) VALUES (?, 1, ?)")
            .bind(handle)
            .bind(at)
            .execute(&pool)
            .await
            .expect("a legacy write");
    }
    // The rows above are the importer's input, so the writer is the importing one: a
    // fresh log would skip the orphan `entity_write` rows without a word.
    let writer = jojobot_adapters::testing::legacy::writer_over(&pool).await;
    for (from, old_name, to) in [
        ("person:bart", "Bart", "person:homer"),
        ("person:bart", "Bart", "person:lisa"),
        ("person:nelson", "Nelson", "person:ralph"),
    ] {
        let before = current_thing(&writer, from, old_name).await;
        let after = EntityId(to.into());
        let rename = |token: Option<String>| {
            let (memory, before, after) = (&writer, &before, &after);
            async move {
                memory
                    .rename_entity(
                        before,
                        after,
                        None,
                        date(2026, 9, 4),
                        Override::new(
                            token.as_deref(),
                            token.as_ref().map(|_| "a fixture of one family"),
                        ),
                        None,
                    )
                    .await
                    .expect("the rename answers")
            }
        };
        match rename(None).await {
            Guarded::Blocked {
                attempted,
                candidates,
            } => {
                rename(Some(guard::override_token(&attempted, &candidates)))
                    .await
                    .written()
                    .expect("the rename lands");
            }
            other => {
                other.written().expect("the rename lands");
            }
        }
    }
    for (handle, name) in [("person:bart", "Bart"), ("person:marge", "Marge")] {
        current_thing(&writer, handle, name).await;
    }

    let read = memory.import_rows().await.expect("the reader reads");
    let events = import::import(&read.rows).expect("the rows map to events");
    let state = State::replay(&events);
    for (handle, name, legacy, owns_legacy) in [
        ("person:homer", "Bart", "2026-01-01T00:00:00Z", true),
        ("person:lisa", "Bart", "2026-01-01T00:00:00Z", true),
        ("person:bart", "Bart", "2026-01-01T00:00:00Z", false),
        ("person:ralph", "Nelson", "2026-01-02T00:00:00Z", true),
        ("person:marge", "Marge", "2026-01-03T00:00:00Z", true),
    ] {
        let legacy = legacy.parse::<jiff::Timestamp>().expect("a moment");
        let history = memory
            .entity_history(&EntityId(handle.into()))
            .await
            .expect("history");
        assert_eq!(
            history
                .iter()
                .any(|write| write.written_at == Some(legacy) && write.snapshot.is_none()),
            owns_legacy,
            "{handle}: the old history's ownership is pinned independently"
        );
        assert!(
            history.iter().any(|write| write
                .snapshot
                .as_ref()
                .is_some_and(|snapshot| snapshot.name == name)),
            "{handle}: its stamped snapshot is also present"
        );
        let badge: String = sqlx::query_scalar("SELECT badge FROM entity WHERE id = ?")
            .bind(handle)
            .fetch_one(&pool)
            .await
            .expect("the current badge");
        let expected: Vec<_> = history
            .iter()
            .map(|write| {
                (
                    write.written_at,
                    write.session.clone(),
                    write
                        .snapshot
                        .as_ref()
                        .map(|snapshot| snapshot.name.clone()),
                )
            })
            .collect();
        let actual: Vec<_> = state
            .observed_writes(&ObjectId(badge))
            .iter()
            .map(|write| {
                (
                    write.source_time,
                    write.run.as_ref().map(|run| run.0.clone()),
                    write
                        .snapshot
                        .as_ref()
                        .map(|snapshot| snapshot.name.clone()),
                )
            })
            .collect();
        assert_eq!(
            actual, expected,
            "{handle}: import keeps every owned version"
        );
    }
    assert_eq!(
        read.findings
            .iter()
            .map(|finding| (finding.table, finding.row.as_str()))
            .collect::<Vec<_>>(),
        vec![("entity_write", "person:bart#1")]
    );
    let writes = &read.rows.entity_writes;
    let physical: BTreeSet<_> = writes
        .iter()
        .map(|write| (&write.filed_under, write.ordinal))
        .collect();
    let attributed: BTreeSet<_> = writes
        .iter()
        .map(|write| (&write.thing, &write.filed_under, write.ordinal))
        .collect();
    assert_eq!(physical.len() as i64, stored(&pool, "entity_write").await);
    assert_eq!(attributed.len(), writes.len(), "each owner gets a row once");
    assert_eq!(
        writes.len(),
        physical.len() + 1,
        "only the shared row fans out"
    );
}

#[tokio::test]
async fn every_stored_row_is_read_and_the_legacy_shapes_read_as_stored() {
    let pool = shared_database("importrows")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    jojobot_domain::memory::kinds::seed(&DoltMemory::open(pool.clone()))
        .await
        .expect("the kinds are seeded");

    let homer = thing(&pool, "person:homer", "Homer").await;
    let marge = thing(&pool, "person:marge", "Marge").await;
    let bart = thing(&pool, "person:bart", "Bart").await;
    let lisa = thing(&pool, "person:lisa", "Lisa").await;
    let nelson = thing(&pool, "person:nelson", "Nelson").await;
    let krusty = thing(&pool, "person:krusty", "Krusty").await;

    // The entity writes pass through a writer. The claims are planted as rows, as a
    // deployed build wrote them: no store route writes them any more.
    let (memory, store) = jojobot_adapters::testing::legacy::through_a_writer(&pool).await;

    let eats = say_rows(&store, &homer, "eats donuts", &[("mood", "happy")], 1).await;
    // A key whose value names another thing writes a link.
    say_rows(
        &store,
        &homer,
        "is married",
        &[("spouse", "person:marge")],
        2,
    )
    .await;
    // A claim rewritten has two writes.
    say_rows(&store, &marge, "keeps the house", &[("hair", "blue")], 1).await;
    // A rewritten claim has a second write: the first, copied under the next ordinal
    // with the new content, and the claim's head row says the same.
    let mut conn = pool.acquire().await.expect("a connection");
    for statement in [
        "CREATE TEMPORARY TABLE rewrite_copy AS SELECT * FROM fact_write WHERE content = 'keeps the house'",
        "UPDATE rewrite_copy SET ordinal = 2, content = 'keeps the house tidy'",
        "INSERT INTO fact_write SELECT * FROM rewrite_copy",
        "DROP TEMPORARY TABLE rewrite_copy",
        "UPDATE fact SET content = 'keeps the house tidy' WHERE content = 'keeps the house'",
    ] {
        sqlx::query(statement)
            .execute(&mut *conn)
            .await
            .expect("the second write is planted");
    }
    drop(conn);
    // A claim with an edge, a reference and a lineage.
    let mut fact = NewFact::about(marge.clone(), "is married to Homer", date(2026, 9, 3));
    fact.provenance = Provenance::Testimony;
    fact.edge = Some(Edge::new(EdgeShape::Connection, homer.clone()));
    fact.derived_from = Some(eats);
    fact.refs = vec![homer.clone()];
    store
        .seed_capture(fact)
        .await
        .expect("seeded")
        .written()
        .expect("not blocked");
    say_rows(&store, &bart, "skates", &[("mood", "mischievous")], 1).await;
    say_rows(
        &store,
        &lisa,
        "plays the saxophone",
        &[("instrument", "saxophone")],
        1,
    )
    .await;
    say_rows(&store, &krusty, "hosts a show", &[], 1).await;
    // **An alias, so the table the count below compares is not empty**, written as the
    // port writes one.
    memory
        .update_entity(
            &homer,
            EntityPatch {
                aliases: Some(vec!["Homie".to_string()]),
                ..Default::default()
            },
        )
        .await
        .expect("the alias is written");

    // A merge: Lisa is folded into Bart.
    store
        .seed_merge(
            &lisa,
            &bart,
            Some("filed twice"),
            date(2026, 9, 3),
            &EntityId("bot:sigma".into()),
            Some("run-a"),
        )
        .await
        .expect("the fold lands");
    // A rename: Nelson now wears another handle.
    let renamed = EntityId("person:ralph".into());
    let rename = |token: Option<String>| {
        let (memory, nelson, renamed) = (&memory, &nelson, &renamed);
        async move {
            memory
                .rename_entity(
                    nelson,
                    renamed,
                    None,
                    date(2026, 9, 4),
                    Override::new(
                        token.as_deref(),
                        token.as_ref().map(|_| "a fixture of one family"),
                    ),
                    None,
                )
                .await
                .expect("the rename answers")
        }
    };
    if let Guarded::Blocked {
        attempted,
        candidates,
    } = rename(None).await
    {
        rename(Some(guard::override_token(&attempted, &candidates)))
            .await
            .written()
            .expect("the rename lands");
    }
    memory
        .archive_entity(&krusty, "off the air", None)
        .await
        .expect("the archive lands");
    // A declaration, whose account `type_write` keeps.
    memory
        .declare_type(
            DeclaredType::new("sketch", vec![Field::new("mood", ValueType::Text)]),
            None,
        )
        .await
        .expect("the declaration lands");

    // Claims and later changes went through the writer; the checks read the store itself.
    let memory = store;
    let read = memory.import_rows().await.expect("the reader reads");
    assert!(
        read.findings.is_empty(),
        "a store written through the port holds nothing the reader cannot place: {:?}",
        read.findings
    );
    let rows = &read.rows;
    let attributed: BTreeSet<_> = rows
        .entity_writes
        .iter()
        .map(|row| (&row.thing, &row.filed_under, row.ordinal))
        .collect();
    assert_eq!(
        attributed.len(),
        rows.entity_writes.len(),
        "each owner gets a row once"
    );

    // ── every table's count equals the store's ─────────────────────────────
    let counts = [
        ("entity", rows.entities.len() as i64),
        (
            "entity_alias",
            rows.entities
                .iter()
                .map(|row| row.aliases.len() as i64)
                .sum(),
        ),
        ("entity_former_handle", rows.former_handles.len() as i64),
        (
            "entity_write",
            rows.entity_writes
                .iter()
                .map(|row| (&row.filed_under, row.ordinal))
                .collect::<BTreeSet<_>>()
                .len() as i64,
        ),
        ("fact", rows.facts.len() as i64),
        (
            "fact_write",
            rows.facts.iter().map(|row| row.writes.len() as i64).sum(),
        ),
        ("field_write", rows.field_writes.len() as i64),
        (
            "field_link",
            rows.field_writes
                .iter()
                .map(|row| row.targets.len() as i64)
                .sum(),
        ),
        (
            "merge_event",
            rows.merges
                .iter()
                .map(|row| 1 + row.claims.len() as i64)
                .sum(),
        ),
        ("type_write", rows.type_writes.len() as i64),
        ("fact_event_metadata", rows.metadata.len() as i64),
    ];
    for (table, read_count) in counts {
        assert_eq!(
            read_count,
            stored(&pool, table).await,
            "{table}: no stored row is lost"
        );
    }
    for table in [
        "entity",
        "entity_alias",
        "fact",
        "fact_write",
        "entity_write",
        "field_write",
        "field_link",
        "merge_event",
        "type_write",
    ] {
        assert!(
            stored(&pool, table).await > 0,
            "the store must hold {table} rows"
        );
    }
    // **What was written is what is read**, so a reader that kept the right number of
    // rows with the wrong content fails too.
    assert!(
        rows.entities
            .iter()
            .any(|row| row.handle == "person:homer" && row.aliases == ["Homie"]),
        "the alias is read with its thing: {:?}",
        rows.entities
            .iter()
            .map(|row| (&row.handle, &row.aliases))
            .collect::<Vec<_>>()
    );
    // **Event metadata is unwritten in production**: the import refuses a row that holds
    // one, by name. A store written through the port holds none, so its count of 0 is
    // the store's and not an unguarded table; the next case reads a row of it.
    assert_eq!(stored(&pool, "fact_event_metadata").await, 0);
    import::import(rows).expect("the rows map through the import with no error");

    // ── what the counts cannot see: a fold, a declaration and a reference ──
    let key_of = |rows: &import::Rows, handle: &str| {
        rows.entities
            .iter()
            .find(|row| row.handle == handle)
            .unwrap_or_else(|| panic!("{handle} is read"))
            .key
            .clone()
    };
    let lisa_row = rows
        .entities
        .iter()
        .find(|row| row.handle == "person:lisa")
        .expect("the folded thing is read");
    assert_eq!(
        lisa_row.merged_into,
        Some(key_of(rows, "person:bart")),
        "a folded thing is read as redirected to its survivor's key"
    );
    let sketch = rows
        .type_writes
        .iter()
        .find(|row| row.declaration.name == "sketch")
        .expect("the declaration is read");
    assert_eq!(
        sketch.declaration.fields,
        vec![Field::new("mood", ValueType::Text)],
        "a declared key keeps what it holds"
    );
    let married = |rows: &import::Rows| {
        rows.facts
            .iter()
            .find(|row| row.head.content == "is married to Homer")
            .expect("the claim with a reference is read")
            .head
            .clone()
    };
    assert_eq!(married(rows).refs, vec![key_of(rows, "person:homer")]);

    // ── a rename keeps the permanent key, and the old handle points at it ──
    let ralph = rows
        .entities
        .iter()
        .find(|row| row.handle == "person:ralph")
        .expect("the renamed thing is read under its new handle");
    let badge = ralph
        .badge
        .clone()
        .expect("a thing made through the port has a badge");
    assert_eq!(ralph.key.0, badge, "the key is the badge, not the handle");
    assert!(
        rows.former_handles
            .iter()
            .any(|row| row.former == "person:nelson" && row.object.0 == badge),
        "the handle it left points at the same key"
    );

    // ── a claim rewritten keeps both writes, in the stored order ───────────
    let rewritten = rows
        .facts
        .iter()
        .find(|row| row.head.content == "keeps the house tidy")
        .expect("the rewritten claim is read");
    assert_eq!(
        rewritten
            .writes
            .iter()
            .map(|write| write.ordinal)
            .collect::<Vec<_>>(),
        [1, 2]
    );
    assert_eq!(rewritten.writes[0].claim.content, "keeps the house");

    // ── the legacy shapes an older build left, as they were stored ─────────
    // A version with no name holds no snapshot, and a stamp nobody can read is no
    // moment. Filed under a handle somebody wears, it is that thing's first write.
    sqlx::query(
        "INSERT INTO entity_write (entity, ordinal, written_at) VALUES ('person:homer', 99, 'unreadable')",
    )
    .execute(&pool)
    .await
    .expect("an old version row");
    // A row filed under a handle nobody ever held is the write of a thing removed by
    // hand: skipped, and the handle named.
    sqlx::query(
        "INSERT INTO entity_write (entity, ordinal, written_at) VALUES ('person:milhouse', 1, '2026-01-01T00:00:00Z')",
    )
    .execute(&pool)
    .await
    .expect("an orphan version row");
    // A row filed under a handle somebody wears, naming a thing that is none of the
    // wearer's, is read by no history: a finding, because the reader never picks one.
    sqlx::query(
        "INSERT INTO entity_write (entity, ordinal, written_at, badge) VALUES ('person:bart', 98, '2026-01-01T00:00:00Z', 'badge-of-nobody')",
    )
    .execute(&pool)
    .await
    .expect("a version row of nobody's history");
    // A claim last written before its write kept references holds NULL there, and
    // the reference it holds now is in the table the store's reads take it from.
    sqlx::query(
        "UPDATE fact_write SET refs = NULL, stands_for = NULL WHERE content = 'is married to Homer'",
    )
    .execute(&pool)
    .await
    .expect("an old write");
    // A fold made before merge events were kept has a forwarding row and no event.
    // One forwards to a handle one thing wore, and one to a handle nothing ever wore.
    // A third forwards to a handle a thing left on a rename and a new thing wears now,
    // which the text alone cannot place: Nelson left person:nelson for person:ralph, and
    // another thing has taken it.
    sqlx::query(
        "INSERT INTO entity (id, kind, name, source, boot, prose) \
         VALUES ('person:nelson', 'person', 'Another', 'fixture', 'on-demand', '')",
    )
    .execute(&pool)
    .await
    .expect("a new wearer of a freed handle");
    for (id, forwards_to) in [
        ("person:apu", "person:bart"),
        ("person:moe", "person:maggie"),
        ("person:smithers", "person:nelson"),
    ] {
        sqlx::query(
            "INSERT INTO entity (id, kind, name, source, boot, prose, merged_into) \
             VALUES (?, 'person', 'Folded', 'fixture', 'on-demand', '', ?)",
        )
        .bind(id)
        .bind(forwards_to)
        .execute(&pool)
        .await
        .expect("an old fold");
    }
    // A key written with no value is a clear, and its class is the one stored.
    sqlx::query(
        "INSERT INTO field_write (entity, `key`, ordinal, value, fact_id, write_class) \
         SELECT badge, 'mood', 50, NULL, 'f1', 'sets' FROM entity WHERE id = 'person:homer'",
    )
    .execute(&pool)
    .await
    .expect("a cleared key");
    let read = memory.import_rows().await.expect("the reader reads again");
    let cleared = read
        .rows
        .field_writes
        .iter()
        .find(|row| row.ordinal == 50)
        .expect("the cleared key is read");
    assert_eq!(cleared.write, FieldValue::Clear);
    assert_eq!(cleared.class, WriteClass::Sets);
    let homer_key = read
        .rows
        .entities
        .iter()
        .find(|row| row.handle == "person:homer")
        .expect("homer is read");
    let old = read
        .rows
        .entity_writes
        .iter()
        .find(|row| row.ordinal == 99)
        .expect("the old version row is read");
    assert_eq!(
        (old.thing.clone(), old.snapshot.is_none(), old.written_at),
        (homer_key.key.clone(), true, None)
    );
    assert_eq!(
        homer_key.taken_in, None,
        "a thing whose first write nobody stamped has no first moment, never a later one"
    );
    let marge_row = read
        .rows
        .entities
        .iter()
        .find(|row| row.handle == "person:marge")
        .expect("marge is read");
    assert!(
        marge_row.taken_in.is_some(),
        "a stamped first write is the first moment"
    );
    assert_eq!(
        married(&read.rows).refs,
        vec![key_of(&read.rows, "person:homer")],
        "a head keeps the references it holds now, whatever its newest write kept"
    );
    let forwarded = |handle: &str| {
        read.rows
            .entities
            .iter()
            .find(|row| row.handle == handle)
            .and_then(|row| row.merged_into.clone())
    };
    assert_eq!(
        forwarded("person:apu"),
        Some(key_of(&read.rows, "person:bart")),
        "a forward is placed on the thing that wore the handle"
    );
    assert_eq!(
        forwarded("person:moe"),
        Some(jojobot_domain::log::ObjectId("person:maggie".into())),
        "a forward to a handle nothing wore keeps its spelling"
    );
    let mut tables: Vec<(&str, &str)> = read
        .findings
        .iter()
        .map(|one| (one.table, one.row.as_str()))
        .collect();
    tables.sort_unstable();
    assert_eq!(
        tables,
        [
            ("entity", "person:moe"),
            ("entity", "person:smithers"),
            ("entity_write", "person:bart#98")
        ],
        "a forward the owner cannot place is a finding, whoever wears the handle now: {:?}",
        read.findings
    );
    assert!(
        read.skipped_homes
            .iter()
            .any(|(home, claims)| home == "person:milhouse" && *claims == 0),
        "the handle nobody held is named as a skipped home: {:?}",
        read.skipped_homes
    );
    assert!(
        read.rows
            .entity_writes
            .iter()
            .all(|row| row.filed_under != "person:milhouse"),
        "its version row is not imported"
    );
    assert!(
        read.rows
            .entity_writes
            .iter()
            .any(|row| row.filed_under == "person:bart" && row.ordinal == 98),
        "a row under a live handle keeps its stored spelling beside its finding"
    );
}

/// **A key write whose claim no row holds is skipped and named**, and the rows
/// left map through the import. The write stays in the store: the reader leaves it
/// out of the rows and names it apart from the findings, so a boot goes on. **Paired**: the
/// write of a claim that is held is read with it.
#[tokio::test]
async fn a_key_write_whose_claim_no_row_holds_is_skipped_and_named() {
    let pool = shared_database("orphanwrite")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let memory = DoltMemory::open(pool.clone());
    jojobot_domain::memory::kinds::seed(&memory)
        .await
        .expect("the kinds are seeded");
    let homer = thing(&pool, "person:homer", "Homer").await;
    say_rows(&memory, &homer, "eats donuts", &[("mood", "happy")], 1).await;
    let badge: String = sqlx::query_scalar("SELECT badge FROM entity WHERE id = ?")
        .bind(homer.as_str())
        .fetch_one(&pool)
        .await
        .expect("the thing wears a badge");
    sqlx::query(
        "INSERT INTO field_write (entity, `key`, ordinal, value, fact_id, written_at, write_class)
         VALUES (?, 'mood', 9, 'wary', 'f99', '2026-10-09T09:00:00Z', 'sets')",
    )
    .bind(&badge)
    .execute(&pool)
    .await
    .expect("the write lands");

    let read = memory.import_rows().await.expect("the reader reads");
    assert!(
        read.findings.is_empty(),
        "an orphan is no finding, which would refuse the boot: {:?}",
        read.findings
    );
    assert_eq!(
        read.skipped_key_writes,
        [format!("{badge}/mood#9")],
        "the orphan is named, and nothing else is"
    );
    assert!(
        read.rows.field_writes.iter().all(|w| w.fact_local != "f99"),
        "the write is left out of the rows"
    );
    assert!(
        read.rows.field_writes.iter().any(|w| w.fact_local == "f1"),
        "the write of a held claim is read"
    );
    import::import(&read.rows).expect("the rows left map through the import");
}

/// A legacy write names its run by the public sid, and that run still names
/// its bot when the write has no bot column. Reused sids follow the same
/// active/newest/lowest-id rule as the store's key-history read.
#[tokio::test]
async fn an_imported_write_keeps_the_bot_behind_its_public_run_name() {
    use jojobot_domain::actor::Actor;
    use jojobot_domain::log::RunId;
    use jojobot_domain::log::claims::{ClaimEvent, State};

    let pool = shared_database("importwriter").await.expect("a database");
    migrate::run(&pool).await.expect("the schema");
    let memory = DoltMemory::open(pool.clone());
    jojobot_domain::memory::kinds::seed(&memory)
        .await
        .expect("the kinds");
    let homer = thing(&pool, "person:homer", "Homer").await;

    for (id, sid, bot, state, day) in [
        ("run-alpha", "run-a", "bot:beta", "active", 1),
        ("run-beta", "run-a", "bot:gamma", "wrapped", 2),
        ("run-gamma", "run-b", "bot:beta", "wrapped", 1),
        ("run-delta", "run-b", "bot:gamma", "wrapped", 2),
        ("run-epsilon", "run-c", "bot:beta", "wrapped", 1),
        ("run-zeta", "run-c", "bot:gamma", "wrapped", 1),
    ] {
        sqlx::query(
            "INSERT INTO session (id, sid, bot, focus, started_at, state) VALUES (?, ?, ?, 'the plan', ?, ?)",
        )
        .bind(id)
        .bind(sid)
        .bind(bot)
        .bind(format!("2026-09-{day:02}T00:00:00Z"))
        .bind(state)
        .execute(&pool)
        .await
        .expect("the legacy run row");
    }
    let cases = [
        ("alpha", Some("run-a"), None, Some("bot:beta")),
        ("beta", Some("run-b"), None, Some("bot:gamma")),
        ("gamma", Some("run-c"), None, Some("bot:beta")),
        ("delta", Some("run-a"), Some("bot:gamma"), Some("bot:gamma")),
        ("epsilon", Some("run-missing"), None, None),
        ("zeta", None, None, None),
    ];
    let mut addresses = Vec::new();
    for (key, run, bot, _) in cases {
        let address = say_rows(&memory, &homer, key, &[(key, "kept")], 1).await;
        sqlx::query(
            "UPDATE fact_write w JOIN entity e ON e.badge = w.entity \
             SET w.session = ?, w.bot = ? WHERE e.id = ? AND w.fact_id = ?",
        )
        .bind(run)
        .bind(bot)
        .bind(homer.as_str())
        .bind(address.local.as_str())
        .execute(&pool)
        .await
        .expect("the write keeps the legacy attribution");
        addresses.push(address);
    }

    let read = memory.import_rows().await.expect("the reader");
    assert!(read.findings.is_empty(), "{:?}", read.findings);
    let home = read
        .rows
        .entities
        .iter()
        .find(|row| row.handle == homer.as_str())
        .expect("Homer is read")
        .key
        .clone();
    let events = import::import(&read.rows).expect("the rows import");
    let state = State::replay(&events);
    for ((key, run, _, expected), address) in cases.into_iter().zip(addresses) {
        let expected = expected.map(|bot| Actor::Bot(EntityId(bot.into())));
        let run = run.map(|run| RunId(run.into()));
        let record = state
            .record(&import::record_id(&home, address.local.as_str()))
            .expect("the imported claim");
        assert_eq!(record.first_writer, expected, "claim {key}");
        assert_eq!(record.first_run, run, "claim {key}");
        let write = events
            .iter()
            .find(|event| {
                matches!(
                    &event.payload, ClaimEvent::FieldWritten { key: held, .. } if held.0 == key
                )
            })
            .expect("the imported key write");
        assert_eq!(write.actor, expected, "key {key}");
        assert_eq!(write.run, run, "key {key}");
        assert_eq!(
            state.fields(&home, &[]).get(key).map(String::as_str),
            Some("kept")
        );
    }
}
