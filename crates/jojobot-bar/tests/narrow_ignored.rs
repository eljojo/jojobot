//! **`bar narrow`'s zero-selection guard counts only tests that will run.**
//! `cargo test -- --list` prints an `#[ignore]`d test beside the others, so a
//! crate whose every case is ignored passed the guard and then ran nothing.
//! A stub `cargo` answers both listings — everything, and `--ignored` alone —
//! so the real `bar` binary is driven end to end and no real cargo runs.

use std::fs;
use std::process::Command;

mod support;

/// **A fake `cargo` whose two listings come from the environment.** A plain
/// `--list` prints `STUB_ALL`; `--list --ignored` prints `STUB_IGNORED`, the
/// way libtest prints only the ignored subset. A `::` filter has its own pair
/// of listings. Every other phase succeeds.
fn write_listing_cargo(dir: &std::path::Path) -> std::path::PathBuf {
    let path = dir.join("cargo");
    let script = r#"#!/bin/sh
case " $* " in
  *" --list "*)
    case " $* " in
      *" --list :: "*|*" --list --ignored :: "*)
        case " $* " in
          *" --ignored "*) printf '%s\n' "$STUB_FILTERED_IGNORED" ;;
          *) printf '%s\n' "$STUB_FILTERED" ;;
        esac
        exit 0 ;;
    esac
    case " $* " in
      *" --ignored "*)
        [ "$STUB_INVENTORY_FAILS" = ignored ] && { printf '%s\n' "$STUB_IGNORED"; echo 'error: inventory unavailable'; exit 101; }
        [ -n "$STUB_IGNORED_FAILS" ] && { echo 'error: the listing could not run'; exit 101; }
        printf '%s\n' "$STUB_IGNORED" ;;
      *)
        [ "$STUB_INVENTORY_FAILS" = all ] && { printf '%s\n' "$STUB_ALL"; echo 'error: inventory unavailable'; exit 101; }
        printf '%s\n' "$STUB_ALL" ;;
    esac
    exit 0 ;;
esac
case "$1" in
  test)
    # Models cargo: without --no-fail-fast it stops at the first failing binary.
    if [ -n "$STUB_TWO_FAILING" ]; then
      for binary in one two; do
        echo "     Running tests/$binary.rs (target/debug/deps/$binary-1)"
        echo 'running 1 test'
        echo "test ${binary}_fails ... FAILED"
        echo
        echo 'failures:'
        echo "    ${binary}_fails"
        echo
        echo 'test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s'
        echo
        case " $* " in
          *" --no-fail-fast "*) ;;
          *) echo "error: test failed, to rerun pass \`-p jojobot-bar --test $binary\`"; exit 101 ;;
        esac
      done
      echo 'error: 2 targets failed:'
      exit 101
    fi
    echo 'test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s'; exit 0 ;;
  *) exit 0 ;;
esac
"#;
    support::write_loop_cargo(&path, script);
    path
}

fn scratch_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(jojobot_bar::scratch::name(&format!(
        "jojobot-bar-test-{tag}"
    )));

    fs::create_dir_all(&dir).expect("create scratch dir");
    support::loop_repository(&dir);
    dir
}

/// Runs `bar narrow` over the stub and returns its exit code and stdout.
fn narrow(tag: &str, all: &str, ignored: &str) -> (Option<i32>, String) {
    narrow_with(tag, all, ignored, false)
}

/// The same, with the `--ignored` listing failing when `ignored_fails`.
fn narrow_with(tag: &str, all: &str, ignored: &str, ignored_fails: bool) -> (Option<i32>, String) {
    narrow_filtered(tag, all, ignored, ignored_fails, None)
}

/// The same, with a FILTER handed to `bar narrow`.
fn narrow_filtered(
    tag: &str,
    all: &str,
    ignored: &str,
    ignored_fails: bool,
    filter: Option<&str>,
) -> (Option<i32>, String) {
    run_narrow(tag, all, ignored, ignored_fails, filter, &[])
}

/// The same, with extra environment for the stub.
fn run_narrow(
    tag: &str,
    all: &str,
    ignored: &str,
    ignored_fails: bool,
    filter: Option<&str>,
    extra_env: &[(&str, &str)],
) -> (Option<i32>, String) {
    run_narrow_in_crate(
        "jojobot-bar",
        tag,
        all,
        ignored,
        ignored_fails,
        filter,
        extra_env,
    )
}

fn run_narrow_in_crate(
    krate: &str,
    tag: &str,
    all: &str,
    ignored: &str,
    ignored_fails: bool,
    filter: Option<&str>,
    extra_env: &[(&str, &str)],
) -> (Option<i32>, String) {
    let dir = scratch_dir(tag);
    let fake_cargo = write_listing_cargo(&dir);
    let mut command = Command::new(env!("CARGO_BIN_EXE_jojobot-bar"));
    command
        .args(["narrow", "--crate", krate])
        .current_dir(&dir)
        .env("TMPDIR", &dir)
        .env("CARGO", &fake_cargo)
        .env("STUB_ALL", all)
        .env("STUB_IGNORED", ignored)
        .env("STUB_FILTERED", "alpha::first: test\nbeta::slow: test")
        .env("STUB_FILTERED_IGNORED", "beta::slow: test")
        .env_remove("UPGRADE_FIXTURE_DIR")
        .envs(extra_env.iter().copied());
    if let Some(filter) = filter {
        command.args(["--filter", filter]);
    }
    if ignored_fails {
        command.env("STUB_IGNORED_FAILS", "1");
    }
    let output = support::output_fenced(&mut command).expect("run bar narrow");
    let _ = fs::remove_dir_all(&dir);
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
    )
}

#[test]
fn a_selection_of_only_ignored_tests_is_refused_and_says_they_were_ignored() {
    let both = "alpha::first: test\nalpha::second: test";
    let (code, stdout) = narrow("all-ignored", both, both);
    assert_eq!(
        code,
        Some(2),
        "nothing would run, so the guard refuses: {stdout}"
    );
    assert!(stdout.contains("verdict: RED"), "{stdout}");
    assert!(
        stdout.contains("ignored"),
        "the refusal must say why, not read as an empty selection: {stdout}"
    );
}

/// **A libtest flag does not hide an ignored-only selection.** The flag is
/// skipped when words are checked, so the refusal for a selection that would
/// run nothing is the one the same filter gets without the flag.
#[test]
fn a_flag_beside_a_filter_naming_only_ignored_tests_is_still_refused() {
    let both = "alpha::first: test\nalpha::second: test";
    let (code, stdout) =
        narrow_filtered("flag-ignored", both, both, false, Some("alpha --nocapture"));
    assert_eq!(code, Some(2), "{stdout}");
    assert!(stdout.contains("ignored"), "{stdout}");
}

/// **The positive the refusal rests on.** One runnable test among ignored
/// ones passes the guard, so the refusal above is about the count of what
/// runs and not about an ignored test being present.
#[test]
fn one_runnable_test_among_ignored_ones_passes_the_guard() {
    let (code, stdout) = narrow(
        "one-runnable",
        "alpha::first: test\nalpha::second: test",
        "alpha::second: test",
    );
    assert_eq!(
        code,
        Some(0),
        "a runnable test must pass the guard: {stdout}"
    );
    assert!(stdout.contains("verdict: GREEN"), "{stdout}");
}

#[test]
fn targeted_dispatch_keeps_a_runnable_name_shared_with_an_ignored_case() {
    let (code, stdout) = narrow(
        "shared-name",
        "alpha::first: test\nalpha::first: test",
        "alpha::first: test",
    );
    assert_eq!(code, Some(0), "{stdout}");
    assert_eq!(
        stdout.matches("selected: alpha::first").count(),
        1,
        "{stdout}"
    );
}

/// **The refusal the guard already had is unchanged.** A listing with no
/// tests at all is still refused, and does not claim anything was ignored.
#[test]
fn a_selection_of_no_tests_is_still_refused_without_claiming_any_were_ignored() {
    let (code, stdout) = narrow("none", "", "");
    assert_eq!(code, Some(2), "{stdout}");
    assert!(stdout.contains("verdict: RED"), "{stdout}");
    assert!(
        !stdout.contains("ignored"),
        "an empty selection is not an ignored one: {stdout}"
    );
}

/// **A listing that could not run is a failure, never a count of none ignored.**
/// The `--ignored` listing prints nothing when it fails, which reads as every
/// listed test being runnable, so a crate of ignored tests passed the guard
/// and ran nothing. Paired with the same selection under a listing that runs,
/// which the first case in this file refuses for the ignored tests.
#[test]
fn a_failing_ignored_listing_stops_the_run_instead_of_counting_every_test_as_runnable() {
    let both = "alpha::first: test\nalpha::second: test";
    let (code, stdout) = narrow_with("listing-fails", both, both, true);
    assert_ne!(
        code,
        Some(0),
        "a listing that could not run let the guard pass: {stdout}"
    );
    assert!(stdout.contains("verdict: RED"), "{stdout}");
    assert!(
        !stdout.contains("verdict: GREEN"),
        "the run went on to a green verdict: {stdout}"
    );
}

/// **An ignored case a run leaves out is named, with the count and the
/// command that runs it.** One runnable case keeps the run going, so the guard
/// above does not refuse it, and the ignored one used to vanish from the
/// output: a whole-crate run read as covering it.
#[test]
fn an_ignored_case_beside_a_runnable_one_is_named_with_the_command_that_runs_it() {
    let (code, stdout) = narrow(
        "left-out",
        "alpha::first: test\nalpha::second: test",
        "alpha::second: test",
    );
    assert_eq!(code, Some(0), "{stdout}");
    assert!(
        stdout.contains("ignored case left out: alpha::second"),
        "{stdout}"
    );
    assert!(
        stdout.contains(
            "1 ignored cases left out; they run with cargo test -p jojobot-bar --all-features -- --ignored"
        ),
        "{stdout}"
    );
}

/// **A selection with no ignored case prints no such line.**
#[test]
fn a_selection_with_no_ignored_case_says_nothing_of_left_out_cases() {
    let (code, stdout) = narrow("none-left-out", "alpha::first: test", "");
    assert_eq!(code, Some(0), "{stdout}");
    assert!(!stdout.contains("left out"), "{stdout}");
}

/// **A run goes on past a failing test binary and names every failure.** The
/// stub stops at the first failing binary unless `--no-fail-fast` is passed,
/// as cargo does; a binary that cannot pass locally must not hide the next.
#[test]
fn a_failing_binary_does_not_hide_the_failure_in_the_next_one() {
    let (code, stdout) = run_narrow(
        "two-failing",
        "alpha::first: test",
        "",
        false,
        None,
        &[("STUB_TWO_FAILING", "1")],
    );
    assert_eq!(code, Some(1), "{stdout}");
    assert!(stdout.contains("verdict: RED"), "{stdout}");
    assert!(stdout.contains("one_fails"), "{stdout}");
    assert!(stdout.contains("two_fails"), "{stdout}");
}

#[test]
fn filter_inventory_counts_root_tests_and_omits_ignored_tests() {
    let (code, stdout) = narrow_filtered(
        "of-total",
        "alpha::first: test\nroot_level: test\nbeta::slow: test",
        "beta::slow: test",
        false,
        Some("::"),
    );
    assert_eq!(code, Some(0), "{stdout}");
    assert!(
        stdout.contains("selected 1 of 2; 1 filtered out"),
        "{stdout}"
    );
    for filter in [None, Some("--nocapture")] {
        let (code, stdout) =
            narrow_filtered("no-filter-total", "alpha::first: test", "", false, filter);
        assert_eq!(code, Some(0), "{stdout}");
        assert!(!stdout.contains("filtered out"), "{stdout}");
    }
}

#[test]
fn filter_inventory_failure_stops_before_a_green_verdict() {
    for listing in ["all", "ignored"] {
        let (code, stdout) = run_narrow(
            "inventory-fails",
            "alpha::first: test\nroot_level: test\nbeta::slow: test",
            "beta::slow: test",
            false,
            Some("::"),
            &[("STUB_INVENTORY_FAILS", listing)],
        );
        assert_eq!(code, Some(1), "{listing}: {stdout}");
        assert!(stdout.contains("verdict: RED"), "{listing}: {stdout}");
        assert!(stdout.contains("lint: not run"), "{listing}: {stdout}");
        assert!(!stdout.contains("filtered out"), "{listing}: {stdout}");
        assert!(!stdout.contains("verdict: GREEN"), "{listing}: {stdout}");
    }
}

#[test]
fn filter_inventory_does_not_count_ci_only_skips_as_filtered_out() {
    let upgrade = "deaths::alpha: test";
    let (code, stdout) = run_narrow_in_crate(
        "jojobot",
        "inventory-ci-only",
        &format!(
            "alpha::first: test\nroot_level: test\nbeta::slow: test\n{upgrade}\nfixture::the_current_binary_boots_on_the_last_deployed_store: test"
        ),
        "beta::slow: test",
        false,
        Some("::"),
        &[(
            "STUB_FILTERED",
            "alpha::first: test\nbeta::slow: test\ndeaths::alpha: test",
        )],
    );
    assert_eq!(code, Some(0), "{stdout}");
    assert!(
        stdout.contains("selected 1 of 2; 1 filtered out"),
        "{stdout}"
    );
    assert!(
        stdout.contains("skipped by design: deaths::alpha"),
        "{stdout}"
    );
}
