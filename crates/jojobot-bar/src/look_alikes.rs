//! **A new struct that looks like one already there is refused.** Two structs
//! look alike when they share at least four field names, and at least half the
//! fields of the smaller one. `look-alike-structs.txt` names the pairs that may
//! stand, one pair to a line, and a line whose pair is gone is refused too. The
//! check reads product source alone: no test code and no tool crate. A variant
//! of an enum with named fields is read as a struct, `Enum::Variant`. It is a
//! phase of `bar check` and `bar report`.

use std::collections::{BTreeMap, BTreeSet};
use std::process::{Command, ExitCode};

use syn::visit::{self, Visit};

use crate::{Summary, size};

/// The pairs that may stand. Each line is `reason: One + Other`.
pub const LIST_FILE: &str = "look-alike-structs.txt";

/// Why a pair may stand: it stood when the check began, or it is one of the
/// five reasons for a second type: the switches of a call, an answer that means
/// something else, an old saved form, a planned replacement of the first type,
/// two things that share field names and nothing else.
const REASONS: [&str; 6] = [
    "held",
    "switches",
    "answer",
    "saved",
    "replaced",
    "unrelated",
];

/// Crates that are no part of the product.
const TOOL_CRATES: [&str; 3] = ["jojobot-bar", "jojobot-exercise", "jojobot-roster"];

const SHARED_AT_LEAST: usize = 4;

struct Struct {
    path: String,
    name: String,
    fields: BTreeSet<String>,
}

/// What one file declares: its structs, and the path prefixes of the modules it
/// declares for tests alone.
struct Reader<'a> {
    path: &'a str,
    structs: Vec<Struct>,
    test_modules: Vec<String>,
}

/// Whether an attribute list holds a test function, or a `cfg` that only a test
/// build or the `testing` feature satisfies.
fn for_tests(attributes: &[syn::Attribute]) -> bool {
    attributes.iter().any(|attribute| {
        let path = attribute.path();
        if path
            .segments
            .last()
            .is_some_and(|last| last.ident == "test")
        {
            return true;
        }
        if !path.is_ident("cfg") {
            return false;
        }
        let Ok(list) = attribute.meta.require_list() else {
            return false;
        };
        let condition: String = list
            .tokens
            .to_string()
            .split_whitespace()
            .collect::<String>();
        ["test", "any(test", "all(test", "feature=\"testing\""]
            .iter()
            .any(|start| condition.starts_with(start))
    })
}

impl<'ast> Visit<'ast> for Reader<'_> {
    fn visit_item_mod(&mut self, module: &'ast syn::ItemMod) {
        if !for_tests(&module.attrs) {
            visit::visit_item_mod(self, module);
        } else if module.content.is_none() {
            let (folder, file) = self.path.rsplit_once('/').unwrap_or(("", self.path));
            let folder = match file {
                "lib.rs" | "main.rs" | "mod.rs" => folder.to_string(),
                _ => format!("{folder}/{}", file.trim_end_matches(".rs")),
            };
            self.test_modules.push(format!("{folder}/{}", module.ident));
        }
    }

    fn visit_item_fn(&mut self, function: &'ast syn::ItemFn) {
        if !for_tests(&function.attrs) {
            visit::visit_item_fn(self, function);
        }
    }

    fn visit_item_impl(&mut self, block: &'ast syn::ItemImpl) {
        if !for_tests(&block.attrs) {
            visit::visit_item_impl(self, block);
        }
    }

    fn visit_item_struct(&mut self, item: &'ast syn::ItemStruct) {
        if for_tests(&item.attrs) {
            return;
        }
        self.hold(item.ident.to_string(), &item.fields);
    }

    fn visit_item_enum(&mut self, item: &'ast syn::ItemEnum) {
        if for_tests(&item.attrs) {
            return;
        }
        for variant in &item.variants {
            if !for_tests(&variant.attrs) {
                let name = format!("{}::{}", item.ident, variant.ident);
                self.hold(name, &variant.fields);
            }
        }
    }
}

impl Reader<'_> {
    /// Keep a struct or a variant that names its fields.
    fn hold(&mut self, name: String, fields: &syn::Fields) {
        let syn::Fields::Named(named) = fields else {
            return;
        };
        let fields = named
            .named
            .iter()
            .filter_map(|field| field.ident.as_ref())
            .map(|field| field.to_string().trim_start_matches("r#").to_string())
            .collect();
        self.structs.push(Struct {
            path: self.path.to_string(),
            name,
            fields,
        });
    }
}

/// Whether the path names a product source file.
fn is_product(path: &str) -> bool {
    let mut parts = path.split('/');
    parts.next() == Some("crates")
        && parts
            .next()
            .is_some_and(|name| !TOOL_CRATES.contains(&name))
        && parts.next() == Some("src")
        && path.ends_with(".rs")
        && !path.ends_with("/testing.rs")
        && size::kind_of(path) == size::Kind::Source
}

/// Every struct with named fields in the product source of this tree.
fn structs() -> Result<Vec<Struct>, String> {
    let listed = Command::new("git")
        .args(["ls-files", "-z", "--", "crates"])
        .output()
        .map_err(|error| format!("git ls-files did not run: {error}"))?;
    if !listed.status.success() {
        return Err("git ls-files failed".to_string());
    }
    let mut found = Vec::new();
    let mut test_modules = Vec::new();
    for path in String::from_utf8_lossy(&listed.stdout).split('\0') {
        if !is_product(path) {
            continue;
        }
        let text = std::fs::read_to_string(path).map_err(|error| format!("{path}: {error}"))?;
        let file = syn::parse_file(&text).map_err(|error| format!("{path}: {error}"))?;
        let mut reader = Reader {
            path,
            structs: Vec::new(),
            test_modules: Vec::new(),
        };
        reader.visit_file(&file);
        found.append(&mut reader.structs);
        test_modules.append(&mut reader.test_modules);
    }
    found.retain(|held| {
        !test_modules.iter().any(|module| {
            held.path
                .strip_prefix(module.as_str())
                .is_some_and(|rest| rest == ".rs" || rest.starts_with('/'))
        })
    });
    Ok(found)
}

/// The look-alike pairs, keyed by the two names in order.
fn pairs(structs: &[Struct]) -> BTreeMap<String, Vec<(&Struct, &Struct)>> {
    let mut found: BTreeMap<String, Vec<(&Struct, &Struct)>> = BTreeMap::new();
    for (at, one) in structs.iter().enumerate() {
        for other in &structs[at + 1..] {
            let shared = one.fields.intersection(&other.fields).count();
            let smaller = one.fields.len().min(other.fields.len());
            if shared >= SHARED_AT_LEAST && shared * 2 >= smaller {
                let (one, other) = if one.name <= other.name {
                    (one, other)
                } else {
                    (other, one)
                };
                found
                    .entry(format!("{} + {}", one.name, other.name))
                    .or_default()
                    .push((one, other));
            }
        }
    }
    found
}

/// How many lines the list holds for each pair.
fn listed(text: &str) -> Result<BTreeMap<String, usize>, String> {
    let mut held = BTreeMap::new();
    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let pair = line
            .split_once(": ")
            .filter(|(reason, _)| REASONS.contains(reason))
            .map(|(_, pair)| pair.trim().to_string())
            .ok_or_else(|| {
                format!(
                    "{LIST_FILE}: '{line}' does not start with a reason: {}",
                    REASONS.join(", ")
                )
            })?;
        *held.entry(pair).or_default() += 1;
    }
    Ok(held)
}

/// What a git command prints, or `None` when it fails.
fn git(args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The `held` lines of the list that the list at the base commit does not hold.
/// A base with no list is the start of the check, and refuses none.
fn held_anew(text: &str) -> Vec<String> {
    let size::Base::Known { rev, .. } = size::read_base() else {
        return Vec::new();
    };
    let Some(before) = git(&["show", &format!("{rev}:{LIST_FILE}")]) else {
        return Vec::new();
    };
    let held = |line: &&str| line.starts_with("held: ");
    let mut before: Vec<&str> = before.lines().map(str::trim).filter(held).collect();
    let mut anew = Vec::new();
    for line in text.lines().map(str::trim).filter(held) {
        match before.iter().position(|old| *old == line) {
            Some(at) => {
                before.swap_remove(at);
            }
            None => anew.push(line.to_string()),
        }
    }
    anew
}

/// What the check found: what to print, and whether it passes.
fn check() -> Result<(Vec<String>, bool), String> {
    // Below the root git lists nothing under `crates`, which would pass.
    if git(&["rev-parse", "--show-prefix"]).is_some_and(|prefix| !prefix.trim().is_empty()) {
        return Err("run it at the root of the repository".to_string());
    }
    let text = match std::fs::read_to_string(LIST_FILE) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(format!("{LIST_FILE}: {error}")),
    };
    let mut held = listed(&text)?;
    let structs = structs()?;
    let found = pairs(&structs);
    let mut said = Vec::new();
    let mut added = false;
    let mut gone = false;
    for (pair, standing) in &found {
        let lines = held.remove(pair).unwrap_or(0);
        if standing.len() > lines {
            added = true;
            said.push(format!(
                "new: {pair}: {} pair(s) stand and {LIST_FILE} holds {lines}",
                standing.len()
            ));
            for (one, other) in standing {
                let shared: Vec<&str> = one
                    .fields
                    .intersection(&other.fields)
                    .map(String::as_str)
                    .collect();
                said.push(format!(
                    "  {} in {} and {} in {} share {}",
                    one.name,
                    one.path,
                    other.name,
                    other.path,
                    shared.join(", ")
                ));
            }
        } else if standing.len() < lines {
            gone = true;
            said.push(format!(
                "gone: {pair}: {LIST_FILE} holds {lines} and {} stand: remove a line",
                standing.len()
            ));
        }
    }
    for (pair, lines) in held {
        gone = true;
        said.push(format!(
            "gone: {pair}: {LIST_FILE} holds {lines} and none stands: remove the line"
        ));
    }
    let anew = held_anew(&text);
    for line in &anew {
        said.push(format!(
            "new: {line}: `held` marks a pair of the first list alone: name the reason"
        ));
    }
    if added || !anew.is_empty() {
        said.push(format!(
            "Use the type that is there. A second type needs one of five reasons: add the \
             line `switches: One + Other`, `answer: One + Other`, `saved: One + Other`, \
             `replaced: One + Other` or `unrelated: One + Other` to {LIST_FILE}."
        ));
    }
    let green = !added && !gone && anew.is_empty();
    let total: usize = found.values().map(Vec::len).sum();
    said.push(format!(
        "look-alikes: {} — {} structs, {total} pairs",
        if green { "ok" } else { "FAILED" },
        structs.len()
    ));
    Ok((said, green))
}

/// The phase of `bar check` and `bar report`. It fails the verdict and skips
/// none of the phases after it.
pub fn phase(summary: &mut Summary) {
    let (mut said, green) = match check() {
        Ok(found) => found,
        Err(why) => {
            summary.phase_failed("look-alikes", &why);
            return;
        }
    };
    // The last line is the verdict with its counts; the summary names the phase.
    let counts = said.pop().unwrap_or_default();
    let counts = counts.split_once(" — ").map_or("", |(_, counts)| counts);
    if green {
        summary.phase_ok("look-alikes", counts);
    } else {
        summary.phase_failed("look-alikes", counts);
        for line in said {
            summary.note(&format!("  {line}"));
        }
    }
}

pub fn run(args: &[String]) -> std::io::Result<ExitCode> {
    if !args.is_empty() {
        eprintln!("usage: bar look-alikes");
        return Ok(ExitCode::from(2));
    }
    Ok(match check() {
        Ok((said, green)) => {
            for line in said {
                println!("{line}");
            }
            if green {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Err(why) => {
            println!("look-alikes: FAILED — {why}");
            ExitCode::FAILURE
        }
    })
}
