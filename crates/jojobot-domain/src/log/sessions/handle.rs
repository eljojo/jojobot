//! The concrete sessions handle. A read borrows the writer's State; a verb settles, decides
//! and appends inside one job of that writer. Minted ids and moments are the caller's.

use std::sync::Arc;

use jiff::{Timestamp, civil::Date};

use super::{Board, IssueKey, Prepared, Run, Started, State, Summary, UsageKey, Verifier, Window};
use crate::log::claims::{Serial, State as Claims};
use crate::log::command::Log;
use crate::log::projection::{FamilyPort, FamilyView, Member};
use crate::log::{ObjectId, RunId, SessionCardId};
use crate::memory::EntityId;
use crate::request::json_text;
use crate::session::mention::{rendered_run, stored_in};
use crate::session::{
    EntryId, NewEntry, RetiredBy, RunStart, SessionError, SessionId, SessionState, hash_key,
};
use crate::usage::CallKey;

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

/// One thing a call leaves to count.
#[derive(Debug, Clone)]
pub enum Counted {
    Call(CallKey),
    Served { run: String, chars: u64, day: Date },
}

#[derive(Clone)]
pub struct Sessions {
    log: Log,
}

impl Sessions {
    pub fn over_log(port: Arc<dyn FamilyPort>) -> Self {
        Self::through(Log::new(port, "sessions"))
    }

    /// The handle over a door another family's handle opened.
    pub(in crate::log) fn through(log: Log) -> Self {
        Self { log }
    }

    pub fn serialised_by(mut self, serial: Serial) -> Self {
        self.log = self.log.serialised_by(serial);
        self
    }

    /// The door itself, for a fixture that puts down a batch no verb decides.
    #[cfg(any(test, feature = "testing"))]
    pub fn log(&self) -> &Log {
        &self.log
    }

    /// Ask the State once; `None` when the writer cannot lend it.
    pub fn read<T>(&self, read: impl FnOnce(FamilyView<'_>) -> T) -> Option<T> {
        self.log.read(read)
    }

    /// [`Sessions::read`], where a State that cannot be lent is an error like any other.
    pub fn ask<T>(
        &self,
        read: impl FnOnce(FamilyView<'_>) -> Result<T, SessionError>,
    ) -> Result<T, SessionError> {
        self.read(read).unwrap_or_else(|| {
            Err(SessionError::Unreadable {
                what: "the sessions State is not available".into(),
            })
        })
    }

    /// The run of a card, its words as the log stores them.
    pub fn by_card(&self, card: &SessionId) -> Result<Run, SessionError> {
        let card = SessionCardId(card.as_str().to_string());
        self.ask(|view| super::session_by_card(view.sessions, &card))
    }

    /// The run of a card as it is served, and its bot: stored as badges, served as the
    /// handles the things wear today.
    pub fn served(&self, card: &SessionId) -> Result<(Run, EntityId), SessionError> {
        let card = SessionCardId(card.as_str().to_string());
        self.ask(|view| {
            let mut run = super::session_by_card(view.sessions, &card)?;
            rendered_run(view.claims, &mut run);
            let bot = handle_of(view.claims, &run.bot);
            Ok((run, bot))
        })
    }

    /// The summary of the run a card or a public name names, whoever's it is, and its bot.
    pub fn named(&self, name: &str) -> Result<Option<(Summary, EntityId)>, SessionError> {
        self.ask(|view| {
            let found = super::summary_named(view.sessions, name)?;
            Ok(found.map(|summary| {
                let bot = handle_of(view.claims, &summary.bot);
                (summary, bot)
            }))
        })
    }

    /// Every run, whosever it is, newest first.
    pub fn all(&self) -> Result<Vec<Run>, SessionError> {
        self.ask(|view| super::all_sessions(view.sessions))
    }

    /// The runs of a bot, newest first, each read whole.
    pub fn runs_of(&self, bot: &EntityId) -> Result<Vec<Run>, SessionError> {
        self.ask(|view| super::sessions_of(view.sessions, owner_of(view.claims, bot)?))
    }

    /// The runs of a bot, newest first, a line each.
    pub fn summaries_of(&self, bot: &EntityId) -> Result<Vec<Summary>, SessionError> {
        self.ask(|view| super::summaries_of(view.sessions, owner_of(view.claims, bot)?))
    }

    /// When each of a bot's runs began and what state it reached. A bot no object answers to
    /// has none.
    pub fn run_starts(&self, bot: &EntityId) -> Result<Vec<RunStart>, SessionError> {
        self.ask(|view| {
            Ok(match view.claims.resolve(bot.as_str()) {
                Some(owner) => super::run_starts(view.sessions, Some(owner)),
                None => Vec::new(),
            })
        })
    }

    /// The board of a bot as a boot would find it, with nothing swept.
    pub fn board(
        &self,
        bot: &EntityId,
        now: Timestamp,
        today: Option<Date>,
    ) -> Result<Board, SessionError> {
        self.ask(|view| {
            let owner = owner_of(view.claims, bot)?;
            super::find_without_sweeping(view.sessions, owner, now, today)
        })
    }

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
                    verifier: verifier(key_hash)?,
                    minted_at: at,
                    timezone,
                    day,
                };
                super::prepare_issue_key(view.sessions, issue)
            },
        )
        .await
    }

    /// Give a run a new key; the one it held is retired with `by`.
    pub async fn rekey(
        &self,
        run: &RunId,
        by: RetiredBy,
        key_hash: String,
        at: Timestamp,
    ) -> Result<(), SessionError> {
        self.to_run(run, at, move |view, run| {
            super::prepare_rekey(view.sessions, run, by, verifier(key_hash)?, at)
        })
        .await
    }

    /// Close each run of a bot that went quiet, and answer with the board as it then reads and
    /// the names of the runs closed.
    pub async fn sweep(
        &self,
        bot: &EntityId,
        at: Timestamp,
        today: Option<Date>,
    ) -> Result<(Board, Vec<String>), SessionError> {
        let bot = bot.clone();
        self.write(
            None,
            at,
            |_| "board swept".into(),
            move |view| {
                let owner = owner_of(view.claims, &bot)?;
                let mut decided = super::sweep_and_find(view.sessions, owner, at, today)?;
                let board = &mut decided.answer;
                for run in board
                    .live
                    .iter_mut()
                    .chain(board.offerable.iter_mut())
                    .chain(board.handover.iter_mut())
                {
                    rendered_run(view.claims, run);
                }
                let names = board
                    .swept
                    .iter()
                    .map(|run| name_of(view.sessions, run))
                    .collect();
                Ok(Prepared {
                    events: decided.events,
                    answer: (decided.answer, names),
                })
            },
        )
        .await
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

    /// Append an entry in a session's own words, the things it names stored by their badges.
    /// A repeat of the call reads back the entry's id.
    pub async fn journal(
        &self,
        run: &RunId,
        entry: EntryId,
        mut new: NewEntry,
        at: Timestamp,
    ) -> Result<EntryId, SessionError> {
        let held = run.clone();
        let landed = |entry: &EntryId| format!("{{\"entry\":{}}}", json_text(entry.as_str()));
        self.write(Some(run.0.clone()), at, landed, move |view| {
            new.text = stored_in(view.claims, &new.text)?;
            super::prepare_append(view.sessions, &held, entry, new)
        })
        .await
    }

    /// Rewrite one of jojobot's own entries.
    pub async fn amend_beat(
        &self,
        run: &RunId,
        entry: EntryId,
        text: String,
        at: Timestamp,
    ) -> Result<EntryId, SessionError> {
        self.to_run(run, at, move |view, run| {
            super::prepare_amend_beat(view.sessions, run, &entry, &text, at)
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

    pub async fn focus(
        &self,
        run: &RunId,
        focus: String,
        at: Timestamp,
    ) -> Result<(), SessionError> {
        self.to_run(run, at, move |view, run| {
            let focus = stored_in(view.claims, &focus)?;
            super::prepare_focus(view.sessions, run, &focus, at)
        })
        .await
    }

    pub async fn timezone(
        &self,
        run: &RunId,
        zone: String,
        at: Timestamp,
    ) -> Result<(), SessionError> {
        self.to_run(run, at, move |view, run| {
            super::prepare_timezone(view.sessions, run, Some(&zone), at)
        })
        .await
    }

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

    /// Record the runtime agent that hosts a run.
    pub async fn agent(
        &self,
        run: &RunId,
        agent: String,
        at: Timestamp,
    ) -> Result<(), SessionError> {
        self.to_run(run, at, move |view, run| {
            super::prepare_agent(view.sessions, run, &agent, at)
        })
        .await
    }

    /// Keep the moment a run was handed its charter.
    pub async fn charter_told(
        &self,
        run: &RunId,
        told: Timestamp,
        at: Timestamp,
    ) -> Result<(), SessionError> {
        self.to_run(run, at, move |view, run| {
            super::prepare_charter_told(view.sessions, run, told)
        })
        .await
    }

    /// Keep that `author` rewrote the charter of `bot`. A rewrite by the bot itself writes
    /// nothing.
    pub async fn charter_changed(
        &self,
        bot: &EntityId,
        author: &EntityId,
        by_session: Option<&str>,
        at: Timestamp,
    ) -> Result<(), SessionError> {
        let (bot, author, run) = (bot.clone(), author.clone(), by_session.map(str::to_string));
        self.write(
            run,
            at,
            |_| "charter change noted".into(),
            move |view| {
                let bot = owner_of(view.claims, &bot)?.clone();
                let author = owner_of(view.claims, &author)?.clone();
                super::prepare_charter_change(view.sessions, bot, author, at)
            },
        )
        .await
    }

    /// Restart the running total of what a run was served.
    pub async fn reset_served(&self, run: &RunId, at: Timestamp) -> Result<u64, SessionError> {
        self.to_run(run, at, move |view, run| {
            super::prepare_reset_served(view.sessions, run, &[], at)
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

    /// Close a run that lost its role to `by`.
    pub async fn close_displaced(
        &self,
        run: &RunId,
        by: RunId,
        at: Timestamp,
    ) -> Result<(), SessionError> {
        self.to_run(run, at, move |view, run| {
            super::prepare_close_displaced(view.sessions, run, by, at)
        })
        .await
    }

    /// Take a stopped run back.
    pub async fn reopen(&self, run: &RunId, at: Timestamp) -> Result<(), SessionError> {
        self.to_run(run, at, move |view, run| {
            super::prepare_reopen(view.sessions, run, None, at)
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
        let code = hash_key(code);
        self.to_run(run, at, move |view, run| {
            let offered = Window::Offered(verifier(code)?);
            super::prepare_wrap_window(view.sessions, run, offered, at)
        })
        .await
    }

    /// Open the window offered under `code` with a new key for the run. The answer is the run
    /// as it stood before.
    pub async fn open_window(
        &self,
        run: &RunId,
        code: &str,
        key_hash: String,
        at: Timestamp,
    ) -> Result<Run, SessionError> {
        let code = hash_key(code);
        self.to_run(run, at, move |view, run| {
            let (code, key) = (verifier(code)?, verifier(key_hash)?);
            let decided = super::prepare_reopen_by_wrap_code(view.sessions, run, code, key, at)?;
            Ok(Prepared {
                events: decided.events,
                answer: super::session(view.sessions, run)?,
            })
        })
        .await
    }

    /// End a wrapped run's window.
    pub async fn end_window(&self, run: &RunId, at: Timestamp) -> Result<(), SessionError> {
        self.to_run(run, at, move |view, run| {
            super::prepare_wrap_window(view.sessions, run, Window::Closed, at)
        })
        .await
    }

    /// End the window of each run named. One that cannot be ended stops none of the others
    /// and comes back with its reason.
    pub async fn end_windows(
        &self,
        runs: &[RunId],
        at: Timestamp,
    ) -> Result<Vec<(RunId, SessionError)>, SessionError> {
        let runs = runs.to_vec();
        self.write(
            None,
            at,
            |_| "wrap windows ended".into(),
            move |view| {
                let decided = runs.into_iter().map(|run| {
                    let ended = super::prepare_wrap_window(view.sessions, &run, Window::Closed, at);
                    ended.map_err(|e| (run, e))
                });
                Ok(each(decided))
            },
        )
        .await
    }

    /// Write a batch of counts as one append, in order. A count the State refuses stops none
    /// of the others and comes back with its reason.
    pub async fn count(
        &self,
        counts: Vec<Counted>,
        at: Timestamp,
    ) -> Result<Vec<SessionError>, SessionError> {
        self.write(
            None,
            at,
            |_| String::new(),
            move |view| {
                Ok(each(counts.into_iter().map(|counted| match counted {
                    Counted::Call(key) => {
                        super::prepare_usage(view.sessions, usage_key(view.claims, key)?, 1)
                    }
                    Counted::Served { run, chars, day } => {
                        super::prepare_served(view.sessions, &RunId(run), day, chars)
                    }
                })))
            },
        )
        .await
    }

    /// One write that names the run it changes.
    async fn to_run<T: Send + 'static>(
        &self,
        run: &RunId,
        at: Timestamp,
        decide: impl FnOnce(FamilyView<'_>, &RunId) -> Result<Prepared<T>, SessionError>
        + Send
        + 'static,
    ) -> Result<T, SessionError> {
        let held = run.clone();
        let landed = |_: &T| "run written".to_string();
        self.write(Some(run.0.clone()), at, landed, move |view| {
            decide(view, &held)
        })
        .await
    }

    /// One write. `run` is the run its events are attributed to, and `landed` the text a
    /// repeat of the call reads back in place of writing twice.
    async fn write<T: Send + 'static>(
        &self,
        run: Option<String>,
        at: Timestamp,
        landed: impl FnOnce(&T) -> String + Send + 'static,
        decide: impl FnOnce(FamilyView<'_>) -> Result<Prepared<T>, SessionError> + Send + 'static,
    ) -> Result<T, SessionError> {
        self.log
            .execute(run, at, Member::Sessions, move |view| {
                let decided = decide(view)?;
                let landed = landed(&decided.answer);
                Ok(Prepared {
                    events: decided.events,
                    answer: (decided.answer, landed),
                })
            })
            .await
    }
}

/// The events of every decision that was made, with the reason of each that was not.
fn each<E>(decided: impl Iterator<Item = Result<Prepared<()>, E>>) -> Prepared<Vec<E>> {
    let mut all = Prepared::nothing(Vec::new());
    for one in decided {
        match one {
            Ok(one) => all.events.extend(one.events),
            Err(why) => all.answer.push(why),
        }
    }
    all
}

/// The object a bot's handle names: a run is held under the permanent id of its bot, never
/// under the handle the bot wears now.
fn owner_of<'a>(claims: &'a Claims, bot: &EntityId) -> Result<&'a ObjectId, SessionError> {
    claims
        .resolve(bot.as_str())
        .ok_or_else(|| SessionError::Refused(format!("no object answers to {bot}")))
}

/// The handle a bot wears today, else its permanent id.
fn handle_of(claims: &Claims, bot: &ObjectId) -> EntityId {
    claims
        .handle(bot)
        .unwrap_or_else(|| EntityId(bot.0.clone()))
}

/// The name a run answers to: its public name, or its card id when it has none.
fn name_of(state: &State, run: &RunId) -> String {
    super::public_name(state, run).map_or_else(|| run.0.clone(), str::to_string)
}

fn verifier(hash: String) -> Result<Verifier, SessionError> {
    Verifier::try_from(hash).map_err(SessionError::Refused)
}

/// The log's key of a call: the bot by its permanent id, the run by its public name.
fn usage_key(claims: &Claims, key: CallKey) -> Result<UsageKey, SessionError> {
    let bot = key.bot.as_ref().map(|bot| {
        let held = claims.resolve(bot.as_str()).cloned();
        held.ok_or_else(|| SessionError::Refused(format!("no bot answers to {bot}")))
    });
    let (outcome, fix_by, code) = key.outcome.tokens();
    let word = |text: &str| (!text.is_empty()).then(|| text.to_string());
    Ok(UsageKey {
        bot: bot.transpose()?,
        day: key.day,
        outcome: outcome.to_string(),
        fix_by: word(fix_by),
        code: word(code),
        run: key.run.map(RunId),
        verb: key.verb,
    })
}
