//! The runs of the bots, read through the shared boundary.
//!
//! The page of a bot, `recall` of kind session and `list_runs` read the same
//! thing: a bot's runs in the one order of runs, which
//! `jojobot_domain::session::history::newest_first` owns and nothing here sorts.
//! This is where the read says who may ask for which runs (rule 444). What each
//! asker does with the read stays with it: a table, a document, a page of lines.

use jojobot_domain::actor::Actor;
use jojobot_domain::log::claims::Moment;
use jojobot_domain::log::sessions::{self, Run, Summary, Unreadable};
use jojobot_domain::memory::EntityId;
use jojobot_domain::session::{SessionError, mention};

/// **What a read of runs came to.**
#[derive(Debug, Default)]
pub struct Runs {
    /// Every run of the bot, newest first.
    pub summaries: Vec<Summary>,
    /// What could not be read of the bot's imported runs, one line each. A run is
    /// held whole in the log, so a damaged import is kept apart from the runs.
    pub unreadable: Vec<Unreadable>,
    /// The chronologies of the newest runs that wrote at least one beat, in the
    /// same order, at most as many as the call asked for.
    pub chronologies: Vec<Run>,
}

/// **Why a read of a bot's runs gave none.**
#[derive(Debug)]
pub enum RunsFailed {
    /// The asker may not read this bot's runs.
    NotYours,
    /// The runs could not be read.
    Unreadable(SessionError),
}

/// **Whether an asker may read the runs of a bot.** The operator reads every
/// bot's. A bot reads its own and no other's. An app and the system read none: a
/// run is a bot's own record.
pub fn may_read_runs(asker: &Actor, bot: &EntityId) -> bool {
    match asker {
        Actor::Operator => true,
        Actor::Bot(own) => own == bot,
        Actor::App(_) | Actor::System(_) => false,
    }
}

/// **The runs of a bot as the asker may read them**, newest first, with what the newest
/// `chronologies` of them that wrote a beat did. A run that went quiet reads as abandoned. It
/// begins nothing, closes nothing and sweeps nothing.
pub fn runs_of(
    now: &Moment,
    asker: &Actor,
    bot: &EntityId,
    chronologies: usize,
) -> Result<Runs, RunsFailed> {
    use RunsFailed::{NotYours, Unreadable};
    if !may_read_runs(asker, bot) {
        return Err(NotYours);
    }
    let (view, mut read) = (now.view(), Runs::default());
    let Some(owner) = view.claims.resolve(bot.as_str()) else {
        return Ok(read);
    };
    read.summaries = sessions::summaries_of(view.sessions, owner).map_err(Unreadable)?;
    for run in &mut read.summaries {
        run.state = now.state_of(run);
        run.focus = mention::rendered_in(view.claims, &run.focus);
    }
    read.unreadable = sessions::unreadable_of(view.sessions, owner)
        .into_iter()
        .cloned()
        .collect();
    let wrote = read.summaries.iter().filter(|run| run.entry_count > 0);
    for run in wrote.take(chronologies) {
        let mut run = sessions::session(view.sessions, &run.run).map_err(Unreadable)?;
        mention::rendered_run(view.claims, &mut run);
        read.chronologies.push(run);
    }
    Ok(read)
}
