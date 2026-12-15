//! **The coverage ledger of the rooms: every shipped lock and every integration
//! case of this crate, as a row.**
//!
//! Rule 767 moves the rooms into fewer, faster lanes and loses no coverage. A
//! lane cannot be moved against a claim nobody wrote down, so this is the claim.
//!
//! **A `lock` row** is one lock of one shipped room: the input it is asked of (the
//! room's playbook up to the phase the lock reads, the window the answer is read
//! in, the query and the alternates tried when the first holds nothing), the
//! oracle it holds the answer to, what it says when it does not hold, the cases
//! that run the room and the proof that it can fail. **A `case` row** is one
//! integration test of this crate, so a regression kept as a test rather than as
//! a lock is in the ledger too, with the claim in the comment above it.
//!
//! The rows are read from the shipped rooms, the failability registry and the
//! test sources, never typed, so the file the repository keeps cannot drift from
//! them without a test going red. The last column is the case that will hold the
//! assertion after a move. It is empty until a move names one.

use std::path::{Path, PathBuf};

use crate::failability::{NEGATIVE_CONTROLS, PENDING};
use crate::lock::{Asks, Expect, When};
use crate::{expectations, lock};

/// The columns of a row, in order.
pub const HEADER: &str = "kind\troom\tlock\tphase\twindow\tasks\talso\toracle\tunkept\tfailure\thistory\theld_by\tproof\tmoves_to";

fn tests_dir() -> PathBuf {
    expectations::room_document("tests")
}

/// One text with the characters that would break a row folded to a space.
fn one_line(text: &str) -> String {
    text.split(['\t', '\n', '\r']).collect::<Vec<_>>().join(" ")
}

fn oracle(expects: &[Expect]) -> String {
    expects
        .iter()
        .map(|expect| match expect {
            Expect::Carries(text) => format!("carries {text:?}"),
            Expect::CarriesAnyCase(text) => format!("carries-any-case {text:?}"),
            Expect::CarriesEither(any) => format!("carries-either {any:?}"),
            Expect::Lacks(text) => format!("lacks {text:?}"),
            Expect::AtLeast(count, text) => format!("at-least {count} {text:?}"),
        })
        .collect::<Vec<_>>()
        .join("; ")
}

fn window(when: When) -> &'static str {
    match when {
        When::Live => "live",
        When::OwnPhase => "own-phase",
        When::PhaseEnd => "phase-end",
    }
}

/// The sorted names of the test files under `tests/`, with their text.
fn test_sources() -> Vec<(String, String)> {
    let root = tests_dir();
    let mut pending = vec![root.clone()];
    let mut files = Vec::new();
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(dir)
            .expect("the tests directory must read")
            .flatten()
        {
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                let name = format!("tests/{}", path.strip_prefix(&root).unwrap().display());
                if let Ok(text) = std::fs::read_to_string(&path) {
                    files.push((name, text));
                }
            }
        }
    }
    files.sort();
    files
}

/// **The test files that run a room**: those naming its constant, the room
/// document's stem in capitals with `_ROOM` after it.
fn runners_of(room: &str, sources: &[(String, String)]) -> String {
    let stem = Path::new(room)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or_default()
        .to_uppercase()
        .replace('-', "_");
    let token = format!("{stem}_ROOM");
    let named: Vec<&str> = sources
        .iter()
        .filter(|(_, text)| {
            text.match_indices(&token).any(|(at, _)| {
                let before = text[..at].chars().next_back();
                let after = text[at + token.len()..].chars().next();
                !before.is_some_and(|c| c.is_alphanumeric() || c == '_')
                    && !after.is_some_and(|c| c.is_alphanumeric() || c == '_')
            })
        })
        .map(|(name, _)| name.as_str())
        .collect();
    named.join(", ")
}

/// **The assertions of one test body**, each as the text of its macro call with
/// the white space folded, in the order they stand. Line comments are not read.
pub fn assertions_of(body: &str) -> Vec<String> {
    let code: String = body
        .lines()
        .map(|line| match line.find("//") {
            Some(at) if !line[..at].contains('"') => &line[..at],
            _ => line,
        })
        .collect::<Vec<_>>()
        .join("\n");
    let bytes = code.as_bytes();
    let mut found = Vec::new();
    let mut at = 0;
    while at < code.len() {
        let rest = &code[at..];
        let Some(start) = ["assert!", "assert_eq!", "assert_ne!"]
            .iter()
            .filter_map(|name| rest.find(name))
            .min()
        else {
            break;
        };
        let begin = at + start;
        let before = code[..begin].chars().next_back();
        let open = code[begin..].find('(').map(|o| begin + o);
        let (true, Some(open)) = (
            !before.is_some_and(|c| c.is_alphanumeric() || c == '_'),
            open,
        ) else {
            at = begin + 1;
            continue;
        };
        let (mut depth, mut end, mut quoted) = (0usize, open, false);
        let mut i = open;
        while i < bytes.len() {
            match bytes[i] {
                b'\\' if quoted => i += 1,
                b'"' => quoted = !quoted,
                b'(' if !quoted => depth += 1,
                b')' if !quoted => {
                    depth -= 1;
                    if depth == 0 {
                        end = i;
                        break;
                    }
                }
                _ => {}
            }
            i += 1;
        }
        found.push(
            code[begin..=end]
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" "),
        );
        at = end + 1;
    }
    found
}

/// **The functions of one test file that are not tests**, `(name, body)`. A
/// function ends at the first line that is a lone closing brace at its own
/// indentation.
fn helpers_of(file: &str) -> Vec<(String, String)> {
    let lines: Vec<&str> = file.lines().collect();
    let mut found = Vec::new();
    for (at, line) in lines.iter().enumerate() {
        let trimmed = line.trim_start();
        let Some(rest) = trimmed
            .strip_prefix("async fn ")
            .or_else(|| trimmed.strip_prefix("fn "))
            .or_else(|| trimmed.strip_prefix("pub fn "))
            .or_else(|| trimmed.strip_prefix("pub async fn "))
        else {
            continue;
        };
        let attributed = lines[..at]
            .iter()
            .rev()
            .take_while(|above| above.trim_start().starts_with("#["))
            .any(|above| {
                above.trim_start().starts_with("#[test]")
                    || above.trim_start().starts_with("#[tokio::test")
            });
        let Some(name) = rest.split(['(', '<']).next().map(str::trim) else {
            continue;
        };
        if attributed || name.is_empty() {
            continue;
        }
        let indent = &line[..line.len() - trimmed.len()];
        let closing = format!("{indent}}}");
        let to = lines[at..]
            .iter()
            .position(|l| *l == closing)
            .map_or(lines.len(), |n| at + n + 1);
        found.push((name.to_string(), lines[at..to].join("\n")));
    }
    found
}

/// **The calls in a body that reach a helper of the same file**, as the text of
/// the call, in order and each once.
fn calls_of(body: &str, helpers: &[(String, String)]) -> Vec<(String, usize)> {
    let bytes = body.as_bytes();
    let mut found: Vec<(String, usize)> = Vec::new();
    for (index, (name, _)) in helpers.iter().enumerate() {
        let mut from = 0;
        while let Some(n) = body[from..].find(name.as_str()) {
            let begin = from + n;
            let end_of_name = begin + name.len();
            let before = body[..begin].chars().next_back();
            let qualified = helpers.iter().any(|(other, _)| {
                other.len() > name.len()
                    && other.contains("::")
                    && body[..end_of_name].ends_with(other)
            });
            let named = !before.is_some_and(|c| c.is_alphanumeric() || c == '_')
                && !qualified
                && bytes.get(end_of_name) == Some(&b'(');
            from = end_of_name;
            if !named {
                continue;
            }
            let (mut depth, mut end, mut quoted) = (0usize, end_of_name, false);
            let mut i = end_of_name;
            while i < bytes.len() {
                match bytes[i] {
                    b'\\' if quoted => i += 1,
                    b'"' => quoted = !quoted,
                    b'(' if !quoted => depth += 1,
                    b')' if !quoted => {
                        depth -= 1;
                        if depth == 0 {
                            end = i;
                            break;
                        }
                    }
                    _ => {}
                }
                i += 1;
            }
            let call = body[begin..=end]
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            if !found.iter().any(|(seen, _)| *seen == call) {
                found.push((call, index));
            }
        }
    }
    found
}

/// **The assertions a test body reaches through its local and shared helpers**, each
/// as `call => assertions`, the helpers' own helpers included. Taking an
/// assertion out of a helper changes the row of every test that calls it.
pub fn assertions_through_helpers(body: &str, file: &str) -> Vec<String> {
    let shared = helpers_of(include_str!("room_harness.rs"));
    let mut shared_names = shared.clone();
    shared_names.extend(shared.iter().map(|(name, body)| {
        (
            format!("jojobot_exercise::room_harness::{name}"),
            body.clone(),
        )
    }));
    let mut helpers = helpers_of(file);
    let local_count = helpers.len();
    for import in file.split("use jojobot_exercise::room_harness::").skip(1) {
        let Some((names, _)) = import.split_once(';') else {
            continue;
        };
        for binding in names
            .trim()
            .trim_start_matches('{')
            .trim_end_matches('}')
            .split(',')
        {
            let words: Vec<_> = binding.split_whitespace().collect();
            let (name, alias) = match words.as_slice() {
                [name] => (*name, *name),
                [name, "as", alias] => (*name, *alias),
                _ => continue,
            };
            if let Some((_, body)) = shared.iter().find(|(held, _)| held == name) {
                helpers.push((alias.to_string(), body.clone()));
            }
        }
    }
    for (name, body) in &shared {
        helpers.push((
            format!("jojobot_exercise::room_harness::{name}"),
            body.clone(),
        ));
        if !helpers.iter().any(|(held, _)| held == name) {
            helpers.push((name.clone(), body.clone()));
        }
    }
    let mut found = Vec::new();
    let mut pending = vec![(body.to_string(), false)];
    let mut seen = Vec::new();
    while let Some((text, in_shared)) = pending.pop() {
        let namespace = if in_shared { &shared_names } else { &helpers };
        for (call, index) in calls_of(&text, namespace) {
            let helper_body = &namespace[index].1;
            if seen.contains(&(in_shared, call.clone())) {
                continue;
            }
            seen.push((in_shared, call.clone()));
            let held = assertions_of(helper_body);
            if !held.is_empty() {
                found.push(format!("{call} => {}", held.join("; ")));
            }
            // The signature line names the helper and is not a call.
            let inside = helper_body.split_once('\n').map_or("", |(_, rest)| rest);
            // Imported bodies keep their defining module's bindings.
            let defined_in_shared = in_shared || index >= local_count;
            pending.push((inside.to_string(), defined_in_shared));
        }
    }
    found
}

/// **Every integration test of this crate**, with the claim in the comment above
/// it, the text of its body and of its file: `(file, function, claim, body, text)`.
fn cases() -> Vec<(String, String, String, String, String)> {
    let mut found = Vec::new();
    for (file, text) in test_sources() {
        let lines: Vec<&str> = text.lines().collect();
        for (at, line) in lines.iter().enumerate() {
            let attribute = line.trim_start();
            if !(attribute.starts_with("#[test]") || attribute.starts_with("#[tokio::test")) {
                continue;
            }
            let Some((from, name)) = lines[at + 1..].iter().enumerate().find_map(|(n, next)| {
                let next = next.trim_start();
                let rest = next
                    .strip_prefix("async fn ")
                    .or_else(|| next.strip_prefix("fn "))?;
                Some((at + 1 + n, rest.split('(').next()?.trim().to_string()))
            }) else {
                continue;
            };
            // A test at the top of a file ends at the first closing brace in
            // the first column.
            let to = lines[from..]
                .iter()
                .position(|line| *line == "}")
                .map_or(lines.len(), |n| from + n + 1);
            let body = lines[from..to].join("\n");
            let mut claim: Vec<&str> = Vec::new();
            for above in lines[..at].iter().rev() {
                let above = above.trim_start();
                if let Some(doc) = above
                    .strip_prefix("///")
                    .or_else(|| above.strip_prefix("//"))
                {
                    claim.push(doc.trim());
                } else if above.starts_with("#[") {
                    continue;
                } else {
                    break;
                }
            }
            claim.reverse();
            found.push((file.clone(), name, claim.join(" "), body, text.clone()));
        }
    }
    found
}

/// The room constants a test body names, `NAME_ROOM`, in order and each once.
fn room_constants(body: &str) -> String {
    let mut found: Vec<&str> = Vec::new();
    for word in body.split(|c: char| !(c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')) {
        if word.ends_with("_ROOM") && word.len() > "_ROOM".len() && !found.contains(&word) {
            found.push(word);
        }
    }
    found.join(", ")
}

/// **The ledger, whole**: the header, one row per lock of every shipped room in
/// the order the rooms are shipped, then one row per integration test.
pub fn render() -> String {
    let mut out = String::from(HEADER);
    out.push('\n');
    let sources = test_sources();
    for room in expectations::shipped_rooms() {
        let runners = runners_of(room, &sources);
        for lock in lock::locks_of(room) {
            let asks = match &lock.asks {
                Asks::Query { verb, args } => format!("{verb} {args}"),
                Asks::Check(name) => format!("check {name}"),
            };
            let also = lock
                .also
                .iter()
                .map(|(verb, args)| format!("{verb} {args}"))
                .collect::<Vec<_>>()
                .join(" | ");
            let phase = lock.phase_key.clone().unwrap_or_default();
            // **The history is the one the window reads**: a live check asks the
            // room as the run left it, the other two read a stored boundary.
            let history = match (lock.when, phase.is_empty()) {
                (When::Live, _) | (_, true) => format!("playbook {room}, to the end of the room"),
                (_, false) => format!("playbook {room}, through {phase}"),
            };
            let proof = match NEGATIVE_CONTROLS
                .iter()
                .find(|c| c.room == room && c.lock == lock.name)
            {
                Some(control) => format!("{}::{}", control.file, control.function),
                None if PENDING
                    .iter()
                    .any(|p| p.room == room && p.lock == lock.name) =>
                {
                    "pending".to_string()
                }
                None => "unnamed".to_string(),
            };
            let row = [
                "lock".to_string(),
                room.to_string(),
                lock.name.clone(),
                phase,
                window(lock.when).to_string(),
                asks,
                also,
                oracle(&lock.expects),
                lock.unkept.clone().unwrap_or_default(),
                lock.say.clone(),
                history,
                format!("lock of {room}, run by {runners}"),
                proof,
                String::new(),
            ];
            out.push_str(&row.map(|cell| one_line(&cell)).join("\t"));
            out.push('\n');
        }
    }
    for (file, name, claim, body, text) in cases() {
        let mut held = assertions_of(&body);
        held.extend(assertions_through_helpers(&body, &text));
        let oracle = if held.is_empty() {
            "no assertion macro".to_string()
        } else {
            held.join("; ")
        };
        let rooms = room_constants(&body);
        let history = if rooms.is_empty() {
            "the test builds its own input".to_string()
        } else {
            format!("playbook of {rooms}")
        };
        let row = [
            "case".to_string(),
            String::new(),
            format!("{file}::{name}"),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            oracle,
            String::new(),
            claim,
            history,
            file,
            "the test itself".to_string(),
            String::new(),
        ];
        out.push_str(&row.map(|cell| one_line(&cell)).join("\t"));
        out.push('\n');
    }
    out
}

/// How many integration tests the test sources hold, counted apart from
/// [`cases`] so a case the reader above misses is found.
pub fn counted_cases() -> usize {
    test_sources()
        .iter()
        .flat_map(|(_, text)| text.lines())
        .filter(|line| {
            let line = line.trim_start();
            line.starts_with("#[test]") || line.starts_with("#[tokio::test")
        })
        .count()
}
