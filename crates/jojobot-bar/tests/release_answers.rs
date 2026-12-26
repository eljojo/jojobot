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
        ("dsl.rs", "mod recorder; recorder::posted"),
        ("dsl/serving_apps.rs", "recorder::posted"),
        ("dsl/recorder.rs", "the recorder"),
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

/// Run the script with `failing` stories in the release's first run.
fn compare(dir: &Path, failing: &[&str], comparison: &str) -> Output {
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
for word; do
    case "$word" in
        ANSWERS_RECORD=*)
            into="${{word#ANSWERS_RECORD=}}"
            mkdir -p "$into"
            echo '{{"n":1}}' > "$into/alpha.beta.jsonl"
            echo "${{into##*/}}" >> "{log}"
            case "$into" in */release) {failed} : ;; esac
            echo 'test result: ok. 1 passed'
            exit 0 ;;
        ANSWERS_COMPARE=*)
            echo compared >> "{log}"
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
            .arg(dir.join("out"))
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
    let out = compare(&dir, &[], "ok. 1 passed");
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        fs::read_to_string(dir.join("runs")).unwrap(),
        "release\nagain\nbuild\ncompared\n"
    );
    let none = compare(&dir, &[], "ok. 0 passed");
    assert!(!none.status.success(), "{none:?}");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_failing_story_is_left_out_by_name_and_a_fourth_refuses_the_comparison() {
    let dir = repository("jojobot-answers-left-out");
    let three = ["a::one", "a::two", "a::three"];
    let out = compare(&dir, &three, "ok. 1 passed");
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
    );
    assert!(!four.status.success(), "{four:?}");
    assert!(!dir.join("out/left_out").exists());
    fs::remove_dir_all(dir).unwrap();
}
