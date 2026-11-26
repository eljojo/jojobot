//! **A process may provision two stores.** `wiring::open_provisioned` used to seed
//! a process-wide kind set and refuse a second provision, because a second store
//! would take over the first one's vocabulary. A store now asks its own kinds at
//! admission, and a process only interns the kinds a store declares, so a second
//! provision in one process is allowed and each store answers its own reads.
//!
//! **A test binary of its own**, as `unseeded_boot_order.rs` is: it needs two
//! provisions in one process and shares a binary with nothing else that calls
//! `open_provisioned`.

use jojobot_adapters::dolt::Dolt;
use jojobot_adapters::dolt::memory::DoltMemory;
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::testing::free_port;
use jojobot_domain::memory::owned::Provisions;

use jojobot_adapters::testing::Scratch;

async fn a_real_store(name: &str) -> (Scratch, Dolt, DoltMemory) {
    let path = jojobot_adapters::testing::scratch_path(&format!("jojobot-single-store-{name}"));
    std::fs::create_dir_all(&path).expect("a scratch directory");
    let scratch = Scratch(path.clone());
    let server = Dolt::start(&path, free_port())
        .await
        .expect("the store comes up");
    migrate::run(server.pool()).await.expect("the schema");
    let bare = DoltMemory::open(server.pool().clone());
    (scratch, server, bare)
}

/// **A second provision in the same process succeeds, and each store answers its own
/// reads.**
#[tokio::test]
async fn a_second_provision_in_the_same_process_is_allowed() {
    let (scratch_a, mut server_a, bare_a) = a_real_store("a").await;
    let held_a = jojobot_adapters::dolt::memory::kind_table_rows(server_a.pool()).await;
    jojobot::wiring::open_provisioned(&bare_a, Provisions::new(vec![]), &held_a)
        .await
        .expect("the first provision in a process succeeds");
    let state_a =
        jojobot_adapters::testing::TestStore::knowing(server_a.pool(), Provisions::new(vec![]))
            .await;
    state_a
        .reads
        .list_entities(None)
        .await
        .expect("the first store answers reads");

    let (scratch_b, mut server_b, bare_b) = a_real_store("b").await;
    let held_b = jojobot_adapters::dolt::memory::kind_table_rows(server_b.pool()).await;
    jojobot::wiring::open_provisioned(&bare_b, Provisions::new(vec![]), &held_b)
        .await
        .expect("a second store provisioned in the same process succeeds");
    let state_b =
        jojobot_adapters::testing::TestStore::knowing(server_b.pool(), Provisions::new(vec![]))
            .await;
    state_b
        .reads
        .list_entities(None)
        .await
        .expect("the second store answers reads");

    server_a.stop().await;
    server_b.stop().await;
    drop(scratch_a);
    drop(scratch_b);
}
