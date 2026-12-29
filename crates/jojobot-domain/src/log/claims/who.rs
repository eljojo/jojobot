//! **Who may write a key.** Each key jojobot guards is one arm of [`Asked::may`]: who may write it on
//! this thing now, and the sentence a refusal says it in. A write, a merge and the words of a
//! refusal ask the same arm, so no refusal names a way that another one shuts. Who may move a bot in
//! the chart is the chart's own rule ([`memory::may_place`]).

use super::ObjectId;
use super::prepare::chart::Chart;
use crate::memory::bot_request::{self, GENERATION, SPEC_KEYS, STATUS_KEYS, TARGET_BOT};
use crate::memory::{
    self, ASSISTANT, CEILINGS, EntityId, EntityKind, INSTANCE_RECORD, Lineage, MemoryError,
    OF_THE_CHART, OPERATOR, OPERATOR_POSTERS, REPORTS_TO, THOUGHT_AGES_AFTER_RUNS,
    THOUGHT_CAPACITY, Why, capacity::RECORD_CAPACITY,
};

/// One write or merge, asked about the keys it moves on `thing`.
pub(super) struct Asked<'a> {
    pub chart: &'a Chart<'a>,
    pub thing: &'a EntityId,
    pub home: &'a ObjectId,
    /// The bot the write names, as a manager or as the target of a request.
    pub named: Option<EntityId>,
    /// The write makes the thing as well.
    pub creating: bool,
}

enum Who {
    Anyone,
    /// Any bot but the thing itself.
    AnyOther,
    Only(Vec<EntityId>),
    /// No bot: jojobot writes it, or the app a request is bound to.
    NoBot,
}

/// **Why one key is not the caller's to write.**
pub(super) enum Barred {
    /// The write would put the bot under this one, which is one of its own reports.
    Cycle(String),
    NotYours {
        key: &'static str,
        who: Vec<EntityId>,
        say: String,
    },
}

/// The keys jojobot guards, in the order a refusal names them: of a request, the ones that no bot
/// writes come first, because one of them bars whoever may write the rest.
pub(super) fn guarded() -> impl Iterator<Item = &'static str> {
    let of_a_request = STATUS_KEYS.into_iter().chain([GENERATION]).chain(SPEC_KEYS);
    CEILINGS.into_iter().chain(OF_THE_CHART).chain(of_a_request)
}

impl Asked<'_> {
    fn lineage(&self) -> Lineage {
        Lineage {
            creating: self.creating,
            ..self.chart.lineage(self.thing, self.named.clone())
        }
    }

    fn holds(&self, key: &str) -> bool {
        let held = self.chart.held_by(self.home);
        held.get(key).is_some_and(|value| !value.trim().is_empty())
    }

    /// By the handle too, for the write that makes the record.
    fn on_the_settings(&self) -> bool {
        self.thing.as_str() == INSTANCE_RECORD || self.chart.holds_the_settings(self.home)
    }

    fn may(&self, key: &str) -> (Who, String) {
        let thing = self.thing;
        let anyone = || (Who::Anyone, String::new());
        let only = |bots: Vec<EntityId>, say: String, nobody: String| match bots.is_empty() {
            true => (Who::Only(bots), nobody),
            false => {
                let say = format!("{say}: {}", memory::listed(&bots));
                (Who::Only(bots), say)
            }
        };
        match key {
            REPORTS_TO => {
                let (bots, say) = memory::who_may_place(thing, &self.lineage());
                (Who::Only(bots), say)
            }
            OPERATOR | OPERATOR_POSTERS if !self.on_the_settings() => anyone(),
            // Any bot names the operator while nobody does.
            OPERATOR if !self.holds(OPERATOR) => anyone(),
            OPERATOR | OPERATOR_POSTERS => only(
                self.chart.heads(false),
                "only the bot that heads the chart may write it".to_string(),
                "only the bot that heads the chart may write it, and no bot heads it yet: place a \
                 bot at the top of it, a bot with reports and nothing above it, and that bot can"
                    .to_string(),
            ),
            _ if CEILINGS.contains(&key) => {
                let (record, thread) = (
                    key == RECORD_CAPACITY,
                    thing.kind() == Some(EntityKind::THREAD),
                );
                let by_writers =
                    record || thread && [THOUGHT_CAPACITY, THOUGHT_AGES_AFTER_RUNS].contains(&key);
                let writers = by_writers.then(|| self.chart.writers(thing, self.home));
                // A ceiling nobody has written under yet is any other bot's to set.
                let Some(writers) = writers.filter(|writers| !writers.is_empty()) else {
                    let say = "only a different identity may raise or lower it: ask another bot, \
                               or the operator";
                    return (Who::AnyOther, say.to_string());
                };
                let above = (writers.iter()).flat_map(|writer| self.chart.chain_above(writer));
                let above = above.filter(|bot| !writers.contains(bot));
                // **The assistant is exempt from the writers' rule on a record ceiling** (rule 383).
                let exempt = if record { " or the assistant" } else { "" };
                let above = above.chain(record.then(|| EntityId(ASSISTANT.to_string())));
                let mut allowed: Vec<EntityId> = Vec::new();
                for bot in above.filter(|bot| bot != thing) {
                    if !allowed.contains(&bot) {
                        allowed.push(bot);
                    }
                }
                only(
                    allowed,
                    format!(
                        "none of the bots that write into '{thing}' may write it, only a bot above \
                         one of them{exempt}"
                    ),
                    format!(
                        "no bot is recorded above the bots that write into '{thing}', and none of \
                         them may write it: place one of them under a manager, and that manager can"
                    ),
                )
            }
            _ if !bot_request::is_request(thing) => anyone(),
            GENERATION => (
                Who::NoBot,
                format!(
                    "no one writes it: jojobot works it out from each write of the spec of '{thing}'"
                ),
            ),
            _ if STATUS_KEYS.contains(&key) => (
                Who::NoBot,
                format!(
                    "no bot writes it: only the app named in the bound_app of '{thing}' does, \
                     through its own grant"
                ),
            ),
            // The spec: a bot above the target, and the target never moves.
            _ => {
                let lineage = self.lineage();
                let above = match self.holds(TARGET_BOT) {
                    true if key == TARGET_BOT => Vec::new(),
                    true => lineage.above,
                    false => lineage.above_named,
                };
                only(
                    above,
                    format!("only a bot above the target of '{thing}' may write it"),
                    format!(
                        "no bot is recorded above the target of '{thing}' to write it, or the \
                         request already holds its target_bot, which is fixed once set. Name a \
                         target_bot that has a manager recorded, or place that bot under a manager \
                         first"
                    ),
                )
            }
        }
    }

    /// **What stops the bot `caller` from writing `key`.**
    pub fn bars(&self, key: &'static str, caller: &EntityId) -> Option<Barred> {
        if key == REPORTS_TO {
            match memory::may_place(self.thing, caller, &self.lineage()) {
                Ok(()) => return None,
                Err(Why::Cycle(manager)) => return Some(Barred::Cycle(manager)),
                Err(Why::NotLicensed) => {}
            }
        }
        let (who, say) = self.may(key);
        let who = match who {
            Who::Anyone => return None,
            Who::AnyOther if caller != self.thing => return None,
            Who::Only(bots) if key != REPORTS_TO && bots.contains(caller) => return None,
            Who::Only(bots) => bots,
            Who::AnyOther | Who::NoBot => Vec::new(),
        };
        Some(Barred::NotYours { key, who, say })
    }

    /// The refusal of a write that is `barred`.
    pub fn refuses(&self, barred: Barred) -> MemoryError {
        match barred {
            Barred::Cycle(manager) => memory::chart_cycle(self.thing, &manager, false),
            Barred::NotYours { key, who, say } => {
                memory::key_not_yours(self.thing, key, &who, &say)
            }
        }
    }

    /// The refusal of a key that no caller writes, or none but the app of the request.
    pub fn not_yours(&self, key: &'static str) -> MemoryError {
        memory::key_not_yours(self.thing, key, &[], &self.may(key).1)
    }
}

#[cfg(test)]
mod tests;
