//! The write guard — the contacts-book check, in pure domain logic.
//!
//! jojobot guards the gate **deterministically**; it never trusts the caller to
//! have checked first. Every entity-touching write fuzzy-matches the incoming
//! handle and name against the entity index — exact, case/whitespace-folded,
//! near-slug, near-name, same-name-other-kind — the way a phone checks the
//! contacts book before adding a second entry under a name it already has.
//!
//! On suspicion the guard neither fails nor guesses: it reports the candidates
//! and the write is refused until the caller confirms the existing entity or
//! re-calls with the token that refusal minted. **Detection without inference:
//! jojobot notices, the AI decides.** No I/O, no clock, no randomness — every
//! decision here is a pure function of (handle, name, index), which is why it can
//! live on every write path and cannot be skipped.

mod existence;
pub use existence::decide_parent;

use super::words::Rarity;
use super::{Entity, EntityId, EntityKind, likeness};
use crate::override_token::Collision;

/// Why an existing entity is a candidate for the incoming write, strongest
/// first. The order is the reporting order — the caller reads the top one.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "kebab-case")]
pub enum MatchReason {
    /// The very same handle already exists. Never overridable, by any token.
    ExactHandle,
    /// A work item holds the card number named by a missing `work:q-N`.
    CardNumber,
    /// The write names **itself** as its own parent. Never overridable: unlike
    /// a name collision there is no "I checked, they're different" to give,
    /// because there is only one handle involved.
    ///
    /// The odd one out among these reasons, and deliberately so. Every other
    /// reason reports an entity the write might have *meant*; this one reports
    /// the write itself, because [`Decision::Block`] carries candidates and
    /// nothing else — so a block with an empty list is the only alternative,
    /// and that is exactly what an unresolvable parent already looks like. A
    /// caller has to be able to tell "you named yourself" from "no such thing".
    SelfParent,
    /// Same kind, and the names (or a name and the other's slug) agree once
    /// case and whitespace are folded.
    SameName,
    /// The names agree, but the kinds differ — `project:contract-atlas` vs
    /// `place:contract-atlas`. Usually two real things; sometimes a mis-kinded write.
    SameNameOtherKind,
    /// Same kind, slugs within a typo of each other (edit distance ≤ 2).
    NearSlug,
    /// Same kind, and one handle's tokens sit inside the other's, whole —
    /// `place:moes` beside `place:moes-tavern`.
    ///
    /// **A second channel, not a wider budget.** These two are seven edits
    /// apart, and so are `daredevil-gorge` and `golden-daredevil-gorge`; no distance
    /// that reaches them leaves two genuinely different names alone. It is
    /// weaker evidence than a typo, because the pair is often real —
    /// `springfield` and `springfield-mall` are two places — so it sorts below
    /// the distance channels and the caller decides.
    Contains,
    /// Same kind, names within a typo of each other (edit distance ≤ 2).
    NearName,
    /// A member of a numbered collection holding a number, offered when the
    /// number asked for is held by nobody: `<collection>/<N>` for the
    /// [`NEAREST_NUMBERS`] held numbers nearest to it. It carries the next free
    /// number for the refusal's sentence, and the answer serves the reason
    /// alone.
    HeldNumber(#[serde(skip)] u64),
    /// Same kind, and one name is a known short form of the other's: `Bart`
    /// beside `Bartholomew`, word for word ([`likeness::same_through_nicknames`]).
    /// It rests on the name alone, so lifting it takes a reason beside the token.
    Nickname,
    /// Same kind, and the two names share [`likeness::SHARED_WORDS_NEEDED`] or
    /// more rare words of four letters or more that are no stop word:
    /// `Springfield Nuclear Plant` beside `Nuclear Plant Tours`, where neither
    /// name holds the other. It rests on the name alone.
    SharedWord,
}

/// The number a missing card-shaped handle asks for. It remains a miss.
pub fn card_number(attempted: &EntityId) -> Option<&str> {
    attempted
        .as_str()
        .strip_prefix("work:q-")
        .filter(|number| !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit()))
}

/// The sentence that names the next free number after a miss on a number.
pub fn next_number_advice(candidates: &[EntityMatch]) -> String {
    let next = candidates.iter().find_map(|c| match c.reason {
        MatchReason::HeldNumber(next) => Some(next),
        _ => None,
    });
    next.map(|next| format!(" The next free number there is {next}."))
        .unwrap_or_default()
}

/// How many held numbers a miss on a number offers.
pub const NEAREST_NUMBERS: usize = 5;

/// The holders of a missing card number, from the refusal's own candidates.
pub fn card_number_advice(attempted: &EntityId, candidates: &[EntityMatch]) -> String {
    let Some(number) = card_number(attempted) else {
        return String::new();
    };
    candidates
        .iter()
        .filter(|candidate| candidate.reason == MatchReason::CardNumber)
        .map(|card| format!(" {} holds number {number}.", card.handle))
        .collect()
}

impl MatchReason {
    /// **Whether lifting a refusal for this reason takes a reason from the
    /// caller, beside the token** (rule 498). This is the one place that says
    /// so. A resemblance of the NAME alone is often two real things, so the
    /// caller may insist, and insisting means saying why. A resemblance of the
    /// spelling is a typo's distance and keeps the token alone.
    pub fn needs_a_reason(self) -> bool {
        match self {
            MatchReason::SameNameOtherKind
            | MatchReason::Contains
            | MatchReason::Nickname
            | MatchReason::SharedWord => true,
            MatchReason::ExactHandle
            | MatchReason::CardNumber
            | MatchReason::SelfParent
            | MatchReason::SameName
            | MatchReason::NearSlug
            | MatchReason::NearName
            | MatchReason::HeldNumber(_) => false,
        }
    }
}

/// An existing entity the guard suspects the incoming write means. Carries what
/// the caller needs to decide — handle, kind, name, **source** (where this one
/// came from is usually what settles same-or-different) — and why it matched.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct EntityMatch {
    /// The existing entity's handle.
    pub handle: EntityId,
    /// Its kind.
    pub kind: EntityKind,
    /// Its display name.
    pub name: String,
    /// Where it came from — never invented.
    pub source: String,
    /// Why the guard flagged it.
    pub reason: MatchReason,
    /// **What tells this one apart from a thing that resembles it**, when a
    /// caller who insisted on a resemblance said so (the thing's
    /// [`TOLD_APART_BY`] key). Filled by the verb that serves the refusal, from
    /// the thing's own fields: the guard screens rows and holds no fields.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub told_apart_by: Option<String>,
}

/// **The key an override's reason is kept under**, on the thing that was made,
/// renamed or relabelled over a resemblance. It is an ordinary field of the
/// thing, so it is shown beside the thing's name wherever the two are seen
/// together: a refusal's candidate list and a search hit.
pub const TOLD_APART_BY: &str = "told_apart_by";

/// **What joins two reasons held under [`TOLD_APART_BY`].** A reason is prose that
/// can hold a comma or a semicolon, so the joiner is a pipe with a space each side.
pub const TOLD_APART_JOINER: &str = " | ";

/// **The value [`TOLD_APART_BY`] holds after one more reason is given.** A reason
/// is evidence a later reader has no other source for, so a new one is added
/// beside the ones the thing already holds and never written over them; a reason
/// the thing already holds is not added twice. The one function every verb that
/// writes the key uses (rule 498).
pub fn add_told_apart_by(current: Option<&str>, reason: &str) -> String {
    let reason = reason.trim();
    match current.map(str::trim).filter(|held| !held.is_empty()) {
        None => reason.to_string(),
        Some(held) if held.split(TOLD_APART_JOINER).any(|part| part == reason) => held.to_string(),
        Some(held) => format!("{held}{TOLD_APART_JOINER}{reason}"),
    }
}

/// **The reason a call carries, when it carries one that counts**: present, not blank
/// once trimmed, and sent beside the token it explains. A reason alone overrides
/// nothing, so it is not kept. The one rule every verb and store asks (rule 498).
pub fn kept_override_reason<'a>(token: Option<&str>, reason: Option<&'a str>) -> Option<&'a str> {
    reason
        .map(str::trim)
        .filter(|reason| !reason.is_empty() && token.is_some())
}

/// **What a caller sends to lift a refusal for a resemblance**: the token that
/// refusal minted and the reason the caller gives for insisting. The two travel
/// together (rule 498), so a verb that takes one takes this, and a refusal that
/// rests on the name alone ([`MatchReason::needs_a_reason`]) is lifted only when
/// both are present.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Override<'a> {
    /// The token the refusal minted, handed back.
    pub token: Option<&'a str>,
    /// Why the caller insists.
    pub reason: Option<&'a str>,
}

impl<'a> Override<'a> {
    /// A token and a reason, either of them absent.
    pub fn new(token: Option<&'a str>, reason: Option<&'a str>) -> Self {
        Self { token, reason }
    }

    /// **The reason a call carries, when it carries one that counts**: present, not
    /// blank once trimmed, and sent beside the token it explains. A reason alone
    /// overrides nothing, so it is not kept.
    pub fn kept_reason(&self) -> Option<&'a str> {
        kept_override_reason(self.token, self.reason)
    }
}

/// The guard's verdict on a write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// No suspicion, or the caller resolved it: the write may proceed.
    Proceed,
    /// Suspicion: **nothing is written**. The caller confirms one of these
    /// candidates or re-calls with the token this refusal minted.
    Block(Vec<EntityMatch>),
}

/// **What the word-sharing reason needs beyond the folded names**: the names
/// as written, because a camelCase name is read before it is folded, and how
/// many things of each kind carry each word.
struct Words<'a> {
    written: &'a [&'a str],
    rarity: Rarity,
    /// Whether the weak name reasons (a nickname, shared words) apply: only a
    /// creation asks them. A rename or a relabel keeps the older reasons.
    likeness: bool,
}

/// The edit-distance budget for "this is probably a typo of that". Two is the
/// point where transposition + a dropped letter still match but distinct short
/// names (`ada` / `otto`) do not.
const NEAR: usize = 2;

/// Fold a display name to its comparison form: lowercase, edge-trimmed, inner
/// whitespace collapsed. `"  Alpha   One "` and `"alpha one"` are one name.
pub fn normalize_name(name: &str) -> String {
    name.split_whitespace()
        .map(|w| w.to_lowercase())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Render a display name as the slug it would most likely have been given, so a
/// name can be compared against an existing handle: `"Alpha One"` → `alpha-one`.
pub fn slugify(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_string()
}

/// Levenshtein edit distance when it is at most `max`, else `None`. It keeps two rows
/// and compares by `char`, so a multi-byte name does not score by bytes.
///
/// **The one comparison every name check makes, with the bound inside it.** Two
/// strings whose lengths differ by more than `max` are further apart than that
/// by the length alone, and the rows stop as soon as every cell in one is over
/// `max`, because a later row never holds a smaller cell than the row before
/// it. Both exits only skip work whose answer is `None`: a distance inside the
/// bound is the same number the unbounded comparison gives.
pub fn edit_distance_within(a: &str, b: &str, max: usize) -> Option<usize> {
    if a.chars().count().abs_diff(b.chars().count()) > max {
        return None;
    }
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    if a.is_empty() {
        return Some(b.len());
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0usize; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        cur[0] = i + 1;
        let mut row_min = cur[0];
        for (j, cb) in b.iter().enumerate() {
            let sub = prev[j] + usize::from(ca != cb);
            cur[j + 1] = sub.min(prev[j + 1] + 1).min(cur[j] + 1);
            row_min = row_min.min(cur[j + 1]);
        }
        if row_min > max {
            return None;
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    Some(prev[b.len()]).filter(|d| *d <= max)
}

/// Fold a set of labels to their comparison forms, dropping blanks. Both sides
/// of every name comparison go through this, so "the same name" means one thing.
fn folded(labels: &[&str]) -> Vec<String> {
    labels
        .iter()
        .map(|l| normalize_name(l))
        .filter(|l| !l.is_empty())
        .collect()
}

/// Every existing entity the incoming (`handle`, `labels`) might already be,
/// with the strongest reason each matched. Deterministic: same inputs, same
/// order (reason first, then handle), so two sessions see the same report.
///
/// `labels` is every name the incoming write claims — its display name and any
/// alias — and it may be empty: a `capture` knows only a subject handle, and the
/// slug comparisons still apply. Each is compared against every label the
/// existing entity wears ([`Entity::labels`]), because a nickname the guard
/// doesn't know is a second entity waiting to be created under the name the user
/// actually says.
pub fn screen(handle: &EntityId, labels: &[&str], index: &[Entity]) -> Vec<EntityMatch> {
    screen_under(handle, labels, None, index)
}

/// [`screen`] for a write that also says what it sits under. The parent is
/// what lets the screen tell a numbered or dated series from a duplicate: see
/// [`numbered_apart`].
pub fn screen_under(
    handle: &EntityId,
    labels: &[&str],
    parent: Option<&EntityId>,
    index: &[Entity],
) -> Vec<EntityMatch> {
    screen_with(handle, labels, parent, index, false)
}

/// [`screen_under`] for a creation, which also asks the weak name reasons: a
/// known nickname of an existing name, and two rare words shared with it.
pub fn screen_creating(
    handle: &EntityId,
    labels: &[&str],
    parent: Option<&EntityId>,
    index: &[Entity],
) -> Vec<EntityMatch> {
    screen_with(handle, labels, parent, index, true)
}

fn screen_with(
    handle: &EntityId,
    labels: &[&str],
    parent: Option<&EntityId>,
    index: &[Entity],
    likeness: bool,
) -> Vec<EntityMatch> {
    let incoming_slug = handle.slug();
    let incoming_names = folded(labels);
    let incoming_name_slugs: Vec<String> = incoming_names.iter().map(|n| slugify(n)).collect();
    let words = Words {
        written: labels,
        rarity: Rarity::of(index),
        likeness,
    };

    let matches = index
        .iter()
        .filter_map(|e| {
            reason_for(
                handle,
                incoming_slug,
                (&incoming_names, &incoming_name_slugs),
                parent,
                e,
                &words,
            )
            .map(|reason| candidate(e, reason))
        })
        .collect();
    strongest_first(matches)
}

/// Every existing entity an incoming set of **labels** might already be — the
/// relabel channel. The stable handle supplies numbered-sibling context; only
/// the names are screened, because relabelling never changes the handle.
///
/// Same reasons and same order as [`screen`], minus the two handle channels.
/// That subtraction is the whole point: see [`decide_relabel`].
///
/// A set rather than one name, because a display name and an alias are the same
/// kind of claim — "this is what it is called" — and screening only the
/// preferred one leaves the alias channel as an open door onto every collision
/// the other channel refuses.
///
/// `except` is the entity being relabelled. It is left out of the comparison,
/// not filtered from the answer, so it costs nothing and cannot match itself.
pub fn screen_labels(
    kind: Option<EntityKind>,
    labels: &[&str],
    except: Option<&EntityId>,
    index: &[Entity],
) -> Vec<EntityMatch> {
    let incoming = folded(labels);
    let incoming_slugs: Vec<String> = incoming.iter().map(|n| slugify(n)).collect();
    let current = except.and_then(|id| index.iter().find(|entity| &entity.id == id));
    let words = Words {
        written: labels,
        rarity: Rarity::of(index),
        likeness: false,
    };

    let matches = index
        .iter()
        .filter(|e| Some(&e.id) != except)
        .filter_map(|e| {
            let numbered_siblings = current.is_some_and(|current| {
                kind == Some(e.kind)
                    && current.parent.is_some()
                    && current.parent == e.parent
                    && numbered_apart(current.id.slug(), e.id.slug())
            });
            let reason = name_reason(
                kind,
                (&incoming, &incoming_slugs),
                numbered_siblings,
                e,
                &words,
            );
            let reason = if numbered_siblings {
                sibling_name_reason(reason, &incoming, e)
            } else {
                reason
            };
            reason.map(|reason| candidate(e, reason))
        })
        .collect();
    strongest_first(matches)
}

/// One existing entity as a screen's answer names it.
fn candidate(existing: &Entity, reason: MatchReason) -> EntityMatch {
    EntityMatch {
        handle: existing.id.clone(),
        kind: existing.kind,
        name: existing.name.clone(),
        source: existing.source.clone(),
        reason,
        told_apart_by: None,
    }
}

/// The order both screens answer in: the strongest reason first, then by handle.
fn strongest_first(mut matches: Vec<EntityMatch>) -> Vec<EntityMatch> {
    matches.sort_by(|a, b| {
        a.reason
            .cmp(&b.reason)
            .then_with(|| a.handle.cmp(&b.handle))
    });
    matches
}

/// The strongest reason one existing entity is a candidate, or `None`.
fn reason_for(
    handle: &EntityId,
    incoming_slug: &str,
    (incoming_names, incoming_name_slugs): (&[String], &[String]),
    parent: Option<&EntityId>,
    existing: &Entity,
    words: &Words,
) -> Option<MatchReason> {
    if &existing.id == handle {
        return Some(MatchReason::ExactHandle);
    }
    let same_kind = handle.kind() == Some(existing.kind);

    // The handle channel of a name collision: one of the existing entity's
    // labels spells out the incoming handle ("Alpha One" already there,
    // `person:alpha-one` arriving; or an alias "Max Power" and `person:max-power`) — the
    // same collision wearing a different hat.
    if folded(&existing.labels())
        .iter()
        .any(|n| slugify(n) == incoming_slug)
    {
        return Some(if same_kind {
            MatchReason::SameName
        } else {
            MatchReason::SameNameOtherKind
        });
    }

    // The name channels, shared with `screen_labels`.
    let siblings = parent.is_some() && parent == existing.parent.as_ref();
    let numbered_siblings =
        same_kind && siblings && numbered_apart(incoming_slug, existing.id.slug());
    let by_name = name_reason(
        handle.kind(),
        (incoming_names, incoming_name_slugs),
        siblings,
        existing,
        words,
    );
    if matches!(
        by_name,
        Some(MatchReason::SameName | MatchReason::SameNameOtherKind)
    ) {
        return by_name;
    }

    // Typo range is only meaningful within a kind: `place:contract-x` and `person:contract-y`
    // being one letter apart says nothing.
    if !same_kind {
        return None;
    }
    // Two entries of one series are distinct by their number or their date,
    // however few characters the digits differ in. A date is digit runs too,
    // so one test answers for both. **A numbered handle is the caller's own
    // statement of which one it is**, so the name channels that read likeness
    // (a typo, rare words in common) stay quiet between such siblings; a known
    // short form of the same name still counts. **Unless the names repeat a
    // number**: a name that carries the same number as the sibling's is the
    // copied-name duplicate the screen exists for, whatever the handle says, so
    // the name channels answer in full.
    if numbered_siblings {
        return sibling_name_reason(by_name, incoming_names, existing);
    }
    if edit_distance_within(incoming_slug, existing.id.slug(), NEAR).is_some() {
        return Some(MatchReason::NearSlug);
    }
    // **The class distance cannot see: the same thing under a fuller name.**
    // Reached only after the name channels and the typo budget have said
    // nothing, because it is the weakest evidence here.
    if matches!(
        by_name,
        None | Some(MatchReason::Nickname | MatchReason::SharedWord)
    ) && contained(incoming_slug, existing.id.slug())
    {
        return Some(MatchReason::Contains);
    }
    by_name
}

/// Whether one handle's tokens sit inside the other's, whole — in **either**
/// direction, because neither is the special case: the fuller name may arrive
/// second (the place got a proper name) or first (somebody filed it fully and
/// now types the short form).
///
/// **One general relation, and deliberately only one** (rule 106). Sharing a
/// token is not containment — otherwise every handle with a common word would
/// collide with every other — and a list of the pairs somebody thought of is
/// the thing this must never become.
fn contained(a: &str, b: &str) -> bool {
    if a == b {
        return false;
    }
    let tokens = |slug: &str| -> Vec<String> {
        slug.split('-')
            .filter(|t| !t.is_empty())
            .map(str::to_string)
            .collect()
    };
    let (a, b) = (tokens(a), tokens(b));
    // A single token that is the whole of the other name is the exact-handle
    // case, already reported above; a set is never a strict subset of itself.
    let subset = |small: &[String], large: &[String]| {
        small.len() < large.len() && small.iter().all(|t| large.contains(t))
    };
    subset(&a, &b) || subset(&b, &a)
}

/// A slug split into its non-digit skeleton and its runs of digits:
/// `q-1001-b` is the skeleton `q-#-b` and the runs `1001`.
fn digit_runs(slug: &str) -> (String, Vec<&str>) {
    let mut skeleton = String::with_capacity(slug.len());
    let mut runs = Vec::new();
    let mut start = None;
    for (at, c) in slug.char_indices() {
        match (c.is_ascii_digit(), start) {
            (true, None) => start = Some(at),
            (false, Some(from)) => {
                runs.push(&slug[from..at]);
                skeleton.push('#');
                skeleton.push(c);
                start = None;
            }
            (false, None) => skeleton.push(c),
            (true, Some(_)) => {}
        }
    }
    if let Some(from) = start {
        runs.push(&slug[from..]);
        skeleton.push('#');
    }
    (skeleton, runs)
}

/// Whether some incoming name and some existing name carry the same numbers:
/// all of their runs of digits, in order, and at least one. "Sand deck panel
/// 1001" and "Sand deck pnael 1001" do. "Card 2741, the floor" and "Card 2700,
/// the floor" do not, nor do two dates in one year, which share a run but not
/// the whole date. A name with no digits carries none.
fn names_repeat_a_number(incoming: &[String], existing: &[String]) -> bool {
    incoming.iter().any(|a| {
        let (_, runs_a) = digit_runs(a);
        !runs_a.is_empty() && existing.iter().any(|b| digit_runs(b).1 == runs_a)
    })
}

/// Exact names, copied numbers and known nicknames still name a possible duplicate.
fn sibling_name_reason(
    reason: Option<MatchReason>,
    incoming: &[String],
    existing: &Entity,
) -> Option<MatchReason> {
    if names_repeat_a_number(incoming, &folded(&existing.labels())) {
        reason
    } else {
        reason.filter(|reason| {
            matches!(
                reason,
                MatchReason::SameName | MatchReason::SameNameOtherKind | MatchReason::Nickname
            )
        })
    }
}

/// Whether two slugs are entries of one numbered series: the same skeleton once
/// every run of digits is taken out, and different digits in those runs. **Only
/// a different number sets them apart.** A letter, a stem or a suffix that
/// differs does not, and neither does the same number twice, which is one entry
/// seen twice. A full date is digit runs, so a dated series is numbered too.
/// A series can add numeric parts before an unchanged suffix or at its end.
/// The screen asks it only of two things under the same parent. **A refusal asks
/// it of two that are not**, to tell a caller that a series is made under one
/// parent (rule 498).
pub fn numbered_apart(a: &str, b: &str) -> bool {
    let ((skeleton_a, runs_a), (skeleton_b, runs_b)) = (digit_runs(a), digit_runs(b));
    let added_parts = |short: &str, long: &str| {
        short.match_indices('#').any(|(at, _)| {
            let (prefix, suffix) = short.split_at(at + 1);
            long.strip_prefix(prefix)
                .and_then(|rest| rest.strip_suffix(suffix))
                .is_some_and(|extra| !extra.is_empty() && extra.trim_end_matches("-#").is_empty())
        })
    };
    !runs_a.is_empty()
        && !runs_b.is_empty()
        && runs_a != runs_b
        && (skeleton_a == skeleton_b
            || added_parts(&skeleton_a, &skeleton_b)
            || added_parts(&skeleton_b, &skeleton_a))
}

/// The strongest reason an incoming set of **names** means an existing entity:
/// some incoming label and some existing label agree once folded, an incoming
/// label spells out the existing handle, or two labels are within a typo.
/// `incoming` is already normalized, `incoming_slugs` are their slugified forms.
/// `siblings` says the incoming write sits under the same parent as `existing`,
/// which lets names differing by a number or date count as two.
///
/// **Every label on both sides.** An entity's aliases are names it answers to,
/// not decoration: matching only the preferred one lets the name the user
/// actually says walk straight past the guard.
fn name_reason(
    kind: Option<EntityKind>,
    (incoming, incoming_slugs): (&[String], &[String]),
    siblings: bool,
    existing: &Entity,
    words: &Words,
) -> Option<MatchReason> {
    let same_kind = kind == Some(existing.kind);
    let existing_names = folded(&existing.labels());

    let agree = incoming
        .iter()
        .any(|a| existing_names.iter().any(|b| a == b))
        || incoming_slugs.iter().any(|s| s == existing.id.slug());
    if agree {
        return Some(if same_kind {
            MatchReason::SameName
        } else {
            MatchReason::SameNameOtherKind
        });
    }
    if !same_kind {
        return None;
    }
    let near = incoming.iter().any(|a| {
        existing_names.iter().any(|b| {
            edit_distance_within(a, b, NEAR).is_some()
                && !(siblings && numbered_apart(&slugify(a), &slugify(b)))
        })
    });
    if near {
        return Some(MatchReason::NearName);
    }
    if !words.likeness {
        return None;
    }
    // **A known short form of the same name**, the weakest evidence here: the
    // table lists `bart` under `bartholomew`, so the two are probably one person
    // written two ways. Reached only after the typo budget has said nothing.
    if incoming.iter().any(|a| {
        existing_names
            .iter()
            .any(|b| likeness::same_through_nicknames(a, b))
    }) {
        return Some(MatchReason::Nickname);
    }
    // **Two rare words in common**, weaker still: neither name holds the other,
    // but they name the same part of the world (`Springfield Nuclear Plant`,
    // `Nuclear Plant Tours`). One word is a family name or a category, so it
    // takes [`likeness::SHARED_WORDS_NEEDED`].
    let kind = existing.kind.as_token();
    let existing_written = existing.labels();
    let is_rare = |word: &str| words.rarity.is_rare(kind, word);
    words
        .written
        .iter()
        .any(|a| {
            existing_written.iter().any(|b| {
                likeness::shared_words(a, b, &is_rare).len() >= likeness::SHARED_WORDS_NEEDED
                    && !(siblings && numbered_apart(&slugify(a), &slugify(b)))
            })
        })
        .then_some(MatchReason::SharedWord)
}

/// The refusal this write would get, as the token mechanism addresses it.
///
/// One shape for both entity gates, so a token minted by a creation's refusal
/// and one minted by a relabel's are the same kind of thing.
fn collision(handle: &EntityId, matches: &[EntityMatch]) -> Collision {
    Collision {
        gate: "entity",
        attempted: handle.to_string(),
        candidates: matches.iter().map(|m| m.handle.to_string()).collect(),
    }
}

/// **Whether a token and a reason lift this refusal** (rule 498). The token
/// must be the one THIS refusal minted. A refusal that rests on the name alone
/// ([`MatchReason::needs_a_reason`]) also takes a reason, and a reason that is
/// empty once trimmed is no reason. An exact handle collision is lifted by
/// nothing.
fn lifted(
    handle: &EntityId,
    matches: &[EntityMatch],
    override_token: Option<&str>,
    override_reason: Option<&str>,
) -> bool {
    if matches.iter().any(|m| m.reason == MatchReason::ExactHandle) {
        return false;
    }
    if !collision(handle, matches).honours(override_token) {
        return false;
    }
    let owed = matches.iter().any(|m| m.reason.needs_a_reason());
    !owed || override_reason.is_some_and(|reason| !reason.trim().is_empty())
}

/// The guard's decision on a write that names an entity.
///
/// **`override_token` is the token THIS refusal minted, handed back** (rule
/// 75). It clears fuzzy suspicion and **never an exact handle collision**: two
/// entities cannot share a handle, so that case is re-slug-or-confirm, always
/// (rule 61).
///
/// A boolean asserts nothing here: a caller can send one on a first call,
/// having seen no refusal at all, which puts the override in the hands of
/// exactly the callers it is meant to slow down. A token is unguessable and
/// specific to one collision, so passing it back is evidence the caller read
/// what it is overriding.
///
/// The write also says what it sits under: a creation, or a
/// rename that keeps or changes the parent. Entries of a dated series under one
/// parent are not near-misses of each other (see [`screen_under`]).
pub fn decide_under(
    handle: &EntityId,
    labels: &[&str],
    parent: Option<&EntityId>,
    index: &[Entity],
    override_token: Option<&str>,
    override_reason: Option<&str>,
) -> Decision {
    let matches = screen_under(handle, labels, parent, index);
    if matches.is_empty() || lifted(handle, &matches, override_token, override_reason) {
        return Decision::Proceed;
    }
    Decision::Block(matches)
}

/// [`decide_under`] for a creation, which also asks the weak name reasons
/// ([`screen_creating`]).
pub fn decide_creating(
    handle: &EntityId,
    labels: &[&str],
    parent: Option<&EntityId>,
    index: &[Entity],
    override_token: Option<&str>,
    override_reason: Option<&str>,
) -> Decision {
    let matches = screen_creating(handle, labels, parent, index);
    if matches.is_empty() || lifted(handle, &matches, override_token, override_reason) {
        return Decision::Proceed;
    }
    Decision::Block(matches)
}

/// The guard's decision on a handle a write **names but must not create** — a
/// capture's subject, an edge's object. This is an **existence gate**, not only
/// a similarity one.
///
/// A handle that resolves exactly is already known and is waved through: it is
/// the entity, not a candidate for it. Everything else blocks — a near miss with
/// the candidates that explain it, an unrecognized handle with an empty list.
///
/// There is deliberately **no override at all here**. A write that names an entity
/// is not a write that may invent one: auto-provisioning on a novel handle
/// turned every typo, and every plausible-looking id an AI produced, into a
/// nameless entity nobody chose, sitting in the store forever. A genuinely new
/// entity is two deliberate steps — `add_entity`, then the write — and the
/// second one is what proves the first was meant.
pub fn decide_existing(handle: &EntityId, index: &[Entity]) -> Decision {
    if index.iter().any(|e| &e.id == handle) {
        return Decision::Proceed;
    }
    Decision::Block(screen(handle, &[], index))
}

/// The guard's decision on a **relabel** — a change to any of the names an
/// entity answers to, its display name or its aliases alike.
///
/// Relabelling is an entity-touching write, so it faces a gate: without one the
/// guard is trivially side-steppable — create under a throwaway name, then move
/// the contested name on afterwards. **The alias channel is the one that was
/// open**: a patch carrying only aliases named no new display name, so nothing
/// screened it, and search then indexed two entities answering to one word.
///
/// Screened on the **label channel only** ([`screen_labels`]), with three
/// properties of relabelling rather than new policy:
///
/// * **the handle is not changing, so it is not screened.** Screening it
///   re-litigated a near-slug that was adjudicated when the entity was created
///   — turning that one settled decision into a permanent block on the name
///   field: every later name edit came back blocked, on a channel nothing had
///   touched.
/// * the entity being relabelled is excluded, or it would match itself.
/// * **a label it already wears is not a new claim.** Only what the patch
///   actually adds is screened, so a no-op cannot introduce a collision that is
///   not already there — and a patch touching no label at all (source, crm,
///   boot) is screened against nothing, with no special case needed for it.
///
/// The token clears any suspicion here: only a handle can collide
/// unforgivably, and no handle is moving. A refusal that rests on the name
/// alone also takes a reason (see [`lifted`]).
pub fn decide_relabel(
    handle: &EntityId,
    incoming: &[&str],
    current: &[&str],
    index: &[Entity],
    override_token: Option<&str>,
    override_reason: Option<&str>,
) -> Decision {
    let worn = folded(current);
    let added: Vec<&str> = incoming
        .iter()
        .filter(|l| !worn.contains(&normalize_name(l)))
        .copied()
        .collect();
    if added.is_empty() {
        return Decision::Proceed;
    }
    let matches = screen_labels(handle.kind(), &added, Some(handle), index);
    if matches.is_empty() || lifted(handle, &matches, override_token, override_reason) {
        Decision::Proceed
    } else {
        Decision::Block(matches)
    }
}

/// The token that lifts the refusal a set of candidates represents — what a
/// blocked answer hands back so a caller can decide and come again.
pub fn override_token(handle: &EntityId, matches: &[EntityMatch]) -> String {
    collision(handle, matches).token()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// [`decide_under`] for a thing under nothing.
    fn decide(
        handle: &EntityId,
        labels: &[&str],
        index: &[Entity],
        override_token: Option<&str>,
        override_reason: Option<&str>,
    ) -> Decision {
        decide_under(handle, labels, None, index, override_token, override_reason)
    }

    /// Levenshtein edit distance, iterative two-row — no allocation per cell, no
    /// recursion. Compares by `char`, so a multi-byte name doesn't score by bytes.
    fn edit_distance(a: &str, b: &str) -> usize {
        edit_distance_within(a, b, usize::MAX).expect("no distance is over usize::MAX")
    }

    fn entity(id: &str, name: &str, source: &str) -> Entity {
        // **The fixture stands a store up, because the set is setup here.**
        // Reading a handle asks the kinds this process loaded, and no case
        // behind this fixture asserts anything about the set — so the set
        // arrives the way a boot delivers it, from what a store holds.
        let id = EntityId(id.into());
        Entity {
            folded_names: Vec::new(),
            kind: id.kind().expect("test ids are well-formed"),
            id,
            name: name.into(),
            aliases: Vec::new(),
            source: source.into(),
            crm: None,
            parent: None,
            boot: Default::default(),
            merged_into: None,
            badge: None,
            archived: None,
        }
    }

    /// A synthetic cast — deliberately not anyone's real people or places: this
    /// is user-agnostic software and carries no user PII, fixtures included.
    fn index() -> Vec<Entity> {
        vec![
            entity("person:alpha", "Alpha", "crm-card"),
            entity("person:beta", "Beta", "user-named"),
            entity("project:atlas", "Atlas", "user-named"),
            entity("place:daredevil-gorge", "Daredevil Gorge", "user-named"),
        ]
    }

    fn reasons(handle: &str, name: Option<&str>) -> Vec<MatchReason> {
        screen(
            &EntityId(handle.into()),
            &name.into_iter().collect::<Vec<_>>(),
            &index(),
        )
        .into_iter()
        .map(|m| m.reason)
        .collect()
    }

    // --- the golden case: two same-named people cannot merge silently --------

    /// A second person arriving at an existing handle is blocked, and no token
    /// overrides it — not even the one this refusal itself mints. A handle has
    /// exactly one owner, so the caller must confirm the existing one or
    /// qualify the slug (rule 61).
    #[test]
    fn a_second_person_at_the_same_handle_can_never_be_forced_through() {
        let taken = EntityId("person:alpha".into());
        let Decision::Block(candidates) = decide(&taken, &["Alpha Two"], &index(), None, None)
        else {
            panic!("a colliding handle must block");
        };
        assert_eq!(candidates[0].reason, MatchReason::ExactHandle);
        assert_eq!(candidates[0].handle.as_str(), "person:alpha");
        assert_eq!(
            candidates[0].source, "crm-card",
            "the caller decides on the source"
        );

        let minted = override_token(&taken, &candidates);
        let Decision::Block(again) = decide(&taken, &["Alpha Two"], &index(), Some(&minted), None)
        else {
            panic!("a colliding handle stays blocked, token or not");
        };
        assert_eq!(again[0].reason, MatchReason::ExactHandle);
    }

    /// The same name under a qualified slug is still flagged — and here the
    /// refusal's own token is the escape hatch, because the handles differ.
    #[test]
    fn a_qualified_slug_is_flagged_by_name_and_its_own_token_clears_it() {
        let qualified = EntityId("person:alpha-two".into());
        let Decision::Block(candidates) = decide(&qualified, &["Alpha"], &index(), None, None)
        else {
            panic!("a same-name person must block");
        };
        assert_eq!(candidates[0].reason, MatchReason::SameName);
        assert_eq!(
            decide(
                &qualified,
                &["Alpha"],
                &index(),
                Some(&override_token(&qualified, &candidates)),
                None,
            ),
            Decision::Proceed,
            "the token this refusal minted resolves a fuzzy match"
        );
    }

    /// **The class edit distance cannot see: the same thing under a fuller
    /// name.**
    ///
    /// `moes` beside `moes-tavern` is seven edits apart, and so is
    /// `daredevil-gorge` beside `golden-daredevil-gorge`. No budget reaches either
    /// without blocking almost every genuinely different name — the threshold
    /// is right and the instrument is wrong, so this is a second channel rather
    /// than a wider one.
    ///
    /// **Both directions, because neither is the special case**: the fuller
    /// name may arrive second (the place got a proper name) or first (somebody
    /// filed it fully and now types the short form).
    #[test]
    fn a_handle_whose_tokens_sit_inside_another_is_a_near_miss() {
        let idx = vec![
            entity("place:moes", "Moe's", "user-named"),
            entity("place:daredevil-gorge", "Daredevil Gorge", "user-named"),
        ];
        for (incoming, expected) in [
            // The short form arriving beside the fuller one.
            ("place:moes-tavern", "place:moes"),
            // …and the fuller one arriving beside the short.
            ("place:golden-daredevil-gorge", "place:daredevil-gorge"),
        ] {
            let handle = EntityId(incoming.into());
            let Decision::Block(candidates) = decide(&handle, &[], &idx, None, None) else {
                panic!("{incoming} must block: its tokens sit inside {expected}");
            };
            assert_eq!(candidates[0].handle.as_str(), expected);
            assert_eq!(candidates[0].reason, MatchReason::Contains);
        }
    }

    fn assert_reason_lifts(
        minted: &str,
        reason: &str,
        ask: impl Fn(Option<&str>, Option<&str>) -> Decision,
    ) {
        assert!(
            matches!(ask(Some(minted), None), Decision::Block(_)),
            "{reason}"
        );
        assert_eq!(
            ask(Some(minted), Some(reason)),
            Decision::Proceed,
            "{reason}"
        );
    }

    /// **A known short form beside its full name is refused, and lifted by the
    /// token with a reason.** The same short form under another kind, and a short
    /// form beside a different surname, are left alone: each negative sits with
    /// the positive it is the negative of.
    #[test]
    fn a_short_form_beside_its_full_name_is_refused_and_lifted_with_a_reason() {
        let idx = vec![entity(
            "person:bartholomew-simpson",
            "Bartholomew Simpson",
            "user-named",
        )];
        let bart = EntityId("person:bart-simpson".into());
        let Decision::Block(candidates) =
            decide_creating(&bart, &["Bart Simpson"], None, &idx, None, None)
        else {
            panic!("a short form beside its full name must block");
        };
        assert_eq!(candidates[0].handle.as_str(), "person:bartholomew-simpson");
        assert_eq!(candidates[0].reason, MatchReason::Nickname);

        assert_reason_lifts(
            &override_token(&bart, &candidates),
            "a cousin of the same first name",
            |token, reason| decide_creating(&bart, &["Bart Simpson"], None, &idx, token, reason),
        );

        for (handle, name, why) in [
            (
                "place:contract-bart-simpson",
                "Bart Simpson",
                "another kind",
            ),
            (
                "person:contract-bart-smithers",
                "Bart Smithers",
                "another surname",
            ),
            ("person:bart", "Bart", "a different number of words"),
        ] {
            assert_eq!(
                decide_creating(&EntityId(handle.into()), &[name], None, &idx, None, None),
                Decision::Proceed,
                "{name}: {why}"
            );
        }
    }

    /// **Two names that share two rare words, with neither holding the other,
    /// are refused and lifted with a reason.** Each negative sits with the
    /// positive it is the negative of: one shared word, a stop word, another
    /// kind, and a word many things of the kind carry.
    #[test]
    fn two_shared_words_are_refused_and_lifted_with_a_reason() {
        let idx = vec![entity(
            "place:springfield-nuclear-plant",
            "Springfield Nuclear Plant",
            "user-named",
        )];
        let tours = EntityId("place:contract-nuclear-plant-tours".into());
        let Decision::Block(candidates) =
            decide_creating(&tours, &["Nuclear Plant Tours"], None, &idx, None, None)
        else {
            panic!("two shared words must block");
        };
        assert_eq!(
            candidates[0].handle.as_str(),
            "place:springfield-nuclear-plant"
        );
        assert_eq!(candidates[0].reason, MatchReason::SharedWord);
        assert_reason_lifts(
            &override_token(&tours, &candidates),
            "a tour company, not the plant",
            |token, reason| {
                decide_creating(&tours, &["Nuclear Plant Tours"], None, &idx, token, reason)
            },
        );

        // A stop word is no evidence even where rarity would pass it: "with" is
        // carried once here, so it is rare, and only the list says it counts for
        // nothing. The same pair sharing a real second word is refused.
        let menu = vec![entity(
            "place:contract-pickles-with-mustard",
            "Pickles With Mustard",
            "user-named",
        )];
        for (against, handle, name, why) in [
            (
                &idx,
                "place:contract-plant-tours",
                "Plant Tours",
                "one shared word",
            ),
            (
                &menu,
                "place:contract-bread-with-mustard",
                "Bread With Mustard",
                "a stop word and one real word",
            ),
            (
                &idx,
                "person:contract-nuclear-plant-tours",
                "Nuclear Plant Tours",
                "another kind",
            ),
        ] {
            assert_eq!(
                decide_creating(&EntityId(handle.into()), &[name], None, against, None, None),
                Decision::Proceed,
                "{name}: {why}"
            );
        }
        assert!(matches!(
            decide_creating(
                &EntityId("place:contract-mustard-pickles-tours".into()),
                &["Mustard Pickles Tours"],
                None,
                &menu,
                None,
                None
            ),
            Decision::Block(_)
        ));
        // A word three other things of the kind carry is common, so two such
        // words are no evidence.
        let mut crowd = idx.clone();
        for (slug, name) in [
            ("place:contract-alpha-nuclear-plant", "Alpha Nuclear Plant"),
            ("place:contract-beta-nuclear-plant", "Beta Nuclear Plant"),
            ("place:contract-gamma-nuclear-plant", "Gamma Nuclear Plant"),
        ] {
            crowd.push(entity(slug, name, "user-named"));
        }
        assert_eq!(
            decide_creating(&tours, &["Nuclear Plant Tours"], None, &crowd, None, None),
            Decision::Proceed,
            "words four things carry are common"
        );
    }

    /// **A camelCase name counts its parts as carried words, as the question
    /// reads them.** A stored `SpringfieldNuclearPlant` shares `nuclear` and
    /// `plant` with `Nuclear Plant Tours`, and the two words are rare only when
    /// the count reads the stored name through the same split. **Paired**: three
    /// more camelCase names carrying the two words make them common, so the same
    /// pair is no longer refused.
    #[test]
    fn a_camel_case_name_counts_its_parts_as_carried_words() {
        let tours = EntityId("place:contract-nuclear-plant-tours".into());
        let mut idx = vec![entity(
            "place:leftorium",
            "SpringfieldNuclearPlant",
            "user-named",
        )];
        let Decision::Block(candidates) =
            decide_creating(&tours, &["Nuclear Plant Tours"], None, &idx, None, None)
        else {
            panic!("the parts of a camelCase name are shared words");
        };
        assert_eq!(candidates[0].handle.as_str(), "place:leftorium");
        assert_eq!(candidates[0].reason, MatchReason::SharedWord);

        for (slug, name) in [
            ("place:moes", "ShelbyvilleNuclearPlant"),
            ("place:shelbyville", "CapitalCityNuclearPlant"),
            ("place:wonder-wharf", "OgdenvilleNuclearPlant"),
        ] {
            idx.push(entity(slug, name, "user-named"));
        }
        assert_eq!(
            decide_creating(&tours, &["Nuclear Plant Tours"], None, &idx, None, None),
            Decision::Proceed,
            "words four camelCase names carry are common"
        );
    }

    /// **The escape works on this channel too.** A sibling under a fuller name
    /// is a real pair, not a mistake, so the caller has to be able to say so —
    /// with the token this refusal minted and nothing else.
    #[test]
    fn a_containment_refusal_is_lifted_by_its_own_token() {
        let idx = vec![entity("place:springfield", "Springfield", "user-named")];
        let mall = EntityId("place:springfield-mall".into());
        let Decision::Block(candidates) = decide(&mall, &[], &idx, None, None) else {
            panic!("a containing handle must block");
        };
        assert!(
            matches!(
                decide(&mall, &[], &idx, Some("0000000000000000"), None),
                Decision::Block(_)
            ),
            "a token nobody minted lifts nothing"
        );
        assert_reason_lifts(
            &override_token(&mall, &candidates),
            "a mall, not the town",
            |token, reason| decide(&mall, &[], &idx, token, reason),
        );
    }

    /// **Sharing a token is not containment**, or every handle with a common
    /// word in it would collide with every other. The rule is that one token
    /// SET sits inside the other, whole.
    #[test]
    fn an_overlap_that_is_not_containment_says_nothing() {
        // **Three tokens, deliberately.** Against a two-token name, an
        // overlapping candidate that is shorter is necessarily a subset, so the
        // length check alone waves it through and the subset test is never
        // reached. Only a shorter name that shares SOME tokens and brings one
        // of its own can tell "every token" from "any token" apart — and that
        // needs the longer side to have three.
        let idx = vec![entity(
            "place:golden-daredevil-gorge",
            "Golden Daredevil Gorge",
            "user-named",
        )];
        for unrelated in [
            // Shares `gorge`, brings `spot`. Shorter, overlapping, not
            // contained. Far outside the typo budget, so nothing else can be
            // what waves it through.
            "place:gorge-spot",
            // Shares `north`, brings `haverbrook`.
            "place:north-haverbrook",
        ] {
            let handle = EntityId(unrelated.into());
            assert_eq!(
                decide(&handle, &["Somewhere Else"], &idx, None, None),
                Decision::Proceed,
                "{unrelated} overlaps but is not contained, so it is not a near miss"
            );
        }
    }

    /// **A token minted elsewhere lifts nothing here.** Without this the guard
    /// accepts any string a caller sends, which is the boolean again under a
    /// longer name.
    #[test]
    fn only_this_refusals_own_token_lifts_it() {
        let qualified = EntityId("person:alpha-two".into());
        let elsewhere = EntityId("project:atlas-two".into());
        let Decision::Block(other) = decide(&elsewhere, &["Atlas"], &index(), None, None) else {
            panic!("a same-name project must block");
        };
        let borrowed = override_token(&elsewhere, &other);

        for offered in [borrowed.as_str(), "0000000000000000", ""] {
            assert!(
                matches!(
                    decide(&qualified, &["Alpha"], &index(), Some(offered), None),
                    Decision::Block(_)
                ),
                "a token this refusal did not mint lifts nothing: {offered:?}"
            );
        }
    }

    // --- each detection channel ---------------------------------------------

    #[test]
    fn detection_channels_report_the_reason_and_leave_unrelated_names() {
        use MatchReason::{NearName, NearSlug, SameName, SameNameOtherKind};
        for (handle, name, expected) in [
            ("person:alpha-2", Some("  ALPHA  "), Some(SameName)),
            // "Daredevil Gorge" slugifies onto the existing `place:daredevil-gorge` handle.
            ("place:gorge-spot", Some("daredevil gorge"), Some(SameName)),
            // …and an incoming handle that spells out an existing entity's name.
            ("place:daredevil-gorge-2", None, Some(NearSlug)),
            ("person:alphaa", None, Some(NearSlug)),
            ("person:bet", None, Some(NearSlug)),
            // Three edits is a different person, not a typo.
            ("person:contract-ghost", None, None),
            ("person:otto", Some("Bet"), Some(NearName)),
            (
                "place:contract-atlas",
                Some("Atlas"),
                Some(SameNameOtherKind),
            ),
            // `place:bet` is one edit from `person:beta`, but a place is not a
            // person — only an outright name collision crosses kinds.
            ("place:bet", None, None),
        ] {
            assert_eq!(
                reasons(handle, name),
                expected.into_iter().collect::<Vec<_>>(),
                "{handle} {name:?}"
            );
        }
        assert_eq!(normalize_name("  Alpha   One "), "alpha one");
    }

    /// **What the two channels catch, measured on realistic names.** A record
    /// of behaviour, not a value anybody has chosen.
    ///
    /// A new place closely resembling an existing one was created with no block
    /// and no candidates offered, and nobody knew whether the budget was wrong,
    /// applied wrongly, or right with the expectation wrong. The measurement
    /// answered it: the budget is right and the METRIC could not see the case.
    ///
    /// [`NEAR`] is an edit distance, so it catches a misspelling of one name
    /// and cannot catch **containment** — a name that is another name plus
    /// words. "Moe's" against "Moe's Tavern" scores 7, which is not a near miss
    /// by any budget that still lets two genuinely different places exist. So
    /// containment is a **second channel** rather than a wider budget, and the
    /// containment rows below now block on it. The distance rows are untouched,
    /// which is the point: widening one channel would have moved them.
    ///
    /// Both directions, because a threshold that blocks everything and a
    /// threshold that blocks nothing each satisfy half of this on their own.
    #[test]
    fn the_two_channels_catch_typos_and_containment_and_leave_the_rest() {
        // **This case runs in a booted process.** It parses a handle and asserts
        // about something else, so the set is setup — and setup comes from
        // standing a store up, filled from what that store holds.
        // (existing handle, its name, incoming handle, its name, blocked)
        const CASES: &[(&str, &str, &str, &str, bool)] = &[
            // Typos inside the budget: caught, which is what it is for.
            (
                "place:shelbyville",
                "Shelbyville",
                "place:shelbyvile",
                "Shelbyvile",
                true,
            ),
            (
                "place:north-haverbrook",
                "North Haverbrook",
                "place:north-haverbook",
                "North Haverbook",
                true,
            ),
            (
                "place:springfield",
                "Springfield",
                "place:springfeild",
                "Springfeild",
                true,
            ),
            (
                "place:shelbyville",
                "Shelbyville",
                "place:shelbyvlle",
                "Shelbyvlle",
                true,
            ),
            (
                "place:capital-city",
                "Capital City",
                "place:capital-citty",
                "Capital Citty",
                true,
            ),
            // A deliberate second one is inside the budget too, so it is
            // blocked and the refusal's own token is how it gets made. Working
            // as designed: the guard suspects, the caller decides.
            (
                "place:daredevil-gorge",
                "Daredevil Gorge",
                "place:daredevil-gorge-2",
                "Daredevil Gorge 2",
                true,
            ),
            // **The reported case, and now caught — on the other channel.**
            // Containment, not a typo: the same place under a fuller name. Edit
            // distance scores these 7 apart, so the row that reads `true` here
            // is evidence about the containment channel and says nothing about
            // the budget, which is exactly why the two are separate.
            (
                "place:moes",
                "Moe's",
                "place:moes-tavern",
                "Moe's Tavern",
                true,
            ),
            (
                "place:golden-daredevil-gorge",
                "Golden Daredevil Gorge",
                "place:daredevil-gorge",
                "Daredevil Gorge",
                true,
            ),
            // Genuinely different places: untouched, which is the half that
            // stops "block more" from being a free answer.
            (
                "place:shelbyville",
                "Shelbyville",
                "place:springfield",
                "Springfield",
                false,
            ),
            (
                "place:capital-city",
                "Capital City",
                "place:far-country",
                "Far Country",
                false,
            ),
            ("place:leftorium", "Leftorium", "place:moes", "Moe's", false),
        ];

        for (existing_handle, existing_name, incoming_handle, incoming_name, want_block) in CASES {
            let existing = Entity {
                folded_names: Vec::new(),
                id: EntityId((*existing_handle).into()),
                kind: EntityKind::PLACE,
                name: (*existing_name).into(),
                aliases: vec![],
                source: "fixture".into(),
                crm: None,
                parent: None,
                boot: Default::default(),
                merged_into: None,
                badge: None,
                archived: None,
            };
            let incoming = EntityId((*incoming_handle).into());
            let decision = decide(
                &incoming,
                &[incoming_name],
                std::slice::from_ref(&existing),
                None,
                None,
            );
            let blocked = matches!(decision, Decision::Block(_));
            // The distance rides the failure, so a red reports the number
            // rather than sending the next reader to work it out again.
            assert_eq!(
                blocked,
                *want_block,
                "{existing_handle} vs {incoming_handle}: edit distance {}, budget {NEAR}, got {decision:?}",
                edit_distance(incoming.slug(), existing.id.slug()),
            );
        }
    }

    // --- no false positives, and a stable report ------------------------------

    #[test]
    fn an_unrelated_entity_proceeds() {
        assert_eq!(
            decide(
                &EntityId("person:zenith".into()),
                &["Zenith"],
                &index(),
                None,
                None
            ),
            Decision::Proceed
        );
        assert_eq!(
            decide(&EntityId("topic:widgets".into()), &[], &[], None, None),
            Decision::Proceed
        );
    }

    /// Several candidates come back strongest-first, then by handle — a stable
    /// report, so two sessions screening the same write read the same list.
    #[test]
    fn candidates_are_ordered_strongest_first_and_deterministically() {
        let mut idx = index();
        // `alpha` → `alpha-b` is two edits, so this one lands on the slug channel.
        idx.push(entity("person:alpha-b", "Unrelated", "user-named"));
        idx.push(entity("person:alpha-a", "Alpha", "user-named"));
        let got: Vec<_> = screen(&EntityId("person:alpha".into()), &["Alpha"], &idx)
            .into_iter()
            .map(|m| (m.handle.0, m.reason))
            .collect();
        assert_eq!(
            got,
            vec![
                ("person:alpha".to_string(), MatchReason::ExactHandle),
                ("person:alpha-a".to_string(), MatchReason::SameName),
                ("person:alpha-b".to_string(), MatchReason::NearSlug),
            ]
        );
    }

    /// An entity with no name yet — a doc from before the existence gate, or one
    /// a human started by hand — is still screened on its slug, and never
    /// matches on an empty name.
    #[test]
    fn an_unnamed_entity_still_screens_by_slug() {
        let idx = vec![entity("person:alpha", "", "capture")];
        assert_eq!(
            screen(&EntityId("person:alphaa".into()), &[], &idx)[0].reason,
            MatchReason::NearSlug,
            "with no name on either side, the slugs are all there is to go on"
        );
        assert_eq!(
            screen(&EntityId("person:alphaa".into()), &["Alpha"], &idx)[0].reason,
            MatchReason::SameName,
            "an incoming name that lands exactly on an existing handle is the stronger signal"
        );
        assert!(
            screen(&EntityId("person:zenith".into()), &[""], &idx).is_empty(),
            "an empty name must not match an empty name"
        );
    }

    // --- every label, not just the preferred one -----------------------------

    fn also_known_as(id: &str, name: &str, aliases: &[&str]) -> Entity {
        Entity {
            aliases: aliases.iter().map(|a| a.to_string()).collect(),
            ..entity(id, name, "user-named")
        }
    }

    /// **The acceptance case.** Someone known as Homer Simpson and called Max Power is one
    /// person. A write arriving as "Max Power" has to hit the guard, or the second
    /// entity gets created under the name the user actually says — and from then
    /// on half the facts live on each.
    #[test]
    fn a_write_under_an_alias_is_recognized_as_the_entity_that_wears_it() {
        let idx = vec![also_known_as(
            "person:homer-simpson",
            "Homer Simpson",
            &["Max Power"],
        )];

        let Decision::Block(candidates) = decide(
            &EntityId("person:max-power".into()),
            &["Max Power"],
            &idx,
            None,
            None,
        ) else {
            panic!("a name the entity already answers to must block");
        };
        assert_eq!(candidates[0].handle.as_str(), "person:homer-simpson");
        assert_eq!(candidates[0].reason, MatchReason::SameName);

        // The handle channel of the same collision: a slug that spells the alias.
        assert_eq!(
            screen(&EntityId("person:max-power".into()), &[], &idx)[0].reason,
            MatchReason::SameName,
            "a handle spelling out an alias is the same collision in another hat"
        );

        // And a typo of an alias is a near miss, exactly as a typo of a name is.
        assert_eq!(
            screen(&EntityId("person:contract-zzz".into()), &["Max Powe"], &idx)[0].reason,
            MatchReason::NearName
        );
    }

    /// The incoming side counts too: an entity arriving with an alias that
    /// belongs to someone already here is the same collision read backwards.
    #[test]
    fn an_incoming_alias_collides_with_an_existing_name() {
        let idx = vec![entity(
            "person:homer-simpson",
            "Homer Simpson",
            "user-named",
        )];
        let Decision::Block(candidates) = decide(
            &EntityId("person:barney-gumble".into()),
            &["Barney Gumble", "Homer Simpson"],
            &idx,
            None,
            None,
        ) else {
            panic!("an incoming alias that names someone here must block");
        };
        assert_eq!(candidates[0].handle.as_str(), "person:homer-simpson");
        assert_eq!(candidates[0].reason, MatchReason::SameName);
    }

    /// A rename onto a name an entity already answers to is blocked — the alias
    /// channel of the collision the rename gate exists for.
    #[test]
    fn a_rename_onto_an_existing_alias_is_blocked() {
        let idx = vec![
            also_known_as("person:homer-simpson", "Homer Simpson", &["Max Power"]),
            entity("person:zenith", "Zenith", "user-named"),
        ];
        let Decision::Block(candidates) = rename(
            &EntityId("person:zenith".into()),
            "Max Power",
            "Zenith",
            &idx,
            None,
        ) else {
            panic!("renaming onto an alias must block");
        };
        assert_eq!(candidates[0].handle.as_str(), "person:homer-simpson");
        assert_eq!(candidates[0].reason, MatchReason::SameName);
    }

    /// A handle a write only names is screened against every label too, so the
    /// candidate list that comes back with a blocked capture can say "you may
    /// mean Homer Simpson" when what was typed was Max Power.
    #[test]
    fn a_must_exist_miss_suggests_by_alias() {
        let idx = vec![also_known_as(
            "person:homer-simpson",
            "Homer Simpson",
            &["Max Power"],
        )];
        let Decision::Block(candidates) =
            decide_existing(&EntityId("person:max-power".into()), &idx)
        else {
            panic!("an unknown handle blocks");
        };
        assert_eq!(
            candidates[0].handle.as_str(),
            "person:homer-simpson",
            "the suggestion is the entity that wears that name: {candidates:?}"
        );
    }

    // --- a handle a write only names -----------------------------------------

    /// A handle a write only NAMES must already exist. An exact handle IS the
    /// entity, so naming it is never suspicious — otherwise every second fact
    /// about someone, and every edge pointing at a known place, would need
    /// confirming. Everything else blocks, near miss or not.
    #[test]
    fn a_named_handle_must_already_exist_and_a_near_miss_still_names_candidates() {
        let idx = index();
        assert_eq!(
            decide_existing(&EntityId("person:alpha".into()), &idx),
            Decision::Proceed,
            "an exact handle is the entity, not a candidate for it"
        );

        let Decision::Block(candidates) = decide_existing(&EntityId("person:alphaa".into()), &idx)
        else {
            panic!("a near-miss handle must block");
        };
        assert_eq!(candidates[0].handle.as_str(), "person:alpha");

        // **A handle nothing resembles blocks too**, with an empty list. There is
        // no override here: this is a write that NAMES an entity, and
        // an entity it cannot find is not one it may invent. "I don't know this
        // one" is the answer; there is simply nothing to suggest alongside it.
        let Decision::Block(none) = decide_existing(&EntityId("person:zenith".into()), &idx) else {
            panic!("a handle that resolves to nothing must block, not proceed");
        };
        assert!(
            none.is_empty(),
            "nothing to suggest, and nothing invented: {none:?}"
        );
    }

    // --- relabelling goes through the same gate ------------------------------

    /// A rename in the relabel vocabulary: one incoming label replacing the one
    /// currently worn. Renaming is the special case; relabelling is the rule.
    fn rename(
        handle: &EntityId,
        new_name: &str,
        current_name: &str,
        index: &[Entity],
        override_token: Option<&str>,
    ) -> Decision {
        decide_relabel(
            handle,
            &[new_name],
            &[current_name],
            index,
            override_token,
            None,
        )
    }

    /// A rename onto a name the index already holds is blocked, and the token
    /// that refusal minted clears it — the creation gate, reused, with the same
    /// mechanism on it (rule 51).
    #[test]
    fn a_rename_onto_an_existing_name_is_blocked_and_its_own_token_clears_it() {
        let renamer = EntityId("person:zenith".into());
        let Decision::Block(candidates) = rename(&renamer, "Alpha", "Zenith", &index(), None)
        else {
            panic!("a rename onto an existing name must block");
        };
        assert_eq!(candidates[0].handle.as_str(), "person:alpha");
        assert_eq!(candidates[0].reason, MatchReason::SameName);

        assert!(
            matches!(
                rename(
                    &renamer,
                    "Alpha",
                    "Zenith",
                    &index(),
                    Some("0000000000000000")
                ),
                Decision::Block(_)
            ),
            "a token nobody minted lifts nothing"
        );
        assert_eq!(
            rename(
                &renamer,
                "Alpha",
                "Zenith",
                &index(),
                Some(&override_token(&renamer, &candidates)),
            ),
            Decision::Proceed
        );
    }

    /// A rename screens the NAME, never the handle — the handle isn't changing.
    /// Screening it re-litigated a near-slug that was already adjudicated when
    /// the entity was created, so that one decision froze the name field forever:
    /// every later name edit came back blocked, on a channel nothing had touched.
    #[test]
    fn a_rename_does_not_re_screen_the_immutable_handle() {
        let mut idx = index();
        // `person:alphaa` is one edit from `person:alpha` — settled at creation.
        idx.push(entity("person:alphaa", "Second Alpha", "user-named"));
        let settled = EntityId("person:alphaa".into());
        assert_eq!(
            rename(&settled, "Something Unrelated", "Second Alpha", &idx, None),
            Decision::Proceed,
            "the handle is not changing, so a settled near-slug must not block a name edit"
        );
    }

    /// The name channels still fire on a rename: an incoming name that lands on
    /// an existing handle is the collision the guard exists for.
    #[test]
    fn a_rename_onto_an_existing_handles_spelling_is_blocked() {
        let renamer = EntityId("place:gorge-spot".into());
        let Decision::Block(candidates) =
            rename(&renamer, "Daredevil Gorge", "Gorge Spot", &index(), None)
        else {
            panic!("a name that spells out an existing handle must block");
        };
        assert_eq!(candidates[0].handle.as_str(), "place:daredevil-gorge");
        assert_eq!(candidates[0].reason, MatchReason::SameName);
    }

    /// A near-*name* is still caught on a rename — only the handle channels are
    /// out of scope.
    #[test]
    fn a_rename_onto_a_near_name_is_blocked() {
        let renamer = EntityId("person:zenith".into());
        let Decision::Block(candidates) = rename(&renamer, "Bet", "Zenith", &index(), None) else {
            panic!("a name within a typo of an existing one must block");
        };
        assert_eq!(candidates[0].handle.as_str(), "person:beta");
        assert_eq!(candidates[0].reason, MatchReason::NearName);
    }

    /// An entity must not match itself: it is in the index, so screening it
    /// against the whole index would block every rename on ExactHandle.
    #[test]
    fn a_rename_does_not_screen_the_entity_against_itself() {
        let existing = EntityId("person:alpha".into());
        assert_eq!(
            rename(&existing, "Something Unrelated", "Alpha", &index(), None),
            Decision::Proceed,
            "an entity is not a candidate for its own rename"
        );
    }

    /// The door the rename gate must also close: an alias is a name, so
    /// claiming one another entity already answers to is the same collision,
    /// even though the patch renames nothing.
    #[test]
    fn an_added_alias_is_screened_like_a_rename() {
        let idx = vec![
            also_known_as("person:homer-simpson", "Homer Simpson", &["Max Power"]),
            entity("person:zenith", "Zenith", "user-named"),
        ];
        let borrower = EntityId("person:zenith".into());
        let Decision::Block(candidates) = decide_relabel(
            &borrower,
            &["Zenith", "Max Power"],
            &["Zenith"],
            &idx,
            None,
            None,
        ) else {
            panic!("an alias onto a name another entity wears must block");
        };
        assert_eq!(candidates[0].handle.as_str(), "person:homer-simpson");
        assert_eq!(candidates[0].reason, MatchReason::SameName);

        // Names are not unique; handles are. This refusal's own token clears it.
        assert_eq!(
            decide_relabel(
                &borrower,
                &["Zenith", "Max Power"],
                &["Zenith"],
                &idx,
                Some(&override_token(&borrower, &candidates)),
                None,
            ),
            Decision::Proceed
        );
    }

    /// Only what a patch **adds** is screened. A label the entity already wears
    /// is not a new claim, and a patch that moves no label at all — a source or
    /// crm edit — is therefore screened against nothing, with no special case.
    #[test]
    fn a_label_already_worn_is_not_a_new_claim() {
        let mut idx = index();
        idx.push(also_known_as(
            "person:alpha-two",
            "Second Alpha",
            &["Alpha"],
        ));
        let settled = EntityId("person:alpha-two".into());

        assert_eq!(
            decide_relabel(
                &settled,
                &["Second Alpha", "Alpha"],
                &["Second Alpha", "Alpha"],
                &idx,
                None,
                None
            ),
            Decision::Proceed,
            "re-sending the labels it already wears is not a collision with anyone"
        );
        assert_eq!(
            decide_relabel(
                &settled,
                &["  SECOND   alpha ", "alpha"],
                &["Second Alpha", "Alpha"],
                &idx,
                None,
                None
            ),
            Decision::Proceed,
            "case and spacing folded on both sides"
        );
        assert_eq!(
            decide_relabel(&settled, &[], &["Second Alpha"], &idx, None, None),
            Decision::Proceed,
            "a patch carrying no label at all screens against nothing"
        );
    }

    /// A name that isn't changing isn't screened — otherwise editing an
    /// entity's source would trip over a collision that already exists and was
    /// already confirmed.
    #[test]
    fn an_unchanged_name_is_not_screened() {
        let mut idx = index();
        idx.push(entity("person:alpha-two", "Alpha", "user-named"));
        let existing = EntityId("person:alpha-two".into());
        assert_eq!(
            rename(&existing, "  ALPHA  ", "Alpha", &idx, None),
            Decision::Proceed,
            "case and spacing folded: this is the same name, not a new collision"
        );
    }

    #[test]
    fn edit_distance_is_the_textbook_levenshtein() {
        assert_eq!(edit_distance("", ""), 0);
        assert_eq!(edit_distance("", "abc"), 3);
        assert_eq!(edit_distance("abc", ""), 3);
        assert_eq!(edit_distance("kitten", "sitting"), 3);
        assert_eq!(
            edit_distance("café", "cafe"),
            1,
            "compares chars, not bytes"
        );
    }

    #[test]
    fn slugify_renders_a_name_as_the_handle_it_would_have_got() {
        assert_eq!(slugify("Alpha One"), "alpha-one");
        assert_eq!(slugify("  The Daredevil Gorge! "), "the-daredevil-gorge");
        assert_eq!(
            slugify("Springfield Town Council"),
            "springfield-town-council"
        );
        assert_eq!(slugify("!!!"), "");
    }

    #[test]
    fn two_slugs_are_apart_by_a_number_when_only_digit_runs_differ() {
        for apart in [
            ("q-9", "q-10"),
            ("q-1001", "q-1002"),
            ("a-1-b", "a-2-b"),
            ("a-1-b-2", "a-3-b-4"),
            ("q-1", "q-1-2"),
            ("deploy-9", "deploy-9-3-6"),
            ("deploy-9-3", "deploy-9"),
            // A date is digit runs too, so a series by date is apart by number.
            ("stunt-rehearsal-2026-10-05", "stunt-rehearsal-2026-10-08"),
        ] {
            assert!(numbered_apart(apart.0, apart.1), "{apart:?}");
        }
        for same in [
            // The same number twice is one entry seen twice.
            ("q-1001", "q-1001"),
            // A different skeleton: a letter, a stem or a suffix differs.
            ("q-1", "r-1"),
            ("q-1001", "q-1001x"),
            ("q-1", "q-1-final"),
            ("q-1", "q-1-2x"),
            ("q", "q-1"),
            // No digits to differ in.
            ("alpha", "alpha"),
            ("alpha", "alpho"),
        ] {
            assert!(!numbered_apart(same.0, same.1), "{same:?}");
        }
    }

    #[test]
    fn numbered_entries_under_one_parent_are_not_near_misses_of_each_other() {
        let under = |parent: Option<&str>, id: &str, name: &str| Entity {
            parent: parent.map(|p| EntityId(p.into())),
            ..entity(id, name, "user-named")
        };
        let filed = vec![under(Some("work:alpha-queue"), "work:q-1001", "Homer")];
        let alpha = EntityId("work:alpha-queue".into());
        let beta = EntityId("work:beta-queue".into());
        let next = EntityId("work:q-1002".into());
        let typo = EntityId("work:q-1001x".into());
        let name = ["Marge"];

        assert!(
            screen_under(&next, &name, Some(&alpha), &filed).is_empty(),
            "a different number under the same parent is another entry"
        );
        assert!(
            !screen_under(&next, &name, Some(&beta), &filed).is_empty(),
            "a different parent is no series"
        );
        assert!(
            !screen_under(&next, &name, None, &filed).is_empty(),
            "a write naming no parent is no series either"
        );
        assert!(
            !screen_under(&typo, &name, Some(&alpha), &filed).is_empty(),
            "a typo-shaped neighbour is still screened"
        );

        // A new number does not excuse a typo in the letters: the series is the
        // same only when the letters are the same.
        let cards = vec![under(
            Some("work:alpha-queue"),
            "event:contract-queue-card-1001-on-homer",
            "Queue: card 1001 on homer",
        )];
        let sibling = EntityId("event:contract-queue-card-1002-on-homer".into());
        assert!(
            screen_under(
                &sibling,
                &["Queue: card 1002 on homer"],
                Some(&alpha),
                &cards
            )
            .is_empty(),
            "the next card of the series is another entry"
        );
        let misspelt = EntityId("event:contract-queue-card-1005-on-homr".into());
        assert!(
            !screen_under(
                &misspelt,
                &["Queue: card 1005 on homr"],
                Some(&alpha),
                &cards
            )
            .is_empty(),
            "a misspelt neighbour with a new number is still screened"
        );
    }

    #[test]
    fn numbered_siblings_fix_keeps_existing_creation_labels() {
        let parent = EntityId("topic:contract-card-queue".into());
        let existing = Entity {
            parent: Some(parent.clone()),
            ..entity("work:alpha-queue", "Card 2700", "fixture")
        };
        let asked = EntityId("work:beta-queue".into());
        let found = screen_creating(
            &asked,
            &["Card 2701"],
            Some(&parent),
            std::slice::from_ref(&existing),
        );
        assert!(found.is_empty(), "{found:?}");
        let same_name = screen_creating(
            &asked,
            &["Card 2700"],
            Some(&parent),
            std::slice::from_ref(&existing),
        );
        assert!(!same_name.is_empty(), "an exact name is still refused");
    }

    #[test]
    fn numbered_parts_before_a_suffix_pass_both_name_screens() {
        let parent = EntityId("topic:contract-checklist-series".into());
        let under = |id: &str, name: &str| Entity {
            parent: Some(parent.clone()),
            ..entity(id, name, "fixture")
        };
        let first = under("list:contract-deploy-9-checklist", "Deploy 9 checklist");
        let next = under("list:contract-deploy-9-3-checklist", "Next checklist");
        let name = ["Deploy 9.3 checklist"];
        let added = screen_creating(&next.id, &name, Some(&parent), std::slice::from_ref(&first));
        let relabelled = screen_labels(
            Some(EntityKind::LIST),
            &name,
            Some(&next.id),
            &[first, next.clone()],
        );
        assert!(
            added.is_empty() && relabelled.is_empty(),
            "add: {added:?}; relabel: {relabelled:?}"
        );
    }

    /// **A known short form still counts between numbered siblings.** The name
    /// channels that read likeness stay quiet between entries of one series, and
    /// the nickname table does not: "Bart" beside "Bartholomew" is one person
    /// filed twice whatever the handles' numbers say. Paired with the same names
    /// under another parent, which is screened as it always was, and
    /// with a sibling whose name shares nothing.
    #[test]
    fn a_short_form_still_counts_between_numbered_siblings() {
        let under = |parent: Option<&str>, id: &str, name: &str| Entity {
            parent: parent.map(|p| EntityId(p.into())),
            ..entity(id, name, "user-named")
        };
        let filed = vec![under(
            Some("work:alpha-queue"),
            "work:q-1001",
            "Bartholomew Simpson",
        )];
        let alpha = EntityId("work:alpha-queue".into());
        let beta = EntityId("work:beta-queue".into());
        let next = EntityId("work:q-1002".into());

        let blocked = screen_creating(&next, &["Bart Simpson"], Some(&alpha), &filed);
        assert_eq!(
            blocked.iter().map(|m| m.reason).collect::<Vec<_>>(),
            [MatchReason::Nickname],
            "a short form beside its full name is screened between numbered siblings"
        );
        assert!(
            !screen_creating(&next, &["Bart Simpson"], Some(&beta), &filed).is_empty(),
            "and under another parent, where the handles are no series, as before"
        );
        assert!(
            screen_creating(&next, &["Marge Bouvier"], Some(&alpha), &filed).is_empty(),
            "a sibling whose name shares nothing is another entry"
        );
    }

    #[test]
    fn dated_entries_under_one_parent_are_not_near_misses_of_each_other() {
        let under = |parent: Option<&str>, id: &str, name: &str| Entity {
            parent: parent.map(|p| EntityId(p.into())),
            ..entity(id, name, "user-named")
        };
        let filed = vec![under(
            Some("topic:widgets"),
            "event:gorge-stunt-show-2026-10-05",
            "Stunt show 2026-10-05",
        )];
        let widgets = EntityId("topic:widgets".into());
        let other = EntityId("topic:instance".into());
        let incoming = EntityId("event:gorge-stunt-show-2026-10-08".into());
        let name = ["Stunt show 2026-10-08"];

        assert!(
            screen_under(&incoming, &name, Some(&widgets), &filed).is_empty(),
            "a different day under the same parent is another entry"
        );
        let rehearsals = vec![under(
            Some("topic:widgets"),
            "event:contract-rehearsal-2026-10-05",
            "Rehearsal 2026-10-05",
        )];
        let again = EntityId("event:contract-rehearsal-2026-10-05-final".into());
        assert!(
            !screen_under(
                &again,
                &["Rehearsal 2026-10-05 final"],
                Some(&widgets),
                &rehearsals
            )
            .is_empty(),
            "a day already filed stays a near miss under the same parent"
        );
        assert!(
            !screen_under(&incoming, &name, Some(&other), &filed).is_empty(),
            "a different parent is no series, and the same near-miss stands"
        );
        assert!(
            !screen_under(&incoming, &name, None, &filed).is_empty(),
            "a write naming no parent is no series either"
        );
    }
    /// **What the guard answers, pinned before the distance was bounded.** Each
    /// line is one probe and everything the two screens answer for it, in order.
    /// The probes sit on both sides of the budget, differ in length by more and
    /// by less than it, and carry a multi-byte letter; the index gives entities
    /// aliases and names of several words. The expected lines were read off the
    /// unbounded comparison, so a faster comparison has to give the same lines.
    #[test]
    fn the_screens_answer_the_same_for_a_fixture_of_near_misses_and_non_misses() {
        let aliased = |id: &str, name: &str, aliases: &[&str]| Entity {
            aliases: aliases.iter().map(|a| a.to_string()).collect(),
            ..entity(id, name, "user-named")
        };
        let known = vec![
            aliased("person:alpha", "Alpha", &["Alfa", "Alpha The First"]),
            aliased("person:beta", "Beta", &[]),
            aliased("person:zenith", "Zenith", &["Zenith Prime"]),
            aliased("person:gama", "Gama", &["Gama Ray Burst"]),
            aliased("person:barney-gumbel", "Barney Gumbel", &["Barn"]),
            aliased("place:shelbyville", "Shelbyville", &[]),
            aliased("place:north-haverbook", "North Haverbook", &["Haverbook"]),
            aliased("place:daredevil-gorge", "Daredevil Gorge", &[]),
            aliased("project:atlas", "Atlas", &[]),
        ];
        let line = |matches: Vec<EntityMatch>| {
            matches
                .iter()
                .map(|m| format!("{}={:?}", m.handle, m.reason))
                .collect::<Vec<_>>()
                .join(" ")
        };
        let mut seen = Vec::new();
        for (handle, labels) in [
            ("person:alphaa", vec!["Alphaa"]),
            ("person:alpha-b", vec!["Alpha B"]),
            ("person:zenit", vec!["Zenit"]),
            ("person:zenit", vec!["Zénith"]),
            ("person:contract-zenith", vec!["Zenith Prime Two"]),
            ("person:contract-ghost", vec!["Gama Ray Burst Two"]),
            ("person:bet", vec!["Bet"]),
            ("person:barn", vec!["Barne"]),
            (
                "person:contract-ghost",
                vec!["Contract Ghost Of The Long Road"],
            ),
            (
                "person:contract-ghost",
                vec!["Alpha The Firs", "Contract Ghost"],
            ),
            ("place:shelbyvile", vec!["Shelbyvile"]),
            ("place:shelbyvlle", vec![]),
            ("place:north-haverbrook", vec!["North Haverbrook"]),
            ("place:capital-citty", vec!["Capital Citty"]),
            ("place:daredevil-gorge-2", vec!["Daredevil Gorge 2"]),
            ("place:contract-atlas", vec!["Atlas"]),
            ("person:contract-ghost", vec![]),
        ] {
            let id = EntityId(handle.into());
            seen.push(format!(
                "{handle} {labels:?} -> {}",
                line(screen_under(&id, &labels, None, &known))
            ));
        }
        for (kind, labels) in [
            (Some("person"), vec!["Alfaa"]),
            (Some("person"), vec!["Zénith"]),
            (Some("person"), vec!["Zenith Prime Too", "Beta"]),
            (Some("person"), vec!["Gama Ray Burst Tw"]),
            (Some("person"), vec!["Gama Ray Bur"]),
            (Some("person"), vec!["Gama Ray Bu"]),
            (Some("place"), vec!["North Haverbrook", "Shelbyvile"]),
            (Some("place"), vec!["Alpha"]),
            (Some("project"), vec!["Atlas", "Atlus"]),
            (None, vec!["Atlas"]),
        ] {
            let of_kind = kind.map(|k| {
                EntityId(format!("{k}:x"))
                    .kind()
                    .expect("test kinds are well-formed")
            });
            seen.push(format!(
                "{kind:?} {labels:?} -> {}",
                line(screen_labels(of_kind, &labels, None, &known))
            ));
        }
        let expected: Vec<&str> = vec![
            "person:alphaa [\"Alphaa\"] -> person:alpha=NearSlug",
            "person:alpha-b [\"Alpha B\"] -> person:alpha=NearSlug",
            "person:zenit [\"Zenit\"] -> person:zenith=NearSlug",
            "person:zenit [\"Zénith\"] -> person:zenith=NearSlug",
            "person:contract-zenith [\"Zenith Prime Two\"] -> person:zenith=Contains",
            "person:contract-ghost [\"Gama Ray Burst Two\"] -> ",
            "person:bet [\"Bet\"] -> person:beta=NearSlug",
            "person:barn [\"Barne\"] -> person:barney-gumbel=SameName",
            "person:contract-ghost [\"Contract Ghost Of The Long Road\"] -> ",
            "person:contract-ghost [\"Alpha The Firs\", \"Contract Ghost\"] -> person:alpha=NearName",
            "place:shelbyvile [\"Shelbyvile\"] -> place:shelbyville=NearSlug",
            "place:shelbyvlle [] -> place:shelbyville=NearSlug",
            "place:north-haverbrook [\"North Haverbrook\"] -> place:north-haverbook=NearSlug",
            "place:capital-citty [\"Capital Citty\"] -> ",
            "place:daredevil-gorge-2 [\"Daredevil Gorge 2\"] -> place:daredevil-gorge=NearSlug",
            "place:contract-atlas [\"Atlas\"] -> project:atlas=SameNameOtherKind",
            "person:contract-ghost [] -> ",
            "Some(\"person\") [\"Alfaa\"] -> person:alpha=NearName",
            "Some(\"person\") [\"Zénith\"] -> person:zenith=NearName",
            "Some(\"person\") [\"Zenith Prime Too\", \"Beta\"] -> person:beta=SameName",
            "Some(\"person\") [\"Gama Ray Burst Tw\"] -> ",
            "Some(\"person\") [\"Gama Ray Bur\"] -> person:gama=NearName",
            "Some(\"person\") [\"Gama Ray Bu\"] -> ",
            "Some(\"place\") [\"North Haverbrook\", \"Shelbyvile\"] -> place:north-haverbook=NearName place:shelbyville=NearName",
            "Some(\"place\") [\"Alpha\"] -> person:alpha=SameNameOtherKind",
            "Some(\"project\") [\"Atlas\", \"Atlus\"] -> project:atlas=SameName",
            "None [\"Atlas\"] -> project:atlas=SameNameOtherKind",
        ];
        assert_eq!(seen, expected);
    }

    /// Every string over a small alphabet up to four characters, with a
    /// multi-byte letter among them, against every other: the bounded distance
    /// is the unbounded one when it is inside the bound and `None` when it is not.
    #[test]
    fn the_bounded_distance_is_the_unbounded_one_inside_the_bound_and_none_outside() {
        let mut strings = vec![String::new()];
        let mut last = strings.clone();
        for _ in 0..4 {
            last = last
                .iter()
                .flat_map(|s| ['a', 'b', 'é'].map(|c| format!("{s}{c}")))
                .collect();
            strings.extend(last.clone());
        }
        for a in &strings {
            for b in &strings {
                let exact = edit_distance(a, b);
                for max in 0..=5 {
                    assert_eq!(
                        edit_distance_within(a, b, max),
                        (exact <= max).then_some(exact),
                        "{a:?} against {b:?} within {max}"
                    );
                }
            }
        }
    }

    /// **The bound is what keeps a long pair cheap**, and the answer is the same
    /// with or without it, so only the time can say. Each pair is long enough
    /// that the full comparison takes tens of seconds even in a release build,
    /// and the bounded one takes milliseconds, so the budget has headroom on
    /// both sides. The first pair is stopped by the length check alone (the
    /// rows of equal letters never rise), the second by the rows alone (the
    /// lengths agree).
    #[test]
    fn a_long_pair_beyond_the_bound_is_answered_without_the_full_comparison() {
        let budget = std::time::Duration::from_secs(2);
        let long = |c: char, n: usize| c.to_string().repeat(n);
        for (name, a, b) in [
            ("lengths", long('a', 30_000), long('a', 30_010)),
            ("rows", long('a', 30_000), long('b', 30_000)),
        ] {
            let started = std::time::Instant::now();
            assert_eq!(edit_distance_within(&a, &b, NEAR), None, "{name}");
            assert!(
                started.elapsed() < budget,
                "{name}: the bound did not cut the comparison short"
            );
        }
    }

    /// An entity is never compared with itself when it takes a new label: a
    /// spelling one letter off its own name is no collision, while the same
    /// spelling on another entity is.
    #[test]
    fn a_relabel_is_not_screened_against_the_entity_being_relabelled() {
        let mut known = index();
        known.push(entity("person:gama", "Gama", "user-named"));
        let alpha = EntityId("person:alpha".into());
        let gama = EntityId("person:gama".into());
        assert_eq!(
            decide_relabel(&alpha, &["Alpha", "Alphaa"], &["Alpha"], &known, None, None),
            Decision::Proceed,
            "a near spelling of its own name"
        );
        assert!(
            matches!(
                decide_relabel(&gama, &["Gama", "Alphaa"], &["Gama"], &known, None, None),
                Decision::Block(found) if found.iter().any(|m| m.handle == alpha)
            ),
            "the same spelling is a near miss of the other entity"
        );
    }
}
