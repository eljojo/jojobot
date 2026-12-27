//! The run's runtime agent, kept before a boot can claim a role.

use super::*;
use jojobot_domain::log::sessions;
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
        let run = self.session_log.read(|view| {
            let runs = view.sessions;
            let over = |run: &Run| {
                let open = run.takes_writes() && !run.window_lapsed_at(now);
                run.state == SessionState::Wrapped && !open
            };
            let own = key
                .as_deref()
                .and_then(|key| sessions::opened_by(runs, key, now));
            let own = own
                .and_then(|held| sessions::session(runs, &held.run).ok())
                .filter(over);
            // An agent whose run lost its key reports a compaction by its bot, and hosts it still.
            let hosts = |agent: &&String| {
                let reports = key.is_none() && args.compacted == Some(true);
                let bot = bot.and_then(|bot| view.claims.resolve(bot.as_str()));
                let live = sessions::live_by_agent(runs, agent, now).ok().flatten();
                !reports || live.is_none_or(|live| Some(&live.bot) != bot)
            };
            let hosted = agent.as_ref().filter(hosts);
            own.or_else(|| sessions::wrapped_by_agent(runs, hosted?).ok()?)
        })??;
        let name = run.sid.as_deref().unwrap_or(run.id.0.as_str());
        Some(crate::caller::finished_session_declined(
            name,
            run.wrapped_at(),
        ))
    }
}
