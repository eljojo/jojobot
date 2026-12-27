//! Pure commands. Minted identities, times and resolved owners are caller inputs.

use jiff::{Timestamp, civil::Date};

use super::{Change, SessionEvent, Started, State, UsageKey, Verifier, Window};
use crate::log::ObjectId;
use crate::log::RunId;
use crate::session::{
    EntryId, NewEntry, RetiredBy, SessionError, SessionId, SessionState, is_readable_sid,
    normalize_entry, validate_entry, validate_focus, validate_session_id,
};

pub type Prepared<T> = crate::log::command::Prepared<SessionEvent, T>;

fn refused(reason: &str) -> SessionError {
    SessionError::Refused(reason.into())
}

fn ready(state: &State) -> Result<(), SessionError> {
    if !state.imported {
        return Err(refused("sessions import is not complete"));
    }
    Ok(())
}

fn importing(state: &State) -> Result<(), SessionError> {
    if state.imported {
        return Err(refused("sessions import is already complete"));
    }
    Ok(())
}

fn held<'a>(state: &'a State, run: &RunId) -> Result<&'a super::state::Row, SessionError> {
    validate_session_id(&SessionId(run.0.clone()))?;
    state
        .runs
        .get(run)
        .ok_or_else(|| super::reads::missing(run))
}

fn closed(run: &RunId, row: &super::state::Row) -> SessionError {
    SessionError::Closed {
        attempted: run.0.clone(),
        state: row.state,
        displaced_by: row
            .displaced_by
            .as_ref()
            .map(|r| crate::session::Sid(r.0.clone())),
    }
}

fn writable<'a>(
    state: &'a State,
    run: &RunId,
    now: Timestamp,
) -> Result<&'a super::state::Row, SessionError> {
    ready(state)?;
    let row = held(state, run)?;
    let view = super::session(state, run)?;
    // A run that went quiet is abandoned for a write as it is for a read: its old key is
    // refused, and the way back is a resume, which is a write of its own. The run is judged as
    // every reader judges it: by the day it states when it states one, else by the clock.
    if view.is_stale(now, None) {
        return Err(SessionError::Closed {
            attempted: run.0.clone(),
            state: SessionState::Abandoned,
            displaced_by: None,
        });
    }
    if !view.takes_writes() || view.window_lapsed_at(now) {
        return Err(closed(run, row));
    }
    Ok(row)
}

/// Whether `run` takes a write now, or why it does not.
pub fn takes_writes(state: &State, run: &RunId, now: Timestamp) -> Result<(), SessionError> {
    writable(state, run, now).map(drop)
}

fn changed(run: &RunId, change: Change, at: Timestamp) -> Prepared<()> {
    Prepared {
        events: vec![SessionEvent::SessionChanged {
            run: run.clone(),
            change,
            at,
        }],
        answer: (),
    }
}

/// Frame metadata on an uncarded key is represented by the existing change events.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssueKey {
    pub run: RunId,
    pub bot: ObjectId,
    pub verifier: Verifier,
    pub minted_at: Timestamp,
    pub timezone: Option<String>,
    pub day: Option<Date>,
}

pub fn prepare_issue_key(state: &State, issue: IssueKey) -> Result<Prepared<RunId>, SessionError> {
    ready(state)?;
    if !is_readable_sid(&issue.run.0) {
        return Err(SessionError::InvalidId(issue.run.0));
    }
    if state.runs.contains_key(&issue.run) {
        let row = writable(state, &issue.run, issue.minted_at)?;
        if row.started.bot != issue.bot {
            return Err(refused("a carded run cannot change its bot"));
        }
    }
    if let Some(key) = state.keys.get(&issue.run) {
        if key.bot != issue.bot {
            return Err(refused("a run cannot change its bot"));
        }
        if key.verifier.as_ref() == Some(&issue.verifier) {
            return Ok(Prepared::nothing(issue.run));
        }
        if key.verifier.is_some() {
            return Err(refused("retire the current key before issuing another"));
        }
    }
    if state.verifiers.contains_key(&issue.verifier) {
        return Err(refused("the verifier already belongs to a run"));
    }
    let mut events = vec![SessionEvent::SessionKeyIssued {
        run: issue.run.clone(),
        bot: issue.bot,
        verifier: issue.verifier,
        minted_at: issue.minted_at,
    }];
    if !state.runs.contains_key(&issue.run) {
        if let Some(zone) = issue.timezone {
            events.push(SessionEvent::SessionChanged {
                run: issue.run.clone(),
                change: Change::Timezone(Some(zone)),
                at: issue.minted_at,
            });
        }
        if let Some(day) = issue.day {
            events.push(SessionEvent::SessionChanged {
                run: issue.run.clone(),
                change: Change::StatedDay(Some(day)),
                at: issue.minted_at,
            });
        }
    }
    Ok(Prepared {
        events,
        answer: issue.run,
    })
}

pub fn prepare_retire_key(
    state: &State,
    run: &RunId,
    verifier: &Verifier,
    by: RetiredBy,
    at: Timestamp,
    replaced_by: Option<Verifier>,
) -> Result<Prepared<()>, SessionError> {
    ready(state)?;
    let key = state
        .keys
        .get(run)
        .ok_or_else(|| super::reads::missing(run))?;
    if key.verifier.as_ref() != Some(verifier) {
        return Err(refused("the verifier is not the run's current key"));
    }
    if replaced_by
        .as_ref()
        .is_some_and(|v| state.verifiers.contains_key(v))
    {
        return Err(refused("the replacement verifier already belongs to a run"));
    }
    Ok(Prepared {
        events: vec![SessionEvent::SessionKeyRetired {
            run: run.clone(),
            verifier: verifier.clone(),
            by,
            at,
            replaced_by,
        }],
        answer: (),
    })
}

pub fn prepare_start(state: &State, mut started: Started) -> Result<Prepared<RunId>, SessionError> {
    ready(state)?;
    validate_focus(&started.focus)?;
    if !is_readable_sid(&started.run.0) {
        return Err(SessionError::InvalidId(started.run.0));
    }
    validate_session_id(&SessionId(started.card.0.clone()))?;
    if let Some(key) = state.keys.get(&started.run)
        && key.bot != started.bot
    {
        return Err(refused("a run cannot change its bot"));
    }
    if let Some(row) = state.runs.get(&started.run) {
        if row.started.bot != started.bot {
            return Err(refused("a run cannot change its bot"));
        }
        if row.state == SessionState::Active {
            return Ok(Prepared::nothing(started.run));
        }
        return Err(closed(&started.run, row));
    }
    if state.cards.contains_key(&started.card) {
        return Err(refused("the session card already exists"));
    }
    started.focus = started.focus.trim().into();
    let mut events: Vec<_> = state
        .runs
        .iter()
        .filter(|(_, row)| {
            row.started.bot == started.bot
                && row.state == SessionState::Wrapped
                && !row.history.iter().any(|history| {
                    history.kind.as_deref() == Some("wrap_window") && history.value.is_none()
                })
        })
        .map(|(run, _)| SessionEvent::SessionChanged {
            run: run.clone(),
            change: Change::WrapWindow(Window::Closed),
            at: started.started_at,
        })
        .collect();
    let run = started.run.clone();
    events.push(SessionEvent::SessionStarted(started));
    Ok(Prepared {
        events,
        answer: run,
    })
}

pub fn prepare_focus(
    state: &State,
    run: &RunId,
    focus: &str,
    at: Timestamp,
) -> Result<Prepared<()>, SessionError> {
    validate_focus(focus)?;
    writable(state, run, at)?;
    Ok(changed(run, Change::Focus(focus.trim().into()), at))
}

pub fn prepare_timezone(
    state: &State,
    run: &RunId,
    zone: Option<&str>,
    at: Timestamp,
) -> Result<Prepared<()>, SessionError> {
    writable(state, run, at)?;
    let zone = zone
        .map(str::trim)
        .filter(|z| !z.is_empty())
        .map(str::to_string);
    Ok(changed(run, Change::Timezone(zone), at))
}

pub fn prepare_stated_day(
    state: &State,
    run: &RunId,
    day: Option<Date>,
    at: Timestamp,
) -> Result<Prepared<()>, SessionError> {
    writable(state, run, at)?;
    Ok(changed(run, Change::StatedDay(day), at))
}

pub fn prepare_agent(
    state: &State,
    run: &RunId,
    agent: &str,
    at: Timestamp,
) -> Result<Prepared<()>, SessionError> {
    writable(state, run, at)?;
    if state.agents.get(agent).into_iter().flatten().any(|other| {
        other != run
            && state
                .runs
                .get(other)
                .is_some_and(|r| r.state == SessionState::Wrapped)
    }) {
        return Err(refused("the agent has hosted a wrapped run"));
    }
    Ok(changed(run, Change::Agent(agent.into()), at))
}

pub fn prepare_wrap_window(
    state: &State,
    run: &RunId,
    window: Window,
    at: Timestamp,
) -> Result<Prepared<()>, SessionError> {
    ready(state)?;
    let row = held(state, run)?;
    if row.state != SessionState::Wrapped {
        return Err(SessionError::NotWrapped {
            attempted: run.0.clone(),
            state: row.state,
        });
    }
    if window == Window::Closed {
        return Ok(changed(run, Change::WrapWindow(window), at));
    }
    let view = super::session(state, run)?;
    let end = view
        .wrapped_at()
        .checked_add(jiff::SignedDuration::from_hours(
            crate::session::WRAP_WINDOW_HOURS,
        ))
        .map_err(|_| refused("the wrap window end is outside the timestamp range"))?;
    if at >= end {
        return Err(refused("the wrap window expired"));
    }
    match (&row.window, &window) {
        (Window::Closed, Window::Offered(_))
            if row.wraps == 1
                && !row.history.iter().any(|h| {
                    h.kind.as_deref() == Some("wrap_window")
                        && (h.value.as_deref() == Some("offered") || h.value.is_none())
                }) => {}
        (Window::Offered(expected), Window::Open(given)) if expected == given => {}
        (Window::Open(expected), Window::Open(given)) if expected == given => {
            return Ok(Prepared::nothing(()));
        }
        _ => return Err(refused("the wrap window does not admit this transition")),
    }
    Ok(changed(run, Change::WrapWindow(window), at))
}

pub fn prepare_charter_told(
    state: &State,
    run: &RunId,
    told: Timestamp,
) -> Result<Prepared<()>, SessionError> {
    ready(state)?;
    if !state.keys.contains_key(run) {
        held(state, run)?;
    }
    Ok(changed(run, Change::CharterTold(told), told))
}

pub fn prepare_close(
    state: &State,
    run: &RunId,
    to: SessionState,
    by: Option<RunId>,
    at: Timestamp,
) -> Result<Prepared<()>, SessionError> {
    let row = writable(state, run, at)?;
    if to == SessionState::Active {
        return Err(refused("use reopen to return a run to active"));
    }
    if row.state == SessionState::Wrapped && to != SessionState::Wrapped {
        return Err(closed(run, row));
    }
    let mut events = changed(
        run,
        Change::State {
            state: to,
            by,
            displaced_by: None,
        },
        at,
    )
    .events;
    if row.window != Window::Closed {
        events.push(SessionEvent::SessionChanged {
            run: run.clone(),
            change: Change::WrapWindow(Window::Closed),
            at,
        });
    }
    if to == SessionState::Wrapped
        && let Some(verifier) = state.keys.get(run).and_then(|k| k.verifier.as_ref())
    {
        events.push(SessionEvent::SessionKeyRetired {
            run: run.clone(),
            verifier: verifier.clone(),
            by: RetiredBy::Wrapped,
            at,
            replaced_by: None,
        });
    }
    Ok(Prepared { events, answer: () })
}

pub fn prepare_close_displaced(
    state: &State,
    run: &RunId,
    by: RunId,
    at: Timestamp,
) -> Result<Prepared<()>, SessionError> {
    let row = writable(state, run, at)?;
    if row.state == SessionState::Wrapped {
        return Err(closed(run, row));
    }
    Ok(changed(
        run,
        Change::State {
            state: SessionState::Abandoned,
            by: Some(by.clone()),
            displaced_by: Some(by),
        },
        at,
    ))
}

pub fn prepare_reopen(
    state: &State,
    run: &RunId,
    by: Option<RunId>,
    at: Timestamp,
) -> Result<Prepared<()>, SessionError> {
    ready(state)?;
    let row = held(state, run)?;
    if row.state == SessionState::Wrapped {
        return Err(closed(run, row));
    }
    if row.state == SessionState::Active {
        return Ok(Prepared::nothing(()));
    }
    Ok(changed(
        run,
        Change::State {
            state: SessionState::Active,
            by,
            displaced_by: row.displaced_by.clone(),
        },
        at,
    ))
}

pub fn prepare_append(
    state: &State,
    run: &RunId,
    entry: EntryId,
    new: NewEntry,
) -> Result<Prepared<EntryId>, SessionError> {
    validate_entry(&new.text)?;
    let row = writable(state, run, new.at)?;
    // **Only a line jojobot can still read back is its tally to amend.** A line a person
    // rewrote keeps its class and stops parsing; the beat then opens a fresh line beside it.
    if let Some(class) = &new.beat
        && let Some(held) = row.entries.iter().find(|e| {
            e.beat.as_ref() == Some(class)
                && crate::session::BEAT_CLASSES
                    .iter()
                    .find(|(known, _)| *known == class.as_str())
                    .is_none_or(|(_, phrase)| crate::session::parse_beat(phrase, e).is_some())
        })
    {
        return prepare_amend_beat(state, run, &held.id, &new.text, new.at);
    }
    if row.wordings.contains_key(&entry) {
        return Err(refused("the journal entry id already exists"));
    }
    Ok(Prepared {
        events: vec![SessionEvent::JournalEntryWritten {
            run: run.clone(),
            entry: entry.clone(),
            ordinal: row.entry_ordinals.values().copied().max().unwrap_or(0) + 1,
            at: new.at,
            on: new.on,
            text: normalize_entry(&new.text),
            beat: new.beat,
            closing: new.closing,
            closing_focus: new.closing_focus,
        }],
        answer: entry,
    })
}

fn revised(
    state: &State,
    run: &RunId,
    entry: &EntryId,
    text: &str,
    touched: Option<Timestamp>,
    at: Timestamp,
) -> Prepared<EntryId> {
    let ordinal = state.runs[run].wordings[entry]
        .last()
        .map_or(1, |wording| wording.ordinal + 1);
    Prepared {
        events: vec![SessionEvent::JournalEntryRevised {
            run: run.clone(),
            entry: entry.clone(),
            wording_ordinal: ordinal,
            text: normalize_entry(text),
            touched,
            at,
        }],
        answer: entry.clone(),
    }
}

pub fn prepare_amend_last(
    state: &State,
    run: &RunId,
    text: &str,
    at: Timestamp,
) -> Result<Prepared<EntryId>, SessionError> {
    validate_entry(text)?;
    let row = writable(state, run, at)?;
    let last = row
        .entries
        .iter()
        .rev()
        .find(|e| !e.is_auto())
        .ok_or_else(|| SessionError::NoEntries {
            attempted: run.0.clone(),
        })?;
    Ok(revised(state, run, &last.id, text, last.touched, at))
}

pub fn prepare_amend_beat(
    state: &State,
    run: &RunId,
    entry: &EntryId,
    text: &str,
    at: Timestamp,
) -> Result<Prepared<EntryId>, SessionError> {
    validate_entry(text)?;
    let row = writable(state, run, at)?;
    let held =
        row.entries
            .iter()
            .find(|e| &e.id == entry)
            .ok_or_else(|| SessionError::NoEntries {
                attempted: run.0.clone(),
            })?;
    if !held.is_auto() {
        return Err(SessionError::NotABeat {
            attempted: entry.0.clone(),
            session: run.0.clone(),
        });
    }
    Ok(revised(state, run, entry, text, Some(at), at))
}

pub fn prepare_charter_change(
    state: &State,
    bot: ObjectId,
    by: ObjectId,
    at: Timestamp,
) -> Result<Prepared<()>, SessionError> {
    ready(state)?;
    if bot == by {
        return Ok(Prepared::nothing(()));
    }
    Ok(Prepared {
        events: vec![SessionEvent::CharterChangeNoted { bot, by, at }],
        answer: (),
    })
}

pub fn prepare_usage(
    state: &State,
    key: UsageKey,
    increments: u64,
) -> Result<Prepared<()>, SessionError> {
    ready(state)?;
    if crate::usage::CallOutcome::from_tokens(
        &key.outcome,
        key.fix_by.as_deref().unwrap_or(""),
        key.code.as_deref().unwrap_or(""),
    )
    .is_none()
    {
        return Err(refused("invalid usage outcome"));
    }
    if let Some(run) = &key.run {
        let bot = state
            .runs
            .get(run)
            .map(|r| &r.started.bot)
            .or_else(|| state.keys.get(run).map(|k| &k.bot))
            .ok_or_else(|| super::reads::missing(run))?;
        if key.bot.as_ref() != Some(bot) {
            return Err(refused("the usage owner is not the run's bot"));
        }
    }
    if increments == 0 {
        return Ok(Prepared::nothing(()));
    }
    state
        .usage
        .get(&key)
        .copied()
        .unwrap_or(0)
        .checked_add(increments)
        .ok_or_else(|| refused("usage count overflow"))?;
    // The bot/day and run projections must both remain representable.
    let tokens = (
        &key.outcome,
        key.fix_by.as_deref().unwrap_or(""),
        key.code.as_deref().unwrap_or(""),
    );
    for count in super::call_counts(state)? {
        if count.key.bot == key.bot
            && count.key.day == key.day
            && count.key.verb == key.verb
            && count.key.outcome == key.outcome
            && count.key.fix_by == key.fix_by
            && count.key.code == key.code
        {
            count
                .count
                .checked_add(increments)
                .ok_or_else(|| refused("bot usage count overflow"))?;
        }
    }
    if let Some(run) = &key.run {
        for count in super::run_calls(state, run)? {
            if count.verb == key.verb
                && count.outcome.tokens() == (tokens.0.as_str(), tokens.1, tokens.2)
            {
                count
                    .count
                    .checked_add(increments)
                    .ok_or_else(|| refused("run usage count overflow"))?;
            }
        }
    }
    Ok(Prepared {
        events: vec![SessionEvent::UsageCounted { key, increments }],
        answer: (),
    })
}

pub fn prepare_served(
    state: &State,
    run: &RunId,
    day: Date,
    chars: u64,
) -> Result<Prepared<()>, SessionError> {
    ready(state)?;
    held(state, run)?;
    if chars == 0 {
        return Ok(Prepared::nothing(()));
    }
    state
        .day_total(run, &day)
        .map_err(|e| refused(&e.to_string()))?
        .checked_add(chars)
        .ok_or_else(|| refused("served day count overflow"))?;
    state
        .total(run)
        .map_err(|e| refused(&e.to_string()))?
        .checked_add(chars)
        .ok_or_else(|| refused("served count overflow"))?;
    Ok(Prepared {
        events: vec![SessionEvent::ServedCounted {
            run: run.clone(),
            day,
            chars,
        }],
        answer: (),
    })
}

/// The writer supplies pending day counts, which precede the reset in the same batch.
pub fn prepare_reset_served(
    state: &State,
    run: &RunId,
    pending: &[(Date, u64)],
    at: Timestamp,
) -> Result<Prepared<u64>, SessionError> {
    ready(state)?;
    held(state, run)?;
    let mut total = state.total(run).map_err(|e| refused(&e.to_string()))?;
    let mut events = Vec::new();
    let mut days = state.imported_days.get(run).cloned().unwrap_or_default();
    for (day, chars) in state.served.get(run).into_iter().flatten() {
        let count = days.entry(*day).or_default();
        *count = count
            .checked_add(*chars)
            .ok_or_else(|| refused("served day count overflow"))?;
    }
    for (day, chars) in pending {
        let count = days.entry(*day).or_default();
        *count = count
            .checked_add(*chars)
            .ok_or_else(|| refused("pending served day count overflow"))?;
        total = total
            .checked_add(*chars)
            .ok_or_else(|| refused("pending served count overflow"))?;
        if *chars != 0 {
            events.push(SessionEvent::ServedCounted {
                run: run.clone(),
                day: *day,
                chars: *chars,
            });
        }
    }
    events.push(SessionEvent::ServedReset {
        run: run.clone(),
        previous_total: total,
        at,
    });
    Ok(Prepared {
        events,
        answer: total,
    })
}

pub fn prepare_import_complete(state: &State) -> Result<Prepared<()>, SessionError> {
    importing(state)?;
    for (run, row) in &state.runs {
        if !super::session(state, run)?.takes_writes() {
            continue;
        }
        let key = state
            .keys
            .get(run)
            .ok_or_else(|| refused("a live run has no key verifier"))?;
        let verifier = key
            .verifier
            .as_ref()
            .ok_or_else(|| refused("a live run has no active verifier"))?;
        if key.bot != row.started.bot || state.verifiers.get(verifier) != Some(run) {
            return Err(refused(
                "a live run's verifier does not resolve to its bot and run",
            ));
        }
    }
    Ok(Prepared {
        events: vec![SessionEvent::SessionsImportCompleted],
        answer: (),
    })
}

/// **A resume takes the run over with a new key.** The key the run holds retires with `by` and
/// the new one replaces it in one event. A run that holds none, a card from before keys
/// existed, is given the new key. The run need not take writes: a stopped run is rekeyed
/// before it is reopened.
pub fn prepare_rekey(
    state: &State,
    run: &RunId,
    by: RetiredBy,
    new: Verifier,
    at: Timestamp,
    day: Option<Date>,
) -> Result<Prepared<()>, SessionError> {
    ready(state)?;
    let row = held(state, run)?;
    let mut plan = match state.keys.get(run).and_then(|key| key.verifier.clone()) {
        Some(current) => prepare_retire_key(state, run, &current, by, at, Some(new))?,
        None => {
            if state.verifiers.contains_key(&new) {
                return Err(refused("the verifier already belongs to a run"));
            }
            Prepared {
                events: vec![SessionEvent::SessionKeyIssued {
                    run: run.clone(),
                    bot: row.started.bot.clone(),
                    verifier: new,
                    minted_at: at,
                }],
                answer: (),
            }
        }
    };
    // A resume is a beat on the day it states, or on the day the run was already told it is in.
    if by == RetiredBy::Resumed
        && let Some(day) = day.or(row.stated_day)
    {
        plan.events
            .extend(changed(run, Change::TakenOn(day), at).events);
    }
    Ok(plan)
}

/// **The use of a wrap code**: the window of the wrapped run opens and the run takes the key
/// the call hands out, together, so a refusal leaves the window offered and the code good.
pub fn prepare_reopen_by_wrap_code(
    state: &State,
    run: &RunId,
    code: Verifier,
    key: Verifier,
    at: Timestamp,
) -> Result<Prepared<()>, SessionError> {
    let mut events = prepare_wrap_window(state, run, Window::Open(code), at)?.events;
    let row = held(state, run)?;
    if state.verifiers.contains_key(&key) {
        return Err(refused("the verifier already belongs to a run"));
    }
    events.push(SessionEvent::SessionKeyIssued {
        run: run.clone(),
        bot: row.started.bot.clone(),
        verifier: key,
        minted_at: at,
    });
    Ok(Prepared { events, answer: () })
}

/// **A run's first write makes its record**: the run starts, and the charter it was handed
/// before it had a record is kept on it, so a restart does not forget it. A run already
/// started decides nothing. The wrap windows of the bot's earlier runs end with the start.
pub fn prepare_begin(
    state: &State,
    started: Started,
    charter_told: Timestamp,
) -> Result<Prepared<RunId>, SessionError> {
    let run = started.run.clone();
    // The change is written when the run starts: the moment told may be the marker of a run
    // never told, which no run lived.
    let begun_at = started.started_at;
    let mut decided = prepare_start(state, started)?;
    if !decided.events.is_empty() {
        decided.events.push(SessionEvent::SessionChanged {
            run,
            change: Change::CharterTold(charter_told),
            at: begun_at,
        });
    }
    Ok(decided)
}

/// **The record of a run, begun by its first write** as its start noted the run. The record says
/// the run began then, and not at the write, so nothing it keeps reads as older than the run. A
/// run that has its record keeps it.
pub fn prepare_first_write(
    state: &State,
    run: &RunId,
    focus: &str,
) -> Result<Prepared<()>, SessionError> {
    if state.runs.contains_key(run) {
        return Ok(Prepared::nothing(()));
    }
    let key = state
        .keys
        .get(run)
        .ok_or_else(|| super::reads::missing(run))?;
    let started = Started {
        run: run.clone(),
        card: crate::log::SessionCardId(run.0.clone()),
        bot: key.bot.clone(),
        focus: focus.into(),
        started_at: key.minted_at,
        timezone: key.timezone.clone(),
        started_on: key.day,
    };
    let told = key.charter_told.unwrap_or(key.minted_at);
    let Prepared { events, .. } = prepare_begin(state, started, told)?;
    Ok(Prepared { events, answer: () })
}
