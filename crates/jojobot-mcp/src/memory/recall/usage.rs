//! **The usage records a `recall` can reach**, projected from the history of
//! every bot's runs and held in no store (see [`jojobot_domain::usage`]).
//!
//! Which of them the asker may read is decided here from the chart, and handed to
//! the walk as a [`UsageReach`]; the walk's one predicate does the withholding.

use std::collections::HashSet;

use jiff::civil::Date;
use jojobot_domain::memory::graph::UsageReach;
use jojobot_domain::memory::search::DocScan;
use jojobot_domain::memory::{EntityId, MemoryError, is_the_assistant};
use jojobot_domain::session::SessionError;
use jojobot_domain::usage::{CallCount, CallKey, RunUsage, ServedDay, weeks};

use super::DayFrame;
use crate::Jojobot;
use crate::caller::Caller;

/// Why the usage records could not be projected.
pub(super) enum Unread {
    /// The run history could not be read.
    Runs(SessionError),
    /// The chart could not be read.
    Chart(MemoryError),
}

/// **The counts of calls as the usage weeks take them**: the bot by the handle it wears, the
/// outcome by its words. A count whose outcome words no call makes is left out.
pub(crate) fn call_counts_of(
    claims: &jojobot_domain::log::claims::State,
    held: Vec<jojobot_domain::log::sessions::UsageCount>,
) -> Vec<CallCount> {
    held.into_iter()
        .filter_map(|held| {
            let key = held.key;
            Some(CallCount {
                key: CallKey {
                    bot: key.bot.as_ref().map(|bot| {
                        claims
                            .handle(bot)
                            .unwrap_or_else(|| EntityId(bot.0.clone()))
                    }),
                    day: key.day,
                    verb: key.verb,
                    outcome: jojobot_domain::usage::CallOutcome::from_tokens(
                        &key.outcome,
                        key.fix_by.as_deref().unwrap_or(""),
                        key.code.as_deref().unwrap_or(""),
                    )?,
                    run: None,
                },
                count: held.count,
            })
        })
        .collect()
}

impl Jojobot {
    /// **Every bot's weeks as documents, and whose of them `caller` may read.**
    ///
    /// The reach is the asker's own bot and every bot below it on the chart; the
    /// assistant, the head of the chart, reads all; a caller with no identity
    /// reads none. Weeks are projected for every bot whatever the reach, because
    /// the walk counts the ones it withholds and a reader told how many weeks it
    /// was not shown is not told they do not exist.
    pub(super) async fn usage_docs(
        &self,
        caller: Option<&Caller>,
        frame: DayFrame<'_>,
        today: Date,
    ) -> Result<(Vec<DocScan>, UsageReach), Unread> {
        // A read that shows a count waits for the counts queued before it.
        self.counting.settle().await;
        let (runs, calls, served) = self
            .session_log
            .read(|view| {
                use jojobot_domain::log::sessions as reads;
                let handle = |bot: &jojobot_domain::log::ObjectId| {
                    view.claims
                        .handle(bot)
                        .unwrap_or_else(|| EntityId(bot.0.clone()))
                };
                let runs: Vec<RunUsage> = reads::run_totals(view.sessions)?
                    .iter()
                    .map(|run| RunUsage {
                        bot: handle(&run.bot),
                        began: run.started_on.unwrap_or_else(|| frame.day(run.started_at)),
                        served_chars: run.served_chars,
                        resets: run.resets.clone(),
                        dated_from: run.dated_from,
                    })
                    .collect();
                let calls = call_counts_of(view.claims, reads::call_counts(view.sessions)?);
                let served: Vec<ServedDay> = reads::served_days(view.sessions)
                    .into_iter()
                    .map(|day| ServedDay {
                        run: jojobot_domain::session::SessionId(day.card.0),
                        bot: handle(&day.bot),
                        day: day.day,
                        chars: day.chars,
                    })
                    .collect();
                Ok::<_, jojobot_domain::session::SessionError>((runs, calls, served))
            })
            .ok_or_else(|| {
                Unread::Runs(jojobot_domain::session::SessionError::Store(
                    "the sessions State is not available".into(),
                ))
            })?
            .map_err(Unread::Runs)?;
        let docs = weeks(&runs, &calls, &served, &|moment| frame.day(moment), today)
            .iter()
            .map(jojobot_domain::usage::Week::projected)
            .collect();
        let reach = match caller {
            None => UsageReach::Own,
            Some(caller) if is_the_assistant(&caller.bot) => UsageReach::All,
            Some(caller) => {
                let owners: HashSet<&EntityId> = runs.iter().map(|run| &run.bot).collect();
                let mut below = HashSet::new();
                for owner in owners {
                    match self.chain_above(owner).await {
                        Ok(above) if above.contains(&caller.bot) => {
                            below.insert(owner.clone());
                        }
                        Ok(_) => {}
                        // **An owner no record answers to is below nobody**, so
                        // its weeks are withheld and the read goes on. Any other
                        // failure is the store's and ends the read: a week left
                        // out because the store was down would read as one the
                        // asker may not see.
                        Err(MemoryError::UnknownEntity { .. }) => {}
                        Err(error) => return Err(Unread::Chart(error)),
                    }
                }
                UsageReach::Bots(below)
            }
        };
        Ok((docs, reach))
    }
}
