//! The data a write carries and the claims it makes: new entities and facts, their patches, and the two interpreters that apply a patch.

use super::*;

/// An entity about to be created. `override_token` is the token the write
/// guard's own refusal minted, handed back — the caller's evidence that it read
/// what it is overriding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewEntity {
    /// The handle to create.
    pub id: EntityId,
    /// Display name.
    pub name: String,
    /// The other names it answers to; empty is the ordinary case.
    pub aliases: Vec<String>,
    /// Where it came from — required, and never invented by jojobot.
    pub source: String,
    /// Optional cross-link to this entity in the task layer.
    pub crm: Option<String>,
    /// **The session making this write** — the `sid` of the run that sent it,
    /// when it came in on one. A store records it with the version this write
    /// leaves. Nothing else reads it; a write no session made leaves it empty.
    pub session: Option<String>,
    /// The entity to create this one **under**, if it is not a root. Screened
    /// by [`guard::decide_parent`]: the parent must already exist, and nothing
    /// may be its own parent.
    ///
    /// **Set here and nowhere else.** There is deliberately no `parent` on
    /// [`EntityPatch`]: reparenting would have to move the child's page in the
    /// store as well as rewrite its frontmatter, and that is a decision this
    /// milestone does not make. Because parentage is fixed at creation, a cycle
    /// deeper than self-parenting is unreachable — a fresh entity has no
    /// children to be caught below.
    pub parent: Option<EntityId>,
    /// Boot tier.
    pub boot: Boot,
    /// The token a previous call's refusal minted, handed back after the caller
    /// read the candidates and judged them a different entity. It lifts only
    /// the refusal that minted it, and never an exact handle collision.
    pub override_token: Option<String>,
    /// **Why the caller insists**, sent beside `override_token`. A refusal that
    /// rests on the name alone is lifted only when this is present
    /// ([`guard::MatchReason::needs_a_reason`]); the reason is kept on the new
    /// thing's first claim by the caller that wrote it.
    pub override_reason: Option<String>,
}

impl NewEntity {
    /// An entity with the two fields that are always required, defaults
    /// elsewhere — the common shape.
    pub fn new(id: EntityId, name: impl Into<String>, source: impl Into<String>) -> Self {
        NewEntity {
            id,
            name: name.into(),
            aliases: Vec::new(),
            source: source.into(),
            crm: None,
            session: None,
            parent: None,
            boot: Boot::default(),
            override_token: None,
            override_reason: None,
        }
    }

    /// Every name this write claims — the same set [`Entity::labels`] reads off
    /// a stored one, so the guard screens the incoming record exactly as it
    /// screens the ones already there.
    pub fn labels(&self) -> Vec<&str> {
        std::iter::once(self.name.as_str())
            .chain(self.aliases.iter().map(String::as_str))
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect()
    }
}

/// A metadata edit to an existing entity. **The handle is not in here**: a
/// rename changes identity and is screened like a creation, a separate gated
/// operation rather than a field edit — and it rewrites no pointer, since
/// every one of them already holds the permanent id rather than the name
/// (rule 268). A `None` field is left alone.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EntityPatch {
    /// New display name. Screened by the write guard exactly as a creation is —
    /// otherwise the guard is trivially side-steppable: create under a
    /// throwaway name, then rename onto the collision.
    pub name: Option<String>,
    /// The whole alias set, replaced. `None` leaves it alone; `Some(vec![])`
    /// clears it — "it has none" is a thing a caller must be able to say, and a
    /// field that only ever grows is one nobody can correct.
    pub aliases: Option<Vec<String>>,
    /// New source.
    pub source: Option<String>,
    /// New cross-link to this entity in the task layer.
    pub crm: Option<String>,
    /// **The session making this edit**, recorded with the version it leaves.
    /// See [`NewEntity::session`].
    pub session: Option<String>,
    /// The token the relabel refusal minted, handed back after the caller read
    /// the candidates and judged them different. Same mechanism, and the same
    /// type, as [`NewEntity::override_token`].
    pub override_token: Option<String>,
    /// Why the caller insists, as [`NewEntity::override_reason`].
    pub override_reason: Option<String>,
}

impl EntityPatch {
    /// **Whether the edit changes a label of the thing** (its name, aliases, source
    /// or crm link). The session and the override words ride along on an edit that
    /// changes none, as they do on an edit that only writes settings.
    pub fn edits_a_label(&self) -> bool {
        self.name.is_some() || self.aliases.is_some() || self.source.is_some() || self.crm.is_some()
    }
}

/// An in-place edit to one addressed fact. A `None` field is left alone; this is
/// fix-the-source, so the row is rewritten rather than appended beside.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FactPatch {
    /// New crisp claim.
    pub content: Option<String>,
    /// New nuance / why / merge notes.
    pub details: Option<String>,
    /// **A find and replace over the text a reader is served**, made instead of
    /// sending that text back whole. The mention step of the write handle is the one place
    /// that holds both spellings of a mention, so it applies this edit to the
    /// stored text and no other layer does: it clears the field before the
    /// patch is decided. It cannot be sent beside the text it
    /// changes.
    pub text_edit: Option<text_edit::TextEdit>,
    /// New lifecycle state. A refutation is **not** one of these: rewrite
    /// `content` to state the negative truth instead (see [`FactStatus`]).
    pub status: Option<FactStatus>,
    /// **A new day the claim was made on** — see [`Fact::recorded_at`]. `None`
    /// leaves the record's existing day untouched, exactly as every other field
    /// this patch does not name; a record rewritten with no day given keeps the
    /// day of the claim it replaces, on purpose. The day an operator corrected
    /// a claim is the fact a later reader most wants, and it is not always the
    /// day the call is made — the same reason [`Memory::retract`] carries a
    /// date of its own.
    pub recorded_at: Option<Date>,
    /// **The day the thing happened**, when an edit names one. `None` leaves
    /// whatever the record already says, exactly as every unnamed field does —
    /// so learning WHEN something happened after the fact is an ordinary edit.
    pub happened_at: Option<Date>,
    /// **Take the happened-on day off**, leaving a claim that says nothing
    /// about when the thing happened.
    ///
    /// Its own flag rather than an absent [`FactPatch::happened_at`], for the
    /// reason [`FactPatch::clear_edge`] is one: absent means the patch does not
    /// mention it. **And it is the repair for the failure this column exists to
    /// end** — a day somebody approximated is taken off rather than replaced
    /// with another guess.
    pub clear_happened_at: bool,
    /// **The far end of the span, when an edit names one** — see
    /// [`ClaimAttributes::happened_through`]. `None` leaves whatever the record already
    /// says, exactly as [`FactPatch::happened_at`] does.
    pub happened_through: Option<Date>,
    /// **Take the far end off**, leaving a single-day claim (or an
    /// undated one, if [`FactPatch::clear_happened_at`] is also set) rather
    /// than a span. Its own flag for the reason `clear_happened_at` is one.
    pub clear_happened_through: bool,
    /// New provenance. Promoting a claim to testimony additionally requires
    /// [`FactPatch::confirmed_by_user`].
    pub provenance: Option<Provenance>,
    /// New standing. Settling an open claim requires a
    /// [`FactPatch::receipt`] — see [`check_standing`]. Reopening is free.
    pub standing: Option<Standing>,
    /// **The receipt a promotion to settled carries** — see [`Receipt`]. Settling
    /// an open claim needs one ([`check_standing`]); a patch that names none
    /// leaves the claim's receipt alone, and reopening the claim takes it off.
    pub receipt: Option<Receipt>,
    /// A typed edge to attach. `None` leaves any existing edge alone; this
    /// milestone writes one edge per fact, so setting it replaces. To take one
    /// off, see [`FactPatch::clear_edge`].
    pub edge: Option<Edge>,
    /// **Take the edge off**, leaving a claim that points at nothing.
    ///
    /// Its own flag rather than an absent [`FactPatch::edge`], for the reason
    /// every other pair here is a pair: an absent edge is a patch that does not
    /// mention edges, and a rewrite that does not mention them must leave the
    /// one already there alone.
    ///
    /// **It is what a disproved claim needs.** [`FactStatus`] says a refutation
    /// is a rewrite to the negative truth rather than a status, and the record
    /// stays active — so *the guest was there* corrected to *the guest was not there* would
    /// otherwise keep an attendance edge behind a sentence denying it, with no
    /// way to remove it. Taking the claim back is not the exit: a retraction is
    /// one-way and says the claim should never have been recorded, which is a
    /// different thing from being wrong.
    pub clear_edge: bool,
    /// **Fields to set.** Each key named is written; a key the record already
    /// carries and this does not name is left alone, so an edit reaches one
    /// field without restating the rest.
    pub fields: BTreeMap<String, String>,
    /// **Fields to remove**, by key. Its own list rather than an empty value in
    /// [`FactPatch::fields`]: an empty value is a value somebody wrote, and
    /// setting a key to nothing and taking the key off the record are two
    /// different edits.
    ///
    /// A key that is not on the record is not an error. The patch says what
    /// the record must not carry afterwards, and it does not.
    pub clear_fields: Vec<String>,
    /// **The claim this one was worked out from** — see
    /// [`Fact::derived_from`].
    ///
    /// **An edit can set it, because lineage is learned late.** A claim is
    /// often written before anybody notices what it rests on, and this rail
    /// fixes the source in place rather than appending a correction beside it:
    /// a pointer that could only be set at capture would decay into a graph
    /// that is right about the claims somebody happened to understand first.
    ///
    /// The named claim must exist, exactly as it must at capture.
    pub derived_from: Option<FactAddress>,
    /// **Take the lineage pointer off**, leaving a claim that rests on nothing
    /// recorded. Its own flag rather than an empty value, for the reason the
    /// cleared keys are their own list.
    pub clear_derived_from: bool,
    /// **The claims to mark this record as standing for** — see
    /// [`Fact::stands_for`]. `None` leaves the mark alone; `Some` replaces it
    /// whole, exactly as [`FactPatch::edge`] replaces rather than merges.
    ///
    /// **An empty set is refused, not stored** — see [`validate_stands_for`].
    /// A patch that means "take the mark off" says so with
    /// [`FactPatch::clear_stands_for`], the same way every other pair here
    /// separates "leave alone", "set", and "take off" into three states
    /// rather than trying to read the third off an empty second.
    ///
    /// Every named claim must exist, exactly as [`FactPatch::derived_from`]
    /// must.
    pub stands_for: Option<Vec<FactAddress>>,
    /// **Take the mark off**, leaving a record that stands for nothing named.
    /// Its own flag rather than an empty [`FactPatch::stands_for`], for the
    /// reason [`FactPatch::clear_derived_from`] is its own flag too.
    pub clear_stands_for: bool,
    /// **A new day to look again on** — see [`ClaimAttributes::stale_after`]. It is the
    /// caller's judgement about how long a reading stays trustworthy, so a
    /// caller may move it; the stamp that says when jojobot took the record in
    /// is the store's and is not here.
    pub stale_after: Option<Date>,
    /// **Take the day off**, leaving a claim that makes no promise about how
    /// long it stays good. Its own flag rather than an empty value in
    /// [`FactPatch::stale_after`], for the reason `clear_fields` is its own
    /// list: leaving it alone and taking it off are two different edits.
    pub clear_stale_after: bool,
    /// The user's explicit confirmation, required to promote a claim to
    /// testimony. Settling one that is open takes a [`FactPatch::receipt`]
    /// instead. jojobot infers freely; it never blesses on its own.
    pub confirmed_by_user: bool,
    /// **The moment before which a thought already in the room this edit
    /// joins counts as aged out** — [`NewFact::aged_before`], for an edit.
    /// Computed by the caller from the bot's own run-start moments and set
    /// only when the edit could make the record a thought; it names no
    /// change, so it never makes a patch a change.
    pub aged_before: Option<jiff::Timestamp>,
    /// **This edit renews or releases a role's lease, and says whose.** The
    /// store applies it only while that sid still holds the role — see
    /// [`crate::session::RoleMove`]. A patch with none is an ordinary edit or
    /// a claim, which the store decides as it always did.
    pub role_move: Option<crate::session::RoleMove>,
    /// **The session making this edit** — the `sid` of the run that sent it, when
    /// a run did. Never a caller's claim about itself: the verb fills it from the
    /// session the call came in on. A store records it beside the write, and
    /// [`settle_rewrite`] compares it with the session of the claim's first write.
    pub session: Option<String>,
    /// **The keys of [`FactPatch::fields`] that are this record's SETTING bag**:
    /// what the record sets on the thing, apart from its own fields. Every key
    /// here is also a key of `fields`, which holds both bags' values. A key is
    /// written under one bag at a time, so a key a record already holds under the
    /// other is refused ([`classes_for_write`]).
    pub sets: std::collections::BTreeSet<String>,
    /// **The keys of [`FactPatch::fields`] that jojobot computed** rather than
    /// the caller wrote: a check-in's schedule, a moved due day, a role's lease.
    /// They reach the thing whatever bag the caller's keys go in
    /// ([`classes_for_write`]).
    pub derived: std::collections::BTreeSet<String>,
    /// **The revision of the claim the caller read**, when it wants the edit
    /// refused if the claim has moved on since: the number of times the claim
    /// has been written, which `recall` serves as `revision_count` (a claim
    /// written once is revision 1). A store compares it with the claim's
    /// writes inside the transaction that would append the next one, and a
    /// difference is [`MemoryError::StaleRevision`] with nothing written.
    /// `None` is the edit as it always was.
    pub expected_revision: Option<usize>,
    /// **The keys this claim must still back** when the edit is written, checked
    /// whether or not `expected_revision` is named, because that counts this
    /// claim's writes only ([`refuses_a_displaced_backing`]). Empty is the edit as it
    /// always was.
    pub must_back: std::collections::BTreeSet<String>,
    /// **The token and written reason of a caller who insists on an edit that
    /// finishes a thing while a need is unmet**, as [`NewFact::needs_override`].
    pub needs_override: Option<done_gate::Override>,
}

/// **A find and replace reaches a store only after the mention layer applied
/// it.** That layer turns the edit into the stored text and clears the field, so
/// a store that still holds one was handed an edit nothing applied. Writing the
/// claim without the change would look like a success, so it is refused.
pub fn refuses_an_unapplied_text_edit(patch: &FactPatch) -> Option<MemoryError> {
    patch.text_edit.as_ref().map(|edit| {
        MemoryError::InvalidFact(format!(
            "a find and replace of the {} reached a store that does not apply it: it is applied \
             by the layer that holds both spellings of a mention, so send the edit through \
             that layer",
            edit.field.as_str()
        ))
    })
}

/// **The role an entity IS, when it is a role object**: the slug of its handle.
/// `None` for anything else, which is every write that has nothing to do with a
/// lease.
pub fn role_named_by(subject: &EntityId) -> Option<String> {
    let (kind, slug) = subject.as_str().split_once(':')?;
    (kind == EntityKind::ROLE.as_token()).then(|| slug.to_string())
}

/// **Whether a patch is the plain renewal of a lease and nothing else**: the
/// renewal move, the holder and the moment, and no other member. This is the one
/// patch a store may answer by keeping the lease moment in the heartbeat home and
/// appending nothing. A patch that also carries the claim's words, another key, an edge or
/// any other member is an ordinary edit with a renewal inside it, and a store
/// that kept only the moment would answer `Written` for an edit it dropped.
pub fn is_a_plain_renewal(patch: &FactPatch) -> bool {
    use crate::session::{ROLE_CLAIMED_AT, ROLE_HOLDER, RoleMoveKind};
    patch
        .role_move
        .as_ref()
        .is_some_and(|m| m.kind == RoleMoveKind::Renew)
        && patch.fields.contains_key(ROLE_CLAIMED_AT)
        && patch
            .fields
            .keys()
            .all(|key| key == ROLE_CLAIMED_AT || key == ROLE_HOLDER)
        && FactPatch {
            fields: BTreeMap::new(),
            derived: Default::default(),
            role_move: None,
            ..patch.clone()
        } == FactPatch::default()
}

/// **The store's atomic decision on a write to a role object**, taken against
/// the role's state as read in the same act as the write: `None` lets it land.
///
/// One function for the three writes a role takes. A renewal or a release
/// (`role_move`) applies only while its own sid still holds the role, so one
/// that arrives after the holder gave the role up is refused. A claim, which
/// names a holder and a moment in `fields`, is decided by
/// [`crate::session::claim_role`]. Anything else written to a role object, such
/// as the agent key or a watcher's mark, is not a lease question and lands.
/// `state` is [`crate::session::role_state`] of the role object.
pub fn refuses_role_write(
    role: &str,
    role_move: Option<&crate::session::RoleMove>,
    fields: &BTreeMap<String, String>,
    state: &crate::session::RoleState,
) -> Option<MemoryError> {
    if let Some(role_move) = role_move {
        return (state.holder.as_deref() != Some(role_move.claimant.as_str())).then(|| {
            MemoryError::RoleNotHeld {
                role: role.to_string(),
                claimant: role_move.claimant.clone(),
            }
        });
    }
    let (claimant, now) = crate::session::role_claim_in(fields)?;
    match crate::session::claim_role(
        &claimant,
        state.holder.as_deref(),
        state.claimed_at,
        now,
        crate::session::LEASE_FRESHNESS,
    ) {
        crate::session::LeaseClaim::Refused { holder, until } => Some(MemoryError::RoleTaken {
            role: role.to_string(),
            holder,
            until,
        }),
        crate::session::LeaseClaim::Taken => None,
    }
}

/// The promotion gate: a claim may only become testimony on the user's explicit
/// confirmation. Everything else — demotion, a no-op restatement, a status flip
/// — is free. This is one face of the cross-kind invariant (the other being
/// draft → confirmed for rules), so it lives in the domain where both adapters
/// call it and neither can forget it.
pub fn check_promotion(
    current: Provenance,
    requested: Provenance,
    confirmed_by_user: bool,
) -> Result<(), MemoryError> {
    // **Only the user's own word is gated, and it is gated from everywhere.**
    // A machine-read claim is not a step on a ladder towards testimony: it is a
    // different answer to a different question, and promoting one to testimony
    // still means saying the user said it. Everything else moves freely,
    // including testimony downward — a claim somebody decides they misheard is
    // a correction, and refusing it would keep the wrong answer.
    let promoting = current != Provenance::Testimony && requested == Provenance::Testimony;
    if promoting && !confirmed_by_user {
        return Err(MemoryError::UnconfirmedPromotion);
    }
    Ok(())
}

/// Where a claim came from. The default is [`Provenance::Inference`]: anything
/// not tied to the user's own words is a hypothesis until confirmed. Stored in
/// its **own** table column — never folded into the content — so a claim that
/// happens to end in a marker glyph can't be misread as inference.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum Provenance {
    /// The user said or confirmed it.
    Testimony,
    /// **An agent read it out of a system of record**, confidently, and says
    /// which system and what it read.
    ///
    /// Neither of the other two: filing a bank's own statement as a derivation
    /// makes a system of record read as a guess, and filing it as testimony
    /// puts words in the user's mouth. **What makes it usable later is the
    /// attribution** — a claim carrying this must name where it was read
    /// ([`READ_FROM`]), because *who confirmed it and on what* is the whole
    /// question a later reader asks.
    Observation,
    /// jojobot (or Claude) derived it. Carries no more authority than a guess.
    #[default]
    Inference,
}

impl Provenance {
    /// Parse a caller's token without the stored-value fallback.
    pub fn parse_input(raw: &str) -> Result<Self, String> {
        match raw.trim() {
            "testimony" => Ok(Self::Testimony),
            "observation" => Ok(Self::Observation),
            "inference" => Ok(Self::Inference),
            other => Err(format!(
                "provenance must be 'testimony', 'observation' or 'inference', got '{other}'"
            )),
        }
    }

    /// The wire token this provenance is written and read back as.
    pub fn as_token(self) -> &'static str {
        match self {
            Provenance::Testimony => "testimony",
            Provenance::Observation => "observation",
            Provenance::Inference => "inference",
        }
    }

    /// Parse a `provenance` cell. Only the exact `testimony` token yields
    /// testimony; everything else — the default, a blank cell, an unknown
    /// value — is inference. This is deliberately lenient and one-directional:
    /// a garbled cell degrades to the *less*-trusted class, never up to
    /// testimony, and no fact is ever dropped.
    pub fn from_token(cell: &str) -> Self {
        match cell.trim() {
            "testimony" => Provenance::Testimony,
            "observation" => Provenance::Observation,
            _ => Provenance::Inference,
        }
    }
}

/// **How sure anyone is of a claim.** [`Provenance`] answers who backs it;
/// this answers how sure they are. The two are independent, which is why they
/// are two fields: the operator stating something first-hand and hedging it has
/// no honest single-field answer.
///
/// **Two values, and it stays two.** Open or settled — not a confidence level,
/// a score, or a degree. Whether a claim is still open to being wrong is a fact
/// about it rather than a measurement of it.
///
/// All four pairings are legal. Settling is gated on a receipt
/// ([`check_standing`]) and nothing else, so a derived claim somebody has since
/// checked or confirmed says exactly that.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Standing {
    /// Nobody is treating this as open to question.
    Settled,
    /// Still open to being wrong — a hedge, or an inference nobody confirmed.
    Open,
}

impl Standing {
    /// Parse a caller's token without the stored-value fallback.
    pub fn parse_input(raw: &str) -> Result<Self, String> {
        match raw.trim() {
            "settled" => Ok(Self::Settled),
            "open" => Ok(Self::Open),
            other => Err(format!(
                "standing must be 'settled' or 'open', got '{other}'"
            )),
        }
    }

    /// The wire token this standing is written and read back as.
    pub fn as_token(self) -> &'static str {
        match self {
            Standing::Settled => "settled",
            Standing::Open => "open",
        }
    }

    /// Read a standing back **in the light of the claim's provenance**: an
    /// absent cell means what that claim meant before the column existed, so
    /// a record from an earlier era keeps saying what it always said without
    /// being rewritten. A garbled value degrades to `open`, never toward a
    /// claim being more settled than the record can vouch for.
    pub fn parse(cell: &str, provenance: Provenance) -> Self {
        match cell.trim() {
            "" => Standing::default_for(provenance),
            "settled" => Standing::Settled,
            _ => Standing::Open,
        }
    }

    /// What a claim's standing is when nobody said. Derived from provenance
    /// rather than flat: the operator's word is settled unless it is hedged, a
    /// session's guess is open until the operator confirms it. A flat `Settled`
    /// would declare every old guess a fact, and a flat `Open` would reopen
    /// every claim the operator ever stated flatly.
    pub fn default_for(provenance: Provenance) -> Self {
        match provenance {
            Provenance::Testimony => Standing::Settled,
            // **A confident read of a system of record is settled**, and the
            // guard that keeps it honest is on the source rather than here: a
            // claim carrying this provenance without naming where it was read
            // is refused, so nothing reaches this line unattributed. Reading it
            // back as a hypothesis would be the opposite of what it records.
            Provenance::Observation => Standing::Settled,
            Provenance::Inference => Standing::Open,
        }
    }
}

/// The standing gate, and the twin of [`check_promotion`].
///
/// **Settling an open claim carries a receipt** ([`Receipt`]): a check that
/// ran, or the operator's confirmation with its day and place. The operator's
/// flag alone is no longer the key, because it recorded nothing about why.
/// Settling is the only move gated; a declared standing at capture is not a
/// promotion.
///
/// It says nothing about provenance. The two fields answer different questions
/// — who backs a claim, and how sure anyone is — so a settled inference is an
/// inference with its receipt, and it reads back as one.
///
/// Reopening is free, exactly as demotion to inference is free. Nothing is
/// risked by a claim admitting it might be wrong.
pub fn check_standing(
    current: Standing,
    requested: Standing,
    receipt: Option<&Receipt>,
) -> Result<(), MemoryError> {
    let settling = current == Standing::Open && requested == Standing::Settled;
    if settling && receipt.is_none() {
        return Err(MemoryError::UnreceiptedSettling);
    }
    Ok(())
}

/// **The standing a fresh capture lands on.** One function so the fake and the
/// real store cannot come to disagree about what a silent `standing` means.
///
/// A capture declares its standing on honour, exactly as it declares its
/// provenance on honour: the gate is on promotion, never on assertion.
pub fn standing_of(new: &NewFact) -> Standing {
    new.standing
        .unwrap_or(Standing::default_for(new.provenance))
}

/// The shape of a fact's structured edge — a **closed** set of five, and the
/// only shapes this milestone writes. The general edges vocabulary
/// (`receiptOf`, `supersedes`, `derivedFrom`, …) still arrives with the graph
/// milestone: [`EdgeShape::Connection`] is not that vocabulary arriving early,
/// because it names no relation at all. It is the shape for a link whose
/// nature was never recorded.
///
/// These exist because ask-across — "which friends are in Shelbyville?", "what's
/// connected to Duff Fest?" — must never rest on an AI scanning prose. A fact that
/// puts an entity somewhere, in something, at something, or about something
/// produces a typed edge **at capture**, so a cross-entity question is an edge
/// walk instead of fifty sequential reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EdgeShape {
    /// The subject is somewhere. Object is a [`EntityKind::PLACE`].
    Location,
    /// The subject belongs to something. Object is an [`EntityKind::ORG`].
    Membership,
    /// The subject was at something. Object is an [`EntityKind::EVENT`].
    Attendance,
    /// The subject is about something — the open shape: any kind of object.
    About,
    /// **The subject is connected to something, and nobody recorded how.**
    ///
    /// Not a weaker `about`, and the distinction is the reason it exists.
    /// `about` asserts that the record is ABOUT that entity — a claim somebody
    /// made, and one a reader is entitled to act on. This one admits only that
    /// a link is there; its nature is deferred, not implied. Filing an unknown
    /// link as `about` would launder it into an assertion nobody made, and
    /// everything downstream would read it as one.
    ///
    /// Deferred is not absent: the pointer is real and walks like any other
    /// edge, because an edge that cannot be followed is not an edge.
    Connection,
}

impl EdgeShape {
    /// Every shape, in declaration order.
    pub const ALL: [EdgeShape; 5] = [
        EdgeShape::Location,
        EdgeShape::Membership,
        EdgeShape::Attendance,
        EdgeShape::About,
        EdgeShape::Connection,
    ];

    /// The **input and storage** token — what a caller passes and what the
    /// table's `edges` cell holds.
    pub fn as_token(self) -> &'static str {
        match self {
            EdgeShape::Location => "location",
            EdgeShape::Membership => "membership",
            EdgeShape::Attendance => "attendance",
            EdgeShape::About => "about",
            EdgeShape::Connection => "connection",
        }
    }

    /// A legacy schema.org alias accepted by shape filters. Answers use
    /// [`Self::as_token`] so their shape can be copied into writes.
    pub fn as_name(self) -> &'static str {
        match self {
            EdgeShape::Location => "location",
            EdgeShape::Membership => "memberOf",
            EdgeShape::Attendance => "attendee",
            EdgeShape::About => "about",
            // **Not `about`, and not a synonym for it.** schema.org's own word
            // for a link whose nature is unstated: it relates these two and
            // says nothing more, which is exactly the claim being made.
            EdgeShape::Connection => "relatedTo",
        }
    }

    /// Parse a shape token. Strict, like [`EntityKind::from_token`]: an unknown
    /// shape has no safe fallback — guessing one would file an edge the user
    /// never drew.
    pub fn from_token(token: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.as_token() == token.trim())
    }

    /// **The one place a word naming a shape is understood when a caller
    /// FILTERS by it**: the writable token or a legacy schema.org alias.
    /// Both filter the same shape. Writes
    /// stay on [`Self::from_token`], because a drawn edge is only ever drawn
    /// by its token.
    pub fn from_word(word: &str) -> Option<Self> {
        let word = word.trim();
        Self::ALL
            .into_iter()
            .find(|s| s.as_token() == word || s.as_name() == word)
    }

    /// The kind this shape's object must be, or `None` where any kind will do.
    /// A `location` pointing at a person is a mis-drawn edge, not a nuance.
    pub fn object_kind(self) -> Option<EntityKind> {
        match self {
            EdgeShape::Location => Some(EntityKind::PLACE),
            EdgeShape::Membership => Some(EntityKind::ORG),
            EdgeShape::Attendance => Some(EntityKind::EVENT),
            EdgeShape::About => None,
            // Any kind, for the same reason `about` takes any kind — and a
            // stronger one: refusing a kind here would be jojobot deciding what
            // the link means, which is the one thing it does not know.
            EdgeShape::Connection => None,
        }
    }
}

impl std::fmt::Display for EdgeShape {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_token())
    }
}

/// A fact's typed edge: one shape, one object entity. One edge per fact in this
/// milestone — written atomically with the fact it belongs to, and covered by the
/// same read-back invariant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Edge {
    /// Which of the four shapes.
    pub shape: EdgeShape,
    /// The entity the edge points at. Validated, and required to **already
    /// exist** exactly as a subject is: a typo'd object gets candidates back and
    /// an unrecognized one gets refused, so an edge never points at a node
    /// nobody else references.
    pub object: EntityId,
}

impl Edge {
    /// An edge from its two parts.
    pub fn new(shape: EdgeShape, object: EntityId) -> Self {
        Edge { shape, object }
    }
}

/// A fact's lifecycle state. Lifecycle is a **status flip**, never a deletion:
/// an id is never destroyed while anything might reference or re-derive it.
///
/// **There is no `negated`.** A refutation is an ordinary
/// [`update_fact`](Memory::update_fact) that rewrites the content to state the
/// negative truth — "does NOT play the theremin" is a fact like any other, and
/// it reads back as the current truth rather than as a flag beside a claim the
/// reader then has to adjudicate. That is fix-the-source; a card is what is so
/// today, and the journal keeps the history.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum FactStatus {
    /// The current truth.
    #[default]
    Active,
    /// **Out of the default read, reachable by pointer — one switch for
    /// every reason a claim stops being current.**
    ///
    /// One value where there used to be two: a claim a later one replaced,
    /// and a claim taken back because it should never have stood. Both are
    /// the same shape from a reader's side — a row kept so references
    /// survive, marked so a default search does not surface it — and
    /// nothing downstream needed to tell them apart. The one place that
    /// tried, [`graph::walk`](crate::memory::graph::walk)'s taken-back flag,
    /// got it wrong for exactly one of the two, silently: a link from a
    /// replaced claim came back unflagged. That asymmetry was the defect;
    /// one switch removes it rather than fixing it in one more place.
    ///
    /// **Why it stopped being current is a note, in words.** [`Fact::details`]
    /// carries it, exactly as it carries any other nuance, and never as a
    /// negative rewrite of the claim itself — a negative is sayable as an
    /// ordinary fact about the world, never as the shape a correction takes.
    /// A replacement, when there is one, is an ordinary new record whose
    /// [`Fact::derived_from`] names this one: no new pointer, the one this
    /// store already walks both ways.
    ///
    /// **Arrives two ways.** An ordinary [`update_fact`](Memory::update_fact)
    /// sets it when a claim changed or was never true and something says so
    /// now; [`Memory::retract`] sets it one-way, through its own dedicated
    /// account (see [`check_retractable`]), for a claim with no replacement.
    /// Either way, nothing takes a row back out of it.
    Archived,
}

impl FactStatus {
    /// Parse a caller's token without the stored-value fallback.
    pub fn parse_input(raw: &str) -> Result<Self, String> {
        match raw.trim() {
            "active" => Ok(Self::Active),
            "archived" => Ok(Self::Archived),
            "negated" => Err(
                "there is no 'negated' status: to record that something is NOT so, archive the \
                 claim (status: 'archived', with a note saying why) and capture the replacement. \
                 A rewrite of the content is for a mistyped or reworded claim. NOT FOR A PAST \
                 EVENT: turning a claim about one into its negation is never that rewrite — \
                 archive it, or retract it."
                    .to_string(),
            ),
            "superseded" | "retracted" => Err(format!(
                "there is no '{}' status: it is 'archived' now, whether the claim changed or \
                     was never true. A note on the record says which, and a replacement, if there \
                     is one, is an ordinary new fact naming this one as derived_from.",
                raw.trim(),
            )),
            other => Err(format!(
                "status must be 'active' or 'archived', got '{other}'"
            )),
        }
    }

    /// The wire token this status is written and read back as.
    pub fn as_token(self) -> &'static str {
        match self {
            FactStatus::Active => "active",
            FactStatus::Archived => "archived",
        }
    }

    /// Parse a `status` cell. Lenient in one direction only: a blank or garbled
    /// cell reads as active rather than dropping the fact — but a fact is never
    /// *promoted* out of archived by a bad cell, because that token is matched
    /// exactly.
    ///
    /// The retired **`superseded`**, **`retracted`** and **`negated`** tokens
    /// all map to archived. Rows carrying any of them are on disk — a real
    /// store's own migration backfills them too, but a read must not depend
    /// on a backfill having run — and removing a variant must not hard-fail a
    /// read any more than adding one may: the behaviour that mattered —
    /// excluded from a default search — is the same, and the row is
    /// rewritten in the current spelling on its next touch (lazy migration,
    /// no sweep).
    pub fn from_token(cell: &str) -> Self {
        match cell.trim() {
            "archived" | "superseded" | "retracted" | "negated" => FactStatus::Archived,
            _ => FactStatus::Active,
        }
    }
}

/// The global address of a fact: its home doc's entity handle plus the row's
/// local id, written `person:alpha#f3`. Local ids are only unique within a doc, so
/// every cross-doc reference is doc-qualified and can never collide. `recall`
/// returns one with every fact; `update_fact` targets one — that pairing is what
/// makes day-to-day editing possible at all.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct FactAddress {
    /// The entity whose doc holds the row.
    pub home: EntityId,
    /// The row's light, doc-local id.
    pub local: FactId,
}

impl FactAddress {
    /// An address from its two parts.
    pub fn new(home: EntityId, local: FactId) -> Self {
        FactAddress { home, local }
    }

    /// Parse the wire form `kind:slug#local-id`. Both halves are validated in
    /// form — an address arrives from a client and is used to select a row to
    /// rewrite. **The kind is not asked of any store here**: parsing checks form
    /// (a kind token that parsing accepts), and the read or write that takes the
    /// address answers for a kind nobody declared.
    pub fn parse(raw: &str) -> Result<Self, MemoryError> {
        let bad = || MemoryError::InvalidAddress(raw.to_string());
        let (home, local) = raw.trim().split_once('#').ok_or_else(bad)?;
        let home = EntityId(home.to_string());
        validate_form(&home).map_err(|_| bad())?;
        let local = local.trim();
        if local.is_empty() || !local.bytes().all(is_slug_byte) {
            return Err(bad());
        }
        Ok(FactAddress::new(home, FactId(local.to_string())))
    }
}

impl std::fmt::Display for FactAddress {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}#{}", self.home, self.local)
    }
}

/// The slug charset: `[a-z0-9-]`. Deliberately narrow — no newline (forge a row
/// or a `###` header), no `|` (forge a cell), no backtick (forge a fence), no
/// space, no uppercase (so a handle has exactly one spelling).
pub(super) fn is_slug_byte(b: u8) -> bool {
    b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'
}

impl Fact {
    /// **Has this claim gone past the day somebody said to look again?**
    ///
    /// `false` when nobody set one. **Absence means no promise was made** —
    /// not that the claim is fresh, and not that it is stale. Reading it as
    /// stale would make every record in the store suspect.
    pub fn is_stale(&self, as_of: Date) -> bool {
        self.attributes.stale_after.is_some_and(|day| day < as_of)
    }
}

/// **A slug**: `[a-z0-9-]+`, or such a slug followed by `/` and a whole number,
/// once or more — `<collection>/<N>`, the handle a member of a numbered
/// collection answers to ([`numbered`]). The number is in its one spelling.
pub(super) fn slug_shaped(slug: &str) -> bool {
    match slug.rsplit_once('/') {
        Some((head, number)) => {
            numbered::whole_number(number).is_some() && number.trim() == number && slug_shaped(head)
        }
        None => !slug.is_empty() && slug.bytes().all(is_slug_byte),
    }
}

/// The longest slug a new handle may receive. Existing handles remain readable.
pub const MAX_SLUG_CHARS: usize = 64;

/// **What a rewrite of a claim is allowed to be, decided before the patch
/// applies.**
///
/// A claim is its own session's to rewrite and nobody else's testimony. **What a
/// testimony claim says is its words, its details and the value fields it
/// carries**, in its own fields and in its setting bag alike. A patch that rewrites either is
/// refused unless the caller's session is the one that wrote the claim, and a
/// claim with no recorded session is refused the same way, because nothing says
/// the caller wrote it. The refusal names the route: archive it, then capture the
/// corrected claim derived from it. **Only testimony is protected**: an inference
/// or an observation is rewritten as it always was, whoever wrote it.
///
/// **A resend says nothing new**: words and details sent back as they stand, and
/// fields sent back with the values they hold, are not a rewrite, so a status
/// move or a describing key that carries them lands. **Archiving carries its
/// reason in the details**, so what a patch that archives writes there is not a
/// rewrite either.
///
/// **What only describes the record says nothing the operator said**, so a patch
/// that sets or clears nothing but describing keys is not a rewrite, and neither
/// is one that moves the due moment jojobot works out, or one that carries the
/// review stamp jojobot sets when defrag writes, or one that changes only
/// the order key of a document's section, which is layout, or a move of the status, which is the route itself, or of the standing, whose
/// settling asks for a receipt on its own.
///
/// A rewrite of the words that sends no provenance keeps the claim's own when
/// the session wrote the claim or the claim is an inference. Any other session
/// must say how the new words are known ([`apply_fact_patch`] asks). Another
/// session's rewrite reopens a settled inference unless it brings a receipt.
///
/// `written_in` is the session of the claim's FIRST write: the session that
/// brought the claim in. `declared` is the types the store holds, which say which
/// keys only describe their record.
pub fn settle_rewrite(
    address: &FactAddress,
    fact: &Fact,
    mut patch: FactPatch,
    written_in: Option<&str>,
    declared: &[types::DeclaredType],
) -> Result<FactPatch, MemoryError> {
    // **An archive's reason is not the claim's details.** Details sent with a move
    // to archived are the reason: they go to the record's own `archive_reason`
    // field and the details the claim holds stay. Details the claim already holds,
    // sent back, are no reason, and are taken out.
    if patch.status == Some(FactStatus::Archived)
        && let Some(sent) = patch.details.take()
        && let Some(reason) = normalize_details(Some(&sent))
        && fact.details.as_ref() != Some(&reason)
    {
        patch.fields.insert(ARCHIVE_REASON.to_string(), reason);
    }
    // **Words sent back as they stand are not a rewrite**, and are taken out of
    // the patch so nothing downstream asks how unchanged words are known.
    let rewrites_words = patch
        .content
        .as_deref()
        .is_some_and(|words| words.trim() != fact.content.trim());
    if !rewrites_words {
        patch.content = None;
    }
    // **The details are the claim's words too**, and a resend of the details the
    // claim holds, spaced as the store keeps them, is no more a rewrite than a
    // resend of its content. **Archiving is the route itself, and it carries its
    // reason in the details**, so a patch that archives rewrites nothing the
    // operator said by what it writes there.
    let archives = patch.status == Some(FactStatus::Archived);
    let rewrites_details = !archives
        && patch
            .details
            .as_deref()
            .is_some_and(|details| normalize_details(Some(details)) != fact.details);
    if !rewrites_details {
        patch.details = None;
    }
    // **Setting a key, changing one and taking one off are the same rewrite.** A
    // key set to the value the claim already holds, or taken off a claim that does
    // not carry it, changes nothing. **Some keys are not the operator's
    // words**: one that only describes the record, the due moment jojobot works
    // out, which moves with the status and which a caller's own copy of is
    // refused elsewhere, the review stamp jojobot sets when defrag writes, which
    // a caller's own copy of is refused elsewhere too, and the order key of a
    // document's section or a list's entry and the two a move of an entry writes,
    // which the server mints and which say where the record sits, never what it
    // says, the reason an archive gives, which jojobot writes from the archive's
    // details and a caller's own copy of is refused elsewhere.
    let held = |key: &str| fact.fields.get(key).map(|value| value.trim());
    let rewrites_values = patch
        .fields
        .iter()
        .map(|(key, value)| (key.trim(), Some(value.trim())))
        .chain(patch.clear_fields.iter().map(|key| (key.trim(), None)))
        .any(|(key, value)| {
            key != crate::attention::DUE_ON
                && key != ARCHIVE_REASON
                && !review::is_bookkeeping_key(key)
                && !(entries::is_placement_key(key)
                    && entries::places_its_records(address.home.kind()))
                // **The seam between two sections is the engine's to set**: a lead
                // that only gains or loses whitespace moves no word.
                && !(key == document::EDGES
                    && address.home.kind() == Some(EntityKind::DOCUMENT)
                    && value.zip(held(key)).is_some_and(|(sent, held)| {
                        document::differs_only_by_a_blank_lead(held, sent)
                    }))
                && types::fold_of(key, declared) != types::Fold::Describes
                && held(key) != value
        });
    if !rewrites_words && !rewrites_details && !rewrites_values {
        return Ok(patch);
    }
    let own = matches!(
        (patch.session.as_deref(), written_in),
        (Some(caller), Some(writer)) if caller == writer
    );
    if fact.app_stamp.is_some() {
        return Err(MemoryError::AppClaimRewritten {
            address: address.to_string(),
        });
    }
    if fact.provenance == Provenance::Testimony && !own {
        return Err(MemoryError::TestimonyRewritten {
            address: address.to_string(),
        });
    }
    if rewrites_words {
        receipt::keep_on_rewrite(fact, &mut patch, own);
    }
    Ok(patch)
}

/// **This patch's field edits laid over the fold a thing holds now**: each key the
/// patch sets takes the patch's value, and each key it clears goes. It is the
/// cheap answer to "would this patch change a guarded key", asked before the patch
/// has been applied to its record, and it picks which refusal is worded.
///
/// **It is not the fold the thing will hold.** A clear here removes a key even
/// when another record still holds it, and a set wins even when a newer record
/// writes the same key. Nothing that writes may read it as the next fold; that is
/// what [`stood_after`] answers.
pub fn fold_after_field_edits(
    before: &BTreeMap<String, String>,
    patch: &FactPatch,
) -> BTreeMap<String, String> {
    let mut after = before.clone();
    for (key, value) in &patch.fields {
        after.insert(key.trim().to_string(), value.clone());
    }
    for key in &patch.clear_fields {
        after.remove(key.trim());
    }
    after
}

/// Apply an in-place edit to a fact — **the** definition of what an update
/// means, called by every adapter so none can drift. Enforces the promotion gate
/// before touching anything, so a rejected promotion leaves the fact untouched.
/// Passing `details: Some("")` clears the details; omitting it leaves them.
pub fn apply_fact_patch(fact: &mut Fact, patch: &FactPatch) -> Result<(), MemoryError> {
    if let Some(requested) = patch.provenance {
        check_promotion(fact.provenance, requested, patch.confirmed_by_user)?;
    }
    // **A receipt is trimmed and held to having something in it before the
    // gate reads it**, so a blank one cannot settle a claim.
    let receipt = patch.receipt.clone().map(Receipt::validated).transpose()?;
    // **A receipt says why a claim is settled**, so it rides only with a claim
    // that will stand settled: a move to settled, or a claim that is settled
    // already, where it replaces the receipt. Asked of the standing the claim
    // will have, beside the settle gate it belongs to.
    receipt::rides_only_settled(receipt.as_ref(), patch.standing.unwrap_or(fact.standing))?;
    if let Some(requested) = patch.standing {
        check_standing(fact.standing, requested, receipt.as_ref())?;
    }
    // **A replaced claim restates how it is known, every time.** Checked
    // before the content itself: a patch that fails both this and shape
    // validation is told about the missing provenance, the one thing no
    // amount of editing the words can fix.
    if patch.content.is_some() && patch.provenance.is_none() {
        return Err(MemoryError::UnstatedProvenance);
    }
    if let Some(content) = &patch.content {
        validate_content(content)?;
    }
    if let Some(edge) = &patch.edge {
        validate_edge(edge)?;
    }
    // **Asked of the state this write would RESULT in**, not of the patch's
    // own arguments — a patch naming only the end is valid when a start
    // already stands, and a patch clearing the start while an end still
    // stands is exactly the shape this refuses.
    let resulting_happened_at = if patch.clear_happened_at {
        None
    } else {
        patch.happened_at.or(fact.attributes.happened_at)
    };
    let resulting_happened_through = if patch.clear_happened_through {
        None
    } else {
        patch.happened_through.or(fact.attributes.happened_through)
    };
    validate_happened_span(resulting_happened_at, resulting_happened_through)?;
    // The same gate the write path has, on the other verb that can reach a
    // record's fields — see [`reserved_key`]. **Both of the patch's key lists**:
    // the reserved key is as unwritable off a record as onto one.
    validate_fields(&patch.fields)?;
    validate_cleared_fields(&patch.clear_fields)?;
    if let Some(stands_for) = &patch.stands_for {
        validate_stands_for(stands_for)?;
    }

    let reworded =
        (patch.content.as_deref().map(normalize_content)).is_some_and(|c| c != fact.content);
    if let Some(content) = &patch.content {
        fact.content = normalize_content(content);
    }
    if patch.details.is_some() {
        fact.details = normalize_details(patch.details.as_deref());
    }
    if let Some(status) = patch.status {
        fact.status = status;
    }
    if let Some(day) = patch.recorded_at {
        fact.recorded_at = day;
    }
    // **Set, cleared, or left alone** — three states, because a patch that does
    // not mention the day must not take it off, and a day somebody guessed has
    // to be removable without inventing a replacement.
    if patch.clear_happened_at {
        fact.attributes.happened_at = None;
    } else if let Some(day) = patch.happened_at {
        fact.attributes.happened_at = Some(day);
    }
    if patch.clear_happened_through {
        fact.attributes.happened_through = None;
    } else if let Some(day) = patch.happened_through {
        fact.attributes.happened_through = Some(day);
    }
    if let Some(provenance) = patch.provenance {
        fact.provenance = provenance;
    }
    // **A patch moves the axis it names and no other.** The two fields answer
    // different questions, so a promotion carrying a standing with it would be
    // the coupling `standing` exists to remove — and it would move it without
    // passing the gate that guards it. A caller meaning both says both.
    if let Some(standing) = patch.standing {
        // **A claim that is open again is not promoted**, so it carries no
        // receipt; the writes keep the one that settled it. Cleared before
        // set, so a patch naming both meant the receipt it named.
        if standing == Standing::Open {
            fact.receipt = None;
        }
        fact.standing = standing;
    }
    receipt::carry(fact, reworded, receipt);
    // **Cleared before set**, the order every pair here uses: a caller naming
    // both meant the edge it named.
    if patch.clear_edge {
        fact.edge = None;
    }
    if let Some(edge) = &patch.edge {
        fact.edge = Some(edge.clone());
    }
    // **Cleared first, then set**, so a patch naming one key in both lists
    // leaves the value it asked for rather than depending on which list the
    // reader walked first.
    for key in &patch.clear_fields {
        fact.fields.remove(key.trim());
    }
    for (key, value) in &patch.fields {
        fact.fields.insert(key.trim().to_string(), value.clone());
    }
    // **Cleared before set, for the reason the keys are.** A caller that names
    // both meant the day it named.
    if patch.clear_stale_after {
        fact.attributes.stale_after = None;
    }
    // **Cleared before set**, the same order every other pair here uses.
    if patch.clear_derived_from {
        fact.derived_from = None;
    }
    if let Some(source) = &patch.derived_from {
        fact.derived_from = Some(source.clone());
    }
    // **Cleared before set**, the same order every other pair here uses.
    if patch.clear_stands_for {
        fact.stands_for = Vec::new();
    }
    if let Some(stands_for) = &patch.stands_for {
        fact.stands_for = stands_for.clone();
    }
    if let Some(day) = patch.stale_after {
        fact.attributes.stale_after = Some(day);
    }
    // **Asked of the claim as it will STAND, and last, so every way in is
    // covered by one question.** A machine read names the system it was read
    // from, and an edit can reach that state two ways: by moving the claim to
    // `observation`, and by taking the source off one that is already there.
    // Both leave the state [`validate_provenance_source`] exists to make
    // unreachable, and a check on the patch alone would see only the first.
    //
    // **It runs here rather than at the verb** so that both stores and the
    // double answer for it from one place. A guard on `capture` alone leaves
    // the edit path free to turn a guess into a system read of a system nobody
    // named, while the served description promises it cannot.
    //
    // **A claim that already carries its source may be moved without naming it
    // again.** What the rule protects is an attribution on the record, and
    // asking the after-state is what makes that fall out rather than being a
    // second case somebody has to remember.
    validate_provenance_source(fact.provenance, &fact.fields)?;
    Ok(())
}

/// The write guard's verdict on a metadata edit — the gate every adapter runs
/// before [`apply_entity_patch`], so neither can drift into its own idea of when
/// a patch is suspicious.
///
/// Screened against **the labels the entity will wear once the patch lands**,
/// which is the only set that can collide with anything. A patch supplying
/// neither `name` nor `aliases` inherits the entity's current ones, every
/// incoming label is then one it already wears, and [`guard::decide_relabel`]
/// proceeds — so a source/crm edit needs no special case to stay unscreened.
pub fn screen_entity_patch(
    entity: &Entity,
    patch: &EntityPatch,
    index: &[Entity],
) -> guard::Decision {
    let name = patch.name.as_deref().unwrap_or(&entity.name);
    let aliases: &[String] = patch.aliases.as_deref().unwrap_or(&entity.aliases);
    let incoming: Vec<&str> = std::iter::once(name)
        .chain(aliases.iter().map(String::as_str))
        .collect();
    guard::decide_relabel(
        &entity.id,
        &incoming,
        &entity.labels(),
        index,
        patch.override_token.as_deref(),
        patch.override_reason.as_deref(),
    )
}

/// Apply a metadata edit to an entity. Same contract as [`apply_fact_patch`]:
/// validate everything first, mutate only once it all passes.
pub fn apply_entity_patch(entity: &mut Entity, patch: &EntityPatch) -> Result<(), MemoryError> {
    if let Some(name) = &patch.name {
        validate_field("name", name)?;
    }
    if let Some(aliases) = &patch.aliases {
        validate_aliases(aliases)?;
    }
    if let Some(source) = &patch.source {
        validate_field("source", source)?;
    }
    if let Some(crm) = &patch.crm {
        validate_crm(crm)?;
    }

    if let Some(name) = &patch.name {
        entity.name = name.trim().to_string();
    }
    if let Some(aliases) = &patch.aliases {
        entity.aliases = aliases.iter().map(|a| a.trim().to_string()).collect();
    }
    if let Some(source) = &patch.source {
        entity.source = source.trim().to_string();
    }
    if let Some(crm) = &patch.crm {
        entity.crm = Some(crm.trim().to_string());
    }
    Ok(())
}

/// Normalize a fact's optional details the way [`normalize_content`] does its
/// content: edge whitespace can't survive a table cell, and a cell that trims to
/// nothing is no details at all.
pub fn normalize_details(details: Option<&str>) -> Option<String> {
    details
        .map(str::trim)
        .filter(|d| !d.is_empty())
        .map(str::to_string)
}

/// Normalize a fact's content to the form that survives a table round-trip.
///
/// A markdown table cell cannot preserve leading/trailing whitespace, so edge
/// whitespace is not significant and is trimmed here. Both adapters call this on
/// capture, which is what makes the returned fact **byte-identical** to what a
/// later recall reads back — the fake can't preserve whitespace the real store
/// would drop.
pub fn normalize_content(content: &str) -> String {
    content.trim().to_string()
}

/// A fact about to be captured — everything but the id, which the store mints.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewFact {
    /// The entity this fact is about.
    pub subject: EntityId,
    /// The crisp claim — what surfaces, like a card title.
    pub content: String,
    /// Nuance / why / merge notes — the description under the title.
    pub details: Option<String>,
    /// Who backs it; defaults to inference.
    pub provenance: Provenance,
    /// How sure anyone is. A caller that says nothing gets
    /// [`Standing::default_for`] its provenance, which is what every claim
    /// written before this field meant — so only a hedge has to be asked for.
    pub standing: Option<Standing>,
    /// Lifecycle state; a fresh capture is [`FactStatus::Active`].
    pub status: FactStatus,
    /// **The day the claim was made** — see [`Fact::recorded_at`].
    pub recorded_at: Date,
    /// **The optional values the caller gave the claim** — see [`ClaimAttributes`].
    pub attributes: ClaimAttributes,
    /// The typed edge this fact draws, if it draws one. Written atomically with
    /// the fact: an edge is never a second, separately-failing write.
    ///
    /// There is deliberately **no `override_token` on this record.** Every
    /// entity a capture names — its subject, its edge's object, a record's refs
    /// — must already exist (see [`guard::decide_existing`]), so there is no
    /// suspicion for a caller to wave away and no refusal that mints a token: a
    /// new entity is `add_entity` and then this, two steps.
    pub edge: Option<Edge>,
    /// The flat bag of fields this record carries. **Empty is the ordinary
    /// case, not a special one** — see [`Fact::fields`].
    pub fields: BTreeMap<String, String>,
    /// The entities this record points at — see [`Fact::refs`].
    pub refs: Vec<EntityId>,
    /// The claim this one was derived from, if any — see [`Fact::derived_from`].
    /// Written atomically with the fact, exactly as an edge is.
    pub derived_from: Option<FactAddress>,
    /// **The receipt this claim carries**, when it was written with one — see
    /// [`Receipt`]. A capture is never refused for lacking one: the gate is on
    /// promotion, never on declaring a standing.
    pub receipt: Option<Receipt>,
    /// **The mark of the app writing this claim**, when an app is. See
    /// [`Fact::app_stamp`].
    pub app_stamp: Option<crate::app::AppStamp>,
    /// **The thought to drop, when this write is what fills the last free
    /// slot in a full room.** Named and archived in the same act as this
    /// fact is written — never as a separate call, because a drop with
    /// nothing yet to show for it is a state the room must never be able to
    /// reach. Ignored when the room the write would join is not full: a
    /// drop is only ever spent, never merely offered.
    pub drop: Option<FactAddress>,
    /// **The one-line reason the dropped thought no longer earns its slot**
    /// — the bot's own testimony, at the moment of the act. Required
    /// whenever `drop` is; archived onto the dropped claim as its own
    /// `details`, the same field an ordinary archive already carries one in.
    pub drop_because: Option<String>,
    /// **The emergency reserve — usable once, and only once, until a drop
    /// brings the room back at or under capacity.** When this write would be
    /// the one that takes a full room over its ceiling and names no drop,
    /// `true` lets it land anyway, over capacity, rather than refusing it.
    /// **Never honoured twice in a row**: a room already over its capacity
    /// (a borrow already outstanding) refuses this write exactly as it
    /// would with `borrow` unset — the ceiling's own answer to "what next"
    /// is steering back to a clean state, not borrowing again. Ignored
    /// wherever `drop` already lands the write, or the room is not at
    /// capacity to begin with: a borrow is only ever spent, never merely
    /// offered.
    pub borrow: bool,
    /// **The moment before which a thought in the room this write joins
    /// counts as aged out** — [`aging_cutoff`]'s own answer, computed by the
    /// caller from the bot's own run-start moments, since a session's own
    /// clock is a different bounded context this record never reaches into
    /// itself. `None` when the bot has not run enough times to ask the
    /// question, or when this write is not a thought at all: ageing never
    /// applies to anything else this record could be.
    pub aged_before: Option<jiff::Timestamp>,
    /// **The bot whose run is writing this claim**, when the caller knows it. A
    /// run's session record begins with its first write, so a store cannot always
    /// read the writer of the claim it is admitting from its own session table;
    /// the caller names the bot, and the store asks it before the table. It decides
    /// whether the claim is a thought at all ([`Fact::written_by_another`]) and is
    /// kept on the write (`fact_write.bot`) as the id the bot is filed under.
    pub written_by_bot: Option<EntityId>,
    /// **The session writing this claim** — see [`FactPatch::session`]. A store
    /// records it beside the claim's first write, and that is the session
    /// [`settle_rewrite`] later asks about. A claim written before the column
    /// existed has none.
    pub session: Option<String>,
    /// **The keys of [`NewFact::fields`] that are this record's SETTING bag** —
    /// see [`FactPatch::sets`].
    pub sets: std::collections::BTreeSet<String>,
    /// **The keys of [`NewFact::fields`] that jojobot computed** — see
    /// [`FactPatch::derived`].
    pub derived: std::collections::BTreeSet<String>,
    /// **The keys of [`NewFact::fields`] that are labels a verb put on a record it
    /// generated itself** (a settings record, a review mark). They stay on the
    /// claim and never reach the thing, as `derived` keys do, and a decision on
    /// the verb route does not take them for keys a caller sent.
    pub verb_labels: std::collections::BTreeSet<String>,
    /// **Records the engine writes in the same act as this one, about the same
    /// thing** — the records of its own that a new thing is born with. Only the
    /// creation that writes a first claim honours it
    /// ([`Memory::add_entity_with_first_claim`]); every other write refuses a list
    /// that is not empty ([`validate_new_fact`]), so a record is never dropped
    /// without a word.
    pub also_written: Vec<NewFact>,
    /// **The token and written reason of a caller who insists on a claim that
    /// finishes a thing while a need is unmet** (see [`done_gate`]). The store
    /// matches the token against the refusal it would mint, and the claim lands. A
    /// verb sets it only from the two arguments the caller sent and a reason that
    /// counts.
    pub needs_override: Option<done_gate::Override>,
}

impl NewFact {
    /// A fact about `subject` with default provenance (inference) and active
    /// status — the common shape a capture takes.
    pub fn about(subject: EntityId, content: impl Into<String>, recorded_at: Date) -> Self {
        NewFact {
            subject,
            content: content.into(),
            details: None,
            provenance: Provenance::default(),
            standing: None,
            status: FactStatus::default(),
            recorded_at,
            attributes: ClaimAttributes::default(),
            edge: None,
            fields: BTreeMap::new(),
            refs: Vec::new(),
            derived_from: None,
            receipt: None,
            app_stamp: None,
            drop: None,
            drop_because: None,
            borrow: false,
            aged_before: None,
            written_by_bot: None,
            session: None,
            sets: std::collections::BTreeSet::new(),
            derived: std::collections::BTreeSet::new(),
            verb_labels: std::collections::BTreeSet::new(),
            also_written: Vec::new(),
            needs_override: None,
        }
    }
}

/// **The optional values a caller gives a claim and every layer carries as they
/// are.** The log, the State, a claim's history and the reads each hold this one
/// group, so a value added here reaches all of them and no projection names it.
/// A value that is resolved, normalized or decided on its way in is a field of
/// its own instead.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ClaimAttributes {
    /// **The day the thing this claim is about happened**, when anybody said.
    ///
    /// ⛔️ **Absent is ordinary and absent is honest.** *Over the summer* is not
    /// a day, and a writer with nowhere to put it will approximate one — which
    /// is a date nobody stated, filed on a claim that may be the operator's own
    /// word. **A claim that says nothing about when the thing happened is a
    /// complete claim.**
    ///
    /// It is the caller's, always: jojobot never derives it, never defaults it,
    /// and never fills it in from the day the claim was made.
    pub happened_at: Option<Date>,
    /// **The far end of the span, when the thing happened is a stretch of days
    /// rather than one** — a festival, a course. `None` is the
    /// ordinary case: a claim about a single day, or one that says nothing
    /// about when at all.
    ///
    /// ⛔️ **Meaningless without [`ClaimAttributes::happened_at`], and never the far end
    /// of nothing.** A span is the pair or it is not a span — the same reason
    /// [`super::types::ValueType::DateRange`] is one key rather than two. This
    /// field is what a NAMED date gets that the caller-declared escape hatch
    /// already had.
    ///
    /// It is the caller's, exactly as `happened_at` is: never derived, never
    /// defaulted.
    pub happened_through: Option<Date>,
    /// **The day after which this reading stops being good**, if anybody said.
    ///
    /// **A fact about our KNOWLEDGE, not about the world.** A pass that runs
    /// out on a date is a claim about the world and belongs in the claim; this
    /// says how long a reading stays good. Nothing outside jojobot knows this
    /// date, which is the test that decides where it lives.
    ///
    /// **Past it, the claim does not stop being true — it stops being
    /// trusted**, and a read says so. `None` is not freshness and not
    /// staleness: it is a claim that **made no promise** about how long it
    /// stays good.
    ///
    /// **Nothing fires on it.** No sweep, no job, no reminder: a claim past its
    /// day says so when somebody reads it, and that is the whole behaviour.
    pub stale_after: Option<Date>,
}

/// A captured fact — a [`NewFact`] with the id its home assigned and its content
/// normalized to storage form.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fact {
    /// Light/local id, unique in its home.
    pub id: FactId,
    /// The entity whose doc physically holds this row. With [`Fact::id`] it
    /// forms the fact's global [`FactAddress`] — the handle `update_fact` takes.
    pub home: EntityId,
    /// The entity this fact is about.
    pub subject: EntityId,
    /// The crisp claim.
    pub content: String,
    /// Nuance / why / merge notes.
    pub details: Option<String>,
    /// Who backs this claim — testimony vs inference.
    pub provenance: Provenance,
    /// How sure anyone is — settled vs open. The other axis, and independent
    /// of [`Fact::provenance`]; see [`Standing`].
    pub standing: Standing,
    /// Lifecycle state.
    pub status: FactStatus,
    /// **The day the claim was MADE** — the day somebody said it, decided it,
    /// or worked it out.
    ///
    /// ⛔️ **Not the day the thing happened**, which is [`ClaimAttributes::happened_at`],
    /// and not the moment the store took the row in, which is
    /// [`Fact::inserted_at`]. **Three questions, three fields, and this one is
    /// the claim's own.**
    ///
    /// It defaults to the day the writing run is in and a caller may name it,
    /// which is what makes a backfill honest: notes dictated today about what
    /// was said last March carry March here and today in `inserted_at`.
    pub recorded_at: Date,
    /// **The optional values the caller gave the claim** — see [`ClaimAttributes`].
    #[serde(flatten)]
    pub attributes: ClaimAttributes,
    /// **When jojobot took this record in.** Written by the store, never by a
    /// caller, and never edited afterwards.
    ///
    /// **The two clocks are allowed to disagree, and that is the point rather
    /// than an edge case.** A booking is true of a day that has not happened
    /// yet; a backfill carries years of records that are true of days long
    /// past and arrive this morning. Neither is checked against the other,
    /// because both are ordinary.
    ///
    /// **`None` is a record from before this was recorded**, and it stays
    /// `None`: filling it in would claim jojobot learned something at a moment
    /// nobody observed, which is the one property this stamp exists to make
    /// unforgeable.
    pub inserted_at: Option<jiff::Timestamp>,
    /// **The receipt a promotion to settled carried**, if this claim has one.
    /// It never changes [`Fact::provenance`]: a settled inference reads back as
    /// an inference with its receipt. Reopening the claim takes it off; the
    /// writes keep it.
    #[serde(default)]
    pub receipt: Option<Receipt>,
    /// **The mark of the app that wrote this claim**, when an app did. Typed,
    /// never a field key; see [`crate::app::AppStamp`]. Nothing rewrites an
    /// app-stamped claim in place.
    #[serde(default)]
    pub app_stamp: Option<crate::app::AppStamp>,
    /// **Whether the store knows this claim was first written by a run of a
    /// different bot than the thing it is filed on.**
    ///
    /// A claim that draws a `connection` edge on a bot's own handle is a thought
    /// of that bot only if the bot wrote it ([`thought_room`]), so a store that
    /// reads such a claim says whether another bot did. It is worked out at the
    /// read from the session of the claim's first write and the bot that run
    /// belongs to, against the thing the read puts the claim on, and it is stored
    /// nowhere. **`false` is "not known to be another bot's"**: a claim with no
    /// recorded session, a session no run answers to, and every claim a store did
    /// not look up all read `false` and count as the bot's own.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub written_by_another: bool,
    /// The typed edge this fact draws, if any. Read tolerantly: a cell the reader
    /// can't parse costs the edge, never the fact.
    pub edge: Option<Edge>,
    /// **The fields this record carries — always, and empty is ordinary.**
    ///
    /// A flat bag, sorted, that jojobot stores and never interprets. There are
    /// no native types and no schema: a key this build has never seen is simply
    /// a key, kept as it was written, and what the real types eventually are
    /// gets derived from what accumulates here. That is why the reader must not
    /// be allowed opinions — it is going to be wrong about the shape, and being
    /// wrong must cost nothing.
    ///
    /// **Nothing has to be declared for a record to carry fields.** While a
    /// field could only be written beside a class name its writer chose, "the
    /// fields of a thing" meant "the fields somebody opted in", and every read
    /// that groups a thing's records ran over that biased sample.
    pub fields: BTreeMap<String, String>,
    /// **The entities this record points at under no key at all.**
    ///
    /// Links whose nature is deferred — see [`EdgeShape::Connection`] for why
    /// that is not the same as `about` and must not be collapsed into it. A
    /// field holding a handle is the same link with the key doing the
    /// annotating; [`Fact::linked`] is what reads both.
    pub refs: Vec<EntityId>,
    /// **The claim this one was derived from, if it was derived from a claim
    /// rather than from an entity.** An edge's object is an [`EntityId`]; a
    /// claim derived from another claim has no entity to point at, only the
    /// other claim's own [`FactAddress`] — a different shape of reference,
    /// not a wider one. One link, with one fixed meaning: this is not a
    /// vocabulary of relations, and it draws no edge of its own.
    pub derived_from: Option<FactAddress>,
    /// **The claims this one stands for.** Where [`Fact::derived_from`] names
    /// the one thing a claim was worked out from, this names the several
    /// claims a record has been marked as standing for — a synthesis, never a
    /// citation. Widening `derived_from` itself to hold a set would break the
    /// property its own doc rests on: one link, one fixed meaning. So the
    /// mark is its own thing, drawing no edge of its own, exactly as
    /// `derived_from` draws none.
    ///
    /// **Empty is the ordinary case.** A record marked as standing for
    /// nothing is not a lesser mark — see [`validate_stands_for`], which
    /// refuses that state outright rather than storing it.
    ///
    /// **The named claims are untouched by carrying this.** Nothing here
    /// supersedes them, moves them, or changes their status; each stays its
    /// own row, at its own address, independently walkable.
    pub stands_for: Vec<FactAddress>,
    /// **The keys of [`Fact::fields`] this record set on its thing**, as against
    /// its own labels. A key is here when the newest write of it on this record
    /// was made under [`WriteClass::Sets`]. A key written before the class was
    /// kept ([`WriteClass::Legacy`]) was an own field that reached, and it is not
    /// here: a reader sees such a record as it always read.
    ///
    /// **Every key here is also a key of `fields`**, which holds both bags. A
    /// reader that wants the two apart splits `fields` by this set.
    pub sets: std::collections::BTreeSet<String>,
    /// **The keys of [`Fact::fields`] whose newest write on this record reaches
    /// the thing**: every key in `sets`, and every own field written before own
    /// fields stayed on their record ([`WriteClass::Legacy`], [`WriteClass::Own`]).
    /// A key that stays ([`WriteClass::Stays`]) is not here. Empty reads as no key
    /// reaching, which is how a record built apart from a store behaves.
    pub reaching: std::collections::BTreeSet<String>,
    /// **The things each key's value links to, by the marks it was stored with**,
    /// served as the handles they answer to now. Filled by a store when the link
    /// rule is on, and empty otherwise. **Whether a value links is decided at the
    /// write and stored as the mark; a reader asks this and never works it out
    /// again from the served words** (rule 646).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub field_links: std::collections::BTreeMap<String, Vec<EntityId>>,
}

impl Fact {
    /// **A claim that says `content` about `home` and nothing more**, as a fixture
    /// states one. A case names only what it is about, so a new field of the claim
    /// is not an edit to it. The projections that fill a claim from a stored one
    /// name every field instead, so none is dropped in silence.
    #[cfg(any(test, feature = "testing"))]
    pub fn about(
        id: FactId,
        home: EntityId,
        content: impl Into<String>,
        recorded_at: Date,
    ) -> Self {
        Fact {
            id,
            subject: home.clone(),
            home,
            content: content.into(),
            details: None,
            provenance: Provenance::default(),
            standing: Standing::default_for(Provenance::default()),
            status: FactStatus::default(),
            recorded_at,
            attributes: ClaimAttributes::default(),
            inserted_at: None,
            receipt: None,
            app_stamp: None,
            written_by_another: false,
            edge: None,
            fields: BTreeMap::new(),
            refs: Vec::new(),
            derived_from: None,
            stands_for: Vec::new(),
            sets: Default::default(),
            reaching: Default::default(),
            field_links: Default::default(),
        }
    }

    /// **Every entity this record points at — whatever key it sits under.**
    ///
    /// What makes a field's value a walkable reference is that it IS an entity
    /// handle, not the key it happens to have. [`Fact::refs`] is the unnamed
    /// case, used when there is nothing to call the relationship; `mechanic =
    /// person:alpha` is the same link with the key doing the annotating. **The
    /// key is the annotation** — so a projection keyed on the unnamed list
    /// alone would silently miss every named reference.
    ///
    /// That is also the boundary: a key annotates a link cheaply, and it does
    /// not make the link a place to keep things. An edge growing its own fields
    /// is a node that has not admitted it yet.
    ///
    /// Deduplicated and ordered, so two spellings of the same answer cannot
    /// come back as two answers.
    pub fn linked(&self) -> Vec<EntityId> {
        let mut found: Vec<EntityId> = self.refs.clone();
        found.extend(self.field_handles());
        found.sort_by(|a, b| a.as_str().cmp(b.as_str()));
        found.dedup();
        found
    }

    /// **The field values that name other things** — the half of
    /// [`Fact::linked`] that sits under a key: the links decided at write and
    /// carried in [`Fact::field_links`]; served text is never reinterpreted.
    /// Graph and search use this same read of the claim's field links.
    pub fn field_handles(&self) -> Vec<EntityId> {
        self.field_links.values().flatten().cloned().collect()
    }

    /// **Whether this claim's own span covers a day** — the read a window
    /// asking about `happened_at` needs, because a span is not one date to
    /// compare against, it is every date from [`ClaimAttributes::happened_at`] through
    /// [`ClaimAttributes::happened_through`].
    ///
    /// A single-day claim (`happened_through` absent) covers only that day,
    /// exactly as it always has. A claim that says nothing about when the
    /// thing happened covers nothing — there is no date here to ask about.
    pub fn happened_covers(&self, day: Date) -> bool {
        match (
            self.attributes.happened_at,
            self.attributes.happened_through,
        ) {
            (Some(start), Some(end)) => start <= day && day <= end,
            (Some(start), None) => start == day,
            (None, _) => false,
        }
    }

    /// Whether this record IS a retraction — the question [`check_retractable`]
    /// asks to refuse retracting one.
    ///
    /// **Read off the key jojobot writes**, which is the key no caller may
    /// write: the marker cannot be forged, where a class name a writer chose
    /// could be typed by anybody.
    pub fn is_retraction(&self) -> bool {
        self.fields.contains_key(RETRACTS)
    }

    /// The address this retraction takes back, if it is one.
    pub fn retracts(&self) -> Option<&str> {
        self.fields.get(RETRACTS).map(String::as_str)
    }
}

impl Fact {
    /// This fact's global address — returned with every read precisely so the
    /// caller can turn around and edit it.
    pub fn address(&self) -> FactAddress {
        FactAddress::new(self.home.clone(), self.id.clone())
    }
}
