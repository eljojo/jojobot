//! Source inventory and scanner checks used by surface-wide contracts.

use crate::*;

/// Every shipped `.rs` file in this crate, named, with its test half cut off.
///
/// The constraints below are about what SHIPS, and the way they are asserted
/// is by counting occurrences in the source — so what counts as "the source"
/// is load-bearing. This must count every shipped file, not just `lib.rs`:
/// counting one file only would silently stop covering new ones, letting the
/// test pass while watching a fraction of the crate.
///
/// Two halves are cut, and they are cut differently.
///
/// * A file's own `#[cfg(test)]` module: everything from the first one on is
///   scaffolding, and the tests below deliberately construct the things the
///   constraints forbid.
/// * **A file that is test-only IN ITS ENTIRETY.** `mailbox/testing.rs` carries
///   no marker of its own — the gate is the `#[cfg(test)] mod testing;` on its
///   PARENT — so nothing inside it says it is not shipped code. Those are found
///   by reading the declarations that gate them, never by a list somebody has to
///   remember to update: a list is how this goes stale, and going stale here is
///   invisible. A gated file's own children are gated with it, as the build
///   gates them, though each is declared with a plain `mod NAME;`.
pub(crate) fn shipped_files() -> Vec<(String, String)> {
    shipped_files_of(std::path::Path::new(env!("CARGO_MANIFEST_DIR")))
}

/// [`shipped_files`] of the crate at `root`.
fn shipped_files_of(root: &std::path::Path) -> Vec<(String, String)> {
    fn walk(
        root: &std::path::Path,
        dir: &std::path::Path,
        gated: &mut Vec<std::path::PathBuf>,
        out: &mut Vec<(String, String)>,
    ) {
        let mut entries: Vec<std::path::PathBuf> = std::fs::read_dir(dir)
            .expect("the crate's own src is readable")
            .map(|e| e.expect("a directory entry").path())
            .collect();
        // **Files before directories, and it is not cosmetic.** A parent module
        // living beside its directory (`mailbox.rs` next to `mailbox/`) is what
        // declares which of its children are test-only, so it has to be read
        // before they are walked or its gates are learned too late to apply.
        entries.sort_by_key(|p| (p.is_dir(), p.clone()));
        for path in entries {
            if path.is_dir() {
                walk(root, &path, gated, out);
                continue;
            }
            if path.extension().is_none_or(|e| e != "rs") {
                continue;
            }
            let text = std::fs::read_to_string(&path).expect("a source file is readable");
            let here = path.parent().expect("a file has a parent");
            let stem = path.file_stem().expect("a .rs file has a stem");
            gated.extend(test_only_children(here, &text));
            gated.extend(test_only_children(&here.join(stem), &text));
            if gated.contains(&path) {
                // A gated module's own `mod NAME;` children are compiled only for
                // tests too, whether or not they carry a gate of their own.
                gated.extend(declared_children(&here.join(stem), &text));
                continue;
            }
            out.push((
                path.strip_prefix(root)
                    .unwrap_or(&path)
                    .display()
                    .to_string(),
                shipped_half(&text),
            ));
        }
    }

    /// The files this one's `#[cfg(test)]` or `testing`-feature `mod NAME;` declarations gate, in both
    /// spellings Rust resolves a module to.
    fn test_only_children(dir: &std::path::Path, text: &str) -> Vec<std::path::PathBuf> {
        let mut gated = Vec::new();
        let mut lines = text.lines().peekable();
        while let Some(line) = lines.next() {
            let gate = line.trim_start();
            if !(gate.starts_with("#[cfg(test)]")
                || gate.starts_with("#[cfg(any(test, feature = \"testing\"))]"))
            {
                continue;
            }
            let Some(name) = lines.peek().and_then(|next| {
                next.trim()
                    .strip_suffix(';')
                    .and_then(|d| d.rsplit_once("mod "))
                    .map(|(_, name)| name.to_string())
            }) else {
                continue;
            };
            gated.push(dir.join(format!("{name}.rs")));
            gated.push(dir.join(&name).join("mod.rs"));
        }
        gated
    }

    /// The files every `mod NAME;` declaration in this one names, gated or not, in
    /// both spellings Rust resolves a module to.
    fn declared_children(dir: &std::path::Path, text: &str) -> Vec<std::path::PathBuf> {
        text.lines()
            .filter_map(|line| {
                line.trim()
                    .strip_suffix(';')
                    .and_then(|d| d.rsplit_once("mod "))
                    .map(|(_, name)| name.to_string())
            })
            .flat_map(|name| {
                [
                    dir.join(format!("{name}.rs")),
                    dir.join(&name).join("mod.rs"),
                ]
            })
            .collect()
    }

    let mut files = Vec::new();
    walk(root, &root.join("src"), &mut Vec::new(), &mut files);
    assert!(
        !files.is_empty(),
        "the walk found no shipped source at all, which is a broken test rather than a clean crate"
    );
    files
}

/// A file's shipped half: the file with its test items taken out.
///
/// **It SKIPS a test item rather than cutting the file at one, and the
/// difference was 253 lines of `memory/search.rs`** — measured, not estimated:
/// that file went from 279 shipped lines to 532, and the sweeps built on this
/// walker gained six sentences they had never read. `#[cfg(test)]` wears three
/// meanings here and only one of them is a wall:
///
/// * `#[cfg(test)] mod tests {` opens scaffolding — skipped, with the module.
/// * `#[cfg(test)] fn helper()` is scaffolding in the MIDDLE of a file, with
///   shipped code after it. Cutting there took the rest of the file with it.
/// * `#[cfg(test)] mod surface;` merely gates a child file and can sit at the
///   very top, above everything a scan exists to count. It is kept: the walk
///   excludes the file it gates, and cutting at it once reduced `lib.rs` to its
///   imports.
///
/// **An item ends at the line that closes it at its own indentation**, which is
/// a fact about formatted Rust rather than a guess: `cargo fmt --check` is part
/// of this repository's bar, so an item that closed anywhere else would fail
/// the build before it reached here. A braceless item — `#[cfg(test)] use x;` —
/// ends at its own line.
fn shipped_half(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let mut kept: Vec<&str> = Vec::new();
    let mut at = 0;
    while at < lines.len() {
        let line = lines[at];
        if !line.trim_start().starts_with("#[cfg(test)]") {
            kept.push(line);
            at += 1;
            continue;
        }
        let Some(item) = lines.get(at + 1) else {
            break;
        };
        // The child-file gate, kept: what it gates is dropped by the walk, and
        // the code around it ships.
        if item.trim().ends_with(';') && item.trim().contains("mod ") {
            kept.push(line);
            at += 1;
            continue;
        }
        // A use tree ends at a semicolon, including wrapped and nested groups.
        if ["use ", "pub use ", "pub(crate) use "]
            .iter()
            .any(|prefix| item.trim_start().starts_with(prefix))
        {
            at += 1;
            while at < lines.len() {
                let ended = lines[at].trim_end().ends_with(';');
                at += 1;
                if ended {
                    break;
                }
            }
            continue;
        }
        // Other one-line declarations have no body to skip.
        if item.trim_end().ends_with(';') || !item.contains('{') {
            at += 2;
            continue;
        }
        let indent = &line[..line.len() - line.trim_start().len()];
        let closes = format!("{indent}}}");
        at += 1;
        while at < lines.len() && lines[at] != closes {
            at += 1;
        }
        at += 1;
    }
    kept.join("\n")
}

/// **The walker reads to the end of a file, past a test item and out the other
/// side.**
///
/// A walker that CUT a file at the first `#[cfg(test)]` — counting an
/// attribute on a plain function as one — reads `memory/search.rs` to line 280
/// of 1767, and every sweep built on it is blind past that point. **Nothing is
/// wrong with those sweeps; they read a fraction of the crate and say so
/// nowhere.**
///
/// **The fixture is the shape that caused it**: a test-annotated function in
/// the middle of a file with shipped code after it. Both ends are asserted —
/// the prose past the test item is IN and the prose inside it is OUT — because
/// a walker returning the whole file, scaffolding included, would pass the
/// first half alone.
#[test]
fn the_walker_reads_past_a_test_item_and_not_into_one() {
    let source = concat!(
        "const A: &str = \"a sentence in the head of the file\";\n",
        "\n",
        "#[cfg(test)]\n",
        "fn helper() -> &'static str {\n",
        "    \"a sentence only the tests see\"\n",
        "}\n",
        "\n",
        "const B: &str = \"a sentence past the test helper\";\n",
        "\n",
        "#[cfg(test)]\n",
        "mod tests {\n",
        "    const C: &str = \"a sentence inside the test module\";\n",
        "}\n",
        "\n",
        "const D: &str = \"the far end of the file\";\n",
    );

    let shipped = shipped_half(source);

    assert!(
        shipped.contains("in the head of the file"),
        "the head of the file is shipped code: {shipped}"
    );
    assert!(
        shipped.contains("past the test helper"),
        "…and so is everything after a test item, which is the whole defect: {shipped}"
    );
    assert!(
        shipped.contains("the far end of the file"),
        "…including the far end, past an inline test module: {shipped}"
    );
    assert!(
        !shipped.contains("only the tests see"),
        "a test-annotated function is scaffolding and must not be counted: {shipped}"
    );
    assert!(
        !shipped.contains("inside the test module"),
        "…and neither is an inline test module: {shipped}"
    );
}

/// The same shipped source, as one text, for the checks that count occurrences
/// across the crate rather than asking which file carried one.
pub(crate) fn shipped_source() -> String {
    shipped_files()
        .into_iter()
        .map(|(_, text)| text)
        .collect::<Vec<String>>()
        .concat()
}

/// **Every sentence this crate and the domain compile in**, with the file and
/// line that carries it. The domain words a refusal beside the rule that refuses.
///
/// **The second corpus, and it exists because the first cannot reach a
/// refusal.** The router half gathered what a caller reads BEFORE a call
/// — descriptions, schemas, the essay, the instructions — plus one module's
/// answer notes. The prose a caller reads AFTER a call is built where the
/// refusal is decided: some of it by a pure function of an error value, some
/// of it as a `format!` inside an async handler that only a rigged store
/// reaches. A gatherer that called the reachable ones would be a list of call
/// sites, and a list of call sites goes stale the moment somebody writes the
/// next refusal.
///
/// **So this reads the source instead, and takes every literal.** A sentence
/// jojobot compiles in is one it can serve; nothing in the source says which
/// ones do. That is deliberately wider than "agent-facing" — an `expect`
/// message is in here too — and the rule swept over it is the one worth
/// holding everywhere: the vocabulary. Holding an internal message to the
/// same words costs a word, and the alternative is a corpus that stops at
/// whichever sites somebody remembered.
pub(crate) fn shipped_prose() -> Vec<(String, String)> {
    let mut found = Vec::new();
    let domain = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).with_file_name("jojobot-domain");
    let domain = (shipped_files_of(&domain).into_iter())
        .map(|(file, text)| (format!("jojobot-domain/{file}"), text));
    for (file, text) in shipped_files().into_iter().chain(domain) {
        for (line, literal) in string_literals(&text) {
            // Prose, rather than every literal: a JSON key, a handle and a
            // token are not sentences, and the rules below are about
            // sentences.
            if literal.split_whitespace().count() >= 4 {
                found.push((format!("{file}:{line}"), literal));
            }
        }
    }
    found
}

/// The string literals of one Rust source, each with the line it opens on.
///
/// **Written out rather than approximated by a regular expression**, because
/// three things in this crate's own source defeat the approximation and each
/// of them changes the answer:
///
/// * A comment that quotes a sentence is not a literal. Half the prose in
///   these files sits in doc comments discussing the strings below them, so a
///   scan that counts those reports a sentence at a line nobody ships.
/// * The long descriptions are written as `\` continuations, and Rust drops
///   the newline AND the indentation that follows it. Rejoining them with a
///   space instead splits words that were written whole — `crm-\n card` is
///   how a hyphenated word becomes two, and one of them is a word this file
///   forbids.
/// * The skills and the essay are raw strings. A scanner that does not know
///   `r#"` reads no skill body at all and passes, having looked at nothing.
///
/// Escapes are resolved to what the string holds, not to what it looks like.
fn string_literals(text: &str) -> Vec<(usize, String)> {
    let src: Vec<char> = text.chars().collect();
    let mut found = Vec::new();
    let mut at = 0;
    let mut line = 1;
    while at < src.len() {
        match src[at] {
            '\n' => {
                line += 1;
                at += 1;
            }
            '/' if src.get(at + 1) == Some(&'/') => {
                while at < src.len() && src[at] != '\n' {
                    at += 1;
                }
            }
            '/' if src.get(at + 1) == Some(&'*') => {
                let mut depth = 1;
                at += 2;
                while at < src.len() && depth > 0 {
                    match (src[at], src.get(at + 1)) {
                        ('/', Some('*')) => {
                            depth += 1;
                            at += 2;
                        }
                        ('*', Some('/')) => {
                            depth -= 1;
                            at += 2;
                        }
                        ('\n', _) => {
                            line += 1;
                            at += 1;
                        }
                        _ => at += 1,
                    }
                }
            }
            // A char literal or a lifetime. Only `'x'` and `'\x'` close; a
            // lifetime never does, and reading one as a literal swallows the
            // code after it.
            '\'' => {
                let escaped = src.get(at + 1) == Some(&'\\');
                let closes = src.get(at + if escaped { 3 } else { 2 }) == Some(&'\'');
                at += match (closes, escaped) {
                    (true, true) => 4,
                    (true, false) => 3,
                    (false, _) => 1,
                };
            }
            // A raw string, in any number of hashes. `r#type` is a raw
            // identifier and opens nothing.
            'r' if !src
                .get(at.wrapping_sub(1))
                .is_some_and(|c| c.is_alphanumeric() || *c == '_') =>
            {
                let mut hashes = 0;
                while src.get(at + 1 + hashes) == Some(&'#') {
                    hashes += 1;
                }
                if src.get(at + 1 + hashes) != Some(&'"') {
                    at += 1;
                    continue;
                }
                let opened = line;
                let mut end = at + 2 + hashes;
                while end < src.len() {
                    if src[end] == '"' && (1..=hashes).all(|h| src.get(end + h) == Some(&'#')) {
                        break;
                    }
                    if src[end] == '\n' {
                        line += 1;
                    }
                    end += 1;
                }
                found.push((
                    opened,
                    src[at + 2 + hashes..end.min(src.len())].iter().collect(),
                ));
                at = end + 1 + hashes;
            }
            '"' => {
                let opened = line;
                let mut literal = String::new();
                let mut end = at + 1;
                while end < src.len() && src[end] != '"' {
                    if src[end] != '\\' {
                        if src[end] == '\n' {
                            line += 1;
                        }
                        literal.push(src[end]);
                        end += 1;
                        continue;
                    }
                    match src.get(end + 1) {
                        // The continuation: the newline and every space after
                        // it are not in the string.
                        Some('\n') => {
                            line += 1;
                            end += 2;
                            while src.get(end).is_some_and(|c| c.is_whitespace()) {
                                if src[end] == '\n' {
                                    line += 1;
                                }
                                end += 1;
                            }
                        }
                        Some('n') | Some('t') => {
                            literal.push(' ');
                            end += 2;
                        }
                        Some(escaped) => {
                            literal.push(*escaped);
                            end += 2;
                        }
                        None => end += 1,
                    }
                }
                found.push((opened, literal));
                at = end + 1;
            }
            _ => at += 1,
        }
    }
    found
}

/// **The scanner reads what the compiler reads.**
///
/// Every case here is one this crate's own source contains, and each one
/// changes the answer rather than tidying it: a quoted sentence inside a
/// comment is a line nobody ships, a `\` continuation is where a hyphenated
/// word gets split in two, and a raw string is where every skill body lives.
/// The char literal is the one that does not look like prose at all: `'\"'`
/// is a quote the compiler does not open a string with, and a scanner that
/// misses that reads the CODE after it as a sentence — while a lifetime,
/// which never closes, must not be skipped as though it were a literal.
#[test]
fn the_scanner_reads_the_strings_and_not_the_source_around_them() {
    let source = concat!(
        "// a comment saying \"nothing shipped\"\n",
        "const A: &str = \"a plain shipped sentence\";\n",
        "/* a block\n saying \"nothing shipped\" */\n",
        "fn f<'a>(x: &'a str) -> char { '\\n' }\n",
        "fn g() -> char { '\"' }\n",
        "const B: &str = \"a crm-\\\n    card is one word\";\n",
        "const C: &str = r#\"a raw \"quoted\" body\"#;\n",
        "const D: &str = \"an escaped \\\" quote\";\n",
    );
    assert_eq!(
        string_literals(source),
        vec![
            (2, "a plain shipped sentence".to_string()),
            (7, "a crm-card is one word".to_string()),
            (9, "a raw \"quoted\" body".to_string()),
            (10, "an escaped \" quote".to_string()),
        ],
        "the scanner must read the literals, at the lines that carry them, and nothing else"
    );
}

/// **A file whose sentences went ungathered is the failure this gather
/// exists to end.**
///
/// A scanner that quietly read no raw string, or walked off a file, leaves
/// every sweep below green over a corpus with a hole in it — the same shape
/// as the refusals going unread in the first place, and invisible for the
/// same reason. So the scanner is checked against a SECOND, cruder reading:
/// one line at a time, quotes counted rather than parsed, comments skipped.
///
/// **One direction only, and that is the whole point.** The crude read misses
/// things the real one catches — a sentence written across a `\` continuation
/// is two short fragments to it — so it can never demand prose that is not
/// there. What it CAN do is name a file it can plainly see a sentence in and
/// the scanner returned nothing for, which is the only failure a scanner has.
///
/// It is derived rather than listed: no file is named here, so a file added
/// tomorrow is covered tomorrow.
#[test]
fn no_shipped_file_has_its_sentences_missed() {
    /// The crude reading: quoted runs on one line, outside a comment.
    fn plainly_carries_prose(text: &str) -> bool {
        text.lines()
            .filter(|line| {
                let start = line.trim_start();
                !start.starts_with("//") && !start.starts_with('*')
            })
            .flat_map(|line| line.split('"').skip(1).step_by(2))
            .any(|run| run.split_whitespace().count() >= 4)
    }

    let gathered = shipped_prose();
    assert!(
        !gathered.is_empty(),
        "the gather returned no sentence at all, so every sweep over it reads nothing and passes"
    );
    let plain: Vec<String> = shipped_files()
        .into_iter()
        .filter(|(_, text)| plainly_carries_prose(text))
        .map(|(file, _)| file)
        .collect();
    assert!(
        !plain.is_empty(),
        "the crude read found no prose anywhere, so it demands nothing of the scanner below"
    );
    let missed: Vec<&String> = plain
        .iter()
        .filter(|file| !gathered.iter().any(|(at, _)| at.starts_with(*file)))
        .collect();
    assert!(
        missed.is_empty(),
        "a sentence can be read off these files one line at a time and the scanner gathered \
         none of it, so no check on this text can fail for them: {missed:?}"
    );
}

/// **Every address this build supplies is named by its handle, in the source.**
///
/// The bright-line gate is an allowlist over handle-shaped text — a kind, a
/// colon and a slug — in the workspace sources, and it reports every handle
/// that is not on the fictional roster. An address written as a kind and a
/// bare slug carries no handle anywhere, so the gate finds nothing to compare
/// and the slug reaches the repository unchecked.
///
/// **What changes is the shape the build writes, never the scanner** (rule
/// 45). A handle in the source is a handle the gate already reads, and a
/// scanner taught to guess which bare string is a slug would make the crisp
/// half of that check fuzzy.
///
/// **Asked of every address, never of the records alone.** A record and a
/// paragraph are supplied differently and addressed identically, and the blind
/// spot is the address rather than what sits at it — so a check scoped to one
/// of the two leaves the other open, which is what it did (rule 234).
///
/// **This is one half of the bright line and the roster suite is the other.**
/// This half says a supplied handle is written down;
/// `every_handle_in_the_workspace_is_on_the_fictional_roster` says a written
/// handle is on the roster. An off-roster shipped slug is caught by the pair
/// and by neither alone. The split is forced: this crate is the only one that
/// can see `provisions()`, and the roster suite is in a crate this one depends
/// on.
///
/// **The count is asserted before the loop**, because a build that supplies
/// nothing satisfies the loop without reading anything.
#[test]
fn every_address_the_build_supplies_is_named_by_its_handle_in_the_source() {
    let source = shipped_source();
    let supplied = provisions();
    let handles: Vec<String> = supplied.addresses().map(|at| at.to_string()).collect();

    assert!(
        !handles.is_empty(),
        "this build supplies nothing at all, so the check below reads nothing"
    );
    let unwritten: Vec<&String> = handles
        .iter()
        .filter(|handle| !source.contains(handle.as_str()))
        .collect();
    assert!(
        unwritten.is_empty(),
        "these addresses are written as a kind and a bare slug, so no handle exists for \
         the roster gate to read — name each one by its handle instead:\n{unwritten:?}"
    );
}

/// **No shipped prose in this crate states one of the three windows by hand.**
/// A sentence with the number typed in says the old number the day its constant
/// moves; prose carries a token and [`crate::windows::fill`] puts the number in.
/// A plain comment is not served and is left alone; a doc comment on an argument
/// is, so it counts.
#[test]
fn no_shipped_prose_states_the_lease_the_offer_or_the_code_window_by_hand() {
    let spelled = [
        "45 minutes",
        "45-minute",
        "forty-five minutes",
        "7 days",
        "seven days",
        "10 minutes",
        "ten minutes",
    ];
    let mut by_hand = Vec::new();
    for (file, text) in shipped_files() {
        if file.ends_with("windows.rs") {
            continue;
        }
        for (at, line) in text.lines().enumerate() {
            let code = line.trim_start();
            if code.starts_with("//") && !code.starts_with("///") {
                continue;
            }
            let lowered = line.to_lowercase();
            if spelled.iter().any(|window| lowered.contains(window)) {
                by_hand.push(format!("{file}:{}: {}", at + 1, line.trim()));
            }
        }
    }
    assert!(
        by_hand.is_empty(),
        "prose states a window by hand; use {{{{lease}}}}, {{{{offer}}}} or {{{{code}}}}:\n{}",
        by_hand.join("\n"),
    );
}

// This is the recall source span that exposed the skipped production struct.
#[test]
fn the_walker_keeps_the_struct_after_a_grouped_test_import() {
    let source = "#[cfg(test)]\npub(crate) use descriptions::{CLOSING_FOCUS, VIEW_NARROWING};\n\nuse jojobot_domain::attention;\n\nuse super::*;\nuse crate::memory::{left_out, view_run};\nuse crate::session::{session_declined, session_declined_for};\nuse jojobot_domain::memory::search::{Coverage, HeldField};\nuse jojobot_domain::memory::{entitlement, filter, graph, readiness};\nuse jojobot_domain::text;\n\n/// One key filter of a `recall` — a key, and optionally the value it holds.\n#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]\npub struct KeyFilterArgs {\n    /// The key, exactly as it is spelled where it was written. Matching is\n    /// structural, so nothing has to have declared it.\n    ///\n    /// ⚠️ **Omit it to ask about the VALUE under any key at all** — *is this\n    /// held as a value anywhere*, as opposed to sitting in a claim's prose.\n    /// That is the question when you know what was recorded and not where it\n    /// went. A filter naming neither a key nor a value asks nothing and comes\n    /// back blocked.\n    #[serde(default)]\n    pub(crate) key: Option<String>,\n    /// The value it must hold. **Omit it to ask only that the key is there** —\n    /// a different question, and the one to ask when you want everything that\n    /// records a thing rather than everything that records it one way.\n    #[serde(default)]\n    pub(crate) value: Option<String>,\n    /// **How the value is compared**, and what a key was DECLARED to hold is\n    /// what licenses it. `equals` is the default and needs no declaration.\n    /// `before` and `after` need a type declaring the key a `date`; `less` and\n    /// `greater` need one declaring it a `number`. Asking for an ordering a\n    /// declaration does not license comes back blocked, rather than quietly\n    /// answering the equality question instead.\n    #[serde(default)]\n    pub(crate) compare: Option<String>,\n    /// **What this filter is asked OF**, and it is two different questions.\n    ///\n    /// `thing` is the default: what the object HOLDS — the newest write of the\n    /// key, or the total when the key was declared a counter. *Which friends\n    /// have eaten three or more donuts* is this one, and it finds the friend\n    /// with three separate claims of one as readily as the friend with one\n    /// claim of three.\n    ///\n    /// `record` asks about the occasions instead: an object comes back when a\n    /// single claim of its answers every `record` filter, and it arrives\n    /// carrying the claims that answered. *Which visits cost more than fifty*\n    /// is this one — it is about what happened, not about what anybody holds\n    /// now, and no folding can answer it.\n    ///\n    /// ⚠️ **A key a claim holds as one of its own `fields` is held by no thing.**\n    /// It stays on that claim, so the default `thing` scope never finds it: ask for\n    /// it with `scope: record`. A key sent in `sets` is held by the thing and is\n    /// found by either scope.\n    ///\n    /// ⚠️ **The two scopes combine in one list, and every `record` filter must\n    /// hold on the SAME claim** — they describe a single claim rather than a\n    /// list of separate questions.\n    #[serde(default)]\n    pub(crate) scope: Option<String>,\n}";
    let shipped = shipped_half(source);
    assert!(shipped.contains("pub struct KeyFilterArgs"), "{shipped}");
    assert!(
        shipped.contains("pub(crate) key: Option<String>"),
        "{shipped}"
    );
    assert!(!shipped.contains("use descriptions::{"), "{shipped}");
}

// The import and following declarations are copied from adapters/src/fold.rs.
#[test]
fn teaching_pins_keep_the_source_after_a_multiline_test_import() {
    let source = r#"#[cfg(test)]
use jojobot_domain::memory::{
    Fact, FactAddress, search,
    types::{self, DeclaredType},
};

/// A [`Memory`] whose reads the claims State answers.
///
/// Every write verb forwards to the store underneath, and the State holds it in the
/// same step. Once the fold is filled, every read that reads stored rows is
/// answered from the State. Two reads forward to the layer beneath and read no row at
/// all. Before the first fill, and after a refresh that failed, every read
/// goes to the store.
#[derive(Clone)]
pub struct Folded {
    writer: crate::writer::Writer,
    /// The home the renewals of a role are kept in, which the fold lays over the State.
    home: crate::dolt::lease_note::HeartbeatHome,
    /// **Set once a [`rebuild`](Folded::rebuild) has filled the fold**, and dropped by a
    /// refresh that failed; `None` sends every read to the store. The fold holds no copy
    /// of what the claims State answers: this is the mark that the State is the answer.
    filled: Arc<AtomicBool>,
    /// Set by the first `rebuild`, whether or not its fill succeeded. A fill that
    /// failed, or a refresh that failed, leaves no image, and this is what tells
    /// the next write to fill it again.
    wanted: Arc<AtomicBool>,
    /// **Set while the boot's repair passes write, before the claims import.** The
    /// log holds no State then, so a refresh after such a write reads the store, as
    /// every refresh did.
    before_the_import: Arc<AtomicBool>,
    /// **How many times the image has changed**, bumped under the same lock
    /// that installs the change, so a reader that sees a number sees at least the
    /// state it counts. It is the change signal search reads, answered from memory.
    generation: Arc<AtomicU64>,
    /// **Set when a renewal the heartbeat home holds could not be read into the State**,
    /// so the next fill reads the home again. A fill reads nothing from the store, so
    /// the boot lays the renewals over the State with [`load_leases`](Folded::load_leases)
    /// and only a read that failed asks the fill to.
    leases_stale: Arc<AtomicBool>,
    /// **How reads of roles retry the load of the renewals** while the home is down.
    lease_retry: Arc<LeaseRetry>,
}

/// **How a read of a role retries the lease load**: one reload at a time, and none
/// within the backoff after one failed. A recovery of any kind (a retry, a fill)
/// clears the failure, so a staleness that comes later is tried at once.
struct LeaseRetry {
    one_at_a_time: tokio::sync::Mutex<()>,
    failed_at: std::sync::Mutex<Option<std::time::Instant>>,
    backoff_ms: AtomicU64,
}
"#;
    let shipped = shipped_half(source);
    assert!(shipped.contains("pub struct Folded"), "{shipped}");
    assert!(
        shipped.contains("leases_stale: Arc<AtomicBool>"),
        "{shipped}"
    );
    assert!(shipped.contains("struct LeaseRetry"), "{shipped}");
    assert!(!shipped.contains("Fact, FactAddress, search"), "{shipped}");
    assert!(
        !shipped.contains("types::{self, DeclaredType}"),
        "{shipped}"
    );
}

/// **A module the build compiles only for tests compiles its children only for
/// tests too.** `recall/tests.rs` is gated by `#[cfg(test)] mod tests;` in
/// `recall.rs`, and it declares its own child files with a plain `mod NAME;`.
/// Those children are scaffolding exactly as their parent is, so the scan must
/// not read them as shipped text.
#[test]
fn a_child_of_a_test_only_module_is_not_shipped() {
    let shipped: Vec<String> = shipped_files().into_iter().map(|(path, _)| path).collect();
    let children: Vec<&String> = shipped
        .iter()
        .filter(|path| path.starts_with("src/memory/recall/tests/"))
        .collect();
    assert!(
        children.is_empty(),
        "test-only files read as shipped: {children:?}"
    );
    assert!(
        shipped.iter().any(|path| path == "src/memory/recall.rs"),
        "the gating parent itself still ships"
    );
}
