//! Kind schemas imported into the log; their writes and selections use log handles.
use super::log_harness::LogHarness;
use jojobot_domain::memory::{Boot, EntityId, EntityKind, FactPatch, MemoryError, NewEntity, NewFact, Provenance, graph, kinds};
use jojobot_domain::memory::types::{DeclaredType, Field, Kinds, Origin, ValueType};

/// The retained kind identity is an import fixture, since no caller declares
/// kinds on the log path. Its keys are changed through the current type verb.
async fn kind_fixture(
    store: &LogHarness, token: &str, origin: Origin, fields: Vec<Field>,
) -> Result<DeclaredType, MemoryError> {
    let already = store.reads.declared_kinds().await?
        .iter().any(|(held, _)| held == token);
    if !already {
        let events = jojobot_domain::log::claims::import::reconcile_kinds(
            &Default::default(), &[], &[(token.to_string(), origin)],
        );
        store.submit_events(events).await;
    }
    store.writes.declare_type(DeclaredType::new(token, fields), None).await
}

async fn reload_kinds(store: &LogHarness) -> Result<(), MemoryError> {
    let held = store.reads.declared_kinds().await?;
    kinds::intern_declared(held.iter().map(|(token, _)| token.as_str()));
    Ok(())
}

/// Judge PORT: a_kind_and_a_schema_cannot_take_each_others_keys (kind_schema table).
/// The opposite direction used the retired public declare_kind verb and is obsolete.
/// Sabotage: allow a type replacement to drop a key the kind already holds.
#[tokio::test]
async fn a_kind_and_a_schema_cannot_take_each_others_keys() {
    let store = LogHarness::boot(&Default::default(), &[]).await;
    kind_fixture(
        &store,
        "cartwright",
        Origin::Declared,
        vec![Field::required("pitch", ValueType::Text)],
    )
    .await
    .expect("the imported kind holds its key");

    let refused = store
        .writes
        .declare_type(
            DeclaredType::new(
                "cartwright",
                vec![Field::required("price", ValueType::Text)],
            ),
            None,
        )
        .await
        .expect_err("a schema cannot reshape a kind");
    assert!(
        refused.to_string().contains("cartwright"),
        "the refusal names what already holds it: {refused}",
    );
    let held = store
        .reads
        .declared_types()
        .await
        .expect("the roster reads")
        .into_iter()
        .find(|declared| declared.name == "cartwright")
        .expect("the kind is still declared");
    assert_eq!(
        held.fields
            .iter()
            .map(|f| f.key.as_str())
            .collect::<Vec<_>>(),
        vec!["pitch"],
        "the kind kept its keys: {held:?}",
    );
}

async fn selected(store: &jojobot_domain::log::claims::Reads, select: graph::Selection) -> Vec<EntityId> {
    graph::walk(
        store,
        &[],
        &graph::GraphQuery {
            select,
            include: graph::Include {
                facts: false,
                prose: false,
                stood_for: false,
                counted: false,
                status: None,
            },
            ..graph::GraphQuery::default()
        },
    )
    .await
    .expect("a selection")
    .objects
    .into_iter()
    .map(|o| o.entity.id)
    .collect()
}

async fn added(store: &LogHarness, id: &EntityId, name: &str) {
    store
        .writes
        .add_entity(NewEntity {
            boot: Boot::default(),
            ..NewEntity::new(id.clone(), name, "a test")
        })
        .await
        .expect("the entity is written")
        .written()
        .expect("nothing resembles it");
}

async fn captured(
    store: &LogHarness,
    id: &EntityId,
    value: &str,
    other_key: Option<&str>,
) -> jojobot_domain::memory::FactAddress {
    let key = other_key.unwrap_or("pitch");
    let fact = store
        .writes
        .capture(jojobot_domain::memory::testing::contract::state(NewFact {
            provenance: Provenance::Testimony,
            // The session a later edit in the same case is made by: testimony is
            // rewritten in place only by the session that wrote it.
            session: Some("kind-schema-session".to_string()),
            fields: [(key.to_string(), value.to_string())].into_iter().collect(),
            ..NewFact::about(id.clone(), "a record", jiff::civil::date(2026, 5, 2))
        }))
        .await
        .expect("the record is written")
        .written()
        .expect("nothing blocked it");
    fact.address()
}

/// Judge RESTORE: a_kinds_keys_are_a_schema_and_the_two_questions_differ.
/// Sabotage: select schema matches by identity instead of keys.
#[tokio::test]
async fn a_kinds_keys_are_a_schema_and_the_two_questions_differ() {
    let store = LogHarness::boot(&Default::default(), &[]).await;

    // **Declared by a caller**, so the case owns the keys it asserts on rather
    // than resting on what a shipped kind happens to name.
    kind_fixture(&store,
            "stall",
            Origin::Declared,
            vec![Field::required("pitch", ValueType::Text)],
        )
        .await
        .expect("a caller declares a kind of their own");
    // A declaration writes a row; the set is a copy this process took. Re-read
    // it, or the very next handle carrying that kind cannot be parsed.
    reload_kinds(&store).await.expect("the set is re-read");

    let stall = EntityKind::from_token("stall").expect("the kind was just declared");
    let mine = EntityId::new(stall, "corner-stall");
    let other = EntityId("thing:handcart".into());
    for (id, what) in [(&mine, "the stall on the corner"), (&other, "a cart")] {
        store
            .writes
            .add_entity(NewEntity {
                boot: Boot::default(),
                ..NewEntity::new(id.clone(), what, "a test")
            })
            .await
            .expect("the entity is written")
            .written()
            .expect("nothing resembles it");
        store
            .writes
            .capture(jojobot_domain::memory::testing::contract::state(NewFact {
                provenance: Provenance::Testimony,
                fields: [("pitch".to_string(), "somewhere".to_string())]
                    .into_iter()
                    .collect(),
                session: Some("kind-schema-session".to_string()),
                ..NewFact::about(id.clone(), what, jiff::civil::date(2026, 5, 2))
            }))
            .await
            .expect("the record is written")
            .written()
            .expect("nothing blocked it");
    }

    // **The kind comes back in the roster of declarations**, which is the schema
    // half being visible rather than leaking.
    let as_a_schema = store
        .reads
        .declared_types()
        .await
        .expect("the roster reads")
        .into_iter()
        .find(|declared| declared.name == "stall")
        .expect("a kind with keys IS a schema, and the roster says so");

    let by_kind = selected(
        &store.reads,
        graph::Selection {
            kind: Some(stall),
            ..graph::Selection::default()
        },
    )
    .await;
    assert!(
        by_kind.contains(&mine) && !by_kind.contains(&other),
        "asking by KIND answers with the things whose identity it is: {by_kind:?}",
    );

    let by_schema = selected(
        &store.reads,
        graph::Selection {
            answers_type: Some(as_a_schema),
            ..graph::Selection::default()
        },
    )
    .await;
    assert!(
        by_schema.contains(&mine) && by_schema.contains(&other),
        "asking by SCHEMA answers with everything carrying its keys, whatever it is: {by_schema:?}",
    );

}

/// Judge RESTORE: a_key_added_to_a_kind_refuses_no_write_that_worked_before.
/// Sabotage: apply a new required-key floor to things that never held it.
#[tokio::test]
async fn a_key_added_to_a_kind_refuses_no_write_that_worked_before() {
    let store = LogHarness::boot(&Default::default(), &[]).await;

    kind_fixture(&store,
            "kiosk",
            Origin::Declared,
            vec![Field::required("pitch", ValueType::Text)],
        )
        .await
        .expect("a caller declares a kind");
    reload_kinds(&store).await.expect("the set is re-read");
    let kiosk = EntityKind::from_token("kiosk").expect("the kind was just declared");

    let old = EntityId::new(kiosk, "sigma");
    added(&store, &old, "the kiosk by the door").await;
    let record = captured(&store, &old, "somewhere", None).await;

    // The kind grows a key the thing has never carried.
    kind_fixture(&store,
            "kiosk",
            Origin::Declared,
            vec![
                Field::required("pitch", ValueType::Text),
                Field::required("opens_at", ValueType::Text),
            ],
        )
        .await
        .expect("the kind gains a key");

    // …and an ordinary edit to the old record still lands.
    store
        .writes
        .update_fact(
            &record,
            FactPatch {
                content: Some("the kiosk by the side door".to_string()),
                provenance: Some(Provenance::Inference),
                session: Some("kind-schema-session".to_string()),
                ..FactPatch::default()
            },
            &EntityId("bot:sigma".into()),
        )
        .await
        .expect("a write that worked before the key existed still works")
        .written()
        .expect("nothing blocked it");

    // **The control, without which this case cannot fail.** A green above says
    // the edit was allowed; it does not say anything was ever guarding. So the
    // same kind, on a thing that DOES hold every key it names, must still
    // refuse a write that takes one away — otherwise a build with the floor
    // switched off entirely passes this case unchanged.
    let fitting = EntityId::new(kiosk, "tau");
    added(&store, &fitting, "the complete one").await;
    let whole = store
        .writes
        .capture(jojobot_domain::memory::testing::contract::state(NewFact {
            provenance: Provenance::Testimony,
            fields: [
                ("pitch".to_string(), "the corner".to_string()),
                ("opens_at".to_string(), "early".to_string()),
            ]
            .into_iter()
            .collect(),
            session: Some("kind-schema-session".to_string()),
            ..NewFact::about(
                fitting.clone(),
                "a complete record",
                jiff::civil::date(2026, 5, 4),
            )
        }))
        .await
        .expect("the record is written")
        .written()
        .expect("nothing blocked it");
    store
        .writes
        .update_fact(
            &whole.address(),
            FactPatch {
                clear_fields: vec!["opens_at".to_string()],
                session: Some("kind-schema-session".to_string()),
                ..FactPatch::default()
            },
            &EntityId("bot:sigma".into()),
        )
        .await
        .expect_err("the floor is on: a thing that fits is still protected");

}

/// Judge RESTORE: the_floor_protects_a_thing_that_fits_and_leaves_one_that_does_not.
/// Sabotage: disable the required-key floor.
#[tokio::test]
async fn the_floor_protects_a_thing_that_fits_and_leaves_one_that_does_not() {
    let store = LogHarness::boot(&Default::default(), &[]).await;

    kind_fixture(&store,
            "pitch-stall",
            Origin::Declared,
            vec![Field::required("pitch", ValueType::Text)],
        )
        .await
        .expect("a caller declares a kind");
    reload_kinds(&store).await.expect("the set is re-read");
    let stall = EntityKind::from_token("pitch-stall").expect("the kind was just declared");

    // One that holds the key its kind names…
    let fitting = EntityId::new(stall, "omega");
    added(&store, &fitting, "the one that fits").await;
    let held = captured(&store, &fitting, "the corner", None).await;

    let refused = store
        .writes
        .update_fact(
            &held,
            FactPatch {
                clear_fields: vec!["pitch".to_string()],
                session: Some("kind-schema-session".to_string()),
                ..FactPatch::default()
            },
            &EntityId("bot:sigma".into()),
        )
        .await
        .expect_err("taking away the key its kind names is refused");
    let said = refused.to_string();
    assert!(
        said.contains("pitch-stall") && said.contains("pitch"),
        "the refusal names the kind and the key, which is what a caller needs: {said}",
    );

    // …and one that never held it is not refused anything.
    let bare = EntityId::new(stall, "holds-nothing");
    added(&store, &bare, "the one that does not fit").await;
    let loose = captured(&store, &bare, "", Some("colour")).await;
    store
        .writes
        .update_fact(
            &loose,
            FactPatch {
                clear_fields: vec!["colour".to_string()],
                session: Some("kind-schema-session".to_string()),
                ..FactPatch::default()
            },
            &EntityId("bot:sigma".into()),
        )
        .await
        .expect("a thing that fits nothing has nothing to protect")
        .written()
        .expect("nothing blocked it");

}

/// Judge RESTORE: identity_does_not_lapse_when_a_thing_lacks_its_kinds_keys.
/// Sabotage: filter kind listings by required-key fit.
#[tokio::test]
async fn identity_does_not_lapse_when_a_thing_lacks_its_kinds_keys() {
    let store = LogHarness::boot(&Default::default(), &[]).await;

    kind_fixture(&store,
            "barrow",
            Origin::Declared,
            vec![Field::required("pitch", ValueType::Text)],
        )
        .await
        .expect("a caller declares a kind");
    reload_kinds(&store).await.expect("the set is re-read");
    let barrow = EntityKind::from_token("barrow").expect("the kind was just declared");

    let bare = EntityId::new(barrow, "delta");
    added(&store, &bare, "the empty one").await;

    let listed = store
        .reads
        .list_entities(Some(barrow))
        .await
        .expect("a listing of that kind");
    assert!(
        listed.iter().any(|e| e.id == bare),
        "a thing holding none of its kind's keys is still that kind: {listed:?}",
    );
    assert_eq!(
        listed
            .iter()
            .find(|e| e.id == bare)
            .map(|e| e.kind.as_token()),
        Some("barrow"),
        "…and it reads back as that kind rather than as whatever a fallback would say",
    );

}

/// Judge RESTORE: a_required_key_is_a_floor_and_an_optional_one_is_checked_but_never_demanded.
/// Sabotage: skip value checks for optional keys.
#[tokio::test]
async fn a_required_key_is_a_floor_and_an_optional_one_is_checked_but_never_demanded() {
    let store = LogHarness::boot(&Default::default(), &[]).await;

    kind_fixture(&store,
            "market-stall",
            Origin::Declared,
            vec![
                Field::required("pitch", ValueType::Text),
                // Welcome, never demanded — and still a date when it is there.
                Field::new("awning", ValueType::Date),
            ],
        )
        .await
        .expect("a caller declares a kind");
    reload_kinds(&store).await.expect("the set is re-read");
    let stall = EntityKind::from_token("market-stall").expect("the kind was just declared");

    let corner = EntityId::new(stall, "epsilon");
    added(&store, &corner, "the pitch on the corner").await;
    let record = store
        .writes
        .capture(jojobot_domain::memory::testing::contract::state(NewFact {
            provenance: Provenance::Testimony,
            fields: [
                ("pitch".to_string(), "the corner".to_string()),
                ("awning".to_string(), "2026-05-02".to_string()),
            ]
            .into_iter()
            .collect(),
            session: Some("kind-schema-session".to_string()),
            ..NewFact::about(corner.clone(), "a record", jiff::civil::date(2026, 5, 2))
        }))
        .await
        .expect("the record is written")
        .written()
        .expect("nothing blocked it");

    // ① The optional key goes, and nothing is refused: a thing without it is
    // not a thing with something missing.
    store
        .writes
        .update_fact(
            &record.address(),
            FactPatch {
                clear_fields: vec!["awning".to_string()],
                session: Some("kind-schema-session".to_string()),
                ..FactPatch::default()
            },
            &EntityId("bot:sigma".into()),
        )
        .await
        .expect("an optional key is never demanded")
        .written()
        .expect("nothing blocked it");

    // ② The required key does not: it is what makes this thing one of these.
    let refused = store
        .writes
        .update_fact(
            &record.address(),
            FactPatch {
                clear_fields: vec!["pitch".to_string()],
                session: Some("kind-schema-session".to_string()),
                ..FactPatch::default()
            },
            &EntityId("bot:sigma".into()),
        )
        .await
        .expect_err("the required key has to survive the write");
    let said = refused.to_string();
    assert!(
        said.contains("market-stall") && said.contains("pitch"),
        "the refusal names the kind and the key it would cost: {said}",
    );

    // ③ **And what the optional key HOLDS is checked whenever it is set.** The
    // key is welcome to be absent and is held to its declaration the moment it
    // is there — the two questions are independent, and this is the one a
    // build that simply skips optional keys gets wrong.
    let wrong = store
        .writes
        .update_fact(
            &record.address(),
            jojobot_domain::memory::testing::contract::state_patch(FactPatch {
                fields: [("awning".to_string(), "sometime in may".to_string())]
                    .into_iter()
                    .collect(),
                session: Some("kind-schema-session".to_string()),
                ..FactPatch::default()
            }),
            &EntityId("bot:sigma".into()),
        )
        .await
        .expect_err("an optional key still holds what it was declared to hold");
    let said = wrong.to_string();
    assert!(
        said.contains("awning") && said.contains("date"),
        "the refusal names the key and what it wanted: {said}",
    );

}

/// Judge RESTORE: a_list_key_holds_none_one_or_many_and_a_span_is_one_value.
/// Sabotage: skip the reference-kind check for list items.
#[tokio::test]
async fn a_list_key_holds_none_one_or_many_and_a_span_is_one_value() {
    let store = LogHarness::boot(&Default::default(), &[]).await;

    kind_fixture(&store,
            "outing",
            Origin::Declared,
            vec![
                Field::required("away", ValueType::DateRange),
                Field {
                    points_at: Some(Kinds::one(EntityKind::PERSON)),
                    ..Field::listing("came_with", ValueType::Reference)
                },
            ],
        )
        .await
        .expect("a caller declares a kind");
    reload_kinds(&store).await.expect("the set is re-read");
    let outing = EntityKind::from_token("outing").expect("the kind was just declared");

    for who in [
        EntityId::person("person:bart"),
        EntityId::person("person:milhouse"),
        EntityId("thing:red-bike".into()),
    ] {
        added(&store, &who, who.slug()).await;
    }
    let day = EntityId::new(outing, "gamma");
    added(&store, &day, "the day out").await;

    // **The span is one value.** Two dates, one key, and the pair cannot come
    // apart the way two keys can.
    let record = store
        .writes
        .capture(jojobot_domain::memory::testing::contract::state(NewFact {
            provenance: Provenance::Testimony,
            fields: [
                ("away".to_string(), "2026-04-18/2026-04-25".to_string()),
                ("came_with".to_string(), String::new()),
            ]
            .into_iter()
            .collect(),
            session: Some("kind-schema-session".to_string()),
            ..NewFact::about(day.clone(), "a record", jiff::civil::date(2026, 4, 18))
        }))
        .await
        .expect("the record is written")
        .written()
        .expect("nothing blocked it");
    assert_eq!(
        record.fields.get("came_with").map(String::as_str),
        Some(""),
        "a list with nothing in it is a thing that had nobody along: {:?}",
        record.fields,
    );

    // One, then many, through the same key. The handles are built rather than
    // written out, so no fixture name enters this source as a literal.
    let bart = EntityId::person("person:bart").to_string();
    let milhouse = EntityId::person("person:milhouse").to_string();
    let both = format!("{bart}, {milhouse}");
    for wrote in [bart.as_str(), both.as_str()] {
        let expected = wrote;
        let edited = store
            .writes
            .update_fact(
                &record.address(),
                jojobot_domain::memory::testing::contract::state_patch(FactPatch {
                    fields: [("came_with".to_string(), wrote.to_string())]
                        .into_iter()
                        .collect(),
                    session: Some("kind-schema-session".to_string()),
                    ..FactPatch::default()
                }),
                &EntityId("bot:sigma".into()),
            )
            .await
            .expect("a list key takes as many as it is given")
            .written()
            .expect("nothing blocked it");
        assert_eq!(
            edited.fields.get("came_with").map(String::as_str),
            Some(expected),
            "the items come back as they were written",
        );
    }

    // **Every item is held to what the key points at**, or a list would be the
    // way past the narrowing rather than a use of it.
    let refused = store
        .writes
        .update_fact(
            &record.address(),
            jojobot_domain::memory::testing::contract::state_patch(FactPatch {
                fields: [(
                    "came_with".to_string(),
                    format!("{bart}, {}", EntityId("thing:red-bike".into())),
                )]
                .into_iter()
                .collect(),
                session: Some("kind-schema-session".to_string()),
                ..FactPatch::default()
            }),
            &EntityId("bot:sigma".into()),
        )
        .await
        .expect_err("an item of the wrong kind is not a person who came along");
    assert!(
        refused.to_string().contains("came_with"),
        "the refusal names the key: {refused}",
    );

    // A span that ends before it starts is two dates in the wrong slots.
    let backwards = store
        .writes
        .update_fact(
            &record.address(),
            jojobot_domain::memory::testing::contract::state_patch(FactPatch {
                fields: [("away".to_string(), "2026-04-25/2026-04-18".to_string())]
                    .into_iter()
                    .collect(),
                session: Some("kind-schema-session".to_string()),
                ..FactPatch::default()
            }),
            &EntityId("bot:sigma".into()),
        )
        .await
        .expect_err("a span has to run forwards");
    assert!(
        backwards.to_string().contains("away"),
        "the refusal names the key: {backwards}",
    );

}
