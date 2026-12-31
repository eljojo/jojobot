//! **The chart around a write, read from the state.** The same [`Lineage`] the
//! verb builds from the store one bot at a time, built here from the folds the
//! state holds, so the licence of a guarded key is judged by the same domain
//! rule over the same facts.
//!
//! A manager is read as the handle the `reports_to` value spells. A bot's
//! writers are the bots that first wrote one of its records, as the state
//! records them; a run no bot is known for names nobody.

use std::collections::BTreeMap;

use super::super::{ObjectId, Record, RunId, State};
use crate::memory::{
    self, ChainWalk, EdgeShape, EntityId, EntityKind, FactStatus, Lineage, REPORTS_TO, capacity,
    kinds, types::DeclaredType,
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

    /// Whether `object` holds the instance's settings.
    pub(in crate::log::claims) fn holds_the_settings(&self, object: &ObjectId) -> bool {
        self.state.settings_record() == Some(object)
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
        let object = self.state.writer_of(record, self.runs)?;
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

    /// **The head of the instance**: the top of the assistant's own `reports_to` chain, archived or
    /// not, and the assistant with nobody above it. No bot climbs above it by its own act (rule
    /// 535), and archiving it makes no other bot the head.
    pub(in crate::log::claims) fn head(&self) -> EntityId {
        let assistant = self.canonical(&EntityId(memory::ASSISTANT.to_string()));
        self.chain_above(&assistant).pop().unwrap_or(assistant)
    }

    /// The head where it acts on a bot or a role of another bot, and nobody while it is archived.
    pub(in crate::log::claims) fn acting_head(&self) -> Option<EntityId> {
        let head = self.head();
        let object = self.state.resolve(head.as_str());
        let body = object.and_then(|object| self.state.object(object));
        (!body.is_some_and(|body| body.archived)).then_some(head)
    }

    /// **Who archives or restores, and who merges a bot.** A bot: itself, a bot above it or the
    /// head of the chart, and the assistant where nobody is above it. Anything else answers to
    /// the role rule. `act` is what the refusal says was tried.
    pub(in crate::log::claims) fn refuses_an_end(
        &self,
        handle: &EntityId,
        caller: &EntityId,
        act: &str,
    ) -> Option<memory::MemoryError> {
        if handle.kind() != Some(memory::EntityKind::BOT) {
            return self.refuses_role_change(handle, caller, act);
        }
        let bot = self.canonical(handle);
        let above = self.chain_above(&bot);
        let mut allowed = vec![bot.clone()];
        if above.is_empty() {
            allowed.push(EntityId(memory::ASSISTANT.to_string()));
        }
        allowed.extend(above);
        allowed.extend(self.acting_head());
        allowed.sort();
        allowed.dedup();
        (!allowed.contains(&self.canonical(caller))).then(|| {
            let names: Vec<_> = allowed.iter().map(EntityId::as_str).collect();
            let say = format!("only these bots may {act}: {}", names.join(", "));
            memory::decline("HandleDeclined", &bot, say).into()
        })
    }

    /// **A role object is changed only by its owner or the head of the chart.**
    pub(in crate::log::claims) fn refuses_role_change(
        &self,
        handle: &EntityId,
        caller: &EntityId,
        act: &str,
    ) -> Option<memory::MemoryError> {
        if handle.kind() != Some(memory::EntityKind::ROLE) {
            return None;
        }
        let role = self.state.entity(handle)?;
        let head = self.acting_head();
        if [&role.parent, &head].contains(&&Some(caller.clone())) {
            return None;
        }
        let mut allowed: Vec<_> = role.parent.into_iter().chain(head).collect();
        allowed.dedup();
        let names: Vec<_> = allowed.iter().map(EntityId::as_str).collect();
        let names = match names.is_empty() {
            true => "it belongs to no bot, and the bot heading the chart is archived".to_string(),
            false => names.join(", "),
        };
        let say = format!(
            "only the bot this role object belongs to or the bot heading the chart may {act}: {names}"
        );
        Some(memory::decline("HandleDeclined", handle, say).into())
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
                && !state.is_another_bots(&claim.home, held, self.runs);
            writes.then_some(bot)
        });
        let fills = state.active_records(home).into_iter().filter_map(|record| {
            let held = state.record(record)?;
            let counts = |(object, key): &(ObjectId, _)| {
                let key: &crate::log::claims::KeyId = key;
                let sets = state.survivor(object) == home && memory::binds(&key.0);
                !sets && !capacity::takes_no_slot(&key.0)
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
        // A thing that stands for a bot has no manager of its own: that bot's chain judges it. One
        // that holds no target yet starts at itself.
        let target = kinds::ways_of(subject)
            .and_then(|ways| memory::manager_in(self.fold(subject).get(ways.stands_for?)?));
        let above = self.chain_above(target.as_ref().unwrap_or(subject));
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
    /// The head where it acts on a role of another bot ([`Chart::acting_head`]).
    pub fn acting_head(&self) -> Option<EntityId> {
        Chart::new(self, &self.declared_types(), &Default::default()).acting_head()
    }

    /// **The head of the instance**, for whoever asks outside a write ([`Chart::head`]).
    pub fn chart_head(&self) -> EntityId {
        Chart::new(self, &self.declared_types(), &Default::default()).head()
    }
}
