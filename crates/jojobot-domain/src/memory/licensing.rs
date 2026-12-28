//! The keys that bind a bot, the chart, and who may move a bot in it.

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
/// bots and is exempt from the writers' rule on a record ceiling (rule 383).
pub fn is_the_assistant(writer: &EntityId) -> bool {
    writer.as_str() == ASSISTANT
}

/// **The record the instance holds about itself**, the one [`OPERATOR`] is
/// guarded on. The spelling is a handle a person typed once, and nothing outside
/// this process declares it, so a case pins the literal.
pub const INSTANCE_RECORD: &str = "topic:instance";

/// **The keys that bind the bots they are read off**: a room, seats, a role. Who may write each is
/// an arm of the one rule in `log/claims/who.rs`, and nothing a caller can reach (rule 360).
pub const CEILINGS: [&str; 7] = [
    THOUGHT_CAPACITY,
    capacity::RECORD_CAPACITY,
    THOUGHT_BODY_CAP,
    THOUGHT_AGES_AFTER_RUNS,
    RULE_SEATS,
    CLAIMS_ROLE,
    crate::session::role_agent::REQUIRES_AGENT,
];

/// The guarded keys of the chart, and of who the operator is.
pub const OF_THE_CHART: [&str; 3] = [REPORTS_TO, OPERATOR_POSTERS, OPERATOR];

/// **Whether a key binds a ceiling or the chart on every kind.** The keys of a bot request mean
/// something on a request alone, so a record that sets one is no setting of a ceiling.
pub fn binds(key: &str) -> bool {
    CEILINGS.contains(&key) || OF_THE_CHART.contains(&key)
}

/// **Whether a fold, served as handles, names `subject` as its manager.** The
/// one comparison every store's question "does anything report to this" makes,
/// so the stores cannot come to disagree about what a report is.
pub fn reports_to(fold: &BTreeMap<String, String>, subject: &EntityId) -> bool {
    fold.get(REPORTS_TO)
        .is_some_and(|manager| manager.trim() == subject.as_str())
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
}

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

/// **The bot a write names**: the manager, else the target of a request. A request has no manager
/// of its own, so the bot it names is its target and nothing else: a `reports_to` beside it would
/// pick the chain that judges the target.
pub fn named_in(subject: &EntityId, written: &BTreeMap<String, String>) -> Option<EntityId> {
    let named = match bot_request::is_request(subject) {
        true => written.get(bot_request::TARGET_BOT),
        false => written
            .get(REPORTS_TO)
            .or_else(|| written.get(bot_request::TARGET_BOT)),
    };
    named.and_then(|value| manager_in(value))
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

/// **A fold served with its manager and its operator as the handles they answer
/// to today.** A store keeps the permanent id of the entity a field names, and
/// the chart is judged in handles, so every fold handed to a chart question passes
/// through here first, in every store. The lookup is the store's own, since only
/// it holds the table of ids; `handle_of` is asked once for each of
/// [`SERVED_KEYS`] the fold holds. A fold that holds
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
pub enum Why {
    /// The caller is not licensed.
    NotLicensed,
    /// The write would put `subject` under one of its own reports.
    Cycle(String),
}

/// **Who may move a bot in the chart.** A managed bot is moved only by its chain; an unmanaged leaf
/// is adopted only by the operator's assistant. A chart head places itself. Nobody puts a thing
/// under its own report, whoever asks (decision log 381).
pub fn may_place(subject: &EntityId, caller: &EntityId, l: &Lineage) -> Result<(), Why> {
    // **Nobody puts a thing under its own report, whoever asks.** The
    // manager named may not be the thing, nor sit below it.
    if let Some(named) = &l.named
        && (named == subject || l.above_named.contains(subject))
    {
        return Err(Why::Cycle(named.to_string()));
    }
    let yes = match (l.above.is_empty(), &l.named) {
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
    };
    yes.then_some(()).ok_or(Why::NotLicensed)
}

/// **The bots that may place `subject`**, and the sentence that says so (rule 261). The operator is
/// never named: the assistant holds the head of the chart, above every bot that has a chain.
pub fn who_may_place(subject: &EntityId, l: &Lineage) -> (Vec<EntityId>, String) {
    let allowed = match &l.named {
        _ if !l.above.is_empty() => l.above.clone(),
        // The head of a chart places itself, so it is the one the refusal names.
        Some(_) if l.has_reports => vec![subject.clone()],
        Some(named) if l.creating => [vec![named.clone()], l.above_named.clone()].concat(),
        Some(_) => vec![EntityId(ASSISTANT.to_string())],
        None => Vec::new(),
    };
    let say = match allowed.as_slice() {
        [] => format!(
            "no bot is recorded above '{subject}' to write it. To give it a first manager, write \
             {REPORTS_TO} on it with the handle of the bot it reports to"
        ),
        [head] if l.creating && head == subject => format!(
            "others report to it already, so it heads a chart, and a head is placed by itself: make \
             it without {REPORTS_TO}, then write {REPORTS_TO} as '{subject}'"
        ),
        bots => format!(
            "only the bots that may place '{subject}' in the chart may write it: {}",
            listed(bots)
        ),
    };
    (allowed, say)
}

pub fn listed(bots: &[EntityId]) -> String {
    let names: Vec<_> = bots.iter().map(EntityId::as_str).collect();
    names.join(", ")
}

/// **A key somebody else has to write** (rule 261): whose it is, and what opens the way when
/// nobody holds it.
pub fn key_not_yours(
    subject: &EntityId,
    key: &str,
    allowed: &[EntityId],
    who: &str,
) -> MemoryError {
    let mut say = format!("'{key}' on '{subject}' is not yours to write: {who}");
    // A thought's ceiling is there on purpose.
    if [THOUGHT_CAPACITY, THOUGHT_BODY_CAP, THOUGHT_AGES_AFTER_RUNS].contains(&key) {
        say += &format!(". Ask for a change only when the job of '{subject}' has changed");
    }
    let named = Shown::Words(allowed.iter().map(ToString::to_string).collect());
    let refused = decline("KeyNotYours", subject, say);
    refused.showing("who_may", named).into()
}

/// **A chart write that would put a bot under one of its own reports**, refused whoever asks
/// (decision log 381). A write names the manager, and a merge brings the one the duplicate had.
pub fn chart_cycle(subject: &EntityId, manager: &str, merging: bool) -> MemoryError {
    let way = match merging {
        true => "Move",
        false => "Name a manager that is not at or below it, or move",
    };
    let say = format!(
        "this would make '{manager}' the manager of '{subject}', and '{manager}' is at or below \
         '{subject}' in the chart. {way} '{manager}' out from under '{subject}' first"
    );
    decline("ChartCycle", subject, say).into()
}

/// **A merge cannot fold a bot into one that sits below it in the chart.**
///
/// The fold re-points everything that named the duplicate at the survivor, a
/// bot's manager included. A bot that reports to the duplicate then reports to
/// the survivor, so when the survivor is itself that bot's report, directly or
/// through the chain, the survivor becomes its own manager. No key the duplicate
/// carries says so: the loop is made by the forwarding alone. `above_survivor` is the chain above the
/// survivor, read in the same act as the merge, and the merge is refused with
/// the cycle refusal when the duplicate is on it. `None` is not "allowed" so much
/// as "not this check's business": a duplicate on nobody's chain above the
/// survivor makes no loop.
pub fn refuses_merge_below_the_duplicate(
    survivor: &EntityId,
    duplicate: &EntityId,
    above_survivor: &[EntityId],
) -> Option<MemoryError> {
    above_survivor.contains(duplicate).then(|| {
        let say = format!(
            "'{duplicate}' is above '{survivor}' in the chart, so this merge would put '{survivor}' \
             above itself. Merge '{survivor}' into '{duplicate}' instead, or move '{survivor}' out \
             from under '{duplicate}' first"
        );
        decline("ChartCycle", survivor, say).into()
    })
}
