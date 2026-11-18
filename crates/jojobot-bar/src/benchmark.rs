//! **The one-field benchmark: a reference change replayed on a commit.** Rules
//! 793, 803 and 741.
//!
//! The reference change adds one fixed built-in key to the main record, end to
//! end. It is kept as one patch file, [`PATCH`], which is the benchmark's only
//! home. The bar applies it to a commit in a scratch index and counts the files
//! it touches and its changed lines. Nothing is written to the working tree, the
//! real index or any ref. The reading is printed beside the baseline, which is
//! the same replay read once at the tag [`BASELINE_TAG`] and kept in
//! [`BASELINE`].
//!
//! **It refuses nothing.** A patch that does not apply is named in the line, with
//! the file that re-records it, and the run goes on. The change that breaks the
//! patch re-records it in the same commit, so the reading does not go dark.

use std::path::Path;
use std::process::Command;

/// The reference change, from the repository root.
pub const PATCH: &str = "crates/jojobot-bar/benchmark/one-field.patch";

/// The baseline reading, from the repository root: `files=N` and `lines=N`.
pub const BASELINE: &str = "crates/jojobot-bar/benchmark/baseline.txt";

/// The tag the baseline was read at.
pub const BASELINE_TAG: &str = "deploy-9.2.4";

/// The same change as recorded at [`BASELINE_TAG`], kept so the baseline can be
/// read again: `bar benchmark deploy-9.2.4 --patch <this file>` replays it on
/// that tag, and `baseline.txt` holds what that replay counted.
pub const TAG_PATCH: &str = "crates/jojobot-bar/benchmark/at-deploy-9.2.4.patch";

/// What a replay counted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reading {
    /// Files the change touches.
    pub files: usize,
    /// Lines the change adds plus lines it removes.
    pub lines: usize,
}

/// Apply `patch` to the tree of `rev` in a scratch index and count it. The error
/// says why the patch could not be replayed.
pub fn replay(patch: &Path, rev: &str) -> Result<Reading, String> {
    let patch = patch
        .canonicalize()
        .map_err(|e| format!("{} could not be read: {e}", patch.display()))?;
    let index = std::env::temp_dir().join(crate::scratch::name("jojobot-bar-benchmark-index"));
    let _ = std::fs::remove_file(&index);
    let result = replay_in(&patch, rev, &index);
    let _ = std::fs::remove_file(&index);
    result
}

fn replay_in(patch: &Path, rev: &str, index: &Path) -> Result<Reading, String> {
    let git = |args: &[&str]| -> Result<String, String> {
        let out = Command::new("git")
            .args(args)
            .env("GIT_INDEX_FILE", index)
            .output()
            .map_err(|e| format!("git could not run: {e}"))?;
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).into_owned())
        } else {
            Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
        }
    };
    git(&["read-tree", rev]).map_err(|why| format!("{rev} could not be read: {why}"))?;
    let patch_arg = patch.to_string_lossy();
    git(&["apply", "--cached", "--check", &patch_arg])?;
    count_rows(&git(&["apply", "--cached", "--numstat", &patch_arg])?)
}

/// Count a patch by the same rule the replay uses, without a tree to apply it
/// to. The baseline is checked against the patch it was read from with this.
pub fn count(patch: &Path) -> Result<Reading, String> {
    // From the top of the tree: inside a subdirectory `git apply` skips every
    // path outside it and counts nothing. A source copy with no `.git` (the Nix
    // sandbox) has no top and no such rule, so the patch's own directory serves.
    let patch = patch
        .canonicalize()
        .map_err(|e| format!("{} could not be read: {e}", patch.display()))?;
    let top = Command::new("git")
        .args(["rev-parse", "--show-toplevel"])
        .current_dir(patch.parent().unwrap_or(Path::new(".")))
        .output()
        .map_err(|e| format!("git could not run: {e}"))?;
    let top = if top.status.success() {
        String::from_utf8_lossy(&top.stdout).trim().to_string()
    } else {
        patch
            .parent()
            .unwrap_or(Path::new("."))
            .to_string_lossy()
            .into_owned()
    };
    let out = Command::new("git")
        .args(["apply", "--numstat"])
        .arg(&patch)
        .current_dir(top)
        .output()
        .map_err(|e| format!("git could not run: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    count_rows(&String::from_utf8_lossy(&out.stdout))
}

/// One row of `git apply --numstat` is one file: lines added, lines removed.
fn count_rows(numstat: &str) -> Result<Reading, String> {
    let mut reading = Reading { files: 0, lines: 0 };
    for row in numstat.lines() {
        let mut columns = row.split('\t');
        let (Some(added), Some(removed)) = (columns.next(), columns.next()) else {
            return Err(format!("git counted a row this bar cannot read: {row}"));
        };
        // A binary file counts no lines.
        reading.files += 1;
        reading.lines +=
            added.parse::<usize>().unwrap_or(0) + removed.parse::<usize>().unwrap_or(0);
    }
    if reading.files == 0 {
        return Err("the patch touches no file".to_string());
    }
    Ok(reading)
}

/// The baseline from [`BASELINE`], or why it cannot be read.
pub fn baseline(text: &str) -> Result<Reading, String> {
    let mut files = None;
    let mut lines = None;
    for row in text.lines() {
        match row.split_once('=') {
            Some(("files", n)) => files = n.trim().parse().ok(),
            Some(("lines", n)) => lines = n.trim().parse().ok(),
            _ => {}
        }
    }
    match (files, lines) {
        (Some(files), Some(lines)) => Ok(Reading { files, lines }),
        _ => Err("it holds no `files=` and `lines=` numbers".to_string()),
    }
}

/// **`bar benchmark [<rev>] [--patch <file>]`**: the reading at `rev` (head when none),
/// of the reference patch, or of `--patch`. Always at least one line.
pub fn run(args: &[String]) -> Vec<String> {
    let mut rev = "HEAD";
    let mut patch = None;
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        if arg == "--patch" {
            patch = rest.next();
        } else {
            rev = arg;
        }
    }
    let Some(patch) = patch else {
        return report(Path::new("."), rev);
    };
    vec![match replay(Path::new(patch), rev) {
        Ok(r) => format!("{} files, {} diff lines at {rev}", r.files, r.lines),
        Err(why) => format!("{patch} did not apply to {rev}: {why}"),
    }]
}

/// **The lines the ready line prints for the benchmark at `rev`.** Always at
/// least one line, and never a failure.
pub fn report(root: &Path, rev: &str) -> Vec<String> {
    let patch = root.join(PATCH);
    let baseline_text = std::fs::read_to_string(root.join(BASELINE));
    let beside = match baseline_text
        .map_err(|e| e.to_string())
        .and_then(|t| baseline(&t))
    {
        Ok(b) => format!(
            "; at {BASELINE_TAG}: {} files, {} diff lines",
            b.files, b.lines
        ),
        Err(why) => format!("; baseline at {BASELINE_TAG} not read: {BASELINE} {why}"),
    };
    match replay(&patch, rev) {
        Ok(r) => vec![format!(
            "one-field benchmark: {} files, {} diff lines at head{beside}",
            r.files, r.lines
        )],
        Err(why) => vec![format!(
            "one-field benchmark: {PATCH} did not apply to head: {why}; the change that broke it \
             re-records the patch in the same commit{beside}"
        )],
    }
}
