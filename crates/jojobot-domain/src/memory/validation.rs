//! The shape checks of a handle a write names.

use super::*;

/// **The shape half of [`validate_subject`]**, which needs no loaded kinds: the
/// slug grammar and the length. A configuration checked before the kinds load
/// asks this, so it holds a handle to the same grammar a write does.
pub fn validate_shape(subject: &EntityId) -> Result<(), MemoryError> {
    let s = subject.as_str();
    let shaped = s.len() <= 128 && slug_shaped(subject.slug());
    if !shaped {
        return Err(MemoryError::InvalidSubject(format!(
            "'{s}' is no handle: a handle is kind:slug, slug [a-z0-9-]+, at most 128 characters"
        )));
    }
    Ok(())
}

/// **Whether a spelling is a handle in form**: the slug grammar and a kind token
/// that parsing accepts, with no store asked whether that kind is declared. A
/// caller with no store to ask (a wire parse, a walk up a chart) takes this; the
/// store judges the kind where the handle is admitted or read.
pub fn validate_form(subject: &EntityId) -> Result<(), MemoryError> {
    validate_shape(subject)?;
    kinds::KindToken::parse(subject.kind_token())
        .map_err(|why| MemoryError::InvalidSubject(format!("'{subject}' is no handle: {why}")))?;
    Ok(())
}

/// **A handle a new thing may be given**: the plain grammar, with no slash. A
/// `<collection>/<N>` handle names a member that already holds a number; a
/// thing made or renamed to one would be found before the member (a direct
/// match wins), so nothing may be given one.
pub fn validate_new_handle(id: &EntityId) -> Result<(), MemoryError> {
    if id.slug().contains('/') {
        return Err(MemoryError::InvalidEntity(format!(
            "'{id}' cannot be made: a slash and a number is how a member of a numbered \
             collection is read, not a handle to give a thing. Use letters, digits and hyphens"
        )));
    }
    Ok(())
}

/// Validate an entity id before it is written anywhere. Ids are **structured**
/// (`kind:slug`, slug `[a-z0-9-]+`), never free text — so an adversarial
/// subject can neither forge markdown nor invent a kind. This is the primary
/// defence; escaping-on-write is the belt-and-suspenders.
///
/// **The refusal says which thing is wrong**, and the kind half of that has two
/// answers rather than one. A process that loaded no kinds refuses `bot:gamma`
/// exactly as it refuses a typo, and a caller told "unknown kind" about the
/// most ordinary handle in the system has no way forward from it (rule 68).
/// **The kind is asked of one store's own set**, never of the process: parsing is
/// decoding, and whether a kind is declared is the store's answer. The refusal says
/// which thing is wrong, in two answers.
pub fn validate_subject_in(kinds: &kinds::KindSet, subject: &EntityId) -> Result<(), MemoryError> {
    validate_shape(subject)?;
    kind_refusal(subject, kinds.standing(subject.kind_token()))
}

/// **A kind is declared under a name that parsing accepts, spelled as parsing
/// spells it**, so a store never holds a kind no handle can wear. Parsing trims,
/// and a store keeps the token it is handed, so a padded name is refused instead
/// of kept as a spelling no handle carries. One check for both, through
/// [`kinds::KindToken`].
pub fn validate_kind_declaration(token: &str) -> Result<(), MemoryError> {
    let parsed = kinds::KindToken::parse(token)
        .map_err(|why| MemoryError::InvalidType(format!("'{token}': {why}")))?;
    if parsed.as_str() != token {
        return Err(MemoryError::InvalidType(format!(
            "'{token}': a kind's name carries no padding; declare '{}'",
            parsed.as_str()
        )));
    }
    Ok(())
}

/// **The two failures have two repairs, so they are two errors.** A caller can
/// spell a kind differently; nobody can spell their way out of a store that
/// declares nothing.
pub(super) fn kind_refusal(
    subject: &EntityId,
    standing: Result<(), kinds::NotAKind>,
) -> Result<(), MemoryError> {
    match standing {
        Ok(()) => Ok(()),
        Err(kinds::NotAKind::SetNeverLoaded) => Err(MemoryError::KindsNeverLoaded {
            attempted: Some(subject.as_str().to_string()),
        }),
        Err(why) => Err(MemoryError::InvalidSubject(format!(
            "'{}': {why}",
            subject.as_str()
        ))),
    }
}

/// Validate a value destined for a **frontmatter line** (`name`, `source`).
/// A frontmatter field is one line inside a fenced block, so a newline would
/// forge a field and a backtick could close the fence. Rejected outright rather
/// than escaped: unlike a fact's content, these are short labels, and silently
/// mangling a name is worse than refusing it.
pub fn validate_field(label: &str, value: &str) -> Result<(), MemoryError> {
    let v = value.trim();
    if v.is_empty() {
        return Err(MemoryError::InvalidEntity(format!("{label} is empty")));
    }
    if v.chars().count() > 200 {
        return Err(MemoryError::InvalidEntity(format!(
            "{label} may be 200 characters and this one is {}",
            v.chars().count()
        )));
    }
    if v.chars().any(|c| c == '`' || c.is_control()) {
        return Err(MemoryError::InvalidEntity(format!(
            "{label} must be one plain line (no newline, no backtick)"
        )));
    }
    Ok(())
}

/// Validate an alias set. Each alias is a frontmatter label like `name` — one
/// plain line, non-empty, no backtick — with one rule of its own: **no comma**.
/// The block carries the whole set on a single comma-separated line, so an alias
/// containing a comma would come back as two aliases, neither of them what
/// anyone wrote.
pub fn validate_aliases(aliases: &[String]) -> Result<(), MemoryError> {
    for alias in aliases {
        validate_field("alias", alias)?;
        if alias.contains(',') {
            return Err(MemoryError::InvalidEntity(format!(
                "alias '{alias}' contains a comma, which separates aliases"
            )));
        }
    }
    Ok(())
}

/// Validate the optional `crm` link — a cross-link to this entity in the task
/// layer, in whatever form that layer addresses things.
///
/// **The grammar belongs to the task layer, not to jojobot.** One system
/// addresses a task `card:874` and another `ENG-421`, and a validator that
/// accepted one shape refused every other layer the link outright, leaving the
/// entity no way to record it. So the screening is only what the frontmatter
/// line needs: one plain token, non-empty, no backtick — the same
/// [`validate_field`] rules every other label takes — with **no whitespace and
/// no comma**, so the reference cannot split into two on the way back out.
pub fn validate_crm(crm: &str) -> Result<(), MemoryError> {
    validate_field("crm", crm)?;
    if crm.trim().chars().any(|c| c.is_whitespace() || c == ',') {
        return Err(MemoryError::InvalidEntity(format!(
            "crm must be one reference with no space and no comma, got '{crm}'"
        )));
    }
    Ok(())
}

/// The line that opens a document's machine-readable fact table.
///
/// **jojobot's document schema is jojobot's, not a store's.** A store decides
/// how a document is fetched and saved; the shape *inside* it — a metadata
/// block, a prose half, a fact table under this header — is this domain's, and
/// it has been all along: a fact's content is one line here because a table
/// cell is, and a field carries no backtick because it sits inside a fenced
/// block. Naming the header here makes that ownership explicit, and it is what
/// lets [`validate_prose`] bind every adapter equally instead of one of them
/// keeping a private copy the others could not enforce.
pub const FACTS_HEADER: &str = "### ⚙ facts";

/// Validate everything an entity write carries: the handle's grammar, its
/// required labels, and the `crm` and `parent` pointers if present.
/// Both adapters call this, so neither can accept a record the other would
/// refuse.
///
/// A `parent` is an entity handle, so it is held to the handle grammar — the
/// same defence [`validate_subject`] gives every other id that reaches the
/// store. Whether that handle *resolves*, and whether it is this entity's own,
/// are the guard's questions ([`guard::decide_parent`]), not this one's: those
/// come back blocked-with-candidates, and this comes back malformed.
pub fn validate_entity(
    kinds: &kinds::KindSet,
    id: &EntityId,
    name: &str,
    aliases: &[String],
    source: &str,
    crm: Option<&str>,
    parent: Option<&EntityId>,
) -> Result<(), MemoryError> {
    validate_write_subject_in(kinds, id)?;
    validate_new_handle(id)?;
    validate_field("name", name)?;
    validate_aliases(aliases)?;
    validate_field("source", source)?;
    if let Some(crm) = crm {
        validate_crm(crm)?;
    }
    if let Some(parent) = parent {
        validate_subject_in(kinds, parent)?;
    }
    // **A rhythm names whose job it is, or it is not written.** The parent is
    // the answer: a maintenance loop sits under the thing maintained, a review
    // loop under the bot that has to carry it through. A rhythm under nothing
    // would surface at a boot with no way to say what it is a loop ON, so the
    // absent parent is a modelling failure rather than a shape to store and
    // repair later.
    if id.kind() == Some(EntityKind::RHYTHM) && parent.is_none() {
        return Err(MemoryError::InvalidEntity(format!(
            "'{id}' is a rhythm and names no parent. A rhythm is a loop ON something, and the \
             parent says whose job it is — the thing maintained, or the bot that carries the \
             review. Send this again with parent set to the handle it is a loop on"
        )));
    }
    // **A promise names whose job it is to keep, or it is not written** — the
    // same rule, for the same reason: a promise under nobody would surface in
    // what is owed with no way to say who owes it.
    if id.kind() == Some(EntityKind::PROMISE) && parent.is_none() {
        return Err(MemoryError::InvalidEntity(format!(
            "'{id}' is a promise and names no parent. The parent says whose job it is to keep \
             it — the person or the bot who owes it. Send this again with parent set to that \
             handle"
        )));
    }
    Ok(())
}

/// **A subject a WRITE may name.** Every check [`validate_subject`] makes, and
/// one more: a session is not written through the memory verbs.
///
/// ⚠️ **Separate from the read check on purpose.** A session is readable — that
/// is the whole point of giving it a handle — so the reads that validate a
/// subject must keep accepting one. Only the writes refuse.
///
/// **Selectable must not mean writable.** A session's life is a state machine
/// the session verbs hold: bound to its bot, wrapped once and never reopened,
/// and only an abandoned run walks back. A memory write onto its handle would
/// step past all three, and no read has any reason to.
/// **A subject a READ names**: the handle's grammar, and a kind this process has seen
/// declared. A stored thing whose kind is no longer declared still reads (rule 677: a
/// record's meaning is fixed when it is written), so a read decodes and never asks the
/// store's declarations; only a write does ([`validate_subject_in`]).
pub fn validate_read_subject(subject: &EntityId) -> Result<(), MemoryError> {
    validate_shape(subject)?;
    kind_refusal(subject, kinds::parse(subject.kind_token()).map(drop))
}

/// **A case's subject check, over the kinds this build ships.** A store asks its own
/// kinds through [`validate_subject_in`]; a case with no store asks the shipped ones.
#[cfg(test)]
pub(crate) fn validate_subject(subject: &EntityId) -> Result<(), MemoryError> {
    validate_subject_in(&kinds::KindSet::shipped(), subject)
}

/// [`validate_subject`], for a write.
#[cfg(test)]
pub(crate) fn validate_write_subject(subject: &EntityId) -> Result<(), MemoryError> {
    validate_write_subject_in(&kinds::KindSet::shipped(), subject)
}

/// **A subject a WRITE may name.** Every check [`validate_subject_in`] makes, and one
/// more: a session is not written through the memory verbs.
pub fn validate_write_subject_in(
    kinds: &kinds::KindSet,
    subject: &EntityId,
) -> Result<(), MemoryError> {
    validate_subject_in(kinds, subject)?;
    refuse_unwritable(subject)
}

pub(super) fn refuse_unwritable(subject: &EntityId) -> Result<(), MemoryError> {
    if subject.kind() == Some(EntityKind::SESSION) {
        return Err(MemoryError::InvalidSubject(format!(
            "'{subject}' is a session, and a session is not written through the memory verbs. \
             Its chronology is appended with journal, corrected with amend_journal, and closed \
             with wrap_session. Read it here; change it there"
        )));
    }
    // **A week of usage is computed from the history of runs when it is read and
    // held nowhere**, so there is nothing to write to and nothing to create.
    if subject.kind() == Some(EntityKind::USAGE) {
        return Err(MemoryError::WeekOfUsageWritten(subject.clone()));
    }
    Ok(())
}

/// A line break, either byte. A bare `\r` is refused as hard as `\n`: while the
/// store preserves the byte nothing breaks, but a store that normalizes line
/// endings (`\r` → `\n`, which markdown pipelines routinely do) splits the row —
/// and the split ends the table's contiguous run of `|` lines, so **every fact
/// below it is unread too**, not just the one carrying the CR.
pub(super) fn breaks_the_row(value: &str) -> bool {
    value.contains('\n') || value.contains('\r')
}

/// A fact's content must be one non-empty line — a table cell is one line, and
/// an empty claim is not a claim.
/// The key that marks a record as a retraction, holding the ADDRESS it takes
/// back — not a handle, so it is deliberately not a walkable link: the target
/// is a row, and rows are reached by address.
pub const RETRACTS: &str = "retracts";

/// The key that marks a record as the account of a merge, holding the HANDLE
/// that was merged away.
///
/// A handle rather than an address, unlike [`RETRACTS`]: a merge happens to a
/// thing, where a retraction happens to a row.
///
/// ⚠️ **The word is deliberately not "fold".** In this codebase a thing's
/// fields are every write on it, FOLDED — one word already has that meaning,
/// and giving it a second one here would make both unreadable.
pub const MERGED_FROM: &str = "merged_from";

/// **How long a field key may be**, in characters.
///
/// **The domain says the number and the store holds what the domain admits.**
/// The column carrying a key is 191 characters wide and sits inside a primary
/// key, where widening is bounded by the index rather than by preference — so
/// the answer here is a limit under the column, not a wider column.
///
/// **128 is the number the other half of that key already gets.** A write is
/// addressed by the thing and the key together, and an entity id is bounded at
/// 128 by [`validate_subject`]. One rule for both halves beats two numbers
/// nobody can derive from each other, and it leaves 63 characters of headroom
/// under the column, so a key that passes here cannot reach the wall even if a
/// store lengthens it on the way in.
///
/// It refuses no real key: a key is a name a caller invents for one property,
/// and the longest this software ships is under twenty characters.
pub const MAX_KEY_CHARS: usize = 128;

/// **Keys only engine accounts may carry.** Neither a copied merge marker nor
/// a caller's retraction marker may acquire the authority of an engine account.
pub fn reserved_key(key: &str) -> bool {
    matches!(key.trim(), RETRACTS | MERGED_FROM)
}

/// **Read metadata a public write drops before validation**, with a receipt.
/// Internal accounts still carry their reserved markers and bookkeeping keys.
pub fn copied_read_key(kind: Option<EntityKind>, key: &str) -> bool {
    reserved_key(key)
        || review::SERVER_WRITTEN_KEYS.contains(&key.trim())
        || (entries::places_its_records(kind) && entries::is_minted_key(key))
}

/// **Where a machine-read claim was read**, and it is required on one.
///
/// The system that was read — an app, a service, a statement. It is a field on
/// the claim rather than an edge because a claim carries ONE edge, and spending
/// it here would forbid the claim from also saying where it happened or who it
/// is about.
pub const READ_FROM: &str = "read_from";

/// **What was read there**, when the reader has a handle for it: a reference,
/// an id, a line. Optional — the system is what a later reader needs to go
/// back to, and refusing a claim for want of an identifier would push an agent
/// to file it as a guess, which is the answer this provenance exists to stop.
pub const READ_REF: &str = "read_ref";

/// **Why a claim was archived**, when the archive said. It rides on the archived
/// record's own fields and never reaches the thing, and it leaves the claim's
/// details as they were.
pub const ARCHIVE_REASON: &str = "archive_reason";

/// **A claim read out of a system of record has to say which one.**
///
/// *Who confirmed it and on what* is the question the third provenance exists
/// to answer, and a token without an attribution answers only half of it —
/// while reading back as settled. **So the check is on the source, never on
/// the standing** (rule 68): the way forward is the same call naming where it
/// was read, or the same call as an ordinary derivation.
pub fn validate_provenance_source(
    provenance: Provenance,
    fields: &BTreeMap<String, String>,
) -> Result<(), MemoryError> {
    if provenance != Provenance::Observation {
        return Ok(());
    }
    let named = fields
        .get(READ_FROM)
        .is_some_and(|value| !value.trim().is_empty());
    if named {
        return Ok(());
    }
    Err(MemoryError::UnsourcedObservation)
}

/// **A record's fields may not use the key jojobot writes itself, and a key
/// has a length.**
///
/// Checked on the write path in the domain, so both adapters answer for it — a
/// rule enforced in one store and not the other is a rule that holds until
/// somebody switches stores.
pub fn validate_fields(fields: &BTreeMap<String, String>) -> Result<(), MemoryError> {
    if let Some(key) = fields.keys().find(|k| reserved_key(k)) {
        return Err(MemoryError::InvalidFact(format!(
            "a record's fields cannot use '{key}' as a key: jojobot writes that key itself, on \
             the record it writes when something is taken back, and it names the record that was \
             taken back. Rename the key — anything else is yours to choose."
        )));
    }
    // **The mark is jojobot's.** An item that starts with it reads back as the id
    // of whatever wears that badge, so a caller's value that did would draw a link
    // the existence guard never asked about.
    if let Some((key, _)) = fields.iter().find(|(_, value)| {
        value
            .split(',')
            .any(|item| item.trim().starts_with(mention::MARK))
    }) {
        return Err(MemoryError::InvalidFact(format!(
            "a value under '{key}' starts with '{}', which is how jojobot stores a link to a \
             thing, and only jojobot writes it. Write the handle (kind:slug) to link a thing, \
             or leave the '{}' off.",
            mention::MARK,
            mention::MARK,
        )));
    }
    // **A ceiling is a whole number, or it is not written.** A value a ceiling
    // key cannot hold leaves the container at its default with nothing to say so.
    for (key, value) in fields {
        if let Some(refusal) = capacity::ceiling_value_refusal(key, value) {
            return Err(refusal);
        }
    }
    if let Some(key) = fields.keys().find(|k| k.chars().count() > MAX_KEY_CHARS) {
        return Err(MemoryError::InvalidFact(format!(
            "a field key may be {MAX_KEY_CHARS} characters and '{}…' is {}. A key names one \
             property of a thing, so shorten the name — what it HOLDS has no such limit, and a \
             key that is carrying a sentence probably wants to be a value.",
            key.chars().take(24).collect::<String>(),
            key.chars().count(),
        )));
    }
    Ok(())
}

/// **A mark that stands for nothing is refused, not stored** — see
/// [`FactPatch::stands_for`].
///
/// `Some(&[])` is a state that pair has no honest reading for: not "leave
/// alone" (that is `None`), not "take it off" (that is
/// [`FactPatch::clear_stands_for`]). A build that stored it anyway would let
/// a session interrupted right after starting a mark, before naming anyone
/// in it, read back as a mark standing for nothing — indistinguishable from
/// a real, deliberate empty fold, which does not exist. Refusing it is what
/// makes every mark that IS stored a real one.
///
/// **Nor may a mark name the same address twice** — the count of names would
/// overstate the count of distinct sources, which is the one thing a mark's
/// count must never do.
///
/// **Self-reference is checked separately, by the adapter, not here.** This
/// runs on the addresses exactly as the patch named them — the caller's own
/// spelling, not yet resolved to a storage key — and the record being
/// edited is not visible from a pure function over the patch alone. A store
/// checks self-reference itself, once both sides are resolved to the same
/// key space; comparing an unresolved name against a resolved one here would
/// silently pass a self-reference through whenever a badge is in play.
pub fn validate_stands_for(stands_for: &[FactAddress]) -> Result<(), MemoryError> {
    if stands_for.is_empty() {
        return Err(MemoryError::InvalidFact(
            "a mark cannot stand for an empty set. To take the mark off, clear it — setting it \
             to nothing is not the same edit."
                .to_string(),
        ));
    }
    let mut named = std::collections::BTreeSet::new();
    if let Some(twice) = stands_for
        .iter()
        .find(|address| !named.insert(address.to_string()))
    {
        return Err(MemoryError::InvalidFact(format!(
            "{twice} is named more than once in the same mark. The count is the number of \
             distinct sources, so a repeat would overstate it."
        )));
    }
    Ok(())
}

/// **One layer in the other order**: a record that another active shape names
/// as a source cannot itself be marked as standing for others, or a shape would
/// stand on a shape and the pile's bottom would be out of reach of a read one
/// layer deep.
///
/// `holders` are the active records that name `marked` as a source, as the
/// caller reads their addresses; the stores find them, each in its own way, and
/// this one function judges them (rule 498). The refusal names the first and
/// two routes that open: mark the pile from the top, or take the holder's mark
/// off first.
pub fn refuses_marking_a_source(
    marked: &FactAddress,
    holders: &[FactAddress],
) -> Option<MemoryError> {
    let holder = holders.first()?;
    Some(MemoryError::InvalidFact(format!(
        "{marked} is a source of {holder}, so it cannot be marked as standing for others: a \
         shape may only name sources that are not themselves shapes. Mark the pile from the \
         top instead (update_fact on {holder} with `stands_for` naming every source, new ones \
         too), or take the mark off {holder} first (update_fact on it with \
         `clear_stands_for`)"
    )))
}

/// **Nor may an edit take that key back off.**
///
/// The set path is screened so the marker cannot be forged; the clear path is
/// the same key on the same rail, and unscreened it defeats the same rule from
/// the other side. Removing it makes [`Fact::is_retraction`] answer false, so
/// the account becomes retractable — the reversal one-way exists to forbid —
/// and the only machine-readable link from the marked row to the record saying
/// why is gone.
///
/// **It refuses the one move, never the record.** A retraction account is an
/// ordinary record in every other respect, and every key on it but this one is
/// still the caller's to set and clear: a screen that locked the record would
/// break the floor rule's promise that a record can always be repaired.
pub fn validate_cleared_fields(cleared: &[String]) -> Result<(), MemoryError> {
    if let Some(key) = cleared.iter().find(|k| reserved_key(k)) {
        return Err(MemoryError::InvalidFact(format!(
            "a record's fields cannot clear '{key}': jojobot writes that key itself, on the \
             record it writes when something is taken back, and taking it off would leave a \
             retraction that no longer reads as one. If the retraction was a mistake, capture \
             what is so now as a new record — every other key on it is yours to clear."
        )));
    }
    Ok(())
}

/// **The checks a new claim faces before any store is asked.** Shared by the
/// store's capture, by the creation that writes its own first claim, and by the
/// check of a batch's items, so an item is refused for the same reasons a single
/// claim is.
///
/// The kinds of the claim's subject and of its edge's object are asked of one
/// store's own set.
pub fn validate_new_fact_in(kinds: &kinds::KindSet, fact: &NewFact) -> Result<(), MemoryError> {
    validate_new_fact_with(fact, kinds)
}

pub(super) fn validate_new_fact_with(
    fact: &NewFact,
    kinds: &kinds::KindSet,
) -> Result<(), MemoryError> {
    let subject_check = |subject: &EntityId| validate_write_subject_in(kinds, subject);
    if !fact.also_written.is_empty() {
        return Err(MemoryError::InvalidFact(
            "records written in the same act belong to the creation of a thing; no other \
             write takes them"
                .into(),
        ));
    }
    subject_check(&fact.subject)?;
    validate_content(&fact.content)?;
    if let Some(edge) = &fact.edge {
        validate_edge_in(kinds, edge)?;
    }
    validate_happened_span(fact.happened_at, fact.happened_through)?;
    validate_fields(&fact.fields)?;
    validate_provenance_source(fact.provenance, &fact.fields)?;
    Ok(())
}

pub fn validate_content(content: &str) -> Result<(), MemoryError> {
    if content.trim().is_empty() {
        return Err(MemoryError::InvalidFact("content is empty".into()));
    }
    if breaks_the_row(content) {
        return Err(MemoryError::InvalidFact(
            "content spans multiple lines; a claim is one line, and the rest goes in details, \
             which capture and update_fact take with paragraph breaks"
                .into(),
        ));
    }
    Ok(())
}

/// **An end with no start names a span nobody can read** — the same rule
/// [`types::ValueType::DateRange`] enforces for a caller-declared key,
/// applied to the two struct fields a NAMED date field holds instead of one
/// slashed string. Called against the state a write would RESULT in, never
/// against a patch's own arguments alone: a patch naming only the end is
/// valid when a start already stands on the record it edits.
pub fn validate_happened_span(
    happened_at: Option<Date>,
    happened_through: Option<Date>,
) -> Result<(), MemoryError> {
    if happened_through.is_some() && happened_at.is_none() {
        return Err(MemoryError::InvalidFact(
            "happened_through names an end with no start: send happened_at too, or leave \
             happened_through off until it does"
                .into(),
        ));
    }
    Ok(())
}
