//! **The series measure and the projection of the end of 9.3.x.** At a ready
//! line the bar prints the running net of the series under `crates/` against the
//! series base, by area, and the projected end: the running net less the lines of
//! the paths that `[[retirement]]` entries in `size-ratchet.toml` still hold in
//! the tree. It is printed for the architect to judge and refuses nothing
//! (rule 741).
//!
//! **The measure is production.** An inline `#[cfg(test)]` module and every
//! test-only file count as nothing, on both sides of the comparison and in each
//! retirement entry, so a subtraction is made in the unit the net is held in.

use super::{Kind, Measured, area_of, kind_of, markers};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::ops::RangeInclusive;
use std::path::Path;
use std::process::{Command, Stdio};

/// What becomes of the lines of a retirement entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fate {
    /// The lines go.
    Delete,
    /// The lines go to another place.
    Move,
    /// The end state has not decided. The projection shows both readings.
    Unsettled,
}

/// One pool of paths that a step of the plan retires.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Retirement {
    pub paths: Vec<String>,
    pub step: String,
    pub fate: Fate,
}

/// The `[series]` and `[[retirement]]` tables of `size-ratchet.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Series {
    pub base: String,
    pub retirements: Vec<Retirement>,
}

/// **Read the series tables of the ratchet file's text**, or none when it holds
/// no `[series]` table. Every refusal names its line.
pub fn parse(text: &str) -> Result<Option<Series>, String> {
    #[derive(PartialEq)]
    enum In {
        Top,
        Series,
        Retirement,
    }
    type Entry = (usize, Option<Vec<String>>, Option<String>, Option<Fate>);
    let mut place = In::Top;
    let mut base: Option<String> = None;
    let mut seen_series = false;
    let mut entries: Vec<Entry> = Vec::new();
    for (index, raw) in text.lines().enumerate() {
        let number = index + 1;
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line == "[series]" {
            if seen_series {
                return Err(format!("line {number}: [series] is given twice"));
            }
            seen_series = true;
            place = In::Series;
            continue;
        }
        if line == "[[retirement]]" {
            if !seen_series {
                return Err(format!(
                    "line {number}: [[retirement]] needs the [series] table above it"
                ));
            }
            entries.push((number, None, None, None));
            place = In::Retirement;
            continue;
        }
        if line.starts_with('[') {
            return Err(format!("line {number}: unknown table {line}"));
        }
        let Some((key, value)) = line.split_once('=') else {
            return Err(format!("line {number}: not a key = value line: {line}"));
        };
        let (key, value) = (key.trim(), value.trim());
        match (&place, key) {
            // The top-level keys belong to the limits.
            (In::Top, _) => {}
            (In::Series, "base") => base = Some(string(value, number)?),
            (In::Retirement, "paths") => {
                let paths = list(value, number)?;
                if paths.is_empty() {
                    return Err(format!("line {number}: paths names no path"));
                }
                if let Some(entry) = entries.last_mut() {
                    entry.1 = Some(paths);
                }
            }
            (In::Retirement, "step") => {
                let step = string(value, number)?;
                if markers::steps(&step).is_none() {
                    return Err(format!("line {number}: the step '{step}' is not a step"));
                }
                if let Some(entry) = entries.last_mut() {
                    entry.2 = Some(step);
                }
            }
            (In::Retirement, "fate") => {
                let fate = match string(value, number)?.as_str() {
                    "delete" => Fate::Delete,
                    "move" => Fate::Move,
                    "unsettled" => Fate::Unsettled,
                    other => {
                        return Err(format!(
                            "line {number}: the fate '{other}' is not delete, move or unsettled"
                        ));
                    }
                };
                if let Some(entry) = entries.last_mut() {
                    entry.3 = Some(fate);
                }
            }
            _ => return Err(format!("line {number}: unknown key {key}")),
        }
    }
    if !seen_series {
        return Ok(None);
    }
    let base = base.ok_or("[series] names no base")?;
    let mut retirements = Vec::new();
    for (number, paths, step, fate) in entries {
        let missing =
            |what: &str| format!("line {number}: the [[retirement]] entry names no {what}");
        retirements.push(Retirement {
            paths: paths.ok_or_else(|| missing("paths"))?,
            step: step.ok_or_else(|| missing("step"))?,
            fate: fate.ok_or_else(|| missing("fate"))?,
        });
    }
    Ok(Some(Series { base, retirements }))
}

fn string(value: &str, line: usize) -> Result<String, String> {
    value
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .filter(|inner| !inner.contains('"'))
        .map(str::to_string)
        .ok_or_else(|| format!("line {line}: expected a quoted string, not {value}"))
}

fn list(value: &str, line: usize) -> Result<Vec<String>, String> {
    let inner = value
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
        .ok_or_else(|| format!("line {line}: paths is a list on one line, [\"a\", \"b\"]"))?;
    inner
        .split(',')
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(|item| string(item, line))
        .collect()
}

/// Whether `path` matches `pattern`, where `*` stands for any run of characters,
/// a `/` included.
pub fn matches(pattern: &str, path: &str) -> bool {
    let mut parts = pattern.split('*');
    let first = parts.next().unwrap_or("");
    let Some(mut rest) = path.strip_prefix(first) else {
        return false;
    };
    let tail: Vec<&str> = parts.collect();
    let Some((last, middle)) = tail.split_last() else {
        return rest.is_empty();
    };
    for part in middle {
        match rest.find(part) {
            Some(at) => rest = &rest[at + part.len()..],
            None => return false,
        }
    }
    rest.ends_with(last)
}

/// **The production lines of one file**: none for a path outside `crates/` or
/// not source, and for a Rust file the lines outside every inline test module
/// (an item marked `#[cfg(test)]` that is a module, with its attributes).
pub fn production_lines(path: &str, text: &str) -> usize {
    if !candidate(path) {
        return 0;
    }
    let tests: usize = test_module_lines(text)
        .iter()
        .map(|range| range.end() - range.start() + 1)
        .sum();
    text.lines().count() - tests
}

/// **The lines of each inline test module of a Rust file**, numbered from 1,
/// from its gate to its closing brace.
pub fn test_module_lines(text: &str) -> Vec<RangeInclusive<usize>> {
    let lines: Vec<&str> = text.lines().collect();
    let mut found = Vec::new();
    let mut at = 0;
    while at < lines.len() {
        if is_test_gate(lines[at])
            && let Some(end) = test_module_end(&lines, at)
        {
            found.push(at + 1..=end + 1);
            at = end + 1;
            continue;
        }
        at += 1;
    }
    found
}

/// The last line of the test module whose `#[cfg(test)]` is at `from`, or none
/// when the attribute is on something else. Only code braces delimit the module;
/// a brace inside a literal or comment belongs to that token.
fn test_module_end(lines: &[&str], from: usize) -> Option<usize> {
    let head = (from + 1..lines.len()).find(|&i| !lines[i].trim_start().starts_with("#["))?;
    let line = lines[head];
    let mut words = line.trim_start();
    if let Some(rest) = words.strip_prefix("pub") {
        words = rest.trim_start();
        if words.starts_with('(') {
            words = words
                .split_once(')')
                .map_or(words, |(_, rest)| rest)
                .trim_start();
        }
    }
    if !words.starts_with("mod ") {
        return None;
    }
    if line.trim_end().ends_with(';') {
        return Some(head);
    }
    let mut text = RustText::Code;
    let mut depth = 0;
    (head..lines.len()).find(|&i| module_closes(lines[i], &mut text, &mut depth))
}

enum RustText {
    Code,
    String,
    Raw(usize),
    Comment(usize),
}

/// Keep lexical state across lines: quoted strings may contain newlines, raw
/// strings match their opening hashes, and block comments may nest.
fn module_closes(line: &str, text: &mut RustText, depth: &mut usize) -> bool {
    let bytes = line.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        match text {
            RustText::Code => match bytes[at] {
                b'/' if bytes.get(at + 1) == Some(&b'/') => break,
                b'/' if bytes.get(at + 1) == Some(&b'*') => {
                    *text = RustText::Comment(1);
                    at += 2;
                }
                b'r' => {
                    let mut quote = at + 1;
                    while bytes.get(quote) == Some(&b'#') {
                        quote += 1;
                    }
                    if bytes.get(quote) == Some(&b'"') {
                        *text = RustText::Raw(quote - at - 1);
                        at = quote + 1;
                    } else {
                        at += 1;
                    }
                }
                b'"' => {
                    *text = RustText::String;
                    at += 1;
                }
                b'\'' => {
                    // A quote character is not a string; a lifetime is not a char.
                    let end = if bytes.get(at + 1) == Some(&b'\\') {
                        bytes.get(at + 3..).and_then(|tail| {
                            tail.iter().position(|&b| b == b'\'').map(|n| at + 3 + n)
                        })
                    } else {
                        line[at + 1..].chars().next().map(|c| at + 1 + c.len_utf8())
                    };
                    at = match end {
                        Some(end) if bytes.get(end) == Some(&b'\'') => end + 1,
                        _ => at + 1,
                    };
                }
                b'{' => {
                    *depth += 1;
                    at += 1;
                }
                b'}' if *depth > 0 => {
                    *depth -= 1;
                    if *depth == 0 {
                        return true;
                    }
                    at += 1;
                }
                _ => at += 1,
            },
            RustText::String => match bytes[at] {
                b'\\' => at += 2,
                b'"' => {
                    *text = RustText::Code;
                    at += 1;
                }
                _ => at += 1,
            },
            RustText::Raw(hashes) => {
                if bytes[at] == b'"' && (0..*hashes).all(|n| bytes.get(at + 1 + n) == Some(&b'#')) {
                    at += 1 + *hashes;
                    *text = RustText::Code;
                } else {
                    at += 1;
                }
            }
            RustText::Comment(nesting) => {
                if bytes[at..].starts_with(b"/*") {
                    *nesting += 1;
                    at += 2;
                } else if bytes[at..].starts_with(b"*/") {
                    *nesting -= 1;
                    if *nesting == 0 {
                        *text = RustText::Code;
                    }
                    at += 2;
                } else {
                    at += 1;
                }
            }
        }
    }
    false
}

/// The production lines of each path that holds any.
pub type Held = BTreeMap<String, usize>;

/// **Net production lines by area**, now against then; an area at zero is left out.
pub fn net_by_area(now: &Held, then: &Held) -> BTreeMap<String, i64> {
    let mut net: BTreeMap<String, i64> = BTreeMap::new();
    for (path, lines) in now {
        *net.entry(area_of(path)).or_default() += *lines as i64;
    }
    for (path, lines) in then {
        *net.entry(area_of(path)).or_default() -= *lines as i64;
    }
    net.retain(|_, lines| *lines != 0);
    net
}

/// **The two projections of the end**: the running net less the lines of every
/// delete entry, and less those of every unsettled entry as well (the best case).
/// Returns `(plan, best)`. A move subtracts nothing.
pub fn project(running: i64, held: &[(Fate, usize)]) -> (i64, i64) {
    let sum = |fates: &[Fate]| -> i64 {
        held.iter()
            .filter(|(fate, _)| fates.contains(fate))
            .map(|(_, lines)| *lines as i64)
            .sum()
    };
    (
        running - sum(&[Fate::Delete]),
        running - sum(&[Fate::Delete, Fate::Unsettled]),
    )
}

/// **The lines each retirement entry still holds in `now`**, in entry order. A
/// path counts for the first entry that matches it, so a pool is never subtracted
/// twice. An entry whose paths no longer exist holds 0.
pub fn held_by_entry(series: &Series, now: &Held) -> Vec<usize> {
    let mut held = vec![0; series.retirements.len()];
    for (path, lines) in now {
        let first = series
            .retirements
            .iter()
            .position(|entry| entry.paths.iter().any(|pattern| matches(pattern, path)));
        if let Some(first) = first {
            held[first] += lines;
        }
    }
    held
}

/// The printed block.
pub fn render(series: &Series, now: &Held, then: &Held) -> Vec<String> {
    let net = net_by_area(now, then);
    let running = product_total(now) as i64 - product_total(then) as i64;
    let support = net.values().sum::<i64>() - running;
    let mut rows: Vec<(&String, &i64)> = net.iter().collect();
    rows.sort_by(|a, b| a.1.cmp(b.1).then(a.0.cmp(b.0)));
    let mut lines = vec![format!(
        "series net since {}, product code {running} (inline test modules and test-only files left out)",
        series.base
    )];
    lines.push("all production crates, by area:".into());
    for (area, lines_net) in rows {
        lines.push(format!("  {lines_net:>8}  {area}"));
    }
    lines.push(format!("  {support:>8}  support crates"));
    let held = held_by_entry(series, now);
    lines.push("retirements still in the tree, on the same measure:".into());
    for (entry, lines_held) in series.retirements.iter().zip(&held) {
        let fate = match entry.fate {
            Fate::Delete => "delete",
            Fate::Move => "move",
            Fate::Unsettled => "unsettled",
        };
        lines.push(format!(
            "  {lines_held:>8}  step {} {fate}: {}",
            entry.step,
            entry.paths.join(", ")
        ));
    }
    let pairs: Vec<(Fate, usize)> = series
        .retirements
        .iter()
        .map(|entry| entry.fate)
        .zip(held)
        .collect();
    let (plan, best) = project(running, &pairs);
    lines.push(format!(
        "projected end of 9.3.x: plan {plan} (unsettled counted as move), best {best} (unsettled counted as delete)"
    ));
    lines
}

/// **The paths a file declares test-only**: a `mod name;` whose attribute gates it
/// to tests or the `testing` feature. Each is the module's file and, ending in `/`,
/// its directory.
pub fn gated_test_paths(path: &str, text: &str) -> Vec<String> {
    let (parent, file) = path.rsplit_once('/').unwrap_or(("", path));
    let dir = match file {
        "lib.rs" | "main.rs" | "mod.rs" => parent.to_string(),
        _ => format!("{parent}/{}", file.trim_end_matches(".rs")),
    };
    let lines: Vec<&str> = text.lines().collect();
    let mut found = Vec::new();
    for (at, line) in lines.iter().enumerate() {
        if !is_test_gate(line) {
            continue;
        }
        let Some(head) = (at + 1..lines.len()).find(|&i| !lines[i].trim_start().starts_with("#["))
        else {
            continue;
        };
        let declared = lines[head].trim();
        let Some(name) = module_name(declared).filter(|_| declared.ends_with(';')) else {
            continue;
        };
        // A `#[path]` beside the gate moves the module's file, relative to this
        // file's directory, and the default name then holds nothing of it.
        let first = (0..at)
            .rev()
            .take_while(|&i| lines[i].trim_start().starts_with("#["))
            .last()
            .unwrap_or(at);
        if let Some(moved) = lines[first..head]
            .iter()
            .find_map(|line| path_attribute(line))
        {
            // An absolute value names no file below this directory.
            if !moved.starts_with('/') {
                found.extend(resolve_dots(&format!("{parent}/{moved}")));
            }
            continue;
        }
        found.push(format!("{dir}/{name}.rs"));
        found.push(format!("{dir}/{name}/"));
    }
    found
}

/// A repository path with its `.`, `..` and empty components resolved, so it
/// equals the path the tree lists for the same file. A path that climbs out of
/// the repository names no file in it, so it gives `None`.
fn resolve_dots(path: &str) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            _ => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

/// The file a `#[path = "..."]` attribute line names.
fn path_attribute(line: &str) -> Option<&str> {
    let value = line
        .trim()
        .strip_prefix("#[path")?
        .trim_start()
        .strip_prefix('=')?;
    value
        .trim_start()
        .strip_prefix('"')?
        .split_once('"')
        .map(|(file, _)| file)
}

/// The name in a `mod name` item, with any `pub` or `pub(...)` before it.
fn module_name(item: &str) -> Option<&str> {
    let mut words = item;
    if let Some(rest) = words.strip_prefix("pub") {
        words = rest.trim_start();
        if words.starts_with('(') {
            words = words.split_once(')').map_or(words, |(_, rest)| rest);
        }
    }
    let name = words.trim_start().strip_prefix("mod ")?;
    Some(name.trim_end_matches(['{', ';', ' ']))
}

/// **The production lines of each file in `texts`**, with the test-only modules
/// its declarations name left out.
pub fn held_from(texts: &[(String, String)]) -> Held {
    let gated: Vec<String> = texts
        .iter()
        .filter(|(path, _)| candidate(path))
        .flat_map(|(path, text)| gated_test_paths(path, text))
        .collect();
    let mut held = Held::new();
    for (path, text) in texts.iter().filter(|(path, _)| candidate(path)) {
        let test_only = gated.iter().any(|gate| {
            if gate.ends_with('/') {
                path.starts_with(gate.as_str())
            } else {
                path == gate
            }
        });
        let lines = if test_only {
            0
        } else {
            production_lines(path, text)
        };
        if lines > 0 {
            held.insert(path.clone(), lines);
        }
    }
    held
}

/// Whether a line is an attribute that gates the item after it to tests or to the
/// `testing` feature. A `not(test)` gate is not one.
fn is_test_gate(line: &str) -> bool {
    let line = line.trim();
    if !line.starts_with("#[cfg(") {
        return false;
    }
    let words: Vec<&str> = line
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|word| !word.is_empty())
        .collect();
    !words.contains(&"not") && (words.contains(&"test") || line.contains("feature = \"testing\""))
}

fn candidate(path: &str) -> bool {
    path.starts_with("crates/") && path.ends_with(".rs") && kind_of(path) == Kind::Source
}

fn git_in(root: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .map_err(|e| format!("git could not be run: {e}"))?;
    if out.status.success() {
        Ok(out.stdout)
    } else {
        Err(format!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

/// **The production lines of every candidate path at `base`.**
fn held_at(root: &Path, base: &str) -> Result<Held, String> {
    let listed = git_in(
        root,
        &["ls-tree", "-r", "--name-only", "-z", base, "--", "crates"],
    )?;
    let paths: Vec<String> = listed
        .split(|&b| b == 0)
        .filter(|p| !p.is_empty())
        .map(|p| String::from_utf8_lossy(p).into_owned())
        .filter(|p| candidate(p))
        .collect();
    let mut child = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["cat-file", "--batch"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("git could not be run: {e}"))?;
    let (mut stdin, stdout) = match (child.stdin.take(), child.stdout.take()) {
        (Some(i), Some(o)) => (i, o),
        _ => return Err("git cat-file gave no pipes".into()),
    };
    let mut reader = BufReader::new(stdout);
    let mut texts: Vec<(String, String)> = Vec::new();
    for path in paths {
        writeln!(stdin, "{base}:{path}").map_err(|e| format!("{path}: {e}"))?;
        let mut header = String::new();
        reader
            .read_line(&mut header)
            .map_err(|e| format!("{path}: {e}"))?;
        let size: usize = header
            .split_whitespace()
            .nth(2)
            .and_then(|n| n.parse().ok())
            .ok_or_else(|| format!("{path}: git could not read it at {base}: {header}"))?;
        let mut body = vec![0; size + 1];
        reader
            .read_exact(&mut body)
            .map_err(|e| format!("{path}: {e}"))?;
        body.pop();
        texts.push((path, String::from_utf8_lossy(&body).into_owned()));
    }
    drop(stdin);
    let _ = child.wait();
    Ok(held_from(&texts))
}

fn product_total(held: &Held) -> usize {
    held.iter()
        .filter(|(path, _)| {
            matches!(
                path.split('/').nth(1),
                Some(
                    "jojobot"
                        | "jojobot-adapters"
                        | "jojobot-domain"
                        | "jojobot-mcp"
                        | "jojobot-query-api"
                        | "jojobot-ui"
                )
            )
        })
        .map(|(_, lines)| *lines)
        .sum()
}

pub fn release_note(root: &Path, files: &[Measured], base: &str) -> Result<String, String> {
    let then = product_total(&held_at(root, base)?);
    let mut texts = Vec::new();
    for file in files.iter().filter(|f| candidate(&f.path)) {
        let text = std::fs::read_to_string(root.join(&file.path))
            .map_err(|e| format!("{}: {e}", file.path))?;
        texts.push((file.path.clone(), text));
    }
    let now = product_total(&held_from(&texts));
    Ok(format!(
        "release product code: {now} against {then} at {base}, net {:+}",
        now as i64 - then as i64
    ))
}

/// **The block for the ready line.** The base is read with `git` in `root`; the
/// tree is read from `files`.
pub fn report(root: &Path, files: &[Measured], series: &Series) -> Result<Vec<String>, String> {
    let named = format!("{}^{{commit}}", series.base);
    git_in(root, &["rev-parse", "--verify", "--quiet", &named])
        .map_err(|_| format!("{} is not a revision git knows here", series.base))?;
    let then = held_at(root, &series.base)?;
    let mut texts: Vec<(String, String)> = Vec::new();
    for file in files.iter().filter(|f| candidate(&f.path)) {
        let bytes = std::fs::read(root.join(&file.path))
            .map_err(|e| format!("{}: could not be read: {e}", file.path))?;
        texts.push((
            file.path.clone(),
            String::from_utf8_lossy(&bytes).into_owned(),
        ));
    }
    Ok(render(series, &held_from(&texts), &then))
}

/// **The lines the phase prints for the series**, from the ratchet file at
/// `root`/`ratchet`: the block, a note that says why it could not be read, or
/// nothing when the file holds no `[series]` table. A fault in these tables is a
/// note and never a failure of the phase.
pub fn notes(root: &Path, ratchet: &str, files: &[Measured]) -> Vec<String> {
    let series = std::fs::read_to_string(root.join(ratchet))
        .map_err(|e| format!("{ratchet}: {e}"))
        .and_then(|text| parse(&text));
    match series {
        Ok(Some(series)) => report(root, files, &series)
            .unwrap_or_else(|why| vec![format!("series net not read: {why}")]),
        Ok(None) => Vec::new(),
        Err(why) => vec![format!("series net not read: {why}")],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHIPPED: &str = "\
cap = 5000

[series]
base = \"deploy-9.2.4\"

[[retirement]]
paths = [\"crates/a/src/dolt/memory.rs\", \"crates/a/src/dolt/memory/*\"]
step = \"9.3.5\"
fate = \"delete\"

[[retirement]]
paths = [\"crates/a/src/fold*\"]
step = \"9.3.8\"
fate = \"unsettled\"
";

    #[test]
    fn the_tables_are_read() {
        let series = parse(SHIPPED).unwrap().unwrap();
        assert_eq!(series.base, "deploy-9.2.4");
        assert_eq!(
            series.retirements,
            vec![
                Retirement {
                    paths: vec![
                        "crates/a/src/dolt/memory.rs".into(),
                        "crates/a/src/dolt/memory/*".into()
                    ],
                    step: "9.3.5".into(),
                    fate: Fate::Delete,
                },
                Retirement {
                    paths: vec!["crates/a/src/fold*".into()],
                    step: "9.3.8".into(),
                    fate: Fate::Unsettled,
                },
            ]
        );
    }

    #[test]
    fn a_file_without_the_table_has_no_series() {
        assert_eq!(parse("cap = 5000\n").unwrap(), None);
    }

    #[test]
    fn each_malformed_shape_is_refused_by_line() {
        let wrong = |text: &str, needle: &str| {
            let refusal = parse(text).expect_err(text);
            assert!(refusal.contains(needle), "{refusal} lacks {needle}");
        };
        wrong("[series]\nbase = \"x\"\n[other]\n", "line 3");
        wrong(
            "[series]\nbase = \"x\"\n[[retirement]]\nstep = \"9.3.5\"\nfate = \"delete\"\n",
            "paths",
        );
        wrong(
            "[series]\nbase = \"x\"\n[[retirement]]\npaths = [\"a\"]\nstep = \"nine\"\nfate = \"delete\"\n",
            "line 5",
        );
        wrong(
            "[series]\nbase = \"x\"\n[[retirement]]\npaths = [\"a\"]\nstep = \"9.3.5\"\nfate = \"gone\"\n",
            "line 6",
        );
        wrong(
            "[series]\nbase = \"x\"\n[[retirement]]\npaths = []\nstep = \"9.3.5\"\nfate = \"delete\"\n",
            "line 4",
        );
        wrong("[series]\nbase = \"x\"\nbasis = \"y\"\n", "line 3");
        wrong("[[retirement]]\npaths = [\"a\"]\n", "line 1");
        wrong("[series]\n", "base");
    }

    #[test]
    fn a_star_stands_for_any_run_of_characters() {
        assert!(matches("crates/a/src/fold*", "crates/a/src/fold.rs"));
        assert!(matches("crates/a/src/fold*", "crates/a/src/fold/x/y.rs"));
        assert!(matches(
            "crates/a/tests/dolt_*",
            "crates/a/tests/dolt_app.rs"
        ));
        assert!(matches("crates/a/src/x.rs", "crates/a/src/x.rs"));
        assert!(!matches("crates/a/src/x.rs", "crates/a/src/x.rs.bak"));
        assert!(!matches("crates/a/src/fold*", "crates/a/src/fo.rs"));
        assert!(matches("crates/*/src/x.rs", "crates/b/src/x.rs"));
    }

    #[test]
    fn production_leaves_out_an_inline_test_module() {
        let text = "\
fn a() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn t() {
        assert!(true);
    }
}

fn b() {}
";
        // `fn a`, `fn b` and the two blank lines around the module.
        assert_eq!(production_lines("crates/a/src/x.rs", text), 4);
    }

    #[test]
    fn a_multiline_string_brace_does_not_end_the_test_module() {
        let literals = [
            "\"before\n}\nafter\"",
            "\"before \\\"quoted\\\"\n}\nafter\"",
            "r\"before\n}\nafter\\\"",
            "r#\"before\n}\nafter\"#",
            "r##\"before \"#\n}\nafter\"##",
            "b\"before\n}\nafter\"",
            "br#\"before\n}\nafter\"#",
        ];
        let counted: Vec<_> = literals
            .iter()
            .map(|literal| {
                let text = format!(
                    r###"fn alpha() {{}}
#[cfg(test)]
mod tests {{
    fn beta<'a>(_: &'a str) {{
        let _ = '"';
        // An unmatched " in a comment is not a string.
        /* A nested /* " */ comment. */
        let _ = {literal};
    }}
}}
fn gamma() {{}}
"###
                );
                production_lines("crates/jojobot-domain/src/lib.rs", &text)
            })
            .collect();
        let mut counted = counted;
        for decoy in [
            r#"let _ = '}';"#,
            "'a: loop { break 'a; }",
            "// }",
            "/* /* */ } */",
            r#"let _ = "a\"} b";"#,
        ] {
            let text = format!(
                "fn alpha() {{}}\n#[cfg(test)]\nmod tests {{\n    fn beta() {{ {decoy}\n    }}\n}}\nfn gamma() {{}}\n"
            );
            counted.push(production_lines("crates/jojobot-domain/src/lib.rs", &text));
        }
        assert_eq!(counted, vec![2; literals.len() + 5]);
    }

    #[test]
    fn production_leaves_out_an_out_of_line_test_module_and_a_nested_one() {
        let text = "\
fn a() {}
#[cfg(test)]
mod tests;
mod inner {
    fn c() {}

    #[cfg(test)]
    #[allow(unused)]
    mod tests {
        fn t() {}
    }
}
";
        // `fn a`, `mod inner {`, `fn c`, the blank line and the closing brace.
        assert_eq!(production_lines("crates/a/src/x.rs", text), 5);
    }

    #[test]
    fn a_cfg_test_item_that_is_not_a_module_counts() {
        let text = "#[cfg(test)]\nfn only_here() {}\nfn b() {}\n";
        assert_eq!(production_lines("crates/a/src/x.rs", text), 3);
    }

    #[test]
    fn test_only_files_and_other_trees_count_for_nothing() {
        let text = "fn a() {}\nfn b() {}\n";
        assert_eq!(production_lines("crates/a/tests/x.rs", text), 0);
        assert_eq!(production_lines("crates/a/src/testing/fake.rs", text), 0);
        assert_eq!(production_lines("crates/a/src/x_tests.rs", text), 0);
        assert_eq!(production_lines("scripts/x.py", text), 0);
        assert_eq!(production_lines("crates/a/src/x.py", text), 0);
        assert_eq!(production_lines("crates/a/flake.nix", text), 0);
        assert_eq!(production_lines("crates/a/README.md", text), 0);
        assert_eq!(production_lines("crates/a/src/x.rs", text), 2);
    }

    fn held(rows: &[(&str, usize)]) -> Held {
        rows.iter().map(|&(p, n)| (p.to_string(), n)).collect()
    }

    #[test]
    fn a_gated_module_declaration_names_the_files_that_are_test_only() {
        let text = "\
#[cfg(any(test, feature = \"testing\"))]
pub mod testing;
#[cfg(test)]
mod fixtures;
#[cfg(not(test))]
mod real;
mod plain;
#[cfg(feature = \"other\")]
mod optional;
";
        let mut found = gated_test_paths("crates/a/src/mailbox.rs", text);
        found.sort();
        assert_eq!(
            found,
            vec![
                "crates/a/src/mailbox/fixtures.rs",
                "crates/a/src/mailbox/fixtures/",
                "crates/a/src/mailbox/testing.rs",
                "crates/a/src/mailbox/testing/",
            ]
        );
        // A crate root and a `mod.rs` hold their children beside them.
        let root = gated_test_paths("crates/a/src/lib.rs", "#[cfg(test)]\nmod t;\n");
        assert_eq!(root, vec!["crates/a/src/t.rs", "crates/a/src/t/"]);
        let modrs = gated_test_paths("crates/a/src/m/mod.rs", "#[cfg(test)]\nmod t;\n");
        assert_eq!(modrs, vec!["crates/a/src/m/t.rs", "crates/a/src/m/t/"]);
    }

    #[test]
    fn a_file_a_gated_declaration_names_counts_for_nothing() {
        let text = |s: &str| s.to_string();
        let texts = vec![
            (
                text("crates/a/src/lib.rs"),
                text("#[cfg(any(test, feature = \"testing\"))]\npub mod battery;\nmod real;\n"),
            ),
            (
                text("crates/a/src/battery.rs"),
                text("fn a() {}\nfn b() {}\n"),
            ),
            (text("crates/a/src/battery/more.rs"), text("fn c() {}\n")),
            (text("crates/a/src/real.rs"), text("fn d() {}\n")),
        ];
        let found = held_from(&texts);
        // `lib.rs` keeps `mod real;` only: the gated declaration is test code too.
        assert_eq!(
            found,
            held(&[("crates/a/src/lib.rs", 1), ("crates/a/src/real.rs", 1)])
        );
    }

    #[test]
    fn a_gated_module_held_in_a_path_file_counts_for_nothing() {
        let text = |s: &str| s.to_string();
        // The shapes the tree holds: the path attribute after the gate, and before it.
        let declarations = "\
#[cfg(any(test, feature = \"testing\"))]
#[path = \"memory/seed_walks.rs\"]
mod walks;
#[path = \"memory/lean_tests.rs\"]
#[cfg(test)]
mod lean;
#[path = \"memory/real_walks.rs\"]
mod real;
mod plain;
";
        let found = gated_test_paths("crates/a/src/dolt/memory.rs", declarations);
        assert!(found.contains(&"crates/a/src/dolt/memory/seed_walks.rs".to_string()));
        assert!(found.contains(&"crates/a/src/dolt/memory/lean_tests.rs".to_string()));
        let texts = vec![
            (text("crates/a/src/dolt/memory.rs"), text(declarations)),
            (
                text("crates/a/src/dolt/memory/seed_walks.rs"),
                text("fn a() {}\nfn b() {}\n"),
            ),
            (
                text("crates/a/src/dolt/memory/lean_tests.rs"),
                text("fn c() {}\n"),
            ),
            // Included from production code, so it still counts.
            (
                text("crates/a/src/dolt/memory/real_walks.rs"),
                text("fn d() {}\n"),
            ),
            (
                text("crates/a/src/dolt/memory/walks.rs"),
                text("fn e() {}\n"),
            ),
        ];
        let found = held_from(&texts);
        assert_eq!(found.get("crates/a/src/dolt/memory/seed_walks.rs"), None);
        assert_eq!(found.get("crates/a/src/dolt/memory/lean_tests.rs"), None);
        assert_eq!(
            found.get("crates/a/src/dolt/memory/real_walks.rs"),
            Some(&1)
        );
        // `walks.rs` is the module's default name, which the path attribute displaced.
        assert_eq!(found.get("crates/a/src/dolt/memory/walks.rs"), Some(&1));
    }

    #[test]
    fn a_path_attribute_with_dot_components_names_the_same_file() {
        // `./` and `../` components name the repository path of a file that has none.
        let declarations = "\
#[cfg(test)]
#[path = \"./memory/dot_tests.rs\"]
mod dot;
#[cfg(test)]
#[path = \"../shared/up_tests.rs\"]
mod up;
#[cfg(test)]
#[path = \"memory/../memory/mid_tests.rs\"]
mod mid;
";
        let found = gated_test_paths("crates/a/src/dolt/memory.rs", declarations);
        assert_eq!(
            found,
            vec![
                "crates/a/src/dolt/memory/dot_tests.rs".to_string(),
                "crates/a/src/shared/up_tests.rs".to_string(),
                "crates/a/src/dolt/memory/mid_tests.rs".to_string(),
            ]
        );
    }

    #[test]
    fn a_path_attribute_that_climbs_out_of_the_repository_gates_nothing() {
        let declarations = "\
#[cfg(test)]
#[path = \"../../../../crates/b/src/real.rs\"]
mod real;
";
        assert!(gated_test_paths("crates/a/src/lib.rs", declarations).is_empty());
    }

    #[test]
    fn a_path_attribute_with_an_empty_component_resolves_as_if_it_had_none() {
        let declarations = "\
#[cfg(test)]
#[path = \"memory//../real.rs\"]
mod real;
";
        assert_eq!(
            gated_test_paths("crates/a/src/lib.rs", declarations),
            vec!["crates/a/src/real.rs".to_string()]
        );
    }

    #[test]
    fn an_absolute_path_attribute_gates_nothing() {
        let declarations = "\
#[cfg(test)]
#[path = \"/real.rs\"]
mod real;
";
        assert!(gated_test_paths("crates/a/src/lib.rs", declarations).is_empty());
    }

    /// The shipped globs and fates, read from the shipped file and applied to
    /// real files in each pool, so an edit of a glob moves an entry's lines here.
    #[test]
    fn the_shipped_entries_hold_the_lines_of_their_pools() {
        let text = include_str!("../../../../size-ratchet.toml");
        let series = parse(text).unwrap().unwrap();
        let a = "crates/jojobot-adapters/src";
        // Real production files and the entry each belongs to, read through
        // `held_from`'s gating. A file with no entry belongs to no pool.
        let files: Vec<(String, Option<usize>)> = [
            ("search/decorators.rs", Some(0)),
            ("writer/requests.rs", None),
            ("fold/mod.rs", None),
            ("dolt/lease_note.rs", None),
            ("dolt/memory_boot.rs", None),
            ("fold/uncertain.rs", None),
            ("observe.rs", None),
        ]
        .iter()
        .map(|(path, entry)| (format!("{a}/{path}"), *entry))
        .collect();
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let texts: Vec<(String, String)> = files
            .iter()
            .map(|(path, _)| {
                let text = std::fs::read_to_string(root.join(path))
                    .unwrap_or_else(|e| panic!("{path} is not a real file: {e}"));
                (path.clone(), text)
            })
            .collect();
        let now = held_from(&texts);
        let mut expected = vec![0; series.retirements.len()];
        for (path, entry) in &files {
            let lines = now
                .get(path)
                .unwrap_or_else(|| panic!("{path} holds no production lines"));
            if let Some(entry) = entry {
                expected[*entry] += lines;
            }
        }
        assert_eq!(held_by_entry(&series, &now), expected);
        // The counts above come from the code under test, so a wrong count would
        // agree with itself. These are counted by another method (`wc -l` less the
        // gated lines, found with `awk`): two files with no test code.
        for (path, lines) in [("observe.rs", 16), ("writer/requests.rs", 208)] {
            assert_eq!(now.get(&format!("{a}/{path}")), Some(&lines), "{path}");
        }
        let fates: Vec<Fate> = series.retirements.iter().map(|e| e.fate).collect();
        assert_eq!(fates, vec![Fate::Delete]);
    }

    /// A glob that matches nothing counts 0 without a word, so a typo in the
    /// shipped table would pass every other case. Each shipped pattern is read
    /// against the files that exist under `crates/`.
    #[test]
    fn every_shipped_pattern_matches_a_real_path() {
        fn walk(dir: &Path, root: &Path, out: &mut Vec<String>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    if path.file_name().is_some_and(|name| name != "target") {
                        walk(&path, root, out);
                    }
                } else {
                    let relative = path.strip_prefix(root).unwrap();
                    out.push(relative.to_string_lossy().replace('\\', "/"));
                }
            }
        }
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut real = Vec::new();
        walk(&root.join("crates"), &root, &mut real);
        assert!(real.len() > 100, "the walk found {} files", real.len());
        let text = include_str!("../../../../size-ratchet.toml");
        let series = parse(text).unwrap().unwrap();
        for entry in &series.retirements {
            for pattern in &entry.paths {
                assert!(
                    real.iter().any(|path| matches(pattern, path)),
                    "{pattern} matches no file under crates/"
                );
            }
        }
    }

    #[test]
    fn the_net_is_by_area_and_leaves_out_a_zero() {
        let now = held(&[
            ("crates/a/src/m/one.rs", 30),
            ("crates/a/src/m/two.rs", 10),
            ("crates/a/src/n.rs", 5),
            ("crates/b/src/k.rs", 7),
        ]);
        let then = held(&[
            ("crates/a/src/m/one.rs", 20),
            ("crates/a/src/gone.rs", 50),
            ("crates/b/src/k.rs", 7),
        ]);
        let net = net_by_area(&now, &then);
        assert_eq!(net.get("crates/a/m"), Some(&20));
        assert_eq!(net.get("crates/a/n"), Some(&5));
        assert_eq!(net.get("crates/a/gone"), Some(&-50));
        assert_eq!(net.get("crates/b/k"), None);
    }

    #[test]
    fn the_projection_subtracts_deletes_and_shows_unsettled_as_the_best_case() {
        let rows = [(Fate::Delete, 100), (Fate::Move, 40), (Fate::Unsettled, 25)];
        assert_eq!(project(1000, &rows), (900, 875));
        assert_eq!(project(1000, &[]), (1000, 1000));
    }

    #[test]
    fn a_path_counts_for_the_first_entry_that_matches_and_a_missing_one_is_zero() {
        let series = parse(SHIPPED).unwrap().unwrap();
        let now = held(&[
            ("crates/a/src/dolt/memory.rs", 10),
            ("crates/a/src/dolt/memory/w.rs", 5),
            ("crates/a/src/fold.rs", 7),
            ("crates/a/src/other.rs", 99),
        ]);
        assert_eq!(held_by_entry(&series, &now), vec![15, 7]);
        assert_eq!(held_by_entry(&series, &Held::new()), vec![0, 0]);
        let overlap = Series {
            base: "x".into(),
            retirements: vec![
                Retirement {
                    paths: vec!["crates/a/src/*".into()],
                    step: "9.3.5".into(),
                    fate: Fate::Delete,
                },
                Retirement {
                    paths: vec!["crates/a/src/fold*".into()],
                    step: "9.3.8".into(),
                    fate: Fate::Delete,
                },
            ],
        };
        assert_eq!(held_by_entry(&overlap, &now), vec![121, 0]);
    }

    #[test]
    fn the_block_names_the_base_the_measure_both_projections_and_each_entry() {
        let series = parse(&SHIPPED.replace("crates/a/", "crates/jojobot-domain/"))
            .unwrap()
            .unwrap();
        let now = held(&[
            ("crates/jojobot-domain/src/dolt/memory.rs", 110),
            ("crates/jojobot-domain/src/fold.rs", 25),
            ("crates/jojobot-bar/src/lib.rs", 70),
        ]);
        let then = held(&[
            ("crates/jojobot-domain/src/dolt/memory.rs", 10),
            ("crates/jojobot-bar/src/lib.rs", 20),
        ]);
        let lines = render(&series, &now, &then);
        assert!(
            lines[0].split_whitespace().any(|word| word == "125"),
            "the product delta must lead: {lines:?}"
        );
        let support = lines
            .iter()
            .find(|line| line.split_whitespace().any(|word| word == "support"))
            .expect("support delta");
        assert_eq!(support.split_whitespace().next(), Some("50"), "{support}");
        let block = lines.join("\n");
        for needle in [
            "deploy-9.2.4",
            "product",
            "crates/jojobot-domain/dolt",
            "9.3.5",
            "9.3.8",
            "plan 15",
            "best -10",
        ] {
            assert!(block.contains(needle), "{needle} missing from\n{block}");
        }
    }

    #[test]
    fn release_product_count_excludes_inline_tests_and_support() {
        let texts = vec![
            (
                "crates/jojobot-domain/src/lib.rs".into(),
                "fn alpha() {}\n#[cfg(test)]\nmod tests {\n    fn beta() {}\n}\n".into(),
            ),
            (
                "crates/jojobot-bar/src/lib.rs".into(),
                "fn gamma() {}\n".into(),
            ),
        ];
        assert_eq!(product_total(&held_from(&texts)), 1);
    }

    /// The glue reads a real repository: a base tag, a changed file, an inline
    /// test module that grew, and a test-only file that grew.
    #[test]
    fn the_report_reads_the_base_from_git() {
        let root = std::env::temp_dir().join(format!("series-report-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("crates/jojobot-domain/src")).unwrap();
        std::fs::create_dir_all(root.join("crates/jojobot-domain/tests")).unwrap();
        let git = |args: &[&str]| {
            let out = Command::new("git")
                .arg("-C")
                .arg(&root)
                .args(["-c", "user.name=t", "-c", "user.email=t@t"])
                .args(args)
                .output()
                .unwrap();
            assert!(out.status.success(), "{args:?}: {:?}", out);
        };
        let write = |path: &str, text: &str| std::fs::write(root.join(path), text).unwrap();
        git(&["init", "-q"]);
        write("crates/jojobot-domain/src/x.rs", "fn a() {}\n");
        write("crates/jojobot-domain/tests/t.rs", "fn t() {}\n");
        write(
            "crates/jojobot-domain/src/lib.rs",
            "#[cfg(test)]\nmod helper;\n",
        );
        write("crates/jojobot-domain/src/helper.rs", "fn h() {}\n");
        git(&["add", "-A"]);
        git(&["commit", "-q", "-m", "base"]);
        git(&["tag", "base-tag"]);
        write(
            "crates/jojobot-domain/src/x.rs",
            "fn a() {}\nfn b() {}\nfn c() {}\n#[cfg(test)]\nmod tests {\n    fn t() {}\n}\n",
        );
        write(
            "crates/jojobot-domain/tests/t.rs",
            "fn t() {}\nfn u() {}\nfn v() {}\n",
        );
        write(
            "crates/jojobot-domain/src/helper.rs",
            "fn h() {}\nfn i() {}\nfn j() {}\n",
        );
        git(&["add", "-A"]);
        git(&["commit", "-q", "-m", "head"]);
        let files = vec![
            Measured {
                path: "crates/jojobot-domain/src/lib.rs".into(),
                lines: 2,
            },
            Measured {
                path: "crates/jojobot-domain/src/helper.rs".into(),
                lines: 3,
            },
            Measured {
                path: "crates/jojobot-domain/src/x.rs".into(),
                lines: 7,
            },
            Measured {
                path: "crates/jojobot-domain/tests/t.rs".into(),
                lines: 3,
            },
        ];
        let series = Series {
            base: "base-tag".into(),
            retirements: vec![Retirement {
                paths: vec!["crates/jojobot-domain/src/x.rs".into()],
                step: "9.3.5".into(),
                fate: Fate::Delete,
            }],
        };
        let block = report(&root, &files, &series).unwrap().join("\n");
        // Production went from 1 line to 3: +2. The entry holds 3, so the plan reads -1.
        assert!(block.contains("crates/jojobot-domain/x"), "{block}");
        assert!(
            block
                .lines()
                .next()
                .unwrap()
                .split_whitespace()
                .any(|word| word == "2"),
            "{block}"
        );
        assert!(block.contains("plan -1"), "{block}");
        // The phase's entry reads the ratchet file in the repository and prints the
        // same block, with no release set.
        write(
            "size-ratchet.toml",
            "cap = 5000\n[series]\nbase = \"base-tag\"\n",
        );
        let printed = notes(&root, "size-ratchet.toml", &files).join("\n");
        assert!(
            printed
                .lines()
                .next()
                .unwrap()
                .split_whitespace()
                .any(|word| word == "2"),
            "{printed}"
        );
        write("size-ratchet.toml", "cap = 5000\n[series]\n[oops]\n");
        let bad = notes(&root, "size-ratchet.toml", &files);
        assert!(bad[0].starts_with("series net not read"), "{bad:?}");
        write("size-ratchet.toml", "cap = 5000\n");
        assert!(notes(&root, "size-ratchet.toml", &files).is_empty());
        let _ = std::fs::remove_dir_all(&root);
        let missing = Series {
            base: "no-such-tag".into(),
            retirements: Vec::new(),
        };
        assert!(report(Path::new("."), &files, &missing).is_err());
    }
}
