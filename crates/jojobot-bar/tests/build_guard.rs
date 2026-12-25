//! **The build guard refuses a target dir that is not the line's own, and
//! cleans up after a build that was killed partway.** A stub stands in for
//! cargo: it only reports a target directory, so no real cache is corrupted.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

mod support;

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(jojobot_bar::scratch::name(&format!(
        "jojobot-bar-guard-{tag}"
    )));
    fs::create_dir_all(&dir).expect("scratch dir");
    dir
}

/// A unit directory of the incremental cache with one file in it.
fn unit(target: &Path, name: &str) -> PathBuf {
    let dir = target.join("debug/incremental").join(name).join("session");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("data"), name).unwrap();
    dir.parent().unwrap().to_path_buf()
}

/// Run the guard over `command` from a copy of the script inside a checkout
/// named `checkout`. The stub cargo reports `reported` as the target directory.
/// The run is not a forge runner's: the marker is removed whatever CI runs this.
fn guard(root: &Path, reported: &Path, checkout: &str, command: &str) -> Output {
    guard_as(root, reported, checkout, command, None)
}

/// As `guard`, with `GITHUB_ACTIONS` set to `runner` when it is given.
fn guard_as(
    root: &Path,
    reported: &Path,
    checkout: &str,
    command: &str,
    runner: Option<&str>,
) -> Output {
    let mut run = guard_command(root, reported, checkout, command);
    if let Some(value) = runner {
        run.env("GITHUB_ACTIONS", value);
    }
    support::output_fenced(&mut run).expect("the guard runs")
}

/// The guard's command line, not yet started, for a case that signals it.
fn guard_command(root: &Path, reported: &Path, checkout: &str, command: &str) -> Command {
    guard_argv(root, reported, checkout, &["sh", "-c", command])
}

/// As `guard_command`, over a command line of the case's own.
fn guard_argv(root: &Path, reported: &Path, checkout: &str, argv: &[&str]) -> Command {
    let script = root
        .join("checkouts")
        .join(checkout)
        .join("scripts/build-guard");
    fs::create_dir_all(script.parent().unwrap()).unwrap();
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/build-guard"),
        &script,
    )
    .unwrap();
    let cargo = root.join("cargo");
    support::write_executable(
        &cargo,
        &format!(
            "#!/bin/sh\necho '{{\"target_directory\":\"{}\"}}'\n",
            reported.display()
        ),
    );
    let mut run = Command::new("python3");
    run.arg(&script)
        .args(argv)
        .env("CARGO", &cargo)
        .env("BUILD_GUARD_SLOT_DIR", root.join("slots"))
        .env_remove("GITHUB_ACTIONS");
    run
}

fn said(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

/// **A target dir that is shared or another line's refuses before the command
/// starts**, and a dir named after the checkout, or the checkout's own `target`,
/// runs it. The checkout is the only source: no environment variable is read.
#[test]
fn a_target_dir_that_is_not_the_lines_own_refuses_before_the_command_starts() {
    let root = scratch("own");
    let (own, other) = (root.join("own"), root.join("other"));
    let started = root.join("started");
    let command = format!("touch {}", started.display());
    for (reported, checkout) in [(&root, "own"), (&other, "own"), (&own, "other")] {
        let out = guard(&root, reported, checkout, &command);
        assert_eq!(out.status.code(), Some(2), "{}", said(&out));
        assert!(said(&out).contains("expected"), "{}", said(&out));
        assert!(!started.exists(), "the command started: {}", said(&out));
    }
    let local = root.join("checkouts/own/target");
    for reported in [&own, &local] {
        let _ = fs::remove_file(&started);
        let out = guard(&root, reported, "own", &command);
        assert_eq!(out.status.code(), Some(0), "{}", said(&out));
        assert!(started.exists());
    }
    let _ = fs::remove_dir_all(root);
}

/// The name a line host gives the target dir of the checkout at `checkout`: the
/// dir's name and the first 8 hex digits of `printf %s "$path" | sha256sum`,
/// computed with the tool the host's shell hook runs.
fn host_key(checkout: &Path) -> String {
    let path = checkout.canonicalize().expect("the checkout exists");
    let out = Command::new("sh")
        .args(["-c", "printf %s \"$1\" | sha256sum", "sh"])
        .arg(&path)
        .output()
        .expect("sha256sum runs");
    assert!(out.status.success(), "{}", said(&out));
    let hash = String::from_utf8(out.stdout).expect("hex");
    format!(
        "{}-{}",
        path.file_name().unwrap().to_str().unwrap(),
        &hash[..8]
    )
}

/// **A line host keys a checkout's target dir by its name and a hash of its
/// path**, and that dir runs the command. A hash of another path, such as a
/// second checkout of the same name, and this hash under another name refuse.
#[test]
fn a_target_dir_keyed_by_the_checkouts_path_runs_and_another_checkouts_key_refuses() {
    let root = scratch("keyed");
    let started = root.join("started");
    let command = format!("touch {}", started.display());
    for checkout in ["own", "twin/own"] {
        fs::create_dir_all(root.join("checkouts").join(checkout)).unwrap();
    }
    let mine = host_key(&root.join("checkouts/own"));
    let twins = host_key(&root.join("checkouts/twin/own"));
    let renamed = mine.replacen("own-", "other-", 1);
    for foreign in [&twins, &renamed] {
        let out = guard(&root, &root.join(foreign), "own", &command);
        assert_eq!(out.status.code(), Some(2), "{foreign}: {}", said(&out));
        assert!(!started.exists(), "the command started: {}", said(&out));
    }
    let out = guard(&root, &root.join(&mine), "own", &command);
    assert_eq!(out.status.code(), Some(0), "{mine}: {}", said(&out));
    assert!(started.exists());
    let _ = fs::remove_dir_all(root);
}

/// **A forge runner's job owns the target dir its runner sets**, a shared one
/// named after neither the checkout nor a line. The same dir refuses off a runner,
/// and for any value of `GITHUB_ACTIONS` but `true`.
#[test]
fn a_forge_runners_shared_target_dir_runs_the_command_and_a_line_s_does_not() {
    let root = scratch("runner");
    let shared = root.join("cargo-target");
    let started = root.join("started");
    let command = format!("touch {}", started.display());
    for runner in [None, Some("false"), Some("")] {
        let out = guard_as(&root, &shared, "hostexecutor", &command, runner);
        assert_eq!(out.status.code(), Some(2), "{}", said(&out));
        assert!(!started.exists(), "the command started: {}", said(&out));
    }
    let out = guard_as(&root, &shared, "hostexecutor", &command, Some("true"));
    assert_eq!(out.status.code(), Some(0), "{}", said(&out));
    assert!(started.exists());
    let _ = fs::remove_dir_all(root);
}

/// **A build killed partway leaves a marker, and the next run removes exactly
/// the units the dead run changed or created**: an untouched unit and another
/// line's cache stay.
#[test]
fn a_killed_build_is_cleaned_of_the_units_it_touched_and_nothing_else() {
    let root = scratch("killed");
    let own = root.join("own");
    let other_line = unit(&root.join("other"), "theirs");
    let untouched = unit(&own, "untouched");
    let touched = unit(&own, "touched");
    // The command changes a file of one existing unit, creates a unit, and
    // kills the guard (its parent) the way a timeout's SIGKILL would.
    let command = format!(
        "echo more > {t}/session/data; touch -d @1 {t}/session/data; mkdir -p {n}/session; \
         echo x > {n}/session/data; kill -9 $PPID; sleep 1",
        t = touched.display(),
        n = own.join("debug/incremental/created").display()
    );
    let out = guard(&root, &own, "own", &command);
    assert_ne!(out.status.code(), Some(0), "the guard was killed");
    assert!(own.join(".build-guard.json").exists(), "no marker left");

    let out = guard(&root, &own, "own", "true");
    assert_eq!(out.status.code(), Some(0), "{}", said(&out));
    assert!(!touched.exists(), "the changed unit stayed");
    assert!(!own.join("debug/incremental/created").exists());
    assert!(untouched.exists(), "an untouched unit was removed");
    assert!(other_line.exists(), "another line's cache was touched");
    assert!(!own.join(".build-guard.json").exists(), "the marker stayed");
    let _ = fs::remove_dir_all(root);
}

/// **A build that ends by itself removes nothing**, whatever it changed.
#[test]
fn a_build_that_ends_by_itself_removes_nothing() {
    let root = scratch("clean");
    let own = root.join("own");
    let touched = unit(&own, "touched");
    let command = format!("echo more > {}/session/data", touched.display());
    for _ in 0..2 {
        let out = guard(&root, &own, "own", &command);
        assert_eq!(out.status.code(), Some(0), "{}", said(&out));
        assert!(touched.exists(), "a clean run removed a unit");
        assert!(!own.join(".build-guard.json").exists());
    }
    let _ = fs::remove_dir_all(root);
}

/// **Cleanup is refused, and nothing is removed or started**, when a unit is a
/// symlink out of the cache or the run that left the marker is still alive.
#[test]
fn cleanup_is_refused_for_a_symlink_out_of_the_cache_and_for_a_live_owner() {
    let root = scratch("refused");
    let own = root.join("own");
    let marker = own.join(".build-guard.json");
    unit(&own, "touched");
    let started = root.join("started");
    let command = format!("kill -9 $PPID; sleep 1; touch {}", started.display());
    guard(&root, &own, "own", &command);
    assert!(marker.exists(), "no marker left");

    let kept = root.join("outside");
    fs::create_dir_all(&kept).unwrap();
    fs::write(kept.join("file"), "keep").unwrap();
    std::os::unix::fs::symlink(&kept, own.join("debug/incremental/escape")).unwrap();
    let out = guard(&root, &own, "own", "true");
    assert_eq!(out.status.code(), Some(2), "{}", said(&out));
    assert!(said(&out).contains("escape"), "{}", said(&out));
    assert!(kept.join("file").exists());
    assert!(marker.exists(), "a refused cleanup dropped the marker");
    fs::remove_file(own.join("debug/incremental/escape")).unwrap();

    let mut state: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&marker).unwrap()).unwrap();
    state["pid"] = std::process::id().into();
    fs::write(&marker, state.to_string()).unwrap();
    let after = root.join("after");
    let out = guard(&root, &own, "own", &format!("touch {}", after.display()));
    assert_eq!(out.status.code(), Some(2), "{}", said(&out));
    assert!(
        said(&out).contains(&format!("pid {}", std::process::id())),
        "{}",
        said(&out)
    );
    assert!(!after.exists(), "the command started beside a live owner");
    let _ = fs::remove_dir_all(root);
}

/// **A symlinked incremental root leads out of the owned target**, so cleanup is
/// refused and another line's cache is left whole, even though every unit under
/// the link resolves inside the link's own target.
#[test]
fn an_incremental_root_that_leads_out_of_the_target_is_never_cleaned() {
    let root = scratch("root-link");
    let own = root.join("own");
    unit(&own, "touched");
    let started = root.join("started");
    guard(&root, &own, "own", "kill -9 $PPID; sleep 1");
    assert!(own.join(".build-guard.json").exists(), "no marker left");

    let theirs = unit(&root.join("other"), "theirs");
    fs::remove_dir_all(own.join("debug/incremental")).unwrap();
    std::os::unix::fs::symlink(
        root.join("other/debug/incremental"),
        own.join("debug/incremental"),
    )
    .unwrap();
    let out = guard(&root, &own, "own", &format!("touch {}", started.display()));
    assert_eq!(out.status.code(), Some(2), "{}", said(&out));
    assert!(theirs.exists(), "another line's unit was removed");
    assert!(!started.exists(), "the command started");
    let _ = fs::remove_dir_all(root);
}

/// **The dead run's whole process group is reaped before anything is measured**,
/// even when its leader has exited and a descendant still writes units.
#[test]
fn a_descendant_of_a_dead_run_is_reaped_before_the_units_are_measured() {
    let root = scratch("reap");
    let own = root.join("own");
    let kept = unit(&own, "kept");
    let pidfile = root.join("writer.pid");
    let units = own.join("debug/incremental");
    // The leader starts a writer in its group, kills the guard and exits.
    let command = format!(
        "(i=0; while :; do mkdir -p {u}/late-$i/s; i=$((i+1)); sleep 0.005; done) </dev/null >/dev/null 2>&1 & \
         echo $! > {p}; sleep 0.3; kill -9 $PPID",
        u = units.display(),
        p = pidfile.display()
    );
    guard(&root, &own, "own", &command);
    let writer = fs::read_to_string(&pidfile).unwrap().trim().to_string();
    let alive = |pid: &str| {
        Command::new("kill")
            .args(["-0", pid])
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    };
    assert!(alive(&writer), "the writer ended with its leader");

    let out = guard(&root, &own, "own", "true");
    assert_eq!(out.status.code(), Some(0), "{}", said(&out));
    assert!(!alive(&writer), "the writer outlived the recovery");
    let late: Vec<String> = fs::read_dir(&units)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("late-"))
        .collect();
    assert!(late.is_empty(), "units the writer made were left: {late:?}");
    assert!(kept.exists());
    let _ = fs::remove_dir_all(root);
}

/// **The command does not start until the marker is on disk.** A marker that
/// cannot be written stops the run before anything compiles.
#[test]
fn a_command_does_not_start_when_the_marker_cannot_be_written() {
    let root = scratch("handshake");
    let own = root.join("own");
    fs::create_dir_all(&own).unwrap();
    // A dangling link: the marker is absent, and writing it fails.
    std::os::unix::fs::symlink(
        root.join("no/such/dir/marker"),
        own.join(".build-guard.json"),
    )
    .unwrap();
    let started = root.join("started");
    let out = guard(&root, &own, "own", &format!("touch {}", started.display()));
    assert_ne!(out.status.code(), Some(0), "{}", said(&out));
    // The child may be released a moment after the guard decides; give it time.
    std::thread::sleep(std::time::Duration::from_millis(500));
    assert!(!started.exists(), "the command started without a marker");
    let _ = fs::remove_dir_all(root);
}

/// **A command that a signal ends leaves the marker**, the guard still alive:
/// the build was interrupted, so the next run cleans what it touched.
#[test]
fn a_command_ended_by_a_signal_leaves_the_marker_and_the_next_run_cleans_up() {
    let root = scratch("signal");
    let own = root.join("own");
    let untouched = unit(&own, "untouched");
    let touched = unit(&own, "touched");
    let command = format!(
        "echo more > {t}/session/data; touch -d @1 {t}/session/data; kill -9 $$",
        t = touched.display()
    );
    let out = guard(&root, &own, "own", &command);
    assert_eq!(out.status.code(), Some(137), "{}", said(&out));
    assert!(
        own.join(".build-guard.json").exists(),
        "the marker was dropped"
    );

    let out = guard(&root, &own, "own", "true");
    assert_eq!(out.status.code(), Some(0), "{}", said(&out));
    assert!(!touched.exists(), "the interrupted unit stayed");
    assert!(untouched.exists());
    let _ = fs::remove_dir_all(root);
}

/// **Both local loops run through the guard**, ahead of the first cargo run.
#[test]
fn make_dev_and_make_narrow_run_through_the_guard() {
    let makefile =
        fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Makefile")).unwrap();
    assert!(makefile.contains("BUILD_GUARD ?= python3 scripts/build-guard"));
    for target in ["dev", "narrow"] {
        assert!(
            makefile.contains(&format!(
                "$(BUILD_GUARD) python3 scripts/build-metrics run {target} --"
            )),
            "make {target} does not run through the build guard"
        );
    }
}

/// Run `inner` as the build under the guard and the metrics wrapper, the way
/// the Makefile chains them. A stub `curl` takes the samples, so the local push
/// needs no network; `metrics_on` sets the opt-in URL and unset leaves it out.
fn metered(root: &Path, own: &Path, inner: &str, metrics_on: bool) -> Output {
    support::write_executable(&root.join("curl"), "#!/bin/sh\ncat > /dev/null\n");
    let metrics = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/build-metrics");
    let opt_in = if metrics_on {
        "export JOJOBOT_DEV_METRICS_URL=http://metrics.invalid/import"
    } else {
        "unset JOJOBOT_DEV_METRICS_URL"
    };
    let command = format!(
        "cd {root} && PATH={root}:$PATH && export PATH && {opt_in} && \
         exec python3 {metrics} run narrow -- sh -c '{inner}'",
        root = root.display(),
        metrics = metrics.display(),
    );
    guard(root, own, "own", &command)
}

/// **A build killed by a signal leaves the marker whether or not build metrics
/// are on.** The metrics wrapper reports the child's end as it was, so the guard,
/// which alone decides that a build was interrupted, sees the signal. The same
/// kill with metrics unset is the control, and a build that fails by itself
/// beside it removes the marker, so a marker that stays is not a marker that
/// never goes.
#[test]
fn a_killed_build_leaves_the_marker_with_build_metrics_on_and_off() {
    for metrics_on in [true, false] {
        let root = scratch(if metrics_on {
            "metered-kill"
        } else {
            "bare-kill"
        });
        let own = root.join("own");
        unit(&own, "touched");
        let out = metered(&root, &own, "kill -9 $$", metrics_on);
        assert_eq!(out.status.code(), Some(137), "{}", said(&out));
        assert!(
            own.join(".build-guard.json").exists(),
            "the marker was dropped with metrics_on={metrics_on}"
        );
        let _ = fs::remove_dir_all(root);
    }

    let root = scratch("metered-fail");
    let own = root.join("own");
    unit(&own, "touched");
    let out = metered(&root, &own, "exit 1", true);
    assert_eq!(out.status.code(), Some(1), "{}", said(&out));
    assert!(
        !own.join(".build-guard.json").exists(),
        "a build that failed by itself kept the marker"
    );
    let _ = fs::remove_dir_all(root);
}

/// **The signal handlers are installed before the command is released.** The
/// command waits on a pipe until the guard writes to it, so a TERM that comes
/// before the write is harmless only when the handler is already there: the guard
/// would otherwise die by the default action and leave the released command
/// running. The order is pinned by the position of the two statements.
#[test]
fn the_guard_installs_its_handlers_before_it_releases_the_command() {
    let script =
        fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/build-guard"))
            .unwrap();
    let handlers = script
        .find("signal.signal(number, forward)")
        .expect("the handlers are installed");
    let release = script
        .find("os.write(release, b\"go\\n\")")
        .expect("the command is released");
    assert!(
        handlers < release,
        "the handlers are installed after the command is released"
    );
}

fn is_running(pid: &str) -> bool {
    Command::new("kill")
        .args(["-0", pid])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// **A guard ended by TERM or INT ends the whole tree of its command.** `timeout`
/// signals only the process it started, and the command runs in a session of its
/// own, so without a forward its grandchildren keep running. The command starts a
/// grandchild that sleeps. After the signal the guard has exited with the code of
/// the signal, no process of the tree is left, and the marker stays so that the
/// next run cleans the units the cut-short build touched. A tree that ignores
/// TERM is killed after the grace, so the guard never waits for it without end.
#[test]
fn a_guard_ended_by_a_signal_ends_the_tree_of_its_command() {
    // The third case is a tree that ignores TERM: the guard has to kill it.
    for (at, (name, number, prelude)) in [
        ("TERM", 15, ""),
        ("INT", 2, ""),
        ("TERM", 15, "trap '' TERM; "),
    ]
    .into_iter()
    .enumerate()
    {
        let root = scratch(&format!("tree-{name}-{at}"));
        let own = root.join("own");
        unit(&own, "touched");
        let pidfile = root.join("sleeper.pid");
        let command = format!(
            "{prelude}(sleep 300 </dev/null >/dev/null 2>&1 & echo $! > {p}; wait) & wait",
            p = pidfile.display()
        );
        let mut run = guard_command(&root, &own, "own", &command);
        run.stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        let mut guard = support::fenced_spawn(&mut run).expect("the guard starts");
        let mut waited = 0;
        while fs::read_to_string(&pidfile).map_or(true, |text| text.trim().is_empty()) {
            assert!(waited < 400, "the command never started its grandchild");
            std::thread::sleep(std::time::Duration::from_millis(25));
            waited += 1;
        }
        let sleeper = fs::read_to_string(&pidfile).unwrap().trim().to_string();
        assert!(
            is_running(&sleeper),
            "the grandchild runs before the signal"
        );

        Command::new("kill")
            .args([&format!("-{name}"), &guard.id().to_string()])
            .status()
            .expect("the signal is sent");
        let mut ended = None;
        for _ in 0..400 {
            if let Some(status) = guard.try_wait().unwrap() {
                ended = Some(status);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        let mut survived = true;
        for _ in 0..200 {
            if !is_running(&sleeper) {
                survived = false;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        // Whatever the guard did, no sleeper outlives this case.
        let _ = Command::new("kill").args(["-KILL", &sleeper]).status();
        let _ = guard.kill();
        let ended = ended.expect("the guard ended after the signal");
        assert!(!survived, "the grandchild outlived a {name} to the guard");
        assert_eq!(
            ended.code(),
            Some(128 + number),
            "{name}: how the guard ended"
        );
        assert!(
            own.join(".build-guard.json").exists(),
            "the marker went with a build that was cut short"
        );
        let _ = fs::remove_dir_all(root);
    }
}

/// A guard that holds its command until `root/release-<name>` exists, and
/// writes `root/in-<name>` once the command runs. `slots` is the slot count.
fn slot_guard(root: &Path, name: &str, slots: &str) -> std::process::Child {
    let command = format!(
        "touch {r}/in-{name}; while [ ! -e {r}/release-{name} ]; do sleep 0.05; done",
        r = root.display()
    );
    // Each guard has a root and a target dir of its own, so only the slots are shared.
    let own_root = root.join(name);
    let mut run = guard_command(&own_root, &own_root.join("own"), "own", &command);
    run.env("BUILD_GUARD_SLOTS", slots)
        .env("BUILD_GUARD_SLOT_DIR", root.join("slots"))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    support::fenced_spawn(&mut run).expect("the guard starts")
}

fn appears(path: &Path) -> bool {
    // Generous: the whole binary runs many guards at once on a loaded host.
    for _ in 0..800 {
        if path.exists() {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    false
}

/// **Only as many guarded commands run at once as there are slots.** Three
/// guards share two slots: the third command starts only after one of the first
/// two ends.
#[test]
fn a_third_guarded_command_waits_for_one_of_two_slots() {
    let root = scratch("slots");
    let mut guards: Vec<_> = ["a", "b"]
        .iter()
        .map(|name| slot_guard(&root, name, "2"))
        .collect();
    assert!(appears(&root.join("in-a")) && appears(&root.join("in-b")));
    guards.push(slot_guard(&root, "c", "2"));
    std::thread::sleep(std::time::Duration::from_millis(1000));
    assert!(
        !root.join("in-c").exists(),
        "a third command ran with two slots held"
    );
    fs::write(root.join("release-a"), "").unwrap();
    assert!(
        appears(&root.join("in-c")),
        "the third command never got a slot"
    );
    for name in ["b", "c"] {
        fs::write(root.join(format!("release-{name}")), "").unwrap();
    }
    for guard in &mut guards {
        assert_eq!(guard.wait().unwrap().code(), Some(0));
    }
    let _ = fs::remove_dir_all(root);
}

/// **The slot belongs to the command, not the guard.** A guard killed with
/// SIGKILL while its command still runs keeps the slot: a waiter runs only after
/// the command exits, and then without anyone cleaning up.
#[test]
fn a_slot_stays_held_until_the_command_of_a_killed_guard_exits() {
    let root = scratch("slotkill");
    let mut holder = slot_guard(&root, "a", "1");
    assert!(appears(&root.join("in-a")));
    let mut waiter = slot_guard(&root, "b", "1");
    holder.kill().unwrap();
    holder.wait().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1000));
    assert!(
        !root.join("in-b").exists(),
        "the waiter ran while the killed guard's command still ran"
    );
    fs::write(root.join("release-a"), "").unwrap();
    assert!(
        appears(&root.join("in-b")),
        "the waiter never got the slot after the command exited"
    );
    fs::write(root.join("release-b"), "").unwrap();
    waiter.wait().unwrap();
    let _ = fs::remove_dir_all(root);
}

/// **A daemon the command leaves behind does not hold the slot.** The command
/// starts a detached long-lived child and exits; the slot is free when the
/// command's leader is gone, so a waiter runs while the daemon still lives.
#[test]
fn a_daemon_left_by_the_command_does_not_hold_the_slot() {
    let root = scratch("slotdaemon");
    let pidfile = root.join("daemon.pid");
    let own_root = root.join("a");
    // python3 detaches the daemon: the Nix test sandbox has no `setsid` binary, and a
    // missing one left a pid file naming a process that never ran. close_fds=False keeps
    // the daemon inheriting every fd of the command, as a shell-started daemon does.
    let command = format!(
        "python3 -c 'import subprocess as s; d = s.DEVNULL; \
         open(\"{}\", \"w\").write(str(s.Popen([\"sleep\", \"300\"], \
         start_new_session=True, close_fds=False, stdin=d, stdout=d, stderr=d).pid))'",
        pidfile.display()
    );
    let mut run = guard_command(&own_root, &own_root.join("own"), "own", &command);
    run.env("BUILD_GUARD_SLOTS", "1")
        .env("BUILD_GUARD_SLOT_DIR", root.join("slots"));
    let status = support::status_fenced(&mut run).expect("the guard runs");
    assert_eq!(status.code(), Some(0));
    let daemon = fs::read_to_string(&pidfile).unwrap().trim().to_string();
    // The precondition, before anything is measured: a daemon that never ran proves nothing.
    assert!(
        is_running(&daemon),
        "the daemon was not running after the command exited"
    );
    let mut waiter = slot_guard(&root, "b", "1");
    let got = appears(&root.join("in-b"));
    let alive = is_running(&daemon);
    let _ = Command::new("kill").args(["-KILL", &daemon]).status();
    fs::write(root.join("release-b"), "").unwrap();
    waiter.wait().unwrap();
    assert!(alive, "the daemon ended before the waiter ran");
    assert!(got, "a daemon of the command held the slot");
    let _ = fs::remove_dir_all(root);
}

/// What drives the zombie case. It adopts every orphan and never waits for one, as a
/// container's PID 1 that does not reap does, so a process that dies under it stays a
/// zombie. It starts the guard, kills the guard, then kills the command's leader and
/// writes `zombie` when the leader's state reads Z.
const NEVER_REAPS: &str = r#"
import ctypes, os, signal, subprocess, sys, time
root, leader_file, *guard = sys.argv[1:]
ctypes.CDLL(None).prctl(36, 1, 0, 0, 0)  # PR_SET_CHILD_SUBREAPER
running = subprocess.Popen(guard)
def wait_for(name, seconds=30):
    end = time.time() + seconds
    while not os.path.exists(os.path.join(root, name)):
        if time.time() > end:
            sys.exit(3)
        time.sleep(0.05)
wait_for("in-a")
wait_for("kill-it")
os.kill(running.pid, signal.SIGKILL)
running.wait()
leader = int(open(leader_file).read())
os.kill(leader, signal.SIGKILL)
end = time.time() + 10
while time.time() < end:
    try:
        state = open(f"/proc/{leader}/stat").read().rsplit(")", 1)[1].split()[0]
    except OSError:
        sys.exit(4)
    if state == "Z":
        open(os.path.join(root, "zombie"), "w").close()
        break
    time.sleep(0.05)
time.sleep(60)
"#;

/// **A leader that is a zombie holds no slot.** The guard is killed with SIGKILL and its
/// command's leader is reparented to a parent that never waits for it, then dies: the
/// leader stays a zombie, which still has a `/proc` entry. The slot is held only while the
/// leader runs, so a waiter gets it. Read without the state, the holder takes the zombie
/// for a live leader and holds the slot for ever.
#[test]
fn a_slot_is_freed_when_the_leader_of_a_killed_guard_is_a_zombie_nobody_reaps() {
    let root = scratch("slotzombie");
    let own_root = root.join("a");
    let leader = root.join("leader.pid");
    let command = format!(
        "echo $$ > {leader}; touch {r}/in-a; while [ ! -e {r}/release-a ]; do sleep 0.05; done",
        leader = leader.display(),
        r = root.display()
    );
    let mut guard = guard_command(&own_root, &own_root.join("own"), "own", &command);
    guard
        .env("BUILD_GUARD_SLOTS", "1")
        .env("BUILD_GUARD_SLOT_DIR", root.join("slots"));
    let mut driver = Command::new("python3");
    driver
        .args(["-c", NEVER_REAPS])
        .arg(&root)
        .arg(&leader)
        .arg(guard.get_program())
        .args(guard.get_args())
        .stdin(std::process::Stdio::null());
    for (key, value) in guard.get_envs() {
        match value {
            Some(value) => driver.env(key, value),
            None => driver.env_remove(key),
        };
    }
    let mut driver = support::fenced_spawn(&mut driver).expect("the driver starts");
    assert!(appears(&root.join("in-a")), "the first command never ran");
    let mut waiter = slot_guard(&root, "b", "1");
    std::thread::sleep(std::time::Duration::from_millis(500));
    assert!(
        !root.join("in-b").exists(),
        "the waiter ran while the first command still ran"
    );
    fs::write(root.join("kill-it"), "").unwrap();
    // The precondition, before anything is measured: a leader that is not a zombie proves nothing.
    assert!(
        appears(&root.join("zombie")),
        "the leader did not become a zombie"
    );
    let got = appears(&root.join("in-b"));
    let _ = driver.kill();
    let _ = driver.wait();
    fs::write(root.join("release-b"), "").unwrap();
    if got {
        waiter.wait().unwrap();
    } else {
        let _ = waiter.kill();
        let _ = waiter.wait();
    }
    assert!(got, "a zombie leader held the slot");
    let _ = fs::remove_dir_all(root);
}

/// **A command that cannot be started is a refusal, not a traceback.** The guard starts its
/// command through `sh`, and here no `sh` is on the path: the guard says so in its own words
/// and exits 2, as it does for every other refusal.
#[test]
fn a_command_that_cannot_be_started_is_refused_in_the_guards_words() {
    let root = scratch("nostart");
    let own = root.join("own");
    let python = std::env::var_os("PATH")
        .into_iter()
        .flat_map(|paths| std::env::split_paths(&paths).collect::<Vec<_>>())
        .map(|dir| dir.join("python3"))
        .find(|candidate| candidate.is_file())
        .expect("python3 is on the path");
    let guard = guard_command(&root, &own, "own", "true");
    let mut run = Command::new(python);
    run.args(guard.get_args())
        .env("CARGO", root.join("cargo"))
        .env("BUILD_GUARD_SLOT_DIR", root.join("slots"))
        .env("PATH", "")
        .env_remove("GITHUB_ACTIONS");
    let out = support::output_fenced(&mut run).expect("the guard runs");
    assert_eq!(out.status.code(), Some(2), "{}", said(&out));
    assert!(said(&out).contains("build guard:"), "{}", said(&out));
    assert!(!said(&out).contains("Traceback"), "{}", said(&out));
    let _ = fs::remove_dir_all(root);
}

/// **A slot holder that cannot be started is a refusal, and the command never runs.** The
/// holder is started from the guard's own interpreter; here that path names nothing. The
/// guard answers in its own words with exit 2, and the command it had made ready is let go
/// without being released.
#[test]
fn a_slot_holder_that_cannot_be_started_is_refused_and_the_command_does_not_run() {
    let root = scratch("noholder");
    let own = root.join("own");
    let started = root.join("started");
    let command = format!("touch {}", started.display());
    let guard = guard_command(&root, &own, "own", &command);
    let mut run = Command::new("python3");
    run.args([
        "-c",
        "import runpy, sys; sys.executable = '/no/such/python'; sys.argv = sys.argv[1:]; \
         runpy.run_path(sys.argv[0], run_name='__main__')",
    ])
    .args(guard.get_args())
    .env("CARGO", root.join("cargo"))
    .env("BUILD_GUARD_SLOT_DIR", root.join("slots"))
    .env_remove("GITHUB_ACTIONS");
    let out = support::output_fenced(&mut run).expect("the guard runs");
    assert_eq!(out.status.code(), Some(2), "{}", said(&out));
    assert!(said(&out).contains("build guard:"), "{}", said(&out));
    assert!(!said(&out).contains("Traceback"), "{}", said(&out));
    std::thread::sleep(std::time::Duration::from_millis(500));
    assert!(!started.exists(), "the command ran without a slot holder");
    let _ = fs::remove_dir_all(root);
}
