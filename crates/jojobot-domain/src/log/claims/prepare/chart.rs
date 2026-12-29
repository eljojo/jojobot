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
    review, types::DeclaredType,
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
    pub(in crate::log::claims) fn chain_above(&self, start: &EntityId) -> Vec<EntityId> {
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
    /// One whose merges lead back to where they began heads nothing: a merge took
    /// its manager along.
    pub(in crate::log::claims) fn heads(&self, live: bool) -> Vec<EntityId> {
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
            .filter(|manager| {
                let bot = self.state.resolve(manager.as_str());
                bot.is_none_or(|bot| self.state.writable(bot).is_ok())
            })
            .filter(|manager| self.chain_above(manager).is_empty())
            .collect()
    }

    /// **Who archives or restores.** A bot: itself, a bot above it or a head of
    /// the chart, and the assistant where nobody is above it. Anything else
    /// answers to the role rule.
    pub(in crate::log::claims) fn refuses_archive_or_restore(
        &self,
        handle: &EntityId,
        caller: &EntityId,
    ) -> Option<memory::MemoryError> {
        let act = "archive or restore it";
        if handle.kind() != Some(memory::EntityKind::BOT) {
            return self.refuses_role_change(handle, caller, act, true);
        }
        let bot = self.canonical(handle);
        let above = self.chain_above(&bot);
        let mut allowed = vec![bot.clone()];
        if above.is_empty() {
            allowed.push(EntityId(memory::ASSISTANT.to_string()));
        }
        allowed.extend(above);
        allowed.extend(self.heads(true));
        allowed.sort();
        allowed.dedup();
        (!allowed.contains(&self.canonical(caller))).then(|| {
            let names: Vec<_> = allowed.iter().map(EntityId::as_str).collect();
            let say = format!("only these bots may {act}: {}", names.join(", "));
            memory::decline("HandleDeclined", &bot, say).into()
        })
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

    /// **The bots a ceiling of `subject` binds**: on a thread, those that kept a thought in it, one
    /// they wrote on themselves that draws a connection at it, whatever became of it; and those that
    /// wrote one of its live claims. A claim that takes no slot, or that set a guarded key, now or
    /// once, makes no writer. An archived bot writes nothing.
    pub(in crate::log::claims) fn writers(
        &self,
        subject: &EntityId,
        home: &ObjectId,
    ) -> Vec<EntityId> {
        let state = self.state;
        let home = state.survivor(home);
        let a_thread = subject.kind() == Some(EntityKind::THREAD);
        let kept = a_thread.then(|| state.all_records()).into_iter().flatten();
        let thoughts = kept.filter_map(|(_, held)| {
            let claim = &held.claim;
            let bot = state.handle_of(&claim.home)?;
            let drawn = claim.edge.as_ref().is_some_and(|(shape, object)| {
                shape == EdgeShape::Connection.as_token() && state.survivor(object) == home
            });
            let stands = |bot: &ObjectId| state.object(bot).is_some_and(|body| !body.archived);
            let writes = drawn
                && bot.kind() == Some(EntityKind::BOT)
                && stands(state.survivor(&claim.home))
                && !super::limits::record_by_another(state, &claim.home, held, self.runs);
            writes.then_some(bot)
        });
        let fills = state.active_records(home).into_iter().filter_map(|record| {
            let held = state.record(record)?;
            let counts = |(object, key): &(ObjectId, _)| {
                let key: &crate::log::claims::KeyId = key;
                let sets = state.survivor(object) == home && memory::binds(&key.0);
                !sets && ![capacity::ENGINE_RECORD, review::REVIEW_MARK].contains(&key.0.as_str())
            };
            let fills = held.claim.status == FactStatus::Active
                && state.streams_written_by(record).iter().all(counts);
            fills.then(|| self.writer_of(held))?
        });
        let mut writers = Vec::new();
        for bot in thoughts.chain(fills) {
            if !writers.contains(&bot) {
                writers.push(bot);
            }
        }
        writers
    }

    /// **The lineage of a write about `subject`** that names `named` as manager.
    pub(in crate::log::claims) fn lineage(
        &self,
        subject: &EntityId,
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
        Lineage {
            creating: false,
            above,
            named,
            above_named,
            has_reports,
        }
    }
}

impl State {
    /// **The bots that head the chart**, for whoever asks outside a write ([`Chart::heads`]).
    pub fn chart_heads(&self, live: bool) -> Vec<EntityId> {
        Chart::new(self, &self.declared_types(), &Default::default()).heads(live)
    }
}
