//! **The bar lints whatever the tests did, and says both.** A red test step used
//! to end the run with the lint "not run", so a lint failure sat behind every
//! known red and was found only after the red was gone. The lint is a separate
//! question with its own answer: it runs after the tests whether they passed or
//! not, and the verdict carries both. A phase that came before the tests and
//! failed (the format check, the build) still ends the run, because there is
//! nothing to lint.

use std::fs;
use std::path::{Path, PathBuf};

mod support;

/// **A fake `cargo`** that records every call and answers by environment:
/// `FAKE_TESTS=fail` fails one test, `FAKE_CLIPPY=fail` fails the lint,
/// `FAKE_FMT=fail` fails the format check. `FAKE_CLIPPY_SAYS` fails the lint with
/// that text on stderr, where the real clippy writes.
fn write_fake_cargo(dir: &Path) -> PathBuf {
    let path = dir.join("cargo");
    let script = r#"#!/bin/sh
echo "$*" >> "$(dirname "$0")/argv.log"
case "$1" in
  fmt) [ "$FAKE_FMT" = fail ] && exit 1; exit 0 ;;
  clippy)
    [ -n "$FAKE_CLIPPY_SAYS" ] && { printf '%s' "$FAKE_CLIPPY_SAYS" >&2; exit 101; }
    [ "$FAKE_CLIPPY" = fail ] && { echo 'error: a lint'; exit 101; }; exit 0 ;;
  test)
    case " $* " in
      *" --list "*)
        case " $* " in
          *" --ignored "*) ;;
          *) echo 'some::test::name: test' ;;
        esac
        exit 0 ;;
    esac
    if [ "$FAKE_TESTS" = fail ]; then
      echo 'test some::tests::a_red ... FAILED'
      echo 'test result: FAILED. 1 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s'
      exit 101
    fi
    echo 'test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s'
    exit 0 ;;
  *) exit 0 ;;
esac
"#;
    support::write_loop_cargo(&path, script);
    path
}

fn scratch_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(jojobot_bar::scratch::name(&format!(
        "jojobot-bar-lint-{tag}"
    )));

    fs::create_dir_all(&dir).expect("scratch dir");
    support::loop_repository(&dir);
    dir
}

struct Ran {
    stdout: String,
    success: bool,
    clippy_calls: usize,
}

/// Run `bar` with `args`, the fake cargo answering by `env`.
fn bar(tag: &str, args: &[&str], env: &[(&str, &str)]) -> Ran {
    let dir = scratch_dir(tag);
    let cargo = write_fake_cargo(&dir);
    let out = support::output_fenced(
        support::bar_in(&dir)
            .args(args)
            .env("CARGO", &cargo)
            .env_remove("BAR_JOBS")
            .envs(env.iter().copied()),
    )
    .expect("run bar");
    let clippy_calls = fs::read_to_string(dir.join("argv.log"))
        .unwrap_or_default()
        .lines()
        .filter(|call| call.starts_with("clippy"))
        .count();
    let _ = fs::remove_dir_all(&dir);
    Ran {
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        success: out.status.success(),
        clippy_calls,
    }
}

const CHECK: &[&str] = &["check"];
const NARROW: &[&str] = &["narrow", "--crate", "jojobot-bar"];

/// **Red tests, clean lint: the lint ran and says clean beside the red.**
#[test]
fn a_red_test_step_still_runs_the_lint_and_reports_both() {
    for args in [CHECK, NARROW] {
        let ran = bar("red-clean", args, &[("FAKE_TESTS", "fail")]);
        assert!(
            ran.stdout.contains("test: FAILED"),
            "{args:?}: {}",
            ran.stdout
        );
        assert!(
            ran.stdout.contains("lint: ok — clean"),
            "{args:?} the lint was not run behind a red test step: {}",
            ran.stdout
        );
        assert_eq!(ran.clippy_calls, 1, "{args:?}: {}", ran.stdout);
        assert!(
            ran.stdout.contains("verdict: RED"),
            "{args:?}: {}",
            ran.stdout
        );
        assert!(!ran.success, "{args:?}: the exit hid a red test step");
    }
}

/// **Red tests and a failing lint: both are reported as failed.**
#[test]
fn a_red_test_step_and_a_failing_lint_are_both_reported() {
    for args in [CHECK, NARROW] {
        let ran = bar(
            "red-red",
            args,
            &[("FAKE_TESTS", "fail"), ("FAKE_CLIPPY", "fail")],
        );
        assert!(
            ran.stdout.contains("test: FAILED"),
            "{args:?}: {}",
            ran.stdout
        );
        assert!(
            ran.stdout.contains("lint: FAILED"),
            "{args:?} a failing lint was hidden behind a red test step: {}",
            ran.stdout
        );
        assert!(!ran.success, "{args:?}");
    }
}

/// **The controls**: green tests with a failing lint is red, and all green is
/// green, so the cases above cannot pass over a bar that always lints or never
/// does.
#[test]
fn a_failing_lint_alone_is_red_and_everything_clean_is_green() {
    for args in [CHECK, NARROW] {
        let lint_only = bar("lint-only", args, &[("FAKE_CLIPPY", "fail")]);
        assert!(
            lint_only.stdout.contains("lint: FAILED"),
            "{args:?}: {}",
            lint_only.stdout
        );
        assert!(
            lint_only.stdout.contains("test: ok"),
            "{args:?}: {}",
            lint_only.stdout
        );
        assert!(!lint_only.success, "{args:?}");
        assert!(
            lint_only.stdout.lines().any(|line| line == "error: a lint"),
            "{args:?} the stream does not say which lint: {}",
            lint_only.stdout
        );

        let clean = bar("clean", args, &[]);
        assert!(
            clean.stdout.contains("verdict: GREEN"),
            "{args:?}: {}",
            clean.stdout
        );
        assert!(clean.success, "{args:?}: {}", clean.stdout);
        assert_eq!(clean.clippy_calls, 1, "{args:?}");
    }
}

/// **A phase before the tests that failed still ends the run**: with no format
/// there is nothing to lint, and the verdict says the lint did not run.
#[test]
fn a_failed_format_check_still_ends_the_run_before_the_lint() {
    for args in [CHECK, NARROW] {
        let ran = bar("fmt", args, &[("FAKE_FMT", "fail")]);
        assert!(
            ran.stdout.contains("fmt-check: FAILED"),
            "{args:?}: {}",
            ran.stdout
        );
        assert!(
            ran.stdout.contains("lint: not run"),
            "{args:?}: {}",
            ran.stdout
        );
        assert_eq!(ran.clippy_calls, 0, "{args:?}");
    }
}

/// What clippy wrote in a CI run of `make narrow` that failed its lint.
const CLIPPY_SAID: &str = r#"    Checking schemars v1.2.3
    Checking jojobot-domain v0.1.0 (/checkout/crates/jojobot-domain)
error: this call to `clone` can be replaced with `std::slice::from_ref`
    --> crates/jojobot-domain/src/memory/guard.rs:2022:76
     |
2022 |         let found = screen_creating(&asked, &["Card 2701"], Some(&parent), &[existing.clone()]);
     |                                                                            ^^^^^^^^^^^^^^^^^^^ help: try: `std::slice::from_ref(&existing)`
     |
     = note: `-D clippy::cloned-ref-to-slice-refs` implied by `-D warnings`

error: could not compile `jojobot-domain` (lib test) due to 1 previous error
"#;

/// **A narrow run whose lint failed prints the diagnostics**, the place in the
/// source among them, and none of cargo's progress lines. A job log on the forge
/// is the stream alone, so a line that only names the log file tells its reader
/// nothing.
#[test]
fn a_narrow_lint_failure_prints_the_diagnostics_and_not_the_progress() {
    let ran = bar("lint-says", NARROW, &[("FAKE_CLIPPY_SAYS", CLIPPY_SAID)]);
    assert!(!ran.success, "{}", ran.stdout);
    let (progress, diagnostics): (Vec<&str>, Vec<&str>) = CLIPPY_SAID
        .lines()
        .filter(|line| !line.is_empty())
        .partition(|line| line.starts_with("    Checking "));
    for line in diagnostics {
        assert!(
            ran.stdout.lines().any(|said| said == line),
            "{line:?} is not in {}",
            ran.stdout
        );
    }
    for line in progress {
        assert!(
            !ran.stdout.contains(line.trim()),
            "{line:?} is in {}",
            ran.stdout
        );
    }
}

/// **The diagnostics stop at 200 lines and say how many are left**, so a crate
/// full of warnings does not bury the verdict.
#[test]
fn a_long_narrow_lint_failure_prints_its_first_200_lines_and_counts_the_rest() {
    let said: String = (1..=203).map(|n| format!("error: lint {n}\n")).collect();
    let ran = bar("lint-long", NARROW, &[("FAKE_CLIPPY_SAYS", &said)]);
    let shown: Vec<&str> = ran
        .stdout
        .lines()
        .filter(|line| line.starts_with("error: lint "))
        .collect();
    assert_eq!(shown.len(), 200, "{}", ran.stdout);
    assert_eq!(shown[199], "error: lint 200");
    let rest = ran
        .stdout
        .lines()
        .skip_while(|line| *line != "error: lint 200")
        .nth(1);
    assert!(rest.is_some_and(|line| line.contains(" 3 ")), "{rest:?}");
}
