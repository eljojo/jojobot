use super::*;
use crate::log::claims::tests::{Thing, state_of};
use crate::log::claims::tried;

/// **An agent that wrapped a run hosts no other**, also when the wrap landed after the start was
/// sent: the turn itself asks. Another agent starts beside it.
#[test]
fn an_agent_that_wrapped_a_run_starts_no_other() {
    let bot = EntityId("bot:otto".into());
    let state = state_of(&[Thing {
        handle: "bot:otto",
        ..Thing::default()
    }]);
    let day = jiff::civil::date(2026, 9, 1);
    let by = |agent: &str| Start {
        bot: bot.clone(),
        ask: Ask::New { offered_at: None },
        carried: None,
        compacted: false,
        claim: None,
        agent: Some(agent.into()),
        word: None,
        key: session::mint_key(),
        zone: None,
        day: Some(day),
        today: day,
        quiet_after: jiff::SignedDuration::ZERO,
    };
    let at = Timestamp::from_second(1_800_000_000).expect("a moment");
    tried(&state, Actor::Bot(bot.clone()), at, |turn| {
        let Ok(Ok(Door::Begun(first))) = turn.start(by("agent-one")) else {
            panic!("a run starts");
        };
        turn.wrap(
            &bot,
            "the choir met",
            "",
            Some(day),
            &session::mint_wrap_code(),
        )
        .expect("the run wraps");
        let refused = turn
            .start(by("agent-one"))
            .expect_err("the agent is finished");
        assert!(
            matches!(&refused, Refused::AgentFinished(run, _) if *run == first.run.0),
            "{refused:?}"
        );
        let other = turn.start(by("agent-two"));
        assert!(matches!(other, Ok(Ok(Door::Begun(_)))), "{other:?}");
        Ok(())
    })
    .expect("the turn is whole");
}
