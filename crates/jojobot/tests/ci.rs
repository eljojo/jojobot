//! **The bar runs without anybody remembering to run it.**
//!
//! This repository is built by disposable implementer sessions that report
//! their own results. Every gate it has — the suites, the lint, the format
//! check, the fixture roster — runs only when a session types the command and
//! reads the exit code honestly. **A session that forgets, or that reads a
//! stale binary's answer, is indistinguishable from a green build.**
//!
//! So the bar is automated, and these cases say so. **Forgejo runs it, and two
//! files guard two moments**: `.forgejo/workflows/pull-request.yml` guards the
//! pull request to `main` (`make check`, the rooms and the year room), and
//! `.forgejo/workflows/branch.yml` guards a line's own working branch
//! (`make report` and the rooms). GitHub runs nothing. Each case asserts a
//! workflow exists and runs the SAME command the house rules name, because a
//! workflow that drifts to its own command is a second bar nobody is reading.

use std::path::PathBuf;

/// The repository root, resolved from this crate rather than from wherever a
/// caller happened to stand.
fn root() -> PathBuf {
    PathBuf::new()
        .join(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
}

/// One Forgejo workflow by file name, read from the repository root.
fn workflow(file: &str) -> String {
    let path = root().join(".forgejo/workflows").join(file);
    std::fs::read_to_string(&path).unwrap_or_else(|e| {
        panic!(
            "the bar runs only when somebody remembers to run it: {}: {e}",
            path.display(),
        )
    })
}

#[test]
#[cfg(not(jojobot_sandbox))]
fn the_baseline_schema_recorder_uses_the_deployed_cut_and_complete_ladder() {
    let output = std::process::Command::new("python3")
        .arg(root().join("scripts/baseline_schema_inputs_tests.py"))
        .current_dir(root())
        .output()
        .expect("the baseline recorder input cases run");
    assert!(
        output.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn the_production_guard_checks_the_built_binary() {
    let inspect = |binary: &std::path::Path| {
        std::process::Command::new("sh")
            .arg(root().join("scripts/check-production-harness"))
            .arg(binary)
            .output()
            .expect("the artifact guard runs without starting the server")
    };
    let result = inspect(std::path::Path::new(env!("CARGO_BIN_EXE_jojobot")));
    let expected = if cfg!(feature = "room-harness") { 1 } else { 0 };
    assert_eq!(
        result.status.code(),
        Some(expected),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(
        inspect(&root().join("Cargo.toml/no-binary")).status.code(),
        Some(2),
        "a failed instrument is distinct from a harness-bearing binary"
    );
}

/// **GitHub runs no workflow.** The bar runs on Forgejo; a workflow left under
/// `.github` would be a second bar on a host that does not build this
/// repository. The directory may be absent, and when it is there it holds no
/// workflow file.
#[test]
fn github_runs_no_workflow() {
    let dir = root().join(".github/workflows");
    let left: Vec<String> = std::fs::read_dir(&dir)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .filter(|name| name.ends_with(".yml") || name.ends_with(".yaml"))
                .collect()
        })
        .unwrap_or_default();
    assert!(
        left.is_empty(),
        "GitHub would run {left:?}, a second bar beside Forgejo's",
    );
}

/// **The automated bar is the documented bar, run through the flake.**
///
/// Two files, two bars, one rule each. `pull-request.yml` runs `make check`,
/// the bar the house rules name, and `branch.yml` runs `make report`, the same
/// bar less the slow jobs its history lets go. Each runs it inside
/// `nix develop`: a workflow that runs `make` outside the flake gets a
/// different toolchain, and not the `dolt` and `make` the dev shell puts on the
/// path, so it fails in ways nobody can reproduce locally. A workflow that runs
/// some other command is a second standard that will drift from this one.
#[test]
fn the_automated_bar_is_the_same_command_the_house_rules_name() {
    let pull_request = workflow("pull-request.yml");
    assert!(
        pull_request.contains("nix develop -c make check"),
        "the pull request runs something other than the documented bar inside the flake, so \
         there are now two standards:\n{pull_request}",
    );
    let branch = workflow("branch.yml");
    assert!(
        branch.contains("nix develop -c make report"),
        "a working branch runs something other than the report bar inside the flake:\n{branch}",
    );
}

/// **Every line's working branch is checked, and every pull request to the
/// mainline.**
///
/// Implementer sessions work on their own branches and the coordinator carries
/// them across. A gate that only watches the mainline reports a break after the
/// carry, which is the one moment the author is already gone. So the EM dispatches
/// `branch.yml` on a working head, and `pull-request.yml` runs on a pull request
/// to `main`. Pushes do not schedule a competing branch run.
///
/// **The positive is in the same case.** A workflow with no trigger must fail.
#[test]
fn the_bar_runs_by_dispatch_on_working_heads_and_on_pull_requests_to_main() {
    let branch = workflow("branch.yml");
    assert!(
        branch.contains("\n  workflow_dispatch:") && !branch.contains("\n  push:"),
        "the branch workflow must run by dispatch without scheduling push runs:\n{branch}",
    );
    let pull_request = workflow("pull-request.yml");
    assert!(
        pull_request.contains("pull_request:") && pull_request.contains("- main"),
        "the pull request workflow does not run on a pull request to main:\n{pull_request}",
    );
}

/// **The checkout carries the whole history, because a test of the bar reads it.**
///
/// The fixture roster test reads the commit messages since a fixed boundary and
/// fails when it cannot read the range. The checkout action takes one commit by
/// default, so a workflow that leaves the depth alone is red on every push for a
/// reason no change to the code fixes. Every workflow that runs the bar
/// carries the depth, **on every one of its checkouts**: a count of the depths
/// equal to the count of the checkouts, because a job that kept the default is
/// red while a sibling job that has the depth is green.
///
/// **The positive is in the same case.** Asserting that no depth of one is set
/// passes against a file with no checkout at all.
#[test]
fn the_checkout_carries_the_whole_history() {
    for file in ["pull-request.yml", "branch.yml"] {
        let yaml = workflow(file);
        assert!(
            yaml.contains("/checkout@"),
            "{file} has no checkout, so it builds nothing:\n{yaml}",
        );
        assert_eq!(
            yaml.matches("/checkout@").count(),
            yaml.matches("fetch-depth: 0").count(),
            "a checkout in {file} takes one commit, so the commit range the roster test reads is \
             missing and that job is red on every push:\n{yaml}",
        );
    }
}

/// 🚨 **A red bar reports every target, not only the ones before the first
/// failure.**
///
/// `cargo test` stops after the first failing target. So a run with an early
/// failure prints a suite count that is a true statement about what RAN and a
/// false impression of what was CHECKED — and nothing on screen says which it
/// is. Three runs on this tree in one day reported 19, 16 and 16 suites ok out
/// of forty-one, each of them looking like a mostly-green bar.
///
/// ⛔️ **A partial red bar is worse than a plain one**, because the reader
/// believes they know which parts are fine. It has already cost a hand-off: an
/// implementer was told three failures were not theirs and to carry on, when
/// twenty-two suites had not run at all.
///
/// **The positive is in the same case.** Asserting only that the flag is there
/// passes against a bar that stopped being the workspace bar, which is a
/// smaller run wearing the same name.
///
/// ⚠️ **It does not reach a target that fails to COMPILE.** Compilation is not
/// a test failure, so cargo still stops — and that run reports no suites at
/// all rather than a plausible-looking count, which is the failure this case is
/// about arriving in a shape a reader cannot misread.
#[test]
fn the_bar_reports_every_target_and_not_only_the_ones_before_a_failure() {
    let makefile =
        std::fs::read_to_string(root().join("Makefile")).expect("the bar is written down");
    let step = makefile
        .lines()
        .skip_while(|l| !l.starts_with("test:"))
        .nth(1)
        .expect("the test target has a recipe");
    assert!(
        step.contains("--no-fail-fast"),
        "the bar stops at the first failing target, so a red run reports a suite count that \
         reads as coverage and is not: {step}",
    );
    assert!(
        step.contains("--workspace"),
        "the bar is no longer the whole workspace, which is a smaller run wearing the same \
         name: {step}",
    );
}

/// `make -n paid <vars>`, dry run: what the recipe would run, never run.
///
/// `-n` prints the commands a target would execute without executing them —
/// including the guard line and the `cargo run` beneath it — so this asks the
/// real thing the paid target does without ever spending the money it costs.
fn paid_dry_run(playbook: Option<&str>) -> String {
    let mut command = std::process::Command::new("make");
    command
        .current_dir(root())
        .arg("-n")
        .arg("paid")
        .env_remove("PLAYBOOK");
    if let Some(playbook) = playbook {
        command.env("PLAYBOOK", playbook);
    }
    let done = command.output().expect("make runs");
    format!(
        "{}{}",
        String::from_utf8_lossy(&done.stdout),
        String::from_utf8_lossy(&done.stderr),
    )
}

/// **An unset room must not reach the binary as an empty flag, and a named one
/// must still reach it.**
///
/// Decision log 299 put the default room in the binary; the target wrapping it
/// must let a caller reach that default rather than gating it behind a
/// variable the binary no longer needs. The positive half is in the same
/// case: a target that dropped `--playbook` unconditionally would pass the
/// first half by never sending the flag at all.
#[test]
fn an_unset_playbook_reaches_the_binary_with_no_flag_and_a_set_one_still_passes_through() {
    let bare = paid_dry_run(None);
    assert!(
        !bare.contains("--playbook"),
        "an unset PLAYBOOK reached the binary as a flag with nothing after it, which the \
         binary would refuse as a missing argument rather than resolve to its own default: \
         {bare}",
    );

    let named = paid_dry_run(Some("rooms/loop.md"));
    assert!(
        named.contains("--playbook rooms/loop.md"),
        "a named PLAYBOOK must still reach the binary: {named}",
    );
}

/// `make -n <args>`, dry run: what the targets would run, never run.
///
/// **A recursive make receives `-n` too.** Keep shell commands on their own
/// recipe lines: a line that contains `$(MAKE)` executes even during a dry run.
fn dry_run(args: &[&str]) -> String {
    let done = std::process::Command::new("make")
        .current_dir(root())
        .arg("-n")
        .args(args)
        .output()
        .expect("make runs");
    format!(
        "{}{}",
        String::from_utf8_lossy(&done.stdout),
        String::from_utf8_lossy(&done.stderr),
    )
}

/// The room targets keep the year separate; release QA invokes both jobs.
#[test]
fn the_room_targets_run_the_rooms_and_the_year_separately() {
    let rooms = dry_run(&["rooms"]);
    assert!(
        rooms.contains("jojobot-bar -- rooms") && !rooms.contains("year"),
        "`rooms` must run the room suites through the bar and leave the year room out: {rooms}",
    );

    let year = dry_run(&["room", "ROOM=year"]);
    assert!(
        year.contains("--test year_room") && year.contains("--all-features"),
        "`room ROOM=year` must run the year room's own test file with every feature on: {year}",
    );
}

/// **`make rooms` runs exactly the room suites the manifest declares, and
/// nothing else.** `cargo test -p jojobot-exercise --features rooms` alone also
/// runs the crate's unit tests and every test file that is not a room suite,
/// all of which `make check` already runs. The target therefore names each room
/// target with `--test`, and the names come from the manifest so the two
/// cannot drift apart. The year room is not among them.
#[test]
fn make_rooms_names_the_manifests_room_targets_and_no_others() {
    let manifest = std::fs::read_to_string(root().join("crates/jojobot-exercise/Cargo.toml"))
        .expect("the exercise manifest is on disk");
    let mut declared: Vec<String> = manifest
        .split("[[test]]")
        .skip(1)
        .filter(|block| block.contains("required-features = [\"rooms\"]"))
        .map(|block| {
            block
                .lines()
                .find_map(|l| l.strip_prefix("name = \""))
                .and_then(|l| l.strip_suffix('"'))
                .expect("a test target names itself")
                .to_string()
        })
        .collect();
    declared.sort();
    assert!(
        declared.len() > 20 && !declared.contains(&"year_room".to_string()),
        "the manifest no longer declares the room suites it did: {declared:?}",
    );

    let rooms = dry_run(&["rooms"]);
    let mut named: Vec<String> = rooms
        .split_whitespace()
        .zip(rooms.split_whitespace().skip(1))
        .filter(|(flag, _)| *flag == "--test")
        .map(|(_, name)| name.to_string())
        .collect();
    named.sort();
    assert_eq!(
        named, declared,
        "`make rooms` must run each declared room target and no other: {rooms}",
    );
}

/// **The year room is reachable only through a feature the year target
/// turns on, and `rooms` does not imply it.** A manifest edit that made
/// `rooms` pull in `year`, or dropped the year room's gate, would put the
/// slowest suite back in `make rooms` or in `make check`.
#[test]
fn the_year_room_is_gated_apart_from_the_other_rooms() {
    let manifest = std::fs::read_to_string(root().join("crates/jojobot-exercise/Cargo.toml"))
        .expect("the exercise manifest is on disk");
    let block = manifest
        .split("[[test]]")
        .find(|b| b.contains("name = \"year_room\""))
        .expect("the year room is declared as a test target");
    assert!(
        block.contains("required-features = [\"year\"]"),
        "the year room must need the `year` feature and no other: {block}",
    );
    assert!(
        manifest.contains("rooms = []") && manifest.contains("year = []"),
        "`rooms` and `year` must be independent features: {manifest}",
    );
}

/// **The build the paid tier depends on is the locked workspace build.**
///
/// The deploy package builds from `Cargo.lock` and can neither rewrite it nor
/// reach the network, and the bar asks the same question with `--locked`. A
/// build step without the flag repairs a manifest that disagrees with the lock
/// silently, so the binary a paid run drives is not the one the package makes.
///
/// **The positive is in the same case**: the line is the workspace build, so a
/// recipe that gained the flag by building one crate does not pass.
#[test]
fn the_paid_tiers_build_is_the_locked_workspace_build() {
    let planned = paid_dry_run(None);
    let build = planned
        .lines()
        .find(|line| line.contains("build"))
        .unwrap_or_else(|| panic!("the paid target plans no build step: {planned}"));
    assert!(
        build.contains("--locked"),
        "the build the paid tier depends on can rewrite the lock: {build}",
    );
    assert!(
        build.contains("--workspace"),
        "the build the paid tier depends on is not the workspace build: {build}",
    );
}

/// A Forgejo workflow file, by its name without the extension.
fn forgejo_workflow(name: &str) -> String {
    let path = root().join(format!(".forgejo/workflows/{name}.yml"));
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The lines of `yaml` under the line that is exactly `header` (indented by
/// `indent` spaces), down to the next line indented that much or less. Comment
/// and blank lines are left out, so a word in a comment is never read as a key.
fn lines_under<'a>(yaml: &'a str, header: &str, indent: usize) -> Vec<&'a str> {
    let wanted = format!("{}{header}", " ".repeat(indent));
    let mut inside = false;
    let mut found = Vec::new();
    for line in yaml.lines() {
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        let depth = line.len() - line.trim_start().len();
        if inside && depth <= indent {
            break;
        }
        if inside {
            found.push(line);
        } else if line == wanted {
            inside = true;
        }
    }
    found
}

/// **No workflow holds a plain value with a colon and a space in it.** YAML reads
/// that pair inside an unquoted value as the start of a mapping and refuses the file:
/// `run: echo "done: ok"` is such a line. The forge then starts a run that names the
/// commit, never starts and shows failure, beside the run the push should have made.
/// The cases here read the files line by line and would not see it. A value in a
/// block (`run: |`), in quotes or in a flow is read as text and is left alone.
/// **The positive is in the same case**: the files are found, and a line that does
/// hold the pair is refused by the same rule.
#[test]
fn no_workflow_holds_a_plain_value_with_a_colon_and_a_space() {
    fn refused(yaml: &str) -> Vec<String> {
        let mut block_of: Option<usize> = None;
        let mut found = Vec::new();
        for line in yaml.lines() {
            let trimmed = line.trim_start();
            let depth = line.len() - trimmed.len();
            if let Some(key_depth) = block_of {
                if trimmed.is_empty() || depth > key_depth {
                    continue;
                }
                block_of = None;
            }
            let item = trimmed.strip_prefix("- ").unwrap_or(trimmed);
            if trimmed.starts_with('#') {
                continue;
            }
            let Some((key, value)) = item.split_once(": ") else {
                continue;
            };
            if key.contains(' ') || key.starts_with(['"', '\'']) {
                continue;
            }
            let value = value.trim();
            let key_depth = depth + (trimmed.len() - item.len());
            if value.starts_with(['|', '>']) {
                block_of = Some(key_depth);
            } else if !value.starts_with(['"', '\'', '{', '[']) && value.contains(": ") {
                found.push(line.to_string());
            }
        }
        found
    }
    assert_eq!(
        refused("    steps:\n      - run: echo \"done: ok\"\n"),
        ["      - run: echo \"done: ok\""],
        "the rule does not see the line it exists for"
    );
    assert!(refused("      - run: |\n          echo \"done: ok\"\n").is_empty());
    assert!(refused("      - run: 'echo done: ok'\n").is_empty());
    let dir = root().join(".forgejo/workflows");
    let mut seen = 0;
    for entry in std::fs::read_dir(&dir).expect("the workflows") {
        let path = entry.expect("an entry").path();
        let yaml = std::fs::read_to_string(&path).expect("a workflow");
        assert_eq!(
            refused(&yaml),
            Vec::<String>::new(),
            "{} holds a plain value the forge cannot parse",
            path.display()
        );
        seen += 1;
    }
    assert!(seen >= 6, "only {seen} workflows were read");
}

/// A full runner slot must be cleared before checkout or any build can fail.
#[test]
fn every_job_runs_the_runner_pre_job_first() {
    let mut workflows = 0;
    for entry in std::fs::read_dir(root().join(".forgejo/workflows")).unwrap() {
        let path = entry.unwrap().path();
        if !matches!(
            path.extension().and_then(|e| e.to_str()),
            Some("yml" | "yaml")
        ) {
            continue;
        }
        workflows += 1;
        let yaml = std::fs::read_to_string(&path).unwrap();
        let jobs = lines_under(&yaml, "jobs:", 0).join("\n");
        let names: Vec<_> = jobs
            .lines()
            .filter(|line| line.starts_with("  ") && !line.starts_with("   "))
            .map(str::trim)
            .collect();
        assert!(!names.is_empty(), "{} has no jobs", path.display());
        for job in names {
            let block = lines_under(&jobs, job, 2).join("\n");
            let steps = lines_under(&block, "steps:", 4);
            assert!(!steps.is_empty(), "{} {job} has no steps", path.display());
            let first: Vec<_> = steps
                .iter()
                .take(1)
                .chain(
                    steps
                        .iter()
                        .skip(1)
                        .take_while(|line| !line.starts_with("      - ")),
                )
                .map(|line| line.trim())
                // The artifact cleanup job, and no other, runs the hook with
                // continue-on-error.
                .filter(|line| job != "artifact-cleanup:" || *line != "continue-on-error: true")
                .collect();
            assert!(first[0].starts_with("- name:"), "{job}: {first:?}");
            assert_eq!(
                first.get(1..),
                Some(
                    [
                        "run: |",
                        r#"[ -z "${JOJOBOT_PRE_JOB:-}" ] || "$JOJOBOT_PRE_JOB""#
                    ]
                    .as_slice()
                ),
                "{} {job} must run the runner cleanup hook first: {first:?}",
                path.display(),
            );
        }
    }
    assert!(workflows > 0, "no workflows were checked");
}

/// **A pull request to a deploy branch gets the pull-request bar.**
///
/// A carry into a `deploy-*` branch is landed by a pull request, and a trigger
/// that names only `main` leaves that carry with no bar at all. **The positive
/// is in the same case**: `main` is still named, so a trigger that swapped one
/// branch for the other does not pass.
#[test]
fn the_pull_request_bar_covers_the_mainline_and_the_deploy_branches() {
    let yaml = forgejo_workflow("pull-request");
    let on = lines_under(&yaml, "on:", 0).join("\n");
    assert!(
        on.contains("pull_request:"),
        "no pull_request trigger:\n{on}"
    );
    let branches: Vec<String> = lines_under(&on, "pull_request:", 2)
        .into_iter()
        .filter_map(|line| line.trim().strip_prefix("- "))
        .map(|name| name.trim_matches(|c| c == '\'' || c == '"').to_string())
        .collect();
    for wanted in ["main", "deploy-*"] {
        assert!(
            branches.iter().any(|name| name == wanted),
            "the pull request trigger does not name {wanted}: {branches:?}",
        );
    }
}

/// Whether a `[[test]]` entry of the manifest named `suite` carries
/// `required-features`. White space is left out of the entry first, so
/// `name="x"` and `name = "x"` are one spelling.
fn is_feature_gated(manifest: &str, suite: &str) -> bool {
    manifest.split("[[test]]").skip(1).any(|entry| {
        let entry = entry.split("[[").next().unwrap_or_default();
        let entry: String = entry.split_whitespace().collect();
        entry.contains(&format!("name=\"{suite}\"")) && entry.contains("required-features")
    })
}

/// **The manifest half of the guard below reads a gated entry in either spelling
/// and passes an ungated one.** No entry of the real manifest is gated today, so
/// the real manifest cannot show the check refusing anything; this feeds it text
/// that does.
#[test]
fn a_feature_gated_test_entry_is_found_with_or_without_spaces() {
    let gated = "[[test]]\nname = \"dolt_store\"\nrequired-features = [\"real\"]\n";
    let tight = "[[test]]\nname=\"dolt_store\"\nrequired-features=[\"real\"]\n";
    let other = "[[test]]\nname = \"other\"\nrequired-features = [\"real\"]\n\
                 [[test]]\nname = \"dolt_store\"\n";
    assert!(is_feature_gated(gated, "dolt_store"));
    assert!(is_feature_gated(tight, "dolt_store"));
    assert!(!is_feature_gated(other, "dolt_store"));
}

/// **Each real-store suite runs once in a pull request's checks.** `make check`
/// runs every test binary of the workspace, and the two real-store suites are
/// ordinary test binaries of the adapters crate: a file under `tests/` and no
/// `required-features` in the manifest. A pull-request job that ran them again
/// would hold a runner for an hour to repeat a verdict. **The positive is in the
/// same case**: the `check` job exists and runs the bar, so a workflow that lost
/// both jobs does not pass with nothing running twice.
#[test]
fn a_pull_request_runs_each_real_store_suite_once() {
    let manifest = std::fs::read_to_string(root().join("crates/jojobot-adapters/Cargo.toml"))
        .expect("the adapters manifest");
    for suite in ["dolt_store", "dolt_without_a_home"] {
        assert!(
            root()
                .join(format!("crates/jojobot-adapters/tests/{suite}.rs"))
                .exists(),
            "{suite} is not a test file of the adapters crate, so `make check` may not run it"
        );
        assert!(
            !is_feature_gated(&manifest, suite),
            "{suite} is gated behind a feature that `make check` may leave off"
        );
    }
    let yaml = forgejo_workflow("pull-request");
    let jobs = lines_under(&yaml, "jobs:", 0).join("\n");
    // **The bar is `make check` as a word**: the step that wraps it for a carry
    // writes more after it, and `make check-x` would not be the bar.
    assert!(
        jobs.lines().any(
            |line| line
                .match_indices("make check")
                .any(|(at, word)| line[at + word.len()..]
                    .chars()
                    .next()
                    .is_none_or(char::is_whitespace))
        ),
        "the pull request does not run the bar:\n{jobs}"
    );
    // **Every line of every job is read**, so a `run: |` block counts as much as
    // a one-line `run:`. Comment lines were left out by `lines_under`.
    for needle in ["make integration", "dolt_store", "dolt_without_a_home"] {
        let at = jobs.lines().find(|line| line.contains(needle));
        assert!(
            at.is_none(),
            "a pull-request job runs a real-store suite that `make check` already ran: {at:?}"
        );
    }
}

/// **One job of a branch run can be run alone.**
///
/// The forge has no endpoint to re-run a job, so the branch workflow takes a
/// dispatch with a `job` input, and each job runs for a dispatch that names no
/// job and for a dispatch that names it. **The positive is in the
/// same case**: both jobs are found and each is gated, so a gate that fits one
/// job and a file with a job missing do not pass. A dispatch has a concurrency
/// group for each job it names, because a rerun of one job in the group of the
/// full run would cancel that run, and the job beside it.
#[test]
fn each_branch_job_can_be_dispatched_alone() {
    let yaml = forgejo_workflow("branch");
    let on = lines_under(&yaml, "on:", 0).join("\n");
    assert!(
        on.contains("workflow_dispatch:"),
        "no dispatch trigger:\n{on}"
    );
    assert!(
        lines_under(&on, "workflow_dispatch:", 2)
            .iter()
            .any(|line| line.trim() == "job:"),
        "the dispatch takes no `job` input:\n{on}",
    );
    let jobs = lines_under(&yaml, "jobs:", 0).join("\n");
    for job in ["report", "rooms"] {
        let gate = lines_under(&jobs, &format!("{job}:"), 2)
            .into_iter()
            .find(|line| line.trim_start().starts_with("if:") && line.starts_with("    if:"))
            .unwrap_or_else(|| panic!("the {job} job has no gate of its own:\n{jobs}"));
        for part in ["inputs.job == ''", &format!("inputs.job == '{job}'")] {
            assert!(gate.contains(part), "the {job} gate lacks {part}: {gate}");
        }
    }
    assert!(
        !yaml.contains("event_name == 'push'") && !yaml.contains("event_name != "),
        "the branch workflow has no push trigger, so a test for a push is dead:\n{yaml}"
    );
    let group = lines_under(&yaml, "concurrency:", 0)
        .into_iter()
        .find(|line| line.trim_start().starts_with("group:"))
        .expect("the branch workflow names a concurrency group");
    assert!(
        group.contains("forgejo.event_name") && group.contains("inputs.job"),
        "a rerun of one job shares the group of the full run, and cancels it: {group}",
    );
}

/// **A newer run cancels the older run of the same branch or pull request, and
/// nothing else.** Each dispatched branch or pull-request workflow names a
/// concurrency group keyed on what the run is about, the ref for a working
/// branch and the number for a pull request, and cancels in progress: a group
/// keyed on anything wider cancels another line's run, and a group that does not
/// cancel lets two runs of one head take the runners. **The protected refs are
/// excluded by the triggers**: no push trigger names `main` or a deploy branch,
/// and release QA starts by dispatch only, so a push to either starts no run and
/// cancels none. The positive is in the same case: every group is found.
#[test]
fn a_newer_run_cancels_the_same_branchs_older_run_and_no_protected_ref_is_pushed_to_run() {
    for (workflow, keyed_on) in [
        ("branch", "${{ forgejo.ref }}"),
        ("pull-request", "${{ forgejo.event.pull_request.number }}"),
    ] {
        let yaml = forgejo_workflow(workflow);
        let concurrency = lines_under(&yaml, "concurrency:", 0);
        let group = concurrency
            .iter()
            .find(|line| line.trim_start().starts_with("group:"))
            .unwrap_or_else(|| panic!("{workflow} names no concurrency group"));
        assert!(
            group.contains(keyed_on),
            "{workflow}'s group is not keyed on {keyed_on}: {group}"
        );
        // **A release trunk is the one head that is never cancelled**: its group
        // carries the head sha and the cancel flag is off for a `-carry` head, so
        // every landed head runs to a verdict. Every other head still cancels.
        let cancels = concurrency
            .iter()
            .any(|line| line.trim() == "cancel-in-progress: true");
        let cancels_but_a_trunk = concurrency.iter().any(|line| {
            line.trim()
                == "cancel-in-progress: ${{ !endsWith(forgejo.event.pull_request.head.ref, '-carry') }}"
        });
        assert!(
            cancels || (workflow == "pull-request" && cancels_but_a_trunk),
            "{workflow} does not cancel a superseded run: {concurrency:?}"
        );
        if workflow == "pull-request" {
            assert!(
                group.contains("forgejo.event.pull_request.head.sha"),
                "a trunk's group is not keyed on the head sha: {group}"
            );
            // **The sha is only for a trunk**: an unconditional suffix would give every
            // head of an ordinary pull request a group of its own, and none would cancel.
            assert!(
                group.contains("endsWith(forgejo.event.pull_request.head.ref, '-carry') &&"),
                "the sha suffix is not conditional on a trunk head: {group}"
            );
        }
    }
    for workflow in ["branch", "pull-request"] {
        let yaml = forgejo_workflow(workflow);
        let on = lines_under(&yaml, "on:", 0).join("\n");
        let pushed: Vec<&str> = lines_under(&on, "push:", 2)
            .into_iter()
            .map(str::trim)
            .collect();
        // A dispatch trigger must exist even when no push trigger names a ref.
        if workflow == "branch" {
            assert!(
                on.lines().any(|line| line.trim() == "workflow_dispatch:"),
                "branch must accept an exact-head dispatch: {on}"
            );
        }
        for protected in ["main", "deploy-"] {
            assert!(
                !pushed.iter().any(|line| line.contains(protected)),
                "{workflow} runs on a push to {protected}: {pushed:?}"
            );
        }
    }
}

/// **A job that stops printing fails; it does not sit.** Each job of the branch
/// workflow and the release QA jobs carry a bound well past their usual run, so a
/// hung job is a red run inside the runner's own cap and not a slot held for
/// hours. **The positive is in the same case**: each job is found, so a file that
/// lost a job does not pass with nothing to bound.
#[test]
fn each_long_job_carries_a_time_bound_of_its_own() {
    for (workflow, job, minutes) in [
        ("branch", "report", 90),
        ("branch", "rooms", 60),
        ("pull-request", "nix-build", 130),
        ("pull-request", "flake-check", 130),
    ] {
        let yaml = forgejo_workflow(workflow);
        let jobs = lines_under(&yaml, "jobs:", 0).join("\n");
        let block = lines_under(&jobs, &format!("{job}:"), 2);
        assert!(
            !block.is_empty(),
            "{workflow}.yml has no {job} job:\n{jobs}"
        );
        let bound = block
            .iter()
            .find(|line| line.starts_with("    timeout-minutes:"))
            .unwrap_or_else(|| panic!("the {workflow} {job} job has no timeout-minutes:\n{jobs}"));
        assert_eq!(
            bound.trim(),
            format!("timeout-minutes: {minutes}"),
            "{workflow} {job}",
        );
    }
}

/// **A flake check that prints nothing for half an hour fails.** A build that
/// hangs silently held a runner for forty-six minutes in the release QA run, with
/// nothing in its log to say why. `-L` prints the build log as it goes, and the
/// silence limit turns a build that prints nothing into a failure.
#[test]
fn the_flake_check_fails_after_half_an_hour_of_silence() {
    let planned = dry_run(&["flake-check"]);
    let line = planned
        .lines()
        .find(|line| line.contains("nix flake check"))
        .unwrap_or_else(|| panic!("the flake check target plans no flake check: {planned}"));
    assert!(
        line.split_whitespace().any(|word| word == "-L"),
        "the flake check does not print the build log as it runs: {line}",
    );
    assert!(
        line.contains("--max-silent-time 1800"),
        "the flake check has no limit on silence: {line}",
    );
}

/// **A run fetches no action from `data.forgejo.org`.** That host can be slow, and
/// a run then dies at checkout or at upload. Every `uses:` names the mirror of the
/// action on the forge that runs the workflow, through the forge's own server
/// address and the owner of the repository (`forgejo.server_url` and
/// `forgejo.repository_owner`), at the full commit the mirror holds for the
/// tag the workflow used before. **The positive is in the
/// same case**: each workflow uses at least one action, and every action it uses
/// is one of the three mirrored here, so a fourth action is a decision and not a
/// default.
#[test]
fn every_action_is_fetched_from_the_mirror_at_a_pinned_commit() {
    const MIRROR: &str = "${{ forgejo.server_url }}/${{ forgejo.repository_owner }}";
    let pinned = [
        ("checkout", "11d5960a326750d5838078e36cf38b85af677262"),
        (
            "upload-artifact",
            "ff15f0306b3f739f7b6fd43fb5d26cd321bd4de5",
        ),
        (
            "download-artifact",
            "9bc31d5ccc31df68ecc42ccf4149144866c47d8a",
        ),
    ];
    let dir = root().join(".forgejo/workflows");
    let mut seen = 0;
    for entry in std::fs::read_dir(&dir).expect("the workflows directory is readable") {
        let path = entry.expect("a directory entry").path();
        if path.extension().and_then(|e| e.to_str()) != Some("yml") {
            continue;
        }
        let yaml = std::fs::read_to_string(&path).expect("a workflow is readable");
        for line in yaml.lines() {
            let Some((_, used)) = line.split_once("uses:") else {
                continue;
            };
            if line.trim_start().starts_with('#') {
                continue;
            }
            seen += 1;
            let used = used.trim();
            let allowed: Vec<String> = pinned
                .iter()
                .map(|(action, commit)| format!("{MIRROR}/{action}@{commit}"))
                .collect();
            assert!(
                allowed.iter().any(|ok| ok == used),
                "{} uses `{used}`, which is not one of {allowed:?}",
                path.display(),
            );
        }
    }
    assert!(
        seen > 0,
        "no workflow uses an action, so nothing was checked"
    );
}

/// **The pull request compiles its test binaries once, and the three bars run
/// them side by side.**
///
/// `build` is the one job that compiles (`make bundle`), after `static`.
/// `check`, `rooms` and `year` each need `static` and `build`, so none waits
/// for another bar, and each unpacks the bundle and runs its own target with
/// `BAR_BUNDLE` set. Every job that runs a bar names `CI_ROOT`: a binary reads
/// its files by the path it was compiled in, and `CI_ROOT` is what puts the
/// job's checkout at that path. A job that left either out would compile the
/// tests again, or fail to find its files.
///
/// **The positives are in the same case**: all three bars are present, and the
/// `integration` job is gone, because `check` runs the suites it repeated.
#[test]
fn the_pull_request_builds_once_and_runs_the_three_bars_side_by_side() {
    let yaml = forgejo_workflow("pull-request");
    let jobs = lines_under(&yaml, "jobs:", 0).join("\n");

    let build = lines_under(&jobs, "build:", 2).join("\n");
    assert!(
        !build.contains("Benchmark story"),
        "benchmark delays the bars: {build}"
    );
    let benchmark = lines_under(&jobs, "benchmark:", 2).join("\n");
    assert!(
        benchmark.contains("one-field.patch")
            && benchmark.contains("FILTER=a_claim_carries_a_kiln_label"),
        "benchmark must still run: {benchmark}"
    );
    assert!(
        build.contains("make bundle CI_ROOT="),
        "the build job does not compile the bundle at the shared path:\n{build}"
    );
    assert_eq!(
        build
            .lines()
            .filter(|line| line.trim_start().starts_with("needs:"))
            .map(str::trim)
            .collect::<Vec<_>>(),
        ["needs: static"],
        "the build job must wait for static and for nothing else:\n{build}"
    );

    for (job, target) in [("check", "check"), ("rooms", "rooms"), ("year", "year")] {
        let block = lines_under(&jobs, &format!("{job}:"), 2).join("\n");
        assert!(!block.is_empty(), "the pull request has no {job} job");
        assert_eq!(
            block
                .lines()
                .filter(|line| line.trim_start().starts_with("needs:"))
                .map(str::trim)
                .collect::<Vec<_>>(),
            // The check job also waits for the store of production's size its boot
            // measures restore; that job is no bar.
            [if job == "check" {
                "needs: [static, build, boot-store]"
            } else {
                "needs: [static, build]"
            }],
            "{job} must wait for static and the build, never another bar:\n{block}"
        );
        assert!(
            block.contains(&format!("nix develop -c make {target} CI_ROOT=")),
            "{job} does not run `make {target}` at the shared path:\n{block}"
        );
        assert!(
            block.contains("BAR_BUNDLE: target/bundle/manifest.json"),
            "{job} does not run the bundle's binaries:\n{block}"
        );
        assert!(
            block.contains("/download-artifact@") && block.contains("test-bundle"),
            "{job} does not download the bundle:\n{block}"
        );
    }
    assert!(
        !jobs.contains("\n  integration:"),
        "the integration job repeats suites `make check` runs:\n{jobs}"
    );
}

/// The memory replay uses its own job and propagates failure to the job verdict.
#[test]
fn the_memory_replay_has_a_job_that_reports_failure() {
    let yaml = forgejo_workflow("pull-request");
    let jobs = lines_under(&yaml, "jobs:", 0).join("\n");
    let block = lines_under(&jobs, "memory:", 2).join("\n");
    assert!(!block.is_empty(), "the pull request has no memory job");
    assert!(
        block.contains("    needs: [static, build, boot-store]\n"),
        "{block}"
    );
    let step = block
        .split("      - ")
        .find(|step| step.contains("make memory CI_ROOT="))
        .unwrap_or_else(|| panic!("no step runs `make memory` at the shared path:\n{block}"));
    for wanted in [
        "BAR_BUNDLE: target/bundle/manifest.json",
        "BOOT_STORE_DIR: target/boot-store",
        "if: ${{ steps.plan.outputs.fast != 'true' }}",
    ] {
        assert!(
            step.contains(wanted),
            "the run step lacks {wanted}:\n{step}"
        );
    }
    assert!(
        !step.contains("continue-on-error:"),
        "memory failure must fail its job: {step}"
    );
    assert!(
        !block.contains("stop-with-siblings"),
        "a red memory job would stop the check:\n{block}"
    );
    assert!(
        block.contains("name: bar-logs-memory"),
        "its logs are kept:\n{block}"
    );
    // Keep the day's measured verdict visible after the run step fails.
    let last = block.rsplit("      - ").next().unwrap();
    assert!(
        last.contains("cat target/bar/memory-day.log"),
        "the job does not end on the day's verdict:\n{last}"
    );
    // A docs-only run skips the day, and must not print a verdict for a day that never
    // ran; a cancelled run has no verdict to print either.
    let condition = last
        .lines()
        .find_map(|line| line.trim().strip_prefix("if: "))
        .unwrap_or_else(|| panic!("the verdict step has no condition:\n{last}"));
    // The whole expression, so that `||` in place of `&&`, or one condition dropped,
    // is refused: the step runs only when both hold.
    assert_eq!(
        condition, "${{ steps.plan.outputs.fast != 'true' && !cancelled() }}",
        "the verdict step runs when the day ran and the run was not cancelled"
    );
    let target = dry_run(&["memory", "CI_ROOT=/tmp/jojobot-ci/1"]);
    assert!(
        target.contains("scripts/ci-root /tmp/jojobot-ci/1 python3 scripts/memory-day"),
        "`make memory` does not run the script at the shared path: {target}"
    );
}

/// **The memory case runs in the memory job and in no other run** (rule 810: the
/// ship-proof runs are measurements, and rule 651's minute binds every test but
/// them). It is ignored in the check lane, and the memory job's script names it, so
/// a case that is ignored and named nowhere cannot slip out of both. It is one case:
/// the import boot, the boot over the snapshot, the boot with none and the day share
/// one restored store, so the store is restored and the import is run once.
/// **The positive is in the same case**: the case is found and it is named.
#[test]
fn the_memory_case_is_ignored_in_the_check_run_and_named_by_the_memory_job() {
    let script = std::fs::read_to_string(root().join("scripts/memory-day")).expect("the script");
    let source =
        std::fs::read_to_string(root().join("crates/jojobot/tests/boot_measures/memory_report.rs"))
            .expect("the memory report");
    let lines: Vec<&str> = source.lines().collect();
    for case in ["the_servers_memory_after_a_replayed_day"] {
        let at = lines
            .iter()
            .position(|line| line.trim_start().starts_with(&format!("async fn {case}(")))
            .unwrap_or_else(|| panic!("the memory report has no case {case}"));
        let mut ignored = false;
        for above in lines[..at].iter().rev() {
            let above = above.trim_start();
            if above.starts_with("#[") {
                ignored |= above.starts_with("#[ignore");
            } else if !above.starts_with("///") {
                break;
            }
        }
        assert!(ignored, "{case} runs in `make check`: it is not ignored");
        assert!(
            script.contains(&format!("memory_report::{case}")),
            "the memory job's script does not name {case}"
        );
    }
}

/// **A job that holds the bundle runs the bundled bar, and a job with none
/// builds the bar.** The bundle carries the bar built from the same commit, so
/// a `cargo run` in a job that built nothing would compile the bar and every
/// crate under it before the first test. `CI_ROOT` puts the job at the root the
/// path is relative to. **The positive is in the same case**: without
/// `BAR_BUNDLE` the same targets still run `cargo run`.
#[test]
fn a_job_with_a_bundle_runs_the_bundled_bar_and_one_without_builds_it() {
    for target in ["check", "rooms", "year"] {
        let with = dry_run(&[
            target,
            "CI_ROOT=/tmp/jojobot-ci/1",
            "BAR_BUNDLE=target/bundle/manifest.json",
        ]);
        assert!(
            with.contains("scripts/ci-root /tmp/jojobot-ci/1 cargo-target/debug/jojobot-bar"),
            "`make {target}` with a bundle does not run the bundled bar at the shared path: {with}"
        );
        assert!(
            !with.contains("cargo run"),
            "`make {target}` with a bundle still builds the bar: {with}"
        );
        let without = dry_run(&[target]);
        assert!(
            without.contains("cargo run -q --locked -p jojobot-bar"),
            "`make {target}` with no bundle does not build the bar: {without}"
        );
    }
}

/// **Each job's sccache server answers on a socket inside that job's own
/// checkout.** A computed port can be taken by another job or another
/// program; the checkout is not shared, so a socket in it is the job's alone.
/// The runner's own socket name is replaced, because that server keeps the
/// mount namespace of the first job that started it.
#[test]
fn each_job_runs_an_sccache_server_on_a_socket_in_its_own_checkout() {
    let script = std::fs::read_to_string(root().join("scripts/ci-root"))
        .expect("scripts/ci-root is on disk");
    let code: String = script
        .lines()
        .filter(|line| !line.trim_start().starts_with('#'))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        code.contains("export SCCACHE_SERVER_UDS=\"$JOJOBOT_CI_ROOT/"),
        "ci-root does not give the job a socket under its own root:\n{code}"
    );
    assert!(
        !code.contains("SCCACHE_SERVER_PORT"),
        "ci-root still computes a port for the sccache server:\n{code}"
    );
}

/// **Every job that makes or runs the bundle runs on an x86_64 host.** The
/// bundle holds binaries of one architecture and the label `nix` also names an
/// aarch64 host, so a job on that label can build for one architecture and run
/// on the other. **The positive is in the same case**: all four jobs are found,
/// so a workflow that lost one does not pass with nothing to check.
#[test]
fn every_job_that_makes_or_runs_the_bundle_runs_on_an_x86_64_host() {
    let yaml = forgejo_workflow("pull-request");
    let jobs = lines_under(&yaml, "jobs:", 0).join("\n");
    for job in ["build", "check", "rooms", "year", "memory"] {
        let block = lines_under(&jobs, &format!("{job}:"), 2);
        assert!(!block.is_empty(), "the pull request has no {job} job");
        let labels: Vec<&str> = block
            .iter()
            .filter_map(|line| line.trim().strip_prefix("runs-on:"))
            .map(str::trim)
            .collect();
        assert_eq!(
            labels,
            ["nix-x86_64"],
            "{job} does not run on an x86_64 host only"
        );
    }
}

/// Release QA adds the deploy artifact and sandbox checks without waiting for
/// the Cargo bundle. Every expensive job still waits for the static gate.
#[test]
fn release_gate_dispatch_adds_two_independent_checks_only_when_requested() {
    let yaml = forgejo_workflow("pull-request");
    let on = lines_under(&yaml, "on:", 0).join("\n");
    let dispatch = lines_under(&on, "workflow_dispatch:", 2).join("\n");
    let input = lines_under(&dispatch, "release:", 6);
    assert!(
        input.iter().any(|l| l.trim() == "type: string"),
        "{input:?}"
    );
    assert!(input.iter().any(|l| l.trim() == "default: ''"), "{input:?}");
    let gates = lines_under(&lines_under(&yaml, "jobs:", 0).join("\n"), "static:", 2).join("\n");
    let gate = lines_under(&gates, "- name: Build-free gates", 6).join("\n");
    assert!(
        gate.contains("BAR_RELEASE: ${{ forgejo.event_name == 'workflow_dispatch' && forgejo.event.inputs.release || '' }}"),
        "the static gate hands the release to the bar: {gate}"
    );
    let jobs = lines_under(&yaml, "jobs:", 0).join("\n");
    let names: Vec<_> = jobs
        .lines()
        .filter(|l| l.starts_with("  ") && !l.starts_with("   "))
        .collect();
    assert_eq!(
        names,
        [
            "  static:",
            "  build:",
            "  benchmark:",
            "  boot-store:",
            "  check:",
            "  rooms:",
            "  year:",
            "  memory:",
            "  artifact-cleanup:",
            "  nix-build:",
            "  flake-check:"
        ]
    );
    let banner = yaml
        .lines()
        .find(|l| l.starts_with("  BAR_WORKFLOW_JOBS:"))
        .unwrap();
    assert!(banner.contains("forgejo.event_name == 'workflow_dispatch' && forgejo.event.inputs.release != '' && 'static, build, check, rooms, year, nix-build, flake-check' || 'static, build, check, rooms, year'"), "{banner}");
    for name in ["nix-build", "flake-check"] {
        let job = lines_under(&jobs, &format!("{name}:"), 2).join("\n");
        assert!(job.lines().any(|l| l == "    if: ${{ forgejo.event_name == 'workflow_dispatch' && forgejo.event.inputs.release != '' }}"), "{job}");
        assert!(
            job.lines().any(|l| l == "    needs: static")
                && !job.lines().any(|l| l.starts_with("    continue-on-error:")),
            "{job}"
        );
        assert!(
            job.contains("    runs-on: nix\n") && job.contains("    timeout-minutes: 130\n"),
            "{job}"
        );
        let run = job
            .find(&format!("nix develop -c make {name}"))
            .expect("the release check runs");
        let upload = job.find("/upload-artifact@").expect("its logs are kept");
        assert!(run < upload, "{name} uploads before its check: {job}");
        assert!(
            job.contains(&format!("|| {{ cat target/bar/{name}.log; exit 1; }}")),
            "{job}"
        );
        assert!(
            !job.contains("ref:")
                && !job.contains("cargo ")
                && !job.contains("download-artifact@")
                && !job.contains("prepare-upgrade-fixture"),
            "{job}"
        );
        assert!(job.contains("fetch-depth: 0"), "{job}");
        for wanted in [
            "if: ${{ !cancelled() }}",
            "continue-on-error: true",
            &format!("name: bar-logs-{name}"),
            "path: target/bar/*.log",
        ] {
            assert!(job.contains(wanted), "{name} lacks {wanted}: {job}");
        }
    }
    for name in ["static", "build"] {
        let job = lines_under(&jobs, &format!("{name}:"), 2);
        assert!(
            !job.iter().any(|l| l.starts_with("    if:")),
            "{name}: {job:?}"
        );
    }
    for name in ["check", "rooms", "year"] {
        let job = lines_under(&jobs, &format!("{name}:"), 2);
        assert!(job.contains(&"    if: ${{ always() }}"), "{name}: {job:?}");
    }
}

/// No second workflow or cross-workflow skip can certify a release head.
#[test]
fn release_gate_retires_the_second_workflow_and_bar_arm_skip() {
    for path in [
        ".forgejo/workflows/prepush.yml",
        "scripts/pr-proof",
        "crates/jojobot-bar/tests/prepush_order.rs",
        "crates/jojobot-bar/tests/pr_proof.rs",
    ] {
        assert!(
            !root().join(path).exists(),
            "retired path still exists: {path}"
        );
    }
    let makefile = std::fs::read_to_string(root().join("Makefile")).unwrap();
    for retired in [
        "prepush:",
        "prepush-steps:",
        "bar-steps:",
        "bar-arm:",
        "BAR_ARM",
        "PR_PROOF_STAMP",
    ] {
        assert!(
            !makefile.contains(retired),
            "retired Makefile path: {retired}"
        );
    }
    for target in ["nix-build", "flake-check"] {
        assert!(dry_run(&[target]).contains(if target == "nix-build" {
            "nix build"
        } else {
            "nix flake check"
        }));
    }
}

/// **A run leaves nothing large on the forge's disk.** The forge shares its disk
/// with production, so every workflow that uploads an artifact other than the
/// bar's logs ends with a job that deletes the run's own. The job waits for every
/// job that downloads one (a delete under a reader would fail it), runs whether
/// they passed or not, and never changes the run's verdict. **Every large upload
/// is kept one day at most**, the fallback if the job never runs.
///
/// **Two records are small and are kept longer:** the bar's logs, and
/// `served-texts`, the run's only copy of the texts a model reads, because the
/// repository keeps none.
#[test]
fn a_run_ends_by_deleting_the_large_artifacts_it_uploaded() {
    for workflow in ["pull-request", "branch"] {
        let yaml = forgejo_workflow(workflow);
        let jobs = lines_under(&yaml, "jobs:", 0).join("\n");
        let names: Vec<&str> = jobs
            .lines()
            .filter(|l| l.starts_with("  ") && !l.starts_with("   "))
            .map(|l| l.trim().trim_end_matches(':'))
            .collect();
        let cleanup = lines_under(&jobs, "artifact-cleanup:", 2).join("\n");
        assert!(
            !cleanup.is_empty(),
            "{workflow} has no artifact-cleanup job"
        );
        let needs = cleanup
            .lines()
            .find_map(|l| l.trim().strip_prefix("needs: ["))
            .unwrap_or_else(|| panic!("{workflow}: cleanup waits for nothing:\n{cleanup}"));
        let needs: Vec<&str> = needs.trim_end_matches(']').split(", ").collect();
        for name in &names {
            let block = lines_under(&jobs, &format!("{name}:"), 2).join("\n");
            if block.contains("/download-artifact@") {
                assert!(
                    needs.contains(name),
                    "{workflow}: {name} downloads an artifact, so cleanup waits for it:\n{cleanup}"
                );
            }
        }
        assert!(
            cleanup.lines().any(|l| l == "    if: ${{ always() }}"),
            "{workflow}:\n{cleanup}"
        );
        assert!(
            cleanup.contains(
                "      - continue-on-error: true\n        run: nix develop -c python3 scripts/artifact-sweep --run ${{ forgejo.run_id }} --delete\n"
            ),
            "{workflow}:\n{cleanup}"
        );
        // Every step, not the job: this forge fails the run when a job fails even with
        // the job's own continue-on-error (run 4785: every other job green, the run
        // failure). A failed hook, checkout or script must not turn a green run red,
        // because wait-run and the landing check read the run's status.
        let steps = lines_under(&cleanup, "steps:", 4);
        let blocks: Vec<String> = steps
            .join("\n")
            .split("      - ")
            .skip(1)
            .map(str::to_string)
            .collect();
        assert_eq!(blocks.len(), 3, "{workflow}:\n{cleanup}");
        for block in &blocks {
            assert!(
                block.lines().any(|l| l.trim() == "continue-on-error: true"),
                "{workflow}: a step of the cleanup job can fail the run:\n{block}"
            );
        }
        assert!(cleanup.contains("TOKEN: ${{ forgejo.token }}"), "{cleanup}");
        for step in yaml
            .split("      - ")
            .filter(|s| s.contains("/upload-artifact@"))
        {
            let name = step
                .lines()
                .find_map(|l| l.trim().strip_prefix("name: "))
                .unwrap();
            if name.starts_with("bar-logs-") || name == "served-texts" {
                continue;
            }
            let sweep = std::fs::read_to_string(root().join("scripts/artifact-sweep")).unwrap();
            let large = sweep
                .lines()
                .find(|l| l.starts_with("LARGE = ("))
                .expect("the sweep names the large artifacts");
            assert!(
                large.contains(&format!("\"{name}\"")),
                "{workflow}: {name} is uploaded and not named in the sweep's LARGE, so it is never deleted:\n{large}"
            );
            assert!(
                step.contains("retention-days: 1\n"),
                "{workflow}: {name} is large and is kept more than a day:\n{step}"
            );
        }
    }
}

/// The sweeper covers the runs that never reached their cleanup job, such as a run
/// cancelled by a newer push. It reads only ended runs' artifacts.
#[test]
fn the_sweeper_runs_every_hour_and_deletes_only_what_ended_runs_left() {
    let yaml = forgejo_workflow("artifact-sweep");
    assert!(
        yaml.lines()
            .any(|l| l.trim().starts_with("- cron: '") && l.contains("* * * *")),
        "{yaml}"
    );
    assert!(
        yaml.contains("scripts/artifact-sweep --finished --delete"),
        "{yaml}"
    );
    // A schedule has no inputs, so this default is what makes the hourly run delete.
    assert!(
        yaml.lines()
            .any(|l| l.trim() == "DELETE: ${{ forgejo.event.inputs.delete || 'true' }}"),
        "{yaml}"
    );
    assert!(yaml.contains("TOKEN: ${{ forgejo.token }}"), "{yaml}");
}

/// **A recipe that builds the workspace starts cargo without make's flags.** `make paid
/// PLAYBOOK=x` hands its recipe `MAKEFLAGS` with the variable after a double dash, and
/// cargo gives a build script the same text as `CARGO_MAKEFLAGS`; `tikv-jemalloc-sys`
/// runs `make` from its build script and fails on the `-j` it finds after the variable.
/// The bar takes the two variables out of its own environment, so the recipes that start
/// cargo themselves do the same through `env -u`.
#[test]
fn every_recipe_that_builds_the_workspace_starts_cargo_without_make_flags() {
    let mut seen = 0;
    for target in [
        "test",
        "lint",
        "build",
        "integration",
        "argument-coverage",
        "paid",
        "replay",
    ] {
        for line in dry_run(&[target]).lines() {
            let builds = ["cargo test", "cargo clippy", "cargo build", "cargo run"]
                .iter()
                .any(|call| line.contains(call));
            if !builds {
                continue;
            }
            seen += 1;
            assert!(
                line.trim_start().starts_with("env -u MAKEFLAGS -u MFLAGS "),
                "`make {target}` starts cargo with make's flags: {line}"
            );
        }
    }
    assert!(seen >= 7, "the recipes were not found: {seen}");
}
