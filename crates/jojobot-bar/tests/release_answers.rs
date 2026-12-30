//! **What `scripts/compare-release-answers` records, leaves out and refuses.**
//! `nix` is a stand-in: it writes a recording and prints what a story run prints.
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

mod support;

fn git(dir: &Path, args: &[&str]) {
    let out = support::output_fenced(Command::new("git").args(args).current_dir(dir)).unwrap();
    assert!(out.status.success(), "{args:?}: {out:?}");
}

const STORIES: &str = "crates/jojobot/tests/user_stories";

/// A repository with a deployed tag whose harness holds the recorder already.
fn repository(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(jojobot_bar::scratch::name(name));
    fs::create_dir_all(dir.join("scripts")).unwrap();
    fs::create_dir_all(dir.join(STORIES).join("dsl")).unwrap();
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/compare-release-answers"),
        dir.join("scripts/compare-release-answers"),
    )
    .unwrap();
    for (file, holds) in [
        (
            "dsl.rs",
            "mod recorder; recorder::posted self.world.clone()\nfn setup_calls(bot: &str) {\n}\n",
        ),
        ("dsl/serving_apps.rs", "recorder::posted"),
        ("dsl/recorder.rs", "the recorder"),
        ("usage.rs", r#"restarted_pretending_it_is("2026-10-14")"#),
    ] {
        fs::write(dir.join(STORIES).join(file), holds).unwrap();
    }
    support::git_init(&dir);
    git(&dir, &["config", "user.email", "scratch@example.com"]);
    git(&dir, &["config", "user.name", "scratch"]);
    git(&dir, &["add", "scripts", "crates"]);
    git(&dir, &["commit", "-qm", "scratch"]);
    git(&dir, &["tag", "deploy-9.2.3"]);
    dir
}

/// Run the script with `failing` stories in the release's first run, and a
/// comparison that finds a difference the first `differing` times it is asked.
fn compare(dir: &Path, failing: &[&str], comparison: &str, differing: usize) -> Output {
    compare_with(dir, failing, comparison, differing, "")
}

/// The same, with `recorded` run at each recording.
fn compare_with(
    dir: &Path,
    failing: &[&str],
    comparison: &str,
    differing: usize,
    recorded: &str,
) -> Output {
    compare_from(dir, None, failing, comparison, differing, recorded)
}

/// The same, from a starting commit when one is named.
fn compare_from(
    dir: &Path,
    start: Option<&str>,
    failing: &[&str],
    comparison: &str,
    differing: usize,
    recorded: &str,
) -> Output {
    run_script(dir, &[], start, failing, comparison, differing, recorded)
}

/// The same, with `flags` before the directory.
fn run_script(
    dir: &Path,
    flags: &[&str],
    start: Option<&str>,
    failing: &[&str],
    comparison: &str,
    differing: usize,
    recorded: &str,
) -> Output {
    let _ = fs::remove_file(dir.join("runs"));
    let failed: String = failing
        .iter()
        .map(|story| format!("echo 'test {story} ... FAILED'\n"))
        .collect();
    fs::create_dir_all(dir.join("bin")).unwrap();
    support::write_executable(
        &dir.join("bin/nix"),
        &format!(
            r#"#!/bin/sh
set -eu
shift 3
exact=""
for word; do
    [ -z "$exact" ] || only="${{only:-}} $word"
    [ "$word" != --exact ] || exact=1
done
for word; do
    case "$word" in
        --no-run)
            echo built >> "{log}"
            exit 0 ;;
        ANSWERS_TIMES=*)
            times="${{word#ANSWERS_TIMES=}}" ;;
        ANSWERS_START=1)
            echo starting >> "{log}" ;;
        ANSWERS_RECORD=*)
            into="${{word#ANSWERS_RECORD=}}"
            mkdir -p "$into"
            echo '{{"n":1}}' > "$into/alpha.beta.jsonl"
            echo "${{into##*/}}${{only:-}}" >> "{log}"
            case "$into" in */release) {failed} : ;; esac
            {recorded}
            echo 'test result: ok. 1 passed'
            exit 0 ;;
        ANSWERS_COMPARE=*)
            echo compared >> "{log}"
            if [ "$(grep -c compared "{log}")" -le {differing} ]; then
                echo alpha::beta > "${{word#ANSWERS_COMPARE=}}/differs"
                echo 'test result: FAILED. 0 passed'
                exit 101
            fi
            echo 'test result: {comparison}'
            exit 0 ;;
    esac
done
exit 9
"#,
            log = dir.join("runs").display(),
        ),
    );
    support::output_fenced(
        Command::new("python3")
            .arg(dir.join("scripts/compare-release-answers"))
            .args(flags)
            .arg(dir.join("out"))
            .args(start)
            .current_dir(dir)
            .env("GITHUB_ACTIONS", "true")
            .env(
                "PATH",
                format!(
                    "{}:{}",
                    dir.join("bin").display(),
                    std::env::var("PATH").unwrap()
                ),
            ),
    )
    .unwrap()
}

#[test]
fn the_release_runs_twice_and_this_build_once_before_the_comparison() {
    let dir = repository("jojobot-answers-runs");
    let out = compare(&dir, &[], "ok. 1 passed", 0);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        fs::read_to_string(dir.join("runs")).unwrap(),
        "release\nagain\nbuild\ncompared\n"
    );
    let none = compare(&dir, &[], "ok. 0 passed", 0);
    assert!(!none.status.success(), "{none:?}");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_failing_story_is_left_out_by_name_and_a_fourth_refuses_the_comparison() {
    let dir = repository("jojobot-answers-left-out");
    let three = ["a::one", "a::two", "a::three"];
    let out = compare(&dir, &three, "ok. 1 passed", 0);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        fs::read_to_string(dir.join("out/left_out")).unwrap(),
        "a::one\na::three\na::two\n"
    );
    let said = String::from_utf8_lossy(&out.stdout);
    for story in three {
        assert!(
            said.lines()
                .any(|line| line.contains(story) && line.starts_with("LEFT OUT")),
            "{said}"
        );
    }
    let four = compare(
        &dir,
        &["a::one", "a::two", "a::three", "a::four"],
        "ok. 1 passed",
        0,
    );
    assert!(!four.status.success(), "{four:?}");
    assert!(!dir.join("out/left_out").exists());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn only_a_differing_story_is_recorded_again_and_at_most_eight_times() {
    let dir = repository("jojobot-answers-again");
    let out = compare(&dir, &[], "ok. 1 passed", 2);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        fs::read_to_string(dir.join("runs")).unwrap(),
        "release\nagain\nbuild\ncompared\nagain2 alpha::beta\ncompared\nagain3 alpha::beta\ncompared\n"
    );
    let still = compare(&dir, &[], "ok. 1 passed", 99);
    assert_eq!(still.status.code(), Some(101), "{still:?}");
    let runs = fs::read_to_string(dir.join("runs")).unwrap();
    assert_eq!(runs.matches("alpha::beta").count(), 8, "{runs}");
    assert!(runs.ends_with("again9 alpha::beta\ncompared\n"), "{runs}");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_story_that_fails_on_this_build_refuses_the_comparison() {
    let dir = repository("jojobot-answers-build-fails");
    let fails = r#"case "$into" in */build) echo 'test b::one ... FAILED' ;; esac"#;
    let out = compare_with(&dir, &[], "ok. 1 passed", 0, fails);
    assert!(!out.status.success(), "{out:?}");
    assert_eq!(
        fs::read_to_string(dir.join("runs")).unwrap(),
        "release\nagain\nbuild\n"
    );
    fs::remove_dir_all(dir).unwrap();
}

/// A difference already found is not lost to a later run that fails.
#[test]
fn a_failing_further_recording_leaves_its_story_compared() {
    let dir = repository("jojobot-answers-later-fails");
    let later = r#"case "$into" in */again2) echo 'test alpha::beta ... FAILED' ;; esac"#;
    let out = compare_with(&dir, &[], "ok. 1 passed", 1, later);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(fs::read_to_string(dir.join("out/left_out")).unwrap(), "");
    assert!(!dir.join("out/again2/alpha.beta.jsonl").exists());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_release_writes_its_counts_before_a_restart_as_this_build_does() {
    let dir = repository("jojobot-answers-counts");
    let kept = format!(
        r#"case "$into" in */release) cp {STORIES}/dsl.rs "{}" ;; esac"#,
        dir.join("wired").display()
    );
    let out = compare_with(&dir, &[], "ok. 1 passed", 0, &kept);
    assert!(out.status.success(), "{out:?}");
    let wired = fs::read_to_string(dir.join("wired")).unwrap();
    assert!(wired.contains("settle_counts"), "{wired}");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_release_restarts_the_usage_story_on_the_day_this_build_does() {
    let dir = repository("jojobot-answers-usage");
    let kept = format!(
        r#"case "$into" in */release) cp {STORIES}/usage.rs "{}" ;; esac"#,
        dir.join("wired").display()
    );
    let out = compare_with(&dir, &[], "ok. 1 passed", 0, &kept);
    assert!(out.status.success(), "{out:?}");
    let wired = fs::read_to_string(dir.join("wired")).unwrap();
    assert!(wired.contains("2026-10-13"), "{wired}");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_named_start_has_its_own_list_and_leaves_no_story_out() {
    let dir = repository("jojobot-answers-start");
    let out = compare_from(&dir, Some("HEAD"), &[], "ok. 1 passed", 0, "");
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        fs::read_to_string(dir.join("runs")).unwrap(),
        "release\nagain\nbuild\nstarting\ncompared\n"
    );
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(said.contains("the starting commit compared with"), "{said}");
    let failed = compare_from(&dir, Some("HEAD"), &["b::one"], "ok. 1 passed", 0, "");
    assert!(!failed.status.success(), "{failed:?}");
    let runs = fs::read_to_string(dir.join("runs")).unwrap();
    assert!(!runs.contains("compared"), "{runs}");
    fs::remove_dir_all(dir).unwrap();
}

/// Each side runs first in turn, a tool's times come from both rounds, and a
/// story whose calls differ between the sides is in neither side's figures.
#[test]
fn the_times_alternate_and_report_median_and_p95_per_tool() {
    let dir = repository("jojobot-answers-times");
    let timed = r#"side="${into##*/}"
            case "$side" in release*) took=1000; other=ping ;; *) took=3000; other=recall ;; esac
            printf 'alpha::same\t1\tsearch\t%s\nalpha::same\t2\tsearch\t%s\n' "$took" "$((took * 3))" > "$times"
            printf 'alpha::edited\t1\t%s\t900000\n' "$other" >> "$times""#;
    let out = run_script(&dir, &["--times", "2"], None, &[], "ok. 1 passed", 0, timed);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        fs::read_to_string(dir.join("runs")).unwrap(),
        "built\nbuilt\nrelease0\nbuild0\nbuild1\nrelease1\n"
    );
    assert_eq!(
        fs::read_to_string(dir.join("out/times.tsv")).unwrap(),
        "tool\tcalls\tmedian_release_ms\tmedian_build_ms\tp95_release_ms\tp95_build_ms\n\
         search\t4\t2.000\t6.000\t3.000\t9.000\n"
    );
    fs::remove_dir_all(dir).unwrap();
}

/// The line of a harness that the setup calls run after.
const PLACE: &str =
    "        assert_ne!(made[\"status\"], \"blocked\", \"the story's bot: {made}\");\n";

fn setup_of(key: &str) -> String {
    format!(
        "fn setup_calls(bot: &str) -> Vec<(&str, Value)> {{\n    vec![(\"{key}\", json!(bot))]\n}}\n"
    )
}

/// Tag a release whose harness is `released`, give this checkout `ours`, and
/// run the comparison. Answers the run and the harness that the release ran.
fn wired_release(name: &str, released: &str, ours: &str) -> (Output, String) {
    let dir = repository(name);
    let harness = dir.join(STORIES).join("dsl.rs");
    let recorded = "mod recorder; recorder::posted self.world.clone()\n";
    fs::write(&harness, format!("{recorded}{released}")).unwrap();
    git(&dir, &["commit", "-qam", "released"]);
    git(&dir, &["tag", "deploy-9.2.4"]);
    fs::write(&harness, format!("{recorded}{ours}")).unwrap();
    let kept = format!(
        r#"case "$into" in */release) cp {STORIES}/dsl.rs "{}" ;; esac"#,
        dir.join("wired").display()
    );
    let out = compare_with(&dir, &[], "ok. 1 passed", 0, &kept);
    let wired = fs::read_to_string(dir.join("wired")).unwrap_or_default();
    fs::remove_dir_all(dir).unwrap();
    (out, wired)
}

/// Calls are compared by their number and answers by what the store holds, so
/// the release's stories start with the calls this build's stories start with.
#[test]
fn the_release_is_given_the_setup_calls_of_this_checkout() {
    let ours = format!("{PLACE}{}", setup_of("quuxwort_key"));
    let (out, wired) = wired_release("jojobot-answers-setup-added", PLACE, &ours);
    assert!(out.status.success(), "{out:?}");
    assert!(wired.contains("quuxwort_key"), "{wired}");
    assert!(wired.contains("in setup_calls(bot)"), "{wired}");
}

/// A release that has the setup calls already runs them where it runs its own.
#[test]
fn the_setup_calls_a_release_has_are_replaced_and_not_added_twice() {
    let released = format!("{PLACE}{}", setup_of("zarbleflux_key"));
    let ours = format!("{PLACE}{}", setup_of("quuxwort_key"));
    let (out, wired) = wired_release("jojobot-answers-setup-replaced", &released, &ours);
    assert!(out.status.success(), "{out:?}");
    assert!(wired.contains("quuxwort_key"), "{wired}");
    assert!(!wired.contains("zarbleflux_key"), "{wired}");
    assert_eq!(wired.matches("fn setup_calls(").count(), 1, "{wired}");
}

#[test]
fn a_release_with_no_place_for_the_setup_calls_refuses_the_comparison() {
    let ours = setup_of("quuxwort_key");
    let (out, _) = wired_release("jojobot-answers-setup-homeless", "", &ours);
    assert!(!out.status.success(), "{out:?}");
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(said.contains("setup_calls"), "{said}");
}

#[test]
fn a_run_that_prints_without_end_reaches_the_log_as_a_bounded_part_of_it() {
    let dir = repository("jojobot-answers-loud");
    let loud = "case \"$into\" in */build)
                    head -c 100000 /dev/zero | tr '\\0' x; echo
                    seq 1 1000000 ;; esac";
    let out = compare_with(&dir, &[], "ok. 1 passed", 0, loud);
    assert!(out.status.success(), "{:?}", out.status);
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(said.len() < 3_000_000, "{}", said.len());
    let widest = said.lines().map(str::len).max();
    assert!(widest <= Some(2_100), "{widest:?}");
    // The verdict of the run is still shown after the part that was left out.
    let after = said.rsplit_once("\n500\n").map(|(_, after)| after);
    assert!(
        after.is_some_and(|after| after.contains("test result: ok.")),
        "the end of the run is said"
    );
    assert!(said.contains("lines of output are not shown"));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn sides_out_of_step_are_not_recorded_again() {
    let dir = repository("jojobot-answers-astray");
    let out = compare_with(
        &dir,
        &[],
        "ok. 1 passed",
        99,
        "case \"$into\" in */build) : > \"${into%/*}/out_of_step\" ;; esac",
    );
    assert_eq!(out.status.code(), Some(101), "{out:?}");
    assert_eq!(
        fs::read_to_string(dir.join("runs")).unwrap(),
        "release\nagain\nbuild\ncompared\n"
    );
    fs::remove_dir_all(dir).unwrap();
}

fn unpacked(path: &Path) -> String {
    let out = support::output_fenced(Command::new("gzip").arg("-dc").arg(path)).unwrap();
    assert!(out.status.success(), "{path:?}");
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn the_full_list_is_kept_compressed_and_cut_at_its_limit() {
    let dir = repository("jojobot-answers-list");
    let listing = |lines: u32| {
        format!(
            "case \"$into\" in */build) seq -f 'difference %099.0f' 1 {lines} > \
             \"${{into%/*}}/differences.txt\" ;; esac"
        )
    };
    let small = compare_with(&dir, &[], "ok. 1 passed", 0, &listing(3));
    assert!(small.status.success(), "{:?}", small.status);
    let kept = unpacked(&dir.join("out/list/differences.txt.gz"));
    assert_eq!(kept.lines().count(), 3, "{kept}");

    let large = compare_with(&dir, &[], "ok. 1 passed", 0, &listing(300_000));
    assert!(large.status.success(), "{:?}", large.status);
    let kept = unpacked(&dir.join("out/list/differences.txt.gz"));
    assert!(kept.len() <= 20_000_200, "{}", kept.len());
    let last = kept.lines().last().unwrap_or_default();
    assert!(last.starts_with("cut:"), "{last}");
    assert!(kept.lines().nth(1).is_some_and(|line| line.ends_with('2')));
    fs::remove_dir_all(dir).unwrap();
}
