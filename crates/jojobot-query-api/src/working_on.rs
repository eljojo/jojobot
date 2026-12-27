//! **Who is on a piece of work, and who has been**, read out of what each bot said it was
//! working on. Only a declaration counts: a bot that wrote to the work is not on it.

use std::collections::BTreeSet;

use jojobot_domain::log::ObjectId;
use jojobot_domain::log::claims::{Moment, Reads, Thing};
use jojobot_domain::log::sessions::summary_named;
use jojobot_domain::memory::graph::Selection;
use jojobot_domain::memory::{EntityId, EntityKind, FieldWrite, MemoryError, kinds, mention};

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

/// **Every declaration that points at one of `things`**, and the bots whose words could not be
/// read, so nobody takes a short list for a whole one.
pub fn declarations(
    now: &Moment,
    things: &BTreeSet<ObjectId>,
) -> Result<(Vec<Declaration>, Vec<EntityId>), MemoryError> {
    let bots = now.pick(&Selection {
        kind: Some(EntityKind::BOT),
        ..Selection::default()
    })?;
    let mut unread: Vec<_> = bots.unreadable.into_iter().map(|(bot, _)| bot).collect();
    let mut found = Vec::new();
    for object in &bots.things {
        let bot = now.one_of(object)?;
        match said_by(&bot, things) {
            Ok(said) => found.extend(said),
            Err(_) => unread.push(bot.row.id),
        }
    }
    Ok((found, unread))
}

fn said_by(bot: &Thing<'_>, things: &BTreeSet<ObjectId>) -> Result<Vec<Declaration>, MemoryError> {
    let now = bot.now;
    let writes = bot.key_writes(kinds::WORKING_ON)?;
    let live_on = bot.fields()?.remove(kinds::WORKING_ON);
    let mut found = Vec::new();
    for (at, write) in writes.iter().enumerate() {
        // A stored link holds the permanent id of the thing, behind its mark.
        let Some(stored) = &write.value else { continue };
        let named = match stored.strip_prefix(mention::MARK) {
            Some(badge) => Some(ObjectId(badge.into())),
            None => now.resolve(stored).cloned(),
        };
        let Some(on) = named.map(|named| now.survivor(&named).clone()) else {
            continue;
        };
        let Some(handle) = now.handle(&on).filter(|_| things.contains(&on)) else {
            continue;
        };
        let run = match &write.run {
            Some(run) => Some(run.clone()),
            None => run_of_its_claim(now, &writes, at)?,
        };
        let run = run.and_then(|run| summary_named(now.view().sessions, &run).ok().flatten());
        found.push(Declaration {
            bot: bot.row.id.clone(),
            live: at + 1 == writes.len() && live_on.as_deref() == Some(handle.as_str()),
            on: handle,
            run: run.and_then(|run| run.sid),
            at: write.written_at,
        });
    }
    Ok(found)
}

/// The run of a write kept without one, read off its claim when the two line up.
fn run_of_its_claim(
    now: &Moment,
    writes: &[FieldWrite],
    at: usize,
) -> Result<Option<String>, MemoryError> {
    let claim = &writes[0].fact;
    let chain = Reads::claim_history_from(now, claim)?;
    let one_claim = writes.iter().all(|write| &write.fact == claim);
    let line_up = one_claim && chain.len() == writes.len();
    Ok(chain
        .into_iter()
        .nth(at)
        .filter(|_| line_up)
        .and_then(|write| write.session))
}
