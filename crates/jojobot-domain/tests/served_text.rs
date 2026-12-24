//! No served sentence carries an unintended run of spaces.
//!
//! A string literal wrapped across source lines with a trailing backslash
//! drops the next line's indentation. A literal written on one line, or joined
//! from two lines without the backslash at the join, keeps the indentation as a
//! run of spaces in the middle of a sentence, and every caller reads it that
//! way. Asserting a field is non-empty cannot see this, so the shape is
//! asserted here, over every string literal in the non-test source of the
//! two crates that write what a caller reads: that is where every refusal, description and error text is
//! written, so one place reaches them all. The adapters crate is not read: it holds SQL.
//!
//! Raw strings are skipped: the orientation essay is markdown, and markdown
//! indents on purpose. Adjacent `concat!` literal pieces may indent after an explicit
//! newline, which is how Markdown lists wrap. A literal is read as the compiler reads it: after a
//! backslash and a newline, the whitespace that follows is not part of it.

use std::fs;
use std::path::{Path, PathBuf};

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The files whose literals reach a caller: every `.rs` file under a crate's
/// `src`, except the ones that exist only to support tests.
fn served_sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).expect("readable source dir") {
        let path = entry.expect("readable dir entry").path();
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if path.is_dir() {
            if name == "target" || name == "tests" || name == "testing" || name == "served" {
                continue;
            }
            served_sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs")
            && !name.contains("test")
            // Declared `#[cfg(test)]` by the crate root, so no caller reads them.
            && name != "harness.rs"
            && name != "surface.rs"
        {
            out.push(path);
        }
    }
}

/// Every run of two or more spaces inside a non-raw string literal, as
/// `line: the literal's text around the run`. Test-only items are skipped;
/// production items after them are still read.
fn space_runs(source: &str) -> Vec<String> {
    let chars: Vec<char> = source.chars().collect();
    let mut found = Vec::new();
    let mut line = 1;
    let mut at = 0;
    let mut depth = 0;
    let mut test_item = false;
    let mut test_depth = None;
    let mut previous_literal = None;
    let mut groups = Vec::new();
    while at < chars.len() {
        let c = chars[at];
        match c {
            '(' | '[' | '{' => {
                let end = chars[..at]
                    .iter()
                    .rposition(|c| !c.is_whitespace())
                    .map_or(0, |last| last + 1);
                let concat = c == '('
                    && chars[..end].ends_with(&['c', 'o', 'n', 'c', 'a', 't', '!'])
                    && (end == 7 || !(chars[end - 8].is_alphanumeric() || chars[end - 8] == '_'));
                groups.push(concat);
            }
            ')' | ']' | '}' => {
                groups.pop();
            }
            _ => {}
        }
        match c {
            '#' if chars[at..]
                .starts_with(&['#', '[', 'c', 'f', 'g', '(', 't', 'e', 's', 't', ')', ']']) =>
            {
                test_item = true;
                at += 12;
                continue;
            }
            '{' => {
                depth += 1;
                if test_item && test_depth.is_none() {
                    test_depth = Some(depth);
                }
            }
            '}' => {
                if test_depth == Some(depth) {
                    test_item = false;
                    test_depth = None;
                }
                depth -= 1;
            }
            ';' if test_item && test_depth.is_none() => test_item = false,
            '\n' => line += 1,
            '/' if chars.get(at + 1) == Some(&'/') => {
                while at < chars.len() && chars[at] != '\n' {
                    at += 1;
                }
                continue;
            }
            '/' if chars.get(at + 1) == Some(&'*') => {
                let mut depth = 0;
                while at < chars.len() {
                    if chars[at] == '\n' {
                        line += 1;
                    }
                    if chars[at] == '/' && chars.get(at + 1) == Some(&'*') {
                        depth += 1;
                        at += 2;
                    } else if chars[at] == '*' && chars.get(at + 1) == Some(&'/') {
                        depth -= 1;
                        at += 2;
                        if depth == 0 {
                            break;
                        }
                    } else {
                        at += 1;
                    }
                }
                continue;
            }
            // A character literal holding a quote is not the start of a string.
            '\'' if chars.get(at + 2) == Some(&'\'') => {
                at += 3;
                continue;
            }
            '\'' if chars.get(at + 1) == Some(&'\\') && chars.get(at + 3) == Some(&'\'') => {
                at += 4;
                continue;
            }
            // A raw string: skipped whole.
            'r' if at == 0 || !(chars[at - 1].is_alphanumeric() || chars[at - 1] == '_') => {
                let mut hashes = 0;
                let mut probe = at + 1;
                while chars.get(probe) == Some(&'#') {
                    hashes += 1;
                    probe += 1;
                }
                if chars.get(probe) == Some(&'"') {
                    probe += 1;
                    loop {
                        match chars.get(probe) {
                            None => break,
                            Some('\n') => line += 1,
                            Some('"')
                                if (1..=hashes).all(|n| chars.get(probe + n) == Some(&'#')) =>
                            {
                                probe += hashes;
                                break;
                            }
                            _ => {}
                        }
                        probe += 1;
                    }
                    at = probe + 1;
                    continue;
                }
            }
            '"' => {
                let continues_line = groups.last() == Some(&true)
                    && previous_literal.is_some_and(|(end, newline)| {
                        newline
                            && chars[end + 1..at]
                                .iter()
                                .all(|c| c.is_whitespace() || *c == ',')
                    });
                at += 1;
                let mut literal = String::new();
                let start_line = line;
                let mut ends_line = false;
                while at < chars.len() && chars[at] != '"' {
                    match chars[at] {
                        '\\' if chars.get(at + 1) == Some(&'\n') => {
                            // A continuation: the newline and the whitespace
                            // after it are not part of the literal.
                            at += 1;
                            while at < chars.len() && chars[at].is_whitespace() {
                                if chars[at] == '\n' {
                                    line += 1;
                                }
                                at += 1;
                            }
                            continue;
                        }
                        '\\' => {
                            literal.push(chars[at]);
                            at += 1;
                            if let Some(escaped) = chars.get(at) {
                                literal.push(*escaped);
                                ends_line = *escaped == 'n';
                            }
                        }
                        '\n' => {
                            line += 1;
                            literal.push('\n');
                            ends_line = false;
                        }
                        other => {
                            literal.push(other);
                            ends_line = false;
                        }
                    }
                    at += 1;
                }
                if let Some((run, _)) = literal.match_indices("  ").find(|(run, _)| {
                    !(test_item || continues_line && literal[..*run].chars().all(|c| c == ' '))
                }) {
                    let from = literal[..run].chars().rev().take(30).collect::<String>();
                    let from: String = from.chars().rev().collect();
                    found.push(format!("line {start_line}: …{from}[  ]…"));
                }
                previous_literal = Some((at, ends_line));
            }
            _ => {}
        }
        at += 1;
    }
    found
}

#[test]
fn no_served_text_carries_a_run_of_spaces() {
    let mut files = Vec::new();
    // The two crates that write what a caller reads. The adapters hold SQL,
    // whose line breaks and indentation are the query's layout and reach no
    // caller.
    for krate in ["jojobot-domain", "jojobot-mcp"] {
        served_sources(
            &workspace_root().join("crates").join(krate).join("src"),
            &mut files,
        );
    }
    assert!(
        files.len() > 50,
        "the scan reached only {} files, so it is not reading the workspace",
        files.len()
    );
    let mut violations = Vec::new();
    for file in &files {
        let text = fs::read_to_string(file).expect("readable source file");
        for run in space_runs(&text) {
            violations.push(format!("{}: {run}", file.display()));
        }
    }
    violations.sort();
    assert!(
        violations.is_empty(),
        "string literals with a run of two or more spaces — a wrapped literal must end its line \
         with a backslash so the indentation is dropped:\n{}",
        violations.join("\n")
    );
}

/// The scanner finds the defect it exists for and passes the ordinary shapes,
/// so a green `no_served_text_carries_a_run_of_spaces` means the corpus is
/// clean and not that the scanner reads nothing.
#[test]
fn the_scanner_flags_a_run_and_passes_a_continuation() {
    let wrapped = "fn f() -> String { \"one two \\\n        three\".into() }";
    assert!(space_runs(wrapped).is_empty(), "{:?}", space_runs(wrapped));
    let kept = "fn f() -> String { \"one two        three\".into() }";
    assert_eq!(space_runs(kept).len(), 1);
    let raw = "const E: &str = r#\"  indented on purpose\"#;";
    assert!(space_runs(raw).is_empty());
    let comment = "// a  comment\nfn f() {}";
    assert!(space_runs(comment).is_empty());
    let after_tests = "fn f() {}\n#[cfg(test)]\nmod tests { const S: &str = \"a  b\"; }";
    assert!(space_runs(after_tests).is_empty());
    let quote = "fn f() { let q = '\"'; let s = \"a  b\"; }";
    assert_eq!(space_runs(quote).len(), 1);
}

#[test]
fn the_scanner_reads_production_after_test_only_items() {
    let source = "#[cfg(test)] use alpha::Beta;\nconst A: &str = \"a  b\";\n#[cfg(test)] mod tests { fn f() { let q = '}'; let s = \"c  d\"; } }\nconst B: &str = \"e  f\";";
    assert_eq!(space_runs(source).len(), 2);
    let external = "#[cfg(test)] mod tests;\nconst A: &str = \"a  b\";";
    assert_eq!(space_runs(external).len(), 1);
}

#[test]
fn the_scanner_allows_markdown_indentation_only_after_an_explicit_newline() {
    // The shape capture/descriptions.rs uses for a wrapped Markdown list.
    let layout = "concat!(\"- a line\\n\", \"  its continuation\")";
    assert!(space_runs(layout).is_empty());
    let joined = "concat!(\"a line\", \"  its continuation\")";
    assert_eq!(space_runs(joined).len(), 1);
    let middle = "concat!(\"- a line\\n\", \"  its  continuation\")";
    assert_eq!(space_runs(middle).len(), 1);
    let escaped = "concat!(\"a line\\\\n\", \"  its continuation\")";
    assert_eq!(space_runs(escaped).len(), 1);
}

#[test]
fn the_scanner_keeps_separate_strings_independent() {
    let separate = r#"["alpha\n", "  beta"]"#;
    assert_eq!(space_runs(separate).len(), 1);
}
