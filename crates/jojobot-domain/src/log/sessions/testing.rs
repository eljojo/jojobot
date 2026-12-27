//! **Runs as a case sets them up**: one rule of the runs at a time, straight on the log. A served
//! build writes a run through a whole decision and has none of these. A room build has them, to
//! write the history of a house bot.

use jiff::{Timestamp, civil::Date};

use super::handle::owner_of;
use super::{IssueKey, Run, Sessions, Started, State, Verifier, Window};
use crate::log::projection::Member;
use crate::log::{ObjectId, RunId, SessionCardId};
use crate::memory::EntityId;
use crate::session::mention::stored_in;
use crate::session::{EntryId, NewEntry, RetiredBy, SessionError, SessionId, SessionState};

/// A run to begin. Its name is its card's id too.
#[derive(Debug, Clone)]
pub struct Begin {
    pub run: RunId,
    pub bot: EntityId,
    pub focus: String,
    pub started_at: Timestamp,
    pub timezone: Option<String>,
    pub started_on: Option<Date>,
    /// The moment the run was handed its charter, kept on the run when it is given.
    pub charter_told: Option<Timestamp>,
}

impl Sessions {
    /// Begin a run.
    pub async fn begin(&self, begin: Begin, at: Timestamp) -> Result<RunId, SessionError> {
        let run = Some(begin.run.0.clone());
        self.write(
            run,
            at,
            |_| "run started".into(),
            move |view| {
                let started = Started {
                    card: SessionCardId(begin.run.0.clone()),
                    run: begin.run,
                    bot: owner_of(view.claims, &begin.bot)?.clone(),
                    // A focus carrying the stored mark stays as sent: the verb that brought it
                    // refuses it in its own words.
                    focus: stored_in(view.claims, &begin.focus).unwrap_or(begin.focus),
                    started_at: begin.started_at,
                    timezone: begin.timezone,
                    started_on: begin.started_on,
                };
                match begin.charter_told {
                    Some(told) => super::prepare_begin(view.sessions, started, told),
                    None => super::prepare_start(view.sessions, started),
                }
            },
        )
        .await
    }

    /// Keep the key a boot handed out, for a run that has not written yet.
    pub async fn issue_key(
        &self,
        run: RunId,
        bot: EntityId,
        key_hash: String,
        (timezone, day): (Option<String>, Option<Date>),
        at: Timestamp,
    ) -> Result<RunId, SessionError> {
        self.write(
            None,
            at,
            |_| "minted run noted".into(),
            move |view| {
                let issue = IssueKey {
                    run,
                    bot: owner_of(view.claims, &bot)?.clone(),
                    verifier: Verifier::try_from(key_hash).map_err(SessionError::Refused)?,
                    minted_at: at,
                    timezone,
                    day,
                };
                super::prepare_issue_key(view.sessions, issue)
            },
        )
        .await
    }

    /// **A run and the key that opens it**, straight into the log and past the writer's queue, for a
    /// case that sets a run up outside its own runtime. A run that has written is given the key.
    pub async fn stage_key(
        &self,
        run: RunId,
        bot: EntityId,
        key: &str,
        at: Timestamp,
    ) -> Result<(), SessionError> {
        let prepared = self.ask(|view| {
            if view.sessions.runs.contains_key(&run) {
                let (by, key) = (RetiredBy::Resumed, Verifier::of(key));
                let rekeyed = super::prepare_rekey(view.sessions, &run, by, key, at, None)?;
                return Ok(rekeyed.events);
            }
            let owner = owner_of(view.claims, &bot).cloned();
            let issue = IssueKey {
                run,
                // A case may have a run of a bot nothing has made.
                bot: owner.unwrap_or(ObjectId(bot.0)),
                verifier: Verifier::of(key),
                minted_at: at,
                timezone: None,
                day: None,
            };
            Ok(super::prepare_issue_key(view.sessions, issue)?.events)
        })?;
        let event = |event| Member::Sessions(crate::log::Event::new("", 0, None, event));
        let members = prepared.into_iter().map(event).collect();
        let staged = self.log().port.submit(None, members, at).await;
        staged.map_err(|error| SessionError::Store(error.to_string()))
    }

    /// Give a run another key, as a boot that takes it up does.
    pub async fn rekey(
        &self,
        run: &RunId,
        by: RetiredBy,
        key_hash: String,
        at: Timestamp,
    ) -> Result<(), SessionError> {
        self.to_run(run, at, move |view, run| {
            let key = Verifier::try_from(key_hash).map_err(SessionError::Refused)?;
            super::prepare_rekey(view.sessions, run, by, key, at, None)
        })
        .await
    }

    /// Keep the day a run says it is in.
    pub async fn stated_day(
        &self,
        run: &RunId,
        day: Date,
        at: Timestamp,
    ) -> Result<(), SessionError> {
        self.to_run(run, at, move |view, run| {
            super::prepare_stated_day(view.sessions, run, Some(day), at)
        })
        .await
    }

    /// Every run, whosever it is, newest first.
    pub fn all(&self) -> Result<Vec<Run>, SessionError> {
        self.ask(|view| super::all_sessions(view.sessions))
    }

    /// Append an entry as it stands.
    pub async fn append(
        &self,
        run: &RunId,
        entry: EntryId,
        new: NewEntry,
        at: Timestamp,
    ) -> Result<EntryId, SessionError> {
        self.to_run(run, at, move |view, run| {
            super::prepare_append(view.sessions, run, entry, new)
        })
        .await
    }

    /// Rewrite the newest entry the run wrote itself.
    pub async fn amend_last(
        &self,
        run: &RunId,
        text: String,
        at: Timestamp,
    ) -> Result<EntryId, SessionError> {
        self.to_run(run, at, move |view, run| {
            let text = stored_in(view.claims, &text)?;
            super::prepare_amend_last(view.sessions, run, &text, at)
        })
        .await
    }

    pub async fn close(
        &self,
        run: &RunId,
        to: SessionState,
        at: Timestamp,
    ) -> Result<(), SessionError> {
        self.to_run(run, at, move |view, run| {
            super::prepare_close(view.sessions, run, to, None, at)
        })
        .await
    }

    /// Offer a wrapped run's window under `code`, of which the log keeps the hash.
    pub async fn offer_window(
        &self,
        run: &RunId,
        code: &str,
        at: Timestamp,
    ) -> Result<(), SessionError> {
        let code = Verifier::of(code);
        self.to_run(run, at, move |view, run| {
            let offered = Window::Offered(code);
            super::prepare_wrap_window(view.sessions, run, offered, at)
        })
        .await
    }

    /// Restart the running total of what a run was served.
    pub async fn reset_served(&self, run: &RunId, at: Timestamp) -> Result<u64, SessionError> {
        self.to_run(run, at, move |view, run| {
            super::prepare_reset_served(view.sessions, run, &[], at)
        })
        .await
    }

    /// The run of a card, its words as the log stores them.
    pub fn by_card(&self, card: &SessionId) -> Result<Run, SessionError> {
        let card = SessionCardId(card.as_str().to_string());
        self.ask(|view| super::session_by_card(view.sessions, &card))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyView {
    pub run: RunId,
    pub bot: crate::log::ObjectId,
    pub verifier: Verifier,
    pub minted_at: Timestamp,
    pub zone: Option<String>,
    pub day: Option<Date>,
}

pub fn key_verifiers(state: &State, now: Timestamp) -> Vec<KeyView> {
    state
        .keys
        .iter()
        .filter(|(run, _)| super::reads::fresh(state, run, now))
        .filter_map(|(run, key)| {
            Some(KeyView {
                run: run.clone(),
                bot: key.bot.clone(),
                verifier: key.verifier.clone()?,
                minted_at: key.minted_at,
                zone: key.timezone.clone(),
                day: key.day,
            })
        })
        .collect()
}

pub fn minted_without_a_card(state: &State, now: Timestamp) -> Vec<KeyView> {
    let mut keys: Vec<_> = key_verifiers(state, now)
        .into_iter()
        .filter(|k| !state.runs.contains_key(&k.run))
        .collect();
    keys.sort_by(|a, b| (a.minted_at, &a.run).cmp(&(b.minted_at, &b.run)));
    keys
}
