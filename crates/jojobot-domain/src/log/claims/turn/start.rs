//! **A run starts**: the run a caller goes on in, the agent it runs under, the operator's word that
//! let it and the role it holds, decided at once over what every family holds and saved as one.
//! A start that is refused leaves everything as it was.

use std::collections::BTreeSet;

use super::*;
use crate::challenge::Redemption;
use crate::log::sessions::{Board, Change as Changed, Run, SessionEvent, Verifier, Window};
use crate::memory::filter::Test;
use crate::memory::{EntityKind, kinds};
use crate::session::role_agent::claim_lacks_required_agent;
use crate::session::{self, RetiredBy, SessionState};
use crate::teaching::events::TeachingEvent;
use crate::text::FRESH_FOCUS;
use crate::voucher::Voucher;

pub use super::engine::{Claim, Displaced};

/// What a caller asks of the door.
#[derive(Debug, Clone)]
pub enum Ask {
    /// It names nothing. A run it is in goes on, a bot with none in flight starts one, and any
    /// other caller is given the choice.
    Look,
    New {
        offered_at: Option<Timestamp>,
    },
    /// The run of this name, which stopped or went quiet.
    PickUp(String),
    /// The wrapped run this code reopens.
    Reopen(String),
}

/// A start, as it was asked for.
#[derive(Debug, Clone)]
pub struct Start {
    pub bot: EntityId,
    pub ask: Ask,
    /// The run whose key came with the call.
    pub carried: Option<RunId>,
    pub compacted: bool,
    pub claim: Option<String>,
    pub agent: Option<String>,
    pub word: Option<Word>,
    /// The key the run is opened with from now on.
    pub key: String,
    pub zone: Option<String>,
    /// The day the caller says it is in, and the day it is.
    pub day: Option<Date>,
    pub today: Date,
    pub quiet_after: jiff::SignedDuration,
}

/// What the door answers.
#[derive(Debug)]
pub enum Door {
    Begun(Box<Begun>),
    /// The bot has work in flight, and nothing was started.
    Choice(Box<Board>),
}

/// A run its caller is in.
#[derive(Debug)]
pub struct Begun {
    pub run: RunId,
    pub how: How,
    /// The run's record as it stands, once it has one.
    pub record: Option<Run>,
    /// The bot's runs as the start found them.
    pub board: Board,
    pub role: Option<(String, Claim)>,
    pub granted: Option<(EntityId, Voucher)>,
    /// The request that asked for this agent.
    pub request: Option<EntityId>,
}

/// How a run came to its caller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum How {
    GoesOn,
    /// It was named in a report, by a caller that holds no key to it.
    Reported,
    New,
    PickedUp {
        last_wrote: Timestamp,
    },
    Reopened,
}

/// Why no run was started.
#[derive(Debug, thiserror::Error)]
pub enum Refused {
    #[error(transparent)]
    Memory(#[from] MemoryError),
    #[error("the name is no name of a run")]
    NoName,
    #[error("no run goes by that name")]
    NoRun,
    #[error("the run is another bot's")]
    AnotherBots,
    #[error("run {0} has written nothing")]
    Unwritten(String),
    #[error("run {run} wrote at {wrote}")]
    StillWriting {
        run: String,
        wrote: Timestamp,
        free_at: Timestamp,
    },
    #[error("run {0} is wrapped")]
    Wrapped(String),
    #[error("no free name could be drawn for a run")]
    NoFreeName,
    #[error("no wrapped run answers to the code")]
    WrapCodeUnknown,
    #[error("a newer run of the bot has started")]
    WrapCodeOutrun,
    #[error("the code's window closed at {at}")]
    WrapCodeLate { at: Timestamp, zone: Option<String> },
    /// The one refusal that is saved: the try is counted.
    #[error("the code for {challenge} is wrong, {tries} times")]
    WrongCode {
        challenge: EntityId,
        tries: u32,
        void: bool,
    },
    #[error("the challenge {0} is not held")]
    NoChallenge(EntityId),
    #[error("the challenge {0} is for {1}")]
    AnotherBotsChallenge(EntityId, EntityId),
    #[error("the challenge {0} takes no code: {1:?}")]
    ChallengeOver(EntityId, Redemption),
    #[error("the request {0} asked for another agent")]
    AnotherAgent(EntityId),
    #[error("the agent wrapped run {0} at {1}")]
    AgentFinished(String, Timestamp),
    #[error("the role {0} needs an agent")]
    NeedsAgent(String),
    #[error("{} live runs", .0.len())]
    WhichRun(Vec<String>),
}

impl super::super::Refuses for Refused {}

const RUN_DRAWS: usize = 64;
const COMPACTION_BEAT: &str = "compaction";
const COMPACTED: &str = "The run reported that its context was compacted: what it was taught and \
    shown before is forgotten, and the answers from here teach and show as to a fresh session.";

impl Turn<'_> {
    /// **One start, whole**, and what its caller is refused with.
    pub fn start(&mut self, start: Start) -> Result<Result<Door, Refused>, Refused> {
        match self.begin(start) {
            Err(wrong @ Refused::WrongCode { .. }) => Ok(Err(wrong)),
            begun => begun.map(Ok),
        }
    }

    fn begin(&mut self, start: Start) -> Result<Door, Refused> {
        let owner = self.now.resolve(start.bot.as_str()).cloned();
        let owner = owner.ok_or_else(|| self.now.unknown_entity(&start.bot))?;
        self.now.writable(&owner)?;
        self.hear(&start)?;
        let board = self.runs.board(&self.now, &owner, self.at, start.day);
        if start.compacted && start.carried.is_none() {
            return self.reported(&start, &owner, board);
        }
        let reopening = matches!(start.ask, Ask::Reopen(_));
        let role = self.role_asked(&start)?.filter(|_| !reopening);
        // A run goes on when its caller says its context was compacted, or claims a role while the
        // run is still open.
        let over = |run: &Run| run.wrote && run.read_state(self.at, None).is_terminal();
        let open = |run: &RunId| !self.runs.run(&run.0).is_some_and(over);
        let goes_on = |run: &RunId| start.compacted || role.is_some() && open(run);
        let own = start.carried.clone().filter(goes_on);
        let request = match reopening {
            true => None,
            false => self.admits(&start, own.as_ref(), role.as_deref())?,
        };
        let (run, how) = match (&start.ask, own) {
            (Ask::Look, Some(run)) => (run, How::GoesOn),
            (Ask::Look, None) if !board.live.is_empty() || board.offerable.is_some() => {
                return Ok(Door::Choice(Box::new(board)));
            }
            (Ask::Look, None) => (self.new_run(&start, owner)?, How::New),
            (Ask::New { offered_at }, _) => {
                let run = self.new_run(&start, owner)?;
                // Its answer leaves the charter out, which the offer carried, if one did.
                self.charter_told(&run, offered_at.unwrap_or(session::NEVER_TOLD))?;
                (run, How::New)
            }
            (Ask::PickUp(name), _) => self.pick_up(&start, &owner, name)?,
            (Ask::Reopen(code), _) => (self.reopen(&start, &owner, code)?, How::Reopened),
        };
        self.run = Some(run.clone());
        if start.compacted {
            self.forget_context(&run)?;
        }
        if let Some(agent) = &start.agent {
            let hosts = self.agent_of(&run).as_ref() == Some(agent);
            if let Some(over) = self.runs.wrapped_by(agent, Some(&run)).filter(|_| !hosts) {
                return Err(Refused::AgentFinished(
                    over.run.0.clone(),
                    over.wrapped_at(),
                ));
            }
            self.first_write(&run, FRESH_FOCUS)?;
            self.set(&run, Changed::Agent(agent.clone()))?;
        }
        let word = start.word.as_ref();
        let granted = word
            .map(|word| self.redeem(word, &start, &run))
            .transpose()?;
        let role = role.map(|role| {
            let mark = self.mark();
            let claim = self.claim(&start, &run, &role).unwrap_or_else(|refused| {
                self.back_to(&mark);
                Claim::Failed(refused)
            });
            (role, claim)
        });
        if let Some((role, Claim::Taken(_))) = &role {
            self.first_write(&run, &format!("claimed the {role} role"))?;
        }
        let record = self.record_of(&run);
        Ok(Door::Begun(Box::new(Begun {
            run,
            how,
            record,
            board,
            role,
            granted,
            request,
        })))
    }

    /// The agent a run was last hosted by.
    pub(super) fn agent_of(&self, run: &RunId) -> Option<String> {
        self.runs.run(&run.0)?.agent.clone()
    }

    /// The role the caller claims, or else the one its bot carries.
    fn role_asked(&self, start: &Start) -> Result<Option<String>, MemoryError> {
        if start.claim.is_some() {
            return Ok(start.claim.clone());
        }
        let carried = self.now.fields_of(&start.bot)?.remove(memory::CLAIMS_ROLE);
        Ok(carried
            .map(|role| role.trim().to_string())
            .filter(|role| !role.is_empty()))
    }

    /// **A caller that lost its key reports the compaction of its bot's one live run.** A name is
    /// not a key, so the report is written and nothing else is: no agent, no role and no voucher.
    /// The agent that hosts the run answers for a caller that names none.
    fn reported(&mut self, start: &Start, owner: &ObjectId, board: Board) -> Result<Door, Refused> {
        let run = match self.runs.open(owner, self.at)[..] {
            [run] => run.run.clone(),
            ref live => {
                return Err(Refused::WhichRun(
                    live.iter().map(|run| run.run.0.clone()).collect(),
                ));
            }
        };
        // A wrap code beside the report reopens nothing, and asks for no agent.
        let request = match start.ask {
            Ask::Reopen(_) => None,
            _ => self.admits(start, Some(&run), self.role_asked(start)?.as_deref())?,
        };
        self.run = Some(run.clone());
        self.forget_context(&run)?;
        let begun = Begun {
            run,
            how: How::Reported,
            record: None,
            board,
            role: None,
            granted: None,
            request,
        };
        Ok(Door::Begun(Box::new(begun)))
    }

    /// **The agent a start runs under is the one it was asked for**, and a bot that requires one
    /// is started by none. The operator's word stands in for either. Answers the request.
    fn admits(
        &self,
        start: &Start,
        own: Option<&RunId>,
        role: Option<&str>,
    ) -> Result<Option<EntityId>, Refused> {
        let runs_agent = match &start.ask {
            Ask::PickUp(name) => self.agent_of(&RunId(name.clone())),
            Ask::Look => own
                .or(start.carried.as_ref())
                .and_then(|run| self.agent_of(run)),
            _ => None,
        };
        let sent = start.agent.as_deref();
        let bot = Test::Equals(start.bot.to_string());
        let requests = kinds::with_ways().filter_map(|(kind, ways)| {
            let kind = Some(EntityKind::of(kind.token));
            Some(self.now.keys_holding(ways.stands_for?, &bot, kind))
        });
        let fields = |thing: EntityId| Ok((thing.clone(), self.now.fields_of(&thing)?));
        let requests = requests
            .flatten()
            .map(fields)
            .collect::<Result<Vec<_>, MemoryError>>()?;
        let agent = sent.or(runs_agent.as_deref());
        let bound = match kinds::request_binding(&requests, agent) {
            Err(request) if start.word.is_none() => return Err(Refused::AnotherAgent(request)),
            bound => bound.ok().flatten(),
        };
        let (_, bot) = fields(start.bot.clone())?;
        let by_word = start.word.is_some();
        match claim_lacks_required_agent(Some(&bot), sent, runs_agent.as_deref(), by_word) {
            true => Err(Refused::NeedsAgent(
                role.unwrap_or(start.bot.slug()).to_string(),
            )),
            false => Ok(bound),
        }
    }

    /// **A run under a name nothing has.** Only its key is noted, so a start that never works leaves no record.
    fn new_run(&mut self, start: &Start, bot: ObjectId) -> Result<RunId, Refused> {
        self.end_windows(&bot)?;
        let drawn = (0..RUN_DRAWS).map(|_| crate::handle::draw(session::RUN_LEN));
        let mut free = drawn.filter(|name| self.runs.run(name).is_none());
        let run = RunId(free.next().ok_or(Refused::NoFreeName)?);
        self.open(&run, bot, &start.key)?;
        if start.zone.is_some() {
            self.set(&run, Changed::Timezone(start.zone.clone()))?;
        }
        if start.day.is_some() {
            self.set(&run, Changed::StatedDay(start.day))?;
        }
        Ok(run)
    }

    /// Hand out the first key of a run, or another one of a run that has none.
    fn open(&mut self, run: &RunId, bot: ObjectId, key: &str) -> Result<(), MemoryError> {
        let (run, verifier) = (run.clone(), Verifier::of(key));
        self.file(SessionEvent::SessionKeyIssued {
            run,
            bot,
            verifier,
            minted_at: self.at,
        })
    }

    /// **Take up a run that stopped, or went quiet long enough.** Another caller holds it from here
    /// on, so its key is new, its vouchers are void and what it was taught is forgotten. A run that
    /// told its story stays closed.
    fn pick_up(
        &mut self,
        start: &Start,
        owner: &ObjectId,
        name: &str,
    ) -> Result<(RunId, How), Refused> {
        if !session::is_readable_sid(name) {
            return Err(Refused::NoName);
        }
        let held = self
            .runs
            .named(name, self.at)
            .ok_or(Refused::NoRun)?
            .clone();
        if self.now.survivor(&held.bot) != owner {
            return Err(Refused::AnotherBots);
        }
        if !held.wrote {
            return Err(Refused::Unwritten(held.run.0));
        }
        let (run, at, last_wrote) = (held.run.clone(), self.at, held.last_beat());
        let free_at = last_wrote + start.quiet_after;
        match held.state {
            SessionState::Active if at < free_at => {
                return Err(Refused::StillWriting {
                    run: run.0,
                    wrote: last_wrote,
                    free_at,
                });
            }
            SessionState::Wrapped => return Err(Refused::Wrapped(run.0)),
            _ => {}
        }
        self.void_vouchers(&run.0)?;
        self.forget_teachings(&run);
        match held.key {
            Some(verifier) => {
                let (by, replaced_by) = (RetiredBy::Resumed, Some(Verifier::of(&start.key)));
                self.file(SessionEvent::SessionKeyRetired {
                    run: run.clone(),
                    verifier,
                    by,
                    at,
                    replaced_by,
                })?;
            }
            None => self.open(&run, held.bot, &start.key)?,
        }
        if let Some(day) = start.day.or(held.stated_day) {
            self.set(&run, Changed::TakenOn(day))?;
        }
        if held.state != SessionState::Active {
            let state = SessionState::Active;
            self.set(
                &run,
                Changed::State {
                    state,
                    by: None,
                    displaced_by: None,
                },
            )?;
        }
        if start.zone.is_some() {
            self.set(&run, Changed::Timezone(start.zone.clone()))?;
        }
        if start.day.is_some() {
            self.set(&run, Changed::StatedDay(start.day))?;
        }
        Ok((run, How::PickedUp { last_wrote }))
    }

    /// **Reopen the wrapped run a code was handed out for**, once, while its window is open and no
    /// newer run of the bot has begun.
    fn reopen(&mut self, start: &Start, owner: &ObjectId, code: &str) -> Result<RunId, Refused> {
        let runs = self.runs.of(owner);
        let offered = Window::Offered(Verifier::of(code));
        let wrapped = runs
            .iter()
            .find(|run| run.window == offered)
            .ok_or(Refused::WrapCodeUnknown)?;
        if runs.iter().any(|run| run.started_at > wrapped.started_at) {
            return Err(Refused::WrapCodeOutrun);
        }
        if let Some(at) = wrapped.window_ends_at().filter(|end| self.at >= *end) {
            return Err(Refused::WrapCodeLate {
                at,
                zone: wrapped.timezone.clone(),
            });
        }
        let (run, bot) = (wrapped.run.clone(), wrapped.bot.clone());
        self.set(&run, Changed::WrapWindow(Window::Open(Verifier::of(code))))?;
        self.open(&run, bot, &start.key)?;
        Ok(run)
    }

    /// **Keep that `run` is told `lessons`, or none of them**: when it was told some before, those
    /// are the answer and nothing is kept.
    pub fn tell(&mut self, run: &RunId, lessons: &BTreeSet<String>) -> BTreeSet<String> {
        let before = |lesson: &&String| self.before.teaching.told(run, lesson);
        let before: BTreeSet<_> = lessons.iter().filter(before).cloned().collect();
        if before.is_empty() {
            let told = lessons.iter().map(|lesson| TeachingEvent::Recorded {
                run: run.clone(),
                domain: lesson.clone(),
                taught_at: self.at,
            });
            self.change.beside.extend(told.map(Member::Teaching));
        }
        before
    }

    /// What `run` was told is told again.
    pub fn forget_teachings(&mut self, run: &RunId) {
        if self.before.teaching.all().contains_key(run) {
            let forgotten = TeachingEvent::Cleared { run: run.clone() };
            self.change.beside.push(Member::Teaching(forgotten));
        }
    }

    /// **A run lost its context, and stays the run it was**: it is taught anew, its chronology says
    /// so, and what it was handed is counted from here.
    fn forget_context(&mut self, run: &RunId) -> Result<(), MemoryError> {
        self.forget_teachings(run);
        self.first_write(run, "reported a compaction")?;
        let held = self.runs.written(&run.0)?;
        let line = held
            .entries
            .iter()
            .find(|entry| entry.beat.as_deref() == Some(COMPACTION_BEAT));
        let (line, day, total) = (line.map(|line| line.id.clone()), held.day(), held.served);
        self.line(run, line, COMPACTION_BEAT, COMPACTED.into(), day)?;
        self.file(SessionEvent::ServedReset {
            run: run.clone(),
            previous_total: total,
            at: self.at,
        })
    }
}

#[cfg(test)]
mod start_tests;
