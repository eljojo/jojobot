//! **A run starts**: the run a caller goes on in, the agent it runs under, the operator's word that
//! let it and the role it holds, decided at once over what every family holds and saved as one.
//! A start that is refused leaves everything as it was.

use super::*;
use crate::challenge::Redemption;
use crate::log::sessions::{Board, IssueKey, Run, Verifier, Window};
use crate::memory::EntityKind;
use crate::memory::bot_request::{self, RequestBinding, request_binding};
use crate::memory::filter::Test;
use crate::session::role_agent::claim_lacks_required_agent;
use crate::session::{self, EntryId, NewEntry, RetiredBy, SessionError, SessionState};
use crate::text::FRESH_FOCUS;
use crate::voucher::Voucher;

pub use super::engine::{Claim, Displaced, chart_heads};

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
    #[error(transparent)]
    Run(#[from] SessionError),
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
        self.hear(&start)?;
        let board = sessions::find(&self.runs, &self.now, &owner, self.at, start.day)?;
        if start.compacted && start.carried.is_none() {
            return self.reported(&owner, board);
        }
        let reopening = matches!(start.ask, Ask::Reopen(_));
        let role = self.role_asked(&start)?.filter(|_| !reopening);
        // A run goes on when its caller says its context was compacted, or claims a role while the
        // run is still open.
        let open = |run: &RunId| {
            !sessions::state_read(&self.runs, &run.0, self.at)
                .is_some_and(|state| state.is_terminal())
        };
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
            (Ask::Look, None) => (self.new_run(&start, owner, &board)?, How::New),
            (Ask::New { offered_at }, _) => {
                let run = self.new_run(&start, owner, &board)?;
                // Its answer leaves the charter out, which the offer carried, if one did.
                let told = offered_at.unwrap_or(session::NEVER_TOLD);
                self.to_runs(|runs| sessions::prepare_charter_told(runs, &run, told))?;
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
            self.first_write(&run, FRESH_FOCUS)?;
            let at = self.at;
            self.to_runs(|runs| sessions::prepare_agent(runs, &run, agent, at))?;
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
        let record = self.record_of(&run)?;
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

    /// The record of a run, as a reader is served it.
    pub fn record_of(&self, run: &RunId) -> Result<Option<Run>, SessionError> {
        let mut held = sessions::run_named(&self.runs, &run.0)?;
        if let Some(held) = &mut held {
            session::mention::rendered_run(&self.now, held);
        }
        Ok(held)
    }

    /// Make the run's record, where it has none.
    pub fn first_write(&mut self, run: &RunId, focus: &str) -> Result<(), SessionError> {
        let stored = session::mention::stored_in(&self.now, focus);
        let focus = stored.unwrap_or_else(|_| focus.to_string());
        self.to_runs(|runs| sessions::prepare_first_write(runs, run, &focus))
    }

    /// The agent a run was last hosted by.
    pub(super) fn agent_of(&self, run: &RunId) -> Option<String> {
        sessions::session(&self.runs, run).ok()?.agent
    }

    /// The role the caller claims, or else the one its bot carries.
    fn role_asked(&self, start: &Start) -> Result<Option<String>, MemoryError> {
        if start.claim.is_some() {
            return Ok(start.claim.clone());
        }
        let carried = Reads::fields_from(&self.now, &start.bot)?.remove(memory::CLAIMS_ROLE);
        Ok(carried
            .map(|role| role.trim().to_string())
            .filter(|role| !role.is_empty()))
    }

    /// **A caller that lost its key reports the compaction of its bot's one live run.** A name is
    /// not a key, so the report is written and nothing else is: no agent, no role and no voucher.
    fn reported(&mut self, owner: &ObjectId, board: Board) -> Result<Door, Refused> {
        let mut live = sessions::live_runs(&self.runs, owner, self.at);
        let run = match live.len() {
            1 => live.remove(0).run,
            _ => {
                return Err(Refused::WhichRun(
                    live.into_iter().map(|held| held.name).collect(),
                ));
            }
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
            request: None,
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
        let requests = Reads::keys_holding_from(
            &self.now,
            bot_request::TARGET_BOT,
            &Test::Equals(start.bot.to_string()),
            EntityKind::from_token(bot_request::KIND),
        )?;
        let fields = |thing: EntityId| Ok((thing.clone(), Reads::fields_from(&self.now, &thing)?));
        let requests = requests
            .into_iter()
            .map(fields)
            .collect::<Result<Vec<_>, MemoryError>>()?;
        let bound = match request_binding(&requests, sent.or(runs_agent.as_deref())) {
            RequestBinding::Bound(request) => Some(request),
            RequestBinding::Mismatch(request) if start.word.is_none() => {
                return Err(Refused::AnotherAgent(request));
            }
            _ => None,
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

    /// **A run under a name nothing has.** It ends the window of every run of the bot that wrapped.
    /// Only its key is noted, so a start that never works leaves no record.
    fn new_run(&mut self, start: &Start, bot: ObjectId, board: &Board) -> Result<RunId, Refused> {
        let at = self.at;
        for run in &board.windows_open {
            self.to_runs(|runs| sessions::prepare_wrap_window(runs, run, Window::Closed, at))?;
        }
        let drawn = (0..RUN_DRAWS).map(|_| crate::handle::draw(session::RUN_LEN));
        let mut free = drawn.filter(|name| sessions::held_named(&self.runs, name, at).is_none());
        let run = RunId(free.next().ok_or(Refused::NoFreeName)?);
        let issue = IssueKey {
            run: run.clone(),
            bot,
            verifier: Verifier::of(&start.key),
            minted_at: at,
            timezone: start.zone.clone(),
            day: start.day,
        };
        self.to_runs(|runs| sessions::prepare_issue_key(runs, issue))?;
        Ok(run)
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
        let held = sessions::held_named(&self.runs, name, self.at).ok_or(Refused::NoRun)?;
        if self.now.survivor(&held.bot) != owner {
            return Err(Refused::AnotherBots);
        }
        if held.card.is_none() {
            return Err(Refused::Unwritten(held.name));
        }
        let (run, at) = (held.run, self.at);
        let record = sessions::session(&self.runs, &run)?;
        let last_wrote = record.last_beat();
        let free_at = last_wrote + start.quiet_after;
        match record.state {
            SessionState::Active if at < free_at => {
                return Err(Refused::StillWriting {
                    run: held.name,
                    wrote: last_wrote,
                    free_at,
                });
            }
            SessionState::Wrapped => return Err(Refused::Wrapped(held.name)),
            _ => {}
        }
        self.void_vouchers(&held.name)?;
        self.forget_teachings(&run);
        let key = Verifier::of(&start.key);
        self.to_runs(|runs| {
            sessions::prepare_rekey(runs, &run, RetiredBy::Resumed, key, at, start.day)
        })?;
        self.to_runs(|runs| sessions::prepare_reopen(runs, &run, None, at))?;
        if let Some(zone) = &start.zone {
            self.to_runs(|runs| sessions::prepare_timezone(runs, &run, Some(zone), at))?;
        }
        if start.day.is_some() {
            self.to_runs(|runs| sessions::prepare_stated_day(runs, &run, start.day, at))?;
        }
        Ok((run, How::PickedUp { last_wrote }))
    }

    /// **Reopen the wrapped run a code was handed out for**, once, while its window is open and no
    /// newer run of the bot has begun.
    fn reopen(&mut self, start: &Start, owner: &ObjectId, code: &str) -> Result<RunId, Refused> {
        let runs = sessions::sessions_of(&self.runs, owner)?;
        let offered = Window::Offered(Verifier::of(code));
        let wrapped = runs
            .iter()
            .find(|run| run.window == offered)
            .ok_or(Refused::WrapCodeUnknown)?;
        if runs.iter().any(|run| run.started_at > wrapped.started_at) {
            return Err(Refused::WrapCodeOutrun);
        }
        if wrapped.window_lapsed_at(self.at)
            && let Some(at) = wrapped.window_ends_at()
        {
            return Err(Refused::WrapCodeLate {
                at,
                zone: wrapped.timezone.clone(),
            });
        }
        let (code, key, at) = (Verifier::of(code), Verifier::of(&start.key), self.at);
        self.to_runs(|runs| {
            sessions::prepare_reopen_by_wrap_code(runs, &wrapped.run, code, key, at)
        })?;
        Ok(wrapped.run.clone())
    }

    /// What `run` was taught is taught again.
    pub fn forget_teachings(&mut self, run: &RunId) {
        let run = crate::teaching::events::RunId(run.0.clone());
        let forgotten = self.before.teaching.forget(&run).events;
        self.change
            .beside
            .extend(forgotten.into_iter().map(Member::Teaching));
    }

    /// **A run lost its context, and stays the run it was**: it is taught anew, its chronology says
    /// so, and what it was handed is counted from here.
    fn forget_context(&mut self, run: &RunId) -> Result<(), SessionError> {
        self.forget_teachings(run);
        self.first_write(run, "reported a compaction")?;
        let at = self.at;
        let day = sessions::held_named(&self.runs, &run.0, at).and_then(|held| held.day);
        let mark = NewEntry::beat(COMPACTION_BEAT, COMPACTED, at, day);
        self.to_runs(|runs| sessions::prepare_append(runs, run, EntryId::drawn(), mark))?;
        self.to_runs(|runs| sessions::prepare_reset_served(runs, run, &[], at))
            .map(drop)
    }
}
