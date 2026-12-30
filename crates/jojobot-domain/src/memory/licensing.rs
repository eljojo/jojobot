//! The keys that bind a bot, the chart, and who may move a bot in it.

use super::*;

/// **The cap a container's room enforces when it carries a
/// [`THOUGHT_CAPACITY`] and has never written [`THOUGHT_BODY_CAP`] of its
/// own.** The operator's choice, not a structural constant — a container may
/// still widen or narrow it, subject to the same self-ceiling rule
/// [`THOUGHT_CAPACITY`] carries.
pub const DEFAULT_THOUGHT_BODY_CAP: usize = 200;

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

/// **The bot a write names**: the manager, else the one a thing stands for. A thing that stands for
/// a bot has no manager of its own, so the bot it names is that one and nothing else: a
/// `reports_to` beside it would pick the chain that judges the target.
pub fn named_in(subject: &EntityId, written: &BTreeMap<String, String>) -> Option<EntityId> {
    let named = match kinds::ways_of(subject).and_then(|ways| ways.stands_for) {
        Some(target) => written.get(target),
        None => written
            .get(REPORTS_TO)
            .or_else(|| kinds::with_ways().find_map(|(_, ways)| written.get(ways.stands_for?))),
    };
    named.and_then(|value| manager_in(value))
}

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

/// **A fold served with a handle under each key whose row names a kind**, the one the
/// thing answers to today. A store keeps the permanent id of the entity a field names, and
/// the chart is judged in handles, so every fold handed to a chart question passes
/// through here first. Without it a resend of the value a key holds reads as a
/// change, because the stored fold names an id and the patch names the handle.
/// An id that nothing wears is the lookup's to keep as written.
pub fn with_manager_served(
    fold: &BTreeMap<String, String>,
    mut handle_of: impl FnMut(&EntityId) -> EntityId,
) -> BTreeMap<String, String> {
    let mut served = fold.clone();
    for row in kinds::every_row().filter(|row| row.names.is_some()) {
        if let Some(stored) = fold.get(row.key) {
            let named = handle_of(&stored_id(stored));
            served.insert(row.key.to_string(), named.to_string());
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
        true => "Archive the claim that sets reports_to on the one that is merged away, or move",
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
