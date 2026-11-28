//! **A handle written into a sentence** — stored as the name that does not
//! move, served as the name the thing wears today (rule 205).
//!
//! An agent writes `@person:milhouse rode @thing:handcart` and means two
//! things, not two words. A handle is a PATH: it carries the kind and the slug,
//! and a thing that is renamed, reparented or retyped answers to a different
//! one afterwards. Text holding the old spelling is text pointing at nothing,
//! and nothing indexes it, marks it, or knows to go and fix it.
//!
//! So a mention is resolved on the way in. What the store keeps is the badge —
//! the name a row wears for as long as it exists and cannot be made to change —
//! and what a reader gets back is the handle that badge answers to NOW. **A
//! rename changes what every past mention renders as, with nothing rewritten
//! anywhere.**
//!
//! # One mechanism, three questions
//!
//! [`named`] reads the mentions an author wrote, which is what a write guard
//! screens. [`resolved`] turns them into what the store keeps. [`rendered`]
//! turns what the store keeps back into what a reader sees. **The spelling of
//! the stored form is written down once, here** (rule 51): a second reader of
//! it is a second answer to what a stored mention is.
//!
//! # What this does NOT do
//!
//! ⛔️ **It migrates nothing.** A claim's content or a thing's prose written
//! before this mechanism existed holds the spelling its author typed, and
//! reading it back does not rewrite it — only a fresh write goes through
//! [`resolved`]. **The store's own commit messages carry no caller text at
//! all** (rule 260): jojobot marks a boundary in them with a fixed string,
//! never a caller's words, so no handle ever needs migrating there.
//!
//! ⛔️ **It renames nothing.** This stores something permanent; it does not add
//! the ability to change a handle.
//!
//! # What this is not the only user of
//!
//! **A journal beat and a mailbox message hold a handle in text on the same
//! terms a claim's words do (rule 260)** — see
//! [`crate::session::mention`] and [`crate::mailbox::mention`], which call
//! [`resolved`] and [`rendered`] directly rather than duplicating the
//! spelling of the stored form.

use super::text_edit::{TextEdit, apply_text_edit};
use super::{Entity, EntityId, kinds};

mod code;
pub(crate) use code::outside_code;
use code::{code_ranges, outside_code_beside, within};

/// **What marks a resolved mention in stored text.**
///
/// Two characters that no handle can start with, so a stored mention can never
/// be read as one somebody typed. **Pinned by a test rather than derived**: the
/// spelling is STORED and nothing outside this process declares it, so a change
/// to it is a change every row written before it disagrees with — and a row
/// cannot fail a test.
pub const MARK: &str = "@#";

/// **A mention this process cannot tell from ordinary text**, because it has
/// loaded no kinds at all.
///
/// [`kinds::resolve`] already tells this apart from *no kind by that name* —
/// [`NotAKind::SetNeverLoaded`](kinds::NotAKind::SetNeverLoaded) versus
/// [`NotAKind::NotDeclared`](kinds::NotAKind::NotDeclared) — and this is that
/// same distinction, carried to the one place a lost mention is a lost link
/// rather than a lost lookup: a caller who wrote `@person:milhouse` gets no
/// answer telling them it did not take, only text that reads as though it
/// meant nothing else, forever, once stored that way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KindsUnloaded;

/// Every entity an author named in this text, in the order they wrote them.
///
/// **Shape and kind only.** Whether the handle names anything is the caller's
/// question, asked against the store: this says what was written, and a write
/// guard says whether it is there.
///
/// **Silent on an unloaded set, on purpose.** This answers "what did the
/// author mean," and on an unloaded set that question has no answer at all —
/// callers that need to know whether the set was even readable ask
/// [`resolved`], which refuses rather than guesses.
pub fn named(kinds: &kinds::KindSet, text: &str) -> Vec<EntityId> {
    let mut found = Vec::new();
    for at in outside_code(text) {
        // **A stored mark needs no skip of its own.** What follows it is a
        // badge rather than a kind, so the read below turns it down for the
        // reason it turns down any other word.
        if let Attempt::Mention(handle, _) = handle_at(kinds, text, at) {
            found.push(handle);
        }
    }
    found
}

/// **What the store keeps**: every mention of a badged row becomes its badge.
///
/// A mention of something wearing no badge is left exactly as written. That is
/// the record the build supplies, which the build owns under its supply
/// identity and nothing renames, so its handle is as permanent as anything here.
///
/// **Refuses rather than guesses when this process has loaded no kinds.** An
/// unloaded set cannot tell `@person:milhouse` from an ordinary word, and
/// guessing "not a mention" would store the author's link as the words they
/// typed — silently, and for good, since nothing rewrites stored text later.
pub fn resolved(
    kinds: &kinds::KindSet,
    text: &str,
    known: &[Entity],
) -> Result<String, KindsUnloaded> {
    if any_unknowable(kinds, &[text]) {
        return Err(KindsUnloaded);
    }
    Ok(rewrite(text, |at, in_code| {
        if in_code {
            return None;
        }
        let Attempt::Mention(handle, end) = mention_at(kinds, text, at, known) else {
            return None;
        };
        let badge = known
            .iter()
            .find(|e| e.id == handle)?
            .badge
            .as_deref()
            .filter(|badge| !badge.is_empty())?;
        Some((format!("{MARK}{badge}"), end))
    }))
}

/// **What a reader sees**: every stored mention becomes the handle its badge
/// answers to today.
///
/// Two things cannot be rendered as a link, and they are told apart because
/// they are stored differently — never by how they are dressed.
///
/// * **A badge nothing wears.** jojobot held this link and the row it named is
///   not in the store. The badge stays, so a person has something to go and
///   look for.
/// * **A handle nothing answers.** It was never made a link: it is text that
///   looks like a handle, out of prose written before mentions existed.
///
/// ⛔️ **Neither is served bare.** A broken link that renders as ordinary text
/// reads as a sentence that is complete, and the reader has no way to know the
/// pointer is gone.
pub fn rendered(kinds: &kinds::KindSet, text: &str, known: &[Entity]) -> String {
    rendered_mapped(kinds, text, known).0
}

/// **One rewritten piece of a rendering**: the stored bytes of a mention, and
/// the served bytes they became. Both ranges are in bytes of their own text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    /// Where the mention sits in the stored text.
    pub stored: std::ops::Range<usize>,
    /// Where what replaced it sits in the served text.
    pub served: std::ops::Range<usize>,
}

/// **What [`rendered`] serves, and where each rewritten piece of it came from.**
///
/// The pieces are the only places the two texts differ, in order, so a place in
/// the served text outside every piece is a place in the stored text a fixed
/// distance away. A caller that changes the served text and has to write the
/// stored text uses the map to carry the change over without touching a stored
/// byte outside it.
pub fn rendered_mapped(
    kinds: &kinds::KindSet,
    text: &str,
    known: &[Entity],
) -> (String, Vec<Piece>) {
    rendered_mapped_beside(kinds, text, Beside::Nothing, known)
}

/// **The other field of a claim, as stored, when one field is read or edited.**
/// What is code in one field can depend on the other: a fence that opens on the
/// content line closes in the details. The words are joined as
/// [`words_joined`] joins them, and the code found over both is placed back in
/// the one field being read.
#[derive(Debug, Clone, Copy)]
pub enum Beside<'a> {
    /// No other field, or one that cannot be read beside this one.
    Nothing,
    /// The content, when the field read is the details.
    Before(&'a str),
    /// The details, when the field read is the content.
    After(&'a str),
}

impl Beside<'_> {
    /// Where the code is in `text`, read beside the other field.
    fn code_in(self, text: &str) -> Vec<std::ops::Range<usize>> {
        let (joined, window) = match self {
            Beside::Before(lead) if !super::breaks_the_row(lead) => {
                let skip = lead.len() + WORDS_BREAK.len();
                (
                    format!("{lead}{WORDS_BREAK}{text}"),
                    skip..skip + text.len(),
                )
            }
            Beside::After(trail) if !super::breaks_the_row(text) => {
                (format!("{text}{WORDS_BREAK}{trail}"), 0..text.len())
            }
            _ => return code_ranges(text),
        };
        code_ranges(&joined)
            .into_iter()
            .filter_map(|range| {
                let (start, end) = (range.start.max(window.start), range.end.min(window.end));
                (start < end).then(|| start - window.start..end - window.start)
            })
            .collect()
    }
}

/// [`rendered_mapped`] for one field of a claim, with the code decided beside the
/// other field.
pub fn rendered_mapped_beside(
    kinds: &kinds::KindSet,
    text: &str,
    beside: Beside<'_>,
    known: &[Entity],
) -> (String, Vec<Piece>) {
    rewrite_mapped_in(text, &beside.code_in(text), |at, in_code| {
        if text[at..].starts_with(MARK) {
            let badge = run_of(text, at + MARK.len(), is_badge_byte);
            if badge.is_empty() {
                return None;
            }
            let end = at + MARK.len() + badge.len();
            return Some(match wearing(known, badge) {
                Some(entity) => (format!("@{}", entity.id.as_str()), end),
                None => (format!("{MARK}{badge} {GONE}"), end),
            });
        }
        if in_code {
            return None;
        }
        let Attempt::Mention(handle, end) = mention_at(kinds, text, at, known) else {
            return None;
        };
        match known.iter().any(|e| e.id == handle) {
            // It reads as a link and it names something that is here. Nothing
            // to say: marking it would be reporting damage that is not there.
            true => None,
            false => Some((format!("@{} {UNKNOWN}", handle.as_str()), end)),
        }
    })
}

/// **The stored text after a find and replace made over the served text.**
///
/// A caller reads a claim as [`rendered`] serves it, so its `find` means what
/// recall shows: it is matched there, with the same count and the same refusals
/// as any text edit. The change is then carried to the stored text through the
/// rendering map, and **every stored byte outside the span the find covered is
/// kept exactly as stored** (rule 449). A mark inside code stays a mark, a typed
/// handle in old prose stays the words that were typed, and the notes a render
/// adds after a broken mention are never written into the text. The text a
/// caller sent is not parsed, so a claim whose stored text a rewrite of the
/// whole would refuse can still be edited outside the broken part.
///
/// **Only the words that replace the find are resolved**, and in the text they
/// land in: a handle in them becomes a mark when it sits outside code, and stays
/// the words that were typed inside code (rule 450).
///
/// A find that starts or ends inside a link names no place in the stored text,
/// so it is refused, and the refusal says to include the whole handle. A find
/// that covers a link whole replaces it, which is how a broken link is deleted.
///
/// `Err(handle)` inside the answer is a handle in the replacement that names
/// nothing, which the caller answers as blocked with candidates.
pub fn edited_stored(
    kinds: &kinds::KindSet,
    address: &super::FactAddress,
    stored: &str,
    beside: Beside<'_>,
    edit: &TextEdit,
    known: &[Entity],
) -> Result<Result<String, EntityId>, super::MemoryError> {
    refuse_forged(&[&edit.replace], known)?;
    if any_unknowable(kinds, &[&edit.replace]) {
        return Err(unloaded(KindsUnloaded));
    }
    let (served, pieces) = rendered_mapped_beside(kinds, stored, beside, known);
    let (after, done) = apply_text_edit(address, &served, edit)?;
    let found = done.start..done.start + edit.find.len();
    for piece in &pieces {
        for edge in [found.start, found.end] {
            if piece.served.start < edge && edge < piece.served.end {
                return Err(super::MemoryError::InvalidFact(format!(
                    "`find` starts or ends inside the link '{}'. Send the whole handle in `find`, \
                     or leave it out.",
                    &served[piece.served.clone()]
                )));
            }
        }
    }
    // **Where the span sits in the stored text**: the served place, less how
    // much longer the served pieces before it are than the stored ones they
    // came from. A place on a piece's edge counts the pieces ended before it.
    let stored_at = |served_at: usize| {
        let longer: isize = pieces
            .iter()
            .filter(|piece| piece.served.end <= served_at)
            .map(|piece| piece.served.len() as isize - piece.stored.len() as isize)
            .sum();
        (served_at as isize - longer) as usize
    };
    // **The replacement, resolved where it now sits.** Its position in the
    // text the reader will see decides what is code, and a handle that runs past
    // its end is a link this edit would half write.
    let put = found.start..found.start + edit.replace.len();
    let mut resolved = String::with_capacity(edit.replace.len());
    let mut cut = put.start;
    for at in outside_code_beside(&after, beside) {
        if !put.contains(&at) {
            continue;
        }
        let Attempt::Mention(handle, end) = mention_at(kinds, &after, at, known) else {
            continue;
        };
        if end > put.end {
            return Err(super::MemoryError::InvalidFact(format!(
                "`replace` ends inside the handle '@{}'. Send the whole handle in `replace`, or \
                 leave it out.",
                handle.as_str()
            )));
        }
        let Some(entity) = known.iter().find(|e| e.id == handle) else {
            return Ok(Err(handle));
        };
        // A thing wearing no badge is the record the build supplies: its handle
        // is as permanent as anything here, so it is kept as written.
        let Some(badge) = entity.badge.as_deref().filter(|badge| !badge.is_empty()) else {
            continue;
        };
        resolved.push_str(&after[cut..at]);
        resolved.push_str(&format!("{MARK}{badge}"));
        cut = end;
    }
    resolved.push_str(&after[cut..put.end]);
    Ok(Ok(format!(
        "{}{}{}",
        &stored[..stored_at(found.start)],
        resolved,
        &stored[stored_at(found.end)..]
    )))
}

/// **Where a mention sits in text a reader is about to see, and what it
/// points at** — for a caller that wants to draw a mention as something
/// rather than serve it as a string.
///
/// **Reads served text, not stored text.** Only [`rendered`]'s output is a
/// safe input: the two shapes it cannot make followable — a badge nothing
/// wears, a handle nothing answers — are told apart by their trailing marker,
/// which is what this reads to leave them out. **Neither becomes a link, and
/// this is the one place that rule is enforced**: a caller that walks the
/// result never has to re-derive it.
pub fn followable(kinds: &kinds::KindSet, text: &str) -> Vec<(std::ops::Range<usize>, EntityId)> {
    let mut found = Vec::new();
    for at in outside_code(text) {
        // **A stored mark parses as no handle at all**, so it is already
        // excluded — `handle_at` needs `kind:` right after the `@`, and `#`
        // is never that.
        let Attempt::Mention(handle, end) = roster::mention_among(kinds, text, at, &|_| true)
        else {
            continue;
        };
        if text[end..].starts_with(&format!(" {UNKNOWN}")) {
            continue;
        }
        found.push((at..end, handle));
    }
    found
}

/// Where mentions sit in one text, and what each points at.
pub type Followed = Vec<(std::ops::Range<usize>, EntityId)>;

/// [`followable`] for a claim's words as a reader is served them: the mentions in
/// the content and in the details, each placed in its own text, with what is
/// code decided over both as one text.
pub fn followable_words(
    kinds: &kinds::KindSet,
    content: &str,
    details: Option<&str>,
) -> (Followed, Followed) {
    let Some(text) = words_joined(content, details) else {
        return (
            followable(kinds, content),
            details
                .map(|details| followable(kinds, details))
                .unwrap_or_default(),
        );
    };
    let details_from = content.len() + WORDS_BREAK.len();
    let (mut in_content, mut in_details) = (Vec::new(), Vec::new());
    for (span, handle) in followable(kinds, &text) {
        // A handle holds no line break, so a span never runs across the join.
        if span.end <= content.len() {
            in_content.push((span, handle));
        } else if span.start >= details_from {
            in_details.push((span.start - details_from..span.end - details_from, handle));
        }
    }
    (in_content, in_details)
}

/// **A link whose thing is no longer in the store.**
const GONE: &str = "(gone)";

/// **Text shaped like a handle that jojobot never made a link.**
const UNKNOWN: &str = "(no such handle)";

/// **The entity a badge reads as**: the one wearing it, or the one it was folded
/// into when a merge folded it away, through a survivor folded in its turn. The
/// badge is a pointer to the row and the row forwards, so the mention is served
/// as the thing the row became and the stored text is left as it is. A row whose
/// forwarding loops reads as itself, since a rendering has no way to refuse.
fn wearing<'a>(known: &'a [Entity], badge: &str) -> Option<&'a Entity> {
    let worn = known
        .iter()
        .find(|e| e.badge.as_deref().is_some_and(|worn| worn == badge))?;
    let end = super::claim_walk::follow_thing::<_, super::claim_walk::MergeLoop>(&worn.id, |at| {
        Ok(known
            .iter()
            .find(|e| &e.id == *at)
            .and_then(|e| e.merged_into.as_ref()))
    });
    Some(match end {
        Ok(id) => known.iter().find(|e| &e.id == id).unwrap_or(worn),
        Err(_) => worn,
    })
}

/// Walk every `@` in the text and let `at` decide what replaces it, told
/// whether the `@` sits inside code.
///
/// **One walk for both directions**, so the two can never disagree about where
/// a mention starts or ends. **It offers the `@` inside code too**, because the
/// stored mark is jojobot's own and is read wherever it sits: a handle in a code
/// span was resolved before code was literal, and the row holds the badge there.
fn rewrite(text: &str, at: impl Fn(usize, bool) -> Option<(String, usize)>) -> String {
    rewrite_mapped(text, at).0
}

/// [`rewrite`], and where each piece it replaced sat before and sits after.
fn rewrite_mapped(
    text: &str,
    at: impl Fn(usize, bool) -> Option<(String, usize)>,
) -> (String, Vec<Piece>) {
    rewrite_mapped_in(text, &code_ranges(text), at)
}

/// [`rewrite_mapped`] over code ranges the caller already found.
fn rewrite_mapped_in(
    text: &str,
    code: &[std::ops::Range<usize>],
    at: impl Fn(usize, bool) -> Option<(String, usize)>,
) -> (String, Vec<Piece>) {
    let mut out = String::with_capacity(text.len());
    let mut pieces = Vec::new();
    let mut cut = 0;
    for (start, _) in text.match_indices('@') {
        if start < cut {
            continue;
        }
        let Some((replacement, end)) = at(start, within(code, start)) else {
            continue;
        };
        out.push_str(&text[cut..start]);
        let served_from = out.len();
        out.push_str(&replacement);
        pieces.push(Piece {
            stored: start..end,
            served: served_from..out.len(),
        });
        cut = end;
    }
    out.push_str(&text[cut..]);
    (out, pieces)
}

/// What trying to read a mention at `at` turned up.
enum Attempt {
    /// A real mention: the handle and where it ends.
    Mention(EntityId, usize),
    /// This shape is not a mention, whatever the kind set holds — no colon,
    /// no slug, or a kind this process has loaded and does not declare.
    NotAMention,
    /// This shapes exactly like a mention, and this process cannot say
    /// whether it is one: it has loaded no kinds at all, so every token
    /// fails to resolve the same way a typo would.
    Unknowable,
}

/// The handle written at `at`, and where it ends.
///
/// **A kind this instance does not hold is not a mention at all**, so `@` in
/// front of an ordinary word is ordinary text. That is the discriminator: a
/// mention names a kind, and the set of kinds is data this process loaded.
///
/// **A process that has loaded no kinds cannot draw that line.**
/// [`kinds::resolve`] fails every token the same way then — the same
/// ambiguity `resolve` itself refuses rather than guesses at — so this says
/// so explicitly instead of quietly picking the answer that looks safest.
fn handle_at(kinds: &kinds::KindSet, text: &str, at: usize) -> Attempt {
    let rest = &text[at + 1..];
    let Some((kind, _)) = rest.split_once(':') else {
        return Attempt::NotAMention;
    };
    // **The run of slug bytes, whole.** A trailing hyphen is not trimmed: a
    // slug may end in one, so trimming would read a mention as naming a
    // different thing than the author wrote. Checked before the kind
    // resolves: a shape with no slug at all is not a mention regardless of
    // what the kind set holds, so it is never ambiguous either.
    let slug = run_of(text, at + 1 + kind.len() + 1, is_slug_byte);
    if slug.is_empty() {
        return Attempt::NotAMention;
    }
    let (numbers, end) = roster::number_chain(text, at + 1 + kind.len() + 1 + slug.len());
    match kinds.standing(kind) {
        Ok(()) => Attempt::Mention(EntityId(format!("{kind}:{slug}{numbers}")), end),
        Err(kinds::NotAKind::SetNeverLoaded) => Attempt::Unknowable,
        Err(kinds::NotAKind::NotDeclared { .. }) => Attempt::NotAMention,
    }
}

pub mod roster;
use roster::mention_at;
pub use roster::{
    Offers, Roster, known_among_reads, known_among_with, roster_for_reads, roster_for_with,
    served_names, wanted_by, wanted_in_expression, wanted_names,
};
#[cfg(any(test, feature = "testing"))]
pub use roster::{render_roster, roster_for_whole};

/// The permanent key of a name resolved by the State's write roster. An
/// unresolved name or a build-owned record with no badge keeps its spelling.
pub fn storage_key(name: &str, known: &[Entity]) -> String {
    super::resolve_handle(&EntityId(name.to_string()), known, &[])
        .map(|entity| entity.badge.clone().unwrap_or_else(|| entity.id.0.clone()))
        .unwrap_or_else(|| name.to_string())
}

/// **Whether a caller's text carries the stored mark.** [`rendered`] reads an
/// `@` and `#` followed by a badge as a link to whatever wears that badge, so
/// text a caller wrote in that shape needs its target checked. The question
/// identifies the stored spelling; each text owner decides whether its target
/// is known. A mark with no badge after it reads as ordinary text and is
/// not one.
pub fn forged_mark(text: &str) -> bool {
    text.match_indices('@').any(|(at, _)| {
        text[at..].starts_with(MARK) && !run_of(text, at + MARK.len(), is_badge_byte).is_empty()
    })
}

/// The error a write reaches for when [`resolved`] refuses. A single spelling
/// so every call site names the same failure the same way.
fn unloaded(_: KindsUnloaded) -> super::MemoryError {
    super::MemoryError::KindsNeverLoaded { attempted: None }
}

/// **A copied stored link is checked against the same roster as a handle.**
/// The mark is not authority: an unknown badge is refused, including in code,
/// where a stored link still renders. Known badges already are resolved links.
fn refuse_forged(text: &[&str], known: &[Entity]) -> Result<(), super::MemoryError> {
    for part in text {
        for (at, _) in part.match_indices(MARK) {
            let badge = run_of(part, at + MARK.len(), is_badge_byte);
            if !badge.is_empty() && !known.iter().any(|e| e.badge.as_deref() == Some(badge)) {
                return Err(super::MemoryError::InvalidFact(format!(
                    "the stored link '{MARK}{badge}' names no thing jojobot knows. \
                     Write @kind:slug to link an existing thing, or leave the '{MARK}' off."
                )));
            }
        }
    }
    Ok(())
}

/// **What the words of a claim would be refused for, asked before anything is
/// written.** An unknown stored badge is refused, and a handle that names nothing
/// is refused with candidates: the two refusals a capture gets, for
/// a caller that has many claims to write and must know none is refused before
/// it writes the first.
pub fn refusal_for_text(text: &[&str], known: &Roster) -> Option<super::MemoryError> {
    refuse_forged(text, known)
        .err()
        .or_else(|| screen_or_unknown(text, known))
}

/// How a claim's content and its details are joined when the question is what
/// is code: a blank line, so an inline span can never run from one into the other.
const WORDS_BREAK: &str = "\n\n";

/// **A claim's content and details as the one text a reader reads.** A fence that
/// opens on the content line closes in the details, and neither field alone holds
/// a fenced block, so what is code is decided over both together. **Nothing
/// changes for a claim whose content does not open a fence**: the blank line
/// between the two keeps a span from crossing, and a fence in the details alone is
/// the same fence either way. `None` when there are no details, and when the
/// content is not one line (a store never holds such a claim, so this is only
/// a guard against reading one as two).
fn words_joined(content: &str, details: Option<&str>) -> Option<String> {
    let details = details?;
    (!super::breaks_the_row(content)).then(|| format!("{content}{WORDS_BREAK}{details}"))
}

/// A text read through [`words_joined`], cut back into content and details at
/// the blank line it was joined with. Content is one line and a replacement holds
/// no line break, so the first blank line is the join.
fn words_split(text: String) -> (String, Option<String>) {
    match text.split_once(WORDS_BREAK) {
        Some((content, details)) => (content.to_string(), Some(details.to_string())),
        None => (text, None),
    }
}

/// The texts a claim's words are read as: one joined text, or the content and the
/// details each as they stand.
fn words_text(content: &str, details: Option<&str>) -> Vec<String> {
    match words_joined(content, details) {
        Some(text) => vec![text],
        None => std::iter::once(content)
            .chain(details)
            .map(str::to_string)
            .collect(),
    }
}

/// Every entity a claim's words name, over content and details as one text.
/// **A numbered address is read as one only where `holds` says the roster has the
/// member or the collection's marker**; a walk over served text holds neither, so
/// there `/N` stays words and the mention is the collection.
pub fn named_words(
    kinds: &kinds::KindSet,
    content: &str,
    details: Option<&str>,
    holds: &dyn Fn(&EntityId) -> bool,
) -> Vec<EntityId> {
    let mut found = Vec::new();
    for text in words_text(content, details) {
        for at in outside_code(&text) {
            if let Attempt::Mention(handle, _) = roster::mention_among(kinds, &text, at, holds) {
                found.push(handle);
            }
        }
    }
    found
}

/// [`resolved`] for a claim's words: what the store keeps of the content and of
/// the details, with what is code decided over both as one text.
pub fn resolved_words(
    kinds: &kinds::KindSet,
    content: &str,
    details: Option<&str>,
    known: &[Entity],
) -> Result<(String, Option<String>), KindsUnloaded> {
    match words_joined(content, details) {
        Some(text) => Ok(words_split(resolved(kinds, &text, known)?)),
        None => Ok((
            resolved(kinds, content, known)?,
            details.map(|d| resolved(kinds, d, known)).transpose()?,
        )),
    }
}

/// [`rendered`] for a claim's words: what a reader sees of the content and of the
/// details, with what is code decided over both as one text.
pub fn rendered_words(
    kinds: &kinds::KindSet,
    content: &str,
    details: Option<&str>,
    known: &[Entity],
) -> (String, Option<String>) {
    match words_joined(content, details) {
        Some(text) => words_split(rendered(kinds, &text, known)),
        None => (
            rendered(kinds, content, known),
            details.map(|d| rendered(kinds, d, known)),
        ),
    }
}

/// [`refusal_for_text`] for a claim's words: what they would be refused for, with
/// what is code decided over content and details as one text.
pub fn refusal_for_words(
    content: &str,
    details: Option<&str>,
    known: &Roster,
) -> Option<super::MemoryError> {
    let parts: Vec<&str> = std::iter::once(content).chain(details).collect();
    refuse_forged(&parts, known).err().or_else(|| {
        let texts = words_text(content, details);
        let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
        screen_or_unknown(&texts, known)
    })
}

/// Whether any of this text holds a mention-shaped substring this process
/// cannot resolve because it has loaded no kinds.
fn any_unknowable(kinds: &kinds::KindSet, text: &[&str]) -> bool {
    text.iter().any(|part| {
        outside_code(part)
            .into_iter()
            .any(|at| matches!(handle_at(kinds, part, at), Attempt::Unknowable))
    })
}

/// The run of bytes from `from` that `keeps` accepts.
fn run_of(text: &str, from: usize, keeps: fn(u8) -> bool) -> &str {
    let bytes = text.as_bytes();
    let mut end = from;
    while end < bytes.len() && keeps(bytes[end]) {
        end += 1;
    }
    &text[from..end]
}

fn is_slug_byte(b: u8) -> bool {
    b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'
}

/// A badge is drawn from the handle alphabet, which is a subset of the slug
/// bytes — so the same character ends both, and a mention followed by
/// punctuation reads the same in either direction.
fn is_badge_byte(b: u8) -> bool {
    crate::handle::ALPHABET.contains(&b)
}

/// **A saved expression, with every handle in it bound to the id its thing
/// wears.** The values an expression compares keys against are read where they
/// sit; one that is a handle becomes the stored mark and the badge, exactly as a
/// mention in a claim's words does, so a rename of the thing changes what the
/// expression reads as and nothing stored is rewritten.
///
/// **A handle that names nothing is refused with candidates**, the rule an
/// edge's object faces. A value that is not shaped like a handle is left as
/// written, and so is a handle of a record the build supplies, which wears no
/// badge. An expression that does not parse is refused with the words the
/// parser gives.
pub fn bound_expression(text: &str, known: &Roster) -> Result<String, super::MemoryError> {
    let values = super::filter::expression::saved_value_words(text)?;
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut cut = 0;
    for value in values {
        let handle = EntityId(value.text.trim().to_string());
        // A value is a handle when its kind is one this process knows; the rest
        // is ordinary text, a time or a word with a colon in it.
        if handle.kind().is_none() {
            continue;
        }
        let Some(entity) = known.iter().find(|e| e.id == handle) else {
            let nearest = roster::screened(&handle, known, &known.offers);
            return Err(super::MemoryError::UnknownEntity {
                attempted: handle.to_string(),
                nearest,
            });
        };
        let Some(badge) = entity.badge.as_deref().filter(|badge| !badge.is_empty()) else {
            continue;
        };
        out.extend(&chars[cut..value.start]);
        out.push_str(&format!("{MARK}{badge}"));
        cut = value.end;
    }
    out.extend(&chars[cut..]);
    Ok(out)
}

/// **A saved expression as a reader sees it**: every stored mark and badge is the
/// handle its thing wears today. A badge nothing wears stays as it is, so the
/// expression still reads and matches nothing rather than naming a thing that
/// is not there.
pub fn unbound_expression(text: &str, known: &[Entity]) -> String {
    // Only the stored mark is read here, and the mark is jojobot's own, so it is
    // read inside code as well (rule 450, 2176).
    rewrite(text, |at, _in_code| {
        if !text[at..].starts_with(MARK) {
            return None;
        }
        let badge = run_of(text, at + MARK.len(), is_badge_byte);
        if badge.is_empty() {
            return None;
        }
        let entity = wearing(known, badge)?;
        Some((entity.id.to_string(), at + MARK.len() + badge.len()))
    })
}

/// **Bind the handles in every key declared to hold an expression**, on the way
/// in. The one place a field value is bound as text: a field that names a thing
/// as a whole value is bound by the store, and one that holds a saved expression
/// is bound here, so a view's `where` follows a rename.
fn bind_expression_fields(
    fields: &mut std::collections::BTreeMap<String, String>,
    declared: &[super::types::DeclaredType],
    known: &Roster,
    owner: &EntityId,
) -> Result<(), super::MemoryError> {
    for (key, value) in fields.iter_mut() {
        if holds_an_expression(key, declared) {
            // The refusal names the thing the line was written on and the key,
            // because the caller sent a field of a record and not the line alone.
            *value = bound_expression(value, known).map_err(|refused| match refused {
                super::MemoryError::InvalidQuery(words) => super::MemoryError::InvalidQuery(
                    format!("the '{key}' of {owner} is a saved expression, and {words}"),
                ),
                other => other,
            })?;
        }
    }
    Ok(())
}

/// Whether any declaration says this key holds an expression.
pub(crate) fn holds_an_expression(key: &str, declared: &[super::types::DeclaredType]) -> bool {
    declared
        .iter()
        .filter_map(|d| d.field(key))
        .any(|f| f.holds == super::types::ValueType::Expression)
}

/// **The strings of a fact a reader is served rendered**: its words, the reason an
/// archive records, and the value of each key declared to hold an expression.
pub(crate) fn fact_texts<'a>(
    fact: &'a super::Fact,
    declared: &[super::types::DeclaredType],
) -> Vec<&'a str> {
    let mut texts = vec![fact.content.as_str()];
    texts.extend(fact.details.as_deref());
    texts.extend(field_texts(&fact.fields, declared));
    texts
}

/// The values of the fields a render reads: the archive reason, and each expression.
pub(crate) fn field_texts<'a>(
    fields: &'a std::collections::BTreeMap<String, String>,
    declared: &[super::types::DeclaredType],
) -> Vec<&'a str> {
    fields
        .iter()
        .filter(|(key, _)| *key == super::ARCHIVE_REASON || holds_an_expression(key, declared))
        .map(|(_, value)| value.as_str())
        .collect()
}

/// The strings of a scanned document a reader is served rendered.
pub(crate) fn doc_texts<'a>(
    doc: &'a super::search::DocScan,
    declared: &[super::types::DeclaredType],
) -> Vec<&'a str> {
    let mut texts = vec![doc.prose.as_str()];
    texts.extend(field_texts(&doc.fields, declared));
    for fact in &doc.facts {
        texts.extend(fact_texts(fact, declared));
    }
    texts
}

/// **A claim's text as a reader is served it**: its words rendered, and its fields.
/// The one rendering, shared by the layer over a store and by the claims State's
/// reads, so the two cannot serve a claim differently.
pub(crate) fn render_fact_for_reader(
    kinds: &kinds::KindSet,
    fact: &mut super::Fact,
    known: &[Entity],
    declared: &[super::types::DeclaredType],
) {
    (fact.content, fact.details) =
        rendered_words(kinds, &fact.content, fact.details.as_deref(), known);
    render_fields_for_reader(kinds, &mut fact.fields, known, declared);
}

/// **The field values that are words or expressions, as a reader is served them.**
/// Every other value is returned as the store served it.
///
/// Used over a fact's own fields and over the folded fields a scan carries.
/// [`Reads::fields`](crate::log::claims::Reads::fields) unbinds the same keys at its own
/// door, so a thing's fields read the same by either.
pub(crate) fn render_fields_for_reader(
    kinds: &kinds::KindSet,
    fields: &mut std::collections::BTreeMap<String, String>,
    known: &[Entity],
    declared: &[super::types::DeclaredType],
) {
    for (key, value) in fields.iter_mut() {
        // **The reason an archive records is words a reader is served.** It is
        // made from the details the layer resolved on the way in, so it is kept
        // with its mentions as badges and is rendered like the claim's own words.
        if key == super::ARCHIVE_REASON {
            *value = rendered(kinds, value, known);
            continue;
        }
        if holds_an_expression(key, declared) {
            *value = unbound_expression(value, known);
        }
    }
}

/// **The note a field write carries, as a reader is served it.**
pub(crate) fn render_write_note(
    kinds: &kinds::KindSet,
    write: &mut super::FieldWrite,
    known: &[Entity],
) {
    if let Some(note) = &write.note {
        write.note = Some(rendered(kinds, note, known));
    }
}

pub(crate) fn render_backing_for_reader(
    kinds: &kinds::KindSet,
    backing: &mut std::collections::BTreeMap<String, super::FieldBacking>,
    known: &[Entity],
) {
    for held in backing.values_mut() {
        if let Some(note) = &held.note {
            held.note = Some(rendered(kinds, note, known));
        }
    }
}

/// **One wording of a claim, as a reader is served it.**
pub(crate) fn render_claim_write(
    kinds: &kinds::KindSet,
    write: &mut super::ClaimWrite,
    known: &[Entity],
) {
    (write.content, write.details) =
        rendered_words(kinds, &write.content, write.details.as_deref(), known);
}

/// **The page a version of a thing held, as a reader is served it.** Names and
/// aliases are text a caller wrote as is, and stay.
pub(crate) fn render_version_prose(
    kinds: &kinds::KindSet,
    version: &mut super::EntityVersion,
    known: &[Entity],
) {
    if let Some(snapshot) = &mut version.snapshot {
        snapshot.prose = rendered(kinds, &snapshot.prose, known);
    }
}

/// **The reason an archived thing was archived for, as a reader is served it.** It
/// is free text a caller wrote and carries mentions like any other.
pub(crate) fn render_archive_reason(kinds: &kinds::KindSet, entity: &mut Entity, known: &[Entity]) {
    if let Some(archived) = entity.archived.as_mut() {
        archived.reason = rendered(kinds, &archived.reason, known);
    }
}

/// **A thing's fields as `fields` serves them**: each value of a key declared to hold
/// an expression is unbound, and no other value changes.
pub(crate) fn unbind_fields_for_reader(
    fields: &mut std::collections::BTreeMap<String, String>,
    known: &[Entity],
    declared: &[super::types::DeclaredType],
) {
    for (key, value) in fields.iter_mut() {
        if holds_an_expression(key, declared) {
            *value = unbound_expression(value, known);
        }
    }
}

/// **A whole document as a reader is served it**: its page, its folded fields and
/// every claim on it.
pub(crate) fn render_scan_for_reader(
    kinds: &kinds::KindSet,
    doc: &mut super::search::DocScan,
    known: &[Entity],
    declared: &[super::types::DeclaredType],
) {
    doc.prose = rendered(kinds, &doc.prose, known);
    // The folded fields ride the scan, and a reader that takes them from it
    // is served what `fields` serves: a saved expression unbound.
    render_fields_for_reader(kinds, &mut doc.fields, known, declared);
    for fact in &mut doc.facts {
        render_fact_for_reader(kinds, fact, known, declared);
    }
}

// --- the steps a write takes over the names a State holds ------------------

/// **A write may not name something that is not there.**
///
/// The same rule an edge's object faces and a record's refs face: every
/// entity a claim names must already exist, so a mention is screened rather
/// than stored as a spelling nobody can follow. A caller that meant the
/// words rather than the link changes the words; a caller that meant the
/// link creates the thing, which is two deliberate steps exactly as it is
/// everywhere else here.
///
/// **Says nothing about a mention this process cannot resolve at all** —
/// an unloaded set makes `named` see no mentions rather than an absent
/// one, so this never finds anything to block over it. That refusal
/// belongs to [`resolved`], which every caller of this also calls on the
/// same text right after: one property, checked once, rather than a copy
/// here that would only ever agree with it.
fn screen<T>(text: &[&str], known: &Roster) -> Option<super::Guarded<T>> {
    first_unresolved(text, known).map(|(attempted, candidates)| super::Guarded::Blocked {
        attempted,
        candidates,
    })
}

/// **[`screen`] for a claim's words**, over content and details as one
/// text, so a handle inside a fence that opens on the content line is code.
fn screen_words<T>(
    content: &str,
    details: Option<&str>,
    known: &Roster,
) -> Option<super::Guarded<T>> {
    let texts = words_text(content, details);
    let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
    screen(&texts, known)
}

/// **The same rule, answered as an error.**
///
/// `retract` and `merge` return `Retraction`/`Merge` directly — neither
/// carries a `Guarded` shape to answer blocked in. A mention naming
/// nothing is the same near-miss the write guard already raises for
/// any OTHER absent handle on these two verbs (an unknown address, an
/// unknown duplicate or survivor): [`super::MemoryError::UnknownEntity`],
/// which the surface already renders as blocked-with-candidates.
fn screen_or_unknown(text: &[&str], known: &Roster) -> Option<super::MemoryError> {
    first_unresolved(text, known).map(|(attempted, nearest)| super::MemoryError::UnknownEntity {
        attempted: attempted.to_string(),
        nearest,
    })
}

/// **The mention screen's shared core**: the first handle named in this
/// text that nothing answers to, and what the guard found nearby.
/// [`screen`] and [`screen_or_unknown`] each wrap this in
/// the shape their own caller's return type can carry.
fn first_unresolved(
    text: &[&str],
    known: &Roster,
) -> Option<(EntityId, Vec<super::guard::EntityMatch>)> {
    for part in text {
        for at in outside_code(part) {
            let Attempt::Mention(handle, _) = mention_at(&known.kinds, part, at, known) else {
                continue;
            };
            if known.iter().any(|e| e.id == handle) {
                continue;
            }
            let candidates = roster::screened(&handle, known, &known.offers);
            return Some((handle, candidates));
        }
    }
    None
}

/// **A claim's words resolved for writing, once, over any source of names.** Every
/// handle an author wrote becomes the badge its row wears; a stored mark that names
/// nothing is refused; a mention that names nothing blocks the write. The roster
/// comes back so the claim the write hands back is rendered with it.
pub async fn prepare_fact<S: roster::NameSource + ?Sized>(
    source: &S,
    fact: super::NewFact,
) -> Result<super::Guarded<(super::NewFact, Roster)>, super::MemoryError> {
    let said = [
        fact.content.as_str(),
        fact.details.as_deref().unwrap_or(""),
        fact.drop_because.as_deref().unwrap_or(""),
    ];
    let known = roster::roster_from(source, &said, super::Wanted::default()).await?;
    refuse_forged(&said, &known)?;
    if let Some(blocked) = screen_words(&fact.content, fact.details.as_deref(), &known) {
        return Ok(blocked);
    }
    let mut fields = fact.fields.clone();
    roster::bind_where_in(source, &mut fields, &known, &fact.subject).await?;
    let (content, details) =
        resolved_words(&known.kinds, &fact.content, fact.details.as_deref(), &known)
            .map_err(unloaded)?;
    // **A new list entry that names one thing is about it**: the edge is drawn
    // from the words the author wrote, and an object the caller sent wins.
    let edge = match (&fact.edge, super::entries::is_new_entry(&fact)) {
        (None, true) => {
            match super::entries::named_in(&known.kinds, &fact.content, &fact.subject) {
                super::entries::Named::One(object) => {
                    Some(super::Edge::new(super::EdgeShape::Connection, object))
                }
                _ => None,
            }
        }
        _ => fact.edge.clone(),
    };
    let fact = super::NewFact {
        fields,
        content,
        details,
        edge,
        drop_because: roster::resolved_reason(fact.drop_because.as_deref(), &known)?,
        ..fact
    };
    Ok(super::Guarded::Written((fact, known)))
}

/// **A reason resolved for writing, once, over any source of names**: the text to store
/// and the roster its answer is rendered with. A stored mark that names nothing is
/// refused. With `screened`, a handle that names nothing is refused too, as an unknown
/// thing with the candidates the guard found.
pub async fn prepared_reason<S: roster::NameSource + ?Sized>(
    source: &S,
    reason: Option<&str>,
    screened: bool,
) -> Result<(Option<String>, Roster), super::MemoryError> {
    let said = [reason.unwrap_or("")];
    let known = roster::roster_from(source, &said, super::Wanted::default()).await?;
    refuse_forged(&said, &known)?;
    if screened && let Some(err) = screen_or_unknown(&said, &known) {
        return Err(err);
    }
    let stored = reason
        .map(|reason| resolved(&known.kinds, reason, &known))
        .transpose()
        .map_err(unloaded)?;
    Ok((stored, known))
}

/// **The names a write's answer needs to render**: the roster its words made, and the
/// names the claims it hands back hold. A claim the write did not re-word keeps the
/// marks it was stored with, which the text the caller sent does not name.
pub async fn known_beside_in<S: roster::NameSource + ?Sized>(
    source: &S,
    known: &Roster,
    facts: &[&super::Fact],
    declared: &[super::types::DeclaredType],
) -> Result<Roster, super::MemoryError> {
    let texts: Vec<&str> = facts
        .iter()
        .flat_map(|fact| fact_texts(fact, declared))
        .collect();
    let mut all = known.known.clone();
    for entity in roster::known_from(source, &texts).await? {
        if !all.iter().any(|held| held.id == entity.id) {
            all.push(entity);
        }
    }
    Ok(Roster {
        known: all,
        kinds: known.kinds.clone(),
        ..Roster::default()
    })
}

/// **A reason an answer carries, rendered as a reader is served it.** Reads the roster
/// only when the reason holds a stored mark.
pub async fn rendered_reason_in<S: roster::NameSource + ?Sized>(
    source: &S,
    reason: &str,
) -> Result<String, super::MemoryError> {
    if !reason.contains(MARK) {
        return Ok(reason.to_string());
    }
    let kinds = source.kind_set().await?;
    let known = roster::known_from(source, &[reason]).await?;
    Ok(rendered(&kinds, reason, &known))
}

/// **Claims a write hands back, rendered as a reader is served them**, over any source
/// of names: the names their stored marks read as are asked of the source once.
pub async fn rendered_facts_in<S: roster::NameSource + ?Sized>(
    source: &S,
    facts: &mut [super::Fact],
) -> Result<(), super::MemoryError> {
    if facts.is_empty() {
        return Ok(());
    }
    let declared = source.declared_types().await?;
    let texts: Vec<&str> = facts
        .iter()
        .flat_map(|fact| fact_texts(fact, &declared))
        .collect();
    let kinds = source.kind_set().await?;
    let known = roster::known_from(source, &texts).await?;
    for fact in facts {
        render_fact_for_reader(&kinds, fact, &known, &declared);
    }
    Ok(())
}

/// **One claim a write hands back, rendered with the roster its words made.**
pub async fn rendered_fact_in<S: roster::NameSource + ?Sized>(
    source: &S,
    fact: &mut super::Fact,
    known: &Roster,
) -> Result<(), super::MemoryError> {
    let declared = source.declared_types().await?;
    render_fact_for_reader(&known.kinds, fact, &known.known, &declared);
    Ok(())
}

/// **One claim a write hands back, rendered with the names the source holds now.** A write
/// that renames what its words mention (a merge folds the thing its reason names) cannot
/// render with the roster it made before it landed: that roster still wears the old
/// handle. The roster is read again here, after the write.
pub async fn rendered_fact_after<S: roster::NameSource + ?Sized>(
    source: &S,
    fact: &mut super::Fact,
) -> Result<(), super::MemoryError> {
    let declared = source.declared_types().await?;
    let known = {
        let texts = fact_texts(fact, &declared);
        roster::roster_from(source, &texts, super::Wanted::default()).await?
    };
    render_fact_for_reader(&known.kinds, fact, &known.known, &declared);
    Ok(())
}

/// **An edit of a claim's words prepared for writing, once, over any source of names.**
/// The words that replace a find, and the words sent whole, resolve as a capture's do; a
/// find and replace is made over the words a reader is served and written back with the
/// marks the claim holds. A mention that names nothing blocks the edit. The patch comes
/// back with its text decided, and the roster its answer is rendered with.
pub async fn prepare_edit<S: roster::NameSource + ?Sized>(
    source: &S,
    address: &super::FactAddress,
    patch: super::FactPatch,
) -> Result<super::Guarded<(super::FactPatch, Roster)>, super::MemoryError> {
    use super::text_edit::TextField;
    // **A find and replace names the text it changes, so that text is not
    // also sent.** The two together would say the same place twice.
    let editing = patch.text_edit.as_ref().map(|edit| edit.field);
    let sent = |field: TextField| match field {
        TextField::Content => patch.content.is_some(),
        TextField::Details => patch.details.is_some(),
    };
    if editing.is_some_and(sent) {
        return Err(super::MemoryError::InvalidFact(
            "a find and replace and the whole text it changes are both sent: send one".into(),
        ));
    }
    // **The text under an edit is never screened or resolved as a whole**:
    // only the words that replace the find are, in `edited_stored`.
    let screened = [
        patch
            .content
            .as_deref()
            .filter(|_| editing != Some(TextField::Content))
            .unwrap_or(""),
        patch
            .details
            .as_deref()
            .filter(|_| editing != Some(TextField::Details))
            .unwrap_or(""),
    ];
    // **What is code is decided over the claim's content and details as one
    // text**, so an edit to one of them is read beside the other as stored:
    // a details written under a content line that opens a fence is code.
    // The other one is only read, never rewritten here.
    let sent_content = patch
        .content
        .as_deref()
        .filter(|_| editing != Some(TextField::Content));
    let sent_details = patch
        .details
        .as_deref()
        .filter(|_| editing != Some(TextField::Details));
    let stored_beside = if editing.is_none() && sent_content.is_some() != sent_details.is_some() {
        source.stored_chain(address).await?.pop()
    } else {
        None
    };
    let words: Option<(String, Option<String>)> = match (sent_content, sent_details) {
        (Some(c), Some(d)) => Some((c.to_string(), Some(d.to_string()))),
        (Some(c), None) => Some((
            c.to_string(),
            stored_beside.as_ref().and_then(|w| w.details.clone()),
        )),
        (None, Some(d)) => Some((
            stored_beside
                .as_ref()
                .map(|w| w.content.clone())
                .unwrap_or_default(),
            Some(d.to_string()),
        )),
        (None, None) => None,
    };
    // **Names are gathered over the words as they are read**: the sent text beside
    // the stored one it pairs with.
    let paired = words.as_ref().map(|(c, d)| words_text(c, d.as_deref()));
    let paired: Vec<&str> = paired.iter().flatten().map(String::as_str).collect();
    let mut known = roster::roster_from(
        source,
        &[
            &[
                screened[0],
                screened[1],
                patch
                    .text_edit
                    .as_ref()
                    .map_or("", |edit| edit.replace.as_str()),
            ][..],
            &paired[..],
        ]
        .concat(),
        super::Wanted::default(),
    )
    .await?;
    refuse_forged(&screened, &known)?;
    if let Some((c, d)) = &words
        && let Some(blocked) = screen_words(c, d.as_deref(), &known)
    {
        return Ok(blocked);
    }
    let mut fields = patch.fields.clone();
    roster::bind_where_in(source, &mut fields, &known, &address.home).await?;
    let resolved_in_words = match &words {
        Some((c, d)) => {
            Some(resolved_words(&known.kinds, c, d.as_deref(), &known).map_err(unloaded)?)
        }
        None => None,
    };
    let mut content = sent_content
        .and(resolved_in_words.as_ref())
        .map(|(c, _)| c.clone());
    let mut details = sent_details
        .and(resolved_in_words.as_ref())
        .and_then(|(_, d)| d.clone());
    let mut expected_revision = patch.expected_revision;
    if let Some(edit) = &patch.text_edit {
        // **Read as stored**, so the match is made over what the reader is
        // served and the splice lands in what is kept. The write carries the
        // revision of this read, so the store refuses it if the claim has
        // moved since.
        let chain = source.stored_chain(address).await?;
        if let Some(refused) =
            super::refuses_a_stale_revision(address, expected_revision, chain.len())
        {
            return Err(refused);
        }
        let newest = chain
            .last()
            .ok_or_else(|| super::MemoryError::UnknownFact {
                attempted: address.to_string(),
                nearest: Vec::new(),
            })?;
        // **The text under the edit is matched as a reader is served it**, so the
        // marks it holds are named too.
        let stored_words = [
            newest.content.as_str(),
            newest.details.as_deref().unwrap_or(""),
        ];
        for entity in roster::known_from(source, &stored_words).await? {
            if !known.iter().any(|held| held.id == entity.id) {
                known.push(entity);
            }
        }
        let (current, beside) = match edit.field {
            TextField::Content => (
                newest.content.as_str(),
                newest
                    .details
                    .as_deref()
                    .map_or(Beside::Nothing, Beside::After),
            ),
            TextField::Details => (
                newest.details.as_deref().unwrap_or(""),
                Beside::Before(newest.content.as_str()),
            ),
        };
        // **The replacement is read where it will sit**, in the served text after the
        // edit and beside the other field as stored, so a handle outside code only
        // there is named too. A refusal of the edit itself is raised below.
        let (served, _) = rendered_mapped_beside(&known.kinds, current, beside, &known);
        if let Ok((after, _)) = super::text_edit::apply_text_edit(address, &served, edit) {
            let after_words = match edit.field {
                TextField::Content => words_text(&after, newest.details.as_deref()),
                TextField::Details => words_text(newest.content.as_str(), Some(&after)),
            };
            let after_words: Vec<&str> = after_words.iter().map(String::as_str).collect();
            for entity in roster::known_from(source, &after_words).await? {
                if !known.iter().any(|held| held.id == entity.id) {
                    known.push(entity);
                }
            }
        }
        let text = match edited_stored(&known.kinds, address, current, beside, edit, &known)? {
            Ok(text) => text,
            Err(handle) => {
                let candidates = roster::screened(&handle, &known, &known.offers);
                return Ok(super::Guarded::Blocked {
                    attempted: handle,
                    candidates,
                });
            }
        };
        match edit.field {
            TextField::Content => content = Some(text),
            TextField::Details => details = Some(text),
        }
        expected_revision = Some(chain.len());
    }
    let patch = super::FactPatch {
        fields,
        content,
        details,
        text_edit: None,
        expected_revision,
        ..patch
    };
    Ok(super::Guarded::Written((patch, known)))
}

/// **A claim an edit hands back, rendered as a reader is served it**, with the roster
/// its words made and the names its stored marks hold.
pub async fn rendered_edit_in<S: roster::NameSource + ?Sized>(
    source: &S,
    fact: &mut super::Fact,
    known: &Roster,
) -> Result<(), super::MemoryError> {
    let declared = source.declared_types().await?;
    let all = known_beside_in(source, known, &[&*fact], &declared).await?;
    render_fact_for_reader(&all.kinds, fact, &all.known, &declared);
    Ok(())
}

/// **A page resolved for writing, once, over any source of names**: the text to store,
/// and the roster the answer is rendered with.
pub async fn resolved_page<S: roster::NameSource + ?Sized>(
    source: &S,
    prose: &str,
) -> Result<(String, Roster), super::MemoryError> {
    let known = roster::roster_from(source, &[prose], super::Wanted::default()).await?;
    refuse_forged(&[prose], &known)?;
    let stored = resolved(&known.kinds, prose, &known).map_err(unloaded)?;
    Ok((stored, known))
}

#[cfg(test)]
mod tests;
