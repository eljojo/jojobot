//! **Every text a model reads, in one checked-in file.**
//!
//! A change to a text a model reads changes what the model does, and a review
//! of the code that produced the text does not show the change: the words sit in
//! a string literal, a schema derived from a doc comment, a table of refusals
//! built far from the verb that raises them. This renders them all into
//! `served-texts.md` beside this crate's manifest and fails on any difference,
//! so a commit that changes a served text changes that file in the same commit
//! and the change is read, and accepted, by name.
//!
//! It does not judge whether a change is good. It makes the change visible.
//!
//! **One file per surface**, in `served-texts/` beside this crate's manifest, so
//! two commits that change two surfaces never touch one file: `instructions.md`,
//! `tools.md`, `orientation.md`, `skills.md`, `teachings.md`, `refusals.md`.
//!
//! **To accept a change**, run the test with `SNAPSHOT_UPDATE=1` (`make
//! snapshot` does) and commit the files it rewrote.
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

/// The directory of checked-in files, beside this crate's manifest.
const SNAPSHOT_DIRECTORY: &str = "served-texts";

/// **The variable that rewrites the file instead of comparing with it.**
const UPDATE_VARIABLE: &str = "SNAPSHOT_UPDATE";

fn snapshot_directory() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(SNAPSHOT_DIRECTORY)
}

/// **Where two texts first differ**, as a line number and the two lines, so a
/// failure names a place rather than printing two whole files.
fn first_difference(held: &str, now: &str) -> String {
    for (n, (a, b)) in held.lines().zip(now.lines()).enumerate() {
        if a != b {
            return format!("line {}:\n- checked in: {a}\n- rendered: {b}", n + 1);
        }
    }
    format!(
        "the files agree for {} lines, then one is longer ({} lines checked in, {} rendered)",
        held.lines().count().min(now.lines().count()),
        held.lines().count(),
        now.lines().count()
    )
}

/// **The snapshot holds every text a model reads, and a change to one fails
/// until the snapshot is updated with it.** The directory holds exactly the files
/// rendered: one left over from a surface that no longer exists is a difference
/// too.
#[tokio::test]
async fn every_text_a_model_reads_matches_the_snapshot() {
    let now = rendered().await;
    let directory = snapshot_directory();
    if std::env::var(UPDATE_VARIABLE).is_ok_and(|v| !v.is_empty() && v != "0") {
        std::fs::create_dir_all(&directory).expect("the snapshot directory is writable");
        for stale in held_files(&directory) {
            if !now.iter().any(|(name, _)| *name == stale) {
                std::fs::remove_file(directory.join(&stale)).expect("a stale file goes");
            }
        }
        for (name, text) in &now {
            std::fs::write(directory.join(name), text).expect("the snapshot is writable");
        }
        return;
    }
    let mut changed = Vec::new();
    for (name, text) in &now {
        match std::fs::read_to_string(directory.join(name)) {
            Ok(held) if held == *text => {}
            Ok(held) => changed.push(format!(
                "{name}: first difference at {}",
                first_difference(&held, text)
            )),
            Err(_) => changed.push(format!("{name}: there is no such file")),
        }
    }
    for stale in held_files(&directory) {
        if !now.iter().any(|(name, _)| *name == stale) {
            changed.push(format!("{stale}: no surface renders it any more"));
        }
    }
    assert!(
        changed.is_empty(),
        "a text a model reads changed.\n\n{}\n\nIf the change is meant, update the snapshot with \
         {UPDATE_VARIABLE}=1 (make snapshot) and commit the files with it.",
        changed.join("\n\n")
    );
}

/// The names of the files the snapshot directory holds now.
fn held_files(directory: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(directory)
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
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

/// **The Makefile rewrites the file through the variable, by the test's own
/// name.** A rename of the test or of the variable breaks the target without a
/// word, so the target is held to both.
#[test]
fn the_makefile_updates_the_snapshot_through_the_variable() {
    let makefile =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Makefile"))
            .expect("the Makefile");
    let recipe: Vec<&str> = makefile
        .lines()
        .skip_while(|line| !line.starts_with("snapshot:"))
        .skip(1)
        .take_while(|line| line.starts_with('\t'))
        .collect();
    assert!(!recipe.is_empty(), "the Makefile has no snapshot target");
    let recipe = recipe.join("\n");
    assert!(recipe.contains(&format!("{UPDATE_VARIABLE}=1")), "{recipe}");
    assert!(
        recipe.contains("every_text_a_model_reads_matches_the_snapshot"),
        "{recipe}"
    );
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
        R::HeldNumber,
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
        | R::HeldNumber => None,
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
