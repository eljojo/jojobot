//! The deployed-store cases that require CI's fixture.
//! Narrow and targeted planning share this rule; boundary and report keep every case.

/// A case needs the fixture when it lives in one of the upgrade gate's fixture modules.
pub fn requires_fixture(name: &str) -> bool {
    name.starts_with("deaths::") || name.starts_with("fixture::")
}

/// The start measures that restore the grown store, which a targeted run does not build.
const GROWN_STORE_CASES: [&str; 6] = [
    "a_boot_after_a_crash_loads_the_snapshot_the_stop_left",
    "a_boot_with_a_stale_snapshot_loads_it_and_replays_the_tail",
    "a_boot_with_a_warm_snapshot_loads_it",
    "a_boot_with_an_invalidated_snapshot_replays_the_log",
    "a_boot_with_no_snapshot_replays_the_log",
    "an_orderly_stop_publishes_a_snapshot_the_next_boot_loads",
];

pub fn requires_grown_store(name: &str) -> bool {
    GROWN_STORE_CASES.contains(&name)
}
