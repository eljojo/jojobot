//! **The chart around a write, read from the state.** The same [`Lineage`] the
//! verb builds from the store one bot at a time, built here from the folds the
//! state holds, so the licence of a guarded key is judged by the same domain
//! rule over the same facts.
//!
//! A manager is read as the handle the `reports_to` value spells. A bot's
//! writers are the bots that first wrote one of its records, as the state
//! records them; a run no bot is known for names nobody.

use std::collections::{BTreeMap, BTreeSet};

use super::super::{ObjectId, Record, RunId, State};
use crate::actor::Actor;
use crate::memory::{
    self, ChainWalk, EdgeShape, EntityId, EntityKind, FactStatus, Lineage, REPORTS_TO, capacity,
    review, thread_writers, types::DeclaredType,
};

pub(in crate::log::claims) struct Chart<'a> {
    state: &'a State,
    pub(super) declared: &'a [DeclaredType],
    runs: &'a BTreeMap<RunId, EntityId>,
}

impl<'a> Chart<'a> {
    pub(in crate::log::claims) fn new(
        state: &'a State,
        declared: &'a [DeclaredType],
        runs: &'a BTreeMap<RunId, EntityId>,
    ) -> Self {
        Self {
            state,
            declared,
            runs,
        }
    }

    /// **The one handle an identity answers to**: whichever spelling it was
    /// reached by, a thing and the thing it was merged into give one answer. A
    /// spelling nothing holds is its own.
    pub(in crate::log::claims) fn canonical(&self, spelling: &EntityId) -> EntityId {
        self.state
            .resolve(spelling.as_str())
            .and_then(|object| self.state.handle_of(object))
            .unwrap_or_else(|| spelling.clone())
    }

    /// **The bot that wrote a record first**: the bot its envelope names, else the
    /// bot its run belongs to. A bot merged into another is the survivor, and an
    /// archived bot writes nobody's thread.
    fn writer_of(&self, record: &Record) -> Option<EntityId> {
        let named = match &record.first_writer {
            Some(Actor::Bot(bot)) => Some(bot),
            _ => record.first_run.as_ref().and_then(|run| self.runs.get(run)),
        }?;
        let object = super::limits::writer_object(self.state, named)?;
        let body = self.state.object(&object)?;
        (!body.archived)
            .then(|| self.state.handle(&object))
            .flatten()
    }

    /// **What a thing holds, with its manager and operator as the handles they answer
    /// to now**: a value filed as an id is served as the handle behind it.
    pub(in crate::log::claims) fn held_by(&self, object: &ObjectId) -> BTreeMap<String, String> {
        memory::with_manager_served(&self.state.fields_served(object, self.declared), |stored| {
            self.state
                .handle(&ObjectId(stored.to_string()))
                .unwrap_or_else(|| stored.clone())
        })
    }

    pub(super) fn fold(&self, handle: &EntityId) -> BTreeMap<String, String> {
        self.state
            .resolve(handle.as_str())
            .map(|object| self.held_by(object))
            .unwrap_or_default()
    }

    /// The bots above `start` on its `reports_to` chain, nearest first.
    pub(super) fn chain_above(&self, start: &EntityId) -> Vec<EntityId> {
        let mut walk = ChainWalk::from(start);
        while let Some(at) = walk.at().cloned() {
            let held = self.fold(&at);
            walk.step(held.get(REPORTS_TO).map(String::as_str));
        }
        walk.above()
    }

    /// Whether any other standing thing reports to `subject`.
    pub(super) fn has_reports(&self, subject: &EntityId) -> bool {
        self.state.standing_objects().any(|object| {
            self.state.handle_of(object).as_ref() != Some(subject)
                && memory::reports_to(&self.held_by(object), subject)
        })
    }

    /// **The bots that head the chart**: each manager something reports to that
    /// has no manager of its own; the `live` reading leaves archived things out.
    pub(super) fn heads(&self, live: bool) -> Vec<EntityId> {
        let counts = |o: &ObjectId| !live || self.state.object(o).is_some_and(|b| !b.archived);
        let managers: BTreeSet<EntityId> = self
            .state
            .standing_objects()
            .filter(|object| counts(object))
            .filter_map(|object| {
                self.held_by(object)
                    .get(REPORTS_TO)
                    .and_then(|value| memory::manager_in(value))
            })
            .collect();
        managers
            .into_iter()
            .filter(|manager| !live || self.state.resolve(manager.as_str()).is_some_and(counts))
            .filter(|manager| self.chain_above(manager).is_empty())
            .collect()
    }

    /// **A role object is changed only by its owner or a head of the chart.**
    pub(in crate::log::claims) fn refuses_role_change(
        &self,
        handle: &EntityId,
        caller: &EntityId,
        act: &str,
        live: bool,
    ) -> Option<memory::MemoryError> {
        if handle.kind() != Some(memory::EntityKind::ROLE) {
            return None;
        }
        let role = self.state.entity(handle)?;
        let heads = self.heads(live);
        if role.parent.as_ref() == Some(caller) || heads.contains(caller) {
            return None;
        }
        let mut allowed: Vec<_> = role.parent.into_iter().collect();
        allowed.extend(heads);
        let names: Vec<_> = allowed.iter().map(EntityId::as_str).collect();
        let (say, fix_by) = match names.is_empty() {
            true => (
                format!(
                    "this role object has no parent and the chart has no head, so no bot may \
                     {act}. A person has to decide"
                ),
                memory::FixBy::Person,
            ),
            false => (
                format!(
                    "only the bot this role object belongs to or a bot heading the chart may \
                     {act}: {}",
                    names.join(", ")
                ),
                memory::FixBy::Change,
            ),
        };
        Some(
            memory::decline("HandleDeclined", handle, say)
                .fixed_by(fix_by)
                .into(),
        )
    }

    /// **The bots that write into `subject`**: those that kept a thought in a
    /// thread (a claim on the bot, written by the bot, drawing a connection at
    /// it, whatever became of it), then those that first wrote a live fill of
    /// it. A fill is a live record that takes a slot and sets no guarded key,
    /// now or once.
    fn writers(&self, subject: &EntityId, home: &ObjectId) -> Vec<EntityId> {
        let mut thoughts = Vec::new();
        if subject.kind() == Some(EntityKind::THREAD) {
            for (_, record) in self.state.all_records() {
                let claim = &record.claim;
                let Some(bot) = self.state.handle_of(&claim.home) else {
                    continue;
                };
                let points_at_it = claim.edge.as_ref().is_some_and(|(shape, object)| {
                    shape == EdgeShape::Connection.as_token()
                        && self.state.survivor(object) == self.state.survivor(home)
                });
                // A thought is a claim the bot wrote itself: one no bot is known to
                // have written is its own.
                let by_itself =
                    !super::limits::record_by_another(self.state, &claim.home, record, self.runs);
                // **An archived bot writes nothing**, so its thought makes no writer.
                let stands = self
                    .state
                    .object(self.state.survivor(&claim.home))
                    .is_some_and(|body| !body.archived);
                if points_at_it
                    && by_itself
                    && stands
                    && bot.kind() == Some(EntityKind::BOT)
                    && !thoughts.contains(&bot)
                {
                    thoughts.push(bot);
                }
            }
        }
        let mut fills = Vec::new();
        for record_id in self.state.active_records(home) {
            let Some(record) = self.state.record(record_id) else {
                continue;
            };
            if record.claim.status != FactStatus::Active {
                continue;
            }
            let streams = self.state.streams_written_by(record_id);
            let sets_a_guarded_key = streams.iter().any(|(object, key)| {
                self.state.survivor(object) == self.state.survivor(home)
                    && memory::ceiling_keys().any(|rule| rule.key == key.0)
            });
            let takes_no_slot = streams
                .iter()
                .any(|(_, key)| key.0 == capacity::ENGINE_RECORD || key.0 == review::REVIEW_MARK);
            if sets_a_guarded_key || takes_no_slot {
                continue;
            }
            if let Some(writer) = self.writer_of(record)
                && !fills.contains(&writer)
            {
                fills.push(writer);
            }
        }
        thread_writers::thread_writers(&thoughts, &fills)
    }

    /// **The lineage of a write about `subject`** that names `named` as manager.
    pub(in crate::log::claims) fn lineage(
        &self,
        subject: &EntityId,
        home: &ObjectId,
        named: Option<EntityId>,
    ) -> Lineage {
        // A request is judged by its target's chain, not its own.
        let above = self.chain_above(&memory::bot_request::chain_start(
            subject,
            &self.fold(subject),
        ));
        let above_named = named
            .as_ref()
            .map(|manager| self.chain_above(manager))
            .unwrap_or_default();
        let has_reports = above.is_empty() && named.is_some() && self.has_reports(subject);
        let holds = memory::held_guarded_keys(&self.fold(subject));
        let heads = if memory::heads_wanted(subject, &holds) {
            self.heads(false)
        } else {
            Vec::new()
        };
        let writers = self.writers(subject, home);
        let above_writers = thread_writers::above_the_writers(
            writers.iter().map(|writer| self.chain_above(writer)),
        );
        Lineage {
            creating: false,
            above,
            named,
            above_named,
            has_reports,
            holds,
            heads,
            writers,
            above_writers,
        }
    }
}
