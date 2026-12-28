//! **Memory's refusals** — the guard's answers, and the line between a refusal
//! and a failure.
//!
//! A blocked result is a SUCCESS whose body says `status: "blocked"`,
//! `wrote: false`: the caller named something that resembles what exists, or
//! named something that is not there, and nothing was written. A plain error is
//! a malformed call or the store itself failing. Callers branch on `status`;
//! they should never have to parse a failure.

use super::*;
use jojobot_domain::memory::{Declined, Shown};

/// The codes of the refusals that say no word of their own.
pub(crate) const KIND_CODES: &[&str] = &[
    "Blocked",
    "Conflict",
    "Indeterminate",
    "InvalidAddress",
    "InvalidEdge",
    "InvalidEntity",
    "InvalidFact",
    "InvalidQuery",
    "InvalidSubject",
    "InvalidType",
    "KindsNeverLoaded",
    "NotANumber",
    "Refused",
    "Store",
    "StoredDamage",
    "UnknownEntity",
    "UnmetNeeds",
];

/// **Each refusal's code, the word that says who fixes it, and the side of the call a protocol
/// error puts it on.** A kind with no row does not compile. No word means that the write landed,
/// or that nobody can say whether it did.
pub(crate) fn kind_of(e: &MemoryError) -> (&'static str, Option<FixBy>, rmcp::model::ErrorCode) {
    const CLIENT: rmcp::model::ErrorCode = rmcp::model::ErrorCode::INVALID_PARAMS;
    const SERVER: rmcp::model::ErrorCode = rmcp::model::ErrorCode::INTERNAL_ERROR;
    let (code, word, side) = match e {
        MemoryError::Declined(declined) => (declined.code, declined.fix_by, CLIENT),
        MemoryError::Indeterminate => return ("Indeterminate", None, SERVER),
        // A verb that can be blocked answers a block, so no caller meets this as an error.
        MemoryError::Blocked { .. } => ("Blocked", FixBy::Change, CLIENT),
        MemoryError::InvalidFact(_) => ("InvalidFact", FixBy::Change, CLIENT),
        MemoryError::InvalidSubject(_) => ("InvalidSubject", FixBy::Change, CLIENT),
        MemoryError::InvalidAddress(_) => ("InvalidAddress", FixBy::Change, CLIENT),
        MemoryError::InvalidEntity(_) => ("InvalidEntity", FixBy::Change, CLIENT),
        MemoryError::InvalidEdge(_) => ("InvalidEdge", FixBy::Change, CLIENT),
        MemoryError::InvalidQuery(_) => ("InvalidQuery", FixBy::Change, CLIENT),
        MemoryError::InvalidType(_) => ("InvalidType", FixBy::Change, CLIENT),
        MemoryError::UnmetNeeds { .. } => ("UnmetNeeds", FixBy::Change, CLIENT),
        MemoryError::NotANumber { .. } => ("NotANumber", FixBy::Change, CLIENT),
        MemoryError::UnknownEntity { .. } => ("UnknownEntity", FixBy::Change, CLIENT),
        // A kind set that nothing reads again.
        MemoryError::KindsNeverLoaded { .. } => ("KindsNeverLoaded", FixBy::Person, CLIENT),
        MemoryError::StoredDamage { .. } => ("StoredDamage", FixBy::Person, SERVER),
        // A store that answered and refused: the same call meets it again. Not an outage.
        MemoryError::Refused(_) => ("Refused", FixBy::Change, SERVER),
        MemoryError::Store(_) => ("Store", FixBy::Retry, SERVER),
        MemoryError::Conflict => ("Conflict", FixBy::Retry, SERVER),
    };
    (code, Some(word), side)
}

mod role_ways;
pub(crate) use role_ways::{
    names_no_role_handle, role_archived_way_forward, role_name_way_forward,
    role_needs_agent_way_forward, role_owned_way_forward,
};

/// **A verb whose own `Args` genuinely carries an `override_token` field.**
/// The only way to implement this is to write `fn override_token` naming a
/// real field, in a visible `impl` beside that struct's own definition — so
/// the three verbs that accept one implement it and nothing else does, on
/// purpose, in a place a reader finds. [`TokenSlot::from`] is the only
/// thing that reads this trait, and it is the only way to build a
/// [`TokenSlot`].
pub(crate) trait AcceptsOverride {
    fn override_token(&self) -> Option<&str>;
    /// The reason sent beside the token. It is what a refusal that rests on
    /// the name alone asks for (rule 498).
    fn override_reason(&self) -> Option<&str> {
        None
    }
}

/// **Evidence that a promising arm is being built from a verb that actually
/// accepts an override.** Its field is private to this module, so nothing
/// outside `TokenSlot::from` can construct one — not `None`, not
/// `Default::default()`, not a bare literal. The only door in is a
/// reference to something implementing [`AcceptsOverride`], and the only
/// things that implement it are the three `Args` structs with a real
/// `override_token` field.
///
/// Owns its value rather than borrowing it: a call site builds this once,
/// from `args`, and then goes on to move `args`' other fields into the
/// write it is about to make — a borrow would still be alive for that and
/// refuse to compile for an unrelated reason, which would make the error a
/// caller sees here about lifetimes rather than about the guard.
///
/// The value inside plays no role in [`blocked_result`] — the token it
/// mints is a pure function of `attempted` and `candidates`, unchanged by
/// what rides here. The slot's only job is existing: a verb with no
/// `override_token` field has no `AcceptsOverride` impl to read through, so
/// it has no way to build one at all.
///
/// **This is not unforgeable, and does not claim to be.** Nothing stops a
/// hurried author from writing a fresh `impl AcceptsOverride for
/// SomeArgs { fn override_token(&self) -> Option<&str> { None } }` beside
/// the call and wiring a promising arm to a verb that still has no real
/// slot — the type system cannot see that the `None` is invented. What it
/// buys is that doing so is never silent: it is a whole new `impl` block,
/// naming the trait, in a place a diff shows and a reader can ask "why does
/// this verb suddenly accept overrides?" — never a one-line change to an
/// existing call, which is what the gap before this looked like.
#[derive(Default)]
pub(crate) struct TokenSlot {
    /// Whether the call already sent the token this refusal could mint. The
    /// advice reads only this, never the token: a refusal for a reason still owed
    /// says so rather than repeating the first advice.
    token_sent: bool,
    reason_sent: bool,
}

impl TokenSlot {
    /// Whether the call sent a token and no reason beside it.
    pub(crate) fn reason_owed(&self) -> bool {
        self.token_sent && !self.reason_sent
    }

    pub(crate) fn from(args: &impl AcceptsOverride) -> Self {
        TokenSlot {
            token_sent: args.override_token().is_some(),
            reason_sent: args
                .override_reason()
                .is_some_and(|reason| !reason.trim().is_empty()),
        }
    }
}

/// **Each candidate with what tells it apart from a thing that resembles it**, when anyone said.
pub(crate) fn told_apart(
    state: &jojobot_domain::log::claims::State,
    mut candidates: Vec<EntityMatch>,
) -> Vec<EntityMatch> {
    for near in &mut candidates {
        let held = jojobot_domain::log::claims::Reads::fields_from(state, &near.handle);
        let said = held
            .ok()
            .and_then(|mut held| held.remove(guard::TOLD_APART_BY));
        near.told_apart_by = said.filter(|said| !said.trim().is_empty());
    }
    candidates
}

/// **Whether a handle names a week of usage**, the one question every refusal
/// that words a week differently from a thing asks (rule 498).
fn is_a_week_of_usage(handle: &EntityId) -> bool {
    handle.kind() == Some(EntityKind::USAGE)
}

/// **Whether a candidate is a near slug that differs from the attempt only by a
/// number or a date**, the pair the screen lets stand when both sit under one
/// parent. The screen's own test answers (rule 498).
fn is_a_series_made_without_a_parent(attempted: &EntityId, candidates: &[EntityMatch]) -> bool {
    candidates.iter().any(|c| {
        c.reason == guard::MatchReason::NearSlug
            && guard::numbered_apart(attempted.slug(), c.handle.slug())
    })
}

/// **Whether any candidate is a resemblance of the name alone**, which takes a
/// reason beside the token to lift (rule 498).
fn rests_on_the_name_alone(candidates: &[EntityMatch]) -> bool {
    candidates.iter().any(|c| c.reason.needs_a_reason())
}

/// **The advice for a refusal that rests on the name alone.** It names the
/// candidates the reason is about. A call that already sent the token is told
/// the token was not enough, rather than handed the first advice again.
fn reason_advice(
    verb: &str,
    nothing: &str,
    attempted: &EntityId,
    candidates: &[EntityMatch],
    slot: &TokenSlot,
    token: &str,
) -> String {
    let by_name = candidates
        .iter()
        .filter(|c| c.reason.needs_a_reason())
        .map(|c| c.handle.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    if slot.token_sent && !slot.reason_sent {
        format!(
            "{nothing} The override_token was not enough: '{attempted}' resembles {by_name} by \
             name alone, and lifting that takes a reason. Re-call {verb} with override_token: \
             \"{token}\" and override_reason: \"<why these are different things>\". The reason \
             is kept as told_apart_by on the thing, and shown beside its name."
        )
    } else {
        format!(
            "{nothing} If '{attempted}' IS one of the entities above, use that one instead. \
             '{attempted}' resembles {by_name} by name alone. If it is genuinely a different \
             thing, re-call {verb} with override_token: \"{token}\" and override_reason: \
             \"<why these are different things>\". The reason is kept as told_apart_by, shown beside the \
             name. That token \
             belongs to THIS refusal and lifts no other."
        )
    }
}

/// Which gate stopped a write — because the way out of each one is different,
/// and one copy-pasted paragraph telling a rename to "pick a more qualified
/// slug" is worse than no advice at all.
///
/// **The three arms that promise an `override_token` each take a
/// [`TokenSlot`], never the value itself.** Before this, nothing tied the
/// choice of arm to what the verb actually accepts, and the one place that
/// went wrong (`add_entity`'s parent refusal, 5e2d18a7) was fixed by
/// routing around the shared body rather than by anything that would have
/// stopped a second one.
pub(crate) enum Blocked {
    /// A creation: the handle is being minted here, so an exact collision is
    /// unforgivable and the token covers only a shared *name*. The
    /// [`TokenSlot`] is never read — see its own doc for why holding one at
    /// all is the point.
    Creating(TokenSlot),
    /// A relabel — a change to a name or an alias. No handle is moving, so
    /// nothing here is unforgivable.
    Relabelling(#[allow(dead_code)] TokenSlot),
    /// A rename's destination handle. Unlike [`Relabelling`](Self::Relabelling)
    /// a handle IS moving here — that is the whole verb — so the advice must
    /// not say otherwise; unlike [`Creating`](Self::Creating) the thing is
    /// not new, it already answers to a different name.
    Renaming(#[allow(dead_code)] TokenSlot),
    /// A write that only **names** an entity (a capture's subject, an edge's
    /// object). It cannot create one, so there is no token to hand back and no
    /// `override_token` on the verb.
    MustExist(&'static str),
}

/// **Does a candidate stand for the very record the call edits.** A stored
/// thing is never its own near miss, so this is true only when the layer that
/// holds what the build supplies refused the edit of that record itself.
fn names_itself(attempted: &EntityId, candidates: &[EntityMatch]) -> bool {
    candidates
        .iter()
        .any(|c| c.reason == guard::MatchReason::ExactHandle && &c.handle == attempted)
}

/// The write guard's answer: **nothing was written**, and here is what jojobot
/// suspects you meant.
///
/// A **successful** result carrying a structured payload, not a protocol error.
/// The guard doing its job is an answer the caller has to act on — jojobot
/// detects, the AI decides — and dressing it as an exception made a working
/// feature read like a broken server: clients that retry on error retry it, and
/// clients that unwrap on error handle it exactly wrong. `status` and `wrote`
/// are what stop it reading as a completed write.
pub(crate) fn blocked_result(
    attempted: &EntityId,
    candidates: &[EntityMatch],
    gate: Blocked,
) -> Answer {
    let (code, how_to_proceed) = blocked_advice(attempted, candidates, gate);
    blocked_body(code, attempted, candidates, how_to_proceed)
}

fn blocked_advice(
    attempted: &EntityId,
    candidates: &[EntityMatch],
    gate: Blocked,
) -> (&'static str, WayForward) {
    let exact = candidates
        .iter()
        .any(|c| c.reason == guard::MatchReason::ExactHandle);
    // **The token this refusal mints, and the only thing that lifts it** (rule
    // 75). It rides the advice rather than sitting in a field of its own,
    // because a secret a caller has to be told separately about is one nobody
    // uses — the sentence that says what to do names the thing to do it with
    // (rule 68). An exact collision mints none: there is nothing to lift.
    let code = match &gate {
        Blocked::MustExist(_) => "UnknownEntity",
        Blocked::Creating(_) if exact => "HandleTaken",
        _ => "NearName",
    };
    let token = guard::override_token(attempted, candidates);
    let mut how_to_proceed = match gate {
        Blocked::Creating(_) if exact => format!(
            "Nothing was written. The handle '{attempted}' is already taken, and that cannot be \
             forced — a handle has exactly one owner. Either this IS the entity above (use its \
             handle and carry on), or it is a different one and needs a more qualified slug.",
        ),
        // **A resemblance of the name alone is lifted with a reason** (rule 498).
        Blocked::Creating(slot) if rests_on_the_name_alone(candidates) => reason_advice(
            "add_entity",
            "Nothing was written.",
            attempted,
            candidates,
            &slot,
            &token,
        ),
        // **Two roots numbered apart are the entries of one series**, which lands
        // one call each under one parent. The screen skips such a pair only under
        // one parent (rule 498), so a first entry that is already a root is moved
        // under it with `rename_entity`: naming the parent on the new call alone
        // is refused again.
        Blocked::Creating(_) if is_a_series_made_without_a_parent(attempted, candidates) => {
            format!(
                "Nothing was written. If '{attempted}' IS one of the entities above, use that \
                 handle instead. If '{attempted}' and an entity above are entries of one \
                 numbered or dated series, make the series under one parent: call add_entity for \
                 each entry with the same `parent`, and each one lands the first time. An entry \
                 above that sits under no parent, or under another, is moved first: call \
                 rename_entity with its handle, `to` the same handle and that `parent`; the \
                 move does not change the handle. If it is genuinely a different thing, re-call add_entity with override_token: \
                 \"{token}\". That token belongs to THIS refusal and lifts no other.",
            )
        }
        Blocked::Creating(_) => format!(
            "Nothing was written. If '{attempted}' IS one of the entities above, use that handle \
             instead. If it is genuinely a different one that happens to share a name, re-call \
             add_entity with override_token: \"{token}\". That token belongs to THIS refusal and \
             lifts no other. Display names are not unique and never have to be; the handle is \
             what has to be.",
        ),
        // **The record the call edits is the build's own.** Its name, aliases,
        // source and crm come from the build, and no token lifts that, so none is
        // offered. The way that works is a write on top of it: `capture`, or
        // `update_entity` with `sets` alone.
        Blocked::Relabelling(_) if names_itself(attempted, candidates) => format!(
            "Nothing was written: '{attempted}' is a record the build supplies, so its name, \
             aliases, source and crm come from the build and are not edited here. Facts and \
             settings written to it with capture, or with update_entity and only `sets`, are \
             kept on top of what the build ships. No token changes this refusal.",
        ),
        // Says "name" rather than "rename": this gate fires on an alias write
        // too, and telling a caller nothing was renamed when they renamed
        // nothing sends them looking for a rename they never made.
        Blocked::Relabelling(slot) if rests_on_the_name_alone(candidates) => reason_advice(
            "update_entity",
            "Nothing was written.",
            attempted,
            candidates,
            &slot,
            &token,
        ),
        Blocked::Relabelling(_) => format!(
            "Nothing was written, and the handle '{attempted}' is unaffected either way — this \
             only moves the names it answers to. Either pick a name or alias that isn't already \
             worn, or re-call update_entity with override_token: \"{token}\" if this entity really \
             does share a name with one above: names are not unique, handles are.",
        ),
        // **A run is never created by hand, and its handle is not the sid a
        // caller holds.** A caller that names `session:<sid>` is sent to the
        // read that does find a run by its sid, not to a verb that would make
        // an entity of the wrong kind.
        Blocked::MustExist(verb) if attempted.kind() == Some(EntityKind::SESSION) => format!(
            "{}. '{attempted}' is not a run jojobot knows, and the handle of a run is not its \
             sid. {}To find a run by the sid you hold, call recall with kind: session and \
             fields: [{{\"key\": \"sid\", \"value\": \"<the sid>\"}}]; a run is made by \
             booting, never by hand.",
            nothing_for(verb),
            if candidates.is_empty() {
                ""
            } else {
                "If one of the handles above is the run you meant, use that. "
            },
        ),
        // **A week of usage is never made by hand, and a week the bot did nothing
        // in has no record.** A caller that named one is sent to the read that
        // lists a bot's weeks, never to a verb that would make an entity of a kind
        // that is computed at the read.
        Blocked::MustExist(verb) if is_a_week_of_usage(attempted) => format!(
            "{}. '{attempted}' is not a week jojobot has a record of: a week in which the bot \
             had no run, compaction or call has no record, and no week is made by hand. {}To \
             list a bot's weeks, call recall with view: \"usage\" (inputs: {{\"bot\": \
             \"bot:<slug>\"}}), or with kind: usage and parent: \"bot:<slug>\".",
            nothing_for(verb),
            if candidates.is_empty() {
                ""
            } else {
                "If one of the handles above is the week you meant, use that. "
            },
        ),
        // **A read of a thing that is not there creates nothing, so it is not
        // sent to the verb that creates it.** Reading a missing document runs
        // nothing; the handle is what to check.
        Blocked::MustExist(verb) if nothing_for(verb) == NOTHING_RAN => format!(
            "{}. '{attempted}' is not an entity jojobot knows. {}{verb} only reads what is \
             there: check the handle with search or list_entities.",
            nothing_for(verb),
            if candidates.is_empty() {
                ""
            } else {
                "If one of the handles above is what you meant, use that. "
            },
        ),
        // The candidate list is often empty here — this gate fires on any
        // unrecognized handle, not only a near miss — so the advice must not
        // point at "the handles above" when there are none.
        Blocked::MustExist(verb) if candidates.is_empty() => format!(
            "{}. '{attempted}' is not an entity jojobot knows, and nothing \
             resembles it. {verb} cannot create an entity: call add_entity to create \
             '{attempted}' first, then re-call {verb}.",
            nothing_for(verb),
        ),
        Blocked::MustExist(verb) => format!(
            "{}. '{attempted}' is not an entity jojobot knows. If one of the \
             handles above is what you meant, use that. Otherwise {verb} cannot create it for \
             you — call add_entity to create '{attempted}' first, then re-call {verb}.",
            nothing_for(verb),
        ),
        Blocked::Renaming(_) if exact => format!(
            "Nothing was renamed. The handle '{attempted}' is already taken, and that cannot be \
             forced — a handle has exactly one owner. Either this IS the entity above (nothing \
             to do — it already has this name), or it is a different thing and the destination \
             needs a more qualified slug.",
        ),
        Blocked::Renaming(slot) if rests_on_the_name_alone(candidates) => reason_advice(
            "rename_entity",
            "Nothing was renamed.",
            attempted,
            candidates,
            &slot,
            &token,
        ),
        Blocked::Renaming(_) => format!(
            "Nothing was renamed. If '{attempted}' IS one of the entities above, renaming onto \
             it would collide with a thing that already exists there. If it is genuinely a \
             different thing that happens to share a name, re-call rename_entity with \
             override_token: \"{token}\". That token belongs to THIS refusal and lifts no other. \
             Display names are not unique and never have to be; the handle is what has to be.",
        ),
    };
    how_to_proceed.push_str(&guard::card_number_advice(attempted, candidates));
    (code, how_to_proceed.into())
}

/// The blocked envelope itself, once — so every gate's advice arrives in one
/// shape and a client branches on `status`, never on which gate fired.
pub(crate) fn blocked_body(
    code: &'static str,
    attempted: &EntityId,
    candidates: &[EntityMatch],
    how_to_proceed: impl Into<WayForward>,
) -> Answer {
    crate::answer::refuse(
        code,
        how_to_proceed,
        Some(serde_json::json!(attempted.as_str())),
        serde_json::json!({
            "candidates": candidates.iter().map(candidate_json).collect::<Vec<_>>(),
        }),
    )
}

/// **What every arm of one refusal says first: the lane's code and its word**, applied
/// once here so an arm names only what it adds.
#[derive(Clone, Copy)]
struct Says {
    code: &'static str,
    word: Option<FixBy>,
}

impl Says {
    fn of(e: &MemoryError) -> Self {
        let (code, word, _) = kind_of(e);
        Says { code, word }
    }

    /// A refusal that names the thing attempted and has no candidates.
    fn blocked(self, attempted: &EntityId, text: impl Into<WayForward>) -> Answer {
        self.blocked_among(attempted, &[], text)
    }

    fn blocked_among(
        self,
        attempted: &EntityId,
        candidates: &[EntityMatch],
        text: impl Into<WayForward>,
    ) -> Answer {
        blocked_body(
            self.code,
            attempted,
            candidates,
            text.into().classified(self.word),
        )
    }
}

/// **A rule's refusal as a caller reads it.** The rule wrote all of it; the edge says whether
/// anything ran.
fn declined_answer(verb: &str, declined: Declined) -> Answer {
    let mut body = serde_json::json!({"candidates": []});
    for (key, what) in declined.shown {
        body[key] = match what {
            Shown::Count(count) => count.into(),
            Shown::Word(word) => word.into(),
            Shown::Words(words) if words.is_empty() => continue,
            Shown::Words(words) => words.into(),
            Shown::Claims(claims) => (claims.iter())
                .map(|claim| serde_json::json!({"address": claim.address().to_string(), "content": claim.content}))
                .collect(),
            Shown::Logged(why) => {
                let about = &declined.about;
                tracing::error!(about, why, "an unreadable record reached the boundary");
                continue;
            }
            Shown::Sizes(parts) => (parts.iter())
                .map(|(part, size)| serde_json::json!({"part": part, "characters": size}))
                .collect(),
        };
    }
    let way = WayForward::from(format!(
        "{}: {}.",
        nothing_for(verb),
        declined.say.trim_end_matches('.')
    ));
    let way = way.classified(Some(declined.fix_by));
    // A closed run's refusal is marked, so `finish` lists what is in flight beside it.
    let closed = body
        .get("state")
        .and_then(|state| state.as_str())
        .map(String::from);
    let answer = crate::answer::refuse(declined.code, way, Some(declined.about.into()), body);
    match closed.filter(|_| declined.code == "Closed") {
        Some(state) => crate::orientation::in_flight::mark_ended_key(answer, &state),
        None => answer,
    }
}

/// **Whether a read of a thing failed**, as opposed to finding nothing there: an
/// outage, stored damage, or a read the State does not serve. A caller that takes a
/// miss for "no such thing" must not take any of these for one (rule 130).
pub(crate) fn is_a_failed_read(e: &MemoryError) -> bool {
    matches!(e, MemoryError::Store(_) | MemoryError::StoredDamage { .. })
}

/// **A miss and a block speak one shape.** An id, handle or address that names
/// nothing is not a malformed call and not a server failure: it is jojobot
/// declining because what the caller named is not there — the same answer the
/// resemblance and existence gates give — so it comes back as a *successful*
/// result whose body says `status: blocked`, `wrote: false`, with whatever is
/// nearby and what to do next.
///
/// Two shapes for one idea meant a client had to branch twice to learn the same
/// thing, and the error half read as a broken server: clients that retry on
/// error retry it, and clients that unwrap on error handle it exactly wrong.
///
/// Everything that is genuinely a caller mistake (a malformed address, an
/// unknown kind token) or genuinely a failure (the store is down) stays an
/// error. `Ok` here is the refusal; `Err` is still an error.
pub(crate) fn memory_declined(verb: &'static str, e: MemoryError) -> Result<Answer, McpError> {
    let says = Says::of(&e);
    match e {
        MemoryError::Declined(declined) => Ok(declined_answer(verb, *declined)),
        MemoryError::UnknownEntity { attempted, nearest } => {
            let attempted = EntityId(attempted);
            let (_, way) = blocked_advice(&attempted, &nearest, Blocked::MustExist(verb));
            Ok(says.blocked_among(&attempted, &nearest, way))
        }
        // **A malformed argument is a caller mistake, so it is an answer**
        // (rule 68). A thrown error is not a value: the model on the other end
        // gets a failure where it should get a next move, and the sentence
        // saying what to do lands in a channel nothing branches on.
        //
        // One arm for all of them, interpolating the validator's own sentence
        // rather than restating it. Each of these faults has several causes
        // and the validators gain more; naming them here would be a catalogue
        // that goes stale on the day it is added to (rule 106).
        // **A refusal nothing in the call can reach** (rule 68). The set of
        // kinds is loaded at startup and no verb re-reads it, so the advice
        // every other malformed call gets — send it again with that fixed —
        // is advice that cannot succeed here, and a model follows it round a
        // loop with no end. This says who repairs it instead.
        MemoryError::KindsNeverLoaded { .. } => Ok(says.blocked(
            &EntityId(String::new()),
            format!(
                "Nothing was written: {e}. The call is not what is wrong, and sending it again \
                 will not help: jojobot loaded no kinds when it started, and nothing a caller \
                 does re-reads them. This one needs the operator."
            ),
        )),
        MemoryError::InvalidFact(_)
        | MemoryError::InvalidSubject(_)
        | MemoryError::InvalidAddress(_)
        | MemoryError::InvalidEntity(_)
        | MemoryError::InvalidEdge(_)
        | MemoryError::InvalidQuery(_)
        | MemoryError::InvalidType(_) => Ok(says.blocked(
            &EntityId(String::new()),
            format!(
                "{}: {e}. Nothing is missing from the store and nothing here \
                 needs the operator — the call itself is what jojobot cannot carry out. Send the \
                 same {verb} call again with that fixed.",
                nothing_for(verb)
            ),
        )),
        // **The write would finish a thing while what it needs is unmet.** The thing
        // stays as it is. A verb that takes no override names the verbs that do.
        MemoryError::UnmetNeeds { .. } => Ok(says.blocked(
            &EntityId(String::new()),
            format!(
                "Nothing was written: {e}. Finish each need, then set the thing done again. To \
                 finish it anyway, write it with `capture`, or edit it with `update_fact`: the \
                 refusal there carries an override_token that a written override_reason lifts."
            ),
        )),
        MemoryError::NotANumber { ref collection, .. } => Ok(says.blocked(
            &EntityId(String::new()),
            format!(
                "Nothing was written: {e}. Members of {collection} hold a positive whole \
                 number written in digits, with no sign, no point and no leading zero, such as \
                 5, and below 18446744073709551615. Send one. To see which number is free, \
                 recall {collection}: it says next_number."
            ),
        )),
        other => Err(crate::answer::lane_error(other)),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::harness::with_args;
    use crate::harness::*;
    use crate::memory::testing::*;
    use serde_json::json;

    /// **Wired to the mechanism, not merely beside it** (decision log 261,
    /// 262). Every arm of `memory_declined` funnels through `blocked_body`,
    /// so proving this one site panics on an empty way forward is proving it
    /// for all of them at once.
    #[test]
    #[should_panic(expected = "way forward")]
    fn blocked_body_cannot_be_built_with_an_empty_way_forward() {
        blocked_body(
            "InvalidArguments",
            &EntityId("person:homer".into()),
            &[],
            String::new(),
        );
    }

    /// **A caller mistake never leaves this rail through the error channel**
    /// (rule 68). It comes back as a blocked answer carrying what is wrong and
    /// what to do about it.
    ///
    /// Driven through the verbs a caller calls, because these faults arrive by
    /// two different routes and only one of them is the fall-through the
    /// mapper is blamed for. `capture`, `add_entity` and `search` never reach
    /// the declined path at all: they hand the domain's error straight to the
    /// mapper, so an arm added there does nothing for them until the call site
    /// is routed too. Asking the mapper directly would pass on a build where
    /// none of them is wired to anything.
    #[tokio::test]
    async fn a_malformed_memory_write_is_an_answer_rather_than_an_error() {
        let jojobot = handler();
        let sid = writing_as(&jojobot);
        jojobot
            .call("add_entity", add_args("person", "person:alpha", "Alpha"))
            .await
            .expect("add ok");

        // Refused inside the domain's own write.
        let empty_claim = jojobot
            .call(
                "capture",
                with_args(
                    capture_args("person:alpha", "   "),
                    json!({"sid": sid.clone()}),
                ),
            )
            .await
            .expect("a caller mistake is an answer, not a protocol failure");

        let bad_entity = jojobot
            .call(
                "add_entity",
                with_args(
                    add_args("person", "person:beta", "   "),
                    json!({"sid": sid.clone()}),
                ),
            )
            .await
            .expect("a caller mistake is an answer, not a protocol failure");

        // Refused by the query's own validation, before the index is read.
        let empty_query = jojobot
            .call("search", with_args(search_args(), json!({"sid": sid})))
            .await
            .expect("a caller mistake is an answer, not a protocol failure");

        for (what, result) in [
            ("an empty claim", &empty_claim),
            ("an entity with no name", &bad_entity),
            ("a search that narrows nothing", &empty_query),
        ] {
            let body = blocked(result);
            assert_eq!(body["wrote"], false, "{what} wrote something: {body}");
            assert!(
                body["how_to_proceed"]
                    .as_str()
                    .is_some_and(|advice| !advice.is_empty()),
                "{what} came back with no way forward: {body}"
            );
        }
    }

    /// A store failure's own account must not reach the caller — the same
    /// invariant the mailbox and session rails hold, through the same
    /// function.
    #[test]
    fn a_store_failure_does_not_carry_the_adapters_own_words() {
        let leaky = "the page for gamma has no table, and the row vanished from the document";
        let err = crate::answer::lane_error(MemoryError::Store(leaky.into()));
        assert!(
            !err.message.contains(leaky),
            "the adapter's own words crossed: {}",
            err.message
        );
        assert!(
            err.message.contains("Try once more"),
            "a caller needs its next move: {}",
            err.message
        );
    }

    /// **Stored damage is told as damage a person repairs, and never as an
    /// outage.** The caller is told which things are damaged, in the handles it
    /// knows, and that sending the call again meets the same damage; the
    /// sentence an outage gets (try once more) is nowhere in it. **Paired** with
    /// the outage, which still says to try once more and wears `retry`.
    #[test]
    fn stored_damage_names_the_damage_and_never_says_to_try_again() {
        let what = "the merge events in the store lead back to where they began: \
                    person:alpha, person:beta";
        let damage = crate::answer::lane_error(MemoryError::StoredDamage {
            what: what.into(),
            things: Vec::new(),
        });
        assert!(
            damage.message.contains("person:alpha") && damage.message.contains("person:beta"),
            "the damaged things are named: {}",
            damage.message
        );
        assert!(
            !damage.message.contains("Try once more"),
            "damage was told the way an outage is: {}",
            damage.message
        );
        assert_error_word("StoredDamage", &damage, Some("person"));
        let outage = crate::answer::lane_error(MemoryError::Store("the store is gone".into()));
        assert!(
            outage.message.contains("Try once more"),
            "{}",
            outage.message
        );
        assert_error_word("Store", &outage, Some("retry"));
    }

    /// **A view whose read failed is never "no such view"** (rule 130): an outage and stored
    /// damage each stop the view's lookup as a failed read, while a thing that is not there stays a miss. The State serves a merged thing
    /// or a supplied record as a stub today, so the three are told apart here by error.
    #[test]
    fn a_failed_read_is_told_apart_from_a_miss() {
        assert!(is_a_failed_read(&MemoryError::Store("down".into())));
        assert!(is_a_failed_read(&MemoryError::StoredDamage {
            what: "a loop".into(),
            things: Vec::new(),
        }));
        assert!(!is_a_failed_read(&MemoryError::UnknownEntity {
            attempted: "view:alpha".into(),
            nearest: Vec::new(),
        }));
    }

    /// **`lane_error` routes `Refused` through `refused`, not `store_failed`**
    /// — the wiring proof beside `boundary`'s own sentence. A write the store
    /// refused reaches the caller as its own answer, naming the kind of rule,
    /// and never as the answer a store that could not be reached gets.
    #[test]
    fn a_refused_write_is_mapped_through_its_own_sentence_not_the_failure_one() {
        let refused = crate::answer::lane_error(MemoryError::Refused("a key held twice".into()));
        let outage = crate::answer::lane_error(MemoryError::Store("the store is gone".into()));
        assert_ne!(
            refused.message, outage.message,
            "a refusal and an outage reached the caller as one answer"
        );
        assert!(
            refused.message.contains("a key held twice"),
            "the caller is told which kind of rule refused it: {}",
            refused.message
        );
    }

    /// **`lane_error` routes `Conflict` through `conflict`, not
    /// `store_failed`** — the wiring proof beside `boundary`'s own case for
    /// the sentence's shape. A caller reading this through the served
    /// surface must see retry advice, never the "tell the operator" line a
    /// bare store failure carries.
    #[test]
    fn a_conflict_is_mapped_through_the_conflict_sentence_not_the_failure_one() {
        let err = crate::answer::lane_error(MemoryError::Conflict);
        assert!(
            !err.message.contains("tell the operator"),
            "a conflict routed through the failure sentence rather than its own: {}",
            err.message
        );
        assert!(
            err.message.contains("retry") || err.message.contains("retrying"),
            "the caller's next move must be named: {}",
            err.message
        );
    }
    /// One row per refusal kind: its name, an error the domain raises for it,
    /// and the word it wears. `kind_of` is an exhaustive match, so a kind
    /// added without a word does not compile; the rows are what the served
    /// answers are held against.
    pub(crate) fn memory_refusal_rows() -> Vec<(&'static str, MemoryError, Option<&'static str>)> {
        use jojobot_domain::memory::decline;
        use jojobot_domain::session::SessionState;

        let s = |text: &str| text.to_string();
        let rows: Vec<(&str, MemoryError, Option<&str>)> = vec![
            (
                "Declined",
                decline("ChartCycle", "bot:alpha", "bot:beta is below bot:alpha").into(),
                Some("change"),
            ),
            (
                "DeclinedForAPerson",
                decline("HandleDeclined", "role:alpha", "nobody may move role:alpha")
                    .fixed_by(FixBy::Person)
                    .into(),
                Some("person"),
            ),
            (
                "Closed (wrapped)",
                jojobot_domain::session::closed("t030", SessionState::Wrapped, None),
                Some("change"),
            ),
            (
                "InvalidFact",
                MemoryError::InvalidFact(s("empty")),
                Some("change"),
            ),
            (
                "InvalidSubject",
                MemoryError::InvalidSubject(s("x")),
                Some("change"),
            ),
            (
                "InvalidAddress",
                MemoryError::InvalidAddress(s("x")),
                Some("change"),
            ),
            (
                "InvalidEntity",
                MemoryError::InvalidEntity(s("x")),
                Some("change"),
            ),
            (
                "InvalidEdge",
                MemoryError::InvalidEdge(s("x")),
                Some("change"),
            ),
            (
                "InvalidQuery",
                MemoryError::InvalidQuery(s("x")),
                Some("change"),
            ),
            (
                "InvalidType",
                MemoryError::InvalidType(s("x")),
                Some("change"),
            ),
            (
                "UnknownEntity",
                MemoryError::UnknownEntity {
                    attempted: s("person:lisa"),
                    nearest: Vec::new(),
                },
                Some("change"),
            ),
            (
                "UnmetNeeds",
                MemoryError::UnmetNeeds {
                    subject: s("work:phi"),
                    needs: Box::new([s("work:sigma (not finished)")]),
                },
                Some("change"),
            ),
            (
                "KindsNeverLoaded",
                MemoryError::KindsNeverLoaded { attempted: None },
                Some("person"),
            ),
            ("Conflict", MemoryError::Conflict, Some("retry")),
            (
                "Refused",
                MemoryError::Refused(s("a key held twice")),
                Some("change"),
            ),
            (
                "Store",
                MemoryError::Store(s("connection refused")),
                Some("retry"),
            ),
            (
                "StoredDamage",
                MemoryError::StoredDamage {
                    things: Vec::new(),
                    what: s(
                        "the merge events in the store lead back to where they began: person:alpha, person:beta",
                    ),
                },
                Some("person"),
            ),
        ];
        rows
    }

    /// 🚨 **Every refusal kind this lane answers wears the word its fix needs.**
    /// One row per kind, each reddening alone: the row names the kind, builds
    /// the error the domain raises for it, and asserts the word on the answer
    /// that comes back. `change` is the call itself; `person` is damage a
    /// person has to repair, where sending the call again or changing it
    /// cannot help. A kind that answers as a protocol error rather than as a
    /// blocked body (a storage failure or a collision) is not in this table.
    #[test]
    fn every_refusal_kind_in_the_memory_lane_wears_its_word() {
        for (label, error, word) in memory_refusal_rows() {
            assert_eq!(
                kind_of(&error).1.map(FixBy::as_token),
                word,
                "{label}: the match and the row disagree"
            );
        }
        // Served as a blocked answer where the lane answers one, or as a
        // protocol error carrying the word in `data` where it does not.
        for (label, error, word) in memory_refusal_rows() {
            match memory_declined("capture", error) {
                Ok(answered) => assert_word(label, &answered, word),
                Err(raised) => assert_error_word(label, &raised, word),
            }
        }
        // And every kind as the protocol error the backstop raises.
        for (label, error, word) in memory_refusal_rows() {
            let raised = crate::answer::lane_error(error);
            assert_error_word(label, &raised, word);
        }
    }

    /// **A refusal for a thing that is not there opens as the verb that asked
    /// does.** A read runs nothing and sends nobody to a creating verb; a write
    /// says nothing was written.
    #[test]
    fn a_missing_thing_is_refused_in_the_opening_of_the_verb_that_asked() {
        let how = |verb: &'static str| {
            let missing = MemoryError::UnknownEntity {
                attempted: "document:homer".into(),
                nearest: Vec::new(),
            };
            let answered = json_of(&memory_declined(verb, missing).expect("a blocked answer"));
            answered["how_to_proceed"]
                .as_str()
                .expect("advice")
                .to_string()
        };
        let read = how("read_document");
        assert!(read.starts_with("Nothing ran"), "{read}");
        assert!(!read.contains("add_entity"), "{read}");
        assert!(how("capture").starts_with("Nothing was written"));
    }

    #[tokio::test]
    async fn a_room_with_no_capacity_does_not_offer_a_thought_to_drop() {
        let jojobot = handler();
        capture_ok(
            &jojobot,
            with_args(
                capture_args("bot:epsilon", "an empty room"),
                json!({"sets": {"thought_capacity": "0"}}),
            ),
        )
        .await;
        ensure(&jojobot, "thing:the-fern").await;
        let sid = as_bot(&jojobot, "epsilon");
        let claim = capture_ok(
            &jojobot,
            with_args(
                capture_args("bot:epsilon", "the fern is on the sill"),
                json!({"sid": sid.clone()}),
            ),
        )
        .await;
        for verb in ["capture", "update_fact"] {
            let answer = json_of(&if verb == "capture" {
                jojobot
                    .call("capture", with_args(capture_args("bot:epsilon", "the fern needs water"), json!({"sid": sid.clone(),"shape": "connection","object": "thing:the-fern"})))
                    .await
                    .unwrap()
            } else {
                jojobot
                    .call("update_fact", with_args(update_args(&address_of(&claim)), json!({"sid": sid.clone(),"shape": "connection","object": "thing:the-fern"})))
                    .await
                    .unwrap()
            });
            assert_eq!(answer["status"], "blocked", "{answer}");
            assert_eq!(answer["room"], serde_json::json!([]));
            assert!(answer["archive_needed"].is_null(), "{answer}");
            assert!(
                !answer["how_to_proceed"]
                    .as_str()
                    .unwrap()
                    .contains("naming drop"),
                "{answer}"
            );
        }
    }

    /// **A record ceiling keeps its four routes and says raising it is not one of
    /// them.** The sentence about raising is for a thing whose job has grown.
    #[tokio::test]
    async fn a_record_ceiling_names_raising_it_as_for_a_grown_job_and_not_a_route() {
        for (from_setting, expected) in [(false, "default"), (true, "setting")] {
            let jojobot = handler();
            let mut records = Vec::new();
            for n in 0..3 {
                let content = format!("live record {n}");
                let written = capture_ok(
                    &jojobot,
                    with_args(
                        capture_args("thread:milhouse-moves", &content),
                        json!({"sets": (from_setting && n == 0)
                            .then(|| json!({"record_capacity": "3"}))}),
                    ),
                )
                .await;
                records
                    .push(serde_json::json!({"address": address_of(&written), "content": content}));
            }
            let answer = json_of(
                &jojobot
                    .call(
                        "capture",
                        capture_args("thread:milhouse-moves", "one too many"),
                    )
                    .await
                    .expect("a blocked answer"),
            );
            assert_eq!(answer["status"], "blocked", "{answer}");
            assert_eq!(answer["ceiling_from"], expected, "{answer}");
            let listed = answer["records"].as_array().unwrap();
            assert_eq!(listed.len(), records.len(), "{answer}");
            for record in records {
                assert!(listed.contains(&record), "{answer}");
            }
            assert_eq!(
                answer["routes"],
                serde_json::json!(["rewrite", "archive", "split", "document"])
            );
            let how = answer["how_to_proceed"]
                .as_str()
                .expect("advice")
                .to_string();
            for route in ["REWRITE", "ARCHIVE", "SPLIT", "DOCUMENT"] {
                assert!(how.contains(route), "the four routes stay: {how}");
            }
            assert!(
                how.contains("job has grown") && how.contains("never a way around"),
                "raising the ceiling is for a grown job and never a way around the routes: {how}"
            );
        }
    }

    /// **The pair beside the table: an answer that is not a refusal carries no
    /// word.** A valid capture lands, and the word is a property of a refusal,
    /// so it is absent from the receipt.
    #[tokio::test]
    async fn an_answer_that_is_not_a_refusal_carries_no_word() {
        let jojobot = handler();
        ensure(&jojobot, "person:alpha").await;
        let landed = json_of(
            &jojobot
                .call("capture", capture_args("person:alpha", "likes the diner"))
                .await
                .expect("capture ok"),
        );
        assert_ne!(landed["status"], "blocked", "{landed}");
        assert!(landed.get("fix_by").is_none(), "{landed}");
    }
    /// **The resemblance and existence gates, which no error enum carries**,
    /// each wear `change`: the answer is a different call, or the same call with
    /// the token the refusal hands back. One row per gate and per case of it.
    #[test]
    fn every_gate_that_blocks_a_write_wears_the_change_word() {
        use jojobot_domain::memory::guard::{EntityMatch, MatchReason};
        let slot = || {
            TokenSlot::from(
                &serde_json::from_value::<crate::memory::add_entity::AddEntityArgs>(add_args(
                    "person", "alpha", "Alpha",
                ))
                .expect("the arguments parse"),
            )
        };
        let attempted = EntityId("person:alpha".into());
        let near = |reason| {
            vec![EntityMatch {
                handle: EntityId("person:alphaa".into()),
                kind: EntityKind::PERSON,
                name: "Alphaa".into(),
                source: "user-named".into(),
                reason,
                told_apart_by: None,
            }]
        };
        let rows: Vec<(&str, Answer)> = vec![
            (
                "creating a near miss",
                blocked_result(
                    &attempted,
                    &near(MatchReason::Contains),
                    Blocked::Creating(slot()),
                ),
            ),
            (
                "creating an exact handle",
                blocked_result(
                    &attempted,
                    &near(MatchReason::ExactHandle),
                    Blocked::Creating(slot()),
                ),
            ),
            (
                "relabelling",
                blocked_result(
                    &attempted,
                    &near(MatchReason::Contains),
                    Blocked::Relabelling(slot()),
                ),
            ),
            (
                "renaming a near miss",
                blocked_result(
                    &attempted,
                    &near(MatchReason::Contains),
                    Blocked::Renaming(slot()),
                ),
            ),
            (
                "renaming an exact handle",
                blocked_result(
                    &attempted,
                    &near(MatchReason::ExactHandle),
                    Blocked::Renaming(slot()),
                ),
            ),
            (
                "naming an unknown entity",
                blocked_result(&attempted, &[], Blocked::MustExist("capture")),
            ),
            (
                "naming a near miss",
                blocked_result(
                    &attempted,
                    &near(MatchReason::Contains),
                    Blocked::MustExist("capture"),
                ),
            ),
        ];
        for (label, answered) in rows {
            assert_fix_by(label, &answered, "change");
        }
    }

    /// **A run is found by a read.** A write that names a run that is not
    /// there is refused, and the refusal names `recall`, not the verb that was
    /// refused.
    #[tokio::test]
    async fn a_refused_session_handle_sends_the_caller_to_recall() {
        let jojobot = handler();
        let sid = writing_as(&jojobot);
        jojobot
            .call("add_entity", add_args("person", "person:alpha", "Alpha"))
            .await
            .expect("add ok");

        let refused = jojobot
            .call(
                "capture",
                with_args(
                    capture_args("person:alpha", "a claim"),
                    json!({"shape": "about", "object": "session:alpha", "sid": sid}),
                ),
            )
            .await
            .expect("an unknown run is an answer");
        let told = json_of(&refused)["how_to_proceed"]
            .as_str()
            .expect("a way forward")
            .to_string();
        assert!(told.contains("call recall with kind: session"), "{told}");
    }

    /// **A refusal for a record the build supplies points at the write that
    /// does work**, for every verb that gives it: the rename, the archive and
    /// either side of a fold.
    ///
    /// Each is driven through the shipped stack, where `view:loops` is a
    /// supplied record. A record the build supplies is extended in place, so the
    /// refusal must not send the caller to a record of their own. The write it
    /// points at is then made on the same record, and answered: a way forward
    /// the engine refused would be worse than none.
    #[tokio::test]
    async fn a_supplied_records_refusal_points_at_the_write_that_extends_it() {
        let jojobot = handler_shipped();
        let sid = writing_as(&jojobot);

        let renamed = jojobot
            .call(
                "rename_entity",
                json!({"handle": "view:loops","to": "view:my-bikes","sid": sid.clone()}),
            )
            .await
            .expect("a supplied record's rename is an answer");
        let archived = jojobot
            .call(
                "archive_entity",
                json!({"handle": "view:loops","reason": "a test","sid": sid.clone()}),
            )
            .await
            .expect("a supplied record's archive is an answer");
        let folded_away = jojobot
            .call(
                "merge_entities",
                json!({"duplicate": "view:loops","survivor": "view:colleagues","sid": sid.clone()}),
            )
            .await
            .expect("a supplied record folded away is an answer");
        let survivor = jojobot
            .call(
                "merge_entities",
                json!({"duplicate": "view:colleagues","survivor": "view:loops","sid": sid.clone()}),
            )
            .await
            .expect("a supplied record kept as the survivor is an answer");

        for (label, answered) in [
            ("rename", &renamed),
            ("archive", &archived),
            ("fold away", &folded_away),
            ("survivor", &survivor),
        ] {
            let body = blocked(answered);
            let way = body["how_to_proceed"].as_str().unwrap_or_default();
            assert!(
                way.contains("capture"),
                "{label}: the refusal names the write that extends the record: {body}",
            );
            assert!(
                !way.contains("add_entity"),
                "{label}: the refusal sends the caller to a record of their own: {body}",
            );
        }

        // The write it names, made on the same supplied record: it lands and
        // reads back on top of what the build ships.
        let wrote = json_of(
            &jojobot
                .call(
                    "capture",
                    with_args(
                        capture_args("view:loops", "A caller's own note on the loops view"),
                        json!({"sid": sid.clone(),"sets": {"note": "kept on top"}}),
                    ),
                )
                .await
                .expect("a write to a supplied record answers"),
        );
        assert_ne!(wrote["status"], "blocked", "{wrote}");
        let read = json_of(
            &jojobot
                .call(
                    "recall",
                    with_args(recall_args("view:loops"), json!({"sid": sid})),
                )
                .await
                .expect("recall answers"),
        );
        let loops = &read["objects"][0];
        assert_eq!(loops["id"], "view:loops", "{read}");
        assert_eq!(loops["fields"]["note"], "kept on top", "{read}");
        assert!(
            loops["fields"]["selects"].is_string(),
            "what the build ships is still there under the overlay: {read}",
        );
    }
}
