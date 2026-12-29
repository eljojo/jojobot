//! The run's runtime agent, kept before a boot can claim a role.

use super::*;
use jojobot_domain::session::RetiredBy;

impl Jojobot {
    /// **A session that is over boots no other**, whether its key says so or the agent that hosted
    /// it does.
    pub(crate) fn finished_boot_refusal(
        &self,
        args: &OrientArgs,
        bot: Option<&EntityId>,
    ) -> Option<Answer> {
        let sent = |arg: &Option<String>| {
            arg.as_deref()
                .map(str::trim)
                .filter(|sent| !sent.is_empty())
                .map(str::to_string)
        };
        // A wrap code is the existing correction route, not another boot.
        if sent(&args.resume).is_some_and(|code| jojobot_domain::session::is_wrap_code(&code)) {
            return None;
        }
        let (key, agent, now) = (sent(&args.sid), sent(&args.agent), self.clock().now());
        if let Some(key) = &key
            && let Some((run, by @ RetiredBy::Wrapped, at)) = self.run_closed_to(key)
        {
            return Some(crate::caller::retired_key_declined(&run, by, at));
        }
        let run = self.seen(|view| {
            let runs = &view.sessions;
            let over =
                |run: &&Run| run.state == SessionState::Wrapped && run.takes_writes(now).is_err();
            let own = key
                .as_deref()
                .and_then(|key| runs.opened_by(key, now))
                .filter(over);
            // An agent whose run lost its key reports a compaction by its bot, and hosts it still.
            let hosts = |agent: &&String| {
                let reports = key.is_none() && args.compacted == Some(true);
                let bot = bot.and_then(|bot| view.claims.resolve(bot.as_str()));
                let live = |run: &&&Run| {
                    run.agent.as_ref() == Some(*agent)
                        && run.read_state(now, None) == SessionState::Active
                };
                let all = runs.all();
                !reports
                    || all
                        .iter()
                        .find(live)
                        .is_none_or(|live| Some(&live.bot) != bot)
            };
            let hosted = agent.as_ref().filter(hosts);
            let run = own.or_else(|| runs.wrapped_by(hosted?, None))?;
            Some((run.run.0.clone(), run.wrapped_at()))
        })??;
        Some(crate::caller::finished_session_declined(&run.0, run.1))
    }
}
