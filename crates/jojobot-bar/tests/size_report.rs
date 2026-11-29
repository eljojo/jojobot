//! **The size check turns the run red.** It is a phase of `bar check`, `bar
//! report` and `bar dev`, run first, and it fails the verdict without skipping
//! the phases after it. These cases drive the real binary against a real git
//! tree, so they prove the phase is wired to the exit code and not only that the
//! library judges a change correctly.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

mod support;

/// **A fake `cargo` where every phase succeeds.** Whatever these cases assert
/// about the exit code is then the size phase's, not another phase failing.
fn write_fake_cargo_always_green(dir: &Path) -> PathBuf {
    let path = dir.join("cargo");
    let script = r#"#!/bin/sh
echo "$*" >> "$(dirname "$0")/argv.log"
case " $* " in
  *" --list "*)
    case " $* " in
      *" --ignored "*) ;;
      *) echo 'some::test::name: test' ;;
    esac
    exit 0 ;;
esac
case "$1" in
  test) echo 'test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s'; exit 0 ;;
  *) exit 0 ;;
esac
"#;
    support::write_loop_cargo(&path, script);
    path
}

fn scratch_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(jojobot_bar::scratch::name(&format!(
        "jojobot-bar-size-test-{tag}"
    )));

    fs::create_dir_all(&dir).expect("create scratch dir");
    dir
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out =
        support::output_fenced(Command::new("git").args(args).current_dir(dir)).expect("run git");
    assert!(out.status.success(), "git {args:?} failed in {dir:?}");
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// A repository of its own, so `git ls-files` reads the scratch tree and not
/// this workspace.
fn repo(tag: &str) -> PathBuf {
    let dir = scratch_dir(tag);
    git(&dir, &["init", "-q"]);
    git(&dir, &["config", "user.email", "scratch@example.com"]);
    git(&dir, &["config", "user.name", "scratch"]);
    dir
}

fn lines_of(count: usize) -> String {
    "x\n".repeat(count)
}

/// The file `size-ratchet.toml`: the cap, and whatever else the case adds.
fn ratchet(extra: &str) -> String {
    format!("cap = 5000\n{extra}")
}

/// Write a file and its list into the tree, track both and commit them, returning
/// the commit.
fn commit_files(dir: &Path, files: &[(&str, String)]) -> String {
    for (path, text) in files {
        if let Some(parent) = Path::new(path).parent() {
            fs::create_dir_all(dir.join(parent)).unwrap();
        }
        fs::write(dir.join(path), text).unwrap();
        git(dir, &["add", path]);
    }
    git(dir, &["commit", "-q", "-m", "scratch"]);
    git(dir, &["rev-parse", "HEAD"])
}

struct Ran {
    code: Option<i32>,
    stdout: String,
}

/// Run `bar <verb>` over the fake cargo, with `base` as the size base when given.
fn bar(dir: &Path, verb: &str, base: Option<&str>) -> Ran {
    bar_with(dir, &[verb], base)
}

fn bar_with(dir: &Path, args: &[&str], base: Option<&str>) -> Ran {
    bar_released(dir, args, base, None)
}

/// The same, with `BAR_RELEASE` set to the release being cut when one is given.
fn bar_released(dir: &Path, args: &[&str], base: Option<&str>, release: Option<&str>) -> Ran {
    let fake_cargo = write_fake_cargo_always_green(dir);
    let mut command = Command::new(env!("CARGO_BIN_EXE_jojobot-bar"));
    command
        .args(args)
        .current_dir(dir)
        .env("TMPDIR", dir)
        .env("CARGO", &fake_cargo)
        .env("BAR_HISTORY_DIR", dir.join("history"))
        .env_remove("SIZE_BASE")
        .env_remove("BAR_RELEASE")
        .env_remove("GITHUB_ACTIONS")
        .env_remove("GITHUB_BASE_REF");
    if let Some(base) = base {
        command.env("SIZE_BASE", base);
    }
    if let Some(release) = release {
        command.env("BAR_RELEASE", release);
    }
    let output = support::output_fenced(&mut command).expect("run bar");
    Ran {
        code: output.status.code(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
    }
}

fn size_line(stdout: &str) -> &str {
    stdout
        .lines()
        .find(|line| line.starts_with("size:"))
        .unwrap_or_else(|| panic!("no size line: {stdout}"))
}

#[test]
fn release_product_totals_reach_the_size_report() {
    let dir = repo("release-product-totals");
    let path = "crates/jojobot-domain/src/alpha.rs";
    let base = commit_files(
        &dir,
        &[
            ("size-ratchet.toml", ratchet("")),
            (path, "fn alpha() {}\n".into()),
            ("crates/jojobot-bar/src/beta.rs", "fn beta() {}\n".into()),
        ],
    );
    fs::write(
        dir.join(path),
        "fn alpha() {}\nfn gamma() {}\nfn delta() {}\n#[cfg(test)]\nmod tests {\n    fn epsilon() {}\n}\n",
    )
    .unwrap();
    let ran = bar(&dir, "size", Some(&base));
    assert_eq!(ran.code, Some(0), "{}", ran.stdout);
    let short_base = &base[..10];
    assert!(
        ran.stdout.contains(&format!(
            "release product code: 3 against 1 at {short_base}, net +2"
        )),
        "the report must serve current, baseline and net product lines: {}",
        ran.stdout
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_new_test_file_over_100_kb_is_refused() {
    for path in ["tests/homer.sql", "crates/jojobot/tests/homer.sql"] {
        let dir = repo("test-bytes");
        let base = commit_files(&dir, &[("size-ratchet.toml", ratchet(""))]);
        fs::create_dir_all(dir.join(path).parent().unwrap()).unwrap();
        fs::write(dir.join(path), vec![b'x'; 101_000]).unwrap();
        git(&dir, &["add", path]);
        let ran = bar(&dir, "size", Some(&base));
        assert_eq!(ran.code, Some(1), "{path}: {}", ran.stdout);
        assert!(ran.stdout.contains(path), "{}", ran.stdout);
        assert!(ran.stdout.contains("101000 bytes"), "{}", ran.stdout);
        fs::remove_file(dir.join(path)).unwrap();
        let _ = fs::remove_dir_all(&dir);
    }
}

#[test]
fn an_unborn_repo_still_refuses_a_new_test_file_over_100_kb() {
    for path in ["tests/homer.sql", "crates/jojobot/tests/homer.sql"] {
        let dir = repo("unborn-test-bytes");
        fs::write(dir.join("size-ratchet.toml"), ratchet("")).unwrap();
        git(&dir, &["add", "size-ratchet.toml"]);
        fs::create_dir_all(dir.join(path).parent().unwrap()).unwrap();
        fs::write(dir.join(path), vec![b'x'; 101_000]).unwrap();
        git(&dir, &["add", path]);
        let ran = bar(&dir, "size", None);
        assert_eq!(ran.code, Some(1), "{path}: {}", ran.stdout);
        assert!(ran.stdout.contains(path), "{}", ran.stdout);
        assert!(ran.stdout.contains("101000 bytes"), "{}", ran.stdout);
        fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn moving_a_large_file_into_tests_is_a_new_test_file() {
    let dir = repo("test-file-move");
    let base = commit_files(
        &dir,
        &[
            ("size-ratchet.toml", ratchet("")),
            ("homer.sql", "x".repeat(101_000)),
        ],
    );
    fs::create_dir_all(dir.join("tests")).unwrap();
    git(&dir, &["mv", "homer.sql", "tests/homer.sql"]);
    let ran = bar(&dir, "size", Some(&base));
    assert_eq!(ran.code, Some(1), "{}", ran.stdout);
    assert!(ran.stdout.contains("101000 bytes"), "{}", ran.stdout);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_test_file_limit_allows_the_boundary_and_existing_files() {
    let dir = repo("test-file-boundary");
    let base = commit_files(
        &dir,
        &[
            ("size-ratchet.toml", ratchet("")),
            ("tests/old.sql", "x".repeat(101_000)),
        ],
    );
    for (path, bytes) in [("tests/homer.sql", 100_000), ("marge.sql", 101_000)] {
        fs::write(dir.join(path), vec![b'x'; bytes]).unwrap();
        git(&dir, &["add", path]);
    }
    let ran = bar(&dir, "size", Some(&base));
    assert_eq!(ran.code, Some(0), "{}", ran.stdout);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_test_file_limit_cannot_be_raised_without_a_base() {
    let dir = repo("test-file-limit-raise");
    commit_files(
        &dir,
        &[(
            "size-ratchet.toml",
            "cap = 5000\ntest_file_bytes = 100001\n".to_string(),
        )],
    );
    let ran = bar(&dir, "size", None);
    assert_eq!(ran.code, Some(1), "{}", ran.stdout);
    assert!(ran.stdout.contains("test_file_bytes"), "{}", ran.stdout);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_lowered_base_cap_in_the_current_format_still_only_falls() {
    use jojobot_bar::size::Offence;

    let mut mismatches = Vec::new();
    for (cap, expected) in [(2000, 0), (3000, 0), (4000, 1), (5000, 1)] {
        let dir = repo(&format!("lowered-base-cap-{cap}"));
        let base = commit_files(&dir, &[("size-ratchet.toml", "cap = 3000\n".to_string())]);
        fs::write(dir.join("size-ratchet.toml"), format!("cap = {cap}\n")).unwrap();
        let ran = bar(&dir, "size", Some(&base));
        let raised = Offence::CapRaised {
            base: 3000,
            now: cap,
        }
        .line();
        if ran.code != Some(expected) || (expected == 1 && !ran.stdout.contains(&raised)) {
            mismatches.push(format!(
                "head cap {cap}, expected exit {expected}, got {:?}: {}",
                ran.code, ran.stdout
            ));
        }
        fs::remove_dir_all(dir).unwrap();
    }
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}

/// **A tree that changed nothing is green, and the size line is on the verdict
/// block** between `verdict:` and `log:`, naming both counts and the base.
#[test]
fn a_tree_that_changed_nothing_is_green_with_a_size_line_in_the_verdict_block() {
    let dir = repo("quiet");
    let base = commit_files(
        &dir,
        &[
            ("size-ratchet.toml", ratchet("")),
            ("homer.rs", lines_of(5001)),
            ("marge.md", lines_of(2500)),
        ],
    );
    let ran = bar(&dir, "check", Some(&base));
    assert_eq!(ran.code, Some(0), "{}", ran.stdout);
    let verdict = ran.stdout.find("verdict: GREEN").expect(&ran.stdout);
    let size = ran.stdout.find("size: ok").expect(&ran.stdout);
    let log = ran.stdout.find("log:").expect(&ran.stdout);
    assert!(verdict < size && size < log, "{}", ran.stdout);
    let line = size_line(&ran.stdout);
    assert!(
        line.contains("1 red, 0 orange and 1 yellow files"),
        "{line}"
    );
    assert!(line.contains("compared with"), "{line}");
    let _ = fs::remove_dir_all(&dir);
}

/// **One added line to a red file is named and not refused** (rule 741): the
/// warning gives the file, the before, the after and the growth.
#[test]
fn one_line_added_to_a_red_file_is_named_and_stays_green() {
    let dir = repo("grew");
    let base = commit_files(
        &dir,
        &[
            ("size-ratchet.toml", ratchet("")),
            ("homer.rs", lines_of(5001)),
        ],
    );
    fs::write(dir.join("homer.rs"), lines_of(5002)).unwrap();

    let ran = bar(&dir, "check", Some(&base));
    assert_eq!(ran.code, Some(0), "{}", ran.stdout);
    assert!(
        ran.stdout
            .contains("warning: homer.rs: red file grew from 5001 to 5002 lines, 1 more"),
        "{}",
        ran.stdout
    );
    assert!(size_line(&ran.stdout).contains("1 red"), "{}", ran.stdout);
    let _ = fs::remove_dir_all(&dir);
}

/// **A new file of 5001 lines turns the run red**, whatever it holds.
#[test]
fn a_new_5001_line_markdown_file_is_red() {
    let dir = repo("new");
    let base = commit_files(&dir, &[("size-ratchet.toml", ratchet(""))]);
    fs::write(dir.join("marge.md"), lines_of(5001)).unwrap();
    git(&dir, &["add", "marge.md"]);

    let ran = bar(&dir, "check", Some(&base));
    assert_eq!(ran.code, Some(1), "{}", ran.stdout);
    assert!(
        ran.stdout
            .contains("marge.md: new file over the cap, 5001 lines"),
        "{}",
        ran.stdout
    );
    let _ = fs::remove_dir_all(&dir);
}

/// **A yellow file may grow, and the check says so** without turning red.
#[test]
fn a_yellow_file_that_grew_warns_and_stays_green() {
    let dir = repo("yellow");
    let base = commit_files(
        &dir,
        &[
            ("size-ratchet.toml", ratchet("")),
            ("homer.rs", lines_of(2500)),
        ],
    );
    fs::write(dir.join("homer.rs"), lines_of(2600)).unwrap();
    let ran = bar(&dir, "check", Some(&base));
    assert_eq!(ran.code, Some(0), "{}", ran.stdout);
    assert!(
        ran.stdout
            .contains("warning: homer.rs: over 2000 lines and grew from 2500 to 2600"),
        "{}",
        ran.stdout
    );
    assert!(size_line(&ran.stdout).contains("0 red, 0 orange and 1 yellow"));
    let _ = fs::remove_dir_all(&dir);
}

/// **A moved red file is the same file**: it may move at its size, a growth in
/// the move is named against its old size, and the move shows in both areas of
/// the table.
#[test]
fn a_moved_red_file_is_the_same_file_and_a_growth_in_the_move_is_named() {
    let dir = repo("moved");
    let base = commit_files(
        &dir,
        &[
            ("size-ratchet.toml", ratchet("")),
            ("crates/a/src/big.rs", lines_of(5200)),
        ],
    );
    fs::create_dir_all(dir.join("crates/b/src")).unwrap();
    git(&dir, &["mv", "crates/a/src/big.rs", "crates/b/src/big.rs"]);
    let moved = bar(&dir, "check", Some(&base));
    assert_eq!(moved.code, Some(0), "{}", moved.stdout);
    assert!(
        moved.stdout.contains("-5200"),
        "the old area loses it: {}",
        moved.stdout
    );
    assert!(
        moved.stdout.contains("5200"),
        "the new area gains it: {}",
        moved.stdout
    );
    fs::write(dir.join("crates/b/src/big.rs"), lines_of(5201)).unwrap();
    git(&dir, &["add", "crates/b/src/big.rs"]);
    let grown = bar(&dir, "check", Some(&base));
    assert_eq!(grown.code, Some(0), "{}", grown.stdout);
    assert!(
        grown
            .stdout
            .contains("crates/b/src/big.rs: red file grew from 5200 to 5201"),
        "{}",
        grown.stdout
    );
    let _ = fs::remove_dir_all(&dir);
}

/// **The `[[raise]]` table of rule 704 is gone**: a file that holds one fails the
/// phase and names the line, because the growth it paid for is no longer refused.
#[test]
fn a_raise_table_fails_the_phase_naming_the_line() {
    let dir = repo("raise");
    commit_files(
        &dir,
        &[(
            "size-ratchet.toml",
            ratchet("\n[[raise]]\npath = \"homer.rs\"\n"),
        )],
    );
    let ran = bar(&dir, "check", None);
    assert_eq!(ran.code, Some(1), "{}", ran.stdout);
    assert!(
        size_line(&ran.stdout).contains("unknown table [[raise]]"),
        "{}",
        ran.stdout
    );
    let _ = fs::remove_dir_all(&dir);
}

/// **With no base the phase never says ok**: growth cannot be judged, so the line
/// says unknown. The run is not failed by it. The same clean tree with a known
/// base is ok.
#[test]
fn with_no_base_the_size_line_says_unknown_and_never_ok() {
    let dir = repo("unknown");
    let base = commit_files(
        &dir,
        &[
            ("size-ratchet.toml", ratchet("")),
            ("homer.rs", "fn main() {}\n".to_string()),
        ],
    );
    let without = bar(&dir, "check", None);
    assert_eq!(without.code, Some(0), "{}", without.stdout);
    let line = size_line(&without.stdout);
    assert!(line.starts_with("size: unknown"), "{line}");
    assert!(
        line.contains("SIZE_BASE"),
        "the line names what would set a base: {line}"
    );
    assert!(!without.stdout.contains("size: ok"), "{}", without.stdout);

    let with = bar(&dir, "check", Some(&base));
    assert_eq!(with.code, Some(0), "{}", with.stdout);
    assert!(
        size_line(&with.stdout).starts_with("size: ok"),
        "{}",
        with.stdout
    );
    let _ = fs::remove_dir_all(&dir);
}

fn ci_size(dir: &Path, base: Option<&str>) -> Ran {
    ci_size_event(dir, base, "push")
}

fn ci_size_event(dir: &Path, base: Option<&str>, event: &str) -> Ran {
    let mut command = Command::new(env!("CARGO_BIN_EXE_jojobot-bar"));
    command
        .arg("size")
        .current_dir(dir)
        .env("GITHUB_ACTIONS", "true")
        .env("GITHUB_EVENT_NAME", event)
        .env_remove("SIZE_BASE")
        .env_remove("GITHUB_BASE_REF");
    if let Some(base) = base {
        command.env("SIZE_BASE", base);
    }
    let output = support::output_fenced(&mut command).unwrap();
    Ran {
        code: output.status.code(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
    }
}

fn ci_branch_base_case(wanted: Option<&str>) {
    let dir = repo("ci-base");
    let base = commit_files(
        &dir,
        &[
            ("size-ratchet.toml", ratchet("")),
            ("homer.rs", lines_of(5001)),
        ],
    );
    git(&dir, &["update-ref", "refs/remotes/origin/main", &base]);
    git(&dir, &["branch", "-m", "scratch"]);
    let clean = ci_size(&dir, wanted);
    assert_eq!(clean.code, Some(0), "{}", clean.stdout);
    assert!(
        size_line(&clean.stdout).starts_with("size: ok"),
        "{}",
        clean.stdout
    );
    assert!(clean.stdout.contains(&base[..10]), "{}", clean.stdout);
    assert!(!clean.stdout.contains("unknown"), "{}", clean.stdout);

    fs::write(dir.join("marge.rs"), lines_of(5001)).unwrap();
    git(&dir, &["add", "marge.rs"]);
    let added = ci_size(&dir, wanted);
    assert_eq!(added.code, Some(1), "{}", added.stdout);
    assert!(
        added
            .stdout
            .contains("marge.rs: new file over the cap, 5001 lines"),
        "{}",
        added.stdout
    );
    assert!(!added.stdout.contains("unknown"), "{}", added.stdout);

    git(&dir, &["add", "marge.rs"]);
    git(&dir, &["commit", "-qm", "base with recorded size"]);
    let explicit = git(&dir, &["rev-parse", "HEAD"]);
    let named = ci_size(&dir, Some(&explicit));
    assert_eq!(named.code, Some(0), "{}", named.stdout);
    assert!(
        size_line(&named.stdout).starts_with("size: ok"),
        "{}",
        named.stdout
    );
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn ci_zero_before_uses_the_main_merge_base_for_size() {
    ci_branch_base_case(Some("0000000000000000000000000000000000000000"));
}

#[test]
fn ci_missing_before_uses_the_main_merge_base_for_size() {
    ci_branch_base_case(None);
}

/// A dispatch checkout holds the branch under test and `origin/main`, and no
/// local `main`. The narrow loop names the bare `main` when no workflow sets a
/// base, so that name has to find the remote-tracking line.
#[test]
fn ci_a_bare_main_base_finds_origin_main_when_no_local_main_exists() {
    ci_branch_base_case(Some("main"));
}

#[test]
fn ci_without_a_main_base_refuses_instead_of_claiming_unknown() {
    let dir = repo("ci-no-main");
    commit_files(&dir, &[("size-ratchet.toml", ratchet(""))]);
    git(&dir, &["branch", "-m", "scratch"]);
    let refused = ci_size(&dir, None);
    assert_eq!(refused.code, Some(1), "{}", refused.stdout);
    assert!(
        size_line(&refused.stdout).starts_with("size: FAILED"),
        "{}",
        refused.stdout
    );
    assert!(
        !refused.stdout.contains("size: unknown"),
        "{}",
        refused.stdout
    );
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn ci_dispatch_missing_release_default_is_a_note_and_keeps_marker_checks() {
    let dir = repo("dispatch-default");
    commit_files(&dir, &[("size-ratchet.toml", ratchet(""))]);
    let run = || ci_size_event(&dir, Some("origin/deploy-9"), "workflow_dispatch");
    let note = run();
    assert_eq!(note.code, Some(0), "{}", note.stdout);
    assert!(note.stdout.contains("size: not judged"), "{}", note.stdout);
    assert!(!note.stdout.contains("unknown"), "{}", note.stdout);
    let path = "crates/jojobot/tests/user_stories/x.rs";
    commit_files(&dir, &[(path, ["// GA", "P — x\n"].concat())]);
    let marker = run();
    assert_eq!(marker.code, Some(1), "{}", marker.stdout);
    assert!(marker.stdout.contains(path), "{}", marker.stdout);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn ci_dispatch_note_is_not_given_to_a_push_or_pull_request() {
    let dir = repo("dispatch-event");
    commit_files(&dir, &[("size-ratchet.toml", ratchet(""))]);
    for event in ["push", "pull_request"] {
        let red = ci_size_event(&dir, Some("origin/deploy-9"), event);
        assert_eq!(red.code, Some(1), "{}", red.stdout);
        assert!(size_line(&red.stdout).starts_with("size: FAILED"));
    }
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn ci_dispatch_missing_explicit_base_stays_red() {
    let dir = repo("dispatch-explicit");
    commit_files(&dir, &[("size-ratchet.toml", ratchet(""))]);
    let red = ci_size_event(&dir, Some("missing"), "workflow_dispatch");
    assert_eq!(red.code, Some(1), "{}", red.stdout);
    assert!(size_line(&red.stdout).starts_with("size: FAILED"));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn ci_dispatch_disconnected_existing_release_default_stays_red() {
    let dir = repo("dispatch-disconnected");
    commit_files(&dir, &[("size-ratchet.toml", ratchet(""))]);
    let tree = git(&dir, &["rev-parse", "HEAD^{tree}"]);
    let other = git(&dir, &["commit-tree", &tree, "-m", "other root"]);
    git(
        &dir,
        &["update-ref", "refs/remotes/origin/deploy-9", &other],
    );
    let red = ci_size_event(&dir, Some("origin/deploy-9"), "workflow_dispatch");
    assert_eq!(red.code, Some(1), "{}", red.stdout);
    assert!(size_line(&red.stdout).starts_with("size: FAILED"));
    let _ = fs::remove_dir_all(dir);
}

/// **A tree the bar cannot list is a failure, never no growth.** A directory
/// that is no git repository gives no tracked files to count.
#[test]
fn a_directory_that_is_no_repository_fails_the_phase() {
    let dir = scratch_dir("norepo");
    let ran = bar(&dir, "check", None);
    assert_eq!(ran.code, Some(1), "{}", ran.stdout);
    let line = size_line(&ran.stdout);
    assert!(line.starts_with("size: FAILED"), "{line}");
    assert!(line.contains("not measured"), "{line}");
    let _ = fs::remove_dir_all(&dir);
}

/// **A malformed file fails the phase and names the line**, not an empty file.
#[test]
fn a_malformed_list_fails_the_phase_naming_the_line() {
    let dir = repo("malformed");
    commit_files(
        &dir,
        &[
            ("homer.rs", "fn main() {}\n".to_string()),
            (
                "size-ratchet.toml",
                "cap = 5000\n\nrule = lots\n".to_string(),
            ),
        ],
    );
    let ran = bar(&dir, "check", None);
    assert_eq!(ran.code, Some(1), "{}", ran.stdout);
    let line = size_line(&ran.stdout);
    assert!(line.starts_with("size: FAILED"), "{line}");
    assert!(line.contains("line 3"), "{line}");
    let _ = fs::remove_dir_all(&dir);
}

/// **The area table shows on every run**: net lines by area and by kind, and a
/// deletion is a negative number.
#[test]
fn the_area_table_shows_net_lines_by_area_and_kind() {
    let dir = repo("table");
    let base = commit_files(
        &dir,
        &[
            ("size-ratchet.toml", ratchet("")),
            ("crates/a/src/x.rs", lines_of(100)),
            ("crates/a/tests/t.rs", lines_of(50)),
            ("README.md", lines_of(10)),
        ],
    );
    fs::write(dir.join("crates/a/src/x.rs"), lines_of(60)).unwrap();
    fs::write(dir.join("crates/a/tests/t.rs"), lines_of(55)).unwrap();
    fs::write(dir.join("README.md"), lines_of(14)).unwrap();
    let ran = bar(&dir, "check", Some(&base));
    assert_eq!(ran.code, Some(0), "{}", ran.stdout);
    let table: Vec<&str> = ran.stdout.lines().filter(|l| l.starts_with("  ")).collect();
    let row = |area: &str| {
        table
            .iter()
            .find(|line| line.ends_with(area))
            .unwrap_or_else(|| panic!("no row for {area}: {table:?}"))
            .split_whitespace()
            .map(str::to_string)
            .collect::<Vec<_>>()
    };
    assert_eq!(row("crates/a/x")[..3], ["-40", "0", "0"], "{table:?}");
    assert_eq!(row("crates/a")[..3], ["0", "5", "0"], "{table:?}");
    assert_eq!(row("(root)")[..3], ["0", "0", "4"], "{table:?}");
    assert!(
        table.iter().any(|l| l.contains("source plus tests -35")),
        "{table:?}"
    );
    let _ = fs::remove_dir_all(&dir);
}

/// **`bar size --net` prints the table; a positive source plus tests needs a
/// named reason**, and an empty reason file names none.
#[test]
fn net_positive_code_needs_a_reason_file_with_a_reason_in_it() {
    let dir = repo("net");
    let base = commit_files(
        &dir,
        &[
            ("size-ratchet.toml", ratchet("")),
            ("crates/a/src/x.rs", lines_of(10)),
        ],
    );
    fs::write(dir.join("crates/a/src/x.rs"), lines_of(30)).unwrap();
    let bare = bar_with(&dir, &["size", "--net"], Some(&base));
    assert_eq!(bare.code, Some(1), "{}", bare.stdout);
    assert!(
        bare.stdout.contains("net lines by area since"),
        "{}",
        bare.stdout
    );
    fs::write(dir.join("reason.txt"), "").unwrap();
    let empty = bar_with(
        &dir,
        &["size", "--net", "--reason-file", "reason.txt"],
        Some(&base),
    );
    assert_eq!(empty.code, Some(1), "{}", empty.stdout);
    fs::write(
        dir.join("reason.txt"),
        "grew to shrink; the fold goes at 9.3.4\n",
    )
    .unwrap();
    let named = bar_with(
        &dir,
        &["size", "--net", "--reason-file", "reason.txt"],
        Some(&base),
    );
    assert_eq!(named.code, Some(0), "{}", named.stdout);
    fs::write(dir.join("crates/a/src/x.rs"), lines_of(3)).unwrap();
    let negative = bar_with(&dir, &["size", "--net"], Some(&base));
    assert_eq!(negative.code, Some(0), "{}", negative.stdout);
    let unknown = bar_with(&dir, &["size", "--net"], None);
    assert_eq!(unknown.code, Some(1), "{}", unknown.stdout);
    let _ = fs::remove_dir_all(&dir);
}

/// A new red file anywhere in the branch is refused before the selected crate builds.
#[test]
fn narrow_refuses_a_new_red_file_in_another_crate_before_cargo_runs() {
    let dir = repo("narrow");
    let path = "crates/jojobot-domain/src/homer.rs";
    let base = commit_files(
        &dir,
        &[
            ("size-ratchet.toml", ratchet("")),
            ("marge.rs", lines_of(10)),
        ],
    );
    let args = ["narrow", "--crate", "jojobot-bar"];
    let unchanged = bar_with(&dir, &args, Some(&base));
    assert_eq!(unchanged.code, Some(0), "{}", unchanged.stdout);
    assert!(
        fs::read_to_string(dir.join("argv.log"))
            .unwrap()
            .contains("build --workspace"),
        "a size-clean branch still builds"
    );
    fs::remove_file(dir.join("argv.log")).unwrap();
    fs::create_dir_all(dir.join(path).parent().unwrap()).unwrap();
    fs::write(dir.join(path), lines_of(5001)).unwrap();
    git(&dir, &["add", path]);
    let grew = bar_with(&dir, &args, Some(&base));
    assert_eq!(grew.code, Some(1), "{}", grew.stdout);
    assert!(grew.stdout.contains("size: FAILED"), "{}", grew.stdout);
    assert!(
        grew.stdout
            .contains(&format!("{path}: new file over the cap, 5001 lines")),
        "{}",
        grew.stdout
    );
    assert!(
        !dir.join("argv.log").exists(),
        "the cheap refusal precedes every cargo phase"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn narrow_refuses_an_off_roster_handle_outside_its_selected_crate() {
    let dir = repo("roster");
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let path = "crates/jojobot-adapters/src/homer.rs";
    let roster = jojobot_bar::ROSTER_FILE;
    let ordinances = jojobot_roster::ORDINARY_FILE;
    let base = commit_files(
        &dir,
        &[
            ("size-ratchet.toml", ratchet("")),
            (path, "// a fixture\n".into()),
            (roster, fs::read_to_string(root.join(roster)).unwrap()),
            (
                ordinances,
                fs::read_to_string(root.join(ordinances)).unwrap(),
            ),
        ],
    );
    let args = ["narrow", "--crate", "jojobot-bar"];
    fs::write(dir.join(path), "const WHO: &str = \"person:homer\";\n").unwrap();
    let listed = bar_with(&dir, &args, Some(&base));
    assert_eq!(listed.code, Some(0), "{}", listed.stdout);
    fs::remove_file(dir.join("argv.log")).unwrap();
    let unlisted = ["person", ":", "not-on-the-roster"].concat();
    fs::write(dir.join(path), format!("const WHO: &str = {unlisted:?};\n")).unwrap();
    git(&dir, &["branch", "-m", "scratch"]);
    for based_on in [Some(base.as_str()), None] {
        for args in [&args[..], &["dev"][..]] {
            let refused = bar_with(&dir, args, based_on);
            assert_eq!(refused.code, Some(1), "{}", refused.stdout);
            assert!(refused.stdout.contains(&unlisted), "{}", refused.stdout);
            assert!(refused.stdout.contains(path), "{}", refused.stdout);
            assert!(
                !dir.join("argv.log").exists(),
                "the roster refusal precedes every cargo phase"
            );
        }
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn narrow_refuses_an_off_roster_commit_message_before_cargo_runs() {
    let dir = repo("commit-roster");
    let path = "crates/jojobot-adapters/src/homer.rs";
    let base = commit_files(
        &dir,
        &[
            ("size-ratchet.toml", ratchet("")),
            (path, "// fixture\n".into()),
        ],
    );
    git(
        &dir,
        &["commit", "--allow-empty", "-q", "-m", "Keep person:homer"],
    );
    let args = ["narrow", "--crate", "jojobot-bar"];
    let listed = bar_with(&dir, &args, Some(&base));
    assert_eq!(listed.code, Some(0), "{}", listed.stdout);
    fs::remove_file(dir.join("argv.log")).unwrap();
    let unlisted = ["person", ":", "not-on-the-roster"].concat();
    git(&dir, &["commit", "--allow-empty", "-q", "-m", &unlisted]);
    let head = git(&dir, &["rev-parse", "--short", "HEAD"]);
    git(&dir, &["branch", "-m", "scratch"]);
    for based_on in [Some(base.as_str()), None] {
        for args in [&args[..], &["dev"][..]] {
            let refused = bar_with(&dir, args, based_on);
            assert_eq!(refused.code, Some(1), "{}", refused.stdout);
            assert!(refused.stdout.contains(&unlisted), "{}", refused.stdout);
            assert!(refused.stdout.contains(&head), "{}", refused.stdout);
            assert!(
                !dir.join("argv.log").exists(),
                "a bad commit is refused before every cargo phase"
            );
        }
    }
    let _ = fs::remove_dir_all(&dir);
}

fn quoted_source_refusal(tracked: bool, based: bool) {
    for path in [
        "crates/jojobot-mcp/tests/café.rs",
        "crates/jojobot-mcp/tests/a\"tab\tline\n.rs",
    ] {
        let dir = repo("quoted-roster");
        git(&dir, &["config", "core.quotePath", "true"]);
        let base = commit_files(&dir, &[("size-ratchet.toml", ratchet(""))]);
        fs::create_dir_all(dir.join(path).parent().unwrap()).unwrap();
        fs::write(dir.join(path), "const WHO: &str = \"person:homer\";\n").unwrap();
        if tracked {
            git(&dir, &["add", path]);
            git(&dir, &["commit", "-qm", "listed source"]);
        }
        if !based {
            git(&dir, &["branch", "-m", "scratch"]);
        }
        let args = ["narrow", "--crate", "jojobot-bar"];
        let base = based.then_some(base.as_str());
        let listed = bar_with(&dir, &args, base);
        assert_eq!(listed.code, Some(0), "{}", listed.stdout);
        fs::remove_file(dir.join("argv.log")).unwrap();
        let unlisted = ["person", ":", "not-on-the-roster"].concat();
        fs::write(dir.join(path), format!("const WHO: &str = {unlisted:?};\n")).unwrap();
        let refused = bar_with(&dir, &args, base);
        assert_eq!(refused.code, Some(1), "{}", refused.stdout);
        assert!(refused.stdout.contains(path), "{}", refused.stdout);
        assert!(refused.stdout.contains(&unlisted), "{}", refused.stdout);
        assert!(!dir.join("argv.log").exists());
        let _ = fs::remove_dir_all(dir);
    }
}

#[test]
fn quoted_tracked_source_is_refused_with_a_branch_base() {
    quoted_source_refusal(true, true);
}

#[test]
fn quoted_untracked_source_is_refused_with_a_branch_base() {
    quoted_source_refusal(false, true);
}

#[test]
fn quoted_sources_are_refused_without_a_branch_base() {
    for tracked in [true, false] {
        quoted_source_refusal(tracked, false);
    }
}

#[test]
fn a_failed_branch_path_listing_is_refused_before_cargo() {
    let dir = repo("failed-roster-list");
    let base = commit_files(&dir, &[("size-ratchet.toml", ratchet(""))]);
    let cargo = write_fake_cargo_always_green(&dir);
    let old_path = std::env::var_os("PATH").unwrap();
    let real_git = std::env::split_paths(&old_path)
        .map(|dir| dir.join("git"))
        .find(|path| path.is_file())
        .unwrap();
    let bin = dir.join("bin");
    fs::create_dir_all(&bin).unwrap();
    support::write_executable(
        &bin.join("git"),
        r#"#!/bin/sh
if [ "$1" = diff ] && [ "$2" = --name-only ]; then exit 9; fi
exec "$BAR_CASE_GIT" "$@"
"#,
    );
    let path =
        std::env::join_paths(std::iter::once(bin).chain(std::env::split_paths(&old_path))).unwrap();
    let output = support::output_fenced(
        support::bar_at(&dir)
            .args(["narrow", "--crate", "jojobot-bar"])
            .env("CARGO", cargo)
            .env("SIZE_BASE", base)
            .env("PATH", path)
            .env("BAR_CASE_GIT", real_git),
    )
    .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(1), "{stdout}");
    assert!(stdout.contains("roster: FAILED"), "{stdout}");
    assert!(!dir.join("argv.log").exists());
    let _ = fs::remove_dir_all(dir);
}

fn makefile_repo(tag: &str) -> (PathBuf, PathBuf, String, &'static str) {
    let dir = repo(tag);
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let path = "crates/jojobot-mcp/served-texts/tools.md";
    let base = commit_files(
        &dir,
        &[
            ("size-ratchet.toml", ratchet("")),
            (path, lines_of(5001)),
            (
                "Makefile",
                fs::read_to_string(root.join("Makefile")).unwrap(),
            ),
            (
                "scripts/build-metrics",
                fs::read_to_string(root.join("scripts/build-metrics")).unwrap(),
            ),
            (
                "crates/jojobot-exercise/Cargo.toml",
                fs::read_to_string(root.join("crates/jojobot-exercise/Cargo.toml")).unwrap(),
            ),
        ],
    );
    let cargo = dir.join("cargo");
    support::write_loop_cargo(
        &cargo,
        r#"#!/bin/sh
echo "$*" >> "$(dirname "$0")/argv.log"
case "$1" in
  run)
    while [ "$1" != -- ]; do shift; done
    shift
    exec "$BAR_CASE_BINARY" "$@" ;;
  fmt) [ -f fmt-fails ] && exit 1; exit 0 ;;
  test)
    case " $* " in
      *" --list "*)
        case " $* " in
          *" --ignored "*) ;;
          *) echo 'every_text_a_model_reads_matches_the_snapshot: test' ;;
        esac
        exit 0 ;;
    esac
    if [ "$SNAPSHOT_CASE" = grow ]; then
      printf 'x\n' >> crates/jojobot-mcp/served-texts/tools.md
    fi
    if [ "$SNAPSHOT_CASE" = fail ]; then
      echo 'test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s'
      exit 101
    fi
    echo 'test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s' ;;
esac
"#,
    );
    (dir, cargo, base, path)
}

fn make_target(
    dir: &Path,
    cargo: &Path,
    base: &str,
    target: &str,
    mode: &str,
) -> std::process::Output {
    support::output_fenced(
        Command::new("make")
            .arg(target)
            .env_remove("MAKEFLAGS")
            .current_dir(dir)
            .env("CARGO", cargo)
            .env("BAR_CASE_BINARY", env!("CARGO_BIN_EXE_jojobot-bar"))
            .env("SIZE_BASE", base)
            .env("CRATE", "jojobot-bar")
            .env("SNAPSHOT_CASE", mode)
            .env("BUILD_GUARD", "")
            .env_remove("JOJOBOT_DEV_METRICS_URL"),
    )
    .expect("run the real Makefile recipe")
}

#[test]
fn snapshot_judges_rewritten_texts_and_keeps_a_generator_failure_red() {
    let (dir, cargo, base, path) = makefile_repo("snapshot");
    for (mode, green) in [("same", true), ("grow", true), ("fail", false)] {
        fs::write(dir.join(path), lines_of(5001)).unwrap();
        let output = make_target(&dir, &cargo, &base, "snapshot", mode);
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert_eq!(output.status.success(), green, "{mode}: {stdout}");
        if mode == "grow" {
            assert!(
                stdout.contains(&format!("{path}: red file grew from 5001 to 5002")),
                "{stdout}"
            );
        }
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn make_static_checks_size_sources_and_branch_commit_messages() {
    let (dir, cargo, base, _) = makefile_repo("static");
    let run = || make_target(&dir, &cargo, &base, "static", "same");
    let clean = run();
    assert!(clean.status.success(), "{clean:?}");
    let calls = fs::read_to_string(dir.join("argv.log")).unwrap();
    assert!(!calls.is_empty());
    assert!(
        calls.lines().all(|call| ["run ", "fmt ", "metadata "]
            .iter()
            .any(|verb| call.starts_with(verb))),
        "{calls}"
    );

    fs::write(dir.join("marge.md"), lines_of(5001)).unwrap();
    git(&dir, &["add", "marge.md"]);
    let added = run();
    assert!(!added.status.success(), "{added:?}");
    assert!(String::from_utf8_lossy(&added.stdout).contains("marge.md"));
    git(&dir, &["rm", "-qf", "marge.md"]);

    let source = dir.join("crates/jojobot-adapters/src/homer.rs");
    fs::create_dir_all(source.parent().unwrap()).unwrap();
    let unlisted = ["person", ":", "not-on-the-roster"].concat();
    fs::write(&source, format!("const WHO: &str = {unlisted:?};\n")).unwrap();
    let name = run();
    assert!(!name.status.success(), "{name:?}");
    assert!(String::from_utf8_lossy(&name.stdout).contains(&unlisted));
    fs::write(&source, "// fixture\n").unwrap();

    git(&dir, &["commit", "--allow-empty", "-q", "-m", &unlisted]);
    let commit = run();
    assert!(!commit.status.success(), "{commit:?}");
    let stdout = String::from_utf8_lossy(&commit.stdout);
    assert!(stdout.contains("commit-roster: FAILED"), "{stdout}");
    assert!(stdout.contains(&unlisted), "{stdout}");
    let _ = fs::remove_dir_all(&dir);
}

fn cheap_gate_refuses(target: &str, file: &str, phase: &str) {
    let (dir, cargo, base, _) = makefile_repo("cheap-gate");
    let run = || make_target(&dir, &cargo, &base, target, "same");
    let clean = run();
    assert!(clean.status.success(), "{clean:?}");
    fs::remove_file(dir.join("argv.log")).unwrap();
    let path = dir.join(file);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, "stale\n").unwrap();
    let refused = run();
    let stdout = String::from_utf8_lossy(&refused.stdout);
    assert!(!refused.status.success(), "{stdout}");
    assert!(stdout.contains(&format!("{phase}: FAILED")), "{stdout}");
    let calls = fs::read_to_string(dir.join("argv.log")).unwrap();
    assert!(
        calls.lines().all(|call| !["build ", "test ", "clippy "]
            .iter()
            .any(|verb| call.starts_with(verb))),
        "{calls}"
    );
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn make_static_refuses_bad_format_before_any_build() {
    cheap_gate_refuses("static", "fmt-fails", "fmt-check");
}

#[test]
fn make_static_refuses_a_stale_binary_allowlist() {
    cheap_gate_refuses(
        "static",
        "crates/jojobot-bar/build-metrics-binaries.txt",
        "metrics-allowlist",
    );
}

#[test]
fn narrow_refuses_a_stale_binary_allowlist_before_any_build() {
    cheap_gate_refuses(
        "narrow",
        "crates/jojobot-bar/build-metrics-binaries.txt",
        "metrics-allowlist",
    );
}

#[test]
fn make_static_refuses_unreadable_cargo_metadata() {
    cheap_gate_refuses("static", "loop-metadata.json", "metrics-allowlist");
}
/// **The owned markers are judged through the bar.** The marker texts are built
/// here so this file never matches its own scan.
#[test]
fn a_marker_at_the_release_and_a_bare_gap_are_red_through_the_bar() {
    let temporary = ["TEMPO", "RARY(9.3.2): x\n"].concat();
    let gap = ["// GA", "P — x\n"].concat();
    let stories = "crates/jojobot/tests/user_stories/x.rs";
    let dir = repo("markers");
    let base = commit_files(&dir, &[("size-ratchet.toml", ratchet(""))]);
    let red = |files: &[(&str, String)], release: Option<&str>| {
        let head = commit_files(&dir, files);
        let ran = bar_released(&dir, &["check"], Some(&base), release);
        assert_ne!(ran.code, Some(0), "{head}: {}", ran.stdout);
        ran.stdout
    };
    let at = red(&[("a.rs", format!("// {temporary}"))], Some("9.3.2"));
    assert!(
        at.contains("a.rs:1") && at.contains("release 9.3.2"),
        "{at}"
    );
    let bare = red(&[(stories, gap.clone())], Some("9.3.3"));
    assert!(bare.contains(&format!("{stories}:1")), "{bare}");
    commit_files(&dir, &[(stories, gap.replace("x", "work:q-1001 —"))]);
    let after = bar_released(&dir, &["check"], Some(&base), Some("9.3.1"));
    assert!(
        !after.stdout.contains("a.rs:1") && !after.stdout.contains(stories),
        "a marker after the release, and an owned gap, are not offences: {}",
        after.stdout
    );
    let _ = fs::remove_dir_all(&dir);
}

/// **A release that is no step is red and named**, so it cannot hide a marker.
#[test]
fn a_release_that_is_no_step_is_red_through_the_bar() {
    let dir = repo("release-garbled");
    let base = commit_files(&dir, &[("size-ratchet.toml", ratchet(""))]);
    commit_files(&dir, &[("a.rs", "fn a() {}\n".into())]);
    let ran = bar_released(&dir, &["check"], Some(&base), Some("soon"));
    assert_ne!(ran.code, Some(0), "{}", ran.stdout);
    assert!(ran.stdout.contains("'soon'"), "{}", ran.stdout);
    let _ = fs::remove_dir_all(&dir);
}

/// **The step key is gone**: the branch drops it with no offence, and a branch
/// that writes it again is refused by name.
#[test]
fn the_retired_step_key_is_dropped_freely_and_refused_when_written_again() {
    let dir = repo("step-retired");
    let base = commit_files(
        &dir,
        &[("size-ratchet.toml", ratchet("step = \"9.3.2\"\n"))],
    );
    commit_files(&dir, &[("size-ratchet.toml", ratchet(""))]);
    let dropped = bar(&dir, "size", Some(&base));
    assert_eq!(dropped.code, Some(0), "{}", dropped.stdout);
    commit_files(
        &dir,
        &[("size-ratchet.toml", ratchet("step = \"9.3.2\"\n"))],
    );
    let again = bar(&dir, "size", Some(&base));
    assert_ne!(again.code, Some(0), "{}", again.stdout);
    assert!(
        again.stdout.contains("unknown key step"),
        "{}",
        again.stdout
    );
    let _ = fs::remove_dir_all(&dir);
}

/// **A base that was named and cannot be used is red.** Unset stays a note.
#[test]
fn a_named_base_that_does_not_resolve_is_red_through_the_bar() {
    let dir = repo("named-base");
    commit_files(&dir, &[("size-ratchet.toml", ratchet(""))]);
    let ran = bar(&dir, "check", Some("no-such-revision"));
    assert_ne!(ran.code, Some(0), "{}", ran.stdout);
    assert!(size_line(&ran.stdout).starts_with("size: unknown"));
    let _ = fs::remove_dir_all(&dir);
}

/// **A file over 3,000 lines is orange and says when it turns red; one at 2,999
/// is yellow only.** The weekly number counts the orange file apart.
#[test]
fn a_file_over_3000_lines_is_orange_and_one_under_it_is_not() {
    let dir = repo("orange");
    let base = commit_files(
        &dir,
        &[
            ("size-ratchet.toml", ratchet("")),
            ("homer.rs", lines_of(3001)),
            ("marge.rs", lines_of(2999)),
            ("bart.rs", lines_of(3000)),
        ],
    );
    let ran = bar(&dir, "check", Some(&base));
    assert_eq!(ran.code, Some(0), "{}", ran.stdout);
    assert!(
        ran.stdout
            .contains("homer.rs: over 3000 lines (orange), 3001"),
        "{}",
        ran.stdout
    );
    assert!(
        !ran.stdout.contains("marge.rs: over 3000") && !ran.stdout.contains("bart.rs: over 3000"),
        "{}",
        ran.stdout
    );
    assert!(size_line(&ran.stdout).contains("0 red, 1 orange and 2 yellow"));
    let weekly = bar_with(&dir, &["size", "--weekly"], None);
    assert!(
        weekly.stdout.contains("0 red, 1 orange, 2 yellow"),
        "{}",
        weekly.stdout
    );
    let _ = fs::remove_dir_all(&dir);
}

/// **A branch cut from a remote line is measured from that line, whatever the
/// checkout's own `main` says.** The checkout's `main` is behind the carry, so
/// the carry's new red file would read as the branch's own. In CI the
/// base stays `origin/main`, so a carry line on the remote changes nothing there.
///
/// Rows: the remote lines (`a` is the lagging local `main`, `b` the commit the
/// branch was cut from), whether the run is CI, what the caller names, and the
/// revision the size line must say it compared with.
#[test]
fn a_branch_is_measured_from_the_remote_line_it_was_cut_from() {
    type Lines = &'static [(&'static str, &'static str)];
    let rows: [(Lines, bool, Option<&str>, &str); 10] = [
        (&[("forgejo/em-9-carry", "b")], false, Some("main"), "b"),
        (&[("forgejo/em-9-carry", "b")], false, None, "b"),
        (&[("forgejo/main", "b")], false, Some("main"), "b"),
        (&[("forgejo/main", "b")], false, None, "b"),
        (&[("forgejo/em-9-carry", "b")], false, Some("a"), "a"),
        (&[], false, Some("main"), "a"),
        // Two carry lines: the nearer one wins, whichever name sorts first.
        (
            &[("forgejo/em-8-carry", "a"), ("forgejo/em-9-carry", "b")],
            false,
            None,
            "b",
        ),
        (
            &[("forgejo/em-1-carry", "b"), ("forgejo/em-9-carry", "a")],
            false,
            None,
            "b",
        ),
        // CI keeps origin/main (here `a`), carry line or not, and a bare `main`
        // named in CI is the checkout's own.
        (
            &[("forgejo/em-9-carry", "b"), ("origin/main", "a")],
            true,
            None,
            "a",
        ),
        (
            &[("forgejo/em-9-carry", "b"), ("origin/main", "a")],
            true,
            Some("main"),
            "a",
        ),
    ];
    for (lines, ci, named, compared_with) in rows {
        let dir = repo("cut-from");
        let a = commit_files(&dir, &[("size-ratchet.toml", ratchet(""))]);
        git(&dir, &["branch", "-m", "main"]);
        let b = commit_files(&dir, &[("homer.rs", lines_of(5001))]);
        for (line, at) in lines {
            let at = if *at == "a" { &a } else { &b };
            git(&dir, &["update-ref", &format!("refs/remotes/{line}"), at]);
        }
        git(&dir, &["checkout", "-q", "-b", "scratch"]);
        git(&dir, &["branch", "-f", "main", &a]);
        commit_files(&dir, &[("marge.rs", lines_of(10))]);
        let named = named.map(|name| if name == "a" { a.as_str() } else { name });
        let ran = if ci {
            ci_size(&dir, named)
        } else {
            bar(&dir, "size", named)
        };
        let expected = if compared_with == "b" { &b } else { &a };
        let said = format!("{lines:?} ci={ci} {named:?}: {}", ran.stdout);
        assert!(size_line(&ran.stdout).contains(&expected[..10]), "{said}");
        let moved = size_line(&ran.stdout).starts_with("size: ok");
        assert_eq!(moved, compared_with == "b", "{said}");
        let _ = fs::remove_dir_all(&dir);
    }
}

/// **The weekly number prints the fixed boot load beside last week's.** What
/// every session loads before it starts is the served tool descriptions plus
/// CLAUDE.md. The line gives both sizes in bytes, an estimated token count at four
/// bytes a token rounded up, and the same total at the last commit a week old.
#[test]
fn the_weekly_number_prints_the_fixed_boot_load_beside_last_weeks() {
    const TOOLS: &str = "crates/jojobot-mcp/served-texts/tools.md";
    let dir = repo("boot-load");
    for (path, text) in [
        ("size-ratchet.toml", ratchet("")),
        (TOOLS, "t".repeat(400)),
        ("CLAUDE.md", "c".repeat(100)),
    ] {
        fs::create_dir_all(dir.join(path).parent().unwrap()).unwrap();
        fs::write(dir.join(path), text).unwrap();
        git(&dir, &["add", path]);
    }
    let long_ago = Command::new("git")
        .args(["commit", "-q", "-m", "scratch"])
        .current_dir(&dir)
        .env("GIT_AUTHOR_DATE", "2026-01-01T00:00:00Z")
        .env("GIT_COMMITTER_DATE", "2026-01-01T00:00:00Z")
        .status()
        .expect("run git");
    assert!(long_ago.success());
    commit_files(
        &dir,
        &[(TOOLS, "t".repeat(800)), ("CLAUDE.md", "c".repeat(201))],
    );

    let weekly = bar_with(&dir, &["size", "--weekly"], None);
    assert_eq!(weekly.code, Some(0), "{}", weekly.stdout);
    let line = weekly
        .stdout
        .lines()
        .find(|line| line.starts_with("boot load:"))
        .unwrap_or_else(|| panic!("no boot load line: {}", weekly.stdout));
    assert!(line.contains("1001 bytes, 251 tokens"), "{line}");
    assert!(line.contains("tools snapshot 800"), "{line}");
    assert!(line.contains("CLAUDE.md 201"), "{line}");
    assert!(line.contains("last week 500 bytes, 125 tokens"), "{line}");
    let _ = fs::remove_dir_all(&dir);
}

/// **The weekly number carries the CI runner occupancy**, summed job time from the
/// forge's task records: the start to the end of each job, a retried job and a
/// cancelled job counted, and never the wall time of a run. The fixture is a real
/// pull request run (five jobs, one cancelled), a real push run (one cancelled),
/// the pull request's check job run again, and a third real run moved eight days
/// back for last week; ids, titles and branch names are replaced.
#[test]
fn the_weekly_number_prints_runner_occupancy_from_the_forges_task_records() {
    let dir = repo("occupancy");
    for (path, text) in [
        ("size-ratchet.toml", ratchet("")),
        ("crates/jojobot-mcp/served-texts/tools.md", "t".repeat(40)),
        ("CLAUDE.md", "c".repeat(40)),
    ] {
        commit_files(&dir, &[(path, text)]);
    }
    let tasks = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ci-tasks.json");
    let tasks = tasks.to_str().unwrap();

    let weekly = bar_with(&dir, &["size", "--weekly", "--tasks", tasks], None);
    assert_eq!(weekly.code, Some(0), "{}", weekly.stdout);
    let line = weekly
        .stdout
        .lines()
        .find(|line| line.starts_with("ci runner occupancy:"))
        .unwrap_or_else(|| panic!("no occupancy line: {}", weekly.stdout));
    // The pull request run: 3558 s of jobs and its check job run again, 844 s;
    // the push run: 1115 s. Its wall time would be 2611 s, not 3558.
    assert!(
        line.contains("this week 5517 s over 9 jobs in 2 runs"),
        "{line}"
    );
    assert!(line.contains("pull requests 4402 s a run"), "{line}");
    assert!(
        line.contains("last week 2067 s over 3 jobs in 1 run"),
        "{line}"
    );

    let unread = bar_with(&dir, &["size", "--weekly"], None);
    assert_eq!(unread.code, Some(0), "{}", unread.stdout);
    assert!(
        unread
            .stdout
            .lines()
            .any(|line| line.starts_with("ci runner occupancy: not read")),
        "{}",
        unread.stdout
    );
    let _ = fs::remove_dir_all(&dir);
}

/// **The weekly number carries the slow-test count the reader printed.** The bar
/// reaches no forge: it prints the last line of the file `scripts/slow-tests
/// --newest-main` wrote, which names the run it counted or says nothing was
/// counted. Without the file the line says it was not read, and a file that holds
/// no line is a refusal and not a zero.
#[test]
fn the_weekly_number_prints_the_slow_test_count_from_the_readers_file() {
    let dir = repo("slow-count");
    for (path, text) in [
        ("size-ratchet.toml", ratchet("")),
        ("crates/jojobot-mcp/served-texts/tools.md", "t".repeat(40)),
        ("CLAUDE.md", "c".repeat(40)),
    ] {
        commit_files(&dir, &[(path, text)]);
    }
    let line_of = |args: &[&str]| {
        let weekly = bar_with(&dir, args, None);
        let line = weekly
            .stdout
            .lines()
            .find(|line| line.starts_with("slow tests"))
            .map(str::to_string);
        (weekly.code, line)
    };

    let counted = dir.join("counted.txt");
    fs::write(
        &counted,
        "75.3s  check  alpha::case\nslow tests over 60 s: 1 (run #700)\n",
    )
    .unwrap();
    let counted = counted.to_str().unwrap().to_string();
    assert_eq!(
        line_of(&["size", "--weekly", "--slow", &counted]),
        (
            Some(0),
            Some("slow tests over 60 s: 1 (run #700)".to_string())
        )
    );

    let none = dir.join("none.txt");
    fs::write(
        &none,
        "slow tests over 60 s: not counted (no successful pull-request run in the last 7 days)\n",
    )
    .unwrap();
    let (code, line) = line_of(&["size", "--weekly", "--slow", none.to_str().unwrap()]);
    assert_eq!(code, Some(0));
    assert!(line.unwrap().contains("not counted"));

    let (code, line) = line_of(&["size", "--weekly"]);
    assert_eq!(code, Some(0));
    assert!(line.unwrap().starts_with("slow tests: not read"));

    let empty = dir.join("empty.txt");
    fs::write(&empty, "").unwrap();
    let (code, _) = line_of(&["size", "--weekly", "--slow", empty.to_str().unwrap()]);
    assert_eq!(code, Some(1));
    let _ = fs::remove_dir_all(&dir);
}
