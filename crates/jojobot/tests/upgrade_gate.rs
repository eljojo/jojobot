//! Upgrade the one store the last deployed release wrote, supplied by CI.
//! No SQL dump is committed; a cache miss records the deployed tag again.
#![cfg(not(jojobot_sandbox))]
use jojobot_adapters::dolt::Dolt;
use jojobot_adapters::testing::{Scratch, free_port, split_sql_statements};
use jojobot_exercise::surface::Surface;
use serde_json::json;
use std::process::Stdio;
use std::time::Duration;
#[path = "upgrade_gate/deaths.rs"]
mod deaths;
#[path = "upgrade_gate/oracle.rs"]
mod oracle;
#[path = "upgrade_gate/recorded_r1.rs"]
mod recorded_r1;
#[path = "upgrade_gate/runs_in_moment_order.rs"]
mod runs_in_moment_order;
mod support;

fn fixture_dir() -> String {
    let path = std::env::var("UPGRADE_FIXTURE_DIR").expect(
        "CI must supply UPGRADE_FIXTURE_DIR from the last deployed tag; this case cannot run on a \
         dev host, so push the branch and read the CI run",
    );
    let path = std::path::PathBuf::from(path);
    let path = if path.is_absolute() {
        path
    } else {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(path)
    };
    let tag = std::fs::read_to_string(path.join("tag.txt")).expect("the deployed tag is recorded");
    eprintln!("upgrade gate source: {} at {}", tag.trim(), path.display());
    path.to_str().expect("the fixture path is UTF-8").into()
}

#[tokio::test]
async fn the_current_binary_boots_on_the_last_deployed_store() {
    boots_on_a_store_filled_by(&fixture_dir(), "last-deployed").await;
}
/// **The boot the next release really makes, and what it serves**: the recording
/// keeps the log and the snapshot the last deployed build left, with the restore's
/// seeds appended after them, so the head loads them, imports nothing and serves.
/// Every other case restores a store the claims import has not read, which is the
/// store those cases were written for; this one boots over what production has. The
/// boot is held to the gate's account of itself (no unexpected warning, no error, a
/// storage check that ran and found nothing), and every value the old store held is
/// read back through the served surface, as the headline cases read them.
#[tokio::test]
async fn the_current_binary_boots_quiet_over_the_recording_with_its_log_and_snapshot() {
    let Restored {
        scratch,
        state_dir,
        store_port,
        git_ref,
        held_before,
        ..
    } = restore_a_fixture(&fixture_dir(), "log-and-snapshot").await;
    let logged = read_the_ledger_the_log_holds(&state_dir, store_port, &git_ref).await;
    let booted = boot_current(&state_dir, store_port, &git_ref).await;
    let surface = Surface::connect(&format!("http://127.0.0.1:{}/mcp", booted.http_port))
        .await
        .expect("connecting to the current binary");
    assert_every_thing_holds_what_it_held(&surface, &git_ref, &held_before).await;
    surface.finish().await;
    booted.stop().await;
    assert_the_log_alone_answers_the_old_ledger(&state_dir, store_port, &git_ref, &logged).await;
    drop(scratch);
}
#[tokio::test]
async fn the_last_deployed_store_recorded_six_hours_earlier_reads_back() {
    boots_on_a_store_recorded_earlier(&fixture_dir(), "last-deployed-aged-hours", 6).await;
}
#[tokio::test]
async fn the_last_deployed_store_recorded_three_days_earlier_reads_back() {
    boots_on_a_store_recorded_earlier(&fixture_dir(), "last-deployed-aged-days", 72).await;
}

type Link = (String, String, i64, String);
const WARNING_THE_GATE_CAUSES: &str = "AUTH DISABLED";
const FOLD_HOLDER: &str = "person:upgrade-fixture-person";

const SUPPLIED_CHILD: &str = "thing:kettle";

struct Restored {
    /// Removes the directory when the case is done.
    scratch: Scratch,
    state_dir: std::path::PathBuf,
    store_port: u16,
    git_ref: String,
    /// What every thing held in the old store, as `(handle, key, value)`, read
    /// before the current binary touched it.
    held_before: Vec<(String, String, String)>,
    /// Every entity handle the recorded log holds, archived and folded ones
    /// included, read before the current binary touched it.
    handles: Vec<String>,
    /// **The key of the recorded holder run, when the recording build kept one.**
    /// A build that keys its runs stores only the hash of a key, so the gate sets
    /// that hash to the hash of a key of its own and holds the key here. The gate
    /// supports no recording from a build that began runs without keys.
    holder_key: Option<String>,
}

/// The two teaching marks every restore seeds, as `(sid, taught_at)`.
const TEACHING_MARKS: [(&str, &str); 2] = [
    ("alpha", "2026-03-01T09:00:00Z"),
    ("beta", "2026-03-01T08:00:00.25Z"),
];

/// **Whether the restored store's event log already holds a batch.** A recording
/// with no log table at all holds none; the restore refuses such a recording.
async fn the_restored_log_holds_a_batch(pool: &sqlx::MySqlPool) -> bool {
    let table: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM information_schema.tables \
         WHERE table_schema = DATABASE() AND table_name = 'event_log'",
    )
    .fetch_one(pool)
    .await
    .expect("the tables of the old store read");
    if table == 0 {
        return false;
    }
    let batches: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM event_log")
        .fetch_one(pool)
        .await
        .expect("the event log of the old store counts");
    batches > 0
}

/// **The log as the recorded store has it: before snapshots had a table.** The recording is
/// older than the head's schema, and the head's boot is what migrates it, so this seeding must
/// not read or write a snapshot table that the recording does not hold yet.
struct BeforeSnapshots(jojobot_adapters::writer_log::WriterLog);

#[async_trait::async_trait]
impl jojobot_domain::log::LogStore for BeforeSnapshots {
    async fn validity(
        &self,
    ) -> Result<jojobot_domain::log::Validity, jojobot_domain::log::LogError> {
        self.0.validity().await
    }

    async fn append(
        &self,
        expected_head: jojobot_domain::log::Position,
        batch: &jojobot_domain::log::SealedBatch,
    ) -> Result<jojobot_domain::log::Append, jojobot_domain::log::LogError> {
        self.0.append(expected_head, batch).await
    }

    async fn read_from(
        &self,
        position: jojobot_domain::log::Position,
        bound: usize,
    ) -> Result<Vec<jojobot_domain::log::SealedBatch>, jojobot_domain::log::LogError> {
        self.0.read_from(position, bound).await
    }

    async fn load_snapshot(
        &self,
    ) -> Result<Option<jojobot_domain::log::ValidatedSnapshot>, jojobot_domain::log::LogError> {
        Ok(None)
    }

    async fn store_snapshot(
        &self,
        _snapshot: &jojobot_domain::log::ValidatedSnapshot,
    ) -> Result<(), jojobot_domain::log::LogError> {
        Ok(())
    }
}

/// Seed the legacy rows explicitly beside the log, as the recorded release
/// wrote them. The current ledger no longer keeps that retired representation.
async fn seed_the_teaching_marks_through_the_log(
    pool: &sqlx::MySqlPool,
) -> jojobot_adapters::teaching_log::LoggedTeachings {
    use jojobot_adapters::teaching_log::LoggedTeachings;
    use jojobot_adapters::{writer::Writer, writer_log::WriterLog};
    use jojobot_domain::teaching::Teachings;
    let log = std::sync::Arc::new(BeforeSnapshots(
        WriterLog::open(pool.clone(), Writer::default())
            .await
            .expect("the event log opens"),
    ));
    let rows = jojobot_adapters::teaching_log::import_marks(pool)
        .await
        .expect("the teaching rows read back");
    let ledger = LoggedTeachings::open(log, &rows)
        .await
        .expect("the teaching ledger opens over the recording");
    for (sid, taught_at) in TEACHING_MARKS {
        let landed = ledger
            .first_contact(
                &jojobot_domain::session::Sid(sid.to_string()),
                "claims",
                taught_at.parse().expect("a mark time parses"),
            )
            .await
            .expect("the teaching mark lands through the log");
        assert!(landed, "the recording already holds a mark for {sid}");
        sqlx::query(
            "INSERT INTO session_teaching (sid, domain, taught_at) VALUES (?, 'claims', ?)",
        )
        .bind(sid)
        .bind(taught_at)
        .execute(pool)
        .await
        .expect("seed the retired rows");
    }
    ledger
}

struct Booted {
    child: tokio::process::Child,
    /// The directory the store under this binary keeps its files in.
    state_dir: std::path::PathBuf,
    http_port: u16,
    /// Every line the binary logged up to its serving line.
    log: Vec<String>,
}

impl Booted {
    /// Stop it, and wait until the store's own lock is released: the dump that
    /// follows needs the directory to itself.
    async fn stop(mut self) {
        let _ = self.child.start_kill();
        let _ = self.child.wait().await;
        wait_for_the_store_lock_to_release(&self.state_dir).await;
    }
}

/// **A fixture directory, restored into a store of this case's own.**
async fn restore_a_fixture(fixture_dir: &str, label: &str) -> Restored {
    restore_a_fixture_recorded_earlier(fixture_dir, label, 0).await
}

/// **Every moment a store holds, moved back by `hours`**, as if the recording had
/// been made that much earlier. The gate runs on the day it runs, so the age of
/// a recording is whatever the calendar makes it; this makes the age a thing a
/// case chooses. It reads every text column of every table and ages the event
/// log through its own path. The epoch is the store's own "no moment" and stays
/// where it is.
async fn age_the_recording(pool: &sqlx::MySqlPool, hours: i64) {
    if hours == 0 {
        return;
    }
    let columns: Vec<(String, String)> = sqlx::query_as(
        "SELECT CAST(table_name AS CHAR), CAST(column_name AS CHAR)
         FROM information_schema.columns
         WHERE table_schema = DATABASE() AND data_type IN ('varchar', 'text', 'char', 'longtext')",
    )
    .fetch_all(pool)
    .await
    .expect("the store's columns read");
    for (table, column) in columns {
        let held: Vec<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT DISTINCT `{column}` FROM `{table}` WHERE `{column}` LIKE '____-__-__T%Z'"
        )))
        .fetch_all(pool)
        .await
        .unwrap_or_else(|e| panic!("reading the moments in {table}.{column}: {e}"));
        let mut moments: Vec<(jiff::Timestamp, String)> = held
            .into_iter()
            .filter_map(|text| text.parse().ok().map(|moment| (moment, text)))
            .filter(|(moment, _)| *moment > jiff::Timestamp::UNIX_EPOCH)
            .collect();
        // The moments furthest from where they are going first, so a moved moment
        // never lands on one still to move.
        moments.sort();
        if hours < 0 {
            moments.reverse();
        }
        for (moment, text) in moments {
            let moved = moment
                .checked_sub(jiff::SignedDuration::from_hours(hours))
                .expect("an aged moment is in range")
                .to_string();
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "UPDATE `{table}` SET `{column}` = ? WHERE `{column}` = ?"
            )))
            .bind(moved)
            .bind(text)
            .execute(pool)
            .await
            .unwrap_or_else(|e| panic!("aging a moment in {table}.{column}: {e}"));
        }
    }
    age_the_event_log(pool, hours).await;
}

/// **One claims-family event, every moment in it moved back by `earlier`**, or
/// `None` for an event of another family. A moment is a text of the form the
/// store's columns hold, a full date and time ending in `Z`, which is what the
/// column loop above moves; the epoch is the store's "no moment" and stays. The
/// event is read as plain JSON so that a moment inside any payload moves, and it
/// must still decode as the claims family's event afterwards.
fn aged_claim_member(member: &[u8], earlier: jiff::SignedDuration) -> Option<Vec<u8>> {
    use jojobot_adapters::claims_log::codec;
    codec::decode_own(member).unwrap_or_else(|e| {
        panic!("the ageing cannot decode a claims event of the recording's log: {e}")
    })?;
    fn move_moments(value: &mut serde_json::Value, earlier: jiff::SignedDuration) {
        match value {
            serde_json::Value::String(text) => {
                let shaped = text.len() > 11
                    && text.ends_with('Z')
                    && text.as_bytes().get(10) == Some(&b'T');
                if let Some(moment) = shaped
                    .then(|| text.parse::<jiff::Timestamp>().ok())
                    .flatten()
                    .filter(|moment| *moment > jiff::Timestamp::UNIX_EPOCH)
                {
                    *text = moment
                        .checked_sub(earlier)
                        .expect("an aged moment is in range")
                        .to_string();
                }
            }
            serde_json::Value::Array(items) => {
                items
                    .iter_mut()
                    .for_each(|item| move_moments(item, earlier));
            }
            serde_json::Value::Object(fields) => {
                fields
                    .values_mut()
                    .for_each(|item| move_moments(item, earlier));
            }
            _ => {}
        }
    }
    let mut value: serde_json::Value =
        serde_json::from_slice(member).expect("a claims event is plain JSON");
    move_moments(&mut value, earlier);
    let aged = serde_json::to_vec(&value).expect("a claims event is plain data");
    codec::decode_own(&aged)
        .unwrap_or_else(|e| panic!("the aged claims event no longer decodes: {e}"))
        .expect("the aged event is still of the claims family");
    Some(aged)
}

#[test]
fn aging_a_claims_event_moves_each_moment_it_carries_and_leaves_the_epoch() {
    use jojobot_adapters::claims_log::codec;
    use jojobot_domain::log::Event;
    use jojobot_domain::log::claims::ClaimEvent;
    let at = |text: &str| Some(text.parse::<jiff::Timestamp>().expect("a moment"));
    let event = Event {
        event_kind: String::new(),
        meaning_version: 0,
        actor: None,
        run: None,
        session_card: None,
        request: None,
        part: None,
        occurred_at: at("2026-11-12T06:00:00Z"),
        written_at: at("2026-11-12T06:00:01Z"),
        imported_source_time: Some(jiff::Timestamp::UNIX_EPOCH),
        payload: ClaimEvent::ImportCompleted { events: 3 },
    };
    let stored = codec::encode(&event);
    let aged = aged_claim_member(&stored, jiff::SignedDuration::from_hours(6))
        .expect("a claims event is aged");
    let read = codec::decode_own(&aged)
        .expect("it decodes")
        .expect("it is a claims event");
    assert_eq!(read.occurred_at, at("2026-11-12T00:00:00Z"));
    assert_eq!(read.written_at, at("2026-11-12T00:00:01Z"));
    assert_eq!(read.imported_source_time, Some(jiff::Timestamp::UNIX_EPOCH));
    assert_eq!(read.payload, event.payload);
    let teaching = jojobot_adapters::teaching_log::codec::encode(
        &jojobot_domain::teaching::events::TeachingEvent::Recorded {
            run: jojobot_domain::teaching::events::RunId("r000001".into()),
            domain: "claims".into(),
            taught_at: "2026-11-12T06:00:00Z".parse().expect("a moment"),
        },
    );
    assert!(
        aged_claim_member(&teaching, jiff::SignedDuration::from_hours(6)).is_none(),
        "an event of another family is not this function's"
    );
}

/// **The event log, aged by the same offset as the rows**, through its own path.
/// The columns above hold text; a batch is a blob, so the loop leaves it alone,
/// and rows and log would then disagree by exactly the ageing, which no build
/// writes. Each batch is read through the log, each member decoded with the
/// teaching family's codec, every moment it carries moved, and the batch sealed
/// again with the header moment moved too, so its checksum is the log's own.
/// A member the codec does not decode, or that it would not write back as it
/// stands, fails the restore and names it: a family that reaches the log
/// cannot be left un-aged without notice.
async fn age_the_event_log(pool: &sqlx::MySqlPool, hours: i64) {
    use jojobot_adapters::teaching_log::codec;
    use jojobot_adapters::{writer::Writer, writer_log::WriterLog};
    use jojobot_domain::log::{Append, LogStore, Position, SealedBatch};
    use jojobot_domain::teaching::events::TeachingEvent;
    let earlier = jiff::SignedDuration::from_hours(hours);
    let move_back = |moment: jiff::Timestamp| {
        moment
            .checked_sub(earlier)
            .expect("an aged moment is in range")
    };
    let log = WriterLog::open(pool.clone(), Writer::default())
        .await
        .expect("the event log opens to be aged");
    // **A snapshot is removed, not aged.** It holds the checksum of the batch it was
    // taken at and the moments of the State it was built from; ageing the batches
    // changes that checksum, so the boot would refuse it and warn. The aged log
    // holds every event the snapshot summarises, so the boot replays it and reads
    // the aged moments. The cases that restore with no ageing keep the snapshot.
    sqlx::query("DELETE FROM event_log WHERE slot LIKE 'snapshot%'")
        .execute(pool)
        .await
        .expect("the recording's snapshot is removed before its log is aged");
    remove_the_snapshot_table_rows(pool).await;
    let batches = log
        .read_from(Position(0), 100_000)
        .await
        .expect("the log reads to be aged");
    let mut aged: Vec<SealedBatch> = Vec::new();
    for batch in &batches {
        let members: Vec<Vec<u8>> = batch
            .members()
            .iter()
            .map(|member| {
                let Some(event) = codec::decode_own(member).unwrap_or_else(|e| {
                    panic!("the ageing cannot decode an event of the recording's log: {e}")
                }) else {
                    // The claims family's events carry moments of their own, which
                    // move with the rest. The ledger family's events: opening the
                    // log imports the old ledger tables, whose moments the column
                    // loop above has already aged, so these carry the aged moments.
                    return aged_claim_member(member, earlier).unwrap_or_else(|| member.clone());
                };
                assert_eq!(
                    &codec::encode(&event),
                    member,
                    "the ageing would drop something an event of the recording's log carries"
                );
                codec::encode(&match event {
                    TeachingEvent::Recorded {
                        run,
                        domain,
                        taught_at,
                    } => TeachingEvent::Recorded {
                        run,
                        domain,
                        taught_at: move_back(taught_at),
                    },
                    cleared @ TeachingEvent::Cleared { .. } => cleared,
                })
            })
            .collect();
        let header = batch.header();
        aged.push(
            SealedBatch::seal(
                header.batch_id.clone(),
                header.expected_previous_position,
                move_back(header.append_time_utc),
                header.representation_version,
                members,
            )
            .expect("an aged batch seals"),
        );
    }
    // **The delete and the owner's read of the tail share one connection.** The raw pool
    // hands each statement to any of its connections, and a connection that did not
    // make the delete can still read the old batches: the tail read then holds the old
    // head, and the first aged append is refused because the log it finds is empty.
    let one = sqlx::mysql::MySqlPoolOptions::new()
        .max_connections(1)
        .connect_with((*pool.connect_options()).clone())
        .await
        .expect("a connection of its own to take the batches out");
    sqlx::query("DELETE FROM event_log WHERE first_position IS NOT NULL")
        .execute(&one)
        .await
        .expect("the old batches are taken out of the log");
    // The store changed beneath the log's owner, so the head it holds is the
    // old one: the owner reads the tail again, as it does after a fence, on the
    // connection that made the delete.
    log.settle(&one)
        .await
        .expect("the log's head is read again after the batches were taken out");
    one.close().await;
    for batch in &aged {
        let landed = match log
            .append(batch.header().expected_previous_position, batch)
            .await
        {
            Ok(landed) => landed,
            Err(error) => {
                // **A refused append says what the log held at that moment**, so a red of this
                // helper carries its own data: the append is refused when the head it was
                // given differs from the owner's, or when a stored batch has this identity
                // with other bytes, and the rows below tell the two apart.
                let rows: Vec<(String, Option<u64>, u64, i64)> = sqlx::query_as(
                    "SELECT slot, first_position, last_position, LENGTH(payload)
                     FROM event_log ORDER BY last_position, slot",
                )
                .fetch_all(pool)
                .await
                .unwrap_or_default();
                let connection: Option<u64> = sqlx::query_scalar("SELECT CONNECTION_ID()")
                    .fetch_one(pool)
                    .await
                    .ok();
                panic!(
                    "an aged batch is appended: {error:?}; batch id {:?}, expected previous \
                     {:?}, range {:?}, of {} aged batches; the log held {rows:?} as connection \
                     {connection:?} reads it",
                    batch.header().batch_id,
                    batch.header().expected_previous_position,
                    batch.range(),
                    aged.len(),
                );
            }
        };
        assert!(
            matches!(landed, Append::Committed(_)),
            "an aged batch did not commit: {landed:?}"
        );
    }
}

/// **A fixture directory restored with its log and snapshot as the last deployed
/// build left them, and aged** by `earlier_hours` before the gate moves the moments
/// it pins: the store the next release really boots over. The last deployed build
/// keeps claims and entities in the log alone, so the log stays; it is the only
/// record of them.
async fn restore_a_fixture_recorded_earlier(
    fixture_dir: &str,
    label: &str,
    earlier_hours: i64,
) -> Restored {
    let fixture_ref = format!("{fixture_dir}/ref.txt");
    let fixture_dump = format!("{fixture_dir}/doltdump.sql");
    let git_ref = std::fs::read_to_string(&fixture_ref)
        .unwrap_or_else(|e| panic!("reading {fixture_ref}: {e}"))
        .trim()
        .to_string();

    let state_dir =
        jojobot_adapters::testing::scratch_path(&format!("jojobot-upgrade-gate-{label}"));
    std::fs::create_dir_all(&state_dir).expect("a scratch directory");
    let scratch = Scratch(state_dir.clone());
    let db_dir = state_dir.join("db");
    let store_port = free_port();

    // **Restore through the same layout `Dolt::start` itself produces** —
    // an empty store brought up the ordinary way, then the fixture's own
    // dump replayed over the live connection, so the directory this test's
    // binary meets is built by the exact code every other suite already
    // trusts to build it, not a hand-rolled copy of that layout.
    let mut restoring = Dolt::start(&db_dir, store_port)
        .await
        .expect("a fresh store comes up to receive the fixture");
    let dump = std::fs::read_to_string(&fixture_dump)
        .unwrap_or_else(|e| panic!("reading {fixture_dump}: {e}"));
    for statement in split_sql_statements(&dump) {
        sqlx::raw_sql(sqlx::AssertSqlSafe(statement.as_str()))
            .execute(restoring.pool())
            .await
            .unwrap_or_else(|e| {
                panic!("replaying the fixture recorded at {git_ref} failed on:\n{statement}\n{e}")
            });
    }
    // **Two teaching marks the recorded build wrote, seeded the way that build
    // writes them.** A run with no session card, and a time with a fraction. The
    // key order `(sid, domain)` and the order of the times are opposite, so an
    // import that sorted by time, dropped a time or rounded one cannot read back
    // equal. The text is `Timestamp`'s display form.
    //
    // **The recorded build keeps a teaching log**, so it wrote each mark as an
    // event with its legacy row in one commit. Rows alone would make the log
    // disagree with them, and a boot would reconcile and warn; events alone would
    // be cleared. The marks go in through the ledger's own record path with the
    // shadow on, after the ageing below, so the boot meets agreement. The gate
    // reads only the last deployed recording, and every recording from
    // deploy-9.3.2 on has a log (the architect, on the upgrade gate's teaching
    // seed): a recording without one fails here, loudly, instead of seeding the
    // wrong way. The quiet import of rows keeps its proof with the teaching log's
    // own cases.
    assert!(
        the_restored_log_holds_a_batch(restoring.pool()).await,
        "the recording made at {git_ref} holds no event log batch: the gate seeds its teaching marks through the log and supports only a recording from a build that keeps one (the architect's ruling on the upgrade gate's teaching seed: the empty-log branch is dead code)"
    );
    // **The head's writer fills the checksum column of each batch it writes, and the
    // recorded store has none.** The ageing and the seed below write through the head's
    // writer, so the column stands for their length and goes again after the seed: the
    // store a case receives keeps the recorded shape, and its rows hold NULL there, as
    // every row written before the column does (rule 677). A column that stayed would
    // make the migration's own interrupted-start cases test a store that already has it.
    let column_added_for_the_writer = give_the_writer_its_column(restoring.pool()).await;
    // **The recording is aged before the gate pins anything.** The moments a case
    // compares against the clock are the three the edits below set, each to a
    // moment of its own choosing, so the age the recording was given changes
    // none of them; every other moment in a fixture is only ever read back, and
    // the aged cases after the boot cases are the standing proof.
    let first_migration = |pool: sqlx::MySqlPool| async move {
        let applied: String = sqlx::query_scalar("SELECT MIN(applied_at) FROM schema_migration")
            .fetch_one(&pool)
            .await
            .expect("the first migration's moment reads");
        applied
            .parse::<jiff::Timestamp>()
            .unwrap_or_else(|e| panic!("a recorded moment {applied:?} does not parse: {e}"))
    };
    let recorded_at = first_migration(restoring.pool().clone()).await;
    age_the_recording(restoring.pool(), earlier_hours).await;
    // **Stated, so an ageing that moved nothing cannot pass for one that did.**
    let aged_to = first_migration(restoring.pool().clone()).await;
    assert_eq!(
        recorded_at.duration_since(aged_to),
        jiff::SignedDuration::from_hours(earlier_hours),
        "the recording made at {git_ref} was not aged by {earlier_hours} hours"
    );
    // **Seeded through the log after the ageing**, so these marks keep their
    // fixed test times while the recording's rows and log have moved earlier.
    seed_the_teaching_marks_through_the_log(restoring.pool()).await;
    take_the_writers_column_away(restoring.pool(), column_added_for_the_writer).await;
    // **The old claim is moved to ten minutes ago, as the store of a deploy a
    // little while ago holds it.** The recording is hours old and its lease has
    // lapsed by the time this runs, and a lapsed lease proves nothing about a
    // role being read in the shape it was written in. Ten minutes is inside the
    // lease and past the renewal age: a younger moment would make the holder's
    // write renew nothing, so the claim would not move. It changes a moment, not a
    // shape: the key is the old build's own. **A recording from a build that keys
    // its runs holds no such key, so this matches no row there**; the lease check
    // below ages the claim itself.
    sqlx::query("UPDATE field_write SET value = ? WHERE `key` = ?")
        .bind((jiff::Timestamp::now() - jiff::SignedDuration::from_mins(10)).to_string())
        .bind("role/upgrade-fixture-holder/claimed_at")
        .execute(restoring.pool())
        .await
        .expect("the recorded claim's moment is moved to now");
    // **The holder's run is moved to ten minutes ago too, so the sweep that runs
    // when the binary boots does not find it silent for a day.** A session with
    // no entry has nothing to measure but its own start, and the recording's
    // holder wrote none. The recording is a day old once the date moves on, and
    // the sweep then marks the run abandoned and refuses its write: the cases
    // below passed on the day they were recorded and failed on the next. Like the
    // claim, it is one edit to a moment and changes no shape.
    let holder_sid = std::fs::read_to_string(format!("{fixture_dir}/role_holder.txt"))
        .unwrap_or_else(|e| panic!("reading {fixture_dir}/role_holder.txt: {e}"))
        .trim()
        .to_string();
    sqlx::query("UPDATE session SET started_at = ? WHERE sid = ?")
        .bind((jiff::Timestamp::now() - jiff::SignedDuration::from_mins(10)).to_string())
        .bind(&holder_sid)
        .execute(restoring.pool())
        .await
        .expect("the holder run's moment is moved to now");
    // **A run a keyed build began keeps the hash of its key and nothing else**, so
    // the gate cannot act as it. The hash is set to the hash of a key the gate
    // minted, which changes the secret and no shape.
    let keyed: Option<String> = if has_column(restoring.pool(), "session", "key_hash").await {
        sqlx::query_scalar("SELECT key_hash FROM session WHERE sid = ?")
            .bind(&holder_sid)
            .fetch_optional(restoring.pool())
            .await
            .expect("the holder run's key reads")
            .flatten()
    } else {
        None
    };
    let holder_key = if keyed.is_some() {
        let key = jojobot_domain::session::mint_key();
        sqlx::query("UPDATE session SET key_hash = ? WHERE sid = ?")
            .bind(jojobot_domain::session::hash_key(&key))
            .bind(&holder_sid)
            .execute(restoring.pool())
            .await
            .expect("the holder run's key hash is set to a key the gate holds");
        Some(key)
    } else {
        None
    };
    // **The holder's entries are moved with its start, all by the same amount.**
    // The sweep measures a run by its newest entry, and a recording whose holder
    // wrote entries (the closing and the beats of a later build) stamps them at
    // the hour it was recorded, so moving only the start left the run reading as
    // gone quiet an hour after the recording and for ever after. The newest entry
    // lands ten minutes ago and each of the others keeps its distance from it, so
    // the chronology keeps its order and its gaps. A holder with no entry moves
    // nothing here.
    let entries: Vec<(String, String, Option<String>)> = sqlx::query_as(
        "SELECT j.id, j.at, j.touched FROM journal_entry j
         JOIN session s ON s.id = j.session WHERE s.sid = ?",
    )
    .bind(&holder_sid)
    .fetch_all(restoring.pool())
    .await
    .expect("the holder run's entries read");
    let moment = |text: &str| -> jiff::Timestamp {
        text.parse()
            .unwrap_or_else(|e| panic!("a recorded moment {text:?} does not parse: {e}"))
    };
    let newest = entries
        .iter()
        .flat_map(|(_, at, touched)| [Some(at.as_str()), touched.as_deref()])
        .flatten()
        .map(moment)
        .max();
    if let Some(newest) = newest {
        let shift =
            (jiff::Timestamp::now() - jiff::SignedDuration::from_mins(10)).duration_since(newest);
        let moved = |text: &str| {
            moment(text)
                .checked_add(shift)
                .expect("a moved moment is in range")
                .to_string()
        };
        for (id, at, touched) in &entries {
            sqlx::query(
                "UPDATE journal_entry SET at = ?, touched = ?
                 WHERE id = ? AND session = (SELECT id FROM session WHERE sid = ?)",
            )
            .bind(moved(at))
            .bind(touched.as_deref().map(moved))
            .bind(id)
            .bind(&holder_sid)
            .execute(restoring.pool())
            .await
            .expect("the holder run's entry moment is moved");
        }
    }
    // **Stated here so the fixture's age cannot hide.** The sweep measures a run
    // by its newest entry, or its start when it has none; the holder must read as
    // recent whatever day the gate runs on.
    let last_beat: String = sqlx::query_scalar(
        "SELECT COALESCE(MAX(GREATEST(j.at, COALESCE(j.touched, j.at))), s.started_at)
         FROM session s LEFT JOIN journal_entry j ON j.session = s.id
         WHERE s.sid = ? GROUP BY s.id, s.started_at",
    )
    .bind(&holder_sid)
    .fetch_one(restoring.pool())
    .await
    .expect("the holder run's last moment reads");
    let last_beat: jiff::Timestamp = last_beat.parse().expect("a moment");
    assert!(
        jiff::Timestamp::now().duration_since(last_beat) < jiff::SignedDuration::from_hours(1),
        "the holder run in the fixture recorded at {git_ref} was last active at {last_beat}, \
         which the sweep reads as a run gone quiet"
    );
    // **What every thing holds, read off the recording's log before the current
    // binary boots over it.** The last deployed build writes no claim or entity row,
    // so the log is the only record, and this reads the State this build's own fold
    // makes of it. The comparison therefore catches a boot that changes what a thing
    // holds, and does not catch a change of the fold itself.
    let (held_before, handles) = fields_every_thing_holds(restoring.pool()).await;
    assert!(
        held_before.len() >= 5,
        "the fixture holds things with fields, or this compares nothing: {held_before:?}"
    );
    restoring.stop().await;
    Restored {
        scratch,
        state_dir,
        store_port,
        git_ref,
        held_before,
        handles,
        holder_key,
    }
}

async fn boots_on_a_store_filled_by(fixture_dir: &str, label: &str) {
    boots_on_a_store_recorded_earlier(fixture_dir, label, 0).await;
}

async fn boots_on_a_store_recorded_earlier(fixture_dir: &str, label: &str, earlier_hours: i64) {
    let restored = restore_a_fixture_recorded_earlier(fixture_dir, label, earlier_hours).await;
    boots_on_a_restored_store(fixture_dir, restored).await;
}

/// **Every boot-and-read-back assertion the gate makes over a restored store**,
/// for a store the caller has already restored, so a case that prepares the
/// store differently (an interrupted migration) is held to the same bar as a
/// clean boot and not to a copy of it.
async fn boots_on_a_restored_store(fixture_dir: &str, restored: Restored) {
    let Restored {
        scratch,
        state_dir,
        store_port,
        git_ref,
        held_before,
        handles,
        holder_key,
    } = restored;

    // **The current binary boots over the restored store TWICE, and the second
    // boot changes nothing.** The first boot runs every migration and every
    // start pass the build has. A pass that is not idempotent, or a boot that
    // writes on every start, shows as a store that differs after the second
    // boot, and no read of the store would say so. The store is stopped and
    // dumped after each boot, before anything reads it, because a read through
    // the surface is itself attributed.
    let first = boot_current(&state_dir, store_port, &git_ref).await;
    first.stop().await;
    assert_the_ledger_ends_whole(&state_dir, &git_ref).await;
    assert_the_legacy_snapshots_are_gone(&state_dir, &git_ref).await;
    assert_the_teaching_marks_cover_the_rows(&state_dir, store_port, &git_ref).await;
    assert_the_retired_ledger_tables_are_gone(&state_dir, store_port, &git_ref).await;
    let after_first = dump_store(&state_dir).await;
    // The first boot reported the recording's handle; the passes are marked, so the
    // next boots report nothing.
    let second = boot_current_expecting(&state_dir, store_port, &git_ref, Some(0), &[]).await;
    second.stop().await;
    let after_second = dump_store(&state_dir).await;
    if after_first != after_second {
        let changed: Vec<String> = after_first
            .lines()
            .zip(after_second.lines())
            .filter(|(before, after)| before != after)
            .take(5)
            .map(|(before, after)| format!("- {before}\n+ {after}"))
            .collect();
        panic!(
            "the second boot of the current binary changed the store recorded at {git_ref} \
             (a boot that writes on every start, or a pass that is not idempotent). {} lines \
             before, {} after. First differences:\n{}",
            after_first.lines().count(),
            after_second.lines().count(),
            changed.join("\n")
        );
    }

    // The third boot is the one every read below goes through.
    let third = boot_current_expecting(&state_dir, store_port, &git_ref, Some(0), &[]).await;
    // **The boot measured the stored records and found none over the ceiling**, and
    // said so: a boot that logged nothing here would be a pass that did not run.
    assert!(
        third
            .log
            .iter()
            .any(|line| line.contains("stored records: none is over the ceiling")),
        "the boot of a store recorded at {git_ref} did not say it measured the stored records: {:?}",
        third.log
    );
    let surface = Surface::connect(&format!("http://127.0.0.1:{}/mcp", third.http_port))
        .await
        .expect("connecting to the current binary");
    let role_holder_file = format!("{fixture_dir}/role_holder.txt");
    let role_holder = std::fs::read_to_string(&role_holder_file)
        .unwrap_or_else(|e| panic!("reading {role_holder_file}: {e}"))
        .trim()
        .to_string();
    // **Before the gate writes anything of its own**: the steps below write to
    // the store, and a thing that has been written to is meant to hold more. The
    // first two boots wrote nothing of the gate's, and the dump above shows the
    // second changed nothing the first left.
    assert_every_thing_holds_what_it_held(&surface, &git_ref, &held_before).await;
    assert_no_stored_record_is_over_the_ceiling(&surface, &git_ref, &handles).await;
    // **The recorded holder holds a key already**: a build that keys its runs
    // recorded it, and a name is no longer exchanged for a key, so a recording from
    // an older build is not supported. Every call below carries the key.
    let role_key = holder_key.expect("the recording is of a build that keys its runs");
    assert_every_recorded_record_reads_back(&surface, &git_ref, &role_holder).await;
    assert_what_a_real_store_holds_reads_back(&surface, &git_ref, &role_key).await;
    assert_the_voucher_kind_arrives_and_no_voucher_exists(&surface, &git_ref).await;
    surface.finish().await;
    third.stop().await;

    // The role is now claim-shaped, with the claim the holder's write made. A
    // fourth boot is the restart of the deployed server over it.
    assert_a_claim_shaped_lease_renews_in_place(
        &state_dir,
        store_port,
        &git_ref,
        &role_holder,
        &role_key,
    )
    .await;
    drop(scratch);
}

/// **The store of a restored fixture, brought up with no binary over it**, so
/// the gate can write rows the older build would have written, and read what the
/// current binary did to them.
async fn open_the_store(state_dir: &std::path::Path, store_port: u16) -> Dolt {
    Dolt::start(&state_dir.join("db"), store_port)
        .await
        .expect("the restored store comes up with no binary over it")
}

/// **Every stored record that no answer could carry whole**, found by reading
/// each thing's records back through the served surface the way a caller does,
/// one part after another. A record is over when the answer that carries it is
/// past the ceiling: a read serves a record whole or not at all, so the answer
/// is what shows it. Each is `(handle, offset of the part, characters served)`.
async fn records_over_the_ceiling(
    surface: &Surface,
    handles: &[String],
) -> Vec<(String, usize, usize)> {
    let mut over = Vec::new();
    for handle in handles {
        let mut offset = 0usize;
        loop {
            let raw = surface
                .call(
                    "recall",
                    json!({"subject": handle, "facts": true, "details": true,
                           "review_marks": true, "stood_for": true, "offset": offset}),
                )
                .await;
            let size = raw.chars().count();
            if size > jojobot_domain::text::ANSWER_CEILING {
                over.push((handle.clone(), offset, size));
            }
            let next = serde_json::from_str::<serde_json::Value>(&raw)
                .ok()
                .and_then(|body| body["not_shown"]["offset"].as_u64());
            match next {
                Some(next) if next as usize > offset => offset = next as usize,
                _ => break,
            }
        }
    }
    over
}

/// **A store an older build filled holds no record over the ceiling.** The write
/// guard keeps new ones out; this finds the ones already held. A non-empty list
/// is not repaired here and not ignored: it goes to the PM before anything else,
/// who decides between a pointer to a page and a bounded continuation for those
/// records only.
async fn assert_no_stored_record_is_over_the_ceiling(
    surface: &Surface,
    git_ref: &str,
    handles: &[String],
) {
    assert!(
        !handles.is_empty(),
        "the recording at {git_ref} holds no entity, so this scan reads nothing"
    );
    let over = records_over_the_ceiling(surface, handles).await;
    assert!(
        over.is_empty(),
        "the store recorded at {git_ref} holds records no answer can carry whole: {over:?}. \
         Send this list to the PM before anything else; do not shorten them here"
    );
}

/// **The warning a boot logs for the handle two things have worn**, naming the
/// field it sits under. The recording writes that handle on purpose.
fn is_the_recorded_ambiguous_handle(line: &str) -> bool {
    is_left_as_text_under(line, "upgrade_fixture_points_at")
}

/// **Whether a boot line is the left-as-text warning for a value under `key`.**
fn is_left_as_text_under(line: &str, key: &str) -> bool {
    line.contains("FIELD VALUE LEFT AS TEXT") && line.contains(key)
}

/// **Whether the recording made at `git_ref` holds the handle two things have
/// worn as plain text** under the field the gate looks for. Read off the dump
/// itself, so the answer is the recording's and not a list kept beside it: a
/// field value is `'<key>',<ordinal>,'<value>'` in the dump, and a plain handle
/// is a value that starts with a kind, where a stored id starts with the mark.
fn recording_holds_the_plain_ambiguous_handle(git_ref: &str) -> bool {
    let dir = fixture_dir();
    let recorded = std::fs::read_to_string(format!("{dir}/ref.txt")).expect("the recorded ref");
    assert_eq!(
        recorded.trim(),
        git_ref,
        "the cache must name the same deployed build"
    );
    let dump = std::fs::read_to_string(format!("{dir}/doltdump.sql")).expect("the recorded dump");
    dump.split("'upgrade_fixture_points_at',")
        .skip(1)
        .any(|rest| {
            rest.split(',')
                .nth(1)
                .is_some_and(|value| value.starts_with("'thing:"))
        })
}

/// **The alerts sqlx logs when the machine is busy**, each by its level, its
/// target and its message together. On a busy machine a statement of a healthy
/// boot takes longer than a second, and a connection takes longer than two to
/// acquire, so these say the machine is loaded and nothing about the boot. A real
/// boot that waits over two seconds for a connection no longer fails the gate.
///
/// **Narrower than raising the thresholds for the booted binary.** A raised
/// threshold hides every slow statement and connection, whichever target logs
/// it, and needs a setting in the binary's own code for the gate to turn. This
/// reads the two lines the library writes and nothing else, so an alert from
/// another target or with another message, and every other warning, still fails
/// the gate.
fn is_a_busy_host_alert(line: &str) -> bool {
    const ALERTS: [(&str, &str); 2] = [
        (
            "sqlx::query",
            "slow statement: execution time exceeded alert threshold",
        ),
        (
            "sqlx::pool::acquire",
            "acquired connection, but time to acquire exceeded slow threshold",
        ),
    ];
    line.contains("WARN")
        && ALERTS
            .iter()
            .any(|(target, message)| line.contains(&format!("{target}: {message}")))
}

/// **The lines of a boot's log that say part of the boot failed or degraded.**
/// Every warning and every error counts, except the ones the gate itself causes
/// or expects, the ones the caller names in `tolerated_warnings` (each by a word
/// the line holds), and the alerts of a loaded machine.
fn degradations<'a>(
    seen: &'a [String],
    stored_over_the_ceiling: bool,
    tolerated_warnings: &[&str],
) -> Vec<&'a String> {
    seen.iter()
        .filter(|line| !is_a_busy_host_alert(line))
        .filter(|line| {
            let expected = line.contains(WARNING_THE_GATE_CAUSES)
                || is_the_recorded_ambiguous_handle(line)
                || recorded_r1::is_recorded_r1_warning(line)
                || (stored_over_the_ceiling && line.contains("OVER THE CEILING"))
                || tolerated_warnings.iter().any(|named| line.contains(named));
            line.contains("ERROR") || (line.contains("WARN") && !expected)
        })
        .collect()
}

/// **The words of the warning a boot logs when it uses no snapshot.** Written out
/// here, and not taken from the code that logs them, so a change to those words
/// makes the gate fail and is not followed silently.
const NO_SNAPSHOT_WARNING: &str = "SNAPSHOT NOT USED";

/// **The warnings a boot may log**: the caller's, and, over a store that holds no
/// snapshot, the one that says none was used. A store the last deployed build
/// recorded holds none, so its first boot may log that warning (a log with history
/// does, a log with none logs at info); a boot over a store that holds one may not,
/// and the warning is then a degradation like any other.
///
/// TEMPORARY(9.3.6) `q-936-tail-baseline-schema`: this allowance holds only while the gate's recording predates
/// snapshots. Once the recording is 9.3.3's, whose first boot writes a snapshot,
/// it never applies, and it goes with `check_the_no_snapshot_warning`'s `none_held` arm.
fn warnings_a_boot_may_log<'a>(
    tolerated_warnings: &[&'a str],
    snapshot_held_before: bool,
) -> Vec<&'a str> {
    let mut may = tolerated_warnings.to_vec();
    if !snapshot_held_before {
        may.push(NO_SNAPSHOT_WARNING);
    }
    may
}

/// **A boot over a store with no snapshot warns at most once, naming the reason
/// `none_held`; a boot over a store that holds one does not warn at all.** The
/// warning is tolerated above and is counted here. A boot over a log with no
/// history logs at info that it held no snapshot, so it warns zero times; a boot
/// over a log with history warns once. The gate cannot tell the two apart from
/// outside, so it allows either and fails a second warning, another reason, and
/// any warning over a store that holds a snapshot.
fn check_the_no_snapshot_warning(
    seen: &[String],
    snapshot_held_before: bool,
) -> Result<(), String> {
    let said: Vec<&String> = seen
        .iter()
        .filter(|line| line.contains("WARN") && line.contains(NO_SNAPSHOT_WARNING))
        .collect();
    match (snapshot_held_before, said.as_slice()) {
        (_, []) => Ok(()),
        (false, [line]) if line.contains("none_held") => Ok(()),
        (false, [line]) => Err(format!(
            "the boot said no snapshot was used for a reason other than none_held: {line}"
        )),
        (held, said) => Err(format!(
            "a boot over a store that {} may warn {} that no snapshot was used, \
             and warned {} time(s): {said:?}",
            if held {
                "holds a snapshot"
            } else {
                "holds no snapshot"
            },
            if held { "never" } else { "at most once" },
            said.len()
        )),
    }
}

/// **The wait for the store's lock lasts as long as something holds the lock and
/// no longer.** A lock file held by an open handle keeps the wait going; the wait
/// ends once the handle is gone, and it ends at once where there is no lock file.
#[tokio::test]
async fn the_wait_for_the_store_lock_lasts_as_long_as_the_lock_is_held_and_no_longer() {
    let dir = jojobot_adapters::testing::scratch_path("jojobot-lock-wait");
    let noms = dir.join(".dolt").join("noms");
    std::fs::create_dir_all(&noms).expect("a directory for the lock");
    let held = std::fs::File::create(noms.join("LOCK")).expect("the lock file");
    held.lock().expect("the lock is taken");

    let waiting = tokio::spawn({
        let dir = dir.clone();
        async move { wait_for_the_store_lock_to_release(&dir).await }
    });
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!waiting.is_finished(), "the wait ended with the lock held");

    drop(held);
    tokio::time::timeout(Duration::from_secs(5), waiting)
        .await
        .expect("the wait ends once the lock is released")
        .expect("the wait did not fail");

    let empty = jojobot_adapters::testing::scratch_path("jojobot-lock-wait-empty");
    std::fs::create_dir_all(&empty).expect("an empty directory");
    tokio::time::timeout(
        Duration::from_millis(500),
        wait_for_the_store_lock_to_release(&empty),
    )
    .await
    .expect("with no lock file the wait ends at once");
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&empty);
}

/// **The lock the wait looks for is the lock a running store holds.** The case
/// above holds a file it made itself, so it proves the wait loop and nothing about
/// the store. Here a real store runs with a database of its own: the wait must
/// find a `LOCK` file under its data directory, must still be waiting while the
/// store runs, and must end once the store has stopped.
#[tokio::test]
async fn the_wait_for_the_store_lock_holds_while_a_real_store_runs_and_ends_when_it_stops() {
    let dir = jojobot_adapters::testing::scratch_path("jojobot-lock-real");
    std::fs::create_dir_all(&dir).expect("a data directory");
    let mut store = Dolt::start(&dir, free_port())
        .await
        .expect("the store comes up");
    sqlx::query("CREATE DATABASE lockwait")
        .execute(store.pool())
        .await
        .expect("a database of its own");

    let mut files = Vec::new();
    store_lock_files(&dir, &mut files);
    assert!(
        !files.is_empty(),
        "a running store keeps no LOCK file under {dir:?}, so the wait has nothing to watch"
    );
    let waiting = tokio::spawn({
        let dir = dir.clone();
        async move { wait_for_the_store_lock_to_release(&dir).await }
    });
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(
        !waiting.is_finished(),
        "the wait ended while the store was running"
    );

    store.stop().await;
    tokio::time::timeout(Duration::from_secs(5), waiting)
        .await
        .expect("the wait ends once the store has stopped")
        .expect("the wait did not fail");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The files the store locks its data under `dir` with.
fn store_lock_files(dir: &std::path::Path, found: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            store_lock_files(&path, found);
        } else if path.file_name().is_some_and(|name| name == "LOCK") {
            found.push(path);
        }
    }
}

/// **Wait until the store's own lock is released**, which is the moment the
/// store's process is gone: the directory is then the next step's to use. The
/// store holds an advisory lock on a `LOCK` file of its data directory for as long
/// as it runs, so a lock that cannot be taken is a store still running. The wait
/// ends at once when nothing holds one, and it is bounded: a store that still
/// holds its lock ten seconds after it was told to stop fails the case.
async fn wait_for_the_store_lock_to_release(dir: &std::path::Path) {
    let give_up = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        let mut files = Vec::new();
        store_lock_files(dir, &mut files);
        let held = files
            .iter()
            .filter(|file| {
                std::fs::File::open(file).is_ok_and(|open| {
                    matches!(open.try_lock(), Err(std::fs::TryLockError::WouldBlock))
                })
            })
            .count();
        if held == 0 {
            return;
        }
        assert!(
            std::time::Instant::now() < give_up,
            "{held} lock file(s) under {dir:?} are still held ten seconds after the store was told to stop"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// **Boot the current binary on the store in `state_dir`** and hold it to the
/// boot's own account of itself: it reaches its serving line, and it says no
/// part of its own boot failed.
async fn boot_current(state_dir: &std::path::Path, store_port: u16, git_ref: &str) -> Booted {
    let reports = usize::from(recording_holds_the_plain_ambiguous_handle(git_ref));
    boot_current_expecting(state_dir, store_port, git_ref, Some(reports), &[]).await
}

/// **The same boot, told how many times it must report the recording's
/// ambiguous handle (`None` leaves the count to the caller), and which other
/// warnings it may log, each named by a word the line holds.** A first boot
/// reports the recording's handle when the recording holds it.
async fn boot_current_expecting(
    state_dir: &std::path::Path,
    store_port: u16,
    git_ref: &str,
    ambiguous_reports: Option<usize>,
    tolerated_warnings: &[&str],
) -> Booted {
    boot_current_with(
        state_dir,
        store_port,
        git_ref,
        false,
        ambiguous_reports,
        tolerated_warnings,
    )
    .await
}

/// The boot every other one is a case of.
async fn boot_current_with(
    state_dir: &std::path::Path,
    store_port: u16,
    git_ref: &str,
    stored_over_the_ceiling: bool,
    ambiguous_reports: Option<usize>,
    tolerated_warnings: &[&str],
) -> Booted {
    // Rows a case planted below the surface are imported before the boot, which refuses a
    // store that holds rows and no import. A store whose log holds the import is left alone.
    let mut preparing = open_the_store(state_dir, store_port).await;
    import_what_is_owed(preparing.pool()).await;
    preparing.stop().await;
    let (marked_before, expected_r1, snapshot_held_before) =
        recorded_r1::recorded_r1_before_boot(state_dir, store_port).await;
    let binary = jojobot_exercise::room::server_binary().expect("a jojobot binary to run");
    let mut child = tokio::process::Command::new(&binary)
        .env("STATE_DIRECTORY", state_dir)
        .env("JOJOBOT_STORE_PORT", store_port.to_string())
        .env("JOJOBOT_BIND", "127.0.0.1:0")
        .env("JOJOBOT_ALLOW_NO_AUTH", "1")
        .env_remove("JOJOBOT_ISSUER")
        // The serving line is an info event. An inherited RUST_LOG can filter it
        // out: the package build exports RUST_LOG="", which parses as a filter
        // with no directives and hides every info line.
        .env("RUST_LOG", "info")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .expect("the current binary runs");

    let serving = match jojobot_adapters::testing::wait_for_serving_line(
        &mut child,
        jojobot_exercise::room::READY_TIMEOUT,
        "serving http://",
    )
    .await
    {
        Ok(serving) => serving,
        Err(failure) => panic!(
            "the current binary {failure} (a boot is given {:?}) on a store recorded at \
             {git_ref} — this is the upgrade class this gate exists to catch.",
            jojobot_exercise::room::READY_TIMEOUT
        ),
    };
    let http_port = serving.port();
    let mut seen = serving.seen;
    let mut lines = serving.stdout;
    // **The release notes are sent after the serving line**, in a task of the
    // binary's own, and write each bot's ledger. A boot is not finished for this
    // gate until that pass says it is: a case that stops the binary earlier
    // leaves the ledgers to the next boot, which then writes rows it did not
    // before. The lines it logs are held to the same account as the rest.
    let passed = tokio::time::timeout(jojobot_exercise::room::READY_TIMEOUT, async {
        while let Ok(Some(line)) = lines.next_line().await {
            let done = line.contains("release notes pass finished");
            seen.push(line);
            if done {
                return true;
            }
        }
        false
    })
    .await
    .unwrap_or(false);
    assert!(
        passed,
        "the current binary never finished sending the release notes on a store recorded at \
         {git_ref}: {seen:?}"
    );
    // **Keep reading.** The binary logs to the pipe for as long as it runs, and
    // a pipe nobody reads fills, after which the binary blocks inside a write
    // and every call to it hangs. The helper reads stderr; stdout is read here.
    tokio::spawn(async move { while let Ok(Some(_)) = lines.next_line().await {} });

    // **Every error and unexpected warning fails the gate.** Known R1 identities
    // are allowed only at the counts the restored store predicts; missing,
    // duplicate and repeated reports fail too. Other exceptions are explicit in
    // degradations, including the gate's auth warning and busy-host alerts.
    let may_warn = warnings_a_boot_may_log(tolerated_warnings, snapshot_held_before);
    let warned = degradations(&seen, stored_over_the_ceiling, &may_warn);
    assert!(
        warned.is_empty(),
        "the current binary booted on a store recorded at {git_ref} and said part of its own \
         boot failed: {warned:?}"
    );
    if let Err(wrong) = check_the_no_snapshot_warning(&seen, snapshot_held_before) {
        panic!("the boot of a store recorded at {git_ref}: {wrong}: {seen:?}");
    }
    assert!(
        recorded_r1::recorded_r1_counts_match(&seen, &expected_r1),
        "recorded at {git_ref}: expected R1 reports {expected_r1:?}: {seen:?}"
    );
    // An ambiguous plain handle is reported on the first marking boot only.
    // A settled marker prevents reinterpretation, even when spelling survives.
    let reported = seen
        .iter()
        .filter(|line| is_the_recorded_ambiguous_handle(line))
        .count();
    if let Some(ambiguous_reports) = ambiguous_reports {
        let ambiguous_reports = if marked_before { 0 } else { ambiguous_reports };
        assert_eq!(
            reported, ambiguous_reports,
            "the boot of a store recorded at {git_ref} must report the ambiguous handle \
             {ambiguous_reports} time(s): {seen:?}"
        );
    }
    Booted {
        child,
        state_dir: state_dir.to_path_buf(),
        http_port,
        log: seen,
    }
}

/// **Where the store's own tool keeps its configuration for a run.** The tool
/// keeps its global configuration under a home directory and fails where the
/// environment names none (a build sandbox). The run's own state directory holds
/// it, as the adapter does for every store it spawns. Every call of the tool in
/// this file names it.
fn dolt_home_in(state_dir: &std::path::Path) -> std::path::PathBuf {
    let home = state_dir.join("dolt-home");
    std::fs::create_dir_all(&home).expect("a directory for the store tool's configuration");
    home
}

/// **The whole store as text**, dumped by the store's own tool from the
/// directory the binary keeps it in, with no binary running. The same dump the
/// recording is made with, so two of them compare row for row.
async fn dump_store(state_dir: &std::path::Path) -> String {
    let database_dir = state_dir.join("db").join("jojobot");
    assert!(
        database_dir.join(".dolt").is_dir(),
        "the binary's database directory is not where boot_store puts it: {}",
        database_dir.display()
    );
    let dump = tokio::process::Command::new("dolt")
        .env("DOLT_ROOT_PATH", dolt_home_in(state_dir))
        .arg("dump")
        .arg("-r")
        .arg("sql")
        .arg("-f")
        .arg("-fn")
        .arg("gate-compare.sql")
        .current_dir(&database_dir)
        .output()
        .await
        .expect("dolt dump runs");
    assert!(
        dump.status.success(),
        "dolt dump failed: {}",
        String::from_utf8_lossy(&dump.stderr)
    );
    let text = std::fs::read_to_string(database_dir.join("gate-compare.sql"))
        .expect("the dump is where dolt put it");
    let _ = std::fs::remove_file(database_dir.join("gate-compare.sql"));
    text
}

/// **A dump without the rows of the event log and of the snapshot table.** A boot that
/// imports the store again writes its log again, and the snapshot taken from it, so two
/// dumps of a store booted twice before the import differ in those two tables and in
/// nothing else. The store's tool dumps the snapshot table although no commit holds it.
/// The tables' definitions stay in, and every other table is compared as it was.
///
/// **A statement belongs to the table it writes to**, the first quoted name in it, so a row
/// of another table whose text names one of these tables is data and stays.
/// This rule is for the pinned Dolt 2.5.0 data writers, not a SQL parser; this comment has no runtime case to redden.
fn without_the_log(dump: &str) -> String {
    let target = |statement: &str| -> Option<String> {
        let from = statement.find('`')? + 1;
        let len = statement[from..].find('`')?;
        Some(statement[from..from + len].to_string())
    };
    split_sql_statements(dump)
        .into_iter()
        .filter(|statement| {
            let of_the_log = matches!(
                target(statement).as_deref(),
                Some("event_log" | "log_snapshot")
            );
            !of_the_log || statement.trim_start().to_uppercase().starts_with("CREATE")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// **After a boot the event log holds no snapshot row of the old format, and still holds its
/// identity row.** Migration 0126 is what removes them, and its recovery check reads a
/// predicate, so a store with no such row at the start cannot tell a migration that removed
/// them from one that did nothing. The identity count proves only existence after boot.
/// Read with the store's own tool, no server over it.
async fn assert_the_legacy_snapshots_are_gone(state_dir: &std::path::Path, git_ref: &str) {
    let read = |query: &'static str| async move {
        let out = tokio::process::Command::new("dolt")
            .env("DOLT_ROOT_PATH", dolt_home_in(state_dir))
            .args(["sql", "-r", "csv", "-q", query])
            .current_dir(state_dir.join("db").join("jojobot"))
            .output()
            .await
            .expect("dolt sql runs");
        assert!(
            out.status.success(),
            "dolt sql failed on {query}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .skip(1)
            .map(str::to_string)
            .collect::<Vec<String>>()
    };
    let left = read("SELECT slot FROM event_log WHERE slot LIKE 'snapshot:%'").await;
    assert!(
        left.is_empty(),
        "the first boot over the store recorded at {git_ref} left snapshot rows of the old \
         format in the event log: {left:?}"
    );
    let identity = read("SELECT COUNT(*) FROM event_log WHERE slot = 'validity'").await;
    assert_eq!(
        identity,
        ["1"],
        "the first boot over the store recorded at {git_ref} lost the log's identity row"
    );
}

/// **After a boot the ledger holds every version the build ships and no migration
/// is left begun.** The second boot's equal dump cannot say this: a store whose
/// ledger stays short, or whose marker stays, is equal to itself after any number
/// of boots. Read with the store's own tool, no server over it, as `dump_store`
/// does.
async fn assert_the_ledger_ends_whole(state_dir: &std::path::Path, git_ref: &str) {
    let read = |table: &'static str| async move {
        let out = tokio::process::Command::new("dolt")
            .env("DOLT_ROOT_PATH", dolt_home_in(state_dir))
            .args(["sql", "-r", "csv", "-q"])
            .arg(format!("SELECT version FROM {table} ORDER BY version"))
            .current_dir(state_dir.join("db").join("jojobot"))
            .output()
            .await
            .expect("dolt sql runs");
        assert!(
            out.status.success(),
            "dolt sql failed on {table}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .skip(1)
            .map(str::to_string)
            .collect::<Vec<String>>()
    };
    let ledger = read("schema_migration").await;
    let missing: Vec<_> = jojobot_adapters::dolt::migrate::shipped_versions()
        .into_iter()
        .filter(|version| !ledger.iter().any(|seen| seen == version))
        .collect();
    assert!(
        missing.is_empty(),
        "the first boot over the store recorded at {git_ref} left these shipped migrations out of the ledger: {missing:?}"
    );
    let begun = read("schema_migration_begun").await;
    assert!(
        begun.is_empty(),
        "the first boot over the store recorded at {git_ref} left migrations begun: {begun:?}"
    );
}

/// **The marks the teaching log holds**, folded in order: a clear drops its
/// run's marks, a mark recorded again takes the newer time, and the result is
/// ordered by key as the rows read.
async fn the_logged_marks(pool: &sqlx::MySqlPool) -> Vec<jojobot_adapters::teaching_log::Mark> {
    use jojobot_adapters::teaching_log::{Mark, codec};
    use jojobot_adapters::{writer::Writer, writer_log::WriterLog};
    use jojobot_domain::log::{LogStore, Position};
    use jojobot_domain::teaching::events::TeachingEvent;
    // The served child loaded its own catalog. This process decodes the whole
    // log too, including claims declarations whose reference fields name kinds.
    let declared = jojobot_adapters::dolt::memory::kind_table_rows(pool)
        .await
        .expect("the log reader reads the restored store's kinds");
    jojobot_domain::memory::kinds::intern_declared(declared.into_iter().map(|(token, _)| token));
    let log = WriterLog::open(pool.clone(), Writer::default())
        .await
        .expect("the event log opens");
    let mut imported: Vec<Mark> = Vec::new();
    for batch in log
        .read_from(Position(0), 100_000)
        .await
        .expect("the log reads")
    {
        for member in batch.members() {
            let Some(event) = codec::decode_own(member).expect("every stored event reads") else {
                continue;
            };
            match event {
                TeachingEvent::Recorded {
                    run,
                    domain,
                    taught_at,
                } => imported.push(Mark {
                    sid: jojobot_domain::session::Sid(run.0),
                    domain,
                    taught_at,
                }),
                TeachingEvent::Cleared { run } => {
                    imported.retain(|mark| mark.sid.as_str() != run.0);
                }
            }
        }
    }
    let mut folded = std::collections::BTreeMap::new();
    for mark in imported.drain(..) {
        folded.insert((mark.sid, mark.domain), mark.taught_at);
    }
    folded
        .into_iter()
        .map(|((sid, domain), taught_at)| Mark {
            sid,
            domain,
            taught_at,
        })
        .collect()
}

/// **A store that is aged moves its teaching log with its rows.** A fresh store
/// takes two seeded marks through the ledger and clears one run. After six hours
/// of ageing, the clear stays whole, the other mark moves, and the fold equals
/// the rows with the cleared run absent.
/// This needs no recording, so it is the local witness of the ageing step.
#[tokio::test]
async fn ageing_a_store_moves_its_teaching_log_with_its_rows() {
    use jojobot_adapters::teaching_log::codec;
    use jojobot_adapters::{writer::Writer, writer_log::WriterLog};
    use jojobot_domain::log::{LogStore, Position};
    use jojobot_domain::teaching::{Teachings, events::TeachingEvent};
    let scratch = Scratch::new("gate-ageing-log");
    let server = Dolt::start(&scratch.0, free_port())
        .await
        .expect("a store comes up");
    let pool = jojobot_adapters::testing::migrated_database(&server, "alpha")
        .await
        .expect("a migrated database");
    {
        let ledger = seed_the_teaching_marks_through_the_log(&pool).await;
        ledger
            .forget(&jojobot_domain::session::Sid("alpha".into()))
            .await
            .expect("the first run is cleared through the log");
        sqlx::query("DELETE FROM session_teaching WHERE sid = 'alpha'")
            .execute(&pool)
            .await
            .expect("clear the retired fixture row");
    }
    let before = {
        let log = WriterLog::open(pool.clone(), Writer::default())
            .await
            .expect("the log opens");
        log.read_from(Position(0), 100_000)
            .await
            .expect("the seeded batches read")
    };
    assert!(!before.is_empty(), "the seed wrote a batch");
    let cleared = before.last().expect("the clear wrote its batch").members();
    assert_eq!(cleared.len(), 1);
    assert!(matches!(
        codec::decode(&cleared[0]),
        Ok(TeachingEvent::Cleared { run }) if run.0 == "alpha"
    ));
    age_the_recording(&pool, 6).await;
    let after = {
        let log = WriterLog::open(pool.clone(), Writer::default())
            .await
            .expect("the log opens");
        log.read_from(Position(0), 100_000)
            .await
            .expect("the aged batches read")
    };
    assert_eq!(after.len(), before.len(), "every batch remains");
    for (original, aged) in before.iter().zip(&after) {
        assert_eq!(aged.header().batch_id, original.header().batch_id);
        assert_eq!(
            original
                .header()
                .append_time_utc
                .duration_since(aged.header().append_time_utc),
            jiff::SignedDuration::from_hours(6),
            "the batch header moves with its events"
        );
    }
    assert_eq!(
        after.last().expect("the clear batch remains").members(),
        cleared,
        "ageing preserves the clear payload"
    );
    let rows = jojobot_adapters::teaching_log::import_marks(&pool)
        .await
        .expect("the teaching rows read back");
    let logged = the_logged_marks(&pool).await;
    for (sid, taught_at) in TEACHING_MARKS
        .into_iter()
        .filter(|(sid, _)| *sid != "alpha")
    {
        let aged: jiff::Timestamp = taught_at
            .parse::<jiff::Timestamp>()
            .expect("a mark time parses")
            - jiff::SignedDuration::from_hours(6);
        assert!(
            logged
                .iter()
                .any(|mark| mark.sid.as_str() == sid && mark.taught_at == aged),
            "the log holds {sid} six hours earlier: {logged:?}"
        );
    }
    assert!(
        logged.iter().all(|mark| mark.sid.as_str() != "alpha"),
        "the cleared run stays absent after ageing: {logged:?}"
    );
    // The log may hold marks of the recording's own runs that no row holds.
    assert!(
        rows.iter().all(|row| logged.contains(row)),
        "an aged store's log holds every row's mark: log {logged:?}, rows {rows:?}"
    );
    assert_no_other_mark_of_a_run_a_row_names(&logged, &rows);
}

/// **A run a row names has in the log the marks its rows hold and no others.** The
/// log may hold marks of runs no row holds; a stray or moved mark of a run a row
/// does name is a disagreement the old equality caught.
fn assert_no_other_mark_of_a_run_a_row_names(
    logged: &[jojobot_adapters::teaching_log::Mark],
    rows: &[jojobot_adapters::teaching_log::Mark],
) {
    let strays: Vec<_> = logged
        .iter()
        .filter(|mark| rows.iter().any(|row| row.sid == mark.sid) && !rows.contains(mark))
        .collect();
    assert!(
        strays.is_empty(),
        "the log holds marks of a run a row names that no row holds: {strays:?}"
    );
}

/// **Every mark the rows hold is in the log after the first boot, with its own
/// time, and the log holds no other mark of a run a row names.** The store is
/// brought up with no binary over it. The log's events, folded in order with a
/// clear dropping its run, cover the rows of `session_teaching` read the same way,
/// and both seeded marks read back with their own times. The log may hold the
/// marks of runs no row holds, which the 9.3.3 recording's own sessions left.
async fn assert_the_teaching_marks_cover_the_rows(
    state_dir: &std::path::Path,
    store_port: u16,
    git_ref: &str,
) {
    let mut store = open_the_store(state_dir, store_port).await;
    let rows = jojobot_adapters::teaching_log::import_marks(store.pool())
        .await
        .expect("the teaching rows read back");
    let imported = the_logged_marks(store.pool()).await;
    // **Not empty, so the equality below can fail**, and each seeded mark keeps
    // its own time: the restore seeds two, and the recording may hold marks of
    // its own beside them.
    for (sid, taught_at) in TEACHING_MARKS {
        assert!(
            rows.iter().any(|mark| mark.sid.as_str() == sid
                && mark.taught_at == taught_at.parse().expect("a mark time parses")),
            "the seeded mark of {sid} reads back with its own time from the store recorded at {git_ref}: {rows:?}"
        );
    }
    // **The log holds every mark the rows hold, and may hold more.** The recording is
    // 9.3.3's, which teaches through the log alone: the marks of its own runs are in
    // the log and in no row. A row of the seeded marks that the log lost, or moved,
    // is the failure.
    assert!(
        rows.iter().all(|row| imported.contains(row)),
        "the teaching marks the log holds after the first boot lack a row of the store recorded at {git_ref}: log {imported:?}, rows {rows:?}"
    );
    assert_no_other_mark_of_a_run_a_row_names(&imported, &rows);
    store.stop().await;
}

/// The three tables the ledger lived in before the event log held it.
const RETIRED_LEDGER_TABLES: [&str; 3] = ["request_receipt", "request_part", "app_write"];

/// **After the boot, none of the three retired ledger tables stands.**
async fn assert_the_retired_ledger_tables_are_gone(
    state_dir: &std::path::Path,
    store_port: u16,
    git_ref: &str,
) {
    let mut store = open_the_store(state_dir, store_port).await;
    for table in RETIRED_LEDGER_TABLES {
        let standing: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM information_schema.tables \
             WHERE table_schema = DATABASE() AND table_name = ?",
        )
        .bind(table)
        .fetch_one(store.pool())
        .await
        .expect("the table list reads");
        assert_eq!(
            standing, 0,
            "{table} still stands after the boot over the store recorded at {git_ref}"
        );
    }
    store.stop().await;
}

/// The id of the live receipt the gate appends to the log before the boot.
const PLANTED_RECEIPT_ID: &str = "gate-live-receipt";

/// What the log held of the ledger before the boot: every ledger event as one line,
/// every receipt it held as `(bot badge, request id, the moment the ledger stops
/// keeping it)`, native and imported alike, and the live receipt the gate appended.
struct LoggedLedger {
    events: std::collections::BTreeSet<String>,
    receipts: Vec<(String, String, jiff::Timestamp)>,
    planted: (String, jojobot_domain::request::Stored),
}

/// **The object id of the first bot the recorded log holds**, read from the State the
/// log gives. The last deployed build keeps no entity row, so the log is where a bot
/// is found, and its object id is the key a request receipt names.
async fn the_object_id_of_a_bot(pool: &sqlx::MySqlPool, git_ref: &str) -> String {
    let writer = jojobot_adapters::writer::Writer::default();
    jojobot_adapters::testing::open_seam(&writer, pool).await;
    let reads = jojobot_adapters::follower::Follower::over(writer.clone()).reads();
    let scan = reads.scan().await.expect("the recorded State scans");
    let bot = scan
        .iter()
        .filter_map(|doc| doc.entity.as_ref())
        .filter(|thing| thing.kind.as_token() == "bot")
        .map(|thing| thing.id.to_string())
        .min()
        .unwrap_or_else(|| panic!("the store recorded at {git_ref} holds a bot"));
    let object = reads
        .at(|state| state.resolve(&bot).map(|object| object.0.clone()))
        .expect("the State reads")
        .unwrap_or_else(|| panic!("the bot {bot} has an object id at {git_ref}"));
    writer.drain().await;
    drop(writer);
    object
}

async fn read_the_ledger_the_log_holds(
    state_dir: &std::path::Path,
    store_port: u16,
    git_ref: &str,
) -> LoggedLedger {
    use jojobot_domain::request::KEPT_FOR;
    use jojobot_domain::request::events::{LedgerEvent, LegacyRow};
    let mut store = open_the_store(state_dir, store_port).await;
    // **The key a receipt names is the bot's object id**, which the recorded log holds
    // and no entity row does.
    let badge = the_object_id_of_a_bot(store.pool(), git_ref).await;
    // **One LIVE receipt, appended through the log's own write path before the boot**, so the
    // check after it has a receipt that must answer: the recording's own receipts may all be
    // outside the keep window, and a lookup that answered nothing would pass over them.
    let column_added_for_the_writer = give_the_writer_its_column(store.pool()).await;
    let stored =
        jojobot_adapters::testing::plant_a_live_receipt(store.pool(), &badge, PLANTED_RECEIPT_ID)
            .await;
    take_the_writers_column_away(store.pool(), column_added_for_the_writer).await;
    let events = jojobot_adapters::testing::ledger_events(store.pool()).await;
    let lines = events.iter().map(|event| format!("{event:?}")).collect();
    let receipts = events
        .into_iter()
        .filter_map(|event| match event {
            LedgerEvent::RequestCommitted(commit)
            | LedgerEvent::RequestCompleted { commit, .. } => Some((
                commit.request.key.actor.0,
                commit.request.key.id.0,
                commit.expires_at,
            )),
            LedgerEvent::Imported {
                row:
                    LegacyRow::RequestReceipt {
                        bot_key,
                        request_id,
                        written_at,
                        ..
                    },
                ..
            } => Some((bot_key.0, request_id.0, written_at + KEPT_FOR)),
            _ => None,
        })
        .collect();
    store.stop().await;
    LoggedLedger {
        events: lines,
        receipts,
        planted: (badge, stored),
    }
}

/// **The log alone answers the ledger.** The three tables are gone, every ledger event the
/// log held is still there, the live receipt the gate appended answers with its complete
/// stored value, and each other receipt answers as the keep window says: found while it is
/// inside it, not found once it is outside it.
async fn assert_the_log_alone_answers_the_old_ledger(
    state_dir: &std::path::Path,
    store_port: u16,
    git_ref: &str,
    before: &LoggedLedger,
) {
    use jojobot_adapters::dolt::requests::DoltRequests;
    use jojobot_domain::request::{RequestId, Requests};
    assert_the_retired_ledger_tables_are_gone(state_dir, store_port, git_ref).await;
    let mut store = open_the_store(state_dir, store_port).await;
    let pool = store.pool().clone();
    let after: std::collections::BTreeSet<String> = jojobot_adapters::testing::ledger_events(&pool)
        .await
        .iter()
        .map(|event| format!("{event:?}"))
        .collect();
    let lost: Vec<_> = before.events.difference(&after).collect();
    assert!(
        lost.is_empty(),
        "the boot over the store recorded at {git_ref} lost ledger events the log held: {lost:?}"
    );
    let writer = jojobot_adapters::writer::Writer::default();
    jojobot_adapters::testing::open_seam(&writer, &pool).await;
    let reads = jojobot_adapters::follower::Follower::over(writer.clone()).reads();
    let ledger = DoltRequests::new(pool.clone()).with_writer(writer);
    // **A receipt names the bot's object id**, and a lookup asks for its handle, which the
    // State of the log answers.
    let handle_of = |badge: String| {
        let reads = reads.clone();
        async move {
            reads
                .at(|state| state.handle(&jojobot_domain::log::ObjectId(badge.clone())))
                .expect("the State reads")
                .unwrap_or_else(|| panic!("the bot {badge} is held at {git_ref}"))
        }
    };
    let (badge, expected) = &before.planted;
    let planted = ledger
        .lookup(
            &handle_of(badge.clone()).await,
            &RequestId::parse(PLANTED_RECEIPT_ID).expect("a good id"),
        )
        .await
        .expect("the ledger reads");
    assert_eq!(
        planted.as_ref(),
        Some(expected),
        "the live receipt appended to the log before the boot does not answer with its stored value at {git_ref}"
    );
    let now = jiff::Timestamp::now();
    let margin = jiff::SignedDuration::from_secs(120);
    for (badge, id, deadline) in &before.receipts {
        // A key held twice has no one deadline, and a row within two minutes of the edge of
        // the window may fall either side of it: neither is asked.
        let twice = before
            .receipts
            .iter()
            .filter(|(b, i, _)| b == badge && i == id)
            .count()
            > 1;
        let left = deadline.duration_since(now);
        if twice || left.abs() < margin || id == PLANTED_RECEIPT_ID {
            continue;
        }
        let request = RequestId::parse(id).expect("a good id");
        let answer = ledger
            .lookup(&handle_of(badge.clone()).await, &request)
            .await
            .expect("the ledger reads");
        assert_eq!(
            answer.is_some(),
            left.is_positive(),
            "receipt {id} of {badge} is kept until {deadline}: the log answered {answer:?}"
        );
    }
    store.stop().await;
}

/// **A lease on a role object survives a restart, and a renewal past the renewal
/// age keeps its moment in the heartbeat home instead of adding a write.** The store is left as
/// the previous steps made it: the holder's calls there renewed the lease, so the
/// moment lives in the heartbeat home and the claim's write holds an older one. Both
/// are aged to ten minutes ago with the binary stopped, and the current binary boots
/// over it. The holder is read back, and the holder's next write renews:
/// the moment is new and the key still holds the writes it had.
async fn assert_a_claim_shaped_lease_renews_in_place(
    state_dir: &std::path::Path,
    store_port: u16,
    git_ref: &str,
    role_holder: &str,
    role_key: &str,
) {
    let fail = |what: &str, body: &str| -> ! { panic!("recorded at {git_ref}: {what}: {body}") };
    let database_dir = state_dir.join("db").join("jojobot");
    let aged = (jiff::Timestamp::now() - jiff::SignedDuration::from_mins(10)).to_string();
    let aging = tokio::process::Command::new("dolt")
        .env("DOLT_ROOT_PATH", dolt_home_in(state_dir))
        .arg("sql")
        .arg("-q")
        .arg(format!("UPDATE role_lease_heartbeat SET moment = '{aged}'"))
        .current_dir(&database_dir)
        .output()
        .await
        .expect("dolt sql runs");
    if !aging.status.success() {
        fail(
            "the role object's moment could not be aged",
            &String::from_utf8_lossy(&aging.stderr),
        );
    }

    let fourth = boot_current_expecting(state_dir, store_port, git_ref, Some(0), &[]).await;
    let surface = Surface::connect(&format!("http://127.0.0.1:{}/mcp", fourth.http_port))
        .await
        .expect("connecting to the current binary");
    let read_role = || async {
        let read = surface
            .call(
                "recall",
                json!({"subject": "role:upgrade-fixture-holder", "history": "claimed_at"}),
            )
            .await;
        let parsed: serde_json::Value =
            serde_json::from_str(&read).unwrap_or_else(|_| fail("the role object", &read));
        parsed["objects"][0].clone()
    };

    let before = read_role().await;
    if before["fields"]["holder"] != role_holder || before["fields"]["claimed_at"] != aged {
        fail(
            "the claim-shaped lease did not read back across a restart",
            &before.to_string(),
        );
    }
    let beat = surface
        .call(
            "journal",
            json!({"entry": "renewed after the restart", "sid": role_key}),
        )
        .await;
    if beat.contains("\"status\":\"blocked\"") {
        fail("the holder's write after the restart was refused", &beat);
    }
    let after = read_role().await;
    if after["fields"]["claimed_at"] == before["fields"]["claimed_at"] {
        fail("the renewal did not move the moment", &after.to_string());
    }
    if after["history"]["count"] != before["history"]["count"] {
        fail(
            "the renewal added a write to the lease moment",
            &format!("{} then {}", before["history"], after["history"]),
        );
    }
    // **The lease is still the holder's, shown by a rival**: another run of the
    // owning bot claims the role, finds the renewed lease held, and is refused,
    // told which run holds it. A boot that carried the holder and lost the lease
    // would take the role from nobody.
    let rival = surface
        .call(
            "start_here",
            json!({
                "bot": "assistant",
                "claim": "upgrade-fixture-holder",
                "resume": "new",
                "brief": true,
            }),
        )
        .await;
    let rival: serde_json::Value =
        serde_json::from_str(&rival).unwrap_or_else(|_| fail("the rival's boot", &rival));
    if rival["session"]["claim"]["status"] != "refused"
        || rival["session"]["claim"]["holder"] != role_holder
    {
        fail(
            "a rival refused the renewed lease of the holder",
            &rival.to_string(),
        );
    }
    surface.finish().await;
    fourth.stop().await;
}

/// **Whether the old store's table has the column.** An older recording lacks the
/// columns a later build added, and a query that names one fails there instead of
/// answering for the shape the store has.
/// **Give the head's log writer the column it fills**, when the store has none, and say
/// whether this call added it. A write through the head on the recorded store needs it;
/// the caller hands the answer to [`take_the_writers_column_away`] after the write.
async fn give_the_writer_its_column(pool: &sqlx::MySqlPool) -> bool {
    if has_column(pool, "event_log", "checksum").await {
        return false;
    }
    sqlx::query("ALTER TABLE event_log ADD COLUMN checksum CHAR(64) NULL")
        .execute(pool)
        .await
        .expect("the checksum column stands for the head's writer");
    true
}

/// **Put the store back in the recorded shape** when [`give_the_writer_its_column`] added
/// the column, so the migration that adds it still has its work to do.
async fn take_the_writers_column_away(pool: &sqlx::MySqlPool, added: bool) {
    if added {
        sqlx::query("ALTER TABLE event_log DROP COLUMN checksum")
            .execute(pool)
            .await
            .expect("the checksum column goes again, so the store keeps its recorded shape");
    }
}

async fn has_column(pool: &sqlx::MySqlPool, table: &str, column: &str) -> bool {
    let found: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM information_schema.columns \
         WHERE table_schema = DATABASE() AND table_name = ? AND column_name = ?",
    )
    .bind(table)
    .bind(column)
    .fetch_one(pool)
    .await
    .expect("the columns of the old store read");
    found > 0
}

/// **Every value a thing holds in the recorded store**, as `(handle, key, value)`,
/// read from the State the log gives, before the current binary boots over it. The
/// log is opened in-process and closed again, so nothing it reads is left open.
async fn fields_every_thing_holds(
    pool: &sqlx::MySqlPool,
) -> (Vec<(String, String, String)>, Vec<String>) {
    let writer = jojobot_adapters::writer::Writer::default();
    jojobot_adapters::testing::open_seam(&writer, pool).await;
    let scan = jojobot_adapters::follower::Follower::over(writer.clone())
        .reads()
        .scan()
        .await
        .expect("the recorded State scans");
    writer.drain().await;
    drop(writer);
    let mut held: Vec<(String, String, String)> = scan
        .iter()
        .filter_map(|doc| {
            let thing = doc.entity.as_ref()?;
            Some(
                doc.fields
                    .iter()
                    .filter(|(_, value)| !value.is_empty())
                    .map(|(key, value)| (thing.id.to_string(), key.clone(), value.clone()))
                    .collect::<Vec<_>>(),
            )
        })
        .flatten()
        .collect();
    held.sort();
    let mut handles: Vec<String> = scan
        .iter()
        .filter_map(|doc| doc.entity.as_ref().map(|thing| thing.id.to_string()))
        .collect();
    handles.sort();
    (held, handles)
}

/// **The upgrade changed nothing a thing holds.** Each value the old store held
/// is still held, under the same key, after the current binary has booted on it.
/// A value that names another thing was stored as that thing's permanent id and
/// is served as the handle the thing answers to; it is compared as that handle,
/// item by item and in order.
async fn assert_every_thing_holds_what_it_held(
    surface: &Surface,
    git_ref: &str,
    held_before: &[(String, String, String)],
) {
    eprintln!(
        "upgrade gate: comparing {} values the store recorded at {git_ref} held before the upgrade",
        held_before.len()
    );
    for (handle, key, was) in held_before {
        // **The one change the boot makes on purpose**: a role's holder and moment
        // move off the bot onto the role object, which the role cases hold.
        if key.starts_with("role/") {
            continue;
        }
        let read = surface
            .call("recall", json!({"subject": handle, "keys": [key]}))
            .await;
        let parsed: serde_json::Value = serde_json::from_str(&read).unwrap_or_else(|_| {
            panic!("recorded at {git_ref}: {handle} did not read back: {read}")
        });
        // **The thing read, found by its handle**: a thread or a topic that holds
        // decisions answers them first, so the first object is not always the thing.
        let thing = parsed["objects"]
            .as_array()
            .and_then(|all| all.iter().find(|object| object["id"] == handle.as_str()))
            .unwrap_or(&parsed["objects"][0]);
        let now = thing["fields"][key].as_str().unwrap_or_else(|| {
            panic!(
                "recorded at {git_ref}: {handle} held '{key}' = '{was}' before the upgrade \
                     and holds nothing under it after: {read}"
            )
        });
        recorded_r1::assert_still_held(git_ref, handle, key, was, now);
    }
}

/// **The splitter keeps a semicolon that sits inside a value.** A document's
/// sections carry the edges field `;;\n\n;\n`, so a recording of the deploy 6.1
/// build holds semicolons inside strings, and a split on every semicolon cuts a
/// statement in the middle of a value. The same text holds an escaped quote and a
/// doubled one, which end no string either.
#[test]
fn the_statement_splitter_keeps_a_semicolon_inside_a_value() {
    let dump = "INSERT INTO `t` VALUES ('a;b','it\\'s; here','it''s; there');\n\
                DROP TABLE IF EXISTS `u`;\n";
    assert_eq!(
        split_sql_statements(dump),
        [
            "INSERT INTO `t` VALUES ('a;b','it\\'s; here','it''s; there');".to_string(),
            "DROP TABLE IF EXISTS `u`;".to_string(),
        ]
    );
}

/// **What a store that has run for a while holds beyond the plain records, read
/// back through the served surface.** Each of these is a row the deployed build
/// wrote: a type named for a shipped kind, a handle two things have worn, a list
/// of handles under a key nobody declared, a message somebody decided is
/// unreadable, an archived thing, and a bot filled to the deployed build's boot
/// ceiling. The recording is the primary source; what each read answers here was
/// read off the upgraded store, not written from what it ought to say.
async fn assert_what_a_real_store_holds_reads_back(
    surface: &Surface,
    git_ref: &str,
    role_key: &str,
) {
    let fail = |what: &str, body: &str| -> ! {
        panic!("recorded at {git_ref}: {what} did not read back correctly: {body}")
    };
    let json_of = |what: &str, read: &str| -> serde_json::Value {
        serde_json::from_str(read).unwrap_or_else(|_| fail(what, read))
    };

    // A type a caller named `topic` sits beside the shipped kind of that name.
    let read = surface.call("start_here", json!({"brief": true})).await;
    let boot = json_of("the vocabulary", &read);
    let vocabulary = &boot["snapshot"]["vocabulary"];
    if !vocabulary["types"]
        .as_array()
        .is_some_and(|types| types.contains(&json!({"type": "topic"})))
        || boot["snapshot"]["entities"]["by_kind"]["topic"]
            .as_u64()
            .is_none_or(|held| held == 0)
    {
        fail("a type named topic beside the topic kind", &read);
    }

    // The handle two things have worn names the later one, and the thing it was
    // taken from is found at the handle it was renamed to. The field that holds
    // the handle reads back as the text it was written as: the boot could not
    // lower it, and said so.
    for (handle, name) in [
        ("thing:upgrade-fixture-namesake", "A Later Heir"),
        ("thing:upgrade-fixture-successor", "A Recorded Namesake"),
    ] {
        let read = surface.call("recall", json!({"subject": handle})).await;
        let parsed = json_of(handle, &read);
        if parsed["objects"][0]["id"] != handle || parsed["objects"][0]["name"] != name {
            fail(handle, &read);
        }
    }
    let read = surface
        .call(
            "recall",
            json!({"subject": "thing:upgrade-fixture-thing", "facts": true}),
        )
        .await;
    let fields = json_of("the thing's fields", &read)["objects"][0]["fields"].clone();
    if fields["upgrade_fixture_points_at"] != "thing:upgrade-fixture-namesake" {
        fail("the ambiguous handle left as the text written", &read);
    }
    // A list of handles under a key nobody declared reads back as written.
    if fields["upgrade_fixture_company"]
        != "person:upgrade-fixture-person, place:upgrade-fixture-place"
    {
        fail("the list of handles", &read);
    }

    // A quarantined message is counted apart and opens for nobody, and the
    // refusal carries the reason it was set aside with.
    let read = surface
        .call(
            "read_mailbox",
            json!({"counts_only": true, "sid": role_key}),
        )
        .await;
    let counted = json_of("the mailbox counts", &read);
    // No message in the recording was replaced, so the count is left out.
    if counted["counts"].get("superseded").is_some() {
        fail("no replaced message in the recorded box", &read);
    }
    let quarantined = &counted["quarantined"];
    let id = match (
        quarantined["count"].as_u64(),
        quarantined["ids"][0].as_str(),
    ) {
        (Some(1), Some(id)) => id.to_string(),
        _ => fail("one quarantined message", &read),
    };
    let read = surface
        .call("read_message", json!({"message_id": id, "sid": role_key}))
        .await;
    if json_of("the quarantined message", &read)["status"] != "blocked"
        || !read.contains("recorded as unreadable")
    {
        fail("the quarantined message", &read);
    }

    // An archived thing is read by its handle, says why, and is left out of the
    // default listing, which counts what it left out.
    let read = surface
        .call(
            "recall",
            json!({"subject": "thing:upgrade-fixture-archived"}),
        )
        .await;
    if json_of("the archived thing", &read)["objects"][0]["archived"]["reason"]
        != "recorded as no longer wanted"
    {
        fail("the archived thing", &read);
    }
    let read = surface.call("recall", json!({"kind": "thing"})).await;
    let listed = json_of("the things", &read);
    if listed["archived_excluded"].as_u64() != Some(1)
        || listed["objects"].as_array().is_none_or(|all| {
            all.iter()
                .any(|o| o["id"] == "thing:upgrade-fixture-archived")
        })
    {
        fail("the archived thing left out of the listing", &read);
    }

    // A bot filled to the deployed build's ceiling, whose rule the deployed
    // build let in without the room for its timestamp, still boots and serves its
    // whole charter and its rule.
    let read = surface
        .call(
            "start_here",
            json!({"bot": "upgrade-fixture-heavy", "brief": true}),
        )
        .await;
    let heavy = json_of("the heavy bot's boot", &read);
    let charter = heavy["identity"]["charter"].as_str().unwrap_or("");
    if heavy["identity"]["bot"]["id"] != "bot:upgrade-fixture-heavy"
        || heavy["identity"]["charter_elided"] != false
        || charter.is_empty()
        || !charter.chars().all(|c| c == 'x')
        || !read.contains("the heavy bot keeps its one rule")
        || heavy["session"]["sid"].as_str().is_none()
    {
        fail(
            "the heavy bot's boot",
            &read.chars().take(400).collect::<String>(),
        );
    }
    // A new starred rule on it is refused, and the refusal says how much room it
    // held back for the new record's timestamp.
    let sid = heavy["session"]["sid"].as_str().unwrap_or_default();
    let read = surface
        .call(
            "capture",
            json!({
                "subject": "bot:upgrade-fixture-heavy",
                "content": "one more rule", "provenance": "testimony",
                "fields": {"starred": "true"}, "sid": sid,
            }),
        )
        .await;
    let refused = json_of("a new rule on the heavy bot", &read);
    let kept = jiff::Timestamp::new(0, 123_456_789)
        .expect("a moment")
        .to_string()
        .len()
        - jiff::Timestamp::new(0, 0)
            .expect("a moment")
            .to_string()
            .len();
    if refused["status"] != "blocked" || refused["stamp_margin"] != kept {
        fail("a new rule refused naming the stamp margin", &read);
    }
}

/// **Every category the recording wrote, read back through the served
/// surface** — the second half of the proof. Startup succeeding is not
/// enough on its own: a stricter parse can let the server come up and still
/// fail the one row it was made stricter about the moment something asks
/// for it.
async fn assert_every_recorded_record_reads_back(
    surface: &Surface,
    git_ref: &str,
    role_holder: &str,
) {
    let fail = |what: &str, body: &str| -> ! {
        panic!("recorded at {git_ref}: {what} did not read back correctly: {body}")
    };

    // Entities of several kinds.
    for (kind, slug) in [
        ("person", "upgrade-fixture-person"),
        ("place", "upgrade-fixture-place"),
        ("thing", "upgrade-fixture-thing"),
    ] {
        let handle = format!("{kind}:{slug}");
        let read = surface
            .call("recall", json!({"subject": handle, "facts": true}))
            .await;
        let parsed: serde_json::Value =
            serde_json::from_str(&read).unwrap_or_else(|_| fail(&handle, &read));
        if parsed["objects"][0]["id"] != handle {
            fail(&handle, &read);
        }
    }

    // The fact with fields, an edge, and a stated provenance.
    let read = surface
        .call(
            "recall",
            json!({"subject": "person:upgrade-fixture-person", "facts": true}),
        )
        .await;
    let parsed: serde_json::Value =
        serde_json::from_str(&read).unwrap_or_else(|_| fail("the recorded fact", &read));
    let facts = parsed["objects"][0]["facts"]
        .as_array()
        .unwrap_or_else(|| fail("the recorded fact's own list", &read));
    let landed = facts
        .iter()
        .find(|f| f["content"] == "lives at the recorded place");
    let Some(landed) = landed else {
        fail("the recorded fact", &read);
    };
    if landed["provenance"] != "testimony"
        || landed["edge"]["object"] != "place:upgrade-fixture-place"
        || landed["fields"]["since"] != "2026-01-01"
        // A claim written before the bags were kept apart was an own field that
        // reached, and it reads as it always did: under `fields`, with no `sets`.
        || !landed["sets"].is_null()
    {
        fail("the recorded fact's provenance, edge or fields", &read);
    }

    // **A reference-typed value, a claim worked out from another, and a
    // merge** — the three shapes an upgrade of the storage has to carry and
    // an older recording never held.
    let read = surface
        .call(
            "recall",
            json!({"subject": "person:upgrade-fixture-person", "facts": true}),
        )
        .await;
    let parsed: serde_json::Value =
        serde_json::from_str(&read).unwrap_or_else(|_| fail("the recorded claims", &read));
    let facts = parsed["objects"][0]["facts"]
        .as_array()
        .unwrap_or_else(|| fail("the recorded claims' own list", &read));
    let lived = facts
        .iter()
        .find(|f| f["content"] == "lives at the recorded place")
        .unwrap_or_else(|| fail("the claim a later one is worked out from", &read));
    let visited = facts
        .iter()
        .find(|f| f["content"] == "visited the recorded place")
        .unwrap_or_else(|| fail("the claim that holds a reference", &read));
    if visited["fields"]["venue"] != "place:upgrade-fixture-place" {
        fail("the reference-typed value", &read);
    }
    if visited["derived_from"].is_null() || visited["derived_from"] != lived["address"] {
        fail("the derived_from pointer", &read);
    }
    // **The survivor holds the duplicate's claim and the account of the
    // merge**, and the duplicate's own handle still resolves, as a status that
    // names the survivor.
    let read = surface
        .call(
            "recall",
            json!({"subject": "thing:upgrade-fixture-thing", "facts": true}),
        )
        .await;
    if !read.contains("the twin carried a note") || !read.contains("recorded as one thing") {
        fail("the merge", &read);
    }
    let read = surface
        .call(
            "recall",
            json!({"subject": "thing:recorded-twin", "facts": true}),
        )
        .await;
    let parsed: serde_json::Value =
        serde_json::from_str(&read).unwrap_or_else(|_| fail("the merged handle", &read));
    // **Served as a status naming the survivor, never as an empty thing.**
    if parsed["objects"][0]["id"] != "thing:recorded-twin"
        || parsed["objects"][0]["status"] != "merged"
        || parsed["objects"][0]["merged_into"] != "thing:upgrade-fixture-thing"
        || read.contains("the twin carried a note")
    {
        fail("the merged handle", &read);
    }

    // The declared type is still in the instance's own vocabulary.
    let read = surface.call("start_here", json!({"brief": true})).await;
    if !read.contains("upgrade-fixture-type") {
        fail("the declared type", &read);
    }
    // The thought: an active, connection-edged claim on the bot's own
    // handle, still readable as one of its own thoughts.
    let read = surface
        .call("recall", json!({"subject": "bot:assistant", "facts": true}))
        .await;
    if !read.contains("a recorded thought, live in the room") {
        fail("the recorded thought", &read);
    }

    // **An anonymous boot of the upgraded store is within the ceiling.** The
    // snapshot is what grows with a store, and a boot that sizes its essay as
    // text overshoots as soon as the snapshot leaves it no spare characters.
    let anonymous = surface.call("start_here", json!({})).await;
    let ceiling = jojobot_domain::text::BOOT_ANSWER.budget;
    if anonymous.chars().count() > ceiling {
        fail(
            "an anonymous boot within the ceiling",
            &format!("{} characters against {ceiling}", anonymous.chars().count()),
        );
    }

    // The role-claim fields: the boot carried them onto the role object, and the
    // bot holds none of the old keys.
    let read = surface
        .call("recall", json!({"subject": "bot:assistant"}))
        .await;
    let parsed: serde_json::Value =
        serde_json::from_str(&read).unwrap_or_else(|_| fail("the role-claim fields", &read));
    if parsed["objects"][0]["fields"]
        .as_object()
        .is_some_and(|fields| fields.keys().any(|key| key.starts_with("role/")))
    {
        fail("the bot holding no key of the old shape", &read);
    }
    let read = surface
        .call("recall", json!({"subject": "role:upgrade-fixture-holder"}))
        .await;
    let parsed: serde_json::Value =
        serde_json::from_str(&read).unwrap_or_else(|_| fail("the role-claim fields", &read));
    // **The holder is the session the recording booted as, recorded beside
    // the dump** — a check that any non-empty value passes would pass on a
    // field the upgrade had rewritten to garbage.
    if role_holder.is_empty() || parsed["objects"][0]["fields"]["holder"] != role_holder {
        fail("the role-claim fields", &read);
    }

    // **A mail search names its caller**: an anonymous call reads no bot's
    // mail, and the assistant sees the boxes below it on the chart.
    let booted = surface
        .call(
            "start_here",
            json!({"bot": "assistant", "brief": true, "resume": "new"}),
        )
        .await;
    let booted: serde_json::Value =
        serde_json::from_str(&booted).unwrap_or_else(|_| fail("booting to verify", &booted));
    let sid = booted["session"]["sid"]
        .as_str()
        .unwrap_or_else(|| fail("booting to verify", &booted.to_string()));

    // Mail in each of its three states — read through search, since a
    // message this binary did not send is invisible to list_sent, and
    // read_mailbox drains only the caller's own live box.
    for (needle, state) in [
        ("left new", "new"),
        ("will be read", "read"),
        ("will be processed", "processed"),
    ] {
        let read = surface
            .call(
                "search",
                json!({"query": needle, "include_mail": true, "limit": 5, "sid": sid}),
            )
            .await;
        // **The state rides on the hit as its own key**: the state word is a
        // substring of its own needle, so the bare word proves nothing.
        if !read.contains(needle) || !read.contains(&format!("\"state\":\"{state}\"")) {
            fail(&format!("the {state} mail message"), &read);
        }
        // **The sender is the bot's handle**, not an id and not nothing.
        if !read.contains("\"sender\":\"bot:assistant\"") {
            fail(&format!("the sender of the {state} mail message"), &read);
        }
        // **Mail written before a message could replace another replaces
        // nothing and is replaced by nothing**, and says neither. The keys are
        // left out of a message they do not apply to.
        if read.contains("\"supersedes\"") || read.contains("\"superseded_by\"") {
            fail(&format!("the {state} mail message replaces nothing"), &read);
        }
    }

    // The wrapped session — `list_runs` is the direct read on a bot's own
    // runs and their state, attributed to the caller's own sid.
    let read = surface
        .call("list_runs", json!({"sid": sid, "limit": 30}))
        .await;
    let parsed: serde_json::Value =
        serde_json::from_str(&read).unwrap_or_else(|_| fail("the wrapped session", &read));
    let runs = parsed["runs"]
        .as_array()
        .unwrap_or_else(|| fail("the wrapped session's own runs list", &read));
    // The recording wrapped its own run and left a second one open, so the
    // list holds both states.
    if !runs.iter().any(|run| run["state"] == "wrapped") {
        fail("the wrapped session's own state", &read);
    }
    // **The starred rule rides the boot** of the identity it was written on.
    // The boot that makes the offer carries it; the answer to the offer, which
    // the boot above is, leaves the rules out.
    let offering = surface
        .call("start_here", json!({"bot": "assistant", "brief": true}))
        .await;
    let offering: serde_json::Value = serde_json::from_str(&offering)
        .unwrap_or_else(|_| fail("the assistant's boot that makes the offer", &offering));
    if !offering["identity"]["rules"]
        .as_array()
        .is_some_and(|rules| {
            rules
                .iter()
                .any(|rule| rule["content"] == "the recorder keeps its recording rule")
        })
    {
        fail(
            "the starred rule on the assistant's boot",
            &offering.to_string(),
        );
    }
    assert_the_newer_shapes_read_back(surface, git_ref).await;
    // **What this build newly interprets, read from records the older build
    // wrote as free text, and held on the next write.**
    assert_the_project_keys_and_the_due_day_read_back_and_bind(surface, git_ref, sid).await;
}

/// **A project, work filed under it and a due day the older build stored, all
/// written by the older build.**
///
/// Each is read back as written. Then two writes go through the served surface:
/// a status the project lists lands, and a status it does not list is refused.
/// The refusal is what shows the build's own `project` keys hold the next write.
async fn assert_the_project_keys_and_the_due_day_read_back_and_bind(
    surface: &Surface,
    git_ref: &str,
    sid: &str,
) {
    let fail = |what: &str, body: &str| -> ! {
        panic!("recorded at {git_ref}: {what} did not read back correctly: {body}")
    };
    let fields_of = |read: &str, what: &str| -> serde_json::Value {
        let parsed: serde_json::Value =
            serde_json::from_str(read).unwrap_or_else(|_| fail(what, read));
        if parsed["objects"][0]["id"].is_null() {
            fail(what, read);
        }
        parsed["objects"][0]["fields"].clone()
    };

    let read = surface
        .call(
            "recall",
            json!({"subject": "project:upgrade-fixture-project"}),
        )
        .await;
    let project = fields_of(&read, "the recorded project");
    if project["status"] != "now"
        || !project["columns"]
            .as_str()
            .is_some_and(|columns| columns.contains("review") && columns.contains("someday"))
    {
        fail("the recorded project's status and columns", &read);
    }

    let read = surface
        .call("recall", json!({"subject": "work:upgrade-fixture-task"}))
        .await;
    let task = fields_of(&read, "the recorded task");
    if task["status"] != "review"
        || task["owner"] != "person:upgrade-fixture-person"
        || task["depends_on"] != "work:upgrade-fixture-prior"
    {
        fail("the recorded task's status, owner and dependency", &read);
    }

    let read = surface
        .call("recall", json!({"subject": "thing:upgrade-fixture-thing"}))
        .await;
    let thing = fields_of(&read, "the thing with a stored due day");
    if thing["due_on"] != "2026-12-01" {
        fail("the stored due day", &read);
    }

    // **An edit that sets another key leaves the stored due day where it was**,
    // and is not refused because of it. The record is testimony an older build
    // wrote, so the key is one that only describes the record: a value field on
    // it is the operator's, and the gate's legacy case holds that refusal.
    let read = surface
        .call(
            "recall",
            json!({"subject": "thing:upgrade-fixture-thing", "facts": true}),
        )
        .await;
    let parsed: serde_json::Value =
        serde_json::from_str(&read).unwrap_or_else(|_| fail("the thing's own records", &read));
    let address = parsed["objects"][0]["facts"]
        .as_array()
        .and_then(|facts| {
            facts
                .iter()
                .find(|f| f["content"] == "a day kept under decide_by")
        })
        .and_then(|fact| fact["address"].as_str())
        .unwrap_or_else(|| fail("the record carrying the stored due day", &read))
        .to_string();
    let landed = surface
        .call(
            "update_fact",
            json!({"address": address, "fields": {"purpose": "a note on the day"}, "sid": sid}),
        )
        .await;
    if landed.contains("\"status\":\"blocked\"") {
        fail("an edit beside the stored due day", &landed);
    }
    let read = surface
        .call(
            "recall",
            json!({"subject": "thing:upgrade-fixture-thing", "facts": true}),
        )
        .await;
    let parsed: serde_json::Value =
        serde_json::from_str(&read).unwrap_or_else(|_| fail("the thing after the edit", &read));
    if parsed["objects"][0]["fields"]["due_on"] != "2026-12-01"
        || !read.contains("a note on the day")
    {
        fail("the due day beside an edit that set another key", &read);
    }

    // The next write lands whatever its word, and the answer names the project's
    // own list, which the older build wrote and this one reads unchanged.
    let landed = surface
        .call(
            "capture",
            json!({"subject": "work:upgrade-fixture-task", "content": "waiting on a review",
                   "provenance": "testimony", "sets": {"status": "waiting"}, "sid": sid}),
        )
        .await;
    if landed.contains("\"status\":\"blocked\"") {
        fail("a status the project lists", &landed);
    }
    let unlisted = surface
        .call(
            "capture",
            json!({"subject": "work:upgrade-fixture-task", "content": "an unlisted status",
                   "provenance": "testimony", "sets": {"status": "somewhere-else"},
                   "sid": sid}),
        )
        .await;
    if unlisted.contains("\"status\":\"blocked\"")
        || !unlisted.contains("status_word_note")
        || !unlisted.contains("review")
    {
        fail(
            "an unlisted status landing with the project's columns named",
            &unlisted,
        );
    }
    let unlisted = surface
        .call(
            "capture",
            json!({"subject": "project:upgrade-fixture-project", "content": "an unlisted status",
                   "provenance": "testimony", "sets": {"status": "somewhere-else"},
                   "sid": sid}),
        )
        .await;
    if unlisted.contains("\"status\":\"blocked\"") || !unlisted.contains("status_word_note") {
        fail(
            "the project's own keys holding a status it does not list",
            &unlisted,
        );
    }
    // **The columns the older build wrote are where they were** after both writes.
    let read = surface
        .call(
            "recall",
            json!({"subject": "project:upgrade-fixture-project"}),
        )
        .await;
    let project_after = fields_of(&read, "the project after the writes");
    if project_after["columns"] != project["columns"] {
        fail("the recorded columns after the writes", &read);
    }
}

/// **The shapes an older fixture was missing, each read back as the older
/// build wrote it.** A claim read out of a system of record, a handle under a
/// key nothing declares between two bots, the instance's own zone, and a piece
/// of work at `done`.
async fn assert_the_newer_shapes_read_back(surface: &Surface, git_ref: &str) {
    let fail = |what: &str, body: &str| -> ! {
        panic!("recorded at {git_ref}: {what} did not read back correctly: {body}")
    };
    let read_of = |read: &str, what: &str| -> serde_json::Value {
        serde_json::from_str(read).unwrap_or_else(|_| fail(what, read))
    };

    // The claim read out of a system of record keeps its provenance and the
    // system it names.
    let read = surface
        .call(
            "recall",
            json!({"subject": "place:upgrade-fixture-place", "facts": true}),
        )
        .await;
    let parsed = read_of(&read, "the recorded observation");
    let observed = parsed["objects"][0]["facts"]
        .as_array()
        .and_then(|facts| {
            facts
                .iter()
                .find(|f| f["content"] == "the recorded place opens at nine")
        })
        .unwrap_or_else(|| fail("the recorded observation", &read));
    if observed["provenance"] != "observation"
        || observed["fields"]["read_from"] != "the recorded place's page"
    {
        fail("the observation's provenance or the system it names", &read);
    }

    // The handle under an undeclared key is served as the handle.
    let read = surface
        .call("recall", json!({"subject": "bot:assistant"}))
        .await;
    let parsed = read_of(&read, "the reports_to field");
    if parsed["objects"][0]["fields"]["reports_to"] != "bot:upgrade-fixture-lead" {
        fail("the handle under reports_to", &read);
    }
    // **A handle the older build kept as the text it was sent** is served as
    // the handle.
    if parsed["objects"][0]["fields"]["pairs_with"] != "bot:upgrade-fixture-lead" {
        fail("the handle under a key nothing declares", &read);
    }

    // The instance's own record keeps the zone it works in.
    let read = surface
        .call("recall", json!({"subject": "topic:instance"}))
        .await;
    let parsed = read_of(&read, "the instance record");
    if parsed["objects"][0]["fields"]["timezone"] != "America/New_York" {
        fail("the instance's zone", &read);
    }

    // The finished piece of work is still finished.
    let read = surface
        .call("recall", json!({"subject": "work:upgrade-fixture-prior"}))
        .await;
    let parsed = read_of(&read, "the finished work");
    if parsed["objects"][0]["fields"]["status"] != "done" {
        fail("the finished work's status", &read);
    }
}

/// **A store upgraded into the voucher kind holds the kind and no voucher.**
/// The kind arrives with the boot's own seed, and nothing writes a voucher on
/// the way: the gate is open until a later release issues the first one.
async fn assert_the_voucher_kind_arrives_and_no_voucher_exists(surface: &Surface, git_ref: &str) {
    let read = surface
        .call("list_entities", json!({"kind": "voucher"}))
        .await;
    let parsed: serde_json::Value = serde_json::from_str(&read).unwrap_or_else(|_| {
        panic!("recorded at {git_ref}: the voucher listing did not read back: {read}")
    });
    assert_eq!(
        parsed["count"], 0,
        "recorded at {git_ref}: a store upgraded into the voucher kind holds a voucher: {read}"
    );
}

fn links_the_raw_writes_imply(writes: Vec<Link>) -> std::collections::BTreeSet<Link> {
    let mut links = std::collections::BTreeSet::new();
    for (entity, key, ordinal, value) in writes {
        for item in value.split(',') {
            if let Some(target) = item.trim().strip_prefix("@#").filter(|id| !id.is_empty()) {
                links.insert((entity.clone(), key.clone(), ordinal, target.to_string()));
            }
        }
    }
    links
}

#[test]
fn the_raw_link_oracle_reads_only_marks_in_each_item() {
    let row =
        |key: &str, ordinal, value: &str| ("held001".into(), key.into(), ordinal, value.into());
    let writes = vec![
        row("looks_at", 1, "view:colleagues"),
        row("looks_at", 2, "@#red001, kitchen, @#red002, @#red001, @#"),
        row("links", 3, "@#view:colleagues"),
        row("links", 4, "red003"),
        row("links", 5, "@#red004"),
    ];
    assert_eq!(
        links_the_raw_writes_imply(writes),
        std::collections::BTreeSet::from([
            row("looks_at", 2, "red001"),
            row("looks_at", 2, "red002"),
            row("links", 3, "view:colleagues"),
            row("links", 5, "red004"),
        ])
    );
}

/// **What a real store's pool logs when a statement runs past the alert
/// threshold, and four other lines logged beside it.** The slow statement is a
/// real one: `SLEEP` against the store, through the pool the binary builds its
/// own the same way, so the line is the one sqlx writes and not one invented
/// for the case. Every line carries `label`, so a sibling case's log in the
/// store's one global sink is not read as this case's.
async fn lines_logged_around_a_slow_statement(label: &str) -> Vec<String> {
    let state_dir =
        jojobot_adapters::testing::scratch_path(&format!("jojobot-upgrade-gate-{label}"));
    std::fs::create_dir_all(&state_dir).expect("a scratch directory");
    let _scratch = Scratch(state_dir.clone());
    // `free_port` installs the store's log sink, the process's one global
    // subscriber, before the store starts.
    let store = Dolt::start(&state_dir.join("db"), free_port())
        .await
        .expect("a fresh store comes up");
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "SELECT SLEEP(1.3) /* {label} */"
    )))
    .execute(store.pool())
    .await
    .expect("the slow statement runs");
    tracing::warn!("{label} a boot step degraded");
    tracing::warn!(target: "sqlx::query", "{label} an alert of another kind");
    tracing::warn!(
        target: "jojobot_adapters::dolt",
        "{label} slow statement: execution time exceeded alert threshold"
    );
    tracing::error!("{label} a pass could not finish");
    jojobot_adapters::testing::store_log()
        .lines()
        .filter(|line| line.contains(label))
        .map(str::to_string)
        .collect()
}

/// The warning a boot logs when it finds no snapshot, as a boot of the binary wrote
/// it (the shape a real boot printed, with its timestamp and target).
/// **The comparison that ignores the log ignores its snapshot too, and nothing else.**
#[test]
fn a_dump_without_the_log_keeps_every_table_but_the_log_and_its_snapshot() {
    let dump = "CREATE TABLE `log_snapshot` (`slot` varchar(32));\n\
                INSERT INTO `log_snapshot` (`slot`) VALUES ('alpha');\n\
                INSERT INTO `event_log` (`slot`) VALUES ('beta');\n\
                INSERT INTO `fact` (`entity`) VALUES ('gamma');\n\
                INSERT INTO `fact` (`entity`) VALUES ('names `event_log` and `log_snapshot`');";
    let kept = without_the_log(dump);
    assert!(kept.contains("CREATE TABLE `log_snapshot`"), "{kept}");
    assert!(!kept.contains("INSERT INTO `log_snapshot`"), "{kept}");
    assert!(!kept.contains("INSERT INTO `event_log`"), "{kept}");
    assert!(kept.contains("INSERT INTO `fact`"), "{kept}");
    assert!(
        kept.contains("names `event_log` and `log_snapshot`"),
        "a row of another table that names the two tables is data and stays: {kept}"
    );
}

const THE_NO_SNAPSHOT_LINE: &str = "2026-11-10T12:57:34.178514Z  WARN jojobot_adapters::log_snapshot: SNAPSHOT NOT USED — the boot replays the whole log, not a fast boot reason=\"none_held\"";

/// **The first boot over a recording that holds no snapshot may warn that none was
/// used, at most once, naming `none_held`.** The recording the last deployed build
/// made holds none. A log with history replays the whole of it and warns; a log with
/// none logs at info and does not. The gate lets the one warning through, accepts a
/// boot that did not warn, and fails a boot that warned twice or named another
/// reason.
#[test]
fn a_boot_over_a_store_with_no_snapshot_may_warn_once_naming_none_held() {
    let said = vec![THE_NO_SNAPSHOT_LINE.to_string()];
    let may = warnings_a_boot_may_log(&[], false);
    assert!(
        degradations(&said, false, &may).is_empty(),
        "the warning that no snapshot was used counted as a degraded boot"
    );
    assert_eq!(check_the_no_snapshot_warning(&said, false), Ok(()));
    assert_eq!(
        check_the_no_snapshot_warning(&[], false),
        Ok(()),
        "a boot over an empty history, which does not warn, failed"
    );
    let twice = vec![said[0].clone(), said[0].clone()];
    assert!(
        check_the_no_snapshot_warning(&twice, false).is_err(),
        "a boot that said it twice passed"
    );
    let other = vec![THE_NO_SNAPSHOT_LINE.replace("none_held", "fingerprint")];
    assert!(
        check_the_no_snapshot_warning(&other, false).is_err(),
        "a boot that named another reason passed"
    );
}

/// **A boot over a store that holds a snapshot may not warn that none was used.**
/// The warning is then a degradation like any other, so a second boot that lost the
/// snapshot the first one published fails the gate.
#[test]
fn a_boot_over_a_store_with_a_snapshot_may_not_warn_that_none_was_used() {
    let said = vec![THE_NO_SNAPSHOT_LINE.to_string()];
    let may = warnings_a_boot_may_log(&[], true);
    assert_eq!(
        degradations(&said, false, &may).len(),
        1,
        "the warning was let through over a store that holds a snapshot"
    );
    assert!(check_the_no_snapshot_warning(&said, true).is_err());
    assert_eq!(check_the_no_snapshot_warning(&[], true), Ok(()));
}

/// **The slow-statement alert is not a failed boot, and every other warning and
/// every error still fails the gate.** On a busy machine a statement of the boot
/// runs past sqlx's alert threshold and sqlx says so at warning level; the gate
/// lets exactly that line through, by its target and its message. A warning from
/// the same target with another message,
/// the alert's own message from another target, a warning from anywhere else
/// and an error are each a degradation, and the alert in the same log is not.
#[tokio::test]
async fn any_other_warning_or_error_is_still_a_degradation_beside_the_alert() {
    let logged = lines_logged_around_a_slow_statement("slow-alert-beside").await;
    assert!(
        logged
            .iter()
            .any(|line| line.contains("sqlx::query: slow statement")),
        "sqlx logged no slow-statement alert, so this proves nothing: {logged:?}"
    );
    let failing = degradations(&logged, false, &[]);
    assert_eq!(
        failing.len(),
        4,
        "the four other lines fail, and only they: {logged:?}"
    );
    assert!(
        failing
            .iter()
            .all(|line| !line.contains("sqlx::query: slow statement")),
        "the alert was counted as a degradation: {failing:?}"
    );
    for said in [
        "a boot step degraded",
        "an alert of another kind",
        "execution time exceeded alert threshold",
        "a pass could not finish",
    ] {
        assert!(
            failing.iter().any(|line| line.contains(said)),
            "{said:?} did not fail the gate: {failing:?}"
        );
    }
}

/// **What a real pool logs when a connection takes longer to acquire than its
/// slow-acquire threshold, and three other lines logged beside it.** The pool is
/// opened onto a fresh store with a threshold no acquire can meet, so the line is
/// the one sqlx writes and not one invented for the case. The real line carries
/// no label, so the threshold is the case's own mark: a sibling case's pool
/// keeps the default and is not read as this case's. The three others carry
/// `label`.
async fn lines_logged_around_a_slow_acquire(label: &str, threshold: Duration) -> Vec<String> {
    let state_dir =
        jojobot_adapters::testing::scratch_path(&format!("jojobot-upgrade-gate-{label}"));
    std::fs::create_dir_all(&state_dir).expect("a scratch directory");
    let _scratch = Scratch(state_dir.clone());
    let port = free_port();
    let _store = Dolt::start(&state_dir.join("db"), port)
        .await
        .expect("a fresh store comes up");
    let pool = sqlx::mysql::MySqlPoolOptions::new()
        .acquire_slow_threshold(threshold)
        .connect(&format!("mysql://root@127.0.0.1:{port}"))
        .await
        .expect("a pool onto the store");
    drop(pool.acquire().await.expect("a connection is acquired"));
    tracing::warn!(target: "sqlx::pool::acquire", "{label} an alert of another message");
    tracing::warn!(
        target: "sqlx::query",
        "acquired connection, but time to acquire exceeded slow threshold {label}"
    );
    tracing::warn!("{label} a boot step degraded");
    let mark = format!("slow_acquire_threshold_secs={:?}", threshold.as_secs_f64());
    jojobot_adapters::testing::store_log()
        .lines()
        .filter(|line| line.contains(label) || line.contains(&mark))
        .map(str::to_string)
        .collect()
}

/// **The slow-acquire alert is not a failed boot, and every other warning still
/// fails the gate.** On a busy machine a connection of the boot takes longer to
/// acquire than sqlx's threshold and sqlx says so at warning level; the gate lets
/// exactly that line through, by its target and its message. A warning from the
/// same target with another message, the alert's own message from another target
/// and a warning from anywhere else are each a degradation, and the alert in the
/// same log is not.
#[tokio::test]
async fn any_other_warning_is_still_a_degradation_beside_the_acquire_alert() {
    let logged =
        lines_logged_around_a_slow_acquire("slow-acquire-beside", Duration::from_micros(9)).await;
    assert!(
        logged
            .iter()
            .any(|line| line.contains("sqlx::pool::acquire: acquired connection")),
        "sqlx logged no slow-acquire alert, so this proves nothing: {logged:?}"
    );
    let failing = degradations(&logged, false, &[]);
    assert_eq!(
        failing.len(),
        3,
        "the three other lines fail, and only they: {logged:?}"
    );
    assert!(
        failing
            .iter()
            .all(|line| !line.contains("sqlx::pool::acquire: acquired connection")),
        "the alert was counted as a degradation: {failing:?}"
    );
    for said in [
        "an alert of another message",
        "exceeded slow threshold slow-acquire-beside",
        "a boot step degraded",
    ] {
        assert!(
            failing.iter().any(|line| line.contains(said)),
            "{said:?} did not fail the gate: {failing:?}"
        );
    }
}

/// The claim of the holder with these words, as a recall serves it.
fn the_claim_saying<'a>(read: &'a serde_json::Value, words: &str) -> &'a serde_json::Value {
    read["objects"][0]["facts"]
        .as_array()
        .and_then(|facts| facts.iter().find(|fact| fact["content"] == words))
        .unwrap_or_else(|| panic!("the holder has no claim saying {words:?}: {read}"))
}

/// **A pointer at a record the build supplies is valid, and the boot says nothing
/// about it.** The recording holds an edge, a ref and a parent at shipped views,
/// which have no row of their own. A boot that read one as a stale handle would
/// log an error naming it, and `boot_current` holds every boot to no error line.
/// The pointers also read back as they were written, so a boot that dropped them
/// to stay quiet is not a pass.
#[tokio::test]
async fn a_pointer_at_a_record_the_build_supplies_boots_quiet_and_reads_back() {
    let Restored {
        scratch,
        state_dir,
        store_port,
        git_ref,
        ..
    } = restore_a_fixture(&fixture_dir(), "supplied-pointers").await;
    let booted = boot_current(&state_dir, store_port, &git_ref).await;
    let surface = Surface::connect(&format!("http://127.0.0.1:{}/mcp", booted.http_port))
        .await
        .expect("connecting to the current binary");
    let read: serde_json::Value = serde_json::from_str(
        &surface
            .call("recall", json!({"subject": FOLD_HOLDER, "facts": true}))
            .await,
    )
    .expect("the holder reads");
    let child: serde_json::Value = serde_json::from_str(
        &surface
            .call("recall", json!({"subject": SUPPLIED_CHILD}))
            .await,
    )
    .expect("the child reads");
    booted.stop().await;

    assert_eq!(
        the_claim_saying(&read, "keeps an eye on the colleagues view")["edge"]["object"],
        "view:colleagues",
        "recorded at {git_ref}: {read}"
    );
    assert_eq!(
        the_claim_saying(&read, "mentions the loops view among its refs")["refs"][0],
        "view:loops",
        "recorded at {git_ref}: {read}"
    );
    assert_eq!(
        child["objects"][0]["parent"], "view:ready",
        "recorded at {git_ref}: {child}"
    );
    drop(scratch);
}

/// **A reference-typed field that names a record the build supplies is valid, and
/// a boot says nothing about it.** The recording holds such a field, on a key
/// declared to hold a reference to anything. The record has no row to resolve
/// through, and a boot that read the value as a stale handle would log an error
/// naming it. The field reads back as the record. The reference lowering pass
/// this case once made owed again was removed as a finished boot pass
/// (c212aee21, in deploy-9.3.2), so the recording holds no marker for it.
#[tokio::test]
async fn a_reference_field_naming_a_supplied_record_boots_quiet_and_reads_back() {
    let Restored {
        scratch,
        state_dir,
        store_port,
        git_ref,
        held_before,
        ..
    } = restore_a_fixture(&fixture_dir(), "supplied-reference").await;
    // **The recording holds the field**, read from the log before the boot.
    assert!(
        held_before
            .iter()
            .any(|(handle, key, _)| handle == FOLD_HOLDER && key == "looks_at"),
        "recorded at {git_ref}: the recording holds the field"
    );

    let booted = boot_current(&state_dir, store_port, &git_ref).await;
    let surface = Surface::connect(&format!("http://127.0.0.1:{}/mcp", booted.http_port))
        .await
        .expect("connecting to the current binary");
    let read: serde_json::Value = serde_json::from_str(
        &surface
            .call("recall", json!({"subject": FOLD_HOLDER}))
            .await,
    )
    .expect("the holder reads");
    booted.stop().await;
    assert_eq!(
        read["objects"][0]["fields"]["looks_at"], "view:colleagues",
        "recorded at {git_ref}: {read}"
    );
    drop(scratch);
}

/// **The first boot over a store the deployed build filled says nothing is wrong,
/// and the later boots log nothing at all.** The store's pass markers are set, so
/// the passes that already ran take their settled branch, and the passes this
/// build adds run once. `boot_current` holds every boot to no warning and no error
/// line; this case names the property and boots until it has seen it three times.
/// **The one warning the first boot may log is that it used no snapshot**: the
/// store holds history and no snapshot, so that boot replays the whole log and says
/// so. It publishes a snapshot, so the second and third boots may not log even that.
#[tokio::test]
async fn the_boots_over_a_store_the_deployed_build_filled_log_no_warning_and_no_error() {
    let Restored {
        scratch,
        state_dir,
        store_port,
        git_ref,
        ..
    } = restore_a_fixture(&fixture_dir(), "no-noise").await;
    let mut dumps = Vec::new();
    for boot in 1..=3 {
        let booted = boot_current(&state_dir, store_port, &git_ref).await;
        let log = booted.log.clone();
        booted.stop().await;
        let allowed: &[&str] = if boot == 1 {
            &[NO_SNAPSHOT_WARNING]
        } else {
            &[]
        };
        let noisy = degradations(&log, false, allowed);
        assert!(
            noisy.is_empty(),
            "boot {boot} over the store recorded at {git_ref} logged: {noisy:?}"
        );
        dumps.push(dump_store(&state_dir).await);
    }
    // **And a boot that has nothing left to do writes nothing**: the second and
    // the third leave the store as the first left it.
    assert!(
        dumps[1] == dumps[0] && dumps[2] == dumps[1],
        "a later boot over the store recorded at {git_ref} changed it: {} lines after the \
         first boot, {} after the second, {} after the third",
        dumps[0].lines().count(),
        dumps[1].lines().count(),
        dumps[2].lines().count()
    );
    drop(scratch);
}

/// **A run with hundreds of the deployed build's per-write rows boots inside the
/// time a boot is given.** The recording holds one run with a long history. The
/// case states the size of it from the store, boots, and holds the boot to the
/// time the gate gives a boot (the serving line has to appear). It asserts no
/// shorter wall time: a bound under that deadline flakes on a loaded host.
#[tokio::test]
async fn a_boot_over_a_run_with_a_long_history_reaches_its_serving_line() {
    let Restored {
        scratch,
        state_dir,
        store_port,
        git_ref,
        ..
    } = restore_a_fixture(&fixture_dir(), "long-history").await;
    let mut store = open_the_store(&state_dir, store_port).await;
    let (longest_run, rows): (String, i64) = sqlx::query_as(
        "SELECT session, COUNT(*) AS n FROM session_write GROUP BY session ORDER BY n DESC LIMIT 1",
    )
    .fetch_one(store.pool())
    .await
    .expect("the longest run reads");
    store.stop().await;
    assert!(
        rows >= 200,
        "the recording holds a run with a long history, or this proves nothing: {longest_run} \
         holds {rows} rows"
    );

    let booted = boot_current(&state_dir, store_port, &git_ref).await;
    booted.stop().await;
    drop(scratch);
}

/// **Import the store's rows when its log holds no import, and do nothing when it does.**
/// The head boot refuses a store that holds rows and no import, so a case that planted
/// rows after the restore has them imported here, just before the boot.
async fn import_what_is_owed(pool: &sqlx::MySqlPool) {
    // A log that holds the import is left exactly as it is, schema included: the boot over
    // it is the upgrade the case measures.
    if jojobot_adapters::claims_import::claims_import_done(
        &jojobot_adapters::writer::Writer::default(),
        pool,
    )
    .await
    .expect("the log is read")
    {
        return;
    }
    // The head's schema first, as the boot applies it before it reads a row.
    jojobot_adapters::dolt::migrate::run(pool)
        .await
        .expect("the head schema applies");
    // The boot loads the kind set before it reads a row; so does the import here.
    jojobot_adapters::claims_import::import_claims_once(
        &jojobot_adapters::writer::Writer::default(),
        pool,
        &jojobot_mcp::provisions(),
        jiff::Timestamp::now(),
    )
    .await
    .expect("the planted rows are imported");
}

/// **Remove the rows of the snapshot table.** A store a build with the snapshot table has
/// booted keeps it there; a recording of an earlier build has no such table, and that is not a
/// failure.
async fn remove_the_snapshot_table_rows(pool: &sqlx::MySqlPool) {
    match sqlx::query("DELETE FROM log_snapshot").execute(pool).await {
        Ok(_) => {}
        Err(sqlx::Error::Database(refusal)) if refusal.message().contains("table not found") => {}
        Err(other) => panic!("the snapshot table's rows could not be removed: {other}"),
    }
}
