//! The runs of the bots, read through the shared boundary: the page of a bot, `recall` of kind
//! session and `list_runs` read the same runs in the same order, and what each does with them
//! stays with it. This is where the read says who may ask for which runs (rule 444).

use std::ops::Deref;

use jojobot_domain::actor::Actor;
use jojobot_domain::log::claims::Moment;
use jojobot_domain::log::sessions::Run;
use jojobot_domain::memory::EntityId;
use jojobot_domain::session::{SessionState, mention};

/// **A run in a list**: what a reader sees it do and what it works on, over the run itself.
pub struct Listed<'a> {
    pub focus: String,
    pub state: SessionState,
    run: &'a Run,
}

impl Deref for Listed<'_> {
    type Target = Run;
    fn deref(&self) -> &Run {
        self.run
    }
}

/// **The runs of `bot`, newest first, or none for an asker that may not read them.** The operator
/// reads every bot's and a bot its own. An app and the system read none: a run is a bot's own
/// record. A survivor reads the runs of the bots that merged into it.
pub fn runs_of<'a>(now: &'a Moment, asker: &Actor, bot: &EntityId) -> Option<Vec<Listed<'a>>> {
    match asker {
        Actor::Operator => {}
        Actor::Bot(own) if own == bot => {}
        _ => return None,
    }
    let view = now.view();
    let Some(owner) = view.claims.resolve(bot.as_str()) else {
        return Some(Vec::new());
    };
    let runs = view
        .sessions
        .all()
        .into_iter()
        .filter(|run| view.claims.survivor(&run.bot) == owner);
    let listed = |run: &'a Run| Listed {
        focus: mention::rendered_in(view.claims, &run.focus),
        state: now.state_of(run),
        run,
    };
    Some(runs.map(listed).collect())
}
