//! **The boot's reconcile keeps what a caller added to a shipped kind.** A caller
//! may add a key to a shipped kind; the store keeps the addition beside the
//! build's keys. The boot appends the declaration the store holds, not the
//! build's list alone, so the State folds the key as the store does.
//!
//! **A test binary of its own.** `boot_store` seeds the process-wide kind set on
//! success, and a case running beside this one would see it already loaded.

use jojobot_adapters::dolt::Dolt;
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::testing::{Scratch, claims_events, free_port};
use jojobot_domain::clock::Clock;
use jojobot_domain::log::claims::ClaimEvent;
use jojobot_domain::memory::kinds;
use jojobot_domain::memory::types::{Field, Origin, ValueType};

/// Every declaration of `name` the log holds, in order.
async fn declarations_of(pool: &sqlx::MySqlPool, name: &str) -> Vec<Vec<Field>> {
    claims_events(pool)
        .await
        .into_iter()
        .filter_map(|event| match event.payload {
            ClaimEvent::TypeDeclared { declaration, .. } if declaration.name == name => {
                Some(declaration.fields)
            }
            _ => None,
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_boot_keeps_a_key_a_caller_added_to_a_shipped_kind() {
    let path = jojobot_adapters::testing::scratch_path("jojobot-boot-caller-kind-key");
    std::fs::create_dir_all(&path).expect("a scratch directory");
    let scratch = Scratch(path.clone());
    let port = free_port();

    let mut seeding = Dolt::start(&path, port).await.expect("the store comes up");
    migrate::run(seeding.pool()).await.expect("the schema");
    let token = "role";
    // The log is begun before the rows land: a fresh log refuses a store that holds rows.
    jojobot_adapters::testing::begin_fresh_log(seeding.pool()).await;
    jojobot_adapters::testing::legacy::seed_declaration_rows(
        seeding.pool(),
        token,
        Origin::Declared,
        &[Field::new("laps", ValueType::Number)],
    )
    .await
    .expect("the caller's key lands, as an older release left it");
    jojobot_adapters::testing::legacy::seed_kind_in_log(seeding.pool(), token, Origin::Shipped)
        .await
        .expect("the preceding release kind event");
    seeding.stop().await;

    let booted = jojobot::wiring::boot_store(&path, port, Clock::Real)
        .await
        .expect("the boot stands");
    let held = declarations_of(booted.store.pool(), token).await;
    let newest = held
        .last()
        .expect("the log holds a declaration of the kind");
    assert!(
        newest.iter().any(|field| field.key == "laps"),
        "the newest declaration keeps the caller's key: {held:?}"
    );

    // **The declaration in force is the build's keys, then the caller's**: the build's own
    // spelling of the kind wins, and the key a caller added stays after it. Expected from the
    // build's list and the key the case planted, not from anything the boot computed.
    let mut expected: Vec<String> = kinds::shipped_declarations()
        .into_iter()
        .find(|declaration| declaration.name == token)
        .expect("the build ships the kind")
        .fields
        .into_iter()
        .map(|field| field.key)
        .collect();
    expected.push("laps".to_string());
    let held_keys: Vec<String> = newest.iter().map(|field| field.key.clone()).collect();
    assert_eq!(
        held_keys, expected,
        "the declaration in force holds the build's keys and then the caller's"
    );
    let events = jojobot_adapters::testing::claims_events(booted.store.pool()).await;

    // **And a real second boot appends nothing**, counted from the log itself: the
    // declarations of every name the log holds are the same events as before it.
    let declared = |events: &[jojobot_domain::log::Event<ClaimEvent>]| -> Vec<String> {
        events
            .iter()
            .filter_map(|event| match &event.payload {
                ClaimEvent::TypeDeclared { declaration, .. } => {
                    Some(format!("{}: {:?}", declaration.name, declaration.fields))
                }
                _ => None,
            })
            .collect()
    };
    let before = declared(&events);
    let mut store = booted.store;
    store.stop().await;
    let again = jojobot::wiring::boot_store(&path, port, Clock::Real)
        .await
        .expect("the second boot stands");
    let after = declared(&jojobot_adapters::testing::claims_events(again.store.pool()).await);
    assert_eq!(
        before, after,
        "the second boot appended or changed a declaration"
    );
    let mut store = again.store;
    store.stop().await;
    drop(scratch);
}
