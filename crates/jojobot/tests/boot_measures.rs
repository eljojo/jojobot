//! **What a boot costs over a log with a tail, in each state its snapshot can be
//! in, and that an orderly stop leaves a snapshot the next boot loads.** Each case
//! spawns the real binary over a store it prepared, times process start to the
//! first answer of `/healthz`, reads the peak resident memory of the server and its store, and
//! prints one line. The release promises a boot under [`BOOT_BOUND`] and a process
//! under [`memory_bound_kib`] (the `memoryMax` of the NixOS module). **Only the memory
//! bound fails a case**, with the measured number, on both boots. The wall time and the
//! cpu time of each boot are reported against [`BOOT_BOUND`] on every run and never fail
//! it, because wall time moves with the runner.
//!
//! The store is the one the last deployed build recorded (`UPGRADE_FIXTURE_DIR`,
//! as for the upgrade gate), booted once by the binary under test, with [`EVENTS`]
//! teaching events appended to its log, so a boot that
//! replays the log has real work to do. It is built here and never committed
//! (rule 661). Each case appends its numbers and the server's own timed boot steps
//! to `target/bar/boot-measures.log`, with the counts of things, messages and log
//! events, so a reader of the run knows what size was measured.

use std::io::{BufRead, Read, Write};
use std::net::TcpStream;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use jojobot_adapters::dolt::Dolt;
use jojobot_adapters::dolt_log::DoltLog;
use jojobot_adapters::log_snapshot::take_snapshot;
use jojobot_adapters::testing::{Scratch, free_port, split_sql_statements};
use jojobot_adapters::writer::Writer;
use jojobot_domain::log::{BatchId, LogStore, Position, SealedBatch};
use jojobot_domain::teaching::events::{RunId, TeachingEvent};

/// The release's boot promise.
const BOOT_BOUND: Duration = Duration::from_secs(20);

/// **The memory the unit may use**, read from the NixOS module's `memoryMax`
/// default, which the unit's `MemoryMax` takes, so the bound is the one the
/// deployment sets and not a copy of it. It covers the server and the Dolt store it
/// starts, so the cases compare it with their sum.
fn memory_bound_kib() -> u64 {
    let module =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../nix/modules/jojobot.nix");
    let text = std::fs::read_to_string(&module)
        .unwrap_or_else(|e| panic!("reading {}: {e}", module.display()));
    let option = text
        .split("memoryMax = mkOption {")
        .nth(1)
        .expect("the module declares the memoryMax option");
    let value = option
        .split("default = \"")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .expect("the memoryMax option has a default");
    systemd_size_kib(value)
}

/// A systemd size (`4G`, `512M`, `1048576K`, bytes when bare) in kB.
fn systemd_size_kib(size: &str) -> u64 {
    let digits = size.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    let number: u64 = digits
        .parse()
        .unwrap_or_else(|_| panic!("{size:?} is not a systemd size"));
    match &size[digits.len()..] {
        "" => number / 1024,
        "K" => number,
        "M" => number * 1024,
        "G" => number * 1024 * 1024,
        "T" => number * 1024 * 1024 * 1024,
        other => panic!("{size:?}: the unit {other:?} is not one the bound reads"),
    }
}

#[test]
fn the_memory_bound_is_read_from_the_module_and_sizes_are_read_with_their_unit() {
    assert_eq!(systemd_size_kib("4G"), 4 * 1024 * 1024);
    assert_eq!(systemd_size_kib("512M"), 512 * 1024);
    assert_eq!(systemd_size_kib("1048576K"), 1024 * 1024);
    assert_eq!(systemd_size_kib("2097152"), 2048);
    assert!(
        memory_bound_kib() >= 1024 * 1024,
        "the module bounds the unit below a gigabyte"
    );
}
/// Teaching events in the log's tail, in batches of [`PER_BATCH`].
const EVENTS: u64 = 20_000;
const PER_BATCH: u64 = 500;
/// **The live instance's size, read from its store** (read only, 2026-11-06): the
/// release is measured at these. Entities, claims, fact writes, field writes,
/// messages, sessions (runs), and the call counters the server keeps.
const PRODUCTION_THINGS: i64 = 3_208;
const PRODUCTION_CLAIMS: i64 = 25_955;
const PRODUCTION_FACT_WRITES: i64 = 45_294;
const PRODUCTION_FIELD_WRITES: i64 = 108_942;
const PRODUCTION_MESSAGES: i64 = 24_134;
const PRODUCTION_SESSIONS: i64 = 1_560;
const PRODUCTION_RUN_CALLS: i64 = 94_905;
const PRODUCTION_TOOL_CALLS: i64 = 116_258;
/// **What the server writes through its tools**: every entity, one claim under
/// each with [`SETS_PER_CLAIM`] keys, [`TOOL_MESSAGES`] messages and the sessions.
/// Writing the instance's whole count that way takes more than an hour, so
/// [`scale_to_production`] reaches the counts above by copying rows the server
/// wrote. A copy shares its parent's shape: the row counts are production's and the
/// text is padded to production's bytes ([`PRODUCTION_FACT_WRITE_BYTES`]); the variety of
/// content is not production's. Copied messages stay in the state they were posted in (new),
/// where production's are nearly all processed.
const SETS_PER_CLAIM: usize = 4;
const TOOL_MESSAGES: i64 = 1_000;
/// Connections that write the grown store at once.
const GROW_CLIENTS: i64 = 8;
/// A tail under the snapshot cadence of 10,000 events, for the case that needs the
/// stop to be the only moment a snapshot is due.
const SMALL_TAIL: u64 = 1_000;
const STOP_PATIENCE: Duration = Duration::from_secs(60);

/// **One boot at a time.** The cases run side by side in one binary on one runner,
/// and a boot timed while five others start is timed against their contention: the
/// same case moved from 23.1 s to 18.6 s between two runs. A process holds this from
/// before it starts until its first answer, so every boot is timed alone; the rest
/// of a case (preparing its store, stopping the process) runs side by side.
static ONE_BOOT: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The memory report: the server's resident memory across a first boot over the
/// production-sized store and a replayed day of calls.
#[path = "boot_measures/memory_report.rs"]
mod memory_report;

#[path = "boot_measures/population.rs"]
mod population;

struct Running {
    /// Held from before the process starts until it has answered.
    boot_turn: Option<std::sync::MutexGuard<'static, ()>>,
    child: Option<Child>,
    pid: u32,
    lines: mpsc::Receiver<String>,
    seen: Vec<String>,
    started: Instant,
    http_port: u16,
    /// The port the server serves `/metrics` on, or 0 when it serves none.
    metrics_port: u16,
    state: Scratch,
}

impl Drop for Running {
    fn drop(&mut self) {
        if let Some(child) = self.child.as_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// Start the real binary over `state` and return at once.
fn spawn(state: Scratch) -> Running {
    spawn_binary(state, env!("CARGO_BIN_EXE_jojobot"), 0, free_port())
}

fn recording(state: Scratch) -> Running {
    let binary = std::env::var("UPGRADE_FIXTURE_BINARY")
        .expect("the recording runs while the deployed binary is available");
    // Older builds log the configured port instead of the bound port.
    spawn_binary(state, &binary, free_port(), 0)
}

fn spawn_binary(state: Scratch, binary: &str, http_port: u16, metrics_port: u16) -> Running {
    let boot_turn = ONE_BOOT
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let stderr = state.0.join("server.stderr");
    let mut child = Command::new(binary)
        .env_clear()
        .env(
            "PATH",
            std::env::var_os("PATH").expect("a PATH to find the store"),
        )
        .env("STATE_DIRECTORY", &state.0)
        .env("JOJOBOT_STORE_PORT", free_port().to_string())
        .env("JOJOBOT_BIND", format!("127.0.0.1:{http_port}"))
        .env("JOJOBOT_ALLOW_NO_AUTH", "1")
        .envs(
            (metrics_port != 0)
                .then(|| ("JOJOBOT_METRICS_BIND", format!("127.0.0.1:{metrics_port}"))),
        )
        .env("RUST_LOG", "info")
        .process_group(0)
        .stdout(Stdio::piped())
        .stderr(std::fs::File::create(stderr).expect("a file for the server's stderr"))
        .spawn()
        .expect("the binary runs");
    let started = Instant::now();
    let pid = child.id();
    let mut log = std::io::BufReader::new(child.stdout.take().expect("stdout was piped"));
    let (said, lines) = mpsc::channel();
    std::thread::spawn(move || {
        let mut line = Vec::new();
        while matches!(log.read_until(b'\n', &mut line), Ok(n) if n > 0) {
            let text = String::from_utf8_lossy(&line).trim_end().to_string();
            line.clear();
            // **A line the server timed is kept as it arrives**, so a boot the bar
            // kills at its deadline still leaves the phases it finished: the
            // measures are written after a boot, and a boot that never ends
            // writes none.
            if text.contains("elapsed_ms") {
                record(&format!("server {pid}: {text}"));
            }
            if said.send(text).is_err() {
                return;
            }
        }
    });
    Running {
        boot_turn: Some(boot_turn),
        child: Some(child),
        pid,
        lines,
        seen: Vec::new(),
        started,
        http_port: 0,
        metrics_port,
        state,
    }
}

/// An early recorder exit exposes the child status and keeps its stderr after cleanup.
#[test]
fn early_recorder_exit_reports_status_and_stderr() {
    use std::os::unix::fs::PermissionsExt;
    for fails in [true, false] {
        let state = Scratch::new("recorder-alpha");
        let binary = state.0.join("recorder");
        let script = if fails {
            "#!/bin/sh\ni=0; while [ $i -lt 90 ]; do echo progress-$i >&2; i=$((i + 1)); done\necho recorder-alpha >&2\nexit 42\n"
        } else {
            "#!/bin/sh\necho 'serving http://127.0.0.1:1'\n"
        };
        std::fs::write(&binary, script).unwrap();
        std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut running = spawn_binary(state, binary.to_str().unwrap(), 0, 0);
        let artifact = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!(
            "../../target/bar/boot-server-{}.stderr.log",
            running.pid
        ));
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            running.wait_for_line("serving http://");
        }));
        drop(running);
        if fails {
            let panic = result.expect_err("the recorder exited before serving");
            let message = panic.downcast_ref::<String>().expect("a diagnostic");
            assert!(message.contains("exit status: 42"), "{message}");
            assert!(message.contains("recorder-alpha"), "{message}");
            assert!(!message.contains("progress-0\n"), "{message}");
            assert!(
                message.contains(&artifact.display().to_string()),
                "{message}"
            );
            let kept = std::fs::read_to_string(&artifact).expect("stderr survives Scratch cleanup");
            assert!(kept.starts_with("progress-0\n"), "{kept}");
            assert!(kept.ends_with("recorder-alpha\n"), "{kept}");
            std::fs::remove_file(artifact).unwrap();
        } else {
            assert!(result.is_ok(), "a ready recorder was refused");
            assert!(
                !artifact.exists(),
                "a healthy child left a failure artifact"
            );
        }
    }
}

impl Running {
    fn wait_for_line(&mut self, needle: &str) {
        let patience = jojobot_exercise::room::READY_TIMEOUT;
        loop {
            match self.lines.recv_timeout(patience) {
                Ok(line) => {
                    let hit = line.contains(needle);
                    self.seen.push(line);
                    if hit {
                        return;
                    }
                }
                Err(error) => panic!("{}", self.startup_failure(needle, error)),
            }
        }
    }

    fn startup_failure(&mut self, needle: &str, error: mpsc::RecvTimeoutError) -> String {
        let status = self
            .child
            .as_mut()
            .expect("the child has not been collected")
            .try_wait()
            .expect("read the server's exit status")
            .map_or_else(|| "still running".to_string(), |status| status.to_string());
        // Scratch is removed during unwinding; the job must keep the full stderr.
        let artifact = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!(
            "../../target/bar/boot-server-{}.stderr.log",
            self.pid
        ));
        std::fs::create_dir_all(artifact.parent().expect("the artifact directory"))
            .expect("create the failure log directory");
        std::fs::copy(self.state.0.join("server.stderr"), &artifact)
            .expect("keep the server's stderr");
        let stderr = std::fs::read(&artifact).expect("read the kept stderr");
        let text = String::from_utf8_lossy(&stderr);
        let lines: Vec<_> = text.lines().collect();
        let tail = lines[lines.len().saturating_sub(80)..].join("\n");
        format!(
            "{error}: the server never said {needle:?}. Child status: {status}.\n\
             What it said (last 80 lines):\n{}\nStderr: {} (last 80 lines):\n{tail}",
            self.seen[self.seen.len().saturating_sub(80)..].join("\n"),
            artifact.display()
        )
    }

    /// Wait for the serving line, then ask `/healthz`. Returns the time from the
    /// spawn to the answer.
    fn first_answer(&mut self) -> Duration {
        self.wait_for_line("serving http://");
        self.http_port = self
            .seen
            .last()
            .and_then(|line| jojobot_adapters::testing::served_port(line))
            .expect("the serving line names a port");
        let mut call = TcpStream::connect(("127.0.0.1", self.http_port)).expect("connects");
        call.write_all(b"GET /healthz HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n")
            .expect("the request");
        let mut answer = String::new();
        call.read_to_string(&mut answer).expect("the answer");
        assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
        let took = self.started.elapsed();
        self.boot_turn = None;
        took
    }

    /// **Peak resident memory of the server and the store it started**, from the
    /// kernel's own account, as `(server, store)`. The unit's `MemoryMax` covers the
    /// service's whole cgroup, so the bound is on their sum. The store is every
    /// descendant of the server's pid.
    fn peaks_kib(&self) -> (u64, u64) {
        fn field(status: &str, name: &str) -> Option<u64> {
            status
                .lines()
                .find_map(|line| line.strip_prefix(name))
                .and_then(|rest| rest.trim().trim_end_matches("kB").trim().parse().ok())
        }
        let mut parents = std::collections::HashMap::new();
        let mut peaks = std::collections::HashMap::new();
        for entry in std::fs::read_dir("/proc").expect("/proc").flatten() {
            let Some(pid) = entry
                .file_name()
                .to_str()
                .and_then(|n| n.parse::<u32>().ok())
            else {
                continue;
            };
            // A process can exit between the listing and the read.
            let Ok(status) = std::fs::read_to_string(entry.path().join("status")) else {
                continue;
            };
            parents.insert(pid, field(&status, "PPid:").unwrap_or(0) as u32);
            peaks.insert(pid, field(&status, "VmHWM:").unwrap_or(0));
        }
        let server = *peaks.get(&self.pid).expect("the server's VmHWM");
        let mut below = std::collections::HashSet::from([self.pid]);
        loop {
            let found: Vec<u32> = parents
                .iter()
                .filter(|(pid, parent)| below.contains(parent) && !below.contains(pid))
                .map(|(pid, _)| *pid)
                .collect();
            if found.is_empty() {
                break;
            }
            below.extend(found);
        }
        let store = below
            .iter()
            .filter(|pid| **pid != self.pid)
            .map(|pid| peaks[pid])
            .sum();
        (server, store)
    }

    /// **The processor time the server and the store it started have spent**, in
    /// milliseconds, from the kernel's own account. A boot's wall time moves with the
    /// other jobs the runner is running; this does not, so it says whether a slow
    /// boot did more work or waited for the machine.
    fn cpu_ms(&self) -> u64 {
        let ticks: u64 = Command::new("getconf")
            .arg("CLK_TCK")
            .output()
            .ok()
            .and_then(|out| String::from_utf8(out.stdout).ok())
            .and_then(|text| text.trim().parse().ok())
            .unwrap_or(100);
        let mut parents = std::collections::HashMap::new();
        let mut spent = std::collections::HashMap::new();
        for entry in std::fs::read_dir("/proc").expect("/proc").flatten() {
            let Some(pid) = entry
                .file_name()
                .to_str()
                .and_then(|n| n.parse::<u32>().ok())
            else {
                continue;
            };
            let Ok(stat) = std::fs::read_to_string(entry.path().join("stat")) else {
                continue;
            };
            // The command name is in parentheses and may hold spaces; the fields
            // after it are counted from the state (field 3): ppid is the second
            // after it, utime and stime the twelfth and thirteenth.
            let Some((_, rest)) = stat.rsplit_once(") ") else {
                continue;
            };
            let fields: Vec<&str> = rest.split_whitespace().collect();
            let number = |at: usize| fields.get(at).and_then(|f| f.parse::<u64>().ok());
            if let (Some(parent), Some(user), Some(system)) = (number(1), number(11), number(12)) {
                parents.insert(pid, parent as u32);
                spent.insert(pid, user + system);
            }
        }
        let mut below = std::collections::HashSet::from([self.pid]);
        loop {
            let found: Vec<u32> = parents
                .iter()
                .filter(|(pid, parent)| below.contains(parent) && !below.contains(pid))
                .map(|(pid, _)| *pid)
                .collect();
            if found.is_empty() {
                break;
            }
            below.extend(found);
        }
        below.iter().filter_map(|pid| spent.get(pid)).sum::<u64>() * 1000 / ticks
    }

    fn signal(&self, signal: &str) {
        let sent = Command::new("kill")
            .args([&format!("-{signal}"), &self.pid.to_string()])
            .status()
            .expect("kill runs");
        assert!(sent.success(), "kill -{signal} {} failed", self.pid);
    }

    fn wait_exit(&mut self) -> std::process::ExitStatus {
        let began = Instant::now();
        loop {
            let child = self.child.as_mut().expect("not yet collected");
            if let Some(status) = child.try_wait().expect("status") {
                self.child = None;
                return status;
            }
            assert!(
                began.elapsed() < STOP_PATIENCE,
                "the server did not exit in {STOP_PATIENCE:?}. What it said:\n{}",
                self.seen.join("\n")
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// An orderly stop: SIGTERM, then the exit must be clean. The rest of the
    /// server's log is read into `seen`.
    fn stopped(mut self) -> (Scratch, Vec<String>) {
        self.signal("TERM");
        let status = self.wait_exit();
        assert_eq!(status.code(), Some(0), "the stop was not orderly");
        while let Ok(line) = self.lines.recv_timeout(Duration::from_secs(2)) {
            self.seen.push(line);
        }
        let seen = std::mem::take(&mut self.seen);
        let state = std::mem::replace(&mut self.state, Scratch("/nonexistent".into()));
        (state, seen)
    }

    /// A crash: SIGKILL to the server's process group, with no stop. The store
    /// starts its own group and is killed when its parent dies, so it does not
    /// hold the directory against the next start either.
    fn killed(mut self) -> Scratch {
        let sent = Command::new("kill")
            .args(["-s", "KILL", "--", &format!("-{}", self.pid)])
            .status()
            .expect("kill runs");
        assert!(sent.success(), "kill -s KILL -{} failed", self.pid);
        let _ = self.wait_exit();
        std::mem::replace(&mut self.state, Scratch("/nonexistent".into()))
    }

    /// The event log boot line, as the server wrote it.
    /// A number from the event log boot line, such as `tail_batches=2`.
    fn boot_field(&self, name: &str) -> u64 {
        let line = self.log_boot();
        let from = line
            .find(&format!("{name}="))
            .unwrap_or_else(|| panic!("no {name} in {line}"))
            + name.len()
            + 1;
        line[from..]
            .chars()
            .take_while(char::is_ascii_digit)
            .collect::<String>()
            .parse()
            .unwrap_or_else(|_| panic!("{name} is no number in {line}"))
    }

    fn log_boot(&self) -> String {
        self.seen
            .iter()
            .find(|line| line.contains("event log boot"))
            .unwrap_or_else(|| panic!("no event log boot line:\n{}", self.seen.join("\n")))
            .clone()
    }
}

/// **A recorded store** replayed into a store of this case's own and then booted
/// once by the binary under test before a measurement. When growing, the deployed
/// binary records rows so the head's import follows scaling. `source` names its directory:
/// the cases read the grown store CI cached (`BOOT_STORE_DIR`), and the recorder
/// that makes that store starts from the one the last deployed build recorded
/// (`UPGRADE_FIXTURE_DIR`, as for the upgrade gate) and grows it when `growing`.
/// The log's tail is added on top by [`prepare`].
async fn restore_into(name: &str, source: &str, growing: bool) -> Scratch {
    let fixture = std::env::var(source)
        .unwrap_or_else(|_| panic!("CI supplies {source}, the store this case starts from"));
    restore_dump(name, &fixture, growing).await
}

async fn restore_dump(name: &str, fixture: &str, growing: bool) -> Scratch {
    let state = replay_dump(name, fixture).await;
    let mut first = if growing {
        recording(state)
    } else {
        spawn(state)
    };
    first.first_answer();
    if growing {
        grow(first.http_port).await;
    }
    first.stopped().0
}

/// **The store a dump holds, replayed into a directory of its own and stopped**, so
/// no binary has booted over it yet: the next boot is a first boot over the rows the
/// dump holds.
async fn replay_dump(name: &str, fixture: &str) -> Scratch {
    // **A relative path is the workspace root's**, as the upgrade gate reads it: a
    // test runs from its own crate's directory, and CI names the directory
    // `target/upgrade-fixture`.
    let fixture = std::path::PathBuf::from(fixture);
    let fixture = if fixture.is_absolute() {
        fixture
    } else {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(fixture)
    };
    let fixture = fixture
        .to_str()
        .expect("the fixture path is UTF-8")
        .to_string();
    let dir = jojobot_adapters::testing::scratch_path(name);
    std::fs::create_dir_all(&dir).expect("a scratch directory");
    let state = Scratch(dir);
    let mut store = Dolt::start(&state.0.join("db"), free_port())
        .await
        .expect("a store comes up to receive the recording");
    let dump = std::fs::read_to_string(format!("{fixture}/doltdump.sql"))
        .unwrap_or_else(|e| panic!("reading {fixture}/doltdump.sql: {e}"));
    for statement in split_sql_statements(&dump) {
        sqlx::raw_sql(sqlx::AssertSqlSafe(statement.as_str()))
            .execute(store.pool())
            .await
            .unwrap_or_else(|e| panic!("replaying the recording failed on:\n{statement}\n{e}"));
    }
    store.stop().await;
    state
}

/// The cached grown store, restored once for the whole test binary: every case
/// needs the same one.
static TEMPLATE: tokio::sync::OnceCell<Scratch> = tokio::sync::OnceCell::const_new();

/// **A copy of the grown store for one case**, so a case changes its own and no
/// other.
async fn restored_store(name: &str) -> Scratch {
    let template = TEMPLATE
        .get_or_init(|| restore_into("jojobot-measure-template", "BOOT_STORE_DIR", false))
        .await;
    let dir = jojobot_adapters::testing::scratch_path(name);
    let _ = std::fs::remove_dir_all(&dir);
    let copied = Command::new("cp")
        .arg("-a")
        .arg(&template.0)
        .arg(&dir)
        .status()
        .expect("the copy runs");
    assert!(copied.success(), "the grown store copies");
    Scratch(dir)
}

/// **The recorder of the cached grown store.** `scripts/prepare-boot-store` runs it
/// on a cache miss, with `BOOT_STORE_DIR` naming an absolute directory outside git
/// for the result. It grows the store the last deployed build recorded, stops the
/// server and dumps the store the way the upgrade fixture is dumped. The bar never
/// runs it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "run through scripts/prepare-boot-store, never by `make check`"]
async fn record_the_grown_store() {
    let out = std::path::PathBuf::from(
        std::env::var("BOOT_STORE_DIR").expect("the script names BOOT_STORE_DIR"),
    );
    assert!(
        out.is_absolute(),
        "the recorder writes to an absolute directory"
    );
    let grown = restore_into("jojobot-measure-recorder", "UPGRADE_FIXTURE_DIR", true).await;
    let mut store = scaling_store(&grown).await;
    // **The recorder's log is kept**: the last deployed build writes no claim row, so
    // the log holds the claims the recorder wrote and no row is imported over it.
    let counts = scale_to_production(store.pool()).await;
    store.stop().await;
    dump_grown_store(&grown, &out, &counts);
}

/// **The day production's per-table byte totals and claim-revision depth were read**,
/// read-only: the constants below are those readings, not fitted numbers. They are
/// applied by the memory case on its own copy of the grown store, so the store the
/// check lane boots over is not changed.
const PRODUCTION_BYTES_READ_ON: &str = "2026-11-12";
/// The readings are claim #f25 on the card for the memory proof's store size; each
/// constant is the whole-number mean of its exact totals there.
/// Bytes a write of a claim carries, content and details together: 66,255,882 bytes over
/// 53,338 writes. CI's store carried 43.
const PRODUCTION_FACT_WRITE_BYTES: i64 = 1_242;
/// Bytes a mail body carries: 48,149,059 bytes over 28,373 mails. CI's store carried 130.
const PRODUCTION_MAIL_BYTES: i64 = 1_697;
/// The writes of production's deepest claim. CI's deepest held 8.
const PRODUCTION_DEEPEST_FACT_WRITES: i64 = 1_395;
/// The writes of production's heaviest claim by bytes, and what each carries: 12,258,523
/// bytes over 413 writes.
const PRODUCTION_HEAVY_FACT_WRITES: i64 = 413;
const PRODUCTION_HEAVY_FACT_WRITE_BYTES: i64 = 29_682;

/// **Production's log before the claims import**, read from its boot lines: 31,388
/// events in 14,974 batches. The log CI's store held was 34 events.
const PRODUCTION_PRE_IMPORT_EVENTS: u64 = 31_388;
const PRODUCTION_PRE_IMPORT_BATCHES: u64 = 14_974;

/// Text that is words and not one repeated character, `bytes` long.
fn filler(bytes: i64) -> String {
    let mut text = " lorem ipsum dolor sit amet".repeat(bytes as usize / 20 + 1);
    text.truncate(bytes as usize);
    text
}

/// **Lift the copied text to production's bytes**: each write of a claim, and the claim
/// that mirrors its latest write, to [`PRODUCTION_FACT_WRITE_BYTES`] and each mail to
/// [`PRODUCTION_MAIL_BYTES`]. Text already longer stays as it is, and only text read as
/// text is touched: no field value is, so a value that holds an id stays whole.
/// Returns what it did, for the record the dump keeps.
async fn pad_the_text(pool: &sqlx::MySqlPool) -> String {
    for (table, column, held, target) in [
        (
            "fact",
            "content",
            "LENGTH(`content`)",
            PRODUCTION_FACT_WRITE_BYTES,
        ),
        (
            "fact_write",
            "content",
            "LENGTH(`content`) + IFNULL(LENGTH(`details`), 0)",
            PRODUCTION_FACT_WRITE_BYTES,
        ),
        ("message", "body", "LENGTH(`body`)", PRODUCTION_MAIL_BYTES),
    ] {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "UPDATE `{table}` SET `{column}` = CONCAT(`{column}`, \
             SUBSTRING(?, 1, GREATEST(0, CAST({target} - ({held}) AS SIGNED))))"
        )))
        .bind(filler(target))
        .execute(pool)
        .await
        .unwrap_or_else(|e| panic!("padding {table}.{column}: {e}"));
    }
    format!("fact_write_bytes={PRODUCTION_FACT_WRITE_BYTES} mail_bytes={PRODUCTION_MAIL_BYTES}")
}

/// **Give the deepest claim production's depth and the heaviest production's bytes.**
/// The deepest is the claim with the most writes the grown store has and the heaviest
/// the next; each takes copies of its first write under the next ordinals until it
/// holds production's count, and the heaviest's writes are lifted to production's
/// bytes for such a claim. Returns what it did, for the record the dump keeps.
async fn grow_the_depth(pool: &sqlx::MySqlPool) -> String {
    use sqlx::Row;
    let claims = sqlx::query(
        "SELECT entity, fact_id, COUNT(*) AS writes, MIN(ordinal) AS first, MAX(ordinal) AS last
           FROM fact_write GROUP BY entity, fact_id
          ORDER BY writes DESC, entity, fact_id LIMIT 2",
    )
    .fetch_all(pool)
    .await
    .expect("the deepest claims read");
    assert_eq!(
        claims.len(),
        2,
        "the grown store holds two claims to deepen"
    );
    let mut said = Vec::new();
    for (row, target) in claims
        .iter()
        .zip([PRODUCTION_DEEPEST_FACT_WRITES, PRODUCTION_HEAVY_FACT_WRITES])
    {
        let entity: String = row.get("entity");
        let fact: String = row.get("fact_id");
        let (writes, first, last): (i64, i64, i64) =
            (row.get("writes"), row.get("first"), row.get("last"));
        let filter = format!(
            "entity = '{}' AND fact_id = '{}' AND ordinal = {first}",
            entity.replace('\'', "''"),
            fact.replace('\'', "''")
        );
        for ordinal in last + 1..=last + (target - writes).max(0) {
            copy_rows(
                pool,
                "fact_write",
                &[("ordinal", ordinal.to_string())],
                &filter,
            )
            .await;
        }
        said.push(format!("{fact}={target}"));
    }
    let heaviest = &claims[1];
    sqlx::query(
        "UPDATE fact_write
            SET content = CONCAT(content, SUBSTRING(?, 1,
                GREATEST(0, CAST(? - LENGTH(content) AS SIGNED))))
          WHERE entity = ? AND fact_id = ?",
    )
    .bind(filler(PRODUCTION_HEAVY_FACT_WRITE_BYTES))
    .bind(PRODUCTION_HEAVY_FACT_WRITE_BYTES)
    .bind(heaviest.get::<String, _>("entity"))
    .bind(heaviest.get::<String, _>("fact_id"))
    .execute(pool)
    .await
    .expect("the heaviest claim's writes are lifted");
    format!("deepened {}", said.join(" "))
}

async fn log_claim_shape(pool: &sqlx::MySqlPool) -> [i64; 7] {
    use jojobot_domain::log::claims::ClaimEvent;
    let log = DoltLog::open(pool.clone(), Writer::default())
        .await
        .expect("the shape log opens");
    let mut depths = std::collections::BTreeMap::new();
    let mut shape = [0; 7];
    for batch in log
        .read_from(Position(0), 1_000_000)
        .await
        .expect("the shape log reads")
    {
        for member in batch.members() {
            let Some(event) = jojobot_adapters::claims_log::codec::decode_own(member)
                .expect("the shape claim decodes")
            else {
                continue;
            };
            if let ClaimEvent::RecordCreated { record, claim }
            | ClaimEvent::RecordRevised { record, claim } = event.payload
            {
                *depths.entry(record).or_insert(0i64) += 1;
                shape[1] += 1;
                shape[2] +=
                    (claim.content.len() + claim.details.as_ref().map_or(0, String::len)) as i64;
                shape[4] += claim
                    .receipt
                    .map_or(0, |v| serde_json::to_vec(&v).unwrap().len() as i64);
                shape[5] += claim
                    .app
                    .map_or(0, |v| serde_json::to_vec(&v).unwrap().len() as i64);
                if !claim.refs.is_empty() {
                    shape[6] += serde_json::to_vec(&claim.refs).unwrap().len() as i64;
                }
                if !claim.stands_for.is_empty() {
                    shape[6] += serde_json::to_vec(&claim.stands_for).unwrap().len() as i64;
                }
            }
        }
    }
    shape[0] = depths.len() as i64;
    shape[3] = depths.values().copied().max().unwrap_or(0);
    shape
}

type ClaimHistories = std::collections::BTreeMap<
    jojobot_domain::log::RecordId,
    Vec<jojobot_domain::log::claims::Revision>,
>;

async fn calibration_histories(pool: &sqlx::MySqlPool) -> ClaimHistories {
    use jojobot_domain::log::claims::ClaimEvent;

    let writer = Writer::default();
    let log = DoltLog::open(pool.clone(), writer.clone())
        .await
        .expect("the calibration history opens");
    let state = claims_state_from(&writer);
    // The entity history listing hides supplied defaults; calibration counts
    // those records too, so discover identities from the actual claim events.
    let mut records = std::collections::BTreeSet::new();
    for batch in log
        .read_from(Position(0), 1_000_000)
        .await
        .expect("the calibration history reads")
    {
        for member in batch.members() {
            let Some(event) = jojobot_adapters::claims_log::codec::decode_own(member)
                .expect("the calibration claim decodes")
            else {
                continue;
            };
            if let ClaimEvent::RecordCreated { record, .. }
            | ClaimEvent::RecordRevised { record, .. } = event.payload
            {
                records.insert(record);
            }
        }
    }
    records
        .into_iter()
        .map(|record| {
            let current = &state.record(&record).unwrap().claim;
            let history = state
                .claim_history(&record)
                .iter()
                .map(|revision| {
                    let mut resolved = revision.clone();
                    resolved.claim = Some(revision.body(current).clone());
                    resolved
                })
                .collect();
            (record, history)
        })
        .collect()
}

fn assert_claim_calibration(
    before: [i64; 7],
    after: [i64; 7],
    histories_before: &ClaimHistories,
    histories_after: &ClaimHistories,
) {
    assert_eq!(after[0], before[0], "calibration creates no claims");
    assert_eq!(after[3], 1395, "the deepest log history reaches production");
    assert_eq!(histories_before.len() as i64, before[0]);
    assert_eq!(histories_after.len() as i64, after[0]);
    assert!(histories_before.keys().eq(histories_after.keys()));

    let mut records: Vec<_> = histories_before
        .iter()
        .filter(|(record, _)| {
            !record
                .0
                .starts_with(jojobot_domain::log::claims::import::SUPPLY_PREFIX)
        })
        .collect();
    records.sort_by(|(a, left), (b, right)| right.len().cmp(&left.len()).then_with(|| a.cmp(b)));
    assert!(records.len() >= 2, "the log holds two claims to deepen");
    let mut expected_writes = before[1];
    let mut expected_bytes = before[2];
    for (index, (record, history)) in records.into_iter().enumerate() {
        let (depth, bytes) = match index {
            0 => (1395, 1242),
            1 => (413, 29682),
            _ => (history.len() + 1, 1242),
        };
        let grown = &histories_after[record];
        let expected_depth = depth.max(history.len() + 1);
        assert_eq!(grown.len(), expected_depth, "history depth for {record:?}");
        assert_eq!(
            &grown[..history.len()],
            history.as_slice(),
            "calibration preserves every prior revision of {record:?}"
        );
        let prior = history
            .last()
            .expect("a claim has a revision")
            .claim
            .as_ref()
            .unwrap();
        let padded_bytes =
            bytes.max(prior.content.len() + prior.details.as_ref().map_or(0, String::len));
        for revision in &grown[history.len()..] {
            assert_eq!(
                revision.claim.as_ref().unwrap().content.len()
                    + revision
                        .claim
                        .as_ref()
                        .unwrap()
                        .details
                        .as_ref()
                        .map_or(0, String::len),
                padded_bytes,
                "padded body size for {record:?}"
            );
        }
        expected_writes += (expected_depth - history.len()) as i64;
        expected_bytes += ((expected_depth - history.len()) * padded_bytes) as i64;
    }
    for (record, history) in histories_before {
        if record
            .0
            .starts_with(jojobot_domain::log::claims::import::SUPPLY_PREFIX)
        {
            assert_eq!(&histories_after[record], history);
        }
    }
    // Deep histories cannot make up for a missing ordinary padded revision.
    assert_eq!(after[1], expected_writes);
    assert_eq!(after[2], expected_bytes);
}

async fn grow_log_claims(pool: &sqlx::MySqlPool) -> String {
    use jojobot_domain::log::Append;
    use jojobot_domain::log::claims::ClaimEvent;
    let writer = Writer::default();
    let log = DoltLog::open(pool.clone(), writer.clone())
        .await
        .expect("the calibration log opens");
    let mut head = log.head().expect("the calibration head reads");
    let mut records = std::collections::BTreeMap::new();
    for batch in log
        .read_from(Position(0), 1_000_000)
        .await
        .expect("the calibration log reads")
    {
        for member in batch.members() {
            if let Some(event) =
                jojobot_adapters::claims_log::codec::decode_own(member).expect("the claim decodes")
            {
                let record = match &event.payload {
                    ClaimEvent::RecordCreated { record, .. }
                    | ClaimEvent::RecordRevised { record, .. } => record.clone(),
                    _ => continue,
                };
                if !record
                    .0
                    .starts_with(jojobot_domain::log::claims::import::SUPPLY_PREFIX)
                {
                    records.insert(record, event);
                }
            }
        }
    }
    let state = claims_state_from(&writer);
    let mut records: Vec<_> = records.into_iter().collect();
    records.sort_by(|(a, _), (b, _)| {
        state
            .claim_history(b)
            .len()
            .cmp(&state.claim_history(a).len())
            .then_with(|| a.cmp(b))
    });
    assert!(records.len() >= 2, "the log holds two claims to deepen");
    let mut said = Vec::new();
    for (index, (record, mut event)) in records.into_iter().enumerate() {
        let writes = state.claim_history(&record).len();
        let (target, bytes) = match index {
            0 => (
                PRODUCTION_DEEPEST_FACT_WRITES as usize,
                PRODUCTION_FACT_WRITE_BYTES,
            ),
            1 => (
                PRODUCTION_HEAVY_FACT_WRITES as usize,
                PRODUCTION_HEAVY_FACT_WRITE_BYTES,
            ),
            _ => (writes + 1, PRODUCTION_FACT_WRITE_BYTES),
        };
        let mut claim = match event.payload {
            ClaimEvent::RecordCreated { claim, .. } | ClaimEvent::RecordRevised { claim, .. } => {
                claim
            }
            _ => unreachable!(),
        };
        let held = claim.content.len() + claim.details.as_ref().map_or(0, String::len);
        if held < bytes as usize {
            claim.content.push_str(&filler(bytes - held as i64));
        }
        event.payload = ClaimEvent::RecordRevised {
            record: record.clone(),
            claim,
        };
        let count = target.saturating_sub(writes).max(1);
        let members = vec![jojobot_adapters::claims_log::codec::encode(&event); count];
        let sealed = SealedBatch::seal(
            BatchId(format!("memory-calibrate-{}", record.0)),
            head,
            jiff::Timestamp::now(),
            1,
            members,
        )
        .expect("the calibration batch seals");
        match log
            .append(head, &sealed)
            .await
            .expect("the calibration revisions append")
        {
            Append::Committed(range) => head = range.last,
            other => panic!("calibration did not commit: {other:?}"),
        }
        if index < 2 {
            said.push(format!("{}={}", record.0, writes + count));
        }
    }
    format!("log claims padded; deepened {}", said.join(" "))
}

/// **Put production's pre-import log into the store**: `events` teaching events
/// in `batches` batches, the earlier batches taking the remainder, appended through
/// the log's own writer and codec as the server's writes are.
async fn add_the_pre_import_log(pool: &sqlx::MySqlPool, events: u64, batches: u64) -> String {
    use jojobot_domain::log::Append;
    let log = DoltLog::open(pool.clone(), Writer::default())
        .await
        .expect("the log opens to take its earlier events");
    let mut head = log.head().expect("the log holds its head");
    let (each, remainder) = (events / batches, events % batches);
    let mut next = 1;
    for index in 0..batches {
        let count = each + u64::from(index < remainder);
        let sealed = batch(&format!("pre-import-{index}"), head, next, count);
        match log
            .append(head, &sealed)
            .await
            .expect("a batch is appended")
        {
            Append::Committed(range) => head = range.last,
            other => panic!("a pre-import batch did not commit: {other:?}"),
        }
        next += count;
    }
    format!("pre_import_events={events} pre_import_batches={batches}")
}

async fn scaling_store(state: &Scratch) -> Dolt {
    let store = Dolt::start(&state.0.join("db"), free_port())
        .await
        .expect("the store comes up with no binary over it");
    // Bring rows to the head schema without booting its claims import.
    jojobot_adapters::dolt::migrate::run(store.pool())
        .await
        .expect("the current migrations run before scaling");
    store
}

fn dump_grown_store(grown: &Scratch, out: &std::path::Path, counts: &str) {
    let database = grown.0.join("db").join("jojobot");
    assert!(
        database.join(".dolt").is_dir(),
        "the binary's database is not where the recorder expects: {}",
        database.display()
    );
    // The dump tool keeps its configuration under a home directory of its own.
    let home = grown.0.join("dolt-home");
    std::fs::create_dir_all(&home).expect("a directory for the dump tool's configuration");
    let dump = Command::new("dolt")
        .env("DOLT_ROOT_PATH", &home)
        .args(["dump", "-r", "sql", "-f", "-fn", "doltdump.sql"])
        .current_dir(&database)
        .output()
        .expect("dolt dump runs");
    assert!(
        dump.status.success(),
        "dolt dump failed: {}",
        String::from_utf8_lossy(&dump.stderr)
    );
    std::fs::create_dir_all(out).expect("the output directory");
    std::fs::copy(database.join("doltdump.sql"), out.join("doltdump.sql"))
        .expect("the dump is copied");
    std::fs::write(out.join("grown.txt"), format!("{counts}\n"))
        .expect("the record of what was grown");
}

/// Copy the rows of `table` that `filter` selects, once, with the columns in
/// `replace` computed instead of copied. The column list is read from the store,
/// so a column a later migration adds is copied too.
async fn copy_rows(pool: &sqlx::MySqlPool, table: &str, replace: &[(&str, String)], filter: &str) {
    use sqlx::Row;
    let columns: Vec<String> =
        sqlx::query(sqlx::AssertSqlSafe(format!("SHOW COLUMNS FROM {table}")))
            .fetch_all(pool)
            .await
            .expect("the columns read")
            .iter()
            .map(|row| row.get::<String, _>("Field"))
            .collect();
    let names = columns
        .iter()
        .map(|column| format!("`{column}`"))
        .collect::<Vec<_>>()
        .join(", ");
    let values = columns
        .iter()
        .map(|column| {
            replace.iter().find(|(name, _)| name == column).map_or_else(
                || format!("`{column}`"),
                |(_, expression)| expression.clone(),
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    let statement =
        format!("INSERT INTO {table} ({names}) SELECT {values} FROM {table} WHERE {filter}");
    sqlx::query(sqlx::AssertSqlSafe(statement.clone()))
        .execute(pool)
        .await
        .unwrap_or_else(|e| panic!("copying rows failed on:\n{statement}\n{e}"));
}

async fn count_of(pool: &sqlx::MySqlPool, what: &str) -> i64 {
    sqlx::query_scalar::<_, i64>(sqlx::AssertSqlSafe(format!(
        "SELECT CAST({what} AS SIGNED)"
    )))
    .fetch_one(pool)
    .await
    .unwrap_or_else(|e| panic!("counting {what} failed: {e}"))
}

/// The baseline omits these families' old tables. A profiling fixture can hold
/// their recorded shape, but an absent table contributes no rows or bytes.
async fn legacy_count_of(pool: &sqlx::MySqlPool, table: &str, what: &str) -> i64 {
    let held: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM information_schema.tables
         WHERE table_schema = DATABASE() AND table_name = ?",
    )
    .bind(table)
    .fetch_one(pool)
    .await
    .expect("the legacy table's presence reads");
    if held == 0 {
        0
    } else {
        count_of(pool, what).await
    }
}

/// **Bring the tool-written store to the live instance's counts** by copying rows
/// the server wrote (see [`SETS_PER_CLAIM`]). The copies are whole: a copied claim
/// brings its writes and its field writes, a longer history brings later ordinals
/// of the same claim, and the counters are scaled. Returns what the store holds.
async fn scale_to_production(pool: &sqlx::MySqlPool) -> String {
    scale_to(
        pool,
        &Scale {
            things: PRODUCTION_THINGS,
            messages: PRODUCTION_MESSAGES,
            claims: PRODUCTION_CLAIMS,
            fact_writes: PRODUCTION_FACT_WRITES,
            field_writes: PRODUCTION_FIELD_WRITES,
            tool_calls: PRODUCTION_TOOL_CALLS,
            run_calls: PRODUCTION_RUN_CALLS,
        },
    )
    .await
}

/// Counts are inputs so the recorder's SQL path can also be checked with a small seed.
struct Scale {
    things: i64,
    messages: i64,
    claims: i64,
    fact_writes: i64,
    field_writes: i64,
    tool_calls: i64,
    run_calls: i64,
}

async fn scale_to(pool: &sqlx::MySqlPool, target: &Scale) -> String {
    // **The claims this recorder wrote are found by their content**, which does not
    // depend on how the store spells an entity or a claim id. A copy gets an `x`
    // and its round after the id, and no id the server makes holds an `x`, so a
    // copy is never copied again.
    let grown = "content LIKE 'Load % sits on shelf%'";
    let fact_original = format!("{grown} AND id NOT LIKE '%x%'");
    let write_original = format!("{grown} AND fact_id NOT LIKE '%x%' AND ordinal = 1");
    let field_original = "fact_id NOT LIKE '%x%' AND EXISTS (SELECT 1 FROM fact f \
         WHERE f.entity = field_write.entity AND f.id = field_write.fact_id \
         AND f.content LIKE 'Load % sits on shelf%')";

    // Empty claim tables belong to the log-only recorder. Its population must
    // be grown and measured in the retained log, not inferred from SQL rows.
    let seeded = |what: &'static str| {
        let table = match what {
            "entities" => "entity",
            "messages" => "message",
            "claims" => "fact",
            "fact writes" => "fact_write",
            "field writes" => "field_write",
            "tool calls" => "tool_call_count",
            _ => "run_call_count",
        };
        async move {
            let query = format!("(SELECT COUNT(*) FROM {table})");
            if matches!(table, "message" | "tool_call_count" | "run_call_count") {
                legacy_count_of(pool, table, &query).await > 0
            } else {
                count_of(pool, &query).await > 0
            }
        }
    };
    let mut unseeded = Vec::new();
    for what in [
        "entities",
        "messages",
        "claims",
        "fact writes",
        "field writes",
        "tool calls",
        "run calls",
    ] {
        if !seeded(what).await {
            unseeded.push(what);
        }
    }
    let log_counts = if unseeded.contains(&"claims") {
        Some(population::scale_log_to(pool, target).await)
    } else {
        None
    };

    // **Messages**: copied whole, with their events, in the ordinal order the
    // original gave, after the last one.
    let length = if unseeded.contains(&"messages") {
        0
    } else {
        count_of(pool, "(SELECT MAX(CHAR_LENGTH(id)) FROM message)").await
    };
    let message_rounds = if unseeded.contains(&"messages") {
        0
    } else {
        let held = count_of(
            pool,
            &format!("(SELECT COUNT(*) FROM message WHERE CHAR_LENGTH(id) = {length})"),
        )
        .await;
        (target.messages - count_of(pool, "(SELECT COUNT(*) FROM message)").await + held - 1) / held
    };
    for round in 1..=message_rounds {
        let by = round * 1_000_000;
        copy_rows(
            pool,
            "message_event",
            &[("message_id", format!("CONCAT(`message_id`, 'c{round}')"))],
            &format!("CHAR_LENGTH(message_id) = {length}"),
        )
        .await;
        copy_rows(
            pool,
            "message",
            &[
                ("id", format!("CONCAT(`id`, 'c{round}')")),
                ("ordinal", format!("`ordinal` + {by}")),
            ],
            &format!("CHAR_LENGTH(id) = {length}"),
        )
        .await;
    }

    // **Claims**: each copy brings its fact, its writes and its field writes, and
    // the field writes take the next ordinal of their key.
    let claims = count_of(
        pool,
        &format!("(SELECT COUNT(*) FROM fact WHERE {})", fact_original),
    )
    .await;
    // **A recorder that writes no claim row leaves the claims to its log**, so there is
    // nothing here to copy and the claim population is what the recorder wrote through
    // the server. The rows are copied only when the recorder wrote them.
    let claim_rounds = if claims == 0 {
        0
    } else {
        (target.claims + claims / 2) / claims - 1
    };
    for round in 1..=claim_rounds {
        copy_rows(
            pool,
            "fact",
            &[("id", format!("CONCAT(`id`, 'x{round}')"))],
            &fact_original,
        )
        .await;
        copy_rows(
            pool,
            "fact_write",
            &[("fact_id", format!("CONCAT(`fact_id`, 'x{round}')"))],
            &write_original,
        )
        .await;
        copy_rows(
            pool,
            "field_write",
            &[
                ("fact_id", format!("CONCAT(`fact_id`, 'x{round}')")),
                ("ordinal", format!("`ordinal` + {round}")),
            ],
            field_original,
        )
        .await;
    }

    // **Longer histories**: later writes of the same claims, until the writes
    // number what the instance holds.
    let writes = count_of(pool, "(SELECT COUNT(*) FROM fact_write)").await;
    let originals = count_of(
        pool,
        &format!("(SELECT COUNT(*) FROM fact_write WHERE {})", write_original),
    )
    .await;
    let history_rounds = if originals == 0 {
        0
    } else {
        ((target.fact_writes - writes + originals - 1) / originals).max(0)
    };
    for round in 1..=history_rounds {
        copy_rows(
            pool,
            "fact_write",
            &[("ordinal", format!("`ordinal` + {round}"))],
            &write_original,
        )
        .await;
    }

    // **Counters** are scaled, not copied: what they hold is a sum.
    for (table, target, what) in [
        ("tool_call_count", target.tool_calls, "tool calls"),
        ("run_call_count", target.run_calls, "run calls"),
    ] {
        if unseeded.contains(&what) {
            continue;
        }
        let sum = count_of(
            pool,
            &format!("(SELECT COALESCE(SUM(calls), 0) FROM {table})"),
        )
        .await
        .max(1);
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "UPDATE {table} SET calls = calls * {}",
            (target + sum - 1) / sum
        )))
        .execute(pool)
        .await
        .unwrap_or_else(|e| panic!("scaling {table} failed: {e}"));
    }

    let held = |table: &str| format!("(SELECT COUNT(*) FROM {table})");
    let (mut things, messages, mut claims, mut fact_writes, mut field_writes, sessions) = (
        count_of(pool, &held("entity")).await,
        legacy_count_of(pool, "message", &held("message")).await,
        count_of(pool, &held("fact")).await,
        count_of(pool, &held("fact_write")).await,
        count_of(pool, &held("field_write")).await,
        legacy_count_of(pool, "session", &held("session")).await,
    );
    if let Some(counts) = log_counts {
        [things, claims, fact_writes, field_writes] = counts;
    }
    let tool_calls = legacy_count_of(
        pool,
        "tool_call_count",
        "(SELECT COALESCE(SUM(calls), 0) FROM tool_call_count)",
    )
    .await;
    let run_calls = legacy_count_of(
        pool,
        "run_call_count",
        "(SELECT COALESCE(SUM(calls), 0) FROM run_call_count)",
    )
    .await;
    // A tenth under the instance's count is a store that was not scaled.
    for (what, have, want) in [
        ("entities", things, target.things),
        ("messages", messages, target.messages),
        ("claims", claims, target.claims),
        ("fact writes", fact_writes, target.fact_writes),
        ("field writes", field_writes, target.field_writes),
        ("tool calls", tool_calls, target.tool_calls),
        ("run calls", run_calls, target.run_calls),
    ] {
        if unseeded.contains(&what)
            && !(log_counts.is_some()
                && matches!(what, "entities" | "claims" | "fact writes" | "field writes"))
        {
            continue;
        }
        assert!(
            have * 10 >= want * 9,
            "{what}: the store holds {have}, the instance {want}"
        );
    }
    format!(
        "entities={things} claims={claims} fact_writes={fact_writes} field_writes={field_writes} messages={messages} sessions={sessions} tool_calls={tool_calls} run_calls={run_calls}"
    )
}

/// **A claim the deployed build wrote to the log is the claim the head's restored State
/// holds.** The recorder is the last deployed build, which writes no claim row, so the log
/// is the only record of the seed: the case restores the recording, boots the head over it
/// and reads the claim, its revisions and its key writes from the State the head serves,
/// and checks that a second boot replays the log without importing again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "run through scripts/prepare-boot-store with the deployed binary"]
async fn the_recorded_seed_and_its_restored_claims_state_hold_the_same_history() {
    let restored = compare_grown_claims().await;
    let mut store = Dolt::start(&restored.0.join("db"), free_port())
        .await
        .unwrap();
    assert_eq!(
        count_of(store.pool(), "(SELECT COUNT(*) FROM fact_write)").await,
        0
    );
    let before = log_claim_shape(store.pool()).await;
    let histories_before = calibration_histories(store.pool()).await;
    grow_log_claims(store.pool()).await;
    let after = log_claim_shape(store.pool()).await;
    let histories_after = calibration_histories(store.pool()).await;
    assert_claim_calibration(before, after, &histories_before, &histories_after);
    assert_eq!(
        count_of(store.pool(), "(SELECT COUNT(*) FROM fact_write)").await,
        0
    );
    store.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn calibration_oracle_rejects_missing_ordinary_revisions() {
    use jojobot_domain::memory::owned::{Provision, Provisions};
    use jojobot_domain::memory::{EntityId, FactPatch, Guarded, NewEntity, NewFact};

    let scratch = Scratch::new("calibration-oracle");
    let mut store = scaling_store(&scratch).await;
    let pool = store.pool();
    jojobot_adapters::testing::begin_fresh_log(pool).await;
    jojobot_adapters::testing::declare_shipped_kinds_in_the_log(pool).await;
    {
        let writer = Writer::default();
        jojobot_adapters::testing::open_seam(&writer, pool).await;
        let writes = jojobot_domain::log::claims::Writes::over_log(
            writer.family_port(),
            jojobot_domain::clock::Clock::Real,
        )
        .serialised_by(writer.serial());
        let home = EntityId("thing:kettle".into());
        writes
            .add_entity(NewEntity::new(home.clone(), "Kettle", "fixture"))
            .await
            .unwrap();
        // The observed recorder has two histories of depth two, then two of one.
        for (index, text) in [
            "alpha history",
            "beta history",
            "Load kettle sits on shelf 1 of aisle 1",
            "Load kettle sits on shelf 2",
        ]
        .into_iter()
        .enumerate()
        {
            let Guarded::Written(fact) = writes
                .capture(NewFact::about(
                    home.clone(),
                    text,
                    jiff::civil::date(2026, 9, 1),
                ))
                .await
                .unwrap()
            else {
                panic!("the recorded claim is admitted")
            };
            if index < 2 {
                writes
                    .update_fact(
                        &fact.address(),
                        FactPatch {
                            content: Some(format!("{text} revised")),
                            ..Default::default()
                        },
                        &home,
                    )
                    .await
                    .unwrap();
            }
        }
        writer.drain().await;
    }
    let supplied = Provisions::new(vec![Provision::prose(
        EntityId("thing:kettle".into()),
        "alpha supplied text",
    )]);
    jojobot_adapters::testing::declare_shipped_kinds_in_the_log_supplying(pool, &supplied).await;
    let before = log_claim_shape(pool).await;
    let histories_before = calibration_histories(pool).await;
    assert_eq!((before[0], before[1], before[3]), (5, 7, 2));
    assert_eq!(histories_before.len(), 5, "supplied defaults are counted");
    grow_log_claims(pool).await;
    let after = log_claim_shape(pool).await;
    let histories_after = calibration_histories(pool).await;
    store.stop().await;
    assert_claim_calibration(before, after, &histories_before, &histories_after);

    let mut missing = histories_after.clone();
    let mut missing_shape = after;
    let mut ordinary = 0;
    for (record, history) in &histories_before {
        if history.len() == 1
            && !record
                .0
                .starts_with(jojobot_domain::log::claims::import::SUPPLY_PREFIX)
        {
            ordinary += 1;
            let removed = missing.get_mut(record).unwrap().pop().unwrap();
            let removed = removed.claim.expect("calibration histories resolve bodies");
            missing_shape[1] -= 1;
            missing_shape[2] -=
                (removed.content.len() + removed.details.as_ref().map_or(0, String::len)) as i64;
        }
    }
    assert_eq!(ordinary, 2);
    assert!(
        std::panic::catch_unwind(|| {
            assert_claim_calibration(before, missing_shape, &histories_before, &missing);
        })
        .is_err(),
        "the oracle accepted omitted ordinary-claim padding"
    );
}

/// **The padding lifts each copied text to production's bytes and touches no link.**
/// A write of a claim is lifted to the bytes production's writes carry, content and
/// details together, and a mail to the bytes of production's mails; one already longer
/// stays as it is. A value that holds an id stays whole, since a longer id names
/// nothing, and a plain field value is not production's lever and stays as written.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn padding_lifts_the_copied_text_to_production_bytes_and_leaves_links_alone() {
    let scratch = Scratch::new("pad-the-text");
    let mut store = scaling_store(&scratch).await;
    let pool = store.pool().clone();
    jojobot_adapters::testing::legacy_import_tables(&pool)
        .await
        .expect("the recorded legacy tables");
    let long = "x".repeat(PRODUCTION_FACT_WRITE_BYTES as usize + 50);
    for sql in [
        "INSERT INTO fact (entity, id, content, provenance, status, recorded_at)
           VALUES ('person:homer', 'f1', 'a claim', 'testimony', 'active', '2026-10-22')",
        "INSERT INTO fact_write (entity, fact_id, ordinal, content, details, provenance, status, recorded_at)
           VALUES ('person:homer', 'f1', 1, 'a claim', 'its details', 'testimony', 'active', '2026-10-22'),
                  ('person:homer', 'f1', 2, 'a claim again', NULL, 'testimony', 'active', '2026-10-22')",
        "INSERT INTO field_write (entity, `key`, ordinal, value, fact_id)
           VALUES ('person:homer', 'load_key_0', 1, 'shelf 1', 'f1'),
                  ('person:homer', 'depends_on', 1, '@#abc123', 'f1')",
        "INSERT INTO message (id, mailbox, ordinal, body, sender, sent_at, state)
           VALUES ('m1', 'inbox', 1, 'hello', 'bot:sigma', '2026-10-22T00:00:00Z', 'new')",
    ] {
        sqlx::query(sql).execute(&pool).await.expect("a row lands");
    }
    sqlx::query(
        "INSERT INTO fact_write (entity, fact_id, ordinal, content, provenance, status, recorded_at)
           VALUES ('person:homer', 'f1', 3, ?, 'testimony', 'active', '2026-10-22')",
    )
    .bind(&long)
    .execute(&pool)
    .await
    .expect("a write longer than production's lands");
    pad_the_text(&pool).await;
    let bytes = |ordinal: i64| {
        format!(
            "(SELECT LENGTH(content) + IFNULL(LENGTH(details), 0) FROM fact_write WHERE ordinal = {ordinal})"
        )
    };
    for ordinal in [1, 2] {
        assert_eq!(
            count_of(&pool, &bytes(ordinal)).await,
            PRODUCTION_FACT_WRITE_BYTES,
            "write {ordinal} carries production's bytes"
        );
    }
    assert_eq!(
        count_of(&pool, &bytes(3)).await,
        PRODUCTION_FACT_WRITE_BYTES + 50,
        "a write already longer stays as it is"
    );
    let length = |what: &'static str| {
        let pool = pool.clone();
        async move { count_of(&pool, what).await }
    };
    assert_eq!(
        length("(SELECT LENGTH(content) FROM fact)").await,
        PRODUCTION_FACT_WRITE_BYTES,
        "a claim carries the bytes of a write"
    );
    assert_eq!(
        length("(SELECT LENGTH(value) FROM field_write WHERE `key` = 'load_key_0')").await,
        7,
        "a plain field value stays as written"
    );
    assert_eq!(
        length("(SELECT LENGTH(value) FROM field_write WHERE `key` = 'depends_on')").await,
        8,
        "a value that holds an id stays whole"
    );
    assert_eq!(
        length("(SELECT LENGTH(body) FROM message)").await,
        PRODUCTION_MAIL_BYTES,
        "a mail carries production's bytes"
    );
    store.stop().await;
}

/// **The deepest claim holds production's depth of writes, and the heaviest claim its
/// writes at production's bytes.** The two are different claims: the deepest is the one
/// with the most writes the grown store has, the heaviest the next. A write is the
/// whole row copied under the next ordinal.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_deepest_and_the_heaviest_claim_reach_production_depth_and_bytes() {
    let scratch = Scratch::new("grow-the-depth");
    let mut store = scaling_store(&scratch).await;
    let pool = store.pool().clone();
    for (fact, writes) in [("f1", 3), ("f2", 2), ("f3", 1)] {
        sqlx::query(
            "INSERT INTO fact (entity, id, content, provenance, status, recorded_at)
               VALUES ('person:marge', ?, 'a claim', 'testimony', 'active', '2026-10-22')",
        )
        .bind(fact)
        .execute(&pool)
        .await
        .expect("a claim lands");
        for ordinal in 1..=writes {
            sqlx::query(
                "INSERT INTO fact_write (entity, fact_id, ordinal, content, provenance, status, recorded_at)
                   VALUES ('person:marge', ?, ?, 'a claim', 'testimony', 'active', '2026-10-22')",
            )
            .bind(fact)
            .bind(ordinal)
            .execute(&pool)
            .await
            .expect("a write lands");
        }
    }
    grow_the_depth(&pool).await;
    let writes = |fact: &'static str| {
        let pool = pool.clone();
        async move {
            count_of(
                &pool,
                &format!("(SELECT COUNT(*) FROM fact_write WHERE fact_id = '{fact}')"),
            )
            .await
        }
    };
    assert_eq!(
        writes("f1").await,
        PRODUCTION_DEEPEST_FACT_WRITES,
        "deepest"
    );
    assert_eq!(writes("f2").await, PRODUCTION_HEAVY_FACT_WRITES, "heaviest");
    assert_eq!(writes("f3").await, 1, "a third claim is left as it was");
    let lightest = count_of(
        &pool,
        "(SELECT MIN(LENGTH(content)) FROM fact_write WHERE fact_id = 'f2')",
    )
    .await;
    assert_eq!(
        lightest, PRODUCTION_HEAVY_FACT_WRITE_BYTES,
        "every write of the heaviest claim carries its bytes"
    );
    store.stop().await;
}

/// **The pre-import log holds the events and the batches it is asked for**, the
/// events spread as evenly as whole events allow, the earlier batches taking the
/// remainder.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_pre_import_log_holds_the_events_and_batches_it_is_asked_for() {
    let scratch = Scratch::new("pre-import-log");
    let mut store = scaling_store(&scratch).await;
    let pool = store.pool().clone();
    add_the_pre_import_log(&pool, 7, 3).await;
    let log = DoltLog::open(pool.clone(), Writer::default())
        .await
        .expect("the log opens");
    let held = log
        .read_from(Position(0), 1_000)
        .await
        .expect("the log reads");
    let sizes: Vec<usize> = held.iter().map(|batch| batch.members().len()).collect();
    store.stop().await;
    assert_eq!(sizes, vec![3, 2, 2]);
}

/// **How many objects the claims events of `batches` create**, which is how many things the
/// log holds: a store whose build writes no entity row records them only there.
fn things_in_the_log(batches: &[SealedBatch]) -> i64 {
    use jojobot_domain::log::claims::ClaimEvent;

    batches
        .iter()
        .flat_map(|batch| batch.members())
        .filter_map(|member| {
            jojobot_adapters::claims_log::codec::decode_own(member)
                .expect("the claims event decodes")
        })
        .filter(|event| matches!(event.payload, ClaimEvent::ObjectCreated { .. }))
        .count() as i64
}

fn claims_counts(batches: &[SealedBatch]) -> (usize, usize) {
    use jojobot_domain::log::claims::ClaimEvent;

    let mut records = 0;
    let mut imports = 0;
    for member in batches.iter().flat_map(|batch| batch.members()) {
        if let Some(event) = jojobot_adapters::claims_log::codec::decode_own(member)
            .expect("the claims event decodes")
        {
            // The supply reconcile appends the build's page as a record of its own
            // under the supply identity; the import counts the stored claims only.
            records += usize::from(matches!(
                &event.payload,
                ClaimEvent::RecordCreated { record, .. }
                    if !record.0.starts_with(jojobot_domain::log::claims::import::SUPPLY_PREFIX)
            ));
            imports += usize::from(matches!(event.payload, ClaimEvent::ImportCompleted { .. }));
        }
    }
    (records, imports)
}

/// **The claims State the production seam holds, copied out of the writer that opened the log.**
/// Opening a `DoltLog` over a writer runs a job of that writer, which opens the seam production
/// serves from: it replays both families and imports nothing into a log that already holds the
/// import. The lend answers only when the import is in the log and no member is unread, so the
/// State this returns is the State a read would be answered from, not one a test rebuilt.
pub(crate) fn claims_state_from(writer: &Writer) -> jojobot_domain::log::claims::State {
    let mut taken = None;
    let answered = writer
        .family_port()
        .lend_claims(&mut |state| taken = Some(state.clone()));
    assert!(
        answered,
        "the seam's claims State could not answer: the import is not in the log, or a member is unread"
    );
    taken.expect("the lend answered and ran its reader")
}

async fn compare_grown_claims() -> Scratch {
    use jojobot_domain::memory::EntityId;
    use jojobot_exercise::surface::Surface;
    use serde_json::json;

    let mut running = recording(Scratch::new("grown-claims-seed"));
    running.first_answer();
    let surface = Surface::connect(&format!("http://127.0.0.1:{}/mcp", running.http_port))
        .await
        .expect("the seed connects");
    let boot = surface
        .must(
            "start_here",
            json!({"bot": "assistant", "resume": "new", "brief": true}),
        )
        .await
        .expect("the seed boots");
    let sid = boot["session"]["sid"]
        .as_str()
        .expect("the seed has a session");
    surface
        .must(
            "add_entity",
            json!({
                "kind": "thing", "handle": "kettle", "name": "Kettle",
                "source": "user-named", "sid": sid,
            }),
        )
        .await
        .expect("the seed thing is written");
    surface
        .must(
            "capture",
            json!({
                "subject": "thing:kettle",
                "content": "Load kettle sits on shelf 1 of aisle 1",
                "sets": {"load_key_0": "shelf 1"}, "sid": sid,
            }),
        )
        .await
        .expect("the seed claim is written");
    surface
        .must(
            "capture",
            json!({
                "subject": "thing:kettle", "content": "Load kettle sits on shelf 2", "sid": sid,
            }),
        )
        .await
        .expect("the second log claim is written");
    surface
        .must(
            "post_message",
            json!({"to": "assistant", "body": "The kettle sits on shelf 1", "sid": sid}),
        )
        .await
        .expect("the recorder has a message seed");
    surface.finish().await;
    let seed = running.stopped().0;
    // **The recorder's log is the record of the seed**, so nothing removes it and no row
    // is imported: the head schema applies and the store is dumped as the recorder left it.
    let mut store = scaling_store(&seed).await;
    store.stop().await;
    let recording = seed.0.join("recording");
    dump_grown_store(&seed, &recording, "tool-written seed, the log alone");
    let restored = restore_dump("grown-claims-restored", recording.to_str().unwrap(), false).await;
    let mut store = Dolt::start(&restored.0.join("db"), free_port())
        .await
        .expect("the restored store opens");
    let pool = store.pool().clone();
    let seam_writer = Writer::default();
    jojobot_adapters::testing::open_seam(&seam_writer, &pool).await;
    let memory = jojobot_adapters::served_state::ServedState::over(seam_writer.clone()).reads();
    let entity = EntityId("thing:kettle".into());
    let facts = memory.recall(&entity).expect("the claims read");
    let facts: Vec<_> = facts
        .iter()
        .filter(|fact| fact.content.starts_with("Load kettle sits on shelf"))
        .collect();
    assert_eq!(
        facts.len(),
        2,
        "the seed's two claims reach the served State"
    );
    // The opened seam owns the log lock; inspect through that same writer.
    seam_writer.drain().await;
    let log = DoltLog::open(pool.clone(), seam_writer.clone())
        .await
        .expect("the restored log opens");
    let batches = log
        .read_from(Position(0), 100_000)
        .await
        .expect("the restored events read");
    let imported = claims_counts(&batches);
    assert!(
        imported.0 >= 1,
        "the log holds the seed's claim as a record: {imported:?}"
    );
    assert_eq!(imported.1, 1, "the log holds one completed import");
    let held = claims_state_from(&seam_writer);
    let addresses: Vec<_> = facts
        .iter()
        .map(|fact| fact.address().to_string())
        .collect();
    for fact in facts {
        let address = fact.address();
        let located = held
            .claim_at(&address.to_string())
            .unwrap_or_else(|| panic!("the restored claims State omitted claim {address}"));
        assert_eq!(held.fact(&located.record).unwrap().content, fact.content);
        let history = memory
            .claim_history(&address)
            .expect("the claim history reads");
        assert_eq!(history.len(), 1, "{address}: the seed wrote the claim once");
        assert_eq!(
            held.claim_history(&located.record).len(),
            history.len(),
            "{address}: every revision reaches the held State"
        );
    }
    let object = held
        .resolve("thing:kettle")
        .expect("the held thing resolves");
    let rows = memory
        .history(&entity, "load_key_0")
        .expect("the key history reads");
    assert_eq!(rows.len(), 1, "the seed wrote the key once");
    let mut state_rows = held
        .key_trails(object)
        .history
        .remove("load_key_0")
        .expect("the held key has its history");
    // State trails keep the permanent identity of the home; the port serves its
    // current handle. The writer is already served as the handle its bot answers to.
    for write in &mut state_rows {
        write.fact.home = held
            .handle(&jojobot_domain::log::ObjectId(write.fact.home.0.clone()))
            .expect("a history home has its served handle");
    }
    assert_eq!(
        state_rows, rows,
        "the key writes of the log reach the held State"
    );
    store.stop().await;
    let mut second = spawn(restored);
    second.first_answer();
    let restored = second.stopped().0;
    let mut store = Dolt::start(&restored.0.join("db"), free_port())
        .await
        .expect("the replayed store opens");
    let replay_writer = Writer::default();
    let log = DoltLog::open(store.pool().clone(), replay_writer.clone())
        .await
        .expect("the replayed log opens");
    assert_eq!(
        claims_counts(&log.read_from(Position(0), 100_000).await.unwrap()),
        imported,
        "the second head boot replays without importing again"
    );
    let replayed = claims_state_from(&replay_writer);
    for address in addresses {
        assert!(replayed.claim_at(&address).is_some(), "{address}");
    }
    store.stop().await;
    restored
}

/// **One tool call to a running server**, answered as the client received it. An
/// answer that is an error fails the case.
async fn call(
    peer: &rmcp::Peer<rmcp::RoleClient>,
    name: &'static str,
    arguments: serde_json::Value,
) -> serde_json::Value {
    use rmcp::model::CallToolRequestParams;
    let result = peer
        .call_tool(
            CallToolRequestParams::new(name)
                .with_arguments(arguments.as_object().expect("an object").clone()),
        )
        .await
        .unwrap_or_else(|e| panic!("{name} failed: {e}"));
    let text = serde_json::to_value(&result).expect("a result serializes");
    assert!(text["isError"] != true, "{name} was an error: {text}");
    text
}

/// **The JSON a tool answered with**, from the text of its first content block.
fn answer_of(result: &serde_json::Value) -> serde_json::Value {
    result["content"][0]["text"]
        .as_str()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(text).ok())
        .unwrap_or_default()
}

/// **A write**, answered. A name that resembles a known one comes back blocked with
/// a token that lets the same call through, which a bulk writer takes. A refused
/// write is a successful call, so the answer is read: a write that did not land
/// would leave the store smaller than the case says. Returns the answer of the call
/// that wrote.
async fn writing(
    peer: &rmcp::Peer<rmcp::RoleClient>,
    name: &'static str,
    arguments: serde_json::Value,
) -> serde_json::Value {
    let first = answer_of(&call(peer, name, arguments.clone()).await);
    assert!(
        first["wrote"] != false || first["status"] == "blocked",
        "{name} wrote nothing: {first}"
    );
    if first["status"] != "blocked" {
        return first;
    }
    let token = first["override_token"]
        .as_str()
        .unwrap_or_else(|| panic!("{name} was blocked with no token: {first}"))
        .to_string();
    let mut again = arguments;
    again["override_token"] = token.into();
    let second = answer_of(&call(peer, name, again).await);
    assert!(
        second["status"] != "blocked",
        "{name} was blocked after its token: {second}"
    );
    second
}

/// **Write the rows of the grown store through the server's own front door.** The
/// recorded store holds a few dozen things and a handful of messages; the fold
/// fill and the search index cost what the instance holds, so a boot measured
/// over that store says little. Each thing is written by `add_entity` and given
/// one claim with [`SETS_PER_CLAIM`] keys by `capture`; [`TOOL_MESSAGES`] messages
/// are posted by `post_message` and the sessions started by `start_here`, so
/// every table gets rows the server really writes. [`scale_to_production`] then
/// copies them up to the instance's counts. Only the recorder runs this, and CI
/// caches the result. Nothing here is committed (rule 661), and [`prepare`]
/// refuses a store smaller than [`PRODUCTION_THINGS`] and
/// [`PRODUCTION_MESSAGES`].
async fn grow(port: u16) {
    use rmcp::ServiceExt;
    use rmcp::model::{ClientCapabilities, ClientInfo, Implementation};
    use rmcp::transport::StreamableHttpClientTransport;

    let client = ClientInfo::new(
        ClientCapabilities::default(),
        Implementation::new("boot-measures-grow", "0.0.1"),
    )
    .serve(StreamableHttpClientTransport::from_uri(format!(
        "http://127.0.0.1:{port}/mcp"
    )))
    .await
    .expect("the client connects to the server");
    let started = Instant::now();
    let peer = client.peer().clone();

    // **The recorded store may hold a run of this bot**, and a boot then offers
    // resume-or-new and hands back no sid until it is answered.
    let mut sid = None;
    let mut answered = String::new();
    for arguments in [
        serde_json::json!({ "bot": "assistant", "brief": true }),
        serde_json::json!({ "bot": "assistant", "brief": true, "resume": "new" }),
    ] {
        let booted = call(&peer, "start_here", arguments).await;
        let text = booted["content"][0]["text"].as_str().unwrap_or_default();
        answered = text.chars().take(2_000).collect();
        sid = serde_json::from_str::<serde_json::Value>(text)
            .ok()
            .and_then(|json| json["session"]["sid"].as_str().map(str::to_string));
        if sid.is_some() {
            break;
        }
    }
    let sid = sid.unwrap_or_else(|| panic!("the default identity boots; it answered: {answered}"));

    let mut shards = tokio::task::JoinSet::new();
    for shard in 0..GROW_CLIENTS {
        let (peer, sid) = (peer.clone(), sid.clone());
        shards.spawn(async move {
            for n in (shard..PRODUCTION_THINGS).step_by(GROW_CLIENTS as usize) {
                let word = scrambled(n);
                let handle = format!("load-{word}");
                writing(
                    &peer,
                    "add_entity",
                    serde_json::json!({
                        "kind": "thing", "handle": handle, "name": format!("Load {word}"),
                        "source": "user-named", "sid": sid,
                    }),
                )
                .await;
                let sets: serde_json::Map<String, serde_json::Value> = (0..SETS_PER_CLAIM)
                    .map(|key| {
                        (
                            format!("load_key_{key}"),
                            format!("value {key} of {word}").into(),
                        )
                    })
                    .collect();
                writing(
                    &peer,
                    "capture",
                    serde_json::json!({
                        "subject": format!("thing:{handle}"),
                        "content": format!(
                            "Load {word} sits on shelf {} of aisle {}", n % 97, n % 31
                        ),
                        "sets": sets,
                        "provenance": "testimony", "recorded_at": "2026-07-01", "sid": sid,
                    }),
                )
                .await;
                if shard == 0 && n % 400 == 0 {
                    record(&format!(
                        "grow: things at {n} after {} s",
                        started.elapsed().as_secs()
                    ));
                }
            }
            for n in (shard..TOOL_MESSAGES).step_by(GROW_CLIENTS as usize) {
                writing(
                    &peer,
                    "post_message",
                    serde_json::json!({
                        "to": "assistant",
                        "subject": format!("load message {n}"),
                        "body": format!(
                            "Load message {n} about shelf {} and aisle {}", n % 97, n % 31
                        ),
                        "sid": sid,
                    }),
                )
                .await;
                if shard == 0 && n % 1600 == 0 {
                    record(&format!(
                        "grow: messages at {n} after {} s",
                        started.elapsed().as_secs()
                    ));
                }
            }
        });
    }
    while let Some(done) = shards.join_next().await {
        done.expect("a grow client finished");
    }
    // **Sessions**, one at a time: `new` starts a run of the default identity and
    // a wrap ends it with its story, as a real session does, so the next one
    // starts. The first run left alone allowed seven; the cause of the stop is
    // unknown, so the first answer without a sid ends the loop and its words go to
    // the measure log.
    let mut sessions = 0;
    for _ in 0..PRODUCTION_SESSIONS {
        let booted = call(
            &peer,
            "start_here",
            serde_json::json!({ "bot": "assistant", "brief": true, "resume": "new" }),
        )
        .await;
        let text = booted["content"][0]["text"].as_str().unwrap_or_default();
        let started_sid = serde_json::from_str::<serde_json::Value>(text)
            .ok()
            .and_then(|json| json["session"]["sid"].as_str().map(str::to_string));
        let Some(started_sid) = started_sid else {
            record(&format!(
                "grow: sessions stopped after {sessions}; start_here answered: {}",
                text.chars().take(1_500).collect::<String>()
            ));
            break;
        };
        call(
            &peer,
            "wrap_session",
            serde_json::json!({ "sid": started_sid, "story": "A load session: started to give the store a run, and wrapped at once." }),
        )
        .await;
        sessions += 1;
    }
    record(&format!(
        "grow: {PRODUCTION_THINGS} things, {TOOL_MESSAGES} messages and {sessions} sessions written by {GROW_CLIENTS} clients in {} s",
        started.elapsed().as_secs()
    ));
    client.cancel().await.expect("the client closes");
}

/// **A name that resembles no other**, so the server's near-miss screen on names
/// lets each written thing through: ten letters from a mix of the number.
fn scrambled(n: i64) -> String {
    let mut x = (n as u64).wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    (0..10)
        .map(|i| char::from(b'a' + ((x >> (i * 5)) % 26) as u8))
        .collect()
}

/// What the store held when a case was measured.
struct Size {
    things: i64,
    messages: i64,
    events: u64,
}

fn batch(id: &str, head: Position, first: u64, count: u64) -> SealedBatch {
    let at = jiff::Timestamp::from_second(1_700_000_000).unwrap();
    let members = (first..first + count)
        .map(|n| {
            jojobot_adapters::teaching_log::codec::encode(&TeachingEvent::Recorded {
                run: RunId(format!("r{n:06}")),
                domain: "claims".into(),
                taught_at: at,
            })
        })
        .collect();
    SealedBatch::seal(BatchId(id.into()), head, at, 1, members).unwrap()
}

/// What a case does to the log's snapshot.
#[derive(Clone, Copy, Debug)]
enum Plan {
    /// No snapshot: a full replay.
    None,
    /// A snapshot at the head.
    Warm,
    /// A snapshot at half the tail; the other half follows it.
    Stale,
    /// A snapshot at the head, then made unusable by a change of the log's
    /// representation epoch.
    Invalidated,
    /// A snapshot of the log as it was before the tail, so the tail alone is
    /// uncovered whatever the recorded log held.
    Behind,
}

/// Append `events` events to the log of the store in `state`, then leave the
/// snapshot as `plan` says. Returns what the store held.
async fn prepare(state: &Scratch, plan: Plan, events: u64) -> Size {
    let mut store = Dolt::start(&state.0.join("db"), free_port())
        .await
        .expect("the store comes up with no binary over it");
    let pool = store.pool().clone();
    let writer = Writer::default();
    // **The log of the grown store holds the claims the boot imported**, and the
    // snapshot replay decodes a declared type that points at a kind only in a
    // process that holds the kind set. The binary loads it at boot; this process
    // loads the 25 shipped kinds here. A kind the store declares itself would
    // need `kinds::seed` over the store, which this case does not do.
    let log = DoltLog::open(pool.clone(), writer.clone())
        .await
        .expect("the log opens");
    // **The binary's first boot and stop left a snapshot of the restored log**,
    // so the case starts from none unless it takes one.
    sqlx::query("DELETE FROM log_snapshot")
        .execute(&pool)
        .await
        .expect("the snapshot slot is cleared");
    if matches!(plan, Plan::Behind) {
        take_snapshot(&log, jiff::Timestamp::now())
            .await
            .expect("the baseline snapshot");
    }
    let half = (events / PER_BATCH) / 2;
    let mut head = log.head().expect("the log holds a head");
    for n in 0..events / PER_BATCH {
        let sealed = batch(
            &format!("measure-{n}"),
            head,
            1_000_000 + n * PER_BATCH,
            PER_BATCH,
        );
        log.append(head, &sealed).await.expect("the batch lands");
        head = sealed.range().last;
        if matches!(plan, Plan::Stale) && n + 1 == half {
            take_snapshot(&log, jiff::Timestamp::now())
                .await
                .expect("the half snapshot");
        }
    }
    if matches!(plan, Plan::Warm | Plan::Invalidated) {
        take_snapshot(&log, jiff::Timestamp::now())
            .await
            .expect("the snapshot");
    }
    if matches!(plan, Plan::Invalidated) {
        let payload: Vec<u8> =
            sqlx::query_scalar("SELECT payload FROM event_log WHERE slot = 'validity'")
                .fetch_one(&pool)
                .await
                .expect("the validity slot");
        let mut validity: serde_json::Value = serde_json::from_slice(&payload).unwrap();
        let epoch = validity["representation_epoch"].as_u64().unwrap_or(0);
        validity["representation_epoch"] = (epoch + 1).into();
        sqlx::query("UPDATE event_log SET payload = ? WHERE slot = 'validity'")
            .bind(serde_json::to_vec(&validity).unwrap())
            .execute(&pool)
            .await
            .expect("the validity changes");
    }
    let count = |table: &'static str| {
        let pool = pool.clone();
        async move {
            sqlx::query_scalar::<_, i64>(sqlx::AssertSqlSafe(format!(
                "SELECT COUNT(*) FROM {table}"
            )))
            .fetch_one(&pool)
            .await
            .expect("a count")
        }
    };
    // **The things are the objects the log holds**: the last deployed build writes no
    // entity row, so the table holds none and the log is where a thing is recorded.
    let things = things_in_the_log(
        &log.read_from(Position(0), 1_000_000)
            .await
            .expect("the log reads"),
    );
    let size = Size {
        things,
        messages: count("message").await,
        events: head.0,
    };
    assert!(
        size.things >= PRODUCTION_THINGS && size.messages >= PRODUCTION_MESSAGES,
        "the measured store is smaller than production: {} things, {} messages",
        size.things,
        size.messages
    );
    drop(log);
    writer.drain().await;
    drop(writer);
    store.stop().await;
    size
}

/// **Where the numbers are kept.** A passing test's output is captured and the
/// job log shows none of it, so each measured boot appends to a file under
/// `target/bar`, which CI uploads with the run's other logs.
fn record(text: &str) {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/bar");
    std::fs::create_dir_all(&dir).expect("target/bar");
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("boot-measures.log"))
        .expect("the measures file");
    writeln!(file, "{text}").expect("the measures file takes the line");
}

/// **A copy of a stopped store**, made before anything boots it, so the same boot
/// can be run over the same bytes again.
fn copy_of(state: &Scratch, name: &str) -> Scratch {
    let dir = jojobot_adapters::testing::scratch_path(name);
    let _ = std::fs::remove_dir_all(&dir);
    let copied = Command::new("cp")
        .arg("-a")
        .arg(&state.0)
        .arg(&dir)
        .status()
        .expect("the copy runs");
    assert!(copied.success(), "the store copies");
    Scratch(dir)
}

/// **The boot of `run`, then the same boot again over `copy`**, both recorded,
/// before either is judged. The first starts as soon as the template was copied;
/// the second starts once the first has answered, while the first process is still
/// resident (the caller stops it), on a copy made before the first, so the files
/// the second reads are the bytes the first read, and the page cache holds them. **Both
/// boots are reported against the 20 s** (wall and cpu), and **the memory bound is
/// asserted on both**. Neither boot fails on time: the second is not faster than the
/// first on the shared runner, so no boot stands for a restart on the same host.
fn measured_twice(case: &str, size: &Size, run: &mut Running, copy: Scratch) -> Duration {
    let first = measure(case, size, run);
    let mut again = spawn(copy);
    let second = measure(&format!("{case} second boot"), size, &mut again);
    let _ = again.stopped();
    record(&format!(
        "boot-pair {case}: first {} ms (cpu {} ms), second {} ms (cpu {} ms); peak first {} kB, second {} kB",
        first.took.as_millis(),
        first.cpu_ms,
        second.took.as_millis(),
        second.cpu_ms,
        first.peak,
        second.peak
    ));
    for (label, boot) in [("first", &first), ("second", &second)] {
        let verdict = |ms: u128| {
            if ms < BOOT_BOUND.as_millis() {
                "within"
            } else {
                "OVER"
            }
        };
        record(&format!(
            "boot-bar {case} {label}: wall {} ms {} {} ms; cpu {} ms {} {} ms",
            boot.took.as_millis(),
            verdict(boot.took.as_millis()),
            BOOT_BOUND.as_millis(),
            boot.cpu_ms,
            verdict(u128::from(boot.cpu_ms)),
            BOOT_BOUND.as_millis()
        ));
    }
    assert_memory(case, &first);
    assert_memory(&format!("{case} second boot"), &second);
    second.took
}

#[derive(Clone, Copy)]
struct Boot {
    took: Duration,
    cpu_ms: u64,
    peak: u64,
    server: u64,
    store: u64,
}

/// Only memory fails a case. Wall time and cpu time are reported against
/// `BOOT_BOUND` on every run and never fail it: wall time moves with the runner.
fn assert_memory(case: &str, boot: &Boot) {
    let Boot {
        took: _,
        cpu_ms: _,
        peak,
        server,
        store,
    } = *boot;
    let bound = memory_bound_kib();
    assert!(
        peak < bound,
        "{case}: peak memory was {peak} kB (server {server} + store {store}), over \
         {bound} kB (the module's memoryMax)"
    );
}

/// One measured boot: wait for its first answer, read its peak memory, and record
/// the numbers with the steps the server timed. It asserts nothing.
fn measure(case: &str, size: &Size, run: &mut Running) -> Boot {
    let took = run.first_answer();
    let (server, store) = run.peaks_kib();
    let cpu = run.cpu_ms();
    let peak = server + store;
    // The boot steps the server timed itself: the snapshot load and replay, the
    // fold fill, the search index and the rest.
    let steps: Vec<&str> = run
        .seen
        .iter()
        .filter(|line| line.contains("elapsed_ms") || line.contains("event log boot"))
        .map(String::as_str)
        .collect();
    // **Who owns the bytes**: the server's process and the store it started.
    let share = |part: u64| part * 100 / peak.max(1);
    let (owner, owned) = if server >= store {
        ("the server", server)
    } else {
        ("the store", store)
    };
    record(&format!(
        "boot-measure {case}: things={} messages={} log_events={} \
         start_to_first_answer_ms={} cpu_ms={cpu} peak_rss_kib={peak} (server {server} + store {store}); \
         {owner} owns {} per cent of the peak, {owned} kB (server {} per cent, store {} per cent) \
         against a bound of {} kB\n  {}",
        size.things,
        size.messages,
        size.events,
        took.as_millis(),
        share(owned),
        share(server),
        share(store),
        memory_bound_kib(),
        steps.join("\n  ")
    ));
    Boot {
        took,
        cpu_ms: cpu,
        peak,
        server,
        store,
    }
}

async fn case(name: &str, plan: Plan, from_snapshot: bool) {
    let state = restored_store(&format!("jojobot-measure-{name}")).await;
    let size = prepare(&state, plan, EVENTS).await;
    let copy = copy_of(&state, &format!("jojobot-measure-{name}-again"));
    let mut run = spawn(state);
    measured_twice(name, &size, &mut run, copy);
    let line = run.log_boot();
    assert!(
        line.contains(&format!("from_snapshot={from_snapshot}")),
        "{name}: the boot took the other path: {line}"
    );
    let _ = run.stopped();
}

/// No snapshot: the boot replays the whole tail.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_boot_with_no_snapshot_replays_the_log() {
    case("none", Plan::None, false).await;
}

/// A snapshot at the head: the boot loads it and replays nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_boot_with_a_warm_snapshot_loads_it() {
    case("warm", Plan::Warm, true).await;
}

/// A snapshot behind the head: the boot loads it and replays the rest.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_boot_with_a_stale_snapshot_loads_it_and_replays_the_tail() {
    case("stale", Plan::Stale, true).await;
}

/// A snapshot the log's epoch no longer accepts: the boot replays.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_boot_with_an_invalidated_snapshot_replays_the_log() {
    case("invalidated", Plan::Invalidated, false).await;
}

/// **A server killed after writing boots from the snapshot it had.** The first
/// process replays a store with a tail and stops orderly, leaving a snapshot;
/// a second boots, is killed with no stop, and a third boots from the same
/// snapshot with the tail it had.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_boot_after_a_crash_loads_the_snapshot_the_stop_left() {
    let state = restored_store("jojobot-measure-crash").await;
    let size = prepare(&state, Plan::None, EVENTS).await;
    let mut first = spawn(state);
    first.first_answer();
    let (state, _) = first.stopped();
    // Replay publishes a snapshot and the keeper credits it. Read the stored
    // coverage: a redundant keeper publication is not needed to leave a snapshot.
    let mut store = Dolt::start(&state.0.join("db"), free_port())
        .await
        .expect("the stopped store opens");
    let covered: u64 =
        sqlx::query_scalar("SELECT covered_position FROM log_snapshot WHERE slot = 'snapshot'")
            .fetch_one(store.pool())
            .await
            .expect("the first process left a snapshot");
    assert!(
        covered >= size.events,
        "the snapshot covers the prepared log"
    );
    store.stop().await;
    let mut second = spawn(state);
    second.first_answer();
    assert!(second.log_boot().contains("from_snapshot=true"));
    let state = second.killed();
    let copy = copy_of(&state, "jojobot-measure-crash-again");
    let mut third = spawn(state);
    measured_twice("crash", &size, &mut third, copy);
    assert!(
        third.log_boot().contains("from_snapshot=true"),
        "{}",
        third.log_boot()
    );
    let _ = third.stopped();
}

/// **An orderly stop publishes a snapshot the next boot loads, and the stop is
/// what published it.** The tail is far under the cadence and the process runs
/// for seconds, so no tick finds a snapshot due: the only moment that can publish
/// it is the stop, and the log line says that is the one that did.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_orderly_stop_publishes_a_snapshot_the_next_boot_loads() {
    let state = restored_store("jojobot-measure-stop").await;
    let size = prepare(&state, Plan::Behind, SMALL_TAIL).await;
    let mut first = spawn(state);
    first.first_answer();
    // The snapshot is of the log before the tail, so exactly the tail is replayed
    // and exactly the tail is uncovered, whatever size the recorded log has.
    assert!(
        first.log_boot().contains("from_snapshot=true"),
        "the case starts from the baseline snapshot: {}",
        first.log_boot()
    );
    assert_eq!(
        first.boot_field("tail_batches"),
        SMALL_TAIL / PER_BATCH,
        "{}",
        first.log_boot()
    );
    let (state, seen) = first.stopped();
    let covered = seen
        .iter()
        .find(|line| line.contains("snapshot taken at shutdown"))
        .unwrap_or_else(|| {
            panic!(
                "the stop took no snapshot. What it said:\n{}",
                seen.join("\n")
            )
        })
        .split_whitespace()
        .find_map(|field| {
            field
                .strip_prefix("covered=")
                .and_then(|n| n.parse::<u64>().ok())
        })
        .expect("the shutdown snapshot names its covered position");
    // Release notes can append after the first answer; the final snapshot must
    // cover those too, rather than pinning the head from before the boot.
    assert!(covered >= size.events, "the prepared tail is covered");
    assert!(
        !seen
            .iter()
            .any(|line| line.contains("snapshot taken covered")),
        "a tick published it before the stop"
    );
    let copy = copy_of(&state, "jojobot-measure-stop-again");
    let mut second = spawn(state);
    measured_twice("stop", &size, &mut second, copy);
    // The stop's snapshot covers the head: loaded, with nothing left to replay.
    assert!(
        second.log_boot().contains("from_snapshot=true"),
        "{}",
        second.log_boot()
    );
    assert_eq!(
        second.boot_field("tail_batches"),
        0,
        "{}",
        second.log_boot()
    );
    assert_eq!(
        second.boot_field("restored_at"),
        second.boot_field("head"),
        "{}",
        second.log_boot()
    );
    assert_eq!(second.boot_field("head"), covered, "{}", second.log_boot());
    let _ = second.stopped();
}
