//! **The boot names the records a store already holds over the ceiling.**
//!
//! The write refusal keeps a new record from exceeding one answer, and nothing
//! finds the ones production already holds. At boot the corpus is scanned once,
//! and each record is measured with the function the write refusal uses. This
//! is the same case on both stores: one record seeded over the ceiling is named
//! with its address, a store holding none reports none, and the measure is the
//! refusal's own.

use jiff::civil::date;
use jojobot_adapters::dolt::Dolt;
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::testing::{free_port, migrated_database, start_unhurried};
use jojobot_domain::memory::{EntityId, FactPatch, FactStatus, Guarded, NewEntity, NewFact};
use jojobot_domain::text::ANSWER_CEILING;
use jojobot_mcp::memory::claim_room::stored_records_over_the_ceiling;

#[path = "support/log_stack.rs"]
mod log_stack;

/// Text of exactly `len` characters.
fn text(len: usize) -> String {
    "kiln "
        .repeat(len / 5 + 1)
        .chars()
        .take(len)
        .collect::<String>()
        + "k"
}

/// A thing with one ordinary record, and a second thing with one record written
/// straight into the store (the only way left to make one) over the ceiling.
/// Returns the address of the big record and the handle of its thing.
async fn seeded_with_one_over(memory: &jojobot_domain::log::claims::Writes) -> (String, String) {
    let today = date(2026, 10, 1);
    for (handle, name) in [
        ("thing:jukebox", "Ordinary Spot"),
        ("thing:teapot", "Heavy Spot"),
    ] {
        let id = EntityId(handle.to_string());
        let added = memory
            .add_entity(NewEntity::new(id, name.to_string(), "user-named"))
            .await;
        assert!(matches!(added, Ok(Guarded::Written(_))), "{added:?}");
    }
    let small = NewFact::about(EntityId("thing:jukebox".to_string()), "a short note", today);
    assert!(matches!(
        memory.capture(small).await,
        Ok(Guarded::Written(_))
    ));
    let mut big = NewFact::about(
        EntityId("thing:teapot".to_string()),
        "written before the guard",
        today,
    );
    big.details = Some(text(ANSWER_CEILING + 2_000));
    let Ok(Guarded::Written(big)) = memory.capture(big).await else {
        panic!("a record straight into the store lands");
    };
    (big.address().to_string(), "thing:teapot".to_string())
}

/// The case, over any store: the boot's pass names the one big record, and says
/// nothing of the ordinary one.
async fn the_scan_names_exactly_the_record_over_the_ceiling(
    memory: &jojobot_domain::log::claims::Reads,
    writer: &jojobot_domain::log::claims::Writes,
) {
    let (address, thing) = seeded_with_one_over(writer).await;
    let scan = memory.scan().expect("the store scans");
    let found = stored_records_over_the_ceiling(&scan, jiff::Timestamp::now());
    assert_eq!(
        found
            .over
            .iter()
            .map(|o| o.address.as_str())
            .collect::<Vec<_>>(),
        [address.as_str()],
        "exactly the big record is named: {found:?}"
    );
    assert_eq!(found.over[0].thing, thing, "{found:?}");
    assert!(found.things_over.is_empty(), "{found:?}");
    assert!(
        found.measured >= 2,
        "every record was measured, the ordinary one too: {found:?}"
    );
}

/// The pair: a store holding none reports none, and says it measured.
async fn a_store_holding_none_reports_none(
    memory: &jojobot_domain::log::claims::Reads,
    writer: &jojobot_domain::log::claims::Writes,
) {
    let today = date(2026, 10, 1);
    let id = EntityId("thing:jukebox".to_string());
    let added = writer
        .add_entity(NewEntity::new(
            id.clone(),
            "Ordinary Spot".to_string(),
            "user-named",
        ))
        .await;
    assert!(matches!(added, Ok(Guarded::Written(_))), "{added:?}");
    for i in 0..3 {
        let note = NewFact::about(id.clone(), format!("a short note {i}"), today);
        assert!(matches!(
            writer.capture(note).await,
            Ok(Guarded::Written(_))
        ));
    }
    let scan = memory.scan().expect("the store scans");
    let found = stored_records_over_the_ceiling(&scan, jiff::Timestamp::now());
    assert!(found.over.is_empty(), "{found:?}");
    assert!(found.things_over.is_empty(), "{found:?}");
    assert!(
        found.measured >= 3,
        "the zero is a measurement and not a scan that read nothing: {found:?}"
    );
}

#[tokio::test]
async fn over_the_log_the_scan_names_exactly_the_record_over_the_ceiling() {
    let opened = log_stack::LogStack::open(jojobot_domain::clock::Clock::default(), None).await;
    the_scan_names_exactly_the_record_over_the_ceiling(
        &opened.harness.reads,
        &opened.harness.writes,
    )
    .await;
}

#[tokio::test]
async fn the_scan_names_only_the_active_record_over_the_ceiling() {
    let opened = log_stack::LogStack::open(jojobot_domain::clock::Clock::default(), None).await;
    let (writes, memory) = (opened.harness.writes.clone(), opened.harness.reads.clone());
    let (active, thing) = seeded_with_one_over(&writes).await;
    let subject = EntityId(thing);
    let mut old = NewFact::about(subject.clone(), "an old note", date(2026, 10, 1));
    old.details = Some(text(ANSWER_CEILING + 2_000));
    let Guarded::Written(old) = writes.capture(old).await.expect("the record lands") else {
        panic!("the direct store accepts the old record");
    };
    let archived = writes
        .update_fact(
            &old.address(),
            FactPatch {
                status: Some(FactStatus::Archived),
                ..Default::default()
            },
            &subject,
        )
        .await
        .expect("the record archives");
    assert!(matches!(archived, Guarded::Written(_)), "{archived:?}");
    let scan = memory.scan().expect("the store scans");
    assert!(
        scan.iter()
            .flat_map(|doc| &doc.facts)
            .any(|fact| { fact.address() == old.address() && fact.status == FactStatus::Archived })
    );
    let found = stored_records_over_the_ceiling(&scan, jiff::Timestamp::now());
    assert_eq!(
        found
            .over
            .iter()
            .map(|over| over.address.as_str())
            .collect::<Vec<_>>(),
        [active.as_str()],
        "{found:?}"
    );
    assert_eq!(
        found.measured,
        scan.iter().map(|doc| doc.facts.len()).sum::<usize>() - 1
    );
}

#[tokio::test]
async fn over_the_log_a_store_holding_none_reports_none() {
    let opened = log_stack::LogStack::open(jojobot_domain::clock::Clock::default(), None).await;
    a_store_holding_none_reports_none(&opened.harness.reads, &opened.harness.writes).await;
}

/// A real store of this case's own, migrated and seeded with the kinds.
async fn a_real_store(
    label: &str,
) -> (
    Dolt,
    jojobot_adapters::served_state::ServedState,
    std::path::PathBuf,
) {
    let dir = jojobot_adapters::testing::scratch_path(&format!("jojobot-stored-over-{label}"));
    std::fs::create_dir_all(&dir).expect("a scratch directory");
    let store = start_unhurried(&dir, free_port())
        .await
        .expect("the store comes up");
    let pool = migrated_database(&store, label)
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    let writer = jojobot_adapters::testing::TestStore::open(&pool)
        .await
        .into_folded();
    (store, writer, dir)
}

#[tokio::test]
async fn over_the_real_store_the_scan_names_exactly_the_record_over_the_ceiling() {
    let (mut store, writer, dir) = a_real_store("names").await;
    let rail = writer.writer();
    let writes = jojobot_domain::log::claims::Writes::over_log(
        rail.family_port(),
        jojobot_domain::clock::Clock::Real,
    )
    .serialised_by(rail.serial());
    the_scan_names_exactly_the_record_over_the_ceiling(&writer.reads(), &writes).await;
    store.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn over_the_real_store_a_store_holding_none_reports_none() {
    let (mut store, writer, dir) = a_real_store("none").await;
    let rail = writer.writer();
    let writes = jojobot_domain::log::claims::Writes::over_log(
        rail.family_port(),
        jojobot_domain::clock::Clock::Real,
    )
    .serialised_by(rail.serial());
    a_store_holding_none_reports_none(&writer.reads(), &writes).await;
    store.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// The boot's log, kept for the case to read.
#[derive(Clone, Default)]
struct Kept(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

impl std::io::Write for Kept {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().expect("log buffer").extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Kept {
    type Writer = Kept;
    fn make_writer(&'a self) -> Kept {
        self.clone()
    }
}

/// A thing with `records` long records, which fit it when they are written, and
/// then `keys` keys of its own, each of `key_len` characters.
async fn a_thing_that_grew(
    memory: &jojobot_domain::log::claims::Writes,
    handle: &str,
    records: usize,
    keys: usize,
    key_len: usize,
) {
    let today = date(2026, 10, 1);
    let id = EntityId(handle.to_string());
    let name = handle.trim_start_matches("thing:").to_string();
    let added = memory
        .add_entity(NewEntity::new(id.clone(), name, "user-named"))
        .await;
    assert!(matches!(added, Ok(Guarded::Written(_))), "{added:?}");
    for i in 0..records {
        let mut long = NewFact::about(id.clone(), format!("a long note {i}"), today);
        long.details = Some(text(ANSWER_CEILING * 6 / 10));
        assert!(matches!(
            memory.capture(long).await,
            Ok(Guarded::Written(_))
        ));
    }
    for i in 0..keys {
        let note = NewFact::about(id.clone(), format!("sets key {i}"), today);
        let Ok(Guarded::Written(note)) = memory.capture(note).await else {
            panic!("the record that takes the key lands");
        };
        let key = format!("note_{i}");
        let set = memory
            .update_fact(
                &note.address(),
                FactPatch {
                    fields: [(key.clone(), text(key_len))].into(),
                    sets: [key].into(),
                    ..Default::default()
                },
                &id,
            )
            .await;
        assert!(matches!(set, Ok(Guarded::Written(_))), "{set:?}");
    }
}

/// **A start says once that records no longer fit, and names the things with the
/// most of them.** A thing whose own keys do not fit at all keeps its warning.
/// The other cases of this binary call the measure and not the boot, so no thread
/// without a subscriber reaches the report's log lines first.
#[tokio::test]
async fn a_boot_says_once_that_stored_records_no_longer_fit() {
    let dir = jojobot_adapters::testing::scratch_path("jojobot-stored-over-boot");
    std::fs::create_dir_all(&dir).expect("a scratch directory");
    let scratch = jojobot_adapters::testing::Scratch(dir.clone());
    let port = free_port();
    let mut prior = Dolt::start(&dir, port).await.expect("the store comes up");
    migrate::run(prior.pool()).await.expect("the schema");
    let world = jojobot_adapters::testing::TestStore::open(prior.pool()).await;
    // The order made, which is also the order of the handles, is not the order of
    // the counts.
    for (handle, records) in [
        ("thing:alpha", 1),
        ("thing:epsilon", 4),
        ("thing:gamma", 2),
        ("thing:omega", 3),
    ] {
        a_thing_that_grew(&world.writes, handle, records, 8, ANSWER_CEILING / 16).await;
    }
    a_thing_that_grew(&world.writes, "thing:jukebox", 0, 16, ANSWER_CEILING / 12).await;
    world.writer().drain().await;
    drop(world);
    prior.stop().await;

    let kept = Kept::default();
    let guard = tracing::subscriber::set_default(jojobot::logging::logging(
        kept.clone(),
        false,
        jojobot::logging::filter_for(None),
    ));
    let booted = jojobot::wiring::boot_store(&dir, port, jojobot_domain::clock::Clock::Real)
        .await
        .expect("the boot stands");
    drop(guard);
    let log = String::from_utf8(kept.0.lock().expect("log buffer").clone()).expect("utf8");

    let naming = |thing: &str| -> Vec<&str> { log.lines().filter(|l| l.contains(thing)).collect() };
    let lines = naming("thing:epsilon");
    assert_eq!(lines.len(), 1, "one line for all the records: {lines:#?}");
    let line = lines[0];
    for named in ["INFO", "records=10", "things=4"] {
        assert!(line.contains(named), "{named} in {line}");
    }
    let at = |thing: &str| {
        line.find(thing)
            .unwrap_or_else(|| panic!("{thing} in {line}"))
    };
    assert!(
        at("thing:epsilon") < at("thing:omega") && at("thing:omega") < at("thing:gamma"),
        "the most first: {line}"
    );
    assert!(naming("thing:alpha").is_empty(), "three things: {log}");
    let heavy = naming("thing:jukebox");
    assert_eq!(heavy.len(), 1, "{heavy:#?}");
    assert!(heavy[0].contains("WARN"), "{heavy:#?}");

    let mut store = booted.store;
    store.stop().await;
    drop(scratch);
}
