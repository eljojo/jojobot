//! **The unit keeps a checked copy of the store before a new build starts over
//! it.** The module runs `nix/modules/store-copy.sh` before the server, and
//! these cases run that same file over a real Dolt store. The builds are names:
//! the script compares them and runs none of them.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use jojobot_adapters::testing::Scratch;

const SCRIPT: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../nix/modules/store-copy.sh"
);

struct State {
    scratch: Scratch,
}

impl State {
    fn new(name: &str) -> Self {
        Self {
            scratch: Scratch::new(name),
        }
    }

    fn store(&self) -> PathBuf {
        self.scratch.0.join("db")
    }

    /// The finished copies, oldest first.
    fn copies(&self) -> Vec<PathBuf> {
        let Ok(entries) = std::fs::read_dir(self.scratch.0.join("store-copies")) else {
            return Vec::new();
        };
        let mut found: Vec<PathBuf> = entries
            .map(|entry| entry.unwrap().path())
            .filter(|path| !path.file_name().unwrap().to_string_lossy().starts_with('.'))
            .collect();
        found.sort();
        found
    }

    /// The newest copy.
    fn copy(&self) -> PathBuf {
        self.copies().pop().expect("a copy was kept")
    }

    /// A store laid out as the server lays it out, holding one row.
    fn with_a_store(name: &str) -> Self {
        let state = Self::new(name);
        let database = state.store().join("jojobot");
        std::fs::create_dir_all(&database).unwrap();
        std::fs::create_dir_all(state.store().join("dolt-home")).unwrap();
        dolt(
            &state.store(),
            &database,
            &["init", "--name", "jojobot", "--email", "jojobot@localhost"],
        );
        state.sql("create table event_log (word varchar(20) primary key)");
        state.sql("insert into event_log values ('homer')");
        state
    }

    fn sql(&self, query: &str) -> String {
        dolt(
            &self.store(),
            &self.store().join("jojobot"),
            &["sql", "-r", "csv", "-q", query],
        )
    }

    /// What the copy at `store` holds, read from a copy of it so the reading
    /// changes nothing under test.
    fn words(&self, store: &Path) -> String {
        let reading = Scratch::new("reading");
        let at = reading.0.join("db");
        copy_tree(store, &at);
        dolt(
            &at,
            &at.join("jojobot"),
            &[
                "sql",
                "-r",
                "csv",
                "-q",
                "select word from event_log order by word",
            ],
        )
    }

    fn named(&self, store: &Path) -> Option<String> {
        std::fs::read_to_string(store.join("jojobot-build"))
            .ok()
            .map(|name| name.trim().to_owned())
    }

    fn start(&self, build: &str) -> Output {
        self.start_with_path(build, &std::env::var("PATH").unwrap())
    }

    fn start_with_path(&self, build: &str, path: &str) -> Output {
        Command::new("bash")
            .arg(SCRIPT)
            .arg(build)
            .env("STATE_DIRECTORY", &self.scratch.0)
            // The unit has none. The dev shell's redefines `cd`.
            .env_remove("BASH_ENV")
            .env("PATH", path)
            .output()
            .expect("bash runs the script")
    }

    fn started(&self, build: &str) {
        let out = self.start(build);
        assert!(out.status.success(), "{build} may start: {}", said(&out));
    }
}

fn said(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

fn dolt(store: &Path, database: &Path, args: &[&str]) -> String {
    let out = Command::new("dolt")
        .args(args)
        .env("DOLT_ROOT_PATH", store.join("dolt-home"))
        // Its flushing child would write into a directory a case then compares.
        .env("DOLT_DISABLE_EVENT_FLUSH", "1")
        .current_dir(database)
        .output()
        .expect("dolt runs");
    assert!(out.status.success(), "dolt {args:?}: {}", said(&out));
    String::from_utf8(out.stdout).unwrap()
}

fn copy_tree(from: &Path, to: &Path) {
    let done = Command::new("cp")
        .arg("-a")
        .arg(from)
        .arg(to)
        .status()
        .unwrap();
    assert!(done.success(), "copying {from:?} to {to:?}");
}

/// Every file under `at` with its bytes.
fn bytes_under(at: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    fn walk(root: &Path, at: &Path, into: &mut Vec<(PathBuf, Vec<u8>)>) {
        for entry in std::fs::read_dir(at).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(root, &path, into);
            } else {
                let name = path.strip_prefix(root).unwrap().to_path_buf();
                into.push((name, std::fs::read(&path).unwrap()));
            }
        }
    }
    let mut found = Vec::new();
    walk(at, at, &mut found);
    found.sort();
    found
}

#[test]
fn a_new_build_copies_the_store_and_then_names_itself_in_it() {
    let state = State::with_a_store("store-copy-first");

    state.started("alpha");

    assert!(state.words(&state.copy()).contains("homer"));
    assert_eq!(state.named(&state.store()).as_deref(), Some("alpha"));
    assert_eq!(
        state.named(&state.copy()),
        None,
        "the copy is the store as it stood before alpha"
    );
    let name = state
        .copy()
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    assert!(name.ends_with("-unnamed"), "{name}");
}

#[test]
fn a_restart_of_the_same_build_copies_nothing() {
    let state = State::with_a_store("store-copy-restart");
    state.started("alpha");
    state.sql("insert into event_log values ('marge')");
    let kept = state.copies();

    state.started("alpha");

    assert_eq!(kept.len(), 1, "the first start kept a copy");
    assert_eq!(state.copies(), kept);
    assert!(!state.words(&state.copy()).contains("marge"));
}

#[test]
fn a_new_build_that_fails_ten_times_leaves_the_first_copy_untouched() {
    let state = State::with_a_store("store-copy-retries");
    state.started("alpha");
    let first = state.copy();
    let kept = bytes_under(&first);

    // Nine retries: the unit allows ten starts.
    for retry in 1..10 {
        state.sql(&format!("insert into event_log values ('bart-{retry}')"));
        state.started("alpha");
    }

    assert_eq!(state.copies(), vec![first.clone()]);
    assert!(bytes_under(&first) == kept, "a retry wrote over the copy");
}

#[test]
fn the_last_two_copies_are_kept_and_each_names_the_build_it_came_from() {
    let state = State::with_a_store("store-copy-two");
    state.started("/nix/store/alpha-build");
    state.sql("insert into event_log values ('marge')");
    state.started("/nix/store/beta-build");
    state.sql("insert into event_log values ('bart')");
    let second = state.copy();

    state.started("/nix/store/gamma-build");

    let copies = state.copies();
    assert_eq!(copies.len(), 2, "{copies:?}");
    assert_eq!(copies[0], second, "the oldest copy is the one that goes");
    assert!(
        copies[1].to_string_lossy().ends_with("-beta-build"),
        "{copies:?}"
    );
    assert!(state.words(&copies[1]).contains("bart"));
    assert!(!state.words(&copies[0]).contains("bart"));
}

#[test]
fn going_back_without_a_copy_put_back_is_refused_and_then_starts_once_it_is() {
    let state = State::with_a_store("store-copy-back");
    state.started("alpha");
    state.started("beta");
    let from_alpha = state.copy();
    // A second build after beta: the copy from alpha is now the older of two.
    state.started("gamma");
    state.sql("insert into event_log values ('bart')");
    let kept = state.copies();

    let out = state.start("alpha");

    assert!(
        !out.status.success(),
        "alpha started over an upgraded store"
    );
    assert!(
        said(&out).contains(&*from_alpha.to_string_lossy()),
        "{}",
        said(&out)
    );
    assert_eq!(state.copies(), kept);
    assert_eq!(state.named(&state.store()).as_deref(), Some("gamma"));

    std::fs::rename(state.store(), state.scratch.0.join("db.set-aside")).unwrap();
    copy_tree(&from_alpha, &state.store());
    state.started("alpha");
    assert!(!state.sql("select word from event_log").contains("bart"));
}

#[test]
fn going_back_over_a_store_that_was_moved_aside_is_refused() {
    let state = State::with_a_store("store-copy-aside");
    state.started("alpha");
    state.started("beta");
    std::fs::rename(state.store(), state.scratch.0.join("db.set-aside")).unwrap();

    let out = state.start("alpha");

    assert!(!out.status.success(), "alpha started with no store");
}

#[test]
fn a_copy_that_cannot_be_opened_stops_the_build_and_keeps_the_copies() {
    let state = State::with_a_store("store-copy-unreadable");
    state.started("alpha");
    state.started("beta");
    let kept = state.copies();
    // A store whose table is gone answers no query over it.
    state.sql("drop table event_log");

    let out = state.start("gamma");

    assert!(
        !out.status.success(),
        "gamma started over an unchecked copy"
    );
    assert_eq!(kept.len(), 2);
    assert_eq!(state.copies(), kept);
    assert_eq!(state.named(&state.store()).as_deref(), Some("beta"));
}

#[test]
fn no_room_for_the_copy_stops_the_build_and_deletes_no_copy() {
    let state = State::with_a_store("store-copy-room");
    state.started("alpha");
    state.started("beta");
    let kept = state.copies();
    let tools = Scratch::new("store-copy-tools");
    let df = tools.0.join("df");
    std::fs::write(&df, "#!/bin/sh\nprintf 'Avail\\n1\\n'\n").unwrap();
    let done = Command::new("chmod").arg("+x").arg(&df).status().unwrap();
    assert!(done.success());
    let path = format!("{}:{}", tools.0.display(), std::env::var("PATH").unwrap());

    let out = state.start_with_path("gamma", &path);

    assert!(!out.status.success(), "gamma started with no copy");
    assert!(said(&out).contains("no room"), "{}", said(&out));
    assert!(said(&out).contains("has 1 KiB"), "{}", said(&out));
    assert_eq!(kept.len(), 2);
    assert_eq!(state.copies(), kept);
    assert_eq!(state.named(&state.store()).as_deref(), Some("beta"));
}

#[test]
fn a_fresh_state_directory_has_nothing_to_copy() {
    let state = State::new("store-copy-fresh");

    state.started("alpha");

    assert!(state.copies().is_empty());
    assert_eq!(state.named(&state.store()).as_deref(), Some("alpha"));
}

#[test]
fn the_copy_carries_no_note_of_a_running_server() {
    let state = State::with_a_store("store-copy-note");
    let note = Path::new("jojobot/.dolt/sql-server.info");
    std::fs::write(state.store().join(note), "1:1:alpha").unwrap();

    state.started("alpha");

    assert!(state.copy().join("jojobot").is_dir(), "there is a copy");
    assert!(!state.copy().join(note).exists());
}
