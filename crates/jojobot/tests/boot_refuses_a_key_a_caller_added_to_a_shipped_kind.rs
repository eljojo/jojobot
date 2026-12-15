//! **A boot refuses a key a caller took over under a name the build ships, and names it.**
//! The log holds no owner per key, so the takeover has nowhere to live once the type table
//! goes: a boot that dropped it would lose it without a word. A key the software shipped
//! and this build does not is the build's to drop, and the boot goes on.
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

/// A store as an older release left it: a shipped kind `role` with one extra key row
/// of the origin the case names. The scratch directory and the port it booted on.
async fn a_store_with_an_extra_key(
    name: &str,
    origin: Origin,
) -> (Scratch, std::path::PathBuf, u16) {
    let path = jojobot_adapters::testing::scratch_path(name);
    std::fs::create_dir_all(&path).expect("a scratch directory");
    let scratch = Scratch(path.clone());
    let port = free_port();
    let mut seeding = Dolt::start(&path, port).await.expect("the store comes up");
    migrate::run(seeding.pool()).await.expect("the schema");
    // The log is begun before the rows land: a fresh log refuses a store that holds rows.
    jojobot_adapters::testing::begin_fresh_log(seeding.pool()).await;
    jojobot_adapters::testing::legacy::seed_declaration_rows(
        seeding.pool(),
        "role",
        origin,
        &[Field::new("laps", ValueType::Number)],
    )
    .await
    .expect("the extra key lands, as an older release left it");
    jojobot_adapters::testing::legacy::seed_kind_in_log(seeding.pool(), "role", Origin::Shipped)
        .await
        .expect("the preceding release kind event");
    seeding.stop().await;
    (scratch, path, port)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_boot_refuses_a_key_a_caller_added_to_a_shipped_kind_and_names_it() {
    let (scratch, path, port) =
        a_store_with_an_extra_key("jojobot-boot-caller-kind-key", Origin::Declared).await;
    let refused = match jojobot::wiring::boot_store(&path, port, Clock::Real).await {
        Ok(_) => panic!("the boot stood over a caller's key it cannot keep"),
        Err(e) => format!("{e:#}"),
    };
    assert!(
        refused.contains("role.laps"),
        "the refusal names the key: {refused}"
    );
    drop(scratch);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_boot_drops_a_key_the_build_stopped_shipping() {
    let (scratch, path, port) =
        a_store_with_an_extra_key("jojobot-boot-retired-kind-key", Origin::Shipped).await;
    let booted = jojobot::wiring::boot_store(&path, port, Clock::Real)
        .await
        .expect("the boot stands");
    let newest = claims_events(booted.store.pool())
        .await
        .into_iter()
        .filter_map(|event| match event.payload {
            ClaimEvent::TypeDeclared { declaration, .. } if declaration.name == "role" => {
                Some(declaration.fields)
            }
            _ => None,
        })
        .next_back();
    // Expected from the build's list, not from anything the boot computed.
    let expected: Vec<String> = kinds::shipped_declarations()
        .into_iter()
        .find(|declaration| declaration.name == "role")
        .expect("the build ships the kind")
        .fields
        .into_iter()
        .map(|field| field.key)
        .collect();
    let held: Vec<String> = newest
        .expect("the log holds a declaration of the kind")
        .into_iter()
        .map(|field| field.key)
        .collect();
    assert_eq!(
        held, expected,
        "the declaration in force is the build's keys alone"
    );
    let mut store = booted.store;
    store.stop().await;
    drop(scratch);
}
