//! **The shared contract, against the real store.**
//!
//! Not `#[ignore]` and not credential-gated: it needs a temporary directory
//! and the binary that is already in the toolchain, so it runs in an ordinary
//! `cargo test` and nobody has to remember it. That is what makes the
//! real-dependency gate cheap enough to have no excuse behind it.
//!
//! The contract is the specification. Nothing here restates what a session
//! does — it points the existing cases at the store and lets them say whether
//! it behaves.

use std::sync::Arc;

async fn walked_to(
    reads: &jojobot_domain::log::claims::Reads,
    from: &EntityId,
    expected: &EntityId,
) -> jojobot_domain::memory::graph::Object {
    use jojobot_domain::memory::graph;
    let walked = graph::walk(
        reads,
        &[],
        &graph::GraphQuery {
            select: graph::Selection {
                subject: Some(from.clone()),
                ..Default::default()
            },
            include: graph::Include {
                facts: true,
                prose: false,
                stood_for: false,
                counted: false,
                status: None,
            },
            follow: Some(graph::Follow::hop()),
            history: None,
            masked: Default::default(),
        },
    )
    .await
    .expect("the walk runs")
    .objects;
    walked
        .first()
        .and_then(|root| root.connected.iter().find(|c| c.entity.id == *expected))
        .cloned()
        .unwrap_or_else(|| panic!("the walk from {from} does not reach {expected}: {walked:?}"))
}

#[tokio::test]
async fn dolt_walk_reaches_a_handle_adopted_after_the_build_stopped_supplying_it() {
    // Sabotage: leave an incoming imported edge attached to a handle spelling
    // rather than the adopted identity; the walk after rename must fail.
    let pool = shared_database("adoptthenwalk")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    let outlived = EntityId("view:contract-outlived".into());
    let drawing = EntityId("thing:contract-stored-holder".into());
    jojobot_adapters::testing::legacy::seed_entity_rows(
        &pool,
        NewEntity::new(drawing.clone(), "Drawing", "contract-fixture"),
    )
    .await
    .expect("the historical entity");
    let bare = DoltMemory::open(pool.clone())
        .knowing(Provisions::new(vec![supplied_view(&outlived, "Outlived")]));
    bare.seed_capture(memory::state(NewFact {
        fields: [("answer".to_string(), "kept".to_string())].into(),
        ..NewFact::about(outlived.clone(), "written while shipped", date(2026, 10, 8))
    }))
    .await
    .expect("capture ok")
    .written()
    .expect("a write on a supplied record lands");
    bare.seed_capture(NewFact {
        edge: Some(Edge::new(EdgeShape::About, outlived.clone())),
        ..NewFact::about(drawing.clone(), "points at the view", date(2026, 10, 8))
    })
    .await
    .expect("capture ok")
    .written()
    .expect("an edge at a supplied record lands");
    bare.record_supplied_handles(&[])
        .await
        .expect("the historical supplied handles");
    let filed: Vec<String> =
        sqlx::query_scalar("SELECT edge_object FROM fact WHERE edge_object IS NOT NULL")
            .fetch_all(&pool)
            .await
            .expect("the edge row reads");
    assert_eq!(
        filed,
        vec![outlived.as_str().to_string()],
        "the fixture does not hold the shape the deployed build filed"
    );
    jojobot_adapters::testing::legacy::import_claims_now(&pool).await;
    let upgraded =
        TestStore::over_begun_log(&pool, Arc::new(DoltMemory::open(pool.clone()).journaled()))
            .await;
    assert_eq!(
        upgraded
            .reads
            .at(|state| state.resolve(outlived.as_str()).cloned())
            .expect("the identity reads"),
        Some(jojobot_domain::log::claims::import::adopted_identity(
            outlived.as_str()
        ))
    );
    let reached = walked_to(&upgraded.reads, &drawing, &outlived).await;
    assert!(
        reached
            .facts
            .iter()
            .any(|fact| fact.content.contains("written while shipped")),
        "the adopted thing does not carry the operator's write: {reached:?}"
    );
    assert_eq!(
        reached.fields.get("answer").map(String::as_str),
        Some("kept")
    );
    let succeeded = EntityId("view:contract-succeeded".into());
    upgraded
        .writes
        .rename_entity(
            &outlived,
            &succeeded,
            None,
            date(2026, 10, 9),
            jojobot_domain::memory::Override::none(),
            None,
        )
        .await
        .expect("rename_entity ok")
        .written()
        .expect("nothing collides with it");
    walked_to(&upgraded.reads, &drawing, &succeeded).await;
}

#[tokio::test]
async fn dolt_gives_a_row_to_a_handle_whose_writes_outlived_its_record() {
    // Sabotage: adopt every colon-bearing orphan, or fail to adopt a retired
    // supplied handle; the positive and exclusion identity sets must differ.
    let pool = shared_database("adoptretired")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    let retired = EntityId("view:contract-retired".into());
    let still_supplied = EntityId("view:contract-shipped".into());
    let listed = EntityId("view:contract-listed".into());
    let never_supplied = EntityId("view:contract-never".into());
    let stored = EntityId("thing:contract-moved-first".into());
    let former = EntityId("thing:contract-moved-second".into());
    jojobot_adapters::testing::legacy::seed_entity_rows(
        &pool,
        NewEntity::new(stored.clone(), "Stored", "contract-fixture"),
    )
    .await
    .expect("the historical entity");
    let key = badge_of(&pool, stored.as_str()).await;
    sqlx::query("INSERT INTO entity_former_handle (former_handle, badge, changed_at, ordinal) VALUES (?, ?, '2026-10-01', 1)")
        .bind(former.as_str()).bind(&key).execute(&pool).await.expect("the former handle lands");
    file_a_claim_under(&pool, former.as_str(), "filed under an old handle", "old").await;
    let shipped_both = Provisions::new(vec![
        supplied_view(&retired, "Retired"),
        supplied_view(&still_supplied, "Shipped"),
    ]);
    let bare = DoltMemory::open(pool.clone()).knowing(shipped_both);
    for (subject, content) in [
        (&retired, "written while shipped"),
        (&still_supplied, "on a shipped view"),
    ] {
        bare.seed_capture(memory::state(NewFact {
            fields: [("answer".to_string(), "kept".to_string())].into(),
            ..NewFact::about(subject.clone(), content, date(2026, 10, 8))
        }))
        .await
        .expect("capture ok")
        .written()
        .expect("a historical write on a supplied record");
    }
    file_a_claim_under(&pool, "bare0k", "under a key that names no handle", "y").await;
    file_a_claim_under(
        &pool,
        "zzzz:contract-nokind",
        "under a kind nobody declares",
        "x",
    )
    .await;
    file_a_claim_under(&pool, listed.as_str(), "under a handle on the list", "z").await;
    file_a_claim_under(
        &pool,
        never_supplied.as_str(),
        "under a handle nobody supplied",
        "w",
    )
    .await;
    bare.record_supplied_handles(&[listed.clone(), EntityId("zzzz:contract-nokind".into())])
        .await
        .expect("the historical supplied handles");
    let supplied = Provisions::new(vec![supplied_view(&still_supplied, "Shipped")]);
    jojobot_adapters::testing::legacy::import_claims_supplying(&pool, &supplied).await;
    let memory = TestStore::over_begun_log(
        &pool,
        Arc::new(
            DoltMemory::open(pool.clone())
                .knowing(supplied.clone())
                .journaled(),
        ),
    )
    .await;
    let adopted = memory
        .reads
        .at(|state| {
            [listed.clone(), retired.clone()]
                .into_iter()
                .filter(|id| {
                    state.resolve(id.as_str())
                        == Some(&jojobot_domain::log::claims::import::adopted_identity(
                            id.as_str(),
                        ))
                })
                .collect::<Vec<_>>()
        })
        .expect("the adopted identities read");
    assert_eq!(
        adopted,
        vec![listed.clone(), retired.clone()],
        "only a handle a build once supplied is adopted, whether it recorded the handle itself or listed it"
    );
    let entities = memory
        .reads
        .list_entities(None)
        .await
        .expect("the entities read");
    let adopted_entity = entities
        .iter()
        .find(|entity| entity.id == retired)
        .expect("the adopted handle exists");
    assert_eq!(
        (
            adopted_entity.kind.as_token(),
            adopted_entity.name.as_str(),
            adopted_entity.source.as_str()
        ),
        ("view", "contract-retired", "jojobot")
    );
    let claims = memory.reads.recall(&retired).await.expect("recall reads");
    assert!(
        claims
            .iter()
            .any(|fact| fact.content.contains("written while shipped")),
        "the claim reads back: {claims:?}"
    );
    assert_eq!(
        memory
            .reads
            .fields(&retired)
            .await
            .expect("fields read")
            .get("answer")
            .map(String::as_str),
        Some("kept")
    );
    for id in [
        &former,
        &never_supplied,
        &EntityId("zzzz:contract-nokind".into()),
        &EntityId("bare0k".into()),
        &still_supplied,
    ] {
        let is_adopted = memory
            .reads
            .at(|state| {
                state.resolve(id.as_str())
                    == Some(&jojobot_domain::log::claims::import::adopted_identity(
                        id.as_str(),
                    ))
            })
            .expect("the exclusion reads");
        assert!(
            !is_adopted,
            "a former handle, never-supplied handle, unknown kind, bare badge or still-supplied record is not adopted: {id}"
        );
    }
    assert_eq!(
        memory
            .reads
            .fields(&still_supplied)
            .await
            .expect("the supplied work reads")
            .get("answer")
            .map(String::as_str),
        Some("kept")
    );
    let before = jojobot_adapters::testing::claims_events(&pool).await;
    let again = jojobot_adapters::claims_import::import_claims_once(
        &memory.writer(),
        &pool,
        &supplied,
        jiff::Timestamp::now(),
    )
    .await
    .expect("the import runs again");
    assert!(
        matches!(
            again,
            jojobot_adapters::claims_import::Imported::AlreadyDone
        ),
        "a second call has nothing left to adopt: {again:?}"
    );
    assert_eq!(
        jojobot_adapters::testing::claims_events(&pool).await,
        before
    );
}

async fn file_a_claim_under(pool: &sqlx::MySqlPool, key: &str, content: &str, field: &str) {
    sqlx::query(
        "INSERT INTO fact (entity, id, content, details, provenance, standing, status,
                           recorded_at, edge_shape, edge_object, event_kind, derived_from,
                           derived_from_id, inserted_at, stale_after, happened_at,
                           happened_through)
         VALUES (?, 'f1', ?, NULL, 'testimony', 'settled', 'active',
                 '2026-10-08', NULL, NULL, NULL, NULL, NULL, '2026-10-08T14:02:10Z', NULL,
                 NULL, NULL)",
    )
    .bind(key)
    .bind(content)
    .execute(pool)
    .await
    .expect("the record lands");
    sqlx::query(
        "INSERT INTO fact_write (entity, fact_id, ordinal, content, details, provenance,
                                standing, status, recorded_at, edge_shape, edge_object,
                                derived_from, derived_from_id, inserted_at, stale_after,
                                written_at, happened_at, happened_through, session)
         VALUES (?, 'f1', 1, ?, NULL, 'testimony', 'settled', 'active',
                 '2026-10-08', NULL, NULL, NULL, NULL, '2026-10-08T14:02:10Z', NULL,
                 '2026-10-08T14:02:10Z', NULL, NULL, NULL)",
    )
    .bind(key)
    .bind(content)
    .execute(pool)
    .await
    .expect("the record's first write lands");
    sqlx::query(
        "INSERT INTO field_write (entity, `key`, ordinal, value, fact_id)
         VALUES (?, ?, 1, 'kept', 'f1')",
    )
    .bind(key)
    .bind(field)
    .execute(pool)
    .await
    .expect("the field lands");
}

/// A view record the build supplies, as `views.rs` ships one.
fn supplied_view(id: &EntityId, name: &str) -> Provision {
    Provision::record(
        jojobot_domain::memory::Entity {
            folded_names: Vec::new(),
            id: id.clone(),
            kind: jojobot_domain::memory::EntityKind::VIEW,
            name: name.into(),
            aliases: Vec::new(),
            source: "jojobot".into(),
            crm: None,
            parent: None,
            boot: Default::default(),
            merged_into: None,
            badge: None,
            archived: None,
        },
        std::collections::BTreeMap::from([("selects".to_string(), "rhythm".to_string())]),
    )
}

async fn stale_link_rows(
    label: &str,
    renamed: bool,
    finished: bool,
) -> (
    sqlx::MySqlPool,
    TestStore,
    EntityId,
    EntityId,
    EntityId,
    EntityId,
) {
    let pool = shared_database(label).await.expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let [
        alpha,
        beta,
        gamma,
        bystander,
        declared_holder,
        marked_holder,
        steady_holder,
    ] = [
        "thing:contract-moved-first",
        "thing:contract-moved-second",
        "thing:contract-moved-third",
        "thing:contract-moved-fourth",
        "person:homer",
        "person:marge",
        "person:lisa",
    ]
    .map(|id| EntityId(id.into()));
    for (id, name) in [
        (&alpha, "Alpha"),
        (&beta, "Beta"),
        (&bystander, "Bystander"),
        (&declared_holder, "Homer"),
        (&marked_holder, "Marge"),
        (&steady_holder, "Lisa"),
    ] {
        jojobot_adapters::testing::legacy::seed_entity_rows(
            &pool,
            NewEntity::new(id.clone(), name, "contract-fixture"),
        )
        .await
        .expect("the historical entity");
    }
    if !renamed {
        jojobot_adapters::testing::legacy::seed_entity_rows(
            &pool,
            NewEntity::new(gamma.clone(), "Gamma", "contract-fixture"),
        )
        .await
        .expect("the historical survivor");
    }
    jojobot_adapters::testing::legacy::seed_kind_row(
        &pool,
        "contract-forwarded",
        jojobot_domain::memory::types::Origin::Declared,
        &[Field::required("forwarded_points_at", ValueType::Reference)],
    )
    .await
    .expect("the historical declaration");
    sqlx::query("UPDATE entity_write SET written_at = '2026-09-01T00:00:00Z'")
        .execute(&pool)
        .await
        .expect("the creation moments");
    let bare = DoltMemory::open(pool.clone())
        .on_clock(jojobot_domain::clock::Clock::stating(date(2026, 9, 2)));
    for (holder, key, target) in [
        (&declared_holder, "forwarded_points_at", &beta),
        (&marked_holder, "forwarded_note_link", &beta),
        (&steady_holder, "forwarded_points_at", &bystander),
    ] {
        bare.seed_capture(memory::state(NewFact {
            fields: [(key.to_string(), target.to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(holder.clone(), "points at a thing", date(2026, 9, 1))
        }))
        .await
        .expect("the historical claim")
        .written()
        .expect("the claim lands");
    }
    bare.seed_merge(
        &beta,
        &alpha,
        None,
        date(2026, 9, 2),
        &EntityId("bot:sigma".into()),
        None,
    )
    .await
    .expect("the first historical fold");
    if renamed {
        let key = badge_of(&pool, alpha.as_str()).await;
        sqlx::query("INSERT INTO entity_former_handle (former_handle, ordinal, badge, changed_at) VALUES (?, 1, ?, '2026-09-03T00:00:00Z')")
            .bind(alpha.as_str()).bind(&key).execute(&pool).await.expect("the historical former handle");
        sqlx::query("UPDATE entity SET id = ? WHERE badge = ?")
            .bind(gamma.as_str())
            .bind(&key)
            .execute(&pool)
            .await
            .expect("the historical rename");
        sqlx::query("INSERT INTO entity_write (entity, ordinal, written_at, kind, name, source, crm, parent, boot, aliases, prose, badge) SELECT id, 1, '2026-09-03T00:00:00Z', kind, name, source, crm, parent, boot, '[]', prose, badge FROM entity WHERE badge = ?")
            .bind(&key).execute(&pool).await.expect("the renamed snapshot");
        sqlx::query("UPDATE entity SET merged_into = ? WHERE id = ?")
            .bind(alpha.as_str())
            .bind(beta.as_str())
            .execute(&pool)
            .await
            .expect("the stale forward");
    } else {
        bare.seed_merge(
            &alpha,
            &gamma,
            None,
            date(2026, 9, 3),
            &EntityId("bot:sigma".into()),
            None,
        )
        .await
        .expect("the second historical fold");
    }
    let beta_key = badge_of(&pool, beta.as_str()).await;
    for (holder, key) in [
        (&declared_holder, "forwarded_points_at"),
        (&marked_holder, "forwarded_note_link"),
    ] {
        let holder_key = badge_of(&pool, holder.as_str()).await;
        sqlx::query("UPDATE field_write SET value = ? WHERE entity = ? AND `key` = ?")
            .bind(format!("@#{beta_key}"))
            .bind(&holder_key)
            .bind(key)
            .execute(&pool)
            .await
            .expect("the stale historical value");
        sqlx::query("DELETE FROM field_link WHERE entity = ? AND `key` = ?")
            .bind(&holder_key)
            .bind(key)
            .execute(&pool)
            .await
            .expect("the historical links");
        sqlx::query("INSERT INTO field_link (entity, `key`, ordinal, target) VALUES (?, ?, 1, ?)")
            .bind(&holder_key)
            .bind(key)
            .bind(&beta_key)
            .execute(&pool)
            .await
            .expect("the stale historical link");
    }
    if finished {
        sqlx::query("INSERT INTO store_pass (name, finished_at) VALUES ('field links on forwarding rows', '2026-10-01')")
            .execute(&pool).await.expect("the deployed build's mark");
    }
    jojobot_adapters::testing::legacy::import_claims_now(&pool).await;
    let memory = TestStore::over_begun_log(&pool, Arc::new(bare.journaled())).await;
    (
        pool,
        memory,
        declared_holder,
        marked_holder,
        steady_holder,
        bystander,
    )
}

#[tokio::test]
async fn dolt_repoints_links_an_older_fold_left_on_a_forwarding_row() {
    // Sabotage: retain the folded target while importing stale marked fields;
    // both declared and undeclared survivor assertions must fail.
    let (_pool, memory, declared_holder, marked_holder, steady_holder, bystander) =
        stale_link_rows("forwarded_links", false, false).await;
    let gamma = EntityId("thing:contract-moved-third".into());
    assert_eq!(
        memory
            .reads
            .fields(&declared_holder)
            .await
            .expect("fields read")
            .get("forwarded_points_at"),
        Some(&gamma.to_string()),
        "a declared reference is followed to the end of the chain"
    );
    assert_eq!(
        memory
            .reads
            .fields(&marked_holder)
            .await
            .expect("fields read")
            .get("forwarded_note_link"),
        Some(&gamma.to_string()),
        "so is a handle under a key nobody declared"
    );
    assert_eq!(
        memory
            .reads
            .fields(&steady_holder)
            .await
            .expect("fields read")
            .get("forwarded_points_at"),
        Some(&bystander.to_string()),
        "a link at some other thing did not move"
    );
}

#[tokio::test]
async fn dolt_repoints_links_an_older_fold_left_when_the_survivor_was_renamed() {
    // Sabotage: skip former-handle resolution on an imported forwarding row;
    // the public field must then miss the renamed survivor.
    let (_pool, memory, _, holder, _, _) = stale_link_rows("forwarded_renamed", true, false).await;
    let third = EntityId("thing:contract-moved-third".into());
    assert_eq!(
        memory
            .reads
            .fields(&holder)
            .await
            .expect("fields read")
            .get("forwarded_note_link"),
        Some(&third.to_string()),
        "the link follows the survivor to the handle it wears now"
    );
}

#[tokio::test]
async fn dolt_repairs_a_link_the_deployed_pass_skipped_and_marked_finished() {
    // Sabotage: trust the deployed finished marker instead of importing the
    // actual stale link; the survivor assertion must fail.
    let (_pool, memory, _, holder, _, _) = stale_link_rows("forwarded_finished", true, true).await;
    let third = EntityId("thing:contract-moved-third".into());
    assert_eq!(
        memory
            .reads
            .fields(&holder)
            .await
            .expect("fields read")
            .get("forwarded_note_link"),
        Some(&third.to_string()),
        "the link follows the survivor to the handle it wears now"
    );
}

#[tokio::test]
async fn an_update_fact_hit_answers_with_no_full_listing_and_a_miss_still_gets_candidates() {
    // Sabotage: return an empty candidate list for this verb's missing home;
    // the nonempty repair-offer assertion must fail.
    let pool = shared_database("memory")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;

    let memory = TestStore::open(&pool).await;
    let gamma = EntityId::person("person:gamma");
    let delta = EntityId::person("person:delta");
    for (who, called) in [(&gamma, "Gamma"), (&delta, "Delta")] {
        memory
            .writes
            .add_entity(NewEntity::new(who.clone(), called, "user-named"))
            .await
            .expect("add ok")
            .written()
            .expect("not blocked");
    }
    let claim = memory
        .writes
        .capture(NewFact::about(gamma.clone(), "seeded", date(2026, 9, 1)))
        .await
        .expect("capture ok")
        .written()
        .expect("not blocked");
    let caller = EntityId("bot:sigma".into());

    // A content edit: the handle exists and nothing else is named.
    memory
        .writes
        .update_fact(
            &claim.address(),
            FactPatch {
                content: Some("seeded again".into()),
                provenance: Some(Provenance::Inference),
                ..Default::default()
            },
            &caller,
        )
        .await
        .expect("update_fact ok")
        .written()
        .expect("not blocked");

    // An edit attaching an edge to an object that exists.
    memory
        .writes
        .update_fact(
            &claim.address(),
            FactPatch {
                edge: Some(Edge {
                    shape: EdgeShape::Connection,
                    object: delta.clone(),
                }),
                ..Default::default()
            },
            &caller,
        )
        .await
        .expect("update_fact ok")
        .written()
        .expect("an edge at an existing object is not blocked");

    // An edge at an object that does not exist is still blocked, with the
    // near candidates, and that is what builds the listing.
    let blocked = memory
        .writes
        .update_fact(
            &claim.address(),
            FactPatch {
                edge: Some(Edge {
                    shape: EdgeShape::Connection,
                    object: EntityId::person("person:gama"),
                }),
                ..Default::default()
            },
            &caller,
        )
        .await
        .expect("update_fact ok");
    match blocked {
        jojobot_domain::memory::Guarded::Blocked { candidates, .. } => assert!(
            !candidates.is_empty(),
            "a near-miss edge object must still come back with candidates"
        ),
        _ => panic!("an edge at a missing object must be blocked"),
    }

    // A claim on a handle nobody holds is an entity miss with candidates.
    let err = memory
        .writes
        .update_fact(
            &FactAddress::new(EntityId::person("person:gama"), claim.id.clone()),
            FactPatch {
                content: Some("nothing".into()),
                provenance: Some(Provenance::Inference),
                ..Default::default()
            },
            &caller,
        )
        .await
        .expect_err("an unwritten handle must not resolve");
    match err {
        MemoryError::UnknownEntity { nearest, .. } => assert!(
            !nearest.is_empty(),
            "a near-miss handle must still come back with candidates"
        ),
        other => panic!("expected UnknownEntity, got {other:?}"),
    }
}

#[tokio::test]
async fn an_update_fact_naming_a_source_or_a_mark_builds_no_listing_until_a_name_misses() {
    // Sabotage: return an empty candidate list for this verb's missing home;
    // the nonempty repair-offer assertion must fail.
    let pool = shared_database("memory")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;

    let memory = TestStore::open(&pool).await;
    let gamma = EntityId::person("person:gamma");
    let delta = EntityId::person("person:delta");
    for (who, called) in [(&gamma, "Gamma"), (&delta, "Delta")] {
        memory
            .writes
            .add_entity(NewEntity::new(who.clone(), called, "user-named"))
            .await
            .expect("add ok")
            .written()
            .expect("not blocked");
    }
    let mut claims = Vec::new();
    for (about, words) in [
        (&gamma, "edited"),
        (&delta, "cited"),
        (&delta, "also cited"),
    ] {
        claims.push(
            memory
                .writes
                .capture(NewFact::about(about.clone(), words, date(2026, 9, 1)))
                .await
                .expect("capture ok")
                .written()
                .expect("not blocked"),
        );
    }
    let (edited, source, second_source) = (&claims[0], &claims[1], &claims[2]);
    let caller = EntityId("bot:sigma".into());

    // A source that exists.
    let sourced = memory
        .writes
        .update_fact(
            &edited.address(),
            FactPatch {
                derived_from: Some(source.address()),
                ..Default::default()
            },
            &caller,
        )
        .await
        .expect("update_fact ok")
        .written()
        .expect("a source that exists is not blocked");
    assert_eq!(sourced.derived_from, Some(source.address()));

    // A mark naming claims that exist.
    let marked = memory
        .writes
        .update_fact(
            &edited.address(),
            FactPatch {
                stands_for: Some(vec![source.address(), second_source.address()]),
                ..Default::default()
            },
            &caller,
        )
        .await
        .expect("update_fact ok")
        .written()
        .expect("a mark at claims that exist is not blocked");
    assert_eq!(
        marked.stands_for,
        vec![source.address(), second_source.address()]
    );

    // A source on an entity nobody holds is still refused with candidates,
    // and that is what builds the listing.
    let nowhere = FactAddress::new(EntityId::person("person:gama"), source.id.clone());
    let err = memory
        .writes
        .update_fact(
            &edited.address(),
            FactPatch {
                derived_from: Some(nowhere.clone()),
                ..Default::default()
            },
            &caller,
        )
        .await
        .expect_err("a source on an unwritten entity must not resolve");
    match err {
        MemoryError::UnknownEntity { nearest, .. } => assert!(
            !nearest.is_empty(),
            "a near-miss source entity must still come back with candidates"
        ),
        other => panic!("expected UnknownEntity, got {other:?}"),
    }

    // The same for a mark.
    let err = memory
        .writes
        .update_fact(
            &edited.address(),
            FactPatch {
                stands_for: Some(vec![nowhere]),
                ..Default::default()
            },
            &caller,
        )
        .await
        .expect_err("a mark at an unwritten entity must not resolve");
    match err {
        MemoryError::UnknownEntity { nearest, .. } => assert!(
            !nearest.is_empty(),
            "a near-miss marked entity must still come back with candidates"
        ),
        other => panic!("expected UnknownEntity, got {other:?}"),
    }
}

#[tokio::test]
async fn a_retract_hit_answers_with_no_full_listing_and_both_misses_still_build_the_listing() {
    // Sabotage: return an empty candidate list for this verb's missing home;
    // the nonempty repair-offer assertion must fail.
    let (memory, _reads, gamma) = a_memory_with_gamma().await;
    let claim = memory
        .writes
        .capture(NewFact::about(gamma.clone(), "seeded", date(2026, 9, 1)))
        .await
        .expect("capture ok")
        .written()
        .expect("not blocked");

    memory
        .writes
        .retract(
            &FactAddress::new(gamma.clone(), claim.id.clone()),
            Some("no longer true"),
            date(2026, 9, 8),
            &EntityId("bot:sigma".into()),
            None,
        )
        .await
        .expect("retract ok");

    // First miss branch: the handle itself does not resolve.
    let err = memory
        .writes
        .retract(
            &FactAddress::new(EntityId::person("person:gama"), claim.id.clone()),
            None,
            date(2026, 9, 8),
            &EntityId("bot:sigma".into()),
            None,
        )
        .await
        .expect_err("an unwritten near-miss handle must not resolve");
    match err {
        MemoryError::UnknownEntity { nearest, .. } => {
            assert!(
                !nearest.is_empty(),
                "a near-miss must still come back with candidates"
            )
        }
        other => panic!("expected UnknownEntity, got {other:?}"),
    }

    // Second miss branch: the handle resolves, the fact id does not (and is
    // no longer active besides, having just been retracted above).
    let err = memory
        .writes
        .retract(
            &FactAddress::new(gamma.clone(), jojobot_domain::memory::FactId("f99".into())),
            None,
            date(2026, 9, 8),
            &EntityId("bot:sigma".into()),
            None,
        )
        .await
        .expect_err("an address with no fact must not resolve");
    assert!(
        matches!(err, MemoryError::UnknownFact { .. }),
        "expected UnknownFact, got {err:?}"
    );
}
use std::sync::atomic::{AtomicUsize, Ordering};

#[path = "support/state_links.rs"]
mod state_links;

use jiff::civil::date;
use jojobot_adapters::dolt::Dolt;
use jojobot_adapters::dolt::mailboxes::DoltMailboxes;
use jojobot_adapters::dolt::memory::DoltMemory;
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::dolt::sessions::DoltSessions;
use jojobot_adapters::fold::Folded;
use jojobot_adapters::search::{IndexedMemory, Retrieval};
use jojobot_adapters::teaching_log::LoggedTeachings;
use jojobot_adapters::testing::TestStore;
use jojobot_adapters::testing::{Scratch, booted, free_port, migrated_database, shared_database};
use jojobot_adapters::writer::Writer;
use jojobot_adapters::writer_log::WriterLog;
use jojobot_domain::mailbox::testing::contract as mailboxes;
use jojobot_domain::mailbox::{
    MailboxError, MailboxName, Mailboxes, NewMessage, OwnerIndex, OwnerLookup,
};
use jojobot_domain::memory::owned::{Provision, Provisions};
use jojobot_domain::memory::search::{Hit, Search, SearchQuery};
use jojobot_domain::memory::testing::contract as memory;
use jojobot_domain::memory::types::{DeclaredType, Field, ValueType};
use jojobot_domain::memory::{
    Edge, EdgeShape, EntityId, EntityPatch, FactAddress, FactPatch, FormerHandle, Memory,
    MemoryError, NewEntity, NewFact, Provenance, Receipt, Standing,
};
use jojobot_domain::session::testing::contract as sessions;
use jojobot_domain::session::{NewEntry, NewSession, SessionError, SessionState, Sessions, Sid};
use jojobot_domain::teaching::testing::contract as teachings;

/// **The fold image over a store whose claims are imported**, filled and ready to read. The
/// cases that run a contract through the fold start from this.
async fn folded_over(pool: &sqlx::MySqlPool) -> Folded {
    jojobot_adapters::testing::TestStore::open(pool)
        .await
        .into_folded()
}

/// **What a handle's row is stored under**, for a case that reads the
/// substrate directly. `fact`/`fact_write` key on the badge now, never the
/// handle, so a raw query against them binds this rather than the handle a
/// fixture was created with.
async fn badge_of(pool: &sqlx::MySqlPool, handle: &str) -> String {
    sqlx::query_scalar::<_, Option<String>>("SELECT badge FROM entity WHERE id = ?")
        .bind(handle)
        .fetch_one(pool)
        .await
        .expect("the entity row is readable")
        .expect("a created entity is given a badge")
}

#[tokio::test]
async fn dolt_names_the_writer_and_run_of_each_key_write() {
    let pool = shared_database("keyorigin").await.unwrap();
    booted(&pool).await;
    memory::a_keys_history_names_the_writer_and_run_with_sessions(
        &folded_over(&pool).await,
        &DoltSessions::open(pool),
    )
    .await;
}

/// **The contract's cases, each against a store of its own.**
///
/// `fresh` is synchronous and opening a store is not, so the stores are opened
/// up front and handed out one per case. The count is deliberately larger than
/// the contract, and running out is a loud failure rather than a reused store:
/// two cases sharing one store would let one case's rows satisfy another's
/// assertions, which is the failure mode this isolation exists to prevent.
#[tokio::test]
async fn dolt_satisfies_the_session_contract() {
    let scratch = Scratch::new("sessions");
    let mut store = Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store comes up");

    // **More databases than `run_all` opens**: each case takes one, and a case
    // added without raising this would run out of them. The room is the number of
    // cases and room to add a dozen more.
    const ROOM: usize = 56;
    let mut prepared = Vec::with_capacity(ROOM);
    for n in 0..ROOM {
        let pool = migrated_database(&store, &format!("case{n}"))
            .await
            .expect("a database of this case's own");
        migrate::run(&pool).await.expect("the schema");
        booted(&pool).await;
        booted(&pool).await;
        prepared.push(DoltSessions::open(pool));
    }

    let handed = AtomicUsize::new(0);
    let fresh = || {
        let n = handed.fetch_add(1, Ordering::SeqCst);
        prepared.get(n).cloned().unwrap_or_else(|| {
            panic!(
                "the contract has more cases than this suite prepared stores for \
                 ({ROOM}). Raise ROOM — never let two cases share one store, or one \
                 case's rows start satisfying another's assertions."
            )
        })
    };

    sessions::run_all(fresh).await;

    store.stop().await;
}

/// **Calls counted at the same moment are all counted, through the image the
/// server counts them in.** The image takes its write gate before the store is
/// written, so two adds to one row never run together. The store keeps its own
/// adds as well (the next case), so the gate is not what makes the total right.
/// A call that carried no session is kept under the empty key and reads back as
/// belonging to no bot.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn calls_counted_at_once_under_one_key_are_all_counted() {
    use jojobot_adapters::fold::sessions::FoldedSessions;
    use jojobot_domain::clock::Clock;
    use jojobot_domain::session::history::WriteStamp;
    use jojobot_domain::usage::{CallKey, CallOutcome};
    let pool = shared_database("counts")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    let stamp = WriteStamp::new();
    let writer = jojobot_adapters::writer::Writer::default();
    let stored = DoltSessions::open(pool).stamped_by(stamp.clone());
    let stored = Arc::new(stored.with_writer(writer.clone()));
    let sessions =
        Arc::new(FoldedSessions::new(stored.clone(), stamp, Clock::Real).with_writer(writer));
    sessions.rebuild().await.expect("the image loads");
    let key = |bot: Option<&str>| CallKey {
        bot: bot.map(|bot| jojobot_domain::memory::EntityId(bot.to_string())),
        day: "2026-09-30".parse().expect("a day"),
        verb: "recall".to_string(),
        outcome: CallOutcome::Landed,
        run: None,
    };
    let mut counting = tokio::task::JoinSet::new();
    for n in 0..24 {
        let sessions = sessions.clone();
        let key = key((n % 4 != 0).then_some("bot:gamma"));
        counting.spawn(async move { sessions.count_call(&key).await });
    }
    while let Some(done) = counting.join_next().await {
        done.expect("the task ran").expect("the count was kept");
    }
    for (what, held) in [
        ("the image", sessions.call_counts().await),
        ("the store", stored.call_counts().await),
    ] {
        let held = held.expect("the counts read");
        let of = |bot: Option<&str>| {
            held.iter()
                .filter(|entry| entry.key == key(bot))
                .map(|entry| entry.count)
                .sum::<u64>()
        };
        assert_eq!(of(Some("bot:gamma")), 18, "{what}: {held:?}");
        assert_eq!(of(None), 6, "{what}: {held:?}");
        assert_eq!(held.len(), 2, "{what}, one row per key: {held:?}");
    }
}

/// TEMPORARY(9.3.7) kept witness: W: counter bypass racer (calls).
/// **The store keeps every add itself, whoever calls it.** No write gate sits
/// above the store here: 24 calls counted at the same moment under one key are
/// 24 in the row, because the real store alone would merge concurrent adds to
/// one row by keeping one and refuse none.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn calls_counted_at_once_through_the_store_alone_are_all_counted() {
    use jojobot_domain::usage::{CallKey, CallOutcome};
    let pool = shared_database("counts_alone")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    let sessions = Arc::new(DoltSessions::open(pool));
    let key = CallKey {
        bot: Some(EntityId("bot:gamma".to_string())),
        day: "2026-09-30".parse().expect("a day"),
        verb: "recall".to_string(),
        outcome: CallOutcome::Landed,
        run: None,
    };
    let mut counting = tokio::task::JoinSet::new();
    for _ in 0..24 {
        let sessions = sessions.clone();
        let key = key.clone();
        counting.spawn(async move { sessions.count_call(&key).await });
    }
    while let Some(done) = counting.join_next().await {
        done.expect("the task ran").expect("the count was kept");
    }
    let held = sessions.call_counts().await.expect("the counts read");
    assert_eq!(held.len(), 1, "one row for the one key: {held:?}");
    assert_eq!(held[0].key, key, "{held:?}");
    assert_eq!(held[0].count, 24, "{held:?}");
}

/// TEMPORARY(9.3.7) kept witness: W: counter bypass racer (served).
/// **A served total is kept in full through the store alone.** 24 adds to one
/// run at the same moment leave the run's total and the total of its day both
/// at the sum of the 24, with no write gate above the store.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn served_added_at_once_through_the_store_alone_is_all_kept() {
    let pool = shared_database("served_alone")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let sessions = Arc::new(DoltSessions::open(pool));
    let run = sessions
        .begin(NewSession {
            bot: EntityId("bot:gamma".to_string()),
            sid: Sid("sa01".into()),
            focus: "being served".into(),
            started_at: sessions::epoch(),
            timezone: None,
            started_on: None,
            id: None,
            key_hash: None,
        })
        .await
        .expect("begin ok");
    let day = date(2026, 9, 2);
    let mut adding = tokio::task::JoinSet::new();
    for _ in 0..24 {
        let sessions = sessions.clone();
        let id = run.id.clone();
        adding.spawn(async move { sessions.add_served(&id, 10, day).await });
    }
    while let Some(done) = adding.join_next().await {
        done.expect("the task ran").expect("the add was kept");
    }
    let read = sessions.read_session(&run.id).await.expect("read ok");
    assert_eq!(read.served_chars, 240, "the run's total");
    let days = sessions.served_days().await.expect("the days read");
    assert_eq!(days.len(), 1, "one row for the one day: {days:?}");
    assert_eq!(days[0].chars, 240, "the day's total: {days:?}");
}

/// TEMPORARY(9.3.7) kept witness: W: counter bypass racer (reset).
/// **A reset racing adds through the store alone loses nothing.** Adds and resets
/// of one run are issued at the same moment, with no write gate above the store.
/// What the resets recorded, plus what the run holds afterwards, is everything
/// that was added: an add that lands between a reset's read of the total and its
/// zeroing would be in neither.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_reset_racing_adds_through_the_store_alone_loses_nothing() {
    let pool = shared_database("reset_racing")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let sessions = Arc::new(DoltSessions::open(pool));
    let run = sessions
        .begin(NewSession {
            bot: EntityId("bot:gamma".to_string()),
            sid: Sid("sa01".into()),
            focus: "being served".into(),
            started_at: sessions::epoch(),
            timezone: None,
            started_on: None,
            id: None,
            key_hash: None,
        })
        .await
        .expect("begin ok");
    let day = date(2026, 9, 2);
    let mut racing = tokio::task::JoinSet::new();
    for n in 0..60 {
        let sessions = sessions.clone();
        let id = run.id.clone();
        if n % 6 == 5 {
            racing.spawn(async move { sessions.reset_served(&id).await });
        } else {
            racing.spawn(async move { sessions.add_served(&id, 10, day).await });
        }
    }
    while let Some(done) = racing.join_next().await {
        done.expect("the task ran").expect("the write was kept");
    }
    let added = 50 * 10;
    let read = sessions.read_session(&run.id).await.expect("read ok");
    let history = sessions
        .session_history(&run.id)
        .await
        .expect("the history reads");
    let set_back: u64 = jojobot_domain::session::resets_of(&history, None)
        .iter()
        .map(|reset| reset.total)
        .sum();
    assert_eq!(
        read.served_chars + set_back,
        added,
        "the resets set back {set_back} and the run holds {}",
        read.served_chars
    );
}

/// **Every charter change is kept, in the order it was made, whoever made it.**
/// A change by another identity and then one by the bot itself leave two rows,
/// each naming who changed it and from which run. The table the reads answer
/// from still holds the change by another alone.
#[tokio::test]
async fn a_charter_changed_by_another_bot_and_then_by_the_bot_itself_leaves_two_rows() {
    let pool = shared_database("charter_writes")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let sessions = DoltSessions::open(pool.clone());
    let bart = EntityId("bot:bart".into());
    let lisa = EntityId("bot:lisa".into());
    let by_lisa = sessions::epoch() + jiff::SignedDuration::from_secs(100);
    let by_homer = sessions::epoch() + jiff::SignedDuration::from_secs(200);

    sessions
        .note_charter_change(
            &bart,
            jojobot_domain::session::CharterChange {
                by: lisa.clone(),
                at: by_lisa,
            },
            Some("run-lisa"),
        )
        .await
        .expect("another identity's change is kept");
    sessions
        .note_charter_change(
            &bart,
            jojobot_domain::session::CharterChange {
                by: bart.clone(),
                at: by_homer,
            },
            Some("run-bart"),
        )
        .await
        .expect("the bot's own change is kept");

    let rows: Vec<(String, i32, String, Option<String>, String)> = sqlx::query_as(
        "SELECT bot, ordinal, changed_by, changed_by_session, changed_at
         FROM charter_change_write ORDER BY bot, ordinal",
    )
    .fetch_all(&pool)
    .await
    .expect("the writes read");
    let moments: Vec<jiff::Timestamp> = rows
        .iter()
        .map(|row| row.4.parse().expect("a stored moment"))
        .collect();
    assert_eq!(
        rows.iter()
            .map(|(bot, ordinal, by, session, _)| (
                bot.as_str(),
                *ordinal,
                by.as_str(),
                session.as_deref()
            ))
            .collect::<Vec<_>>(),
        vec![
            ("bot:bart", 1, "bot:lisa", Some("run-lisa")),
            ("bot:bart", 2, "bot:bart", Some("run-bart")),
        ]
    );
    assert_eq!(moments, vec![by_lisa, by_homer]);
    assert_eq!(
        sessions.charter_change_of(&bart).await.expect("read ok"),
        Some(jojobot_domain::session::CharterChange {
            by: lisa,
            at: by_lisa
        }),
        "the read still answers with the change by another"
    );
}

/// **Every declaration a caller makes of a type is kept, in the order it was
/// made.** A type declared, redeclared with another key and redeclared again
/// leaves three writes, each with the keys it declared and the run that sent
/// it, while the declaration the reads answer with is the newest alone. What the
/// software ships is not kept.
#[tokio::test]
async fn a_type_declared_and_redeclared_twice_leaves_three_writes_in_order() {
    let pool = shared_database("type_writes")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let memory = jojobot_adapters::testing::TestStore::open(&pool).await;
    let keys = |names: &[&str]| -> Vec<Field> {
        names
            .iter()
            .map(|name| Field::new(name, ValueType::Text))
            .collect()
    };

    for (names, session) in [
        (&["flavor"][..], Some("run-bart")),
        (&["flavor", "glaze"][..], Some("run-lisa")),
        (&["flavor", "glaze", "sprinkles"][..], None),
    ] {
        memory
            .writes
            .declare_type(DeclaredType::new("recipe", keys(names)), session)
            .await
            .expect("a caller's declaration lands");
    }
    memory
        .writes
        .declare_type(
            DeclaredType::shipped("ledger", keys(&["balance"])),
            Some("run-bart"),
        )
        .await
        .expect("a shipped declaration lands");

    let mut rows: Vec<(String, i32, Option<String>, String, String)> = Vec::new();
    for event in jojobot_adapters::testing::claims_events(&pool).await {
        if let jojobot_domain::log::claims::ClaimEvent::TypeDeclared { declaration, .. } =
            event.payload
        {
            if declaration.origin != jojobot_domain::memory::types::Origin::Declared {
                continue;
            }
            let ordinal = rows.iter().filter(|row| row.0 == declaration.name).count() as i32 + 1;
            rows.push((
                declaration.name,
                ordinal,
                event.run.map(|run| run.0),
                event.written_at.expect("a stored moment").to_string(),
                serde_json::to_string(&declaration.fields).expect("the fields encode"),
            ));
        }
    }
    let keys_of = |fields: &str| -> Vec<String> {
        serde_json::from_str::<Vec<serde_json::Value>>(fields)
            .expect("the fields are a list")
            .iter()
            .map(|field| field["key"].as_str().expect("a key").to_string())
            .collect()
    };
    assert_eq!(
        rows.iter()
            .map(|(name, ordinal, session, _, fields)| (
                name.as_str(),
                *ordinal,
                session.as_deref(),
                keys_of(fields)
            ))
            .collect::<Vec<_>>(),
        vec![
            ("recipe", 1, Some("run-bart"), vec!["flavor".to_string()]),
            (
                "recipe",
                2,
                Some("run-lisa"),
                vec!["flavor".to_string(), "glaze".to_string()]
            ),
            (
                "recipe",
                3,
                None,
                vec![
                    "flavor".to_string(),
                    "glaze".to_string(),
                    "sprinkles".to_string()
                ]
            ),
        ],
        "the shipped type wrote nothing"
    );
    let moments: Vec<jiff::Timestamp> = rows
        .iter()
        .filter(|row| row.0 == "recipe")
        .map(|row| row.3.parse().expect("a stored moment"))
        .collect();
    assert!(
        moments.windows(2).all(|pair| pair[0] <= pair[1]),
        "the writes are stamped in the order they happened: {moments:?}"
    );
    let current = memory
        .reads
        .declared_types()
        .await
        .expect("the declarations read")
        .into_iter()
        .find(|declared| declared.name == "recipe")
        .expect("the type stands");
    assert_eq!(
        current
            .fields
            .iter()
            .map(|field| field.key.as_str())
            .collect::<Vec<_>>(),
        vec!["flavor", "glaze", "sprinkles"],
        "the declaration the reads answer with is the newest"
    );
}

/// TEMPORARY(9.3.7) kept witness: Session race (nondeterministic: harden or drop).
/// 🚨 **A conflict is not a store failure, and the caller must be told
/// which one happened — the session rail's own copy of the memory rail's
/// case.** A batch of concurrent `set_focus` calls on one session's own
/// card — the same row, every time. Dolt's own optimistic concurrency
/// rejects every commit but the racers that do not overlap it, with
/// SQLSTATE `40001`, and a rejected one must read back as
/// [`SessionError::Conflict`], never [`SessionError::Store`].
///
/// **A batch, not a single pair.** `append` inserts a fresh row per call and
/// does not reproduce this reliably even at high concurrency, because two
/// inserts with nothing in common give Dolt's optimistic concurrency
/// nothing to catch — proven empirically before this landed. `set_focus`
/// writes the one row every racer shares, and a handful of them
/// concurrently is enough to force a real commit-time collision.
///
/// **Against the real store on purpose** — see the memory rail's own case
/// for why an in-memory double cannot exercise this branch.
#[tokio::test]
async fn a_session_write_that_conflicts_with_another_is_told_apart_from_a_failed_store() {
    let pool = shared_database("session_conflict_not_a_failure")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let sessions_store = DoltSessions::open(pool);

    let bot = EntityId("bot:conflict-not-a-failure".into());
    let started = sessions::epoch();
    let session = sessions_store
        .begin(NewSession {
            bot,
            sid: Sid("cnf1".into()),
            focus: "working".into(),
            started_at: started,
            timezone: None,
            started_on: None,
            id: None,
            key_hash: None,
        })
        .await
        .expect("begin ok");

    let mut handles = Vec::new();
    for i in 0..8 {
        let racer = sessions_store.clone();
        let id = session.id.clone();
        handles.push(tokio::spawn(async move {
            racer.set_focus(&id, &format!("racer {i}")).await
        }));
    }
    let mut landed = 0;
    let mut conflicted = 0;
    for handle in handles {
        match handle.await.expect("a racer task must not panic") {
            Ok(_) => landed += 1,
            Err(SessionError::Conflict) => conflicted += 1,
            Err(other) => panic!(
                "a racer failed with something other than Conflict, which is the one shape \
                 this proves must not happen: {other:?}"
            ),
        }
    }
    assert!(landed >= 1, "at least one racer must land");
    assert!(
        conflicted >= 1,
        "this case is supposed to exercise the real conflict, and without one there is \
         nothing here for SessionError::Conflict to be proven against"
    );
}

/// 🚨 **An entity keeps its badge through every path that rewrites it, and no
/// two entities share one.**
///
/// A badge is the name a row keeps when its handle changes. It is minted here
/// rather than in the domain because it is a column, never accepted from a
/// caller and never serialised outward — so the store is the only place that
/// can say whether it survived.
///
/// **Writing an entity is a whole-row `REPLACE`**, which deletes the row before
/// inserting the new one. So preservation is not something the schema does for
/// us: every path that rewrites a row has to carry the badge across, and this
/// asserts it PER PATH rather than once, because a single case passes against a
/// build where one caller stopped going through the helper that carries it.
///
/// **Uniqueness is asserted over drawn badges rather than over the column**,
/// because the column is nullable until a backfill lands: a row written before
/// it existed carries none, and that is honestly absent rather than a value
/// shared with every other such row.
#[tokio::test]
async fn an_entity_keeps_its_badge_through_every_rewrite() {
    let pool = shared_database("badge")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    // Entity writes are decided over the claims State a writer holds.
    let memory = jojobot_adapters::testing::TestStore::open(&pool)
        .await
        .into_folded();

    let badge = |handle: &str| {
        let pool = pool.clone();
        let handle = handle.to_string();
        async move {
            sqlx::query_scalar::<_, Option<String>>("SELECT badge FROM entity WHERE id = ?")
                .bind(&handle)
                .fetch_one(&pool)
                .await
                .expect("the row is there")
        }
    };

    // ── the path that creates ───────────────────────────────────────────────
    let alpha = EntityId::person("person:contract-badge-alpha");
    memory
        .add_entity(NewEntity::new(
            alpha.clone(),
            "Badge Alpha",
            "contract-fixture",
        ))
        .await
        .expect("add_entity ok")
        .written()
        .expect("the guard waves it through");
    let minted = badge("person:contract-badge-alpha")
        .await
        .expect("a created entity is given a badge");

    // ⭐ **The receipt says what the row says.** A write that handed back a
    // record wearing no badge, or a different one, would be the answer and the
    // row disagreeing about the same thing — and the caller has only the
    // answer.
    let created = memory
        .add_entity(NewEntity::new(
            EntityId::person("person:contract-badge-gamma"),
            "Badge Gamma",
            "contract-fixture",
        ))
        .await
        .expect("add_entity ok")
        .written()
        .expect("the guard waves it through");
    assert_eq!(
        created.badge,
        badge("person:contract-badge-gamma").await,
        "the answer to a creation and the row disagree about the badge",
    );

    // ── the path that edits ─────────────────────────────────────────────────
    let renamed = memory
        .update_entity(
            &alpha,
            EntityPatch {
                name: Some("Badge Alpha, renamed".into()),
                ..Default::default()
            },
        )
        .await
        .expect("update_entity ok")
        .written()
        .expect("the guard waves it through");
    assert_eq!(
        badge("person:contract-badge-alpha").await.as_deref(),
        Some(minted.as_str()),
        "the row was rewritten and stopped being the thing anything else pointed at",
    );
    assert_eq!(
        renamed.badge.as_deref(),
        Some(minted.as_str()),
        "the answer to a rename carries a different badge from the row it renamed",
    );

    // ── the path that writes prose ──────────────────────────────────────────
    memory
        .set_prose(&alpha, "a page somebody wrote", None)
        .await
        .expect("set_prose ok");
    assert_eq!(
        badge("person:contract-badge-alpha").await.as_deref(),
        Some(minted.as_str()),
        "writing a page took the row's badge with it",
    );

    // ── and no two share one ────────────────────────────────────────────────
    let beta = EntityId::person("person:contract-badge-beta");
    memory
        .add_entity(NewEntity::new(beta, "Badge Beta", "contract-fixture"))
        .await
        .expect("add_entity ok")
        .written()
        .expect("the guard waves it through");
    let other = badge("person:contract-badge-beta")
        .await
        .expect("a created entity is given a badge");
    assert_ne!(
        minted, other,
        "two entities wear one badge, so it names neither of them",
    );
}

/// 🚨 **An alias row is its own entity's foreign key, and a rename must not
/// sever it.**
///
/// `entity_alias.entity` names the row it belongs to — the same shape
/// `fact.entity` was before the badge conversion, not an edge's object.
///
/// **Renamed through `rename_entity`, not a hand-written `UPDATE`.** The
/// row-rewrite-in-place shape this once exercised through a raw SQL
/// statement is real, but jojobot is the only writer this store ever has
/// (the operator's own word — see the search refresh's `write_summary`,
/// which now trusts exactly that to skip a re-read). A write a caller
/// cannot reach through the Memory port is not a shape search's refresh
/// has to survive any more, so the case reaches it the way a caller would.
///
/// **The consequence that matters is search, not the join alone**: a
/// nickname the index cannot resolve to the entity's current handle is a
/// nickname that finds nothing, silently. `Retrieval::search` refreshes from
/// the store before it answers, so this reaches the path a caller actually
/// uses rather than stopping at `list_entities`.
#[tokio::test]
async fn an_alias_survives_a_rename_and_a_search_still_finds_it_by_nickname() {
    let pool = shared_database("aliasrename")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;

    // The index shares the fold's writer, which holds the State it reads, as the
    // server wires it.
    let folded = Arc::new(
        jojobot_adapters::testing::TestStore::open(&pool)
            .await
            .into_folded(),
    );
    let indexed = Arc::new(
        IndexedMemory::with_writer(folded.clone(), folded.writer())
            .expect("the search index opens"),
    );
    let retrieval = Retrieval::new(indexed.index(), vec![indexed.clone()]);

    let was = EntityId::person("person:contract-alias-rename-was");
    indexed
        .add_entity(NewEntity {
            aliases: vec!["Nicky".into()],
            ..NewEntity::new(was.clone(), "Alias Rename Was", "contract-fixture")
        })
        .await
        .expect("add_entity ok")
        .written()
        .expect("the guard waves it through");

    let before = retrieval
        .search(&SearchQuery::text("Nicky"))
        .await
        .expect("search ok");
    assert!(
        before
            .iter()
            .any(|h| matches!(h, Hit::Entity { entity, .. } if entity.id == was)),
        "the nickname does not find the entity before any rename: {before:?}",
    );

    let now = EntityId("work:alias-rename-now".into());
    indexed
        .rename_entity(
            &was,
            &now,
            None,
            date(2026, 1, 1),
            jojobot_domain::memory::Override::none(),
            None,
        )
        .await
        .expect("rename_entity ok")
        .written()
        .expect("nothing collides with it");

    let entities = indexed.list_entities(None).await.expect("list_entities ok");
    let renamed = entities
        .iter()
        .find(|e| e.id == now)
        .expect("the renamed row is there");
    assert_eq!(
        renamed.aliases,
        vec!["Nicky".to_string()],
        "the alias did not follow the rename: {renamed:?}",
    );

    let after = retrieval
        .search(&SearchQuery::text("Nicky"))
        .await
        .expect("search ok");
    assert!(
        after
            .iter()
            .any(|h| matches!(h, Hit::Entity { entity, .. } if entity.id == now)),
        "the nickname does not find the renamed entity: {after:?}",
    );
}

/// 🚨 **An entry written before the closing mark existed reads as not
/// closing.** The row is inserted the way an older build wrote it, without the
/// column, so the store's default is what answers; a run whose entries are all
/// from before the mark has no closing entry, and the reader keeps its last entry
/// as its story.
#[tokio::test]
async fn a_journal_entry_written_before_the_closing_mark_reads_as_not_closing() {
    let pool = shared_database("journal_entry_before_the_closing_mark")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let sessions_store = DoltSessions::open(pool.clone());
    let session = sessions_store
        .begin(NewSession {
            bot: EntityId("bot:conflict-not-a-failure".into()),
            sid: Sid("cnf2".into()),
            focus: "a run from before".into(),
            started_at: sessions::epoch(),
            timezone: None,
            started_on: None,
            id: None,
            key_hash: None,
        })
        .await
        .expect("begin ok");
    sqlx::query(
        "INSERT INTO journal_entry (session, id, ordinal, at, text, touched, beat, happened_on, \
         closing_focus) VALUES (?, 'legacy-1', 1, '2026-01-01T00:00:00Z', 'the story it ended on', \
         NULL, NULL, NULL, NULL)",
    )
    .bind(session.id.as_str())
    .execute(&pool)
    .await
    .expect("a row the way an older build wrote it");

    let read = sessions_store
        .read_session(&session.id)
        .await
        .expect("the run reads");
    assert_eq!(read.entries.len(), 1, "the legacy entry is on the run");
    assert!(!read.entries[0].closing, "it reads as not closing");
    assert!(
        read.closing_entry().is_none(),
        "so the run has no closing entry"
    );
}

/// **The same database through a pool that gives up on a connection sooner.**
/// A case that proves a store that is gone reads as unreachable waits for the
/// pool's acquire window to run out before the adapter says so, and the window a
/// pool is given by default is thirty seconds. This pool has a window of its own,
/// made from the connect options of the one it is given; the window of no other
/// pool changes, and the case asserts what it asserted.
async fn gives_up_within(pool: &sqlx::MySqlPool, within: std::time::Duration) -> sqlx::MySqlPool {
    sqlx::mysql::MySqlPoolOptions::new()
        .max_connections(4)
        .acquire_timeout(within)
        .connect_with((*pool.connect_options()).clone())
        .await
        .expect("a pool with a window of its own")
}

/// 🚨 **The session rail tells a write the store refused from a store that
/// cannot be reached**, as the memory rail does: a unique index the store
/// enforces, two runs begun on the same words, and then a store that is gone.
#[tokio::test]
async fn a_refused_session_write_is_not_reported_as_an_unreachable_store() {
    // **A server of its own**: the case stops it before the last read, and a shared server
    // cannot be stopped.
    let scratch = Scratch::new("session-refused-write");
    let mut store = Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store comes up");
    let pool = migrated_database(&store, "session_refused_write")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let pool = gives_up_within(&pool, std::time::Duration::from_secs(5)).await;
    booted(&pool).await;
    let sessions_store = DoltSessions::open(pool.clone());
    sqlx::query("ALTER TABLE session ADD UNIQUE INDEX one_focus (focus(100))")
        .execute(&pool)
        .await
        .expect("the store takes a unique index");

    let bot = EntityId("bot:conflict-not-a-failure".into());
    let begin = |sid: &str| NewSession {
        bot: bot.clone(),
        sid: Sid(sid.into()),
        focus: "the same words".into(),
        started_at: sessions::epoch(),
        timezone: None,
        started_on: None,
        id: None,
        key_hash: None,
    };
    sessions_store
        .begin(begin("rfs1"))
        .await
        .expect("the first run begins");

    let refused = sessions_store.begin(begin("rfs2")).await;
    match &refused {
        Err(SessionError::Store(said)) => {
            panic!("a write the store refused came back as the words for an outage: {said:?}")
        }
        other => assert!(
            matches!(other, Err(SessionError::Refused(_))),
            "a write the store refused came back as something else: {other:?}"
        ),
    }

    store.stop().await;
    let gone = sessions_store.sessions_of(&bot).await;
    assert!(
        matches!(gone, Err(SessionError::Store(_))),
        "a store that cannot be reached did not read as one: {gone:?}"
    );
}

/// 🚨 **The mailbox rail tells a write the store refused from a store that
/// cannot be reached**: two posts of the same words against a unique index,
/// and then a store that is gone.
#[tokio::test]
async fn a_refused_mailbox_write_is_not_reported_as_an_unreachable_store() {
    // **A server of its own**: the case stops it before the last read, and a shared server
    // cannot be stopped.
    let scratch = Scratch::new("mailbox-refused-write");
    let mut store = Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store comes up");
    let pool = migrated_database(&store, "mailbox_refused_write")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let pool = gives_up_within(&pool, std::time::Duration::from_secs(5)).await;
    booted(&pool).await;
    let mailboxes_store = DoltMailboxes::open(pool.clone(), Arc::new(RosterOnly));
    sqlx::query("ALTER TABLE message ADD UNIQUE INDEX one_telling (body(100))")
        .execute(&pool)
        .await
        .expect("the store takes a unique index");

    let owner = EntityId(mailboxes::OWNERS[0].to_string());
    let name = MailboxName("refused-not-an-outage".into());
    mailboxes_store
        .create_mailbox(&name, &owner, None)
        .await
        .expect("create_mailbox ok")
        .written()
        .expect("nothing collides");
    let post = || NewMessage {
        mailbox: name.clone(),
        body: "the same words".into(),
        subject: None,
        sender: owner.to_string(),
        sent_at: mailboxes::epoch(),
        in_reply_to: None,
        sender_mail_waiting_at_send: None,
        posted_by_session: None,
        supersedes: None,
    };
    mailboxes_store
        .post_message(post())
        .await
        .expect("the first post lands");

    let refused = mailboxes_store.post_message(post()).await;
    match &refused {
        Err(MailboxError::Store(said)) => {
            panic!("a write the store refused came back as the words for an outage: {said:?}")
        }
        other => assert!(
            matches!(other, Err(MailboxError::Refused(_))),
            "a write the store refused came back as something else: {other:?}"
        ),
    }

    store.stop().await;
    let gone = mailboxes_store.list_mailboxes().await;
    assert!(
        matches!(gone, Err(MailboxError::Store(_))),
        "a store that cannot be reached did not read as one: {gone:?}"
    );
}

/// 🚨 **A merge cannot leave a bot above itself, whatever way the chart leads
/// back to the survivor.** Three shapes, each on a store of its own, each
/// merging `otto` into `sigma`: the duplicate reports to the survivor; the
/// duplicate reports to a bot that reports to the survivor; and a third bot
/// reports to the duplicate while the survivor reports to that bot, which makes
/// the loop by forwarding alone and is the one nothing the duplicate carries can
/// show. All three are refused with the cycle refusal and nothing moves. The
/// positive beside them: a merge of a bot on nobody's chain lands.
#[tokio::test]
async fn a_merge_that_would_leave_a_bot_above_itself_is_refused_in_every_shape() {
    let shapes: [(&str, &[(&str, &str)]); 3] = [
        (
            "the duplicate reports to the survivor",
            &[("bot:otto", "bot:sigma")],
        ),
        (
            "the duplicate reports to a bot that reports to the survivor",
            &[("bot:otto", "bot:gamma"), ("bot:gamma", "bot:sigma")],
        ),
        (
            "a third bot reports to the duplicate and the survivor reports to that bot",
            &[("bot:gamma", "bot:otto"), ("bot:sigma", "bot:gamma")],
        ),
    ];
    // The last shape is the only one with no key on the duplicate; the third
    // entry of each row says whether the merge lands (a bot on nobody's chain).
    type Row<'a> = (&'a str, &'a [(&'a str, &'a str)], bool);
    let rows: Vec<Row> = shapes
        .iter()
        .map(|(what, reports)| (*what, *reports, false))
        .chain(std::iter::once((
            "the duplicate is on nobody's chain above the survivor",
            &[("bot:gamma", "bot:sigma")] as &[(&str, &str)],
            true,
        )))
        .collect();
    for (what, reports, lands) in rows {
        let pool = shared_database("merge_chart_cycle")
            .await
            .expect("a database of its own");
        migrate::run(&pool).await.expect("the schema");
        booted(&pool).await;
        let memory = jojobot_adapters::testing::TestStore::open(&pool).await;
        for handle in ["bot:otto", "bot:sigma", "bot:gamma"] {
            memory
                .writes
                .add_entity(NewEntity::new(
                    EntityId(handle.into()),
                    handle,
                    "contract-fixture",
                ))
                .await
                .expect("add_entity ok")
                .written()
                .expect("nothing collides with it");
        }
        for (bot, manager) in reports {
            memory
                .writes
                .capture(memory::state(NewFact {
                    fields: [("reports_to".to_string(), (*manager).to_string())]
                        .into_iter()
                        .collect(),
                    ..NewFact::about(EntityId((*bot).into()), "reports up", date(2026, 8, 1))
                }))
                .await
                .expect("capture ok")
                .written()
                .expect("the report lands");
        }
        let merged = memory
            .writes
            .merge(
                &EntityId("bot:otto".into()),
                &EntityId("bot:sigma".into()),
                None,
                date(2026, 8, 2),
                &EntityId("bot:sigma".into()),
                None,
            )
            .await;
        if lands {
            assert!(merged.is_ok(), "when {what} the merge lands: {merged:?}");
        } else {
            assert!(
                matches!(merged, Err(MemoryError::ChartCycle { .. })),
                "when {what} the merge is the cycle refusal: {merged:?}"
            );
            let sigma = memory
                .reads
                .fields(&EntityId("bot:sigma".into()))
                .await
                .expect("the fields read");
            assert!(
                sigma
                    .get("reports_to")
                    .is_none_or(|manager| manager != "bot:otto"),
                "when {what} nothing moved: {sigma:?}"
            );
        }
    }
}

/// 🚨 **A write the store refuses is told apart from a store that cannot be
/// reached.**
///
/// A constraint the store enforces (here a unique index, so two ordinary
/// captures of the same words collide) used to come back as the words for an
/// outage, and a caller told the store is down retries a write that can never
/// land. The refusal has its own answer. A store that is genuinely gone still
/// reads as unreachable: both halves are asserted, because an answer that said
/// "refused" for everything would pass the first half alone.
#[tokio::test]
async fn a_refused_write_is_not_reported_as_an_unreachable_store() {
    // **A server of its own**: the case stops it before the last read, and a shared server
    // cannot be stopped.
    let scratch = Scratch::new("refused-write");
    let mut store = Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store comes up");
    let pool = migrated_database(&store, "refused_write")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let pool = gives_up_within(&pool, std::time::Duration::from_secs(5)).await;
    booted(&pool).await;
    let dolt = std::sync::Arc::new(DoltMemory::open(pool.clone()).journaled());
    let memory = jojobot_adapters::testing::TestStore::over(&pool, dolt.clone())
        .await
        .into_folded();

    let first = EntityId("thing:contract-links-duplicate".into());
    let renamed = EntityId("thing:contract-links-survivor".into());
    memory
        .add_entity(NewEntity::new(first.clone(), "First", "contract-fixture"))
        .await
        .expect("add_entity ok")
        .written()
        .expect("nothing collides with it");
    // A rule the store enforces that no write of this build breaks on its own: the
    // entity row a rename rewrites is refused as a key held twice. A rename writes
    // that row in its own transaction, so the refusal reaches the write as the
    // database's own answer. (The log commit wraps its failures in the ledger's
    // words, so a refusal injected there says nothing about this classification.)
    sqlx::raw_sql(
        "CREATE TRIGGER refuse_the_second_telling BEFORE UPDATE ON entity FOR EACH ROW \
         BEGIN SIGNAL SQLSTATE '23000' SET MYSQL_ERRNO = 1062, \
         MESSAGE_TEXT = 'the case holds this key twice'; END",
    )
    .execute(&pool)
    .await
    .expect("the store takes a trigger");

    let refused = memory
        .rename_entity(
            &first,
            &renamed,
            None,
            date(2026, 8, 2),
            jojobot_domain::memory::Override::new(None, None),
            None,
        )
        .await;
    match &refused {
        Err(MemoryError::Store(said)) => {
            panic!("a write the store refused came back as the words for an outage: {said:?}",)
        }
        other => assert!(
            matches!(other, Err(MemoryError::Refused(_))),
            "a write the store refused came back as something else: {other:?}",
        ),
    }

    // The positive beside it: a store that is gone is still an unreachable store.
    store.stop().await;
    let gone = dolt.list_entities(None).await;
    assert!(
        matches!(gone, Err(MemoryError::Store(_))),
        "a store that cannot be reached did not read as one: {gone:?}",
    );
}

/// 🚨 **Renaming a row from before the badge column exists is a readable
/// error, never a panic.**
///
/// `rename_entity` writes a forwarding row keyed on the badge the renamed
/// entity wears — but a row from before that column existed, or one the
/// startup fill has not reached yet, wears none. `scan` and `scan_entity`
/// already answer this exact condition without crashing; this is the same
/// condition on the write side of a rename.
#[tokio::test]
async fn renaming_a_row_with_no_badge_is_a_readable_error_not_a_panic() {
    let pool = shared_database("renamenobadge")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;

    let was = EntityId::person("person:contract-rename-no-badge-was");
    sqlx::query(
        "INSERT INTO entity (id, kind, name, source, crm, parent, boot, prose, badge)
         VALUES (?, 'person', 'No Badge Yet', 'contract-fixture', NULL, NULL, 'on-demand', '', \
         NULL)",
    )
    .bind(was.as_str())
    .execute(&pool)
    .await
    .expect("a row from before the column");

    let now = EntityId("work:rename-no-badge-now".into());
    let writer = jojobot_adapters::testing::legacy::writer_over(&pool).await;
    // Boot opens the ledger before a call; its first snapshot is a separate job.
    writer
        .writer()
        .open_ledgers(&pool)
        .await
        .expect("the boot opens the ledger");
    let result = writer
        .rename_entity(
            &was,
            &now,
            None,
            date(2026, 1, 1),
            jojobot_domain::memory::Override::none(),
            None,
        )
        .await;
    assert!(
        matches!(result, Err(MemoryError::Store(_))),
        "renaming a badgeless row did not come back a readable store error: {result:?}",
    );

    let unchanged: (String,) = sqlx::query_as("SELECT id FROM entity WHERE id = ?")
        .bind(was.as_str())
        .fetch_one(&pool)
        .await
        .expect("the row is still there, untouched");
    assert_eq!(
        unchanged.0,
        was.to_string(),
        "the refused rename moved the row anyway",
    );
}

/// 🚨 **A rename to or from a handle near the domain's own limit does not
/// fail on the forwarding row's account.**
///
/// The domain accepts a handle up to 128 characters
/// ([`jojobot_domain::memory::validate_subject`]). `entity_former_handle`
/// used to hold `former_handle` at `VARCHAR(64)` — half that — so a rename
/// past 64 characters failed outright under the store's strict mode,
/// naming no cause a caller could act on.
#[tokio::test]
async fn a_rename_near_the_handle_length_limit_still_lands() {
    let pool = shared_database("renamelonghandle")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let writer = jojobot_adapters::testing::TestStore::open(&pool)
        .await
        .into_folded();

    // "person:" is 7 characters, so 115 of these keeps the whole handle at
    // 122 — under the domain's 128-character limit and well past the
    // forwarding row's former 64-character one.
    let long_slug = "x".repeat(115);
    let was = EntityId(format!("person:{long_slug}"));
    writer
        .add_entity(NewEntity::new(
            was.clone(),
            "Long Handle",
            "contract-fixture",
        ))
        .await
        .expect("add_entity ok")
        .written()
        .expect("the guard waves it through");

    let now = EntityId(format!("work:{}", "y".repeat(115)));
    writer
        .rename_entity(
            &was,
            &now,
            None,
            date(2026, 1, 1),
            jojobot_domain::memory::Override::none(),
            None,
        )
        .await
        .expect("a rename past 64 characters must not fail on the forwarding row")
        .written()
        .expect("nothing collides with the destination");

    let stored: (String,) =
        sqlx::query_as("SELECT former_handle FROM entity_former_handle WHERE former_handle = ?")
            .bind(was.as_str())
            .fetch_one(&pool)
            .await
            .expect("the forwarding row was written whole, not truncated");
    assert_eq!(
        stored.0,
        was.to_string(),
        "the forwarding row does not hold the handle it was given",
    );
}

/// 🚨 **A correction is kept: the substrate holds what the claim used to say,
/// and a claim nobody corrected has one write and no more.**
///
/// A claim's row was rewritten in place, so a correction overwrote its words
/// and nothing anywhere remembered them. A session could not tell *we never
/// recorded this* from *we recorded it and we were wrong*.
///
/// **The whole claim is kept, not its content and edge.** The fold that
/// projects a thing's fields keeps only writes whose record is ACTIVE, so a
/// status left in a column above a versioned content is a filter reading the
/// value it is meant to be deciding.
///
/// ⚠️ **The negative is what gives it meaning**: an uncorrected claim must
/// carry ONE write. A substrate that kept a chain for everything would satisfy
/// the positive and be useless — and it is what a reader would meet on every
/// claim they ever looked at.
///
/// ⛔️ **Nothing reads this yet**, so both halves are asserted against the
/// substrate directly. The claim's own row still answers every read, and this
/// case says the two agree.
#[tokio::test]
async fn the_substrate_keeps_what_a_correction_overwrote() {
    let pool = shared_database("factwrite")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let opened = jojobot_adapters::testing::TestStore::open(&pool).await;
    let reads = opened.reads.clone();
    let memory = opened;

    let subject = EntityId::person("person:contract-kept-alpha");
    let untouched = EntityId::person("person:contract-kept-beta");
    for (who, called) in [(&subject, "Kept Alpha"), (&untouched, "Untouched Beta")] {
        memory
            .writes
            .add_entity(NewEntity::new(who.clone(), called, "contract-fixture"))
            .await
            .expect("add_entity ok")
            .written()
            .expect("the guard waves it through");
    }

    let claim = memory
        .writes
        .capture(NewFact::about(
            subject.clone(),
            "was at the fair",
            date(2026, 8, 10),
        ))
        .await
        .expect("capture ok")
        .written()
        .expect("the guard waves it through");
    let alone_claim = memory
        .writes
        .capture(NewFact::about(
            untouched.clone(),
            "stayed home",
            date(2026, 8, 10),
        ))
        .await
        .expect("capture ok")
        .written()
        .expect("the guard waves it through");

    memory
        .writes
        .update_fact(
            &claim.address(),
            FactPatch {
                content: Some("was never at the fair".into()),
                provenance: Some(Provenance::Inference),
                ..Default::default()
            },
            &EntityId("bot:sigma".into()),
        )
        .await
        .expect("update_fact ok")
        .written()
        .expect("the guard waves it through");

    let kept: Vec<String> = reads
        .claim_history(&claim.address())
        .await
        .expect("the chain is readable")
        .into_iter()
        .map(|write| write.content)
        .collect();
    assert_eq!(
        kept,
        vec![
            "was at the fair".to_string(),
            "was never at the fair".to_string(),
        ],
        "the correction overwrote what the claim used to say and nothing kept it",
    );

    // **The negative.** A claim nobody corrected carries one write.
    let alone = reads
        .claim_history(&alone_claim.address())
        .await
        .expect("the chain is readable")
        .len();
    assert_eq!(
        alone, 1,
        "a claim nobody corrected carries a chain, so every claim a reader meets would",
    );

    // **And the row still answers as itself**, which is what makes this inert.
    let read = memory
        .reads
        .recall(&subject)
        .await
        .expect("a plain read")
        .into_iter()
        .map(|f| f.content)
        .collect::<Vec<_>>();
    assert_eq!(read, vec!["was never at the fair".to_string()]);
}

/// **The value a write of the newest ordinal of a key carries, as the log holds
/// it**, for the thing a handle answers to in the State. The log is where the
/// spelling is stored now.
async fn logged_value(
    pool: &sqlx::MySqlPool,
    reads: &jojobot_domain::log::claims::Reads,
    holder: &EntityId,
    key: &str,
) -> String {
    use jojobot_domain::log::claims::{ClaimEvent, FieldValue};

    let subject = reads
        .at(|state| state.resolve(holder.as_str()).cloned())
        .expect("the State answers")
        .expect("the State holds the holder");
    jojobot_adapters::testing::claims_events(pool)
        .await
        .iter()
        .filter_map(|event| match &event.payload {
            ClaimEvent::FieldWritten {
                subject: written,
                key: named,
                ordinal,
                write: FieldValue::Set(value),
                ..
            } if *written == subject && named.0 == key => Some((*ordinal, value.clone())),
            _ => None,
        })
        .max_by_key(|(ordinal, _)| *ordinal)
        .map(|(_, value)| value)
        .expect("the log holds a write of the key")
}

/// **The claims State of a fold whose writer is open**, read through the same
/// handle a served read uses, with the publication gate open.
async fn reads_over(folded: &Folded, pool: &sqlx::MySqlPool) -> jojobot_domain::log::claims::Reads {
    jojobot_adapters::testing::open_seam(&folded.writer(), pool).await;
    let lender = folded
        .writer()
        .claims_lender()
        .expect("the opened ledgers hold a claims State");
    jojobot_domain::log::claims::Reads::new(lender, Arc::new(|| Ok(())))
}

/// **A write made as the engine**, the door a role's lease is renewed through: a
/// caller that is a bot is refused the lease keys, and the engine is not.
async fn as_the_engine<F: std::future::Future>(work: F) -> F::Output {
    let engine = jojobot_domain::actor::Actor::System("jojobot".into());
    jojobot_domain::log::claims::job::within(
        jojobot_domain::log::claims::job::test_job(&engine),
        work,
    )
    .await
}

/// **A handle under a key nobody declared is stored as the thing's permanent
/// id behind the mark**, and a rename of the thing is followed.
///
/// The stored spelling is pinned here, off the log: nothing outside this process
/// declares it, so a change to it is one every record already written disagrees
/// with. A record cannot fail a test, so one case pins the literal.
#[tokio::test]
async fn a_handle_under_an_undeclared_key_is_stored_as_an_id_and_follows_a_rename() {
    let pool = shared_database("undeclaredhandlestorage")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let begun = jojobot_adapters::testing::TestStore::open(&pool).await;
    let reads = begun.reads.clone();
    let memory = begun;

    let target = EntityId("work:contract-stored-target".into());
    let other = EntityId("work:contract-stored-other".into());
    let holder = EntityId("thing:contract-stored-holder".into());
    for (id, name) in [(&target, "Target"), (&other, "Other"), (&holder, "Holder")] {
        memory
            .writes
            .add_entity(NewEntity::new(id.clone(), name, "contract-fixture"))
            .await
            .expect("add_entity ok")
            .written()
            .expect("nothing collides with it");
    }
    memory
        .writes
        .capture(memory::state(NewFact {
            fields: [
                ("blocks".to_string(), target.to_string()),
                ("waits_on".to_string(), format!("{target}, {other}")),
            ]
            .into_iter()
            .collect(),
            ..NewFact::about(holder.clone(), "waits on two things", date(2026, 8, 1))
        }))
        .await
        .expect("capture ok")
        .written()
        .expect("both name real things");

    // The stored spelling: the id behind the mark, item by item. The id of a thing
    // is the key the State files it under.
    let key_of = |handle: &EntityId| {
        reads
            .at(|state| state.resolve(handle.as_str()).cloned())
            .expect("the State answers")
            .expect("the State holds the thing")
            .0
    };
    let (target_key, other_key) = (key_of(&target), key_of(&other));
    assert_eq!(
        logged_value(&pool, &reads, &holder, "blocks").await,
        format!("@#{target_key}")
    );
    assert_eq!(
        logged_value(&pool, &reads, &holder, "waits_on").await,
        format!("@#{target_key}, @#{other_key}")
    );

    // The value follows the thing it names through a rename, which text typed as a
    // handle would not.
    let renamed = EntityId("work:contract-stored-renamed".into());
    memory
        .writes
        .rename_entity(
            &target,
            &renamed,
            None,
            date(2026, 8, 2),
            jojobot_domain::memory::Override::none(),
            None,
        )
        .await
        .expect("the rename lands")
        .written()
        .expect("nothing collides with the new handle");
    let fields = reads.fields(&holder).await.expect("fields reads");
    assert_eq!(fields["blocks"], renamed.to_string(), "{fields:?}");
}

#[tokio::test]
async fn a_handle_under_an_undeclared_key_is_stored_as_an_id_and_old_text_is_served_as_written() {
    // Sabotage: lower an unmarked imported handle as a link; the old-text
    // assertion must fail after the target's historical rename.
    let pool = shared_database("undeclaredhandlestorage_restored")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    let target = EntityId("work:contract-stored-target".into());
    let other = EntityId("work:contract-stored-other".into());
    let holder = EntityId("thing:contract-stored-holder".into());
    for (id, name) in [(&target, "Target"), (&other, "Other"), (&holder, "Holder")] {
        jojobot_adapters::testing::legacy::seed_entity_rows(
            &pool,
            NewEntity::new(id.clone(), name, "contract-fixture"),
        )
        .await
        .expect("the historical entity");
    }
    let bare = DoltMemory::open(pool.clone());
    let held = bare
        .seed_capture(memory::state(NewFact {
            fields: [
                ("blocks".to_string(), target.to_string()),
                ("waits_on".to_string(), format!("{target}, {other}")),
            ]
            .into_iter()
            .collect(),
            ..NewFact::about(holder.clone(), "waits on two things", date(2026, 8, 1))
        }))
        .await
        .expect("capture ok")
        .written()
        .expect("both name real things");
    let badge_of = async |handle: &EntityId| -> String {
        sqlx::query_scalar("SELECT badge FROM entity WHERE id = ?")
            .bind(handle.as_str())
            .fetch_one(&pool)
            .await
            .expect("an entity wears a badge")
    };
    let (target_badge, other_badge, holder_badge) = (
        badge_of(&target).await,
        badge_of(&other).await,
        badge_of(&holder).await,
    );
    // The old writer kept marked ids in field_write and one link per target.
    for (key, value, targets) in [
        ("blocks", format!("@#{target_badge}"), vec![&target_badge]),
        (
            "waits_on",
            format!("@#{target_badge}, @#{other_badge}"),
            vec![&target_badge, &other_badge],
        ),
    ] {
        sqlx::query("UPDATE field_write SET value = ? WHERE entity = ? AND `key` = ?")
            .bind(value)
            .bind(&holder_badge)
            .bind(key)
            .execute(&pool)
            .await
            .expect("the marked historical value");
        sqlx::query("DELETE FROM field_link WHERE entity = ? AND `key` = ?")
            .bind(&holder_badge)
            .bind(key)
            .execute(&pool)
            .await
            .expect("the historical links");
        for target in targets {
            sqlx::query(
                "INSERT INTO field_link (entity, `key`, ordinal, target) VALUES (?, ?, 1, ?)",
            )
            .bind(&holder_badge)
            .bind(key)
            .bind(target)
            .execute(&pool)
            .await
            .expect("the historical link");
        }
    }
    let stored = async |key: &str| -> String {
        sqlx::query_scalar("SELECT value FROM field_write WHERE entity = ? AND `key` = ? AND fact_id = ? ORDER BY ordinal DESC LIMIT 1")
            .bind(&holder_badge).bind(key).bind(held.id.as_str()).fetch_one(&pool).await.expect("the stored value reads")
    };
    assert_eq!(stored("blocks").await, format!("@#{target_badge}"));
    assert_eq!(
        stored("waits_on").await,
        format!("@#{target_badge}, @#{other_badge}")
    );
    let renamed = EntityId("work:contract-stored-renamed".into());
    sqlx::query("UPDATE entity_write SET written_at = '2026-08-01T00:00:00Z'")
        .execute(&pool)
        .await
        .expect("the historical creation moments");
    sqlx::query("INSERT INTO entity_former_handle (former_handle, ordinal, badge, changed_at) VALUES (?, 1, ?, '2026-08-02T00:00:00Z')")
        .bind(target.as_str()).bind(&target_badge).execute(&pool).await.expect("the old spelling");
    sqlx::query("UPDATE entity SET id = ? WHERE badge = ?")
        .bind(renamed.as_str())
        .bind(&target_badge)
        .execute(&pool)
        .await
        .expect("the historical rename");
    sqlx::query("INSERT INTO entity_write (entity, ordinal, written_at, kind, name, source, crm, parent, boot, aliases, prose, badge) SELECT id, 1, '2026-08-02T00:00:00Z', kind, name, source, crm, parent, boot, '[]', prose, badge FROM entity WHERE badge = ?")
        .bind(&target_badge).execute(&pool).await.expect("the renamed snapshot");
    sqlx::query(
        "UPDATE field_write SET value = ? WHERE entity = ? AND `key` = 'blocks' AND fact_id = ?",
    )
    .bind(target.as_str())
    .bind(&holder_badge)
    .bind(held.id.as_str())
    .execute(&pool)
    .await
    .expect("the pre-ids shape is written");
    sqlx::query("DELETE FROM field_link WHERE entity = ? AND `key` = 'blocks'")
        .bind(&holder_badge)
        .execute(&pool)
        .await
        .expect("the link row of the old text is dropped");
    assert_eq!(stored("blocks").await, target.to_string());
    jojobot_adapters::testing::legacy::import_claims_now(&pool).await;
    let memory = jojobot_adapters::testing::TestStore::over_begun_log(
        &pool,
        std::sync::Arc::new(bare.journaled()),
    )
    .await;
    let fields = memory.reads.fields(&holder).await.expect("fields reads");
    assert_eq!(fields["blocks"], target.to_string(), "{fields:?}");
    memory
        .writes
        .update_fact(
            &held.address(),
            memory::state_patch(FactPatch {
                fields: [("blocks".to_string(), other.to_string())]
                    .into_iter()
                    .collect(),
                ..Default::default()
            }),
            &EntityId("bot:assistant".into()),
        )
        .await
        .expect("update ok")
        .written()
        .expect("it names a real thing");
    assert_eq!(
        logged_value(&pool, &memory.reads, &holder, "blocks").await,
        format!("@#{other_badge}")
    );
}

/// **A value stored as plain handle text before ids were kept is served as
/// written, links nothing, and the next write to its key stores the id.**
///
/// A row written before ids were kept holds the handle it was typed with, and the
/// claims import carries it over as it stands. Text that wears no mark was never
/// decided to be a link, so a read serves it as written and it follows no rename.
#[tokio::test]
async fn old_handle_text_under_an_undeclared_key_is_served_as_written_and_the_next_write_stores_the_id()
 {
    let pool = shared_database("undeclaredhandleold")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;

    let target = EntityId("work:contract-stored-target".into());
    let other = EntityId("work:contract-stored-other".into());
    let holder = EntityId("thing:contract-stored-holder".into());
    for (id, name) in [(&target, "Target"), (&other, "Other"), (&holder, "Holder")] {
        jojobot_adapters::testing::legacy::seed_entity_rows(
            &pool,
            NewEntity::new(id.clone(), name, "contract-fixture"),
        )
        .await
        .expect("the row is seeded");
    }
    let bare = DoltMemory::open(pool.clone());
    let held = bare
        .seed_capture(memory::state(NewFact {
            fields: [("blocks".to_string(), target.to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(holder.clone(), "waits on a thing", date(2026, 8, 1))
        }))
        .await
        .expect("capture ok")
        .written()
        .expect("the claim lands");
    // Text that wears no mark has no link row.
    sqlx::query("DELETE FROM field_link")
        .execute(&pool)
        .await
        .expect("the link row of the old text is dropped");
    let memory = jojobot_adapters::testing::legacy::writer_over(&pool).await;
    let reads = reads_over(&memory, &pool).await;

    // Served as written, and it links nothing.
    let fields = reads.fields(&holder).await.expect("fields reads");
    assert_eq!(fields["blocks"], target.to_string(), "{fields:?}");
    assert!(
        state_links::links_from(&reads, &holder, &[&target, &other]).is_empty(),
        "text that wears no mark links nothing"
    );

    // The next write that changes that key stores the id.
    memory
        .update_fact(
            &held.address(),
            jojobot_domain::memory::testing::contract::state_patch(FactPatch {
                fields: [("blocks".to_string(), other.to_string())]
                    .into_iter()
                    .collect(),
                ..Default::default()
            }),
            &EntityId("bot:assistant".into()),
        )
        .await
        .expect("update ok")
        .written()
        .expect("it names a real thing");
    let other_key = reads
        .at(|state| state.resolve(other.as_str()).cloned())
        .expect("the State answers")
        .expect("the State holds the thing")
        .0;
    assert_eq!(
        logged_value(&pool, &reads, &holder, "blocks").await,
        format!("@#{other_key}")
    );
    assert_eq!(
        state_links::links_from(&reads, &holder, &[&target, &other]),
        vec![other.clone()]
    );
}

/// **A chain of sixty-five merges loses no claim in the real store.** Alone,
/// because that many merges take minutes there and the contract's list runs on
/// every flavour of the store.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn dolt_loses_no_claim_down_a_chain_of_sixty_five_merges() {
    let pool = shared_database("merge_chain")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    memory::a_chain_of_sixty_five_merges_loses_no_claim(&folded_over(&pool).await).await;
}

/// **A chain of replacements is followed to its bound and no further in the
/// real store.** Alone, for the cost of writing that many decisions.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn dolt_follows_a_chain_of_replacements_to_its_bound_and_no_further() {
    let pool = shared_database("replacement_chain")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    memory::a_chain_of_replacements_is_followed_to_its_bound_and_no_further(
        &jojobot_adapters::testing::TestStore::open(&pool)
            .await
            .into_folded(),
    )
    .await;
}

/// **A manager folded through thirty-three merges is the bot it became in the
/// real store.** Alone, for the cost of that many merges.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn dolt_serves_a_manager_folded_through_a_long_chain_as_the_bot_it_became() {
    let pool = shared_database("merge_manager_chain")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    memory::a_manager_folded_through_a_long_chain_is_the_bot_it_became(&folded_over(&pool).await)
        .await;
}

/// TEMPORARY(9.3.4) kept witness: W: per-store mount, stands_for.
/// **The mark's own contract, against the real store.**
#[tokio::test]
async fn dolt_satisfies_the_stands_for_contract() {
    let pool = shared_database("standsfor")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;

    memory::run_all_stands_for(&folded_over(&pool).await).await;
}

/// **The mark's own contract, through the fold.** The fold image answers a
/// claim's writes from what the store gave it, so a field the store kept and the
/// image dropped would pass the case above and fail here.
#[tokio::test]
async fn dolt_satisfies_the_stands_for_contract_when_folded() {
    let pool = shared_database("standsforfolded")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let folded = jojobot_adapters::testing::TestStore::open(&pool).await;

    memory::run_all_stands_for(&*folded).await;
}

/// **The claims built on a claim are listed by the number in their labels, in the
/// real store**: the tenth follows the ninth. The store listed them by the text of
/// the label, which puts `f10` before `f2`.
#[tokio::test]
async fn dolt_lists_the_claims_built_on_a_claim_by_the_number_in_their_labels() {
    let pool = shared_database("builtonorder")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;

    memory::built_on_lists_what_was_built_by_the_number_in_the_labels(&folded_over(&pool).await)
        .await;
}

/// TEMPORARY(9.3.4) kept witness: W: per-store mount, record capacity.
/// **The record ceiling's contract, against the real store.**
#[tokio::test]
async fn dolt_satisfies_the_record_capacity_contract() {
    let pool = shared_database("recordcapacity")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;

    memory::run_all_record_capacity(&folded_over(&pool).await).await;
}

/// **The record ceiling's contract, through the fold.** A refusal reads the
/// store inside the write, and the fold image has to agree with what it held.
#[tokio::test]
async fn dolt_satisfies_the_record_capacity_contract_when_folded() {
    let pool = shared_database("recordcapacityfolded")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let folded = jojobot_adapters::testing::TestStore::open(&pool).await;

    memory::run_all_record_capacity(&*folded).await;
}

/// TEMPORARY(9.3.8) kept witness: W: per-store mount, receipt.
/// **The receipt's own contract, against the real store.**
#[tokio::test]
async fn dolt_satisfies_the_receipt_contract() {
    let pool = shared_database("receipt")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;

    memory::run_all_receipt(
        &jojobot_adapters::testing::TestStore::open(&pool)
            .await
            .into_folded(),
    )
    .await;
}

/// **The receipt's own contract, through the fold.** The fold image answers a
/// claim's writes from what the store gave it, so a receipt the store kept and
/// the image dropped would pass the case above and fail here.
#[tokio::test]
async fn dolt_satisfies_the_receipt_contract_when_folded() {
    let pool = shared_database("receiptfolded")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let folded = jojobot_adapters::testing::TestStore::open(&pool).await;

    memory::run_all_receipt(&*folded).await;
}

/// **A receipt a claim settled with is read back from the State, as the check or
/// the confirmation it was.** The claim reads without one until it settles, and
/// the replacement of one receipt by another is what a reader then sees.
#[tokio::test]
async fn a_receipt_a_claim_settled_with_is_read_back_from_the_state() {
    let pool = shared_database("receiptstate")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let begun = jojobot_adapters::testing::TestStore::open(&pool).await;
    let reads = begun.reads.clone();
    let memory = begun;
    let subject = EntityId("thing:contract-receipt-kept".into());
    memory
        .writes
        .add_entity(NewEntity::new(subject.clone(), "The Bike", "the roster"))
        .await
        .expect("the fixture is written")
        .written()
        .expect("nothing collides with it");
    let claim = memory
        .writes
        .capture(NewFact::about(
            subject.clone(),
            "the bike has two locks",
            date(2026, 10, 1),
        ))
        .await
        .expect("the claim is written")
        .written()
        .expect("nothing blocks it");
    let receipt = || async {
        reads
            .recall(&subject)
            .await
            .expect("the claim reads")
            .remove(0)
            .receipt
    };
    assert_eq!(receipt().await, None, "an open claim keeps no receipt");

    memory
        .writes
        .update_fact(
            &claim.address(),
            FactPatch {
                standing: Some(Standing::Settled),
                receipt: Some(Receipt::Check("counted the locks".into())),
                ..FactPatch::default()
            },
            &EntityId("bot:sigma".into()),
        )
        .await
        .expect("the claim settles");
    assert_eq!(
        receipt().await,
        Some(Receipt::Check("counted the locks".into()))
    );

    let confirmed = Receipt::Confirmed {
        on: date(2026, 10, 12),
        at: "message q7w2ke".into(),
    };
    memory
        .writes
        .update_fact(
            &claim.address(),
            FactPatch {
                receipt: Some(confirmed.clone()),
                ..FactPatch::default()
            },
            &EntityId("bot:sigma".into()),
        )
        .await
        .expect("the receipt is replaced");
    assert_eq!(receipt().await, Some(confirmed));
}

/// **A receipt cell an older row holds is read by the import in the one
/// spelling the store kept, and a cell that is not that spelling is damage the
/// import names (rule 130).** Nothing outside this process declares the two tags
/// or the two keys of the confirmed shape, so the literal is pinned here, off the
/// cell a seeded row holds. A NULL cell is a claim with no receipt, and the claim
/// reads back without one.
#[tokio::test]
async fn a_receipt_cell_is_imported_in_one_spelling_and_a_damaged_cell_is_named() {
    let pool = shared_database("receiptcell")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let subject = EntityId("thing:contract-receipt-kept".into());
    jojobot_adapters::testing::legacy::seed_entity_rows(
        &pool,
        NewEntity::new(subject.clone(), "The Bike", "the roster"),
    )
    .await
    .expect("the fixture is seeded");
    let bare = DoltMemory::open(pool.clone());
    let seeded = |receipt: Receipt| NewFact {
        receipt: Some(receipt),
        ..NewFact::about(subject.clone(), "the bike has two locks", date(2026, 10, 1))
    };
    bare.seed_capture(seeded(Receipt::Check("counted the locks".into())))
        .await
        .expect("the claim is seeded")
        .written()
        .expect("nothing blocks it");
    bare.seed_capture(seeded(Receipt::Confirmed {
        on: date(2026, 10, 12),
        at: "message q7w2ke".into(),
    }))
    .await
    .expect("the claim is seeded")
    .written()
    .expect("nothing blocks it");
    let cells: Vec<Option<String>> = sqlx::query_scalar("SELECT receipt FROM fact ORDER BY id")
        .fetch_all(&pool)
        .await
        .expect("the cells read");
    assert_eq!(
        cells,
        vec![
            Some(r#"{"check":"counted the locks"}"#.to_string()),
            Some(r#"{"confirmed":{"on":"2026-10-12","at":"message q7w2ke"}}"#.to_string()),
        ]
    );

    // **Both tables hold the cell**: the import reads the head from one and the
    // writes from the other, so the damage has to reach both.
    for table in ["fact", "fact_write"] {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "UPDATE {table} SET receipt = 'not a receipt'"
        )))
        .execute(&pool)
        .await
        .expect("the cell is damaged");
    }
    let damaged = bare.import_rows().await;
    assert!(
        matches!(&damaged, Err(MemoryError::Store(said)) if said.contains("receipt")),
        "a cell the store did not write is named, not read as none: {:?}",
        damaged.map(|read| read.rows.facts.len()),
    );

    for table in ["fact", "fact_write"] {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "UPDATE {table} SET receipt = NULL"
        )))
        .execute(&pool)
        .await
        .expect("the cell is cleared");
    }
    let memory = jojobot_adapters::testing::legacy::writer_over(&pool).await;
    let reads = reads_over(&memory, &pool).await;
    let older = reads.recall(&subject).await.expect("the claims read");
    assert_eq!(older.len(), 2, "{older:?}");
    assert!(
        older.iter().all(|fact| fact.receipt.is_none()),
        "NULL is no receipt: {older:?}"
    );
}

/// TEMPORARY(9.3.4) kept witness: W: per-store mount, numbered collection.
/// **Numbered collections, against the real store.** The same specs the fake
/// passes: a member named by its number, a number held by one member archived
/// or not, the whole subtree as the scope, and a miss that offers the numbers.
#[tokio::test]
async fn dolt_satisfies_the_numbered_collection_contract() {
    let pool = shared_database("numbered")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;

    memory::run_all_numbered(
        &jojobot_adapters::testing::TestStore::open(&pool)
            .await
            .into_folded(),
    )
    .await;
}

/// **A number under a collection is read through the fold**: `<collection>/<N>` names
/// the member holding N, read from the claims State that holds the numbering. The case
/// takes away every row the store reads a thing's fields from once the members are
/// written, so a read that fell to the store for a number would find no collection and
/// no member.
#[tokio::test]
async fn a_member_named_by_its_number_is_read_through_the_fold() {
    use jojobot_domain::memory::{NewEntity, NewFact};
    let pool = shared_database("numberedread")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let folded = jojobot_adapters::testing::TestStore::open(&pool).await;

    let collection = EntityId("topic:contract-ordinances-named".into());
    folded
        .writes
        .add_entity(NewEntity::new(
            collection.clone(),
            "Town ordinances",
            "contract-fixture",
        ))
        .await
        .expect("add ok")
        .written()
        .expect("not blocked");
    folded
        .writes
        .capture(memory::state(NewFact {
            fields: [("numbers_by".to_string(), "number".to_string())].into(),
            ..NewFact::about(collection.clone(), "numbers its members", date(2026, 5, 1))
        }))
        .await
        .expect("capture ok")
        .written()
        .expect("not blocked");
    for (id, name, number) in [
        ("decision:contract-ordinance-named-curfew", "Curfew", "1"),
        ("decision:contract-ordinance-named-parking", "Parking", "2"),
    ] {
        let member = EntityId(id.into());
        folded
            .writes
            .add_entity(NewEntity {
                parent: Some(collection.clone()),
                ..NewEntity::new(member.clone(), name, "contract-fixture")
            })
            .await
            .expect("add ok")
            .written()
            .expect("not blocked");
        folded
            .writes
            .capture(memory::state(NewFact {
                fields: [
                    ("number".to_string(), number.to_string()),
                    ("title".to_string(), name.to_string()),
                ]
                .into(),
                ..NewFact::about(member, format!("number {number}"), date(2026, 5, 1))
            }))
            .await
            .expect("capture ok")
            .written()
            .expect("not blocked");
    }
    sqlx::query("DELETE FROM field_write")
        .execute(&pool)
        .await
        .expect("the rows are taken away");

    let read = folded
        .reads
        .fields(&EntityId(format!("{collection}/2")))
        .await
        .expect("a number a member holds resolves through the fold");
    assert_eq!(
        read.get("title").map(String::as_str),
        Some("Parking"),
        "/2 is the member holding 2: {read:?}"
    );
}

/// **The same specs, through the fold**: the image answers a handle and a
/// collection's next number from what the store gave it.
#[tokio::test]
async fn dolt_satisfies_the_numbered_collection_contract_when_folded() {
    let pool = shared_database("numberedfolded")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let folded = jojobot_adapters::testing::TestStore::open(&pool).await;

    memory::run_all_numbered(&*folded).await;
}

/// **Two writes of one number at once: one lands, and the other is refused
/// naming the one that did.** Through the fold, which is how every write reaches
/// the store: its write gate holds the second write until the first one's
/// re-read has landed, so the second meets the number held. Paired: a different
/// number sent at the same moment lands beside the winner.
#[tokio::test]
async fn two_writes_of_one_number_at_once_land_one_and_refuse_the_other_naming_it() {
    use jojobot_domain::memory::MemoryError;
    let pool = shared_database("numberedrace")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let folded = jojobot_adapters::testing::TestStore::open(&pool).await;

    let collection = EntityId("topic:contract-ordinances-race".into());
    folded
        .writes
        .add_entity(NewEntity::new(
            collection.clone(),
            "Race codes",
            "contract-fixture",
        ))
        .await
        .expect("add ok")
        .written()
        .expect("not blocked");
    folded
        .writes
        .capture(memory::state(NewFact {
            fields: [("numbers_by".to_string(), "number".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(collection.clone(), "numbers its members", date(2026, 5, 1))
        }))
        .await
        .expect("capture ok")
        .written()
        .expect("not blocked");
    let mut members = Vec::new();
    for (handle, name) in [
        ("decision:contract-ordinance-race-first", "First race rule"),
        (
            "decision:contract-ordinance-race-second",
            "Second race rule",
        ),
        ("decision:contract-ordinance-race-third", "Third race rule"),
    ] {
        let id = EntityId(handle.into());
        let member = NewEntity {
            parent: Some(collection.clone()),
            ..NewEntity::new(id.clone(), name, "contract-fixture")
        };
        // **Written as a bot writes a family of look-alikes.** The three members
        // share the words of their handles, so the second meets the shared-word
        // refusal. A bot answers it with the token the refusal minted and a
        // reason; a refusal for any other reason is not what this case is about,
        // and fails it.
        let added = match folded
            .writes
            .add_entity(member.clone())
            .await
            .expect("add ok")
        {
            jojobot_domain::memory::Guarded::Blocked {
                attempted,
                candidates,
            } => {
                assert!(
                    candidates
                        .iter()
                        .all(|c| c.reason == jojobot_domain::memory::guard::MatchReason::SharedWord),
                    "a member is refused for more than the words it shares with its family: {candidates:?}"
                );
                folded
                    .writes
                    .add_entity(NewEntity {
                        override_token: Some(jojobot_domain::memory::guard::override_token(
                            &attempted,
                            &candidates,
                        )),
                        override_reason: Some("a fixture of the same family".into()),
                        ..member
                    })
                    .await
                    .expect("add ok")
            }
            written => written,
        };
        added.written().expect("not blocked");
        members.push(id);
    }
    let write = |id: &EntityId, number: &str| {
        let folded = folded.clone();
        let fact = memory::state(NewFact {
            fields: [("number".to_string(), number.to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(id.clone(), format!("takes {number}"), date(2026, 5, 2))
        });
        async move { folded.writes.capture(fact).await }
    };
    let (first, second, third) = tokio::join!(
        write(&members[0], "7"),
        write(&members[1], "7"),
        write(&members[2], "8")
    );

    let landed = |result: &Result<
        jojobot_domain::memory::Guarded<jojobot_domain::memory::Fact>,
        MemoryError,
    >| matches!(result, Ok(g) if g.clone().written().is_some());
    assert!(
        landed(&third),
        "a different number lands beside the winner: {third:?}"
    );
    let (winner, loser) = match (landed(&first), landed(&second)) {
        (true, false) => (&members[0], second),
        (false, true) => (&members[1], first),
        other => panic!("exactly one of two writes of 7 must land, got {other:?}"),
    };
    let Err(MemoryError::NumberTaken {
        holder,
        number,
        next,
        ..
    }) = loser
    else {
        panic!("the loser must be refused for the number, got {loser:?}");
    };
    assert_eq!((holder.as_str(), number), (winner.as_str(), 7));
    assert!(
        next >= 8,
        "7 is held, so the next free number is above it; whether the 8 beside it had landed yet is the scheduler's: {next}"
    );
}

/// **A write keeps its references and its marks, and the State reads them back.**
/// The positive the legacy shapes below depend on.
#[tokio::test]
async fn a_write_keeps_its_references_and_marks_in_the_state() {
    let pool = shared_database("keptmarks")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let opened = jojobot_adapters::testing::TestStore::open(&pool).await;
    let reads = opened.reads.clone();
    let memory = opened;
    let subject = EntityId::person("person:contract-kept-alpha");
    let pointed = EntityId::person("person:contract-kept-beta");
    for (handle, name) in [(&subject, "The Subject"), (&pointed, "The Pointed")] {
        memory
            .writes
            .add_entity(NewEntity::new(handle.clone(), name, "the roster"))
            .await
            .expect("the fixture is written")
            .written()
            .expect("nothing collides with it");
    }
    let claim = memory
        .writes
        .capture(NewFact {
            refs: vec![pointed.clone()],
            ..NewFact::about(subject, "points at someone", date(2026, 5, 1))
        })
        .await
        .expect("the claim is written")
        .written()
        .expect("nothing blocks it");
    let kept = reads
        .claim_history(&claim.address())
        .await
        .expect("the writes read");
    assert_eq!(kept[0].refs, Some(vec![pointed]));
    assert_eq!(kept[0].stands_for, Some(Vec::new()));
}

/// **A write an older build left with no cell for references or marks imports as
/// written, and a cell that is not what the store wrote is damage the import
/// names (rule 130).** The same claim is seeded with a cell that is not JSON,
/// which the import refuses, and then with both cells NULL as an older build left
/// them, which it reads.
#[tokio::test]
async fn a_write_with_no_kept_references_imports_and_a_damaged_one_is_named() {
    let scratch = Scratch::new("kept-marks-null");
    let mut store = Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store comes up");
    let pool = migrated_database(&store, "keptmarksnull")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let subject = EntityId::person("person:contract-kept-null");
    let pointed = EntityId::person("person:contract-kept-pointee");
    for (handle, name) in [(&subject, "The Subject"), (&pointed, "The Pointed")] {
        jojobot_adapters::testing::legacy::seed_entity_rows(
            &pool,
            NewEntity::new(handle.clone(), name, "the roster"),
        )
        .await
        .expect("the fixture is seeded");
    }
    let bare = DoltMemory::open(pool.clone());
    let claim = bare
        .seed_capture(NewFact {
            refs: vec![pointed.clone()],
            ..NewFact::about(subject.clone(), "points at someone", date(2026, 5, 1))
        })
        .await
        .expect("the claim is seeded")
        .written()
        .expect("nothing blocks it");

    // A cell that is not what the store wrote is named by the import, which reads
    // the rows once.
    sqlx::query("UPDATE fact_write SET refs = 'not a list'")
        .execute(&pool)
        .await
        .expect("the cell is damaged");
    let damaged = bare.import_rows().await;
    assert!(
        matches!(&damaged, Err(MemoryError::Store(said)) if said.contains("references")),
        "a cell the store did not write is named, not read as empty: {:?}",
        damaged.map(|read| read.rows.field_writes.len()),
    );

    // The shape an older build left: both cells NULL. The import carries the write
    // over and the State reads it.
    sqlx::query("UPDATE fact_write SET refs = NULL, stands_for = NULL")
        .execute(&pool)
        .await
        .expect("the cells are cleared");
    let memory = jojobot_adapters::testing::legacy::writer_over(&pool).await;
    let reads = reads_over(&memory, &pool).await;
    let older = reads
        .claim_history(&claim.address())
        .await
        .expect("the writes read");
    assert_eq!(older.len(), 1, "{older:?}");
    assert_eq!(older[0].content, "points at someone");
    // **An imported write's empty list reads as not kept.** A NULL cell is a write
    // kept before the store recorded its references or marks, and the import writes
    // the list the claim holds now: the pointers its pointer table holds, and no
    // marks. The log cannot tell that empty list from a write that pointed at
    // nothing, so the State serves the empty list as `None`, and the list the import
    // filled as `Some`.
    assert_eq!(
        (older[0].refs.clone(), older[0].stands_for.clone()),
        (Some(vec![pointed.clone()]), None),
        "a NULL cell reads as the pointers the claim holds now, and as no marks kept: {older:?}"
    );

    store.stop().await;
}

/// **…and what sits under a supplied record answers over the real store too.**
///
/// The read is derived from `list_entities` rather than implemented by either
/// store, so the claim is about which layer answers it — and that is worth
/// asking of the real store, because the row half is where a supplied record is
/// genuinely absent.
#[tokio::test]
async fn what_sits_under_a_supplied_record_answers_over_the_real_store() {
    let pool = shared_database("suppliedchildren")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;

    let shipped = EntityId("view:loops".into());
    let under = EntityId("view:my-week".into());
    let supplied = Provisions::new(vec![Provision::record(
        jojobot_domain::memory::Entity {
            folded_names: Vec::new(),
            id: shipped.clone(),
            kind: jojobot_domain::memory::EntityKind::VIEW,
            name: "The Loops".into(),
            aliases: Vec::new(),
            source: "jojobot".into(),
            crm: None,
            parent: None,
            boot: Default::default(),
            merged_into: None,
            badge: None,
            archived: None,
        },
        std::collections::BTreeMap::new(),
    )]);
    let served = jojobot_adapters::testing::TestStore::knowing(&pool, supplied).await;

    assert_eq!(
        served
            .reads
            .children(&shipped)
            .await
            .expect("the read answers"),
        Vec::<EntityId>::new(),
        "a supplied record nothing sits under answers with none rather than a miss",
    );

    let mut child = NewEntity::new(under.clone(), "My Week", "user-named");
    child.parent = Some(shipped.clone());
    served
        .writes
        .add_entity(child)
        .await
        .expect("the operator files one under it")
        .written()
        .expect("nothing collides with it");
    assert_eq!(
        served
            .reads
            .children(&shipped)
            .await
            .expect("the read answers"),
        vec![under],
        "the child under a supplied record came back empty over the real store",
    );
}

/// **The mention contract against the real store**, over the layer that
/// resolves and renders and over the same store read bare.
///
/// The two handles address one database: the claim is that what is KEPT and
/// what is SERVED differ, and a case holding only one of them cannot make it.
#[tokio::test]
async fn the_dolt_store_keeps_a_mention_as_a_badge_and_serves_it_as_a_handle() {
    let pool = shared_database("mentions")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;

    // The case archives a thing it moved, which is decided over the claims State a
    // writer holds, so the handle moves through that writer too.
    let writer = Arc::new(
        jojobot_adapters::testing::TestStore::open(&pool)
            .await
            .into_folded(),
    );
    let bare: Arc<dyn jojobot_domain::memory::Memory> = writer.clone();
    memory::run_all_mentioning(
        &jojobot_domain::memory::mention::Mentioning::new(bare.clone()),
        &*bare,
        &DoltRehandles(writer),
    )
    .await;
}

/// **The store's way of moving a handle**: `rename_entity`, through the writer the
/// case reads and writes through, which keeps the badge and leaves the former
/// handle behind. An edit of the row from outside jojobot is no way to make the
/// state, because the claims State would not know of it (decision 292).
struct DoltRehandles(Arc<jojobot_adapters::fold::Folded>);

#[async_trait::async_trait]
impl memory::Rehandles for DoltRehandles {
    async fn rehandle(&self, from: &EntityId, to: &EntityId) {
        self.0
            .rename_entity(
                from,
                to,
                None,
                date(2026, 3, 9),
                jojobot_domain::memory::Override::none(),
                None,
            )
            .await
            .expect("the rename answers")
            .written()
            .expect("the rename lands");
    }

    /// The rename itself leaves the former handle behind.
    async fn note_former_handle(&self, _event: FormerHandle) {}
}

/// TEMPORARY(9.3.5) kept witness: W: Stored/Supplied guard mount (Dolt).
/// **…and the supplied-record guard specs**, over a real store wired with
/// the same shipped view [`memory::SUPPLIED_VIEW_FOR_THE_GUARD_SPECS`]
/// names — a near-miss is caught and its own override lifts it, an exact
/// collision never clears, a claim on it reads back, and a rename of it is
/// refused rather than a silent no-op, on the real store exactly as on the
/// fake.
#[tokio::test]
async fn dolt_satisfies_the_supplied_record_guard_contract() {
    let scratch = Scratch::new("supplied-guard");
    let mut store = Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store comes up");
    let pool = migrated_database(&store, "supplied-guard")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;

    let supplied = Provisions::new(vec![Provision::record(
        jojobot_domain::memory::Entity {
            folded_names: Vec::new(),
            id: EntityId(memory::SUPPLIED_VIEW_FOR_THE_GUARD_SPECS.into()),
            kind: jojobot_domain::memory::EntityKind::VIEW,
            name: "The Loops".into(),
            aliases: Vec::new(),
            source: "jojobot".into(),
            crm: None,
            parent: None,
            boot: Default::default(),
            merged_into: None,
            badge: None,
            archived: None,
        },
        std::collections::BTreeMap::new(),
    )]);
    let known = jojobot_adapters::testing::TestStore::knowing(&pool, supplied.clone()).await;
    memory::add_entity_guards_hold_for_stored_and_supplied(&*known, &*known).await;
    memory::a_claim_on_a_supplied_record_reads_back(&*known).await;
    memory::a_companion_claim_for_a_supplied_record_is_written_and_no_row_appears(&*known).await;
    memory::a_rename_of_a_supplied_handle_is_refused_not_a_silent_no_op(&*known).await;
    memory::an_archive_of_a_supplied_handle_is_refused_not_a_silent_no_op(&*known).await;
    memory::a_merge_naming_a_supplied_handle_is_refused_not_a_silent_no_op(&*known).await;

    store.stop().await;
}

/// **A claim written about a supplied record is in its one document**, over
/// the real store, exactly as over the fake.
#[tokio::test]
async fn dolt_carries_a_claim_on_a_supplied_record_into_its_one_document() {
    let pool = shared_database("supplied-document")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;

    let supplied = Provisions::new(vec![Provision::record(
        jojobot_domain::memory::Entity {
            folded_names: Vec::new(),
            id: EntityId(memory::SUPPLIED_VIEW_FOR_THE_GUARD_SPECS.into()),
            kind: jojobot_domain::memory::EntityKind::VIEW,
            name: "The Loops".into(),
            aliases: Vec::new(),
            source: "jojobot".into(),
            crm: None,
            parent: None,
            boot: Default::default(),
            merged_into: None,
            badge: None,
            archived: None,
        },
        std::collections::BTreeMap::new(),
    )]);
    let served = jojobot_adapters::testing::TestStore::knowing(&pool, supplied).await;
    memory::a_claim_on_a_supplied_record_is_in_its_one_document(&*served).await;
}

/// **A stored row at a handle the build supplies is named, and left alone,
/// over the real store** — a crate-narrow suite runs only the fake, and this is
/// the case the fake alone could not have proven wrong about the real thing.
///
/// On its own database: the check reads `list_entities` directly, and a row
/// left behind by another case would be a row this case did not create the
/// collision against.
#[tokio::test]
async fn dolt_names_a_stored_row_at_a_supplied_handle_and_leaves_it_alone() {
    let pool = shared_database("provision-collision")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;

    memory::a_stored_row_at_a_supplied_handle_is_named_and_left_alone(&folded_over(&pool).await)
        .await;
}

/// **…and every entity read counted in one place, over the real store.**
///
/// A database of its own, because the case is the one a sabotage is aimed at:
/// sharing a run with the specs above would let their assertions answer for
/// it, and a verdict about somebody else's case measures nothing.
#[tokio::test]
async fn dolt_answers_every_entity_read_for_a_supplied_record() {
    let pool = shared_database("suppliedreads")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;

    let supplied = Provisions::new(vec![Provision::record(
        jojobot_domain::memory::Entity {
            folded_names: Vec::new(),
            id: EntityId(memory::SUPPLIED_VIEW_FOR_THE_GUARD_SPECS.into()),
            kind: jojobot_domain::memory::EntityKind::VIEW,
            name: "The Loops".into(),
            aliases: Vec::new(),
            source: "jojobot".into(),
            crm: None,
            parent: None,
            boot: Default::default(),
            merged_into: None,
            badge: None,
            archived: None,
        },
        std::collections::BTreeMap::new(),
    )]);
    let known = jojobot_adapters::testing::TestStore::knowing(&pool, supplied).await;

    memory::every_entity_read_answers_for_a_supplied_record(&*known).await;
}

/// **…and every existence-gated read answers alike for a stored record and a
/// supplied one, over the real store.**
///
/// A database of its own, for the same reason the case above gets one: this
/// is the case a sabotage is aimed at, and sharing a run would let an
/// unrelated assertion answer for it.
#[tokio::test]
async fn dolt_answers_every_gated_read_alike_stored_and_supplied() {
    let pool = shared_database("gatedreadspaired")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;

    let supplied = Provisions::new(vec![Provision::record(
        jojobot_domain::memory::Entity {
            folded_names: Vec::new(),
            id: EntityId(memory::SUPPLIED_VIEW_FOR_THE_GUARD_SPECS.into()),
            kind: jojobot_domain::memory::EntityKind::VIEW,
            name: "The Loops".into(),
            aliases: Vec::new(),
            source: "jojobot".into(),
            crm: None,
            parent: None,
            boot: Default::default(),
            merged_into: None,
            badge: None,
            archived: None,
        },
        std::collections::BTreeMap::new(),
    )]);
    let known = jojobot_adapters::testing::TestStore::knowing(&pool, supplied).await;

    memory::a_captured_claim_reads_through_every_gated_read_stored_and_supplied(&*known, &*known)
        .await;
}

/// TEMPORARY(9.3.4) kept witness: W: Stored/Supplied edit mount (Dolt).
/// **…and an edit on a claim lands alike for a stored record and a supplied
/// one, over the real store.**
///
/// A database of its own, for the same reason the two cases above get one.
#[tokio::test]
async fn dolt_lands_an_edit_alike_stored_and_supplied() {
    let pool = shared_database("editlandspaired")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;

    let supplied = Provisions::new(vec![Provision::record(
        jojobot_domain::memory::Entity {
            folded_names: Vec::new(),
            id: EntityId(memory::SUPPLIED_VIEW_FOR_THE_GUARD_SPECS.into()),
            kind: jojobot_domain::memory::EntityKind::VIEW,
            name: "The Loops".into(),
            aliases: Vec::new(),
            source: "jojobot".into(),
            crm: None,
            parent: None,
            boot: Default::default(),
            merged_into: None,
            badge: None,
            archived: None,
        },
        std::collections::BTreeMap::new(),
    )]);
    // An edit is decided over the State a writer holds, so both ends write through one
    // store that knows what the build supplies.
    jojobot_adapters::testing::TestStore::knowing(&pool, supplied.clone()).await;
    let known = Folded::new(Arc::new(
        DoltMemory::open(pool).journaled().knowing(supplied),
    ));
    known.rebuild().await.expect("the image fills");

    memory::an_edit_on_a_captured_claim_lands_stored_and_supplied(&known, &known).await;
}

/// TEMPORARY(9.3.4) kept witness: W: Stored/Supplied retract mount (Dolt).
/// **…and a retraction on a claim lands alike for a stored record and a
/// supplied one, over the real store.**
///
/// A database of its own, for the same reason the two cases above get one.
#[tokio::test]
async fn dolt_lands_a_retraction_alike_stored_and_supplied() {
    let pool = shared_database("retractionlandspaired")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;

    let supplied = Provisions::new(vec![Provision::record(
        jojobot_domain::memory::Entity {
            folded_names: Vec::new(),
            id: EntityId(memory::SUPPLIED_VIEW_FOR_THE_GUARD_SPECS.into()),
            kind: jojobot_domain::memory::EntityKind::VIEW,
            name: "The Loops".into(),
            aliases: Vec::new(),
            source: "jojobot".into(),
            crm: None,
            parent: None,
            boot: Default::default(),
            merged_into: None,
            badge: None,
            archived: None,
        },
        std::collections::BTreeMap::new(),
    )]);
    // A retraction is decided over the State a writer holds, so one writer-backed store
    // that knows the supplied record serves both the stored claim and the supplied one.
    jojobot_adapters::testing::TestStore::knowing(&pool, supplied.clone()).await;
    let known = Folded::new(Arc::new(
        DoltMemory::open(pool).journaled().knowing(supplied),
    ));
    known.rebuild().await.expect("the image fills");

    memory::a_retraction_on_a_captured_claim_lands_stored_and_supplied(&known, &known).await;
}

/// **…and a fact address minted before a fold, over the real store's own
/// renumbering** — a database of its own, not the shared `run_all` mount,
/// because the fold's renumbering is exactly the state a case sharing a
/// database with dozens of others should not have to reason about.
#[tokio::test]
async fn dolt_names_the_survivor_for_an_address_stale_after_a_fold() {
    let pool = shared_database("staleafterfold")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;

    memory::a_stale_address_after_a_fold_says_where_it_went(&folded_over(&pool).await).await;
}

/// **What the REAL store keeps when the build supplies half the text.**
///
/// The decorator sits above the port and does not care which store answers, so
/// its behaviour is proven against the fake. **What only a store can answer is
/// what ends up in the column** — and that is the claim that matters here,
/// because the whole design rests on the build's half never being written down.
/// A store that quietly kept it would freeze this instance on this build, and
/// every case above would stay green.
///
/// **Three answers, and each covers how the others pass on a build that is
/// wrong.** Without the first, a store that wrote nothing at all would pass.
/// Without the second, a store that kept everything would. Without the third,
/// the case says nothing about what a reader actually gets.
#[tokio::test]
async fn the_real_store_keeps_the_operators_half_and_not_the_builds() {
    let pool = shared_database("provisioned")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;

    const SHIPPED: &str = "You answer in one line unless asked otherwise.";
    let bot = EntityId("bot:gamma".into());
    let bare = jojobot_adapters::testing::TestStore::open(&pool)
        .await
        .into_folded();
    bare.add_entity(jojobot_domain::memory::NewEntity::new(
        bot.clone(),
        "Gamma",
        "jojobot",
    ))
    .await
    .expect("the identity is created")
    .written()
    .expect("an empty board blocks nothing");
    // The writer that holds the log is shut down before the build's text is
    // supplied: one writer holds the log at a time.
    drop(bare);

    let served = jojobot_adapters::testing::legacy::writer_over_knowing(
        &pool,
        Provisions::new(vec![Provision::prose(bot.clone(), SHIPPED)]),
    )
    .await
    .0;
    served
        .set_prose(&bot, "Gamma files the weekly note.", None)
        .await
        .expect("the operator's own half lands");

    // ① What the store kept, read straight out of the column rather than
    // through the layer that would resolve it.
    let kept: String = sqlx::query_scalar("SELECT prose FROM entity WHERE id = ?")
        .bind(bot.as_str())
        .fetch_one(&pool)
        .await
        .expect("the column reads");
    assert_eq!(
        kept.trim(),
        "Gamma files the weekly note.",
        "the operator's half is what the store holds",
    );
    // ② …and the build's half is not in it, which is what makes an upgrade
    // free and this instance unfrozen.
    assert!(
        !kept.contains(SHIPPED),
        "the build's half was written down, so this instance is frozen on this build: {kept}",
    );
    // ③ …while a reader gets both.
    let read = served
        .scan_entity(&bot)
        .await
        .expect("the scan reads")
        .expect("the entity is there")
        .prose;
    assert!(read.contains(SHIPPED) && read.contains("files the weekly note"));
}

/// **A record the build ships is in no table of the real store**, and it still
/// answers the reads a stored one answers.
///
/// The same claim as the case above, for the other shape a provision takes, and
/// the same reason for asking it of a real store: the whole design rests on the
/// build's data never being written down. **Three answers** — the record
/// answers, the store holds no row for it, and a row the operator really wrote
/// is there beside it. Without the third, a store that had lost everything
/// would pass.
#[tokio::test]
async fn a_record_the_build_ships_is_in_no_table_of_the_real_store() {
    let pool = shared_database("supplied")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;

    let shipped = EntityId("view:loops".into());
    let theirs = EntityId("view:my-people".into());
    let supplied = Provisions::new(vec![jojobot_domain::memory::owned::Provision::record(
        jojobot_domain::memory::Entity {
            folded_names: Vec::new(),
            id: shipped.clone(),
            kind: jojobot_domain::memory::EntityKind::VIEW,
            name: "The Loops".into(),
            aliases: Vec::new(),
            source: "jojobot".into(),
            crm: None,
            parent: None,
            boot: Default::default(),
            merged_into: None,
            badge: None,
            archived: None,
        },
        std::collections::BTreeMap::from([("selects".to_string(), "rhythm".to_string())]),
    )]);
    // **Both halves are told the same set**, as the binary wires it: the layer
    // above resolves supplied records into answers, and the store below sees
    // them when its guard asks what exists.
    let bare = jojobot_adapters::testing::TestStore::knowing(&pool, supplied.clone())
        .await
        .into_folded();
    bare.add_entity(jojobot_domain::memory::NewEntity::new(
        theirs.clone(),
        "My People",
        "user-named",
    ))
    .await
    .expect("the operator declares their own")
    .written()
    .expect("an empty board blocks nothing");

    let served = bare;

    // ① The shipped record answers, over the real store.
    assert_eq!(
        served
            .fields(&shipped)
            .await
            .expect("the keys read")
            .get("selects"),
        Some(&"rhythm".to_string()),
    );
    // ② …and the store has no row for it.
    let rows: Vec<String> = sqlx::query_scalar("SELECT id FROM entity WHERE kind = 'view'")
        .fetch_all(&pool)
        .await
        .expect("the table reads");
    assert!(
        !rows.contains(&shipped.to_string()),
        "the build's record was written down, so this instance is frozen on this build: {rows:?}",
    );
    // ③ …while the one the operator declared is a row like any other.
    assert!(
        rows.contains(&theirs.to_string()),
        "the operator's own record is in the table: {rows:?}",
    );

    // 🚨 ④ **A claim may point at it**, over the real store. The guard reads
    // what the store holds, and a guard that could not see what the build
    // supplies refused a claim pointing at a record every read answers for.
    let who = EntityId::person("person:milhouse");
    served
        .add_entity(jojobot_domain::memory::NewEntity::new(
            who.clone(),
            "Milhouse",
            "user-named",
        ))
        .await
        .expect("add_entity ok")
        .written()
        .expect("an empty board blocks nothing");
    let written = served
        .capture(NewFact {
            edge: Some(jojobot_domain::memory::Edge {
                shape: jojobot_domain::memory::EdgeShape::About,
                object: shipped.clone(),
            }),
            ..NewFact::about(
                who,
                "asked for that view twice this week",
                date(2026, 4, 18),
            )
        })
        .await
        .expect("capture ok")
        .written()
        .expect("a claim may point at a record the build ships");
    // **The edge landed rather than being dropped on the way in.**
    assert_eq!(
        written.edge.map(|edge| edge.object),
        Some(shipped),
        "the write was allowed and the link was lost",
    );
}

/// **An owner index that answers for the contract's roster and nothing else.**
///
/// Strict on purpose. A resolver that says yes to everything makes
/// `Guarded::UnknownOwner` unreachable, so the case that proves a box cannot be
/// opened for a stranger would pass over a store that never checks — a green
/// bar wearing a costume. This one holds exactly the handles the suite's
/// precondition names.
struct RosterOnly;

#[async_trait::async_trait]
impl OwnerIndex for RosterOnly {
    async fn look_up(&self, owner: &EntityId) -> Result<OwnerLookup, MailboxError> {
        if mailboxes::OWNERS.contains(&owner.as_str()) {
            return Ok(OwnerLookup::Known);
        }
        // The near misses a real index would find, from the roster it does
        // hold — so a typo comes back with the handle it probably meant rather
        // than an empty list that says nothing.
        let index: Vec<jojobot_domain::memory::Entity> = mailboxes::OWNERS
            .iter()
            .map(|handle| {
                let id = EntityId((*handle).to_string());
                jojobot_domain::memory::Entity {
                    folded_names: Vec::new(),
                    kind: id.kind().expect("the roster's handles are well-formed"),
                    name: id.slug().to_string(),
                    id,
                    aliases: Vec::new(),
                    source: "contract-fixture".into(),
                    crm: None,
                    parent: None,
                    boot: Default::default(),
                    merged_into: None,
                    badge: None,
                    archived: None,
                }
            })
            .collect();
        Ok(OwnerLookup::Unknown(jojobot_domain::memory::guard::screen(
            owner,
            &[],
            &index,
        )))
    }
}

/// The mailbox contract's cases, each against a store of its own.
#[tokio::test]
async fn dolt_satisfies_the_mailbox_contract() {
    let scratch = Scratch::new("mailboxes");
    let mut store = Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store comes up");

    const ROOM: usize = 62;
    let mut prepared = Vec::with_capacity(ROOM);
    for n in 0..ROOM {
        let pool = migrated_database(&store, &format!("mail{n}"))
            .await
            .expect("a database of this case's own");
        migrate::run(&pool).await.expect("the schema");
        booted(&pool).await;
        booted(&pool).await;
        prepared.push(DoltMailboxes::open(pool, Arc::new(RosterOnly)));
    }

    let handed = AtomicUsize::new(0);
    mailboxes::run_all(|| {
        let n = handed.fetch_add(1, Ordering::SeqCst);
        let store = prepared.get(n).cloned().unwrap_or_else(|| {
            panic!(
                "the contract has more cases than this suite prepared stores for \
                 ({ROOM}). Raise ROOM — never let two cases share one store, or one \
                 case's rows start satisfying another's assertions."
            )
        });
        async move { store }
    })
    .await;

    store.stop().await;
}

/// TEMPORARY(9.3.6) kept witness: Mailbox race (nondeterministic: harden or drop).
/// 🚨 **A conflict is not a store failure, and the caller must be told
/// which one happened — the mailbox rail's own copy of the memory rail's
/// case.** The operator's own example: two bots marking ONE message
/// processed at the same moment. A batch of concurrent `mark_processed`
/// calls on one message — the same row, every time. Dolt's own optimistic
/// concurrency rejects every commit but the racers that do not overlap it,
/// with SQLSTATE `40001`, and a rejected one must read back as
/// [`MailboxError::Conflict`], never [`MailboxError::Store`].
///
/// **A batch, not a single pair, for the same reason the session rail's
/// case is one** — `post_message` inserting distinct rows does not
/// reproduce this reliably; `mark_processed` updating the one row every
/// racer shares does.
///
/// **Against the real store on purpose** — see the memory rail's own case
/// for why an in-memory double cannot exercise this branch.
#[tokio::test]
async fn a_mailbox_write_that_conflicts_with_another_is_told_apart_from_a_failed_store() {
    let pool = shared_database("mailbox_conflict_not_a_failure")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let mailboxes_store = DoltMailboxes::open(pool, Arc::new(RosterOnly));

    let owner = EntityId(mailboxes::OWNERS[0].to_string());
    let name = MailboxName("conflict-not-a-failure".into());
    mailboxes_store
        .create_mailbox(&name, &owner, None)
        .await
        .expect("create_mailbox ok")
        .written()
        .expect("nothing collides");

    let sent_at = mailboxes::epoch();
    let posted = mailboxes_store
        .post_message(NewMessage {
            mailbox: name.clone(),
            body: "the message every racer marks processed".into(),
            subject: None,
            sender: owner.to_string(),
            sent_at,
            in_reply_to: None,
            sender_mail_waiting_at_send: None,
            posted_by_session: None,
            supersedes: None,
        })
        .await
        .expect("post_message ok")
        .written()
        .expect("nothing collides");

    let mut handles = Vec::new();
    for i in 0..8 {
        let racer = mailboxes_store.clone();
        let id = posted.id.clone();
        let filed_in = posted.mailbox.clone();
        handles.push(tokio::spawn(async move {
            racer
                .mark_processed(
                    &id,
                    &filed_in,
                    Some(&format!("racer {i}")),
                    jojobot_domain::mailbox::Acting::anyone_anytime(),
                )
                .await
        }));
    }
    let mut landed = 0;
    let mut conflicted = 0;
    for handle in handles {
        match handle.await.expect("a racer task must not panic") {
            Ok(_) => landed += 1,
            Err(MailboxError::Conflict) => conflicted += 1,
            Err(other) => panic!(
                "a racer failed with something other than Conflict, which is the one shape \
                 this proves must not happen: {other:?}"
            ),
        }
    }
    assert!(landed >= 1, "at least one racer must land");
    assert!(
        conflicted >= 1,
        "this case is supposed to exercise the real conflict, and without one there is \
         nothing here for MailboxError::Conflict to be proven against"
    );
}

/// The teaching contract's cases, each against a store of its own.
#[tokio::test]
async fn dolt_satisfies_the_teaching_contract() {
    let scratch = Scratch::new("teaching");
    let mut store = Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store comes up");

    const ROOM: usize = 8;
    let mut prepared = Vec::with_capacity(ROOM);
    for n in 0..ROOM {
        let pool = migrated_database(&store, &format!("teach{n}"))
            .await
            .expect("a database of this case's own");
        migrate::run(&pool).await.expect("the schema");
        let log = WriterLog::open(pool, Writer::default())
            .await
            .expect("the writer log opens");
        prepared.push(
            LoggedTeachings::open(Arc::new(log), &[])
                .await
                .expect("the teaching log opens"),
        );
    }

    let handed = AtomicUsize::new(0);
    teachings::run_all(|| {
        let n = handed.fetch_add(1, Ordering::SeqCst);
        let store = prepared.get(n).cloned().unwrap_or_else(|| {
            panic!(
                "the contract has more cases than this suite prepared stores for \
                 ({ROOM}). Raise ROOM — never let two cases share one store, or one \
                 case's rows start satisfying another's assertions."
            )
        });
        async move { store }
    })
    .await;

    store.stop().await;
}

/// 🚨 **The claim keeps the moment it was taken in, and an edit does not touch
/// it — read from the State.**
///
/// The moment is the claim's own `inserted_at`, which the revised claim carries
/// whole in its event. A claim read that took the moment from the edit would
/// answer the edit's, so the case reads it before and after. It no longer reads
/// the `fact.inserted_at` column: the claim rows stop (step 5c), and the backfill
/// cases that copy from that column over old rows stay with their own seeds
/// (rule 289).
#[tokio::test]
async fn an_edit_does_not_re_stamp_the_claims_own_moment() {
    let pool = shared_database("restamp")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let opened = jojobot_adapters::testing::TestStore::open(&pool).await;
    let reads = opened.reads.clone();
    let memory = opened;

    let subject = EntityId::person("person:contract-kept-alpha");
    memory
        .writes
        .add_entity(NewEntity::new(subject.clone(), "Kept Alpha", "fixture"))
        .await
        .expect("add_entity ok")
        .written()
        .expect("the guard waves it through");
    let claim = memory
        .writes
        .capture(NewFact::about(
            subject.clone(),
            "was at the fair",
            date(2026, 8, 10),
        ))
        .await
        .expect("capture ok")
        .written()
        .expect("the guard waves it through");

    let stamped_at = || async {
        reads
            .recall(&subject)
            .await
            .expect("the State reads the thing")
            .into_iter()
            .find(|fact| fact.id == claim.id)
            .expect("the claim is read")
            .inserted_at
    };
    let taken_in = stamped_at().await;
    assert!(
        taken_in.is_some(),
        "the store did not stamp when it took the record in, so this case pins nothing",
    );

    memory
        .writes
        .update_fact(
            &claim.address(),
            FactPatch {
                content: Some("was never at the fair".into()),
                provenance: Some(Provenance::Inference),
                ..Default::default()
            },
            &EntityId("bot:sigma".into()),
        )
        .await
        .expect("update_fact ok")
        .written()
        .expect("the guard waves it through");

    assert_eq!(
        stamped_at().await,
        taken_in,
        "an edit re-stamped the moment jojobot took the record in",
    );
}

/// **A folded value's backing carries the note the record it came from
/// carries.**
///
/// 🚨 **The real store answers this over a DIFFERENT path from the double.**
/// `DoltMemory` overrides `backing` and folds `KeyWrite`s read off a join; a
/// store with no override walks `FieldWrite`s instead. **Both produce a
/// `FieldBacking` and only one of them is exercised by any in-process case**,
/// so a note that reached the second and not the first would be invisible
/// everywhere but production.
///
/// **Both halves**, because a build that always emits the note satisfies the
/// positive on its own.
#[tokio::test]
async fn a_folded_values_backing_carries_the_note_its_record_carries() {
    let pool = shared_database("noted")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let memory = jojobot_adapters::testing::TestStore::open(&pool).await;

    let subject = EntityId::person("person:contract-noted-alpha");
    memory
        .writes
        .add_entity(NewEntity::new(subject.clone(), "Noted Alpha", "fixture"))
        .await
        .expect("add_entity ok")
        .written()
        .expect("the guard waves it through");

    let with_a_note = memory::state(NewFact {
        details: Some("exact day not given, approximated as mid-summer".into()),
        fields: [("moved_in".to_string(), "2026-08-15".to_string())]
            .into_iter()
            .collect(),
        ..NewFact::about(subject.clone(), "when they moved in", date(2026, 8, 15))
    });
    memory
        .writes
        .capture(with_a_note)
        .await
        .expect("capture ok")
        .written()
        .expect("the guard waves it through");

    let plain = memory::state(NewFact {
        fields: [("rent".to_string(), "950".to_string())]
            .into_iter()
            .collect(),
        ..NewFact::about(subject.clone(), "what the rent is", date(2026, 8, 15))
    });
    memory
        .writes
        .capture(plain)
        .await
        .expect("capture ok")
        .written()
        .expect("the guard waves it through");

    let backing = memory.reads.backing(&subject).await.expect("backing reads");

    let moved_in = backing
        .get("moved_in")
        .expect("the value that has a note is backed");
    assert_eq!(
        moved_in.note.as_deref(),
        Some("exact day not given, approximated as mid-summer"),
        "the real store drops the note its record carries",
    );
    let rent = backing.get("rent").expect("the plain value is backed");
    assert_eq!(
        rent.note, None,
        "a record with no note produced one anyway: {:?}",
        rent.note,
    );
}

/// **A store acting out a day stamps that day**, in the two moments that say when
/// jojobot took a record in and when a write of it happened.
///
/// ⚠️ **The fake cannot answer this.** Both moments are stamped by this adapter
/// and no caller can name either — so a case over the double would only prove the
/// double stamps what the double stamps. This is the half that says the real store
/// moved.
///
/// **Both moments are read from the State**, as the claim's own `inserted_at` and
/// the first write's `written_at`: the claim rows stop (step 5c), and a column no
/// reader answers from is not what is under test (rule 289).
#[tokio::test]
async fn a_store_acting_out_a_day_stamps_that_day() {
    const JUNE: &str = "2026-06-01";

    let pool = shared_database("acting")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let day = || jojobot_domain::clock::Clock::stating(JUNE.parse().expect("a day"));
    let dolt = Arc::new(DoltMemory::open(pool.clone()).on_clock(day()).journaled());
    let opened = jojobot_adapters::testing::TestStore::over(&pool, dolt.clone()).await;
    let reads = opened.reads.clone();
    let memory = {
        let mut kept = opened;
        kept.writes = kept.at(day());
        kept
    };

    let subject = EntityId::person("person:contract-acting-beta");
    memory
        .writes
        .add_entity(NewEntity::new(subject.clone(), "Acting Beta", "fixture"))
        .await
        .expect("add_entity ok")
        .written()
        .expect("the guard waves it through");
    let claim = memory
        .writes
        .capture(NewFact::about(
            subject.clone(),
            "ate an apple",
            date(2026, 6, 1),
        ))
        .await
        .expect("capture ok")
        .written()
        .expect("the guard waves it through");

    let taken_in = reads
        .recall(&subject)
        .await
        .expect("the State reads the thing")
        .into_iter()
        .find(|fact| fact.id == claim.id)
        .expect("the claim is read")
        .inserted_at
        .expect("the store stamps when it took the record in");
    assert!(
        taken_in.to_string().starts_with(JUNE),
        "the store stamped when it took the record in on the wall clock: {taken_in}",
    );

    let written_at = reads
        .claim_history(&claim.address())
        .await
        .expect("the chain is readable")
        .into_iter()
        .next()
        .expect("a claim holds a first write")
        .written_at
        .expect("the store stamps when the write happened");
    assert!(
        written_at.to_string().starts_with(JUNE),
        "the store stamped the write itself on the wall clock: {written_at}",
    );
}

/// 🚨 **The backfill is what keeps a claim written before the substrate
/// readable, and this is what goes red without it.**
///
/// A claim read is projected from `fact_write`. A claim's own row is still
/// written and nothing reads it, so a claim with no write behind it is not a
/// claim that reads partially — **it does not read at all**. Every claim in
/// every store that predates the substrate is in exactly that state until the
/// backfill runs, which makes the backfill load-bearing rather than tidy.
///
/// **The state is reached by taking the writes off a claim the store wrote
/// itself**, so the row under test is a row this store produced rather than
/// one this case hand-assembled. Its neighbour keeps its writes and stays
/// readable, which says the projection went dark for THAT claim rather than
/// for the read.
///
/// ⚠️ **The positive is the half that gives it meaning**: the same claim comes
/// back WHOLE once the backfill has run — whole meaning every column, asserted
/// against the claim as it read before its writes were taken away. A negative
/// alone passes against a build where every read is broken.
///
/// **The backfill runs through the runner rather than as loose SQL.** The
/// ledger row goes and `migrate::run` is called again, so what fills the
/// substrate here is the migration this build ships, on the path a start takes.
#[tokio::test]
async fn the_backfill_is_what_makes_a_claim_older_than_the_substrate_readable() {
    let pool = shared_database("backfill")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let memory = DoltMemory::open(pool.clone());

    let subject = EntityId::person("person:contract-backfill-alpha");
    jojobot_adapters::testing::legacy::seed_entity_rows(
        &pool,
        NewEntity::new(subject.clone(), "Backfill Alpha", "fixture"),
    )
    .await
    .expect("the row is seeded");

    // **A claim carrying more than its words**, because "whole" is every column
    // the backfill copies and a bare content would be satisfied by a fill that
    // dropped the rest.
    let claim = memory
        .seed_capture(NewFact {
            details: Some("and stayed for the whole afternoon".into()),
            provenance: jojobot_domain::memory::Provenance::Testimony,
            stale_after: Some(date(2027, 1, 1)),
            ..NewFact::about(subject.clone(), "was at the fair", date(2026, 8, 10))
        })
        .await
        .expect("capture ok")
        .written()
        .expect("the guard waves it through");
    let neighbour = memory
        .seed_capture(NewFact::about(
            subject.clone(),
            "walked home afterwards",
            date(2026, 8, 10),
        ))
        .await
        .expect("capture ok")
        .written()
        .expect("the guard waves it through");

    let before = memory
        .recall(&subject)
        .await
        .expect("a plain read")
        .into_iter()
        .find(|f| f.id == claim.id)
        .expect("the claim reads before anything is taken away");

    // **The state every claim written before the substrate is in**: a row with
    // no write behind it.
    let badge = badge_of(&pool, subject.as_str()).await;
    sqlx::query("DELETE FROM fact_write WHERE entity = ? AND fact_id = ?")
        .bind(&badge)
        .bind(claim.id.as_str())
        .execute(&pool)
        .await
        .expect("the substrate is writable");
    let row: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM fact WHERE entity = ? AND id = ?")
        .bind(&badge)
        .bind(claim.id.as_str())
        .fetch_one(&pool)
        .await
        .expect("the row is readable");
    assert_eq!(
        row, 1,
        "the claim's own row went with its writes, so the case is about a deleted row rather \
         than an empty substrate",
    );

    let dark = memory.recall(&subject).await.expect("a plain read");
    assert!(
        !dark.iter().any(|f| f.id == claim.id),
        "a claim with no write behind it read back, so the reads are not projected and the \
         backfill gates nothing: {dark:?}",
    );
    assert!(
        dark.iter().any(|f| f.id == neighbour.id),
        "the claim that kept its writes went dark too, so the read is broken rather than the \
         substrate empty: {dark:?}",
    );

    // **The backfill, through the runner, with its own shipped SQL.** The
    // ledger row is what makes a migration already-run, so taking it off is
    // what asks for one again.
    //
    // 🚨 **A step older than a rename has to be replayed against the schema it
    // was written for.** `0035` selects the claim's date under the name it had
    // then, and `0039`/`0040` renamed it since. **So the replay puts the two
    // columns back, asks for all three steps, and the renames carry the schema
    // forward again** — the store ends where it started and the backfill ran
    // its own text, which is the whole point of going through the runner.
    //
    // ⚠️ **This is a test technique and not a recovery procedure.** Nothing
    // outside `#[cfg(test)]` deletes a row from `schema_migration`; the running
    // code only ever clears the interruption marker beside it. An ordinary
    // start applies the set in order, so `0035` meets the old name where it
    // really runs and never meets the new one.
    for table in ["fact", "fact_write"] {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "ALTER TABLE {table} RENAME COLUMN recorded_at TO date"
        )))
        .execute(&pool)
        .await
        .expect("the schema goes back to what the frozen step was written for");
    }
    for version in [
        "0035_fact_write_backfill",
        "0039_fact_recorded_at",
        "0040_fact_write_recorded_at",
    ] {
        for table in ["schema_migration", "schema_migration_begun"] {
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "DELETE FROM {table} WHERE version = ?"
            )))
            .bind(version)
            .execute(&pool)
            .await
            .expect("the ledger is writable");
        }
    }
    let applied = migrate::run(&pool).await.expect("the backfill runs again");
    assert!(
        applied.contains(&"0035_fact_write_backfill".to_string()),
        "the backfill did not run, so what follows says nothing about it: {applied:?}",
    );
    // **And the schema came forward again**, so every assertion below reads the
    // store the rest of this suite reads rather than a half-migrated one.
    assert!(
        applied.contains(&"0039_fact_recorded_at".to_string())
            && applied.contains(&"0040_fact_write_recorded_at".to_string()),
        "the renames did not replay, so the store is left on the old names: {applied:?}",
    );

    let after = memory
        .recall(&subject)
        .await
        .expect("a plain read")
        .into_iter()
        .find(|f| f.id == claim.id)
        .expect("the backfill did not make the claim readable again");
    assert_eq!(
        after, before,
        "the claim came back changed, so the backfill fills the substrate with less than the \
         row holds",
    );
}

/// 🚨 **A row carrying a retired status is rewritten to `archived` on disk**,
/// not only read that way.
///
/// `FactStatus::from_token` already maps `superseded`, `retracted` and
/// `negated` to `archived` on the way in, so a read is correct without this.
/// The backfill is what makes the SPELLING on disk say what the store now
/// means, over both tables that carry a status: `fact`, the current
/// snapshot, and `fact_write`, which keeps its own copy per write.
#[tokio::test]
async fn the_backfill_rewrites_every_retired_status_to_archived() {
    let pool = shared_database("statusarchived")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let subject = EntityId::person("person:contract-status-archived-alpha");
    jojobot_adapters::testing::legacy::seed_entity_rows(
        &pool,
        NewEntity::new(subject.clone(), "Status Archived Alpha", "fixture"),
    )
    .await
    .expect("the row is seeded");
    // The rows are planted by hand: a live write no longer makes them.
    let claim = DoltMemory::open(pool.clone())
        .seed_capture(NewFact::about(
            subject.clone(),
            "was a member",
            date(2026, 8, 10),
        ))
        .await
        .expect("capture ok")
        .written()
        .expect("the guard waves it through");

    // **The badge, because the fact tables key on it, not on the handle.**
    let badge: (String,) = sqlx::query_as("SELECT badge FROM entity WHERE id = ?")
        .bind(subject.as_str())
        .fetch_one(&pool)
        .await
        .expect("the entity is readable");

    // **A row from before the two marks collapsed**, staged past the domain
    // layer exactly as the rename-replay case above stages a schema from
    // before a rename — this is what a real pre-migration row looks like.
    sqlx::query("UPDATE fact SET status = 'superseded' WHERE entity = ? AND id = ?")
        .bind(&badge.0)
        .bind(claim.id.as_str())
        .execute(&pool)
        .await
        .expect("the row is writable");
    sqlx::query("UPDATE fact_write SET status = 'superseded' WHERE entity = ? AND fact_id = ?")
        .bind(&badge.0)
        .bind(claim.id.as_str())
        .execute(&pool)
        .await
        .expect("the row is writable");

    for version in [
        "0046_fact_status_archived",
        "0047_fact_write_status_archived",
    ] {
        for table in ["schema_migration", "schema_migration_begun"] {
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "DELETE FROM {table} WHERE version = ?"
            )))
            .bind(version)
            .execute(&pool)
            .await
            .expect("the ledger is writable");
        }
    }
    let applied = migrate::run(&pool).await.expect("the backfill runs again");
    assert!(
        applied.contains(&"0046_fact_status_archived".to_string())
            && applied.contains(&"0047_fact_write_status_archived".to_string()),
        "the backfill did not run, so what follows says nothing about it: {applied:?}",
    );

    let fact_status: (String,) =
        sqlx::query_as("SELECT status FROM fact WHERE entity = ? AND id = ?")
            .bind(&badge.0)
            .bind(claim.id.as_str())
            .fetch_one(&pool)
            .await
            .expect("the row is readable");
    assert_eq!(
        fact_status.0, "archived",
        "fact still carries the retired spelling on disk",
    );
    let write_status: (String,) =
        sqlx::query_as("SELECT status FROM fact_write WHERE entity = ? AND fact_id = ?")
            .bind(&badge.0)
            .bind(claim.id.as_str())
            .fetch_one(&pool)
            .await
            .expect("the row is readable");
    assert_eq!(
        write_status.0, "archived",
        "fact_write still carries the retired spelling on disk",
    );
}

/// **A memory over a database of its own, holding one thing: Gamma.**
async fn a_memory_with_gamma() -> (TestStore, jojobot_domain::log::claims::Reads, EntityId) {
    let pool = shared_database("memory1")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;

    let opened = jojobot_adapters::testing::TestStore::open(&pool).await;
    let dolt = opened.reads.clone();
    let memory = opened;
    let gamma = EntityId::person("person:gamma");
    memory
        .writes
        .add_entity(NewEntity::new(gamma.clone(), "Gamma", "user-named"))
        .await
        .expect("add ok")
        .written()
        .expect("not blocked");
    (memory, dolt, gamma)
}

/// TEMPORARY(9.3.5) kept witness: W: SQL fast path hit.
/// **A `fields` hit never pays for a listing of every entity.** `resolve`
/// answers a live handle from one targeted row; the full listing exists only
/// to say what a name that answered to nothing resembles, and a hit never
/// needs that question asked.
#[tokio::test]
async fn a_fields_hit_answers_with_no_full_listing() {
    let (memory, dolt, gamma) = a_memory_with_gamma().await;
    memory
        .writes
        .capture(memory::state(NewFact {
            fields: std::collections::BTreeMap::from([(
                "due_on".to_string(),
                "2026-09-14".to_string(),
            )]),
            ..NewFact::about(gamma.clone(), "seeded", date(2026, 9, 1))
        }))
        .await
        .expect("capture ok")
        .written()
        .expect("not blocked");

    let fields = dolt.fields(&gamma).await.expect("fields ok");
    assert_eq!(
        fields.get("due_on"),
        Some(&"2026-09-14".to_string()),
        "the hit answers correctly"
    );
}

/// TEMPORARY(9.3.5) kept witness: W: SQL fast path miss.
/// **A `fields` miss still comes back with its near candidates.** The fix
/// above defers the full listing to the miss branch rather than removing it
/// — the refusal's whole value is naming a way forward, and that still needs
/// the picture a hit does not.
#[tokio::test]
async fn a_fields_miss_still_answers_with_its_near_candidates() {
    let scratch = Scratch::new("resolve_miss");
    let mut store = Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store comes up");
    let pool = migrated_database(&store, "memory")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;

    let memory = jojobot_adapters::testing::TestStore::open(&pool).await;
    let gamma = EntityId::person("person:gamma");
    memory
        .writes
        .add_entity(NewEntity::new(gamma.clone(), "Gamma", "user-named"))
        .await
        .expect("add ok")
        .written()
        .expect("not blocked");

    // The positive control: the read over the State holds the thing the add landed in.
    memory
        .reads
        .fields(&gamma)
        .await
        .expect("the thing the add landed in is read");

    // One letter off — near enough for the screen to find it, far enough
    // that the direct row lookups in resolve_by_id/resolve_by_badge miss.
    let near_miss = EntityId::person("person:gama");
    let err = memory
        .reads
        .fields(&near_miss)
        .await
        .expect_err("an unwritten near-miss handle must not resolve");
    match err {
        MemoryError::UnknownEntity { nearest, .. } => assert!(
            !nearest.is_empty(),
            "a near-miss must still come back with candidates, not an empty list"
        ),
        other => panic!("expected UnknownEntity, got {other:?}"),
    }

    store.stop().await;
}

/// **A role renewed off the log and then merged into an ordinary thing does not
/// carry its renewal.** The renewal keeps its moment in the heartbeat home and
/// appends no event, and a merge keeps the survivor's own renewal and drops the
/// folded role's: nothing is compared between them. The survivor holds the moment of
/// the claim it inherited, and a holder query of the lease moment answers as the
/// full read does.
#[tokio::test]
async fn a_renewed_role_merged_into_a_thing_does_not_carry_its_renewal() {
    use jojobot_domain::memory::filter::Test;
    use jojobot_domain::memory::holders::holding_by_reading;
    use jojobot_domain::memory::{Guarded, NewEntity, NewFact};
    use jojobot_domain::session::role_write::RoleWrite;
    use jojobot_domain::session::{ROLE_CLAIMED_AT, ROLE_HOLDER};

    let scratch = Scratch::new("lease_renewal_merged");
    let mut store = jojobot_adapters::testing::start_unhurried(&scratch.0, free_port())
        .await
        .expect("the store comes up");
    let pool = store
        .database_with("memory", 16)
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let memory = jojobot_adapters::testing::TestStore::open(&pool).await;
    let reads = memory.reads.clone();

    let bot = EntityId("bot:contract-lease-holder".into());
    memory
        .writes
        .add_entity(NewEntity::new(
            bot.clone(),
            "Contract Lease Merged",
            "user-named",
        ))
        .await
        .expect("add ok")
        .written()
        .expect("not blocked");
    let role = EntityId("role:gamma".into());
    memory
        .writes
        .add_entity(NewEntity {
            parent: Some(bot.clone()),
            ..NewEntity::new(role.clone(), "lease-merged", "contract-fixture")
        })
        .await
        .expect("add ok")
        .written()
        .expect("not blocked");
    let survivor = EntityId("person:homer".into());
    memory
        .writes
        .add_entity(NewEntity::new(
            survivor.clone(),
            "Contract Lease Survivor",
            "user-named",
        ))
        .await
        .expect("add ok")
        .written()
        .expect("not blocked");
    let t0 = jiff::Timestamp::now() - jiff::SignedDuration::from_mins(10);
    let fields_at = |at: jiff::Timestamp| {
        std::collections::BTreeMap::from([
            (ROLE_HOLDER.to_string(), "delta".to_string()),
            (ROLE_CLAIMED_AT.to_string(), at.to_string()),
        ])
    };
    let claim = memory
        .writes
        .capture(memory::state(NewFact {
            fields: fields_at(t0),
            ..NewFact::about(role.clone(), "delta claims the role", date(2026, 9, 1))
        }))
        .await
        .expect("capture ok")
        .written()
        .expect("not blocked");

    let folded = memory;

    let lease_writes = || async {
        reads
            .history(&role, ROLE_CLAIMED_AT)
            .await
            .expect("the writes of the lease moment read")
            .len()
    };
    let writes_before = lease_writes().await;
    let t1 = t0 + jiff::SignedDuration::from_mins(6);
    // The State is built from the log, which holds the moment the role was claimed
    // at and none after it.
    let events_before = jojobot_adapters::testing::claims_events(&pool).await;
    let log_text = format!("{events_before:?}");
    assert!(log_text.contains(&t0.to_string()), "the log holds t0");
    let renewed = as_the_engine(
        folded.writes.update_fact(
            &claim.address(),
            RoleWrite::Renew {
                claimant: "delta",
                at: t1,
            }
            .patch("lease-merged"),
            &bot,
        ),
    )
    .await
    .expect("update ok");
    assert!(matches!(renewed, Guarded::Written(_)), "{renewed:?}");
    // The renewal appended no write: the plain renewal the case is about, which
    // the log never sees.
    assert_eq!(
        lease_writes().await,
        writes_before,
        "the renewal appended a write"
    );
    let events_after = jojobot_adapters::testing::claims_events(&pool).await;
    assert_eq!(
        events_after.len(),
        events_before.len(),
        "the renewal appended an event"
    );
    assert!(
        !format!("{events_after:?}").contains(&t1.to_string()),
        "the log holds the renewed moment, which only the store holds"
    );

    folded
        .writes
        .merge(
            &role,
            &survivor,
            Some("a role filed as a person"),
            date(2026, 9, 3),
            &bot,
            None,
        )
        .await
        .expect("the merge lands");

    for test in [
        Test::Equals(t1.to_string()),
        Test::Equals(t0.to_string()),
        Test::NotEquals(t0.to_string()),
    ] {
        let asked = folded
            .reads
            .keys_holding(ROLE_CLAIMED_AT, &test, None)
            .await
            .expect("who holds");
        let read = holding_by_reading(&*folded.folded, ROLE_CLAIMED_AT, &test, None)
            .await
            .expect("the full read");
        assert_eq!(asked, read, "{test:?}");
    }
    let claim_holders = folded
        .reads
        .keys_holding(ROLE_CLAIMED_AT, &Test::Equals(t0.to_string()), None)
        .await
        .expect("who holds");
    assert!(
        claim_holders.contains(&survivor),
        "the survivor holds the claim's moment: {claim_holders:?}"
    );
    let renewed_holders = folded
        .reads
        .keys_holding(ROLE_CLAIMED_AT, &Test::Equals(t1.to_string()), None)
        .await
        .expect("who holds");
    assert!(
        !renewed_holders.contains(&survivor),
        "the folded role's renewal is dropped: {renewed_holders:?}"
    );

    store.stop().await;
}

/// **A store with roles to merge, and the calls that claim and renew them.** Each
/// call takes a role by its slug, and claims or renews it with the moment it is
/// given, so a case orders the writes by the moments the store stamps and not by
/// the values it holds.
struct LeaseWorld {
    store: Dolt,
    folded: TestStore,
    bot: EntityId,
    claims: std::collections::BTreeMap<String, jojobot_domain::memory::Fact>,
}

impl LeaseWorld {
    async fn start(name: &str, roles: &[&str], things: &[&str]) -> Self {
        use jojobot_domain::memory::NewEntity;

        let scratch = Scratch::new(name);
        let store = Dolt::start(&scratch.0, free_port())
            .await
            .expect("the store comes up");
        let pool = store
            .database("memory")
            .await
            .expect("a database of this case's own");
        migrate::run(&pool).await.expect("the schema");
        booted(&pool).await;
        let bot = EntityId("bot:contract-lease-holder".into());
        // The rows are seeded the way a store from before the log holds them: the
        // writer opened over them below imports them as its State.
        jojobot_adapters::testing::legacy::seed_entity_rows(
            &pool,
            NewEntity::new(bot.clone(), "Contract Lease World", "user-named"),
        )
        .await
        .expect("the holder is seeded");
        for slug in roles {
            jojobot_adapters::testing::legacy::seed_entity_rows(
                &pool,
                NewEntity {
                    parent: Some(bot.clone()),
                    ..NewEntity::new(EntityId(format!("role:{slug}")), *slug, "contract-fixture")
                },
            )
            .await
            .expect("the role is seeded");
        }
        for handle in things {
            jojobot_adapters::testing::legacy::seed_entity_rows(
                &pool,
                NewEntity::new(EntityId((*handle).into()), *handle, "user-named"),
            )
            .await
            .expect("the thing is seeded");
        }
        jojobot_adapters::testing::legacy::import_claims_now(&pool).await;
        let folded =
            TestStore::over_begun_log(&pool, Arc::new(DoltMemory::open(pool.clone()).journaled()))
                .await;
        Self {
            store,
            folded,
            bot,
            claims: Default::default(),
        }
    }

    fn lease(at: jiff::Timestamp) -> std::collections::BTreeMap<String, String> {
        use jojobot_domain::session::{ROLE_CLAIMED_AT, ROLE_HOLDER};
        std::collections::BTreeMap::from([
            (ROLE_HOLDER.to_string(), "delta".to_string()),
            (ROLE_CLAIMED_AT.to_string(), at.to_string()),
        ])
    }

    async fn claim(&mut self, slug: &str, at: jiff::Timestamp) {
        use jojobot_domain::memory::NewFact;

        let role = EntityId(format!("role:{slug}"));
        let fact = self
            .folded
            .writes
            .capture(memory::state(NewFact {
                fields: Self::lease(at),
                ..NewFact::about(role, "delta claims the role", date(2026, 9, 1))
            }))
            .await
            .expect("capture ok")
            .written()
            .expect("not blocked");
        self.claims.insert(slug.to_string(), fact);
    }

    async fn renew(&self, slug: &str, at: jiff::Timestamp) {
        use jojobot_domain::memory::Guarded;
        use jojobot_domain::session::role_write::RoleWrite;

        let renewed = as_the_engine(
            self.folded.writes.update_fact(
                &self.claims[slug].address(),
                RoleWrite::Renew {
                    claimant: "delta",
                    at,
                }
                .patch(slug),
                &self.bot,
            ),
        )
        .await
        .expect("update ok");
        assert!(matches!(renewed, Guarded::Written(_)), "{renewed:?}");
    }

    async fn merge(&self, folded: &str, survivor: &str) {
        self.folded
            .writes
            .merge(
                &EntityId(folded.into()),
                &EntityId(survivor.into()),
                Some("filed twice"),
                date(2026, 9, 3),
                &self.bot,
                None,
            )
            .await
            .expect("the merge lands");
    }

    /// The moment a thing's `claimed_at` reads as, whole through the fold.
    async fn moment_of(&self, handle: &str) -> Option<String> {
        self.folded
            .reads
            .fields(&EntityId(handle.into()))
            .await
            .expect("fields")
            .get(jojobot_domain::session::ROLE_CLAIMED_AT)
            .cloned()
    }
}

/// **A role renewed and merged into a role claimed after the renewal keeps the
/// survivor's claim.** The newest write of the moment wins, as it did when a merge
/// ordered the two writes by their stamps: the renewal is the older write, and
/// carrying it onto the survivor would shorten a live lease.
#[tokio::test]
async fn a_renewal_older_than_the_survivors_claim_does_not_override_it_in_a_merge() {
    let mut world = LeaseWorld::start("lease_renewal_older", &["alpha", "beta"], &[]).await;
    let t0 = jiff::Timestamp::now() - jiff::SignedDuration::from_mins(10);
    let (t_alpha, t_beta) = (
        t0 + jiff::SignedDuration::from_mins(1),
        t0 + jiff::SignedDuration::from_mins(5),
    );
    world.claim("alpha", t0).await;
    world.renew("alpha", t_alpha).await;
    world.claim("beta", t_beta).await;

    world.merge("role:alpha", "role:beta").await;

    assert_eq!(
        world.moment_of("role:beta").await,
        Some(t_beta.to_string()),
        "the survivor's own claim is the newest write of the moment"
    );
    world.store.stop().await;
}

/// **A renewal leaves the claim's own write as it was.** The renewal keeps its
/// moment in the heartbeat home and appends nothing (rule 743): the claim keeps the
/// moment it was made with, the thing serves the renewed one off the State, and the
/// home holds it. The first is read off the State, the last off the home's table.
#[tokio::test]
async fn a_lease_renewal_leaves_the_claims_own_write_as_it_was() {
    use jojobot_domain::memory::{Guarded, NewEntity, NewFact};
    use jojobot_domain::session::role_write::RoleWrite;
    use jojobot_domain::session::{ROLE_CLAIMED_AT, ROLE_HOLDER};

    let pool = shared_database("memory5")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let memory = jojobot_adapters::testing::TestStore::open(&pool).await;
    let reads = memory.reads.clone();

    let bot = EntityId("bot:contract-lease-holder".into());
    memory
        .writes
        .add_entity(NewEntity::new(
            bot.clone(),
            "Contract Lease Holder",
            "user-named",
        ))
        .await
        .expect("add ok")
        .written()
        .expect("not blocked");
    let role = EntityId("role:contract-lease-stamp".into());
    memory
        .writes
        .add_entity(NewEntity {
            parent: Some(bot.clone()),
            ..NewEntity::new(role.clone(), "lease-stamp", "contract-fixture")
        })
        .await
        .expect("add ok")
        .written()
        .expect("not blocked");
    let t0 = jiff::Timestamp::now() - jiff::SignedDuration::from_mins(10);
    let fields_at = |at: jiff::Timestamp| {
        std::collections::BTreeMap::from([
            (ROLE_HOLDER.to_string(), "delta".to_string()),
            (ROLE_CLAIMED_AT.to_string(), at.to_string()),
        ])
    };
    let claim = as_the_engine(memory.writes.capture(NewFact {
        fields: fields_at(t0),
        derived: fields_at(t0).into_keys().collect(),
        ..NewFact::about(role.clone(), "delta claims the role", date(2026, 9, 1))
    }))
    .await
    .expect("capture ok")
    .written()
    .expect("not blocked");

    assert_eq!(
        reads.fields(&role).await.expect("fields").get(ROLE_HOLDER),
        Some(&"delta".to_string()),
        "the claim holds the seat before it is renewed"
    );
    // **The writes of the moment, as the State holds them**: the moment each was
    // taken in is the event's own, and a write that reaches the thing is in the
    // trail of its key.
    let writes_of_the_moment = || async {
        reads
            .history(&role, ROLE_CLAIMED_AT)
            .await
            .expect("the moment's writes read")
    };
    let before = writes_of_the_moment().await;
    assert_eq!(
        before.len(),
        1,
        "the claim wrote the moment once, as a key jojobot computed, which reaches: {before:?}"
    );
    assert!(
        before[0].written_at.is_some(),
        "the claim stamped its moment"
    );

    let renewed = as_the_engine(
        memory.writes.update_fact(
            &claim.address(),
            RoleWrite::Renew {
                claimant: "delta",
                at: t0 + jiff::SignedDuration::from_mins(6),
            }
            .patch("lease-stamp"),
            &bot,
        ),
    )
    .await
    .expect("update ok");
    assert!(matches!(renewed, Guarded::Written(_)), "{renewed:?}");

    let after = writes_of_the_moment().await;
    assert_eq!(after.len(), 1, "the renewal added a write: {after:?}");
    assert_eq!(
        after[0].value,
        Some(t0.to_string()),
        "the renewal changed the row's value"
    );
    assert_eq!(
        after[0].written_at, before[0].written_at,
        "the renewal restamped the claim's own write"
    );
    // The claim's own write is read off the State: its record holds the moment it was
    // made with, the renewal added no claim, and the thing serves the renewed moment.
    let claims = memory.reads.recall(&role).await.expect("recall ok");
    assert_eq!(claims.len(), 1, "the renewal added a claim");
    assert_eq!(
        claims[0].fields.get(ROLE_CLAIMED_AT),
        Some(&t0.to_string()),
        "the renewal changed the claim's own write"
    );
    assert_eq!(
        memory
            .reads
            .fields(&role)
            .await
            .expect("fields ok")
            .get(ROLE_CLAIMED_AT),
        Some(&(t0 + jiff::SignedDuration::from_mins(6)).to_string()),
        "the thing serves the renewed moment"
    );
    // **The row is filed under the role's storage key, which the State gives.** The role was
    // born on the log, so no entity row answers to that key.
    let key = memory
        .reads
        .at(|state| {
            let object = state
                .resolve(role.as_str())
                .expect("the State holds the role")
                .clone();
            jojobot_domain::log::claims::patch_write::storage_key_in(state, &object)
        })
        .expect("the State is read");
    let homes: Vec<(String, String)> =
        sqlx::query_as("SELECT role, moment FROM role_lease_heartbeat")
            .fetch_all(&pool)
            .await
            .expect("the home's rows read");
    assert_eq!(
        homes,
        vec![(
            key.as_str().to_string(),
            (t0 + jiff::SignedDuration::from_mins(6)).to_string()
        )],
        "the home holds one row, filed under the role's storage key, with the renewed moment"
    );
    let rows: Vec<(String,)> = sqlx::query_as("SELECT id FROM entity WHERE badge = ?")
        .bind(key.as_str())
        .fetch_all(&pool)
        .await
        .expect("the entity rows read");
    assert!(
        rows.is_empty(),
        "an entity row answers to the key: {rows:?}"
    );
}

/// **`recall` deferred the same way `fields` did.** Same read, shared with
/// the store's own read-then-fix over every site that built the listing
/// eagerly before a resolve.
#[tokio::test]
async fn a_recall_hit_answers_with_no_full_listing_and_a_miss_still_gets_candidates() {
    let (memory, dolt, gamma) = a_memory_with_gamma().await;
    memory
        .writes
        .capture(NewFact::about(gamma.clone(), "seeded", date(2026, 9, 1)))
        .await
        .expect("capture ok")
        .written()
        .expect("not blocked");

    let facts = dolt.recall(&gamma).await.expect("recall ok");
    assert_eq!(facts.len(), 1, "the hit answers correctly");

    let err = dolt
        .recall(&EntityId::person("person:gama"))
        .await
        .expect_err("an unwritten near-miss handle must not resolve");
    match err {
        MemoryError::UnknownEntity { nearest, .. } => {
            assert!(
                !nearest.is_empty(),
                "a near-miss must still come back with candidates"
            )
        }
        other => panic!("expected UnknownEntity, got {other:?}"),
    }
}

/// **`history` deferred the same way.**
#[tokio::test]
async fn a_history_hit_answers_with_no_full_listing_and_a_miss_still_gets_candidates() {
    let (memory, dolt, gamma) = a_memory_with_gamma().await;
    memory
        .writes
        .capture(memory::state(NewFact {
            fields: std::collections::BTreeMap::from([(
                "due_on".to_string(),
                "2026-09-14".to_string(),
            )]),
            ..NewFact::about(gamma.clone(), "seeded", date(2026, 9, 1))
        }))
        .await
        .expect("capture ok")
        .written()
        .expect("not blocked");

    let writes = dolt.history(&gamma, "due_on").await.expect("history ok");
    assert_eq!(writes.len(), 1, "the hit answers correctly");

    let err = dolt
        .history(&EntityId::person("person:gama"), "due_on")
        .await
        .expect_err("an unwritten near-miss handle must not resolve");
    match err {
        MemoryError::UnknownEntity { nearest, .. } => {
            assert!(
                !nearest.is_empty(),
                "a near-miss must still come back with candidates"
            )
        }
        other => panic!("expected UnknownEntity, got {other:?}"),
    }
}

/// **`backing` deferred the same way.**
#[tokio::test]
async fn a_backing_hit_answers_with_no_full_listing_and_a_miss_still_gets_candidates() {
    let scratch = Scratch::new("resolve_backing");
    let mut store = Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store comes up");
    let pool = migrated_database(&store, "memory")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;

    let opened = jojobot_adapters::testing::TestStore::open(&pool).await;
    let dolt = opened.reads.clone();
    let memory = opened;
    let gamma = EntityId::person("person:gamma");
    memory
        .writes
        .add_entity(NewEntity::new(gamma.clone(), "Gamma", "user-named"))
        .await
        .expect("add ok")
        .written()
        .expect("not blocked");
    memory
        .writes
        .capture(memory::state(NewFact {
            fields: std::collections::BTreeMap::from([(
                "due_on".to_string(),
                "2026-09-14".to_string(),
            )]),
            ..NewFact::about(gamma.clone(), "seeded", date(2026, 9, 1))
        }))
        .await
        .expect("capture ok")
        .written()
        .expect("not blocked");

    let backing = dolt.backing(&gamma).await.expect("backing ok");
    assert_eq!(backing.len(), 1, "the hit answers correctly");

    let err = dolt
        .backing(&EntityId::person("person:gama"))
        .await
        .expect_err("an unwritten near-miss handle must not resolve");
    match err {
        MemoryError::UnknownEntity { nearest, .. } => {
            assert!(
                !nearest.is_empty(),
                "a near-miss must still come back with candidates"
            )
        }
        other => panic!("expected UnknownEntity, got {other:?}"),
    }

    store.stop().await;
}

/// **A deadline on a claim about a person does not make the person owed.** The
/// same case the fake runs, over the real store, because how keys fold onto a
/// thing is the store's answer and not the fake's.
#[tokio::test]
async fn the_real_store_does_not_owe_a_person_for_a_deadline_on_one_claim() {
    let pool = shared_database("owedperson")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;

    memory::a_deadline_on_a_claim_about_a_person_does_not_make_the_person_owed(
        &jojobot_adapters::testing::TestStore::open(&pool)
            .await
            .into_folded(),
    )
    .await;
}

/// **`claim_histories` deferred the same way.**
#[tokio::test]
async fn a_claim_histories_hit_answers_with_no_full_listing_and_a_miss_still_gets_candidates() {
    let (memory, dolt, gamma) = a_memory_with_gamma().await;
    memory
        .writes
        .capture(NewFact::about(gamma.clone(), "seeded", date(2026, 9, 1)))
        .await
        .expect("capture ok")
        .written()
        .expect("not blocked");

    let histories = dolt
        .claim_histories(&gamma)
        .await
        .expect("claim_histories ok");
    assert_eq!(histories.len(), 1, "the hit answers correctly");

    let err = dolt
        .claim_histories(&EntityId::person("person:gama"))
        .await
        .expect_err("an unwritten near-miss handle must not resolve");
    match err {
        MemoryError::UnknownEntity { nearest, .. } => {
            assert!(
                !nearest.is_empty(),
                "a near-miss must still come back with candidates"
            )
        }
        other => panic!("expected UnknownEntity, got {other:?}"),
    }
}

/// **`claim_history` deferred, and it has TWO miss branches**: a handle
/// that does not resolve, and a resolved handle with no writes at that fact
/// id. Both are checked, because the fix moved the listing into both.
#[tokio::test]
async fn a_claim_history_hit_answers_with_no_full_listing_and_both_misses_still_get_candidates_or_repair()
 {
    let (memory, dolt, gamma) = a_memory_with_gamma().await;
    let claim = memory
        .writes
        .capture(NewFact::about(gamma.clone(), "seeded", date(2026, 9, 1)))
        .await
        .expect("capture ok")
        .written()
        .expect("not blocked");

    let writes = dolt
        .claim_history(&FactAddress::new(gamma.clone(), claim.id.clone()))
        .await
        .expect("claim_history ok");
    assert_eq!(writes.len(), 1, "the hit answers correctly");

    // First miss branch: the handle itself does not resolve.
    let err = dolt
        .claim_history(&FactAddress::new(
            EntityId::person("person:gama"),
            claim.id.clone(),
        ))
        .await
        .expect_err("an unwritten near-miss handle must not resolve");
    match err {
        MemoryError::UnknownEntity { nearest, .. } => {
            assert!(
                !nearest.is_empty(),
                "a near-miss must still come back with candidates"
            )
        }
        other => panic!("expected UnknownEntity, got {other:?}"),
    }

    // Second miss branch: the handle resolves, the fact id does not.
    let err = dolt
        .claim_history(&FactAddress::new(
            gamma.clone(),
            jojobot_domain::memory::FactId("f99".into()),
        ))
        .await
        .expect_err("an address with no writes must not resolve");
    assert!(
        matches!(err, MemoryError::UnknownFact { .. }),
        "expected UnknownFact, got {err:?}"
    );
}

/// **The cheap signal [`Memory::write_summary`] answers, against the real
/// store.**
///
/// The pair a caller must be able to trust: unmoved across two calls with
/// nothing written between them, and moved by every kind of write this slice
/// wires the log into — a fact write, and every shape of entity write
/// (creation, prose, rename, archive, merge).
#[tokio::test]
async fn write_summary_answers_the_real_store() {
    let pool = shared_database("write_summary")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    // The empty store is read before a writer opens over it: opening one writes
    // the startup records.
    let bare = DoltMemory::open(pool.clone());

    let empty = bare
        .write_summary()
        .await
        .expect("write_summary ok")
        .expect("the dolt store offers the signal");
    assert_eq!(empty.entities.0, 0, "an empty store has written no entity");
    assert_eq!(empty.facts.0, 0, "an empty store has written no fact");

    // **The unchanged half of the pair.** Nothing wrote between these two
    // calls, so a caller comparing them must see no difference.
    let still_empty = bare
        .write_summary()
        .await
        .expect("write_summary ok")
        .expect("the signal");
    assert_eq!(
        still_empty, empty,
        "nothing was written, so the signal must not move"
    );

    let memory = jojobot_adapters::testing::TestStore::open(&pool)
        .await
        .into_folded();

    // `add_entity` moves the entity half.
    let homer = EntityId::person("person:homer");
    memory
        .add_entity(NewEntity::new(homer.clone(), "Homer", "contract-fixture"))
        .await
        .expect("add_entity ok")
        .written()
        .expect("nothing collides with it");
    let after_add = memory
        .write_summary()
        .await
        .expect("write_summary ok")
        .expect("the signal");
    assert!(
        after_add.entities.0 > empty.entities.0,
        "add_entity did not move the entity count: {after_add:?}"
    );
    // The fact half is not asserted here: a journaled add_entity moves it, a gap
    // carried on its own card (write summary of a journaled add_entity).

    // `capture` moves the fact half.
    memory
        .capture(NewFact::about(
            homer.clone(),
            "keeps a duff in the fridge",
            date(2026, 1, 1),
        ))
        .await
        .expect("capture ok")
        .written()
        .expect("nothing collides with it");
    let after_capture = memory
        .write_summary()
        .await
        .expect("write_summary ok")
        .expect("the signal");
    assert!(
        after_capture.facts.0 > after_add.facts.0,
        "capture did not move the fact count: {after_capture:?}"
    );
    // The entity half is not asserted here: on a journaled store a capture moves it
    // too, the same gap as the add_entity case above.

    // `set_prose` moves the entity half.
    memory
        .set_prose(&homer, "a page somebody wrote", None)
        .await
        .expect("set_prose ok");
    let after_prose = memory
        .write_summary()
        .await
        .expect("write_summary ok")
        .expect("the signal");
    assert!(
        after_prose.entities.0 > after_capture.entities.0,
        "set_prose did not move the entity count: {after_prose:?}"
    );

    // `rename_entity` moves the entity half.
    let renamed = EntityId::person("person:homer-simpson");
    memory
        .rename_entity(
            &homer,
            &renamed,
            None,
            date(2026, 1, 1),
            jojobot_domain::memory::Override::none(),
            None,
        )
        .await
        .expect("rename_entity ok")
        .written()
        .expect("nothing collides with it");
    let after_rename = memory
        .write_summary()
        .await
        .expect("write_summary ok")
        .expect("the signal");
    assert!(
        after_rename.entities.0 > after_prose.entities.0,
        "rename_entity did not move the entity count: {after_rename:?}"
    );

    // `archive_entity` moves the entity half.
    let alpha = EntityId::person("person:alpha");
    memory
        .add_entity(NewEntity::new(alpha.clone(), "Alpha", "contract-fixture"))
        .await
        .expect("add_entity ok")
        .written()
        .expect("nothing collides with it");
    let before_archive = memory
        .write_summary()
        .await
        .expect("write_summary ok")
        .expect("the signal");
    memory
        .archive_entity(&alpha, "a mistaken write", None)
        .await
        .expect("archive_entity ok");
    let after_archive = memory
        .write_summary()
        .await
        .expect("write_summary ok")
        .expect("the signal");
    assert!(
        after_archive.entities.0 > before_archive.entities.0,
        "archive_entity did not move the entity count: {after_archive:?}"
    );

    // `merge` moves the entity half — one write, whatever the sweep's fan-out
    // was (see append_entity_write's own call site in `merge`).
    let beta = EntityId::person("person:beta");
    let gamma = EntityId::person("person:gamma");
    memory
        .add_entity(NewEntity::new(beta.clone(), "Beta", "contract-fixture"))
        .await
        .expect("add_entity ok")
        .written()
        .expect("nothing collides with it");
    memory
        .add_entity(NewEntity::new(gamma.clone(), "Gamma", "contract-fixture"))
        .await
        .expect("add_entity ok")
        .written()
        .expect("nothing collides with it");
    let before_merge = memory
        .write_summary()
        .await
        .expect("write_summary ok")
        .expect("the signal");
    memory
        .merge(
            &beta,
            &gamma,
            None,
            date(2026, 1, 1),
            &EntityId("bot:sigma".into()),
            None,
        )
        .await
        .expect("merge ok");
    let after_merge = memory
        .write_summary()
        .await
        .expect("write_summary ok")
        .expect("the signal");
    assert!(
        after_merge.entities.0 > before_merge.entities.0,
        "merge did not move the entity count: {after_merge:?}"
    );

    // **The hashes are a real store's own answer, not the audit log read
    // twice.** `DOLT_HASHOF_TABLE` is present and has moved across the
    // whole run above, the same shape the counts already proved.
    assert!(
        empty.entity_hash.is_some() && empty.fact_hash.is_some(),
        "the real store offers both table hashes: {empty:?}"
    );
    assert_ne!(
        empty.entity_hash, after_merge.entity_hash,
        "the entity table's own hash did not move across every write above"
    );
    assert_ne!(
        empty.fact_hash, after_capture.fact_hash,
        "the fact table's own hash did not move when a fact was captured"
    );
}

/// **The cheap signal `Sessions::write_summary` answers, against the real
/// store.**
///
/// The pair a caller must be able to trust: unmoved across two calls with
/// nothing written between them, and moved by every kind of write this
/// slice wires the log into. The one pm's dispatch named by hand: a run
/// swept from `active` to `abandoned` writes no journal entry at all, and
/// the signal must still move for it.
///
/// **One exception, added later: `add_served` must NOT move it.** The
/// signal exists to tell the session half of the search index when a full
/// re-read is worth paying for, and `served_chars` is never part of what
/// that index reads — moving the count for it would invalidate every bot's
/// sessions, on every served answer, for a rescan with nothing new to find.
#[tokio::test]
async fn session_write_summary_answers_the_real_store() {
    let pool = shared_database("session_write_summary")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let sessions_store = DoltSessions::open(pool);

    let empty = sessions_store
        .write_summary()
        .await
        .expect("write_summary ok")
        .expect("the dolt store offers the signal");
    assert_eq!(empty.0, 0, "an empty store has written no session");

    // **The unchanged half of the pair.** Nothing wrote between these two
    // calls, so a caller comparing them must see no difference.
    let still_empty = sessions_store
        .write_summary()
        .await
        .expect("write_summary ok")
        .expect("the signal");
    assert_eq!(
        still_empty, empty,
        "nothing was written, so the signal must not move"
    );

    // `begin` moves it.
    let bot = EntityId("bot:gamma".into());
    let started = sessions::epoch();
    let session = sessions_store
        .begin(NewSession {
            bot: bot.clone(),
            sid: Sid("wsm1".into()),
            focus: "working".into(),
            started_at: started,
            timezone: None,
            started_on: None,
            id: None,
            key_hash: None,
        })
        .await
        .expect("begin ok");
    let after_begin = sessions_store
        .write_summary()
        .await
        .expect("write_summary ok")
        .expect("the signal");
    assert!(
        after_begin.0 > empty.0,
        "begin did not move the count: {after_begin:?}"
    );

    // `append` moves it.
    let entry = sessions_store
        .append(
            &session.id,
            NewEntry {
                text: "found the door".into(),
                at: started,
                beat: None,
                on: None,
                closing_focus: None,
                closing: false,
            },
        )
        .await
        .expect("append ok");
    let after_append = sessions_store
        .write_summary()
        .await
        .expect("write_summary ok")
        .expect("the signal");
    assert!(
        after_append.0 > after_begin.0,
        "append did not move the count: {after_append:?}"
    );

    // `amend_last` moves it.
    sessions_store
        .amend_last(&session.id, "found the door, the box and the route")
        .await
        .expect("amend_last ok");
    let after_amend = sessions_store
        .write_summary()
        .await
        .expect("write_summary ok")
        .expect("the signal");
    assert!(
        after_amend.0 > after_append.0,
        "amend_last did not move the count: {after_amend:?}"
    );

    // `amend_beat` moves it — the auto-beat correction path. Append an
    // entry that carries a beat (only those are eligible; `amend_last`
    // already covered a plain entry), checkpoint the signal right there,
    // then correct it: the assertion below isolates `amend_beat`'s own
    // write from the setup `append`'s, which the earlier case already
    // proved moves the count on its own.
    let beat_entry = sessions_store
        .append(
            &session.id,
            NewEntry {
                text: "opened the box".into(),
                at: started,
                beat: Some("test-beat".into()),
                on: None,
                closing_focus: None,
                closing: false,
            },
        )
        .await
        .expect("append ok");
    let after_beat_entry = sessions_store
        .write_summary()
        .await
        .expect("write_summary ok")
        .expect("the signal");
    sessions_store
        .amend_beat(
            &session.id,
            &beat_entry.id,
            "opened the box and read the label",
            started,
        )
        .await
        .expect("amend_beat ok");
    let after_amend_beat = sessions_store
        .write_summary()
        .await
        .expect("write_summary ok")
        .expect("the signal");
    assert!(
        after_amend_beat.0 > after_beat_entry.0,
        "amend_beat did not move the count: {after_amend_beat:?}"
    );

    // `set_focus` moves it.
    sessions_store
        .set_focus(&session.id, "idle, polling the box")
        .await
        .expect("set_focus ok");
    let after_focus = sessions_store
        .write_summary()
        .await
        .expect("write_summary ok")
        .expect("the signal");
    assert!(
        after_focus.0 > after_amend_beat.0,
        "set_focus did not move the count: {after_focus:?}"
    );

    // `set_timezone` must NOT move it — a timezone is never indexed, the
    // same reasoning `add_served` already established.
    sessions_store
        .set_timezone(&session.id, Some("America/New_York"))
        .await
        .expect("set_timezone ok");
    let after_timezone = sessions_store
        .write_summary()
        .await
        .expect("write_summary ok")
        .expect("the signal");
    assert_eq!(
        after_timezone.0, after_focus.0,
        "set_timezone moved the count, and it must not: a timezone is never part of what the \
         search index reads: {after_timezone:?}"
    );

    // `add_served` must NOT move it — `served_chars` is never indexed.
    sessions_store
        .add_served(&session.id, 42, jiff::civil::date(2026, 9, 2))
        .await
        .expect("add_served ok");
    let after_served = sessions_store
        .write_summary()
        .await
        .expect("write_summary ok")
        .expect("the signal");
    assert_eq!(
        after_served.0, after_timezone.0,
        "add_served moved the count, and it must not: served_chars is never part of what the \
         search index reads: {after_served:?}"
    );

    // **A sweep, with no entry of its own, must NOT move it.** `close` to
    // `Abandoned` is exactly the write the staleness sweep makes (see
    // `sweep_and_find` in jojobot-domain), and it inserts no `journal_entry`
    // row — only `UPDATE session SET state = ?`, and `state` is never part
    // of what the search index reads either.
    sessions_store
        .close(&session.id, SessionState::Abandoned)
        .await
        .expect("close ok");
    let after_sweep = sessions_store
        .write_summary()
        .await
        .expect("write_summary ok")
        .expect("the signal");
    assert_eq!(
        after_sweep.0, after_served.0,
        "closing to abandoned moved the count, and it must not: state is never part of what \
         the search index reads: {after_sweep:?}"
    );

    // `reopen` must NOT move it either — walking a run back to `active`
    // writes no content of its own, same as the sweep's own close.
    sessions_store.reopen(&session.id).await.expect("reopen ok");
    let after_reopen = sessions_store
        .write_summary()
        .await
        .expect("write_summary ok")
        .expect("the signal");
    assert_eq!(
        after_reopen.0, after_sweep.0,
        "reopen moved the count, and it must not: {after_reopen:?}"
    );

    // **`wrap_session`'s own shape: an append, then a close to `Wrapped`.**
    // The closing story is an ordinary entry, appended before `close` ever
    // runs (see `wrap_session.rs`) — so the count must move exactly once
    // here, from the append alone. A `close` that still signalled on top of
    // that would not be WRONG in the sense of missing anything (the append
    // already covers it), only wasteful — signalling twice for one logical
    // write.
    let wrap_bot = EntityId("bot:gamma".into());
    let to_wrap = sessions_store
        .begin(NewSession {
            bot: wrap_bot,
            sid: Sid("wsm2".into()),
            focus: "working".into(),
            started_at: started,
            timezone: None,
            started_on: None,
            id: None,
            key_hash: None,
        })
        .await
        .expect("begin ok");
    let before_wrap = sessions_store
        .write_summary()
        .await
        .expect("write_summary ok")
        .expect("the signal");
    sessions_store
        .append(
            &to_wrap.id,
            NewEntry {
                text: "wrapped: found the door".into(),
                at: started,
                beat: None,
                on: None,
                closing_focus: None,
                closing: false,
            },
        )
        .await
        .expect("append ok");
    let after_wrap_append = sessions_store
        .write_summary()
        .await
        .expect("write_summary ok")
        .expect("the signal");
    assert_eq!(
        after_wrap_append.0,
        before_wrap.0 + 1,
        "the closing story's own append must move the count by exactly one: {after_wrap_append:?}"
    );
    sessions_store
        .close(&to_wrap.id, SessionState::Wrapped)
        .await
        .expect("close ok");
    let after_wrap_close = sessions_store
        .write_summary()
        .await
        .expect("write_summary ok")
        .expect("the signal");
    assert_eq!(
        after_wrap_close.0, after_wrap_append.0,
        "close moved the count on top of the append that already covered this write, and it \
         must not: {after_wrap_close:?}"
    );

    let _ = entry;
}

/// TEMPORARY(9.3.6) `q-933-capture-witnesses-retire`: kept Last-slot race.
/// 🚨 **Two captures racing for the last slot of a thread cannot both land.**
/// The thread holds one record of the two its own number allows, and two
/// captures read that count in two transactions that are open together. Real
/// Dolt's own network I/O yields, so `tokio::join!` here is an actual race, and
/// the store's commit-time conflict is what lets one of them through and turns
/// the other back with a retry. Whichever side loses, the thread ends holding
/// two live records and never three.
///
/// **Against the real store on purpose**, for the reason the case above is: the
/// in-memory double takes one lock per write and has no race for it to lose.
#[tokio::test]
async fn two_captures_racing_for_the_last_slot_of_a_thread_cannot_both_land() {
    let pool = shared_database("record_capacity_race")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let memory = jojobot_adapters::testing::TestStore::open(&pool).await;

    let thread = EntityId("thread:record-capacity-race".into());
    memory
        .writes
        .add_entity(NewEntity::new(thread.clone(), "Race", "contract-fixture"))
        .await
        .expect("add_entity ok")
        .written()
        .expect("nothing collides");
    memory
        .writes
        .capture(memory::state(NewFact {
            fields: [("record_capacity".to_string(), "2".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(thread.clone(), "the thread holds two", date(2026, 10, 1))
        }))
        .await
        .expect("the first record lands");

    let a = memory
        .writes
        .capture(NewFact::about(thread.clone(), "racer A", date(2026, 10, 2)));
    let b = memory
        .writes
        .capture(NewFact::about(thread.clone(), "racer B", date(2026, 10, 2)));
    let (ra, rb) = tokio::join!(a, b);

    let landed = [&ra, &rb].iter().filter(|r| r.is_ok()).count();
    assert_eq!(
        landed, 1,
        "exactly one racer takes the last slot: {ra:?} / {rb:?}"
    );
    let loser = [ra, rb]
        .into_iter()
        .find_map(Result::err)
        .expect("one racer lost");
    assert!(
        matches!(
            loser,
            MemoryError::Conflict | MemoryError::OverCapacity { .. }
        ),
        "the loser is told to retry or that the thread is full, never a store failure: {loser:?}"
    );
    let live = memory
        .reads
        .recall(&thread)
        .await
        .expect("recall ok")
        .into_iter()
        .filter(|f| f.status == jojobot_domain::memory::FactStatus::Active)
        .count();
    assert_eq!(live, 2, "the thread never holds a third record");
}

/// **A write joins its holder to each target, and "who points here" reads the
/// State.**
///
/// A handle under a key nobody declared, a list of them and a declared reference
/// each join the holder to a target, and the question is answered from the State
/// the writes built.
#[tokio::test]
async fn a_field_write_joins_its_holder_to_each_target_and_referring_to_reads_them() {
    let pool = shared_database("field_link_write")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let opened = jojobot_adapters::testing::TestStore::open(&pool).await;
    let reads = opened.reads.clone();
    let memory = opened;
    memory
        .writes
        .declare_type(
            DeclaredType::new(
                "contract-links-pointer",
                vec![Field::listing("friends", ValueType::Reference)],
            ),
            None,
        )
        .await
        .expect("declare_type ok");

    let [holder, alpha, beta, gamma] = [
        "thing:contract-links-holder",
        "work:contract-links-alpha",
        "work:contract-links-beta",
        "work:contract-links-gamma",
    ]
    .map(|handle| EntityId(handle.into()));
    for (id, name) in [
        (&holder, "Holder"),
        (&alpha, "Alpha"),
        (&beta, "Beta"),
        (&gamma, "Gamma"),
    ] {
        memory
            .writes
            .add_entity(NewEntity::new(id.clone(), name, "contract-fixture"))
            .await
            .expect("add_entity ok")
            .written()
            .expect("nothing collides with it");
    }
    let held = memory
        .writes
        .capture(memory::state(NewFact {
            fields: [
                ("blocks".to_string(), alpha.to_string()),
                ("waits_on".to_string(), format!("{alpha}, {beta}")),
                ("friends".to_string(), beta.to_string()),
                ("note".to_string(), "only words".to_string()),
            ]
            .into_iter()
            .collect(),
            ..NewFact::about(holder.clone(), "waits on two things", date(2026, 8, 1))
        }))
        .await
        .expect("capture ok")
        .written()
        .expect("the claim lands");

    // **The State joins the holder to each target once**, whichever key named it:
    // alpha through `blocks` and `waits_on`, beta through `waits_on` and `friends`.
    // A note under an undeclared key that names no handle joins nothing.
    let universe = [&holder, &alpha, &beta, &gamma];
    assert_eq!(
        state_links::links_from(&reads, &holder, &universe),
        vec![alpha.clone(), beta.clone()],
        "the holder points at alpha and beta, and at nothing else",
    );
    assert_eq!(
        state_links::links_into(&reads, &alpha, &universe),
        vec![holder.clone()]
    );
    assert_eq!(
        state_links::links_into(&reads, &beta, &universe),
        vec![holder.clone()]
    );
    assert!(
        state_links::links_into(&reads, &gamma, &universe).is_empty(),
        "nothing points at gamma, though the holder points at others",
    );

    let found = |facts: Vec<jojobot_domain::memory::Fact>| -> Vec<String> {
        facts.iter().map(|f| f.address().to_string()).collect()
    };
    assert!(
        found(reads.referring_to(&alpha).await.expect("answers"))
            .contains(&held.address().to_string()),
        "the holder is found from alpha",
    );
    assert!(
        found(reads.referring_to(&gamma).await.expect("answers")).is_empty(),
        "nothing points at gamma, though the holder points at others",
    );
    // The link rows this case once read, and the one test that took them away to see
    // that "who points here" reads the table and no value, are gone with the rows
    // (rule 289). The State holds no row per link: `links_from_by_scan` in the
    // State's index tests holds the index to what the holding writes imply.
}

/// **A fold carries the links of the claims it folds to the survivor.**
///
/// Merging a duplicate into a survivor makes what the duplicate's field writes
/// point at the survivor's links: the question of who points at the target is
/// answered by the survivor's claim, and the survivor serves the value the write
/// held.
#[tokio::test]
async fn a_merge_carries_the_links_of_the_folded_thing_to_the_survivor() {
    let pool = shared_database("field_link_merge")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let opened = jojobot_adapters::testing::TestStore::open(&pool).await;
    let reads = opened.reads.clone();
    let memory = opened;

    let duplicate = EntityId("thing:contract-links-duplicate".into());
    let survivor = EntityId("thing:contract-links-survivor".into());
    let alpha = EntityId("work:contract-links-alpha".into());
    for (id, name) in [
        (&duplicate, "Duplicate"),
        (&survivor, "Survivor"),
        (&alpha, "Alpha"),
    ] {
        memory
            .writes
            .add_entity(NewEntity::new(id.clone(), name, "contract-fixture"))
            .await
            .expect("add_entity ok")
            .written()
            .expect("nothing collides with it");
    }
    memory
        .writes
        .capture(memory::state(NewFact {
            fields: [("blocks".to_string(), alpha.to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(duplicate.clone(), "waits on alpha", date(2026, 8, 1))
        }))
        .await
        .expect("capture ok")
        .written()
        .expect("the claim lands");

    memory
        .writes
        .merge(
            &duplicate,
            &survivor,
            None,
            date(2026, 8, 2),
            &survivor,
            None,
        )
        .await
        .expect("the fold lands");

    let pointing = reads.referring_to(&alpha).await.expect("answers");
    assert!(
        pointing.iter().any(|fact| fact.home == survivor),
        "the claim now on the survivor is found from alpha: {:?}",
        pointing
            .iter()
            .map(|f| f.address().to_string())
            .collect::<Vec<_>>(),
    );
    // **Served as the survivor's.** The State answers the duplicate's name as the
    // survivor, so the link is the survivor's and alpha is pointed at by it alone.
    // Where the old rows filed the link (rule 289) is not read: the rows stop.
    let universe = [&survivor, &alpha];
    assert_eq!(
        state_links::links_from(&reads, &survivor, &universe),
        vec![alpha.clone()],
        "the survivor points at alpha"
    );
    assert_eq!(
        state_links::links_into(&reads, &alpha, &universe),
        vec![survivor.clone()],
        "and alpha is pointed at by the survivor alone"
    );
    assert_eq!(
        reads.fields(&survivor).await.expect("the fields read")["blocks"],
        alpha.as_str(),
        "and the survivor serves what the duplicate's write pointed at"
    );
}

/// 🚨 **Two things that each wrote the same key can be folded into one.**
///
/// A field write is keyed by the thing, the key and an ordinal that counts the
/// writes of that key on that thing from one. Two things that each wrote
/// `status` once both hold ordinal 1, so moving the duplicate's write onto the
/// survivor with its ordinal unchanged lands on the survivor's own row. The
/// fold has to land, and both writes have to survive it.
#[tokio::test]
async fn a_merge_of_two_things_holding_the_same_key_keeps_both_writes() {
    let scratch = Scratch::new("field-write-merge");
    let mut store = Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store comes up");
    let pool = migrated_database(&store, "field_write_merge")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let memory = jojobot_adapters::testing::TestStore::open(&pool).await;

    let duplicate = EntityId("thing:contract-links-duplicate".into());
    let survivor = EntityId("thing:contract-links-survivor".into());
    for (id, name) in [(&survivor, "Survivor"), (&duplicate, "Duplicate")] {
        memory
            .writes
            .add_entity(NewEntity::new(id.clone(), name, "contract-fixture"))
            .await
            .expect("add_entity ok")
            .written()
            .expect("nothing collides with it");
    }
    // The survivor writes the key twice, so the highest ordinal it holds (2) is
    // not the lowest (1) and not the count of the duplicate's writes.
    for (id, value, day) in [
        (&survivor, "next", 1),
        (&survivor, "now", 2),
        (&duplicate, "done", 3),
    ] {
        memory
            .writes
            .capture(memory::state(NewFact {
                fields: [("status".to_string(), value.to_string())]
                    .into_iter()
                    .collect(),
                ..NewFact::about(id.clone(), "where it stands", date(2026, 8, day))
            }))
            .await
            .expect("capture ok")
            .written()
            .expect("the claim lands");
    }

    let folded = memory
        .writes
        .merge(
            &duplicate,
            &survivor,
            None,
            date(2026, 8, 4),
            &survivor,
            None,
        )
        .await;
    assert!(
        folded.is_ok(),
        "the fold of two things that each wrote status once failed: {folded:?}",
    );

    // **The merge moves no row**, so the writes are read where the survivor
    // serves them: its own in their order and the duplicate's after them.
    let writes: Vec<Option<String>> = memory
        .reads
        .history(&survivor, "status")
        .await
        .expect("the history reads")
        .into_iter()
        .map(|write| write.value)
        .collect();
    assert_eq!(
        writes,
        vec![
            Some("next".to_string()),
            Some("now".to_string()),
            Some("done".to_string())
        ],
        "the survivor's own writes keep their places and the duplicate's follows them",
    );
    assert_eq!(
        memory
            .reads
            .fields(&survivor)
            .await
            .expect("the fields read")["status"],
        "done",
        "the newest write is the one the survivor holds",
    );

    store.stop().await;
}

/// **The write the store stamped latest wins the fold, whichever thing held
/// it.** Two handles on one database stamp on different stated days, so the
/// stamps are the store's own and not set by hand. The survivor writes `now`
/// and the duplicate writes `done`; the survivor holds whichever was stamped
/// later.
async fn latest_write_wins(survivor_day: i8, duplicate_day: i8, holds: &str) {
    let scratch = Scratch::new("field-write-merge-latest");
    let mut store = Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store comes up");
    let pool = migrated_database(&store, "field_write_merge_latest")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    // A writer stamps on the day its clock states, and two writers cannot hold the
    // log at once: the survivor's writer is shut down before the duplicate's opens.
    let clock = |day: i8| jojobot_domain::clock::Clock::stating(date(2026, 8, day));
    let on = |day: i8| {
        std::sync::Arc::new(
            DoltMemory::open(pool.clone())
                .on_clock(clock(day))
                .journaled(),
        )
    };
    let duplicate = EntityId("thing:contract-links-duplicate".into());
    let survivor = EntityId("thing:contract-links-survivor".into());
    let write_status = async |memory: &TestStore, id: &EntityId, value: &str| {
        memory
            .writes
            .capture(memory::state(NewFact {
                fields: [("status".to_string(), value.to_string())]
                    .into_iter()
                    .collect(),
                ..NewFact::about(id.clone(), "where it stands", date(2026, 8, 1))
            }))
            .await
            .expect("capture ok")
            .written()
            .expect("the claim lands");
    };
    {
        let mut survivors =
            jojobot_adapters::testing::TestStore::over(&pool, on(survivor_day)).await;
        survivors.writes = survivors.at(clock(survivor_day));
        for (id, name) in [(&survivor, "Survivor"), (&duplicate, "Duplicate")] {
            survivors
                .writes
                .add_entity(NewEntity::new(id.clone(), name, "contract-fixture"))
                .await
                .expect("add_entity ok")
                .written()
                .expect("nothing collides with it");
        }
        write_status(&survivors, &survivor, "now").await;
    }
    let mut survivors = jojobot_adapters::testing::TestStore::over(&pool, on(duplicate_day)).await;
    survivors.writes = survivors.at(clock(duplicate_day));
    write_status(&survivors, &duplicate, "done").await;

    survivors
        .writes
        .merge(
            &duplicate,
            &survivor,
            None,
            date(2026, 8, 9),
            &survivor,
            None,
        )
        .await
        .expect("the fold lands");

    assert_eq!(
        survivors
            .reads
            .fields(&survivor)
            .await
            .expect("the fields read")["status"],
        holds,
        "the survivor's write was stamped on the {survivor_day}th and the duplicate's on the \
         {duplicate_day}th",
    );

    store.stop().await;
}

#[tokio::test]
async fn a_merge_keeps_the_survivors_write_when_it_was_made_later() {
    latest_write_wins(3, 2, "now").await;
}

#[tokio::test]
async fn a_merge_keeps_the_duplicates_write_when_it_was_made_later() {
    latest_write_wins(2, 3, "done").await;
}

/// 🚨 **A merge places each key's writes by the moment the store took them in, and
/// the newest holds the key.**
///
/// The survivor wrote `status` as `now` and the duplicate wrote it as `done`, one
/// after the other, so each write holds the moment the writer gave it. The
/// survivor wins neither a tie nor an unstamped write here: those are the domain's
/// interleave cases, because the claims State decides the places and no row is
/// stamped beneath it. The ordinals are read back too, because the fold decides by
/// them.
#[tokio::test]
async fn a_merge_places_a_keys_writes_by_the_stamp_the_store_gave_them() {
    // (what stands, whether the survivor writes first, the order the writes end
    // up in oldest first, the value the survivor holds)
    type Scenario = (&'static str, bool, [&'static str; 2], &'static str);
    let scenarios: [Scenario; 2] = [
        ("the survivor's is later", false, ["done", "now"], "now"),
        ("the duplicate's is later", true, ["now", "done"], "done"),
    ];
    for (what, survivor_first, order, holds) in scenarios {
        let pool = shared_database("field_write_merge_stamped")
            .await
            .expect("a database of its own");
        migrate::run(&pool).await.expect("the schema");
        booted(&pool).await;
        let memory = jojobot_adapters::testing::TestStore::open(&pool).await;

        let duplicate = EntityId("thing:contract-links-duplicate".into());
        let survivor = EntityId("thing:contract-links-survivor".into());
        for (id, name) in [(&survivor, "Survivor"), (&duplicate, "Duplicate")] {
            memory
                .writes
                .add_entity(NewEntity::new(id.clone(), name, "contract-fixture"))
                .await
                .expect("add_entity ok")
                .written()
                .expect("nothing collides with it");
        }
        let mut writers = [(&survivor, "now"), (&duplicate, "done")];
        if !survivor_first {
            writers.reverse();
        }
        for (id, value) in writers {
            memory
                .writes
                .capture(memory::state(NewFact {
                    fields: [("status".to_string(), value.to_string())]
                        .into_iter()
                        .collect(),
                    ..NewFact::about(id.clone(), "where it stands", date(2026, 8, 1))
                }))
                .await
                .expect("capture ok")
                .written()
                .expect("the claim lands");
        }

        memory
            .writes
            .merge(
                &duplicate,
                &survivor,
                None,
                date(2026, 8, 4),
                &survivor,
                None,
            )
            .await
            .unwrap_or_else(|e| panic!("the fold lands when {what}: {e:?}"));

        let writes: Vec<Option<String>> = memory
            .reads
            .history(&survivor, "status")
            .await
            .expect("the history reads")
            .into_iter()
            .map(|write| write.value)
            .collect();
        assert_eq!(
            writes,
            vec![Some(order[0].to_string()), Some(order[1].to_string())],
            "when {what}, the survivor serves the writes oldest first",
        );
        assert_eq!(
            memory
                .reads
                .fields(&survivor)
                .await
                .expect("the fields read")["status"],
            holds,
            "when {what}, the survivor holds the newest write",
        );
    }
}

/// 🚨 **Two things that link to the same target under the same key can be
/// folded into one.**
///
/// Both things wrote `blocks` once, so both hold ordinal 1 and a link to the same
/// target. The survivor has to keep both writes of the key, and every claim that
/// wrote one is still found from the target.
#[tokio::test]
async fn a_merge_of_two_things_linking_the_same_target_under_one_key_keeps_both_links() {
    let pool = shared_database("field_link_merge_same_key")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let opened = jojobot_adapters::testing::TestStore::open(&pool).await;
    let reads = opened.reads.clone();
    let memory = opened;

    let duplicate = EntityId("thing:contract-links-duplicate".into());
    let survivor = EntityId("thing:contract-links-survivor".into());
    let alpha = EntityId("work:contract-links-alpha".into());
    for (id, name) in [
        (&survivor, "Survivor"),
        (&duplicate, "Duplicate"),
        (&alpha, "Alpha"),
    ] {
        memory
            .writes
            .add_entity(NewEntity::new(id.clone(), name, "contract-fixture"))
            .await
            .expect("add_entity ok")
            .written()
            .expect("nothing collides with it");
    }
    for (id, day) in [(&survivor, 1), (&duplicate, 2)] {
        memory
            .writes
            .capture(memory::state(NewFact {
                fields: [("blocks".to_string(), alpha.to_string())]
                    .into_iter()
                    .collect(),
                ..NewFact::about(id.clone(), "waits on alpha", date(2026, 8, day))
            }))
            .await
            .expect("capture ok")
            .written()
            .expect("the claim lands");
    }
    let before = [&survivor, &duplicate]
        .map(|id| state_links::links_from(&reads, id, &[&survivor, &duplicate, &alpha]));
    assert_eq!(
        before,
        [vec![alpha.clone()], vec![alpha.clone()]],
        "each thing links to alpha before the fold"
    );

    memory
        .writes
        .merge(
            &duplicate,
            &survivor,
            None,
            date(2026, 8, 3),
            &survivor,
            None,
        )
        .await
        .expect("the fold lands");

    // **Both links survive the fold**: the survivor points at alpha, and its two
    // writes of the key are both served.
    let universe = [&survivor, &alpha];
    assert_eq!(
        state_links::links_from(&reads, &survivor, &universe),
        vec![alpha.clone()],
        "the survivor points at alpha after the fold"
    );
    let served = reads
        .history(&survivor, "blocks")
        .await
        .expect("the history reads");
    assert_eq!(
        served.len(),
        2,
        "the survivor serves both writes of the key: {served:?}"
    );
    let pointing = reads.referring_to(&alpha).await.expect("answers");
    assert_eq!(
        pointing.len(),
        2,
        "both claims are found from alpha: {pointing:?}"
    );
    assert!(
        pointing.iter().all(|fact| fact.home == survivor),
        "and both are served as the survivor's: {pointing:?}"
    );
}

/// **Where a forwarding row points**, read off the raw column.
async fn forwards_to(pool: &sqlx::MySqlPool, handle: &EntityId) -> Option<String> {
    sqlx::query_scalar::<_, Option<String>>("SELECT merged_into FROM entity WHERE id = ?")
        .bind(handle.as_str())
        .fetch_one(pool)
        .await
        .expect("the forwarding row reads")
}

/// **Stamp every write of one entity with one moment**, read back as text.
async fn stamp_writes(pool: &sqlx::MySqlPool, handle: &EntityId, moment: &str) {
    let stamped = sqlx::query("UPDATE entity_write SET written_at = ? WHERE entity = ?")
        .bind(moment)
        .bind(handle.as_str())
        .execute(pool)
        .await
        .expect("the writes are stamped")
        .rows_affected();
    assert!(stamped > 0, "{handle:?} has writes to stamp");
}

/// **A fold, the survivor's rename, and a handle in the shape an older build left.**
/// `kept` is the handle the survivor wore at the fold, `moved` the one it wears
/// now. `child` was made under the folded thing and still holds its key.
struct HeirScene {
    folded: EntityId,
    kept: EntityId,
    moved: EntityId,
    child: EntityId,
}

/// **The handle of one role in one scene.** Written out as literals, so the
/// fixture roster reads each one.
fn heir_handle(scene: &str, role: &str) -> EntityId {
    EntityId(
        match (scene, role) {
            ("before", "folded") => "thing:contract-heir-before-folded",
            ("before", "kept") => "thing:contract-heir-before-kept",
            ("before", "moved") => "thing:contract-heir-before-moved",
            ("before", "child") => "thing:contract-heir-before-child",
            ("after", "folded") => "thing:contract-heir-after-folded",
            ("after", "kept") => "thing:contract-heir-after-kept",
            ("after", "moved") => "thing:contract-heir-after-moved",
            ("after", "child") => "thing:contract-heir-after-child",
            ("after", "late") => "thing:contract-heir-after-late",
            ("after", "latekid") => "thing:contract-heir-after-latekid",
            ("tied", "folded") => "thing:contract-heir-tied-folded",
            ("tied", "kept") => "thing:contract-heir-tied-kept",
            ("tied", "moved") => "thing:contract-heir-tied-moved",
            ("tied", "child") => "thing:contract-heir-tied-child",
            ("sweep", "folded") => "thing:contract-heir-sweep-folded",
            ("sweep", "kept") => "thing:contract-heir-sweep-kept",
            ("sweep", "moved") => "thing:contract-heir-sweep-moved",
            ("sweep", "child") => "thing:contract-heir-sweep-child",
            ("sweep", "late") => "thing:contract-heir-sweep-late",
            ("sweep", "away") => "thing:contract-heir-sweep-away",
            ("once", "folded") => "thing:contract-heir-once-folded",
            ("once", "kept") => "thing:contract-heir-once-kept",
            ("once", "moved") => "thing:contract-heir-once-moved",
            ("once", "child") => "thing:contract-heir-once-child",
            ("once", "away") => "thing:contract-heir-once-away",
            _ => panic!("no handle for {role} in the {scene} scene"),
        }
        .to_string(),
    )
}

/// **The fold as a build from before merge events left it**: no event, and the
/// forwarding row naming the handle the survivor wore at the fold.
async fn as_an_older_build_left_it(pool: &sqlx::MySqlPool, folded: &EntityId, kept: &EntityId) {
    sqlx::query("DELETE FROM merge_event WHERE folded = (SELECT badge FROM entity WHERE id = ?)")
        .bind(folded.as_str())
        .execute(pool)
        .await
        .expect("the events are removed");
    sqlx::query("UPDATE entity SET merged_into = ? WHERE id = ?")
        .bind(kept.as_str())
        .bind(folded.as_str())
        .execute(pool)
        .await
        .expect("the old shape is written");
}

/// **Three folds that name a handle two things have worn**, each with a child of
/// the folded thing, and the parent each child is served under. A fold made before
/// the survivor left the handle meant the survivor; a fold made after the new thing
/// took it meant the new thing; a fold and a rename at one moment mean neither, and
/// the child stays under the folded thing.
async fn children_of_folds_that_name_a_worn_handle(
    pool: &sqlx::MySqlPool,
) -> Vec<(&'static str, EntityId, EntityId)> {
    let before = seed_heir_fold_then_rename(pool, "before", "Before", 2).await;
    seed_heir_thing(pool, &before.kept, "Before Heir", None).await;
    as_an_older_build_left_it(pool, &before.folded, &before.kept).await;

    let after = seed_heir_fold_then_rename(pool, "after", "After", 4).await;
    seed_heir_thing(pool, &after.kept, "After Heir", None).await;
    let late = heir_handle("after", "late");
    let late_child = heir_handle("after", "latekid");
    seed_heir_thing(pool, &late, "After Late", None).await;
    seed_heir_thing(pool, &late_child, "After Latekid", Some(&late)).await;
    DoltMemory::open(pool.clone())
        .on_clock(jojobot_domain::clock::Clock::stating(date(2026, 9, 6)))
        .seed_merge(
            &late,
            &after.kept,
            None,
            date(2026, 9, 6),
            &EntityId("bot:sigma".into()),
            None,
        )
        .await
        .expect("the fold lands");
    as_an_older_build_left_it(pool, &late, &after.kept).await;

    let tied = seed_heir_fold_then_rename(pool, "tied", "Tied", 8).await;
    seed_heir_thing(pool, &tied.kept, "Tied Heir", None).await;
    as_an_older_build_left_it(pool, &tied.folded, &tied.kept).await;
    let one_moment = "2026-09-09T00:00:00Z";
    stamp_writes(pool, &tied.folded, one_moment).await;
    stamp_writes(pool, &tied.moved, one_moment).await;

    vec![
        ("before the survivor left", before.child, before.moved),
        ("after the new thing took it", late_child, after.kept),
        ("at one moment", tied.child, tied.folded),
    ]
}

/// The legacy entity and its first version, before any log has been opened.
async fn seed_heir_thing(
    pool: &sqlx::MySqlPool,
    handle: &EntityId,
    name: &str,
    parent: Option<&EntityId>,
) {
    jojobot_adapters::testing::legacy::seed_entity_rows(
        pool,
        NewEntity {
            parent: parent.cloned(),
            ..NewEntity::new(handle.clone(), name, "contract-fixture")
        },
    )
    .await
    .expect("the legacy thing is seeded");
    stamp_writes(pool, handle, "2026-09-01T00:00:00Z").await;
}

/// A rename's row, former handle and complete version, as the old writer stored them.
async fn seed_heir_rename(pool: &sqlx::MySqlPool, from: &EntityId, to: &EntityId, day: i8) {
    let badge = badge_of(pool, from.as_str()).await;
    sqlx::query("UPDATE entity SET id = ? WHERE id = ?")
        .bind(to.as_str())
        .bind(from.as_str())
        .execute(pool)
        .await
        .expect("the legacy handle moves");
    sqlx::query("INSERT INTO entity_former_handle (former_handle, badge, changed_at, ordinal) VALUES (?, ?, ?, 1)")
        .bind(from.as_str())
        .bind(&badge)
        .bind(date(2026, 9, day).to_string())
        .execute(pool)
        .await
        .expect("the legacy former handle is recorded");
    sqlx::query("INSERT INTO entity_write (entity, ordinal, written_at, kind, name, source, crm, parent, boot, aliases, prose, badge, session) SELECT id, 1, ?, kind, name, source, crm, parent, boot, '[]', prose, badge, NULL FROM entity WHERE id = ?")
        .bind(jojobot_domain::clock::Clock::stating(date(2026, 9, day)).now().to_string())
        .bind(to.as_str())
        .execute(pool)
        .await
        .expect("the legacy rename version is recorded");
}

async fn seed_heir_fold_then_rename(
    pool: &sqlx::MySqlPool,
    scene: &str,
    title: &str,
    day: i8,
) -> HeirScene {
    let scene = HeirScene {
        folded: heir_handle(scene, "folded"),
        kept: heir_handle(scene, "kept"),
        moved: heir_handle(scene, "moved"),
        child: heir_handle(scene, "child"),
    };
    seed_heir_thing(pool, &scene.folded, &format!("{title} Folded"), None).await;
    seed_heir_thing(pool, &scene.kept, &format!("{title} Kept"), None).await;
    seed_heir_thing(
        pool,
        &scene.child,
        &format!("{title} Child"),
        Some(&scene.folded),
    )
    .await;
    DoltMemory::open(pool.clone())
        .on_clock(jojobot_domain::clock::Clock::stating(date(2026, 9, day)))
        .seed_merge(
            &scene.folded,
            &scene.kept,
            None,
            date(2026, 9, day),
            &EntityId("bot:sigma".into()),
            None,
        )
        .await
        .expect("the legacy fold is seeded");
    seed_heir_rename(pool, &scene.kept, &scene.moved, day + 1).await;
    scene
}

/// Reimport each snapshot: a one-time log import would hide subsequent row repairs.
async fn imported_heir_reads(memory: &DoltMemory) -> jojobot_domain::log::claims::Reads {
    let rows = memory.import_rows().await.expect("the legacy rows read");
    let events = jojobot_domain::log::claims::import::import(&rows.rows)
        .expect("the legacy rows map to events");
    let state = jojobot_domain::log::claims::State::replay(events.iter());
    jojobot_domain::log::claims::Reads::new(
        Arc::new(std::sync::Mutex::new(state)),
        Arc::new(|| Ok(())),
    )
}

/// **A pointer at a folded thing, read for one document, is served as the thing
/// the fold meant, and left at the folded thing when that cannot be told.** The
/// folded rows are in the shape an older build left: no merge event, and a
/// forwarding row naming a handle two things have worn. Served as the new thing
/// that took the handle when the fold came first is the wrong answer this case
/// is about; the second shape is the positive the first rests on.
#[tokio::test]
async fn dolt_serves_a_child_of_a_folded_row_under_the_thing_the_fold_meant_in_a_document() {
    let pool = shared_database("heir_document")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let memory = DoltMemory::open(pool.clone());
    let cases = children_of_folds_that_name_a_worn_handle(&pool).await;
    let reads = imported_heir_reads(&memory).await;
    for (when, child, expected) in cases {
        let document = reads
            .scan_entity(&child)
            .await
            .expect("the document reads")
            .expect("the child has a document");
        let parent = document
            .entity
            .expect("a document of a thing holds the thing")
            .parent;
        assert_eq!(
            parent.as_ref(),
            Some(&expected),
            "folded {when}: the child is served under the wrong parent"
        );
    }
}

/// **The same three folds, read through the entity list.**
#[tokio::test]
async fn dolt_lists_a_child_of_a_folded_row_under_the_thing_the_fold_meant() {
    let pool = shared_database("heir_list")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let memory = DoltMemory::open(pool.clone());
    let cases = children_of_folds_that_name_a_worn_handle(&pool).await;
    let reads = imported_heir_reads(&memory).await;
    let listed = reads
        .list_entities(None)
        .await
        .expect("the entities are listed");
    for (when, child, expected) in cases {
        let parent = listed
            .iter()
            .find(|entity| entity.id == child)
            .unwrap_or_else(|| panic!("{child} is listed"))
            .parent
            .clone();
        assert_eq!(
            parent.as_ref(),
            Some(&expected),
            "folded {when}: the child is listed under the wrong parent"
        );
    }
}

/// **A fold and a rename are ordered as moments, and a moment that cannot be read
/// orders nothing.** The "before" fold of the heir scenes is restamped twice, in
/// the shape an older build left it. A stamp's fractional digits vary in length, so
/// the text `...:00Z` sorts after `...:00.2Z` though it is the earlier moment. The
/// fold at `...:00Z` came before the rename at `...:00.2Z`, so the child stays with
/// the survivor; ordered as text it would go to the new thing that took the handle.
/// A rename stamp that is no moment at all leaves the fold unplaceable, so the child
/// stays under the folded thing; an unreadable stamp read as the epoch would place
/// it with the new thing.
#[tokio::test]
async fn dolt_orders_a_fold_by_moments_and_leaves_an_unreadable_moment_alone() {
    let pool = shared_database("heir_moments")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let memory = DoltMemory::open(pool.clone());
    children_of_folds_that_name_a_worn_handle(&pool).await;
    let (folded, moved, child) = (
        heir_handle("before", "folded"),
        heir_handle("before", "moved"),
        heir_handle("before", "child"),
    );
    let parent_of_child = || async {
        imported_heir_reads(&memory)
            .await
            .scan_entity(&child)
            .await
            .expect("the document reads")
            .expect("the child has a document")
            .entity
            .expect("a document of a thing holds the thing")
            .parent
    };

    stamp_writes(&pool, &folded, "2026-09-05T00:00:00Z").await;
    stamp_writes(&pool, &moved, "2026-09-05T00:00:00.2Z").await;
    assert_eq!(
        parent_of_child().await.as_ref(),
        Some(&moved),
        "a fold made before the rename is served with the survivor, though its text sorts after"
    );

    // The newest fold write is after the rename; an older write is before it.
    let newest: i64 = sqlx::query_scalar("SELECT MAX(ordinal) FROM entity_write WHERE entity = ?")
        .bind(folded.as_str())
        .fetch_one(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE entity_write SET written_at = ? WHERE entity = ? AND ordinal = ?")
        .bind("2026-09-05T00:00:00.3Z")
        .bind(folded.as_str())
        .bind(newest)
        .execute(&pool)
        .await
        .unwrap();
    let moments: Vec<String> =
        sqlx::query_scalar("SELECT written_at FROM entity_write WHERE entity = ?")
            .bind(folded.as_str())
            .fetch_all(&pool)
            .await
            .unwrap();
    assert!(
        moments.iter().any(|at| at == "2026-09-05T00:00:00Z"),
        "{moments:?}"
    );
    assert!(
        moments.iter().any(|at| at == "2026-09-05T00:00:00.3Z"),
        "{moments:?}"
    );
    assert_eq!(
        parent_of_child().await.as_ref(),
        Some(&heir_handle("before", "kept")),
        "the newest fold write means the new wearer of the freed handle"
    );

    stamp_writes(&pool, &moved, "not a moment").await;
    assert_eq!(
        parent_of_child().await.as_ref(),
        Some(&folded),
        "a rename with no readable moment places nothing"
    );
}

/// **A forwarding row the store cannot place is warned about once per process,
/// whichever path meets it.** The row is the "at one moment" shape: a fold and a
/// rename the stamps cannot order. Repeated imports before listings and document
/// reads each meet it; the log carries one line for it. The first line is the positive
/// the count rests on.
#[tokio::test]
async fn dolt_warns_once_about_a_forwarding_row_it_cannot_place() {
    let pool = shared_database("heir_warn_once")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let raw_memory = DoltMemory::open(pool.clone());
    let scene = seed_heir_fold_then_rename(&pool, "once", "Once", 12).await;
    seed_heir_thing(&pool, &scene.kept, "Once Heir", None).await;
    as_an_older_build_left_it(&pool, &scene.folded, &scene.kept).await;
    let one_moment = "2026-09-12T00:00:00Z";
    stamp_writes(&pool, &scene.folded, one_moment).await;
    stamp_writes(&pool, &scene.moved, one_moment).await;

    let warned_about_the_row = || {
        jojobot_adapters::testing::store_log()
            .lines()
            .filter(|line| line.contains(scene.folded.as_str()) && line.contains("forwards to"))
            .count()
    };
    imported_heir_reads(&raw_memory)
        .await
        .list_entities(None)
        .await
        .expect("the entities are listed");
    assert_eq!(
        warned_about_the_row(),
        1,
        "the listing warns about the row it cannot place"
    );
    for _ in 0..3 {
        imported_heir_reads(&raw_memory)
            .await
            .list_entities(None)
            .await
            .expect("the entities are listed");
        imported_heir_reads(&raw_memory)
            .await
            .scan_entity(&scene.child)
            .await
            .expect("the document reads");
    }
    seed_heir_rename(&pool, &scene.kept, &heir_handle("once", "away"), 14).await;
    imported_heir_reads(&raw_memory)
        .await
        .list_entities(None)
        .await
        .expect("the entities are listed after the rename");
    assert_eq!(
        warned_about_the_row(),
        1,
        "reads and a rename sweep over the same row add no second line"
    );
}

/// **The older form of a helper, for a case that asserts the rows only the older path writes.**
async fn legacy_add_heir_thing(
    memory: &dyn jojobot_domain::memory::Memory,
    handle: &EntityId,
    name: &str,
    parent: Option<&EntityId>,
) {
    memory
        .add_entity(NewEntity {
            parent: parent.cloned(),
            ..NewEntity::new(handle.clone(), name, "contract-fixture")
        })
        .await
        .expect("add_entity ok")
        .written()
        .expect("nothing collides with it");
}

/// **The older form of a helper, for a case that asserts the rows only the older path writes.**
async fn legacy_fold_then_rename(
    memory: &dyn jojobot_domain::memory::Memory,
    scene: &str,
    title: &str,
    day: i8,
) -> HeirScene {
    let scene_of = HeirScene {
        folded: heir_handle(scene, "folded"),
        kept: heir_handle(scene, "kept"),
        moved: heir_handle(scene, "moved"),
        child: heir_handle(scene, "child"),
    };
    legacy_add_heir_thing(memory, &scene_of.folded, &format!("{title} Folded"), None).await;
    legacy_add_heir_thing(memory, &scene_of.kept, &format!("{title} Kept"), None).await;
    legacy_add_heir_thing(
        memory,
        &scene_of.child,
        &format!("{title} Child"),
        Some(&scene_of.folded),
    )
    .await;
    memory
        .merge(
            &scene_of.folded,
            &scene_of.kept,
            None,
            date(2026, 9, day),
            &EntityId("bot:sigma".into()),
            None,
        )
        .await
        .expect("the fold lands");
    memory
        .rename_entity(
            &scene_of.kept,
            &scene_of.moved,
            None,
            date(2026, 9, day + 1),
            jojobot_domain::memory::Override::none(),
            None,
        )
        .await
        .expect("the rename answers")
        .written()
        .expect("the rename lands");
    scene_of
}

/// **The older form of a helper, for a case that asserts the rows only the older path writes.**
async fn legacy_take_the_freed_handle(
    memory: &dyn jojobot_domain::memory::Memory,
    handle: &EntityId,
    name: &str,
) {
    let heir = NewEntity::new(handle.clone(), name, "contract-fixture");
    match memory
        .add_entity(heir.clone())
        .await
        .expect("add_entity answers")
    {
        jojobot_domain::memory::Guarded::Written(_) => {}
        jojobot_domain::memory::Guarded::Blocked {
            attempted,
            candidates,
        } => {
            let token = jojobot_domain::memory::guard::override_token(&attempted, &candidates);
            memory
                .add_entity(NewEntity {
                    override_token: Some(token),
                    override_reason: Some("a different thing".into()),
                    ..heir
                })
                .await
                .expect("add_entity answers")
                .written()
                .expect("the freed handle is taken by a new thing");
        }
    }
}

/// **A rename moves the forwarding rows that meant the renamed thing, and leaves
/// the one that meant a thing that wore the handle before it.** A row folded
/// before the survivor left the handle meant the survivor; the new thing that took
/// the handle is renamed in turn, and the sweep that follows the rename must not
/// carry that row to it. A row folded after the new thing took the handle is
/// carried, which is the positive the other rests on.
#[tokio::test]
async fn dolt_leaves_a_forwarding_row_a_rename_does_not_mean() {
    let pool = shared_database("heir_sweep")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let writer = jojobot_adapters::testing::TestStore::open(&pool)
        .await
        .into_folded();
    let sweep = legacy_fold_then_rename(&writer, "sweep", "Sweep", 2).await;
    legacy_take_the_freed_handle(&writer, &sweep.kept, "Sweep Heir").await;
    as_an_older_build_left_it(&pool, &sweep.folded, &sweep.kept).await;
    let late = heir_handle("sweep", "late");
    legacy_add_heir_thing(&writer, &late, "Sweep Late", None).await;
    writer
        .merge(
            &late,
            &sweep.kept,
            None,
            date(2026, 9, 5),
            &EntityId("bot:sigma".into()),
            None,
        )
        .await
        .expect("the fold lands");
    assert_eq!(
        forwards_to(&pool, &late).await.as_deref(),
        Some(sweep.kept.as_str()),
        "a fold names the handle its survivor wears"
    );

    let away = heir_handle("sweep", "away");
    writer
        .rename_entity(
            &sweep.kept,
            &away,
            None,
            date(2026, 9, 6),
            jojobot_domain::memory::Override::none(),
            None,
        )
        .await
        .expect("the rename answers")
        .written()
        .expect("the rename lands");
    assert_eq!(
        forwards_to(&pool, &late).await.as_deref(),
        Some(away.as_str()),
        "a row folded after the new thing took the handle meant it, and follows it"
    );
    assert_eq!(
        forwards_to(&pool, &sweep.folded).await.as_deref(),
        Some(sweep.kept.as_str()),
        "a row folded before the survivor left the handle meant the survivor, and stays"
    );
}

/// **A rewrite of testimony belongs to the session that wrote it, over the real
/// store, and the session is kept in the write's own column.**
///
/// The contract case holds the rule; this holds the two things only the real
/// store can say. The session of a claim's first write is in `fact_write`, so
/// it survives a restart, and a claim written with no session reads as none.
#[tokio::test]
async fn dolt_keeps_the_session_that_wrote_a_claim_and_holds_a_rewrite_to_it() {
    let scratch = Scratch::new("session-rewrite");
    let mut store = Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store comes up");
    let pool = migrated_database(&store, "session_rewrite")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;

    let opened = jojobot_adapters::testing::TestStore::open(&pool).await;
    let reads = opened.reads.clone();
    let folded = opened;
    memory::a_rewrite_of_testimony_belongs_to_the_session_that_wrote_it(&*folded).await;

    let home = EntityId("person:contract-session-rewrite".into());
    let mut kept: Vec<(String, Option<String>)> = Vec::new();
    for local in ["f1", "f2", "f3"] {
        let first = reads
            .claim_history(&FactAddress::new(
                home.clone(),
                jojobot_domain::memory::FactId(local.into()),
            ))
            .await
            .expect("the chain is readable")
            .into_iter()
            .next()
            .expect("a claim holds a first write");
        kept.push((local.to_string(), first.session));
    }
    assert_eq!(
        kept,
        vec![
            ("f1".to_string(), Some("session-a".to_string())),
            ("f2".to_string(), Some("session-a".to_string())),
            ("f3".to_string(), None),
        ],
        "each claim's first write carries the session that wrote it, and none where none did",
    );

    store.stop().await;
}

/// **A setting bag, over the real store, and the class each write is kept under.**
///
/// The contract case holds the rule. This holds what only the real store can say:
/// the class of every write is in its own column, by name, so a restart reads the
/// same bags. A key that moved bags by being taken off first carries each class
/// in turn.
#[tokio::test]
async fn dolt_keeps_own_fields_off_the_thing_when_they_stay() {
    let scratch = Scratch::new("own-fields-stay");
    let mut store = Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store comes up");
    let pool = store
        .database("own_fields_stay")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;

    let opened = jojobot_adapters::testing::TestStore::open(&pool).await;
    let reads = opened.reads.clone();
    memory::own_fields_stay_while_settings_and_computed_keys_reach(&opened.into_folded()).await;

    // **A write reaches its thing or stays on its record, and the State keeps the
    // two apart**: the trail of a key holds the writes that reach, the record
    // writes hold the ones that stay. The stored spelling of the class is not read
    // here (rule 289); this reads what the class decides.
    let trails = reads
        .key_trails(&EntityId("thing:contract-stays".into()))
        .await
        .expect("the trails read");
    let reached = |key: &str| trails.history.get(key).map_or(0, Vec::len);
    let stayed = |key: &str| {
        trails
            .record_writes
            .iter()
            .filter(|write| write.key == key)
            .count()
    };
    assert_eq!(
        (reached("own_key"), stayed("own_key")),
        (0, 2),
        "{trails:?}"
    );
    assert_eq!(
        (reached("set_key"), stayed("set_key")),
        (1, 0),
        "{trails:?}"
    );
    assert_eq!(
        (reached("computed_key"), stayed("computed_key")),
        (2, 0),
        "{trails:?}"
    );

    store.stop().await;
}

#[tokio::test]
async fn dolt_keeps_the_bag_each_write_was_made_under() {
    let scratch = Scratch::new("write-class");
    let mut store = Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store comes up");
    let pool = store
        .database("write_class")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;

    let opened = jojobot_adapters::testing::TestStore::open(&pool).await;
    let reads = opened.reads.clone();
    memory::a_setting_bag_reaches_the_thing_and_a_key_stays_in_its_bag(&opened.into_folded()).await;

    // **Which writes reached the thing, by the ordinal each key gave them.** The
    // State keeps the writes that reach in the trail of a key and the ones that
    // stay on their record apart; the stored spelling of a class is not read here
    // (rule 289).
    let trails = reads
        .key_trails(&EntityId("thing:contract-bags".into()))
        .await
        .expect("the trails read");
    let reached = |key: &str| -> Vec<bool> {
        let kept = |ordinal: u64| {
            trails
                .record_writes
                .iter()
                .any(|write| write.key == key && write.ordinal == ordinal)
        };
        let reaching = trails.history.get(key).map_or(0, Vec::len);
        let staying = trails
            .record_writes
            .iter()
            .filter(|write| write.key == key)
            .count();
        (1..=(reaching + staying) as u64)
            .map(|ordinal| !kept(ordinal))
            .collect()
    };
    // **Written as an own field, moved to the settings by a call that named it
    // there, and patched as a setting afterwards.**
    assert_eq!(reached("own_key"), [false, true, true], "{trails:?}");
    assert_eq!(reached("set_key"), [true, true, true, false], "{trails:?}");
    assert_eq!(reached("label"), [false], "{trails:?}");

    store.stop().await;
}

/// **A row written before the class was kept reads as legacy, reaches its thing,
/// and keeps writing legacy when it is patched as an own field.**
///
/// The column's default is the migration's, so a row inserted without one is the
/// shape every existing row has. It still reaches the thing, a patch through
/// `fields` corrects the thing and keeps the class, and a patch naming the same
/// key as a setting moves it to the setting bag in one call.
#[tokio::test]
async fn dolt_reads_a_row_from_before_the_class_as_legacy_and_keeps_it_so() {
    let scratch = Scratch::new("legacy-class");
    let mut store = Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store comes up");
    let pool = store
        .database("legacy_class")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let memory = DoltMemory::open(pool.clone());

    let thing = EntityId("thing:contract-bags".into());
    jojobot_adapters::testing::legacy::seed_entity_rows(
        &pool,
        NewEntity::new(thing.clone(), "Contract Bags", "contract-fixture"),
    )
    .await
    .expect("the row is seeded");
    let claim = memory
        .seed_capture(NewFact {
            fields: [("plain".to_string(), "p".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(thing.clone(), "an old claim", date(2026, 8, 1))
        })
        .await
        .expect("capture ok")
        .written()
        .expect("the claim lands");
    // The shape every row had before the class was kept: no class named.
    let badge = badge_of(&pool, thing.as_str()).await;
    sqlx::query("DELETE FROM field_write WHERE entity = ?")
        .bind(&badge)
        .execute(&pool)
        .await
        .expect("the capture's own row goes");
    sqlx::query(
        "INSERT INTO field_write (entity, `key`, ordinal, value, fact_id) VALUES (?, 'plain', 1, 'p', ?)",
    )
    .bind(&badge)
    .bind(claim.id.as_str())
    .execute(&pool)
    .await
    .expect("a row from before the class");
    let default: String = sqlx::query_scalar(
        "SELECT write_class FROM field_write WHERE entity = ? AND `key` = 'plain'",
    )
    .bind(&badge)
    .fetch_one(&pool)
    .await
    .expect("the row reads");
    assert_eq!(default, "legacy", "the column's default is the migration's");

    // The import reads the row as it stands, and the State serves it: the legacy
    // row is an own field that reached.
    let written = jojobot_adapters::testing::legacy::writer_over(&pool).await;
    let reads = reads_over(&written, &pool).await;
    assert_eq!(
        reads.fields(&thing).await.expect("fields")["plain"],
        "p",
        "a legacy row reaches its thing",
    );
    written
        .update_fact(
            &claim.address(),
            FactPatch {
                fields: [("plain".to_string(), "q".to_string())]
                    .into_iter()
                    .collect(),
                ..FactPatch::default()
            },
            &EntityId("bot:sigma".into()),
        )
        .await
        .expect("an own-field patch of a legacy key lands")
        .written()
        .expect("nothing blocks it");
    // **A patch keeps the key's class**: the key still reaches its thing, which a
    // key written under a class that stays on its record would not. The stored
    // spelling of the class is not read (rule 289).
    assert_eq!(
        reads.fields(&thing).await.expect("fields")["plain"],
        "q",
        "a patch keeps the key's class, so the key still reaches"
    );
    let trails = reads.key_trails(&thing).await.expect("the trails read");
    assert_eq!(trails.history["plain"].len(), 2, "{trails:?}");
    assert!(trails.record_writes.is_empty(), "{trails:?}");

    // **A legacy row is an own field that reached**, so the claim reads it as one,
    // with nothing set on the thing.
    let read = || async {
        reads
            .recall(&thing)
            .await
            .expect("recall")
            .into_iter()
            .find(|fact| fact.id == claim.id)
            .expect("the claim is there")
    };
    assert!(
        read().await.sets.is_empty(),
        "a legacy key is not a setting"
    );

    // **Named as a setting, it moves to the setting bag in one call**, and the
    // class of that write is `sets`.
    written
        .update_fact(
            &claim.address(),
            FactPatch {
                fields: [("plain".to_string(), "r".to_string())]
                    .into_iter()
                    .collect(),
                sets: ["plain".to_string()].into_iter().collect(),
                ..FactPatch::default()
            },
            &EntityId("bot:sigma".into()),
        )
        .await
        .expect("a legacy key named as a setting moves")
        .written()
        .expect("nothing blocks it");
    assert_eq!(reads.fields(&thing).await.expect("fields")["plain"], "r");
    assert!(read().await.sets.contains("plain"));
    let trails = reads.key_trails(&thing).await.expect("the trails read");
    assert_eq!(trails.history["plain"].len(), 3, "{trails:?}");

    store.stop().await;
}

/// **An edit and the claim that sets the thing are one transaction, over the real
/// store.** The contract case holds the rule against the fake. Here a claim that a
/// guard blocks after the edit was applied must leave the entity's row as it was,
/// which only a store that really holds the two in one transaction can do.
#[tokio::test]
async fn dolt_takes_an_edit_back_with_the_claim_it_was_made_with() {
    let scratch = Scratch::new("edit-with-claim");
    let mut store = Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store comes up");
    let pool = store
        .database("edit_with_claim")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;

    memory::an_entity_edited_with_a_claim_is_made_whole_or_not_at_all(
        &jojobot_adapters::testing::TestStore::open(&pool)
            .await
            .into_folded(),
    )
    .await;

    store.stop().await;
}

/// **A change nothing searches for is recorded and moves no signal.** The
/// history gains a record for each of them, and the count the search index
/// reads stays where it was; the one change it does read moves it by one.
/// Paired in one run, so a signal that stopped counting and a history that
/// stopped recording both fail here.
#[tokio::test]
async fn a_change_nothing_searches_for_is_recorded_and_moves_no_signal() {
    let pool = shared_database("session_history_signal")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let sessions_store = DoltSessions::open(pool);
    let run = sessions_store
        .begin(NewSession {
            bot: EntityId("bot:gamma".into()),
            sid: Sid("hs01".into()),
            focus: "working".into(),
            started_at: sessions::epoch(),
            timezone: None,
            started_on: None,
            id: None,
            key_hash: None,
        })
        .await
        .expect("begin ok");
    let signal = || async {
        sessions_store
            .write_summary()
            .await
            .expect("write_summary ok")
            .expect("the signal")
            .0
    };
    let before = signal().await;
    let recorded_before = sessions_store
        .session_history(&run.id)
        .await
        .expect("history reads")
        .len();

    sessions_store
        .add_served(&run.id, 5, jiff::civil::date(2026, 9, 2))
        .await
        .expect("served");
    sessions_store.reset_served(&run.id).await.expect("reset");
    sessions_store
        .set_timezone(&run.id, Some("Europe/Madrid"))
        .await
        .expect("zone");
    sessions_store
        .set_stated_day(&run.id, Some(date(2026, 3, 15)))
        .await
        .expect("day");
    sessions_store
        .set_key_hash(&run.id, "hash-one", &Default::default())
        .await
        .expect("rekey");
    sessions_store
        .set_charter_told(&run.id, sessions::epoch())
        .await
        .expect("charter");
    sessions_store
        .close(&run.id, SessionState::Abandoned)
        .await
        .expect("abandon");
    sessions_store.reopen(&run.id).await.expect("reopen");

    assert_eq!(
        signal().await,
        before,
        "a change nothing searches for moved the signal"
    );
    let recorded = sessions_store
        .session_history(&run.id)
        .await
        .expect("history reads");
    assert_eq!(
        recorded.len() - recorded_before,
        7,
        "each of the seven changes left a record: {recorded:?}"
    );

    sessions_store
        .set_focus(&run.id, "reading")
        .await
        .expect("focus");
    assert_eq!(
        signal().await,
        before + 1,
        "the one change the index reads moves the signal by one"
    );
}

/// **A record the store kept before it recorded what changed reads as
/// unrecorded, and the history goes on from it.** Its kind, value and moment are
/// NULL in the store and absent in the answer; it still counts toward the signal,
/// as it did; the next change is numbered after it; and an entry written before
/// its wordings were kept has none.
#[tokio::test]
async fn a_record_from_before_the_history_reads_as_unrecorded() {
    let pool = shared_database("session_history_old")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let sessions_store = DoltSessions::open(pool.clone());
    let run = sessions_store
        .begin(NewSession {
            bot: EntityId("bot:gamma".into()),
            sid: Sid("hs02".into()),
            focus: "working".into(),
            started_at: sessions::epoch(),
            timezone: None,
            started_on: None,
            id: None,
            key_hash: None,
        })
        .await
        .expect("begin ok");
    let entry = sessions_store
        .append(
            &run.id,
            NewEntry::manual("written long ago", sessions::epoch(), None),
        )
        .await
        .expect("append ok");
    // The shape an older build left: a bare record, and no wordings.
    sqlx::query(
        "UPDATE session_write SET written_at = NULL, changed = NULL, value = NULL
         WHERE session = ?",
    )
    .bind(run.id.as_str())
    .execute(&pool)
    .await
    .expect("the records go back to the old shape");
    sqlx::query("DELETE FROM journal_entry_write WHERE session = ?")
        .bind(run.id.as_str())
        .execute(&pool)
        .await
        .expect("the wordings go");
    let before = sessions_store
        .write_summary()
        .await
        .expect("write_summary ok")
        .expect("the signal")
        .0;

    sessions_store
        .set_focus(&run.id, "reading")
        .await
        .expect("focus");

    let history = sessions_store
        .session_history(&run.id)
        .await
        .expect("history reads");
    assert_eq!(history.len(), 3, "{history:?}");
    for old in &history[..2] {
        assert_eq!(
            (old.changed, old.value.as_deref(), old.written_at),
            (None, None, None)
        );
    }
    assert_eq!(
        (history[2].ordinal, history[2].value.as_deref()),
        (3, Some("reading")),
        "the next change is numbered after the old records"
    );
    assert!(history[2].written_at.is_some());
    assert_eq!(
        sessions_store
            .write_summary()
            .await
            .expect("write_summary ok")
            .expect("the signal")
            .0,
        before + 1,
        "the old records still count, and the focus adds one"
    );
    assert!(
        sessions_store
            .journal_history(&run.id, &entry.id)
            .await
            .expect("wordings read")
            .is_empty(),
        "an entry written before its wordings were kept has none"
    );
}

/// How many statements a capture on a member of a numbered collection may cost
/// for each member the collection holds, beyond what the same capture on a plain
/// thing costs. A capture reads the whole collection to check its numbers, so some
/// cost per member is the price: the walk down the tree asks about each member.
/// Reading each member's type table and writes with statements of its own cost
/// six per member on the real store, and the batched read costs two.
const STATEMENTS_PER_MEMBER: usize = 3;

/// **The statements the server has executed so far**, from its own counter.
async fn statements_run(pool: &sqlx::MySqlPool) -> usize {
    use sqlx::Row;
    let row = sqlx::query("SHOW GLOBAL STATUS LIKE 'Questions'")
        .fetch_one(pool)
        .await
        .expect("the server counts its statements");
    row.try_get::<String, _>("Value")
        .expect("the counter has a value")
        .parse()
        .expect("the counter is a number")
}

/// TEMPORARY(9.3.6) `q-933-capture-witnesses-retire`: kept W: statement budget per member.
/// **A capture on a member of a large numbered collection reads the collection in
/// a bounded number of statements per member.** A collection of 64 members
/// numbered by a key, a plain thing beside it, and the same note captured on each.
/// The statements the server runs for each capture are counted from its own
/// counter, which does not move with the load on the machine. **Paired**: both
/// captures land, so the count is about the reads and not about a refusal.
#[tokio::test]
async fn a_capture_on_a_member_of_a_large_numbered_collection_runs_a_bounded_number_of_statements_per_member()
 {
    use jojobot_domain::memory::{Guarded, guard};
    const MEMBERS: u32 = 64;
    // **A server of its own**: the count is the server's global statement counter, and
    // a case on a shared server would count the statements of every case beside it.
    let scratch = Scratch::new("numbered-cost");
    let mut store = Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store comes up");
    let pool = migrated_database(&store, "numberedcost")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let counter = pool.clone();
    let memory_store = jojobot_adapters::testing::TestStore::open(&pool).await;

    // Entities of one family share words, and the guard asks to be told apart.
    let add = |new: NewEntity| {
        let memory_store = &memory_store;
        async move {
            match memory_store
                .writes
                .add_entity(new.clone())
                .await
                .expect("add")
            {
                Guarded::Blocked {
                    attempted,
                    candidates,
                } => memory_store
                    .writes
                    .add_entity(NewEntity {
                        override_token: Some(guard::override_token(&attempted, &candidates)),
                        override_reason: Some("a fixture of the same family".into()),
                        ..new
                    })
                    .await
                    .expect("add again")
                    .written()
                    .expect("not blocked twice"),
                other => other.written().expect("written"),
            };
        }
    };
    let note = |about: &EntityId, text: String| {
        memory::state(NewFact {
            fields: [("note".to_string(), text.clone())].into_iter().collect(),
            ..NewFact::about(about.clone(), text, date(2026, 10, 2))
        })
    };
    let collection = EntityId("topic:contract-cost-book".into());
    let plain = EntityId("topic:contract-cost-note".into());
    add(NewEntity::new(
        collection.clone(),
        "Tally book",
        "cost-fixture",
    ))
    .await;
    add(NewEntity::new(plain.clone(), "Plain note", "cost-fixture")).await;
    memory_store
        .writes
        .capture(memory::state(NewFact {
            fields: [("numbers_by".to_string(), "slot".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(collection.clone(), "numbers its rows", date(2026, 10, 1))
        }))
        .await
        .expect("the collection numbers")
        .written()
        .expect("not blocked");
    let mut last = collection.clone();
    for n in 1..=MEMBERS {
        let row = format!("contract-cost-row-{n}");
        last = EntityId(format!("decision:{row}"));
        add(NewEntity {
            parent: Some(collection.clone()),
            ..NewEntity::new(
                last.clone(),
                format!("Tally row {n} of the book"),
                "cost-fixture",
            )
        })
        .await;
        memory_store
            .writes
            .capture(memory::state(NewFact {
                fields: [("slot".to_string(), n.to_string())].into_iter().collect(),
                ..NewFact::about(last.clone(), format!("row {n}"), date(2026, 10, 1))
            }))
            .await
            .expect("a row takes its number")
            .written()
            .expect("not blocked");
    }

    let statements_for = async |target: &EntityId, text: &str| {
        let fact = note(target, text.to_string());
        let before = statements_run(&counter).await;
        memory_store
            .writes
            .capture(fact)
            .await
            .expect("the note lands")
            .written()
            .expect("not blocked");
        statements_run(&counter).await - before
    };
    let on_member = statements_for(&last, "a note on a member").await;
    let on_plain = statements_for(&plain, "a note on a plain thing").await;
    let per_member = (on_member - on_plain) as f64 / MEMBERS as f64;
    assert!(
        on_member <= on_plain + STATEMENTS_PER_MEMBER * MEMBERS as usize,
        "a capture on one of {MEMBERS} members ran {on_member} statements against {on_plain} \
         on a plain thing: {per_member:.2} per member, more than {STATEMENTS_PER_MEMBER}"
    );

    store.stop().await;
}

/// **The operator's name and aliases on a supplied record, over the real store.**
/// The case the fake runs, run here: every read shows the name, the near-miss
/// screen on a new thing and on an edit of a stored one sees the alias, and the
/// store holds no row at the supplied handle.
#[tokio::test]
async fn the_operators_name_on_a_supplied_record_reads_and_screens_over_the_real_store() {
    use jojobot_adapters::testing::overlay_contract;

    let scratch = Scratch::new("overlay");
    let mut store = Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store comes up");
    let pool = migrated_database(&store, "overlay")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let supplied = overlay_contract::supplied();
    // An edit is decided over the claims State a writer holds, which holds the
    // supplied records under their supply identities.
    jojobot_adapters::testing::TestStore::knowing(&pool, supplied.clone()).await;
    let bare = Folded::new(Arc::new(
        DoltMemory::open(pool.clone())
            .journaled()
            .knowing(supplied.clone()),
    ));
    bare.rebuild().await.expect("the image fills");
    overlay_contract::the_operators_own_view(&bare).await;
    let served = bare;

    overlay_contract::the_operator_names_a_supplied_record_and_every_read_shows_it(&served).await;

    let rows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM entity WHERE id = 'view:loops'")
        .fetch_one(&pool)
        .await
        .expect("the entity table reads");
    assert_eq!(rows, 0, "the overlay is keys on the handle, never a row");

    store.stop().await;
}

/// **The overlay's keys are written by the edit that sets a name, and by nothing
/// else, over the real store.** A capture, a group of captures, a first claim and
/// an edit's claim that name one are refused, and the record keeps the build's
/// name.
#[tokio::test]
async fn a_caller_cannot_write_the_overlay_keys_around_the_screen_over_the_real_store() {
    use jojobot_adapters::testing::overlay_contract::supplied;
    use jojobot_domain::memory::owned::OVERLAY_NAME;
    use jojobot_domain::memory::{EntityPatch, MemoryError};

    let pool = shared_database("overlay_keys_refused")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let served = jojobot_adapters::testing::TestStore::knowing(&pool, supplied()).await;
    let id = EntityId("view:loops".into());
    let sneaking = || {
        let mut fact = NewFact::about(id.clone(), "a name", jiff::civil::date(2026, 10, 12));
        fact.fields
            .insert(OVERLAY_NAME.to_string(), "Sneaked".to_string());
        fact.sets.insert(OVERLAY_NAME.to_string());
        fact
    };
    assert!(matches!(
        served.writes.capture(sneaking()).await,
        Err(MemoryError::InvalidFact(_))
    ));
    assert!(matches!(
        served
            .writes
            .capture_many(vec![sneaking()], Default::default())
            .await,
        Err(MemoryError::InvalidFact(_))
    ));
    assert!(matches!(
        served
            .writes
            .update_entity_with_claim(&id, EntityPatch::default(), sneaking())
            .await,
        Err(MemoryError::InvalidFact(_))
    ));
    // An edit of a claim and a retraction reach the log through one act, and the
    // overlay's keys are refused there, in the edit's fields and in the companion
    // claim alike.
    let ordinary = served
        .writes
        .capture(NewFact::about(
            id.clone(),
            "an ordinary claim",
            jiff::civil::date(2026, 10, 12),
        ))
        .await
        .expect("an ordinary claim is captured")
        .written()
        .expect("nothing blocks it");
    let caller = EntityId("bot:sigma".into());
    let mut patch = jojobot_domain::memory::FactPatch::default();
    patch
        .fields
        .insert(OVERLAY_NAME.to_string(), "Sneaked".to_string());
    assert!(matches!(
        served
            .writes
            .update_fact(&ordinary.address(), patch, &caller)
            .await,
        Err(MemoryError::InvalidFact(_))
    ));
    let mut clearing = jojobot_domain::memory::FactPatch::default();
    clearing.clear_fields.push(OVERLAY_NAME.to_string());
    assert!(matches!(
        served
            .writes
            .update_fact(&ordinary.address(), clearing, &caller)
            .await,
        Err(MemoryError::InvalidFact(_))
    ));
    assert!(matches!(
        served
            .writes
            .retract_with_claim(
                &ordinary.address(),
                None,
                jiff::civil::date(2026, 10, 12),
                &caller,
                None,
                sneaking(),
            )
            .await,
        Err(MemoryError::InvalidFact(_))
    ));
    let listed = served.reads.list_entities(None).await.expect("lists");
    assert_eq!(
        listed.iter().find(|e| e.id == id).map(|e| e.name.as_str()),
        Some("The loops view")
    );
}

/// **An upgrade that changes the shipped name leaves the operator's name on top,
/// and a record they never named takes the new one.** One real store, two builds:
/// the first ships two views and the operator names one; the second ships the
/// same two under other names. Without the second half a layer that froze every
/// name at the first build would pass the first.
#[tokio::test]
async fn an_upgrade_that_renames_a_shipped_record_leaves_the_operators_name_on_top() {
    use jojobot_adapters::testing::overlay_contract::{shipped_record_as, supplied};
    use jojobot_domain::memory::EntityPatch;

    let pool = shared_database("overlay_upgrade")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let first_build = supplied();
    let before = jojobot_adapters::testing::legacy::writer_over_knowing(&pool, first_build)
        .await
        .0;
    let named = EntityId("view:loops".into());
    before
        .update_entity(
            &named,
            EntityPatch {
                name: Some("Weekly rounds".into()),
                ..Default::default()
            },
        )
        .await
        .expect("the operator names it")
        .written()
        .expect("it lands");

    // The second build: the same handles, other shipped names.
    let second_build = Provisions::new(vec![
        shipped_record_as("loops", "Loop board"),
        shipped_record_as("ready", "Ready board"),
    ]);
    // The first build is shut down: one writer holds the log at a time.
    drop(before);
    let after = jojobot_adapters::testing::legacy::writer_over_knowing(&pool, second_build)
        .await
        .0;
    let listed = after.list_entities(None).await.expect("lists");
    let name_of = |handle: &str| {
        listed
            .iter()
            .find(|entity| entity.id.as_str() == handle)
            .map(|entity| entity.name.clone())
    };
    assert_eq!(
        name_of("view:loops").as_deref(),
        Some("Weekly rounds"),
        "the operator's name stays on top of the new build"
    );
    assert_eq!(
        name_of("view:ready").as_deref(),
        Some("Ready board"),
        "a record the operator never named takes the new build's name"
    );
}

/// **A sets-only edit of a record the build still supplies lands, over the real
/// store.** The edit's claim is the settings claim `update_entity` writes: it wears
/// the engine's own label and runs inside a verb's job.
#[tokio::test]
async fn a_sets_only_edit_of_a_still_supplied_record_lands_over_the_real_store() {
    use jojobot_adapters::testing::overlay_contract::supplied;
    use jojobot_domain::memory::EntityPatch;

    let pool = shared_database("overlay_edit")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let provisions = supplied();
    jojobot_adapters::testing::legacy::import_claims_supplying(&pool, &provisions).await;
    let served = jojobot_adapters::testing::TestStore::over_begun_log(
        &pool,
        Arc::new(
            DoltMemory::open(pool.clone())
                .journaled()
                .knowing(provisions),
        ),
    )
    .await;
    let handle = EntityId("view:loops".into());
    let claim = jojobot_domain::memory::NewFact {
        sets: ["note_9".to_string()].into(),
        verb_labels: [
            jojobot_domain::memory::review::SETTINGS_RECORD.to_string(),
            jojobot_domain::memory::review::REVIEW_MARK.to_string(),
        ]
        .into(),
        fields: jojobot_domain::memory::review::settings_fields(
            [("note_9".to_string(), "kept on top".to_string())].into(),
        ),
        ..jojobot_domain::memory::NewFact::about(
            handle.clone(),
            "Set note_9 on @view:loops.",
            date(2026, 11, 9),
        )
    };
    let job =
        || jojobot_domain::log::claims::job::test_job(&jojobot_domain::actor::Actor::Operator);
    let (_, landed) = jojobot_domain::log::claims::job::within(
        job(),
        served
            .writes
            .update_entity_with_claim(&handle, EntityPatch::default(), claim.clone()),
    )
    .await
    .expect("the edit answers")
    .written()
    .expect("nothing blocks the edit");

    // The key reaches the thing, and the label stays on the one record.
    assert_eq!(
        served
            .reads
            .fields(&handle)
            .await
            .expect("the keys read")
            .get("note_9"),
        Some(&"kept on top".to_string()),
        "the edit's key is not on the thing"
    );
    let recalled = served.reads.recall(&handle).await.expect("recall answers");
    assert!(
        recalled.iter().any(|fact| fact.id == landed.id),
        "the edit's claim is not in the read: {recalled:?}"
    );
    let settings_records = recalled
        .iter()
        .filter(|fact| fact.fields.contains_key("settings_record"))
        .count();
    assert_eq!(settings_records, 1, "a second settings record was written");

    // The other half: a public capture of the engine's label is still refused.
    // A control, not a red of its own: on the regression the edit above fails first.
    // A public capture names no verb label, so the engine's label is a key it sent.
    let mut public = claim;
    public.verb_labels.clear();
    let refused =
        jojobot_domain::log::claims::job::within(job(), served.writes.capture(public)).await;
    assert!(
        matches!(&refused, Err(jojobot_domain::memory::MemoryError::InvalidFact(words))
            if words.contains("settings_record")),
        "a public capture of the engine's label was not refused: {refused:?}"
    );
}

/// **The stack the server serves through over a real store whose import bound the
/// build's records in the claims State**, as the boot's reconcile does. The
/// import's writer is dropped once it has drained: one that lives on holds the
/// log's one-writer lock, and the journaled store opened next waits for it and
/// gives up.
async fn served_over_a_bound_store(pool: &sqlx::MySqlPool) -> TestStore {
    use jojobot_adapters::testing::overlay_contract::supplied;
    let provisions = supplied();
    {
        let importing = Writer::default();
        jojobot_adapters::claims_import::import_claims_once(
            &importing,
            pool,
            &provisions,
            jiff::Timestamp::from_second(1_700_000_000).expect("a moment"),
        )
        .await
        .expect("the claims import runs");
        importing.drain().await;
    }
    jojobot_adapters::testing::declare_shipped_kinds_in_the_log_supplying(pool, &provisions).await;
    jojobot_adapters::testing::TestStore::over_begun_log(
        pool,
        Arc::new(
            DoltMemory::open(pool.clone())
                .journaled()
                .knowing(provisions),
        ),
    )
    .await
}

fn an_operator_job() -> jojobot_domain::log::claims::job::CaptureJob {
    jojobot_domain::log::claims::job::test_job(&jojobot_domain::actor::Actor::Operator)
}

/// **The operator's name and aliases on a record the build supplies are served
/// back, over the real store.** The edit is logged on the State's own object for
/// the record, and its rows have to be filed where the row readers look for the
/// record, which is its handle.
#[tokio::test]
async fn a_name_and_aliases_set_on_a_supplied_record_are_served_back_over_the_real_store() {
    let pool = shared_database("overlay_name")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let served = served_over_a_bound_store(&pool).await;
    let handle = EntityId("view:loops".into());

    jojobot_domain::log::claims::job::within(
        an_operator_job(),
        served.writes.update_entity(
            &handle,
            EntityPatch {
                name: Some("Weekly rounds".into()),
                aliases: Some(vec!["rounds".into()]),
                ..Default::default()
            },
        ),
    )
    .await
    .expect("the edit answers")
    .written()
    .expect("nothing blocks the edit");

    let wears = |listed: Vec<jojobot_domain::memory::Entity>| {
        listed
            .into_iter()
            .find(|entity| entity.id == handle)
            .map(|entity| (entity.name, entity.aliases))
    };
    let wanted = Some(("Weekly rounds".to_string(), vec!["rounds".to_string()]));
    assert_eq!(
        wears(served.reads.list_entities(None).await.expect("lists")),
        wanted,
        "the listing does not wear the operator's name"
    );
    served.rebuild().await.expect("the image fills again");
    assert_eq!(
        wears(served.reads.list_entities(None).await.expect("lists")),
        wanted,
        "the listing does not wear the operator's name after a rebuild"
    );

    // A stack opened afresh on the same database, as a restart opens one.
    drop(served);
    let provisions = jojobot_adapters::testing::overlay_contract::supplied();
    let again = jojobot_adapters::testing::TestStore::over_begun_log(
        &pool,
        Arc::new(
            DoltMemory::open(pool.clone())
                .journaled()
                .knowing(provisions),
        ),
    )
    .await;
    assert_eq!(
        wears(again.reads.list_entities(None).await.expect("lists")),
        wanted,
        "the listing does not wear the operator's name after a restart"
    );
}

/// **A claim the capture verb writes on a record the build supplies is read back
/// by every row reader, over the real store.** Not only the overlay: the key it
/// sets and the claim itself are the record's, whichever way it was named.
#[tokio::test]
async fn a_claim_captured_on_a_supplied_record_is_read_back_over_the_real_store() {
    let pool = shared_database("overlay_capture")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let served = served_over_a_bound_store(&pool).await;
    let handle = EntityId("view:loops".into());

    let landed = jojobot_domain::log::claims::job::within(
        an_operator_job(),
        served.writes.capture(NewFact {
            sets: ["answer_9".to_string()].into(),
            fields: [("answer_9".to_string(), "kept on top".to_string())].into(),
            ..NewFact::about(handle.clone(), "an answer", date(2026, 11, 9))
        }),
    )
    .await
    .expect("the capture answers")
    .written()
    .expect("nothing blocks the capture");

    assert_eq!(
        served
            .reads
            .fields(&handle)
            .await
            .expect("the keys read")
            .get("answer_9"),
        Some(&"kept on top".to_string()),
        "the key the capture set is not on the record"
    );
    assert!(
        served
            .reads
            .recall(&handle)
            .await
            .expect("recall answers")
            .iter()
            .any(|fact| fact.id == landed.id),
        "the claim is not in the read of the record"
    );
}

/// **A claim that points at a record the build supplies is read back with its
/// pointers by handle, over the real store.** The claim's edge object, its ref and
/// the claim it was derived from, which is homed on a supplied record, are each
/// filed under the handle the rows know the record by.
#[tokio::test]
async fn a_claim_that_points_at_a_supplied_record_is_read_back_by_handle_over_the_real_store() {
    let pool = shared_database("overlay_pointers")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let served = served_over_a_bound_store(&pool).await;
    let from = EntityId("view:loops".into());
    let target = EntityId("view:ready".into());

    let source = jojobot_domain::log::claims::job::within(
        an_operator_job(),
        served.writes.capture(NewFact::about(
            target.clone(),
            "the claim it comes from",
            date(2026, 11, 9),
        )),
    )
    .await
    .expect("the first capture answers")
    .written()
    .expect("nothing blocks the first capture");
    let pointing = jojobot_domain::log::claims::job::within(
        an_operator_job(),
        served.writes.capture(NewFact {
            edge: Some(Edge {
                shape: EdgeShape::About,
                object: target.clone(),
            }),
            refs: vec![target.clone()],
            derived_from: Some(FactAddress::new(target.clone(), source.id.clone())),
            ..NewFact::about(from.clone(), "points at the other view", date(2026, 11, 9))
        }),
    )
    .await
    .expect("the second capture answers")
    .written()
    .expect("nothing blocks the second capture");

    let read = served
        .reads
        .recall(&from)
        .await
        .expect("recall answers")
        .into_iter()
        .find(|fact| fact.id == pointing.id)
        .expect("the claim is in the read of its record");
    assert_eq!(
        read.edge,
        Some(Edge {
            shape: EdgeShape::About,
            object: target.clone()
        }),
        "the edge object is not the handle"
    );
    assert_eq!(read.refs, vec![target.clone()], "the ref is not the handle");
    assert_eq!(
        read.derived_from,
        Some(FactAddress::new(target, source.id)),
        "the claim it was derived from is not homed on the handle"
    );
}

/// **A legacy write that names a supplied record files its pointers on the record's
/// identity, over the real store.** The row-writing path decodes a stored name in the
/// import's order, so the edge, the ref and the field link at a supplied handle land on
/// the supply identity the State binds it to: the record's `referring_to` names the
/// holder, and the holder's claim reads back by handle.
#[tokio::test]
async fn a_legacy_write_naming_a_supplied_record_files_its_pointers_on_its_identity() {
    let pool = shared_database("overlay_legacy_pointers")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let served = served_over_a_bound_store(&pool).await;
    let reads = reads_over(&served, &pool).await;
    let loops = EntityId("view:loops".into());
    let holder = EntityId("work:contract-links-alpha".into());

    let first = NewFact {
        edge: Some(Edge {
            shape: EdgeShape::About,
            object: loops.clone(),
        }),
        refs: vec![loops.clone()],
        fields: [("blocks".to_string(), loops.to_string())]
            .into_iter()
            .collect(),
        ..NewFact::about(
            holder.clone(),
            "keeps an eye on the loops",
            date(2026, 11, 9),
        )
    };
    let (_, landed) = jojobot_domain::log::claims::job::within(
        an_operator_job(),
        served.writes.add_entity_with_first_claim(
            NewEntity::new(holder.clone(), "Holder", "contract-fixture"),
            first,
        ),
    )
    .await
    .expect("the creation answers")
    .written()
    .expect("nothing blocks the creation");

    let pointing = reads
        .referring_to(&loops)
        .await
        .expect("referring_to answers");
    assert!(
        pointing.iter().any(|fact| fact.id == landed.id),
        "the supplied record's referring_to does not name the holder: {pointing:?}"
    );
    let read = reads
        .recall(&holder)
        .await
        .expect("recall answers")
        .into_iter()
        .find(|fact| fact.id == landed.id)
        .expect("the claim is in the read of its holder");
    assert_eq!(read.edge.map(|edge| edge.object), Some(loops.clone()));
    assert_eq!(read.refs, vec![loops]);
}

/// **A stored row at a supplied handle still takes the claim** (rule 508): the row
/// wears the handle, so the claim lands on the row and not on the supply identity.
#[tokio::test]
async fn a_stored_row_at_a_supplied_handle_still_takes_a_legacy_claim() {
    use jojobot_adapters::testing::overlay_contract::supplied;
    let pool = shared_database("overlay_row_wins")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let handle = EntityId("view:loops".into());
    // The operator's own row, made before the build supplied the handle.
    jojobot_adapters::testing::legacy::seed_entity_rows(
        &pool,
        NewEntity::new(handle.clone(), "My rounds", "user-named"),
    )
    .await
    .expect("the row is stored");
    let provisions = supplied();
    jojobot_adapters::testing::legacy::import_claims_supplying(&pool, &provisions).await;
    let served = jojobot_adapters::testing::TestStore::over_begun_log(
        &pool,
        Arc::new(
            DoltMemory::open(pool.clone())
                .journaled()
                .knowing(provisions),
        ),
    )
    .await;
    let claim = jojobot_domain::memory::NewFact {
        sets: ["note_9".to_string()].into(),
        verb_labels: [
            jojobot_domain::memory::review::SETTINGS_RECORD.to_string(),
            jojobot_domain::memory::review::REVIEW_MARK.to_string(),
        ]
        .into(),
        fields: jojobot_domain::memory::review::settings_fields(
            [("note_9".to_string(), "kept on the row".to_string())].into(),
        ),
        ..NewFact::about(handle.clone(), "Set note_9.", date(2026, 11, 9))
    };
    jojobot_domain::log::claims::job::within(
        an_operator_job(),
        served
            .writes
            .update_entity_with_claim(&handle, EntityPatch::default(), claim),
    )
    .await
    .expect("the edit answers")
    .written()
    .expect("nothing blocks the edit");
    let fields = served.reads.fields(&handle).await.expect("the keys read");
    assert_eq!(
        fields.get("note_9").map(String::as_str),
        Some("kept on the row")
    );
    let listed = served.reads.list_entities(None).await.expect("lists");
    let names: Vec<_> = listed
        .iter()
        .filter(|entity| entity.id == handle)
        .map(|entity| entity.name.as_str())
        .collect();
    assert_eq!(names, vec!["My rounds"], "the row answers at its handle");
}

/// **A review stamp is not a later change than the write that carries it, in the
/// real store.** The store stamps each key of a write with a moment of its own;
/// the stamp has to be the newest of them, or defrag's own write puts the thing
/// straight back in its queue.
#[tokio::test]
async fn a_review_stamp_is_not_a_later_change_than_its_own_write_in_the_real_store() {
    let pool = shared_database("review_stamp")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let memory = jojobot_adapters::testing::TestStore::open(&pool).await;
    memory::a_review_stamp_is_not_a_later_change_than_the_write_that_carries_it(&*memory).await;
}

/// **A creation writes the records beside its first claim in one act, in the real
/// store.** The contract runs in parts; this holds the one case on its own.
#[tokio::test]
async fn a_creation_writes_the_records_beside_its_first_claim_in_the_real_store() {
    let pool = shared_database("alongside")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let memory = jojobot_adapters::testing::TestStore::open(&pool).await;
    memory::a_creation_writes_the_records_beside_its_first_claim_in_one_act(&*memory).await;
}

/// **A merged bot's newest write counts its real writes and none of its ledgers,
/// in the real store.** Claim ids are local to a bot, so after a merge two records
/// of the merged bot can wear one id; the ledger is found by its label.
#[tokio::test]
async fn a_merged_bots_newest_write_counts_its_real_writes_in_the_real_store() {
    let scratch = Scratch::new("merged-ledgers");
    let mut store = Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store comes up");
    let pool = migrated_database(&store, "merged_ledgers")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let memory = jojobot_adapters::testing::TestStore::open(&pool).await;
    memory::a_merged_bots_newest_write_counts_its_real_writes_and_none_of_its_ledgers(&*memory)
        .await;
    store.stop().await;
}

/// **Another session may set the seam of a testimony section, in the real
/// store, and nothing else of its edges.** The gate is the domain's, and the store
/// applies it to the write.
#[tokio::test]
async fn another_sessions_seam_lands_on_a_testimony_section_in_the_real_store() {
    let pool = shared_database("seam_leads")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let memory = jojobot_adapters::testing::TestStore::open(&pool).await;
    memory::another_sessions_blank_lead_on_a_testimony_section_lands_and_nothing_else_does(
        &*memory,
    )
    .await;
}

/// **A write of jojobot's own bookkeeping is no change of the thing, in the real
/// store.** The record of the release notes a bot was told is written and
/// rewritten at start; the newest moment of the thing stays as it was.
#[tokio::test]
async fn a_bookkeeping_write_is_no_change_of_the_thing_in_the_real_store() {
    let pool = shared_database("bookkept")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let memory = jojobot_adapters::testing::TestStore::open(&pool).await;
    memory::a_bookkeeping_write_is_no_change_of_the_thing(&*memory).await;
}

/// TEMPORARY(9.3.6) `q-933-capture-witnesses-retire`: kept W: claims read on a capped home.
/// **A write pays for a ceiling only where a ceiling applies.** A capture onto a
/// person reads the claims of the person no more than the capture of a first
/// claim does, however many the person holds, because a person has no ceiling and
/// sets none. A capture onto a thread still reads the claims it counts.
#[tokio::test]
async fn a_capture_reads_the_claims_of_its_home_only_where_a_ceiling_applies() {
    let pool = shared_database("capture_ceiling_reads")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let dolt = std::sync::Arc::new(DoltMemory::open(pool.clone()).journaled());
    let memory = jojobot_adapters::testing::TestStore::over(&pool, dolt.clone()).await;

    let person = EntityId::person("person:milhouse");
    memory
        .writes
        .add_entity(NewEntity::new(person.clone(), "Milhouse", "user-named"))
        .await
        .expect("add ok")
        .written()
        .expect("not blocked");
    let thread = EntityId("thread:contract-records-two".into());
    memory
        .writes
        .add_entity(NewEntity::new(
            thread.clone(),
            "The kettle line",
            "user-named",
        ))
        .await
        .expect("add ok")
        .written()
        .expect("not blocked");

    // The claims one capture of this home reads, as the store counts them.
    let reads_of_one_capture = |home: &EntityId, what: String| {
        let memory = &memory;
        let dolt = &dolt;
        let home = home.clone();
        async move {
            let before = dolt.claim_projections();
            memory
                .writes
                .capture(NewFact::about(home, what, date(2026, 9, 1)))
                .await
                .expect("capture ok")
                .written()
                .expect("not blocked");
            dolt.claim_projections() - before
        }
    };
    let at_one = reads_of_one_capture(&person, "wears glasses".into()).await;
    for n in 2..50 {
        memory
            .writes
            .capture(NewFact::about(
                person.clone(),
                format!("claim {n}"),
                date(2026, 9, 1),
            ))
            .await
            .expect("capture ok")
            .written()
            .expect("not blocked");
    }
    let at_fifty = reads_of_one_capture(&person, "claim 50".into()).await;
    assert_eq!(
        (at_one, at_fifty),
        (0, 0),
        "a person has no ceiling, so a capture onto one reads none of its claims"
    );

    let on_a_thread = reads_of_one_capture(&thread, "boils water".into()).await;
    assert_eq!(
        on_a_thread, 0,
        "a thread has a ceiling, and the capture counts its claims in the State and reads no row"
    );
}

/// **The real store counts only a bot's own connection claims as its thoughts.**
/// A claim whose first write was another bot's run reads back as another's and
/// takes no seat in the room; a claim whose run no row answers to counts, as one
/// with no session does. The runs are rows in the store's own session table, one
/// holding its bot as the handle it was begun under and the other as the key.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn dolt_counts_only_the_bots_own_connection_claims_as_its_thoughts() {
    use jojobot_domain::memory::thought_room;
    let pool = shared_database("thoughtwriters")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let memory = jojobot_adapters::testing::TestStore::open(&pool)
        .await
        .into_folded();
    let sessions = DoltSessions::open(pool.clone());
    for (handle, name) in [
        ("bot:milhouse", "Milhouse"),
        ("bot:lisa", "Lisa"),
        ("thing:the-fern", "The Fern"),
        ("thing:the-couch", "The Couch"),
        ("thing:jukebox", "The Jukebox"),
        ("thing:battery", "The Battery"),
    ] {
        memory
            .add_entity(NewEntity::new(EntityId(handle.into()), name, "case"))
            .await
            .expect("added")
            .written()
            .expect("not blocked");
    }
    let milhouse = EntityId("bot:milhouse".into());
    let lisa = EntityId("bot:lisa".into());
    let lisa_key = EntityId(badge_of(&pool, "bot:lisa").await);
    for (bot, run) in [(milhouse.clone(), "sa01"), (lisa_key, "sb01")] {
        sessions
            .begin(NewSession {
                bot,
                sid: Sid(run.into()),
                focus: "writing".into(),
                started_at: sessions::epoch(),
                timezone: None,
                started_on: None,
                id: None,
                key_hash: None,
            })
            .await
            .expect("begin ok");
    }
    let thought = |on: &EntityId, to: &str, words: &str, run: Option<&str>| NewFact {
        edge: Some(Edge::new(EdgeShape::Connection, EntityId(to.into()))),
        session: run.map(str::to_string),
        ..NewFact::about(on.clone(), words, date(2026, 10, 1))
    };

    memory
        .capture(memory::state(NewFact {
            fields: [("thought_capacity".to_string(), "2".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(milhouse.clone(), "capacity is two", date(2026, 10, 1))
        }))
        .await
        .expect("captured")
        .written()
        .expect("not blocked");
    for (to, words) in [
        ("thing:the-fern", "the fern needs water"),
        ("thing:battery", "the battery needs replacing"),
    ] {
        memory
            .capture(thought(&milhouse, to, words, Some("sa01")))
            .await
            .expect("the bot's own thought lands")
            .written()
            .expect("not blocked");
    }

    // ── another bot's claim lands in the full room, and takes no seat ────────
    let foreign = memory
        .capture(NewFact {
            written_by_bot: Some(lisa.clone()),
            ..thought(
                &milhouse,
                "thing:the-couch",
                "the couch needs a leg",
                Some("sb01"),
            )
        })
        .await
        .expect("a claim another bot writes is not refused for a full room")
        .written()
        .expect("not blocked");
    let read = memory.recall(&milhouse).await.expect("recall ok");
    let find = |id: &jojobot_domain::memory::FactId| {
        read.iter()
            .find(|f| &f.id == id)
            .expect("the claim is read")
            .clone()
    };
    assert!(
        find(&foreign.id).written_by_another,
        "read back as another bot's"
    );
    assert_eq!(
        thought_room(&read).len(),
        2,
        "the room holds the bot's own two"
    );
    assert!(
        thought_room(&read).iter().all(|f| !f.written_by_another),
        "and none of them is another bot's"
    );

    // ── the bot's own third thought is still refused ─────────────────────────
    let refused = memory
        .capture(thought(
            &milhouse,
            "thing:jukebox",
            "the kettle needs descaling",
            Some("sa01"),
        ))
        .await
        .expect_err("a full room refuses the bot's own thought");
    assert!(
        matches!(
            refused,
            MemoryError::RoomFull {
                live: 2,
                capacity: 2,
                ..
            }
        ),
        "{refused:?}"
    );

    // ── a run no row answers to counts as the bot's own ──────────────────────
    let refused = memory
        .capture(thought(
            &milhouse,
            "thing:jukebox",
            "the kettle needs descaling",
            Some("zz99"),
        ))
        .await
        .expect_err("a claim whose run is unknown is weighed as a thought");
    assert!(
        matches!(refused, MemoryError::RoomFull { .. }),
        "{refused:?}"
    );

    // ── an edit by the owner does not adopt it ───────────────────────────────
    memory
        .update_fact(
            &FactAddress::new(milhouse.clone(), foreign.id.clone()),
            FactPatch {
                content: Some("the couch needs a new leg".into()),
                provenance: Some(Provenance::Inference),
                session: Some("sa01".into()),
                ..FactPatch::default()
            },
            &lisa,
        )
        .await
        .expect("the owner may edit the claim");
    let read = memory.recall(&milhouse).await.expect("recall ok");
    assert!(
        read.iter()
            .find(|f| f.id == foreign.id)
            .expect("still there")
            .written_by_another,
        "an edit does not change who first wrote the claim"
    );
    assert_eq!(thought_room(&read).len(), 2);

    // ── a merge counts a claim as the survivor's only if its bot wrote it ────
    memory
        .capture(thought(
            &EntityId("thing:the-couch".into()),
            "thing:the-fern",
            "the couch frame is loose",
            Some("sa01"),
        ))
        .await
        .expect("captured")
        .written()
        .expect("not blocked");
    let blocked = memory
        .merge(
            &EntityId("thing:the-couch".into()),
            &milhouse,
            None,
            date(2026, 10, 2),
            &lisa,
            None,
        )
        .await
        .expect_err("the bot's own claim on the duplicate would overfill the room");
    assert!(
        matches!(blocked, MemoryError::MergeOverfillsRoom { .. }),
        "{blocked:?}"
    );
    memory
        .capture(thought(
            &EntityId("thing:jukebox".into()),
            "thing:the-fern",
            "the kettle is limed",
            Some("sb01"),
        ))
        .await
        .expect("captured")
        .written()
        .expect("not blocked");
    memory
        .merge(
            &EntityId("thing:jukebox".into()),
            &milhouse,
            None,
            date(2026, 10, 2),
            &lisa,
            None,
        )
        .await
        .expect("another bot's claim on the duplicate takes no seat");
    let read = memory.recall(&milhouse).await.expect("recall ok");
    assert_eq!(
        thought_room(&read).len(),
        2,
        "the room still holds the bot's own two"
    );
}

/// **A bot is a writer of a thread only for a thought it wrote itself.** Another
/// bot's connection claim on it, pointing at the thread, makes it none; its own
/// thought makes it one. The runs are rows in the store's own session table.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn dolt_makes_a_bot_a_writer_of_a_thread_only_for_a_thought_it_wrote() {
    let pool = shared_database("threadwriters")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let memory = jojobot_adapters::testing::TestStore::open(&pool)
        .await
        .into_folded();
    let sessions = DoltSessions::open(pool.clone());
    for (handle, name) in [
        ("bot:milhouse", "Milhouse"),
        ("bot:lisa", "Lisa"),
        ("thread:milhouse-moves", "Milhouse moves"),
    ] {
        memory
            .add_entity(NewEntity::new(EntityId(handle.into()), name, "case"))
            .await
            .expect("added")
            .written()
            .expect("not blocked");
    }
    let milhouse = EntityId("bot:milhouse".into());
    let thread = EntityId("thread:milhouse-moves".into());
    let lisa_key = EntityId(badge_of(&pool, "bot:lisa").await);
    for (bot, run) in [(milhouse.clone(), "sa01"), (lisa_key, "sb01")] {
        sessions
            .begin(NewSession {
                bot,
                sid: Sid(run.into()),
                focus: "writing".into(),
                started_at: sessions::epoch(),
                timezone: None,
                started_on: None,
                id: None,
                key_hash: None,
            })
            .await
            .expect("begin ok");
    }
    let points_at_the_thread = |words: &str, run: &str| NewFact {
        edge: Some(Edge::new(EdgeShape::Connection, thread.clone())),
        session: Some(run.to_string()),
        ..NewFact::about(milhouse.clone(), words, date(2026, 10, 1))
    };

    // lisa's claim on milhouse is an ordinary claim: milhouse writes nothing here.
    memory
        .capture(NewFact {
            written_by_bot: Some(EntityId("bot:lisa".into())),
            ..points_at_the_thread("the move is on for spring", "sb01")
        })
        .await
        .expect("captured")
        .written()
        .expect("not blocked");
    assert_eq!(
        memory.thought_writers(&thread).await.expect("writers read"),
        Vec::<EntityId>::new(),
        "another bot's claim makes no writer"
    );

    // milhouse's own thought makes milhouse one.
    memory
        .capture(points_at_the_thread(
            "milhouse will carry the boxes",
            "sa01",
        ))
        .await
        .expect("captured")
        .written()
        .expect("not blocked");
    assert_eq!(
        memory.thought_writers(&thread).await.expect("writers read"),
        vec![milhouse.clone()],
        "its own thought does"
    );
}

/// **A write keeps the writing bot as the id the bot is filed under**, not the
/// handle it wore at the time (work: q-writer-identity-stable, rule 268). After
/// two renames of the bot the claim still reads as the bot's own and its history
/// names the bot under today's handle: a write that kept the handle it was made
/// under would read as another's. The spelling of the stored column is not pinned
/// here: the claim rows stop (step 5c), and what the column held is what these
/// reads prove (rule 289). The two older shapes this case once planted by SQL (a
/// row that kept a handle the bot wore, a row that kept no bot) are rows only a
/// build before this one wrote; they are the import's to read, not this case's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_write_keeps_the_writing_bot_as_the_id_it_is_filed_under() {
    let pool = shared_database("writeridentity")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let begun = jojobot_adapters::testing::TestStore::open(&pool).await;
    let reads = begun.reads.clone();
    let writer = begun;
    for (handle, name) in [
        ("bot:milhouse", "Milhouse"),
        ("bot:lisa", "Lisa"),
        ("thing:the-fern", "The Fern"),
    ] {
        writer
            .writes
            .add_entity(NewEntity::new(EntityId(handle.into()), name, "case"))
            .await
            .expect("added")
            .written()
            .expect("not blocked");
    }
    let milhouse = EntityId("bot:milhouse".into());
    let thought = |on: &EntityId, by: &str| NewFact {
        edge: Some(Edge::new(
            EdgeShape::Connection,
            EntityId("thing:the-fern".into()),
        )),
        written_by_bot: Some(EntityId(by.into())),
        ..NewFact::about(on.clone(), "the fern needs water", date(2026, 10, 1))
    };
    let own = writer
        .writes
        .capture(thought(&milhouse, "bot:milhouse"))
        .await
        .expect("captured")
        .written()
        .expect("not blocked");
    let others = writer
        .writes
        .capture(thought(&milhouse, "bot:lisa"))
        .await
        .expect("captured")
        .written()
        .expect("not blocked");
    for (from, to) in [("bot:milhouse", "bot:omega"), ("bot:omega", "bot:psi")] {
        writer
            .writes
            .rename_entity(
                &EntityId(from.into()),
                &EntityId(to.into()),
                None,
                date(2026, 10, 2),
                jojobot_domain::memory::Override::none(),
                None,
            )
            .await
            .expect("renamed")
            .written()
            .expect("not blocked");
    }
    let renamed = EntityId("bot:psi".into());
    let read_back = |home: EntityId, id: jojobot_domain::memory::FactId| {
        let memory = &reads;
        async move {
            memory
                .recall(&home)
                .await
                .expect("recall ok")
                .into_iter()
                .find(|fact| fact.id == id)
                .expect("the claim is read")
                .written_by_another
        }
    };
    assert!(
        !read_back(renamed.clone(), own.id.clone()).await,
        "a bot's own claim reads as its own after two renames"
    );
    assert!(
        read_back(renamed.clone(), others.id.clone()).await,
        "another bot's claim still reads as another's"
    );
    let history = reads
        .claim_history(&own.address())
        .await
        .expect("the history reads");
    assert_eq!(
        history[0].bot,
        Some(renamed.clone()),
        "the history names the bot under the handle it wears now"
    );
}

/// **A restart serves the lease it served.** A role is renewed several times, the server
/// restarts (the fold is built again over the store, and the boot lays the heartbeat
/// home over it), and the lease the role serves is the last renewal's, not the moment of
/// its claim. The version is left out on purpose: it is the State's own count and is
/// monotone within one process, no production reader keeps it across a restart, and a
/// consumer that did would need a durable counter (see `State::write_marker`). With
/// `merged`, the role is first merged into another renewed once, and the survivor's
/// lease is the one compared.
async fn a_restart_serves_the_lease_of_a_renewed_role(merged: bool) {
    use jojobot_domain::memory::{Guarded, NewEntity, NewFact};
    use jojobot_domain::session::role_write::RoleWrite;
    use jojobot_domain::session::{ROLE_CLAIMED_AT, ROLE_HOLDER};

    let scratch = Scratch::new(if merged {
        "restart_merged_version"
    } else {
        "restart_version"
    });
    let mut store = jojobot_adapters::testing::start_unhurried(&scratch.0, free_port())
        .await
        .expect("the store comes up");
    let pool = store
        .database_with("memory", 16)
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let folded = jojobot_adapters::testing::TestStore::open(&pool).await;

    let bot = EntityId("bot:contract-lease-holder".into());
    folded
        .writes
        .add_entity(NewEntity::new(
            bot.clone(),
            "Contract Lease Holder",
            "user-named",
        ))
        .await
        .expect("add ok")
        .written()
        .expect("not blocked");
    let t0 = jiff::Timestamp::now() - jiff::SignedDuration::from_mins(60);
    let mut claims = Vec::new();
    for slug in ["alpha", "beta"] {
        let role = EntityId(format!("role:{slug}"));
        folded
            .writes
            .add_entity(NewEntity {
                parent: Some(bot.clone()),
                ..NewEntity::new(role.clone(), slug, "contract-fixture")
            })
            .await
            .expect("add ok")
            .written()
            .expect("not blocked");
        let claim = folded
            .writes
            .capture(memory::state(NewFact {
                fields: std::collections::BTreeMap::from([
                    (ROLE_HOLDER.to_string(), "delta".to_string()),
                    (ROLE_CLAIMED_AT.to_string(), t0.to_string()),
                ]),
                ..NewFact::about(role.clone(), "delta claims the role", date(2026, 9, 1))
            }))
            .await
            .expect("capture ok")
            .written()
            .expect("not blocked");
        claims.push((role, slug, claim));
    }
    let renew = async |index: usize, minutes: i64| {
        let (_, slug, claim) = &claims[index];
        let renewed = as_the_engine(
            folded.writes.update_fact(
                &claim.address(),
                RoleWrite::Renew {
                    claimant: "delta",
                    at: t0 + jiff::SignedDuration::from_mins(minutes),
                }
                .patch(slug),
                &bot,
            ),
        )
        .await
        .expect("update ok");
        assert!(matches!(renewed, Guarded::Written(_)), "{renewed:?}");
    };
    for minutes in 1..=8 {
        renew(0, minutes).await;
    }
    renew(1, 1).await;
    let (alpha, beta) = (claims[0].0.clone(), claims[1].0.clone());
    if merged {
        folded
            .writes
            .merge(&alpha, &beta, None, date(2026, 9, 2), &beta, None)
            .await
            .expect("the merge lands");
    }
    let compared = if merged { beta.clone() } else { alpha.clone() };
    let served_before = folded
        .reads
        .fields(&compared)
        .await
        .expect("a read answers");
    drop(folded);

    // **The restart, as the boot does it**: the claims are imported, the new writer's
    // ledgers are opened so the fold holds a State, the fold is filled, and the boot
    // lays the heartbeat home over the State. A fold with no State falls through to the
    // store, which lays the home over the claim itself, so the lease is read with
    // `image_field`, which answers from the State alone.
    jojobot_adapters::testing::legacy::import_claims_now(&pool).await;
    let folded = Folded::new(Arc::new(DoltMemory::open(pool.clone()).journaled()));
    jojobot_adapters::testing::open_seam(&folded.writer(), &pool).await;
    folded.rebuild().await.expect("the fold fills");
    folded
        .load_leases()
        .await
        .expect("the home is laid over the State");
    assert_eq!(
        folded.reads().image_field(&compared, ROLE_CLAIMED_AT),
        Some(served_before.get(ROLE_CLAIMED_AT).cloned()),
        "the State the restart serves holds the lease the role served"
    );

    store.stop().await;
}

#[tokio::test]
async fn a_restart_serves_the_lease_of_a_renewed_role_it_renewed() {
    a_restart_serves_the_lease_of_a_renewed_role(false).await;
}

#[tokio::test]
async fn a_restart_serves_the_lease_of_a_renewed_role_merged_into_another() {
    a_restart_serves_the_lease_of_a_renewed_role(true).await;
}

/// **The real heartbeat home, but one read of the whole home fails once the case arms it**,
/// and every other read answers.
struct HomeReadFailsOnce {
    home: jojobot_adapters::dolt::memory::lease_note::HeartbeatHome,
    armed: std::sync::atomic::AtomicBool,
}

#[async_trait::async_trait]
impl jojobot_adapters::served_state::LeaseSource for HomeReadFailsOnce {
    async fn renewals(&self) -> Result<Vec<jojobot_domain::session::LeaseRenewal>, MemoryError> {
        if self.armed.swap(false, Ordering::SeqCst) {
            return Err(MemoryError::Store(
                "the heartbeat home cannot be read".into(),
            ));
        }
        jojobot_adapters::served_state::LeaseSource::renewals(&self.home).await
    }
}

/// **A served State that lost a renewal serves it again once the home is read.** The
/// renewal lands through `Writes`, the load of the whole home fails once, and a read of the
/// role is then an error (rule 130) and never the claim's moment. The next load reads the
/// home again, and what the State serves is the renewed moment.
#[tokio::test]
async fn a_fill_after_a_failed_heartbeat_read_serves_the_renewed_lease() {
    use jojobot_adapters::served_state::ServedState;
    use jojobot_domain::memory::{Guarded, NewEntity, NewFact};
    use jojobot_domain::session::role_write::RoleWrite;
    use jojobot_domain::session::{ROLE_CLAIMED_AT, ROLE_HOLDER};

    let scratch = Scratch::new("lease_recovery_lease");
    let mut store = jojobot_adapters::testing::start_unhurried(&scratch.0, free_port())
        .await
        .expect("the store comes up");
    let pool = store
        .database_with("memory", 16)
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let memory = TestStore::open(&pool).await;
    let flaky = Arc::new(HomeReadFailsOnce {
        home: memory.store.heartbeat_home(),
        armed: std::sync::atomic::AtomicBool::new(false),
    });
    let served = ServedState::new(memory.writer(), flaky.clone());
    served.rebuild().await.expect("the fill reads nothing");

    let bot = EntityId("bot:contract-lease-holder".into());
    memory
        .writes
        .add_entity(NewEntity::new(
            bot.clone(),
            "Contract Lease Holder",
            "user-named",
        ))
        .await
        .expect("add ok")
        .written()
        .expect("not blocked");
    let role = EntityId("role:contract-lease-version".into());
    memory
        .writes
        .add_entity(NewEntity {
            parent: Some(bot.clone()),
            ..NewEntity::new(role.clone(), "lease-version", "contract-fixture")
        })
        .await
        .expect("add ok")
        .written()
        .expect("not blocked");
    let t0 = jiff::Timestamp::now() - jiff::SignedDuration::from_mins(10);
    let claim = memory
        .writes
        .capture(memory::state(NewFact {
            fields: std::collections::BTreeMap::from([
                (ROLE_HOLDER.to_string(), "delta".to_string()),
                (ROLE_CLAIMED_AT.to_string(), t0.to_string()),
            ]),
            ..NewFact::about(role.clone(), "delta claims the role", date(2026, 9, 1))
        }))
        .await
        .expect("capture ok")
        .written()
        .expect("not blocked");
    assert_eq!(
        served
            .reads()
            .fields(&role)
            .await
            .expect("the role reads before the renewal")
            .get(ROLE_CLAIMED_AT),
        Some(&t0.to_string()),
        "before the renewal the State serves the claim's moment"
    );

    let renewed_at = t0 + jiff::SignedDuration::from_mins(6);
    let renewed = as_the_engine(
        memory.writes.update_fact(
            &claim.address(),
            RoleWrite::Renew {
                claimant: "delta",
                at: renewed_at,
            }
            .patch("lease-version"),
            &bot,
        ),
    )
    .await
    .expect("the renewal lands");
    assert!(matches!(renewed, Guarded::Written(_)), "{renewed:?}");

    flaky.armed.store(true, Ordering::SeqCst);
    served
        .load_leases()
        .await
        .expect_err("the load of the home fails once");
    served.reads().fields(&role).await.expect_err(
        "a read of the role is held while the home is unread, never the claim's moment",
    );

    served
        .load_leases()
        .await
        .expect("the next load reads the home again");
    assert_eq!(
        served
            .reads()
            .fields(&role)
            .await
            .expect("the role reads")
            .get(ROLE_CLAIMED_AT),
        Some(&renewed_at.to_string()),
        "the load after the lost read serves the renewed lease"
    );

    store.stop().await;
}

/// **A restore and the claim that records it are one act over the real store.** A
/// claim the store refuses after the restore's rows are written leaves the entity
/// archived and writes no claim: no read shows the restore alone. **Paired**: the
/// same call without the refusal restores the entity and records both reasons.
#[tokio::test]
async fn a_restore_whose_history_claim_fails_leaves_the_entity_archived() {
    use jiff::tz::TimeZone;
    use jojobot_domain::memory::restore_history::RestoreHistory;

    let scratch = Scratch::new("restore_history_fused");
    let mut store = jojobot_adapters::testing::start_unhurried(&scratch.0, free_port())
        .await
        .expect("the store comes up");
    let pool = store
        .database_with("memory", 16)
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let memory = jojobot_adapters::testing::TestStore::open(&pool).await;
    let milhouse = EntityId::person("person:milhouse");
    memory
        .writes
        .add_entity(NewEntity::new(milhouse.clone(), "Milhouse", "user-named"))
        .await
        .expect("add ok")
        .written()
        .expect("not blocked");
    memory
        .writes
        .archive_entity(&milhouse, "listed twice", None)
        .await
        .expect("the archive lands");
    let history = RestoreHistory {
        reason: "it was real".into(),
        day: date(2026, 3, 9),
        zone: TimeZone::UTC,
        clock: jojobot_domain::clock::Clock::Real,
    };
    let archived = |memory: &TestStore| {
        let memory = memory.clone();
        let milhouse = milhouse.clone();
        async move {
            memory
                .reads
                .list_entities(None)
                .await
                .expect("the listing reads")
                .iter()
                .find(|entity| entity.id == milhouse)
                .expect("the entity is listed")
                .archived
                .is_some()
        }
    };
    assert!(archived(&memory).await, "the entity is archived");

    // The store takes as many log batches as the budget holds and refuses the next. The
    // budget is nothing, so the restore and its claim fail together.
    sqlx::raw_sql("CREATE TABLE case_budget (n INT NOT NULL)")
        .execute(&pool)
        .await
        .expect("the budget table is made");
    sqlx::raw_sql("INSERT INTO case_budget VALUES (0)")
        .execute(&pool)
        .await
        .expect("the budget is set");
    sqlx::raw_sql(
        "CREATE TRIGGER refuse_the_history_claim BEFORE INSERT ON event_log FOR EACH ROW \
         BEGIN IF (SELECT n FROM case_budget) = 0 THEN \
         SIGNAL SQLSTATE '45000' SET MESSAGE_TEXT = 'the case refuses this batch'; \
         END IF; UPDATE case_budget SET n = n - 1; END",
    )
    .execute(&pool)
    .await
    .expect("the trigger is made");
    let failed = memory
        .writes
        .restore_entity(&milhouse, Some(&history), None)
        .await;
    assert!(failed.is_err(), "{failed:?}");
    assert!(
        archived(&memory).await,
        "the restore alone is visible: the claim failed and the entity is back"
    );
    assert!(
        memory
            .reads
            .recall(&milhouse)
            .await
            .expect("the claims read")
            .is_empty(),
        "no claim was written"
    );

    // **Paired**: the budget holds one batch. A restore that commits its events and its
    // claim as one batch lands; one that commits them as two is refused at the second,
    // and its first has landed alone.
    sqlx::raw_sql("UPDATE case_budget SET n = 1")
        .execute(&pool)
        .await
        .expect("the budget is set");
    let (entity, was, claim) = memory
        .writes
        .restore_entity(&milhouse, Some(&history), None)
        .await
        .expect("the restore and its claim land");
    assert_eq!(entity.id, milhouse);
    assert_eq!(was.reason, "listed twice");
    let recorded = claim.expect("the history asked for a claim");
    assert!(
        recorded.content.contains("it was real") && recorded.content.contains("listed twice"),
        "{}",
        recorded.content
    );
    assert!(!archived(&memory).await, "the entity is back");
    assert_eq!(
        memory.reads.recall(&milhouse).await.expect("claims").len(),
        1
    );

    store.stop().await;
}

/// **A rename and the claim that keeps its reason are one act over the real store.**
/// A claim the store refuses after the rename's rows are written leaves the entity at
/// its old handle and writes no claim: no read shows the rename alone. **Paired**: the
/// same call without the refusal renames the entity and keeps the reason.
#[tokio::test]
async fn a_rename_whose_reason_claim_fails_leaves_the_entity_at_its_old_handle() {
    use jojobot_domain::memory::{Guarded, Override, guard};

    let scratch = Scratch::new("rename_reason_fused");
    let mut store = jojobot_adapters::testing::start_unhurried(&scratch.0, free_port())
        .await
        .expect("the store comes up");
    let pool = store
        .database_with("memory", 16)
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let memory = jojobot_adapters::testing::TestStore::open(&pool).await;
    let tavern = EntityId("org:moes-tavern".into());
    let selma = EntityId("place:gorge-spot".into());
    let resembling = EntityId("place:moes-tavern".into());
    for (handle, name) in [(&tavern, "Moes Tavern"), (&selma, "The back room")] {
        memory
            .writes
            .add_entity(NewEntity::new(handle.clone(), name, "user-named"))
            .await
            .expect("add ok")
            .written()
            .expect("not blocked");
    }
    let listed = |memory: &TestStore| {
        let memory = memory.clone();
        async move {
            memory
                .reads
                .list_entities(None)
                .await
                .expect("the listing reads")
                .into_iter()
                .map(|entity| entity.id)
                .collect::<Vec<_>>()
        }
    };
    let rename = |memory: &TestStore, token: Option<String>| {
        let (memory, selma, resembling) = (memory.clone(), selma.clone(), resembling.clone());
        async move {
            memory
                .writes
                .rename_entity(
                    &selma,
                    &resembling,
                    None,
                    date(2026, 3, 9),
                    Override::new(
                        token.as_deref(),
                        token.as_ref().map(|_| "a different person"),
                    ),
                    None,
                )
                .await
        }
    };
    let Guarded::Blocked {
        attempted,
        candidates,
    } = rename(&memory, None).await.expect("the rename answers")
    else {
        panic!("the new handle holds the name of another thing: the screen blocks it");
    };
    let token = guard::override_token(&attempted, &candidates);

    // The store takes as many log batches as the budget holds and refuses the next. The
    // budget is nothing, so the rename and its claim fail together.
    sqlx::raw_sql("CREATE TABLE case_budget (n INT NOT NULL)")
        .execute(&pool)
        .await
        .expect("the budget table is made");
    sqlx::raw_sql("INSERT INTO case_budget VALUES (0)")
        .execute(&pool)
        .await
        .expect("the budget is set");
    sqlx::raw_sql(
        "CREATE TRIGGER refuse_the_reason_claim BEFORE INSERT ON event_log FOR EACH ROW \
         BEGIN IF (SELECT n FROM case_budget) = 0 THEN \
         SIGNAL SQLSTATE '45000' SET MESSAGE_TEXT = 'the case refuses this batch'; \
         END IF; UPDATE case_budget SET n = n - 1; END",
    )
    .execute(&pool)
    .await
    .expect("the trigger is made");
    let failed = rename(&memory, Some(token.clone())).await;
    // The server's own words never cross, so the refusal reads as a store error; the
    // paired call below, with a budget of one batch, shows the budget was the cause.
    assert!(
        matches!(&failed, Err(jojobot_domain::memory::MemoryError::Store(_))),
        "the store's refusal failed the rename: {failed:?}"
    );
    let ids = listed(&memory).await;
    assert!(
        ids.contains(&selma) && !ids.contains(&resembling),
        "the rename alone is visible: {ids:?}"
    );
    assert!(
        memory
            .reads
            .recall(&selma)
            .await
            .expect("the claims read")
            .is_empty(),
        "no claim was written"
    );

    // **Paired**: the budget holds one batch. A rename that commits its events and its
    // claim as one batch lands; one that commits them as two is refused at the second,
    // and its first has landed alone.
    sqlx::raw_sql("UPDATE case_budget SET n = 1")
        .execute(&pool)
        .await
        .expect("the budget is set");
    rename(&memory, Some(token))
        .await
        .expect("the rename answers")
        .written()
        .expect("the rename and its claim land");
    let ids = listed(&memory).await;
    assert!(
        ids.contains(&resembling) && !ids.contains(&selma),
        "{ids:?}"
    );
    assert_eq!(
        memory
            .reads
            .recall(&resembling)
            .await
            .expect("claims")
            .len(),
        1
    );

    store.stop().await;
}

#[tokio::test]
async fn a_write_with_no_kept_references_reads_as_not_recorded_and_a_damaged_one_is_named() {
    let scratch = Scratch::new("kept-marks-null");
    let mut store = Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store comes up");
    let pool = migrated_database(&store, "keptmarksnull")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let subject = EntityId::person("person:contract-kept-null");
    let pointed = EntityId::person("person:contract-kept-pointee");
    for (handle, name) in [(&subject, "The Subject"), (&pointed, "The Pointed")] {
        jojobot_adapters::testing::legacy::seed_entity_rows(
            &pool,
            NewEntity::new(handle.clone(), name, "the roster"),
        )
        .await
        .expect("the fixture is seeded");
    }
    let bare = DoltMemory::open(pool.clone());
    let claim = bare
        .seed_capture(NewFact {
            refs: vec![pointed.clone()],
            ..NewFact::about(subject.clone(), "points at someone", date(2026, 5, 1))
        })
        .await
        .expect("the claim is seeded")
        .written()
        .expect("nothing blocks it");

    // Sabotage: import the current head for every historical write; the older
    // write's unknown pointers must then differ from (None, None).
    let mut connection = pool
        .acquire()
        .await
        .expect("a connection for the historical edit");
    for statement in [
        "CREATE TEMPORARY TABLE kept_refs_edit AS SELECT * FROM fact_write",
        "UPDATE kept_refs_edit SET ordinal = 2, content = 'still points at someone'",
        "INSERT INTO fact_write SELECT * FROM kept_refs_edit",
        "DROP TEMPORARY TABLE kept_refs_edit",
        "UPDATE fact SET content = 'still points at someone'",
    ] {
        sqlx::query(statement)
            .execute(&mut *connection)
            .await
            .expect("the second historical write");
    }
    drop(connection);

    // A cell that is not what the store wrote is named by the import, which reads
    // the rows once.
    sqlx::query("UPDATE fact_write SET refs = 'not a list'")
        .execute(&pool)
        .await
        .expect("the cell is damaged");
    let damaged = bare.import_rows().await;
    assert!(
        matches!(&damaged, Err(MemoryError::Store(said)) if said.contains("references")),
        "a cell the store did not write is named, not read as empty: {:?}",
        damaged.map(|read| read.rows.field_writes.len()),
    );

    // The shape an older build left: both cells NULL. The import carries the write
    // over and the State reads it.
    sqlx::query("UPDATE fact_write SET refs = NULL, stands_for = NULL")
        .execute(&pool)
        .await
        .expect("the cells are cleared");
    let memory = jojobot_adapters::testing::legacy::writer_over(&pool).await;
    let reads = reads_over(&memory, &pool).await;
    let older = reads
        .claim_history(&claim.address())
        .await
        .expect("the writes read");
    assert_eq!(older.len(), 2, "{older:?}");
    assert_eq!(older[0].content, "points at someone");
    assert_eq!(
        (older[0].refs.clone(), older[0].stands_for.clone()),
        (None, None)
    );
    assert_eq!(older[1].content, "still points at someone");
    // **An imported write's empty list reads as not kept.** A NULL cell is a write
    // kept before the store recorded its references or marks, and the import writes
    // the list the claim holds now: the pointers its pointer table holds, and no
    // marks. The log cannot tell that empty list from a write that pointed at
    // nothing, so the State serves the empty list as `None`, and the list the import
    // filled as `Some`.
    assert_eq!(
        (older[1].refs.clone(), older[1].stands_for.clone()),
        (Some(vec![pointed.clone()]), None),
        "a NULL cell reads as the pointers the claim holds now, and as no marks kept: {older:?}"
    );

    store.stop().await;
}

#[tokio::test]
async fn dolt_adoption_moves_every_column_that_names_the_handle() {
    use jojobot_domain::memory::graph::{self, Direction, Follow};
    // Sabotage: retain a retired supplied handle as a pointer instead of its
    // adopted identity; after rename and spelling reuse, the walks and pointer
    // assertions must still name the adopted object.
    async fn walked_along(
        reads: &jojobot_domain::log::claims::Reads,
        from: &EntityId,
        follow: Follow,
        expected: &EntityId,
    ) -> graph::Object {
        let walked = graph::walk(
            reads,
            &[],
            &graph::GraphQuery {
                select: graph::Selection {
                    subject: Some(from.clone()),
                    ..Default::default()
                },
                include: graph::Include {
                    facts: true,
                    prose: false,
                    stood_for: false,
                    counted: false,
                    status: None,
                },
                follow: Some(follow),
                history: None,
                masked: Default::default(),
            },
        )
        .await
        .expect("the walk runs")
        .objects;
        walked
            .first()
            .and_then(|root| {
                root.connected
                    .iter()
                    .find(|connected| connected.entity.id == *expected)
            })
            .cloned()
            .unwrap_or_else(|| panic!("the walk from {from} does not reach {expected}: {walked:?}"))
    }
    let scratch = Scratch::new("adopt-columns");
    let mut store = Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store comes up");
    let pool = migrated_database(&store, "adoptcolumns")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;

    let outlived = EntityId("view:contract-lapsed".into());
    let drawing = EntityId("thing:contract-stored-holder".into());

    // Historical input from the deployed build: operator writes on a supplied
    // view keep that view's handle as their storage home.
    let writer = DoltMemory::open(pool.clone())
        .knowing(Provisions::new(vec![supplied_view(&outlived, "Outlived")]));
    jojobot_adapters::testing::legacy::seed_entity_rows(
        &pool,
        NewEntity::new(drawing.clone(), "Drawing", "contract-fixture"),
    )
    .await
    .expect("the historical entity row");
    let mut own = NewFact::about(outlived.clone(), "written while shipped", date(2026, 10, 8));
    own.fields.insert("holds".into(), drawing.to_string());
    own.sets.insert("holds".into());
    let on_the_view = writer
        .seed_capture(memory::state(own))
        .await
        .expect("capture ok")
        .written()
        .expect("a write on a supplied record lands");
    let mut naming = NewFact::about(drawing.clone(), "watches the view", date(2026, 10, 8));
    naming.fields.insert("watches".into(), outlived.to_string());
    naming.sets.insert("watches".into());
    let on_the_drawing = writer
        .seed_capture(memory::state(naming))
        .await
        .expect("capture ok")
        .written()
        .expect("a field naming a supplied record lands");
    // Marks both ways: a claim on the drawing that stands for the view's claim,
    // and a claim on the view that stands for the drawing's.
    let other_on_the_view = writer
        .seed_capture(memory::state(NewFact::about(
            outlived.clone(),
            "a second claim on the view",
            date(2026, 10, 8),
        )))
        .await
        .expect("capture ok")
        .written()
        .expect("lands");
    let plain_on_the_drawing = writer
        .seed_capture(memory::state(NewFact::about(
            drawing.clone(),
            "a plain claim on the drawing",
            date(2026, 10, 8),
        )))
        .await
        .expect("capture ok")
        .written()
        .expect("lands");
    // A claim on the drawing that derives from a claim of the view and names the
    // view in its refs, and a claim of the view that names the drawing in its
    // refs: the lineage pointer, the refs rows and the refs text the adoption
    // has to move.
    let mut tied = NewFact::about(
        drawing.clone(),
        "derives from a claim on the view",
        date(2026, 10, 8),
    );
    tied.derived_from = Some(other_on_the_view.address());
    tied.refs = vec![outlived.clone()];
    let tied = writer
        .seed_capture(memory::state(tied))
        .await
        .expect("capture ok")
        .written()
        .expect("lands");
    let mut naming_the_drawing = NewFact::about(
        outlived.clone(),
        "a claim on the view that names the drawing",
        date(2026, 10, 8),
    );
    naming_the_drawing.refs = vec![drawing.clone()];
    writer
        .seed_capture(memory::state(naming_the_drawing))
        .await
        .expect("capture ok")
        .written()
        .expect("lands");
    for (claim, stands_for) in [
        (&on_the_drawing, on_the_view.address()),
        (&other_on_the_view, plain_on_the_drawing.address()),
    ] {
        let fact_home = if claim.home == outlived {
            outlived.to_string()
        } else {
            badge_of(&pool, drawing.as_str()).await
        };
        let source_home = if stands_for.home == outlived {
            outlived.to_string()
        } else {
            badge_of(&pool, drawing.as_str()).await
        };
        sqlx::query("INSERT INTO fact_stands_for (fact_home, fact_id, ordinal, source_home, source_id) VALUES (?, ?, 0, ?, ?)")
            .bind(&fact_home).bind(claim.id.as_str()).bind(&source_home).bind(stands_for.local.as_str())
            .execute(&pool).await.expect("the historical mark");
        let marked = serde_json::to_string(&vec![[source_home, stands_for.local.to_string()]])
            .expect("the historical marks encode");
        let mut connection = pool
            .acquire()
            .await
            .expect("a connection for the historical edit");
        sqlx::query("CREATE TEMPORARY TABLE adoption_mark_edit AS SELECT * FROM fact_write WHERE entity = ? AND fact_id = ?")
            .bind(&fact_home).bind(claim.id.as_str()).execute(&mut *connection).await.expect("the historical write to edit");
        sqlx::query("UPDATE adoption_mark_edit SET ordinal = 2, stands_for = ?")
            .bind(marked)
            .execute(&mut *connection)
            .await
            .expect("the historical mark revision");
        sqlx::query("INSERT INTO fact_write SELECT * FROM adoption_mark_edit")
            .execute(&mut *connection)
            .await
            .expect("the second historical write");
        sqlx::query("DROP TEMPORARY TABLE adoption_mark_edit")
            .execute(&mut *connection)
            .await
            .expect("the copy is no longer needed");
    }

    // The deployed build's boot recorded what it supplied.
    writer
        .record_supplied_handles(&[])
        .await
        .expect("the supplied handles are recorded");

    // The shape the deployed build left: the handle's own text in each column.
    let filed_under_the_text: i64 = {
        let mut total = 0;
        for (table, column) in [
            ("field_link", "entity"),
            ("field_link", "target"),
            ("fact_stands_for", "fact_home"),
            ("fact_stands_for", "source_home"),
            ("fact", "derived_from"),
            ("fact_write", "derived_from"),
            ("fact_event_ref", "fact_home"),
        ] {
            let held: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
                "SELECT COUNT(*) FROM {table} WHERE {column} = ?"
            )))
            .bind(outlived.as_str())
            .fetch_one(&pool)
            .await
            .expect("counted");
            assert!(
                held > 0,
                "the fixture holds no {table}.{column} under the handle's text"
            );
            total += held;
        }
        total
    };
    assert!(filed_under_the_text >= 4);
    // The JSON columns keep the handle's text inside a list.
    let json_rows = |column: &'static str, key: String| {
        let pool = pool.clone();
        async move {
            sqlx::query_scalar::<_, i64>(sqlx::AssertSqlSafe(format!(
                "SELECT COUNT(*) FROM fact_write WHERE {column} LIKE ?"
            )))
            .bind(format!("%\"{key}\"%"))
            .fetch_one(&pool)
            .await
            .expect("counted")
        }
    };
    for column in ["refs", "stands_for"] {
        let held = json_rows(column, outlived.to_string()).await;
        assert!(
            held > 0,
            "the fixture holds no fact_write.{column} naming the handle's text"
        );
    }

    // The new build supplies nothing at that handle. The input rows are
    // imported once; every later mutation is a log write.
    jojobot_adapters::testing::legacy::import_claims_now(&pool).await;
    let upgraded =
        TestStore::over_begun_log(&pool, Arc::new(DoltMemory::open(pool.clone()).journaled()))
            .await;
    assert_eq!(
        upgraded
            .reads
            .at(|state| state.resolve(outlived.as_str()).cloned())
            .expect("the adopted identity reads"),
        Some(jojobot_domain::log::claims::import::adopted_identity(
            outlived.as_str()
        )),
    );

    // **Renamed, so the handle's text is free.**
    let succeeded = EntityId("view:contract-expired".into());
    upgraded
        .writes
        .rename_entity(
            &outlived,
            &succeeded,
            None,
            date(2026, 10, 9),
            jojobot_domain::memory::Override::none(),
            None,
        )
        .await
        .expect("rename_entity ok")
        .written()
        .expect("nothing collides with it");

    // **And the freed name taken by a new thing**, which no pointer follows
    // unless it holds the badge.
    let newcomer = NewEntity::new(outlived.clone(), "Newcomer", "contract-fixture");
    // The renamed row still wears the slug as its name, so the screen asks for
    // the token it mints; the token is read from the refusal, not made up.
    let jojobot_domain::memory::Guarded::Blocked {
        attempted,
        candidates,
    } = upgraded
        .writes
        .add_entity(newcomer.clone())
        .await
        .expect("add ok")
    else {
        panic!("the freed name was expected to meet the screen");
    };
    upgraded
        .writes
        .add_entity(NewEntity {
            override_token: Some(jojobot_domain::memory::guard::override_token(
                &attempted,
                &candidates,
            )),
            override_reason: Some("a different thing that took the freed name".to_string()),
            ..newcomer
        })
        .await
        .expect("add ok")
        .written()
        .expect("a name a rename freed can be taken");

    let toward = |direction: Direction| Follow {
        direction: Some(direction),
        ..Follow::hop()
    };
    // A field value elsewhere naming it (`watches`): out from the drawing, and in
    // at the adopted thing.
    walked_along(
        &upgraded.reads,
        &drawing,
        toward(Direction::Out),
        &succeeded,
    )
    .await;
    walked_along(&upgraded.reads, &succeeded, toward(Direction::In), &drawing).await;
    // Its own links (`holds`): out from the adopted thing, and in at the drawing.
    walked_along(
        &upgraded.reads,
        &succeeded,
        toward(Direction::Out),
        &drawing,
    )
    .await;
    walked_along(&upgraded.reads, &drawing, toward(Direction::In), &succeeded).await;
    assert_eq!(
        upgraded
            .reads
            .fields(&drawing)
            .await
            .expect("fields read")
            .get("watches")
            .map(String::as_str),
        Some(succeeded.as_str()),
        "the field naming the adopted thing serves the handle it wears now"
    );

    // Its stands_for marks, read back from both ends.
    let claims_on_the_drawing = upgraded.reads.recall(&drawing).await.expect("recall reads");
    let drawn = claims_on_the_drawing
        .iter()
        .find(|fact| fact.content.contains("watches the view"))
        .expect("the claim is there");
    assert_eq!(
        drawn.stands_for,
        vec![FactAddress::new(succeeded.clone(), on_the_view.id.clone())],
        "a mark at a claim of the adopted thing serves its handle now"
    );
    let claims_on_the_view = upgraded
        .reads
        .recall(&succeeded)
        .await
        .expect("recall reads");
    let second = claims_on_the_view
        .iter()
        .find(|fact| fact.content.contains("a second claim"))
        .expect("the claim is there");
    assert_eq!(
        second.stands_for,
        vec![plain_on_the_drawing.address()],
        "a mark held by a claim of the adopted thing reads back"
    );

    // Who points at the drawing: the adopted thing's own claim, found through
    // its link rows, and not the newcomer that took the freed name.
    let pointing: Vec<String> = upgraded
        .reads
        .referring_to(&drawing)
        .await
        .expect("a store answers who points here")
        .iter()
        .map(|fact| fact.address().to_string())
        .collect();
    assert!(
        pointing.contains(&format!("{succeeded}#{}", on_the_view.id)),
        "the adopted thing's own field link is lost: {pointing:?}"
    );

    // The lineage pointer reads back at the handle the adopted thing wears now.
    let tied_after = claims_on_the_drawing
        .iter()
        .find(|fact| fact.id == tied.id)
        .expect("the claim is there");
    assert_eq!(
        tied_after.refs,
        vec![succeeded.clone()],
        "a reference to the adopted thing follows its identity, not the reused spelling"
    );
    assert_eq!(
        tied_after.derived_from,
        Some(FactAddress::new(
            succeeded.clone(),
            other_on_the_view.id.clone()
        )),
        "a claim derived from a claim of the adopted thing serves its handle now"
    );
    // The adopted thing's own claim keeps the refs it drew at the drawing.
    let refs_kept = claims_on_the_view
        .iter()
        .find(|fact| fact.content.contains("names the drawing"))
        .expect("the claim is there");
    assert_eq!(
        refs_kept.refs,
        vec![drawing.clone()],
        "refs rows filed under the handle's text follow the badge"
    );
    store.stop().await;
}
