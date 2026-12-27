//! **jojobot tells each bot what a deploy changed.** A change bots can use ships
//! with a note, one file in the `release-notes/deploy-N/` folder of the deploy that ships it, written for the roles that run
//! here. At start, jojobot leaves ONE message in each bot's box listing the notes
//! that box has not been sent, from the system sender, so nobody relays them by
//! hand.
//!
//! **The ledger is on the bot.** Which notes a bot has been told is a fact about
//! the bot, kept by jojobot under [`RELEASE_NOTES_TOLD`] on one record of its own,
//! so a quarantine cannot undo it (rule 493). A message lists the ids of the notes it carries on
//! its last line, `Notes: a, b`, so a bot whose record is missing or behind is read from the
//! messages it holds and is told nothing twice. A bot made by `add_entity` is told every note its
//! build ships and sent none, because a note is about a change the bot did not
//! live through. A restart sends nothing twice and writes nothing.
//!
//! The pass never stops a boot: a read or a post that fails warns, and the next
//! start sends what is still unsent.

use std::collections::{BTreeMap, BTreeSet};

use jojobot_domain::actor::Actor;
use jojobot_domain::clock::Clock;
use jojobot_domain::log::claims::{Reads, Writes};
use jojobot_domain::log::mail::{Post, Sender};
use jojobot_domain::mailbox::NewMessage;
use jojobot_domain::memory::capacity::{ENGINE_RECORD, RELEASE_NOTES_RECORD};
use jojobot_domain::memory::{
    EntityId, EntityKind, MemoryError, NewFact, RELEASE_NOTES_TOLD, REPORTS_TO,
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

// The shipped notes, ordered by release (newest first), then by file name.
include!(concat!(env!("OUT_DIR"), "/release_notes.rs"));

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

/// **The ids of every note this build ships that reads.**
pub(crate) fn shipped_ids() -> BTreeSet<String> {
    read_all(SHIPPED).into_iter().map(|note| note.id).collect()
}

/// The notes a bot was told, as its ledger holds them.
fn ids_in(list: &str) -> impl Iterator<Item = String> + '_ {
    list.split(',')
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_string)
}

/// The notes jojobot's own messages to a bot list, each on its last line.
fn mailed(post: Post<'_>, bot: &EntityId) -> BTreeSet<String> {
    let mail = post
        .owner(bot)
        .map(|owner| post.mail_of(owner))
        .unwrap_or_default();
    let ours = mail
        .into_iter()
        .filter(|letter| letter.posted.sender == Sender::Jojobot);
    let lists = ours.filter_map(|letter| {
        letter
            .posted
            .body
            .trim_end()
            .lines()
            .last()?
            .strip_prefix(NOTES_LINE)
    });
    lists.flat_map(ids_in).collect()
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

/// **Send each bot the notes this build ships and it has not been told.** The messages to a bot and
/// the ledger that says so are one save.
/// The binary spawns it once the listener is open, and the story harness calls it when it serves.
pub async fn send_unsent_notes(writes: &Writes, reads: &Reads, clock: &Clock) {
    send_from(SHIPPED, writes, reads, clock).await;
    // **The pass ends with a line of its own**, so a caller that reads the log can
    // tell the notes are in the boxes and the ledgers are written.
    tracing::info!("release notes pass finished");
}

/// [`send_unsent_notes`] over the notes it is given, so a case can ship others.
pub(crate) async fn send_from(
    source: &[(&str, &str)],
    writes: &Writes,
    reads: &Reads,
    clock: &Clock,
) {
    let notes = read_all(source);
    let bots = match reads.list_entities(Some(EntityKind::BOT)) {
        Ok(bots) => bots,
        Err(e) => {
            tracing::warn!(error = %e, "RELEASE NOTES NOT SENT — the bots could not be listed");
            return;
        }
    };
    for bot in bots.into_iter().filter(|bot| bot.browsable()) {
        let sent = match reads.fields(&bot.id) {
            Ok(fields) => tell(&notes, writes, reads, &bot.id, &fields, clock).await,
            Err(e) => Err(e),
        };
        match sent {
            Ok(0) => {}
            Ok(sent) => tracing::info!(bot = %bot.id, notes = sent, "release notes sent"),
            Err(e) => tracing::warn!(bot = %bot.id, error = %e, "release notes not sent"),
        }
    }
}

/// Tell one bot what it was not told, and answer how many notes that was.
async fn tell(
    notes: &[Note],
    writes: &Writes,
    reads: &Reads,
    bot: &EntityId,
    fields: &BTreeMap<String, String>,
    clock: &Clock,
) -> Result<usize, MemoryError> {
    let kept = fields.get(RELEASE_NOTES_TOLD);
    let held: BTreeSet<String> = kept.into_iter().flat_map(|list| ids_in(list)).collect();
    let mut told = reads.mail(|post| mailed(post, bot))?;
    told.extend(held.iter().cloned());
    // A note that narrows a call comes first, so it leads the first message.
    let mut unsent: Vec<&Note> = notes
        .iter()
        .filter(|note| !told.contains(&note.id))
        .collect();
    unsent.sort_by_key(|note| !note.narrows);
    let manager = fields.get(REPORTS_TO).map(String::as_str);
    let compose = |batch: &[&Note], part: Option<(usize, usize)>| NewMessage {
        to: bot.clone(),
        body: message_body(batch, manager),
        subject: Some(subject(batch, part)),
        sender: SYSTEM_SENDER.to_string(),
        sent_at: clock.now(),
        in_reply_to: None,
        supersedes: None,
        posted_by_session: None,
    };
    // **Every unsent note is sent at this start**, in as many messages as it takes, each holding
    // as many whole notes as one message can be handed whole. A note longer than any message is
    // skipped with a warning. A batch is measured with the widest part its subject can carry,
    // because the part is not known until every batch is planned.
    let too_long = |batch: &[&Note]| {
        crate::mailboxes::post_message::body_room_beyond(&compose(batch, Some((99, 99)))).is_some()
    };
    unsent.retain(|note| {
        let fits = !too_long(&[*note]);
        if !fits {
            tracing::warn!(%bot, note = %note.id, "no release note sent — the note is longer than a message can be");
        }
        fits
    });
    let mut batches: Vec<&[&Note]> = Vec::new();
    let mut rest: &[&Note] = &unsent;
    while !rest.is_empty() {
        let whole = (1..=rest.len())
            .rev()
            .find(|count| !too_long(&rest[..*count]))
            .unwrap_or(1);
        batches.push(&rest[..whole]);
        rest = &rest[whole..];
    }
    let parts = batches.len();
    let part = |at: usize| (parts > 1).then_some((at + 1, parts));
    let messages: Vec<_> = batches
        .iter()
        .enumerate()
        .map(|(at, batch)| compose(batch, part(at)))
        .collect();
    told.extend(unsent.iter().map(|note| note.id.clone()));
    if told == held {
        return Ok(0);
    }
    let (bot, day) = (bot.clone(), clock.today_in(&jiff::tz::TimeZone::UTC));
    let kept = kept.is_some();
    let telling = writes.decide(Actor::System(SYSTEM_SENDER.into()), None, move |turn| {
        for message in &messages {
            turn.post(message, false)
                .map_err(|e| MemoryError::Store(e.to_string()))?;
        }
        match kept {
            true => turn.rewrite(
                &bot,
                RELEASE_NOTES_TOLD,
                [(RELEASE_NOTES_TOLD, ledger_text(&told))],
            )?,
            false => drop(turn.capture(ledger_record(&bot, &told, day))?),
        }
        Ok::<_, MemoryError>(((), String::new()))
    });
    let job = crate::memory::capture_job::engine_capture_job(clock);
    jojobot_domain::log::claims::job::within(job, telling).await?;
    Ok(unsent.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE: &str = "title: Homer's list can be ticked\nfor: roles whose steps live in prose\nreach_for_it_when: you keep ordered steps as prose\nmiss: Ticks stay unmarked.\n\n## What you can now do\n\nTick an entry.\n\n## Example\n\nHomer ticks the tent.\n\n## What to do\n\nUpdate your process.";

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
                !(entry.path().is_dir() && super::testing::is_a_deploy_folder(&name))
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
            assert!(super::testing::is_a_deploy_folder(name), "{name}");
        }
        for name in [
            "deploy-",
            "deploy-9.2.4x",
            "deploy-9.",
            "deploy-9..2",
            "deploy-9-2-4",
            "9.2.4",
        ] {
            assert!(!super::testing::is_a_deploy_folder(name), "{name}");
        }
    }

    /// **Every file in a deploy folder is shipped, and every shipped note reads.** A
    /// file the generator omits would be written and never sent.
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

#[cfg(test)]
pub(crate) mod testing;
