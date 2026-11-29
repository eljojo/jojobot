//! **What a bot is working on: one key on the bot, written by a session, shown
//! only while that session is live.**
//!
//! `journal` declares or clears it, and `capture` or `update_fact` fill it when
//! the acting bot moves work it owns to `now`. All three come through
//! [`Jojobot::set_working_on`]. The value lives on one record of the bot,
//! rewritten in place, so every declaration is a write of that record and
//! carries the session that made it.
//!
//! **A reader never gets the stored value.** [`Jojobot::working_on_of`] is the
//! one read: it looks up the session behind the write that holds the value and
//! answers only while that session is active.

use super::*;

use jojobot_domain::log::claims::Reads;
use jojobot_domain::memory::graph::Object;
use jojobot_domain::memory::kinds::WORKING_ON;
use jojobot_domain::memory::{FactAddress, FactPatch, Guarded, NewFact};
use jojobot_domain::session::{SessionState, Sessions};
use std::collections::{BTreeMap, BTreeSet};

/// The words of the bot's one working-on record. The link is in its fields, so
/// the words never go stale when the link moves.
const RECORD: &str = jojobot_domain::memory::review::WORKING_ON_RECORD;

/// What a write to `working_on` does.
pub(crate) enum Declared {
    /// Point the bot at this thing.
    At(EntityId),
    /// Take the link off.
    Nothing,
}

/// **What a reader is told about a bot's `working_on`.**
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkingOn {
    /// Nobody declared it, or it was cleared.
    Unset,
    /// A live session declared it.
    Live(String),
    /// A session declared it and has since wrapped or been abandoned.
    Stale,
}

/// **The one read of a bot's `working_on`.** The value is the one the fold
/// holds; whether it is shown depends on the session behind the write that
/// holds it. The web page asks this too, so no surface serves the stored value
/// on its own.
pub async fn working_on_of(
    reads: &Reads,
    sessions: &dyn Sessions,
    bot: &EntityId,
) -> Result<WorkingOn, MemoryError> {
    let Some(value) = reads.fields(bot).await?.remove(WORKING_ON) else {
        return Ok(WorkingOn::Unset);
    };
    let Some(held) = reads.backing(bot).await?.remove(WORKING_ON) else {
        return Ok(WorkingOn::Stale);
    };
    let chain = reads
        .claim_history(&FactAddress::new(bot.clone(), held.fact))
        .await?;
    let Some(run) = chain.last().and_then(|write| write.session.clone()) else {
        return Ok(WorkingOn::Stale);
    };
    match sessions.run_named(&run).await {
        Ok(Some(summary)) if summary.state == SessionState::Active => Ok(WorkingOn::Live(value)),
        Ok(_) => Ok(WorkingOn::Stale),
        Err(e) => {
            tracing::warn!(error = %e, %bot, "could not read the session behind working_on");
            Ok(WorkingOn::Stale)
        }
    }
}

impl Jojobot {
    /// **Whether a write moves a piece of work to `now`**: the call set `status`
    /// (not a field of the claim alone) and the word it set means `now` on this
    /// instance, by the one rule that says what a status word means. The
    /// instance's record is read only when the call sets a status. `Err` is the
    /// read of that record that failed: whether the word means `now` is not
    /// known, and [`Self::fill_working_on`] says so on the receipt.
    pub(crate) async fn moves_to_now(
        &self,
        fields: &BTreeMap<String, String>,
        sets: &BTreeSet<String>,
    ) -> Result<bool, MemoryError> {
        if !sets.contains(jojobot_domain::memory::kinds::STATUS) {
            return Ok(false);
        }
        let Some(word) = fields.get(jojobot_domain::memory::kinds::STATUS) else {
            return Ok(false);
        };
        // A shipped word means itself whatever the instance maps, so the record
        // is read only for a word of the instance's own.
        if let Some(shipped) = jojobot_domain::memory::kinds::meaning_of(word, &BTreeMap::new()) {
            return Ok(shipped == "now");
        }
        // A write is never refused for a record it could not read; the caller
        // names what it could not work out.
        let instance = self.instance_fields().await?;
        Ok(jojobot_domain::memory::kinds::meaning_of(word, &instance) == Some("now"))
    }

    /// **Declare or clear what the caller's bot is working on.** The write is
    /// the caller's session's: the record keeps every earlier declaration and
    /// the session that made each.
    pub(crate) async fn set_working_on(
        &self,
        caller: &crate::caller::Caller,
        what: Declared,
        today: jiff::civil::Date,
    ) -> Result<(), MemoryError> {
        Box::pin(jojobot_domain::log::claims::job::within(
            self.capture_job(
                &jojobot_domain::actor::Actor::Bot(caller.bot.clone()),
                std::sync::Arc::new(super::reads_left::ReadsLeft::default()),
            ),
            async {
        let session = Some(caller.sid.as_str().to_string());
        let record = self.working_on_record(&caller.bot).await?;
        match (record, what) {
            (Some(address), Declared::At(thing)) => {
                self.writes
                    .update_fact(
                        &address,
                        FactPatch {
                            fields: [(WORKING_ON.to_string(), thing.as_str().to_string())].into(),
                            sets: [WORKING_ON.to_string()].into(),
                            session,
                            ..FactPatch::default()
                        },
                        &caller.bot,
                    )
                    .await?;
            }
            (Some(address), Declared::Nothing) => {
                self.writes
                    .update_fact(
                        &address,
                        FactPatch {
                            clear_fields: vec![WORKING_ON.to_string()],
                            session,
                            ..FactPatch::default()
                        },
                        &caller.bot,
                    )
                    .await?;
            }
            (None, Declared::At(thing)) => {
                let mut fact = NewFact::about(caller.bot.clone(), RECORD, today);
                fact.fields = [(WORKING_ON.to_string(), thing.as_str().to_string())].into();
                fact.sets = [WORKING_ON.to_string()].into();
                fact.session = session;
                match self.writes.capture(fact).await? {
                    Guarded::Written(_) => {}
                    Guarded::Blocked { attempted, .. } => {
                        return Err(MemoryError::InvalidFact(format!(
                            "{attempted} is not a thing jojobot knows, so the bot cannot be \
                             pointed at it"
                        )));
                    }
                }
            }
            // Nothing was declared, so there is nothing to clear.
            (None, Declared::Nothing) => {}
        }
        Ok(())
            },
        ))
        .await
    }

    /// **Point the acting bot at a piece of work it owns that this write moved
    /// to `now`.** Best-effort: the write that moved the work has landed, and a
    /// failure here is logged and never turns it into a failed call.
    pub(crate) async fn fill_working_on(
        &self,
        caller: &crate::caller::Caller,
        thing: &EntityId,
        moved_to_now: &Result<bool, MemoryError>,
        reads: &super::reads_left::ReadsLeft,
    ) {
        if matches!(moved_to_now, Ok(false)) || thing.kind() != Some(EntityKind::WORK) {
            return;
        }
        let owner = match self.reads.fields(thing).await {
            Ok(held) => held.get("owner").cloned(),
            Err(e) => {
                tracing::warn!(error = %e, %thing, "could not read the owner of moved work");
                return;
            }
        };
        if owner.as_deref() != Some(caller.bot.as_str()) {
            return;
        }
        // Owned work whose status could not be read as `now` or not leaves
        // `working_on` unfilled; the write itself landed.
        if let Err(error) = moved_to_now {
            reads.left(super::reads_left::WORKING_ON_FILL, "instance_fields", error);
            return;
        }
        let today = match self.dated(None, Some(caller.sid.as_str())).await {
            Ok(day) => day,
            Err(_) => return,
        };
        if let Err(e) = self
            .set_working_on(caller, Declared::At(thing.clone()), today)
            .await
        {
            tracing::warn!(error = %e, %thing, "the bot's working_on was not filled");
        }
    }

    /// The bot's one working-on record, if it has one.
    async fn working_on_record(&self, bot: &EntityId) -> Result<Option<FactAddress>, MemoryError> {
        working_on_record_of(&self.reads, bot).await
    }

    /// **The bots whose stored `working_on` is not shown**: the session that
    /// wrote it is gone. Read from the one gate, [`working_on_of`]; a bot whose
    /// session cannot be decided is counted as gone, so the stored value is never
    /// the fallback.
    pub(crate) async fn stale_working_on_bots(&self) -> BTreeSet<EntityId> {
        stale_working_on_bots(&self.reads, &*self.sessions).await
    }
}

/// The bot's one working-on record, if it has one.
async fn working_on_record_of(
    reads: &Reads,
    bot: &EntityId,
) -> Result<Option<FactAddress>, MemoryError> {
    let facts = match reads.recall(bot).await {
        Ok(facts) => facts,
        Err(MemoryError::UnknownEntity { .. }) => return Ok(None),
        Err(e) => return Err(e),
    };
    Ok(facts
        .iter()
        .find(|f| f.content == RECORD && f.status == FactStatus::Active)
        .map(|f| f.address()))
}

pub use jojobot_query_api::{BotWrites, Declaration, declarations_from};

/// **The bots whose stored `working_on` is not shown**, for any surface that
/// holds the two ports.
pub async fn stale_working_on_bots(reads: &Reads, sessions: &dyn Sessions) -> BTreeSet<EntityId> {
    let mut stale = BTreeSet::new();
    let bots = match reads.list_entities(Some(EntityKind::BOT)).await {
        Ok(bots) => bots,
        Err(e) => {
            tracing::warn!(error = %e, "could not list the bots to decide working_on");
            return stale;
        }
    };
    for bot in bots {
        match reads.fields(&bot.id).await {
            Ok(held) if held.contains_key(WORKING_ON) => {}
            _ => continue,
        }
        match working_on_of(reads, sessions, &bot.id).await {
            Ok(WorkingOn::Live(_)) => {}
            Ok(WorkingOn::Unset) => {}
            Ok(WorkingOn::Stale) => {
                stale.insert(bot.id);
            }
            Err(e) => {
                tracing::warn!(error = %e, bot = %bot.id, "could not decide working_on, so it is not shown");
                stale.insert(bot.id);
            }
        }
    }
    stale
}

/// **The keys a walk reads as not held**, for these bots: their `working_on`.
pub fn masked_working_on(
    stale: &BTreeSet<EntityId>,
) -> std::collections::BTreeMap<EntityId, Vec<String>> {
    stale
        .iter()
        .map(|bot| (bot.clone(), vec![WORKING_ON.to_string()]))
        .collect()
}

/// **The stale bots an answer holds**, the bots a walk reached included, so the
/// answer names only the ones it left a value out of.
pub fn stale_in(objects: &[Object], stale: &BTreeSet<EntityId>) -> BTreeSet<EntityId> {
    let mut present = BTreeSet::new();
    fn visit(objects: &[Object], stale: &BTreeSet<EntityId>, into: &mut BTreeSet<EntityId>) {
        for object in objects {
            if stale.contains(&object.entity.id) {
                into.insert(object.entity.id.clone());
            }
            visit(&object.connected, stale, into);
        }
    }
    visit(objects, stale, &mut present);
    present
}

/// **The one sentence an answer carries when it hid a stored `working_on`.**
// TEMPORARY(9.3.6) `q-936-answer-path` off the composer, recall.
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
    use super::*;
    use jojobot_domain::memory::{ClaimWrite, FieldWrite};
    use jojobot_domain::session::testing::InMemorySessions;
    use jojobot_domain::session::{NewSession, Sid};

    /// **A declaration the store kept before it pointed each write at its claim
    /// write** takes its run from the declaration's own claim chain; a chain that
    /// does not line up with the writes names none. The writes are read from a
    /// fresh store and their origin is taken off, as an older row reads.
    #[tokio::test]
    async fn a_declaration_with_no_stored_origin_takes_its_run_from_its_claim_chain() {
        let memory = crate::harness::Served::bare();
        let reads = memory.reads.clone();
        let sessions = InMemorySessions::default();
        let bot = EntityId("bot:otto".to_string());
        let work = EntityId("work:sigma".to_string());
        for (handle, name) in [("bot:otto", "Otto"), ("work:sigma", "Sigma")] {
            memory
                .writes
                .add_entity(jojobot_domain::memory::NewEntity::new(
                    EntityId(handle.to_string()),
                    name,
                    "the fixture roster",
                ))
                .await
                .expect("the entity is written")
                .written()
                .expect("nothing collides with it");
        }
        sessions
            .begin(NewSession {
                bot: bot.clone(),
                sid: Sid("s001".to_string()),
                focus: "an older run".to_string(),
                started_at: jiff::Timestamp::UNIX_EPOCH,
                timezone: None,
                started_on: None,
                id: None,
                key_hash: None,
            })
            .await
            .expect("the run begins");
        let mut declared = NewFact::about(bot.clone(), RECORD, jiff::civil::date(2026, 3, 1));
        declared.fields = [(WORKING_ON.to_string(), work.as_str().to_string())].into();
        declared.sets = [WORKING_ON.to_string()].into();
        declared.session = Some("s001".to_string());
        memory
            .writes
            .capture(declared)
            .await
            .expect("the declaration is written");
        let mut writes = reads
            .history(&bot, WORKING_ON)
            .await
            .expect("the history reads");
        let pointed = writes.clone();
        for write in &mut writes {
            write.run = None;
            write.writer = None;
        }
        let chain = reads
            .claim_history(&writes[0].fact)
            .await
            .expect("the claim chain reads");
        let known = reads.list_entities(None).await.expect("the index reads");
        let runs = sessions.summaries_of(&bot).await.expect("the runs read");
        let of = BTreeSet::from([work.clone()]);
        let run_of = |writes: &[FieldWrite], record: &[ClaimWrite]| {
            let found = declarations_from(
                &known,
                &[BotWrites {
                    bot: &bot,
                    writes,
                    live_on: None,
                    runs: &runs,
                    record,
                }],
                &of,
            );
            assert_eq!(found.len(), 1, "{found:?}");
            found[0].run.clone()
        };

        assert_eq!(run_of(&writes, &chain).as_deref(), Some("s001"));
        assert_eq!(run_of(&writes, &[]), None, "a chain not read names none");
        let longer: Vec<ClaimWrite> = chain.iter().chain(&chain).cloned().collect();
        assert_eq!(
            run_of(&writes, &longer),
            None,
            "a chain longer than the writes does not line up with them"
        );
        let mut elsewhere = pointed.clone();
        elsewhere[0].run = Some("s001".to_string());
        assert_eq!(
            run_of(&elsewhere, &[]),
            Some("s001".to_string()),
            "a stored origin is read as before"
        );
    }

    /// **A declaration made by a run whose card id is not its name lists that
    /// run.** The write keeps the run's public name; the store minted this card's
    /// id, as it did for every run before the boot named them. The id lookup alone
    /// finds no card and the run cell was empty.
    #[tokio::test]
    async fn a_declaration_by_a_run_whose_id_is_not_its_name_lists_that_run() {
        let memory = crate::harness::Served::bare();
        let reads = memory.reads.clone();
        let sessions = InMemorySessions::default();
        let bot = EntityId("bot:otto".to_string());
        let work = EntityId("work:sigma".to_string());
        for (handle, name) in [("bot:otto", "Otto"), ("work:sigma", "Sigma")] {
            memory
                .writes
                .add_entity(jojobot_domain::memory::NewEntity::new(
                    EntityId(handle.to_string()),
                    name,
                    "the fixture roster",
                ))
                .await
                .expect("the entity is written")
                .written()
                .expect("nothing collides with it");
        }
        let run = sessions
            .begin(NewSession {
                bot: bot.clone(),
                sid: Sid("s001".to_string()),
                focus: "an older run".to_string(),
                started_at: jiff::Timestamp::UNIX_EPOCH,
                timezone: None,
                started_on: None,
                id: None,
                key_hash: None,
            })
            .await
            .expect("the run begins");
        assert_ne!(run.id.as_str(), "s001", "the fixture's card id is minted");
        let mut declared = NewFact::about(bot.clone(), RECORD, jiff::civil::date(2026, 3, 1));
        declared.fields = [(WORKING_ON.to_string(), work.as_str().to_string())].into();
        declared.sets = [WORKING_ON.to_string()].into();
        declared.session = Some("s001".to_string());
        memory
            .writes
            .capture(declared)
            .await
            .expect("the declaration is written");

        let writes = reads
            .history(&bot, WORKING_ON)
            .await
            .expect("the history reads");
        let known = reads.list_entities(None).await.expect("the index reads");

        let runs = sessions.summaries_of(&bot).await.expect("the runs read");
        let found = declarations_from(
            &known,
            &[BotWrites {
                bot: &bot,
                writes: &writes,
                live_on: None,
                runs: &runs,
                record: &[],
            }],
            &BTreeSet::from([work.clone()]),
        );

        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].run.as_deref(), Some("s001"), "{found:?}");
    }

    /// **A declaration whose run no session card answers to is still listed**, with
    /// no run name and not live. The run is read through the session port, and a
    /// port that finds no card leaves the cell empty; it never serves the stored
    /// string in its place.
    #[tokio::test]
    async fn a_declaration_whose_run_has_no_card_is_listed_with_no_run() {
        let memory = crate::harness::Served::bare();
        let reads = memory.reads.clone();
        let bot = EntityId("bot:otto".to_string());
        let work = EntityId("work:sigma".to_string());
        for (handle, name) in [("bot:otto", "Otto"), ("work:sigma", "Sigma")] {
            memory
                .writes
                .add_entity(jojobot_domain::memory::NewEntity::new(
                    EntityId(handle.to_string()),
                    name,
                    "the fixture roster",
                ))
                .await
                .expect("the entity is written")
                .written()
                .expect("nothing collides with it");
        }
        let mut declared = NewFact::about(bot.clone(), RECORD, jiff::civil::date(2026, 3, 1));
        declared.fields = [(WORKING_ON.to_string(), work.as_str().to_string())].into();
        declared.sets = [WORKING_ON.to_string()].into();
        declared.session = Some("run-without-a-card".to_string());
        memory
            .writes
            .capture(declared)
            .await
            .expect("the declaration is written");
        let writes = reads
            .history(&bot, WORKING_ON)
            .await
            .expect("the history reads");
        let known = reads.list_entities(None).await.expect("the index reads");

        let runs = InMemorySessions::default()
            .summaries_of(&bot)
            .await
            .expect("the runs read");
        let found = declarations_from(
            &known,
            &[BotWrites {
                bot: &bot,
                writes: &writes,
                live_on: Some(work.as_str()),
                runs: &runs,
                record: &[],
            }],
            &BTreeSet::from([work.clone()]),
        );

        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!((&found[0].bot, &found[0].on), (&bot, &work));
        assert_eq!(found[0].run, None, "no card, so no run name");
        assert!(
            found[0].live,
            "liveness is the gate's answer, whatever the card"
        );
    }
}
