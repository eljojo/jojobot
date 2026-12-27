//! **The counts of calls, in the form the weeks of usage are worked out from.**

use jojobot_domain::memory::EntityId;
use jojobot_domain::usage::{CallCount, CallKey};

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
