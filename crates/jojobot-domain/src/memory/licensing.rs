//! Who may write which key: the guarded-key table, the chart a license walks, and the refusals that follow.

use super::*;

/// **The key a bot's own capacity is read from** — an ordinary field, folded
/// like any other. No bot carries one until somebody writes it, and a bot
/// with none is uncapped: the same "nothing computes without the key" rule
/// every other carrier in this store already follows.
pub const THOUGHT_CAPACITY: &str = "thought_capacity";

/// **The key a thought's own body cap is read from** — folded exactly like
/// [`THOUGHT_CAPACITY`], on the container that holds the room rather than on
/// the thought itself. A container that writes it is bound by it wherever
/// it is set. A container that never wrote it is bound by
/// [`DEFAULT_THOUGHT_BODY_CAP`] only if it carries a [`THOUGHT_CAPACITY`]:
/// the default is part of what a capacity means, never a rule on a thing
/// that has no room.
pub const THOUGHT_BODY_CAP: &str = "thought_body_cap";

/// **The cap a container's room enforces when it carries a
/// [`THOUGHT_CAPACITY`] and has never written [`THOUGHT_BODY_CAP`] of its
/// own.** The operator's choice, not a structural constant — a container may
/// still widen or narrow it, subject to the same self-ceiling rule
/// [`THOUGHT_CAPACITY`] carries.
pub const DEFAULT_THOUGHT_BODY_CAP: usize = 200;

/// **The key a bot's own boot seats are read from** — an ordinary field,
/// folded like [`THOUGHT_CAPACITY`]. It is how many of the bot's marked rules
/// one boot carries. A bot with none carries [`crate::text::CARRIED_RULES`].
pub const RULE_SEATS: &str = "rule_seats";

/// **How many seats a bot's boot has**, from the fields it folds to. A value
/// that is not a whole number above zero reads as no key at all, so a bot
/// never boots with nothing because of a mistyped number.
pub fn rule_seats_of(fields: &BTreeMap<String, String>) -> usize {
    fields
        .get(RULE_SEATS)
        .and_then(|held| held.trim().parse::<usize>().ok())
        .filter(|seats| *seats > 0)
        .unwrap_or(crate::text::CARRIED_RULES)
}

/// **The key naming the role a bot claims at every boot.** An ordinary field,
/// folded like [`RULE_SEATS`]. A boot that names no `claim` claims this role
/// as if it had; a bot with none boots as it always did. A bot cannot give
/// itself a role, for the reason it cannot raise its own ceiling.
pub const CLAIMS_ROLE: &str = "claims_role";

/// **The key a bot's own ageing threshold is read from** — an ordinary field,
/// folded like [`THOUGHT_CAPACITY`], on the thing that holds the room. It is
/// how many runs a thought may go untouched before it ages out of the count.
/// A bot with none ages on [`AGES_AFTER_RUNS`]. A bot cannot set its own, for
/// the reason it cannot raise its own capacity: a ceiling that its holder can
/// move is no ceiling.
pub const THOUGHT_AGES_AFTER_RUNS: &str = "thought_ages_after_runs";

/// **How many runs a thought may go untouched on this bot's room**, from the
/// fields it folds to. A value that is not a whole number above zero reads as
/// no key at all, so a mistyped setting never ages every thought at once.
pub fn ages_after_runs_of(fields: &BTreeMap<String, String>) -> usize {
    ages_after_runs_setting(fields).unwrap_or(AGES_AFTER_RUNS)
}

/// **The bot's own setting, when it holds a usable one.** `None` is "ages on
/// the default", and a caller that must say where the number came from asks
/// this instead of [`ages_after_runs_of`].
pub fn ages_after_runs_setting(fields: &BTreeMap<String, String>) -> Option<usize> {
    fields
        .get(THOUGHT_AGES_AFTER_RUNS)
        .and_then(|held| held.trim().parse::<usize>().ok())
        .filter(|runs| *runs > 0)
}

/// **Who may write a key, relative to the thing it is written about.** A key
/// the build ships declares one of these, and one predicate
/// ([`refuses_unlicensed_write`] and its two twins) judges every write against
/// it. There is no second mechanism: a key that needs a new relation adds an
/// arm here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MayWrite {
    /// **Only the thing itself.** A bot's own account of itself.
    Subject,
    /// **Only a different identity.** The thing a key binds cannot write it: a
    /// ceiling only holds if raising it costs something other than asking.
    DifferentIdentity,
    /// **Only a bot above the thing on its chain.**
    Ancestor,
    /// **The chart's own relation.** A managed bot is moved only by its chain;
    /// an unmanaged leaf is adopted only by the operator's assistant. A chart
    /// head places itself. Nobody puts a thing under its own report, whoever
    /// asks (decision log 381).
    Superior,
    /// **On a thread: only a bot above the bots that write into it; on anything
    /// else: only a different identity.** A thread's ceiling binds the bots that
    /// write into it, by a thought or by a live record, and a ceiling holds only if raising it
    /// costs those bots something other than asking. So none of them sets it, and
    /// a bot above one of them on the chart does. A thread nobody has written into
    /// binds nobody yet, so any bot sets its first ceiling. A write that read no
    /// chart is one nobody may make, as for the other chart relations.
    ///
    /// **A record ceiling binds the bots that wrote the records of any thing**,
    /// not only a thread's thoughts: a caller that read those bots into the
    /// lineage's `writers` has the same rule applied to a thing of any kind, and
    /// a caller that did not has the different-identity rule off a thread.
    WritersSuperior,
    /// On the named record, only a chart head may write, including the first value.
    Head {
        /// The record this rule guards.
        on: &'static str,
    },
    /// **On the record `on` names: anybody while the key is unheld; once it is
    /// held, only the bot that heads the chart.** A key every instance needs
    /// once, whose first writer cannot be told from any other bot, and whose
    /// later value decides where mail lands. A bot heads the chart when nothing
    /// is above it and something reports to it. With nobody at the head, a held
    /// value is changed by nobody (rule 349: the way forward is a head, and the
    /// refusal says so). **On any other record the key is nobody's business**:
    /// the same word may mean something else on another thing.
    HeadOnceHeld {
        /// The handle of the one record this applies to.
        on: &'static str,
    },
    /// **On a bot request: only a bot above its target, and the target never
    /// moves.** On anything else the key is nobody's business, because the same
    /// word may mean something else there ([`bot_request`]).
    RequestSpec,
    /// **On a bot request: no bot.** The app named in the request's
    /// `bound_app` writes it, through its own grant ([`bot_request`]).
    RequestStatus,
    /// **On a bot request: nobody.** jojobot works it out from each write of the
    /// spec ([`bot_request`]).
    RequestGeneration,
}

/// **A key the build guards, and who may write it.** The table is the build's
/// own and nothing a caller can reach: a declaration an MCP call could make
/// would let a bot lock the others out of a key (rule 360).
#[derive(Debug, Clone, Copy)]
pub struct GuardedKey {
    /// The key, as it is spelled on a record.
    pub key: &'static str,
    /// Who may write it, relative to the thing it is written about.
    pub may: MayWrite,
}

/// **The key a bot's manager is written under.** The chart is a chain of these.
pub const REPORTS_TO: &str = "reports_to";

/// **The release notes a bot has been told**, by id, a comma list on the bot. Only
/// jojobot writes it: the start pass after a note reaches the bot's box, and the
/// creation of a bot, which is told every note its build ships (rule 493). It lives
/// on the bot rather than in the box, so a quarantine or a box repair cannot undo
/// it. The spelling is stored and nothing outside this process declares it.
pub const RELEASE_NOTES_TOLD: &str = "release_notes_told";

/// **The key that names the operator**, on the instance's own record. It decides
/// whose box operator mail lands in. The spelling is stored in a fields bag and
/// nothing outside this process declares it, so a case pins the literal.
pub const OPERATOR: &str = "operator";

/// The instance list of bots permitted to post to its operator.
pub const OPERATOR_POSTERS: &str = "operator_posters";

/// **The identity the build ships and every instance boots**, the operator's
/// assistant. The handle is written whole because the bright-line gate reads
/// handle-shaped text. The spelling is a handle nothing outside this process
/// declares, so a case pins the literal.
pub const ASSISTANT: &str = "bot:assistant";

/// **Whether this writer is the operator's assistant**, which adopts unmanaged
/// bots and is exempt from the container writers' rule ([`MayWrite::WritersSuperior`]).
pub fn is_the_assistant(writer: &EntityId) -> bool {
    writer.as_str() == ASSISTANT
}

/// **The one bot exempt from the writers' rule on `key`**: the assistant on a
/// record ceiling (rule 383), and nobody on any other key. The licence and the
/// refusals that name who may both read it, so the two cannot disagree (rule
/// 498).
pub fn exempt_from_the_writers(key: &str) -> Option<&'static str> {
    (key == capacity::RECORD_CAPACITY).then_some(ASSISTANT)
}

/// **The record the instance holds about itself**, the one [`OPERATOR`] is
/// guarded on. The spelling is a handle a person typed once, and nothing outside
/// this process declares it, so a case pins the literal.
pub const INSTANCE_RECORD: &str = "topic:instance";

/// **The keys this build guards.** Its own room's capacity, its own thoughts'
/// body cap, how long a thought of its own may go untouched, its own boot seats
/// and the role its boot claims: each binds the thing it is read off, so each
/// is a different-identity key. The capacity, the record capacity and the ageing
/// of a thread are the exceptions: they bind the bots that write into the
/// thread, so each is written by a bot above one of them. The record capacity
/// binds the same way on any other kind that carries it. And the chart: who a bot reports to is changed only by a
/// superior. And who the operator is:
/// named by any bot while nobody is, changed afterwards only by the head of the
/// chart.
pub const GUARDED_KEYS: [GuardedKey; 20] = [
    GuardedKey {
        key: THOUGHT_CAPACITY,
        may: MayWrite::WritersSuperior,
    },
    GuardedKey {
        key: capacity::RECORD_CAPACITY,
        may: MayWrite::WritersSuperior,
    },
    GuardedKey {
        key: THOUGHT_BODY_CAP,
        may: MayWrite::DifferentIdentity,
    },
    GuardedKey {
        key: THOUGHT_AGES_AFTER_RUNS,
        may: MayWrite::WritersSuperior,
    },
    GuardedKey {
        key: RULE_SEATS,
        may: MayWrite::DifferentIdentity,
    },
    GuardedKey {
        key: CLAIMS_ROLE,
        may: MayWrite::DifferentIdentity,
    },
    // A bot says its role claims need an agent. Like `claims_role` it binds the
    // bot it is written on, so that bot cannot write it.
    GuardedKey {
        key: crate::session::role_agent::REQUIRES_AGENT,
        may: MayWrite::DifferentIdentity,
    },
    GuardedKey {
        key: REPORTS_TO,
        may: MayWrite::Superior,
    },
    GuardedKey {
        key: OPERATOR_POSTERS,
        may: MayWrite::Head {
            on: INSTANCE_RECORD,
        },
    },
    GuardedKey {
        key: OPERATOR,
        may: MayWrite::HeadOnceHeld {
            on: INSTANCE_RECORD,
        },
    },
    GuardedKey {
        key: bot_request::TARGET_BOT,
        may: MayWrite::RequestSpec,
    },
    GuardedKey {
        key: bot_request::DESIRED,
        may: MayWrite::RequestSpec,
    },
    GuardedKey {
        key: bot_request::MACHINE,
        may: MayWrite::RequestSpec,
    },
    GuardedKey {
        key: bot_request::MODEL,
        may: MayWrite::RequestSpec,
    },
    GuardedKey {
        key: bot_request::BOUND_APP,
        may: MayWrite::RequestSpec,
    },
    GuardedKey {
        key: bot_request::GENERATION,
        may: MayWrite::RequestGeneration,
    },
    GuardedKey {
        key: bot_request::OBSERVED_STATE,
        may: MayWrite::RequestStatus,
    },
    GuardedKey {
        key: bot_request::OBSERVED_GENERATION,
        may: MayWrite::RequestStatus,
    },
    GuardedKey {
        key: bot_request::RUNTIME_REF,
        may: MayWrite::RequestStatus,
    },
    GuardedKey {
        key: bot_request::LAST_RESULT,
        may: MayWrite::RequestStatus,
    },
];

/// **Whether a fold, served as handles, names `subject` as its manager.** The
/// one comparison every store's question "does anything report to this" makes,
/// so the stores cannot come to disagree about what a report is.
pub fn reports_to(fold: &BTreeMap<String, String>, subject: &EntityId) -> bool {
    fold.get(REPORTS_TO)
        .is_some_and(|manager| manager.trim() == subject.as_str())
}

/// **The guarded keys that bind a ceiling or the chart on every kind**, which
/// are all of them but the rows that guard a bot request. Those mean something
/// on a request alone, so a record that sets one is no setting of a ceiling.
pub fn ceiling_keys() -> impl Iterator<Item = &'static GuardedKey> {
    GUARDED_KEYS.iter().filter(|rule| {
        !matches!(
            rule.may,
            MayWrite::RequestSpec | MayWrite::RequestStatus | MayWrite::RequestGeneration
        )
    })
}

/// **The bots that have written a thought into `thread`**, read off the claims
/// the bots hold: one on the bot that draws a `connection` edge at the thread,
/// that the bot wrote itself ([`Fact::written_by_another`]), whatever has become
/// of it. Nearest-written first, each once. The one reading
/// every store's [`Lineage::writers`] comes from.
pub fn writers_in(thread: &EntityId, claims: &[Fact]) -> Vec<EntityId> {
    let mut writers: Vec<EntityId> = Vec::new();
    for claim in claims {
        let points_at_it = claim
            .edge
            .as_ref()
            .is_some_and(|edge| edge.shape == EdgeShape::Connection && &edge.object == thread);
        if points_at_it
            && !claim.written_by_another
            && claim.home.kind() == Some(EntityKind::BOT)
            && !writers.contains(&claim.home)
        {
            writers.push(claim.home.clone());
        }
    }
    writers
}

/// **How far up a chain is read.** A chart deeper than this is a loop or a
/// mistake, and a read that ran on would never return.
pub const MAX_CHAIN: usize = 32;

/// **The chart around a write**, read by whoever makes it: the bots above the
/// thing, the manager the write names, and the bots above that one. Built only
/// for a write that touches a key whose relation needs it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Lineage {
    /// The subject is being created; existing subjects are adopted, not created.
    pub creating: bool,
    /// The bots above the thing on its chain, nearest first.
    pub above: Vec<EntityId>,
    /// The manager the write names, if it names one.
    pub named: Option<EntityId>,
    /// The bots above `named` on its chain, nearest first.
    pub above_named: Vec<EntityId>,
    /// Whether another thing reports to the subject, making it a chart head
    /// when it has no manager. Asked only when giving an unmanaged thing a manager.
    pub has_reports: bool,
    /// **The guarded keys the subject holds now.** Read for a write that touches
    /// a key whose relation asks whether it is already held.
    pub holds: std::collections::BTreeSet<String>,
    /// **The bots that head the chart**: nothing above them, and something
    /// reports to them. Read only for a write whose subject holds a key only the
    /// head may change, because that is the one question that asks, and it is
    /// what a refusal names.
    pub heads: Vec<EntityId>,
    /// **The bots that write into the subject**, decided once by
    /// [`thread_writers`]: those that kept a thought in a thread (a claim on the
    /// bot that draws a `connection` edge at it, whatever its status, because
    /// archiving a thought is how a full room makes way and must not free the bot
    /// from the ceiling), and those that wrote a live record of the subject.
    pub writers: Vec<EntityId>,
    /// **The bots above any of [`writers`](Self::writers) on their chains.**
    pub above_writers: Vec<EntityId>,
}

/// What a write is judged against when its key's relation needs the chart.
/// `None` is "not read", which such a key treats as "nobody may": a write that
/// forgot to read the lineage fails closed.
pub type Managers<'a> = Option<&'a Lineage>;

/// **A walk up a chain, one read at a time.** The caller reads the manager of
/// [`at`](Self::at), hands it to [`step`](Self::step), and repeats until `at`
/// is `None`. The walk owns the parts that must not differ between the three
/// places that read a chart: it stops at a loop, at a value that is no handle
/// and at [`MAX_CHAIN`].
pub struct ChainWalk {
    seen: Vec<EntityId>,
    at: Option<EntityId>,
}

impl ChainWalk {
    /// Start below `start`: the first read is `start`'s own manager.
    pub fn from(start: &EntityId) -> ChainWalk {
        ChainWalk {
            seen: vec![start.clone()],
            at: Some(start.clone()),
        }
    }

    /// The bot whose manager is read next, or `None` when the walk is over.
    pub fn at(&self) -> Option<&EntityId> {
        self.at.as_ref()
    }

    /// Take the manager just read for [`at`](Self::at): the value of its
    /// `reports_to`, if it has one.
    pub fn step(&mut self, held: Option<&str>) {
        self.at = held
            .and_then(manager_in)
            .filter(|next| !self.seen.contains(next))
            .filter(|_| self.seen.len() <= MAX_CHAIN);
        if let Some(next) = &self.at {
            self.seen.push(next.clone());
        }
    }

    /// The bots above the start, nearest first.
    pub fn above(self) -> Vec<EntityId> {
        self.seen.into_iter().skip(1).collect()
    }
}

/// **The manager a `reports_to` value names**, when it names one.
pub fn manager_in(value: &str) -> Option<EntityId> {
    let named = EntityId(value.trim().to_string());
    validate_form(&named).is_ok().then_some(named)
}

/// **Whether a write touches a key whose relation needs the chart read**, and
/// the manager it names, if it names one. `Some` means the caller has to build
/// a [`Lineage`] before asking; `None` means none of the keys here need one.
pub fn chart_wanted(
    subject: &EntityId,
    keys: &[&GuardedKey],
    written: &BTreeMap<String, String>,
) -> Option<Option<EntityId>> {
    keys.iter()
        .any(|rule| {
            matches!(
                rule.may,
                MayWrite::Ancestor
                    | MayWrite::Superior
                    | MayWrite::Head { .. }
                    | MayWrite::HeadOnceHeld { .. }
                    | MayWrite::WritersSuperior
                    | MayWrite::RequestSpec
            )
        })
        .then(|| {
            // **A request has no manager of its own, so the bot it names is its
            // target and nothing else**: a `reports_to` beside it would pick the
            // chain that judges the target.
            let named = match bot_request::is_request(subject) {
                true => written.get(bot_request::TARGET_BOT),
                false => written
                    .get(REPORTS_TO)
                    .or_else(|| written.get(bot_request::TARGET_BOT)),
            };
            named.and_then(|value| manager_in(value))
        })
}

/// **The guarded keys a fold holds now**: a key with a value that is not blank.
/// The one reading every store's [`Lineage::holds`] comes from, so they cannot
/// come to disagree about what "held" means.
pub fn held_guarded_keys(fold: &BTreeMap<String, String>) -> std::collections::BTreeSet<String> {
    GUARDED_KEYS
        .iter()
        .filter(|rule| fold.get(rule.key).is_some_and(|v| !v.trim().is_empty()))
        .map(|rule| rule.key.to_string())
        .collect()
}

/// **Whether the bots that head the chart must be read** for a subject that
/// holds `holds`: some key it holds is one only the head may change.
/// A head-only key needs that answer before its first value too.
pub fn heads_wanted(subject: &EntityId, holds: &std::collections::BTreeSet<String>) -> bool {
    GUARDED_KEYS.iter().any(|rule| match rule.may {
        MayWrite::Head { on } => subject.as_str() == on,
        MayWrite::HeadOnceHeld { .. } => holds.contains(rule.key),
        _ => false,
    })
}

/// **Whether a write naming `fields` needs the chart read first.**
pub fn needs_the_chart(
    subject: &EntityId,
    fields: &BTreeMap<String, String>,
) -> Option<Option<EntityId>> {
    chart_wanted(subject, &guarded_keys_in(fields), fields)
}

/// **Whether a change to the fold needs the chart read first**: some key whose
/// relation needs it is a key the change touches. The manager named is the one
/// the fold will hold afterwards.
pub fn chart_wanted_by_change(
    subject: &EntityId,
    before: &BTreeMap<String, String>,
    after: &BTreeMap<String, String>,
) -> Option<Option<EntityId>> {
    let touched: Vec<&GuardedKey> = GUARDED_KEYS
        .iter()
        .filter(|rule| before.get(rule.key) != after.get(rule.key))
        .collect();
    chart_wanted(subject, &touched, after)
}

/// **The things folded into `survivor`, directly or through other folds.** Their
/// rows stay and forward, and their names are carried onto the survivor, so they
/// are the survivor's own earlier selves. A screen of a rename against other
/// things leaves them out, or the survivor would be a near miss of itself.
/// A forwarding row that loops is the walk's [`claim_walk::MergeLoop`], by the
/// one walk in [`claim_walk`].
pub fn folded_into(
    survivor: &EntityId,
    index: &[Entity],
) -> Result<Vec<EntityId>, claim_walk::MergeLoop> {
    claim_walk::folded_into_walk(survivor.clone(), |at| {
        index
            .iter()
            .filter(|row| row.merged_into.as_ref() == Some(at))
            .map(|row| row.id.clone())
            .collect()
    })
}

/// **The keys a fold is served with the handle they name**: the manager a bot
/// reports to, and who the operator is. Each holds the permanent id of an entity,
/// and a licence is judged on handles, so two folds are only comparable once both
/// are served. Without it a resend of the value a key holds reads as a change,
/// because the stored fold names an id and the patch names the handle.
pub const SERVED_KEYS: [&str; 3] = [REPORTS_TO, OPERATOR, bot_request::TARGET_BOT];

/// **The id a stored field value names**, with the mention mark taken off. A
/// store keeps the permanent id of the entity a field names, bare under a key
/// declared a reference and behind [`mention::MARK`] under any other, and the
/// lookup that turns it into a handle is asked about the id alone.
pub(super) fn stored_id(stored: &str) -> EntityId {
    let stored = stored.trim();
    EntityId(
        stored
            .strip_prefix(mention::MARK)
            .unwrap_or(stored)
            .to_string(),
    )
}

/// **The id a served key stores**, with the mention mark taken off, for each of
/// [`SERVED_KEYS`] a fold holds.
pub fn stored_served_ids(fold: &BTreeMap<String, String>) -> Vec<EntityId> {
    SERVED_KEYS
        .iter()
        .filter_map(|key| fold.get(*key))
        .map(|stored| stored_id(stored))
        .collect()
}

/// **A fold served with its manager and its operator as the handles they answer
/// to today.** A store keeps the permanent id of the entity a field names, and
/// the chart is judged in handles, so every fold handed to a chart question passes
/// through here first, in every store. The lookup is the store's own, since only
/// it holds the table of ids; `handle_of` is asked once for each of
/// [`SERVED_KEYS`] the fold holds, with [`stored_served_ids`]. A fold that holds
/// none comes back as it was. An id that nothing wears is the lookup's to keep as
/// written.
pub fn with_manager_served(
    fold: &BTreeMap<String, String>,
    mut handle_of: impl FnMut(&EntityId) -> EntityId,
) -> BTreeMap<String, String> {
    let mut served = fold.clone();
    for key in SERVED_KEYS {
        if let Some(stored) = fold.get(key) {
            served.insert(key.to_string(), handle_of(&stored_id(stored)).to_string());
        }
    }
    served
}

/// **Why a chart write is refused.**
pub(super) enum Why {
    /// The caller is not licensed.
    NotLicensed,
    /// The write would put `subject` under one of its own reports.
    Cycle(String),
}

/// **Whether the bots that write into a thing license `caller`**: not one of them,
/// and, when there are any, above one of them on the chart.
pub(super) fn writers_license(lineage: &Lineage, caller: &EntityId) -> bool {
    !lineage.writers.contains(caller)
        && (lineage.writers.is_empty() || lineage.above_writers.contains(caller))
}

/// **Whether `caller` may write a key declared as `may` about `subject`.**
pub(super) fn licensed(
    may: MayWrite,
    key: &str,
    subject: &EntityId,
    caller: &EntityId,
    lineage: Managers,
) -> Result<(), Why> {
    let yes = match may {
        MayWrite::Subject => caller == subject,
        MayWrite::DifferentIdentity => caller != subject,
        // **Fails closed on a thread**, like the chart relations. Elsewhere the
        // key is a different identity's, except a record ceiling, which also
        // binds the bots that wrote the records of the thing when the caller
        // read them into the lineage (see `Jojobot::refuses_a_filler_widening`).
        MayWrite::WritersSuperior
            if subject.kind() != Some(EntityKind::THREAD) && key != capacity::RECORD_CAPACITY =>
        {
            caller != subject
        }
        // **The assistant is exempt from the writers' rule on a record ceiling**,
        // a thread's thought writers included, and from nothing else: a thing
        // still does not set its own ceiling.
        MayWrite::WritersSuperior if subject.kind() != Some(EntityKind::THREAD) => {
            caller != subject
                && (exempt_from_the_writers(key) == Some(caller.as_str())
                    || lineage.is_none_or(|l| writers_license(l, caller)))
        }
        MayWrite::WritersSuperior => lineage.is_some_and(|l| {
            writers_license(l, caller) || exempt_from_the_writers(key) == Some(caller.as_str())
        }),
        MayWrite::Ancestor => lineage.is_some_and(|l| l.above.contains(caller)),
        // **Fails closed**: a write that forgot to read the lineage is one
        // nobody may make, as for the other chart relations. A record the key
        // is not guarded on is nobody's business, with or without a lineage.
        MayWrite::Head { on } => {
            subject.as_str() != on || lineage.is_some_and(|l| l.heads.contains(caller))
        }
        MayWrite::HeadOnceHeld { on } => {
            subject.as_str() != on
                || lineage.is_some_and(|l| !l.holds.contains(key) || l.heads.contains(caller))
        }
        MayWrite::RequestSpec => bot_request::spec_licensed(key, subject, caller, lineage),
        MayWrite::RequestStatus | MayWrite::RequestGeneration => !bot_request::is_request(subject),
        MayWrite::Superior => {
            let Some(l) = lineage else {
                return Err(Why::NotLicensed);
            };
            // **Nobody puts a thing under its own report, whoever asks.** The
            // manager named may not be the thing, nor sit below it.
            if let Some(named) = &l.named
                && (named == subject || l.above_named.contains(subject))
            {
                return Err(Why::Cycle(named.to_string()));
            }
            match (l.above.is_empty(), &l.named) {
                // A thing with a manager: only the bots above it change that.
                (false, _) => l.above.contains(caller),
                // A head places itself. Only the operator's assistant adopts
                // an unmanaged leaf: adoption also grants its mailbox.
                (true, Some(named)) => {
                    if l.has_reports {
                        caller == subject
                    } else if l.creating {
                        caller == named || l.above_named.contains(caller)
                    } else {
                        is_the_assistant(caller)
                    }
                }
                // Nothing to change: no manager, and none named.
                (true, None) => false,
            }
        }
    };
    yes.then_some(()).ok_or(Why::NotLicensed)
}

/// **The bots that may make a write**, for a refusal to name (rule 261).
pub(super) fn who_may_write(
    may: MayWrite,
    key: &str,
    subject: &EntityId,
    lineage: Managers,
) -> Vec<String> {
    let names = |bots: &[EntityId]| bots.iter().map(ToString::to_string).collect::<Vec<_>>();
    match (may, lineage) {
        (MayWrite::Ancestor, Some(l)) => names(&l.above),
        (MayWrite::Head { .. } | MayWrite::HeadOnceHeld { .. }, Some(l)) => names(&l.heads),
        (MayWrite::WritersSuperior, Some(l)) => l
            .above_writers
            .iter()
            .filter(|bot| !l.writers.contains(bot))
            .map(ToString::to_string)
            // **The exempt bot is named unless it is the thing itself**: a thing
            // does not set its own ceiling, so naming it would name a bot the
            // licence refuses.
            .chain(
                exempt_from_the_writers(key)
                    .filter(|bot| *bot != subject.as_str())
                    .filter(|bot| !l.above_writers.iter().any(|above| above.as_str() == *bot))
                    .map(str::to_string),
            )
            .collect(),
        (MayWrite::RequestSpec, Some(l)) => bot_request::who_may_spec(key, l),
        (MayWrite::Superior, Some(l)) if !l.above.is_empty() => names(&l.above),
        // The head of a chart places itself, so it is the one the refusal names.
        (MayWrite::Superior, Some(l)) if l.has_reports && l.named.is_some() => {
            vec![subject.to_string()]
        }
        (MayWrite::Superior, Some(l)) if l.creating => l
            .named
            .iter()
            .chain(&l.above_named)
            .map(ToString::to_string)
            .collect(),
        (MayWrite::Superior, Some(l)) if l.named.is_some() => vec![ASSISTANT.to_string()],
        _ => Vec::new(),
    }
}

/// **The relation a refusal is worded for.** A key licensed to the writers'
/// superiors reads as a different identity's on anything but a thread, which is
/// how it is judged there. A record ceiling reads as the writers' when the
/// lineage names the bots that wrote the records of the thing.
pub(super) fn worded_for(may: MayWrite, subject: &str, key: &str, lineage: Managers) -> MayWrite {
    let judged_by_writers = subject.starts_with("thread:")
        || (key == capacity::RECORD_CAPACITY && lineage.is_some_and(|l| !l.writers.is_empty()));
    match may {
        MayWrite::WritersSuperior if !judged_by_writers => MayWrite::DifferentIdentity,
        other => other,
    }
}

/// **Who may write, in words**, for a refusal to name them. The bots are
/// named, and the operator never is: the assistant holds the head of the chart,
/// above every bot that has a chain.
pub(super) fn who_may(may: MayWrite, subject: &str, allowed: &[String]) -> String {
    let bots = || allowed.join(", ");
    match may {
        MayWrite::Subject => format!("only '{subject}' itself may write it"),
        MayWrite::DifferentIdentity => {
            "only a different identity may raise or lower it".to_string()
        }
        MayWrite::Head { .. } if allowed.is_empty() =>
            "only a bot that heads the chart may write it, including its first value; no bot heads the chart yet".to_string(),
        MayWrite::Head { .. } => format!("only the bot that heads the chart may write it: {}", bots()),
        MayWrite::HeadOnceHeld { .. } if allowed.is_empty() => format!(
            "it is already set on '{subject}', and only the bot that heads the chart may change \
             or remove it. No bot heads the chart yet: place a bot at the top of it, a bot with \
             reports and nothing above it, and that bot can make the change"
        ),
        MayWrite::HeadOnceHeld { .. } => format!(
            "it is already set on '{subject}', and only the bot that heads the chart may change \
             or remove it: {}",
            bots()
        ),
        MayWrite::WritersSuperior if allowed.is_empty() => format!(
            "no bot is recorded above the bots that write into '{subject}', and none of them \
             may write it: place one of them under a manager, and that manager can"
        ),
        MayWrite::WritersSuperior if allowed.iter().any(|bot| bot == ASSISTANT) => format!(
            "none of the bots that write into '{subject}' may write it, only a bot above one of \
             them or the assistant, which holds the head of the chart: {}",
            bots()
        ),
        MayWrite::WritersSuperior => format!(
            "none of the bots that write into '{subject}' may write it, only a bot above one of \
             them: {}",
            bots()
        ),
        MayWrite::RequestSpec if allowed.is_empty() => format!(
            "no bot is recorded above the target of '{subject}' to write it, or the request \
             already holds its target_bot, which is fixed once set"
        ),
        MayWrite::RequestSpec => format!(
            "only a bot above the target of '{subject}' may write it: {}",
            bots()
        ),
        MayWrite::RequestStatus => format!(
            "no bot writes it: only the app named in the bound_app of '{subject}' does, through \
             its own grant"
        ),
        MayWrite::RequestGeneration => format!(
            "no one writes it: jojobot works it out from each write of the spec of '{subject}'"
        ),
        MayWrite::Ancestor | MayWrite::Superior if allowed.is_empty() => {
            format!("no bot is recorded above '{subject}' to write it")
        }
        MayWrite::Ancestor => format!("only a bot above '{subject}' may write it: {}", bots()),
        MayWrite::Superior => format!(
            "only the bots that may place '{subject}' in the chart may write it: {}",
            bots()
        ),
    }
}

/// The text of [`MemoryError::KeyNotYours`]. The different-identity relation
/// keeps the words the four ceilings have always had.
pub(super) fn key_not_yours(subject: &str, key: &str, may: MayWrite, allowed: &[String]) -> String {
    match may {
        MayWrite::DifferentIdentity => format!(
            "'{subject}' cannot set its own {key}: only a different identity may raise or lower it"
        ),
        _ => format!(
            "'{subject}' cannot write {key}: {}",
            who_may(may, subject, allowed)
        ),
    }
}

/// The text of [`MemoryError::MergeCarriesGuardedKeys`].
pub(super) fn merge_carries(
    duplicate: &str,
    survivor: &str,
    keys: &str,
    may: MayWrite,
    allowed: &[String],
) -> String {
    match may {
        MayWrite::DifferentIdentity => format!(
            "merging '{duplicate}' into '{survivor}', the caller's own bot, would carry {keys} \
             onto it: only a different identity may set it"
        ),
        _ => format!(
            "merging '{duplicate}' into '{survivor}' would carry {keys} onto it, and {}",
            who_may(may, survivor, allowed)
        ),
    }
}

/// **The refusal for a key `caller` may not write about `subject`.**
pub(super) fn refusal(
    why: Why,
    rule: &GuardedKey,
    subject: &EntityId,
    lineage: Managers,
) -> MemoryError {
    match why {
        Why::Cycle(manager) => MemoryError::ChartCycle {
            subject: subject.to_string(),
            manager,
        },
        Why::NotLicensed => MemoryError::KeyNotYours {
            subject: subject.to_string(),
            key: rule.key.to_string(),
            may: worded_for(rule.may, subject.as_str(), rule.key, lineage),
            allowed: who_may_write(rule.may, rule.key, subject, lineage),
        },
    }
}

/// **Whether a write's own fields name a guarded key.** The cheap question a
/// caller asks before it spends a read on resolving who the write is about.
pub fn names_a_guarded_key(fields: &BTreeMap<String, String>) -> bool {
    !guarded_keys_in(fields).is_empty()
}

/// **Whether a bag of fields names a key that binds a ceiling or the chart**,
/// which is every guarded key but the rows that guard a bot request. A thought
/// that is no request and holds a request's word (`model`, `machine`) is no
/// setting of either.
pub fn names_a_ceiling_key(fields: &BTreeMap<String, String>) -> bool {
    ceiling_keys().any(|rule| fields.contains_key(rule.key))
}

/// **The guarded keys a bag of fields names**, in the table's order.
pub fn guarded_keys_in(fields: &BTreeMap<String, String>) -> Vec<&'static GuardedKey> {
    GUARDED_KEYS
        .iter()
        .filter(|rule| fields.contains_key(rule.key))
        .collect()
}

/// **A key may only be written by whom it declares.**
///
/// `subject` is who the write is about; `caller` is who is making it. A write
/// naming a guarded key in its own fields, from a caller its declaration does
/// not license, is refused — never a kind question, because the field is
/// freeform on every subject already and the only fact that matters is who is
/// setting it.
///
/// `None` is not "allowed" so much as "not this write's business": a write
/// naming no guarded key, or one its declaration licenses, has nothing here to
/// refuse.
pub fn refuses_unlicensed_write(
    subject: &EntityId,
    caller: &EntityId,
    fields: &BTreeMap<String, String>,
    lineage: Managers,
) -> Option<MemoryError> {
    refuses_unlicensed_write_by(&GUARDED_KEYS, subject, caller, fields, lineage)
}

/// [`refuses_unlicensed_write`] against a table of the caller's choosing, so a
/// case can hold every relation without the build declaring a key for each.
pub fn refuses_unlicensed_write_by(
    table: &[GuardedKey],
    subject: &EntityId,
    caller: &EntityId,
    fields: &BTreeMap<String, String>,
    lineage: Managers,
) -> Option<MemoryError> {
    table
        .iter()
        .filter(|rule| fields.contains_key(rule.key))
        .find_map(|rule| {
            licensed(rule.may, rule.key, subject, caller, lineage)
                .err()
                .map(|why| refusal(why, rule, subject, lineage))
        })
}

/// **The edit-and-retraction twin of [`refuses_unlicensed_write`].**
///
/// A fresh capture either names a guarded key in its own fields or it does not,
/// so reading the raw write is enough to judge it. An edit or a retraction is
/// different: what binds is the FOLD — the newest write of the key among active
/// records — and a write can change that without ever spelling the key in what
/// it sends. Clearing the key, writing it with surrounding whitespace the fold
/// trims away, or moving the record that carried the newest write out of the
/// fold (archiving it, retracting it) all change the fold identically to a
/// write that named the key outright, and a guard reading only the raw write
/// cannot tell any of them apart from an edit that never touched the key.
///
/// So this reads the fold on both sides of the write instead: `before` is what
/// `subject` folds to now, `after` is what it would fold to once this write
/// lands — [`stood_after`] for an edit, the same shape built by hand for a
/// retraction, since a retraction carries no [`FactPatch`] of its own. A write
/// that leaves the two answers equal is not this guard's business, whatever it
/// changed to get there.
pub fn refuses_unlicensed_change(
    subject: &EntityId,
    caller: &EntityId,
    before: &BTreeMap<String, String>,
    after: &BTreeMap<String, String>,
    lineage: Managers,
) -> Option<MemoryError> {
    refuses_unlicensed_change_by(&GUARDED_KEYS, subject, caller, before, after, lineage)
}

/// [`refuses_unlicensed_change`] against a table of the caller's choosing.
pub fn refuses_unlicensed_change_by(
    table: &[GuardedKey],
    subject: &EntityId,
    caller: &EntityId,
    before: &BTreeMap<String, String>,
    after: &BTreeMap<String, String>,
    lineage: Managers,
) -> Option<MemoryError> {
    table
        .iter()
        // **The generation moves with every change of a request's spec**, written
        // by jojobot in the same edit, so the fold changing is not a caller's
        // write of it. A caller's own copy is refused by the verb before the edit.
        .filter(|rule| rule.may != MayWrite::RequestGeneration)
        .filter(|rule| before.get(rule.key) != after.get(rule.key))
        .find_map(|rule| {
            licensed(rule.may, rule.key, subject, caller, lineage)
                .err()
                .map(|why| refusal(why, rule, subject, lineage))
        })
}

/// **A merge cannot carry a guarded key onto a thing the caller may not write
/// it on.**
///
/// A merge folds everything the duplicate holds onto the survivor, so merging a
/// thing that carries a guarded key into a survivor the caller is not licensed
/// to write it on sets that key through a door [`refuses_unlicensed_write`]
/// does not watch. `survivor` and `duplicate` are both handles as they answer
/// now, and `carried` is what the duplicate holds, read in the same act as the
/// merge: a read taken before it leaves a gap a second session of the same bot
/// can write a key into.
///
/// `None` is not "allowed" so much as "not this merge's business": a duplicate
/// carrying no guarded key, or a survivor the caller may write it on, has
/// nothing here to refuse.
pub fn refuses_merge_carrying(
    caller: &EntityId,
    survivor: &EntityId,
    duplicate: &EntityId,
    carried: &BTreeMap<String, String>,
    lineage: Managers,
    duplicate_lineage: Managers,
) -> Option<MemoryError> {
    refuses_merge_carrying_by(
        &GUARDED_KEYS,
        caller,
        survivor,
        duplicate,
        carried,
        lineage,
        duplicate_lineage,
    )
}

/// **A merge cannot fold a bot into one that sits below it in the chart.**
///
/// The fold re-points everything that named the duplicate at the survivor, a
/// bot's manager included. A bot that reports to the duplicate then reports to
/// the survivor, so when the survivor is itself that bot's report, directly or
/// through the chain, the survivor becomes its own manager. No key the duplicate
/// carries says so, which is why [`refuses_merge_carrying`] cannot see it: the
/// loop is made by the forwarding alone. `above_survivor` is the chain above the
/// survivor, read in the same act as the merge, and the merge is refused with
/// the cycle refusal when the duplicate is on it. `None` is not "allowed" so much
/// as "not this check's business": a duplicate on nobody's chain above the
/// survivor makes no loop.
pub fn refuses_merge_below_the_duplicate(
    survivor: &EntityId,
    duplicate: &EntityId,
    above_survivor: &[EntityId],
) -> Option<MemoryError> {
    above_survivor
        .contains(duplicate)
        .then(|| MemoryError::ChartCycle {
            subject: survivor.to_string(),
            manager: duplicate.to_string(),
        })
}

/// [`refuses_merge_carrying`] against a table of the caller's choosing.
pub fn refuses_merge_carrying_by(
    table: &[GuardedKey],
    caller: &EntityId,
    survivor: &EntityId,
    duplicate: &EntityId,
    carried: &BTreeMap<String, String>,
    lineage: Managers,
    duplicate_lineage: Managers,
) -> Option<MemoryError> {
    if duplicate == survivor {
        return None;
    }
    // **A request's own keys are judged on the request**, whatever the
    // survivor is: a survivor that is no request licenses them for anyone,
    // so a spec would land on it unjudged. The generation and the status
    // are nobody's, which refuses the fold of a request for every caller.
    // The refusal names the same thing and chart that judged the key.
    let judged_on = |rule: &GuardedKey| {
        let on_the_request = bot_request::is_request(duplicate)
            && matches!(
                rule.may,
                MayWrite::RequestSpec | MayWrite::RequestStatus | MayWrite::RequestGeneration
            );
        match on_the_request {
            true => (duplicate, duplicate_lineage),
            false => (survivor, lineage),
        }
    };
    let mut barred: Vec<&GuardedKey> = Vec::new();
    for rule in table.iter().filter(|rule| carried.contains_key(rule.key)) {
        let (judged, chart) = judged_on(rule);
        match licensed(rule.may, rule.key, judged, caller, chart) {
            Ok(()) => {}
            // A merge that would invert the chart is the chart's own refusal.
            Err(why @ Why::Cycle(_)) => return Some(refusal(why, rule, survivor, lineage)),
            Err(Why::NotLicensed) => barred.push(rule),
        }
    }
    let first = barred.first()?;
    let (judged, chart) = judged_on(first);
    // **The route of taking the keys off the duplicate is named only when it
    // opens**: the clear meets the same licence, asked of the duplicate.
    let clear_opens = barred
        .iter()
        .all(|rule| licensed(rule.may, rule.key, duplicate, caller, duplicate_lineage).is_ok());
    Some(MemoryError::MergeCarriesGuardedKeys {
        duplicate: duplicate.to_string(),
        survivor: survivor.to_string(),
        keys: barred
            .iter()
            .map(|rule| rule.key)
            .collect::<Vec<_>>()
            .join(", ")
            .into(),
        may: worded_for(first.may, judged.as_str(), first.key, chart),
        allowed: who_may_write(first.may, first.key, judged, chart),
        clear_opens,
        judged_on_duplicate: judged == duplicate,
    })
}
