//! The texts the production router, boot and refusal paths actually serve.
//! Snapshots and vocabulary checks share their origins and rendering metadata.

use crate::harness::*;
use crate::*;
use rmcp::handler::server::wrapper::Parameters;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Origin {
    Instructions,
    Tool,
    Schema,
    Structure,
    Argument,
    Orientation,
    Boot,
    Skill,
    Teaching,
    Coverage,
    Refusal,
    CompiledLiteral,
}

pub(crate) struct Entry {
    pub(crate) origin: Origin,
    pub(crate) source: String,
    pub(crate) level: usize,
    pub(crate) language: String,
    pub(crate) text: String,
}

// Language rules read prose; description-free schema paths stay in entries().
pub(crate) const PROSE: &[Origin] = &[
    Origin::Instructions,
    Origin::Tool,
    Origin::Schema,
    Origin::Argument,
    Origin::Orientation,
    Origin::Boot,
    Origin::Skill,
    Origin::Teaching,
    Origin::Coverage,
    Origin::Refusal,
];

pub(crate) const PROSE_WITH_SOURCE: &[Origin] = &[
    Origin::Instructions,
    Origin::Tool,
    Origin::Schema,
    Origin::Argument,
    Origin::Orientation,
    Origin::Boot,
    Origin::Skill,
    Origin::Teaching,
    Origin::Coverage,
    Origin::Refusal,
    Origin::CompiledLiteral,
];

/// **The file being written**: headings that name where a text comes from, each
/// text in a block of its own, so a diff of the file reads as a diff of the
/// texts.
pub(crate) struct Doc {
    pub(crate) out: String,
    origin: Origin,
    entries: Vec<Entry>,
}

impl Doc {
    pub(crate) fn new() -> Doc {
        Doc {
            out: String::new(),
            origin: Origin::Tool,
            entries: Vec::new(),
        }
    }

    fn heading(&mut self, level: usize, title: &str) {
        self.out
            .push_str(&format!("{} {title}\n\n", "#".repeat(level)));
    }

    fn prose(&mut self, text: &str) {
        self.out.push_str(text);
        self.out.push_str("\n\n");
    }

    /// One text under a heading of its own, in a fenced block. The fence is
    /// longer than any run of backticks in the text, so the text cannot end
    /// its own block.
    fn text(&mut self, level: usize, source: &str, language: &str, text: &str) {
        let entry = Entry {
            origin: self.origin,
            source: source.into(),
            level,
            language: language.into(),
            text: text.into(),
        };
        self.heading(entry.level, &entry.source);
        let longest = entry
            .text
            .split(|c| c != '`')
            .map(str::len)
            .max()
            .unwrap_or_default();
        let fence = "`".repeat(longest.max(2) + 1);
        self.out.push_str(&format!("{fence}{}\n", entry.language));
        self.out.push_str(entry.text.trim_end_matches('\n'));
        self.out.push_str(&format!("\n{fence}\n\n"));
        self.entries.push(entry);
    }
}

/// **A one-line text, one sentence to a line**, so a change to one sentence of
/// a long description is one changed line in the file. Text that already has
/// line breaks is left as it is.
fn sentence_per_line(text: &str) -> String {
    if text.contains('\n') {
        text.to_string()
    } else {
        text.replace(". ", ".\n")
    }
}

/// **Take every description out of a schema, and say where each was.** A
/// `description` that is a string is text a model reads; one under a
/// `properties` map is an argument that happens to be called `description`.
pub(crate) fn lift_descriptions(
    node: &mut serde_json::Value,
    path: &str,
    out: &mut Vec<(String, String)>,
) {
    match node {
        serde_json::Value::Object(map) => {
            if let Some(serde_json::Value::String(text)) = map.get("description") {
                out.push((path.to_string(), text.clone()));
                map.remove("description");
            }
            for (key, child) in map.iter_mut() {
                if key == "properties" {
                    if let serde_json::Value::Object(properties) = child {
                        for (name, property) in properties.iter_mut() {
                            lift_descriptions(property, &format!("{path}.{name}"), out);
                        }
                    }
                } else {
                    lift_descriptions(child, &format!("{path}/{key}"), out);
                }
            }
        }
        serde_json::Value::Array(items) => {
            for (n, item) in items.iter_mut().enumerate() {
                lift_descriptions(item, &format!("{path}[{n}]"), out);
            }
        }
        _ => {}
    }
}

fn pretty(value: &serde_json::Value) -> String {
    serde_json::to_string_pretty(value).expect("a value prints")
}

// Each line carries its JSON Pointer so a schema edit has its own diff line.
pub(crate) fn compact_schema(value: &serde_json::Value) -> String {
    fn walk(node: &serde_json::Value, path: &str, out: &mut Vec<String>) {
        if let Some(map) = node.as_object().filter(|map| !map.is_empty()) {
            for (key, value) in map {
                let child = format!("{path}/{}", key.replace('~', "~0").replace('/', "~1"));
                if matches!(
                    child.as_str(),
                    "/inputSchema" | "/inputSchema/properties" | "/inputSchema/$defs"
                ) {
                    walk(value, &child, out);
                } else {
                    out.push(
                        serde_json::to_string(&std::collections::BTreeMap::from([(child, value)]))
                            .expect("a schema entry prints"),
                    );
                }
            }
        } else {
            // An empty properties or definitions map must survive reconstruction.
            out.push(
                serde_json::to_string(&std::collections::BTreeMap::from([(path, node)]))
                    .expect("a schema entry prints"),
            );
        }
    }
    let mut lines = Vec::new();
    walk(value, "", &mut lines);
    lines.join("\n")
}

/// **Every string in an answer that is a sentence**, with the path it sits at:
/// long enough, and with a space in it. Ids, counts and handles are not texts.
fn sentences(node: &serde_json::Value, path: &str, out: &mut Vec<(String, String)>) {
    match node {
        serde_json::Value::String(text) if text.len() >= 40 && text.contains(' ') => {
            out.push((path.to_string(), text.clone()));
        }
        serde_json::Value::Object(map) => {
            for (key, child) in map {
                sentences(child, &format!("{path}.{key}"), out);
            }
        }
        serde_json::Value::Array(items) => {
            for (n, item) in items.iter().enumerate() {
                sentences(item, &format!("{path}[{n}]"), out);
            }
        }
        _ => {}
    }
}

pub(crate) fn tools(doc: &mut Doc) {
    doc.heading(2, "Tools");
    doc.prose(
        "Each tool: its description, the structure of its arguments with every \
         description lifted out, then the description of each argument by the path it sits at.",
    );
    let mut all = Jojobot::tool_router().list_all();
    all.sort_by(|a, b| a.name.cmp(&b.name));
    for tool in all {
        doc.origin = Origin::Tool;
        let name = tool.name.to_string();
        doc.heading(3, &format!("Tool `{name}`"));
        let mut whole = serde_json::to_value(&tool).expect("a tool serializes");
        let description = whole
            .as_object_mut()
            .and_then(|map| map.remove("description"))
            .and_then(|value| value.as_str().map(str::to_string));
        match description {
            Some(text) => doc.text(
                4,
                &format!("`{name}` — description"),
                "text",
                &sentence_per_line(&text),
            ),
            None => doc.prose("(no description)"),
        }
        doc.origin = Origin::Structure;
        let mut lifted = Vec::new();
        lift_descriptions(&mut whole, "", &mut lifted);
        doc.text(
            4,
            &format!("`{name}` — structure"),
            "text",
            &compact_schema(&whole),
        );
        doc.origin = Origin::Argument;
        for (path, text) in lifted {
            let path = if path.is_empty() { "(tool)" } else { &path };
            doc.text(
                4,
                &format!("`{name}` — argument `{path}`"),
                "text",
                &sentence_per_line(&text),
            );
        }
    }
}

async fn boot(doc: &mut Doc, label: &str, bot: Option<&str>) {
    let jojobot = handler_shipped();
    // A named boot meets an identity that exists: the shipped one is made first,
    // as a fresh instance arrives holding it.
    if let Some(slug) = bot {
        make_bot(&jojobot, slug).await;
    }
    let result = jojobot
        .start_here(Parameters(crate::orientation::start_here::OrientArgs {
            agent: None,
            request_id: None,
            compacted: None,
            claim: None,
            timezone: Some("UTC".into()),
            bot: bot.map(str::to_string),
            brief: None,
            skill: None,
            section: None,
            resume: None,
            sid: None,
            today: Some("2026-01-01".into()),
            ask_for_code: None,
            challenge: None,
            code: None,
            offer_code: None,
        }))
        .await
        .expect("start_here answers");
    let mut found = Vec::new();
    sentences(&json_of(&result), "", &mut found);
    for (path, text) in found {
        doc.text(
            4,
            &format!("{label} — `{path}`"),
            "text",
            &sentence_per_line(&text),
        );
    }
}

async fn orientation(doc: &mut Doc) {
    doc.heading(2, "Orientation");
    doc.text(
        3,
        "Essay — core (always served whole)",
        "markdown",
        crate::orientation::essay::ORIENTATION_CORE.as_str(),
    );
    let (opening, sections) = crate::orientation::essay::remainder();
    doc.text(
        3,
        "Essay — the rest, opening paragraphs",
        "markdown",
        opening,
    );
    for section in sections {
        doc.text(
            3,
            &format!("Essay — the rest, section `{}`", section.heading),
            "markdown",
            section.body,
        );
    }
    doc.origin = Origin::Boot;
    doc.heading(3, "Boot answers");
    doc.prose(
        "Every sentence in the answer to `start_here`, by the path it sits at. An id, a count and \
         a handle are not texts and are left out. Booted on the shipped build with its own \
         identity, plus the warning for unfiled rules, in UTC, on a fixed day.",
    );
    boot(doc, "Anonymous boot", None).await;
    boot(doc, "Named boot of the shipped identity", Some("assistant")).await;
    let world = crate::harness::Served::plain();
    let records = world.rules_index_records().await;
    let answer = boot_in_zone(
        &crate::harness::handler_on(&world),
        records[0].subject.slug(),
        "UTC",
        Some("2026-01-01"),
    )
    .await;
    for key in ["warning", "how_to_fix"] {
        doc.text(
            4,
            &format!(
                "Named boot with unfiled rules — `.identity.attention_rules_off_the_tree.{key}`"
            ),
            "text",
            &sentence_per_line(
                answer["identity"]["attention_rules_off_the_tree"][key]
                    .as_str()
                    .expect("an unfiled rule's boot carries warning and repair text"),
            ),
        );
    }
    doc.text(
        3,
        "Unseated rule whose label exceeds one line",
        "text",
        crate::orientation::identity::UNSEATED_NEEDS_LABEL,
    );
}

fn skills(doc: &mut Doc) {
    doc.heading(2, "Skills");
    for skill in crate::orientation::skills::SKILLS {
        doc.text(
            3,
            &format!("Skill `{}` — index line (when to use)", skill.name),
            "text",
            &sentence_per_line(skill.when_to_use),
        );
        doc.text(
            3,
            &format!("Skill `{}` — body", skill.name),
            "markdown",
            skill.body,
        );
    }
}

fn teachings(doc: &mut Doc) {
    use crate::teaching::*;
    doc.heading(2, "Teachings");
    doc.prose("Each rides once per session on the first verb it applies to, and again after a compaction.");
    let fixed: &[(&str, &str)] = &[
        ("CLAIMS_TEACHING", CLAIMS_TEACHING),
        ("ANSWER_TODAY_TEACHING", ANSWER_TODAY_TEACHING),
        ("CLAIM_SUBJECT_TEACHING", CLAIM_SUBJECT_TEACHING),
        ("RHYTHM_HISTORY_TEACHING", RHYTHM_HISTORY_TEACHING),
        ("CLAIM_DIRECTION_TEACHING", CLAIM_DIRECTION_TEACHING),
        ("PROJECTS_SKILL_TEACHING", PROJECTS_SKILL_TEACHING),
        ("RHYTHMS_SKILL_TEACHING", RHYTHMS_SKILL_TEACHING),
        ("DUPLICATE_REPAIR_TEACHING", DUPLICATE_REPAIR_TEACHING),
        ("RHYTHM_ARCHIVE_TEACHING", RHYTHM_ARCHIVE_TEACHING),
        ("CHECK_IN_DATE_TEACHING", CHECK_IN_DATE_TEACHING),
        ("OPERATOR_QUOTE_TEACHING", OPERATOR_QUOTE_TEACHING),
        ("DEPENDS_ON_READ_TEACHING", DEPENDS_ON_READ_TEACHING),
        ("NEEDS_JOIN_TEACHING", NEEDS_JOIN_TEACHING),
        ("SPAN_IN_WORDS_TEACHING", SPAN_IN_WORDS_TEACHING),
    ];
    for (name, text) in fixed {
        doc.text(
            3,
            &format!("Teaching `{name}`"),
            "text",
            &sentence_per_line(text),
        );
    }
    doc.text(
        3,
        "Teaching the canonical argument spelling (with a sample verb and argument)",
        "text",
        &sentence_per_line(&crate::arguments::aliases::teaching(
            "read_message",
            "message_id",
        )),
    );
    doc.text(
        3,
        "Teaching `session_id_teaching` (with a sample sid and session)",
        "text",
        &sentence_per_line(&session_id_teaching("a1b2", "c3d4")),
    );
    doc.text(
        3,
        "Teaching `where_on_a_broad_read_teaching` (with a sample kind, count and key)",
        "text",
        &sentence_per_line(&where_on_a_broad_read_teaching("work", 8, "status", "now")),
    );
    doc.text(
        3,
        "Teaching `field_shadows_argument_teaching` (with a sample key and verb)",
        "text",
        &sentence_per_line(&field_shadows_argument_teaching("note", "capture")),
    );
    doc.text(
        3,
        "Teaching `empty_shipped_type_teaching` (with a sample type)",
        "text",
        &sentence_per_line(&empty_shipped_type_teaching("trip")),
    );
    doc.text(
        3,
        "Search with an unreadable token-saving setting",
        "text",
        crate::settings::SETTING_UNREADABLE,
    );
    // **The search caveats**: standing notes taught once per session and wording.
    // They are built by the functions the verb's own answer uses, so
    // a changed word shows in this diff.
    use crate::memory::search::{corpus_note, matching_note};
    use jojobot_domain::memory::search::SearchQuery;
    for (title, note) in [
        (
            "Search caveat `matching` (a query of words)",
            matching_note(&SearchQuery::text("a few words"), true),
        ),
        (
            "Search caveat `matching` (a query that is a handle)",
            matching_note(&SearchQuery::text("thing:sigma"), true),
        ),
        (
            "Search caveat `corpus` (current wording only)",
            corpus_note(false),
        ),
        (
            "Search caveat `corpus` (include_history set)",
            corpus_note(true),
        ),
    ] {
        doc.text(
            3,
            title,
            "text",
            &sentence_per_line(note["note"].as_str().expect("a caveat carries a note")),
        );
    }
}

/// **A refusal as the caller is answered**: the body of a blocked answer, or
/// the message and data of a protocol error.
fn answered(result: Result<rmcp::model::CallToolResult, rmcp::ErrorData>) -> String {
    match result {
        Ok(result) => pretty(&json_of(&result)),
        Err(error) => format!(
            "protocol error: {}\n{}",
            error.message,
            error.data.as_ref().map_or(String::new(), pretty)
        ),
    }
}

/// **The note on a status outside the vocabulary, from a live write.** A piece
/// of work is given a status nobody declared. It lands, and the answer carries a
/// note the caller reads, so the words in it are the words the build composes
/// from the statuses it holds today. Only the note is printed: the rest of the
/// answer holds a timestamp. The vocabulary is printed first, from the same
/// constant, so a status added or dropped changes this file even where the
/// note's wording does not show it.
async fn status_note(doc: &mut Doc) {
    use jojobot_domain::memory::kinds::WORK_STATUSES;
    let jojobot = handler_shipped();
    crate::memory::testing::ensure(&jojobot, "work:atlas-root").await;
    let mut args = crate::memory::testing::capture_args("work:atlas-root", "a piece of work");
    args.fields = Some([("status".to_string(), "nonsense".to_string())].into());
    let result = jojobot
        .capture(Parameters(args))
        .await
        .expect("a status outside the vocabulary lands");
    let answer = json_of(&result);
    let note = answer["status_word_note"]
        .as_str()
        .expect("the answer carries the note");
    doc.text(
        3,
        "Note on a status outside the vocabulary, rendered from a live write",
        "text",
        &format!(
            "vocabulary (WORK_STATUSES): {}\nstatus_word_note: {}",
            WORK_STATUSES.join(", "),
            note
        ),
    );
}

async fn refusals(doc: &mut Doc) {
    doc.heading(2, "Refusals");
    doc.prose(
        "One row per error kind in each of the three lanes, built from the sample the lane's own \
         table of kinds holds: the error as it reads, then the answer the caller gets. The sample \
         data is placeholder text. **Not here:** a refusal written inline at the verb that raises \
         it, from data it only has at that moment. Its words appear in this file only where the \
         same words are in a description or an error kind's template.",
    );
    status_note(doc).await;
    let breaks_must = |error: &jojobot_domain::memory::MemoryError| {
        matches!(
            error,
            jojobot_domain::memory::MemoryError::BreaksMust { .. }
        )
    };
    for (label, error, _) in crate::memory::declined::tests::memory_refusal_rows() {
        // **A refusal that cannot be raised is not catalogued.** While a type's
        // rule is switched off no write meets `BreaksMust`, and a catalogue row for
        // it would teach a session to expect it.
        if breaks_must(&error) && jojobot_domain::memory::must::SWITCHED_OFF {
            continue;
        }
        let reads = error.to_string();
        // **A `must` refusal is answered differently by the verbs that take an
        // override and by those that do not.** `capture` is shown as it serves it,
        // with the token; the generic wording follows under a verb that serves it.
        // **A token is keyed by a secret the process makes at startup**, so it
        // differs on every run. The file shows where it stands, not its value.
        let token = match &error {
            jojobot_domain::memory::MemoryError::BreaksMust {
                subject,
                name,
                rule,
                ..
            } => Some(jojobot_domain::memory::must::override_token(
                subject, name, rule,
            )),
            _ => None,
        };
        let said = answered(if breaks_must(&error) {
            crate::memory::must_override::declined_or_lifted(
                "capture",
                error,
                &crate::memory::declined::TokenSlot::unsent(),
            )
        } else {
            // **The three gated moves can only be raised by `update_fact`**, so the
            // sample is rendered as that verb answers it, not as `capture` would.
            let verb = if matches!(
                error,
                jojobot_domain::memory::MemoryError::UnstatedProvenance
                    | jojobot_domain::memory::MemoryError::UnreceiptedSettling
                    | jojobot_domain::memory::MemoryError::UnconfirmedPromotion
            ) {
                "update_fact"
            } else {
                "capture"
            };
            crate::memory::declined::memory_declined(verb, error)
        });
        let said = match token {
            Some(token) => said.replace(&token, "<override_token>"),
            None => said,
        };
        doc.text(
            3,
            &format!("Memory refusal `{label}`"),
            "text",
            &format!("reads: {}\nanswer: {said}", sentence_per_line(&reads)),
        );
    }
    for (label, error, _) in crate::memory::declined::tests::memory_refusal_rows() {
        if !breaks_must(&error) || jojobot_domain::memory::must::SWITCHED_OFF {
            continue;
        }
        let reads = error.to_string();
        let said = answered(crate::memory::declined::memory_declined(
            "add_entity",
            error,
        ));
        doc.text(
            3,
            &format!("Memory refusal `{label}` from a verb that takes no override_token"),
            "text",
            &format!("reads: {}\nanswer: {said}", sentence_per_line(&reads)),
        );
    }
    for (label, error, _) in crate::mailboxes::declined::tests::mailbox_refusal_rows() {
        let reads = error.to_string();
        let said = answered(crate::mailboxes::declined::mailbox_declined(error));
        doc.text(
            3,
            &format!("Mailbox refusal `{label}`"),
            "text",
            &format!("reads: {}\nanswer: {said}", sentence_per_line(&reads)),
        );
    }
    for (label, error, _) in crate::session::declined::tests::session_refusal_rows() {
        let reads = error.to_string();
        let said = answered(
            crate::session::declined::session_declined(error, "a1b2")
                .map(crate::orientation::in_flight::unmarked),
        );
        doc.text(
            3,
            &format!("Session refusal `{label}`"),
            "text",
            &format!("reads: {}\nanswer: {said}", sentence_per_line(&reads)),
        );
    }
    doc.text(
        3,
        "Refusal `session_unbound` (a call with no sid)",
        "text",
        &answered(Ok(crate::caller::session_unbound())),
    );
}

/// **One file**: a heading, a statement of what it renders, then the texts.
fn file(origin: Origin, title: &str, covers: &str) -> Doc {
    let mut doc = Doc::new();
    doc.origin = origin;
    doc.heading(1, title);
    doc.prose(&format!(
        "{covers}\n\nWritten by `every_text_a_model_reads_matches_the_snapshot` in \
         `crates/jojobot-mcp/src/snapshot.rs` and compared with it at every `make check`. A commit \
         that changes one of these texts updates this file in the same commit: `make snapshot` \
         rewrites it. What the whole snapshot cannot reach is written at the top of that source \
         file."
    ));
    doc
}

/// **Every file of the snapshot**, by name. Rendered from the production code,
/// one surface to a file, so two commits changing two surfaces touch two files.
pub(crate) async fn documents() -> Vec<(&'static str, Doc)> {
    let mut instructions_file = file(
        Origin::Instructions,
        "Server instructions",
        "The instructions the server sends a client when it connects, with the keys that make a \
         thing fall due built from the shipped carriers.",
    );
    instructions_file.text(
        2,
        "Instructions sent at connection",
        "text",
        &sentence_per_line(&instructions()),
    );

    let mut tools_file = file(
        Origin::Tool,
        "Tools",
        "Every tool the router serves: its description, the structure of its arguments, and the \
         description of each argument at every depth.",
    );
    tools(&mut tools_file);

    let mut orientation_file = file(
        Origin::Orientation,
        "Orientation",
        "The orientation essay as the boot serves it (the core, then each section of the rest) \
         and every sentence in the answer to an anonymous boot and to a named boot of the shipped \
         identity, plus the warning and repair text of a named boot with unfiled rules.",
    );
    orientation(&mut orientation_file).await;

    let mut skills_file = file(
        Origin::Skill,
        "Skills",
        "Every skill the build ships: the index line a boot lists and the body a call fetches.",
    );
    skills(&mut skills_file);

    let mut teachings_file = file(
        Origin::Teaching,
        "Teachings",
        "The teachings below each ride once per session on the first verb they apply to, and again after a compaction.",
    );
    teachings(&mut teachings_file);

    let mut refusals_file = file(
        Origin::Refusal,
        "Refusals",
        "The refusals the three error lanes raise, one row per error kind, and the refusal of a \
         status outside the vocabulary rendered from a live write. Refusals written inline at \
         the verb that raises them are not here.",
    );
    refusals(&mut refusals_file).await;

    vec![
        ("instructions.md", instructions_file),
        ("tools.md", tools_file),
        ("orientation.md", orientation_file),
        ("skills.md", skills_file),
        ("teachings.md", teachings_file),
        ("refusals.md", refusals_file),
    ]
}

/// Joined views retain schema syntax and whole-essay scope for vocabulary rules.
pub(crate) async fn entries() -> Vec<Entry> {
    let mut entries: Vec<_> = documents()
        .await
        .into_iter()
        .flat_map(|(_, doc)| doc.entries)
        .collect();
    for tool in Jojobot::tool_router().list_all() {
        entries.push(Entry {
            origin: Origin::Schema,
            source: format!("{}'s argument schema", tool.name),
            level: 0,
            language: "json".into(),
            text: serde_json::to_string(&tool.input_schema).expect("a schema serializes"),
        });
    }
    entries.push(Entry {
        origin: Origin::Orientation,
        source: "the orientation essay".into(),
        level: 0,
        language: "markdown".into(),
        text: crate::orientation::essay::orientation(),
    });
    for (source, text) in crate::memory::search::coverage_notes() {
        entries.push(Entry {
            origin: Origin::Coverage,
            source,
            level: 0,
            language: "text".into(),
            text,
        });
    }
    for (source, text) in super::source_scan::shipped_prose() {
        entries.push(Entry {
            origin: Origin::CompiledLiteral,
            source,
            level: 0,
            language: "text".into(),
            text,
        });
    }
    entries
}

pub(crate) async fn texts(origins: &[Origin]) -> Vec<(String, String)> {
    entries()
        .await
        .into_iter()
        .filter(|entry| origins.contains(&entry.origin))
        .map(|entry| (entry.source, entry.text))
        .collect()
}

pub(crate) async fn rendered() -> Vec<(&'static str, String)> {
    documents()
        .await
        .into_iter()
        .map(|(name, doc)| (name, doc.out))
        .collect()
}

#[tokio::test]
async fn corpus_origins_cover_rendered_surfaces() {
    let all = entries().await;
    let mut identities = std::collections::BTreeSet::new();
    for entry in &all {
        assert!(
            identities.insert((entry.origin, entry.source.as_str())),
            "duplicate origin: {}",
            entry.source
        );
        assert!(!entry.text.is_empty(), "empty origin: {}", entry.source);
        assert!(!entry.language.is_empty());
        if entry.level > 0 {
            assert!((2..=4).contains(&entry.level));
        }
    }
    let tools = Jojobot::tool_router().list_all();
    assert!(!tools.is_empty());
    for tool in tools {
        let source = format!("`{}` — description", tool.name);
        assert_eq!(
            all.iter()
                .filter(|entry| entry.origin == Origin::Tool && entry.source == source)
                .count(),
            1,
            "{source}"
        );
        let raw = format!("{}'s argument schema", tool.name);
        assert_eq!(
            all.iter()
                .filter(|entry| entry.origin == Origin::Schema && entry.source == raw)
                .count(),
            1,
            "{raw}"
        );
        let schema = format!("`{}` — structure", tool.name);
        assert_eq!(
            all.iter()
                .filter(|entry| entry.origin == Origin::Structure && entry.source == schema)
                .count(),
            1,
            "{schema}"
        );
    }
    let charter = "Named boot of the shipped identity — `.identity.charter`";
    assert_eq!(
        all.iter()
            .filter(|entry| entry.origin == Origin::Boot && entry.source == charter)
            .count(),
        1,
        "{charter}"
    );
    let rows = crate::mailboxes::declined::tests::mailbox_refusal_rows();
    assert!(!rows.is_empty());
    for (label, error, _) in rows {
        let source = format!("Mailbox refusal `{label}`");
        let entry = all
            .iter()
            .find(|entry| entry.origin == Origin::Refusal && entry.source == source)
            .expect(&source);
        let words = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(
            words(&entry.text).contains(&words(&error.to_string())),
            "{source}"
        );
    }
    assert!(all.iter().any(|entry| entry.origin == Origin::Refusal
        && entry.source == "Note on a status outside the vocabulary, rendered from a live write"));
    fn argument_texts(value: &serde_json::Value, path: &str, found: &mut Vec<(String, String)>) {
        match value {
            serde_json::Value::Object(map) => {
                if let Some(text) = map.get("description").and_then(|value| value.as_str()) {
                    found.push((path.into(), text.into()));
                }
                for (key, child) in map {
                    if key == "properties" {
                        for (name, property) in child.as_object().expect("properties is an object")
                        {
                            argument_texts(property, &format!("{path}.{name}"), found);
                        }
                    } else if key != "description" {
                        argument_texts(child, &format!("{path}/{key}"), found);
                    }
                }
            }
            serde_json::Value::Array(items) => {
                for (index, child) in items.iter().enumerate() {
                    argument_texts(child, &format!("{path}[{index}]"), found);
                }
            }
            _ => {}
        }
    }
    for tool in Jojobot::tool_router().list_all() {
        let schema = serde_json::to_value(&tool.input_schema).unwrap();
        let mut expected = Vec::new();
        argument_texts(&schema, "/inputSchema", &mut expected);
        assert!(!expected.is_empty(), "{}", tool.name);
        for (path, text) in expected {
            let source = format!("`{}` — argument `{path}`", tool.name);
            let entries: Vec<_> = all
                .iter()
                .filter(|entry| entry.origin == Origin::Argument && entry.source == source)
                .collect();
            assert_eq!(entries.len(), 1, "{source}");
            assert_eq!(entries[0].text, sentence_per_line(&text), "{source}");
            assert_eq!(entries[0].level, 4, "{source}");
            assert_eq!(entries[0].language, "text", "{source}");
        }
    }
    let mut expected_refusals = Vec::new();
    for (label, error, _) in crate::memory::declined::tests::memory_refusal_rows() {
        if matches!(
            error,
            jojobot_domain::memory::MemoryError::BreaksMust { .. }
        ) && jojobot_domain::memory::must::SWITCHED_OFF
        {
            continue;
        }
        expected_refusals.push(format!("Memory refusal `{label}`"));
    }
    for (label, _, _) in crate::session::declined::tests::session_refusal_rows() {
        expected_refusals.push(format!("Session refusal `{label}`"));
    }
    for source in expected_refusals {
        let entries: Vec<_> = all
            .iter()
            .filter(|entry| entry.origin == Origin::Refusal && entry.source == source)
            .collect();
        assert_eq!(entries.len(), 1, "{source}");
        assert_eq!(entries[0].level, 3, "{source}");
        assert_eq!(entries[0].language, "text", "{source}");
    }
}

/// The emitted teaching origins, rather than source references, hold the inventory.
#[tokio::test]
async fn every_teaching_constant_has_one_corpus_origin() {
    let declared: std::collections::BTreeSet<_> = include_str!("../teaching.rs")
        .lines()
        .filter_map(|line| {
            let rest = line
                .strip_prefix("pub(crate) const ")
                .or_else(|| line.strip_prefix("pub const "))?;
            let (name, _) = rest.split_once(": &str")?;
            name.ends_with("_TEACHING").then_some(name)
        })
        .collect();
    assert!(!declared.is_empty(), "no teaching declarations were read");
    let all = entries().await;
    let mut observed = std::collections::BTreeSet::new();
    for entry in all.iter().filter(|entry| entry.origin == Origin::Teaching) {
        let Some(name) = entry
            .source
            .strip_prefix("Teaching `")
            .and_then(|source| source.strip_suffix('`'))
            .filter(|name| name.ends_with("_TEACHING"))
        else {
            continue;
        };
        assert!(observed.insert(name), "duplicate teaching origin: {name}");
        assert!(!entry.text.trim().is_empty(), "empty teaching: {name}");
        assert_eq!(entry.level, 3, "{name}");
        assert_eq!(entry.language, "text", "{name}");
    }
    assert_eq!(
        observed, declared,
        "declared teachings and corpus origins differ"
    );
}

#[tokio::test]
async fn wrap_window_is_filled_at_every_served_origin() {
    let all = entries().await;
    let hours = crate::windows::fill("{{wrap}}");
    for (origin, source, unit) in [
        (Origin::Tool, "`amend_journal` — description", "-hour"),
        (Origin::Tool, "`wrap_session` — description", " hours"),
        (
            Origin::Argument,
            "`start_here` — argument `/inputSchema.resume`",
            " hours",
        ),
        (
            Origin::Refusal,
            "Session refusal `Closed (wrapped)`",
            " hours",
        ),
    ] {
        let at: Vec<_> = all
            .iter()
            .filter(|entry| entry.origin == origin && entry.source == source)
            .collect();
        assert_eq!(at.len(), 1, "{source}");
        assert!(!crate::windows::unfilled(&at[0].text), "{source}");
        let words = at[0].text.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(
            words.contains(&format!("{hours}{unit}")),
            "{source}: {words}"
        );
    }
}

// A real refusal must remain in the corpus across snapshot line wrapping.
#[tokio::test]
async fn a8_the_corpus_reaches_the_real_refusal_rows() {
    let texts = crate::served::corpus::texts(crate::served::corpus::PROSE).await;
    let rows = crate::mailboxes::declined::tests::mailbox_refusal_rows();
    assert!(!rows.is_empty());
    for (label, error, _) in rows {
        let rendered = error.to_string();
        let words = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(
            texts
                .iter()
                .any(|(_, text)| words(text).contains(&words(&rendered))),
            "mailbox refusal {label} is missing"
        );
    }
}

/// **The text of one tool argument, or of the tool itself when `argument` is
/// `None`**, as a model reads it.
pub(crate) fn served_text(verb: &str, argument: Option<&str>) -> String {
    let tools = Jojobot::tool_router().list_all();
    let tool = tools
        .iter()
        .find(|tool| tool.name == verb)
        .unwrap_or_else(|| panic!("the surface serves {verb}"));
    match argument {
        None => tool
            .description
            .as_deref()
            .unwrap_or_else(|| panic!("{verb} has a description"))
            .to_string(),
        Some(name) => {
            let schema = serde_json::to_value(&tool.input_schema).expect("the schema serializes");
            schema["properties"][name]["description"]
                .as_str()
                .unwrap_or_else(|| panic!("{verb} serves a description for {name}"))
                .to_string()
        }
    }
}

/// What an argument of a verb says about itself, as the schema serves it.
pub(crate) fn argument_description(verb: &str, argument: &str) -> String {
    served_text(verb, Some(argument))
}

/// What a verb says about itself, as the served surface describes it.
pub(crate) fn tool_description(verb: &str) -> String {
    served_text(verb, None)
}

/// **Everything a client is served for `verb`**: its description and the
/// description of each of its arguments, at every depth.
///
/// A client reads about the first 2,000 characters of a description, so the rules
/// that govern a call go there and the detail goes on the argument it belongs to,
/// which arrives whole. `no_description_passes_the_length_clients_cut_at` holds
/// the first half; this is what the second half is looked for in.
pub(crate) fn served_for(verb: &str) -> String {
    let tools = Jojobot::tool_router().list_all();
    let tool = tools
        .iter()
        .find(|t| t.name.as_ref() == verb)
        .unwrap_or_else(|| panic!("the surface offers {verb}"));
    format!(
        "{}\n{}",
        tool.description.as_deref().unwrap_or_default(),
        serde_json::to_string(&*tool.input_schema).expect("the schema serializes")
    )
}

/// The identifiers a caller must find in what `verb` is served to know a
/// capability exists: its description or one of its argument descriptions. The
/// words around the identifiers are free to change.
pub(crate) fn assert_description_names(verb: &str, names: &[&str]) {
    let served = served_for(verb);
    for name in names {
        assert!(
            served.contains(name),
            "{verb}'s description and arguments do not name `{name}`: {served}"
        );
    }
}

/// **The gathering really reaches the coverage notes.**
///
/// Delete that loop and every check over this text still passes, across a body
/// of text with a hole in it — the same shape as the notes going ungathered in
/// the first place. What is asserted is the relation, every note `search` can
/// serve being in the gathered text, rather than any sentence one of them
/// carries.
#[tokio::test]
async fn the_gathered_text_holds_every_coverage_note() {
    let gathered = crate::served::corpus::texts(crate::served::corpus::PROSE).await;
    let notes = crate::memory::search::coverage_notes();
    assert!(
        !notes.is_empty(),
        "the gathering has notes to reach, or the loop below asserts nothing"
    );
    for (what, note) in notes {
        assert!(
            gathered.iter().any(|(w, t)| *w == what && *t == note),
            "{what} is served to an agent and no check on this text reads it"
        );
    }
}
