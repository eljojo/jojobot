//! **Who is on a piece of work, and who has been**, read out of what each bot said it was
//! working on. Only a declaration counts: a bot that wrote to the work is not on it.

use std::collections::BTreeSet;

use jojobot_domain::log::ObjectId;
use jojobot_domain::log::claims::{Moment, Thing};
use jojobot_domain::memory::{EntityId, EntityKind, FieldWrite, kinds};

/// One time a bot said what it was working on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Declaration {
    pub bot: EntityId,
    pub on: EntityId,
    /// The run that said it, by its public name.
    pub run: Option<String>,
    pub at: Option<jiff::Timestamp>,
    /// Whether the bot is on it now: its newest word, of a run that is still live.
    pub live: bool,
}

/// **Every declaration that points at one of `things`**.
pub fn declarations(now: &Moment, things: &BTreeSet<ObjectId>) -> Vec<Declaration> {
    let bots = now.all_of(EntityKind::BOT);
    bots.iter().flat_map(|bot| said_by(bot, things)).collect()
}

fn said_by(bot: &Thing<'_>, things: &BTreeSet<ObjectId>) -> Vec<Declaration> {
    let now = bot.now;
    let writes = bot.key_writes(kinds::WORKING_ON);
    let live_on = bot.fields().remove(kinds::WORKING_ON);
    let mut found = Vec::new();
    for (at, write) in writes.iter().enumerate() {
        let on = write.value.as_ref().and_then(|named| now.resolve(named));
        let on = on.filter(|on| things.contains(*on));
        let Some(handle) = on.and_then(|on| now.handle(on)) else {
            continue;
        };
        let run = match &write.run {
            Some(run) => Some(run.clone()),
            None => run_of_its_claim(now, &writes, at),
        };
        let run = run.and_then(|run| now.view().sessions.written(&run).ok());
        // A page links a run under its bot, so a run of another bot is no run of this one.
        let run = run.filter(|run| now.survivor(&run.bot) == &bot.object);
        found.push(Declaration {
            bot: bot.row.id.clone(),
            live: at + 1 == writes.len() && live_on.as_deref() == Some(handle.as_str()),
            on: handle,
            run: run.map(|run| run.run.0.clone()),
            at: write.written_at,
        });
    }
    found
}

/// The run of a write kept without one, read off its claim when the two line up.
fn run_of_its_claim(now: &Moment, writes: &[FieldWrite], at: usize) -> Option<String> {
    let claim = &writes[0].fact;
    let chain = now.wordings_at(claim).ok()?;
    let one_claim = writes.iter().all(|write| &write.fact == claim);
    let line_up = one_claim && chain.len() == writes.len();
    let write = chain.into_iter().nth(at).filter(|_| line_up)?;
    write.session
}
