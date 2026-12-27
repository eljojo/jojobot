//! The concrete sessions handle. A read borrows the writer's State; a verb settles, decides
//! and appends inside one job of that writer. Minted ids and moments are the caller's.

use std::sync::Arc;

use jiff::{Timestamp, civil::Date};

use super::{Board, Prepared, Run, Summary, UsageKey};
use crate::log::claims::{Serial, State as Claims};
use crate::log::command::Log;
use crate::log::projection::{FamilyPort, FamilyView, Member};
use crate::log::{ObjectId, RunId, SessionCardId};
use crate::memory::EntityId;
use crate::session::mention::{rendered_run, stored_in};
use crate::session::{RunStart, SessionError, SessionId};
use crate::usage::CallKey;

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
    #[cfg(any(test, feature = "testing", feature = "room-harness"))]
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

    /// The bot and the run `key` opens, by the names others read.
    pub fn whose_key(&self, key: &str, now: Timestamp) -> Option<(String, String)> {
        self.read(|view| {
            let held = super::opened_by(view.sessions, key, now)?;
            Some((handle_of(view.claims, &held.bot).0, held.name))
        })?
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

    /// The board of a bot as a boot finds it: no run is closed, and each run quiet past the
    /// limit reads as abandoned.
    pub fn board(
        &self,
        bot: &EntityId,
        now: Timestamp,
        today: Option<Date>,
    ) -> Result<Board, SessionError> {
        // A State that is not lent is a store that could not be reached, which a retry can
        // outlast; a run that does not read is damage, and comes back as such.
        self.read(|view| {
            let owner = owner_of(view.claims, bot)?;
            super::find(view.sessions, view.claims, owner, now, today)
        })
        .unwrap_or_else(|| {
            Err(SessionError::Store(
                "the sessions State is not available".into(),
            ))
        })
    }

    /// **The run's record, begun by its first write.** See [`super::prepare_first_write`].
    pub async fn first_write(
        &self,
        run: &RunId,
        focus: String,
        at: Timestamp,
    ) -> Result<(), SessionError> {
        self.to_run(run, at, move |view, run| {
            let focus = stored_in(view.claims, &focus).unwrap_or(focus);
            super::prepare_first_write(view.sessions, run, &focus)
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
    pub(super) async fn to_run<T: Send + 'static>(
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
    pub(super) async fn write<T: Send + 'static>(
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
pub(super) fn owner_of<'a>(
    claims: &'a Claims,
    bot: &EntityId,
) -> Result<&'a ObjectId, SessionError> {
    claims
        .resolve(bot.as_str())
        .ok_or_else(|| SessionError::Refused(format!("no object answers to {bot}")))
}

/// The handle a bot wears today, else its permanent id.
pub fn handle_of(claims: &Claims, bot: &ObjectId) -> EntityId {
    claims
        .handle(bot)
        .unwrap_or_else(|| EntityId(bot.0.clone()))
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
