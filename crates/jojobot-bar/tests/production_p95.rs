//! **`scripts/production-p95` prints production's p95 and p50 of the four main verbs
//! beside the 9.3.2.3 baseline, from VictoriaMetrics, and names its environment variable
//! when it cannot read.**
//!
//! Every case runs the tool against a stand-in store on a local port. The answer has the
//! shape the live store gave for the same two queries: `status`, `data.resultType`
//! `vector`, and one `{metric: {verb}, value: [timestamp, "seconds"]}` for each verb the
//! store holds. The stand-in answers each quantile by the number in the query it is asked.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

const VARIABLE: &str = "PRODUCTION_P95_API";
const VERBS: [&str; 4] = ["capture", "recall", "search", "start_here"];

fn tool() -> PathBuf {
    PathBuf::new()
        .join(env!("CARGO_MANIFEST_DIR"))
        .join("../../scripts/production-p95")
}

/// A vector answer, as the store gives it, for these verbs and seconds.
fn vector(held: &[(&str, &str)]) -> String {
    let result: Vec<Value> = held
        .iter()
        .map(|(verb, seconds)| json!({"metric": {"verb": verb}, "value": [1794989741, seconds]}))
        .collect();
    json!({"status": "success", "data": {"resultType": "vector", "result": result}}).to_string()
}

/// A stand-in store: `p95` answers a query asking 0.95, `p50` one asking 0.5. Returns its
/// address and the queries it was asked.
fn store(p95: String, p50: String) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let addr = format!("http://{}", listener.local_addr().unwrap());
    let asked = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&asked);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut request = [0u8; 8192];
            let read = stream.read(&mut request).unwrap_or(0);
            let text = String::from_utf8_lossy(&request[..read]).to_string();
            let path = text
                .split_whitespace()
                .nth(1)
                .unwrap_or_default()
                .to_string();
            let decoded = percent_decoded(&path);
            log.lock().unwrap().push(decoded.clone());
            let body = if decoded.contains("histogram_quantile(0.95,") {
                &p95
            } else if decoded.contains("histogram_quantile(0.5,") {
                &p50
            } else {
                ""
            };
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    (addr, asked)
}

/// A query string as the tool sent it: `+` is a space and `%XX` is a byte.
fn percent_decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'+' => out.push(b' '),
            b'%' if at + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[at + 1..at + 3]).unwrap_or("");
                out.push(u8::from_str_radix(hex, 16).unwrap_or(b'%'));
                at += 2;
            }
            byte => out.push(byte),
        }
        at += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn run(api: Option<&str>) -> (i32, String, String) {
    run_with(api, &[])
}

fn run_with(api: Option<&str>, args: &[&str]) -> (i32, String, String) {
    let mut command = Command::new(tool());
    command.args(args).env_remove(VARIABLE);
    if let Some(api) = api {
        command.env(VARIABLE, api);
    }
    let out = command.output().expect("run production-p95");
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).to_string(),
        String::from_utf8_lossy(&out.stderr).to_string(),
    )
}

fn all_verbs(seconds: &str) -> String {
    vector(&VERBS.map(|verb| (verb, seconds)))
}

#[test]
fn production_p95_it_prints_p95_and_p50_for_each_verb_beside_the_baseline() {
    let (api, asked) = store(
        vector(&[
            ("capture", "13.38"),
            ("recall", "26.5"),
            ("search", "7.168"),
            ("start_here", "4.9152"),
        ]),
        vector(&[
            ("capture", "2.5"),
            ("recall", "0.5"),
            ("search", "0.25"),
            ("start_here", "0.125"),
        ]),
    );
    let (code, out, err) = run(Some(&api));
    assert_eq!(code, 0, "{out}{err}");
    let lines: Vec<&str> = out.lines().filter(|l| l.starts_with("  ")).collect();
    assert_eq!(lines.len(), 4, "{out}");
    assert_eq!(
        lines[0], "  capture: p95 13.38 s (6.12 s), p50 2.50 s (1.41 s)",
        "{out}"
    );
    assert_eq!(
        lines[1], "  recall: p95 26.50 s (7.56 s), p50 0.50 s (0.28 s)",
        "{out}"
    );
    assert_eq!(
        lines[2], "  search: p95 7.17 s (0.88 s), p50 0.25 s (0.12 s)",
        "{out}"
    );
    assert_eq!(
        lines[3], "  start_here: p95 4.92 s (1.95 s), p50 0.12 s (0.11 s)",
        "{out}"
    );
    // One window, asked for all four verbs at both quantiles.
    let asked = asked.lock().unwrap().clone();
    assert_eq!(asked.len(), 2, "{asked:?}");
    // The whole query text, pinned once: the series, the grouping, the counter's increase.
    for (query, quantile) in asked.iter().zip(["0.95", "0.5"]) {
        assert_eq!(
            query,
            &format!(
                "/api/v1/query?query=histogram_quantile({quantile}, sum by (verb,le)\
                 (increase(jojobot_mcp_call_duration_seconds_bucket\
                 {{verb=~\"capture|recall|search|start_here\"}}[24h])))"
            )
        );
    }
}

#[test]
fn production_p95_an_empty_vector_reads_no_reading_and_exits_non_zero() {
    let (api, _) = store(vector(&[]), vector(&[]));
    let (code, out, err) = run(Some(&api));
    assert_eq!(code, 3, "{out}{err}");
    assert_eq!(out.matches("p95 no reading").count(), 4, "{out}");
}

#[test]
fn production_p95_an_infinite_value_is_not_a_reading() {
    let (api, _) = store(
        vector(&[
            ("capture", "+Inf"),
            ("recall", "-Inf"),
            ("search", "1"),
            ("start_here", "1"),
        ]),
        all_verbs("0.5"),
    );
    let (code, out, err) = run(Some(&api));
    assert_eq!(code, 3, "{out}{err}");
    assert!(!out.contains("inf"), "{out}");
    assert!(out.contains("  capture: p95 no reading"), "{out}");
    assert!(out.contains("  recall: p95 no reading"), "{out}");
}

#[test]
fn production_p95_an_answer_that_is_not_an_object_exits_4_naming_the_variable() {
    for body in [
        "null",
        "[]",
        "\"text\"",
        r#"{"status":"success","data":[]}"#,
    ] {
        let (api, _) = store(body.to_string(), body.to_string());
        let (code, out, err) = run(Some(&api));
        assert_eq!(code, 4, "{body}: {out}{err}");
        assert!(err.contains(VARIABLE), "{body}: {err}");
        assert!(!err.contains("Traceback"), "{body}: {err}");
        assert!(out.is_empty(), "{body}: {out}");
    }
}

#[test]
fn production_p95_a_verb_the_store_holds_no_series_for_reads_no_reading() {
    let (api, _) = store(
        vector(&[("capture", "1"), ("recall", "2"), ("start_here", "3")]),
        all_verbs("0.5"),
    );
    let (code, out, err) = run(Some(&api));
    assert_eq!(code, 3, "{out}{err}");
    assert!(
        out.contains("  search: p95 no reading (0.88 s), p50 0.50 s (0.12 s)"),
        "{out}"
    );
}

#[test]
fn production_p95_a_window_with_no_calls_reads_no_reading() {
    let (api, _) = store(all_verbs("NaN"), all_verbs("0.5"));
    let (code, out, err) = run(Some(&api));
    assert_eq!(code, 3, "{out}{err}");
    assert_eq!(out.matches("p95 no reading").count(), 4, "{out}");
}

#[test]
fn production_p95_an_unset_variable_exits_non_zero_names_the_variable_and_prints_no_number() {
    let (code, out, err) = run(None);
    assert_eq!(code, 4, "{out}{err}");
    assert!(err.contains(VARIABLE), "{err}");
    assert!(out.is_empty(), "{out}");
}

#[test]
fn production_p95_an_unreachable_store_exits_non_zero_names_the_variable_and_prints_no_number() {
    // A port nothing listens on: bind, note the port, drop the listener.
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let (code, out, err) = run(Some(&format!("http://127.0.0.1:{port}")));
    assert_eq!(code, 4, "{out}{err}");
    assert!(err.contains(VARIABLE), "{err}");
    // The error names the class, never the address the variable held.
    assert!(!err.contains("127.0.0.1"), "{err}");
    assert!(out.is_empty(), "{out}");
}

#[test]
fn production_p95_an_answer_that_is_not_a_vector_exits_non_zero_and_prints_no_number() {
    let not_vector =
        json!({"status": "success", "data": {"resultType": "matrix", "result": []}}).to_string();
    let (api, _) = store(not_vector.clone(), not_vector);
    let (code, out, err) = run(Some(&api));
    assert_eq!(code, 4, "{out}{err}");
    assert!(err.contains(VARIABLE), "{err}");
    assert!(out.is_empty(), "{out}");
}

#[test]
fn production_p95_a_named_window_is_asked_and_printed() {
    let (api, asked) = store(all_verbs("1"), all_verbs("0.5"));
    let (code, out, err) = run_with(Some(&api), &["--window", "3h"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.starts_with("production p95 and p50 over 3h,"), "{out}");
    let asked = asked.lock().unwrap().clone();
    assert_eq!(asked.len(), 2, "{asked:?}");
    for query in &asked {
        assert!(query.contains("[3h]"), "{query}");
        assert!(!query.contains("[24h]"), "{query}");
    }
}

#[test]
fn production_p95_a_window_that_is_not_a_duration_is_refused_before_any_query() {
    let (api, asked) = store(all_verbs("1"), all_verbs("0.5"));
    for args in [
        &["--window", "3 hours"][..],
        &["--window", "0h"],
        &["--window", "3h]) or vector(1"],
        &["--window"],
        &["3h"],
    ] {
        let (code, out, err) = run_with(Some(&api), args);
        assert_eq!(code, 2, "{args:?}: {out}{err}");
        assert!(out.is_empty(), "{args:?}: {out}");
    }
    assert!(asked.lock().unwrap().is_empty());
}

#[test]
fn production_p95_a_responder_that_does_not_speak_http_exits_4_without_a_traceback() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let api = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut request = [0u8; 8192];
            let _ = stream.read(&mut request);
            let _ = stream.write_all(b"this is not an http status line\r\n\r\n");
        }
    });
    let (code, out, err) = run(Some(&api));
    assert_eq!(code, 4, "{out}{err}");
    assert!(err.contains(VARIABLE), "{err}");
    assert!(!err.contains("Traceback"), "{err}");
    assert!(out.is_empty(), "{out}");
}

#[test]
fn production_p95_a_verb_missing_from_the_p50_answer_alone_reads_no_reading() {
    let (api, _) = store(
        all_verbs("1"),
        vector(&[("capture", "1"), ("recall", "1"), ("start_here", "1")]),
    );
    let (code, out, err) = run(Some(&api));
    assert_eq!(code, 3, "{out}{err}");
    assert!(
        out.contains("  search: p95 1.00 s (0.88 s), p50 no reading (0.12 s)"),
        "{out}"
    );
}

// The bar's ready line calls the tool through `production_p95::report`. These cases run
// that path against the same stand-in store.

fn repo_root() -> PathBuf {
    PathBuf::new()
        .join(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
}

#[test]
fn production_p95_the_ready_line_prints_the_table_the_tool_printed() {
    let (api, _) = store(
        vector(&[
            ("capture", "13.38"),
            ("recall", "26.5"),
            ("search", "7.168"),
            ("start_here", "4.9152"),
        ]),
        vector(&[
            ("capture", "2.5"),
            ("recall", "0.5"),
            ("search", "0.25"),
            ("start_here", "0.125"),
        ]),
    );
    let lines = jojobot_bar::production_p95::report(&repo_root(), Some(&api));
    assert_eq!(
        lines,
        [
            "production p95 and p50 over 24h, with the 9.3.2.3 baseline in brackets",
            "  capture: p95 13.38 s (6.12 s), p50 2.50 s (1.41 s)",
            "  recall: p95 26.50 s (7.56 s), p50 0.50 s (0.28 s)",
            "  search: p95 7.17 s (0.88 s), p50 0.25 s (0.12 s)",
            "  start_here: p95 4.92 s (1.95 s), p50 0.12 s (0.11 s)",
        ]
    );
}

#[test]
fn production_p95_the_ready_line_prints_a_table_with_a_hole_and_never_fails() {
    let (api, _) = store(vector(&[]), vector(&[]));
    let lines = jojobot_bar::production_p95::report(&repo_root(), Some(&api));
    assert_eq!(
        lines
            .iter()
            .filter(|l| l.contains("p95 no reading"))
            .count(),
        4,
        "{lines:?}"
    );
}

#[test]
fn production_p95_the_ready_line_says_why_it_read_nothing_when_the_variable_is_unset() {
    let lines = jojobot_bar::production_p95::report(&repo_root(), None);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].starts_with("production p95 not read"), "{lines:?}");
    assert!(lines[0].contains(VARIABLE), "{lines:?}");
}

#[test]
fn production_p95_the_ready_line_says_why_it_read_nothing_when_the_store_does_not_answer() {
    let lines = jojobot_bar::production_p95::report(&repo_root(), Some("http://127.0.0.1:1"));
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].starts_with("production p95 not read"), "{lines:?}");
    assert!(!lines[0].contains(" s ("), "no number: {lines:?}");
}

#[test]
fn production_p95_the_ready_line_stops_waiting_on_a_store_that_never_answers() {
    // A store that takes the connection and says nothing: the tool's own socket limit is
    // 30 seconds, so only the caller's limit ends this read quickly.
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let api = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        let mut held = Vec::new();
        for stream in listener.incoming().flatten() {
            held.push(stream);
        }
    });
    let started = std::time::Instant::now();
    let lines = jojobot_bar::production_p95::report_within(
        &repo_root(),
        Some(&api),
        std::time::Duration::from_secs(1),
    );
    assert!(started.elapsed() < std::time::Duration::from_secs(15));
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].starts_with("production p95 not read"), "{lines:?}");
    assert!(lines[0].contains("timed out"), "{lines:?}");
}

#[test]
fn production_p95_the_ready_line_never_prints_the_tools_stderr_beyond_its_own_line() {
    // A tool that fails with a Python traceback, as an uncaught URLError ends: the last
    // line names the address that was asked.
    let root = std::env::temp_dir().join(format!("production-p95-leak-{}", std::process::id()));
    let scripts = root.join("scripts");
    std::fs::create_dir_all(&scripts).unwrap();
    let tool = scripts.join("production-p95");
    std::fs::write(
        &tool,
        "#!/bin/sh\n\
         echo 'Traceback (most recent call last):' >&2\n\
         echo 'urllib.error.URLError: <urlopen error [Errno -2] Name or service not known: stand-in.invalid>' >&2\n\
         exit 1\n",
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
    let address = "http://stand-in.invalid:8428";
    let lines = jojobot_bar::production_p95::report(&root, Some(address));
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].starts_with("production p95 not read"), "{lines:?}");
    assert!(!lines.join("\n").contains("stand-in.invalid"), "{lines:?}");
}
