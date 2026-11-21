//! **A kind's keys are a schema's keys, against the real store.**
//!
//! A kind is a schema plus identity. The schema half means a kind that names
//! keys answers the type questions like any declaration; the identity half
//! means the two questions can return **different sets for the same word**.
//! That difference is the ruling, and this is where it is shown.
//!
//! **A binary of its own, and the reason is the set.** The kinds a process
//! parses against are process-wide — that is what makes a parse a memory read
//! — and declaring a kind means re-reading them from the store that took the
//! declaration. A process driving several stores at once would have one case
//! loading a set from a store another case is still seeding, so the model
//! holds only where one store owns the process. Production is that; a shared
//! test binary is not.

use jojobot_adapters::dolt::Dolt;
use jojobot_adapters::dolt::memory::DoltMemory;
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::fold::Folded;
use jojobot_adapters::testing::{free_port, start_unhurried};
use jojobot_domain::memory::types::{DeclaredType, Field, Kinds, Origin, ValueType};
use jojobot_domain::memory::{
    Boot, EntityId, EntityKind, FactPatch, Memory, NewEntity, NewFact, Provenance, graph, kinds,
};

#[tokio::test]
async fn a_kinds_keys_are_a_schema_and_the_two_questions_differ() {
    let (mut server, store, _turn) = a_store("schema").await;

    // **Declared by a caller**, so the case owns the keys it asserts on rather
    // than resting on what a shipped kind happens to name.
    store
        .declare_kind(
            "stall",
            Origin::Declared,
            vec![Field::required("pitch", ValueType::Text)],
        )
        .await
        .expect("a caller declares a kind of their own");
    // A declaration writes a row; the set is a copy this process took. Re-read
    // it, or the very next handle carrying that kind cannot be parsed.
    kinds::reload(&store).await.expect("the set is re-read");

    let stall = EntityKind::from_token("stall").expect("the kind was just declared");
    let mine = EntityId::new(stall, "corner-stall");
    let other = EntityId("thing:handcart".into());
    for (id, what) in [(&mine, "the stall on the corner"), (&other, "a cart")] {
        store
            .add_entity(NewEntity {
                boot: Boot::default(),
                ..NewEntity::new(id.clone(), what, "a test")
            })
            .await
            .expect("the entity is written")
            .written()
            .expect("nothing resembles it");
        store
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
        .declared_types()
        .await
        .expect("the roster reads")
        .into_iter()
        .find(|declared| declared.name == "stall")
        .expect("a kind with keys IS a schema, and the roster says so");

    let by_kind = selected(
        &store,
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
        &store,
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

    server.stop().await;
}

/// The entities a selection answers with.
async fn selected<M: Memory>(store: &M, select: graph::Selection) -> Vec<EntityId> {
    graph::walk(
        &jojobot_domain::memory::testing::reads_of(store),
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

/// **Adding a key to a kind refuses no write that worked before it.**
///
/// This is the property that makes schema versioning unnecessary, and it is
/// the one that has to hold rather than the one that is easy. A thing that was
/// written before a key existed lacks it, so it falls BELOW the floor and stops
/// being protected — the safe direction. The unsafe direction would be for it
/// to start failing checks it never met.
///
/// **If the property were false this would print `BreaksFit`, naming the kind
/// and a key nobody had ever written on that thing** — a refusal on an edit to
/// a record that predates the key entirely.
#[tokio::test]
async fn a_key_added_to_a_kind_refuses_no_write_that_worked_before() {
    let (mut server, store, _turn) = a_store("versioning").await;

    store
        .declare_kind(
            "kiosk",
            Origin::Declared,
            vec![Field::required("pitch", ValueType::Text)],
        )
        .await
        .expect("a caller declares a kind");
    kinds::reload(&store).await.expect("the set is re-read");
    let kiosk = EntityKind::from_token("kiosk").expect("the kind was just declared");

    let old = EntityId::new(kiosk, "sigma");
    added(&store, &old, "the kiosk by the door").await;
    let record = captured(&store, &old, "somewhere", None).await;

    // The kind grows a key the thing has never carried.
    store
        .declare_kind(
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

    server.stop().await;
}

/// **A thing holding every key its kind names is protected, and one that does
/// not is never refused.**
///
/// Both halves in one case, because either alone reads as the other rule. The
/// floor protects a fit a thing HAS; it never demands one a thing does not.
#[tokio::test]
async fn the_floor_protects_a_thing_that_fits_and_leaves_one_that_does_not() {
    let (mut server, store, _turn) = a_store("floor").await;

    store
        .declare_kind(
            "pitch-stall",
            Origin::Declared,
            vec![Field::required("pitch", ValueType::Text)],
        )
        .await
        .expect("a caller declares a kind");
    kinds::reload(&store).await.expect("the set is re-read");
    let stall = EntityKind::from_token("pitch-stall").expect("the kind was just declared");

    // One that holds the key its kind names…
    let fitting = EntityId::new(stall, "omega");
    added(&store, &fitting, "the one that fits").await;
    let held = captured(&store, &fitting, "the corner", None).await;

    let refused = store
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

    server.stop().await;
}

/// **A thing whose kind's keys it lacks is still that kind.**
///
/// It is free today because nothing derives a thing's kind from its fields —
/// the kind is in the handle. **A property that is free because nothing
/// threatens it still needs a red bar waiting** for whoever adds a derivation
/// later and reasons that an incomplete thing should stop counting.
#[tokio::test]
async fn identity_does_not_lapse_when_a_thing_lacks_its_kinds_keys() {
    let (mut server, store, _turn) = a_store("identity").await;

    store
        .declare_kind(
            "barrow",
            Origin::Declared,
            vec![Field::required("pitch", ValueType::Text)],
        )
        .await
        .expect("a caller declares a kind");
    kinds::reload(&store).await.expect("the set is re-read");
    let barrow = EntityKind::from_token("barrow").expect("the kind was just declared");

    let bare = EntityId::new(barrow, "delta");
    added(&store, &bare, "the empty one").await;

    let listed = store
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

    server.stop().await;
}

/// **A store holding work written under invented keys boots on the build that
/// ships those keys, and every value reads back as it was written.**
///
/// The older build declared `work` with no keys, so a model invented its own:
/// a free-text status, an owner that is a name rather than a handle, a list of
/// dependencies that are sentences. Shipping the keys must not refuse the
/// boot, rewrite the values or wedge the thing against an unrelated write. A
/// value is checked when it is SET, so the stale ones stand until somebody
/// writes the key again, and the repair is a value the key holds.
#[tokio::test]
async fn work_written_under_invented_keys_survives_the_kind_shipping_its_own() {
    let (mut server, store, _turn) = a_store("work-upgrade").await;

    // **The kind as an older build left it: a row and no key rows.** A
    // declaration naming no keys takes none away, so the older state is made
    // the way it was made, by there being nothing under the name.
    sqlx::query("DELETE FROM type_field WHERE type_name = 'work'")
        .execute(server.pool())
        .await
        .expect("the keys the seed just wrote come off");
    kinds::reload(&store).await.expect("the set is re-read");

    let thing = EntityId("work:phi".into());
    added(&store, &thing, "Phi").await;
    let invented: std::collections::BTreeMap<String, String> = [
        ("status", "drafted, not asked"),
        ("owner", "Marge"),
        ("waiting_on", "sign-off from the board"),
        ("depends_on", "the monorail, the funding"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    store
        .capture(jojobot_domain::memory::testing::contract::state(NewFact {
            provenance: Provenance::Testimony,
            fields: invented.clone(),
            session: Some("kind-schema-session".to_string()),
            ..NewFact::about(
                thing.clone(),
                "a first pass",
                jiff::civil::date(2026, 10, 1),
            )
        }))
        .await
        .expect("the older build took the invented keys")
        .written()
        .expect("nothing blocked it");

    // The newer build starts: the same seed every startup runs.
    migrate::seed_kinds(server.pool())
        .await
        .expect("the kinds are seeded");
    kinds::reload(&store).await.expect("the set is re-read");

    let held = store.fields(&thing).await.expect("the thing still reads");
    for (key, value) in &invented {
        assert_eq!(
            held.get(key),
            Some(value),
            "'{key}' reads back as it was written after the upgrade",
        );
    }

    // **An unrelated write is not measured against what is already there.**
    captured(&store, &thing, "second pass", Some("note")).await;
    assert_eq!(
        store.fields(&thing).await.expect("reads")["status"],
        "drafted, not asked",
        "a write to another key leaves the old status standing",
    );

    // **The positive the negatives rest on: the shipped key governs a write
    // that sets it.** Without this half the case passes on a build that
    // declares nothing. The key is `owner`, which holds a handle; a work item's
    // `status` refuses nothing, so a word outside the five lands.
    let refused = store
        .capture(jojobot_domain::memory::testing::contract::state(NewFact {
            fields: [("owner".to_string(), "mostly done".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(
                thing.clone(),
                "still free text",
                jiff::civil::date(2026, 10, 2),
            )
        }))
        .await
        .expect_err("text that is no handle is not an owner once the kind ships the key");
    let said = refused.to_string();
    assert!(said.contains("owner"), "the refusal names the key: {said}");
    captured(&store, &thing, "waiting", Some("status")).await;
    assert_eq!(
        store.fields(&thing).await.expect("reads")["status"],
        "waiting",
        "a status the key holds repairs the thing",
    );
    captured(&store, &thing, "mostly done", Some("status")).await;
    assert_eq!(
        store.fields(&thing).await.expect("reads")["status"],
        "mostly done",
        "a work item's status lands whatever the word",
    );

    server.stop().await;
}

/// **One store for this whole binary, and that is the file's premise rather
/// than a convenience.**
///
/// The kinds a process parses against are process-wide, and declaring a kind
/// means re-reading them from the store that took it. Give two cases two
/// stores and one case's re-read replaces the other's set mid-write — a
/// validated handle then comes back with no kind at all. **The model holds
/// where one store owns the process**, which is what production is, so the
/// cases share one and each names kinds of its own.
///
/// It is never stopped: the cases run concurrently and any one of them calling
/// `stop` would take the store out from under the others. The scratch
/// directory goes when the process does.
async fn a_store(what: &str) -> (Dolt, Folded, tokio::sync::MutexGuard<'static, ()>) {
    // **The cases take turns, and the store is each case's own.**
    //
    // Two things force this shape and they pull in opposite directions. The
    // kinds a process parses against are process-wide, and declaring a kind
    // re-reads them from the store that took it — so two cases running at once
    // would have one replacing the other's set mid-write, and a validated
    // handle would come back carrying no kind. That argues for one store.
    //
    // But a store cannot be shared across these cases: each is its own tokio
    // test, the pool belongs to the runtime that opened it, and the first
    // runtime to finish takes the pool down with it. Every later case then
    // fails to reach a store that looks perfectly alive.
    //
    // So: a store per case, and a turn so only one of them owns the process's
    // kind set at a time.
    static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let turn = TURN.lock().await;

    let path = jojobot_adapters::testing::scratch_path(&format!("jojobot-kind-schema-{what}"));
    std::fs::create_dir_all(&path).expect("a scratch directory");
    let server = start_unhurried(&path, free_port())
        .await
        .expect("the store comes up");
    migrate::run(server.pool()).await.expect("the schema");
    migrate::seed_kinds(server.pool())
        .await
        .expect("the kinds are seeded");
    // An edit is decided over the State a writer holds, so the writes pass through one.
    let store = jojobot_adapters::testing::TestStore::open(server.pool())
        .await
        .into_folded();
    (server, store, turn)
}

/// The same store with no writer over it, for the cases that restart the seed with no
/// kind loaded: they ask the store's own declarations and write no claim.
async fn a_bare_store(what: &str) -> (Dolt, DoltMemory, tokio::sync::MutexGuard<'static, ()>) {
    let (server, _, turn) = a_store(what).await;
    let store = DoltMemory::open(server.pool().clone());
    (server, store, turn)
}

/// An entity the guard is expected to wave through.
async fn added(store: &Folded, id: &EntityId, name: &str) {
    store
        .add_entity(NewEntity {
            boot: Boot::default(),
            ..NewEntity::new(id.clone(), name, "a test")
        })
        .await
        .expect("the entity is written")
        .written()
        .expect("nothing resembles it");
}

/// A record carrying `pitch`, or another key when one is named.
async fn captured(
    store: &Folded,
    id: &EntityId,
    value: &str,
    other_key: Option<&str>,
) -> jojobot_domain::memory::FactAddress {
    let key = other_key.unwrap_or("pitch");
    let fact = store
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

/// **A kind and a schema share one row-space, so it has to say which is which.**
///
/// A kind's keys live where a schema's keys live — that is the model. What the
/// model does not say is that either may quietly take the other's rows, and
/// both could: the name is the whole key, so a declaration on one side
/// replaced the other side's keys with no refusal and no trace.
///
/// **The worst instance needed no new verb at all.** The seed declares every
/// shipped kind on every boot, naming no keys, so a caller who had declared an
/// ordinary schema called `project` lost it the next time the server started.
#[tokio::test]
async fn a_boot_does_not_destroy_a_schema_named_like_a_shipped_kind() {
    let (mut server, store, _turn) = a_store("boot-collision").await;

    store
        .declare_type(
            DeclaredType::new("place", vec![Field::required("budget", ValueType::Text)]),
            None,
        )
        .await
        .expect("a caller declares a schema of their own");

    // The boot's own step, run again exactly as a restart runs it.
    migrate::seed_kinds(server.pool())
        .await
        .expect("the kinds are seeded again");

    let held = store
        .declared_types()
        .await
        .expect("the roster reads")
        .into_iter()
        .find(|declared| declared.name == "place");
    assert_eq!(
        held.map(|declared| declared
            .fields
            .iter()
            .map(|f| f.key.clone())
            .collect::<Vec<_>>()),
        Some(vec!["budget".to_string()]),
        "a restart must not take away a schema somebody declared",
    );

    server.stop().await;
}

/// **A seed over a caller's type of a shipped kind's name finishes, even when
/// that type holds a reference to a kind.**
///
/// The seed runs with the process's kind set still empty: it declares every
/// shipped kind and only then loads the set. Remembering what the caller's
/// type held used to parse each stored key through the kind set, so a
/// reference-typed key stopped the seed halfway. The kinds after it were never
/// declared and the set was never loaded.
///
/// **The type is declared while the set is loaded, then the set is emptied**:
/// that is the order a real restart has, where the type was written by an
/// earlier process.
#[tokio::test]
async fn a_seed_over_a_callers_type_with_a_reference_key_still_finishes() {
    let (mut server, store, _turn) = a_bare_store("seed-displaces-reference").await;

    // The store is seeded, so `promise` is shipped. Take it back to stand in
    // for a build that did not ship it yet, and declare the caller's type.
    store
        .reclaim_kind("promise")
        .await
        .expect("the shipped kind is taken back");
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
    store
        .declare_type(theirs.clone(), None)
        .await
        .expect("a caller declares a type under a name the build ships later");

    // A restart: the process starts with no kinds loaded.
    kinds::load(Vec::<String>::new());
    let seeded = kinds::seed(&store).await;
    assert!(
        seeded.is_ok(),
        "the seed finishes over the caller's type: {seeded:?}"
    );
    assert!(
        kinds::known("promise"),
        "the seed went on to load the set, so the shipped kind is known"
    );
    assert!(
        kinds::known("thread"),
        "the kinds the seed declares after the type's name are known too"
    );

    let displaced = store
        .displaced_type("promise")
        .await
        .expect("the read answers")
        .unwrap_or_else(|| panic!("what the caller's type held was not remembered"));
    assert_eq!(
        displaced.fields, theirs.fields,
        "the keys the caller declared, exactly as declared"
    );

    server.stop().await;
}

/// **A caller's keys on a kind the build ships stay through a start that has
/// no kind loaded.** A restart reconciles each shipped kind before the set is
/// loaded, and `trip` holds references to a kind, which cannot be read whole
/// then. The start must neither stop on them nor take the addition away.
///
/// **The positive is in the same case**: the build's own keys are still there,
/// in front of the addition, after the start.
#[tokio::test]
async fn a_callers_key_on_a_shipped_kind_survives_a_start_with_no_kind_loaded() {
    let (mut server, store, _turn) = a_bare_store("addition-survives-restart").await;

    store
        .declare_kind(
            "trip",
            Origin::Declared,
            vec![Field::new("packing_note", ValueType::Text)],
        )
        .await
        .expect("a caller adds a key to a kind the build ships");

    // A restart: the process starts with no kinds loaded.
    kinds::load(Vec::<String>::new());
    let seeded = kinds::seed(&store).await;
    assert!(seeded.is_ok(), "the start finishes: {seeded:?}");

    let held: Vec<String> = store
        .declared_types()
        .await
        .expect("the declarations read back")
        .into_iter()
        .find(|held| held.name == "trip")
        .map(|held| held.fields.into_iter().map(|field| field.key).collect())
        .unwrap_or_default();
    let mut expected: Vec<String> = kinds::keys_of("trip")
        .into_iter()
        .map(|field| field.key)
        .collect();
    expected.push("packing_note".into());
    assert_eq!(held, expected, "the build's keys, then the caller's");

    server.stop().await;
}

/// **A caller's type under the name of a kind that carries project-management
/// keys is displaced by the build's keys, and what it held is remembered.**
///
/// `work` and `project` were kinds with no keys, so a caller could hold either
/// name as a type of their own. A build that gives them keys has to boot over
/// such a type: the kind's keys stand where the type stood, and the type's keys
/// are kept as they were declared. The same displacement is pinned for
/// `promise` above and was pinned for `project` by the boot case until that
/// kind gained keys.
async fn a_callers_type_under_a_keyed_kinds_name_is_displaced_and_remembered(
    what: &str,
    token: &str,
) {
    let (mut server, store, _turn) = a_bare_store(what).await;

    // The store is seeded, so the kind is shipped with its keys. Take it back
    // to stand in for the build that did not carry them, and declare the
    // caller's type under the same name.
    store
        .reclaim_kind(token)
        .await
        .expect("the shipped kind is taken back");
    let theirs = DeclaredType::new(token, vec![Field::new("budget", ValueType::Text)]);
    store
        .declare_type(theirs.clone(), None)
        .await
        .expect("a caller declares a type under the name of a keyless kind");

    // A restart: the process starts with no kinds loaded.
    kinds::load(Vec::<String>::new());
    let seeded = kinds::seed(&store).await;
    assert!(
        seeded.is_ok(),
        "the seed finishes over the caller's type: {seeded:?}"
    );

    let displaced = store
        .displaced_type(token)
        .await
        .expect("the read answers")
        .unwrap_or_else(|| panic!("what the caller's type held was not remembered"));
    assert_eq!(
        displaced.fields, theirs.fields,
        "the keys the caller declared, exactly as declared"
    );
    let held = store
        .declared_types()
        .await
        .expect("the roster reads")
        .into_iter()
        .find(|declared| declared.name == token)
        .expect("the name is still declared");
    let keys: Vec<&str> = held.fields.iter().map(|f| f.key.as_str()).collect();
    assert!(
        keys.contains(&"status") && !keys.contains(&"budget"),
        "the build's keys stand where the caller's type stood: {keys:?}"
    );

    server.stop().await;
}

#[tokio::test]
async fn a_callers_type_named_project_is_displaced_by_the_kinds_keys() {
    a_callers_type_under_a_keyed_kinds_name_is_displaced_and_remembered(
        "displaces-project",
        "project",
    )
    .await;
}

#[tokio::test]
async fn a_callers_type_named_work_is_displaced_by_the_kinds_keys() {
    a_callers_type_under_a_keyed_kinds_name_is_displaced_and_remembered("displaces-work", "work")
        .await;
}

/// **Neither side may take the other's keys**, and the refusal says which
/// thing already holds the name.
#[tokio::test]
async fn a_kind_and_a_schema_cannot_take_each_others_keys() {
    let (mut server, store, _turn) = a_store("namespace").await;

    store
        .declare_kind(
            "cartwright",
            Origin::Declared,
            vec![Field::required("pitch", ValueType::Text)],
        )
        .await
        .expect("a caller declares a kind");

    let refused = store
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

    // …and the kind's keys are where they were.
    let held = store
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

    // The other direction: a schema's name is not a kind's to take.
    store
        .declare_type(
            DeclaredType::new(
                "barrow-boy",
                vec![Field::required("price", ValueType::Text)],
            ),
            None,
        )
        .await
        .expect("a caller declares a schema");
    let refused = store
        .declare_kind(
            "barrow-boy",
            Origin::Declared,
            vec![Field::required("pitch", ValueType::Text)],
        )
        .await
        .expect_err("a kind cannot reshape a schema somebody declared");
    assert!(
        refused.to_string().contains("barrow-boy"),
        "…and that refusal names it too: {refused}",
    );

    server.stop().await;
}

/// **A required key is a floor; an optional key is checked and never demanded.**
///
/// Two independent properties, and one answer for both cannot state either. If
/// fitting is every key a declaration names, declaring what a thing MAY carry
/// demands all of it — which is how a schema ends up shaped by what the type
/// system can carry rather than by what somebody keeps.
///
/// **Three beats, and the third is the one that matters.** A missing optional
/// key is served; a missing required key is refused; and an optional key
/// holding something it does not hold is refused all the same.
///
/// ⚠️ **A build where "optional" means "not checked at all" passes the first
/// two and fails the third**, which is why the third is here: the two easy
/// halves are satisfied by simply removing optional keys from every check.
#[tokio::test]
async fn a_required_key_is_a_floor_and_an_optional_one_is_checked_but_never_demanded() {
    let (mut server, store, _turn) = a_store("required").await;

    store
        .declare_kind(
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
    kinds::reload(&store).await.expect("the set is re-read");
    let stall = EntityKind::from_token("market-stall").expect("the kind was just declared");

    let corner = EntityId::new(stall, "epsilon");
    added(&store, &corner, "the pitch on the corner").await;
    let record = store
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

    server.stop().await;
}

/// **A key may hold zero or more, and a span is one value rather than two
/// keys.**
///
/// Both are here because both were missing at once and the same schema paid
/// for it: a span written as two date keys reads as a thing with a key missing
/// when only one end is known, and a key that can hold one person drops
/// everybody else who was there.
///
/// **Zero is the beat that makes it a list.** A key holding none of something
/// is a thing that had nobody along, which is different from a key nobody
/// filled in — and a build treating an empty value as an absent key cannot say
/// the difference.
#[tokio::test]
async fn a_list_key_holds_none_one_or_many_and_a_span_is_one_value() {
    let (mut server, store, _turn) = a_store("shapes").await;

    store
        .declare_kind(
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
    kinds::reload(&store).await.expect("the set is re-read");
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

    server.stop().await;
}

/// **The name `rhythm` is the KIND's, and the kind carries the keys.**
///
/// A shipped type held that name, and a kind's keys and a type's keys share one
/// row-space under it — so the kind could name nothing while the type was
/// there, and every `rhythm:` entity was held to a type nobody was offered.
/// Taking the name back is what lets a loop be described by what it IS.
///
/// **Two beats, and the second is the model change earning its keep.** A loop
/// that holds its name and the day somebody last looked at it may not lose
/// either. A loop that holds only its name is legal, complete and refused
/// nothing — because the required set is two keys and everything else is what
/// somebody had to hand.
#[tokio::test]
async fn the_rhythm_kind_owns_its_name_and_asks_for_two_keys() {
    let (mut server, store, _turn) = a_store("rhythm-kind").await;

    // The seed writes the kind's keys, and reading them back off the store is
    // what says the name is the kind's: while the type held it, this
    // declaration was refused.
    let held = store
        .declared_types()
        .await
        .expect("the roster reads")
        .into_iter()
        .find(|t| t.name == "rhythm")
        .expect("the shipped kind carries its keys");
    assert_eq!(
        held.fields
            .iter()
            .map(|f| (f.key.as_str(), f.required))
            .collect::<Vec<_>>(),
        vec![
            ("name", true),
            ("last_check_in", true),
            ("note", false),
            ("cadence_days", false),
            ("rrule", false),
            ("advances_from", false),
            ("counts_from", false),
            ("anchored_on", false),
            ("snoozed_until", false),
            ("outcome", false),
        ],
        "the required set is the name and the day somebody last looked: {held:?}",
    );

    // A loop is filed under whatever it is a loop ON.
    let plant = EntityId("thing:handcart".into());
    added(&store, &plant, "the thing the loop is on").await;
    let ran = EntityId("rhythm:corner-stall".into());
    store
        .add_entity(NewEntity {
            boot: Boot::default(),
            parent: Some(plant.clone()),
            ..NewEntity::new(ran.clone(), "the loop that has run", "a test")
        })
        .await
        .expect("the entity is written")
        .written()
        .expect("nothing resembles it");

    let record = store
        .capture(jojobot_domain::memory::testing::contract::state(NewFact {
            provenance: Provenance::Testimony,
            fields: [
                ("name".to_string(), "the loop that has run".to_string()),
                ("last_check_in".to_string(), "2026-05-02".to_string()),
            ]
            .into_iter()
            .collect(),
            session: Some("kind-schema-session".to_string()),
            ..NewFact::about(ran.clone(), "a record", jiff::civil::date(2026, 5, 2))
        }))
        .await
        .expect("the record is written")
        .written()
        .expect("nothing blocked it");

    let refused = store
        .update_fact(
            &record.address(),
            FactPatch {
                clear_fields: vec!["last_check_in".to_string()],
                session: Some("kind-schema-session".to_string()),
                ..FactPatch::default()
            },
            &EntityId("bot:sigma".into()),
        )
        .await
        .expect_err("a loop somebody has looked at may not lose the day they did");
    assert!(
        refused.to_string().contains("rhythm") && refused.to_string().contains("last_check_in"),
        "the refusal names the kind and the key: {refused}",
    );

    // **A loop with only a name is legal.** The optional keys are welcome and
    // never demanded, so nothing here is refused and nothing is missing.
    let bare = EntityId("rhythm:holds-nothing".into());
    store
        .add_entity(NewEntity {
            boot: Boot::default(),
            parent: Some(plant.clone()),
            ..NewEntity::new(bare.clone(), "the loop nobody has dated", "a test")
        })
        .await
        .expect("the entity is written")
        .written()
        .expect("nothing resembles it");
    store
        .capture(jojobot_domain::memory::testing::contract::state(NewFact {
            provenance: Provenance::Testimony,
            fields: [("name".to_string(), "water the plant".to_string())]
                .into_iter()
                .collect(),
            session: Some("kind-schema-session".to_string()),
            ..NewFact::about(bare.clone(), "a record", jiff::civil::date(2026, 5, 2))
        }))
        .await
        .expect("a loop with only a name is a loop")
        .written()
        .expect("nothing blocked it");

    server.stop().await;
}

/// **Every key the loop reads or writes is a key its kind declares.**
///
/// The kind spoke one set of words and the check-in verb spoke another, and
/// both were live: a session learned whichever it read first, and the loop it
/// wrote depended on which. Everything passed the whole time, which is what a
/// schema drifting apart from its machinery looks like from outside.
///
/// **It is asked as a property rather than as two lists.** A case comparing
/// one written-out set against another passes the day somebody updates both
/// and says nothing about a third place; this asks the check-in what it writes
/// and the store what the kind declares, so a key that appears in either
/// without the other is caught wherever it came from.
#[tokio::test]
async fn every_key_a_check_in_writes_is_declared_by_the_rhythm_kind() {
    let (mut server, store, _turn) = a_store("one-vocabulary").await;

    let declared: Vec<String> = store
        .declared_types()
        .await
        .expect("the roster reads")
        .into_iter()
        .find(|t| t.name == "rhythm")
        .expect("the shipped kind carries its keys")
        .fields
        .iter()
        .map(|f| f.key.clone())
        .collect();

    // A whole schedule, in the words the arithmetic uses. What a check-in
    // writes is computed from these, so this is the reading half of the loop.
    let holds: std::collections::BTreeMap<String, String> = [
        ("cadence_days", "7"),
        ("advances_from", "due_date"),
        ("counts_from", "2026-05-02"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    for key in holds.keys() {
        assert!(
            declared.contains(key),
            "the schedule is read off '{key}', and the kind does not declare it: {declared:?}",
        );
    }

    // …and the writing half: every key the check-in puts back.
    let wrote = jojobot_domain::attention::check_in(
        &holds,
        jojobot_domain::attention::Outcome::Ran,
        jiff::civil::date(2026, 5, 9),
    )
    .expect("a whole schedule takes a check-in");
    for key in wrote.keys() {
        assert!(
            declared.contains(key),
            "a check-in writes '{key}', and the kind does not declare it: {declared:?}",
        );
    }

    server.stop().await;
}

/// **An ordering on the schedule date is licensed, because the kind declares
/// it.**
///
/// A comparison is licensed by what a key was DECLARED to hold: a key nobody
/// declared keeps equality, and asking for an ordering on one is refused rather
/// than quietly answered as equality — a caller who asked for an ordering and
/// got equality would read the answer as an ordering.
///
/// **This is the hole the name-taking left.** The declarations for the keys the
/// arithmetic runs on lived under a shipped TYPE called `rhythm`, and the
/// migration that gave the kind its name deleted them — so every schedule key
/// was declared by nothing, and *which loops count from before the first of
/// June* was refused while the loop itself worked.
///
/// **The negative rides in the same read**, or this passes identically against
/// a build that accepts every filter and returns everything.
#[tokio::test]
async fn an_ordering_on_the_schedule_date_is_licensed_by_the_kind() {
    let (mut server, store, _turn) = a_store("ordering").await;

    let owner = EntityId("thing:handcart".into());
    added(&store, &owner, "the thing the loops are on").await;
    for (slug, counts_from) in [("descale", "2026-06-20"), ("deep-clean", "2026-05-02")] {
        let loop_id = EntityId::new(EntityKind::RHYTHM, slug);
        store
            .add_entity(NewEntity {
                boot: Boot::default(),
                parent: Some(owner.clone()),
                ..NewEntity::new(loop_id.clone(), slug, "a test")
            })
            .await
            .expect("the entity is written")
            .written()
            .expect("nothing resembles it");
        store
            .capture(jojobot_domain::memory::testing::contract::state(NewFact {
                provenance: Provenance::Testimony,
                fields: [
                    ("name".to_string(), slug.to_string()),
                    ("last_check_in".to_string(), counts_from.to_string()),
                    ("counts_from".to_string(), counts_from.to_string()),
                    ("cadence_days".to_string(), "30".to_string()),
                    ("advances_from".to_string(), "due_date".to_string()),
                ]
                .into_iter()
                .collect(),
                session: Some("kind-schema-session".to_string()),
                ..NewFact::about(loop_id, "a record", jiff::civil::date(2026, 6, 20))
            }))
            .await
            .expect("the record is written")
            .written()
            .expect("nothing blocked it");
    }

    let after_june = selected(
        &store,
        graph::Selection {
            kind: Some(EntityKind::RHYTHM),
            fields: vec![graph::FieldFilter {
                key: Some("counts_from".to_string()),
                value: Some("2026-06-01".to_string()),
                compare: jojobot_domain::memory::types::Compare::After,
                scope: graph::Scope::Thing,
                tree: None,
            }],
            ..graph::Selection::default()
        },
    )
    .await;
    assert!(
        after_june.contains(&EntityId("rhythm:descale".into())),
        "the loop counting from after the first of June is here: {after_june:?}",
    );
    assert!(
        !after_june.contains(&EntityId("rhythm:deep-clean".into())),
        "…and the one counting from before it is not, which is what makes this an \
         ordering rather than everything: {after_june:?}",
    );

    server.stop().await;
}

/// **Every key the kind REQUIRES is written by a path that runs.**
///
/// A required key nothing produces is a floor no thing can reach: it makes
/// every loop permanently incomplete and every strict question empty, and
/// nothing about it is visible from the declaration. The kind required a key by
/// a name no engine path wrote, one commit before this one.
///
/// So this drives the loop the way a caller does — create it, describe it, check
/// it in — and asks the store what the thing ends up holding.
#[tokio::test]
async fn the_required_keys_are_the_ones_the_loop_actually_writes() {
    let (mut server, store, _turn) = a_store("writers").await;

    let required: Vec<String> = store
        .declared_types()
        .await
        .expect("the roster reads")
        .into_iter()
        .find(|t| t.name == "rhythm")
        .expect("the shipped kind carries its keys")
        .fields
        .iter()
        .filter(|f| f.required)
        .map(|f| f.key.clone())
        .collect();

    let owner = EntityId("thing:handcart".into());
    added(&store, &owner, "the thing the loop is on").await;
    let descale = EntityId("rhythm:descale".into());
    store
        .add_entity(NewEntity {
            boot: Boot::default(),
            parent: Some(owner.clone()),
            ..NewEntity::new(descale.clone(), "descale", "a test")
        })
        .await
        .expect("the entity is written")
        .written()
        .expect("nothing resembles it");

    // What a caller supplies when it sets the loop up…
    let held: std::collections::BTreeMap<String, String> = [
        ("name", "descale"),
        ("cadence_days", "30"),
        ("advances_from", "check_in_date"),
        ("counts_from", "2026-05-02"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    // …and what the check-in computes on top of it.
    let mut fields = held.clone();
    fields.extend(
        jojobot_domain::attention::check_in(
            &held,
            jojobot_domain::attention::Outcome::Ran,
            jiff::civil::date(2026, 6, 1),
        )
        .expect("a whole schedule takes a check-in"),
    );
    store
        .capture(jojobot_domain::memory::testing::contract::state(NewFact {
            provenance: Provenance::Testimony,
            fields,
            session: Some("kind-schema-session".to_string()),
            ..NewFact::about(descale.clone(), "a record", jiff::civil::date(2026, 6, 1))
        }))
        .await
        .expect("the record is written")
        .written()
        .expect("nothing blocked it");

    let carried = selected(
        &store,
        graph::Selection {
            subject: Some(descale.clone()),
            ..graph::Selection::default()
        },
    )
    .await;
    assert_eq!(carried, vec![descale.clone()], "the loop is there at all");

    let objects = graph::walk(
        &jojobot_domain::memory::testing::reads_of(&store),
        &[],
        &graph::GraphQuery {
            select: graph::Selection {
                subject: Some(descale),
                ..graph::Selection::default()
            },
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
    .objects;
    let fields = &objects.first().expect("the loop").fields;
    for key in &required {
        assert!(
            fields.contains_key(key),
            "the kind requires '{key}' and nothing on this path wrote it: {fields:?}",
        );
    }

    server.stop().await;
}

/// **A caller's type named after a kind governs nothing, and that is the fix.**
///
/// The two halves share one table and are told apart by an owner column, and
/// the read feeding the write path filtered on neither: it returned both halves
/// as one list, and the fit guard selects a declaration whose NAME matches the
/// thing's kind. **So a type named `place` was the kind `place`'s schema as far
/// as every write to every place was concerned** — a gate over a shipped kind,
/// made with no new verb and with no verb to undo it.
///
/// ⚠️ **The declaration itself stays legal.** A caller's schema named after a
/// kind is a capability this suite already protects one case above: a boot must
/// not destroy it. So the collision is not refused — **the halves are kept
/// apart, and the kind's keys reach the guard as the kind's.**
///
/// **The tooth this proves is the value-type one, on an ordinary write with no
/// floor involved** — the wide blast radius, and the one a fix aimed at fitting
/// would walk past.
#[tokio::test]
async fn a_type_named_after_a_kind_does_not_gate_that_kinds_writes() {
    let (mut server, store, _turn) = a_store("type-shadows-kind").await;

    let moes = EntityId("place:moes".into());
    added(&store, &moes, "Moe's").await;

    store
        .declare_type(
            DeclaredType::new(
                "place",
                vec![Field::required("postcode", ValueType::Number)],
            ),
            None,
        )
        .await
        .expect("a caller's schema may be named after a kind — see the boot case above");

    // **The write the shadow refused.** A place carrying a postcode that is no
    // number is an ordinary claim: nothing a caller declared governs it, and
    // this write reached the store refused before the halves were kept apart.
    store
        .capture(jojobot_domain::memory::testing::contract::state(NewFact {
            fields: [("postcode".to_string(), "SW1A".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(
                moes.clone(),
                "the postcode is SW1A",
                jiff::civil::date(2026, 8, 19),
            )
        }))
        .await
        .expect("an ordinary write to a place is not governed by a caller's type")
        .written()
        .expect("the guard let it through");

    // **The positive the negative rests on: a kind's OWN keys still govern.**
    // Without this half, the case passes against a build whose fit guard reads
    // nothing at all and lets every write through.
    store
        .declare_kind(
            "barrowful",
            Origin::Declared,
            vec![Field::required("weight", ValueType::Number)],
        )
        .await
        .expect("a caller declares a kind that names a key");
    kinds::reload(&store).await.expect("the set is re-read");
    let barrowful = EntityKind::from_token("barrowful").expect("the kind was just declared");
    let one = EntityId::new(barrowful, "psi");
    added(&store, &one, "The Heavy One").await;
    let refused = store
        .capture(jojobot_domain::memory::testing::contract::state(NewFact {
            fields: [("weight".to_string(), "quite a lot".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(one, "it weighs a fair bit", jiff::civil::date(2026, 8, 19))
        }))
        .await
        .expect_err("a kind's own key still holds a write to what it says");
    assert!(
        refused.to_string().contains("weight"),
        "the kind's own key stopped governing its things: {refused}",
    );

    server.stop().await;
}
