//! **The one-field benchmark replays its patch on a commit and prints two
//! numbers beside the baseline.** The cases drive the real binary against a real
//! git tree, so they prove the line is printed by the bar and that the replay
//! writes nothing to the tree it reads. Rules 741, 793 and 803.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

mod support;

fn git(dir: &Path, args: &[&str]) -> String {
    let out =
        support::output_fenced(Command::new("git").args(args).current_dir(dir)).expect("run git");
    assert!(out.status.success(), "git {args:?} failed in {dir:?}");
    String::from_utf8_lossy(&out.stdout).to_string()
}

/// A repository holding two files, and the patch that changes both: one line
/// removed and two added in the first, one added in the second.
fn tree(tag: &str) -> PathBuf {
    tree_with(tag, "one\nTWO\nTWO again\nthree\n", "alpha\nbeta\n")
}

/// The same two base files and a patch made from the given new contents.
fn tree_with(tag: &str, new_a: &str, new_b: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(jojobot_bar::scratch::name(&format!(
        "jojobot-bar-benchmark-test-{tag}"
    )));
    fs::create_dir_all(dir.join("crates/jojobot-bar/benchmark")).unwrap();
    git(&dir, &["init", "-q"]);
    git(&dir, &["config", "user.email", "scratch@example.com"]);
    git(&dir, &["config", "user.name", "scratch"]);
    fs::write(dir.join("a.txt"), "one\ntwo\nthree\n").unwrap();
    fs::write(dir.join("b.txt"), "alpha\n").unwrap();
    git(&dir, &["add", "a.txt", "b.txt"]);
    git(&dir, &["commit", "-q", "-m", "base"]);
    fs::write(dir.join("a.txt"), new_a).unwrap();
    fs::write(dir.join("b.txt"), new_b).unwrap();
    let patch = git(&dir, &["diff"]);
    git(&dir, &["checkout", "-q", "--", "a.txt", "b.txt"]);
    fs::write(
        dir.join("crates/jojobot-bar/benchmark/one-field.patch"),
        patch,
    )
    .unwrap();
    fs::write(
        dir.join("crates/jojobot-bar/benchmark/baseline.txt"),
        "files=11\nlines=222\n",
    )
    .unwrap();
    dir
}

fn benchmark(dir: &Path) -> (Option<i32>, String) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_jojobot-bar"));
    command
        .arg("benchmark")
        .current_dir(dir)
        .env("TMPDIR", dir)
        .env("BAR_HISTORY_DIR", dir.join("history"));
    let out = support::output_fenced(&mut command).expect("run bar");
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).to_string(),
    )
}

#[test]
fn the_replay_prints_files_and_diff_lines_beside_the_baseline() {
    let dir = tree("counts");
    let (code, out) = benchmark(&dir);
    assert_eq!(code, Some(0), "{out}");
    assert!(out.contains("2 files, 4 diff lines at head"), "{out}");
    assert!(
        out.contains("deploy-9.2.4: 11 files, 222 diff lines"),
        "{out}"
    );
}

#[test]
fn the_replay_writes_nothing_to_the_tree_it_reads() {
    let dir = tree("untouched");
    let before = git(&dir, &["status", "--porcelain=v1", "--untracked-files=all"]);
    benchmark(&dir);
    let after = git(&dir, &["status", "--porcelain=v1", "--untracked-files=all"]);
    assert_eq!(before, after);
    assert_eq!(
        fs::read_to_string(dir.join("a.txt")).unwrap(),
        "one\ntwo\nthree\n"
    );
}

#[test]
fn a_patch_that_no_longer_applies_is_named_and_the_run_goes_on() {
    let dir = tree("broken");
    fs::write(dir.join("a.txt"), "one\nchanged\nthree\n").unwrap();
    git(&dir, &["add", "a.txt"]);
    git(&dir, &["commit", "-q", "-m", "moved"]);
    let (code, out) = benchmark(&dir);
    assert_eq!(code, Some(0), "{out}");
    assert!(out.contains("did not apply"), "{out}");
    assert!(out.contains("one-field.patch"), "{out}");
}

/// **The printed numbers follow the patch.** A second patch with other counts:
/// one file, two lines removed and one added.
#[test]
fn the_numbers_follow_the_patch_that_is_replayed() {
    let dir = tree_with("other", "one\nTWO\n", "alpha\n");
    let (code, out) = benchmark(&dir);
    assert_eq!(code, Some(0), "{out}");
    assert!(out.contains("1 files, 3 diff lines at head"), "{out}");
}

/// **`--patch` replays another patch at a named commit**, which is how the
/// baseline is read again from its tag.
#[test]
fn a_named_patch_is_replayed_at_a_named_commit() {
    let dir = tree_with("named", "one\nTWO\nthree\nfour\nfive\n", "alpha\n");
    fs::copy(
        dir.join("crates/jojobot-bar/benchmark/one-field.patch"),
        dir.join("named.patch"),
    )
    .unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_jojobot-bar"));
    command
        .args(["benchmark", "HEAD", "--patch", "named.patch"])
        .current_dir(&dir)
        .env("TMPDIR", &dir)
        .env("BAR_HISTORY_DIR", dir.join("history"));
    let out = support::output_fenced(&mut command).expect("run bar");
    let said = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(said.contains("1 files, 4 diff lines at HEAD"), "{said}");
}

/// **A patch counts where no repository holds it.** The Nix sandbox builds from
/// a source copy with no `.git`, so the count cannot ask git for a top of tree.
#[test]
fn a_patch_counts_outside_any_repository() {
    let source = tree("bare");
    let bare = Path::new("/tmp").join(jojobot_bar::scratch::name("jojobot-bar-benchmark-bare"));
    fs::create_dir_all(&bare).unwrap();
    let patch = bare.join("one-field.patch");
    fs::copy(
        source.join("crates/jojobot-bar/benchmark/one-field.patch"),
        &patch,
    )
    .unwrap();
    let counted = jojobot_bar::benchmark::count(&patch);
    let _ = fs::remove_dir_all(&bare);
    assert_eq!(counted.expect("the patch counts").files, 2);
}

/// **The baseline is the count of the patch it was read from**, by the rule the
/// replay uses, so the two numbers beside each other are counted alike.
#[test]
fn the_baseline_is_the_count_of_the_tag_patch() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let counted = jojobot_bar::benchmark::count(&root.join(jojobot_bar::benchmark::TAG_PATCH))
        .expect("the tag patch counts");
    let written = jojobot_bar::benchmark::baseline(
        &fs::read_to_string(root.join(jojobot_bar::benchmark::BASELINE)).expect("the baseline"),
    )
    .expect("the baseline reads");
    assert_eq!(counted, written);
}
