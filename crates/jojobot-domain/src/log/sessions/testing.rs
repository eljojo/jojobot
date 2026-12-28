//! Runs as a case puts them on the log past the verbs: over the same memory and the same writer.

use jiff::{Timestamp, civil::Date};

use super::{Change, Run, SessionEvent, Started, State, Verifier};
use crate::actor::Actor;
use crate::log::claims::turn::{Counted, Turn};
use crate::log::claims::{Reads, State as Claims, Writes};
use crate::log::projection::FamilyView;
use crate::log::{ObjectId, RunId, SessionCardId};
use crate::memory::{EntityId, MemoryError};
use crate::session::{EntryId, RetiredBy, SessionState};

#[derive(Clone)]
pub struct Runs {
    pub reads: Reads,
    pub writes: Writes,
}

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

impl Runs {
    pub fn ask<T>(&self, read: impl FnOnce(FamilyView<'_>) -> T) -> T {
        self.reads.over(read).expect("the runs are read")
    }

    /// Every run that wrote, whosever it is, newest first.
    pub fn all(&self) -> Vec<Run> {
        self.ask(|view| view.sessions.all().into_iter().cloned().collect())
    }

    /// The runs of one bot, newest first.
    pub fn of(&self, bot: &str) -> Vec<Run> {
        let runs = |view: FamilyView<'_>| {
            let owner = view.claims.resolve(bot)?;
            Some(view.sessions.of(owner).into_iter().cloned().collect())
        };
        self.ask(runs).unwrap_or_default()
    }

    async fn turn(&self, act: impl FnOnce(&mut Turn<'_>) + Send + 'static) {
        self.try_turn(act).await.expect("the log takes the events");
    }

    async fn try_turn(
        &self,
        act: impl FnOnce(&mut Turn<'_>) + Send + 'static,
    ) -> Result<(), MemoryError> {
        let act = move |turn: &mut Turn<'_>| {
            act(turn);
            Ok::<_, MemoryError>(((), String::new()))
        };
        let by = Actor::System("jojobot".into());
        self.writes.decide(by, None, act).await
    }

    /// Wrap a run, and answer what the log said, for a case whose store may not answer.
    pub async fn wrap(&self, run: &str, at: Timestamp) -> Result<(), MemoryError> {
        let change = Change::State {
            state: SessionState::Wrapped,
            by: None,
            displaced_by: None,
        };
        let run = RunId(run.into());
        self.try_turn(move |turn| {
            turn.file(SessionEvent::SessionChanged { run, change, at })
                .expect("the event applies");
        })
        .await
    }

    /// Put what `events` makes of the State on the log.
    pub async fn put<E>(&self, events: E)
    where
        E: FnOnce(&State, &Claims) -> Vec<SessionEvent> + Send + 'static,
    {
        let put = |turn: &mut Turn<'_>| {
            for event in events(&turn.runs, &turn.now) {
                turn.file(event).expect("the event applies");
            }
        };
        self.turn(put).await;
    }

    pub async fn begin(&self, begin: Begin) {
        self.put(move |_, claims| {
            // A case may have a run of a bot nothing has made.
            let bot = claims.resolve(begin.bot.as_str()).cloned();
            let started = Started {
                card: SessionCardId(begin.run.0.clone()),
                run: begin.run.clone(),
                bot: bot.unwrap_or(ObjectId(begin.bot.0)),
                focus: begin.focus,
                started_at: begin.started_at,
                timezone: begin.timezone,
                started_on: begin.started_on,
            };
            let told = begin.charter_told.map(|told| SessionEvent::SessionChanged {
                run: begin.run,
                change: Change::CharterTold(told),
                at: begin.started_at,
            });
            [SessionEvent::SessionStarted(started)]
                .into_iter()
                .chain(told)
                .collect()
        })
        .await;
    }

    /// Append an entry the run wrote at `at`.
    pub async fn say(&self, run: &str, text: &str, at: Timestamp) {
        let (run, text) = (RunId(run.into()), text.to_string());
        self.put(move |runs, _| {
            let ordinal = runs.run(&run.0).expect("the run is held").entries.len() as u64 + 1;
            vec![SessionEvent::JournalEntryWritten {
                run,
                entry: EntryId(format!("e{ordinal}")),
                ordinal,
                at,
                on: None,
                text,
                beat: None,
                closing: false,
                closing_focus: None,
            }]
        })
        .await;
    }

    /// Give a run another key, as a boot that takes it up does, or its first one.
    pub async fn key(&self, run: &str, key: &str, at: Timestamp) {
        let (run, key) = (RunId(run.into()), Verifier::of(key));
        self.put(move |runs, _| {
            let held = runs.run(&run.0).expect("the run is held");
            vec![match held.key.clone() {
                Some(verifier) => {
                    let (by, replaced_by) = (RetiredBy::Resumed, Some(key));
                    SessionEvent::SessionKeyRetired {
                        run,
                        verifier,
                        by,
                        at,
                        replaced_by,
                    }
                }
                None => {
                    let bot = held.bot.clone();
                    SessionEvent::SessionKeyIssued {
                        run,
                        bot,
                        verifier: key,
                        minted_at: at,
                    }
                }
            }]
        })
        .await;
    }

    /// Note a run of `bot` that has a key and has written nothing.
    pub async fn note(&self, run: &str, bot: &str, key: &str, at: Timestamp) {
        let (run, bot, verifier) = (RunId(run.into()), bot.to_string(), Verifier::of(key));
        self.put(move |_, claims| {
            let bot = claims.resolve(&bot).cloned().unwrap_or(ObjectId(bot));
            vec![SessionEvent::SessionKeyIssued {
                run,
                bot,
                verifier,
                minted_at: at,
            }]
        })
        .await;
    }

    pub async fn abandon(&self, run: &str, at: Timestamp) {
        let state = SessionState::Abandoned;
        let change = Change::State {
            state,
            by: None,
            displaced_by: None,
        };
        let run = RunId(run.into());
        self.put(move |_, _| vec![SessionEvent::SessionChanged { run, change, at }])
            .await;
    }

    pub async fn count(&self, counted: Vec<Counted>) {
        let count = |turn: &mut Turn<'_>| {
            counted
                .into_iter()
                .for_each(|one| turn.count(one).expect("the count is kept"));
        };
        self.turn(count).await;
    }
}
