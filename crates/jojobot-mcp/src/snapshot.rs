//! **Every text a model reads, rendered to files.**
//!
//! A change to a text a model reads changes what the model does, and a review
//! of the code that produced the text does not show the change: the words sit in
//! a string literal, a schema derived from a doc comment, a table of refusals
//! built far from the verb that raises them. This renders them all, and
//! `scripts/served-texts` shows a reviewer what a change does to them.
//!
//! **One file per surface**, in `served-texts/` beside this crate's manifest:
//! `instructions.md`, `tools.md`, `orientation.md`, `skills.md`,
//! `teachings.md`, `refusals.md`. The repository keeps none of them, and `make
//! snapshot` writes them.
//!
//! # Rendered by the production code, and only by it
//!
//! Nothing here is a second copy of a text. Each text is read from the code
//! that serves it: the tool router for the tools, the constant the boot serves
//! for the essay, the skill table for the skills, the functions that answer for
//! the refusals, and a real write for the status refusal. A text this test
//! carried itself could drift from what is served, and the file would then agree
//! with the test and not with the server.
//!
//! # What is covered
//!
//! * the instructions the server sends at connection;
//! * every tool: its description, its argument structure, and the description
//!   of every argument, at every depth;
//! * the orientation essay (its core and each section of the rest), and the
//!   sentences of an anonymous boot and of a named boot of the shipped identity;
//! * every skill: its index line and its body;
//! * the teachings that ride on a write;
//! * every refusal the three error lanes (memory, mailbox, session) raise, one
//!   row per error kind, as the error reads and as the caller is answered;
//! * **the refusal of a status outside the vocabulary, rendered from a live
//!   write** and printed beside the vocabulary the domain holds, so a change to
//!   the statuses a piece of work may carry shows in the file.
//!
//! # What it cannot reach
//!
//! A refusal whose words are written at the verb that raises it, from data it
//! only has at that moment (the stranger gate on a role object, a limit of
//! zero, a body too large to deliver), is built inline and no table lists it.
//! Its words show in these files only if the same words are also in a
//! description or in an error kind's template. So a reworded inline refusal can
//! change what a model reads without changing a file here. Nor does it cover a
//! text built from stored data (a charter somebody wrote, a rule on a bot), or
//! the words a model reads in an answer's own fields. The replay guard and the
//! paid run are what see those.
//!
//! Test-only, and declared by `lib.rs`.

use super::*;
use crate::served::corpus::{Doc, lift_descriptions, rendered, served_text, tools};
use std::path::{Path, PathBuf};

/// The directory the files are written to, beside this crate's manifest.
/// `scripts/served-texts` reads it.
const SNAPSHOT_DIRECTORY: &str = "served-texts";

fn snapshot_directory() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(SNAPSHOT_DIRECTORY)
}

/// **Where two texts first differ**, as a line number and the two lines, so a
/// failure names a place rather than printing two whole files.
fn first_difference(held: &str, now: &str) -> String {
    for (n, (a, b)) in held.lines().zip(now.lines()).enumerate() {
        if a != b {
            return format!("line {}:\n- first: {a}\n- second: {b}", n + 1);
        }
    }
    format!(
        "the files agree for {} lines, then one is longer ({} lines first, {} second)",
        held.lines().count().min(now.lines().count()),
        held.lines().count(),
        now.lines().count()
    )
}

/// **Every text a model reads is written to its file.** The directory holds
/// exactly the files rendered: one left over from a surface that no longer
/// exists is removed.
#[tokio::test]
async fn every_text_a_model_reads_is_written() {
    let now = rendered().await;
    let directory = snapshot_directory();
    std::fs::create_dir_all(&directory).expect("the snapshot directory is writable");
    for stale in held_files(&directory) {
        if !now.iter().any(|(name, _)| *name == stale) {
            std::fs::remove_file(directory.join(&stale)).expect("a stale file goes");
        }
    }
    for (name, text) in &now {
        std::fs::write(directory.join(name), text).expect("the snapshot is writable");
    }
}

/// The names of the files the snapshot directory holds now.
fn held_files(directory: &Path) -> Vec<String> {
    std::fs::read_dir(directory)
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default()
}

/// **The file is the same on every render**: no clock, no path, no drawn id and
/// no iteration order of a hash map reaches it.
#[tokio::test]
async fn the_snapshot_renders_the_same_every_time() {
    let (first, second) = (rendered().await, rendered().await);
    for ((name, a), (_, b)) in first.iter().zip(&second) {
        assert!(
            a == b,
            "{name} is not the same on two renders: {}",
            first_difference(a, b)
        );
    }
}

#[test]
fn compact_schema_lines_preserve_the_router_structure() {
    let mut doc = Doc::new();
    tools(&mut doc);
    for tool in Jojobot::tool_router().list_all() {
        let heading = format!("#### `{}` — structure\n\n", tool.name);
        let block = doc
            .out
            .split_once(&heading)
            .expect("each tool has a structure")
            .1;
        let (language, body) = block.split_once('\n').unwrap();
        assert_eq!(language, "```text", "{}", tool.name);
        let body = body.split_once("\n```\n").unwrap().0;
        let mut restored = serde_json::json!({});
        for line in body.lines() {
            let entry: serde_json::Value = serde_json::from_str(line).unwrap();
            let entry = entry.as_object().unwrap();
            assert_eq!(entry.len(), 1, "one schema path per line");
            let (path, value) = entry.iter().next().unwrap();
            let keys: Vec<_> = path
                .strip_prefix('/')
                .unwrap()
                .split('/')
                .map(|key| key.replace("~1", "/").replace("~0", "~"))
                .collect();
            let (last, parents) = keys.split_last().unwrap();
            let mut node = &mut restored;
            for key in parents {
                node = node
                    .as_object_mut()
                    .unwrap()
                    .entry(key.clone())
                    .or_insert_with(|| serde_json::json!({}));
            }
            assert!(
                node.as_object_mut()
                    .unwrap()
                    .insert(last.clone(), value.clone())
                    .is_none()
            );
        }
        let mut expected = serde_json::to_value(&tool).unwrap();
        expected.as_object_mut().unwrap().remove("description");
        lift_descriptions(&mut expected, "", &mut Vec::new());
        assert_eq!(restored, expected, "{}", tool.name);
        // A schema property is one reviewable line, including its type and default.
        for name in expected["inputSchema"]["properties"]
            .as_object()
            .unwrap()
            .keys()
        {
            let path = format!(
                "/inputSchema/properties/{}",
                name.replace('~', "~0").replace('/', "~1")
            );
            assert_eq!(
                body.lines()
                    .filter(|line| {
                        serde_json::from_str::<serde_json::Value>(line)
                            .unwrap()
                            .get(&path)
                            .is_some()
                    })
                    .count(),
                1,
                "{path}"
            );
        }
    }
}

/// **The most characters of a tool description, or of the server instructions,
/// that reach a model.** Clients cut a description at about this length, so a
/// rule written past it is a rule no model reads. Whatever a call must be told
/// goes before this; detail goes in the argument descriptions, which arrive
/// whole, or in `start_here`.
const READ_IN_FULL: usize = 2_000;

/// **No tool description and no instructions text passes the length clients
/// cut at.** Every text over it is listed with its length, so one failure names
/// all of them rather than the first.
#[test]
fn no_description_passes_the_length_clients_cut_at() {
    let mut over: Vec<(String, usize)> = Jojobot::tool_router()
        .list_all()
        .into_iter()
        .filter_map(|tool| {
            let length = tool.description.as_deref().map_or(0, |d| d.chars().count());
            (length > READ_IN_FULL).then(|| (format!("tool `{}`", tool.name), length))
        })
        .collect();
    let length = instructions().chars().count();
    if length > READ_IN_FULL {
        over.push(("the server instructions".to_string(), length));
    }
    over.sort();
    assert!(
        over.is_empty(),
        "a text passes the {READ_IN_FULL} characters clients read before they cut it. Move its \
         detail into the argument descriptions or start_here, and keep the rules that govern \
         the call in the first {READ_IN_FULL}:\n{}",
        over.iter()
            .map(|(what, length)| format!("{what}: {length} characters"))
            .collect::<Vec<_>>()
            .join("\n")
    );
}

/// **Wherever a writer is told a handle in text becomes a link, the same
/// description says code is literal** (rule 450). A writer who is taught the
/// link and not its exception shows a handle in backticks and finds it resolved,
/// or refused when it names nothing. The verbs are listed, so a verb that loses
/// the link sentence is a failure here rather than a quiet pass.
#[test]
fn every_argument_that_teaches_a_link_in_text_says_code_is_literal() {
    fn descriptions(node: &serde_json::Value, found: &mut Vec<String>) {
        match node {
            serde_json::Value::Object(map) => {
                if let Some(text) = map.get("description").and_then(|d| d.as_str()) {
                    found.push(text.to_string());
                }
                map.values().for_each(|child| descriptions(child, found));
            }
            serde_json::Value::Array(items) => {
                items.iter().for_each(|child| descriptions(child, found))
            }
            _ => {}
        }
    }
    let taught_on = [
        "capture",
        "update_fact",
        "set_charter",
        "journal",
        "amend_journal",
        "wrap_session",
        "post_message",
        "mark_processed",
    ];
    let tools = Jojobot::tool_router().list_all();
    for verb in taught_on {
        let tool = tools
            .iter()
            .find(|tool| tool.name == verb)
            .unwrap_or_else(|| panic!("the surface serves {verb}"));
        let schema = serde_json::to_value(&tool.input_schema).expect("the schema serializes");
        let mut all = Vec::new();
        descriptions(&schema, &mut all);
        let teaching: Vec<&String> = all
            .iter()
            .filter(|text| text.contains("to link to something that already exists"))
            .collect();
        assert!(
            !teaching.is_empty(),
            "{verb} no longer teaches that a handle in text is a link, so this pin has gone \
             blind: {all:?}"
        );
        for text in teaching {
            assert!(
                text.contains("literal"),
                "{verb} teaches the link and not that code is literal: {text}"
            );
        }
    }
}

/// **The Makefile and the script render through this module's case, by its
/// name.** `cargo` passes a name that selects no case, so a rename would break
/// both without a word.
#[test]
fn the_makefile_and_the_script_name_the_case_that_writes_the_files() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for file in ["Makefile", "scripts/served-texts"] {
        let text = std::fs::read_to_string(root.join(file)).expect("a file of the repository");
        assert!(
            text.contains("every_text_a_model_reads_is_written"),
            "{file} does not name the case"
        );
    }
}

/// **Journal and mail keep a missing numbered mention and mark it unresolved
/// on read**, while screened memory writes refuse it. Their argument text
/// must let a caller predict that difference.
#[test]
fn journal_and_mail_descriptions_keep_missing_numbers_unresolved() {
    for (verb, argument) in [
        ("journal", "entry"),
        ("amend_journal", "entry"),
        ("post_message", "body"),
        ("mark_processed", "notes"),
        ("wrap_session", "story"),
    ] {
        let text = served_text(verb, Some(argument)).to_lowercase();
        let numbered: Vec<_> = text
            .split('.')
            .filter(|sentence| sentence.contains("number"))
            .collect();
        assert!(
            !numbered.is_empty() && numbered.iter().all(|sentence| !sentence.contains("refus")),
            "{verb}.{argument} must not promise to refuse a missing number: {text}"
        );
        assert!(
            numbered.iter().any(|sentence| {
                sentence.contains("kept as written") && sentence.contains("unresolved")
            }),
            "{verb}.{argument} must explain how the missing number reads back: {text}"
        );
    }
    let memory = served_text("capture", Some("content")).to_lowercase();
    assert!(
        memory
            .split('.')
            .any(|sentence| sentence.contains("missing number") && sentence.contains("refus")),
        "screened memory writes must still promise the missing-number refusal: {memory}"
    );
}

/// **Every reason the guard asks a caller for a reason on is named in the
/// `override_reason` argument of each verb that screens a name** (rule 498).
/// The list a model reads is the one `needs_a_reason` holds, so a reason added
/// there without a word in the argument leaves a model unable to know the
/// refusal wants one. The match has no wildcard: a new variant stops compiling
/// here until it is placed.
#[test]
fn override_reason_names_every_reason_the_guard_asks_one_for() {
    use jojobot_domain::memory::guard::MatchReason as R;
    let every = [
        R::ExactHandle,
        R::CardNumber,
        R::SelfParent,
        R::SameName,
        R::SameNameOtherKind,
        R::NearSlug,
        R::Contains,
        R::NearName,
        R::HeldNumber(0),
        R::Nickname,
        R::SharedWord,
    ];
    // The word the argument says each reason with. `None` for a reason that
    // keeps the token alone.
    let said_as = |reason: R| match reason {
        R::SameNameOtherKind => Some("another kind"),
        R::Contains => Some("sits inside"),
        R::Nickname => Some("nickname"),
        R::SharedWord => Some("rare words"),
        R::ExactHandle
        | R::CardNumber
        | R::SelfParent
        | R::SameName
        | R::NearSlug
        | R::NearName
        | R::HeldNumber(_) => None,
    };
    let mut asked = 0;
    for reason in every {
        assert_eq!(
            said_as(reason).is_some(),
            reason.needs_a_reason(),
            "{reason:?}: the words and the guard disagree about whether it takes a reason"
        );
        let Some(word) = said_as(reason) else {
            continue;
        };
        asked += 1;
        for verb in ["add_entity", "rename_entity", "update_entity"] {
            let text = served_text(verb, Some("override_reason"));
            assert!(
                text.contains(word),
                "{verb} override_reason does not name {reason:?} (\"{word}\"): {text}"
            );
        }
    }
    assert!(
        asked > 0,
        "no reason asks for a reason, so this pin is blind"
    );
}

/// **`merge_entities` lists the refusal for a thing folded into its own
/// descendant**, beside the other refusals a merge can meet.
#[test]
fn merge_entities_lists_the_refusal_for_a_fold_into_a_descendant() {
    let text = served_text("merge_entities", None);
    assert!(text.contains("descendant"), "{text}");
}

/// **`merge_entities` lists the refusal for a number the merge would lose**,
/// beside the other refusals a merge can meet. The word is the one the list
/// adds, so a description that loses the item fails here.
#[test]
fn merge_entities_lists_the_refusal_for_a_number_the_merge_would_lose() {
    let text = served_text("merge_entities", None);
    assert!(text.contains("lose"), "{text}");
}

/// **`start_here`'s `compacted` says a `skill` or a `section` beside it is
/// refused**, which is what the verb does.
#[test]
fn start_here_compacted_says_it_is_refused_beside_a_skill_or_a_section() {
    let text = served_text("start_here", Some("compacted"));
    for fetch in ["`skill`", "`section`"] {
        assert!(text.contains(fetch), "{fetch} is not named: {text}");
    }
}

/// `(file, the word as written, why it is not a run-on)`. Empty: no served text
/// needs one today.
const RUN_ONS_ALLOWED: [(&str, &str, &str); 0] = [];

/// Every run-on in `text`, as `line N: the word`.
fn run_ons(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    for (number, line) in text.lines().enumerate() {
        // The snapshot puts every served text in a fenced block, so a fence is
        // layout and never a reason to skip what is inside it.
        if line.trim_start().starts_with("```") {
            continue;
        }
        // Inline code spans carry code, not sentences.
        let mut outside = String::new();
        let mut in_span = false;
        for c in line.chars() {
            if c == '`' {
                in_span = !in_span;
                outside.push(' ');
            } else if in_span {
                outside.push(' ');
            } else {
                outside.push(c);
            }
        }
        for word in outside.split_whitespace() {
            if word.contains(['/', ':', '_']) {
                continue;
            }
            let chars: Vec<char> = word.chars().collect();
            let broken = chars.windows(3).any(|w| {
                matches!(w[1], '.' | '!' | '?')
                    && (w[0].is_ascii_lowercase() || matches!(w[0], ')' | ']'))
                    && w[2].is_ascii_uppercase()
            });
            if broken {
                found.push(format!("line {}: {word}", number + 1));
            }
        }
    }
    found
}

/// **No sentence runs into the next.** A full stop, `!` or `?` straight after a
/// lowercase letter or a closing bracket and straight before a capital is two
/// sentences with no space between them: a string written across two source
/// lines without a space at the join. The shape is asserted over the rendered
/// texts a model reads, because that is where the join shows whichever source
/// line wrote it.
///
/// An inline code span is skipped, and so is a word that
/// holds a `/`, a `:` or a `_`, which is a path, a handle or an identifier. A
/// full stop before a capital that is no sentence break needs an entry in
/// [`RUN_ONS_ALLOWED`], with its reason.
#[tokio::test]
async fn no_served_text_runs_one_sentence_into_the_next() {
    let files = rendered().await;
    assert!(
        files.len() >= 6,
        "the scan reached {} files, so it is not reading the served texts",
        files.len()
    );
    let mut violations = Vec::new();
    for (name, text) in &files {
        for run in run_ons(text) {
            let word = run.split_once(": ").map_or("", |(_, word)| word);
            if RUN_ONS_ALLOWED
                .iter()
                .any(|(f, w, _)| f == name && *w == word)
            {
                continue;
            }
            violations.push(format!("{name} {run}"));
        }
    }
    assert!(
        violations.is_empty(),
        "a served text runs one sentence into the next with no space after the full stop:\n{}",
        violations.join("\n")
    );
}

/// The scanner finds the defect it exists for and passes the shapes that are no
/// defect, so a green corpus case means the texts are clean and not that the
/// scanner reads nothing.
#[test]
fn the_run_on_scanner_flags_a_join_and_passes_the_ordinary_shapes() {
    assert_eq!(
        run_ons("one\nwith no box, id or sender.Newest first"),
        ["line 2: sender.Newest"]
    );
    assert_eq!(run_ons("is it done?Next"), ["line 1: done?Next"]);
    assert_eq!(run_ons("(see the note).Then"), ["line 1: note).Then"]);
    // A sentence break, a version, a path, a handle, an identifier, an initialism.
    assert!(
        run_ons("done. Next 9.3.2 crates/jojobot/Foo.rs bot:alpha.Next a_b.C U.S.A").is_empty()
    );
    // A code span; the text inside a fence is read like any other.
    assert!(run_ons("see `done.Next` here").is_empty());
    assert_eq!(run_ons("```text\ndone.Next\n```"), ["line 2: done.Next"]);
}
