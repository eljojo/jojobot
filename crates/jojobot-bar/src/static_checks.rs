//! The cheap gates shared by the local loop and its pre-push entry.

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use crate::{Summary, changes, size};

pub fn run(args: &[String]) -> std::io::Result<ExitCode> {
    if !args.is_empty() {
        eprintln!("usage: bar static");
        return Ok(ExitCode::from(2));
    }
    let mut summary = Summary::new();
    phase(&mut summary);
    print!("{}", summary.render());
    Ok(if summary.green {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

pub fn phase(summary: &mut Summary) {
    size_and_roster(summary);
    if summary.green {
        let _ = format_and_allowlist(summary);
    }
}

pub fn size_and_roster(summary: &mut Summary) {
    size::phase(summary);
    roster(summary);
}

/// The arguments of the format check, from the repository root `root`.
///
/// `cargo fmt` follows `mod` lines, and no `mod` line names a story file, so
/// each one is named here. A tree with no stories folder has none to name.
pub fn format_check_args(root: &Path) -> std::io::Result<Vec<String>> {
    let mut args = ["fmt", "--all", "--check", "--"].map(String::from).to_vec();
    let entries = match std::fs::read_dir(root.join(size::STORIES)) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(args),
        Err(error) => return Err(error),
    };
    let mut stories = Vec::new();
    for entry in entries {
        let name = entry?.file_name().to_string_lossy().into_owned();
        if name.ends_with(".rs") {
            stories.push(format!("{}{name}", size::STORIES));
        }
    }
    stories.sort();
    args.extend(stories);
    Ok(args)
}

pub fn format_and_allowlist(summary: &mut Summary) -> Option<serde_json::Value> {
    // These read-only calls inherit TMPDIR; the build/test phases own the stores.
    let started = std::time::Instant::now();
    let listed = format_check_args(Path::new("."));
    let args: Vec<&str> = match &listed {
        Ok(args) => args.iter().map(String::as_str).collect(),
        Err(error) => {
            summary.phase_failed_in("fmt-check", "not run", started.elapsed());
            summary.note(&error.to_string());
            return None;
        }
    };
    let output = Command::new(crate::cargo_bin())
        .args(&args)
        .env_remove("BAR_BUNDLE")
        .output();
    let took = started.elapsed();
    let ok = output.as_ref().is_ok_and(|out| out.status.success());
    crate::metrics::phase(&args, ok, took);
    if !ok {
        summary.phase_failed_in("fmt-check", "not formatted", took);
        match output {
            Ok(out) => {
                summary.note(&String::from_utf8_lossy(&out.stdout));
                summary.note(&String::from_utf8_lossy(&out.stderr));
            }
            Err(error) => summary.note(&error.to_string()),
        }
        return None;
    }
    summary.phase_ok_in("fmt-check", "formatted", took);
    crate::binary_allowlist::phase(summary)
}

fn source_path(path: &Path) -> bool {
    let extension = path.extension().and_then(|part| part.to_str());
    (path.starts_with("crates") && matches!(extension, Some("rs" | "md" | "json" | "jsonl")))
        || (path
            .parent()
            .is_some_and(|parent| parent.as_os_str().is_empty())
            && extension == Some("md"))
}

fn roster(summary: &mut Summary) {
    let (base, paths) = match changes::checked_changed_paths() {
        Ok(Some((base, paths))) => (Some(base), paths),
        Ok(None) => {
            let paths = match changes::git_paths(&[
                "ls-files",
                "-z",
                "--cached",
                "--others",
                "--exclude-standard",
            ]) {
                Ok(paths) => paths,
                Err(error) => {
                    summary.phase_failed(
                        "roster",
                        &format!("source files could not be listed: {error}"),
                    );
                    return;
                }
            };
            summary.note("roster: no branch base; scanning all current source files");
            (None, paths)
        }
        Err(error) => {
            summary.phase_failed(
                "roster",
                &format!("source files could not be listed: {error}"),
            );
            return;
        }
    };
    let files: Vec<PathBuf> = paths
        .into_iter()
        .map(PathBuf::from)
        .filter(|path| source_path(path) && path.is_file())
        .collect();
    let handles = match jojobot_roster::violations_in(&files) {
        Ok(found) => found,
        Err(error) => {
            summary.phase_failed("roster", &format!("not measured — {error}"));
            return;
        }
    };
    let bare = jojobot_roster::bare_slugs_in(&files);
    let declared = jojobot_roster::unlisted_slugs_under_a_declared_kind_in(&files);
    let all_files: Vec<PathBuf> = match changes::git_paths(&["ls-files", "-z", "--cached"]) {
        Ok(paths) => paths
            .into_iter()
            .map(PathBuf::from)
            .filter(|path| source_path(path) && path.is_file())
            .collect(),
        Err(error) => {
            summary.phase_failed(
                "roster",
                &format!("source files could not be listed: {error}"),
            );
            return;
        }
    };
    // A copied catalog has none of its uses in a fixture repository. Audit only
    // the source workspace this binary was compiled in, as prebuilt runs require.
    let source_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize();
    let owns_catalog = std::env::current_dir()
        .and_then(std::fs::canonicalize)
        .is_ok_and(|here| source_root.is_ok_and(|root| root == here))
        && std::fs::read_to_string(jojobot_roster::ORDINARY_FILE)
            .is_ok_and(|text| text == include_str!("../../jojobot-roster/src/ordinary.rs"));
    let orphaned = if owns_catalog {
        match jojobot_roster::orphaned_ordinary_in(&all_files) {
            Ok(found) => found,
            Err(error) => {
                summary.phase_failed("roster", &format!("not measured — {error}"));
                return;
            }
        }
    } else {
        Vec::new()
    };
    let count = handles.len() + bare.len() + declared.len() + orphaned.len();
    if count == 0 {
        summary.phase_ok("roster", &format!("{} touched source files", files.len()));
    } else {
        summary.phase_failed("roster", &format!("{count} offence(s)"));
        for handle in &orphaned {
            summary.note(&format!(
                "unused ordinary exception {handle}: delete it from {}",
                jojobot_roster::ORDINARY_FILE
            ));
        }
        if !handles.is_empty() {
            summary.note(&jojobot_roster::refusal(&handles));
        }
        if !bare.is_empty() {
            summary.note(&jojobot_roster::bare_refusal(&bare));
        }
        if !declared.is_empty() {
            summary.note(&jojobot_roster::declared_refusal(&declared));
        }
    }

    let boundary = jojobot_roster::COMMIT_HANDLE_CHECK_BOUNDARY;
    let known = changes::git_stdout(&[
        "rev-parse",
        "--verify",
        "--quiet",
        &format!("{boundary}^{{commit}}"),
    ]);
    let boundary = (!known.trim().is_empty()).then_some(boundary);
    let range = match (base, boundary) {
        (Some(base), _) => format!("{base}..HEAD"),
        (None, Some(boundary)) => format!("{boundary}..HEAD"),
        (None, None) => "HEAD".to_string(),
    };
    let out = match Command::new("git")
        .args(handle_log_args(&range, boundary))
        .output()
    {
        Ok(out) if out.status.success() => out,
        Ok(out) => {
            summary.phase_failed(
                "commit-roster",
                &format!(
                    "range {range} did not read: {}",
                    String::from_utf8_lossy(&out.stderr).trim()
                ),
            );
            return;
        }
        Err(error) => {
            summary.phase_failed("commit-roster", &format!("not measured — {error}"));
            return;
        }
    };
    let commits: Vec<_> = String::from_utf8_lossy(&out.stdout)
        .split('\u{1}')
        .filter_map(|commit| commit.trim().split_once('\u{0}'))
        .map(|(name, message)| (name.to_string(), message.to_string()))
        .collect();
    let violations = jojobot_roster::off_roster_handles_in(&commits);
    if violations.is_empty() {
        summary.phase_ok(
            "commit-roster",
            &format!("{} branch commit messages", commits.len()),
        );
    } else {
        summary.phase_failed("commit-roster", &format!("{} offence(s)", violations.len()));
        summary.note(&jojobot_roster::refusal(&violations));
    }
    card_trailers(summary, &range);
}

/// **The commit messages the handle scan reads**: `range`, less every commit at or
/// before `boundary`, whatever base the range was measured from. A message the
/// boundary covers is pushed and cannot be rewritten.
fn handle_log_args(range: &str, boundary: Option<&str>) -> Vec<String> {
    let mut args: Vec<String> = ["log", "--format=%h%x00%B%x01", range]
        .into_iter()
        .map(String::from)
        .collect();
    args.extend(boundary.map(|boundary| format!("^{boundary}")));
    args
}

/// A commit after `CARD_TRAILER_BOUNDARY` names its card in a trailer, so the
/// check that lists a release card's commits missing from the trunk can find it.
fn card_trailers(summary: &mut Summary, range: &str) {
    let boundary = jojobot_roster::CARD_TRAILER_BOUNDARY;
    let known = changes::git_stdout(&[
        "rev-parse",
        "--verify",
        "--quiet",
        &format!("{boundary}^{{commit}}"),
    ]);
    if known.trim().is_empty() {
        summary
            .note("commit-card: the boundary commit is not in this history; trailers not checked");
        return;
    }
    let out = Command::new("git")
        .args(["log", "--format=%h%x00%B%x01", range, "--not", boundary])
        .output();
    let out = match out {
        Ok(out) if out.status.success() => out,
        _ => {
            summary.phase_failed("commit-card", &format!("range {range} did not read"));
            return;
        }
    };
    let commits: Vec<_> = String::from_utf8_lossy(&out.stdout)
        .split('\u{1}')
        .filter_map(|commit| commit.trim().split_once('\u{0}'))
        .map(|(name, message)| (name.to_string(), message.to_string()))
        .collect();
    judge_card_trailers(summary, &commits);
}

fn judge_card_trailers(summary: &mut Summary, commits: &[(String, String)]) {
    let missing = jojobot_roster::commits_without_card_trailer(commits);
    if missing.is_empty() {
        summary.phase_ok(
            "commit-card",
            &format!("{} commits since the boundary", commits.len()),
        );
    } else {
        summary.phase_failed(
            "commit-card",
            &format!("{} without a Card trailer", missing.len()),
        );
        summary.note(&format!(
            "end each commit message with a final paragraph line `Card: work:q-<slug>` naming its card:\n{}",
            missing.join("\n")
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn judged(commits: &[(&str, &str)]) -> (bool, String) {
        let commits: Vec<_> = commits
            .iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect();
        let mut summary = Summary::new();
        judge_card_trailers(&mut summary, &commits);
        (summary.green, summary.render())
    }

    /// A repository of empty commits, one per subject, oldest first, and their ids.
    fn history(subjects: &[&str]) -> (std::path::PathBuf, Vec<String>) {
        let dir = std::env::temp_dir().join(format!(
            "bar-handle-range-{}-{}",
            std::process::id(),
            subjects.join("-")
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let git = |args: &[&str]| {
            let out = Command::new("git")
                .arg("-C")
                .arg(&dir)
                .args([
                    "-c",
                    "user.name=bar",
                    "-c",
                    "user.email=bar@invalid",
                    "-c",
                    "commit.gpgsign=false",
                ])
                .args(args)
                .output()
                .unwrap();
            assert!(out.status.success(), "{args:?}: {out:?}");
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        };
        git(&["init", "-q"]);
        let ids = subjects
            .iter()
            .map(|subject| {
                git(&["commit", "-q", "--allow-empty", "-m", subject]);
                git(&["rev-parse", "HEAD"])
            })
            .collect();
        (dir, ids)
    }

    /// The subjects the handle scan reads for `range` and `boundary`, in `dir`.
    fn scanned(dir: &std::path::Path, range: &str, boundary: &str) -> String {
        let out = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(handle_log_args(range, Some(boundary)))
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    /// **A message at or before the boundary is not rescanned whatever the base, and
    /// one after it still is.** The base is older than the boundary, as the branch
    /// a dispatched run is measured against can be.
    #[test]
    fn the_handle_scan_never_reads_a_message_its_boundary_covers() {
        let (dir, ids) = history(&["root", "covered", "bound", "later"]);
        for base in [&ids[0], &ids[2]] {
            let read = scanned(&dir, &format!("{base}..HEAD"), &ids[2]);
            assert!(read.contains("later"), "{read}");
            assert!(!read.contains("covered"), "{read}");
            assert!(!read.contains("bound"), "{read}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_commit_without_a_card_trailer_fails_the_phase_and_is_named() {
        let card = ["Card: work", ":q-alpha"].concat();
        let (green, text) = judged(&[
            ("aaa1111", &format!("Subject\n\nBody.\n\n{card}")),
            ("bbb2222", "Subject\n\nBody."),
        ]);
        assert!(!green, "{text}");
        assert!(
            text.contains("commit-card: FAILED") && text.contains("bbb2222"),
            "{text}"
        );
        assert!(!text.contains("aaa1111"), "{text}");
    }

    #[test]
    fn commits_that_all_carry_a_card_trailer_pass_the_phase() {
        let card = ["Card: work", ":q-alpha"].concat();
        let (green, text) = judged(&[("aaa1111", &format!("Subject\n\nBody.\n\n{card}"))]);
        assert!(green, "{text}");
        assert!(text.contains("commit-card: ok"), "{text}");
    }
}
