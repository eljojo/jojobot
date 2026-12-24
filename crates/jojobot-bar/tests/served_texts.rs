//! `scripts/served-texts` renders the texts a model reads, at the checkout and at
//! a base, and prints what differs. The repository keeps none of them.
//!
//! The stand-in `cargo` renders the file `words.txt` of the tree it runs in. A
//! tree that says `broken` does not build. A tree that says `silent` runs no
//! test, which `cargo` reports as a success.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

mod support;

const CARGO: &str = r#"#!/bin/sh
grep -q broken words.txt && { echo 'error: could not compile'; exit 101; }
grep -q silent words.txt && exit 0
mkdir -p crates/jojobot-mcp/served-texts
cp words.txt crates/jojobot-mcp/served-texts/tools.md
"#;

fn git(dir: &Path, args: &[&str]) {
    let out = support::output_fenced(
        Command::new("git")
            .args([
                "-c",
                "user.name=marge",
                "-c",
                "user.email=marge@example.invalid",
            ])
            .args(args)
            .current_dir(dir),
    )
    .expect("run git");
    assert!(out.status.success(), "git {args:?}: {out:?}");
}

fn commit(dir: &Path, path: &str, text: &str) {
    let target = dir.join(path);
    fs::create_dir_all(target.parent().unwrap()).unwrap();
    fs::write(target, text).unwrap();
    git(dir, &["add", "-f", path]);
    git(dir, &["commit", "-q", "-m", "scratch"]);
}

/// A repository whose first commit, tagged `base`, says `words`.
fn repo(words: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(jojobot_bar::scratch::name("served-texts"));
    fs::create_dir_all(&dir).unwrap();
    git(&dir, &["init", "-q"]);
    support::write_executable(&dir.join(".git/stand-in-cargo"), CARGO);
    commit(&dir, "words.txt", words);
    git(&dir, &["tag", "base"]);
    dir
}

fn served_texts(dir: &Path, args: &[&str]) -> (bool, String) {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/served-texts");
    let out = support::output_fenced(
        Command::new("python3")
            .arg(script)
            .args(args)
            .current_dir(dir)
            .env("CARGO", dir.join(".git/stand-in-cargo"))
            .env_remove("CARGO_TARGET_DIR"),
    )
    .expect("run the script");
    (
        out.status.success(),
        format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ),
    )
}

#[test]
fn served_texts_a_changed_text_is_named_and_shown_and_the_head_texts_are_kept() {
    let dir = repo("alpha\n");
    commit(&dir, "words.txt", "beta\n");

    let (green, said) = served_texts(&dir, &["changes", "base"]);

    assert!(green, "{said}");
    assert!(said.contains("changed: tools.md"), "{said}");
    assert!(said.contains("\n-alpha\n"), "{said}");
    assert!(said.contains("\n+beta\n"), "{said}");
    assert_eq!(
        fs::read_to_string(dir.join("target/served-texts/head/tools.md")).unwrap(),
        "beta\n"
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn served_texts_the_same_texts_are_reported_as_unchanged() {
    let dir = repo("alpha\n");

    let (green, said) = served_texts(&dir, &["changes", "base"]);

    assert!(green, "{said}");
    assert!(said.contains("no served text changed"), "{said}");
    assert!(!said.contains("changed: "), "{said}");
    fs::remove_dir_all(dir).unwrap();
}

/// A side that cannot be built is red. Texts left by an earlier run do not
/// stand in for it.
#[test]
fn served_texts_a_side_whose_texts_cannot_be_built_is_red() {
    for (base, head, why) in [
        ("alpha\n", "broken\n", "could not compile"),
        ("broken\n", "alpha\n", "could not compile"),
        ("alpha\n", "silent\n", "wrote no text"),
        ("silent\n", "alpha\n", "wrote no text"),
    ] {
        let dir = repo(base);
        commit(&dir, "words.txt", head);
        let stale = dir.join("crates/jojobot-mcp/served-texts/tools.md");
        fs::create_dir_all(stale.parent().unwrap()).unwrap();
        fs::write(stale, "gamma\n").unwrap();

        let (green, said) = served_texts(&dir, &["changes", "base"]);

        assert!(!green, "{base:?} to {head:?}: {said}");
        assert!(said.contains(why), "{base:?} to {head:?}: {said}");
        fs::remove_dir_all(dir).unwrap();
    }
}

/// A base from before the texts left the repository is read from git, not
/// built.
#[test]
fn served_texts_a_base_that_tracks_its_texts_is_read_from_git() {
    let dir = repo("broken\n");
    commit(&dir, "crates/jojobot-mcp/served-texts/tools.md", "alpha\n");
    git(&dir, &["tag", "-f", "base"]);
    git(
        &dir,
        &["rm", "-q", "crates/jojobot-mcp/served-texts/tools.md"],
    );
    commit(&dir, "words.txt", "beta\n");

    let (green, said) = served_texts(&dir, &["changes", "base"]);

    assert!(green, "{said}");
    assert!(said.contains("\n-alpha\n"), "{said}");
    assert!(said.contains("\n+beta\n"), "{said}");
    fs::remove_dir_all(dir).unwrap();
}

/// A branch from before the texts left the repository can bring one back. A
/// tracked text would be read as the base of every later run.
#[test]
fn served_texts_a_checkout_that_tracks_a_text_is_refused() {
    let dir = repo("alpha\n");
    commit(&dir, "crates/jojobot-mcp/served-texts/tools.md", "alpha\n");

    let (green, said) = served_texts(&dir, &["changes", "base"]);

    assert!(!green, "{said}");
    assert!(
        said.contains("crates/jojobot-mcp/served-texts/tools.md"),
        "{said}"
    );
    assert!(!said.contains("no served text changed"), "{said}");
    fs::remove_dir_all(dir).unwrap();
}

/// The weekly number reads the texts of a week-old commit.
#[test]
fn served_texts_render_writes_the_texts_of_a_named_commit() {
    let dir = repo("alpha\n");
    commit(&dir, "words.txt", "beta\n");

    let (green, said) = served_texts(&dir, &["render", "out", "base"]);

    assert!(green, "{said}");
    assert_eq!(
        fs::read_to_string(dir.join("out/tools.md")).unwrap(),
        "alpha\n"
    );
    fs::remove_dir_all(dir).unwrap();
}
