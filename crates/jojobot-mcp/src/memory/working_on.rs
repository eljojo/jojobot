//! **What a bot is working on: one key on the bot, written by a session, shown
//! only while that session is live.**
//!
//! `journal` declares or clears it, and `capture` or `update_fact` fill it when
//! the acting bot moves work it owns to `now`. The value lives on one record of the bot,
//! rewritten in place, so every declaration is a write of that record and
//! carries the session that made it.
//!
//! **A reader never gets the stored value of a session that ended**: what a bot holds is
//! asked of the moment ([`Thing::fields`](jojobot_domain::log::claims::Thing::fields)), which
//! leaves the key out then.

use super::*;

use jojobot_domain::log::claims::turn::Turn;
use jojobot_domain::memory::FactPatch;
use jojobot_domain::memory::kinds::WORKING_ON;
use std::collections::{BTreeMap, BTreeSet};

/// The words of the bot's one working-on record. The link is in its fields, so
/// the words never go stale when the link moves.
const RECORD: &str = jojobot_domain::memory::review::WORKING_ON_RECORD;

/// **Point a bot at a thing, or at nothing**, on the one record of it that says so.
pub(crate) fn point(
    turn: &mut Turn<'_>,
    bot: &EntityId,
    what: Option<&EntityId>,
    today: jiff::civil::Date,
) -> Result<(), MemoryError> {
    let key = WORKING_ON.to_string();
    let fields: BTreeMap<_, _> = what
        .map(|thing| (key.clone(), thing.to_string()))
        .into_iter()
        .collect();
    let mut said = FactPatch {
        sets: fields.keys().cloned().collect(),
        fields,
        ..Default::default()
    };
    let held = turn.now.claims_of(bot).unwrap_or_default();
    let mut held = held
        .into_iter()
        .filter(|fact| fact.content == RECORD && fact.status == FactStatus::Active);
    if let Some(record) = held.next() {
        let clear_fields = Vec::from_iter(what.is_none().then_some(key));
        said.clear_fields = clear_fields;
        turn.edit(&record.address(), said)?;
    } else if what.is_some() {
        (said.content, said.recorded_at) = (Some(RECORD.into()), Some(today));
        turn.capture(bot, said)?;
    }
    Ok(())
}

/// **The one sentence an answer carries when it hid a stored `working_on`.**
pub(crate) fn hidden_note(bots: &BTreeSet<EntityId>) -> String {
    format!(
        "working_on of {} is not shown: the session that wrote it is no longer live, so what \
         the bot is doing now is unknown. recall the bot with facts: true reads the last value \
         it set, marked working_on_stale",
        bots.iter()
            .map(EntityId::as_str)
            .collect::<Vec<_>>()
            .join(", ")
    )
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use jojobot_domain::log::RunId;
    use jojobot_domain::memory::capacity::takes_no_slot;
    use jojobot_domain::memory::{EntityId, FactStatus, kinds};
    use serde_json::json;

    use crate::harness::*;
    use crate::memory::testing::ensure;

    /// **A write kept without a run takes the run from its claim, and a run with
    /// no card is listed with none.** An older build kept the run on the claim
    /// and not on the write of the key. Each case builds that State by hand.
    #[tokio::test]
    async fn an_old_declaration_takes_its_run_from_its_claim() {
        for carded in [true, false] {
            let (jojobot, served) = handler_staged();
            make_bot(&jojobot, "gamma").await;
            ensure(&jojobot, "work:sigma").await;
            // A run has a card from its first write.
            let key = booted(&jojobot, "gamma").await;
            let entry = json!({"entry": "working", "sid": key.clone()});
            jojobot.call("journal", entry).await.expect("journalled");
            let name = match carded {
                true => run_name(&jojobot, &key),
                false => "run-without-a-card".to_string(),
            };

            let mut events = staged_fields_events(
                served.beneath(),
                "bot:gamma",
                &[(kinds::WORKING_ON, "work:sigma")],
            );
            events[0].run = Some(RunId(name.clone()));
            served.submit_events(events).await;

            let now = jojobot.reads.moment(jiff::Timestamp::now(), None);
            let work = now.resolve("work:sigma").cloned().expect("the work");
            let found = jojobot_query_api::declarations(&now, &BTreeSet::from([work]));

            assert_eq!(found.len(), 1, "carded {carded}: {found:?}");
            assert_eq!(found[0].bot, EntityId("bot:gamma".into()), "{found:?}");
            assert_eq!(found[0].on, EntityId("work:sigma".into()), "{found:?}");
            assert_eq!(found[0].run, carded.then_some(name), "{found:?}");
        }
    }

    /// **A declaration the bot's ceiling refuses saves nothing.** The bot is filled exactly and
    /// holds no working-on record yet, so its record would be one claim over. The entry lands,
    /// and the answer says that `working_on` did not.
    #[tokio::test]
    async fn a_refused_declaration_leaves_the_bot_as_it_was() {
        let jojobot = handler();
        make_bot(&jojobot, "gamma").await;
        ensure(&jojobot, "work:sigma").await;
        // The boot writes on the bot too, so the claims that take a place are counted after it.
        let key = booted(&jojobot, "gamma").await;
        let bot = EntityId("bot:gamma".into());
        let active = || {
            let claims = jojobot.reads.recall(&bot).expect("the bot reads");
            let live = claims
                .into_iter()
                .filter(|c| c.status == FactStatus::Active)
                .filter(|c| !c.fields.keys().any(|key| takes_no_slot(key)));
            live.collect::<Vec<_>>()
        };
        let room = (active().len() + 1).to_string();
        let full = json!({"subject": "bot:gamma", "content": "the ceiling",
            "sets": {"record_capacity": room}, "sid": writing_as(&jojobot)});
        jojobot.call("capture", full).await.expect("capture");
        let before = active();
        assert_eq!(before.len().to_string(), room, "filled exactly: {before:?}");

        let said = json!({"entry": "working", "working_on": "work:sigma", "sid": key});
        let answer = json_of(&jojobot.call("journal", said).await.expect("journal"));

        assert_eq!(answer["status"], "partial", "{answer}");
        assert_eq!(answer["not_recorded"], "working_on", "{answer}");
        let after = active();
        assert_eq!(
            after.len(),
            before.len(),
            "a refused claim was saved: {after:?}"
        );
        let held = jojobot.reads.fields(&bot).expect("fields");
        assert_eq!(held.get(kinds::WORKING_ON), None, "{held:?}");
    }
}
