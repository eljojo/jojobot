//! **`scripts/wait-run` waits for the run of a commit and prints only its
//! verdict.**
//!
//! The tool reads the Forgejo actions API for the repository, finds the run for a
//! commit (a branch resolves to the head the forge holds), polls until the run
//! ends, and prints the run, its ref and commit and the bar's verdict block from
//! the report job's log. Its exit code is the run's: 0 for success, 1 for a
//! failure, 2 for a run that was cancelled, 3 when no run ends in time and 4 for
//! a branch or a commit that names nothing.
//!
//! Every case runs it against a stand-in forge on a local port. The shapes the
//! stand-in answers with are the ones the real forge answers with (a run carries
//! `id`, `prettyref`, `commit_sha`, `status` and `html_url`, a job list is a bare
//! array, a log is plain text with a timestamp on every line), and the two job
//! logs are cut from real runs of the report job: one red, one green.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

/// A code proof licenses only the docs/ratchet fast path. Release readiness
/// remains the release dispatch's verdict, including the static gate.
fn code_forge() -> Forge {
    let mut candidate = run(997, "#68", GREEN_SHA, "success");
    candidate["workflow_id"] = json!("pull-request.yml");
    candidate["event"] = json!("pull_request");
    Forge {
        runs: vec![(candidate, String::new())],
        job_name: Some("observer"),
        more_jobs: ["static", "build", "check", "rooms", "year"]
            .into_iter()
            .map(|name| (997, name, "success", String::new()))
            .collect(),
        ..Default::default()
    }
}

#[test]
fn code_proof_accepts_exact_pr_and_dispatch_with_only_release_jobs_skipped() {
    for event in ["pull_request", "workflow_dispatch"] {
        for status in ["success", "skipped"] {
            let mut forge = code_forge();
            forge.runs[0].0["event"] = json!(if event == "workflow_dispatch" {
                ""
            } else {
                event
            });
            forge.runs[0].0["trigger_event"] = json!(event);
            for name in ["nix-build", "flake-check"] {
                forge.more_jobs.push((997, name, status, String::new()));
            }
            let standing = stand(forge);
            let (code, out, err) = wait(&standing, &[GREEN_SHA, "--code-proof"]);
            assert_eq!(code, 0, "{out}{err}");
            assert!(
                out.contains("#995") && out.contains(GREEN_SHA) && out.contains("/runs/995"),
                "{out}"
            );
            assert_eq!(standing.asked_for("/actions/runs?"), 1);
            assert_eq!(standing.asked_for("/logs"), 0);
        }
    }
    for memory in ["failure", "running"] {
        let mut forge = code_forge();
        forge.primary_status = Some("success");
        forge.runs[0].0["status"] = json!(if memory == "failure" {
            "failure"
        } else {
            "running"
        });
        forge
            .more_jobs
            .push((997, "memory", memory, fixture("wait-run-red-job.txt")));
        let standing = stand(forge);
        let (code, out, err) = wait(&standing, &[GREEN_SHA, "--code-proof"]);
        assert_eq!(code, 0, "memory={memory}: {out}{err}");
    }
}

#[test]
fn code_proof_refuses_unproved_metadata_missing_or_bad_jobs_and_outages_without_waiting() {
    for (key, value) in [
        ("commit_sha", RED_SHA),
        ("workflow_id", "branch.yml"),
        ("workflow_id", "targeted.yml"),
        ("event", "push"),
        ("status", "failure"),
        ("status", "cancelled"),
        ("status", "running"),
        ("status", "skipped"),
    ] {
        let mut forge = code_forge();
        forge.runs[0].0[key] = json!(value);
        forge.runs[0].0["trigger_event"] = json!("push");
        forge.ignore_head_sha = key == "commit_sha";
        let standing = stand(forge);
        let (code, out, err) = wait(&standing, &[GREEN_SHA, "--code-proof"]);
        assert_eq!(code, 1, "{key}={value}: {out}{err}");
        assert_eq!(standing.asked_for("/actions/runs?"), 1);
        assert_eq!(standing.asked_for(&format!("head_sha={GREEN_SHA}")), 1);
    }
    for name in [
        "static",
        "build",
        "check",
        "rooms",
        "year",
        "nix-build",
        "flake-check",
        "observer",
    ] {
        for status in ["failure", "cancelled", "running", "skipped", "missing"] {
            if ["nix-build", "flake-check"].contains(&name)
                && ["skipped", "missing"].contains(&status)
            {
                continue;
            }
            let mut forge = code_forge();
            forge.more_jobs.retain(|(_, n, _, _)| *n != name);
            if name == "observer" {
                forge.job_name = Some("extra");
            }
            if status != "missing" {
                forge.more_jobs.push((997, name, status, String::new()));
            } else if name == "observer" {
                continue;
            }
            let standing = stand(forge);
            let (code, out, err) = wait(&standing, &[GREEN_SHA, "--code-proof"]);
            assert_eq!(code, 1, "{name}={status}: {out}{err}");
        }
    }
    for forge in [
        Forge::default(),
        Forge {
            down_for: 20,
            ..Default::default()
        },
    ] {
        let standing = stand(forge);
        let (code, out, err) = wait(&standing, &[GREEN_SHA, "--code-proof"]);
        assert_eq!(code, 1, "{out}{err}");
        assert_eq!(standing.asked_for("/actions/runs?"), 1);
    }
    let no_api = Command::new(tool())
        .current_dir(std::env::temp_dir())
        .args([GREEN_SHA, "--code-proof"])
        .env_remove("WAIT_RUN_API")
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap();
    assert_eq!(no_api.status.code(), Some(1), "{no_api:?}");
}

#[test]
fn code_proof_uses_an_older_green_run_and_leaves_the_checkout_clean() {
    let mut forge = code_forge();
    let mut newer = forge.runs[0].0.clone();
    newer["id"] = json!(1001);
    newer["status"] = json!("cancelled");
    forge.runs.insert(0, (newer, String::new()));
    let standing = stand(forge);
    let dir = std::env::temp_dir().join(jojobot_bar::scratch::name("jojobot-code-proof"));
    std::fs::create_dir_all(dir.join("scripts")).unwrap();
    std::fs::copy(tool(), dir.join("scripts/wait-run")).unwrap();
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .args(args)
            .current_dir(&dir)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    git(&["init", "-q"]);
    git(&["config", "core.excludesFile", "/dev/null"]);
    git(&["add", "scripts/wait-run"]);
    git(&[
        "-c",
        "user.name=scratch",
        "-c",
        "user.email=scratch@example.com",
        "commit",
        "-qm",
        "base",
    ]);
    let out = Command::new(dir.join("scripts/wait-run"))
        .args([GREEN_SHA, "--code-proof"])
        .current_dir(&dir)
        .env("WAIT_RUN_API", format!("{}{REPO}", standing.addr))
        .env_remove("PYTHONDONTWRITEBYTECODE")
        .env_remove("PYTHONPYCACHEPREFIX")
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let text = String::from_utf8_lossy(&out.stdout);
    // The forge id rides beside the number, so a pick of the newer cancelled run
    // (number 999, forge id 1001) cannot print the older run's number.
    assert!(
        text.contains("#995 (forge id 997)") && !text.contains("forge id 1001"),
        "{text}"
    );
    assert!(git(&["status", "--porcelain", "--untracked-files=all"]).is_empty());
    std::fs::remove_dir_all(dir).unwrap();
}

const REPO: &str = "/api/v1/repos/homer/jojobot";
const GREEN_SHA: &str = "5bd016dd9bb84bcd03726abab28b71fd61a0dbb2";
const RED_SHA: &str = "65c9ebcb5e15fe82d91e0064c00611a5ae7ac057";

fn landing(standing: &Standing) -> (i32, String) {
    landing_with(standing, json!({}))
}

fn landing_with(standing: &Standing, release: Value) -> (i32, String) {
    landing_in(standing, release, None)
}

fn landing_in(standing: &Standing, release: Value, repo: Option<&Path>) -> (i32, String) {
    let dir = std::env::temp_dir().join(jojobot_bar::scratch::name("jojobot-landing"));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("release.json");
    std::fs::write(&file, release.to_string()).unwrap();
    let mut command = Command::new(tool().with_file_name("check-landing"));
    if let Some(repo) = repo {
        command.current_dir(repo);
    }
    let output = command
        .arg("em-carry")
        .arg("--release")
        .arg(&file)
        .env("WAIT_RUN_API", format!("{}{REPO}", standing.addr))
        .output()
        .expect("run check-landing");
    std::fs::remove_dir_all(&dir).unwrap();
    (
        output.status.code().unwrap_or(-1),
        format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ),
    )
}

/// The id of the green report the forge gives a head that no run of a case names.
const HEAD_PROOF: u64 = 7;

fn trunk_gate(id: u64, status: &str) -> Value {
    let mut gate = run(id, "em-carry", RED_SHA, status);
    gate["workflow_id"] = json!("pull-request.yml");
    gate
}

#[test]
fn boundary_omissions_are_partial_when_read_from_an_older_green_log() {
    let mut old = two_jobs(
        "wait-run-green-job.txt",
        "wait-run-green-job.txt",
        "success",
    );
    for (_, log) in &mut old.runs {
        *log = log.replace("GREEN-PARTIAL", "GREEN");
    }
    for (_, _, _, log) in &mut old.more_jobs {
        *log = log.replace("GREEN-PARTIAL", "GREEN");
    }
    let standing = stand(old);
    let (code, out, err) = wait(&standing, &["dev9-2647-work"]);
    assert_eq!(code, 0, "{out}{err}");
    assert_eq!(
        out.lines()
            .filter(|line| *line == "verdict: GREEN-PARTIAL")
            .count(),
        2,
        "{out}"
    );
    assert!(out.contains("lib-jojobot-adapters"), "{out}");
    let standing = stand(two_jobs(
        "verdict-disk-full.txt",
        "verdict-disk-full.txt",
        "success",
    ));
    let (code, out, err) = wait(&standing, &["dev9-2647-work"]);
    assert_eq!(code, 0, "{out}{err}");
    assert_eq!(
        out.lines().filter(|line| *line == "verdict: GREEN").count(),
        2,
        "{out}"
    );
}

/// **A green run covers a head that differs from the run's sha in documentation only.**
/// The run is on `S`; HEAD is `S` plus a `.md` change, or the same patch rebased over a trunk
/// commit that changed only a `.md` file, so the trees differ in documentation alone. Neither
/// has a run of its own and neither needs one. One changed `.rs` file keeps the refusal.
#[test]
fn check_landing_covers_a_head_by_a_green_run_that_differs_in_docs_only() {
    let dir = std::env::temp_dir().join(jojobot_bar::scratch::name("jojobot-docs-gap"));
    std::fs::create_dir_all(dir.join("crates/jojobot-adapters/src")).unwrap();
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .args([
                "-c",
                "user.name=Case",
                "-c",
                "user.email=case@example.invalid",
            ])
            .args(args)
            .current_dir(&dir)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    };
    let write = |path: &str, text: &str| std::fs::write(dir.join(path), text).unwrap();
    git(&["init", "-q"]);
    write(
        "crates/jojobot-adapters/Cargo.toml",
        "[package]\nname = \"jojobot-adapters\"\n",
    );
    write("crates/jojobot-adapters/src/lib.rs", "// base\n");
    write("CLAUDE.md", "# base\n");
    git(&["add", "."]);
    git(&["commit", "-qm", "base"]);
    let base = git(&["rev-parse", "HEAD"]);
    write("crates/jojobot-adapters/src/lib.rs", "// the patch\n");
    git(&["commit", "-qam", "patch"]);
    let proven = git(&["rev-parse", "HEAD"]);
    // The head the run covers, and what each case adds to it.
    write("README.md", "# docs\n");
    git(&["add", "README.md"]);
    git(&["commit", "-qm", "docs on top"]);
    let docs_on_top = git(&["rev-parse", "HEAD"]);
    git(&["checkout", "-q", "--detach", &proven]);
    write("crates/jojobot-adapters/src/other.rs", "// code\n");
    git(&["add", "."]);
    git(&["commit", "-qm", "code on top"]);
    let code_on_top = git(&["rev-parse", "HEAD"]);
    // Markdown under crates/ is built or run (include_str!, served texts, playbooks, fixtures).
    git(&["checkout", "-q", "--detach", &proven]);
    write(
        "crates/jojobot-adapters/notes.md",
        "# built into the crate\n",
    );
    git(&["add", "."]);
    git(&["commit", "-qm", "markdown of a crate on top"]);
    let crate_markdown_on_top = git(&["rev-parse", "HEAD"]);
    // The trunk gains a documentation commit; the patch is rebased over it.
    git(&["checkout", "-q", "--detach", &base]);
    write("CLAUDE.md", "# base, edited\n");
    git(&["commit", "-qam", "trunk docs"]);
    let trunk_docs = git(&["rev-parse", "HEAD"]);
    git(&["rebase", "-q", "--onto", &trunk_docs, &base, &proven]);
    let rebased = git(&["rev-parse", "HEAD"]);
    // The trunk gains a code commit; the same rebase is no longer a docs-only gap.
    git(&["checkout", "-q", "--detach", &base]);
    write("crates/jojobot-adapters/src/trunk.rs", "// trunk code\n");
    git(&["add", "."]);
    git(&["commit", "-qm", "trunk code"]);
    let trunk_code = git(&["rev-parse", "HEAD"]);
    git(&["rebase", "-q", "--onto", &trunk_code, &base, &proven]);
    let rebased_over_code = git(&["rev-parse", "HEAD"]);

    for (what, head, trunk, refused) in [
        ("docs on top of the proven head", &docs_on_top, &base, false),
        ("code on top of the proven head", &code_on_top, &base, true),
        (
            "markdown under crates/ on top of the proven head",
            &crate_markdown_on_top,
            &base,
            true,
        ),
        (
            "rebased over a docs-only trunk commit",
            &rebased,
            &trunk_docs,
            false,
        ),
        (
            "rebased over a trunk commit of code",
            &rebased_over_code,
            &trunk_code,
            true,
        ),
    ] {
        git(&["checkout", "-q", "--detach", head]);
        let mut gate = trunk_gate(101, "success");
        gate["commit_sha"] = json!(trunk);
        let mut proof = run(103, "dev-case-work", &proven, "success");
        proof["workflow_id"] = json!("pull-request.yml");
        let log = "level: boundary, 92 jobs\nverdict: GREEN\nlog: target/bar/check.log\n";
        let standing = stand(Forge {
            branches: vec![("em-carry", trunk.clone())],
            runs: vec![(proof, log.to_string()), (gate, String::new())],
            job_name: Some("check"),
            unproven_head: true,
            ..Default::default()
        });
        let (code, output) = landing_in(&standing, json!({}), Some(&dir));
        assert_eq!(code, i32::from(refused), "{what}: {output}");
        assert_eq!(
            output.contains("pull-request.yml on HEAD"),
            refused,
            "a refusal names the run to dispatch: {what}: {output}"
        );
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn boundary_omissions_refuse_touched_crates_until_the_same_head_has_covering_proof() {
    let dir = std::env::temp_dir().join(jojobot_bar::scratch::name("jojobot-boundary-proof"));
    std::fs::create_dir_all(dir.join("crates/jojobot-adapters/src")).unwrap();
    std::fs::create_dir_all(dir.join("crates/jojobot-adapters/tests")).unwrap();
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .args([
                "-c",
                "user.name=Case",
                "-c",
                "user.email=case@example.invalid",
            ])
            .args(args)
            .current_dir(&dir)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    };
    git(&["init", "-q"]);
    std::fs::write(
        dir.join("crates/jojobot-adapters/Cargo.toml"),
        "[package]\nname = \"jojobot-adapters\"\n",
    )
    .unwrap();
    git(&["add", "crates/jojobot-adapters/Cargo.toml"]);
    std::fs::write(
        dir.join("crates/jojobot-adapters/tests/dolt_store.rs"),
        "// integration target\n",
    )
    .unwrap();
    git(&["add", "crates/jojobot-adapters/tests/dolt_store.rs"]);
    git(&["commit", "-qm", "base"]);
    let base = git(&["rev-parse", "HEAD"]);
    std::fs::write(
        dir.join("crates/jojobot-adapters/src/lib.rs"),
        "// changed\n",
    )
    .unwrap();
    git(&["add", "crates/jojobot-adapters/src/lib.rs"]);
    git(&["commit", "-qm", "change"]);
    let head = git(&["rev-parse", "HEAD"]);
    let partial = include_str!("fixtures/wait-run-green-job.txt");
    for covering in [
        "none",
        "pull-request.yml",
        "targeted.yml",
        "wrong-sha",
        "unrelated-omission",
        "integration-omission",
        "pull-request-with-cleanup",
    ] {
        let mut branch = run(102, "dev-case-work", &head, "success");
        branch["workflow_id"] = json!("branch.yml");
        let mut gate = trunk_gate(101, "success");
        gate["commit_sha"] = json!(base);
        let branch_log = if covering == "unrelated-omission" {
            partial
                .replace("lib-jojobot-adapters, ", "")
                .replace("test-dolt_store, ", "")
        } else if covering == "integration-omission" {
            partial.replace("lib-jojobot-adapters, ", "")
        } else {
            partial.to_string()
        };
        let mut runs = vec![(branch, branch_log), (gate, String::new())];
        if !["none", "unrelated-omission", "integration-omission"].contains(&covering) {
            let mut proof = run(
                103,
                "proof",
                if covering == "wrong-sha" {
                    &base
                } else {
                    &head
                },
                // The covering run is still listed `running` for its cleanup job.
                if covering == "pull-request-with-cleanup" {
                    "running"
                } else {
                    "success"
                },
            );
            proof["workflow_id"] = json!(if covering == "targeted.yml" {
                "targeted.yml"
            } else {
                "pull-request.yml"
            });
            let log = if covering != "targeted.yml" {
                "level: boundary, 92 jobs\nverdict: GREEN\nlog: target/bar/check.log\n".to_string()
            } else {
                "level: boundary, narrow jojobot-adapters, FILTER=the_case; 1 runnable cases; left to full boundary: other tests\nverdict: GREEN\nlog: target/bar/narrow.log\n".to_string()
            };
            runs.insert(0, (proof, log));
        }
        let standing = stand(Forge {
            branches: vec![("em-carry", base.clone())],
            runs,
            ignore_head_sha: covering == "wrong-sha",
            // Its report job has succeeded and only the cleanup job of the run is going.
            primary_status: (covering == "pull-request-with-cleanup").then_some("success"),
            more_jobs: if covering == "pull-request-with-cleanup" {
                vec![(103, "artifact-cleanup", "running", String::new())]
            } else {
                Vec::new()
            },
            ..Default::default()
        });
        let (code, output) = landing_in(&standing, json!({}), Some(&dir));
        let refused =
            ["none", "wrong-sha", "integration-omission", "targeted.yml"].contains(&covering);
        assert_eq!(code, i32::from(refused), "{covering}: {output}");
        if refused {
            assert!(
                output.contains(if covering == "integration-omission" {
                    "test-dolt_store"
                } else {
                    "lib-jojobot-adapters"
                }),
                "{output}"
            );
        }
    }

    // The trunk moves and the head is rebased: its patch is the same and its sha has no
    // run, so the omissions of the old sha are out of sight. Only a full gate covers it.
    git(&["checkout", "-q", "--detach", &base]);
    git(&["commit", "--allow-empty", "-qm", "trunk"]);
    let trunk = git(&["rev-parse", "HEAD"]);
    git(&["rebase", "-q", "--onto", &trunk, &base, &head]);
    let rebased = git(&["rev-parse", "HEAD"]);
    for (workflow, job, refused) in [
        (None, "report", true),
        (Some("targeted.yml"), "targeted", true),
        (Some("pull-request.yml"), "check", false),
    ] {
        let mut gate = trunk_gate(101, "success");
        gate["commit_sha"] = json!(trunk);
        let old = run(102, "dev-case-work", &head, "success");
        let mut runs = vec![(old, partial.to_string()), (gate, String::new())];
        if let Some(workflow) = workflow {
            let mut own = run(103, "dev-case-work", &rebased, "success");
            own["workflow_id"] = json!(workflow);
            let log = "level: boundary, 92 jobs\nverdict: GREEN\nlog: target/bar/check.log\n";
            runs.insert(0, (own, log.to_string()));
        }
        let standing = stand(Forge {
            branches: vec![("em-carry", trunk.clone())],
            runs,
            job_name: Some(job),
            unproven_head: true,
            ..Default::default()
        });
        let (code, output) = landing_in(&standing, json!({}), Some(&dir));
        assert_eq!(code, i32::from(refused), "{workflow:?}: {output}");
        assert_eq!(
            output.contains("pull-request.yml on HEAD"),
            refused,
            "a refusal names the run to dispatch: {workflow:?}: {output}"
        );
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
#[cfg(not(jojobot_sandbox))]
fn landing_gate_sha_ref_verdict_matches_the_tip_or_an_unchanged_ancestor() {
    let dir = std::env::temp_dir().join(jojobot_bar::scratch::name("jojobot-landing-sha"));
    std::fs::create_dir_all(&dir).unwrap();
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .args([
                "-c",
                "user.name=Case",
                "-c",
                "user.email=case@example.invalid",
            ])
            .args(args)
            .current_dir(&dir)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap().trim().to_string()
    };
    git(&["init", "-q"]);
    git(&["commit", "--allow-empty", "-qm", "base"]);
    let base = git(&["rev-parse", "HEAD"]);
    std::fs::write(dir.join("alpha"), "alpha").unwrap();
    git(&["add", "alpha"]);
    git(&["commit", "-qm", "change"]);
    let changed = git(&["rev-parse", "HEAD"]);
    git(&["commit", "--allow-empty", "-qm", "tip"]);
    let tip = git(&["rev-parse", "HEAD"]);
    // An identical descendant tree cannot license the earlier trunk tip.
    git(&["commit", "--allow-empty", "-qm", "descendant"]);
    let descendant = git(&["rev-parse", "HEAD"]);
    git(&["commit", "--allow-empty", "-qm", "head"]);
    for (sha, accepted) in [
        (&tip, true),
        (&changed, true),
        (&base, false),
        (&descendant, false),
    ] {
        for status in ["success", "failure"] {
            let opposite = if status == "success" {
                "failure"
            } else {
                "success"
            };
            // The run the verdict falls back to stands on the tip, so a red there blocks.
            let mut fallback = trunk_gate(101, opposite);
            fallback["commit_sha"] = json!(tip);
            let mut candidate = trunk_gate(102, status);
            candidate["prettyref"] = json!(sha);
            candidate["commit_sha"] = json!(sha);
            candidate["event"] = json!("");
            candidate["trigger_event"] = json!("workflow_dispatch");
            let standing = stand(Forge {
                branches: vec![("em-carry", tip.clone())],
                runs: vec![(candidate, String::new()), (fallback, String::new())],
                ..Default::default()
            });
            let (code, output) = landing_in(&standing, json!({}), Some(&dir));
            let expected = if accepted { status } else { opposite };
            assert_eq!(
                code,
                i32::from(expected == "failure"),
                "{sha}/{status}: {output}"
            );
            let number = if accepted {
                "forge id 102"
            } else {
                "forge id 101"
            };
            assert!(output.contains(number), "{sha}/{status}: {output}");
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
#[cfg(not(jojobot_sandbox))]
fn landing_gate_uses_the_newest_finished_verdict_without_waiting() {
    for newest in [
        "success",
        "failure",
        "running",
        "waiting",
        "cancelled",
        "skipped",
    ] {
        for older in ["failure", "success"] {
            let standing = stand(Forge {
                runs: vec![
                    (trunk_gate(102, newest), String::new()),
                    (trunk_gate(101, older), String::new()),
                ],
                ..Default::default()
            });
            let (code, output) = landing(&standing);
            let (status, number) = if ["success", "failure"].contains(&newest) {
                (newest, "#100 (forge id 102)")
            } else {
                (older, "#99 (forge id 101)")
            };
            assert_eq!(
                code,
                i32::from(status == "failure"),
                "{newest}/{older}: {output}"
            );
            assert!(
                output.contains(number) && output.contains(RED_SHA),
                "{output}"
            );
            assert_eq!(
                standing.asked_for("/actions/runs?"),
                2 + usize::from(status == "failure")
            );
        }
    }
}

/// **The newest gate whose verdict jobs have ended is its verdict while only its cleanup
/// job is going**: the forge lists the run `running` for the cleanup job's last seconds,
/// and a landing that read that as no verdict read the gate before it. Green lands, a red
/// outside the known reds refuses, and a cancelled run is no verdict, as ever.
#[test]
#[cfg(not(jojobot_sandbox))]
fn landing_gate_reads_a_gate_whose_only_unfinished_job_is_its_cleanup_job() {
    for (job, status) in [
        ("artifact-cleanup", "running"),
        ("memory", "running"),
        ("memory", "failure"),
    ] {
        for (jobs, log, code, number) in [
            (
                "success",
                "wait-run-green-job.txt",
                0,
                "#100 (forge id 102)",
            ),
            ("failure", "wait-run-red-job.txt", 1, "#100 (forge id 102)"),
            (
                "cancelled",
                "wait-run-green-job.txt",
                0,
                "#99 (forge id 101)",
            ),
        ] {
            let standing = stand(Forge {
                runs: vec![
                    (
                        trunk_gate(
                            102,
                            if status == "failure" {
                                "failure"
                            } else {
                                "running"
                            },
                        ),
                        fixture(log),
                    ),
                    (trunk_gate(101, "success"), String::new()),
                ],
                primary_status: Some(jobs),
                more_jobs: vec![(102, job, status, String::new())],
                ..Default::default()
            });
            let (got, output) = landing(&standing);
            assert_eq!(got, code, "{jobs}: {output}");
            assert!(output.contains(number), "{jobs}: {output}");
        }
    }
}

#[test]
#[cfg(not(jojobot_sandbox))]
fn landing_gate_cancelled_jobs_have_no_verdict_but_completed_failures_block() {
    for (job_status, expected) in [("cancelled", 0), ("failure", 1)] {
        let standing = stand(Forge {
            runs: vec![(trunk_gate(101, "failure"), String::new())],
            job_name: Some("flake-check"),
            primary_status: Some(job_status),
            ..Default::default()
        });
        let (code, output) = landing(&standing);
        assert_eq!(code, expected, "{job_status}: {output}");
        if job_status == "cancelled" {
            assert!(
                output.contains("no verdict") && output.contains("flake-check"),
                "{output}"
            );
        }
        assert_eq!(standing.asked_for("/jobs/1101/logs"), 0, "{output}");
    }
    let standing = stand(Forge {
        runs: vec![(trunk_gate(101, "failure"), String::new())],
        primary_status: Some("cancelled"),
        more_jobs: vec![(101, "build", "failure", String::new())],
        ..Default::default()
    });
    let (code, output) = landing(&standing);
    assert_eq!(code, 1, "{output}");
}

#[test]
#[cfg(not(jojobot_sandbox))]
fn landing_gate_refuses_red_and_accepts_green_and_no_finished_run() {
    for status in ["failure", "success", "running"] {
        let standing = stand(Forge {
            runs: vec![(trunk_gate(101, status), String::new())],
            ..Default::default()
        });
        let (code, output) = landing(&standing);
        assert_eq!(code, i32::from(status == "failure"), "{status}: {output}");
    }
}

#[test]
#[cfg(not(jojobot_sandbox))]
fn landing_gate_reads_the_pull_request_head_and_ignores_other_workflows_and_branches() {
    let mut pr = trunk_gate(101, "failure");
    // The red run is on the sha the trunk stands on, so it blocks; the other branch's run
    // is on another sha and is ignored.
    pr["commit_sha"] = json!(GREEN_SHA);
    pr["prettyref"] = json!("#68");
    pr["event_payload"] = json!(json!({"pull_request": {"head": {"ref": "em-carry"}}}).to_string());
    let mut other = trunk_gate(103, "success");
    other["prettyref"] = json!("other-carry");
    let mut targeted = trunk_gate(104, "success");
    targeted["workflow_id"] = json!("targeted.yml");
    let standing = stand(Forge {
        runs: vec![
            (targeted, String::new()),
            (other, String::new()),
            (pr, String::new()),
        ],
        branches: vec![("em-carry", GREEN_SHA.into())],
        ..Default::default()
    });
    let (code, output) = landing(&standing);
    assert_eq!(code, 1, "{output}");
    assert!(output.contains("#99 (forge id 101)"), "{output}");
}

#[test]
#[cfg(not(jojobot_sandbox))]
fn landing_gate_only_excuses_exact_known_tests_and_no_other_red_phase() {
    let log = "verdict: RED\nsize: ok\nbuild: ok\ntest: FAILED — 1 failed\n  FAILED: tests::known\nlint: ok\nlog: target/bar/check.log\n";
    for (known, log, code) in [
        (None, log.to_string(), 1),
        (Some("tests::known"), log.to_string(), 0),
        (Some("tests::know"), log.to_string(), 1),
        (Some("tests::known, tests::other"), log.to_string(), 0),
        (
            Some("tests::known"),
            log.replace("lint: ok", "lint: FAILED"),
            1,
        ),
        (
            Some("tests::known"),
            log.replace("  FAILED: tests::known\n", ""),
            1,
        ),
        (
            Some("tests::known"),
            log.replace(
                "  FAILED: tests::known",
                "  FAILED: tests::known\n  FAILED: tests::new",
            ),
            1,
        ),
    ] {
        let standing = stand(Forge {
            runs: vec![(trunk_gate(101, "failure"), log)],
            ..Default::default()
        });
        let fields = known.map_or_else(|| json!({}), |value| json!({"known_reds": value}));
        let (actual, output) = landing_with(&standing, fields);
        assert_eq!(actual, code, "known={known:?}: {output}");
    }
}

/// **A known test beside a suite that crashed is refused, with the log the bar
/// itself writes.** The failing test is on the release's known list, so the run
/// with only that failure passes; the same failure with a second binary killed
/// and printing no result is red outside the list. The log is the real renderer's
/// output for two real captures, not a block written to look like one.
#[test]
#[cfg(not(jojobot_sandbox))]
fn landing_gate_refuses_a_known_test_beside_a_crashed_suite() {
    let failing = include_str!("fixtures/one-failing-test.txt");
    let killed = include_str!("fixtures/verdict-killed-binary.txt");
    let rendered = |text: &str| {
        let mut summary = jojobot_bar::Summary::new();
        summary.test_phase(
            false,
            &jojobot_bar::summarize_test_output(text),
            &jojobot_bar::KnownReds::default(),
        );
        // The bar's main ends the block with the path of its log, which the gate
        // reads as the end of the block.
        format!("{}log: target/bar/check.log\n", summary.render())
    };
    let known = "attention::tests::a_rhythm_is_overdue_from_the_day_it_falls_due";
    for (text, code, what) in [
        (failing.to_string(), 0, "only the known failure"),
        (
            format!("{failing}\n{killed}"),
            1,
            "the known failure and a crashed suite",
        ),
    ] {
        let standing = stand(Forge {
            runs: vec![(trunk_gate(101, "failure"), rendered(&text))],
            ..Default::default()
        });
        let (actual, output) = landing_with(&standing, json!({"known_reds": known}));
        assert_eq!(actual, code, "{what}: {output}");
    }
}

#[test]
#[cfg(not(jojobot_sandbox))]
fn landing_gate_checks_every_red_job_before_accepting_known_tests() {
    let log = "verdict: RED\ntest: FAILED\n  FAILED: tests::known\nlog: target/bar/check.log\n";
    for extra in ["tests::known", "tests::new"] {
        let standing = stand(Forge {
            runs: vec![(trunk_gate(101, "failure"), log.to_string())],
            more_jobs: vec![(101, "rooms", "failure", log.replace("tests::known", extra))],
            ..Default::default()
        });
        let (code, output) = landing_with(&standing, json!({"known_reds": "tests::known"}));
        assert_eq!(code, i32::from(extra != "tests::known"), "{output}");
    }
}

fn landing_summary(names: Vec<String>, timed_out: Vec<String>) -> String {
    let known: String = names
        .iter()
        .map(|name| {
            format!(
                "[[known_red]]\ntest = \"{name}\"\ncard = 1\nowner = \"dev\"\nsince = \"2026-10-07\"\n"
            )
        })
        .collect();
    let verdict = jojobot_bar::TestVerdict {
        compiled: true,
        suites: 2,
        passed: 1,
        failed: names.len(),
        failed_names: names,
        timed_out,
        ..Default::default()
    };
    let mut summary = jojobot_bar::Summary::new();
    summary.test_phase(
        false,
        &verdict,
        &jojobot_bar::KnownReds::parse(&known).unwrap(),
    );
    summary.log("target/bar/check.log", 1);
    summary.render()
}

#[test]
#[cfg(not(jojobot_sandbox))]
fn landing_gate_refuses_a_rendered_timeout_beside_a_known_test() {
    for timeout in [false, true] {
        let timed_out = if timeout {
            jojobot_bar::deadline::named(
                "bar: TIMED OUT: lib-alpha was still running after 60s and was killed",
            )
        } else {
            Vec::new()
        };
        let log = landing_summary(vec!["tests::known".into()], timed_out);
        assert_eq!(log.contains("  TIMED OUT:"), timeout, "{log}");
        let standing = stand(Forge {
            runs: vec![(trunk_gate(101, "failure"), log)],
            ..Default::default()
        });
        let (code, output) = landing_with(&standing, json!({"known_reds": "tests::known"}));
        assert_eq!(code, i32::from(timeout), "timeout={timeout}: {output}");
    }
}

#[test]
#[cfg(not(jojobot_sandbox))]
fn landing_gate_refuses_a_rendered_failure_list_cut_short() {
    let allowed: Vec<String> = (0..10).map(|n| format!("tests::known_{n}")).collect();
    for omitted in [false, true] {
        let mut names = allowed.clone();
        if omitted {
            names.push("tests::not_allowed_by_release".into());
        }
        let log = landing_summary(names, Vec::new());
        assert_eq!(log.contains("...and 1 more (see log)"), omitted, "{log}");
        assert!(!log.contains("  FAILED: tests::not_allowed_by_release"));
        let standing = stand(Forge {
            runs: vec![(trunk_gate(101, "failure"), log)],
            ..Default::default()
        });
        let (code, output) = landing_with(&standing, json!({"known_reds": allowed.join(",")}));
        assert_eq!(code, i32::from(omitted), "omitted={omitted}: {output}");
    }
}

#[test]
#[cfg(not(jojobot_sandbox))]
fn landing_gate_uses_the_last_finished_verdict_across_different_shas() {
    for newest in ["running", "success", "failure"] {
        for older in ["success", "failure"] {
            let mut tip = trunk_gate(102, newest);
            tip["commit_sha"] = json!(GREEN_SHA);
            let (status, sha) = if newest == "running" {
                (older, RED_SHA)
            } else {
                (newest, GREEN_SHA)
            };
            // The trunk stands on the sha whose verdict decides, so a red blocks.
            let standing = stand(Forge {
                branches: vec![("em-carry", sha.into())],
                runs: vec![
                    (tip, String::new()),
                    (trunk_gate(101, older), String::new()),
                ],
                ..Default::default()
            });
            let (code, output) = landing(&standing);
            assert_eq!(code, i32::from(status == "failure"), "{output}");
            assert!(output.contains(sha), "{output}");
            assert_eq!(
                standing.asked_for("head_sha="),
                1 + usize::from(status == "failure")
            );
        }
    }
}

/// **A trunk with no gate run yet says so, and does not page the whole forge.** Every run
/// the forge lists is older than the trunk's base commit, so none can be a verdict on it.
/// The answer is its own exit code, apart from 4 (an unreadable history), and the walk
/// stops at the first run older than the base.
#[test]
#[cfg(not(jojobot_sandbox))]
fn landing_gate_on_a_trunk_with_no_gate_run_says_so_without_reading_older_runs() {
    let dir = std::env::temp_dir().join(jojobot_bar::scratch::name("jojobot-landing-fresh"));
    std::fs::create_dir_all(&dir).unwrap();
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .args([
                "-c",
                "user.name=Case",
                "-c",
                "user.email=case@example.invalid",
            ])
            .args(args)
            .current_dir(&dir)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap().trim().to_string()
    };
    git(&["init", "-q", "-b", "main"]);
    git(&["commit", "--allow-empty", "-qm", "base"]);
    git(&["switch", "-q", "-c", "em-carry"]);
    git(&["commit", "--allow-empty", "-qm", "tip"]);
    let tip = git(&["rev-parse", "HEAD"]);
    // The run list has the shape the forge emits: `created` is an RFC 3339 time with an offset.
    let history = |created: &str, count: u64| -> Vec<(Value, String)> {
        (0..count)
            .map(|n| {
                let mut gate = run(10_000 - n, "other", GREEN_SHA, "success");
                gate["workflow_id"] = json!("pull-request.yml");
                gate["created"] = json!(created);
                (gate, String::new())
            })
            .collect()
    };
    let standing = stand(Forge {
        branches: vec![("em-carry", tip.clone())],
        runs: history("2020-01-02T03:04:05-05:00", 2_001),
        paged: true,
        ..Default::default()
    });
    let (code, output) = landing_in(&standing, json!({}), Some(&dir));
    assert_eq!(code, 3, "{output}");
    assert!(output.contains("no gate run"), "{output}");
    assert_eq!(standing.asked_for("limit=50&page=1"), 1, "{output}");
    assert_eq!(standing.asked_for("page=2"), 0, "{output}");
    // The same history, newer than the base, is read to its end: 4 stays for a real overflow.
    let standing = stand(Forge {
        branches: vec![("em-carry", tip)],
        runs: history("2999-01-02T03:04:05-05:00", 2_001),
        paged: true,
        ..Default::default()
    });
    let (code, output) = landing_in(&standing, json!({}), Some(&dir));
    assert_eq!(code, 4, "{output}");
    std::fs::remove_dir_all(dir).unwrap();
}

/// **A red trunk run blocks a landing only while its sha is the trunk's tip or an
/// ancestor with an identical tree.** A red whose landing was reverted is older than the
/// tip and differs from it, so it passes and the line names the run. A sha the checkout
/// cannot place is not a pass: the check could not read its inputs.
#[test]
#[cfg(not(jojobot_sandbox))]
fn landing_gate_a_red_run_blocks_only_while_its_sha_is_at_the_tip() {
    let dir = std::env::temp_dir().join(jojobot_bar::scratch::name("jojobot-landing-red-tip"));
    std::fs::create_dir_all(&dir).unwrap();
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .args([
                "-c",
                "user.name=Case",
                "-c",
                "user.email=case@example.invalid",
            ])
            .args(args)
            .current_dir(&dir)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap().trim().to_string()
    };
    git(&["init", "-q", "-b", "em-carry"]);
    git(&["commit", "--allow-empty", "-qm", "base"]);
    let base = git(&["rev-parse", "HEAD"]);
    std::fs::write(dir.join("alpha"), "alpha").unwrap();
    git(&["add", "alpha"]);
    git(&["commit", "-qm", "change"]);
    let changed = git(&["rev-parse", "HEAD"]);
    // The tip adds no file, so its tree is the one `changed` holds.
    git(&["commit", "--allow-empty", "-qm", "tip"]);
    let tip = git(&["rev-parse", "HEAD"]);
    // A commit that is no ancestor of the tip.
    git(&["switch", "-q", "-c", "side", &base]);
    git(&["commit", "--allow-empty", "-qm", "side"]);
    let side = git(&["rev-parse", "HEAD"]);
    // The head to land stands on the trunk and is none of the shas above.
    git(&["switch", "-q", "-c", "head", "em-carry"]);
    git(&["commit", "--allow-empty", "-qm", "head"]);

    for (sha, blocks) in [
        (&tip, true),
        (&changed, true),
        (&base, false),
        (&side, false),
    ] {
        let mut red = trunk_gate(102, "failure");
        red["commit_sha"] = json!(sha);
        let standing = stand(Forge {
            branches: vec![("em-carry", tip.clone())],
            runs: vec![
                (red, String::new()),
                (trunk_gate(101, "success"), String::new()),
            ],
            ..Default::default()
        });
        let (code, output) = landing_in(&standing, json!({}), Some(&dir));
        assert_eq!(code, i32::from(blocks), "{sha}: {output}");
        assert!(output.contains("forge id 102"), "{sha}: {output}");
        assert_eq!(
            output.contains("not at the tip"),
            !blocks,
            "{sha}: a pass says why the red does not block: {output}"
        );
    }

    // A green run on an older sha is unchanged: it passes, as before.
    let mut green = trunk_gate(102, "success");
    green["commit_sha"] = json!(base);
    let standing = stand(Forge {
        branches: vec![("em-carry", tip.clone())],
        runs: vec![(green, String::new())],
        ..Default::default()
    });
    let (code, output) = landing_in(&standing, json!({}), Some(&dir));
    assert_eq!(code, 0, "{output}");

    // A sha this checkout does not hold cannot be placed, so the red is not waved
    // through: exit 4, naming the sha.
    let unknown = "0123456789abcdef0123456789abcdef01234567";
    let mut red = trunk_gate(102, "failure");
    red["commit_sha"] = json!(unknown);
    let standing = stand(Forge {
        branches: vec![("em-carry", tip.clone())],
        runs: vec![(red, String::new())],
        ..Default::default()
    });
    let (code, output) = landing_in(&standing, json!({}), Some(&dir));
    assert_eq!(code, 4, "{output}");
    assert!(output.contains(unknown), "{output}");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
#[cfg(not(jojobot_sandbox))]
fn landing_gate_accepts_only_a_fully_green_descendant_of_the_red_tip() {
    let dir = std::env::temp_dir().join(jojobot_bar::scratch::name("jojobot-landing-red-fix"));
    std::fs::create_dir_all(&dir).unwrap();
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .args([
                "-c",
                "user.name=Case",
                "-c",
                "user.email=case@example.invalid",
            ])
            .args(args)
            .current_dir(&dir)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    };
    git(&["init", "-q", "-b", "em-carry"]);
    git(&["commit", "--allow-empty", "-qm", "base"]);
    let base = git(&["rev-parse", "HEAD"]);
    git(&["commit", "--allow-empty", "-qm", "red tip"]);
    let tip = git(&["rev-parse", "HEAD"]);
    git(&["switch", "-q", "-c", "fix"]);
    std::fs::write(dir.join("alpha"), "alpha").unwrap();
    git(&["add", "alpha"]);
    git(&["commit", "-qm", "fix"]);
    let head = git(&["rev-parse", "HEAD"]);
    git(&["switch", "-q", "-c", "side", &base]);
    git(&["commit", "--allow-empty", "-qm", "side"]);
    let side = git(&["rev-parse", "HEAD"]);
    git(&["switch", "-q", "fix"]);

    for case in [
        "green",
        "no-run",
        "red",
        "targeted",
        "wrong-sha",
        "unrelated",
        "unknown-red",
        "missing-check",
        "failed-check",
        "skipped-check",
        "cancelled-extra",
        "running-extra",
        "skipped-release",
    ] {
        let mut forge = code_forge();
        let log = "level: ok — boundary, 189 jobs\nverdict: GREEN\nlog: target/bar/check.log\n";
        forge.runs[0].1 = log.to_string();
        for (_, _, _, text) in &mut forge.more_jobs {
            *text = log.to_string();
        }
        forge.runs[0].0["commit_sha"] = json!(head);
        let mut red = trunk_gate(101, "failure");
        red["commit_sha"] = json!(if case == "unknown-red" { RED_SHA } else { &tip });
        forge.branches = vec![("em-carry", tip.clone())];
        match case {
            "no-run" => forge.runs.clear(),
            "red" => forge.runs[0].0["status"] = json!("failure"),
            "targeted" => forge.runs[0].0["workflow_id"] = json!("targeted.yml"),
            "wrong-sha" => {
                forge.runs[0].0["commit_sha"] = json!(base);
                forge.ignore_head_sha = true;
            }
            "unrelated" => forge.runs[0].0["commit_sha"] = json!(side),
            "missing-check" => forge.more_jobs.retain(|(_, name, _, _)| *name != "check"),
            "failed-check" | "skipped-check" => {
                for (_, name, status, _) in &mut forge.more_jobs {
                    if *name == "check" {
                        *status = if case == "failed-check" {
                            "failure"
                        } else {
                            "skipped"
                        };
                    }
                }
            }
            "skipped-release" => {
                for name in ["nix-build", "flake-check"] {
                    forge.more_jobs.push((997, name, "skipped", String::new()));
                }
            }
            "cancelled-extra" | "running-extra" => forge.more_jobs.push((
                997,
                "benchmark",
                if case == "cancelled-extra" {
                    "cancelled"
                } else {
                    "running"
                },
                String::new(),
            )),
            _ => {}
        }
        // The green head need not be the newest run: a later red on the tip still
        // must let its proven descendant repair it.
        red["id"] = json!(1001);
        forge.runs.insert(0, (red, String::new()));
        if case == "unrelated" {
            // A green sibling does not contain the red trunk tip.
            git(&["switch", "-q", "side"]);
        }
        let standing = stand(forge);
        let (code, output) = landing_in(&standing, json!({}), Some(&dir));
        assert_eq!(
            code,
            if matches!(case, "green" | "skipped-release") {
                0
            } else if case == "unknown-red" {
                4
            } else {
                1
            },
            "{case}: {output}"
        );
        if matches!(case, "green" | "skipped-release") {
            assert!(
                output.contains(&head) && output.contains("forge id 1001"),
                "{output}"
            );
        }
        if case == "unrelated" {
            git(&["switch", "-q", "fix"]);
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}

fn tool() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/wait-run")
}

fn fixture(name: &str) -> String {
    std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name),
    )
    .expect("a fixture")
}

/// One run, in the shape the forge lists it.
fn run(id: u64, branch: &str, sha: &str, status: &str) -> Value {
    json!({
        "id": id,
        "title": "A change",
        "workflow_id": "branch.yml",
        "index_in_repo": id - 2,
        "prettyref": branch,
        "commit_sha": sha,
        "event": "push",
        "trigger_event": "push",
        "status": status,
        "html_url": format!("http://forge.invalid/homer/jojobot/actions/runs/{}", id - 2),
    })
}

/// What the stand-in forge holds, and how often each path was asked.
#[derive(Default)]
struct Forge {
    /// Every run, newest first, as `(run, job log)`.
    runs: Vec<(Value, String)>,
    /// Branches the forge holds: name and head.
    branches: Vec<(&'static str, String)>,
    /// A run that reads `running` for this many asks of the list, then its own status.
    running_for: usize,
    /// Only the run with this forge id reads `running` for those asks; every run when none.
    running_run: Option<u64>,
    /// The forge answers 500 to this many asks before it answers anything.
    down_for: usize,
    /// Return a foreign run despite the requested head, so the reader must check it.
    ignore_head_sha: bool,
    /// No run holds the head a landing asks about. Unless a case says so, a head that no
    /// run of the case names has a green report of its own.
    unproven_head: bool,
    /// The name of the job each run has; `report` when none.
    job_name: Option<&'static str>,
    /// The primary job's log has been removed by the forge.
    gone_log: bool,
    /// The status of each run's primary job when it is not the run's own: a run
    /// that reads `running` while a job of it has ended.
    primary_status: Option<&'static str>,
    /// Jobs beyond the first of a run: the run's id, the job's name and
    /// status, and its log.
    more_jobs: Vec<(u64, &'static str, &'static str, String)>,
    /// The forge answers 500 to the list that names no head: the read that looks
    /// for a newer run on the same ref.
    fails_the_unfiltered_list: bool,
    /// Serve the run list a page at a time, as the forge does: `limit` runs for
    /// the `page` asked, and nothing past the last page.
    paged: bool,
}

struct Standing {
    addr: String,
    asked: Arc<Mutex<Vec<String>>>,
}

impl Standing {
    fn asked_for(&self, part: &str) -> usize {
        self.asked
            .lock()
            .expect("the log")
            .iter()
            .filter(|path| path.contains(part))
            .count()
    }
}

/// A stand-in forge on a free local port, answering until the test ends.
fn stand(mut forge: Forge) -> Standing {
    // The trunk the landing cases name always exists on a real forge. Unless a case says
    // where it stands, its tip is the sha the cases' red runs carry, so a red blocks.
    if !forge.branches.iter().any(|(name, _)| *name == "em-carry") {
        forge.branches.push(("em-carry", RED_SHA.into()));
    }
    let listener = TcpListener::bind("127.0.0.1:0").expect("a local port");
    let addr = format!("http://{}", listener.local_addr().expect("an address"));
    let asked = Arc::new(Mutex::new(Vec::new()));
    let log = asked.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut request = [0u8; 4096];
            let read = stream.read(&mut request).unwrap_or(0);
            let text = String::from_utf8_lossy(&request[..read]).to_string();
            let path = text
                .split_whitespace()
                .nth(1)
                .unwrap_or_default()
                .to_string();
            log.lock().expect("the log").push(path.clone());
            let lists = log
                .lock()
                .expect("the log")
                .iter()
                .filter(|p| p.contains("/actions/runs?"))
                .count();
            let asks = log.lock().expect("the log").len();
            let (code, body) = if asks <= forge.down_for {
                (500, "the forge is down".to_string())
            } else {
                answer(&forge, &path, lists)
            };
            let _ = write!(
                stream,
                "HTTP/1.1 {code} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    Standing { addr, asked }
}

fn answer(forge: &Forge, path: &str, lists: usize) -> (u16, String) {
    let Some(rest) = path.strip_prefix(REPO) else {
        return (404, "404 page not found".into());
    };
    let query = |key: &str| {
        rest.split_once('?').and_then(|(_, q)| {
            q.split('&')
                .find_map(|pair| pair.strip_prefix(&format!("{key}=")))
        })
    };
    if let Some(name) = rest.strip_prefix("/branches/") {
        return match forge.branches.iter().find(|(held, _)| *held == name) {
            Some((name, head)) => (
                200,
                json!({"name": name, "commit": {"id": head}}).to_string(),
            ),
            None => (404, "404 page not found".into()),
        };
    }
    if rest.starts_with("/actions/runs?") {
        if forge.fails_the_unfiltered_list && query("head_sha").is_none() {
            return (500, "the forge is down".to_string());
        }
        // A second page is always empty unless the forge is paged.
        let on_page = query("page").is_none_or(|page| page == "1");
        let (skip, take) = if forge.paged {
            let take: usize = query("limit").and_then(|n| n.parse().ok()).unwrap_or(50);
            let page: usize = query("page").and_then(|n| n.parse().ok()).unwrap_or(1);
            ((page - 1) * take, take)
        } else {
            (0, usize::MAX)
        };
        let mut listed: Vec<Value> = forge
            .runs
            .iter()
            .map(|(run, _)| {
                let mut run = run.clone();
                if lists <= forge.running_for && forge.running_run.is_none_or(|id| run["id"] == id)
                {
                    run["status"] = json!("running");
                }
                run
            })
            .filter(|run| {
                forge.ignore_head_sha
                    || query("head_sha").is_none_or(|sha| run["commit_sha"] == sha)
            })
            .filter(|_| on_page || forge.paged)
            .skip(skip)
            .take(take)
            .collect();
        // Only a landing asks for the runs of one head by page.
        if let (Some(sha), Some("1")) = (query("head_sha"), query("page"))
            && listed.is_empty()
            && !forge.unproven_head
        {
            listed.push(run(HEAD_PROOF, "dev-case-work", sha, "success"));
        }
        return (
            200,
            json!({"total_count": listed.len(), "workflow_runs": listed}).to_string(),
        );
    }
    if let Some(id) = rest
        .strip_prefix("/actions/runs/")
        .and_then(|r| r.strip_suffix("/jobs"))
    {
        let run_id = id.parse::<u64>().unwrap_or(0);
        if run_id == HEAD_PROOF {
            let job = json!({"id": 1000 + run_id, "name": "report", "status": "success"});
            return (200, json!([job]).to_string());
        }
        // **A job reads `running` for as long as its run does**: the forge does not
        // hold a run going beside a job that has ended and a status of its own.
        let status =
            if lists <= forge.running_for && forge.running_run.is_none_or(|id| run_id == id) {
                "running"
            } else {
                forge.primary_status.unwrap_or_else(|| {
                    forge
                        .runs
                        .iter()
                        .find(|(run, _)| run["id"] == run_id)
                        .map_or("success", |(run, _)| {
                            run["status"].as_str().unwrap_or("success")
                        })
                })
            };
        let mut jobs = vec![json!({"id": 1000 + run_id, "run_id": run_id,
                    "name": forge.job_name.unwrap_or("report"), "status": status})];
        for (index, (of_run, name, job_status, _)) in forge.more_jobs.iter().enumerate() {
            if *of_run == run_id {
                jobs.push(json!({"id": 9000 + index, "run_id": run_id,
                    "name": name, "status": job_status}));
            }
        }
        return (200, json!(jobs).to_string());
    }
    if let Some(job) = rest
        .strip_prefix("/actions/jobs/")
        .and_then(|r| r.strip_suffix("/logs"))
    {
        let job: u64 = job.parse().unwrap_or(0);
        if job == 1000 + HEAD_PROOF {
            return (200, "verdict: GREEN\nlog: target/bar/report.log\n".into());
        }
        if forge.gone_log && job < 9000 {
            return (404, "404 page not found".into());
        }
        // The forge keeps no log for a job that never ran: a skipped job's log is a 404.
        if job >= 9000 {
            return match forge.more_jobs.get((job - 9000) as usize) {
                // The forge keeps no log for a job that never ran, whatever its status.
                Some((_, _, status, log)) if *status == "skipped" || log.is_empty() => {
                    (404, "404 page not found".into())
                }
                Some((_, _, _, log)) => (200, log.clone()),
                None => (404, "404 page not found".into()),
            };
        }
        let id = job.saturating_sub(1000);
        return match forge.runs.iter().find(|(run, _)| run["id"] == id) {
            Some((run, _)) if run["status"] == "skipped" => (404, "404 page not found".into()),
            Some((_, log)) => (200, log.clone()),
            None => (404, "404 page not found".into()),
        };
    }
    (404, "404 page not found".into())
}

/// The tool, run against a stand-in forge, with the exit code and both streams.
fn wait(standing: &Standing, args: &[&str]) -> (i32, String, String) {
    let ran = Command::new(tool())
        .args(args)
        .args(["--interval", "0.05", "--timeout", "5"])
        .env("WAIT_RUN_API", format!("{}{REPO}", standing.addr))
        .output()
        .expect("the tool runs");
    (
        ran.status.code().expect("it exits"),
        String::from_utf8_lossy(&ran.stdout).to_string(),
        String::from_utf8_lossy(&ran.stderr).to_string(),
    )
}

/// The tool as `wait` runs it, with a timeout of its own.
fn wait_up_to(standing: &Standing, args: &[&str], seconds: &str) -> (i32, String, String) {
    let ran = Command::new(tool())
        .args(args)
        .args(["--interval", "0.05", "--timeout", seconds])
        .env("WAIT_RUN_API", format!("{}{REPO}", standing.addr))
        .output()
        .expect("the tool runs");
    (
        ran.status.code().expect("it exits"),
        String::from_utf8_lossy(&ran.stdout).to_string(),
        String::from_utf8_lossy(&ran.stderr).to_string(),
    )
}

fn two_runs_of_one_commit() -> Forge {
    Forge {
        runs: vec![
            (
                run(225, "dev9-2374r-work", GREEN_SHA, "success"),
                fixture("wait-run-green-job.txt"),
            ),
            (
                run(219, "dev9-2374-work", GREEN_SHA, "failure"),
                fixture("wait-run-red-job.txt"),
            ),
            (
                run(227, "dev9-2403-work", RED_SHA, "failure"),
                fixture("wait-run-red-job.txt"),
            ),
        ],
        branches: vec![
            ("dev9-2374r-work", GREEN_SHA.into()),
            ("dev9-2374-work", GREEN_SHA.into()),
            ("dev9-2403-work", RED_SHA.into()),
        ],
        ..Default::default()
    }
}

/// **A branch finds its own run, even when another branch holds the same
/// commit and failed.** The output is the run, its ref and commit and the verdict
/// block, and nothing else of the log: not what the bar printed before the
/// verdict, not what the job printed after the block, and no timestamps.
#[test]
fn a_green_branch_run_prints_its_verdict_block_and_exits_zero() {
    let forge = stand(two_runs_of_one_commit());
    let (code, out, err) = wait(&forge, &["dev9-2374r-work"]);
    assert_eq!(code, 0, "{out}\n{err}");
    for printed in [
        "run #223",
        "dev9-2374r-work",
        GREEN_SHA,
        "verdict: GREEN",
        "size: ok — 57 files over 2000 lines, 57 listed in size-ratchet.toml",
        "test: ok — 94 suites, 717 passed",
        "log: target/bar/report.log",
    ] {
        assert!(out.contains(printed), "{printed:?} is missing: {out}");
    }
    for left_out in ["bar: report is expected", "2026-10-15T0"] {
        assert!(
            !out.contains(left_out),
            "{left_out:?} is in the output: {out}"
        );
    }
    assert!(
        out.contains("#217"),
        "the other run of the commit is named, not used: {out}"
    );
}

/// **A branch finds its own run when a newer run of the same commit exists on
/// another branch.** The newer one succeeded; this branch's own run failed, and
/// the exit code is the branch's.
#[test]
fn a_branch_finds_its_own_run_when_a_newer_run_of_its_commit_succeeded() {
    let forge = stand(two_runs_of_one_commit());
    let (code, out, err) = wait(&forge, &["dev9-2374-work"]);
    assert_eq!(code, 1, "{out}\n{err}");
    assert!(out.contains("run #217"), "{out}");
    assert!(out.contains("also on this commit: #223"), "{out}");
}

/// **A commit names the newest run it has, and says there are others.** Its exit
/// code is that run's, so the same commit read by branch and by commit can differ.
#[test]
fn a_commit_names_its_newest_run_and_says_what_else_holds_it() {
    let forge = stand(two_runs_of_one_commit());
    let (code, out, err) = wait(&forge, &[GREEN_SHA]);
    assert_eq!(code, 0, "{out}\n{err}");
    assert!(out.contains("run #223"), "{out}");
    assert!(
        out.contains("dev9-2374-work"),
        "the other ref is named: {out}"
    );
}

/// Two targeted runs of one commit, the way parallel dispatches leave it: the newer one
/// (run #227) is green and the older one (run #223) is red and still going for a while.
fn parallel_targeted_runs() -> Forge {
    let mut newer = run(229, "dev-parallel-work", GREEN_SHA, "success");
    newer["workflow_id"] = json!("targeted.yml");
    let mut older = run(225, "dev-parallel-work", GREEN_SHA, "failure");
    older["workflow_id"] = json!("targeted.yml");
    Forge {
        runs: vec![
            (newer, fixture("wait-run-green-job.txt")),
            (older, fixture("wait-run-red-job.txt")),
        ],
        branches: vec![("dev-parallel-work", GREEN_SHA.into())],
        ..Default::default()
    }
}

/// **A run named by its number is the run waited for, even when a newer run holds the
/// same commit and workflow.** The older run is still going when the wait starts; the
/// wait stays on it, ends on its verdict and exits with its code, and the newer run is
/// named as the other run of the commit.
#[test]
fn a_named_run_is_waited_for_beside_a_newer_run_of_its_commit() {
    let forge = stand(Forge {
        running_for: 3,
        running_run: Some(225),
        ..parallel_targeted_runs()
    });
    let (code, out, err) = wait(&forge, &[GREEN_SHA, "--run", "223"]);
    assert_eq!(code, 1, "{out}\n{err}");
    assert!(out.starts_with("run #223 "), "{out}");
    assert!(
        out.contains("also on this commit: #227"),
        "the newer run is named, not used: {out}"
    );
    assert!(
        forge.asked_for("/actions/runs?") >= 4,
        "it asked until the named run ended: {:?}",
        forge.asked.lock().expect("the log")
    );
}

/// **Without a number the newest run is still the one read**, so the same commit reads
/// the other way round: green, with the older run named.
#[test]
fn no_number_still_reads_the_newest_run_of_the_commit() {
    let forge = stand(parallel_targeted_runs());
    let (code, out, err) = wait(&forge, &[GREEN_SHA]);
    assert_eq!(code, 0, "{out}\n{err}");
    assert!(out.starts_with("run #227 "), "{out}");
    assert!(out.contains("also on this commit: #223"), "{out}");
}

/// **A number that no run of the commit carries is never read as another run.** Run #225
/// exists, on another commit; the wait for it on this commit times out and says which run
/// it did not find.
#[test]
fn a_number_no_run_of_the_commit_carries_waits_for_nothing_else() {
    let mut other = run(227, "dev-other-work", RED_SHA, "failure");
    other["workflow_id"] = json!("targeted.yml");
    let mut forge = parallel_targeted_runs();
    forge
        .runs
        .insert(0, (other, fixture("wait-run-red-job.txt")));
    let forge = stand(forge);
    let (code, out, err) = wait_up_to(&forge, &[GREEN_SHA, "--run", "225"], "1");
    assert_eq!(code, 3, "{out}\n{err}");
    assert!(err.contains("run #225"), "{err}");
    assert!(out.is_empty(), "no other run was printed: {out}");
}

#[test]
fn full_dispatch_can_be_read_by_sha_beside_a_newer_targeted_run() {
    let mut full = run(225, "dev-sol-ci-need-work", GREEN_SHA, "failure");
    full["workflow_id"] = json!("pull-request.yml");
    full["event"] = json!("workflow_dispatch");
    let mut targeted = run(229, "dev-sol-ci-need-work", GREEN_SHA, "success");
    targeted["workflow_id"] = json!("targeted.yml");
    let mut other = run(231, "dev-sol-ci-need-work", RED_SHA, "success");
    other["workflow_id"] = json!("pull-request.yml");
    let forge = stand(Forge {
        runs: vec![
            (other, fixture("wait-run-green-job.txt")),
            (targeted, fixture("wait-run-green-job.txt")),
            (full, fixture("wait-run-red-job.txt")),
        ],
        ..Default::default()
    });
    let (code, out, err) = wait(&forge, &[GREEN_SHA, "--workflow", "pull-request.yml"]);
    assert_eq!(code, 1, "{out}{err}");
    assert!(
        out.starts_with("run #223 ") && out.contains(GREEN_SHA),
        "{out}"
    );
}

/// **A dispatched run is found by its workflow's name, with or without `.yml`.**
/// The shape is the one the forge lists for a dispatched prepush run: `event` is
/// empty, `trigger_event` is `workflow_dispatch`, and `workflow_id` is the file
/// name. The paired rows are the file name, which always found it, the bare name a
/// caller types, and a bare name that belongs to another workflow.
#[test]
fn a_dispatched_run_is_found_by_its_workflow_name_with_or_without_yml() {
    let mut dispatched = run(2169, "carry-alpha", GREEN_SHA, "success");
    dispatched["workflow_id"] = json!("prepush.yml");
    dispatched["event"] = json!("");
    dispatched["trigger_event"] = json!("workflow_dispatch");
    let forge = stand(Forge {
        runs: vec![(dispatched, fixture("wait-run-green-job.txt"))],
        ..Default::default()
    });
    for (asked, code) in [("prepush.yml", 0), ("prepush", 0), ("pull-request", 3)] {
        let (got, out, err) = wait(&forge, &[GREEN_SHA, "--workflow", asked]);
        assert_eq!(got, code, "--workflow {asked}: {out}{err}");
    }
}

/// **A red run exits one and names what failed**, by a full commit and by the
/// first eight characters of it.
#[test]
fn a_red_run_exits_one_and_names_the_failed_test() {
    let forge = stand(two_runs_of_one_commit());
    for target in [RED_SHA, &RED_SHA[..8]] {
        let (code, out, err) = wait(&forge, &[target]);
        assert_eq!(code, 1, "{target}: {out}\n{err}");
        for printed in [
            "run #225",
            "dev9-2403-work",
            RED_SHA,
            "verdict: RED",
            "FAILED: every_handle_in_the_workspace_is_on_the_fictional_roster",
        ] {
            assert!(
                out.contains(printed),
                "{target}: {printed:?} is missing: {out}"
            );
        }
        for size in [
            "size: FAILED — 1 offence(s)",
            "memory.rs: grew from 7601 to 7602 lines",
        ] {
            assert!(
                out.contains(size),
                "{target}: the size failure is in the block, {size:?} is missing: {out}"
            );
        }
    }
}

/// **A run that is still going is waited for**, and the verdict comes when it
/// ends. The list is asked again until the status is final.
#[test]
fn a_run_that_is_still_going_is_waited_for() {
    let forge = stand(Forge {
        running_for: 3,
        ..two_runs_of_one_commit()
    });
    let (code, out, err) = wait(&forge, &["dev9-2374r-work"]);
    assert_eq!(code, 0, "{out}\n{err}");
    assert!(out.contains("verdict: GREEN"), "{out}");
    assert!(
        forge.asked_for("/actions/runs?") >= 4,
        "it asked until the run ended: {:?}",
        forge.asked.lock().expect("the log")
    );
}

/// A run of the shape a pull request makes while its last job runs: the report job
/// ended as `report`, and the cleanup job of the run is in `cleanup`. The run's own
/// status stays `running` for as long as the cleanup does.
fn cleanup_beside(report: &'static str, log: &str, cleanup: &'static str) -> Forge {
    Forge {
        runs: vec![(
            run(260, "dev9-3000-work", GREEN_SHA, "running"),
            fixture(log),
        )],
        branches: vec![("dev9-3000-work", GREEN_SHA.into())],
        primary_status: Some(report),
        more_jobs: vec![(260, "artifact-cleanup", cleanup, String::new())],
        ..Default::default()
    }
}

/// **A line waiting on a run gets its verdict when the verdict jobs end, not when
/// the cleanup job of the run does.** The cleanup deletes the run's large artifacts
/// after every job above it and holds no check, but the forge keeps the run `running`
/// until it ends, so a wait on the run status waited for it too: 8 to 24 seconds
/// more on every run. The run here reads `running` for good, its report job has
/// succeeded and its cleanup job is still going.
#[test]
fn a_run_ends_on_its_verdict_while_only_its_cleanup_job_is_still_going() {
    let forge = stand(cleanup_beside(
        "success",
        "wait-run-green-job.txt",
        "running",
    ));
    let (code, out, err) = wait(&forge, &["dev9-3000-work"]);
    assert_eq!(code, 0, "{out}\n{err}");
    assert!(out.contains("verdict: GREEN"), "{out}");
    assert!(
        out.contains("job artifact-cleanup  running"),
        "the cleanup job is named with the status it has: {out}"
    );
    for memory in ["failure", "running"] {
        for check in ["success", "failure"] {
            let log = if check == "success" {
                "wait-run-green-job.txt"
            } else {
                "wait-run-red-job.txt"
            };
            let mut forge = cleanup_beside(check, log, "waiting");
            forge.runs[0].0["status"] = json!(if memory == "failure" {
                "failure"
            } else {
                "running"
            });
            forge.job_name = Some("check");
            forge
                .more_jobs
                .push((260, "memory", memory, fixture("wait-run-red-job.txt")));
            let standing = stand(forge);
            let (code, out, err) = wait(&standing, &["dev9-3000-work"]);
            assert_eq!(
                code,
                i32::from(check == "failure"),
                "memory={memory}, check={check}: {out}{err}"
            );
            assert!(out.contains(&format!("job memory  {memory}")), "{out}");
        }
    }
}

/// **A red job ends the wait the same way**, with its verdict and exit one, while
/// the cleanup job waits to run after it.
#[test]
fn a_red_run_ends_on_its_verdict_while_its_cleanup_job_has_not_started() {
    let forge = stand(cleanup_beside("failure", "wait-run-red-job.txt", "waiting"));
    let (code, out, err) = wait(&forge, &["dev9-3000-work"]);
    assert_eq!(code, 1, "{out}\n{err}");
    assert!(out.contains("verdict: RED"), "{out}");
}

/// **The wait goes on while any verdict job is going**, whatever the cleanup job
/// reads: only that job is let go of. A rooms job still running keeps the run open.
#[test]
fn a_run_with_a_verdict_job_still_going_is_not_ended_by_the_cleanup_job_standing_by() {
    let mut forge = cleanup_beside("success", "wait-run-green-job.txt", "waiting");
    forge
        .more_jobs
        .push((260, "rooms", "running", fixture("wait-run-green-job.txt")));
    let forge = stand(forge);
    let (code, out, err) = wait_up_to(&forge, &["dev9-3000-work"], "0.5");
    assert_eq!(code, 3, "{out}\n{err}");
}

/// **Every place the tool names a run gives its run number first and the forge's
/// database id after it, each labelled.** The forge keeps two numbers for a run:
/// the run's number in the repository, which ends the page address, and a database
/// id that is not it. A line copies the first into `ci_run`. The fixture runs here
/// have ids two above their numbers, as the forge's own do not coincide either.
/// The five places: the pending line, the final line, the other runs of the same
/// commit, the superseder, and the code proof.
#[test]
fn a_run_is_named_by_its_run_number_with_the_forge_id_after_it() {
    let still = stand(Forge {
        running_for: 2,
        ..two_runs_of_one_commit()
    });
    let (code, out, err) = wait(&still, &["dev9-2374r-work"]);
    assert_eq!(code, 0, "{out}\n{err}");
    assert!(
        err.contains("run #223 (forge id 225) is running"),
        "the pending line names the number and the id: {err}"
    );
    assert!(
        out.starts_with("run #223 (forge id 225) "),
        "the final line: {out}"
    );
    assert!(
        out.contains("also on this commit: #217 (forge id 219) "),
        "the other runs of the commit: {out}"
    );
    assert!(
        !out.contains("run #225"),
        "the database id is never called the run number: {out}"
    );

    let log = "2026-10-31T04:00:00.0Z started\n".to_string();
    let replaced = stand(Forge {
        runs: vec![
            (pull_request_run(240, 105, RED_SHA, "running"), log.clone()),
            (pull_request_run(238, 105, GREEN_SHA, "cancelled"), log),
        ],
        ..Default::default()
    });
    let (code, out, err) = wait(&replaced, &[GREEN_SHA]);
    assert_eq!(code, 6, "{out}\n{err}");
    assert!(
        out.contains(&format!(
            "superseded by run #238 (forge id 240) on {RED_SHA}"
        )),
        "{out}"
    );

    let proof = stand(code_forge());
    let (code, out, err) = wait(&proof, &[GREEN_SHA, "--code-proof"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(
        out.contains("code proof: run #995 (forge id 997) "),
        "{out}"
    );
}

/// **A run record with no run number is named by its forge id alone, and says
/// so.** The tool never fills the run number with the database id. **Paired**
/// with the case above, where the record carries the number.
#[test]
fn a_record_without_a_run_number_is_never_given_the_forge_id_as_one() {
    let mut record = run(231, "dev9-2999-work", GREEN_SHA, "success");
    record.as_object_mut().unwrap().remove("index_in_repo");
    let forge = stand(Forge {
        runs: vec![(record, fixture("wait-run-green-job.txt"))],
        branches: vec![("dev9-2999-work", GREEN_SHA.into())],
        ..Default::default()
    });
    let (code, out, err) = wait(&forge, &["dev9-2999-work"]);
    assert_eq!(code, 0, "{out}\n{err}");
    assert!(
        out.starts_with("run (forge id 231; the record carries no run number) "),
        "{out}"
    );
    assert!(!out.contains("run #"), "{out}");
}

/// **A cancelled run exits two**, and says its log holds no verdict.
#[test]
fn a_cancelled_run_exits_two() {
    let forge = stand(Forge {
        runs: vec![(
            run(230, "dev4-2413-work", GREEN_SHA, "cancelled"),
            "2026-10-15T02:00:00.0Z started\n".into(),
        )],
        branches: vec![("dev4-2413-work", GREEN_SHA.into())],
        ..Default::default()
    });
    let (code, out, err) = wait(&forge, &["dev4-2413-work"]);
    assert_eq!(code, 2, "{out}\n{err}");
    assert!(
        out.contains("run #228") && out.contains("cancelled"),
        "{out}"
    );
    assert!(out.contains("no verdict block"), "{out}");
}

/// A pull request run, in the shape the forge lists it: the ref reads `#N`.
fn pull_request_run(id: u64, number: u64, sha: &str, status: &str) -> Value {
    let mut run = run(id, &format!("#{number}"), sha, status);
    run["workflow_id"] = json!("pull-request.yml");
    run["event"] = json!("pull_request");
    run["trigger_event"] = json!("pull_request");
    run
}

/// **A cancelled run that a newer push to its pull request superseded says so,
/// and exits six.** The newest such run is named with its commit. Without this a
/// line cannot tell a superseded run from a red trunk. **Paired**: a newer run on
/// another pull request does not supersede it, and a cancelled run with no newer
/// run on its ref exits two and says none was found.
#[test]
fn a_cancelled_run_a_newer_push_superseded_names_it_and_exits_six() {
    let log = "2026-10-31T04:00:00.0Z started\n";
    let forge = stand(Forge {
        runs: vec![
            (
                pull_request_run(240, 105, RED_SHA, "running"),
                log.to_string(),
            ),
            (
                pull_request_run(238, 105, GREEN_SHA, "cancelled"),
                log.to_string(),
            ),
        ],
        ..Default::default()
    });
    let (code, out, err) = wait(&forge, &[GREEN_SHA]);
    assert_eq!(code, 6, "{out}\n{err}");
    assert!(
        out.contains(&format!(
            "superseded by run #238 (forge id 240) on {RED_SHA}"
        )),
        "{out}"
    );

    let other = stand(Forge {
        runs: vec![
            (
                pull_request_run(241, 106, RED_SHA, "running"),
                log.to_string(),
            ),
            (
                pull_request_run(238, 105, GREEN_SHA, "cancelled"),
                log.to_string(),
            ),
        ],
        ..Default::default()
    });
    let (code, out, err) = wait(&other, &[GREEN_SHA]);
    assert_eq!(code, 2, "{out}\n{err}");
    assert!(
        out.contains("cancelled; no newer run found"),
        "a run on another pull request was named as the superseder: {out}"
    );
    assert!(!out.contains("superseded by"), "{out}");
}

/// **Each clause of the superseder is held by a case of its own.** A newer run
/// of ANOTHER workflow on the same ref, and an OLDER run of the same workflow,
/// do not supersede; of two newer runs the newest is named, whatever order the
/// forge lists them in. Every refusal is read beside the positive: the newest
/// run is named in the last case, so the first two cannot pass on a tool that
/// names nobody.
#[test]
fn only_a_newer_run_of_the_same_workflow_on_the_same_ref_supersedes_and_the_newest_is_named() {
    let log = "2026-10-31T04:00:00.0Z started\n";
    let mut other_workflow = pull_request_run(240, 105, RED_SHA, "running");
    other_workflow["workflow_id"] = json!("release.yml");
    let different_workflow = stand(Forge {
        runs: vec![
            (other_workflow, log.to_string()),
            (
                pull_request_run(238, 105, GREEN_SHA, "cancelled"),
                log.to_string(),
            ),
        ],
        ..Default::default()
    });
    let (code, out, err) = wait(&different_workflow, &[GREEN_SHA]);
    assert_eq!(code, 2, "{out}\n{err}");
    assert!(out.contains("cancelled; no newer run found"), "{out}");

    let older = stand(Forge {
        runs: vec![
            (
                pull_request_run(238, 105, GREEN_SHA, "cancelled"),
                log.to_string(),
            ),
            (
                pull_request_run(230, 105, RED_SHA, "success"),
                log.to_string(),
            ),
        ],
        ..Default::default()
    });
    let (code, out, err) = wait(&older, &[GREEN_SHA]);
    assert_eq!(code, 2, "{out}\n{err}");
    assert!(out.contains("cancelled; no newer run found"), "{out}");

    // The older of the two newer runs is listed first, so a tool that takes the
    // first match names 239.
    let two_newer = stand(Forge {
        runs: vec![
            (
                pull_request_run(239, 105, RED_SHA, "running"),
                log.to_string(),
            ),
            (
                pull_request_run(240, 105, RED_SHA, "running"),
                log.to_string(),
            ),
            (
                pull_request_run(238, 105, GREEN_SHA, "cancelled"),
                log.to_string(),
            ),
        ],
        ..Default::default()
    });
    let (code, out, err) = wait(&two_newer, &[GREEN_SHA]);
    assert_eq!(code, 6, "{out}\n{err}");
    assert!(
        out.contains("superseded by run #238 (forge id 240)"),
        "{out}"
    );
}

/// **A read of the forge that failed does not say that no newer run was found.**
/// The failure is not an absence: the line says the forge did not answer, and the
/// exit stays two. **Paired** with the case above, where the same list answers
/// and the absence is said.
#[test]
fn a_failed_read_for_a_newer_run_says_it_failed_and_not_that_none_was_found() {
    let log = "2026-10-31T04:00:00.0Z started\n";
    let forge = stand(Forge {
        runs: vec![
            (
                pull_request_run(240, 105, RED_SHA, "running"),
                log.to_string(),
            ),
            (
                pull_request_run(238, 105, GREEN_SHA, "cancelled"),
                log.to_string(),
            ),
        ],
        fails_the_unfiltered_list: true,
        ..Default::default()
    });
    let (code, out, err) = wait(&forge, &[GREEN_SHA]);
    assert_eq!(code, 2, "{out}\n{err}");
    assert!(err.contains("did not say what replaced it"), "{err}");
    assert!(out.contains("did not say whether a newer run"), "{out}");
    assert!(!out.contains("no newer run found"), "{out}");
}

/// **A skipped run is not superseded.** It exits two like a cancelled one, but
/// nothing cancelled it, so a newer run on its ref does not name a superseder.
#[test]
fn a_skipped_run_with_a_newer_run_on_its_ref_is_not_called_superseded() {
    let forge = stand(Forge {
        runs: vec![
            (
                pull_request_run(240, 105, RED_SHA, "running"),
                String::new(),
            ),
            (
                pull_request_run(238, 105, GREEN_SHA, "skipped"),
                String::new(),
            ),
        ],
        ..Default::default()
    });
    let (code, out, err) = wait(&forge, &[GREEN_SHA]);
    assert_eq!(code, 2, "{out}\n{err}");
    assert!(!out.contains("superseded by"), "{out}");
}

/// **A red job wins over a newer run.** The verdict block says red, and the run
/// exits one, whether or not a newer push exists.
#[test]
fn a_red_job_in_a_superseded_run_still_exits_one() {
    let forge = stand(Forge {
        runs: vec![
            (
                pull_request_run(240, 105, GREEN_SHA, "running"),
                String::new(),
            ),
            (
                pull_request_run(238, 105, RED_SHA, "cancelled"),
                fixture("wait-run-rooms-red-job.txt"),
            ),
        ],
        ..Default::default()
    });
    let (code, out, err) = wait(&forge, &[RED_SHA]);
    assert_eq!(code, 1, "{out}\n{err}");
    assert!(out.contains("verdict: RED"), "{out}");
    assert!(!out.contains("superseded by"), "{out}");
}

/// **A commit with no run in time exits three**, saying what it waited for.
#[test]
fn a_commit_with_no_run_in_time_exits_three() {
    let forge = stand(Forge {
        runs: Vec::new(),
        branches: vec![("dev4-2413-work", GREEN_SHA.into())],
        ..Default::default()
    });
    let ran = Command::new(tool())
        .args(["dev4-2413-work", "--interval", "0.05", "--timeout", "0.5"])
        .env("WAIT_RUN_API", format!("{}{REPO}", forge.addr))
        .output()
        .expect("the tool runs");
    assert_eq!(ran.status.code(), Some(3));
    let err = String::from_utf8_lossy(&ran.stderr);
    assert!(
        err.contains(GREEN_SHA),
        "it says which commit it waited for: {err}"
    );
}

/// **A branch the forge does not hold exits four**, and says to push it.
#[test]
fn a_branch_the_forge_does_not_hold_exits_four() {
    let forge = stand(two_runs_of_one_commit());
    let (code, _, err) = wait(&forge, &["no-such-branch"]);
    assert_eq!(code, 4, "{err}");
    assert!(
        err.contains("no-such-branch") && err.contains("push"),
        "{err}"
    );
}

/// **The bar's own rendering is what the tool reads.** The job log here is made of
/// what the bar prints, rendered by the bar, between lines the job prints before
/// and after it, so a change to the bar's first or last line of the block is a
/// change this case sees. The block comes out whole.
#[test]
fn the_bar_s_own_block_comes_out_whole() {
    let mut summary = jojobot_bar::Summary::new();
    summary.phase_ok("build", "compiled");
    summary.phase_failed("test", "3 suites, 1 failed");
    summary.log("target/bar/report.log", 12);
    let block = summary.render();
    let stamped: String = block
        .lines()
        .map(|line| format!("2026-10-15T02:36:34.1Z {line}\n"))
        .collect();
    let log = format!(
        "2026-10-15T02:30:00.0Z noise before\n{stamped}2026-10-15T02:36:35.0Z noise after\n"
    );
    let forge = stand(Forge {
        runs: vec![(run(240, "dev4-2413-work", GREEN_SHA, "failure"), log)],
        branches: vec![("dev4-2413-work", GREEN_SHA.into())],
        ..Default::default()
    });
    let (code, out, err) = wait(&forge, &["dev4-2413-work"]);
    assert_eq!(code, 1, "{out}\n{err}");
    assert!(
        out.contains(block.trim_end()),
        "the whole block is printed: {out}"
    );
    assert!(!out.contains("noise"), "{out}");
}

/// **A cancelled run exits two**, and a run with no complete block in its log says
/// so rather than guessing where a block ends. A skipped run exits two as well, and
/// has no log to say anything about.
#[test]
fn a_run_that_did_not_finish_says_its_log_holds_no_block() {
    for status in ["cancelled", "skipped"] {
        let forge = stand(Forge {
            runs: vec![(
                run(230, "dev4-2413-work", GREEN_SHA, status),
                "2026-10-15T02:00:00.0Z verdict: RED\n2026-10-15T02:00:01.0Z test: FAILED\n".into(),
            )],
            branches: vec![("dev4-2413-work", GREEN_SHA.into())],
            ..Default::default()
        });
        let (code, out, err) = wait(&forge, &["dev4-2413-work"]);
        assert_eq!(code, 2, "{status}: {out}\n{err}");
        if status == "cancelled" {
            assert!(
                out.contains("no verdict block"),
                "{status}: a verdict with no closing line is no block: {out}"
            );
        }
    }
}

/// **A skipped job has no log, and the exit code is still the run's verdict.** A
/// dispatch that names one job leaves the other skipped, and the forge answers 404
/// to the log of a job that never ran. The skipped job is named with its status
/// and no log is asked for.
#[test]
fn a_skipped_job_beside_a_green_one_is_named_and_the_run_exits_zero() {
    let forge = stand(Forge {
        runs: vec![(
            run(251, "dev9-2647-work", GREEN_SHA, "success"),
            fixture("wait-run-green-job.txt"),
        )],
        branches: vec![("dev9-2647-work", GREEN_SHA.into())],
        more_jobs: vec![(251, "rooms", "skipped", String::new())],
        ..Default::default()
    });
    let (code, out, err) = wait(&forge, &["dev9-2647-work"]);
    assert_eq!(code, 0, "{out}\n{err}");
    assert!(out.contains("job rooms  skipped"), "{out}");
    assert!(out.contains("verdict: GREEN"), "{out}");
    assert!(!err.contains("Traceback"), "{err}");
    assert_eq!(
        forge.asked_for("/actions/jobs/9000/logs"),
        0,
        "a skipped job's log was asked for"
    );
}

/// **A skipped job beside a red one changes nothing about the red one.** The exit
/// code is one, the red block is printed, the skipped job is named, and no log is
/// asked for it.
#[test]
fn a_skipped_job_beside_a_red_one_is_named_and_the_run_exits_one() {
    let forge = stand(Forge {
        runs: vec![(
            run(253, "dev9-2647-work", RED_SHA, "failure"),
            fixture("wait-run-rooms-red-job.txt"),
        )],
        branches: vec![("dev9-2647-work", RED_SHA.into())],
        more_jobs: vec![(253, "rooms", "skipped", String::new())],
        ..Default::default()
    });
    let (code, out, err) = wait(&forge, &["dev9-2647-work"]);
    assert_eq!(code, 1, "{out}\n{err}");
    assert!(out.contains("verdict: RED"), "{out}");
    assert!(out.contains("job rooms  skipped"), "{out}");
    assert_eq!(
        forge.asked_for("/actions/jobs/9000/logs"),
        0,
        "a skipped job's log was asked for"
    );
}

/// **A red job makes the run exit one, whatever the run's own status.** The sibling
/// watcher cancels the run when a job goes red, so the run of a red report job reads
/// `cancelled` and its other job read cancelled with no log. The printed block says
/// red, and the exit code says so too, not two.
#[test]
fn a_red_job_in_a_cancelled_run_exits_one() {
    let forge = stand(Forge {
        runs: vec![(
            run(254, "dev9-2647-work", RED_SHA, "cancelled"),
            fixture("wait-run-rooms-red-job.txt"),
        )],
        branches: vec![("dev9-2647-work", RED_SHA.into())],
        more_jobs: vec![(254, "rooms", "cancelled", String::new())],
        ..Default::default()
    });
    let (code, out, err) = wait(&forge, &["dev9-2647-work"]);
    assert_eq!(code, 1, "{out}\n{err}");
    assert!(out.contains("verdict: RED"), "{out}");
    assert!(out.contains("job rooms  cancelled"), "{out}");
}

/// **A job with no log is named whatever its status.** A job cancelled before it
/// started has no log either, and the forge answers 404 to it. The run keeps the
/// exit code of its own status, here two for a cancelled run, and the other job's
/// block still prints.
#[test]
fn a_job_cancelled_before_it_started_has_no_log_and_the_run_exits_two() {
    let forge = stand(Forge {
        runs: vec![(
            run(252, "dev9-2647-work", GREEN_SHA, "cancelled"),
            fixture("wait-run-green-job.txt"),
        )],
        branches: vec![("dev9-2647-work", GREEN_SHA.into())],
        more_jobs: vec![(252, "rooms", "cancelled", String::new())],
        ..Default::default()
    });
    let (code, out, err) = wait(&forge, &["dev9-2647-work"]);
    assert_eq!(code, 2, "{out}\n{err}");
    assert!(out.contains("job rooms  cancelled"), "{out}");
    assert!(out.contains("no log of the rooms job"), "{out}");
    assert!(out.contains("verdict: GREEN"), "{out}");
    assert!(!err.contains("Traceback"), "{err}");
}

/// **Every job of the run prints, whatever its name.** A job called `build`
/// carries a block like any other, and the line above it names the job and its
/// status.
#[test]
fn a_job_prints_its_block_under_its_own_name() {
    let forge = stand(Forge {
        runs: vec![(
            run(231, "dev4-2413-work", GREEN_SHA, "success"),
            fixture("wait-run-green-job.txt"),
        )],
        branches: vec![("dev4-2413-work", GREEN_SHA.into())],
        job_name: Some("build"),
        ..Default::default()
    });
    let (code, out, err) = wait(&forge, &["dev4-2413-work"]);
    assert_eq!(code, 0, "{out}\n{err}");
    assert!(out.contains("job build  success"), "{out}");
    assert!(out.contains("verdict: GREEN"), "{out}");
}

/// A run of the shape a branch push makes: the report job and the rooms job.
fn two_jobs(report: &str, rooms: &str, status: &str) -> Forge {
    Forge {
        runs: vec![(run(250, "dev9-2647-work", RED_SHA, status), fixture(report))],
        branches: vec![("dev9-2647-work", RED_SHA.into())],
        more_jobs: vec![(250, "rooms", status_of(rooms), fixture(rooms))],
        ..Default::default()
    }
}

/// The status the forge gives a job whose log is this fixture.
fn status_of(log: &str) -> &'static str {
    if log == "wait-run-green-job.txt" {
        "success"
    } else {
        "failure"
    }
}

/// **A run with a green job and a red job prints both blocks and exits one.**
/// The red block is the rooms job's, cut from a real run whose rooms job failed
/// two tests while its report job passed; the line `verdict: RED` in
/// `wait-run-rooms-red-job.txt` is what makes the rooms job red.
#[test]
fn a_green_job_and_a_red_job_both_print_and_the_run_exits_one() {
    let forge = stand(two_jobs(
        "wait-run-green-job.txt",
        "wait-run-rooms-red-job.txt",
        "failure",
    ));
    let (code, out, err) = wait(&forge, &["dev9-2647-work"]);
    assert_eq!(code, 1, "{out}\n{err}");
    for printed in [
        "job report  failure",
        "verdict: GREEN",
        "job rooms  failure",
        "verdict: RED",
        "FAILED: every_check_fails_on_a_room_nobody_worked_in",
        "FAILED: every_check_holds_for_a_route_nobody_predicted",
    ] {
        assert!(out.contains(printed), "{printed:?} is missing: {out}");
    }
}

/// **A job the runner killed prints RUNNER DIED with the line that says so, and
/// a run with no red job exits five.** Each fixture is a cut of a real log of a
/// job the runner lost, and the line that makes the classifier fire is quoted:
/// `RUN signal: terminated` (a runner restart), `context canceled` (the step
/// cancelled after it), `failed to stat working directory` (the runner's work
/// directory gone) and `No such file or directory (os error 2)` (the bar lost
/// its own directory) before any verdict.
#[test]
fn a_job_the_runner_killed_prints_runner_died_and_the_run_exits_five() {
    for (fixture_name, line) in [
        (
            "wait-run-runner-terminated-job.txt",
            "[runner]: RUN signal: terminated",
        ),
        (
            "wait-run-runner-canceled-job.txt",
            "[runner]: context canceled",
        ),
        (
            "wait-run-runner-stat-job.txt",
            "failed to stat working directory",
        ),
        (
            "wait-run-runner-enoent-job.txt",
            "bar: No such file or directory (os error 2)",
        ),
    ] {
        let forge = stand(two_jobs(fixture_name, fixture_name, "failure"));
        let (code, out, err) = wait(&forge, &["dev9-2647-work"]);
        assert_eq!(code, 5, "{fixture_name}: {out}\n{err}");
        for job in ["report", "rooms"] {
            let died = out
                .lines()
                .skip_while(|l| !l.starts_with(&format!("job {job} ")))
                .find(|l| l.starts_with("RUNNER DIED"))
                .unwrap_or_else(|| panic!("{fixture_name}: {job} has no RUNNER DIED: {out}"));
            assert!(
                died.contains(line),
                "{fixture_name}: the line quoted is {died:?}"
            );
        }
        assert!(!out.contains("no verdict block"), "{fixture_name}: {out}");
    }
}

/// Job 13951 of run 4514 failed both history assertions before Dolt shut down.
/// The fixture keeps its failure lines and puts the shutdown last, so cleanup
/// cannot hide a test failure even without the bar's verdict block. The
/// `summary`, `named` and `panic` shapes are the observed lines filtered to one
/// kind each; the real log holds them together.
#[test]
fn test_red_before_shutdown_exits_one_and_names_the_failed_tests() {
    let observed = fixture("wait-run-test-red-shutdown-job.txt");
    for (evidence, log) in [
        ("all", observed.clone()),
        (
            "summary",
            observed
                .lines()
                .filter(|l| l.contains("test result:") || l.contains("stats stopped:"))
                .collect::<Vec<_>>()
                .join("\n"),
        ),
        (
            "named",
            observed
                .lines()
                .filter(|l| l.contains(" ... FAILED") || l.contains("stats stopped:"))
                .collect::<Vec<_>>()
                .join("\n"),
        ),
        (
            "panic",
            observed
                .lines()
                .filter(|l| l.contains("panicked at") || l.contains("stats stopped:"))
                .collect::<Vec<_>>()
                .join("\n"),
        ),
    ] {
        for status in ["failure", "cancelled"] {
            let forge = stand(Forge {
                runs: vec![(run(250, "dev9-2647-work", RED_SHA, status), log.clone())],
                ..Default::default()
            });
            let (code, out, err) = wait(&forge, &[RED_SHA]);
            assert_eq!(code, 1, "{evidence}/{status}: {out}\n{err}");
            assert!(out.contains("verdict: RED"), "{evidence}: {out}");
            assert!(!out.contains("RUNNER DIED"), "{evidence}: {out}");
            if evidence != "summary" {
                for name in [
                    "the_unscaled_seed_and_its_restored_claims_state_hold_the_same_history",
                    "scaled_claim_rows_and_the_restored_claims_state_hold_the_same_history",
                ] {
                    assert!(
                        out.contains(&format!("FAILED: {name}")),
                        "{evidence}: {out}"
                    );
                }
            }
        }
    }
}

#[test]
fn test_red_before_shutdown_still_defers_to_a_verdict_block() {
    let log = format!(
        "{}\n{}",
        fixture("wait-run-green-job.txt"),
        fixture("wait-run-test-red-shutdown-job.txt")
    );
    let forge = stand(Forge {
        runs: vec![(run(250, "dev9-2647-work", RED_SHA, "success"), log)],
        ..Default::default()
    });
    let (code, out, err) = wait(&forge, &[RED_SHA]);
    assert_eq!(code, 0, "{out}\n{err}");
    assert!(out.contains("verdict: GREEN"), "{out}");
    assert!(
        !out.contains("verdict: RED") && !out.contains("RUNNER DIED"),
        "{out}"
    );
}

/// A job that succeeded and wrote no verdict block can still print a panic or a
/// `FAILED` line: a `should_panic` case, a worker under `--nocapture`. The test
/// lines name a failure only for a job the forge did not report a success.
#[test]
fn a_successful_job_with_test_failure_lines_and_no_block_stays_green() {
    let log = fixture("wait-run-test-red-shutdown-job.txt");
    let forge = stand(Forge {
        runs: vec![(run(250, "dev9-2647-work", RED_SHA, "success"), log)],
        ..Default::default()
    });
    let (code, out, err) = wait(&forge, &[RED_SHA]);
    assert_eq!(code, 0, "{out}\n{err}");
    assert!(
        !out.contains("verdict: RED") && !out.contains("FAILED:"),
        "{out}"
    );
}

/// A `test ... FAILED` line names the test. A thread name is only the fallback,
/// so a worker thread that panicked inside the test is not listed as a test.
#[test]
fn a_failed_test_line_names_the_test_before_the_thread_that_panicked() {
    let log = "thread 'worker-3' panicked at crates/a/src/lib.rs:1:1:\n\
               test the_real_case ... FAILED\n\
               test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out\n";
    let forge = stand(Forge {
        runs: vec![(
            run(250, "dev9-2647-work", RED_SHA, "failure"),
            log.to_string(),
        )],
        ..Default::default()
    });
    let (code, out, err) = wait(&forge, &[RED_SHA]);
    assert_eq!(code, 1, "{out}\n{err}");
    assert!(out.contains("FAILED: the_real_case"), "{out}");
    assert!(!out.contains("worker-3"), "{out}");
}

/// **A red job outranks a dead one.** A test that failed is the news, and the
/// dead job is named beside it.
#[test]
fn a_red_job_beside_a_dead_one_exits_one_and_names_both() {
    let forge = stand(two_jobs(
        "wait-run-rooms-red-job.txt",
        "wait-run-runner-terminated-job.txt",
        "failure",
    ));
    let (code, out, err) = wait(&forge, &["dev9-2647-work"]);
    assert_eq!(code, 1, "{out}\n{err}");
    assert!(out.contains("verdict: RED"), "{out}");
    assert!(out.contains("RUNNER DIED"), "{out}");
}

/// **A run whose jobs are all green exits zero and prints every block.**
#[test]
fn a_run_of_two_green_jobs_exits_zero() {
    let forge = stand(two_jobs(
        "wait-run-green-job.txt",
        "wait-run-green-job.txt",
        "success",
    ));
    let (code, out, err) = wait(&forge, &["dev9-2647-work"]);
    assert_eq!(code, 0, "{out}\n{err}");
    assert_eq!(out.matches("verdict: GREEN").count(), 2, "{out}");
    assert!(!out.contains("RUNNER DIED"), "{out}");
}

/// **A cancelled run stays at exit two even when its logs say the runner
/// cancelled the step.** Cancelling is the run's status, not a runner death.
#[test]
fn a_cancelled_run_whose_log_says_context_canceled_still_exits_two() {
    let forge = stand(two_jobs(
        "wait-run-runner-canceled-job.txt",
        "wait-run-runner-canceled-job.txt",
        "cancelled",
    ));
    let (code, out, err) = wait(&forge, &["dev9-2647-work"]);
    assert_eq!(code, 2, "{out}\n{err}");
}

#[test]
fn a_gone_job_log_keeps_the_run_exit_and_reads_the_other_job() {
    for (status, expected) in [("cancelled", 2), ("success", 0)] {
        let forge = stand(Forge {
            gone_log: true,
            ..two_jobs("wait-run-green-job.txt", "wait-run-green-job.txt", status)
        });
        let (code, out, err) = wait(&forge, &["dev9-2647-work"]);
        assert_eq!(code, expected, "{out}\n{err}");
        assert!(out.contains("no log of the report job"), "{out}");
        assert_eq!(out.matches("verdict: GREEN").count(), 1, "{out}");
        assert!(forge.asked_for("/actions/jobs/9000/logs") > 0, "{out}");
        assert!(!err.contains("Traceback"), "{err}");
    }
}

/// **A forge that does not answer is waited out.** The first asks fail with a 500,
/// and the tool asks again until it is answered.
#[test]
fn a_forge_that_is_down_for_a_while_is_waited_out() {
    let forge = stand(Forge {
        down_for: 4,
        ..two_runs_of_one_commit()
    });
    let (code, out, err) = wait(&forge, &["dev9-2374r-work"]);
    assert_eq!(code, 0, "{out}\n{err}");
    assert!(err.contains("did not answer"), "{err}");
}

/// **The start of a commit that two commits share is refused**, and so is one that
/// no run and no commit of the checkout starts with.
#[test]
fn a_short_commit_is_refused_when_it_is_two_commits_or_none() {
    let forge = stand(Forge {
        runs: vec![
            (
                run(
                    250,
                    "dev4-a-work",
                    "aaaaaaa1aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                    "success",
                ),
                String::new(),
            ),
            (
                run(
                    251,
                    "dev4-b-work",
                    "aaaaaaa2aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                    "success",
                ),
                String::new(),
            ),
        ],
        ..Default::default()
    });
    let (code, _, err) = wait(&forge, &["aaaaaaa"]);
    assert_eq!(code, 4, "{err}");
    assert!(err.contains("more than one commit"), "{err}");
    let nowhere = scratch("no-repository");
    let ran = Command::new(tool())
        .args(["bbbbbbb", "--interval", "0.05", "--timeout", "1"])
        .env("WAIT_RUN_API", format!("{}{REPO}", forge.addr))
        .current_dir(&nowhere)
        .output()
        .expect("the tool runs");
    assert_eq!(ran.status.code(), Some(4));
    assert!(String::from_utf8_lossy(&ran.stderr).contains("bbbbbbb"));
}

/// **A commit the checkout knows and no run has yet is waited for.** The start of
/// it is read in the checkout when no run carries it, and the wait times out
/// naming the whole commit.
#[test]
fn a_commit_of_the_checkout_with_no_run_yet_is_waited_for() {
    let repository = scratch("known-commit");
    let git = |args: &[&str]| {
        let ran = Command::new("git")
            .args(args)
            .current_dir(&repository)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .env("GIT_AUTHOR_NAME", "Case")
            .env("GIT_AUTHOR_EMAIL", "case@example.invalid")
            .env("GIT_COMMITTER_NAME", "Case")
            .env("GIT_COMMITTER_EMAIL", "case@example.invalid")
            .output()
            .expect("git runs");
        assert!(ran.status.success(), "{args:?}");
        String::from_utf8_lossy(&ran.stdout).trim().to_string()
    };
    git(&["init", "-b", "main"]);
    git(&["commit", "--allow-empty", "-m", "a commit"]);
    let whole = git(&["rev-parse", "HEAD"]);
    let forge = stand(Forge::default());
    let ran = Command::new(tool())
        .args([&whole[..9], "--interval", "0.05", "--timeout", "0.5"])
        .env("WAIT_RUN_API", format!("{}{REPO}", forge.addr))
        .current_dir(&repository)
        .output()
        .expect("the tool runs");
    assert_eq!(ran.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&ran.stderr).contains(&whole));
}

/// **A call with no target is a usage error and exits four**, not the two argparse
/// would give, which is a cancelled run's.
#[test]
fn a_call_with_no_target_exits_four() {
    let ran = Command::new(tool()).output().expect("the tool runs");
    assert_eq!(ran.status.code(), Some(4));
}

/// **The default wait outlasts the longest job a workflow allows.** A report or
/// rooms job may run as long as its `timeout-minutes`, and the run waits in the
/// queue first, so a default shorter than that bound plus the queue makes a healthy
/// run read as "no run ended" (exit 3) and as a stuck run. The default is read from
/// the tool's own help, the bound from the branch workflow.
#[test]
fn the_default_wait_outlasts_the_longest_job_the_branch_workflow_allows() {
    let help = Command::new(tool()).arg("--help").output().expect("help");
    let help = String::from_utf8_lossy(&help.stdout).into_owned();
    let default: f64 = help
        .split("(default ")
        .nth(1)
        .and_then(|rest| rest.split(')').next())
        .and_then(|seconds| seconds.trim().parse().ok())
        .unwrap_or_else(|| panic!("the help names no default wait: {help}"));
    let workflow = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.forgejo/workflows/branch.yml"),
    )
    .expect("the branch workflow");
    let longest = workflow
        .lines()
        .filter_map(|line| line.trim().strip_prefix("timeout-minutes:"))
        .filter_map(|minutes| minutes.trim().parse::<f64>().ok())
        .fold(0.0, f64::max);
    assert!(longest > 0.0, "the branch workflow bounds no job");
    let queue = 30.0 * 60.0;
    assert!(
        default >= longest * 60.0 + queue,
        "the default wait of {default} s is under the longest job bound of {longest} minutes plus a queue"
    );
}

/// The tool with no API root and no runner context in its environment, however
/// the case runs: a case that itself runs on a runner holds the runner's variables.
fn bare(target: &str, extra: &[(&str, &str)]) -> Command {
    let mut command = Command::new(tool());
    // A directory that is no checkout: a forgejo remote would name an API root.
    command.current_dir(std::env::temp_dir());
    command.args([target, "--interval", "0.05", "--timeout", "2"]);
    for held in [
        "WAIT_RUN_API",
        "GITHUB_ACTIONS",
        "GITHUB_API_URL",
        "GITHUB_REPOSITORY",
    ] {
        command.env_remove(held);
    }
    command.envs(extra.iter().copied());
    command
}

/// **The tool names no forge of its own.** With no API root set, or an empty one,
/// and no runner context, it exits four and names the variable, before it asks
/// anything. A runner's variables count only on a runner (`GITHUB_ACTIONS` true)
/// and only whole (the API URL and the repository both). The proxy points at a
/// closed local port, so a tool that went looking for a forge could reach none and
/// would wait out its timeout instead of answering at once.
#[test]
fn a_call_with_no_api_root_exits_four_and_names_the_variable() {
    let api = "http://127.0.0.1:9/api/v1";
    let cases: [(&str, &[(&str, &str)]); 5] = [
        ("unset", &[]),
        ("empty", &[("WAIT_RUN_API", "")]),
        (
            "runner variables on a host that is no runner",
            &[
                ("GITHUB_API_URL", api),
                ("GITHUB_REPOSITORY", "homer/jojobot"),
            ],
        ),
        (
            "a runner with no repository",
            &[("GITHUB_ACTIONS", "true"), ("GITHUB_API_URL", api)],
        ),
        (
            "a runner with no API URL",
            &[
                ("GITHUB_ACTIONS", "true"),
                ("GITHUB_REPOSITORY", "homer/jojobot"),
            ],
        ),
    ];
    for (what, extra) in cases {
        let ran = bare("a-branch", extra)
            .env("http_proxy", "http://127.0.0.1:9")
            .output()
            .expect("the tool runs");
        let said = String::from_utf8_lossy(&ran.stderr);
        assert_eq!(ran.status.code(), Some(4), "{what}: {said}");
        assert!(said.contains("WAIT_RUN_API"), "{what}: {said}");
        assert!(ran.stdout.is_empty(), "{what}");
    }
}

/// **On a runner the root comes from the runner's own context**: the API URL and
/// the repository the runner sets, joined the way the forge's API is laid out.
/// No host is written in the tool.
#[test]
fn on_a_runner_the_api_root_is_built_from_the_runner_context() {
    let forge = stand(two_runs_of_one_commit());
    let api = format!("{}/api/v1", forge.addr);
    let ran = bare(
        "dev9-2374r-work",
        &[
            ("GITHUB_ACTIONS", "true"),
            ("GITHUB_API_URL", &api),
            ("GITHUB_REPOSITORY", "homer/jojobot"),
        ],
    )
    .output()
    .expect("the tool runs");
    let said = String::from_utf8_lossy(&ran.stderr);
    assert_eq!(ran.status.code(), Some(0), "{said}");
    assert!(String::from_utf8_lossy(&ran.stdout).contains("run #223"));
}

/// **A root that is set wins over the runner's context.**
#[test]
fn a_set_api_root_wins_over_the_runner_context() {
    let forge = stand(two_runs_of_one_commit());
    let root = format!("{}{REPO}", forge.addr);
    let ran = bare(
        "dev9-2374r-work",
        &[
            ("WAIT_RUN_API", &root),
            ("GITHUB_ACTIONS", "true"),
            ("GITHUB_API_URL", "http://127.0.0.1:9/api/v1"),
            ("GITHUB_REPOSITORY", "marge/elsewhere"),
        ],
    )
    .output()
    .expect("the tool runs");
    let said = String::from_utf8_lossy(&ran.stderr);
    assert_eq!(ran.status.code(), Some(0), "{said}");
    assert!(String::from_utf8_lossy(&ran.stdout).contains("run #223"));
}

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(jojobot_bar::scratch::name(&format!(
        "jojobot-wait-run-{tag}"
    )));

    std::fs::create_dir_all(&dir).expect("a scratch directory");
    dir
}

/// A checkout whose `forgejo` remote is `url`, in a directory of its own.
fn checkout_with_remote(url: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(jojobot_bar::scratch::name("jojobot-wait-remote"));
    std::fs::create_dir_all(&dir).unwrap();
    for args in [vec!["init", "-q"], vec!["remote", "add", "forgejo", url]] {
        let made = Command::new("git")
            .args(&args)
            .current_dir(&dir)
            .status()
            .expect("git runs");
        assert!(made.success(), "git {args:?}");
    }
    dir
}

/// **With no API root named, the tool reads the forge the `forgejo` remote names.** An ssh
/// remote holds no web port, so the host is asked on port 3030 over http; the owner and the
/// repository come from the remote's path. The stand-in forge is the proxy, so the request
/// line it logs is the whole URL the tool built.
/// Sabotage: take the port from the remote's own text, whatever its scheme.
#[test]
fn an_ssh_forgejo_remote_names_the_api_root_on_the_default_port() {
    let standing = stand(Forge::default());
    let dir = checkout_with_remote("ssh://forgejo@forge.example.invalid/homer/jojobot.git");
    let ran = bare(GREEN_SHA, &[])
        .current_dir(&dir)
        .env("http_proxy", &standing.addr)
        .env_remove("no_proxy")
        .env_remove("NO_PROXY")
        .output()
        .expect("the tool runs");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        standing.asked_for("http://forge.example.invalid:3030/api/v1/repos/homer/jojobot/") >= 1,
        "{:?}",
        String::from_utf8_lossy(&ran.stderr)
    );
}

/// **An http remote with its own port is read as it stands.** The forge's web server answers
/// where the remote says.
#[test]
fn an_http_forgejo_remote_with_a_port_names_that_port() {
    let standing = stand(Forge::default());
    let dir = checkout_with_remote(&format!("{}/homer/jojobot.git", standing.addr));
    let ran = bare(GREEN_SHA, &[])
        .current_dir(&dir)
        .output()
        .expect("the tool runs");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        standing.asked_for("/actions/runs?") >= 1,
        "{:?}",
        String::from_utf8_lossy(&ran.stderr)
    );
}

/// **An http remote with no port is asked on the default port, over its own scheme.**
/// Sabotage: take no default port for an http remote.
#[test]
fn an_http_forgejo_remote_without_a_port_names_the_default_port() {
    let standing = stand(Forge::default());
    let dir = checkout_with_remote("http://forge.example.invalid/homer/jojobot.git");
    let ran = bare(GREEN_SHA, &[])
        .current_dir(&dir)
        .env("http_proxy", &standing.addr)
        .env_remove("no_proxy")
        .env_remove("NO_PROXY")
        .output()
        .expect("the tool runs");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        standing.asked_for("http://forge.example.invalid:3030/api/v1/repos/homer/jojobot/") >= 1,
        "{:?}",
        String::from_utf8_lossy(&ran.stderr)
    );
}

/// **A forgejo remote that is a path on this host names no forge.** The tool exits four and
/// names the variable, before it asks anything.
#[test]
fn a_forgejo_remote_that_is_a_local_path_names_no_api_root() {
    let dir = checkout_with_remote("/srv/git/jojobot.git");
    let ran = bare(GREEN_SHA, &[])
        .current_dir(&dir)
        .env("http_proxy", "http://127.0.0.1:9")
        .output()
        .expect("the tool runs");
    let _ = std::fs::remove_dir_all(&dir);
    let said = String::from_utf8_lossy(&ran.stderr);
    assert_eq!(ran.status.code(), Some(4), "{said}");
    assert!(said.contains("WAIT_RUN_API"), "{said}");
}

/// **An explicit WAIT_RUN_API wins over the remote.** The remote names a host nothing
/// answers; the stand-in answers only where the variable points.
#[test]
fn an_explicit_api_root_wins_over_the_forgejo_remote() {
    let standing = stand(Forge::default());
    let dir = checkout_with_remote("ssh://forgejo@forge.example.invalid/other/elsewhere.git");
    let (code, out, err) = {
        let ran = bare(
            GREEN_SHA,
            &[("WAIT_RUN_API", &format!("{}{REPO}", standing.addr))],
        )
        .current_dir(&dir)
        .output()
        .expect("the tool runs");
        (
            ran.status.code().expect("it exits"),
            String::from_utf8_lossy(&ran.stdout).to_string(),
            String::from_utf8_lossy(&ran.stderr).to_string(),
        )
    };
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        standing.asked_for("/actions/runs?") >= 1,
        "{code} {out}{err}"
    );
}

/// **A run that is red only in known tests covers HEAD as a green one does**: its green jobs,
/// and its red jobs that the known reds excuse. Any other failure in the run covers nothing.
#[test]
#[cfg(not(jojobot_sandbox))]
fn check_landing_covers_a_head_by_a_run_that_is_red_only_in_known_tests() {
    let dir = std::env::temp_dir().join(jojobot_bar::scratch::name("jojobot-known-red-head"));
    std::fs::create_dir_all(dir.join("crates/jojobot-adapters/src")).unwrap();
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .args([
                "-c",
                "user.name=Case",
                "-c",
                "user.email=case@example.invalid",
            ])
            .args(args)
            .current_dir(&dir)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    };
    let write = |path: &str, text: &str| std::fs::write(dir.join(path), text).unwrap();
    git(&["init", "-q"]);
    write(
        "crates/jojobot-adapters/Cargo.toml",
        "[package]\nname = \"jojobot-adapters\"\n",
    );
    git(&["add", "."]);
    git(&["commit", "-qm", "base"]);
    let base = git(&["rev-parse", "HEAD"]);
    write("crates/jojobot-adapters/src/lib.rs", "// code\n");
    git(&["add", "."]);
    git(&["commit", "-qm", "code"]);
    let head = git(&["rev-parse", "HEAD"]);
    write("CLAUDE.md", "# docs\n");
    git(&["add", "."]);
    git(&["commit", "-qm", "docs on top"]);
    let docs_on_top = git(&["rev-parse", "HEAD"]);

    let red = "level: boundary, 92 jobs\nverdict: RED\nbuild: ok\ntest: FAILED — 1 failed\n  FAILED: tests::known\nlint: ok\nlog: target/bar/check.log\n";
    let partial = "level: branch; left to the boundary: lib-jojobot-adapters;\nverdict: GREEN\nlog: target/bar/report.log\n";
    for (what, checkout, check_log, other, refused) in [
        ("only a known red", &head, red.to_string(), None, false),
        (
            "documentation on top",
            &docs_on_top,
            red.to_string(),
            None,
            false,
        ),
        (
            "a test that is not known",
            &head,
            red.replace("tests::known", "tests::new"),
            None,
            true,
        ),
        (
            "a red lint beside the known test",
            &head,
            red.replace("lint: ok", "lint: FAILED"),
            None,
            true,
        ),
        (
            "another job red in its own way",
            &head,
            red.to_string(),
            Some(red.replace("tests::known", "tests::new")),
            true,
        ),
        (
            "an omitted job that the red run did not run in full",
            &head,
            red.replace("level: boundary, 92 jobs\n", ""),
            None,
            true,
        ),
    ] {
        git(&["checkout", "-q", "--detach", checkout]);
        let mut gate = trunk_gate(101, "success");
        gate["commit_sha"] = json!(base);
        let mut proof = run(103, "dev-case-work", &head, "failure");
        proof["workflow_id"] = json!("pull-request.yml");
        let mut more_jobs = vec![(103, "report", "success", partial.to_string())];
        if let Some(log) = other {
            more_jobs.push((103, "rooms", "failure", log));
        }
        let standing = stand(Forge {
            branches: vec![("em-carry", base.clone())],
            runs: vec![(proof, check_log), (gate, String::new())],
            job_name: Some("check"),
            more_jobs,
            unproven_head: true,
            ..Default::default()
        });
        let (code, output) =
            landing_in(&standing, json!({"known_reds": "tests::known"}), Some(&dir));
        assert_eq!(code, i32::from(refused), "{what}: {output}");
        assert_eq!(
            output.contains("pull-request.yml on HEAD"),
            refused,
            "{what}: {output}"
        );
    }
    std::fs::remove_dir_all(dir).unwrap();
}
