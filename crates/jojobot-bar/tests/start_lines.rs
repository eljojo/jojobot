//! **A bar says, before it does anything, how long it is expected to take and
//! what a caller that runs it in the background has to do.** The real `bar`
//! binary runs against a stub `cargo` and a history directory the case seeds
//! with finished runs written by the bar's own recorder, so the expectation is
//! read from the shape the bar leaves, never from a made-up file.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use jojobot_bar::{Run, RunHeader};

mod support;

#[test]
fn work_branch_ci_requires_a_dispatch() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let workflow = fs::read_to_string(root.join(".forgejo/workflows/branch.yml")).unwrap();
    let triggers = workflow
        .split_once("\non:\n")
        .unwrap()
        .1
        .split_once("\nconcurrency:")
        .unwrap()
        .0;
    assert!(
        !triggers.lines().any(|line| line == "  push:"),
        "{triggers}"
    );
    assert!(
        triggers.lines().any(|line| line == "  workflow_dispatch:"),
        "{triggers}"
    );
    let pull_request =
        fs::read_to_string(root.join(".forgejo/workflows/pull-request.yml")).unwrap();
    assert!(
        pull_request.lines().any(|line| line == "  pull_request:"),
        "{pull_request}"
    );
}

#[test]
fn the_startup_branch_banner_waits_for_the_plan_to_select_jobs() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let text = fs::read_to_string(root.join(".forgejo/workflows/branch.yml")).unwrap();
    for name in ["static", "own-crates", "report", "rooms"] {
        let step = workflow_step(&workflow_job(&text, name), "Level");
        let out = support::output_fenced(
            Command::new("bash")
                .args(["-euc", &step])
                .env("BAR_WORKFLOW_JOBS", "report, rooms")
                .env("BAR_BOUNDARY_LEFT", "rooms, year"),
        )
        .unwrap();
        assert!(out.status.success(), "{name}: {out:?}");
        let banner = String::from_utf8_lossy(&out.stdout);
        assert!(banner.contains("selection: pending"), "{name}: {banner}");
        assert!(!banner.contains("workflow jobs:"), "{name}: {banner}");
    }
}

#[test]
fn the_startup_branch_banner_names_omitted_work_for_each_selection() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let text = fs::read_to_string(root.join(".forgejo/workflows/branch.yml")).unwrap();
    let left = text
        .lines()
        .find_map(|line| line.strip_prefix("  BAR_BOUNDARY_LEFT: "))
        .expect("the selected jobs must also decide what is left");
    let omitted = |job| {
        let condition = format!("forgejo.event.inputs.job == '{job}' && '");
        left.split(&condition)
            .nth(1)
            .unwrap()
            .split('\'')
            .next()
            .unwrap()
    };
    let both = left
        .rsplit("|| '")
        .next()
        .unwrap()
        .split('\'')
        .next()
        .unwrap();
    for (selection, words, report_left, rooms_left) in [
        ("report", omitted("report"), false, true),
        ("rooms", omitted("rooms"), true, false),
        ("default", both, false, false),
    ] {
        assert_eq!(
            words.contains("report"),
            report_left,
            "{selection}: {words}"
        );
        assert_eq!(words.contains("rooms"), rooms_left, "{selection}: {words}");
        assert!(words.contains("year"), "{selection}: {words}");
    }
    for job in support::jobs_with_a_bar(&text) {
        let banner = job.split("      - uses:").next().unwrap();
        assert!(banner.contains("$BAR_BOUNDARY_LEFT"), "{banner}");
    }
}

#[test]
fn the_startup_workflow_banner_precedes_checkout_and_its_plan_follows_checkout() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for workflow in ["branch", "pull-request", "targeted"] {
        let text = fs::read_to_string(root.join(format!(".forgejo/workflows/{workflow}.yml")))
            .expect("the workflow");
        for (index, job) in support::jobs_with_a_bar(&text).enumerate() {
            let starts: Vec<_> = job.match_indices("      - ").map(|(at, _)| at).collect();
            let steps: Vec<_> = starts
                .iter()
                .enumerate()
                .map(|(n, at)| &job[*at..starts.get(n + 1).copied().unwrap_or(job.len())])
                .collect();
            // The runner cleanup is the first step of every job (it frees a full
            // slot before anything is written); the banner is the second.
            assert!(
                steps[0].contains("JOJOBOT_PRE_JOB"),
                "{workflow}: {}",
                steps[0]
            );
            assert!(steps[1].contains("level:"), "{workflow}: {}", steps[1]);
            let checkout = steps
                .iter()
                .position(|s| s.contains("/checkout@"))
                .expect("the checkout step");
            assert!(checkout > 1, "{workflow}: checkout precedes the banner");
            let static_gate = matches!(workflow, "branch" | "pull-request") && index == 0;
            assert!(
                if static_gate {
                    steps[checkout + 1].contains("make static")
                } else {
                    steps[checkout + 1].contains(" plan ")
                        || (!job.contains("id: plan")
                            && (steps[checkout + 1].contains("make nix-build")
                                || steps[checkout + 1].contains("make flake-check")))
                },
                "{workflow}: first step after checkout is {}",
                steps[checkout + 1]
            );
        }
    }
}

#[test]
fn the_benchmark_story_step_applies_the_patch_and_keeps_the_story_exit_code() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let text = fs::read_to_string(root.join(".forgejo/workflows/pull-request.yml")).unwrap();
    let step = workflow_step(&workflow_job(&text, "benchmark"), "Benchmark story");
    for exit in [0, 7] {
        let dir = scratch();
        fs::create_dir_all(dir.join("crates/jojobot-bar/benchmark")).unwrap();
        fs::write(dir.join("a.txt"), "before\n").unwrap();
        fs::write(
            dir.join("crates/jojobot-bar/benchmark/one-field.patch"),
            "diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@ -1 +1 @@\n-before\n+after\n",
        )
        .unwrap();
        support::write_executable(
            &dir.join("nix"),
            "#!/bin/sh\nprintf '%s\\n' \"$*\" > argv.log\ntest \"$(cat a.txt)\" = after || exit 99\nexit \"$STORY_EXIT\"\n",
        );
        let out = support::output_fenced(
            Command::new("bash")
                .args(["-euc", &step])
                .current_dir(&dir)
                .env("STORY_EXIT", exit.to_string())
                .env(
                    "PATH",
                    format!("{}:{}", dir.display(), std::env::var("PATH").unwrap()),
                ),
        )
        .unwrap();
        assert_eq!(out.status.code(), Some(exit), "{out:?}");
        assert_eq!(fs::read_to_string(dir.join("a.txt")).unwrap(), "after\n");
        assert_eq!(
            fs::read_to_string(dir.join("argv.log")).unwrap(),
            "develop -c make narrow CRATE=jojobot FILTER=a_claim_carries_a_kiln_label\n"
        );
        fs::remove_dir_all(dir).unwrap();
    }
}

fn workflow_job(text: &str, name: &str) -> String {
    let marker = format!("\n  {name}:\n");
    text.split_once(&marker)
        .unwrap_or_else(|| panic!("missing {name} job"))
        .1
        .lines()
        .take_while(|line| line.is_empty() || line.starts_with("    ") || line.starts_with("  #"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn workflow_step(job: &str, name: &str) -> String {
    // The step runs from its name line to the next step's dash; its script is the
    // block under `run: |`, wherever that key sits among the step's others.
    let step: Vec<&str> = job
        .lines()
        .skip_while(|line| *line != format!("      - name: {name}"))
        .skip(1)
        .take_while(|line| !line.starts_with("      - "))
        .collect();
    let run = step
        .iter()
        .position(|line| *line == "        run: |")
        .expect("named shell step");
    step[run + 1..]
        .iter()
        .take_while(|line| line.starts_with("          "))
        .map(|line| &line[10..])
        .collect::<Vec<_>>()
        .join("\n")
}

/// **A step's script is the same whatever keys the forge lets sit between its
/// name and its `run`.** `env`, `if`, `with` and `shell` are all legal there,
/// so a reader that needs `run: |` on the very next line breaks on a harmless
/// reorder. The step is the real one from the workflow, with a key put in.
#[test]
fn a_steps_script_is_read_past_the_keys_between_its_name_and_run() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let text = fs::read_to_string(root.join(".forgejo/workflows/branch.yml")).unwrap();
    let gate = workflow_job(&text, "static");
    let named = "      - name: Build-free gates\n";
    assert_eq!(gate.matches(named).count(), 1, "{gate}");
    let keyed = gate.replace(
        named,
        &format!("{named}        env:\n          PADDING: one\n"),
    );
    assert_ne!(keyed, gate);
    let script = workflow_step(&gate, "Build-free gates");
    assert!(script.contains("make static"), "{script}");
    assert_eq!(workflow_step(&keyed, "Build-free gates"), script);
}

/// The branch's first crate verdict runs beside the other jobs on its own base,
/// on a dispatch that names no job. A dispatch that names a job reruns that job
/// alone.
#[test]
fn the_own_crates_job_runs_dev_on_a_full_dispatch_without_waiting_for_another_job() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let text = fs::read_to_string(root.join(".forgejo/workflows/branch.yml")).unwrap();
    let job = workflow_job(&text, "own-crates");
    let (routing, steps) = job.split_once("    steps:\n").expect("own-crates steps");
    assert!(
        routing
            .lines()
            .any(|line| line.trim() == "if: ${{ forgejo.event.inputs.job == '' }}"),
        "own-crates runs on a dispatch that names no job: {routing}"
    );
    assert!(
        !routing
            .lines()
            .any(|line| line.trim().starts_with("needs:")),
        "own-crates starts without waiting for another job: {routing}"
    );
    let step = steps
        .split_once("      - name: Touched crates\n")
        .expect("the touched-crates step")
        .1
        .split("\n      - ")
        .next()
        .unwrap();
    let (run, env) = step.split_once("        env:\n").expect("step environment");
    for wanted in [
        "if: ${{ steps.plan.outputs.fast != 'true' }}",
        "run: scripts/stop-with-siblings nix develop -c make dev",
    ] {
        assert!(run.lines().any(|line| line.trim() == wanted), "{step}");
    }
    for wanted in ["BAR_OWN_CRATES: '1'", "SIZE_BASE: main"] {
        assert!(env.lines().any(|line| line.trim() == wanted), "{step}");
    }
}

/// **The own-crates job has the deployed store its upgrade-gate cases read.** It
/// prepares the store with the step the report job uses, before its tests, and
/// names the same directory to them. It does so only when its plan asks for the
/// store, and a host with no recording has the time the boot-store job has to
/// make one.
#[test]
fn the_own_crates_job_prepares_the_deployed_store_as_the_report_job_does() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let text = fs::read_to_string(root.join(".forgejo/workflows/branch.yml")).unwrap();
    let steps = |job: &str| -> Vec<String> {
        workflow_job(&text, job)
            .lines()
            .filter(|line| !line.trim_start().starts_with('#'))
            .collect::<Vec<_>>()
            .join("\n")
            .split("\n      - ")
            .map(|step| step.trim_end().to_string())
            .collect()
    };
    let at = |steps: &[String], wanted: &str| -> usize {
        steps
            .iter()
            .position(|step| step.contains(wanted))
            .unwrap_or_else(|| panic!("no step with {wanted}: {steps:#?}"))
    };
    let (own, report) = (steps("own-crates"), steps("report"));
    let prepares = at(&own, "scripts/prepare-upgrade-fixture");
    let tests = at(&own, "make dev");
    assert!(prepares < tests, "the store must come before the tests");
    let asked = own[prepares].replace(
        "if: ${{ steps.plan.outputs.fast != 'true' && steps.plan.outputs.store == 'true' }}",
        "if: ${{ steps.plan.outputs.fast != 'true' }}",
    );
    assert_ne!(asked, own[prepares], "the plan's answer is not read");
    assert_eq!(
        asked,
        report[at(&report, "scripts/prepare-upgrade-fixture")]
    );
    // The plan reads the branch as `make dev` does, or it answers for another selection.
    let plan = &own[at(&own, "plan own-crates")];
    assert!(plan.contains("id: plan"), "{plan}");
    let asks = plan
        .lines()
        .find(|line| line.contains("plan own-crates"))
        .unwrap();
    for setting in ["BAR_OWN_CRATES=1", "SIZE_BASE=main"] {
        assert!(asks.contains(setting), "{asks}");
    }
    let minutes = |job: &str| -> u32 {
        workflow_job(&text, job)
            .lines()
            .find_map(|line| line.trim().strip_prefix("timeout-minutes: "))
            .and_then(|minutes| minutes.parse().ok())
            .expect("the job's timeout")
    };
    assert!(minutes("own-crates") >= minutes("boot-store"));
    let directory = |step: &str| -> Option<String> {
        step.lines()
            .find(|line| line.trim_start().starts_with("UPGRADE_FIXTURE_DIR:"))
            .map(|line| line.trim().to_string())
    };
    assert!(directory(&own[prepares]).is_some(), "{}", own[prepares]);
    assert_eq!(directory(&own[tests]), directory(&own[prepares]));
}

#[test]
fn the_startup_static_gate_stops_expensive_jobs_before_they_start() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for (workflow, dependents) in [
        ("branch", &["boot-store", "rooms"][..]),
        (
            "pull-request",
            &["build", "boot-store", "nix-build", "flake-check"][..],
        ),
    ] {
        let text =
            fs::read_to_string(root.join(format!(".forgejo/workflows/{workflow}.yml"))).unwrap();
        let gate = workflow_job(&text, "static");
        let first_job = text
            .split_once("\njobs:\n")
            .unwrap()
            .1
            .lines()
            .find(|line| {
                line.starts_with("  ") && !line.starts_with("    ") && !line.starts_with("  #")
            });
        assert_eq!(first_job, Some("  static:"), "{workflow}");
        assert!(!gate.contains("id: plan"), "{workflow}: {gate}");
        let cheap = gate.find("make static").expect("the build-free gate");
        let oracle = gate
            .find("name: Served text changes")
            .expect("the served text step");
        assert!(cheap < oracle, "{workflow}: {gate}");
        assert!(!gate[..cheap].contains("cargo test"), "{workflow}: {gate}");
        for name in dependents {
            let job = workflow_job(&text, name);
            assert!(
                job.lines().any(|line| line == "    needs: static"),
                "{workflow}/{name}: {job}"
            );
        }
        // **The jobs that read the boot store wait for it as well**: the report job
        // on the branch, the check job on the pull request. The store job itself
        // waits for static only, so a red static gate still stops it first.
        if workflow == "branch" {
            assert!(workflow_job(&text, "report").contains("    needs: [static, boot-store]"));
        }
        if workflow == "pull-request" {
            for (name, needs) in [
                ("check", "    needs: [static, build, boot-store]"),
                ("rooms", "    needs: [static, build]"),
                ("year", "    needs: [static, build]"),
            ] {
                assert!(workflow_job(&text, name).contains(needs), "{name}");
            }
        }
        let dir = scratch();
        support::write_executable(&dir.join("nix"), "#!/bin/sh\nshift 2\nexec \"$@\"\n");
        support::write_executable(
            &dir.join("make"),
            "#!/bin/sh\necho \"fmt-check: $STATIC_STATE\"\ntest \"$STATIC_STATE\" = ok\n",
        );
        for (state, success) in [("ok", true), ("FAILED", false)] {
            let out = support::output_fenced(
                Command::new("bash")
                    .args(["-euc", &workflow_step(&gate, "Build-free gates")])
                    .current_dir(&dir)
                    .env("STATIC_STATE", state)
                    .env(
                        "PATH",
                        format!("{}:{}", dir.display(), std::env::var("PATH").unwrap()),
                    ),
            )
            .unwrap();
            assert_eq!(out.status.success(), success, "{workflow}/{state}: {out:?}");
            assert!(
                String::from_utf8_lossy(&out.stdout).contains(&format!("fmt-check: {state}")),
                "the job must print its refusal: {out:?}"
            );
        }
        fs::remove_dir_all(dir).unwrap();
    }
}

/// **The served text step renders against the base the job measures from**, and
/// prints what the script said with the script's exit code, so a text that cannot
/// be built is red. Both workflows run the same step and keep the head's texts.
#[test]
fn the_served_text_step_runs_the_script_and_keeps_its_exit_code() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut same_step = None;
    for workflow in ["branch", "pull-request"] {
        let text =
            fs::read_to_string(root.join(format!(".forgejo/workflows/{workflow}.yml"))).unwrap();
        let gate = workflow_job(&text, "static");
        assert!(
            gate.contains("path: target/served-texts/head/*"),
            "{workflow}: {gate}"
        );
        let step = workflow_step(&gate, "Served text changes");
        if let Some(previous) = &same_step {
            assert_eq!(previous, &step, "the two workflows must show the same");
        }
        same_step = Some(step.clone());
        let dir = scratch();
        support::write_executable(&dir.join("nix"), "#!/bin/sh\nshift 2\nexec \"$@\"\n");
        support::write_executable(
            &dir.join("python3"),
            "#!/bin/sh\necho \"$*\" >> argv.log\necho 'the script ran'\nexit \"$SCRIPT_EXIT\"\n",
        );
        for exit in [0, 1] {
            fs::write(dir.join("argv.log"), "").unwrap();
            let out = support::output_fenced(
                Command::new("bash")
                    .args(["-euc", &step])
                    .current_dir(&dir)
                    .env("SCRIPT_EXIT", exit.to_string())
                    .env("SIZE_BASE", "alpha-base")
                    .env(
                        "PATH",
                        format!("{}:{}", dir.display(), std::env::var("PATH").unwrap()),
                    ),
            )
            .unwrap();
            assert_eq!(out.status.code(), Some(exit), "{workflow}: {out:?}");
            assert!(
                String::from_utf8_lossy(&out.stdout).contains("the script ran"),
                "the log is printed: {out:?}"
            );
            let calls = fs::read_to_string(dir.join("argv.log")).unwrap();
            assert_eq!(
                calls.trim(),
                "scripts/served-texts changes alpha-base",
                "{workflow}: {calls}"
            );
        }
        fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn ci_static_jobs_have_a_bounded_timeout() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for workflow in ["branch", "pull-request"] {
        let text =
            fs::read_to_string(root.join(format!(".forgejo/workflows/{workflow}.yml"))).unwrap();
        assert!(
            workflow_job(&text, "static")
                .lines()
                .any(|line| line == "    timeout-minutes: 120")
        );
    }
}

#[test]
fn ci_required_statuses_fail_when_static_did_not_succeed() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let text = fs::read_to_string(root.join(".forgejo/workflows/pull-request.yml")).unwrap();
    let dir = scratch();
    for name in ["check", "rooms", "year"] {
        let job = workflow_job(&text, name);
        assert!(
            job.lines()
                .any(|line| line.starts_with("    if: ${{ always()")),
            "{name}: {job}"
        );
        let needs = if name == "check" {
            "    needs: [static, build, boot-store]"
        } else {
            "    needs: [static, build]"
        };
        assert!(job.contains(needs), "{job}");
        let step = workflow_step(&job, "Level");
        assert!(step.contains("${{ needs.static.result }}"), "{step}");
        assert!(step.contains("${{ needs.build.result }}"), "{step}");
        for (static_result, build_result, success) in [
            ("success", "success", true),
            ("failure", "skipped", false),
            ("skipped", "skipped", false),
            ("cancelled", "skipped", false),
            ("success", "failure", false),
        ] {
            let rendered = step
                .replace("${{ needs.static.result }}", static_result)
                .replace("${{ needs.build.result }}", build_result)
                .replace("${{ needs.boot-store.result }}", "success");
            let out = support::output_fenced(
                Command::new("bash")
                    .args(["-euc", &rendered])
                    .current_dir(&dir)
                    .env("BAR_WORKFLOW_JOBS", "static, build, check, rooms, year"),
            )
            .unwrap();
            assert_eq!(out.status.success(), success, "{name}: {out:?}");
            let text = String::from_utf8_lossy(&out.stdout);
            assert!(text.starts_with("level:"), "{text}");
            if static_result != "success" {
                assert!(text.contains("static prerequisite"), "{text}");
            }
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn full_dispatch_uses_the_pull_request_boundary_jobs_and_a_separate_group() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let text = fs::read_to_string(root.join(".forgejo/workflows/pull-request.yml")).unwrap();
    assert!(
        text.split("concurrency:")
            .next()
            .unwrap()
            .contains("  workflow_dispatch:"),
        "{text}"
    );
    let group = text
        .lines()
        .find(|line| line.trim().starts_with("group:"))
        .unwrap();
    assert!(
        group.contains("forgejo.event_name") && group.contains("forgejo.ref"),
        "{group}"
    );
    for command in [
        "make bundle CI_ROOT=",
        "make check CI_ROOT=",
        "make rooms CI_ROOT=",
        "make year CI_ROOT=",
    ] {
        assert!(text.contains(command), "missing {command}");
    }
    // Checkout's default is the dispatched ref/SHA. A second input must not
    // run a different tree while the forge records the event's SHA as proof.
    assert!(!text.contains("          ref:"), "{text}");
}

#[test]
fn targeted_dispatch_requires_a_crate_and_a_filter_list_and_never_full_proof() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let text = fs::read_to_string(root.join(".forgejo/workflows/targeted.yml"))
        .expect("targeted workflow");
    assert!(
        text.contains("  workflow_dispatch:")
            && !text.contains("  push:")
            && !text.contains("  pull_request:"),
        "{text}"
    );
    // The crate is required; the list is a FILTER or a LIST file, so neither is.
    for (input, wanted) in [("crate", true), ("FILTER", false), ("LIST", false)] {
        let heading = format!("      {input}:");
        let required = text
            .lines()
            .skip_while(|line| *line != heading)
            .skip(1)
            .take_while(|line| line.starts_with("        "))
            .any(|line| line.trim() == "required: true");
        assert_eq!(required, wanted, "{input}: {text}");
    }
    assert!(
        text.contains("-- plan targeted \"$CRATE\" \"$FILTER\" \"$LIST\""),
        "{text}"
    );
    // The run takes the list the plan resolved, not the raw input.
    assert!(
        text.contains("make narrow CRATE=\"$CRATE\" FILTER=\"$TARGETED_FILTER\""),
        "{text}"
    );
    assert!(text.contains("\"$TARGETED_FIXTURE\" = true"), "{text}");
    assert!(
        !text.contains("make report")
            && !text.contains("make nix-build")
            && !text.contains("make flake-check"),
        "{text}"
    );
    let group = text
        .lines()
        .find(|s| s.trim().starts_with("group:"))
        .unwrap();
    assert!(
        group.contains("forgejo.ref")
            && group.contains("inputs.crate")
            && group.contains("inputs.FILTER")
            && group.contains("inputs.LIST"),
        "{group}"
    );
}

/// The selected cases receive the server in the target directory narrow builds.
#[test]
fn targeted_dispatch_passes_the_built_server_to_selected_cases() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let text = fs::read_to_string(root.join(".forgejo/workflows/targeted.yml")).unwrap();
    let step = workflow_step(&workflow_job(&text, "targeted"), "Selected cases");
    for target in [None, Some("cargo-target"), Some("absolute")] {
        let dir = scratch();
        let built = match target {
            None => dir.join("target"),
            Some("absolute") => dir.join("elsewhere"),
            Some(path) => dir.join(path),
        };
        fs::create_dir_all(built.join("debug")).unwrap();
        fs::write(built.join("debug/jojobot"), "current head").unwrap();
        support::write_executable(
            &dir.join("nix"),
            "#!/bin/sh\nset -eu\nprintf '%s\\n' \"$*\" > argv.log\ncat \"$JOJOBOT_BIN\" > selected-server\nprintf '%s\\n' \"$JOJOBOT_BIN\" > selected-path\nexit \"$CASE_EXIT\"\n",
        );
        for exit in [0, 7] {
            let mut command = Command::new("bash");
            command
                .args(["-euc", &step])
                .current_dir(&dir)
                .env("CRATE", "jojobot")
                .env(
                    "TARGETED_FILTER",
                    "the_current_binary_boots_on_the_last_deployed_store",
                )
                .env("CASE_EXIT", exit.to_string())
                .env("JOJOBOT_BIN", "/stale/jojobot")
                .env(
                    "PATH",
                    format!("{}:{}", dir.display(), std::env::var("PATH").unwrap()),
                );
            match target {
                None => {
                    command.env_remove("CARGO_TARGET_DIR");
                }
                Some("absolute") => {
                    command.env("CARGO_TARGET_DIR", &built);
                }
                Some(path) => {
                    command.env("CARGO_TARGET_DIR", path);
                }
            }
            let out = support::output_fenced(&mut command).unwrap();
            assert_eq!(out.status.code(), Some(exit), "{target:?}: {out:?}");
            assert_eq!(
                fs::read_to_string(dir.join("selected-server")).unwrap(),
                "current head"
            );
            assert_eq!(
                fs::read_to_string(dir.join("selected-path"))
                    .unwrap()
                    .trim(),
                built.join("debug/jojobot").to_str().unwrap()
            );
            assert_eq!(
                fs::read_to_string(dir.join("argv.log")).unwrap(),
                "develop -c make narrow CRATE=jojobot FILTER=the_current_binary_boots_on_the_last_deployed_store\n"
            );
        }
        fs::remove_dir_all(dir).unwrap();
    }
}

/// **A targeted dispatch regenerates the kept ledger when it is asked to**, with
/// the ledger test's own `LEDGER_UPDATE` switch, and returns the file it wrote. The
/// switch is read by presence, so a run that did not ask must not carry it at all.
#[test]
fn targeted_dispatch_regenerates_the_kept_ledger_on_request() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let text = fs::read_to_string(root.join(".forgejo/workflows/targeted.yml")).unwrap();
    let inputs = text.split_once("\nconcurrency:").unwrap().0;
    assert!(inputs.contains("\n      ledger_update:\n"), "{inputs}");
    let job = workflow_job(&text, "targeted");
    assert!(
        job.contains(
            "LEDGER_REQUESTED: ${{ forgejo.event.inputs.ledger_update == 'true' && '1' || '0' }}"
        ),
        "{job}"
    );
    let step = workflow_step(&job, "Selected cases");
    for (requested, seen) in [(Some("1"), "1"), (Some("0"), "unset"), (None, "unset")] {
        let dir = scratch();
        let kept = dir.join("crates/jojobot-exercise/ledger/room-assertions.tsv");
        fs::create_dir_all(kept.parent().unwrap()).unwrap();
        fs::write(&kept, "kept\n").unwrap();
        // The stand-in writes the ledger as the writer does when the switch is set.
        support::write_executable(
            &dir.join("nix"),
            "#!/bin/sh\nprintf '%s' \"${LEDGER_UPDATE-unset}\" > ledger-switch\n\
             [ -z \"${LEDGER_UPDATE+set}\" ] || printf 'made\\n' > crates/jojobot-exercise/ledger/room-assertions.tsv\n",
        );
        let mut command = Command::new("bash");
        command
            .args(["-euc", &step])
            .current_dir(&dir)
            .env("CRATE", "jojobot-exercise")
            .env(
                "TARGETED_FILTER",
                "the_kept_ledger_is_the_one_the_shipped_rooms_make",
            )
            .env_remove("LEDGER_UPDATE")
            .env(
                "PATH",
                format!("{}:{}", dir.display(), std::env::var("PATH").unwrap()),
            );
        match requested {
            Some(value) => command.env("LEDGER_REQUESTED", value),
            None => command.env_remove("LEDGER_REQUESTED"),
        };
        let out = support::output_fenced(&mut command).unwrap();
        assert!(out.status.success(), "{requested:?}: {out:?}");
        assert_eq!(
            fs::read_to_string(dir.join("ledger-switch")).unwrap(),
            seen,
            "{requested:?}"
        );
        fs::remove_dir_all(dir).unwrap();
    }
    // The file the switch rewrites is the one the run returns.
    let ledger = "crates/jojobot-exercise/ledger/room-assertions.tsv";
    assert!(root.join(ledger).is_file());
    let upload: Vec<&str> = job
        .lines()
        .skip_while(|line| *line != "      - name: Return the regenerated ledger")
        .skip(1)
        .take_while(|line| !line.starts_with("      - "))
        .collect();
    assert!(
        upload.contains(
            &"        if: ${{ success() && forgejo.event.inputs.ledger_update == 'true' }}"
        ) && upload.contains(&format!("          path: {ledger}").as_str())
            && upload.contains(&"          if-no-files-found: error"),
        "{upload:?}"
    );
    let group = text
        .lines()
        .find(|s| s.trim().starts_with("group:"))
        .unwrap();
    assert!(group.contains("inputs.ledger_update"), "{group}");
}

/// **A ledger update refuses a selection that never wrote the ledger.** The upload
/// returns whatever file is there, so a selection without the writer would return
/// the checked-in ledger as if it were regenerated.
#[test]
fn a_ledger_update_refuses_a_selection_that_did_not_write_the_ledger() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let text = fs::read_to_string(root.join(".forgejo/workflows/targeted.yml")).unwrap();
    let step = workflow_step(&workflow_job(&text, "targeted"), "Selected cases");
    let ledger = "crates/jojobot-exercise/ledger/room-assertions.tsv";
    for (writes, passes) in [(true, true), (false, false)] {
        let dir = scratch();
        fs::create_dir_all(dir.join(ledger).parent().unwrap()).unwrap();
        fs::write(dir.join(ledger), "kept\n").unwrap();
        let nix = if writes {
            format!("#!/bin/sh\nprintf 'made\\n' > {ledger}\n")
        } else {
            "#!/bin/sh\nexit 0\n".to_string()
        };
        support::write_executable(&dir.join("nix"), &nix);
        let out = support::output_fenced(
            Command::new("bash")
                .args(["-euc", &step])
                .current_dir(&dir)
                .env("CRATE", "jojobot-exercise")
                .env("TARGETED_FILTER", "every_row_has_all_its_columns")
                .env("LEDGER_REQUESTED", "1")
                .env_remove("LEDGER_UPDATE")
                .env(
                    "PATH",
                    format!("{}:{}", dir.display(), std::env::var("PATH").unwrap()),
                ),
        )
        .unwrap();
        assert_eq!(out.status.success(), passes, "writes {writes}: {out:?}");
        fs::remove_dir_all(dir).unwrap();
    }
}

/// **A cold recording of the deployed store outlasts an ordinary targeted run**, so
/// a dispatch that asks for a recording or for a ledger update is given the time
/// the gate's own recording job has, and every other dispatch keeps the short limit.
#[test]
fn targeted_dispatch_gives_a_recording_or_a_ledger_update_the_gate_recording_jobs_time() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let text = fs::read_to_string(root.join(".forgejo/workflows/targeted.yml")).unwrap();
    let inputs = text.split_once("\nconcurrency:").unwrap().0;
    assert!(inputs.contains("\n      recording:\n"), "{inputs}");
    let gate = fs::read_to_string(root.join(".forgejo/workflows/pull-request.yml")).unwrap();
    let gate_limit = workflow_job(&gate, "boot-store")
        .lines()
        .find_map(|line| line.trim().strip_prefix("timeout-minutes: "))
        .unwrap()
        .to_string();
    let limit = workflow_job(&text, "targeted")
        .lines()
        .find_map(|line| line.trim().strip_prefix("timeout-minutes: "))
        .unwrap()
        .to_string();
    assert_eq!(
        limit,
        format!(
            "${{{{ (forgejo.event.inputs.recording == 'true' || forgejo.event.inputs.ledger_update == 'true') && {gate_limit} || 60 }}}}"
        )
    );
}

/// **A targeted run's FILTER is a list of test-name substrings** separated by
/// spaces: one item, several items, and a run of spaces between them are taken;
/// an empty list, any other whitespace, and an item that could become a make
/// expansion, shell syntax or a libtest option are refused.
#[test]
fn targeted_dispatch_plan_takes_a_list_of_filters_and_refuses_an_unsafe_one() {
    let dir = scratch();
    for (krate, filter, success) in [
        ("jojobot-adapters", "dolt_case", true),
        ("jojobot-adapters", "one two", true),
        ("jojobot-adapters", "one  two::three", true),
        ("jojobot-adapters", "", false),
        ("jojobot-adapters", "   ", false),
        ("jojobot-adapters", "one\ttwo", false),
        ("jojobot-adapters", "one\ntwo", false),
        ("jojobot-adapters", "one -x", false),
        ("jojobot-adapters", "one $(command)", false),
        ("../outside", "case", false),
        ("jojobot-adapters", "$(command)", false),
    ] {
        let out =
            support::output_fenced(&mut bar(&dir, &["plan", "targeted", krate, filter])).unwrap();
        assert_eq!(out.status.success(), success, "{krate}, {filter}: {out:?}");
        if success {
            let text = String::from_utf8_lossy(&out.stdout);
            assert!(
                text.starts_with("level: boundary, targeted") && text.contains(filter),
                "{text}"
            );
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

/// **A targeted run takes a list from a file in the repository when the dispatch names
/// one**, because the forge refuses a FILTER input of about 250 characters or more.
/// The file's lines are the items; the plan hands the later steps the one list they
/// run, and refuses a path that leaves the repository, a file that is missing or
/// empty, an item that is unsafe, and a dispatch that gives a FILTER as well.
#[test]
fn targeted_dispatch_plan_reads_a_long_list_from_a_file_in_the_repository() {
    let dir = scratch();
    let long: Vec<String> = (0..30)
        .map(|n| format!("a_case_with_a_long_name_{n}"))
        .collect();
    fs::write(dir.join("list.txt"), long.join("\n") + "\n").unwrap();
    fs::write(dir.join("empty.txt"), "\n\n").unwrap();
    fs::write(dir.join("unsafe.txt"), "fine\n$(command)\n").unwrap();
    // Each of these is one line a list file must not carry into GITHUB_ENV or make.
    for (name, text) in [
        ("comment.txt", "fine\n# a comment\n"),
        ("crlf.txt", "fine\r\nalso\r\n"),
        ("semicolon.txt", "fine;other\n"),
        ("assignment.txt", "fine\nNAME=value\n"),
    ] {
        fs::write(dir.join(name), text).unwrap();
    }
    // A link inside the checkout that points outside it, to a file that would be a
    // good list: only the path check refuses it, and no item does.
    let elsewhere = scratch();
    fs::write(elsewhere.join("list.txt"), "fine\n").unwrap();
    std::os::unix::fs::symlink(elsewhere.join("list.txt"), dir.join("outside.txt")).unwrap();
    let plan = |filter: &str, list: &str| {
        let env = dir.join("github_env");
        let _ = fs::remove_file(&env);
        let mut command = bar(
            &dir,
            &["plan", "targeted", "jojobot-adapters", filter, list],
        );
        command.env("GITHUB_ENV", &env);
        let out = support::output_fenced(&mut command).unwrap();
        (
            out.status.success(),
            fs::read_to_string(&env).unwrap_or_default(),
        )
    };
    let (ok, env) = plan("", "list.txt");
    assert!(ok);
    assert_eq!(
        env.lines().next(),
        Some(format!("TARGETED_FILTER={}", long.join(" ")).as_str())
    );
    assert!(long.join(" ").len() > 250);
    for (filter, list) in [
        ("one", "list.txt"),
        ("", "../list.txt"),
        ("", "/etc/passwd"),
        ("", "missing.txt"),
        ("", "empty.txt"),
        ("", "unsafe.txt"),
        ("", "comment.txt"),
        ("", "crlf.txt"),
        ("", "semicolon.txt"),
        ("", "assignment.txt"),
        ("", "outside.txt"),
    ] {
        let (ok, env) = plan(filter, list);
        assert!(!ok && env.is_empty(), "{filter:?}, {list:?}: {env:?}");
    }
    let (ok, env) = plan("one two", "");
    assert!(ok);
    assert_eq!(env.lines().next(), Some("TARGETED_FILTER=one two"));
    fs::remove_dir_all(dir).unwrap();
    fs::remove_dir_all(elsewhere).unwrap();
}

/// Only selected cases that read the deployed store need its recording.
#[test]
fn targeted_dispatch_plan_prepares_only_selected_deployed_store_cases() {
    let dir = scratch();
    let gate = dir.join("crates/jojobot/tests/upgrade_gate");
    fs::create_dir_all(&gate).unwrap();
    let pure = "only_the_recorded_r1_values_are_expected_warnings";
    let stored_name = "the_current_binary_boots_on_the_last_deployed_store";
    let stored = "fixture::the_current_binary_boots_on_the_last_deployed_store";
    let snapshot =
        "fixture::the_current_binary_boots_quiet_over_the_recording_with_its_log_and_snapshot";
    let death = "deaths::the_marker_stands_and_the_change_has_not_landed";
    fs::write(
        gate.join("recorded_r1.rs"),
        format!("fn {pure}() {{}}\nfn {stored_name}() {{}}\n"),
    )
    .unwrap();
    let fixture = |krate: &str, filter: &str| {
        let env = dir.join("github_env");
        let _ = fs::remove_file(&env);
        let mut command = bar(&dir, &["plan", "targeted", krate, filter]);
        support::write_loop_cargo(
            &dir.join("cargo"),
            &format!(
                "#!/bin/sh\nprintf '%s\\n' '{pure}: test' '{stored}: test' '{snapshot}: test' '{death}: test'\n"
            ),
        );
        command.env("GITHUB_ENV", &env);
        let output = support::output_fenced(&mut command).unwrap();
        assert!(output.status.success(), "{output:?}");
        fs::read_to_string(&env)
            .unwrap()
            .lines()
            .find_map(|line| line.strip_prefix("TARGETED_FIXTURE=").map(str::to_string))
    };
    for (krate, filter, needed) in [
        ("jojobot", pure.to_string(), false),
        ("jojobot", stored.to_string(), true),
        ("jojobot", snapshot.to_string(), true),
        ("jojobot", format!("{pure} {stored}"), true),
        ("jojobot", "the_current_binary".to_string(), true),
        ("jojobot", death.to_string(), true),
        ("jojobot", "the_marker_stands".to_string(), true),
        (
            "jojobot",
            "an_unrelated_case another_one".to_string(),
            false,
        ),
        ("jojobot-adapters", stored.to_string(), false),
    ] {
        assert_eq!(
            fixture(krate, &filter).as_deref(),
            Some(if needed { "true" } else { "false" }),
            "{krate} {filter}"
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

/// **A targeted run builds no grown store, so its plan refuses a selection that
/// restores one**, naming the cases, and hands the later steps nothing. The names are
/// read from the measures' own source: a case added there is refused too.
#[test]
fn targeted_dispatch_plan_refuses_the_cases_that_restore_the_grown_store() {
    let source = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../jojobot/tests/boot_measures.rs"),
    )
    .unwrap();
    let mut current = None;
    let mut stored = Vec::new();
    for line in source.lines() {
        if let Some(rest) = line.strip_prefix("async fn ") {
            current = rest.split('(').next();
        } else if line.starts_with("    case(\"")
            || line.contains("restored_store(\"jojobot-measure-")
        {
            stored.extend(current.take());
        }
    }
    assert_eq!(stored.len(), 6, "{stored:?}");

    let dir = scratch();
    let other = "a_case_that_restores_nothing";
    let plan = |filter: &str| {
        let env = dir.join("github_env");
        let _ = fs::remove_file(&env);
        let mut command = bar(&dir, &["plan", "targeted", "jojobot", filter]);
        let listing: Vec<String> = stored
            .iter()
            .copied()
            .chain([other])
            .map(|name| format!("'{name}: test'"))
            .collect();
        support::write_loop_cargo(
            &dir.join("cargo"),
            &format!("#!/bin/sh\nprintf '%s\\n' {}\n", listing.join(" ")),
        );
        command.env("GITHUB_ENV", &env);
        let output = support::output_fenced(&mut command).unwrap();
        (
            output.status.success(),
            fs::read_to_string(&env).unwrap_or_default(),
            String::from_utf8_lossy(&output.stderr).into_owned(),
        )
    };
    for name in &stored {
        let (ok, env, stderr) = plan(&format!("{other} {name}"));
        assert!(!ok && env.is_empty(), "{name}: {env:?}");
        assert!(stderr.contains(name), "{name}: {stderr}");
        assert!(!stderr.contains(other), "{name}: {stderr}");
    }
    let (ok, env, stderr) = plan(other);
    assert!(ok && !env.is_empty(), "{stderr}");
    fs::remove_dir_all(dir).unwrap();
}

/// **The weekly run grows the store afresh**, from the store the full runs grow
/// it from, so a growth that a change breaks fails within a week.
#[test]
fn the_weekly_run_grows_the_store_afresh() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let read = |name: &str| fs::read_to_string(root.join(".forgejo/workflows").join(name)).unwrap();
    let text = read("weekly.yml");
    let job = workflow_job(&text, "fresh-growth");
    let lines: Vec<&str> = job.lines().map(str::trim).collect();
    for wanted in [
        "run: nix develop -c python3 scripts/prepare-upgrade-fixture",
        "run: nix develop -c python3 scripts/prepare-boot-store --fresh",
        "BOOT_STORE_DIR: target/boot-store",
    ] {
        assert!(lines.contains(&wanted), "missing {wanted}: {job}");
    }
    let fixtures = |job: &str| -> BTreeSet<String> {
        job.lines()
            .map(str::trim)
            .filter(|line| line.starts_with("UPGRADE_FIXTURE_DIR:"))
            .map(str::to_owned)
            .collect()
    };
    let gate = read("pull-request.yml");
    let store = workflow_job(&gate, "boot-store");
    assert_eq!(fixtures(&job), fixtures(&store), "{job}");
    // **The cache of the grown store is per host**, so the job takes the runner
    // label that the full runs take.
    let runner = |job: &str| {
        job.lines()
            .map(str::trim)
            .find(|line| line.starts_with("runs-on:"))
            .map(str::to_owned)
    };
    assert_eq!(runner(&job), runner(&store), "{job}");
}

/// A `cargo` that lists no test binary and succeeds at everything else. The
/// cases are about the first lines the bar prints, not about any test.
fn write_cargo(dir: &Path) -> PathBuf {
    let path = dir.join("cargo");
    let script = r#"#!/bin/sh
case " $* " in
  *" --no-run "*) exit 0 ;;
esac
exit 0
"#;
    support::write_executable(&path, script);
    path
}

fn scratch() -> PathBuf {
    let dir = std::env::temp_dir().join(jojobot_bar::scratch::name("jojobot-bar-start-lines"));

    fs::create_dir_all(&dir).expect("scratch dir");
    dir
}

fn bar(dir: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_jojobot-bar"));
    command
        .args(args)
        .current_dir(dir)
        .env("TMPDIR", dir)
        .env("CARGO", write_cargo(dir))
        .env("BAR_HISTORY_DIR", dir.join("history"))
        .env_remove("BAR_JOBS");
    command
}

/// **Leave one finished run of a level in the history**, as the bar leaves it:
/// a header written when the run began and written again with its end.
fn seed_finished_run(dir: &Path, level: &str, n: u32, started_at: &str, ended_at: &str) {
    let run = Run::begin(
        &dir.join("history"),
        RunHeader {
            run_id: format!("seed-{level}-{n}"),
            level: level.to_string(),
            checkout: "seed".to_string(),
            head: Some(format!("head-{n}")),
            dirty: Some(false),
            started_at: started_at.to_string(),
            bar_jobs: 4,
            load_average: None,
            cpus: Some(4),
        },
    )
    .expect("begin a seeded run");
    run.finish(ended_at).expect("finish a seeded run");
}

/// The first two lines the bar printed on stdout.
fn start_lines(dir: &Path, args: &[&str]) -> Vec<String> {
    let output = support::output_fenced(&mut bar(dir, args)).expect("run bar");
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .take(2)
        .map(str::to_string)
        .collect()
}

/// **The first line names the duration of this target from its recorded
/// runs.** Three finished runs of 20, 22 and 30 minutes: the middle one is the
/// expectation, so one slow run does not move it.
#[test]
fn the_first_line_names_the_duration_the_recorded_runs_of_this_target_took() {
    let dir = scratch();
    seed_finished_run(
        &dir,
        "check",
        1,
        "2026-10-08T10:00:00Z",
        "2026-10-08T10:20:00Z",
    );
    seed_finished_run(
        &dir,
        "check",
        2,
        "2026-10-09T10:00:00Z",
        "2026-10-09T10:22:00Z",
    );
    seed_finished_run(
        &dir,
        "check",
        3,
        "2026-10-10T10:00:00Z",
        "2026-10-10T10:30:00Z",
    );

    let lines = start_lines(&dir, &["check"]);

    assert_eq!(lines.len(), 2, "two start lines: {lines:?}");
    assert!(lines[0].contains("22m"), "{lines:?}");
    assert!(
        !lines[0].contains("no history"),
        "there is history for check: {lines:?}"
    );
    let _ = fs::remove_dir_all(&dir);
}

/// **The second line says how long a background run has to be allowed and where
/// the exit code is.** It is printed whether or not there is history.
#[test]
fn the_second_line_names_the_timeout_and_where_the_exit_code_is() {
    let dir = scratch();
    seed_finished_run(
        &dir,
        "check",
        1,
        "2026-10-08T10:00:00Z",
        "2026-10-08T10:20:00Z",
    );

    let lines = start_lines(&dir, &["check"]);

    assert_eq!(lines.len(), 2, "two start lines: {lines:?}");
    assert!(lines[1].contains("7200000"), "{lines:?}");
    assert!(lines[1].contains("exit code"), "{lines:?}");
    let _ = fs::remove_dir_all(&dir);
}

/// **With no history the first line says so**, and the second is still there.
#[test]
fn with_no_history_the_first_line_says_so_and_the_timeout_line_is_still_there() {
    let dir = scratch();

    let lines = start_lines(&dir, &["check"]);

    assert_eq!(lines.len(), 2, "two start lines: {lines:?}");
    assert!(lines[0].contains("no history yet"), "{lines:?}");
    assert!(lines[1].contains("7200000"), "{lines:?}");
    let _ = fs::remove_dir_all(&dir);
}

/// **A run of another target is not this target's past.** The history holds
/// three runs of `check` and none of `report`, so `report` has no history.
#[test]
fn the_runs_of_another_target_are_not_this_targets_history() {
    let dir = scratch();
    seed_finished_run(
        &dir,
        "check",
        1,
        "2026-10-08T10:00:00Z",
        "2026-10-08T10:20:00Z",
    );
    seed_finished_run(
        &dir,
        "check",
        2,
        "2026-10-09T10:00:00Z",
        "2026-10-09T10:22:00Z",
    );
    seed_finished_run(
        &dir,
        "check",
        3,
        "2026-10-10T10:00:00Z",
        "2026-10-10T10:30:00Z",
    );

    let lines = start_lines(&dir, &["report"]);

    assert_eq!(lines.len(), 2, "two start lines: {lines:?}");
    assert!(lines[0].contains("no history yet"), "{lines:?}");
    let _ = fs::remove_dir_all(&dir);
}

/// **A run that never finished is no data.** A bar that was killed leaves a
/// header with no end, and its length is unknown, so it is not counted.
#[test]
fn a_run_with_no_end_is_not_counted() {
    let dir = scratch();
    Run::begin(
        &dir.join("history"),
        RunHeader {
            run_id: "seed-check-killed".to_string(),
            level: "check".to_string(),
            checkout: "seed".to_string(),
            head: None,
            dirty: None,
            started_at: "2026-10-08T10:00:00Z".to_string(),
            bar_jobs: 4,
            load_average: None,
            cpus: None,
        },
    )
    .expect("begin a run that is never finished");

    let lines = start_lines(&dir, &["check"]);

    assert_eq!(lines.len(), 2, "two start lines: {lines:?}");
    assert!(lines[0].contains("no history yet"), "{lines:?}");
    let _ = fs::remove_dir_all(&dir);
}

/// **The weekly workflow hands the forge's task list to the weekly number**: it
/// fetches the list into a file and passes that same file to the bar, which reads
/// files and reaches no forge.
#[test]
fn the_weekly_workflow_hands_the_forges_task_list_to_the_weekly_number() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let text = fs::read_to_string(root.join(".forgejo/workflows/weekly.yml")).unwrap();
    let step = workflow_step(&workflow_job(&text, "weekly"), "Weekly number");
    let file = "target/bar/tasks.json";
    assert!(step.contains("/actions/tasks"), "{step}");
    assert!(step.contains(&format!("-o {file}")), "{step}");
    assert!(step.contains(&format!("--weekly --tasks {file}")), "{step}");
}
