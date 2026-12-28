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
//! [`crate::session::mention`] and [`crate::log::mail::Mail`], which call
//! [`resolved`] and [`rendered`] directly rather than duplicating the
//! spelling of the stored form.

use super::text_edit::{TextEdit, apply_text_edit};
use super::{Entity, EntityId, kinds};

mod code;
pub(crate) use code::outside_code;
use code::{code_ranges, within};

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

/// **What a render asks about the names a text holds**: a list of entities
/// answers it, and so does the claims State, by key.
pub trait Named {
    /// The handle a stored badge reads as now, through any merge. `None` when
    /// nothing wears it.
    fn wearer(&self, badge: &str) -> Option<EntityId>;
    /// Whether a typed handle, or a collection's numbering marker, is here.
    fn holds(&self, handle: &EntityId) -> bool;
    /// The spelling today of a number typed under a handle its collection gave up.
    fn renumbered(&self, _: &EntityId) -> Option<EntityId> {
        None
    }
}

/// **What a write asks beside a read**: what a typed handle is stored as, and what
/// sits near one that is not here.
pub trait Binds: Named {
    /// The badge a handle is stored as. `None` when it is not here, or wears none.
    fn badge_of(&self, handle: &EntityId) -> Option<String>;
    /// The candidates near a handle that is not here.
    fn near(&self, handle: &EntityId) -> Vec<super::guard::EntityMatch>;
}

#[cfg(any(test, feature = "testing"))]
impl Named for [Entity] {
    fn wearer(&self, badge: &str) -> Option<EntityId> {
        wearing(self, badge).map(|e| e.id.clone())
    }

    fn holds(&self, handle: &EntityId) -> bool {
        self.iter().any(|e| e.id == *handle)
    }
}

#[cfg(any(test, feature = "testing"))]
impl Binds for [Entity] {
    fn badge_of(&self, handle: &EntityId) -> Option<String> {
        let badge = self.iter().find(|e| e.id == *handle)?.badge.clone();
        badge.filter(|badge| !badge.is_empty())
    }

    fn near(&self, handle: &EntityId) -> Vec<super::guard::EntityMatch> {
        let real: Vec<Entity> = self
            .iter()
            .filter(|e| !e.id.as_str().ends_with("/#"))
            .cloned()
            .collect();
        super::guard::screen(handle, &[], &real)
    }
}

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
pub fn resolved<N: Binds + ?Sized>(
    kinds: &kinds::KindSet,
    text: &str,
    known: &N,
) -> Result<String, KindsUnloaded> {
    resolved_beside(kinds, text, &[], known)
}

/// [`resolved`] for one text of a write that has others, such as a message's
/// body beside its subject.
pub fn resolved_beside<N: Binds + ?Sized>(
    kinds: &kinds::KindSet,
    text: &str,
    beside: &[&str],
    known: &N,
) -> Result<String, KindsUnloaded> {
    if any_unknowable(kinds, &[text]) {
        return Err(KindsUnloaded);
    }
    Ok(bind(
        kinds,
        text,
        &code_ranges(text),
        0..text.len(),
        beside,
        known,
    )
    .0)
}

/// **A shorter address cut out of a longer spelling links only when the write
/// also has it on its own.** `@collection/2/3`, where the member at 2 numbers
/// nothing, stays the words that were typed unless `@collection/2` stands alone
/// in this text or in another text of the same write.
fn cut_and_not_written_alone<N: Named + ?Sized>(
    kinds: &kinds::KindSet,
    text: &str,
    at: usize,
    handle: &EntityId,
    beside: &[&str],
    known: &N,
) -> bool {
    // As written: every number read as part of the address.
    let cut = crate::memory::numbered::numbered_handle(handle).is_some()
        && matches!(
            roster::mention_among(kinds, text, at, &|_| true),
            Attempt::Mention(written, _) if written != *handle
        );
    cut && known.holds(handle)
        && !std::iter::once(&text).chain(beside).any(|words| {
            outside_code(words).into_iter().any(|at| {
                matches!(
                    roster::mention_among(kinds, words, at, &|_| true),
                    Attempt::Mention(written, _) if written == *handle
                )
            })
        })
}

/// A handle a write wrote that no mark stands for.
struct Unbound {
    handle: EntityId,
    /// It runs past the part of the text being written.
    past_window: bool,
}

/// **The one binding, for storage and for refusal.** Each handle written outside
/// `code`, at a place `window` holds, becomes the mark of the badge its row wears.
/// The first handle that names nothing, or runs past the window, comes back
/// beside the text: a caller that screens refuses it, and one that does not keeps
/// the words.
fn bind<N: Binds + ?Sized>(
    kinds: &kinds::KindSet,
    text: &str,
    code: &[std::ops::Range<usize>],
    window: std::ops::Range<usize>,
    beside: &[&str],
    known: &N,
) -> (String, Option<Unbound>) {
    let mut first = None;
    let (stored, _) = rewrite(text, code, |at, in_code| {
        if in_code || !window.contains(&at) {
            return None;
        }
        let Attempt::Mention(handle, end) = mention_at(kinds, text, at, known) else {
            return None;
        };
        // Such a handle names nothing: a write that screens refuses it, and one
        // that does not keeps the typed words.
        if cut_and_not_written_alone(kinds, text, at, &handle, beside, known) {
            first.get_or_insert(Unbound {
                handle,
                past_window: false,
            });
            return None;
        }
        let past_window = end > window.end;
        if !past_window && let Some(badge) = known.badge_of(&handle) {
            return Some((mark(&badge), end));
        }
        // A thing wearing no badge is the record the build supplies: its handle
        // is as permanent as anything here, so it is kept as written.
        if past_window || !known.holds(&handle) {
            first.get_or_insert(Unbound {
                handle,
                past_window,
            });
        }
        None
    });
    (stored, first)
}

/// **Content and details through one walk**, as the one text they are read as.
fn as_words(
    content: &str,
    details: Option<&str>,
    mut walk: impl FnMut(&str) -> String,
) -> (String, Option<String>) {
    let Some(text) = words_joined(content, details) else {
        return (walk(content), details.map(walk));
    };
    // Content is one line and a walk adds no line break, so the first blank line
    // is the join.
    let walked = walk(&text);
    match walked.split_once(WORDS_BREAK) {
        Some((content, details)) => (content.to_string(), Some(details.to_string())),
        None => (walked, None),
    }
}

/// [`bind`] for a claim's words: what to store of each, and the first handle in
/// them that names nothing.
fn bind_words<N: Binds + ?Sized>(
    kinds: &kinds::KindSet,
    content: &str,
    details: Option<&str>,
    known: &N,
) -> Result<(String, Option<String>, Option<EntityId>), KindsUnloaded> {
    bind_words_beside(kinds, content, details, &[], known)
}

/// [`bind_words`] for a claim that is one of several texts of a write.
fn bind_words_beside<N: Binds + ?Sized>(
    kinds: &kinds::KindSet,
    content: &str,
    details: Option<&str>,
    beside: &[&str],
    known: &N,
) -> Result<(String, Option<String>, Option<EntityId>), KindsUnloaded> {
    // Asked of the joined text, so a fence the content opened still covers the details.
    let joined = words_joined(content, details);
    let parts: Vec<&str> = match &joined {
        Some(text) => vec![text],
        None => std::iter::once(content).chain(details).collect(),
    };
    if any_unknowable(kinds, &parts) {
        return Err(KindsUnloaded);
    }
    let mut missed = None;
    let (content, details) = as_words(content, details, |text| {
        let (stored, first) = bind(
            kinds,
            text,
            &code_ranges(text),
            0..text.len(),
            beside,
            known,
        );
        missed = missed.take().or(first.map(|unbound| unbound.handle));
        stored
    });
    Ok((content, details, missed))
}

/// **A write may not name something that is not there.** The same rule an edge's
/// object faces: the handle comes back with what the guard found nearby.
fn blocked<T, N: Binds + ?Sized>(handle: EntityId, known: &N) -> super::Guarded<T> {
    super::Guarded::Blocked {
        candidates: known.near(&handle),
        attempted: handle,
    }
}

/// [`blocked`] as an error, for a verb whose answer has no blocked shape.
fn unknown<N: Binds + ?Sized>(handle: EntityId, known: &N) -> super::MemoryError {
    super::MemoryError::UnknownEntity {
        nearest: known.near(&handle),
        attempted: handle.to_string(),
    }
}

/// **The stored form of a link to the row wearing `badge`.**
fn mark(badge: &str) -> String {
    format!("{MARK}{badge}")
}

/// The badge of the stored mark at `at`, and where the mark ends.
fn mark_at(text: &str, at: usize) -> Option<(&str, usize)> {
    text[at..].strip_prefix(MARK)?;
    let badge = run_of(text, at + MARK.len(), is_badge_byte);
    (!badge.is_empty()).then(|| (badge, at + MARK.len() + badge.len()))
}

/// Every badge a stored mark in `text` names, in code or not.
fn marked(text: &str) -> impl Iterator<Item = &str> {
    text.match_indices('@')
        .filter_map(|(at, _)| Some(mark_at(text, at)?.0))
}

/// **The words a text says**: every stored mention as the handle its badge answers to, and no
/// note where it names nothing.
pub(crate) fn in_words(text: &str, state: &crate::log::claims::State) -> String {
    let mut said = String::with_capacity(text.len());
    let mut from = 0;
    for (at, _) in text.match_indices(MARK) {
        if let Some((badge, end)) = mark_at(text, at).filter(|_| at >= from)
            && let Some(worn) = Named::wearer(state, badge)
        {
            said.push_str(&text[from..at]);
            said.push_str(worn.as_str());
            from = end;
        }
    }
    said + &text[from..]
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
pub fn rendered<N: Named + ?Sized>(kinds: &kinds::KindSet, text: &str, known: &N) -> String {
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
pub fn rendered_mapped<N: Named + ?Sized>(
    kinds: &kinds::KindSet,
    text: &str,
    known: &N,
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
pub fn rendered_mapped_beside<N: Named + ?Sized>(
    kinds: &kinds::KindSet,
    text: &str,
    beside: Beside<'_>,
    known: &N,
) -> (String, Vec<Piece>) {
    rewrite(text, &beside.code_in(text), |at, in_code| {
        if text[at..].starts_with(MARK) {
            let (badge, end) = mark_at(text, at)?;
            return Some(match known.wearer(badge) {
                Some(id) => (format!("@{id}"), end),
                None => (format!("{} {GONE}", mark(badge)), end),
            });
        }
        if in_code {
            return None;
        }
        let Attempt::Mention(handle, end) = mention_at(kinds, text, at, known) else {
            return None;
        };
        let now = known.renumbered(&handle);
        // A number cut from a longer spelling names nothing unless the text has
        // it alone, so it reads as unknown even where a member holds it.
        let here = known.holds(now.as_ref().unwrap_or(&handle))
            && !cut_and_not_written_alone(kinds, text, at, &handle, &[], known);
        match here {
            // It reads as a link and it names something that is here. Nothing
            // to say: marking it would be reporting damage that is not there.
            true => now.map(|now| (format!("@{now}"), end)),
            false => Some((format!("@{} {UNKNOWN}", now.unwrap_or(handle)), end)),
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
pub fn edited_stored<N: Binds + ?Sized>(
    kinds: &kinds::KindSet,
    address: &super::FactAddress,
    stored: &str,
    beside: Beside<'_>,
    edit: &TextEdit,
    words: &[&str],
    known: &N,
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
    let (bound, unbound) = bind(
        kinds,
        &after,
        &beside.code_in(&after),
        put.clone(),
        words,
        known,
    );
    if let Some(Unbound {
        handle,
        past_window,
    }) = unbound
    {
        if past_window {
            return Err(super::MemoryError::InvalidFact(format!(
                "`replace` ends inside the handle '@{}'. Send the whole handle in `replace`, or \
                 leave it out.",
                handle.as_str()
            )));
        }
        return Ok(Err(handle));
    }
    let resolved = &bound[put.start..bound.len() - (after.len() - put.end)];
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

/// **The entity a badge reads as**, among some listed: the one wearing it, or the one it was folded
/// into, through one folded in its turn. One in a loop of merges reads as itself.
#[cfg(any(test, feature = "testing"))]
fn wearing<'a>(known: &'a [Entity], badge: &str) -> Option<&'a Entity> {
    let worn = (known.iter()).find(|one| one.badge.as_deref() == Some(badge))?;
    let mut at = worn;
    for _ in known {
        let Some(into) = &at.merged_into else {
            return Some(at);
        };
        at = known.iter().find(|one| one.id == *into).unwrap_or(worn);
    }
    Some(worn)
}

/// Walk every `@` in the text and let `at` decide what replaces it, told
/// whether the `@` sits inside `code`, and say where each piece sat before and
/// sits after.
///
/// **One walk for both directions**, so the two can never disagree about where
/// a mention starts or ends. **It offers the `@` inside code too**, because the
/// stored mark is jojobot's own and is read wherever it sits: a handle in a code
/// span was resolved before code was literal, and the row holds the badge there.
fn rewrite(
    text: &str,
    code: &[std::ops::Range<usize>],
    mut at: impl FnMut(usize, bool) -> Option<(String, usize)>,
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
use crate::log::claims::Written;
use roster::mention_at;
pub use roster::{named_in_texts, served_names};
#[cfg(any(test, feature = "testing"))]
pub use roster::{render_roster, roster_for_whole};

/// **Whether a caller's text carries the stored mark.** [`rendered`] reads an
/// `@` and `#` followed by a badge as a link to whatever wears that badge, so
/// text a caller wrote in that shape needs its target checked. The question
/// identifies the stored spelling; each text owner decides whether its target
/// is known. A mark with no badge after it reads as ordinary text and is
/// not one.
pub fn forged_mark(text: &str) -> bool {
    marked(text).next().is_some()
}

/// **What a text that carries the stored mark is told**, or `None` when none of
/// these does. A journal entry and a message both refuse the mark outright; each
/// puts these words in its own error.
pub fn forged_refusal(texts: &[&str]) -> Option<String> {
    texts.iter().any(|text| forged_mark(text)).then(|| {
        format!(
            "the text carries '{MARK}' followed by a badge, which is how jojobot stores a link to a \
             thing, and only jojobot writes it. Write @kind:slug to link a thing, or \
             leave the '{MARK}' off."
        )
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
fn refuse_forged<N: Named + ?Sized>(text: &[&str], known: &N) -> Result<(), super::MemoryError> {
    let mut badges = text.iter().flat_map(|part| marked(part));
    match badges.find(|badge| known.wearer(badge).is_none()) {
        Some(badge) => Err(super::MemoryError::InvalidFact(format!(
            "the stored link '{MARK}{badge}' names no thing jojobot knows. \
             Write @kind:slug to link an existing thing, or leave the '{MARK}' off."
        ))),
        None => Ok(()),
    }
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

/// [`rendered`] for a claim's words: what a reader sees of the content and of the
/// details, with what is code decided over both as one text.
pub fn rendered_words<N: Named + ?Sized>(
    kinds: &kinds::KindSet,
    content: &str,
    details: Option<&str>,
    known: &N,
) -> (String, Option<String>) {
    as_words(content, details, |text| rendered(kinds, text, known))
}

/// **What the words of a claim would be refused for, asked before anything is
/// written.** An unknown stored badge is refused, and a handle that names nothing
/// is refused with candidates: the two refusals a capture gets, for a caller that
/// has many claims to write and must know none is refused before it writes the
/// first. What is code is decided over content and details as one text.
pub fn refusal_for_words<N: Binds + ?Sized>(
    kinds: &kinds::KindSet,
    content: &str,
    details: Option<&str>,
    beside: &[&str],
    known: &N,
) -> Option<super::MemoryError> {
    let parts: Vec<&str> = std::iter::once(content).chain(details).collect();
    refuse_forged(&parts, known).err().or_else(|| {
        let (_, _, missed) = bind_words_beside(kinds, content, details, beside, known).ok()?;
        missed.map(|handle| unknown(handle, known))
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
pub fn bound_expression<N: Binds + ?Sized>(
    text: &str,
    known: &N,
) -> Result<String, super::MemoryError> {
    let values = super::filter::expression::saved(text)?.values;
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
        if !known.holds(&handle) {
            return Err(super::MemoryError::UnknownEntity {
                attempted: handle.to_string(),
                nearest: known.near(&handle),
            });
        }
        let Some(badge) = known.badge_of(&handle) else {
            continue;
        };
        out.extend(&chars[cut..value.start]);
        out.push_str(&mark(&badge));
        cut = value.end;
    }
    out.extend(&chars[cut..]);
    Ok(out)
}

/// **A saved expression as a reader sees it**: every stored mark and badge is the
/// handle its thing wears today. A badge nothing wears stays as it is, so the
/// expression still reads and matches nothing rather than naming a thing that
/// is not there.
pub fn unbound_expression<N: Named + ?Sized>(text: &str, known: &N) -> String {
    // Only the stored mark is read here, and the mark is jojobot's own, so it is
    // read inside code as well (rule 450, 2176).
    rewrite(text, &code_ranges(text), |at, _in_code| {
        let (badge, end) = mark_at(text, at)?;
        Some((known.wearer(badge)?.to_string(), end))
    })
    .0
}

/// **Bind the handles in every key declared to hold an expression**, on the way
/// in. The one place a field value is bound as text: a field that names a thing
/// as a whole value is bound by the store, and one that holds a saved expression
/// is bound here, so a view's `where` follows a rename.
fn bind_expression_fields<N: Binds + ?Sized>(
    fields: &mut std::collections::BTreeMap<String, String>,
    declared: &[super::types::DeclaredType],
    known: &N,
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

/// **One place a served record holds stored text.**
pub(crate) enum Text<'a> {
    /// A note, a page or a reason.
    Line(&'a mut String),
    /// A claim's content and details, read as one text.
    Words(&'a mut String, &'a mut Option<String>),
    /// Field values: the archive reason is words, a key declared to hold an
    /// expression holds operands, and every other value is served as stored.
    Fields(&'a mut std::collections::BTreeMap<String, String>),
    /// A value a history shows: a stored mark in it reads as the handle its badge answers to.
    Value(&'a mut String),
}

/// **A record a reader is served**, naming the places it holds stored text.
pub(crate) trait Stored {
    fn texts(&mut self, visit: &mut dyn FnMut(Text<'_>));
}

impl Stored for super::Fact {
    fn texts(&mut self, visit: &mut dyn FnMut(Text<'_>)) {
        visit(Text::Words(&mut self.content, &mut self.details));
        visit(Text::Fields(&mut self.fields));
    }
}

impl Stored for super::ClaimWrite {
    fn texts(&mut self, visit: &mut dyn FnMut(Text<'_>)) {
        #[cfg(any(test, feature = "testing"))]
        testing::CLAIM_WRITES_RENDERED.with(|n| n.set(n.get() + 1));
        visit(Text::Words(&mut self.content, &mut self.details));
    }
}

impl Stored for super::FieldWrite {
    fn texts(&mut self, visit: &mut dyn FnMut(Text<'_>)) {
        self.note
            .iter_mut()
            .for_each(|note| visit(Text::Line(note)));
        self.value
            .iter_mut()
            .for_each(|value| visit(Text::Value(value)));
    }
}

impl Stored for super::FieldBacking {
    fn texts(&mut self, visit: &mut dyn FnMut(Text<'_>)) {
        self.note
            .iter_mut()
            .for_each(|note| visit(Text::Line(note)));
    }
}

impl Stored for std::collections::BTreeMap<String, String> {
    fn texts(&mut self, visit: &mut dyn FnMut(Text<'_>)) {
        visit(Text::Fields(self));
    }
}

/// Names and aliases are text a caller wrote as is, and stay.
impl Stored for super::EntityVersion {
    fn texts(&mut self, visit: &mut dyn FnMut(Text<'_>)) {
        if let Some(snapshot) = &mut self.snapshot {
            visit(Text::Line(&mut snapshot.prose));
        }
    }
}

impl Stored for Entity {
    fn texts(&mut self, visit: &mut dyn FnMut(Text<'_>)) {
        if let Some(archived) = self.archived.as_mut() {
            visit(Text::Line(&mut archived.reason));
        }
    }
}

/// A whole document: its page, its folded fields and every claim on it.
impl Stored for super::search::DocScan {
    fn texts(&mut self, visit: &mut dyn FnMut(Text<'_>)) {
        visit(Text::Line(&mut self.prose));
        visit(Text::Fields(&mut self.fields));
        self.facts.iter_mut().for_each(|fact| fact.texts(visit));
    }
}

/// **Records as a reader is served them**, with the names `known` answers.
fn serve<'a, S: Stored + 'a, N: Named + ?Sized>(
    state: &crate::log::claims::State,
    known: &N,
    records: impl IntoIterator<Item = &'a mut S>,
) {
    let mut records = records.into_iter().peekable();
    if records.peek().is_none() {
        return;
    }
    let kinds = state.kind_set();
    let declared = state.declared_types_shared();
    for record in records {
        record.texts(&mut |text| match text {
            Text::Line(line) => *line = rendered(&kinds, line, known),
            Text::Value(value) if !value.contains(MARK) => {}
            Text::Value(value) => *value = unbound_expression(value, known),
            Text::Words(content, details) => {
                (*content, *details) = rendered_words(&kinds, content, details.as_deref(), known);
            }
            Text::Fields(fields) => {
                for (key, value) in fields.iter_mut() {
                    if key == super::ARCHIVE_REASON {
                        *value = rendered(&kinds, value, known);
                    } else if holds_an_expression(key, &declared) {
                        *value = unbound_expression(value, known);
                    }
                }
            }
        });
    }
}

/// [`serve`] with the names a read answers from the State.
pub(crate) fn serve_read<'a, S: Stored + 'a>(
    state: &crate::log::claims::State,
    records: impl IntoIterator<Item = &'a mut S>,
) {
    serve(state, state, records);
}

#[cfg(any(test, feature = "testing"))]
pub mod testing {
    thread_local! { pub(super) static CLAIM_WRITES_RENDERED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }

    /// Take the count of claim wordings rendered on this thread since the last observation.
    pub fn take_claim_writes_rendered() -> usize {
        CLAIM_WRITES_RENDERED.with(|n| n.replace(0))
    }
}

// --- the steps a write takes over the names a State holds ------------------

/// **A claim's words resolved for writing, once, over the claims State.** Every
/// handle an author wrote becomes the badge its row wears; a stored mark that names
/// nothing is refused; a mention that names nothing blocks the write. `beside` holds
/// the other texts of the same write, such as the sections of a document put whole.
pub fn prepare_fact_beside(
    state: &crate::log::claims::State,
    fact: super::NewFact,
    beside: &[&str],
) -> Result<super::Guarded<super::NewFact>, super::MemoryError> {
    let (kinds, known) = (state.kind_set(), Written(state));
    let said = [
        fact.content.as_str(),
        fact.details.as_deref().unwrap_or(""),
        fact.drop_because.as_deref().unwrap_or(""),
    ];
    refuse_forged(&said, &known)?;
    let (content, details, missed) = bind_words_beside(
        &kinds,
        &fact.content,
        fact.details.as_deref(),
        beside,
        &known,
    )
    .map_err(unloaded)?;
    if let Some(handle) = missed {
        return Ok(blocked(handle, &known));
    }
    let mut fields = fact.fields.clone();
    bind_expression_fields(
        &mut fields,
        &state.declared_types_shared(),
        &known,
        &fact.subject,
    )?;
    // **A new list entry that names one thing is about it**: the edge is drawn
    // from the words the author wrote, and an object the caller sent wins.
    let edge = match (&fact.edge, super::entries::is_new_entry(&fact)) {
        (None, true) => match super::entries::named_in(&kinds, &fact.content, &fact.subject) {
            super::entries::Named::One(object) => {
                Some(super::Edge::new(super::EdgeShape::Connection, object))
            }
            _ => None,
        },
        _ => fact.edge.clone(),
    };
    let drop_because = fact
        .drop_because
        .as_deref()
        .map(|reason| resolved(&kinds, reason, &known))
        .transpose()
        .map_err(unloaded)?;
    Ok(super::Guarded::Written(super::NewFact {
        fields,
        content,
        details,
        edge,
        drop_because,
        ..fact
    }))
}

/// **A reason resolved for writing, once, over the claims State**: the text to store.
/// A stored mark that names nothing is refused. With `screened`, a handle that names
/// nothing is refused too, as an unknown thing with the candidates the guard found.
pub fn prepared_reason(
    state: &crate::log::claims::State,
    reason: Option<&str>,
    screened: bool,
) -> Result<Option<String>, super::MemoryError> {
    let (kinds, known) = (state.kind_set(), Written(state));
    let Some(reason) = reason else {
        return Ok(None);
    };
    refuse_forged(&[reason], &known)?;
    let (stored, _, missed) = bind_words(&kinds, reason, None, &known).map_err(unloaded)?;
    match missed {
        Some(handle) if screened => Err(unknown(handle, &known)),
        _ => Ok(Some(stored)),
    }
}

/// **A reason an answer carries, rendered as a reader is served it.** Reads the roster
/// only when the reason holds a stored mark.
pub fn rendered_reason_in(
    state: &crate::log::claims::State,
    reason: &str,
) -> Result<String, super::MemoryError> {
    if !reason.contains(MARK) {
        return Ok(reason.to_string());
    }
    let kinds = state.kind_set();
    Ok(rendered(&kinds, reason, state))
}

/// **One claim a write hands back, rendered with the names the State holds now.** A write
/// that renames what its words mention (a merge folds the thing its reason names) renders
/// after it lands, so the new handle is the one served.
pub fn rendered_fact_after(
    state: &crate::log::claims::State,
    fact: &mut super::Fact,
) -> Result<(), super::MemoryError> {
    serve(state, &Written(state), [fact]);
    Ok(())
}

/// **An edit of a claim's words prepared for writing, once, over the claims State.**
/// The words that replace a find, and the words sent whole, resolve as a capture's do; a
/// find and replace is made over the words a reader is served and written back with the
/// marks the claim holds. A mention that names nothing blocks the edit. The patch comes
/// back with its text decided.
pub fn prepare_edit(
    state: &crate::log::claims::State,
    address: &super::FactAddress,
    patch: super::FactPatch,
) -> Result<super::Guarded<super::FactPatch>, super::MemoryError> {
    use super::text_edit::TextField;
    let (kinds, known) = (state.kind_set(), Written(state));
    // **A find and replace names the text it changes, so that text is not
    // also sent.** The two together would say the same place twice.
    let editing = patch.text_edit.as_ref().map(|edit| edit.field);
    let sent = |field: TextField| match field {
        TextField::Content => patch.content.is_some(),
        TextField::Details => patch.details.is_some(),
    };
    if let Some(field) = editing.filter(|field| sent(*field)) {
        return Err(super::MemoryError::InvalidFact(format!(
            "`find` edits part of the {0}, and a whole `{0}` replaces all of it: send one of the \
             two. The other text may be sent in the same call",
            field.as_str()
        )));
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
        state.stored_wordings_at(address)?.pop()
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
    refuse_forged(&screened, &known)?;
    // Every text this edit sends, the replacement included.
    let replacement = patch.text_edit.as_ref().map(|edit| edit.replace.as_str());
    let sent_words: Vec<&str> = screened.into_iter().chain(replacement).collect();
    let bound = match &words {
        Some((c, d)) => Some(
            bind_words_beside(&kinds, c, d.as_deref(), &sent_words, &known).map_err(unloaded)?,
        ),
        None => None,
    };
    if let Some(handle) = bound.as_ref().and_then(|(_, _, missed)| missed.clone()) {
        return Ok(blocked(handle, &known));
    }
    let mut fields = patch.fields.clone();
    bind_expression_fields(
        &mut fields,
        &state.declared_types_shared(),
        &known,
        &address.home,
    )?;
    let mut content = sent_content.and(bound.as_ref()).map(|(c, ..)| c.clone());
    let mut details = sent_details
        .and(bound.as_ref())
        .and_then(|(_, d, _)| d.clone());
    let mut expected_revision = patch.expected_revision;
    if let Some(edit) = &patch.text_edit {
        // **Read as stored**, so the match is made over what the reader is
        // served and the splice lands in what is kept. The write carries the
        // revision of this read, so the store refuses it if the claim has
        // moved since.
        let chain = state.stored_wordings_at(address)?;
        if let Some(refused) =
            super::refuses_a_stale_revision(address, expected_revision, chain.len())
        {
            return Err(refused);
        }
        let newest = chain
            .last()
            .ok_or_else(|| super::no_such_claim(address, Vec::new()))?;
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
        let text = match edited_stored(&kinds, address, current, beside, edit, &sent_words, &known)?
        {
            Ok(text) => text,
            Err(handle) => return Ok(blocked(handle, &known)),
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
    Ok(super::Guarded::Written(patch))
}

/// **A page resolved for writing, once, over the claims State**: the text to store.
pub fn resolved_page(
    state: &crate::log::claims::State,
    prose: &str,
) -> Result<String, super::MemoryError> {
    let known = Written(state);
    refuse_forged(&[prose], &known)?;
    resolved(&state.kind_set(), prose, &known).map_err(unloaded)
}

#[cfg(test)]
mod tests;
