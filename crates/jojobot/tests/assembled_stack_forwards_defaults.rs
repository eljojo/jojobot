//! **What the build supplies is served by a booted store.** The production boot,
//! `wiring::boot_store`, fills the claims State with the records and the field defaults
//! this build ships, and `Booted::reads` answers from it. This boots a real store and
//! asks for them: a supplied record's own field, the default a shipped bot carries under a
//! key, and which of a write's values are those defaults.
//!
//! **A test binary of its own, because `boot_store` seeds a process-wide kind set and
//! refuses a second call.**

use std::collections::BTreeMap;

use jojobot_adapters::testing::{Scratch, free_port};
use jojobot_domain::clock::Clock;
use jojobot_domain::memory::EntityId;

fn fields(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect()
}

#[tokio::test]
async fn a_booted_store_serves_what_the_build_supplies() {
    let path = jojobot_adapters::testing::scratch_path("jojobot-assembled-forwards");
    std::fs::create_dir_all(&path).expect("a scratch directory");
    let scratch = Scratch(path.clone());
    let booted = jojobot::wiring::boot_store(&path, free_port(), Clock::Real)
        .await
        .expect("the boot stands");
    let reads = booted.reads.clone();

    // A supplied record's own field is served by `fields`.
    let loops = reads
        .fields(&EntityId("view:loops".into()))
        .await
        .expect("the reads answer");
    assert_eq!(
        loops.get("selects").map(String::as_str),
        Some("rhythm"),
        "a supplied record's own field is served: {loops:?}"
    );

    // The default a shipped bot carries under a key is served, and a value equal to it is
    // the one `echoed_defaults` names; a value that differs is not. The second half is
    // what makes the first a measurement rather than "names everything".
    let defrag = EntityId(jojobot_mcp::seed::DEFRAG_BOT.to_string());
    let served = reads
        .fields(&defrag)
        .await
        .expect("the reads answer")
        .get("one_liner")
        .cloned()
        .expect("the shipped bot has a default under one_liner");
    assert_eq!(
        reads
            .echoed_defaults(&defrag, &fields(&[("one_liner", served.as_str())]))
            .await
            .expect("the reads answer"),
        vec!["one_liner".to_string()],
        "a value equal to a shipped default is named"
    );
    assert!(
        reads
            .echoed_defaults(&defrag, &fields(&[("one_liner", "something else")]))
            .await
            .expect("the reads answer")
            .is_empty(),
        "a value that is not today's default is never named"
    );
    assert_eq!(
        reads
            .echoed_defaults(
                &EntityId("view:loops".into()),
                &fields(&[("selects", "rhythm")]),
            )
            .await
            .expect("the reads answer"),
        vec!["selects".to_string()],
        "a shipped record's own field is named the same way"
    );

    let mut store = booted.store;
    store.stop().await;
    drop(scratch);
}
