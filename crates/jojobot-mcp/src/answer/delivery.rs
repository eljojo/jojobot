//! The call owns selection, teaching writes and the delivered held version.
use std::collections::BTreeSet;

use jojobot_domain::actor::Actor;
use jojobot_domain::log::claims::turn::Turn;
use jojobot_domain::memory::MemoryError;
use rmcp::model::CallToolResult;
use serde_json::Value;

use super::compose::{self, Answer};
use crate::{
    Jojobot,
    caller::{CallContext, Caller},
};

impl Jojobot {
    /// A whole answer, on the wire.
    pub(crate) async fn finish_answer(&self, answer: Answer, call: &CallContext) -> CallToolResult {
        super::on_the_wire(self.answered(answer, call).await, call.structured)
    }

    /// **The body a caller is handed**, counted to its session.
    pub(crate) async fn answered(&self, mut answer: Answer, call: &CallContext) -> Value {
        if let Some(flight) = self
            .in_flight_candidate(&mut answer, call.sid.as_deref())
            .await
        {
            let layers = std::mem::take(&mut answer.layers);
            answer = flight.answer(answer.core()).with_layers(layers);
        }
        let Some(caller) = call.caller() else {
            let budget = crate::settings::budget();
            return compose::compose(&answer, budget, &BTreeSet::new(), None).served;
        };
        let served = self
            .answer_to(caller, answer, &call.verb, call.reship)
            .await;
        self.count_served(caller, served.to_string().chars().count());
        served
    }

    /// **Add an answer's size to what this session has been handed** (rule 264), in characters
    /// of the text that ships. A run whose first write has not landed has no record to hold a
    /// total on, and a boot that does nothing leaves nothing behind.
    pub(crate) fn count_served(&self, caller: &Caller, characters: usize) {
        self.registry.seen().tick(caller.sid.as_str());
        if caller.card.is_some() {
            // The day is the run's own, as for every day-grained write.
            let day = self.accounting_day(Some(caller));
            self.counting
                .add_served(caller.sid.as_str(), characters as u64, day);
        }
    }

    /// Choose what a session is handed, spend the lessons it tells and keep what it holds now.
    async fn answer_to(
        &self,
        caller: &Caller,
        mut answer: Answer,
        verb: &str,
        reship: bool,
    ) -> Value {
        answer.layers.extend(self.status_bar(caller));
        let shelf = answer.shelf.take();
        let shelf = shelf.or_else(|| {
            let now = self.reads.moment(self.clock().now(), None);
            let now = now
                .inspect_err(|error| tracing::warn!(%error, "what a session holds was not read"));
            Some(self.shelf(caller, verb, reship, now.ok()?))
        });
        let lessons = answer.layers.iter().flat_map(|layer| &layer.lessons);
        let told = lessons.filter(|lesson| self.told(caller, lesson));
        let mut told: BTreeSet<_> = told.cloned().collect();
        // **A lesson is told once a run**, and kept as told only with the answer that tells it: when
        // another call of the run told one since, the answer is chosen again.
        let composed = loop {
            let budget = crate::settings::budget();
            let composed = compose::compose(&answer, budget, &told, shelf.as_deref());
            let since = self.tell(caller, &composed.lessons).await;
            if since.is_empty() {
                break composed;
            }
            told.extend(since);
        };
        if let Some(delivery) = composed.delivery {
            if let Some(at) = delivery.charter {
                // A charter change is told against the moment the run was handed its charter.
                let run = caller.run.clone();
                self.keep(caller, move |turn| turn.charter_told(&run, at))
                    .await;
            }
            self.registry
                .seen()
                .hold(caller.sid.as_str(), delivery.holds);
        }
        composed.served
    }

    /// **Keep something of an answer that nobody asked to write.** An answer never fails for it.
    pub(crate) async fn keep<T: Default + Send + 'static>(
        &self,
        caller: &Caller,
        keep: impl FnOnce(&mut Turn<'_>) -> Result<T, MemoryError> + Send + 'static,
    ) -> T {
        let (by, run) = (Actor::Bot(caller.bot.clone()), caller.run.0.clone());
        let kept = self.writes.keep(by, Some(run), keep).await;
        kept.unwrap_or_else(|error| {
            tracing::warn!(%error, "what an answer told could not be kept");
            T::default()
        })
    }
}
