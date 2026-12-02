//! The thought room of a bot: what counts toward its capacity, what has aged out, and the refusals at its ceiling.

use super::*;

/// **Whether a thought that joins a room, or comes back into it, has no slot to
/// take.**
///
/// `count` is the room as it stands, from [`count_room`]: every OTHER active
/// connection-edged fact the subject carries, with the quiet ones outside the
/// count and counted in `aged_out`. The edited record is not in it, so a refusal
/// lists only thoughts a caller could archive to make way, and `live` is what the
/// room holds now, exactly as a capture's refusal reports it.
///
/// An edit has no drop and no borrow: an edit that finds the room full is
/// refused outright, and the way forward is archiving a live thought or
/// writing the thought through [`capture`](crate::log::claims::Writes::capture),
/// which can name a drop.
pub fn refuses_room_overflow(home: &EntityId, count: RoomCount) -> Option<MemoryError> {
    if count.full() {
        Some(MemoryError::RoomFull {
            subject: home.to_string(),
            live: count.live.len(),
            capacity: count.capacity,
            aged_out: count.aged_out.len(),
            room: count.live,
        })
    } else {
        None
    }
}

/// **Whether a thought's content and details together leave it over its own
/// container's body cap.** `details` is the thought's details as they are stored
/// (see [`normalize_details`]): a thought is a pointer, and details that were
/// left out of the count would be the way to fit a whole state under a short
/// line. An ordinary claim's details are never counted, because the caller asks
/// this only of a thought. `cap` is what the container wrote as [`THOUGHT_BODY_CAP`], and it
/// binds wherever it is set. With none, [`DEFAULT_THOUGHT_BODY_CAP`] binds
/// only a container that carries a [`THOUGHT_CAPACITY`] — `capacity` is that
/// value as the container folds to — and a container with neither is not
/// capped at all. Only asked of a write that leaves `home` carrying an
/// active, connection-edged claim on itself: an ordinary claim is never
/// capped (`pm/feature-briefs/carried-state.md`), so the caller decides
/// whether this write makes or keeps a thought before it asks.
pub fn refuses_thought_over_cap(
    home: &EntityId,
    content: &str,
    details: Option<&str>,
    cap: Option<usize>,
    capacity: Option<usize>,
) -> Option<MemoryError> {
    let cap = cap.or_else(|| capacity.map(|_| DEFAULT_THOUGHT_BODY_CAP))?;
    let len = content.chars().count() + details.map_or(0, |details| details.chars().count());
    if len > cap {
        Some(MemoryError::ThoughtTooLong {
            subject: home.to_string(),
            len,
            cap,
        })
    } else {
        None
    }
}

/// **Whether a merge would leave the survivor holding thoughts its room
/// cannot take.**
///
/// A merge moves the duplicate's claims onto the survivor, so each active
/// connection-edged one becomes a thought of the survivor's: the same claim
/// `capture` would have weighed against the room and the body cap, arriving
/// by a door that weighed nothing. `incoming` is every claim the duplicate
/// holds and `room` is the survivor's room as it stands now. A merge that
/// brings no thought has nothing for either check to say.
///
/// The body cap is read first, as `capture` reads it, and names the thought
/// that is over by its address on the duplicate. The room is full when what
/// it holds and what arrives together pass the capacity. A merge has no drop
/// and no borrow, and it does not age any thought out of the count: the way
/// forward is archiving thoughts, or shortening the one that is over.
pub fn refuses_merge_into_room(
    survivor: &EntityId,
    incoming: &[Fact],
    room: Vec<Fact>,
    capacity: Option<usize>,
    cap: Option<usize>,
) -> Option<MemoryError> {
    let arriving = thought_room(incoming);
    for thought in &arriving {
        if let Some(MemoryError::ThoughtTooLong { len, cap, .. }) = refuses_thought_over_cap(
            survivor,
            &thought.content,
            thought.details.as_deref(),
            cap,
            capacity,
        ) {
            return Some(MemoryError::MergeThoughtTooLong {
                subject: survivor.to_string(),
                thought: thought.address().to_string(),
                len,
                cap,
            });
        }
    }
    let capacity = capacity?;
    if arriving.is_empty() || room.len() + arriving.len() <= capacity {
        return None;
    }
    Some(MemoryError::MergeOverfillsRoom {
        subject: survivor.to_string(),
        live: room.len(),
        capacity,
        incoming: arriving.len(),
        room,
    })
}

/// **A role's holder and claim moment are the claim's to write, never an
/// ordinary capture or edit's.**
///
/// Checked against a set of field KEYS rather than a `NewFact`/`FactPatch`,
/// so the same call covers a write naming them (`fields`) and a write
/// dropping them (`clear_fields`) alike — the two halves of the same
/// mistake, and the reason a ceiling's own guard (`refuses_unlicensed_write`)
/// only ever checked the first is what makes a bot able to clear its own
/// capacity by patch.
///
/// On a role object, the keys `holder` and `claimed_at` are the role's own; the
/// role is named by the object's handle. The same keys on anything else are
/// ordinary, and so are the `role/<role>/...` keys an older build kept on a bot:
/// no start leaves one, and nothing reads one as a lease. The agent key and a
/// watcher's marks on a role object are plain keys and are not caught.
///
/// The claim path (`orientation::orient::decide_role_claim`) and the
/// renewal path write these fields directly through the `Memory` trait,
/// never through this call — it guards the ordinary, caller-facing surface
/// only, the same split `refuses_unlicensed_write` already draws between a
/// verb's own guard and what the trait itself allows.
pub fn refuses_role_fields<'a>(
    subject: &EntityId,
    keys: impl IntoIterator<Item = &'a String>,
) -> Option<MemoryError> {
    let role = role_named_by(subject)?;
    keys.into_iter()
        .find(|key| *key == crate::session::ROLE_HOLDER || *key == crate::session::ROLE_CLAIMED_AT)
        .map(|key| MemoryError::RoleFieldGuarded {
            role,
            key: key.clone(),
        })
}

/// **A bot's own live thoughts, out of everything captured about it.**
///
/// A thought is an ordinary claim on a bot's own handle drawing a
/// `connection` edge at its pointer, **written by that bot** — no new field, no
/// declared type; the edge carve already established this needs no new shape.
/// A claim another bot wrote is an ordinary claim and takes no seat
/// ([`Fact::written_by_another`]). The room is the ACTIVE ones: an archived
/// thought stops occupying a slot the moment it is archived, so the count a
/// write checks itself against is always the room as it stands, never as it
/// once did.
pub fn thought_room(captured: &[Fact]) -> Vec<Fact> {
    captured
        .iter()
        .filter(|f| f.status == FactStatus::Active)
        .filter(|f| is_thought(f))
        .cloned()
        .collect()
}

/// **Whether a claim, active or not, is a thought**: it draws a `connection`
/// edge and no other bot is known to have written it. The one test (rule 498)
/// behind [`thought_room`], a write's own check and an edit's.
pub fn is_thought(fact: &Fact) -> bool {
    authorship::is_thought_of(fact.edge.as_ref(), fact.written_by_another)
}

/// **Which claims on a bot are rules currently binding it** — active and drawing
/// no `connection` edge ([`authorship::is_connection`]), so another bot's
/// connection claim is neither this bot's rule nor, by [`is_thought`], its thought. The
/// boot and a write that stars a rule both need exactly this filter to decide whether the seats
/// are full; shared here so the two cannot drift apart.
pub fn rules_in_force(recalled: &[Fact]) -> Vec<Fact> {
    recalled
        .iter()
        // Engine bookkeeping shares the bot's records, never its rules.
        .filter(|rule| review::is_rule(rule))
        .cloned()
        .collect()
}

/// **The one route that changes a rule's star.** `starred` describes its
/// claim and never folds onto the bot, so `update_entity`, which writes only a
/// thing's keys, cannot reach it. Every message that tells a caller to star or
/// unstar a rule says this, so the route is spelled once.
pub const STAR_ROUTE: &str = "A star is changed with update_fact on the rule's address and \
    fields {starred: \"true\"} or {starred: \"false\"}; update_entity cannot, because starred \
    stays on its claim.";

/// **How many runs a bot's own thought may go untouched before it ages out
/// of the room a capacity write counts against, when the bot carries no
/// setting of its own.**
///
/// The default is twenty: the PM decided it on 10-04 and the decision stands.
/// A bot's room reads [`THOUGHT_AGES_AFTER_RUNS`] first and falls back to this.
pub const AGES_AFTER_RUNS: usize = 20;

/// **The moment before which a thought counts as aged out**, given a bot's
/// own run-start moments in any order and the number of runs a thought may go
/// untouched ([`ages_after_runs_of`]). `None` when the bot has not yet run
/// that many times — the question is not askable yet, so nothing is ever aged
/// before it is.
///
/// **Counted in runs, never in days** — a worker booting once per task and
/// an assistant booting once a day age at their own pace, and neither reads
/// a clock to do it.
pub fn aging_cutoff(
    run_starts: &[jiff::Timestamp],
    ages_after_runs: usize,
) -> Option<jiff::Timestamp> {
    if ages_after_runs == 0 || run_starts.len() < ages_after_runs {
        return None;
    }
    let mut starts = run_starts.to_vec();
    starts.sort_unstable_by(|a, b| b.cmp(a));
    Some(starts[ages_after_runs - 1])
}

/// **A bot's room, counted once.** What the room holds that counts against its
/// capacity, what has gone quiet and is outside the count, and the capacity they
/// are weighed against. Every reader that says how full a room is (the receipt
/// of a write, the room read, the check that admits a thought) takes the answer
/// from [`count_room`], so no two of them can count it two ways.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoomCount {
    pub capacity: usize,
    /// Active, connection-edged and touched within the window.
    pub live: Vec<Fact>,
    /// Active, connection-edged and untouched past the window: still there,
    /// still active, outside the count.
    pub aged_out: Vec<Fact>,
}

impl RoomCount {
    /// **Whether a thought that joins the room, or comes back into it, finds no
    /// slot:** the live count has reached the ceiling. The same count is
    /// [`over`](Self::over) only once it passes it.
    pub fn full(&self) -> bool {
        self.live.len() >= self.capacity
    }

    /// **Whether the room holds more than its ceiling.** A borrow, or a room
    /// seeded that way, leaves it so; the count says it.
    pub fn over(&self) -> bool {
        self.live.len() > self.capacity
    }

    /// **Whether a room read has something to say about the room:** a thought has
    /// gone quiet, or the room is over its ceiling.
    pub fn worth_a_block(&self) -> bool {
        !self.aged_out.is_empty() || self.over()
    }
}

/// **Count a room.** `nominal` is [`thought_room`] of the bot's claims; the
/// others are as [`split_by_age`] takes them.
pub fn count_room(
    nominal: Vec<Fact>,
    touched: &std::collections::HashMap<FactId, jiff::Timestamp>,
    aged_before: Option<jiff::Timestamp>,
    capacity: usize,
) -> RoomCount {
    let split = split_by_age(nominal, touched, aged_before);
    RoomCount {
        capacity,
        live: split.live,
        aged_out: split.aged_out,
    }
}

/// **A bot's own room, split by age.**
///
/// An aged-out thought is neither archived nor written — see
/// [`aging_cutoff`]'s own note on what fires and what does not. It is
/// **named, never silently dropped**: a capacity write must say how many it
/// left out and why, or a bot could never tell "the room is genuinely
/// small" from "the room emptied itself while nobody was told."
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThoughtRoom {
    /// Active, connection-edged, and touched within the window — what a
    /// capacity write counts against.
    pub live: Vec<Fact>,
    /// Active, connection-edged, and untouched past the window — still
    /// there, still active, excluded from the count.
    pub aged_out: Vec<Fact>,
}

/// Split an already-computed [`thought_room`] by age.
///
/// `touched` is each candidate's own last-write moment (`ClaimWrite`'s
/// `written_at`, keyed by the fact's local id) — **never the claim's own
/// `recorded_at`**, which answers a different question. A thought `touched`
/// carries no entry for (a write kept before the substrate recorded one) is
/// never aged: absence is not evidence of age. `aged_before` is
/// [`aging_cutoff`]'s own answer; `None` ages nothing.
pub fn split_by_age(
    room: Vec<Fact>,
    touched: &std::collections::HashMap<FactId, jiff::Timestamp>,
    aged_before: Option<jiff::Timestamp>,
) -> ThoughtRoom {
    let (aged_out, live) = room
        .into_iter()
        .partition(|f| is_quiet(touched.get(&f.id).copied(), aged_before));
    ThoughtRoom { live, aged_out }
}

/// **Whether a thought has gone quiet:** its last write is before the cutoff.
/// A thought with no recorded touch is never quiet, and no cutoff quiets
/// nothing. Every place that weighs a thought against a room asks this.
pub fn is_quiet(touched_at: Option<jiff::Timestamp>, aged_before: Option<jiff::Timestamp>) -> bool {
    matches!((touched_at, aged_before), (Some(at), Some(cutoff)) if at < cutoff)
}
