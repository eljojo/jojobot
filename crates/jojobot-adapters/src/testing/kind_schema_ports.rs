//! Kind schemas imported into the log; their writes and selections use log handles.
use super::log_harness::LogHarness;
use jojobot_domain::memory::testing::walked::walk;
use jojobot_domain::memory::types::{DeclaredType, Field, Kinds, Origin, ValueType};
use jojobot_domain::memory::{
    Boot, EntityId, EntityKind, MemoryError, NewEntity, Provenance, graph, kinds,
};
use jojobot_domain::testing::*;

/// The retained kind identity is an import fixture, since no caller declares
/// kinds on the log path. Its keys are changed through the current type verb.
async fn kind_fixture(
    store: &LogHarness,
    token: &str,
    origin: Origin,
    fields: Vec<Field>,
) -> Result<DeclaredType, MemoryError> {
    let already = store
        .reads
        .declared_kinds()
        .iter()
        .any(|(held, _)| held == token);
    if !already {
        let events = jojobot_domain::log::claims::import::reconcile_kinds(
            &Default::default(),
            &[],
            &[(token.to_string(), origin)],
        );
        store.submit_events(events).await;
    }
    store
        .writes
        .declare_type(DeclaredType::new(token, fields), None)
        .await
}

async fn reload_kinds(store: &LogHarness) -> Result<(), MemoryError> {
    let held = store.reads.declared_kinds();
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

async fn selected(
    store: &jojobot_domain::log::claims::Reads,
    select: graph::Selection,
) -> Vec<EntityId> {
    walk(
        store,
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
        .capture(jojobot_domain::memory::testing::contract::state(
            build_new_fact(id.clone(), "a record", jiff::civil::date(2026, 5, 2))
                .with_provenance(Provenance::Testimony)
                // The session a later edit in the same case is made by: testimony is
                // rewritten in place only by the session that wrote it.
                .with_session(Some("kind-schema-session".to_string()))
                .with_fields([(key.to_string(), value.to_string())].into_iter().collect()),
        ))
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
    kind_fixture(
        &store,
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
            .capture(jojobot_domain::memory::testing::contract::state(
                build_new_fact(id.clone(), what, jiff::civil::date(2026, 5, 2))
                    .with_provenance(Provenance::Testimony)
                    .with_fields(
                        [("pitch".to_string(), "somewhere".to_string())]
                            .into_iter()
                            .collect(),
                    )
                    .with_session(Some("kind-schema-session".to_string())),
            ))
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

    kind_fixture(
        &store,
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
    kind_fixture(
        &store,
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
            build_fact_patch()
                .with_content(Some("the kiosk by the side door".to_string()))
                .with_provenance(Some(Provenance::Inference))
                .with_session(Some("kind-schema-session".to_string())),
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
    // removed entirely passes this case unchanged.
    let fitting = EntityId::new(kiosk, "tau");
    added(&store, &fitting, "the complete one").await;
    let whole = store
        .writes
        .capture(jojobot_domain::memory::testing::contract::state(
            build_new_fact(
                fitting.clone(),
                "a complete record",
                jiff::civil::date(2026, 5, 4),
            )
            .with_provenance(Provenance::Testimony)
            .with_fields(
                [
                    ("pitch".to_string(), "the corner".to_string()),
                    ("opens_at".to_string(), "early".to_string()),
                ]
                .into_iter()
                .collect(),
            )
            .with_session(Some("kind-schema-session".to_string())),
        ))
        .await
        .expect("the record is written")
        .written()
        .expect("nothing blocked it");
    store
        .writes
        .update_fact(
            &whole.address(),
            build_fact_patch()
                .with_clear_fields(vec!["opens_at".to_string()])
                .with_session(Some("kind-schema-session".to_string())),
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

    kind_fixture(
        &store,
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
            build_fact_patch()
                .with_clear_fields(vec!["pitch".to_string()])
                .with_session(Some("kind-schema-session".to_string())),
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
            build_fact_patch()
                .with_clear_fields(vec!["colour".to_string()])
                .with_session(Some("kind-schema-session".to_string())),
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

    kind_fixture(
        &store,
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

    kind_fixture(
        &store,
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
        .capture(jojobot_domain::memory::testing::contract::state(
            build_new_fact(corner.clone(), "a record", jiff::civil::date(2026, 5, 2))
                .with_provenance(Provenance::Testimony)
                .with_fields(
                    [
                        ("pitch".to_string(), "the corner".to_string()),
                        ("awning".to_string(), "2026-05-02".to_string()),
                    ]
                    .into_iter()
                    .collect(),
                )
                .with_session(Some("kind-schema-session".to_string())),
        ))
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
            build_fact_patch()
                .with_clear_fields(vec!["awning".to_string()])
                .with_session(Some("kind-schema-session".to_string())),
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
            build_fact_patch()
                .with_clear_fields(vec!["pitch".to_string()])
                .with_session(Some("kind-schema-session".to_string())),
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
            jojobot_domain::memory::testing::contract::state_patch(
                build_fact_patch()
                    .with_fields(
                        [("awning".to_string(), "sometime in may".to_string())]
                            .into_iter()
                            .collect(),
                    )
                    .with_session(Some("kind-schema-session".to_string())),
            ),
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

    kind_fixture(
        &store,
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
        .capture(jojobot_domain::memory::testing::contract::state(
            build_new_fact(day.clone(), "a record", jiff::civil::date(2026, 4, 18))
                .with_provenance(Provenance::Testimony)
                .with_fields(
                    [
                        ("away".to_string(), "2026-04-18/2026-04-25".to_string()),
                        ("came_with".to_string(), String::new()),
                    ]
                    .into_iter()
                    .collect(),
                )
                .with_session(Some("kind-schema-session".to_string())),
        ))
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
                jojobot_domain::memory::testing::contract::state_patch(
                    build_fact_patch()
                        .with_fields(
                            [("came_with".to_string(), wrote.to_string())]
                                .into_iter()
                                .collect(),
                        )
                        .with_session(Some("kind-schema-session".to_string())),
                ),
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
            jojobot_domain::memory::testing::contract::state_patch(
                build_fact_patch()
                    .with_fields(
                        [(
                            "came_with".to_string(),
                            format!("{bart}, {}", EntityId("thing:red-bike".into())),
                        )]
                        .into_iter()
                        .collect(),
                    )
                    .with_session(Some("kind-schema-session".to_string())),
            ),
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
            jojobot_domain::memory::testing::contract::state_patch(
                build_fact_patch()
                    .with_fields(
                        [("away".to_string(), "2026-04-25/2026-04-18".to_string())]
                            .into_iter()
                            .collect(),
                    )
                    .with_session(Some("kind-schema-session".to_string())),
            ),
            &EntityId("bot:sigma".into()),
        )
        .await
        .expect_err("a span has to run forwards");
    assert!(
        backwards.to_string().contains("away"),
        "the refusal names the key: {backwards}",
    );
}

/// Judge RESTORE: a_write_cannot_put_a_value_the_type_refuses.
/// **A write cannot put a value the kind refuses on a thing that fits the kind.** The wrong
/// kind of handle in a reference key is refused on an edit and on a capture, the refused record
/// is unchanged, the same write lands on a thing that fits nothing, and a key no type names is
/// welcome on the fitting thing.
/// Sabotage: skip the check of a value a write sets.
#[tokio::test]
async fn a_write_cannot_put_a_value_the_kind_refuses() {
    let store = LogHarness::boot(&Default::default(), &[]).await;
    kind_fixture(
        &store,
        "booked-stay",
        Origin::Declared,
        vec![
            Field::pointing_at("stay_venue", EntityKind::PLACE).needed(),
            Field::required("stay_nights", ValueType::Number),
        ],
    )
    .await
    .expect("a caller declares a kind that names the keys its things keep");
    reload_kinds(&store).await.expect("the set is re-read");

    let venue = EntityId("place:omega".into());
    let person = EntityId("person:omega".into());
    added(&store, &venue, "a place").await;
    added(&store, &person, "a person").await;
    let stay = EntityId("booked-stay:omega".into());
    added(&store, &stay, "the stay").await;
    let sketch = EntityId("booked-stay:epsilon".into());
    added(&store, &sketch, "the sketch").await;
    let caller = EntityId("bot:sigma".into());
    let day = jiff::civil::date(2026, 4, 18);
    let said = |fields: &[(&str, &str)], words: &str, on: &EntityId| {
        jojobot_domain::memory::testing::contract::state(
            build_new_fact(on.clone(), words, day)
                .with_provenance(Provenance::Testimony)
                .with_session(Some("kind-schema-session".to_string()))
                .with_fields(
                    fields
                        .iter()
                        .map(|(key, value)| (key.to_string(), value.to_string()))
                        .collect(),
                ),
        )
    };

    // A thing that fits: the venue is a place and the nights are a number.
    let booked = store
        .writes
        .capture(said(
            &[("stay_venue", venue.as_str()), ("stay_nights", "2")],
            "two nights booked",
            &stay,
        ))
        .await
        .expect("the stay is written")
        .written()
        .expect("nothing blocked it");

    // ① The wrong kind on a thing that fits is refused, naming the key and what it wanted.
    let refused = store
        .writes
        .update_fact(
            &booked.address(),
            jojobot_domain::memory::testing::contract::state_patch(
                build_fact_patch()
                    .with_fields(
                        [("stay_venue".to_string(), person.to_string())]
                            .into_iter()
                            .collect(),
                    )
                    .with_session(Some("kind-schema-session".to_string())),
            ),
            &caller,
        )
        .await;
    let Err(MemoryError::BreaksType {
        name,
        key,
        wanted,
        value,
        ..
    }) = &refused
    else {
        panic!("a handle of the wrong kind must be refused, got {refused:?}");
    };
    assert_eq!(name, "booked-stay", "the refusal names the kind");
    assert_eq!(key, "stay_venue", "and the key");
    assert_eq!(wanted, "reference:place", "and what the key wanted");
    assert_eq!(value, &person.to_string(), "and what was sent");

    // ② The refused record is as it was.
    let held = store.reads.fields(&stay).expect("fields read");
    assert_eq!(
        held.get("stay_venue").map(String::as_str),
        Some(venue.as_str()),
        "the refused write left the record alone"
    );

    // ③ **A value is judged wherever the key is held.** The log path asks a reference key what
    // it was declared to hold on a thing that fits nothing too, so a half-described thing is
    // refused the wrong kind as well, and takes the right one.
    let jotted = store
        .writes
        .capture(said(
            &[("stay_venue", venue.as_str())],
            "somewhere",
            &sketch,
        ))
        .await
        .expect("the sketch is written")
        .written()
        .expect("nothing blocked it");
    let wrong_on_sketch = store
        .writes
        .update_fact(
            &jotted.address(),
            jojobot_domain::memory::testing::contract::state_patch(
                build_fact_patch()
                    .with_fields(
                        [("stay_venue".to_string(), person.to_string())]
                            .into_iter()
                            .collect(),
                    )
                    .with_session(Some("kind-schema-session".to_string())),
            ),
            &caller,
        )
        .await;
    assert!(
        matches!(&wrong_on_sketch, Err(MemoryError::BreaksType { key, .. }) if key == "stay_venue"),
        "the wrong kind is refused on a thing that fits nothing, got {wrong_on_sketch:?}"
    );

    // ④ A key no type mentions is welcome on the thing that fits.
    store
        .writes
        .update_fact(
            &booked.address(),
            jojobot_domain::memory::testing::contract::state_patch(
                build_fact_patch()
                    .with_fields(
                        [("stay_mood".to_string(), "quiet".to_string())]
                            .into_iter()
                            .collect(),
                    )
                    .with_session(Some("kind-schema-session".to_string())),
            ),
            &caller,
        )
        .await
        .expect("a key beyond the kind is welcome")
        .written()
        .expect("and it lands");

    // ⑤ The other door: a capture carrying the same bad value is refused on either thing.
    for on in [&stay, &sketch] {
        let captured = store
            .writes
            .capture(said(&[("stay_venue", person.as_str())], "moved it", on))
            .await;
        assert!(
            matches!(&captured, Err(MemoryError::BreaksType { key, .. }) if key == "stay_venue"),
            "a capture carrying the wrong kind is refused, got {captured:?}"
        );
    }
    store
        .writes
        .capture(said(&[("stay_venue", venue.as_str())], "or here", &sketch))
        .await
        .expect("the right kind lands where the wrong one is refused")
        .written()
        .expect("and the capture lands");
}

/// Judge RESTORE: a_closed_set_refuses_a_write_outside_it.
/// **A key declared to hold one of a named set refuses a value outside it, and the set survives
/// storage to say so.** The declaration reads back with its values, a member lands, a value
/// outside the set is refused naming every value the caller may write, the refused record is
/// unchanged, and another member lands on the same thing.
/// Sabotage: drop the named set from the field a write is judged against.
#[tokio::test]
async fn a_closed_set_refuses_a_write_outside_it() {
    let store = LogHarness::boot(&Default::default(), &[]).await;
    kind_fixture(
        &store,
        "design-job",
        Origin::Declared,
        vec![Field::one_of("job_stage", ["draft", "building", "done"]).needed()],
    )
    .await
    .expect("a caller declares a kind that narrows a key to a named set");

    // ⓪ The set comes back off the log before anything is written.
    let held = store.reads.declared_types();
    let stage = held
        .iter()
        .find(|declared| declared.name == "design-job")
        .and_then(|declared| declared.field("job_stage"))
        .expect("the kind holds the key it declared");
    assert_eq!(
        stage.one_of.as_deref(),
        Some(["draft", "building", "done"].map(String::from).as_slice()),
        "the values are part of the declaration, so they survive storage"
    );

    let sketchbook = EntityId("design-job:omega".into());
    added(&store, &sketchbook, "the sketchbook").await;
    let caller = EntityId("bot:sigma".into());
    let setting = |value: &str| {
        jojobot_domain::memory::testing::contract::state_patch(
            build_fact_patch()
                .with_fields(
                    [("job_stage".to_string(), value.to_string())]
                        .into_iter()
                        .collect(),
                )
                .with_session(Some("kind-schema-session".to_string())),
        )
    };

    // ① A member of the set lands.
    let opened = store
        .writes
        .capture(jojobot_domain::memory::testing::contract::state(
            build_new_fact(
                sketchbook.clone(),
                "started it",
                jiff::civil::date(2026, 4, 18),
            )
            .with_provenance(Provenance::Testimony)
            .with_session(Some("kind-schema-session".to_string()))
            .with_fields(
                [("job_stage".to_string(), "draft".to_string())]
                    .into_iter()
                    .collect(),
            ),
        ))
        .await
        .expect("the record is written")
        .written()
        .expect("nothing blocked it");

    // ② A value outside the set is refused, and the refusal names the values.
    let refused = store
        .writes
        .update_fact(&opened.address(), setting("shipped"), &caller)
        .await;
    let Err(MemoryError::BreaksType {
        name,
        key,
        wanted,
        value,
        ..
    }) = &refused
    else {
        panic!("a value outside the set must be refused, got {refused:?}");
    };
    assert_eq!(name, "design-job", "the refusal names the kind");
    assert_eq!(key, "job_stage", "and the key");
    for allowed in ["draft", "building", "done"] {
        assert!(
            wanted.contains(allowed),
            "and every value the caller may write: {wanted:?}"
        );
    }
    assert_eq!(value, "shipped", "and what was sent");

    // ③ The record is as it was.
    let kept = store.reads.fields(&sketchbook).expect("fields read");
    assert_eq!(kept.get("job_stage").map(String::as_str), Some("draft"));

    // ④ Another member lands on the same thing.
    store
        .writes
        .update_fact(&opened.address(), setting("building"), &caller)
        .await
        .expect("a value the set names is written")
        .written()
        .expect("and the write lands");
    let after = store.reads.fields(&sketchbook).expect("fields read");
    assert_eq!(after.get("job_stage").map(String::as_str), Some("building"));
}

/// Judge RESTORE: a_supersede_that_breaks_a_fit_is_refused_and_a_retraction_is_not.
/// **Moving a record past costs the thing what a clear costs, so it is refused, and a retraction
/// of the same record is served.** An archive of the claim that holds a required key is refused
/// naming the kind and the key, the record stays active, and the retraction takes it back.
/// Sabotage: skip the refusal of a write that costs a thing a required key.
#[tokio::test]
async fn a_supersede_that_breaks_a_fit_is_refused_and_a_retraction_is_not() {
    use jojobot_domain::memory::FactStatus;
    let store = LogHarness::boot(&Default::default(), &[]).await;
    kind_fixture(
        &store,
        "stall-run",
        Origin::Declared,
        vec![
            Field::required("season", ValueType::Text),
            Field::required("pitch_fee", ValueType::Number),
        ],
    )
    .await
    .expect("a caller declares a kind that names the keys its things keep");
    reload_kinds(&store).await.expect("the set is re-read");

    let held = EntityId("stall-run:omega".into());
    added(&store, &held, "the run of stalls").await;
    let caller = EntityId("bot:sigma".into());
    let day = jiff::civil::date(2026, 4, 18);
    let said = |key: &str, value: &str, words: &str| {
        store
            .writes
            .capture(jojobot_domain::memory::testing::contract::state(
                build_new_fact(held.clone(), words, day)
                    .with_provenance(Provenance::Testimony)
                    .with_session(Some("kind-schema-session".to_string()))
                    .with_fields([(key.to_string(), value.to_string())].into_iter().collect()),
            ))
    };
    let seasonal = said("season", "summer", "the season it runs in")
        .await
        .expect("the season is written")
        .written()
        .expect("nothing blocked it");
    said("pitch_fee", "14", "and what a pitch costs")
        .await
        .expect("the fee is written")
        .written()
        .expect("nothing blocked it");
    let status_of = |store: &LogHarness, held: &EntityId, id: &jojobot_domain::memory::FactId| {
        let reads = store.reads.clone();
        let (held, id) = (held.clone(), id.clone());
        async move {
            reads
                .recall(&held)
                .expect("recall reads")
                .into_iter()
                .find(|fact| fact.id == id)
                .expect("the claim is held")
                .status
        }
    };

    // Only active records fold, so moving this one past takes its key out of the thing.
    let refused = store
        .writes
        .update_fact(
            &seasonal.address(),
            build_fact_patch()
                .with_status(Some(FactStatus::Archived))
                .with_session(Some("kind-schema-session".to_string())),
            &caller,
        )
        .await;
    let Err(MemoryError::BreaksFit { name, keys }) = &refused else {
        panic!("moving a record past must cost what a clear costs, got {refused:?}");
    };
    assert_eq!(name, "stall-run");
    assert!(keys.contains(&"season".to_string()), "{keys:?}");
    assert_eq!(
        status_of(&store, &held, &seasonal.id).await,
        FactStatus::Active,
        "a refused write leaves the record where it was"
    );

    // The same record, taken back: served.
    let taken = store
        .writes
        .retract(
            &seasonal.address(),
            Some("it was never so"),
            jiff::civil::date(2026, 4, 19),
            &caller,
            Some("kind-schema-session"),
        )
        .await
        .expect("a retraction is not refused by the fit guard");
    assert_eq!(taken.retracted.status, FactStatus::Archived);
    assert_eq!(
        status_of(&store, &held, &seasonal.id).await,
        FactStatus::Archived,
        "and the log kept it"
    );
}

/// The declarations a build ships, less the kinds it does not ship yet: the build before
/// the kind had its keys, or before it was a kind at all.
fn shipped_without(tokens: &[&str]) -> Vec<DeclaredType> {
    kinds::shipped_declarations()
        .into_iter()
        .filter(|declared| !tokens.contains(&declared.name.as_str()))
        .collect()
}

/// A start over the log a case keeps: the same log, the build's declarations as they are now.
async fn restarted(store: &LogHarness) -> LogHarness {
    LogHarness::boot_over(
        store.log().clone(),
        &Default::default(),
        &kinds::shipped_declarations(),
    )
    .await
}

async fn keys_declared(store: &LogHarness, name: &str) -> Option<Vec<String>> {
    store
        .reads
        .declared_types()
        .into_iter()
        .find(|declared| declared.name == name)
        .map(|declared| declared.fields.into_iter().map(|f| f.key).collect())
}

/// Judge PORT: work_written_under_invented_keys_survives_the_kind_shipping_its_own.
/// Sabotage: judge a stored value against the kind's keys when the log boots.
#[tokio::test]
async fn work_written_under_invented_keys_survives_the_kind_shipping_its_own() {
    let older = LogHarness::boot(&Default::default(), &shipped_without(&["work"])).await;
    let thing = EntityId("work:phi".into());
    added(&older, &thing, "Phi").await;
    let invented = [
        ("status", "drafted, not asked"),
        ("owner", "Marge"),
        ("waiting_on", "sign-off from the board"),
        ("depends_on", "the monorail, the funding"),
    ];
    // **The values the older build took**, planted as it left them: a write through the
    // verbs now refuses an owner that is no handle.
    for (key, value) in invented {
        older
            .plant_a_claim_past_the_kind(&thing, "a first pass", key, value, None)
            .await;
    }

    let store = restarted(&older).await;
    let held = store.reads.fields(&thing).expect("the thing still reads");
    for (key, value) in invented {
        assert_eq!(
            held.get(key).map(String::as_str),
            Some(value),
            "'{key}' reads back as it was written after the upgrade",
        );
    }

    // An unrelated write is not measured against what is already there.
    captured(&store, &thing, "second pass", Some("note")).await;
    assert_eq!(
        store.reads.fields(&thing).expect("reads")["status"],
        "drafted, not asked",
        "a write to another key leaves the old status standing",
    );

    // **The positive the negatives rest on**: the shipped key governs a write that sets it.
    let refused = store
        .writes
        .capture(jojobot_domain::memory::testing::contract::state(
            build_new_fact(
                thing.clone(),
                "still free text",
                jiff::civil::date(2026, 10, 2),
            )
            .with_fields(
                [("owner".to_string(), "mostly done".to_string())]
                    .into_iter()
                    .collect(),
            ),
        ))
        .await
        .expect_err("text that is no handle is not an owner once the kind ships the key");
    assert!(
        refused.to_string().contains("owner"),
        "the refusal names the key: {refused}"
    );
    captured(&store, &thing, "waiting", Some("status")).await;
    assert_eq!(
        store.reads.fields(&thing).expect("reads")["status"],
        "waiting",
        "a status the key holds repairs the thing",
    );
    captured(&store, &thing, "mostly done", Some("status")).await;
    assert_eq!(
        store.reads.fields(&thing).expect("reads")["status"],
        "mostly done",
        "a work item's status lands whatever the word",
    );
}

/// Judge PORT: a_boot_does_not_destroy_a_schema_named_like_a_shipped_kind.
/// A caller cannot declare a type under the name of a kind the build ships (the declaration
/// is refused as a shipped type), so the schema a restart could destroy is one declared
/// before the build shipped the name: the restart keeps it as the type the kind displaced.
/// Sabotage: let the start drop a displaced type instead of keeping it.
#[tokio::test]
async fn a_boot_does_not_destroy_a_schema_named_like_a_shipped_kind() {
    let refused = LogHarness::boot(&Default::default(), &kinds::shipped_declarations())
        .await
        .writes
        .declare_type(
            DeclaredType::new("place", vec![Field::required("budget", ValueType::Text)]),
            None,
        )
        .await;
    assert!(
        matches!(refused, Err(MemoryError::ShippedType { .. })),
        "a shipped kind's name holds its own type: {refused:?}"
    );

    let theirs = DeclaredType::new("place", vec![Field::required("budget", ValueType::Text)]);
    let (again, theirs) = a_type_under_the_name_of_a_kind_shipped_later("place", theirs).await;
    let kept = again
        .reads
        .displaced_type("place")
        .unwrap_or_else(|| panic!("a restart took away a schema somebody declared"));
    assert_eq!(
        kept.fields, theirs.fields,
        "a restart must not take away a schema somebody declared",
    );
}

/// The caller's type under the name of a kind the older build did not ship, a restart on the
/// build that ships it, and what the restart made of the name.
async fn a_type_under_the_name_of_a_kind_shipped_later(
    token: &str,
    theirs: DeclaredType,
) -> (LogHarness, DeclaredType) {
    let older = LogHarness::boot(&Default::default(), &shipped_without(&[token])).await;
    older
        .writes
        .declare_type(theirs.clone(), None)
        .await
        .expect("a caller declares a type under a name the build ships later");
    (restarted(&older).await, theirs)
}

/// Judge PORT: a_seed_over_a_callers_type_with_a_reference_key_still_finishes.
/// Sabotage: refuse to remember a displaced type that holds a reference.
#[tokio::test]
async fn a_seed_over_a_callers_type_with_a_reference_key_still_finishes() {
    let theirs = DeclaredType::new(
        "promise",
        vec![
            Field {
                points_at: Some(Kinds::one(
                    EntityKind::from_token("person").expect("a shipped kind"),
                )),
                ..Field::new("owed_to", ValueType::Reference)
            },
            Field::new("due", ValueType::Date),
        ],
    );
    let (store, theirs) = a_type_under_the_name_of_a_kind_shipped_later("promise", theirs).await;
    let held = store.reads.declared_kinds();
    for token in ["promise", "thread"] {
        assert!(
            held.iter().any(|(kind, _)| kind == token),
            "the start went on to declare every shipped kind, {token} among them: {held:?}"
        );
    }
    let displaced = store
        .reads
        .displaced_type("promise")
        .unwrap_or_else(|| panic!("what the caller's type held was not remembered"));
    assert_eq!(
        displaced.fields, theirs.fields,
        "the keys the caller declared, exactly as declared"
    );
}

/// Judge PORT: a_callers_key_on_a_shipped_kind_survives_a_start_with_no_kind_loaded.
/// A caller cannot add a key to a shipped kind's type now (the kind's keys are the build's),
/// so the addition is one an older log holds: the start on the build that ships `trip`, a
/// kind that holds references to another kind, finishes and keeps the caller's keys as the
/// displaced type, with the build's keys standing, references intact. Sabotage: refuse the
/// start when the displaced type holds a key the build also ships.
#[tokio::test]
async fn a_callers_key_on_a_shipped_kind_survives_a_start_with_no_kind_loaded() {
    let mut theirs = kinds::keys_of("trip");
    theirs.push(Field::new("packing_note", ValueType::Text));
    let (store, theirs) =
        a_type_under_the_name_of_a_kind_shipped_later("trip", DeclaredType::new("trip", theirs))
            .await;
    let kept = store
        .reads
        .displaced_type("trip")
        .unwrap_or_else(|| panic!("the caller's keys were not kept"));
    assert_eq!(
        kept.fields, theirs.fields,
        "the caller's keys stay, packing_note among them"
    );
    let expected: Vec<String> = kinds::keys_of("trip")
        .into_iter()
        .map(|field| field.key)
        .collect();
    assert_eq!(
        keys_declared(&store, "trip").await,
        Some(expected),
        "the build's keys stand"
    );
}

async fn a_callers_type_under_a_keyed_kinds_name_is_displaced_and_remembered(token: &str) {
    let theirs = DeclaredType::new(token, vec![Field::new("budget", ValueType::Text)]);
    let (store, theirs) = a_type_under_the_name_of_a_kind_shipped_later(token, theirs).await;
    let displaced = store
        .reads
        .displaced_type(token)
        .unwrap_or_else(|| panic!("what the caller's type held was not remembered"));
    assert_eq!(
        displaced.fields, theirs.fields,
        "the keys the caller declared, exactly as declared"
    );
    let keys = keys_declared(&store, token)
        .await
        .expect("the name is still declared");
    assert!(
        keys.iter().any(|key| key == "status") && !keys.iter().any(|key| key == "budget"),
        "the build's keys stand where the caller's type stood: {keys:?}"
    );
}

/// Judge PORT: a_callers_type_named_project_is_displaced_by_the_kinds_keys.
/// Sabotage: leave the caller's type standing over the kind's keys.
#[tokio::test]
async fn a_callers_type_named_project_is_displaced_by_the_kinds_keys() {
    a_callers_type_under_a_keyed_kinds_name_is_displaced_and_remembered("project").await;
}

/// Judge PORT: a_callers_type_named_work_is_displaced_by_the_kinds_keys.
/// Sabotage: as for project.
#[tokio::test]
async fn a_callers_type_named_work_is_displaced_by_the_kinds_keys() {
    a_callers_type_under_a_keyed_kinds_name_is_displaced_and_remembered("work").await;
}
