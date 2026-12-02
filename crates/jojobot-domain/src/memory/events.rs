//! The typed history of a thing: versions, claim writes, retractions, merges, and the answers a write returns.

use super::*;

/// **What an entity's own row held after one write of it** — the keys the
/// `entity` row carries, as that write left them. Aliases are the whole set in
/// order, and `prose` the whole page.
///
/// `parent` and `merged_into` name the thing as it is called now, not as the
/// write held it, because everything that points at a thing stores its
/// permanent id and a rename must not leave an old version naming a handle
/// nothing answers to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntitySnapshot {
    /// The kind, as a token.
    pub kind: String,
    /// The display name.
    pub name: String,
    /// Where the entity came from.
    pub source: String,
    /// The cross-link to the task layer, when there was one.
    pub crm: Option<String>,
    /// The entity this one sat under.
    pub parent: Option<EntityId>,
    /// The boot tier, as a token.
    pub boot: String,
    /// Why it was archived, while it was.
    pub archived_reason: Option<String>,
    /// When it was archived, while it was.
    pub archived_at: Option<String>,
    /// The entity it was folded into, once it was.
    pub merged_into: Option<EntityId>,
    /// Every other name it answered to.
    pub aliases: Vec<String>,
    /// The page: everything neither metadata nor claims.
    pub prose: String,
}

/// **One write of an entity's own row**, as the store kept it.
///
/// Mirrors [`ClaimWrite`]: the same ordinal counted from one, the moment the
/// write happened, the session that made it. The entity row stays the
/// projection and answers every current read; this is what that projection
/// leaves out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntityVersion {
    /// **Which write this is, counting from one.**
    pub ordinal: usize,
    /// **The thing that wrote this version**, by the handle it answers to now.
    /// A thing's history holds the versions of every thing folded into it, and
    /// this tells which thing each one is.
    pub thing: EntityId,
    /// **When this write happened.**
    pub written_at: Option<jiff::Timestamp>,
    /// **The session that made this write**, when one did and the store kept
    /// it. `None` for a write no session made, and for one kept before the
    /// column existed.
    pub session: Option<String>,
    /// **What the row held after this write.** `None` for a write kept before
    /// the snapshot existed: the earlier values are gone, and nothing fills
    /// them in.
    pub snapshot: Option<EntitySnapshot>,
}

/// **One write of one claim — the substrate a claim read projects from.**
///
/// A claim's own row is a projection: every write of it is kept, and the claim
/// is its newest write. This is one of those writes, and a chain of them is
/// what a claim used to say before somebody corrected it.
///
/// **The address is the RECORD**, where a [`FieldWrite`]'s is the thing and the
/// key. A key's writes are counted across every record that touched it; a
/// claim's writes belong to one claim.
///
/// **A write says when it happened**, which is not when the claim first
/// entered the store: a claim taken in last April and corrected in September
/// has one first-recorded moment and two writes made months apart. Both
/// questions are real and each is answered by its own field —
/// [`Fact::inserted_at`] for the claim, [`ClaimWrite::written_at`] for the
/// write.
///
/// ⚠️ **It does not carry the record's fields.** Those are versioned by their
/// own substrate and by nothing here, so a claim's write reporting them would
/// report today's keys against words from a year ago.
///
/// **It carries [`Fact::refs`] and [`Fact::stands_for`] as each write had
/// them.** The tables that answer a current read hold current state only, so
/// each write keeps its own copy, and a write kept before the store did that
/// carries `None` rather than today's value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaimWrite {
    /// **Which write this is, counting from one.** The first write is what the
    /// claim first said, and the highest is what it says now.
    pub ordinal: usize,
    /// **When this write happened.**
    ///
    /// `None` for a write kept before the substrate recorded one — which is
    /// every write an older build appended. **It is left empty rather than
    /// filled from the claim**: a moment copied off the claim would report a
    /// year of corrections as one instant, and a wrong field is worse than an
    /// absent one.
    pub written_at: Option<jiff::Timestamp>,
    /// **The session that made this write**, when one did and the store kept
    /// it. `None` for a write kept before the column existed, and for a write
    /// no session made. The first write's session is the one
    /// [`settle_rewrite`] compares with.
    pub session: Option<String>,
    /// **The bot that made this write**, recorded at the write, beside the run. A
    /// run that has written nothing yet is behind no session row, so the bot is
    /// kept here and not found through the run. `None` for a write kept before the
    /// column existed, which is read through its run.
    pub bot: Option<EntityId>,
    /// What the claim said, at this write.
    pub content: String,
    /// What it said underneath, at this write.
    pub details: Option<String>,
    /// Who backed it then. A claim promoted from a guess to the operator's own
    /// word changes this, and the chain is where that shows.
    pub provenance: Provenance,
    /// How sure anybody was then.
    pub standing: Standing,
    /// Whether it stood then. Archiving is a write like any other, so the
    /// write that archived a claim is in the chain rather than beside it.
    pub status: FactStatus,
    /// The day the claim was made, as this write had it.
    pub recorded_at: Date,
    /// **The day the thing happened, as this write had it** — absent when this
    /// write said nothing about it.
    ///
    /// Versioned like everything else the write carries, or a claim that gained
    /// an event day in a later edit would read as one that always had it, and
    /// correcting a guessed day would read as correcting nothing.
    pub happened_at: Option<Date>,
    /// **The far end of the span, as this write had it** — see
    /// [`Fact::happened_through`]. Versioned for the same reason
    /// `happened_at` is.
    pub happened_through: Option<Date>,
    /// The edge it drew then, if it drew one.
    pub edge: Option<Edge>,
    /// What it was worked out from, as this write had it.
    pub derived_from: Option<FactAddress>,
    /// When somebody was to look at it again, as this write had it.
    pub stale_after: Option<Date>,
    /// **The receipt the claim carried at this write**, if it carried one.
    pub receipt: Option<Receipt>,
    /// **The app mark the claim carried at this write**, if it carried one.
    pub app_stamp: Option<crate::app::AppStamp>,
    /// **The entities the record pointed at, as this write had them** — see
    /// [`Fact::refs`]. `None` is "the log does not hold what this write pointed
    /// at": a write the claims import made with an empty list. `Some` of an empty
    /// list says the write pointed at nothing.
    pub refs: Option<Vec<EntityId>>,
    /// **The claims the record stood for, as this write had them** — see
    /// [`Fact::stands_for`]. `None` and `Some` of an empty list differ as they
    /// do for [`ClaimWrite::refs`].
    pub stands_for: Option<Vec<FactAddress>>,
}

impl ClaimWrite {
    /// **This write, read off a claim as it stands.** The whole claim is what a
    /// write carries, so a store appending one has nothing to choose.
    ///
    /// **The moment is handed in rather than read here**, because this stays a
    /// function of its arguments: a store stamps the write it is appending, and
    /// a store reading one back hands over what it kept.
    pub fn of(fact: &Fact, ordinal: usize, written_at: Option<jiff::Timestamp>) -> Self {
        ClaimWrite {
            ordinal,
            written_at,
            session: None,
            bot: None,
            content: fact.content.clone(),
            details: fact.details.clone(),
            provenance: fact.provenance,
            standing: fact.standing,
            status: fact.status,
            recorded_at: fact.recorded_at,
            happened_at: fact.happened_at,
            happened_through: fact.happened_through,
            edge: fact.edge.clone(),
            derived_from: fact.derived_from.clone(),
            stale_after: fact.stale_after,
            receipt: fact.receipt.clone(),
            app_stamp: fact.app_stamp.clone(),
            refs: Some(fact.refs.clone()),
            stands_for: Some(fact.stands_for.clone()),
        }
    }
}

/// **What a retraction leaves behind: two rows, and both come back.**
///
/// The marked record and the account of why it was marked are one answer,
/// because they are one story — handing back only the mark would leave the
/// caller holding a record it could not explain, and handing back only the
/// account would not prove the mark landed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Retraction {
    /// The row that was taken back: same id, same content, same place, now
    /// carrying [`FactStatus::Retracted`].
    pub retracted: Fact,
    /// The retraction itself — a dated event naming what it takes back.
    pub record: Fact,
}

/// **What a merge did** — the survivor as it now stands, the handle that was
/// folded into it, and the dated account of the act.
///
/// The account is a claim like any other, written on the survivor: a merge is
/// the one act here that genuinely destroys structure, so what happened has to
/// be readable from the thing it happened to, long after anybody remembers
/// doing it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Merge {
    /// The thing that survived, as it stands after the fold.
    pub survivor: Entity,
    /// **The handle that was folded away.** Its row is still there, marked, and
    /// still resolves — see [`Entity::merged_into`].
    pub folded: EntityId,
    /// The dated account of the act, written on the survivor.
    pub record: Fact,
    /// How many claims are served from the survivor now. **Zero is an ordinary answer** — folding an
    /// empty duplicate is exactly the repair this verb exists for.
    pub rehomed: usize,
}

/// **A merge as an appended event** (decision log 292, card 2248): which thing
/// was folded into which, when, in which run, and where each of the folded
/// thing's claims went. The event is written with the fold and never changes.
///
/// A claim's address is local to the thing that holds it, so both sides own an
/// `f1`; the folded thing's claims therefore take new numbers under the
/// survivor, and [`MergeEvent::claims`] is the map from the old number to the new
/// one. [`Memory::moved_address`] reads it, so an address handed out before the
/// merge still names its claim afterwards.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergeEvent {
    /// The handle that was folded away, as it is served today.
    pub folded: EntityId,
    /// The handle that survived, as it is served today.
    pub survivor: EntityId,
    /// When the fold landed.
    pub merged_at: jiff::Timestamp,
    /// The run that made the merge, when it had one.
    pub session: Option<String>,
    /// Each claim the folded thing held: its local id there, then its local id
    /// under the survivor. Oldest first.
    pub claims: Vec<(FactId, FactId)>,
}

/// **Name on each survivor the things that were folded into it.** A merge carries
/// no name: the folded thing keeps its own, and the survivor answers to them
/// because the stores set [`Entity::folded_names`] from the folds when they list.
/// The names come in the handle order of the folded things, each with its display
/// name first and then its aliases, so every store gives the same order. A name the survivor already answers to is
/// left out, compared without regard to case, and so is a name repeated within
/// the list. A thing that was itself folded away is named for nobody. Shared by
/// every store so a fold gives the same answer in each.
pub fn with_folded_names(entities: &mut [Entity]) -> Result<(), claim_walk::MergeLoop> {
    let mut survivors: Vec<EntityId> = Vec::new();
    for row in entities.iter() {
        if let Some(into) = &row.merged_into
            && !survivors.contains(into)
        {
            survivors.push(into.clone());
        }
    }
    for survivor in survivors {
        let mut folded = folded_into(&survivor, entities)?;
        // One order in every store, whatever order the rows were listed in.
        folded.sort();
        let named: Vec<String> = {
            let Some(own) = entities
                .iter()
                .find(|row| row.id == survivor && row.merged_into.is_none())
            else {
                continue;
            };
            let mut seen: Vec<String> = std::iter::once(own.name.as_str())
                .chain(own.aliases.iter().map(String::as_str))
                .map(str::to_lowercase)
                .collect();
            let mut named = Vec::new();
            for id in &folded {
                let Some(row) = entities.iter().find(|row| &row.id == id) else {
                    continue;
                };
                for name in
                    std::iter::once(row.name.as_str()).chain(row.aliases.iter().map(String::as_str))
                {
                    let key = name.to_lowercase();
                    if !seen.contains(&key) {
                        seen.push(key);
                        named.push(name.to_string());
                    }
                }
            }
            named
        };
        if let Some(row) = entities.iter_mut().find(|row| row.id == survivor) {
            row.folded_names = named;
        }
    }
    Ok(())
}

/// The result of a write that names an entity: it either happened, or the write
/// guard stopped it and is asking. Modelled as a value rather than an error so
/// every caller has to face the question — a blocked write is a decision the AI
/// owes, not a failure to log and move past.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Guarded<T> {
    /// No suspicion, or the caller had already resolved it: this is the record.
    Written(T),
    /// **Nothing was written.** The way out depends on the gate: a creation or a
    /// rename takes one of the candidates or the token this refusal minted
    /// (which never clears an exact handle); a write that only *names* an entity
    /// takes an existing handle or an [`add_entity`](Memory::add_entity) first,
    /// because it cannot create one. `candidates` may be empty — an unrecognized
    /// handle is blocked whether or not anything resembles it.
    Blocked {
        /// The handle the caller tried to write.
        attempted: EntityId,
        /// What the guard found, strongest first.
        candidates: Vec<guard::EntityMatch>,
    },
}

impl<T> Guarded<T> {
    /// The written record, or `None` if the guard blocked the write.
    pub fn written(self) -> Option<T> {
        match self {
            Guarded::Written(v) => Some(v),
            Guarded::Blocked { .. } => None,
        }
    }
}

/// **What a write already produced, when [`MemoryError::FoldBehind`] carries
/// it instead of returning it directly.**
///
/// The refresh that runs after a write can fail without the write itself
/// having failed — the row already landed in the store before the refresh
/// is attempted. `Landed` is what lets [`MemoryError::FoldBehind`] hand that
/// row back instead of discarding it: one variant per write this can happen
/// to, holding exactly what that write would otherwise have returned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Landed {
    /// What [`Memory::capture`] or [`Memory::update_fact`] wrote.
    Fact(Box<Fact>),
    /// The captures of one call, committed together.
    Facts(Vec<Fact>),
    /// What [`Memory::add_entity_with_first_claim`] or
    /// [`Memory::update_entity_with_claim`] wrote: the thing and its claim.
    Creation(Box<(Entity, Fact)>),
    /// What [`Memory::retract`] wrote.
    Retraction(Box<Retraction>),
    /// What [`Memory::merge`] did.
    Merge(Box<Merge>),
}

/// **What [`Memory::write_summary`] answers, when a store can answer it.**
///
/// Two counts and two moments — one pair per table a refresh has to read in
/// full when it cannot trust this instead. Equal to the summary a caller
/// cached from an earlier call, it means nothing has been written to either
/// table since; different, in either half, means something has.
///
/// **Coarser than the tables it summarises, on purpose.** It says nothing
/// about which entity or which claim changed, only that the store as a
/// whole did or did not — a refresh that skips a read skips all of it or
/// none of it, so a finer answer would buy nothing here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteSummary {
    /// How many entity writes the store has kept, and the latest one's
    /// moment — `None` when there have been none yet.
    pub entities: (i64, Option<jiff::Timestamp>),
    /// The same pair, for fact writes.
    pub facts: (i64, Option<jiff::Timestamp>),
    /// **The entity table's own content, hashed — never derived from
    /// `entities` above.** `entity_write` is written only on the path THIS
    /// application takes; a row removed or edited directly against the
    /// table it mirrors changes neither its count nor its latest moment,
    /// so a signal built from it alone cannot see rule 60's own supported
    /// path for a record to leave. `None` from a store with no cheap way
    /// to ask the table itself, which is what every store answered before
    /// this field existed.
    pub entity_hash: Option<String>,
    /// The same, for the fact table.
    pub fact_hash: Option<String>,
}

/// **What a set of texts asks to know about**: the badges of the stored marks they hold
/// and the handles they name, typed or bare. The one question a mention layer puts to the
/// store before it renders or resolves, in place of the whole roster.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Wanted {
    /// The badge of each stored mark.
    pub badges: std::collections::BTreeSet<String>,
    /// Each handle a text names, a numbered address included.
    pub handles: std::collections::BTreeSet<EntityId>,
}

impl Wanted {
    /// Whether the texts hold nothing a store could answer.
    pub fn is_empty(&self) -> bool {
        self.badges.is_empty() && self.handles.is_empty()
    }

    /// Ask for what another set of texts holds too.
    pub fn extend(&mut self, other: Wanted) {
        self.badges.extend(other.badges);
        self.handles.extend(other.handles);
    }
}

/// **What [`Memory::names`] answers**, in the shape the pure renderers take.
#[derive(Debug, Clone, Default)]
pub struct Names {
    /// The entity each wanted badge reads as, with every entity its forwarding chain
    /// reaches; the entity each wanted handle wears now; and the numbering marker of
    /// each numbered collection a wanted address names.
    pub known: Vec<Entity>,
    /// Write bindings for numbered or former addresses, including their numbering
    /// markers. A read leaves them out.
    pub members: Vec<Entity>,
    /// The wanted handles and numbered addresses that name nothing.
    pub missed: Vec<EntityId>,
    /// The State's suggestions for a missed address.
    pub offers: mention::Offers,
}
