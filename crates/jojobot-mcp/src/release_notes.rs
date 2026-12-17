//! **jojobot tells each bot what a deploy changed.** A change bots can use ships
//! with a note, one file in the `release-notes/deploy-N/` folder of the deploy that ships it, written for the roles that run
//! here. At start, jojobot leaves ONE message in each bot's box listing the notes
//! that box has not been sent, from the system sender, so nobody relays them by
//! hand.
//!
//! **The ledger is on the bot.** Which notes a bot has been told is a fact about
//! the bot, kept by jojobot under [`RELEASE_NOTES_TOLD`] on one record of its own,
//! so a quarantine or a box repair cannot undo it (rule 493). A message still lists
//! the ids of the notes it carries on its last line, `Notes: a, b`: a bot that
//! holds no ledger yet, on a store written before it existed, is seeded once from
//! the messages that list them. A bot made by `add_entity` is told every note its
//! build ships and sent none, because a note is about a change the bot did not
//! live through. A restart sends nothing twice and writes nothing.
//!
//! The pass never stops a boot: a read or a post that fails warns, and the next
//! start sends what is still unsent.

use jojobot_domain::log::mail::Mail;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use jojobot_domain::clock::Clock;
use jojobot_domain::log::claims::{Reads, Writes};
use jojobot_domain::mailbox::{Guarded, NewMessage};
use jojobot_domain::memory::capacity::{ENGINE_RECORD, RELEASE_NOTES_RECORD};
use jojobot_domain::memory::review;
use jojobot_domain::memory::{
    EntityId, EntityKind, FactPatch, FactStatus, MemoryError, NewFact, RELEASE_NOTES_TOLD,
    REPORTS_TO,
};

/// **The sender of a message jojobot itself leaves.** Reserved by being no
/// handle: a session's messages are sent under its bot, and a bot's handle has a
/// kind in front of it. The edge derives a session's sender and never takes this
/// from a caller.
pub const SYSTEM_SENDER: &str = "jojobot";

/// The prefix of the last line of a message, which names the notes it carries.
const NOTES_LINE: &str = "Notes: ";

/// One note, read from its file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Note {
    /// The file's name without its extension. A note is sent by this.
    pub(crate) id: String,
    /// One line saying what the note is about.
    pub(crate) title: String,
    /// Who the note is for, by role or by kind of work.
    pub(crate) audience: String,
    /// The shape of the problem the note solves, in plain words.
    pub(crate) reach: String,
    /// Whether an existing call can now return less than it did.
    pub(crate) narrows: bool,
    /// What a bot can now do, an example, and what to do.
    pub(crate) body: String,
}

/// **The notes this build ships**, by id and text, in the order they are sent.
/// A file in a `release-notes/deploy-N/` folder that is not listed here is never sent, and a test
/// fails for it.
pub(crate) const SHIPPED: &[(&str, &str)] = &[
    (
        "a-bot-posts-to-the-operator-only-when-allowed",
        include_str!(
            "../release-notes/deploy-9.3.6/a-bot-posts-to-the-operator-only-when-allowed.md"
        ),
    ),
    (
        "write-receipts-no-longer-suggest-keys",
        include_str!("../release-notes/deploy-9.3.6/write-receipts-no-longer-suggest-keys.md"),
    ),
    (
        "a-start-needs-a-store-that-release-9-3-5-has-run",
        include_str!(
            "../release-notes/deploy-9.3.6/a-start-needs-a-store-that-release-9-3-5-has-run.md"
        ),
    ),
    (
        "a-start-stops-when-it-cannot-read-the-role-renewals",
        include_str!(
            "../release-notes/deploy-9.3.6/a-start-stops-when-it-cannot-read-the-role-renewals.md"
        ),
    ),
    (
        "search-says-when-recall-may-miss-a-write-too",
        include_str!(
            "../release-notes/deploy-9.3.6/search-says-when-recall-may-miss-a-write-too.md"
        ),
    ),
    (
        "the-store-metrics-time-each-family-as-reads-and-writes",
        include_str!(
            "../release-notes/deploy-9.3.6/the-store-metrics-time-each-family-as-reads-and-writes.md"
        ),
    ),
    (
        "a-required-agent-applies-to-every-boot",
        include_str!("../release-notes/deploy-9.3.6/a-required-agent-applies-to-every-boot.md"),
    ),
    (
        "wrap-session-closes-the-run-and-retires-its-key-together",
        include_str!(
            "../release-notes/deploy-9.3.6/wrap-session-closes-the-run-and-retires-its-key-together.md"
        ),
    ),
    (
        "a-journal-resend-returns-the-entry-it-wrote",
        include_str!(
            "../release-notes/deploy-9.3.6/a-journal-resend-returns-the-entry-it-wrote.md"
        ),
    ),
    (
        "wrap-and-journal-answers-name-a-thing-by-the-handle-it-wears-now",
        include_str!(
            "../release-notes/deploy-9.3.6/wrap-and-journal-answers-name-a-thing-by-the-handle-it-wears-now.md"
        ),
    ),
    (
        "mail-says-whether-the-posting-run-ended",
        include_str!("../release-notes/deploy-9.3.6/mail-says-whether-the-posting-run-ended.md"),
    ),
    (
        "a-run-that-never-wrote-is-picked-up-by-its-key-after-a-restart",
        include_str!(
            "../release-notes/deploy-9.3.6/a-run-that-never-wrote-is-picked-up-by-its-key-after-a-restart.md"
        ),
    ),
    (
        "read-document-says-when-an-offset-is-past-the-end",
        include_str!(
            "../release-notes/deploy-9.3.6/read-document-says-when-an-offset-is-past-the-end.md"
        ),
    ),
    (
        "token-saving-tightens-the-layer-budget",
        include_str!("../release-notes/deploy-9.3.6/token-saving-tightens-the-layer-budget.md"),
    ),
    (
        "the-things-that-missed-a-key-are-a-list",
        include_str!("../release-notes/deploy-9.3.6/the-things-that-missed-a-key-are-a-list.md"),
    ),
    (
        "the-instance-unread-block-is-gone-from-write-receipts",
        include_str!(
            "../release-notes/deploy-9.3.5/the-instance-unread-block-is-gone-from-write-receipts.md"
        ),
    ),
    (
        "a-write-is-refused-while-the-state-cannot-answer-its-guards",
        include_str!(
            "../release-notes/deploy-9.3.5/a-write-is-refused-while-the-state-cannot-answer-its-guards.md"
        ),
    ),
    (
        "a-star-is-refused-when-the-seats-of-the-bot-cannot-be-read",
        include_str!(
            "../release-notes/deploy-9.3.5/a-star-is-refused-when-the-seats-of-the-bot-cannot-be-read.md"
        ),
    ),
    (
        "a-failed-read-is-named-on-the-receipt-of-a-write-that-landed",
        include_str!(
            "../release-notes/deploy-9.3.5/a-failed-read-is-named-on-the-receipt-of-a-write-that-landed.md"
        ),
    ),
    (
        "the-projects-skill-teaches-the-refusal-of-a-finish-over-an-unmet-need",
        include_str!(
            "../release-notes/deploy-9.3.5/the-projects-skill-teaches-the-refusal-of-a-finish-over-an-unmet-need.md"
        ),
    ),
    (
        "a-need-is-written-on-the-work-that-waits-and-read-from-both-ends",
        include_str!(
            "../release-notes/deploy-9.3.5/a-need-is-written-on-the-work-that-waits-and-read-from-both-ends.md"
        ),
    ),
    (
        "the-memory-rail-of-the-store-metrics-is-gone",
        include_str!(
            "../release-notes/deploy-9.3.5/the-memory-rail-of-the-store-metrics-is-gone.md"
        ),
    ),
    (
        "a-key-filter-over-a-merge-loop-is-named-as-damage",
        include_str!(
            "../release-notes/deploy-9.3.5/a-key-filter-over-a-merge-loop-is-named-as-damage.md"
        ),
    ),
    (
        "a-post-is-refused-when-its-citations-cannot-be-checked",
        include_str!(
            "../release-notes/deploy-9.3.5/a-post-is-refused-when-its-citations-cannot-be-checked.md"
        ),
    ),
    (
        "a-key-an-older-build-shipped-is-dropped-at-boot",
        include_str!(
            "../release-notes/deploy-9.3.5/a-key-an-older-build-shipped-is-dropped-at-boot.md"
        ),
    ),
    (
        "a-reason-of-retract-and-merge-is-screened-like-a-claim",
        include_str!(
            "../release-notes/deploy-9.3.5/a-reason-of-retract-and-merge-is-screened-like-a-claim.md"
        ),
    ),
    (
        "each-node-of-the-dependency-picture-carries-its-status-and-waits",
        include_str!(
            "../release-notes/deploy-9.3.5/each-node-of-the-dependency-picture-carries-its-status-and-waits.md"
        ),
    ),
    (
        "a-role-claim-is-judged-against-the-newest-heartbeat",
        include_str!(
            "../release-notes/deploy-9.3.5/a-role-claim-is-judged-against-the-newest-heartbeat.md"
        ),
    ),
    (
        "the-ledger-tables-are-dropped-only-over-the-rows-the-log-holds",
        include_str!(
            "../release-notes/deploy-9.3.5/the-ledger-tables-are-dropped-only-over-the-rows-the-log-holds.md"
        ),
    ),
    (
        "a-role-claim-keeps-the-runs-boot-agent",
        include_str!("../release-notes/deploy-9.3.3.1/a-role-claim-keeps-the-runs-boot-agent.md"),
    ),
    (
        "a-live-run-can-report-compaction-with-its-agent",
        include_str!(
            "../release-notes/deploy-9.3.3.1/a-live-run-can-report-compaction-with-its-agent.md"
        ),
    ),
    (
        "snapshots-follow-event-count-and-shape-changes-log-info",
        include_str!(
            "../release-notes/deploy-9.3.3.1/snapshots-follow-event-count-and-shape-changes-log-info.md"
        ),
    ),
    (
        "shadow-settings-are-ignored",
        include_str!("../release-notes/deploy-9.3.3.1/shadow-settings-are-ignored.md"),
    ),
    (
        "shadow-comparison-metrics-are-gone",
        include_str!("../release-notes/deploy-9.3.3.1/shadow-comparison-metrics-are-gone.md"),
    ),
    (
        "sql-deletion-does-not-change-the-served-log",
        include_str!(
            "../release-notes/deploy-9.3.3.1/sql-deletion-does-not-change-the-served-log.md"
        ),
    ),
    (
        "a-bot-can-be-marked-to-claim-its-role-only-with-an-agent",
        include_str!(
            "../release-notes/deploy-9.3.3.1/a-bot-can-be-marked-to-claim-its-role-only-with-an-agent.md"
        ),
    ),
    (
        "a-bots-new-thing-sits-under-that-bot",
        include_str!("../release-notes/deploy-9.3.3/a-bots-new-thing-sits-under-that-bot.md"),
    ),
    (
        "a-capture-receipt-carries-one-suggestion",
        include_str!("../release-notes/deploy-9.3.3/a-capture-receipt-carries-one-suggestion.md"),
    ),
    (
        "a-capture-receipt-ranks-its-teaching",
        include_str!("../release-notes/deploy-9.3.3/a-capture-receipt-ranks-its-teaching.md"),
    ),
    (
        "a-clear-sent-to-an-older-claim-leaves-the-newer-value",
        include_str!(
            "../release-notes/deploy-9.3.3/a-clear-sent-to-an-older-claim-leaves-the-newer-value.md"
        ),
    ),
    (
        "a-folded-thing-takes-no-edit-and-no-page",
        include_str!("../release-notes/deploy-9.3.3/a-folded-thing-takes-no-edit-and-no-page.md"),
    ),
    (
        "a-numbered-mention-that-names-nothing-is-kept-as-written",
        include_str!(
            "../release-notes/deploy-9.3.3/a-numbered-mention-that-names-nothing-is-kept-as-written.md"
        ),
    ),
    (
        "a-replaced-message-is-final-and-never-delivered",
        include_str!(
            "../release-notes/deploy-9.3.3/a-replaced-message-is-final-and-never-delivered.md"
        ),
    ),
    (
        "a-thing-you-already-hold-comes-back-as-its-handle",
        include_str!(
            "../release-notes/deploy-9.3.3/a-thing-you-already-hold-comes-back-as-its-handle.md"
        ),
    ),
    (
        "a-wrap-rotation-needs-a-new-runtime-agent",
        include_str!("../release-notes/deploy-9.3.3/a-wrap-rotation-needs-a-new-runtime-agent.md"),
    ),
    (
        "a-manager-asks-for-a-bot-with-a-request-record",
        include_str!(
            "../release-notes/deploy-9.3.2.1/a-manager-asks-for-a-bot-with-a-request-record.md"
        ),
    ),
    (
        "a-plan-names-what-it-could-not-read",
        include_str!("../release-notes/deploy-9.3.2.1/a-plan-names-what-it-could-not-read.md"),
    ),
    (
        "blank-value-takes-the-key-off",
        include_str!("../release-notes/deploy-9.3.2/blank-value-takes-the-key-off.md"),
    ),
    (
        "boot-names-rules-off-the-tree",
        include_str!("../release-notes/deploy-9.3.2/boot-names-rules-off-the-tree.md"),
    ),
    (
        "checklist-entry-naming-one-card-links-it",
        include_str!("../release-notes/deploy-9.3.2/checklist-entry-naming-one-card-links-it.md"),
    ),
    (
        "clear-goes-to-the-claim-that-backs-the-key",
        include_str!("../release-notes/deploy-9.3.2/clear-goes-to-the-claim-that-backs-the-key.md"),
    ),
    (
        "key-history-names-writer-and-run",
        include_str!("../release-notes/deploy-9.3.2/key-history-names-writer-and-run.md"),
    ),
    (
        "mail-to-the-operator-shows-to-its-writer",
        include_str!("../release-notes/deploy-9.3.2.1/mail-to-the-operator-shows-to-its-writer.md"),
    ),
    (
        "recall-counted-counts-what-sits-under-each-object",
        include_str!(
            "../release-notes/deploy-9.3.2/recall-counted-counts-what-sits-under-each-object.md"
        ),
    ),
    (
        "recall-names-an-unreadable-thing",
        include_str!("../release-notes/deploy-9.3.2/recall-names-an-unreadable-thing.md"),
    ),
    (
        "reply-closes-the-message-it-answers",
        include_str!("../release-notes/deploy-9.3.3/reply-closes-the-message-it-answers.md"),
    ),
    (
        "watchbot-wakes-idle-lines",
        include_str!("../release-notes/deploy-9.3.1.3/watchbot-wakes-idle-lines.md"),
    ),
    (
        "declare-type-needs-a-session",
        include_str!("../release-notes/deploy-9.3.1.3/declare-type-needs-a-session.md"),
    ),
    (
        "edge-types-use-writable-tokens",
        include_str!("../release-notes/deploy-9.3.1/edge-types-use-writable-tokens.md"),
    ),
    (
        "memory-write-receipts",
        include_str!("../release-notes/deploy-9.3.1/memory-write-receipts.md"),
    ),
    (
        "mail-visible-down-the-chart",
        include_str!("../release-notes/deploy-9.3/mail-visible-down-the-chart.md"),
    ),
    (
        "search-matching-passages",
        include_str!("../release-notes/deploy-9.3/search-matching-passages.md"),
    ),
    (
        "list-read-pages-and-counts-ticks",
        include_str!("../release-notes/deploy-9/list-read-pages-and-counts-ticks.md"),
    ),
    (
        "many-entries-or-ticks-in-one-call",
        include_str!("../release-notes/deploy-9/many-entries-or-ticks-in-one-call.md"),
    ),
    (
        "rhythm-on-the-calendar",
        include_str!("../release-notes/deploy-9/rhythm-on-the-calendar.md"),
    ),
    (
        "trip-is-a-kind",
        include_str!("../release-notes/deploy-9/trip-is-a-kind.md"),
    ),
    (
        "defrag-ships-a-charter",
        include_str!("../release-notes/deploy-9/defrag-ships-a-charter.md"),
    ),
    (
        "release-notes",
        include_str!("../release-notes/deploy-9/release-notes.md"),
    ),
    (
        "closing-mail-costs-what-reading-costs",
        include_str!("../release-notes/deploy-9.2.4/closing-mail-costs-what-reading-costs.md"),
    ),
    (
        "recall-narrows-records-and-pages",
        include_str!("../release-notes/deploy-9.2.4/recall-narrows-records-and-pages.md"),
    ),
    (
        "a-field-value-naming-a-handle-is-a-link",
        include_str!("../release-notes/deploy-9.2.4/a-field-value-naming-a-handle-is-a-link.md"),
    ),
];

/// **Whether a folder name is one a release files its notes under**: `deploy-`
/// and the release's number as its tag writes it, `9` or `9.2.4`, never an empty
/// part. Only the case over the notes directory asks.
#[cfg(test)]
fn is_a_deploy_folder(name: &str) -> bool {
    name.strip_prefix("deploy-").is_some_and(|number| {
        number
            .split('.')
            .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit()))
    })
}

/// The three parts every note holds, in the order it holds them.
const SECTIONS: [&str; 3] = ["What you can now do", "Example", "What to do"];

/// **The openings of a `for:` line that name who uses a feature already.** A note
/// is aimed at the bots that would benefit, and a bot that does not use the
/// feature reads "for: every bot that keeps lists" as "not me" (rule 603).
const CURRENT_USE_OPENINGS: [&str; 5] = [
    "bots that ",
    "every bot that ",
    "any bot that ",
    "all bots that ",
    "each bot that ",
];

/// What a message says first about a note that narrows a call.
const NARROWS_LEAD: &str = "An existing call can now return less than it did.";

/// **A note read from its text**, or the reason it is not one: the headers
/// `title:`, `for:` (who would benefit, never who uses the feature already),
/// `reach_for_it_when:` (the shape of the problem, in plain words with no feature
/// name) and `miss:` (what a bot that never read the note would do worse, in one
/// line), and optionally `narrows: true` (an existing call can now return less),
/// a blank line, then the three sections. A note that breaks
/// the shape is refused whole, because a message built from half of one would be
/// sent and never corrected.
pub(crate) fn parse(id: &str, text: &str) -> Result<Note, String> {
    if id.is_empty()
        || !id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    {
        return Err(format!("the id '{id}' is not a lowercase slug"));
    }
    let (head, body) = text
        .split_once("\n\n")
        .ok_or_else(|| format!("note '{id}' has no blank line after its headers"))?;
    let mut title = None;
    let mut audience = None;
    let mut miss = None;
    let mut reach = None;
    let mut narrows = false;
    for line in head.lines() {
        match line.split_once(':') {
            Some(("title", value)) => title = Some(value.trim().to_string()),
            Some(("for", value)) => audience = Some(value.trim().to_string()),
            Some(("miss", value)) => miss = Some(value.trim().to_string()),
            Some(("reach_for_it_when", value)) => reach = Some(value.trim().to_string()),
            Some(("narrows", value)) if value.trim() == "true" => narrows = true,
            Some(("narrows", value)) => {
                return Err(format!(
                    "note '{id}' has narrows: {}, and the only value is true",
                    value.trim()
                ));
            }
            _ => {
                return Err(format!(
                    "note '{id}' has a header that is not title, for, reach_for_it_when, narrows or miss: {line}"
                ));
            }
        }
    }
    let title = title
        .filter(|t| !t.is_empty())
        .ok_or_else(|| format!("note '{id}' has no title"))?;
    let audience = audience
        .filter(|a| !a.is_empty())
        .ok_or_else(|| format!("note '{id}' says nobody it is for"))?;
    let lowered = audience.to_lowercase();
    if CURRENT_USE_OPENINGS
        .iter()
        .any(|opening| lowered.starts_with(opening))
    {
        return Err(format!(
            "note '{id}' says it is for the bots that use the feature already: '{audience}'. \
             Say who would benefit"
        ));
    }
    let reach = reach.filter(|r| !r.is_empty()).ok_or_else(|| {
        format!("note '{id}' has no reach_for_it_when, the shape of the problem it solves")
    })?;
    // **A note says what a bot that never read it would miss**: a change no bot
    // would notice is not worth a message (rule 603).
    miss.filter(|m| !m.is_empty()).ok_or_else(|| {
        format!("note '{id}' says nothing about what a bot that never read it would miss")
    })?;
    // The three headings, each a whole line, in order.
    let mut headings = body.lines().filter(|line| line.starts_with("## "));
    for section in SECTIONS {
        if headings.next() != Some(&format!("## {section}")) {
            return Err(format!("note '{id}' has no '{section}' section, in order"));
        }
    }
    if headings.next().is_some() {
        return Err(format!("note '{id}' has a section after the three"));
    }
    if body.lines().any(|line| line.starts_with(NOTES_LINE)) {
        return Err(format!(
            "note '{id}' has a line that starts like the line that names the notes"
        ));
    }
    let note = Note {
        id: id.to_string(),
        title,
        audience,
        reach,
        narrows,
        body: body.trim().to_string(),
    };
    // **A title its own mail would refuse is refused here**, where the case over
    // the shipped notes reads it: posted, it would fail at every start and no bot
    // would ever be told.
    jojobot_domain::mailbox::validate_subject(Some(&subject(&[&note], Some((99, 99)))))
        .map_err(|why| format!("note '{id}' has a title its own mail refuses: {why}"))?;
    Ok(note)
}

/// **Every shipped note, read.** A note that does not read is warned about and
/// left out, so one bad file cannot stop the rest from being sent.
fn read_all(source: &[(&str, &str)]) -> Vec<Note> {
    let mut notes: Vec<Note> = Vec::new();
    for (id, text) in source {
        match parse(id, text) {
            Ok(note) if notes.iter().any(|seen| seen.id == note.id) => {
                tracing::warn!(note = %note.id, "RELEASE NOTE LISTED TWICE — the second is not sent");
            }
            Ok(note) => notes.push(note),
            Err(why) => tracing::warn!(note = %id, %why, "RELEASE NOTE UNREADABLE — not sent"),
        }
    }
    notes
}

/// **The message for these notes** to one bot: what it is and who it is from, each
/// note, the line naming the bot's manager when it has one, and the line that
/// names the notes, which is what a later start reads.
fn message_body(notes: &[&Note], manager: Option<&str>) -> String {
    let mut body = String::from(
        "This message comes from jojobot itself, not from a bot. It says what changed in the \
         software you run on. jojobot has no box, so a post addressed to `jojobot` is refused \
         and writes nothing.",
    );
    if let Some(manager) = manager {
        body.push_str(&format!(
            " Take questions about what a note means for your work to your manager, @{manager}."
        ));
    }
    for note in notes {
        body.push_str(&format!(
            "\n\n# {}\nFor: {}\nReach for it when: {}\n\n",
            note.title, note.audience, note.reach
        ));
        if note.narrows {
            body.push_str(NARROWS_LEAD);
            body.push_str("\n\n");
        }
        body.push_str(&note.body);
    }
    let ids: Vec<&str> = notes.iter().map(|note| note.id.as_str()).collect();
    body.push_str(&format!("\n\n{NOTES_LINE}{}", ids.join(", ")));
    body
}

/// The subject of a message that carries these notes. A start that sends several
/// messages numbers them, so two with the same count of notes can be told apart.
fn subject(notes: &[&Note], part: Option<(usize, usize)>) -> String {
    let subject = match notes {
        [only] => format!("What changed: {}", only.title),
        _ => format!("What changed: {} notes", notes.len()),
    };
    match part {
        Some((at, of)) => format!("{subject} ({at} of {of})"),
        None => subject,
    }
}

/// **The ids of the notes a message lists**, read off its last line.
fn listed(body: &str) -> BTreeSet<String> {
    body.trim_end()
        .lines()
        .last()
        .and_then(|line| line.strip_prefix(NOTES_LINE))
        .map(|ids| ids.split(',').map(|id| id.trim().to_string()).collect())
        .unwrap_or_default()
}

/// **The ids of every note this build ships that reads.**
pub(crate) fn shipped_ids() -> BTreeSet<String> {
    read_all(SHIPPED).into_iter().map(|note| note.id).collect()
}

/// **The notes a bot's ledger holds**, or `None` for a bot that holds none yet.
fn ledger_of(fields: &BTreeMap<String, String>) -> Option<BTreeSet<String>> {
    fields.get(RELEASE_NOTES_TOLD).map(|ids| {
        ids.split(',')
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .map(str::to_string)
            .collect()
    })
}

/// **What a bot has been told, and so what its box is owed**: the notes its ledger
/// holds and the notes the system's messages in its box list. A note in the box is
/// told whether or not the write that records it landed, so a ledger write that
/// failed is recovered from the box at the next start (rule 498: the one place
/// this is decided).
fn told(ledger: Option<&BTreeSet<String>>, mailed: Option<&BTreeSet<String>>) -> BTreeSet<String> {
    ledger
        .into_iter()
        .chain(mailed)
        .flatten()
        .cloned()
        .collect()
}

/// **Write a bot's ledger** onto the one record jojobot keeps for it, rewritten in
/// place when it exists. The record takes no slot and is not one of the bot's
/// rules (see [`RELEASE_NOTES_RECORD`]). A ledger that already says this writes
/// nothing.
pub(crate) async fn record_told(
    writes: &Writes,
    reads: &Reads,
    bot: &EntityId,
    told: &BTreeSet<String>,
    day: jiff::civil::Date,
) -> Result<(), MemoryError> {
    let value = ledger_text(told);
    let standing = reads.recall(bot).await?.into_iter().find(|fact| {
        fact.status == FactStatus::Active && review::is_release_notes_record(&fact.fields)
    });
    match standing {
        Some(record) if record.fields.get(RELEASE_NOTES_TOLD) == Some(&value) => Ok(()),
        Some(record) => writes
            .update_fact(
                &record.address(),
                FactPatch {
                    fields: [(RELEASE_NOTES_TOLD.to_string(), value)].into(),
                    sets: [RELEASE_NOTES_TOLD.to_string()].into(),
                    ..Default::default()
                },
                bot,
            )
            .await
            .map(|_| ()),
        None => writes
            .capture(ledger_record(bot, told, day))
            .await
            .map(|_| ()),
    }
}

/// **The ledger as a value**: the ids, comma-joined, as the key holds them.
pub(crate) fn ledger_text(told: &BTreeSet<String>) -> String {
    told.iter().cloned().collect::<Vec<_>>().join(", ")
}

/// **The record that carries a bot's ledger**, labelled as jojobot's own so it is
/// no rule of the bot. A bot is made with it as its first claim when the call
/// sets nothing (see `add_entity`).
pub(crate) fn ledger_record(
    bot: &EntityId,
    told: &BTreeSet<String>,
    day: jiff::civil::Date,
) -> NewFact {
    NewFact {
        fields: [
            (ENGINE_RECORD.to_string(), RELEASE_NOTES_RECORD.to_string()),
            (RELEASE_NOTES_TOLD.to_string(), ledger_text(told)),
        ]
        .into(),
        sets: [RELEASE_NOTES_TOLD.to_string()].into(),
        ..NewFact::about(
            bot.clone(),
            "jojobot keeps here the release notes this bot has been told.".to_string(),
            day,
        )
    }
}

/// **Send each bot the notes this build ships and its box has not been sent.**
/// The binary spawns it once the listener is open, and the story harness calls it
/// when it serves.
pub async fn send_unsent_notes(
    writes: &Writes,
    reads: &Reads,
    mailboxes: &Arc<Mail>,
    clock: &Clock,
) {
    send_from(SHIPPED, writes, reads, mailboxes, clock).await;
    // **The pass ends with a line of its own**, so a caller that reads the log can
    // tell the notes are in the boxes and the ledgers are written.
    tracing::info!("release notes pass finished");
}

/// [`send_unsent_notes`] over the notes it is given, so a case can ship others.
///
/// **The ledger it keeps for each bot is jojobot's own capture**, decided by the
/// store with the job of the engine's writes.
pub(crate) async fn send_from(
    source: &[(&str, &str)],
    writes: &Writes,
    reads: &Reads,
    mailboxes: &Arc<Mail>,
    clock: &Clock,
) {
    jojobot_domain::log::claims::job::within(
        crate::memory::capture_job::engine_capture_job(clock),
        send_each(source, writes, reads, mailboxes, clock),
    )
    .await;
}

async fn send_each(
    source: &[(&str, &str)],
    writes: &Writes,
    reads: &Reads,
    mailboxes: &Arc<Mail>,
    clock: &Clock,
) {
    let notes = read_all(source);
    if notes.is_empty() {
        return;
    }
    // Every read is made once, and a failed one ends the pass: sending on a ledger
    // that could not be read would send twice.
    let bots = match reads.list_entities(Some(EntityKind::BOT)).await {
        Ok(bots) => bots,
        Err(e) => {
            tracing::warn!(error = %e, "RELEASE NOTES NOT SENT — the bots could not be listed");
            return;
        }
    };
    let boxes = match mailboxes.list_mailboxes().await {
        Ok(boxes) => boxes,
        Err(e) => {
            tracing::warn!(error = %e, "RELEASE NOTES NOT SENT — the boxes could not be listed");
            return;
        }
    };
    let sent = match mailboxes.sent_by(&[SYSTEM_SENDER]).await {
        Ok(sent) => sent,
        Err(e) => {
            tracing::warn!(error = %e, "RELEASE NOTES NOT SENT — what was sent could not be read");
            return;
        }
    };
    let mut mailed: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for message in &sent {
        mailed
            .entry(message.mailbox.as_str().to_string())
            .or_default()
            .extend(listed(&message.body));
    }
    let day = clock.today_in(&jiff::tz::TimeZone::UTC);
    for bot in bots.iter().filter(|bot| bot.browsable()) {
        // A bot's own box, found by its owner and never made here: a bot without
        // one is a boot that has not healed it, and the next start sends.
        let Some(mailbox) = boxes.iter().find(|held| held.owner == bot.id) else {
            tracing::warn!(bot = %bot.id, "no release notes sent — the bot has no box yet");
            continue;
        };
        let fields = match reads.fields(&bot.id).await {
            Ok(fields) => fields,
            Err(e) => {
                tracing::warn!(bot = %bot.id, error = %e, "no release notes sent — the bot could not be read");
                continue;
            }
        };
        let ledger = ledger_of(&fields);
        let mut told = told(ledger.as_ref(), mailed.get(mailbox.name.as_str()));
        // A note that narrows a call comes first, so it leads the first message.
        let mut unsent: Vec<&Note> = notes
            .iter()
            .filter(|note| !told.contains(&note.id))
            .collect();
        unsent.sort_by_key(|note| !note.narrows);
        if unsent.is_empty() {
            keep_ledger(writes, reads, &bot.id, ledger.as_ref(), &told, day).await;
            continue;
        }
        let manager = fields.get(REPORTS_TO).cloned();
        let compose = |batch: &[&Note], part: Option<(usize, usize)>| NewMessage {
            mailbox: mailbox.name.clone(),
            body: message_body(batch, manager.as_deref()),
            subject: Some(subject(batch, part)),
            sender: SYSTEM_SENDER.to_string(),
            sent_at: clock.now(),
            in_reply_to: None,
            supersedes: None,
            sender_mail_waiting_at_send: None,
            posted_by_session: None,
        };
        // **Every unsent note is sent at this start**, in as many messages as it
        // takes, each holding as many whole notes as one message can be handed
        // whole. A note longer than any message is skipped with a warning and the
        // rest are still sent. A batch is measured with the widest part its
        // subject can carry, because the part counts against the room and is not
        // known until every batch is planned.
        let mut batches: Vec<&[&Note]> = Vec::new();
        let mut rest: &[&Note] = &unsent;
        while !rest.is_empty() {
            let mut count = rest.len();
            while count > 0
                && crate::mailboxes::post_message::body_room_beyond(&compose(
                    &rest[..count],
                    Some((99, 99)),
                ))
                .is_some()
            {
                count -= 1;
            }
            if count == 0 {
                tracing::warn!(bot = %bot.id, note = %rest[0].id, "no release note sent — the note is longer than a message can be");
                rest = &rest[1..];
                continue;
            }
            batches.push(&rest[..count]);
            rest = &rest[count..];
        }
        let parts = batches.len();
        for (at, batch) in batches.iter().enumerate() {
            // **A post that does not land names the notes it carried**, so the line
            // says which note to fix as well as why.
            let carried = batch
                .iter()
                .map(|note| note.id.as_str())
                .collect::<Vec<_>>()
                .join(",");
            let part = (parts > 1).then_some((at + 1, parts));
            match mailboxes.post_message(compose(batch, part)).await {
                Ok(Guarded::Written(_)) => {
                    tracing::info!(bot = %bot.id, notes = batch.len(), "release notes sent");
                    told.extend(batch.iter().map(|note| note.id.clone()));
                }
                Ok(_) => {
                    tracing::warn!(bot = %bot.id, notes = %carried, "release notes not sent — the post was blocked");
                    break;
                }
                Err(e) => {
                    tracing::warn!(bot = %bot.id, notes = %carried, error = %e, "release notes not sent — the post failed");
                    break;
                }
            }
        }
        keep_ledger(writes, reads, &bot.id, ledger.as_ref(), &told, day).await;
    }
}

/// **Write the ledger when it is not what the bot holds.** A write that fails
/// warns: the notes it would record are in the box, and the next start seeds
/// from them again.
async fn keep_ledger(
    writes: &Writes,
    reads: &Reads,
    bot: &EntityId,
    held: Option<&BTreeSet<String>>,
    told: &BTreeSet<String>,
    day: jiff::civil::Date,
) {
    // A bot told nothing yet holds no ledger rather than an empty one.
    if held == Some(told) || (held.is_none() && told.is_empty()) {
        return;
    }
    if let Err(e) = record_told(writes, reads, bot, told, day).await {
        tracing::warn!(bot = %bot, error = %e, "the release notes a bot was told were not recorded");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::Served;

    use jojobot_domain::mailbox::{MailboxName, Message};
    use jojobot_domain::memory::{EntityId, NewEntity, NewFact};

    const ONE: &str = "title: Homer's list can be ticked\nfor: roles whose steps live in prose\nreach_for_it_when: you keep ordered steps as prose\nmiss: Ticks stay unmarked.\n\n## What you can now do\n\nTick an entry.\n\n## Example\n\nHomer ticks the tent.\n\n## What to do\n\nUpdate your process.";
    const TWO: &str = "title: Marge reads her own history\nfor: roles that want their own past\nreach_for_it_when: you cannot find the runs you made\nmiss: History goes unread.\n\n## What you can now do\n\nRead a run.\n\n## Example\n\nMarge reads run one.\n\n## What to do\n\nAsk your manager.";
    const THREE: &str = "title: Bart sends a note\nfor: every bot\nreach_for_it_when: you send a note nobody reads\nmiss: Notes go unsent.\n\n## What you can now do\n\nSend it.\n\n## Example\n\nBart sends it.\n\n## What to do\n\nRead it.";

    /// The handle a pass writes through, over the port the case holds.
    fn writes_for(memory: &Served) -> Writes {
        memory.writes.clone()
    }

    /// The reads a pass makes, over the State the store lends.
    fn reads_for(memory: &Served) -> Reads {
        memory.reads.clone()
    }

    fn ports() -> (Served, Arc<Mail>) {
        let memory = Served::bare();
        let mail = memory.mail.clone();
        (memory, mail)
    }

    /// A bot with its box, the two made together as the software makes them.
    async fn a_bot(memory: &Served, mailboxes: &Arc<Mail>, slug: &str) -> EntityId {
        let id = EntityId(format!("bot:{slug}"));
        memory
            .writes
            .add_entity(NewEntity::new(id.clone(), slug, "user-named"))
            .await
            .expect("add ok")
            .written()
            .expect("an empty board blocks nothing");
        mailboxes
            .create_mailbox(&MailboxName(slug.to_string()), &id, None)
            .await
            .expect("the box opens");
        id
    }

    async fn reports_to(memory: &Served, bot: &EntityId, manager: &EntityId) {
        let mut fact = NewFact::about(
            bot.clone(),
            format!("{bot} reports to {manager}"),
            jiff::civil::date(2026, 10, 1),
        );
        fact.fields.insert(REPORTS_TO.into(), manager.to_string());
        fact.sets.insert(REPORTS_TO.into());
        memory.writes.capture(fact).await.expect("capture ok");
    }

    async fn pass(notes: &[(&str, &str)], memory: &Served, mailboxes: &Arc<Mail>) {
        send_from(
            notes,
            &writes_for(memory),
            &reads_for(memory),
            mailboxes,
            &Clock::default(),
        )
        .await;
    }

    /// The messages the system sender left in one box, oldest first.
    async fn from_the_system(mailboxes: &Arc<Mail>, box_name: &str) -> Vec<Message> {
        mailboxes
            .sent_by(&[SYSTEM_SENDER])
            .await
            .expect("the sent mail reads")
            .into_iter()
            .filter(|message| message.mailbox.as_str() == box_name)
            .collect()
    }

    /// **A bot told some notes is sent only the ones it was not told**: a ledger
    /// written for one note, then a pass over that note and a second, sends one
    /// message carrying the second alone and records both.
    #[tokio::test]
    async fn a_bot_told_a_note_is_sent_only_the_notes_shipped_after_it() {
        let (memory, concrete) = ports();
        let mailboxes: Arc<Mail> = concrete;
        let homer = a_bot(&memory, &mailboxes, "homer").await;
        let told: BTreeSet<String> = ["tick".to_string()].into();
        record_told(
            &writes_for(&memory),
            &reads_for(&memory),
            &homer,
            &told,
            jiff::civil::date(2026, 10, 1),
        )
        .await
        .expect("the ledger is written");

        pass(&[("tick", ONE), ("history", TWO)], &memory, &mailboxes).await;
        let homers = from_the_system(&mailboxes, "homer").await;
        assert_eq!(homers.len(), 1, "one message: {homers:?}");
        assert_eq!(
            listed(&homers[0].body),
            ["history".to_string()].into(),
            "only the note shipped after the bot was told"
        );
        let fields = memory.reads.fields(&homer).await.expect("the bot reads");
        assert_eq!(
            ledger_of(&fields),
            Some(["history".to_string(), "tick".to_string()].into())
        );
    }

    /// **A note already in the box is told, whatever the ledger says.** The bot
    /// holds a ledger of one note, a pass sends it a second while the ledger
    /// write fails, and the passes after it send nothing: with the store healthy
    /// or with the write still failing. The ledger is then written from the box.
    #[tokio::test]
    async fn a_note_sent_while_the_ledger_write_failed_is_not_sent_again() {
        use crate::session::testing::{Fault, FaultsAppendsNaming};
        use jojobot_adapters::testing::log_harness::LogHarness;
        let store = FaultsAppendsNaming::new();
        let memory = Served::of(LogHarness::bare_over_store(store.clone()).await);
        let mailboxes: Arc<Mail> = memory.mail.clone();
        let homer = a_bot(&memory, &mailboxes, "homer").await;
        let told: BTreeSet<String> = ["tick".to_string()].into();
        record_told(
            &writes_for(&memory),
            &reads_for(&memory),
            &homer,
            &told,
            jiff::civil::date(2026, 10, 1),
        )
        .await
        .expect("the ledger is written");
        // The writes to the bot fail from here on; the reads still answer.
        store.arm("bot:homer", Fault::Refuse);

        pass(&[("tick", ONE), ("history", TWO)], &memory, &mailboxes).await;
        assert_eq!(from_the_system(&mailboxes, "homer").await.len(), 1);
        let held = memory.reads.fields(&homer).await.expect("the bot reads");
        assert_eq!(
            ledger_of(&held),
            Some(told.clone()),
            "the setup: the write failed and the ledger is as it was"
        );

        // The write is still failing: the note is not sent a second time.
        pass(&[("tick", ONE), ("history", TWO)], &memory, &mailboxes).await;
        assert_eq!(from_the_system(&mailboxes, "homer").await.len(), 1);
        // The store answers again: nothing is sent, and the ledger catches up.
        store.lift();
        pass(&[("tick", ONE), ("history", TWO)], &memory, &mailboxes).await;
        assert_eq!(from_the_system(&mailboxes, "homer").await.len(), 1);
        let held = memory.reads.fields(&homer).await.expect("the bot reads");
        assert_eq!(
            ledger_of(&held),
            Some(["history".to_string(), "tick".to_string()].into())
        );
    }

    /// **The ruler, below the surface.** Two bots, two notes, the pass runs: each
    /// bot holds exactly one message from the system sender that lists both notes,
    /// Homer's names his manager and Marge's, who has none, names no one. A second
    /// pass sends nothing, a third note sends a message with only the third, and
    /// an archived bot is told nothing.
    #[tokio::test]
    async fn each_bot_is_sent_the_notes_it_has_not_been_sent_once() {
        let (memory, concrete) = ports();
        let mailboxes: Arc<Mail> = concrete;
        let homer = a_bot(&memory, &mailboxes, "homer").await;
        let marge = a_bot(&memory, &mailboxes, "marge").await;
        let bart = a_bot(&memory, &mailboxes, "bart").await;
        reports_to(&memory, &homer, &marge).await;
        memory
            .writes
            .archive_entity(&bart, "retired", None)
            .await
            .expect("archive ok");

        pass(&[("tick", ONE), ("history", TWO)], &memory, &mailboxes).await;
        let homers = from_the_system(&mailboxes, "homer").await;
        assert_eq!(homers.len(), 1, "one message, not one for each note");
        let body = &homers[0].body;
        assert!(
            body.contains("Homer's list can be ticked")
                && body.contains("Marge reads her own history")
        );
        assert_eq!(
            listed(body),
            ["history", "tick"].into_iter().map(String::from).collect()
        );
        assert!(
            body.contains("@bot:marge"),
            "Homer is told who his manager is: {body}"
        );
        let marges = from_the_system(&mailboxes, "marge").await;
        assert_eq!(marges.len(), 1, "Marge is sent her own");
        assert!(
            !marges[0].body.contains("@bot:") && !listed(&marges[0].body).is_empty(),
            "Marge has no manager and so no mention of one, and the note is there: {}",
            marges[0].body
        );
        assert!(
            from_the_system(&mailboxes, "bart").await.is_empty(),
            "an archived bot is told nothing"
        );

        // ── a restart sends nothing, and a third note sends only the third ────
        pass(&[("tick", ONE), ("history", TWO)], &memory, &mailboxes).await;
        assert_eq!(from_the_system(&mailboxes, "homer").await.len(), 1);
        pass(
            &[("tick", ONE), ("history", TWO), ("send", THREE)],
            &memory,
            &mailboxes,
        )
        .await;
        let homers = from_the_system(&mailboxes, "homer").await;
        assert_eq!(homers.len(), 2);
        assert_eq!(
            listed(&homers[1].body),
            ["send".to_string()].into_iter().collect(),
            "only the note that was not sent"
        );
        assert!(!homers[1].body.contains("Homer's list can be ticked"));
    }

    /// **One start sends every unsent note, in as many messages as it takes.** The
    /// notes together are more than one message can be handed whole, so the start
    /// leaves two or more messages, each within the room a message has, each
    /// listing the whole notes it carries; together they carry every note, none in
    /// two; the ledger records all of them; and the next start sends nothing.
    #[tokio::test]
    async fn a_start_sends_every_unsent_note_in_as_many_messages_as_it_takes() {
        let (memory, concrete) = ports();
        let mailboxes: Arc<Mail> = concrete;
        let homer = a_bot(&memory, &mailboxes, "homer").await;
        let long = |title: &str| {
            format!(
                "title: {title}\nfor: every bot\nreach_for_it_when: you send a note nobody reads\nmiss: Nothing.\n\n## What you can now do\n\n{}\n\n## Example\n\nA line.\n\n## What to do\n\nRead it.",
                "word ".repeat(2_000)
            )
        };
        let (a, b, c) = (long("First"), long("Second"), long("Third"));
        let all: Vec<(&str, &str)> = vec![("a", a.as_str()), ("b", b.as_str()), ("c", c.as_str())];

        pass(&all, &memory, &mailboxes).await;
        let messages = from_the_system(&mailboxes, "homer").await;
        assert!(
            messages.len() >= 2,
            "the notes together do not fit one message, so a start sends several: {}",
            messages.len()
        );
        for message in &messages {
            let new = NewMessage {
                mailbox: message.mailbox.clone(),
                body: message.body.clone(),
                subject: message.subject.clone(),
                sender: message.sender.clone(),
                sent_at: message.sent_at,
                in_reply_to: None,
                supersedes: None,
                sender_mail_waiting_at_send: None,
                posted_by_session: None,
            };
            assert!(
                crate::mailboxes::post_message::body_room_beyond(&new).is_none(),
                "a message holds only what a message can be handed whole"
            );
            assert!(!listed(&message.body).is_empty(), "each lists its notes");
        }
        let every: Vec<String> = messages
            .iter()
            .flat_map(|message| listed(&message.body))
            .collect();
        assert_eq!(
            every.iter().collect::<BTreeSet<_>>(),
            BTreeSet::from([&"a".to_string(), &"b".to_string(), &"c".to_string()]),
            "every note arrives: {every:?}"
        );
        assert_eq!(every.len(), 3, "and none twice: {every:?}");
        let fields = memory.reads.fields(&homer).await.expect("the bot reads");
        assert_eq!(
            ledger_of(&fields),
            Some(BTreeSet::from(["a".into(), "b".into(), "c".into()])),
            "the ledger records every note the start sent"
        );
        let subjects: BTreeSet<_> = messages.iter().map(|m| m.subject.clone()).collect();
        assert_eq!(
            subjects.len(),
            messages.len(),
            "two messages of one start can be told apart: {subjects:?}"
        );

        pass(&all, &memory, &mailboxes).await;
        assert_eq!(
            from_the_system(&mailboxes, "homer").await.len(),
            messages.len(),
            "the next start sends none"
        );
    }

    /// **A batch filled to the last character of the room still fits with the part in
    /// its subject.** Two notes are cut to the longest the room holds under the
    /// subject a single message would carry; a third forces a second message, so
    /// the first carries `(1 of 2)`. The suffix counts against the room, and a
    /// message over it is one a reader is handed with its body left out.
    #[tokio::test]
    async fn a_batch_filled_to_the_room_still_fits_with_the_part_in_its_subject() {
        let (memory, concrete) = ports();
        let mailboxes: Arc<Mail> = concrete;
        a_bot(&memory, &mailboxes, "homer").await;
        let note = |filler: &str, title: &str| {
            format!(
                "title: {title}\nfor: every bot\nreach_for_it_when: you send a note nobody reads\nmiss: Nothing.\n\n## What you can now do\n\n{filler}\n\n## Example\n\nA line.\n\n## What to do\n\nRead it."
            )
        };
        let (first, third) = (
            note(&"word ".repeat(2_000), "First"),
            note(&"word ".repeat(2_000), "Third"),
        );
        // The longest filler for the second note with which the first two, sent
        // as one message with no part in its subject, are still handed whole.
        let fits = |filler: usize| {
            let second = note(&"x".repeat(filler), "Second");
            let notes = [
                parse("a", &first).expect("the first parses"),
                parse("b", &second).expect("the second parses"),
            ];
            let both: Vec<&Note> = notes.iter().collect();
            let probe = NewMessage {
                mailbox: MailboxName("homer".to_string()),
                body: message_body(&both, None),
                subject: Some(subject(&both, None)),
                sender: SYSTEM_SENDER.to_string(),
                sent_at: Clock::default().now(),
                in_reply_to: None,
                supersedes: None,
                sender_mail_waiting_at_send: None,
                posted_by_session: None,
            };
            crate::mailboxes::post_message::body_room_beyond(&probe).is_none()
        };
        let (mut low, mut high) = (0usize, 40_000usize);
        assert!(fits(low) && !fits(high), "the search brackets the room");
        while high - low > 1 {
            let mid = (low + high) / 2;
            if fits(mid) {
                low = mid;
            } else {
                high = mid;
            }
        }
        let second = note(&"x".repeat(low), "Second");

        pass(
            &[("a", &first), ("b", &second), ("c", &third)],
            &memory,
            &mailboxes,
        )
        .await;
        let messages = from_the_system(&mailboxes, "homer").await;
        assert!(messages.len() >= 2, "a third note forces a second message");
        for message in &messages {
            let posted = NewMessage {
                mailbox: message.mailbox.clone(),
                body: message.body.clone(),
                subject: message.subject.clone(),
                sender: message.sender.clone(),
                sent_at: message.sent_at,
                in_reply_to: None,
                supersedes: None,
                sender_mail_waiting_at_send: None,
                posted_by_session: None,
            };
            assert!(
                crate::mailboxes::post_message::body_room_beyond(&posted).is_none(),
                "a message holds only what a reader can be handed whole, subject included: {:?}",
                message.subject
            );
        }
        let every: Vec<String> = messages
            .iter()
            .flat_map(|message| listed(&message.body))
            .collect();
        assert_eq!(
            every.iter().collect::<BTreeSet<_>>(),
            BTreeSet::from([&"a".to_string(), &"b".to_string(), &"c".to_string()]),
            "every note arrives: {every:?}"
        );
        assert_eq!(every.len(), 3, "and none twice: {every:?}");
    }

    /// **What `future` logs**, as the formatter writes it. A case is a
    /// current-thread runtime, so a subscriber set for this thread sees all of it.
    async fn logged_during(future: impl std::future::Future<Output = ()>) -> String {
        #[derive(Clone, Default)]
        struct Lines(Arc<std::sync::Mutex<Vec<u8>>>);
        impl std::io::Write for Lines {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                self.0
                    .lock()
                    .expect("the log lock")
                    .extend_from_slice(bytes);
                Ok(bytes.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let lines = Lines::default();
        let writer = lines.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(move || writer.clone())
            .with_ansi(false)
            .finish();
        {
            let _for_this_thread = tracing::subscriber::set_default(subscriber);
            future.await;
        }
        let bytes = lines.0.lock().expect("the log lock").clone();
        String::from_utf8(bytes).expect("the log is text")
    }

    /// What a mailbox store that went away cannot do.
    #[derive(Clone, Copy, PartialEq)]
    enum Fault {
        Nothing,
        /// The sent mail cannot be read.
        WhatWasSent,
        /// The boxes cannot be listed.
        TheBoxes,
        /// Every post comes back blocked, as the guard answers a name it does not know.
        PostsBlocked,
    }

    /// Faults on reads and sealed appends over the same State the pass serves.
    struct FailsOnce {
        inner: Arc<dyn jojobot_domain::log::projection::FamilyPort>,
        mail: Arc<Mail>,
        writes: Writes,
        box_name: &'static str,
        failed: std::sync::atomic::AtomicBool,
        reads: std::sync::atomic::AtomicUsize,
        fault: Fault,
    }
    impl FailsOnce {
        fn over(memory: &Served, box_name: &'static str, fault: Fault) -> Arc<Mail> {
            Arc::new(
                Mail::over_log(
                    Arc::new(Self {
                        inner: memory.writer().family_port(),
                        mail: memory.mail.clone(),
                        writes: memory.writes.clone(),
                        box_name,
                        failed: Default::default(),
                        reads: Default::default(),
                        fault,
                    }),
                    Clock::default(),
                )
                .serialised_by(memory.writer().serial()),
            )
        }
    }
    impl jojobot_domain::log::projection::FamilyLender for FailsOnce {
        fn lend(
            &self,
            read: &mut dyn FnMut(jojobot_domain::log::projection::FamilyView<'_>),
        ) -> bool {
            use std::sync::atomic::Ordering::SeqCst;
            let n = self.reads.fetch_add(1, SeqCst) + 1;
            if self.fault == Fault::TheBoxes || (self.fault == Fault::WhatWasSent && n == 2) {
                return false;
            }
            let lent = self.inner.lend(read);
            if lent && self.fault == Fault::PostsBlocked && n == 2 {
                crate::harness::on_a_runtime(async {
                    for (old, new) in [("bot:homer", "bot:gamma"), ("bot:marge", "bot:delta")] {
                        self.writes
                            .add_entity(NewEntity::new(EntityId(new.into()), new, "fixture"))
                            .await
                            .unwrap()
                            .written()
                            .unwrap();
                        self.mail
                            .repoint_owner(&EntityId(old.into()), &EntityId(new.into()))
                            .await
                            .unwrap()
                            .expect("the box moves after the pass read it");
                    }
                });
            }
            lent
        }
    }
    #[async_trait::async_trait]
    impl jojobot_domain::log::projection::FamilyPort for FailsOnce {
        async fn settle(&self) -> Result<(), jojobot_domain::log::LogError> {
            self.inner.settle().await
        }
        fn needs_the_writer(&self) -> bool {
            self.inner.needs_the_writer()
        }
        async fn submit(
            &self,
            receipt: Option<(jojobot_domain::request::Reservation, String)>,
            members: Vec<jojobot_domain::log::projection::Member>,
            at: jiff::Timestamp,
        ) -> Result<(), jojobot_domain::log::LogError> {
            let mut selected = false;
            for member in &members {
                if let jojobot_domain::log::projection::Member::Mail(event) = member
                    && let jojobot_domain::log::mail::MailEvent::MessagePosted(posted) =
                        &event.payload
                {
                    assert!(self.inner.lend(&mut |view| {
                        selected |= view
                            .mail
                            .box_of(&posted.box_id)
                            .is_some_and(|(name, _)| name.as_str() == self.box_name);
                    }));
                }
            }
            if self.fault == Fault::Nothing
                && selected
                && !self.failed.swap(true, std::sync::atomic::Ordering::SeqCst)
            {
                if let Some((held, _)) = receipt {
                    held.failed();
                }
                return Err(jojobot_domain::log::LogError::Store(
                    "the store went away".into(),
                ));
            }
            self.inner.submit(receipt, members, at).await
        }
    }

    /// **A post that fails between two bots stops nothing**: the pass goes on to
    /// the next bot, and a rerun sends only to the one that missed.
    #[tokio::test]
    async fn a_post_that_fails_between_two_bots_is_made_up_by_the_next_start() {
        let (memory, concrete) = ports();
        let unfailing: Arc<Mail> = concrete.clone();
        a_bot(&memory, &unfailing, "homer").await;
        a_bot(&memory, &unfailing, "marge").await;
        let mailboxes: Arc<Mail> = FailsOnce::over(&memory, "homer", Fault::Nothing);

        let logged = logged_during(pass(&[("tick", ONE)], &memory, &mailboxes)).await;
        assert!(
            from_the_system(&mailboxes, "homer").await.is_empty(),
            "the failed post left nothing"
        );
        let failed: Vec<&str> = logged
            .lines()
            .filter(|line| line.contains("post failed"))
            .collect();
        assert_eq!(failed.len(), 1, "{logged}");
        assert!(
            failed[0].contains("notes=tick"),
            "the line names the note: {logged}"
        );
        assert!(
            failed[0].contains("the store went away"),
            "the line says why: {logged}"
        );
        assert_eq!(
            from_the_system(&mailboxes, "marge").await.len(),
            1,
            "the bot after it was still sent"
        );

        pass(&[("tick", ONE)], &memory, &mailboxes).await;
        assert_eq!(from_the_system(&mailboxes, "homer").await.len(), 1);
        assert_eq!(
            from_the_system(&mailboxes, "marge").await.len(),
            1,
            "and the one that was sent is not sent again"
        );
    }

    /// **A bot with no box is skipped, and the bots after it are still sent.** A box
    /// is never made here: the next start sends once the boot has healed it.
    #[tokio::test]
    async fn a_bot_with_no_box_is_skipped_and_the_rest_are_sent() {
        let (memory, concrete) = ports();
        let mailboxes: Arc<Mail> = concrete;
        memory
            .writes
            .add_entity(NewEntity::new(
                EntityId("bot:moe".into()),
                "moe",
                "user-named",
            ))
            .await
            .expect("add ok")
            .written()
            .expect("an empty board blocks nothing");
        a_bot(&memory, &mailboxes, "marge").await;

        pass(&[("tick", ONE)], &memory, &mailboxes).await;
        assert_eq!(
            from_the_system(&mailboxes, "marge").await.len(),
            1,
            "the bot after the one with no box was still sent"
        );
        let boxes = mailboxes.list_mailboxes().await.expect("the boxes list");
        assert!(
            boxes.iter().all(|held| held.name.as_str() != "moe"),
            "no box was made for moe"
        );
    }

    /// **A note longer than one message can be is sent to no one**, and the pass
    /// does not stop: a fitting note is sent at the next start.
    #[tokio::test]
    async fn a_note_longer_than_a_message_is_sent_to_no_one() {
        let (memory, concrete) = ports();
        let mailboxes: Arc<Mail> = concrete;
        a_bot(&memory, &mailboxes, "homer").await;
        a_bot(&memory, &mailboxes, "marge").await;
        let huge = format!(
            "title: Huge\nfor: every bot\nreach_for_it_when: you send a note nobody reads\nmiss: Nothing.\n\n## What you can now do\n\n{}\n\n## Example\n\nA line.\n\n## What to do\n\nRead it.",
            "word ".repeat(20_000)
        );

        pass(&[("huge", huge.as_str())], &memory, &mailboxes).await;
        for bot in ["homer", "marge"] {
            assert!(
                from_the_system(&mailboxes, bot).await.is_empty(),
                "{bot} was sent nothing"
            );
        }
        pass(&[("tick", ONE)], &memory, &mailboxes).await;
        assert_eq!(from_the_system(&mailboxes, "homer").await.len(), 1);
    }

    /// **A pass that cannot read what was sent sends nothing**, because sending on a
    /// ledger it could not read would send twice. The next start sends.
    #[tokio::test]
    async fn a_pass_that_cannot_read_what_was_sent_sends_nothing() {
        let (memory, concrete) = ports();
        let unfailing: Arc<Mail> = concrete.clone();
        a_bot(&memory, &unfailing, "homer").await;
        let failing: Arc<Mail> = FailsOnce::over(&memory, "nobody", Fault::WhatWasSent);

        pass(&[("tick", ONE)], &memory, &failing).await;
        assert!(
            from_the_system(&unfailing, "homer").await.is_empty(),
            "nothing was sent on a ledger that could not be read"
        );
        pass(&[("tick", ONE)], &memory, &unfailing).await;
        assert_eq!(from_the_system(&unfailing, "homer").await.len(), 1);
    }

    /// **A pass whose reads go through these `reads`**, the writes still through `memory`.
    async fn pass_over(
        notes: &[(&str, &str)],
        memory: &Served,
        reads: &Reads,
        mailboxes: &Arc<Mail>,
    ) {
        send_from(
            notes,
            &writes_for(memory),
            reads,
            mailboxes,
            &Clock::default(),
        )
        .await;
    }

    /// **Reads that fail the one read numbered `failing`**, the closed gate of one read (counting from the first the
    /// pass makes) and answer every other, so one bot's read can fail and the rest read.
    fn reads_failing_one(memory: &Served, failing: usize) -> Reads {
        let seen = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        Reads::new(
            memory
                .reads
                .claims_lender()
                .expect("the fake lends a State"),
            Arc::new(move || {
                match seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == failing {
                    true => Err(MemoryError::Store("that one read failed".into())),
                    false => Ok(()),
                }
            }),
        )
    }

    /// **The line that names the notes survives what a store does to the end of a
    /// body.** A body that gains a newline, or a blank line, still lists the same
    /// notes, so a restart over it sends nothing again.
    #[tokio::test]
    async fn the_ledger_line_survives_a_trailing_newline() {
        let sent = listed("Text.\n\nNotes: tick, history");
        assert_eq!(sent.len(), 2, "the positive these depart from: {sent:?}");
        for tail in ["\n", "\n\n", " \n", "\r\n", "\n \n"] {
            assert_eq!(
                listed(&format!("Text.\n\nNotes: tick, history{tail}")),
                sent,
                "a body ending {tail:?} lists the same notes"
            );
        }

        let (memory, concrete) = ports();
        let mailboxes: Arc<Mail> = concrete;
        a_bot(&memory, &mailboxes, "homer").await;
        mailboxes
            .post_message(NewMessage {
                mailbox: MailboxName("homer".into()),
                body: "Text.\n\nNotes: tick\n\n".into(),
                subject: None,
                sender: SYSTEM_SENDER.to_string(),
                sent_at: Clock::default().now(),
                in_reply_to: None,
                supersedes: None,
                sender_mail_waiting_at_send: None,
                posted_by_session: None,
            })
            .await
            .expect("the post lands");
        pass(&[("tick", ONE)], &memory, &mailboxes).await;
        assert_eq!(
            from_the_system(&mailboxes, "homer").await.len(),
            1,
            "the note the stored message lists is not sent again"
        );
    }

    /// **A pass that cannot list the bots sends nothing**, and the next start
    /// sends to every bot. The first read of the pass is the listing, and it is the
    /// one that fails; two bots stand, so a pass that listed them some other way would
    /// send to the one whose own read still answers.
    #[tokio::test]
    async fn a_pass_that_cannot_list_the_bots_sends_nothing() {
        let memory = Served::bare();
        let mailboxes: Arc<Mail> = memory.mail.clone();
        a_bot(&memory, &mailboxes, "homer").await;
        a_bot(&memory, &mailboxes, "marge").await;

        pass_over(
            &[("tick", ONE)],
            &memory,
            &reads_failing_one(&memory, 0),
            &mailboxes,
        )
        .await;
        for bot in ["homer", "marge"] {
            assert!(
                from_the_system(&mailboxes, bot).await.is_empty(),
                "nothing was sent to {bot} on a bot list that could not be read"
            );
        }
        pass(&[("tick", ONE)], &memory, &mailboxes).await;
        for bot in ["homer", "marge"] {
            assert_eq!(from_the_system(&mailboxes, bot).await.len(), 1, "{bot}");
        }
    }

    /// **A pass that cannot list the boxes sends nothing**, and the next start
    /// sends.
    #[tokio::test]
    async fn a_pass_that_cannot_list_the_boxes_sends_nothing() {
        let (memory, concrete) = ports();
        let unfailing: Arc<Mail> = concrete.clone();
        a_bot(&memory, &unfailing, "homer").await;
        let failing: Arc<Mail> = FailsOnce::over(&memory, "nobody", Fault::TheBoxes);

        pass(&[("tick", ONE)], &memory, &failing).await;
        assert!(
            from_the_system(&unfailing, "homer").await.is_empty(),
            "nothing was sent to boxes that could not be listed"
        );
        pass(&[("tick", ONE)], &memory, &unfailing).await;
        assert_eq!(from_the_system(&unfailing, "homer").await.len(), 1);
    }

    /// **A bot whose fields cannot be read is skipped, and the bots after it are
    /// still sent.** The next start sends to the one that was skipped, and sends
    /// again to no one else.
    #[tokio::test]
    async fn a_bot_whose_fields_cannot_be_read_is_skipped_and_the_rest_are_sent() {
        let memory = Served::bare();
        let mailboxes: Arc<Mail> = memory.mail.clone();
        a_bot(&memory, &mailboxes, "gamma").await;
        a_bot(&memory, &mailboxes, "marge").await;

        // The first read of the pass lists the bots; the second is the first bot's fields.
        let failing = reads_failing_one(&memory, 1);
        pass_over(&[("tick", ONE)], &memory, &failing, &mailboxes).await;
        assert!(
            from_the_system(&mailboxes, "gamma").await.is_empty(),
            "the bot that could not be read was sent nothing"
        );
        assert_eq!(
            from_the_system(&mailboxes, "marge").await.len(),
            1,
            "the bot after it was still sent"
        );

        pass(&[("tick", ONE)], &memory, &mailboxes).await;
        assert_eq!(from_the_system(&mailboxes, "gamma").await.len(), 1);
        assert_eq!(
            from_the_system(&mailboxes, "marge").await.len(),
            1,
            "and the one that was sent is not sent again"
        );
    }

    /// **A post the guard blocks sends nothing and stops nothing**, and the next
    /// start sends.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_blocked_post_sends_nothing_and_the_next_start_sends() {
        let (memory, concrete) = ports();
        let unfailing: Arc<Mail> = concrete.clone();
        a_bot(&memory, &unfailing, "homer").await;
        a_bot(&memory, &unfailing, "marge").await;
        let blocking: Arc<Mail> = FailsOnce::over(&memory, "nobody", Fault::PostsBlocked);

        pass(&[("tick", ONE)], &memory, &blocking).await;
        for bot in ["homer", "marge"] {
            assert!(
                from_the_system(&unfailing, bot).await.is_empty(),
                "{bot} was sent nothing by a post that was blocked"
            );
        }
        for (from, to) in [("bot:gamma", "bot:homer"), ("bot:delta", "bot:marge")] {
            unfailing
                .repoint_owner(&EntityId(from.into()), &EntityId(to.into()))
                .await
                .unwrap()
                .expect("the next start sees the restored box");
        }
        pass(&[("tick", ONE)], &memory, &unfailing).await;
        for bot in ["homer", "marge"] {
            assert_eq!(from_the_system(&unfailing, bot).await.len(), 1, "{bot}");
        }
    }

    /// **One note that does not read is left out, and the rest are sent.** A file
    /// listed twice is sent once.
    #[tokio::test]
    async fn one_bad_note_is_dropped_and_the_rest_are_sent() {
        let (memory, concrete) = ports();
        let mailboxes: Arc<Mail> = concrete;
        a_bot(&memory, &mailboxes, "homer").await;

        pass(
            &[
                (
                    "broken",
                    "title: No sections\nfor: every bot\nreach_for_it_when: you send a note nobody reads\nmiss: Nothing.\n\nJust a line.",
                ),
                ("tick", ONE),
                ("tick", TWO),
                ("history", TWO),
            ],
            &memory,
            &mailboxes,
        )
        .await;
        let homers = from_the_system(&mailboxes, "homer").await;
        assert_eq!(homers.len(), 1, "one message carries the notes that read");
        assert_eq!(
            listed(&homers[0].body),
            ["history", "tick"].into_iter().map(String::from).collect(),
            "the broken note and the second 'tick' are not sent"
        );
        assert_eq!(
            homers[0]
                .body
                .lines()
                .filter(|line| line.starts_with("# "))
                .count(),
            2,
            "each sent note is in the message once: {}",
            homers[0].body
        );
    }

    /// **A bot healed of a missing box is sent its notes at the next start**, and
    /// only once.
    #[tokio::test]
    async fn a_bot_healed_of_a_missing_box_is_sent_its_notes() {
        let (memory, concrete) = ports();
        let mailboxes: Arc<Mail> = concrete;
        let moe = EntityId("bot:moe".into());
        memory
            .writes
            .add_entity(NewEntity::new(moe.clone(), "moe", "user-named"))
            .await
            .expect("add ok")
            .written()
            .expect("an empty board blocks nothing");

        pass(&[("tick", ONE)], &memory, &mailboxes).await;
        assert!(from_the_system(&mailboxes, "moe").await.is_empty());

        mailboxes
            .create_mailbox(&MailboxName("moe".into()), &moe, None)
            .await
            .expect("the box is healed");
        pass(&[("tick", ONE)], &memory, &mailboxes).await;
        assert_eq!(from_the_system(&mailboxes, "moe").await.len(), 1);
        pass(&[("tick", ONE)], &memory, &mailboxes).await;
        assert_eq!(
            from_the_system(&mailboxes, "moe").await.len(),
            1,
            "and not sent again"
        );
    }

    /// **The notes directory holds only deploy folders**, one for each deploy
    /// that ships notes, named `deploy-N`. A note at the top level, or in a
    /// folder with another name, would be filed by nothing, so the case names the
    /// file and the order cannot drift.
    #[test]
    fn the_notes_directory_holds_only_deploy_folders() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("release-notes");
        let strays: Vec<String> = std::fs::read_dir(&dir)
            .expect("the notes directory reads")
            .map(|entry| entry.expect("an entry"))
            .filter(|entry| {
                let name = entry.file_name().to_string_lossy().to_string();
                !(entry.path().is_dir() && is_a_deploy_folder(&name))
            })
            .map(|entry| entry.file_name().to_string_lossy().to_string())
            .collect();
        assert!(
            strays.is_empty(),
            "a note outside a deploy-N folder: {strays:?}"
        );
    }

    /// **A point release files its notes under its tag's name**, and a name that
    /// is not a release number is a stray.
    #[test]
    fn a_point_release_folder_is_accepted_and_a_stray_name_is_not() {
        for name in ["deploy-9", "deploy-9.2.4"] {
            assert!(is_a_deploy_folder(name), "{name}");
        }
        for name in [
            "deploy-",
            "deploy-9.2.4x",
            "deploy-9.",
            "deploy-9..2",
            "deploy-9-2-4",
            "9.2.4",
        ] {
            assert!(!is_a_deploy_folder(name), "{name}");
        }
    }

    /// **Every file in a deploy folder is shipped, and every shipped note reads.** A
    /// note a dev adds and forgets to list would be written and never sent.
    #[test]
    fn every_note_in_the_directory_is_shipped_and_reads() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("release-notes");
        let mut files: Vec<(String, String)> = Vec::new();
        for folder in std::fs::read_dir(&dir).expect("the notes directory reads") {
            let folder = folder.expect("an entry").path();
            if !folder.is_dir() {
                continue;
            }
            for entry in std::fs::read_dir(&folder).expect("a deploy folder reads") {
                let path = entry.expect("an entry").path();
                if path.extension().is_some_and(|ext| ext == "md") {
                    let id = path.file_stem().and_then(|s| s.to_str()).expect("a name");
                    let text = std::fs::read_to_string(&path).expect("a note reads");
                    files.push((id.to_string(), text));
                }
            }
        }
        files.sort();
        let mut shipped: Vec<(String, String)> = SHIPPED
            .iter()
            .map(|(id, text)| (id.to_string(), text.to_string()))
            .collect();
        shipped.sort();
        assert_eq!(
            files, shipped,
            "the deploy folders and the shipped list agree, note for note"
        );
        for (id, text) in SHIPPED {
            parse(id, text).unwrap_or_else(|why| panic!("{why}"));
        }
    }

    /// **A clear on a non-backing claim now succeeds.** The correction to the
    /// earlier refusal must ship as a note, since the call no longer explains
    /// itself by refusing.
    #[test]
    fn clear_fields_has_a_note_for_a_claim_that_no_longer_backs_the_key() {
        let matching: Vec<_> = SHIPPED
            .iter()
            .filter(|(id, _)| *id == "a-clear-sent-to-an-older-claim-leaves-the-newer-value")
            .collect();
        assert_eq!(matching.len(), 1, "the clear correction ships exactly once");
        let (id, text) = matching[0];
        let note = parse(id, text).expect("the clear correction reads");
        assert!(
            note.title.contains("clear_fields"),
            "the title names the call"
        );
        assert!(!note.narrows, "the formerly refused clear now succeeds");
    }

    /// **Every shipped note is sent under a subject the mail takes**, alone and
    /// with all the others: a subject the mail refuses would fail the post at
    /// every start, and no bot would ever be told.
    #[test]
    fn every_shipped_note_is_sent_under_a_subject_the_mail_takes() {
        let notes: Vec<Note> = SHIPPED
            .iter()
            .map(|(id, text)| parse(id, text).unwrap_or_else(|why| panic!("{why}")))
            .collect();
        for note in &notes {
            let alone = subject(&[note], Some((99, 99)));
            jojobot_domain::mailbox::validate_subject(Some(&alone))
                .unwrap_or_else(|why| panic!("note '{}' under {alone:?}: {why}", note.id));
        }
        let all: Vec<&Note> = notes.iter().collect();
        let together = subject(&all, Some((99, 99)));
        jojobot_domain::mailbox::validate_subject(Some(&together))
            .unwrap_or_else(|why| panic!("the notes together under {together:?}: {why}"));
    }

    /// **A title its own mail would refuse is refused where the note is read**, so
    /// it fails the case over the shipped notes rather than the post at every start.
    #[test]
    fn a_note_whose_title_its_own_mail_refuses_is_refused() {
        let titled = |title: &str| ONE.replace("Homer's list can be ticked", title);
        assert!(
            parse("tick", &titled("Homer ticks the `tent`")).is_err(),
            "a backtick"
        );
        // The most a title can hold: what a subject may hold, less what the
        // subject adds around the title.
        let positive = parse("tick", ONE).expect("the positive");
        let around =
            subject(&[&positive], Some((99, 99))).chars().count() - positive.title.chars().count();
        let room = 120 - around;
        assert!(
            parse("tick", &titled(&"d".repeat(room))).is_ok(),
            "a title that just fits"
        );
        assert!(
            parse("tick", &titled(&"d".repeat(room + 1))).is_err(),
            "one character over"
        );
    }

    /// **A note that breaks the shape is refused whole.** The shipped note is the
    /// positive each of these departs from.
    #[test]
    fn a_note_that_breaks_the_shape_is_refused() {
        assert!(parse("tick", ONE).is_ok(), "the positive these depart from");
        assert!(parse("Tick", ONE).is_err(), "an id is a lowercase slug");
        assert!(
            parse("tick", &ONE.replace("title:", "name:")).is_err(),
            "a header that is not title or for"
        );
        assert!(
            parse(
                "tick",
                &ONE.replace("title: Homer's list can be ticked\n", "")
            )
            .is_err(),
            "no title"
        );
        assert!(
            parse(
                "tick",
                &ONE.replace("for: roles whose steps live in prose\n", "")
            )
            .is_err(),
            "nobody it is for"
        );
        assert!(
            parse("tick", &ONE.replace("## Example", "## Examples")).is_err(),
            "a missing section"
        );
        let refused = parse("tick", &ONE.replace("miss: Ticks stay unmarked.\n", ""))
            .expect_err("a note that says nothing about what a bot misses is refused");
        assert!(
            refused.contains("'tick'"),
            "the refusal names the note: {refused}"
        );
        assert!(
            parse("tick", &format!("{ONE}\n\nNotes: tick")).is_err(),
            "a line that looks like the ledger line"
        );
    }
    /// A note in the shape a bot that does not use the feature can recognise.
    const REACH: &str = "title: Homer's steps can be ticked\nfor: roles whose steps live in prose\nreach_for_it_when: you keep ordered steps as prose in a record\nmiss: Ticks stay unmarked.\n\n## What you can now do\n\nTick an entry.\n\n## Example\n\nHomer ticks the tent.\n\n## What to do\n\nUpdate your process.";

    /// **A note says the shape of the problem it solves**, in a header of its own.
    /// A bot that does not use the feature reads that line to know the note is
    /// about its work. The positive is the same note with the header.
    #[test]
    fn a_note_without_reach_for_it_when_is_refused() {
        let note = parse("steps", REACH).expect("the positive these depart from");
        assert_eq!(note.reach, "you keep ordered steps as prose in a record");
        let refused = parse(
            "steps",
            &REACH.replace(
                "reach_for_it_when: you keep ordered steps as prose in a record\n",
                "",
            ),
        )
        .expect_err("a note with no reach_for_it_when is refused");
        assert!(refused.contains("reach_for_it_when"), "{refused}");
        assert!(
            parse(
                "steps",
                &REACH.replace("you keep ordered steps as prose in a record", " ")
            )
            .is_err(),
            "an empty reach_for_it_when is refused"
        );
    }

    /// **`for:` names who would benefit, not who uses the feature already.** A
    /// phrase that starts from current use is refused, whatever the verb.
    #[test]
    fn a_for_line_that_starts_from_current_use_is_refused() {
        for current in [
            "bots that keep lists",
            "every bot that keeps lists",
            "any bot that uses lists",
            "all bots that record journeys",
            "Every bot that reads colleagues",
        ] {
            let refused = parse(
                "steps",
                &REACH.replace("roles whose steps live in prose", current),
            )
            .expect_err(current);
            assert!(
                refused.contains("'steps'"),
                "the refusal names the note: {refused}"
            );
        }
        for benefit in [
            "every bot",
            "every bot, and every bot that reads colleagues",
            "roles whose steps live in prose",
        ] {
            assert!(
                parse(
                    "steps",
                    &REACH.replace("roles whose steps live in prose", benefit)
                )
                .is_ok(),
                "{benefit}"
            );
        }
    }

    /// **A note may narrow an existing call**, and it says so with `narrows: true`.
    #[test]
    fn a_note_marked_narrows_reads_as_one() {
        let marked = REACH.replace("miss:", "narrows: true\nmiss:");
        assert!(parse("steps", &marked).expect("marked").narrows);
        assert!(!parse("steps", REACH).expect("unmarked").narrows);
        assert!(
            parse("steps", &REACH.replace("miss:", "narrows: yes\nmiss:")).is_err(),
            "the only value is true"
        );
    }

    /// **A note that narrows a call is delivered first**, and its first sentence
    /// says an existing call can return less. The shipped order of the others is
    /// kept.
    #[tokio::test]
    async fn a_note_that_narrows_a_call_is_delivered_first_and_says_so() {
        let (memory, concrete) = ports();
        let mailboxes: Arc<Mail> = concrete;
        a_bot(&memory, &mailboxes, "homer").await;
        let narrowing = REACH
            .replace("miss:", "narrows: true\nmiss:")
            .replace("Homer's steps can be ticked", "Marge's reads are cut");
        pass(
            &[
                ("steps", REACH),
                ("history", TWO_REACH),
                ("cut", &narrowing),
            ],
            &memory,
            &mailboxes,
        )
        .await;
        let sent = from_the_system(&mailboxes, "homer").await;
        assert_eq!(sent.len(), 1, "one message: {sent:?}");
        let body = &sent[0].body;
        let at = |title: &str| body.find(&format!("# {title}")).expect(title);
        assert!(
            at("Marge's reads are cut") < at("Homer's steps can be ticked")
                && at("Marge's reads are cut") < at("Marge reads her own history"),
            "the narrowing note comes first: {body}"
        );
        assert!(
            at("Homer's steps can be ticked") < at("Marge reads her own history"),
            "the others keep their shipped order: {body}"
        );
        let section = &body[at("Marge's reads are cut")..at("Homer's steps can be ticked")];
        assert!(section.contains("return less"), "it says so: {section}");
        assert_eq!(
            body.matches("return less").count(),
            1,
            "only the narrowing note says so: {body}"
        );
        assert_eq!(
            listed(body),
            [
                "cut".to_string(),
                "steps".to_string(),
                "history".to_string()
            ]
            .into(),
            "all three are named"
        );
    }

    /// The second note of the delivery case, in the new shape.
    const TWO_REACH: &str = "title: Marge reads her own history\nfor: roles that want their own past\nreach_for_it_when: you ask which runs you made and cannot find them\nmiss: History goes unread.\n\n## What you can now do\n\nRead a run.\n\n## Example\n\nMarge reads run one.\n\n## What to do\n\nAsk your manager.";

    /// **The paging note is the one that narrows a call**: before it, a read of
    /// one list returned every entry. The case reads the shipped note.
    #[test]
    fn the_list_paging_note_is_marked_as_narrowing() {
        let (id, text) = SHIPPED
            .iter()
            .find(|(id, _)| *id == "list-read-pages-and-counts-ticks")
            .expect("the paging note ships");
        assert!(parse(id, text).expect("it reads").narrows);
    }

    /// **The note on a capture receipt's one suggestion narrows a call**: a
    /// receipt that used to carry a hint or unlocks may not carry it now. The case
    /// reads the shipped note.
    #[test]
    fn the_one_suggestion_note_is_marked_as_narrowing() {
        let (id, text) = SHIPPED
            .iter()
            .find(|(id, _)| *id == "a-capture-receipt-carries-one-suggestion")
            .expect("the one-suggestion note ships");
        assert!(parse(id, text).expect("it reads").narrows);
    }

    /// **The note on a bot's new thing sitting under that bot narrows a read**: a
    /// read of the roots no longer returns what that bot adds. The case reads the
    /// shipped note.
    #[test]
    fn the_bot_home_note_is_marked_as_narrowing() {
        let (id, text) = SHIPPED
            .iter()
            .find(|(id, _)| *id == "a-bots-new-thing-sits-under-that-bot")
            .expect("the bot home note ships");
        assert!(parse(id, text).expect("it reads").narrows);
    }
}
