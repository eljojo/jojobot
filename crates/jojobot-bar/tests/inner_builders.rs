//! **No test builds a fact, an edit or a message by hand.** Each of these types
//! has one constructor and one set of `with_` methods, in
//! `jojobot_domain::testing`, so a change of the type is a change of that file.
//! This check reads every test source under `crates/` and refuses a struct
//! literal or a constructor of one of the types.
//!
//! It reads source text. A value made with no type name beside it, such as
//! `Default::default()` under an annotation, is not seen.

use jojobot_bar::size::series::{gated_test_paths, test_module_lines};
use jojobot_bar::size::{Kind, kind_of};
use std::path::Path;

/// The types a test builds through the helpers.
const TYPES: [&str; 7] = [
    "NewFact",
    "Fact",
    "ClaimBody",
    "FactPatch",
    "EntityPatch",
    "NewMessage",
    "Message",
];

/// The constructors the helpers stand in front of.
const CONSTRUCTORS: [&str; 2] = ["about", "default"];

/// The one place that may build the types.
const HELPERS: &str = "crates/jojobot-domain/src/testing/build.rs";

/// The source with the inside of every comment and literal blanked, so a brace
/// or a type name in one is not read as code. Lines keep their numbers.
fn code_only(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let mut out = bytes.to_vec();
    let mut blank = |from: usize, to: usize| {
        for byte in &mut out[from..to] {
            if *byte != b'\n' {
                *byte = b' ';
            }
        }
    };
    let word = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_';
    let mut at = 0;
    while at < bytes.len() {
        let rest = &bytes[at..];
        if rest.starts_with(b"//") {
            let end = rest
                .iter()
                .position(|&b| b == b'\n')
                .map_or(bytes.len(), |n| at + n);
            blank(at, end);
            at = end;
        } else if rest.starts_with(b"/*") {
            let (mut depth, mut end) = (1, at + 2);
            while depth > 0 && end < bytes.len() {
                if bytes[end..].starts_with(b"/*") {
                    depth += 1;
                    end += 2;
                } else if bytes[end..].starts_with(b"*/") {
                    depth -= 1;
                    end += 2;
                } else {
                    end += 1;
                }
            }
            blank(at, end.min(bytes.len()));
            at = end;
        } else if rest[0] == b'r'
            && (at == 0 || !word(bytes[at - 1]) || bytes[at - 1] == b'b')
            && rest[1..].iter().find(|&&b| b != b'#') == Some(&b'"')
        {
            let hashes = rest[1..].iter().take_while(|&&b| b == b'#').count();
            let start = at + hashes + 2;
            let close = format!("\"{}", "#".repeat(hashes));
            let end = text[start..]
                .find(&close)
                .map_or(bytes.len(), |n| start + n);
            blank(start, end);
            at = (end + close.len()).min(bytes.len());
        } else if rest[0] == b'"' {
            let mut end = at + 1;
            while end < bytes.len() && bytes[end] != b'"' {
                end += if bytes[end] == b'\\' { 2 } else { 1 };
            }
            blank(at + 1, end.min(bytes.len()));
            at = end + 1;
        } else if rest[0] == b'\'' && rest.len() > 2 {
            // A character literal closes within a few bytes; a lifetime does not.
            let from = if rest[1] == b'\\' { 3 } else { 2 };
            let close = (from..rest.len().min(12)).find(|&n| rest[n] == b'\'');
            match close {
                Some(n) if rest[1] == b'\\' || rest[1] >= 0x80 || n == 2 => {
                    blank(at + 1, at + n);
                    at += n + 1;
                }
                _ => at += 1,
            }
        } else {
            at += 1;
        }
    }
    out
}

/// Whether the braces that open at `open` are a pattern that ignores the rest,
/// as `Fact { id, .. }` is. A literal cannot end with a bare `..`.
fn is_rest_pattern(code: &[u8], open: usize) -> bool {
    let mut depth = 0;
    for at in open..code.len() {
        match code[at] {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return code[open + 1..at].trim_ascii_end().ends_with(b"..");
                }
            }
            _ => {}
        }
    }
    false
}

/// The line numbers, from 1, on which `text` builds one of the types.
fn built_by_hand(text: &str) -> Vec<(usize, String)> {
    let code = code_only(text);
    let word = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_';
    let mut found = Vec::new();
    for name in TYPES {
        let mut from = 0;
        while let Some(at) = find(&code, name.as_bytes(), from) {
            from = at + name.len();
            if at > 0 && word(code[at - 1]) {
                continue;
            }
            // `Event::Message {` names a variant and not the type.
            if let Some(path) = code[..at].strip_suffix(b"::") {
                let start = path.iter().rposition(|&b| !word(b)).map_or(0, |n| n + 1);
                if path.get(start).is_some_and(u8::is_ascii_uppercase) {
                    continue;
                }
            }
            let after = &code[from..];
            let builds = if let Some(constructor) = after.strip_prefix(b"::") {
                CONSTRUCTORS.iter().any(|c| {
                    constructor
                        .strip_prefix(c.as_bytes())
                        .is_some_and(|r| !r.first().is_some_and(|&b| word(b)))
                })
            } else if after.trim_ascii_start().starts_with(b"{") {
                // The type's path is part of its name: `-> memory::Fact {` returns it.
                let mut head = &code[..at];
                while let Some(path) = head.strip_suffix(b"::") {
                    head = &path[..path.iter().rposition(|&b| !word(b)).map_or(0, |n| n + 1)];
                }
                let head = head.trim_ascii_end();
                let head = head.strip_suffix(b"&").unwrap_or(head).trim_ascii_end();
                let declared = [
                    &b"->"[..],
                    b"for",
                    b"impl",
                    b"struct",
                    b"enum",
                    b"trait",
                    b"dyn",
                ]
                .iter()
                .any(|k| head.ends_with(k));
                let open = from + after.len() - after.trim_ascii_start().len();
                !declared && !is_rest_pattern(&code, open)
            } else {
                false
            };
            if builds {
                let line = code[..at].iter().filter(|&&b| b == b'\n').count() + 1;
                found.push((line, name.to_string()));
            }
        }
    }
    found.sort();
    found
}

fn find(code: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    code.get(from..)?
        .windows(needle.len())
        .position(|window| window == needle)
        .map(|n| from + n)
}

fn rust_files(root: &Path, dir: &Path, found: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        if name == "target" || name == "fixtures" && path.is_dir() && !path.join("mod.rs").exists()
        {
            continue;
        }
        if path.is_dir() {
            rust_files(root, &path, found);
        } else if path.extension().is_some_and(|ext| ext == "rs")
            && let Ok(relative) = path.strip_prefix(root)
        {
            found.push(relative.to_string_lossy().into_owned());
        }
    }
}

#[test]
fn no_test_builds_a_fact_an_edit_or_a_message_by_hand() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    rust_files(&root, &root.join("crates"), &mut files);
    assert!(
        files.len() > 100,
        "the scan found only {} files, so it is not looking where the sources are",
        files.len()
    );
    let texts: Vec<(String, String)> = files
        .into_iter()
        .filter_map(|path| Some((std::fs::read_to_string(root.join(&path)).ok()?, path)))
        .map(|(text, path)| (path, text))
        .collect();
    // A module behind a test gate is test code, and so is what it declares.
    let gated: Vec<String> = texts
        .iter()
        .flat_map(|(path, text)| gated_test_paths(path, text))
        .collect();
    let is_test_file = |path: &str| {
        kind_of(path) == Kind::Tests
            || gated
                .iter()
                .any(|g| path == g || g.ends_with('/') && path.starts_with(g.as_str()))
    };
    let mut found = Vec::new();
    for (path, text) in &texts {
        // The exercise crate has its own `Fact`, and this file quotes the forms.
        if path == HELPERS
            || path.starts_with("crates/jojobot-exercise/")
            || path.ends_with("tests/inner_builders.rs")
        {
            continue;
        }
        let inline = (!is_test_file(path)).then(|| test_module_lines(text));
        for (line, name) in built_by_hand(text) {
            if inline
                .as_ref()
                .is_none_or(|ranges| ranges.iter().any(|r| r.contains(&line)))
            {
                found.push(format!("{path}:{line}: {name}"));
            }
        }
    }
    assert!(
        found.is_empty(),
        "{} tests build a type by hand; use jojobot_domain::testing:\n{}",
        found.len(),
        found.join("\n")
    );
}

#[test]
fn the_scan_tells_a_built_value_from_a_named_one() {
    let built = "let a = NewFact::about(s, c, d);\nlet b = FactPatch {\n    content: None,\n    ..FactPatch::default()\n};\nlet c = &memory::Fact { id };\n";
    let lines: Vec<usize> = built_by_hand(built).iter().map(|(line, _)| *line).collect();
    assert_eq!(lines, [1, 2, 4, 6]);
    let named = "fn f() -> &Fact {\n}\nfn g() -> jojobot_domain::memory::Fact {\n}\nlet Fact { id, .. } = x;\nimpl Setters for Message {}\nmatch e { Event::Message { .. } => {} }\n// NewFact { in a comment }\nlet s = \"ClaimBody {\";\nlet r = r#\"FactPatch {\"#;\nlet t: NewFactory {};\n";
    assert_eq!(built_by_hand(named), []);
}
