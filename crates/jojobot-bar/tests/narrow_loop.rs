//! **`bar narrow` names several cases in one call and ends with its wall
//! time.** A stub `cargo` records every call, so the assertions are over what
//! the real `bar` binary spawned.

use std::fs;
use std::process::Command;

mod support;

fn run_narrow(tag: &str, filter: &str) -> (Option<i32>, String, String, String, String) {
    run_narrow_of(tag, "jojobot-bar", filter)
}

fn run_narrow_of(
    tag: &str,
    krate: &str,
    filter: &str,
) -> (Option<i32>, String, String, String, String) {
    let dir = std::env::temp_dir().join(jojobot_bar::scratch::name(&format!(
        "jojobot-bar-test-{tag}"
    )));

    fs::create_dir_all(&dir).expect("create scratch dir");
    support::loop_repository(&dir);
    let cargo = dir.join("cargo");
    support::write_loop_cargo(
        &cargo,
        r#"#!/bin/sh
echo "$*" >> "$(dirname "$0")/argv.log"
subcommand=$1
while [ "$#" -gt 0 ] && [ "$1" != -- ]; do shift; done
if [ "$#" -gt 0 ]; then shift; fi
filters=
for arg in "$@"; do
  case "$arg" in --list|--ignored) ;; *) filters="$filters $arg" ;; esac
done
selection() {
  for name in alpha::first beta::second; do
    if [ -z "$filters" ]; then
      printf '%s\n' "$name"
    else
      for filter in $filters; do
        case "$name" in *"$filter"*) printf '%s\n' "$name"; break ;; esac
      done
    fi
  done
}
case " $* " in
  *" --list "*)
    case " $* " in
      *" --ignored "*) ;;
      *) for name in $(selection); do printf '%s: test\n' "$name"; done ;;
    esac
    exit 0 ;;
esac
case "$subcommand" in
  test) grep '^level:\|^selected:' "$BAR_CASE_STDOUT" > "$(dirname "$0")/before-tests" || true
    set -- $(selection)
    printf 'test result: ok. %s passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s\n' "$#"; exit 0 ;;
  *) exit 0 ;;
esac
"#,
    );
    let mut command = Command::new(env!("CARGO_BIN_EXE_jojobot-bar"));
    command
        .args(["narrow", "--crate", krate, "--filter", filter])
        .current_dir(&dir)
        .env("TMPDIR", &dir)
        .env("CARGO", &cargo)
        .env("BAR_CASE_STDOUT", dir.join("stdout"))
        .stdout(fs::File::create(dir.join("stdout")).unwrap());
    let status = support::fenced_spawn(&mut command)
        .expect("run bar narrow")
        .wait()
        .unwrap();
    let stdout = fs::read_to_string(dir.join("stdout")).unwrap();
    let before = fs::read_to_string(dir.join("before-tests")).unwrap_or_default();
    let argv = fs::read_to_string(dir.join("argv.log")).unwrap_or_default();
    let verdict =
        fs::read_to_string(dir.join("target/bar/verdict-narrow.json")).unwrap_or_default();
    let _ = fs::remove_dir_all(&dir);
    (status.code(), stdout, argv, before, verdict)
}

/// **A FILTER of several words reaches cargo as several filters**, each a
/// substring of a test path, so the cases a hand-off names run in one call.
#[test]
fn a_filter_of_several_words_reaches_cargo_as_several_filters() {
    let (code, stdout, argv, _, _) = run_narrow("several", "alpha::first beta::second");
    assert_eq!(code, Some(0), "{stdout}");
    let run = argv
        .lines()
        .find(|call| call.starts_with("test ") && !call.contains("--list"))
        .unwrap_or_else(|| panic!("no test call: {argv}"));
    assert!(
        run.ends_with("alpha::first beta::second"),
        "both filters ride the one call: {run}"
    );
}

/// **A narrow run ends with its whole wall time**, on the last line.
#[test]
fn a_narrow_run_ends_with_its_wall_time() {
    let (code, stdout, _, _, _) = run_narrow("wall", "alpha");
    assert_eq!(code, Some(0), "{stdout}");
    let last = stdout.lines().last().expect("output");
    assert!(last.starts_with("wall time: "), "{last}");
}

/// **A narrow run leaves a machine verdict file**, like the report and rooms
/// jobs, so the static job's snapshot step can be read from it.
#[test]
fn a_narrow_run_leaves_a_machine_verdict_file() {
    let (code, stdout, _, _, verdict) = run_narrow("verdict", "alpha");
    assert_eq!(code, Some(0), "{stdout}");
    let value: serde_json::Value = serde_json::from_str(&verdict)
        .unwrap_or_else(|error| panic!("no verdict file ({error}): {verdict:?}"));
    assert_eq!(value["overall"], "green", "{verdict}");
    assert_eq!(value["job"], "narrow", "{verdict}");
}

#[test]
fn targeted_dispatch_names_the_boundary_selection_before_running_it() {
    let (code, stdout, argv, before, _) = run_narrow("targeted", "alpha");
    assert_eq!(code, Some(0), "{stdout}");
    assert!(
        before.contains("level: boundary, narrow jojobot-bar"),
        "{stdout}"
    );
    assert!(before.contains("selected: alpha::first"), "{stdout}");
    assert!(!before.contains("beta::second"), "{stdout}");
    assert!(
        stdout.find("level:").unwrap() < stdout.find("verdict:").unwrap(),
        "{stdout}"
    );
    let listing = argv
        .lines()
        .find(|s| s.contains("--list") && !s.contains("--ignored"))
        .unwrap();
    assert_eq!(
        listing,
        "test -p jojobot-bar --all-features -- --list alpha"
    );
    assert!(
        argv.lines()
            .any(|s| { s == "test -p jojobot-bar --all-features -- --list --ignored alpha" })
    );
    let test = argv
        .lines()
        .find(|s| s.starts_with("test ") && !s.contains("--list"))
        .unwrap();
    assert!(
        test.contains("--all-features") && test.ends_with(" alpha"),
        "{test}"
    );
}

/// **Every word of FILTER selects a runnable case, or the run is refused naming
/// the word.** The listing joins the words, so one that is misspelled hides
/// behind another that matches and the case it was meant for never runs.
/// **Paired**: two words that both match, and two that overlap, run.
#[test]
fn a_misspelled_filter_beside_a_good_one_is_refused_by_name() {
    let (code, stdout, argv, _, _) = run_narrow("misspelled", "alpha::first beta::sceond");
    assert_eq!(code, Some(2), "{stdout}");
    assert!(stdout.contains("beta::sceond"), "{stdout}");
    assert!(
        !argv
            .lines()
            .any(|call| call.starts_with("test ") && !call.contains("--list")),
        "a refused selection ran tests: {argv}"
    );

    let (code, stdout, _, _, _) = run_narrow("both-good", "alpha::first beta::second");
    assert_eq!(code, Some(0), "{stdout}");
    let (code, stdout, _, _, _) = run_narrow("overlap", "alpha alpha::first");
    assert_eq!(code, Some(0), "{stdout}");
}

/// **A libtest flag beside a real filter is not a test name.** A line that
/// debugs one case needs `--nocapture`; the flag reaches the test run only, so
/// the listings that decide what is selected never see it as a filter.
/// **Paired**: a misspelled word beside the flag is still refused, by name,
/// and the flag is never named as a word that matched nothing.
#[test]
fn a_libtest_flag_beside_a_real_filter_rides_the_test_run_and_is_not_a_test_name() {
    let (code, stdout, argv, _, _) = run_narrow("flag-ok", "alpha::first --nocapture");
    assert_eq!(code, Some(0), "{stdout}");
    let run = argv
        .lines()
        .find(|call| call.starts_with("test ") && !call.contains("--list"))
        .unwrap_or_else(|| panic!("no test call: {argv}"));
    assert!(
        run.ends_with("alpha::first --nocapture"),
        "the flag follows the filters in the test run: {run}"
    );
    assert!(
        !argv
            .lines()
            .filter(|call| call.contains("--list"))
            .any(|call| call.contains("--nocapture")),
        "a listing took the flag as a filter: {argv}"
    );

    let (code, stdout, argv, _, _) =
        run_narrow("flag-typo", "alpha::first beta::sceond --nocapture");
    assert_eq!(code, Some(2), "{stdout}");
    assert!(stdout.contains("beta::sceond"), "{stdout}");
    assert!(
        !stdout.contains(", --nocapture") && !stdout.contains("FILTER word(s) --nocapture"),
        "the flag was named as an unmatched word: {stdout}"
    );
    assert!(
        !argv
            .lines()
            .any(|call| call.starts_with("test ") && !call.contains("--list")),
        "a refused selection ran tests: {argv}"
    );
}

/// **A narrow run of the exercise crate builds the binary its rooms spawn, with
/// the grader route; a narrow run of any other crate does not.** A room spawns
/// the server, and a build without the feature answers its grader calls with
/// 404. **Paired**: building it for every crate would pass the first half, and
/// never building it would pass the second.
#[test]
fn a_narrow_run_builds_the_room_harness_binary_only_for_the_exercise_crate() {
    const HARNESS_BUILD: &str = "build --workspace --locked --features=jojobot/room-harness";
    let (code, stdout, argv, _, _) = run_narrow_of("harness-exercise", "jojobot-exercise", "alpha");
    assert_eq!(code, Some(0), "{stdout}");
    assert_eq!(
        argv.lines().filter(|call| *call == HARNESS_BUILD).count(),
        1,
        "the exercise crate's narrow run builds the harness binary once: {argv}"
    );

    let (code, stdout, argv, _, _) = run_narrow_of("harness-other", "jojobot-bar", "alpha");
    assert_eq!(code, Some(0), "{stdout}");
    assert!(
        !argv.lines().any(|call| call == HARNESS_BUILD),
        "a narrow run of another crate built the harness binary: {argv}"
    );
}

/// An empty or partly misspelled selection refuses the tests but still lints.
#[test]
fn a_refused_selection_still_runs_lint_and_reports_both_verdicts() {
    for filter in ["zz-no-such-test", "alpha beta::sceond"] {
        let (code, stdout, argv, _, _) = run_narrow("empty-lint", filter);
        assert_eq!(code, Some(2), "{stdout}");
        assert!(stdout.contains("test: FAILED"), "{stdout}");
        assert!(stdout.contains("lint: ok"), "{stdout}");
        assert_eq!(
            argv.lines()
                .filter(|call| call.starts_with("clippy "))
                .count(),
            1,
            "{argv}"
        );
        assert!(
            !argv
                .lines()
                .any(|call| call.starts_with("test ") && !call.contains("--list")),
            "{argv}"
        );
    }
}
