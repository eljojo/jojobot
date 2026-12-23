//! Lessons the complete served surface must keep teaching.

use crate::served::corpus::{argument_description, tool_description};
use crate::*;

const CORE_STATUS_BAR: Pin = Pin::new(
    Place::Core,
    &["status_bar", "mail_waiting"],
    "Every named boot teaches the mail count in the status bar.",
);

const CAPTURE_RECEIPT_ARGUMENT: Pin = Pin {
    absent: &["read back"],
    ..Pin::new(
        Place::Argument("capture", "sid"),
        &["`success`"],
        "The capture receipt is described by what it carries.",
    )
};
const UPDATE_RECEIPT_ARGUMENT: Pin = Pin {
    absent: &["read back"],
    ..Pin::new(
        Place::Argument("update_fact", "sid"),
        &["`success`"],
        "The edit receipt is described by what it carries.",
    )
};
const CAPTURE_RECEIPT_READ_BACK: Pin = Pin {
    absent: &["verified"],
    ..Pin::new(
        Place::Tool("capture"),
        &["`success`", "receipt"],
        "A capture receipt reports persisted data rather than a verified world fact.",
    )
};
const UPDATE_RECEIPT_READ_BACK: Pin = Pin {
    absent: &["verified"],
    ..Pin::new(
        Place::Tool("update_fact"),
        &["`success`", "receipt"],
        "An edit receipt reports persisted data rather than a verified world fact.",
    )
};

const MAILBOX_OTHER_RUN: Pin = Pin::new(
    Place::Argument("read_mailbox", "new_only"),
    &["written_by_other_run"],
    "A mailbox read identifies mail posted by another run.",
);

const MESSAGE_OTHER_RUN: Pin = Pin::new(
    Place::Tool("read_message"),
    &["written_by_other_run"],
    "A message read identifies mail posted by another run.",
);

const POST_OTHER_RUN: Pin = Pin::new(
    Place::Argument("post_message", "in_reply_to"),
    &["written_by_other_run"],
    "A delivered reply identifies mail posted by another run.",
);

const WRAP_CLOSING_FOCUS: Pin = Pin::new(
    Place::Tool("wrap_session"),
    &["closing_focus"],
    "A wrap names the focus carried beside its closing story.",
);

const RECALL_CLOSING_FOCUS: Pin = Pin::new(
    Place::Argument("recall", "kind"),
    &[
        crate::memory::recall::descriptions::pins::CLOSING_FOCUS,
        "wrap_session",
        "closing_focus",
    ],
    "Reading past runs points to the focus beside the closing story.",
);

const MAILBOX_OMITTED_BODIES: Pin = Pin::new(
    Place::Tool("read_mailbox"),
    &["not_shown", "body_elided"],
    "Delivery names bodies omitted at the answer ceiling.",
);

const SENT_CONTINUATION: Pin = Pin::new(
    Place::Tool("list_sent"),
    &["not_shown", "offset"],
    "A sent-mail list names the offset that continues its answer.",
);

/// 🚨 **What makes a thing fall due is taught on `sets` and nowhere on
/// `fields`.** A date sent under `fields` stays on the claim and moves nothing, so
/// a paragraph on `fields` that named the keys sent a bot to write them there and
/// nothing came up. The served instructions' copy names the bag too.
#[test]
fn the_falls_due_paragraph_is_on_sets_and_says_so() {
    let tools = Jojobot::tool_router().list_all();
    let carriers = jojobot_domain::attention::shipped();
    let key = carriers
        .iter()
        .flat_map(|carrier| carrier.interface().fields)
        .map(|field| field.key)
        .next()
        .expect("a carrier reads a key");
    for verb in ["capture", "update_fact"] {
        let tool = tools
            .iter()
            .find(|t| t.name.as_ref() == verb)
            .unwrap_or_else(|| panic!("the surface offers {verb}"));
        let schema = serde_json::to_value(&tool.input_schema).expect("the schema serializes");
        let on = |property: &str| {
            schema["properties"][property]["description"]
                .as_str()
                .unwrap_or_else(|| panic!("{verb}'s {property} argument is described"))
                .to_string()
        };
        let sets = on("sets");
        assert!(
            sets.contains(&format!("`{key}`")),
            "{verb}'s sets does not name `{key}`"
        );
        assert!(
            sets.contains("in `sets`"),
            "{verb}'s paragraph does not say the bag: {sets}"
        );
        assert!(
            !on("fields").contains(&format!("`{key}`")),
            "{verb}'s fields argument still names `{key}`, a key that does nothing there"
        );
    }
    let instructions = crate::instructions();
    let at = instructions
        .find("WHAT FALLS DUE")
        .expect("the instructions say what falls due");
    assert!(
        instructions[at..].contains("in `sets`"),
        "the instructions copy does not say the bag: {instructions}"
    );
}

/// **The scope of a key filter says that a claim's own field is found with
/// `scope: record`**, because no thing holds it.
#[test]
fn the_scope_of_a_key_filter_names_the_claims_own_fields() {
    let schema = serde_json::to_value(schemars::schema_for!(crate::memory::recall::KeyFilterArgs))
        .expect("the schema serializes");
    let scope = schema["properties"]["scope"]["description"]
        .as_str()
        .expect("scope is described");
    assert!(
        scope.contains("`fields`") && scope.contains("record"),
        "{scope}"
    );
}

#[test]
fn the_reporting_read_uses_a_published_follow_argument() {
    let tools = Jojobot::tool_router().list_all();
    let tool = tools
        .iter()
        .find(|tool| tool.name == "recall")
        .expect("recall is served");
    assert!(tool.input_schema["properties"].get("follow").is_some());
}

/// **Each window is stated where a caller decides on it, and the number is the
/// constant's.** The lease where a role is claimed, the offer where a stopped
/// run is described, the code's window where a code is asked for.
#[test]
fn the_windows_are_stated_where_a_caller_acts_on_them() {
    use crate::windows::{code, lease, offer, renewal};
    let essay = crate::orientation::essay::testing::orientation();
    for (what, text, number) in [
        ("start_here", tool_description("start_here"), lease()),
        (
            "start_here's bot",
            argument_description("start_here", "bot"),
            offer(),
        ),
        (
            "start_here's claim",
            argument_description("start_here", "claim"),
            lease(),
        ),
        (
            "start_here's ask_for_code",
            argument_description("start_here", "ask_for_code"),
            code(),
        ),
        ("journal", tool_description("journal"), offer()),
        ("wrap_session", tool_description("wrap_session"), offer()),
        ("the orientation essay", essay.clone(), lease()),
        ("the orientation essay", essay.clone(), renewal()),
        (
            "start_here's claim",
            argument_description("start_here", "claim"),
            renewal(),
        ),
        ("start_here", tool_description("start_here"), renewal()),
    ] {
        assert!(
            text.contains(&number),
            "{what} does not state {number:?}: {text}"
        );
    }
}

const CAPTURE_LISTS: Pin = Pin::new(
    Place::Tool("capture"),
    &["`list`", "`after`", "`tick`", "`sets_add`"],
    "A claim write names lists, placement, ticks and list deltas.",
);

const UPDATE_LISTS: Pin = Pin::new(
    Place::Tool("update_fact"),
    &["`sets_add`", "`after`"],
    "A claim edit names list deltas and placement.",
);

const CAPTURE_LIST_ADDITIONS: Pin = Pin::new(
    Place::Argument("capture", "sets"),
    &["`sets_add`"],
    "A whole-list write points to the delta that retains concurrent additions.",
);

const UPDATE_LIST_ADDITIONS: Pin = Pin::new(
    Place::Argument("update_fact", "sets"),
    &["`sets_add`"],
    "A whole-list edit points to the delta that retains concurrent additions.",
);

/// **A run that states its own days reads abandoned on stated days, and the three
/// places that describe it say so.** The clock's day is the threshold only
/// for a run that stated none; a reader who plans around "a day without a beat"
/// would keep a stated-day run alive a day too long.
#[test]
fn the_abandonment_sentences_name_the_stated_day_threshold() {
    let essay = crate::orientation::essay::testing::orientation();
    let paragraph = essay
        .lines()
        .find(|line| line.contains(crate::orientation::essay::pins::SESSIONS_ANCHOR))
        .expect("the essay has the sessions paragraph");
    let bot = argument_description("start_here", "bot");
    let wrap = tool_description("wrap_session");
    for (what, text) in [
        ("the essay's sessions paragraph", paragraph.to_string()),
        ("start_here's bot argument", bot),
        ("`wrap_session` — description", wrap),
    ] {
        // One sentence carries both the stated day and the number of days, so a
        // text that mentions a stated day elsewhere does not pass for it.
        assert!(
            text.split(['.', ';'])
                .any(|sentence| sentence.contains("stated") && sentence.contains("two")),
            "{what} gives the clock threshold and not the stated-day one: {text}"
        );
    }
}

const MENTION_CAPTURE_CONTENT: Pin = Pin::new(
    Place::Argument("capture", "content"),
    &["@kind:slug"],
    "An argument that resolves mentions teaches their wire spelling.",
);

const MENTION_CAPTURE_DETAILS: Pin = Pin::new(
    Place::Argument("capture", "details"),
    &["@kind:slug"],
    "An argument that resolves mentions teaches their wire spelling.",
);

const MENTION_UPDATE_FACT_CONTENT: Pin = Pin::new(
    Place::Argument("update_fact", "content"),
    &["@kind:slug"],
    "An argument that resolves mentions teaches their wire spelling.",
);

const MENTION_UPDATE_FACT_DETAILS: Pin = Pin::new(
    Place::Argument("update_fact", "details"),
    &["@kind:slug"],
    "An argument that resolves mentions teaches their wire spelling.",
);

const MENTION_SET_CHARTER_PROSE: Pin = Pin::new(
    Place::Argument("set_charter", "prose"),
    &["@kind:slug"],
    "An argument that resolves mentions teaches their wire spelling.",
);

const MENTION_JOURNAL_ENTRY: Pin = Pin::new(
    Place::Argument("journal", "entry"),
    &["@kind:slug"],
    "An argument that resolves mentions teaches their wire spelling.",
);

const MENTION_JOURNAL_FOCUS: Pin = Pin::new(
    Place::Argument("journal", "focus"),
    &["@kind:slug"],
    "An argument that resolves mentions teaches their wire spelling.",
);

const MENTION_AMEND_JOURNAL_ENTRY: Pin = Pin::new(
    Place::Argument("amend_journal", "entry"),
    &["@kind:slug"],
    "An argument that resolves mentions teaches their wire spelling.",
);

const MENTION_WRAP_SESSION_STORY: Pin = Pin::new(
    Place::Argument("wrap_session", "story"),
    &["@kind:slug"],
    "An argument that resolves mentions teaches their wire spelling.",
);

const MENTION_POST_MESSAGE_BODY: Pin = Pin::new(
    Place::Argument("post_message", "body"),
    &["@kind:slug"],
    "An argument that resolves mentions teaches their wire spelling.",
);

const MENTION_POST_MESSAGE_SUBJECT: Pin = Pin::new(
    Place::Argument("post_message", "subject"),
    &["@kind:slug"],
    "An argument that resolves mentions teaches their wire spelling.",
);

const MENTION_MARK_PROCESSED_NOTES: Pin = Pin::new(
    Place::Argument("mark_processed", "notes"),
    &["@kind:slug"],
    "An argument that resolves mentions teaches their wire spelling.",
);

const MENTION_EXAMPLE: Pin = Pin::new(
    Place::Essay,
    &[
        crate::orientation::essay::pins::MENTION_EXAMPLE,
        "@person:milhouse",
        "@person:nelson",
    ],
    "The worked example shows two resolvable mentions.",
);

const ROLE_GATE_START_HERE: Pin = Pin::new(
    Place::Tool("start_here"),
    &[
        crate::orientation::start_here::descriptions::pins::ROLE_GATE,
        "archive_entity",
    ],
    "The role-object gate explains who may act or restore the object.",
);

const ROLE_GATE_ARCHIVE_ENTITY: Pin = Pin::new(
    Place::Tool("archive_entity"),
    &[crate::memory::archive_entity::descriptions::pins::ROLE_GATE],
    "The role-object gate explains who may act or restore the object.",
);

const ROLE_GATE_RENAME_ENTITY: Pin = Pin::new(
    Place::Tool("rename_entity"),
    &[crate::memory::rename_entity::descriptions::pins::ROLE_GATE],
    "The role-object gate explains who may act or restore the object.",
);

const ROLE_GATE_MERGE_ENTITIES: Pin = Pin::new(
    Place::Tool("merge_entities"),
    &[crate::memory::merge_entities::descriptions::pins::ROLE_GATE],
    "The role-object gate explains who may act or restore the object.",
);

const CAPTURE_STALE_AFTER: Pin = Pin::new(
    Place::Argument("capture", "stale_after"),
    &[crate::memory::clauses::pins::STALE_AFTER_CLAUSE],
    "Both writes serve the shared day definition.",
);

const CAPTURE_HAPPENED_AT: Pin = Pin::new(
    Place::Argument("capture", "happened_at"),
    &[crate::memory::clauses::pins::HAPPENED_AT_CLAUSE],
    "Both writes serve the shared day definition.",
);

const UPDATE_FACT_STALE_AFTER: Pin = Pin::new(
    Place::Argument("update_fact", "stale_after"),
    &[crate::memory::clauses::pins::STALE_AFTER_CLAUSE],
    "Both writes serve the shared day definition.",
);

const UPDATE_FACT_HAPPENED_AT: Pin = Pin::new(
    Place::Argument("update_fact", "happened_at"),
    &[crate::memory::clauses::pins::HAPPENED_AT_CLAUSE],
    "Both writes serve the shared day definition.",
);

const WRAP_RESUME_NOTE: Pin = Pin::new(
    Place::ToolAfter(
        "wrap_session",
        crate::session::wrap_session::descriptions::pins::ROTATE_ANCHOR,
    ),
    &[
        crate::session::wrap_session::descriptions::pins::RESUME_NOTE,
        "lease",
    ],
    "The rotation explains when a quiet run is picked up.",
);

const JOURNAL_RESUME_NOTE: Pin = Pin::new(
    Place::Tool("journal"),
    &[crate::session::journal::descriptions::pins::RESUME_NOTE],
    "A journal names the resume note exception.",
);

const ESSAY_ROLE_LEASE: Pin = Pin::new(
    Place::Essay,
    &[crate::orientation::essay::pins::CLAIM_ROLE, "45 minutes"],
    "The role claim states its lease length.",
);

const ESSAY_IDENTITY: Pin = Pin {
    absent: &["is built into jojobot"],
    ..Pin::new(
        Place::Essay,
        &[crate::orientation::essay::pins::IDENTITY_LESSON],
        "An identity may be shipped as data.",
    )
};

const ESSAY_COMPACTION: Pin = Pin {
    absent: &["context reset"],
    ..Pin::new(
        Place::Essay,
        &[
            crate::orientation::essay::pins::CONTINUE_RUN,
            "compacted: true",
        ],
        "Compaction is reported on the same run.",
    )
};

const ESSAY_BEAT: Pin = Pin {
    absent: &["what you decided"],
    ..Pin::new(
        Place::Essay,
        &[crate::orientation::essay::pins::RECORD_BEAT],
        "A beat records what happened.",
    )
};

const JOURNAL_BEAT: Pin = Pin {
    absent: &["what you decided"],
    ..Pin::new(
        Place::Tool("journal"),
        &[crate::session::journal::descriptions::pins::JOURNAL_TONE],
        "The journal records a beat rather than a decision.",
    )
};

const CAPTURE_OTHER_THOUGHT: Pin = Pin::new(
    Place::Surface("capture"),
    &[
        crate::memory::capture::descriptions::pins::OTHER_BOT_THOUGHT,
        crate::memory::capture::descriptions::pins::OTHER_THOUGHT_SEAT,
    ],
    "Another writer creates an ordinary claim without spending the subject bot seat.",
);

const MERGE_OTHER_THOUGHT: Pin = Pin::new(
    Place::Surface("merge_entities"),
    &[
        crate::memory::merge_entities::descriptions::pins::MERGE_OWN_THOUGHT,
        crate::memory::merge_entities::descriptions::pins::MERGE_NO_SEAT,
    ],
    "A merge counts only the survivor bot own connection claims as thoughts.",
);

const BLOCKED_RECALL: Pin = Pin {
    absent: &["is an error"],
    ..Pin::new(
        Place::Tool("recall"),
        &["blocked"],
        "A miss teaches the blocked wire result rather than an error.",
    )
};

const BLOCKED_RETRACT: Pin = Pin {
    absent: &["is an error"],
    ..Pin::new(
        Place::Tool("retract"),
        &["blocked"],
        "A miss teaches the blocked wire result rather than an error.",
    )
};

const BLOCKED_UPDATE_ENTITY: Pin = Pin {
    absent: &["is an error"],
    ..Pin::new(
        Place::Tool("update_entity"),
        &["blocked"],
        "A miss teaches the blocked wire result rather than an error.",
    )
};

const BLOCKED_UPDATE_FACT: Pin = Pin {
    absent: &["is an error"],
    ..Pin::new(
        Place::Tool("update_fact"),
        &["blocked"],
        "A miss teaches the blocked wire result rather than an error.",
    )
};

const BLOCKED_MARK_PROCESSED: Pin = Pin {
    absent: &["is an error"],
    ..Pin::new(
        Place::Tool("mark_processed"),
        &["blocked"],
        "A miss teaches the blocked wire result rather than an error.",
    )
};

const BLOCKED_JOURNAL: Pin = Pin {
    absent: &["is an error"],
    ..Pin::new(
        Place::Tool("journal"),
        &["blocked"],
        "A miss teaches the blocked wire result rather than an error.",
    )
};

const BLOCKED_AMEND_JOURNAL: Pin = Pin {
    absent: &["is an error"],
    ..Pin::new(
        Place::Tool("amend_journal"),
        &["blocked"],
        "A miss teaches the blocked wire result rather than an error.",
    )
};

const BLOCKED_WRAP_SESSION: Pin = Pin {
    absent: &["is an error"],
    ..Pin::new(
        Place::Tool("wrap_session"),
        &["blocked"],
        "A miss teaches the blocked wire result rather than an error.",
    )
};

const BLOCKED_LIST_RUNS: Pin = Pin {
    absent: &["is an error"],
    ..Pin::new(
        Place::Tool("list_runs"),
        &["blocked"],
        "A miss teaches the blocked wire result rather than an error.",
    )
};

const BLOCKED_READ_MESSAGE: Pin = Pin {
    absent: &["is an error"],
    ..Pin::new(
        Place::Tool("read_message"),
        &["blocked"],
        "A miss teaches the blocked wire result rather than an error.",
    )
};

const BLOCKED_SET_CHARTER: Pin = Pin {
    absent: &["is an error"],
    ..Pin::new(
        Place::Tool("set_charter"),
        &["blocked"],
        "A miss teaches the blocked wire result rather than an error.",
    )
};

const BLOCKED_START_HERE: Pin = Pin {
    absent: &["is an error"],
    ..Pin::new(
        Place::Tool("start_here"),
        &["blocked"],
        "A miss teaches the blocked wire result rather than an error.",
    )
};

const SYNTHESIS_PROVENANCE: Pin = Pin::new(
    Place::EssayLine(crate::orientation::essay::pins::SYNTHESIS_RECIPE),
    &["inference"],
    "The synthesis recipe names its provenance within that same line.",
);

const POST_OPERATOR_ADDRESS: Pin = Pin::new(
    Place::Tool("post_message"),
    &[
        crate::mailboxes::post_message::descriptions::pins::OPERATOR_ADDRESS,
        "operator",
        "person:",
        "handle",
    ],
    "A post or code request opens the private person box.",
);

const POST_OPERATOR_TO: Pin = Pin::new(
    Place::Argument("post_message", "to"),
    &["operator", "person:"],
    "The recipient argument accepts the operator person handle.",
);

const READ_OPERATOR_BOX: Pin = Pin {
    case_sensitive: false,
    ..Pin::new(
        Place::Tool("read_message"),
        &["operator"],
        "A bot cannot open the operator box.",
    )
};

const LIST_OPERATOR_RECEIPT: Pin = Pin {
    near: Some(("operator", 120)),
    case_sensitive: false,
    ..Pin::new(
        Place::Tool("list_sent"),
        &["subject"],
        "The operator receipt lists the subject in its own 120-character window.",
    )
};

const REPORTS_TO_READ: Pin = Pin::new(
    Place::Tool("set_charter"),
    &["recall", "follow", "relation", "direction"],
    "The charter write names how to read the reverse reporting relation.",
);

const SID_JOURNAL: Pin = Pin {
    absent: &["`bot`", "`session`", "`sender`", "you booted as"],
    ..Pin::new(
        Place::Tool("journal"),
        &["`sid`"],
        "A session verb describes only the address it takes.",
    )
};

const SID_AMEND_JOURNAL: Pin = Pin {
    absent: &["`bot`", "`session`", "`sender`", "you booted as"],
    ..Pin::new(
        Place::Tool("amend_journal"),
        &["`sid`"],
        "A session verb describes only the address it takes.",
    )
};

const SID_WRAP_SESSION: Pin = Pin {
    absent: &["`bot`", "`session`", "`sender`", "you booted as"],
    ..Pin::new(
        Place::Tool("wrap_session"),
        &["`sid`"],
        "A session verb describes only the address it takes.",
    )
};

const SID_LIST_RUNS: Pin = Pin {
    absent: &["`bot`", "`session`", "`sender`", "you booted as"],
    ..Pin::new(
        Place::Tool("list_runs"),
        &["`sid`"],
        "A session verb describes only the address it takes.",
    )
};

const SID_READ_MAILBOX: Pin = Pin {
    absent: &["`bot`", "`session`", "`sender`", "you booted as"],
    ..Pin::new(
        Place::Tool("read_mailbox"),
        &["`sid`"],
        "A session verb describes only the address it takes.",
    )
};

const SID_POST_MESSAGE: Pin = Pin {
    absent: &["`bot`", "`session`", "`sender`", "you booted as"],
    ..Pin::new(
        Place::Tool("post_message"),
        &["`sid`"],
        "A session verb describes only the address it takes.",
    )
};

const ESSAY_SESSION_ADDRESS: Pin = Pin {
    absent: &["the identity that booted them"],
    ..Pin::new(
        Place::Essay,
        &[crate::orientation::essay::pins::SESSION_ADDRESS],
        "The carried sid joins connections into one run.",
    )
};

const ESSAY_SESSION_ARGUMENT_VALUE: Pin = Pin {
    near: Some((
        crate::orientation::essay::pins::SESSION_ADDRESS,
        crate::orientation::essay::pins::SESSION_ADDRESS.len(),
    )),
    ..Pin::new(
        Place::Essay,
        &["`sid`"],
        "The session-address clause names the wire argument independently of its source macro.",
    )
};

const ESSAY_WRITE_BEATS: Pin = Pin {
    absent: &["one per verb class you use"],
    ..Pin::new(
        Place::Essay,
        &[crate::orientation::essay::pins::READS_UNTALLIED],
        "Only writes add the server own beats.",
    )
};

const ESSAY_HANDOVER: Pin = Pin::new(
    Place::EssayBefore(crate::orientation::essay::pins::CONTINUE_RUN),
    &["wrap", "`sid`"],
    "The live handover before the quiet-run alternative uses a wrap.",
);

const ESSAY_RESUME_EXCEPTION: Pin = Pin::new(
    Place::Essay,
    &[crate::orientation::essay::pins::RESUME_EXCEPTION],
    "A resume note is the journal density exception.",
);

const ESSAY_STOPPED_RUN: Pin = Pin {
    absent: &["failure path"],
    ..Pin::new(
        Place::Essay,
        &[crate::orientation::essay::pins::STOPPED_SESSION],
        "An abandoned run stopped without ending and may resume normally.",
    )
};

const ESSAY_OWN_BOX: Pin = Pin::new(
    Place::Essay,
    &[
        crate::orientation::essay::pins::OWN_MAILBOX,
        crate::orientation::essay::pins::BOX_AFFORDANCE,
        "post_message",
    ],
    "The reader opens only its own box and writes to another.",
);

const CORE_HELD_AND_LIST: Pin = Pin::new(
    Place::Core,
    &[
        "`held_changed`",
        "`expected_revision`",
        "`claims_edited`",
        crate::orientation::essay::pins::LIST_KIND,
    ],
    "The core names changed held claims and the list kind.",
);

/// A place a caller reads before choosing a verb or filling an argument.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Place {
    Tool(&'static str),
    Argument(&'static str, &'static str),
    Core,
    Surface(&'static str),
    Essay,
    EssayBefore(&'static str),
    EssayLine(&'static str),
    ToolAfter(&'static str, &'static str),
    Schema(&'static str),
    ToolSentence(&'static str, &'static str),
    ArgumentClause(&'static str, &'static str, &'static str),
}

impl Place {
    fn text(self) -> String {
        match self {
            Self::Surface(verb) => crate::served::corpus::served_for(verb),
            Self::Essay => crate::orientation::essay::testing::orientation(),
            Self::EssayBefore(anchor) => crate::orientation::essay::testing::orientation()
                .split_once(anchor)
                .unwrap_or_else(|| panic!("the essay has no boundary {anchor:?}"))
                .0
                .to_string(),
            Self::EssayLine(anchor) => crate::orientation::essay::testing::orientation()
                .lines()
                .find(|line| line.contains(anchor))
                .unwrap_or_else(|| panic!("the essay has no line {anchor:?}"))
                .to_string(),
            Self::ToolAfter(verb, anchor) => tool_description(verb)
                .split_once(anchor)
                .unwrap_or_else(|| panic!("{verb} has no boundary {anchor:?}"))
                .1
                .to_string(),
            Self::Schema(verb) => {
                let tools = Jojobot::tool_router().list_all();
                let tool = tools
                    .iter()
                    .find(|tool| tool.name == verb)
                    .unwrap_or_else(|| panic!("the surface serves {verb}"));
                serde_json::to_string(&*tool.input_schema).expect("the schema serializes")
            }
            Self::ToolSentence(verb, anchor) => {
                let text = tool_description(verb);
                let rest = text
                    .split_once(anchor)
                    .unwrap_or_else(|| panic!("{verb} has no sentence at {anchor:?}"))
                    .1;
                rest.split_once(". ")
                    .map_or(rest, |(sentence, _)| sentence)
                    .to_string()
            }
            Self::ArgumentClause(verb, argument, clause) => {
                let text = argument_description(verb, argument);
                let paragraph = text
                    .split("\n\n")
                    .find(|paragraph| paragraph.contains(clause))
                    .unwrap_or_else(|| {
                        panic!("{verb}.{argument} has no paragraph with {clause:?}")
                    });
                let at = paragraph
                    .find(clause)
                    .expect("the clause is in the paragraph");
                paragraph[at..at + clause.len()].to_string()
            }
            Self::Core => crate::orientation::essay::ORIENTATION_CORE.to_string(),
            Self::Tool(verb) => tool_description(verb),
            Self::Argument(verb, argument) => argument_description(verb, argument),
        }
    }
}

/// A lesson's identifiers and scope; the incident record points at its constant.
#[derive(Clone, Copy)]
pub(crate) struct Pin {
    pub(crate) place: Place,
    pub(crate) present: &'static [&'static str],
    pub(crate) absent: &'static [&'static str],
    pub(crate) near: Option<(&'static str, usize)>,
    pub(crate) case_sensitive: bool,
    pub(crate) why: &'static str,
}

impl Pin {
    pub(crate) const fn new(
        place: Place,
        present: &'static [&'static str],
        why: &'static str,
    ) -> Self {
        Self {
            place,
            present,
            absent: &[],
            near: None,
            case_sensitive: true,
            why,
        }
    }
}

pub(crate) fn check(pins: &[(&str, Pin)]) {
    assert!(!pins.is_empty(), "no teaching pin was supplied");
    for (name, pin) in pins {
        let text = pin.place.text();
        assert!(!text.is_empty(), "{name}: {:?} is empty", pin.place);
        assert!(
            !pin.present.is_empty() || !pin.absent.is_empty(),
            "{name}: no assertion"
        );
        let text = if pin.case_sensitive {
            text
        } else {
            text.to_lowercase()
        };
        let text = match pin.near {
            Some((anchor, width)) => {
                let anchor = if pin.case_sensitive {
                    anchor.to_string()
                } else {
                    anchor.to_lowercase()
                };
                let at = text.find(&anchor).unwrap_or_else(|| {
                    panic!(
                        "{name}: {:?} has no scope {anchor:?}: {}",
                        pin.place, pin.why
                    )
                });
                text[at..].chars().take(width).collect::<String>()
            }
            None => text,
        };
        for token in pin.present {
            assert!(
                !token.is_empty(),
                "{name}: an empty identifier pins nothing"
            );
            // Named clauses are compared after the same window fill as their source.
            let expected = crate::windows::fill(token);
            let expected = if pin.case_sensitive {
                expected
            } else {
                expected.to_lowercase()
            };
            assert!(
                text.contains(&expected),
                "{name}: {:?} misses {token:?}: {}",
                pin.place,
                pin.why
            );
        }
        for token in pin.absent {
            let forbidden = if pin.case_sensitive {
                (*token).to_string()
            } else {
                token.to_lowercase()
            };
            assert!(
                !text.contains(&forbidden),
                "{name}: {:?} still says {token:?}: {}",
                pin.place,
                pin.why
            );
        }
    }
}

#[test]
fn teaching_pins() {
    check(&[
        (stringify!(MENTION_CAPTURE_CONTENT), MENTION_CAPTURE_CONTENT),
        (stringify!(MENTION_CAPTURE_DETAILS), MENTION_CAPTURE_DETAILS),
        (
            stringify!(MENTION_UPDATE_FACT_CONTENT),
            MENTION_UPDATE_FACT_CONTENT,
        ),
        (
            stringify!(MENTION_UPDATE_FACT_DETAILS),
            MENTION_UPDATE_FACT_DETAILS,
        ),
        (
            stringify!(MENTION_SET_CHARTER_PROSE),
            MENTION_SET_CHARTER_PROSE,
        ),
        (stringify!(MENTION_JOURNAL_ENTRY), MENTION_JOURNAL_ENTRY),
        (stringify!(MENTION_JOURNAL_FOCUS), MENTION_JOURNAL_FOCUS),
        (
            stringify!(MENTION_AMEND_JOURNAL_ENTRY),
            MENTION_AMEND_JOURNAL_ENTRY,
        ),
        (
            stringify!(MENTION_WRAP_SESSION_STORY),
            MENTION_WRAP_SESSION_STORY,
        ),
        (
            stringify!(MENTION_POST_MESSAGE_BODY),
            MENTION_POST_MESSAGE_BODY,
        ),
        (
            stringify!(MENTION_POST_MESSAGE_SUBJECT),
            MENTION_POST_MESSAGE_SUBJECT,
        ),
        (
            stringify!(MENTION_MARK_PROCESSED_NOTES),
            MENTION_MARK_PROCESSED_NOTES,
        ),
        (stringify!(MENTION_EXAMPLE), MENTION_EXAMPLE),
        (stringify!(ROLE_GATE_START_HERE), ROLE_GATE_START_HERE),
        (
            stringify!(ROLE_GATE_ARCHIVE_ENTITY),
            ROLE_GATE_ARCHIVE_ENTITY,
        ),
        (stringify!(ROLE_GATE_RENAME_ENTITY), ROLE_GATE_RENAME_ENTITY),
        (
            stringify!(ROLE_GATE_MERGE_ENTITIES),
            ROLE_GATE_MERGE_ENTITIES,
        ),
        (stringify!(CAPTURE_STALE_AFTER), CAPTURE_STALE_AFTER),
        (stringify!(CAPTURE_HAPPENED_AT), CAPTURE_HAPPENED_AT),
        (stringify!(UPDATE_FACT_STALE_AFTER), UPDATE_FACT_STALE_AFTER),
        (stringify!(UPDATE_FACT_HAPPENED_AT), UPDATE_FACT_HAPPENED_AT),
        (stringify!(WRAP_RESUME_NOTE), WRAP_RESUME_NOTE),
        (stringify!(JOURNAL_RESUME_NOTE), JOURNAL_RESUME_NOTE),
        (stringify!(ESSAY_ROLE_LEASE), ESSAY_ROLE_LEASE),
        (stringify!(ESSAY_IDENTITY), ESSAY_IDENTITY),
        (stringify!(ESSAY_COMPACTION), ESSAY_COMPACTION),
        (stringify!(ESSAY_BEAT), ESSAY_BEAT),
        (stringify!(JOURNAL_BEAT), JOURNAL_BEAT),
        (stringify!(CAPTURE_OTHER_THOUGHT), CAPTURE_OTHER_THOUGHT),
        (stringify!(MERGE_OTHER_THOUGHT), MERGE_OTHER_THOUGHT),
        (stringify!(BLOCKED_RECALL), BLOCKED_RECALL),
        (stringify!(BLOCKED_RETRACT), BLOCKED_RETRACT),
        (stringify!(BLOCKED_UPDATE_ENTITY), BLOCKED_UPDATE_ENTITY),
        (stringify!(BLOCKED_UPDATE_FACT), BLOCKED_UPDATE_FACT),
        (stringify!(BLOCKED_MARK_PROCESSED), BLOCKED_MARK_PROCESSED),
        (stringify!(BLOCKED_JOURNAL), BLOCKED_JOURNAL),
        (stringify!(BLOCKED_AMEND_JOURNAL), BLOCKED_AMEND_JOURNAL),
        (stringify!(BLOCKED_WRAP_SESSION), BLOCKED_WRAP_SESSION),
        (stringify!(BLOCKED_LIST_RUNS), BLOCKED_LIST_RUNS),
        (stringify!(BLOCKED_READ_MESSAGE), BLOCKED_READ_MESSAGE),
        (stringify!(BLOCKED_SET_CHARTER), BLOCKED_SET_CHARTER),
        (stringify!(BLOCKED_START_HERE), BLOCKED_START_HERE),
        (stringify!(SYNTHESIS_PROVENANCE), SYNTHESIS_PROVENANCE),
        (stringify!(POST_OPERATOR_ADDRESS), POST_OPERATOR_ADDRESS),
        (stringify!(POST_OPERATOR_TO), POST_OPERATOR_TO),
        (stringify!(READ_OPERATOR_BOX), READ_OPERATOR_BOX),
        (stringify!(LIST_OPERATOR_RECEIPT), LIST_OPERATOR_RECEIPT),
        (stringify!(REPORTS_TO_READ), REPORTS_TO_READ),
        (stringify!(SID_JOURNAL), SID_JOURNAL),
        (stringify!(SID_AMEND_JOURNAL), SID_AMEND_JOURNAL),
        (stringify!(SID_WRAP_SESSION), SID_WRAP_SESSION),
        (stringify!(SID_LIST_RUNS), SID_LIST_RUNS),
        (stringify!(SID_READ_MAILBOX), SID_READ_MAILBOX),
        (stringify!(SID_POST_MESSAGE), SID_POST_MESSAGE),
        (stringify!(ESSAY_SESSION_ADDRESS), ESSAY_SESSION_ADDRESS),
        (
            stringify!(ESSAY_SESSION_ARGUMENT_VALUE),
            ESSAY_SESSION_ARGUMENT_VALUE,
        ),
        (stringify!(ESSAY_WRITE_BEATS), ESSAY_WRITE_BEATS),
        (stringify!(ESSAY_HANDOVER), ESSAY_HANDOVER),
        (stringify!(ESSAY_RESUME_EXCEPTION), ESSAY_RESUME_EXCEPTION),
        (stringify!(ESSAY_STOPPED_RUN), ESSAY_STOPPED_RUN),
        (stringify!(ESSAY_OWN_BOX), ESSAY_OWN_BOX),
        (stringify!(CORE_HELD_AND_LIST), CORE_HELD_AND_LIST),
        (
            stringify!(CAPTURE_RECEIPT_ARGUMENT),
            CAPTURE_RECEIPT_ARGUMENT,
        ),
        (stringify!(UPDATE_RECEIPT_ARGUMENT), UPDATE_RECEIPT_ARGUMENT),
        (
            stringify!(CAPTURE_RECEIPT_READ_BACK),
            CAPTURE_RECEIPT_READ_BACK,
        ),
        (
            stringify!(UPDATE_RECEIPT_READ_BACK),
            UPDATE_RECEIPT_READ_BACK,
        ),
        (stringify!(CORE_STATUS_BAR), CORE_STATUS_BAR),
        (stringify!(MAILBOX_OTHER_RUN), MAILBOX_OTHER_RUN),
        (stringify!(MESSAGE_OTHER_RUN), MESSAGE_OTHER_RUN),
        (stringify!(POST_OTHER_RUN), POST_OTHER_RUN),
        (stringify!(WRAP_CLOSING_FOCUS), WRAP_CLOSING_FOCUS),
        (stringify!(RECALL_CLOSING_FOCUS), RECALL_CLOSING_FOCUS),
        (stringify!(MAILBOX_OMITTED_BODIES), MAILBOX_OMITTED_BODIES),
        (stringify!(SENT_CONTINUATION), SENT_CONTINUATION),
        (stringify!(CAPTURE_LISTS), CAPTURE_LISTS),
        (stringify!(UPDATE_LISTS), UPDATE_LISTS),
        (stringify!(CAPTURE_LIST_ADDITIONS), CAPTURE_LIST_ADDITIONS),
        (stringify!(UPDATE_LIST_ADDITIONS), UPDATE_LIST_ADDITIONS),
    ]);
}

const CLAIM_RULE_UPDATE: Pin = Pin::new(
    Place::Tool("update_fact"),
    &[crate::memory::clauses::pins::CLAIM_CHANGE_RULE],
    "An edit teaches the common rule for archive, retract and rewrite.",
);
const CLAIM_RULE_STATUS: Pin = Pin::new(
    Place::Argument("update_fact", "status"),
    &[crate::memory::clauses::pins::CLAIM_CHANGE_RULE],
    "Choosing a status teaches the same claim-change rule.",
);
const CLAIM_RULE_RETRACT: Pin = Pin::new(
    Place::Tool("retract"),
    &[crate::memory::clauses::pins::CLAIM_CHANGE_RULE],
    "Taking a claim back teaches the same claim-change rule.",
);

const CLAIM_RULE_CLEAR_EDGE: Pin = Pin::new(
    Place::Argument("update_fact", "clear_edge"),
    &[
        "archived",
        "capture",
        "derived_from",
        "retract",
        "shape",
        "object",
    ],
    "Clearing an edge keeps the archive-and-replace and retraction routes discoverable.",
);

#[test]
fn claim_change_rule_reaches_each_served_place() {
    check(&[
        (stringify!(CLAIM_RULE_UPDATE), CLAIM_RULE_UPDATE),
        (stringify!(CLAIM_RULE_STATUS), CLAIM_RULE_STATUS),
        (stringify!(CLAIM_RULE_RETRACT), CLAIM_RULE_RETRACT),
        (stringify!(CLAIM_RULE_CLEAR_EDGE), CLAIM_RULE_CLEAR_EDGE),
    ]);
}
