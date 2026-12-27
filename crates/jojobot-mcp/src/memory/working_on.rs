//! **What a bot is working on: one key on the bot, written by a session, shown
//! only while that session is live.**
//!
//! `journal` declares or clears it, and `capture` or `update_fact` fill it when
//! the acting bot moves work it owns to `now`. All three come through
//! [`Jojobot::set_working_on`]. The value lives on one record of the bot,
//! rewritten in place, so every declaration is a write of that record and
//! carries the session that made it.
//!
//! **A reader never gets the stored value of a session that ended**: what a bot holds is
//! asked of the moment ([`Thing::fields`](jojobot_domain::log::claims::Thing::fields)), which
//! leaves the key out then.

use super::*;

use jojobot_domain::log::claims::{Reads, turn::Turn};
use jojobot_domain::memory::kinds::WORKING_ON;
use jojobot_domain::memory::{FactPatch, NewFact};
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
    let sets = fields.keys().cloned().collect();
    // A record that cannot be read is not a record that is not there.
    let held = match Reads::recall_from(&turn.now, bot) {
        Ok(held) => held,
        Err(MemoryError::UnknownEntity { .. }) => Vec::new(),
        Err(unread) => return Err(unread),
    };
    let mut held = held
        .into_iter()
        .filter(|fact| fact.content == RECORD && fact.status == FactStatus::Active);
    if let Some(record) = held.next() {
        let clear_fields = Vec::from_iter(what.is_none().then_some(key));
        let patch = FactPatch {
            fields,
            sets,
            clear_fields,
            ..Default::default()
        };
        turn.edit(&record.address(), patch)?;
    } else if what.is_some() {
        let fact = NewFact::about(bot.clone(), RECORD, today);
        turn.capture(NewFact {
            fields,
            sets,
            ..fact
        })?;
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
    use jojobot_domain::memory::{EntityId, kinds};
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

            let now = jojobot
                .reads
                .moment(jiff::Timestamp::now(), None)
                .expect("a moment");
            let work = now.resolve("work:sigma").cloned().expect("the work");
            let (found, unread) =
                jojobot_query_api::declarations(&now, &BTreeSet::from([work])).expect("read");

            assert!(unread.is_empty(), "{unread:?}");
            assert_eq!(found.len(), 1, "carded {carded}: {found:?}");
            assert_eq!(found[0].bot, EntityId("bot:gamma".into()), "{found:?}");
            assert_eq!(found[0].on, EntityId("work:sigma".into()), "{found:?}");
            assert_eq!(found[0].run, carded.then_some(name), "{found:?}");
        }
    }
}
