//! **The ready line's read of production's p95.** The size phase prints it beside
//! the series net, so each ready line shows the p95 and p50 of the four main verbs
//! against the 9.3.2.3 baseline. The reader is `scripts/production-p95`, which owns
//! the query, the window and the baseline; this module runs it and passes its table
//! on.
//!
//! **It refuses nothing.** A reading that could not be made is one line that says
//! why, and the phase goes on, like the benchmark's. **The read is made only when
//! the caller has the store's address**, so a run with no address (CI, a dev host)
//! makes no network call and prints one line that names the variable. **The read is
//! bounded in wall-clock time**: the tool limits each socket operation, which does
//! not bound a store that sends a byte at a time, so the child is killed at
//! [`LIMIT`]. **Only the tool's own `production p95 not read` line is printed from
//! its stderr**: a traceback ends with the text of the error, which can hold the
//! address, and the address lives only in the environment.

use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// The environment variable that holds the VictoriaMetrics root. The tool reads the
/// same name; the host lives only in the environment, never in this repository.
pub const API_VARIABLE: &str = "PRODUCTION_P95_API";

/// The reader, from the repository root.
const TOOL: &str = "scripts/production-p95";

/// How long the read may take before it is stopped.
pub const LIMIT: Duration = Duration::from_secs(90);

/// The words the tool starts the line with when it could not read.
const NOT_READ: &str = "production p95 not read";

/// Everything a pipe holds, read on its own thread until the child closes it.
fn drain<R: Read + Send + 'static>(pipe: Option<R>) -> std::thread::JoinHandle<String> {
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut pipe) = pipe {
            let _ = pipe.read_to_end(&mut bytes);
        }
        String::from_utf8_lossy(&bytes).into_owned()
    })
}

/// **The lines the ready line prints for production's p95.** At least one line, and
/// never a failure. `api` is the value of [`API_VARIABLE`].
pub fn report(root: &Path, api: Option<&str>) -> Vec<String> {
    report_within(root, api, LIMIT)
}

/// [`report`] with the wall-clock limit given. The tool exits 0 for a full table and
/// 3 for a table with a hole; both print as the tool wrote them, the hole as
/// `no reading`. Any other exit is a reading that was not made, and says so in one
/// line.
pub fn report_within(root: &Path, api: Option<&str>, limit: Duration) -> Vec<String> {
    let Some(api) = api.filter(|api| !api.is_empty()) else {
        return vec![format!(
            "{NOT_READ}: {API_VARIABLE} is not set: set it to the VictoriaMetrics root"
        )];
    };
    let mut child = match Command::new(root.join(TOOL))
        .env(API_VARIABLE, api)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(child) => child,
        Err(e) => return vec![format!("{NOT_READ}: {TOOL} did not run: {e}")],
    };
    // The pipes are drained while the child runs, so a full pipe never stalls it.
    let stdout = drain(child.stdout.take());
    let stderr = drain(child.stderr.take());
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if started.elapsed() >= limit => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(e) => return vec![format!("{NOT_READ}: {TOOL} could not be waited on: {e}")],
        }
    };
    let (stdout, stderr) = (
        stdout.join().unwrap_or_default(),
        stderr.join().unwrap_or_default(),
    );
    let Some(status) = status else {
        return vec![format!(
            "{NOT_READ}: {TOOL} timed out after {} s and was stopped",
            limit.as_secs()
        )];
    };
    match status.code() {
        Some(0) | Some(3) => stdout
            .lines()
            .filter(|line| !line.trim().is_empty())
            .map(str::to_string)
            .collect(),
        code => {
            // The tool's own line says why and holds no address; a traceback's last line may.
            let own: Vec<String> = stderr
                .lines()
                .filter(|line| line.starts_with(NOT_READ))
                .map(str::to_string)
                .collect();
            if own.is_empty() {
                vec![format!(
                    "{NOT_READ}: {TOOL} exited {}",
                    code.map_or("on a signal".to_string(), |c| c.to_string())
                )]
            } else {
                own
            }
        }
    }
}
