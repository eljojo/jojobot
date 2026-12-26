//! **A server acting out a day continues after a claim that only the log holds.**
//!
//! **A test binary of its own.** `boot_store` seeds the process-wide kind set on
//! success, and a case running beside this one would see it already loaded.

use jojobot_adapters::dolt::Dolt;
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::testing::free_port;
use jojobot_domain::clock::Clock;
use jojobot_domain::testing::*;

use jojobot_adapters::testing::Scratch;

fn day() -> jiff::civil::Date {
    jiff::civil::date(2026, 6, 1)
}

#[tokio::test]
async fn a_stated_clock_continues_after_a_claim_only_the_log_holds() {
    use jojobot_domain::memory::{EntityId, NewEntity};

    let path = jojobot_adapters::testing::scratch_path("jojobot-log-clock");
    std::fs::create_dir_all(&path).expect("a scratch directory");
    let _scratch = Scratch(path.clone());
    let port = free_port();
    let mut server = Dolt::start(&path, port).await.expect("the seeding store");
    migrate::run(server.pool()).await.expect("the schema");
    let world = jojobot_adapters::testing::TestStore::open(server.pool()).await;
    let late = "2099-06-02T12:00:00.5Z".parse().expect("a later instant");
    let writes = world.at(Clock::stating(day()).continuing_after(Some(late)));
    let subject = EntityId("thing:sigma".into());
    writes
        .add_entity(NewEntity::new(subject.clone(), "Sigma", "fixture"))
        .await
        .expect("the thing")
        .written()
        .expect("no collision");
    let fact = writes
        .capture(build_new_fact(subject, "marmalade", day()))
        .await
        .expect("the claim")
        .written()
        .expect("not blocked");
    let stamp = fact.inserted_at.expect("the emitted claim has a stamp");
    assert!(stamp >= late);
    world.writer().drain().await;
    drop((world, writes));
    server.stop().await;

    let booted = jojobot::wiring::boot_store(&path, port, Clock::stating(day()))
        .await
        .expect("the boot");
    let now = booted.clock.now();
    let mut store = booted.store;
    store.stop().await;
    assert!(
        now > stamp && now.duration_since(stamp).as_secs() < 600,
        "boot clock {now} must continue just after log-only claim {stamp}"
    );
}
