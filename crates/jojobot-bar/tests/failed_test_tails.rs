//! Failed CI output keeps the panic location and assertion head inside its cap.

use std::fs;
use std::path::Path;
use std::process::Command;

mod support;

const SITE: &str = "thread 'alpha' panicked at src/alpha.rs:42:9:";
const ASSERTION: &str = "assertion `left == right` failed:";
const RESULT: &str = "test result: FAILED. 0 passed; 1 failed; 0 ignored;";

fn tails(log: &str) -> String {
    let dir = std::env::temp_dir().join(jojobot_bar::scratch::name("failed-test-tails"));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("alpha.log");
    fs::write(&path, log).unwrap();
    let output = support::output_fenced(
        Command::new("sh")
            .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/failed-test-tails"))
            .arg(&path),
    )
    .expect("the failure reporter runs");
    fs::remove_dir_all(dir).unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn assert_keeps_message(message: &str) {
    // The panic, receipt on one assertion line, and left/right lines are the
    // shape emitted in the failed operator-mailbox story's cargo log.
    let log = format!(
        "Running tests/alpha.rs\n{SITE}\n{ASSERTION} {message}\n  left: Null\n right: \"blocked\"\n{RESULT}\n"
    );
    let out = tails(&log);
    assert!(out.contains(SITE), "panic location missing: {out}");
    assert!(out.contains(ASSERTION), "assertion head missing: {out}");
    assert!(out.contains("left: Null"), "comparison tail missing: {out}");
    assert!(out.contains(RESULT), "test verdict missing: {out}");
    let body = out.strip_prefix("Running tests/alpha.rs\n").unwrap();
    assert!(
        body.len() <= 16_384,
        "failure body has {} bytes",
        body.len()
    );
}

#[test]
fn failed_test_tails_keeps_assertion_site_for_one_long_line() {
    assert_keeps_message(&"x".repeat(20_000));
}

#[test]
fn failed_test_tails_keeps_assertion_site_before_many_lines() {
    assert_keeps_message(&"x\n".repeat(10_000));
}

#[test]
fn failed_test_tails_keeps_short_failures_and_skips_successes() {
    let failed = format!("Running tests/alpha.rs\n{SITE}\n{ASSERTION}\n{RESULT}\n");
    let log = format!(
        "Running tests/beta.rs\ntest beta ... ok\ntest result: ok. 1 passed; 0 failed;\n{failed}\n$ cargo clippy\nChecking gamma\n"
    );
    assert_eq!(tails(&log), format!("Running tests/alpha.rs\n{failed}\n"));
}
