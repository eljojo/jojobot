//! **`bar look-alikes` turns red on a new struct that looks like one already
//! there.** These cases drive the real binary against a real git tree, so they
//! prove the exit code and the words, not only the comparison.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

mod support;

/// A repository of its own, so `git ls-files` reads the scratch tree.
fn repo(tag: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = std::env::temp_dir().join(jojobot_bar::scratch::name(&format!(
        "jojobot-bar-look-alike-{tag}"
    )));
    fs::create_dir_all(&dir).expect("create scratch dir");
    let git = |args: &[&str]| {
        let out = support::output_fenced(Command::new("git").args(args).current_dir(&dir))
            .expect("run git");
        assert!(out.status.success(), "git {args:?} failed in {dir:?}");
    };
    git(&["init", "-q"]);
    for (path, text) in files {
        let path = dir.join(path);
        fs::create_dir_all(path.parent().expect("a parent")).unwrap();
        fs::write(path, text).unwrap();
    }
    git(&["add", "-A"]);
    dir
}

fn run(dir: &Path) -> (Option<i32>, String) {
    let out = support::output_fenced(
        Command::new(env!("CARGO_BIN_EXE_jojobot-bar"))
            .arg("look-alikes")
            .current_dir(dir),
    )
    .expect("run bar");
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    (out.status.code(), text)
}

const ONE: &str = "crates/alpha/src/lib.rs";
const TWO: &str = "crates/beta/src/lib.rs";
const LIST: &str = "look-alike-structs.txt";

const ALPHA: &str = "pub struct Alpha { pub a: u8, pub b: u8, pub c: u8, pub d: u8 }\n";
const BETA: &str = "pub struct Beta { a: u8, b: u8, c: u8, d: u8, e: u8 }\n";

#[test]
fn look_alike_new_pair_is_red_and_names_both_structs() {
    let dir = repo("new", &[(ONE, ALPHA), (TWO, BETA)]);
    let (code, said) = run(&dir);
    assert_eq!(code, Some(1), "{said}");
    for needle in ["Alpha + Beta", ONE, TWO, "replaced:"] {
        assert!(said.contains(needle), "{needle} is not in: {said}");
    }
}

#[test]
fn look_alike_listed_pair_is_green_whatever_its_reason() {
    for reason in ["held", "switches", "answer", "saved", "replaced"] {
        let list = format!("# a comment\n\n{reason}: Alpha + Beta\n");
        let dir = repo(reason, &[(ONE, ALPHA), (TWO, BETA), (LIST, &list)]);
        let (code, said) = run(&dir);
        assert_eq!(code, Some(0), "{reason}: {said}");
    }
}

#[test]
fn look_alike_line_with_no_known_reason_is_red() {
    for (tag, line) in [
        ("bare", "Alpha + Beta\n"),
        ("other", "because: Alpha + Beta\n"),
    ] {
        let dir = repo(tag, &[(ONE, ALPHA), (TWO, BETA), (LIST, line)]);
        let (code, said) = run(&dir);
        assert_eq!(code, Some(1), "{tag}: {said}");
        assert!(said.contains(line.trim()), "{said}");
    }
}

#[test]
fn look_alike_one_line_covers_one_pair() {
    let third = "pub struct Beta { a: u8, b: u8, c: u8, d: u8, f: u8 }\n";
    let dir = repo(
        "count",
        &[
            (ONE, ALPHA),
            (TWO, BETA),
            ("crates/beta/src/other.rs", third),
            (LIST, "held: Alpha + Beta\nheld: Beta + Beta\n"),
        ],
    );
    let (code, said) = run(&dir);
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("Alpha + Beta"), "{said}");
}

#[test]
fn look_alike_line_that_names_no_pair_is_red() {
    for (tag, files) in [
        ("gone", vec![(ONE, ALPHA), (LIST, "held: Alpha + Gamma\n")]),
        (
            "one-too-many",
            vec![
                (ONE, ALPHA),
                (TWO, BETA),
                (LIST, "held: Alpha + Beta\nreplaced: Alpha + Beta\n"),
            ],
        ),
    ] {
        let dir = repo(tag, &files);
        let (code, said) = run(&dir);
        assert_eq!(code, Some(1), "{tag}: {said}");
        assert!(said.contains("gone: Alpha + "), "{tag}: {said}");
    }
}

#[test]
fn look_alike_needs_four_names_and_half_of_the_smaller_struct() {
    let three = "struct Beta { a: u8, b: u8, c: u8, x: u8 }\n";
    let wide = "struct Alpha { a: u8, b: u8, c: u8, d: u8, e: u8, f: u8, g: u8, h: u8, i: u8 }\n";
    let other = "struct Beta { a: u8, b: u8, c: u8, d: u8, j: u8, k: u8, l: u8, m: u8, n: u8 }\n";
    for (tag, one, two) in [("three", ALPHA, three), ("under-half", wide, other)] {
        let dir = repo(tag, &[(ONE, one), (TWO, two)]);
        let (code, said) = run(&dir);
        assert_eq!(code, Some(0), "{tag}: {said}");
    }
}

#[test]
fn look_alike_test_code_and_tools_are_not_read() {
    let gated = format!(
        "#[cfg(test)]\nmod tests {{ {BETA} }}\n\
         #[cfg(any(test, feature = \"testing\"))]\npub mod harness;\n\
         #[cfg(feature = \"testing\")]\nmod faults;\n\
         #[tokio::test]\nasync fn gamma() {{ {BETA} }}\n\
         // {BETA}\n\
         const TEXT: &str = \"struct Gamma {{ a: u8, b: u8, c: u8, d: u8 }}\";\n"
    );
    let dir = repo(
        "tests",
        &[
            (ONE, ALPHA),
            (TWO, &gated),
            ("crates/beta/src/harness.rs", BETA),
            ("crates/beta/src/faults/inner.rs", BETA),
            ("crates/beta/src/testing.rs", BETA),
            ("crates/beta/src/testing/rows.rs", BETA),
            ("crates/beta/src/alpha_tests.rs", BETA),
            ("crates/beta/tests/story.rs", BETA),
            ("crates/jojobot-bar/src/lib.rs", BETA),
            ("crates/jojobot-exercise/src/lib.rs", BETA),
            ("crates/jojobot-roster/src/lib.rs", BETA),
        ],
    );
    let (code, said) = run(&dir);
    assert_eq!(code, Some(0), "{said}");
}

#[test]
fn look_alike_file_that_does_not_parse_is_red() {
    let dir = repo("broken", &[(ONE, "struct Alpha {")]);
    let (code, said) = run(&dir);
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains(ONE), "{said}");
}

/// Run `bar <verb>` over a `cargo` that passes every phase, so the exit code is
/// the look-alike phase's.
fn run_bar(dir: &Path, verb: &str) -> (Option<i32>, String) {
    let cargo = dir.join("cargo");
    let script = r#"#!/bin/sh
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
    support::write_loop_cargo(&cargo, script);
    let out = support::output_fenced(
        Command::new(env!("CARGO_BIN_EXE_jojobot-bar"))
            .arg(verb)
            .current_dir(dir)
            .env("TMPDIR", dir)
            .env("CARGO", &cargo)
            .env("BAR_HISTORY_DIR", dir.join("history"))
            .env_remove("SIZE_BASE")
            .env_remove("BAR_RELEASE")
            .env_remove("GITHUB_ACTIONS")
            .env_remove("GITHUB_BASE_REF"),
    )
    .expect("run bar");
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    (out.status.code(), text)
}

#[test]
fn look_alike_is_a_phase_of_check_and_report() {
    for verb in ["check", "report"] {
        let dir = repo(
            &format!("phase-{verb}"),
            &[
                (ONE, ALPHA),
                (TWO, BETA),
                ("size-ratchet.toml", "cap = 5000\n"),
            ],
        );
        let (code, said) = run_bar(&dir, verb);
        assert_eq!(code, Some(1), "{verb}: {said}");
        assert!(said.contains("Alpha + Beta"), "{verb}: {said}");

        fs::write(dir.join(LIST), "held: Alpha + Beta\n").unwrap();
        let (code, said) = run_bar(&dir, verb);
        assert_eq!(code, Some(0), "{verb}: {said}");
        assert!(
            said.lines().any(|line| line.starts_with("look-alikes:")),
            "{verb}: {said}"
        );
    }
}

#[test]
fn look_alike_enum_variant_is_read_as_a_struct() {
    let variant = "pub enum Event { Made { a: u8, b: u8, c: u8, d: u8 }, Gone }\n";
    let dir = repo("variant", &[(ONE, ALPHA), (TWO, variant)]);
    let (code, said) = run(&dir);
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("Alpha + Event::Made"), "{said}");

    fs::write(dir.join(LIST), "answer: Alpha + Event::Made\n").unwrap();
    let (code, said) = run(&dir);
    assert_eq!(code, Some(0), "{said}");
}

#[test]
fn look_alike_unrelated_is_a_reason() {
    let list = "unrelated: Alpha + Beta\n";
    let dir = repo("unrelated", &[(ONE, ALPHA), (TWO, BETA), (LIST, list)]);
    let (code, said) = run(&dir);
    assert_eq!(code, Some(0), "{said}");
}

/// `held` is for the pairs of the first list. A line that the base list does not
/// hold names one of the other reasons.
#[test]
fn look_alike_new_line_cannot_be_held() {
    let dir = repo(
        "held",
        &[
            (ONE, ALPHA),
            (TWO, BETA),
            (LIST, "# empty\n"),
            ("size-ratchet.toml", "cap = 5000\n"),
        ],
    );
    let git = |args: &[&str]| {
        let out = support::output_fenced(Command::new("git").args(args).current_dir(&dir))
            .expect("run git");
        assert!(out.status.success(), "git {args:?} failed in {dir:?}");
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    git(&[
        "-c",
        "user.email=scratch@example.com",
        "-c",
        "user.name=scratch",
        "commit",
        "-q",
        "-m",
        "base",
    ]);
    let base = git(&["rev-parse", "HEAD"]);
    let bar = |list: &str| {
        fs::write(dir.join(LIST), list).unwrap();
        let out = support::output_fenced(
            Command::new(env!("CARGO_BIN_EXE_jojobot-bar"))
                .arg("look-alikes")
                .current_dir(&dir)
                .env("SIZE_BASE", &base)
                .env_remove("GITHUB_ACTIONS")
                .env_remove("GITHUB_BASE_REF"),
        )
        .expect("run bar");
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        (out.status.code(), text)
    };

    let (code, said) = bar("held: Alpha + Beta\n");
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("held: Alpha + Beta"), "{said}");

    let (code, said) = bar("answer: Alpha + Beta\n");
    assert_eq!(code, Some(0), "{said}");
}

/// Below the root the list of files is empty, and nothing is not a pass.
#[test]
fn look_alike_run_below_the_root_is_red() {
    let dir = repo("below", &[(ONE, ALPHA), (TWO, BETA)]);
    let (code, said) = run(&dir.join("crates"));
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("root"), "{said}");
}
