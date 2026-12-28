//! The call owns selection, teaching writes and the delivered held version.

use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex},
};

use jojobot_domain::actor::Actor;
use jojobot_domain::log::claims::{Unkept, turn::Turn};
use rmcp::model::{CallToolResponse, CallToolResult, ContentBlock};
use serde_json::Value;

use super::compose::{self, Answer};
use crate::{
    Jojobot,
    caller::{CallContext, Caller},
};

impl Jojobot {
    pub(crate) async fn finish_answer(
        &self,
        answer: Answer,
        call: &CallContext,
    ) -> CallToolResponse {
        let mut answered = self.answer_call(answer, call).await;
        self.finish_unshaped(&mut answered, call.caller()).await;
        super::shape(&mut answered, call.structured);
        answered
    }

    pub(crate) async fn answer_call(
        &self,
        mut answer: Answer,
        call: &CallContext,
    ) -> CallToolResponse {
        let caller = call.caller();
        if let Some(flight) = self
            .in_flight_candidate(&mut answer, call.sid.as_deref())
            .await
        {
            let layers = answer.take_layers();
            answer = flight.answer(answer.core()).with_layers(&layers);
        }
        let bar = self.status_bar_candidate(caller).await;
        let domains = if bar.has_pile() {
            vec![crate::status_bar::MAIL_PILE_DOMAIN.to_string()]
        } else {
            Vec::new()
        };
        answer = answer.with_gated_layers(domains, move |taught| {
            let untaught = if taught.contains(crate::status_bar::MAIL_PILE_DOMAIN) {
                BTreeSet::new()
            } else {
                BTreeSet::from([crate::status_bar::MAIL_PILE_DOMAIN.to_string()])
            };
            bar.layers(&untaught)
                .into_iter()
                .map(|layer| {
                    if bar.has_pile() && !untaught.is_empty() {
                        layer.with_domains(untaught.iter().cloned().collect())
                    } else {
                        layer
                    }
                })
                .collect()
        });
        let marks = crate::held::native_call_marks(&mut answer, &call.verb, call.reship);
        if let Some(caller) = caller {
            let charter = answer
                .charter_read_at
                .map(|at| (caller.bot.as_str().to_string(), at));
            let remember = matches!(call.verb.as_str(), "recall" | "list_entities" | "search");
            let candidates = if answer.marks.read.is_some() {
                Value::Null
            } else {
                answer.candidates()
            };
            let finish = self
                .sample_held_changed(&candidates, caller.sid.as_str(), marks)
                .await
                .finish(charter, remember);
            answer = answer.with_finisher(Some(&finish));
        }
        let mut result = CallToolResult::success(Vec::new());
        result.meta = answer.meta.take();
        let body = if let Some(caller) = caller {
            self.select_native_answer(answer, caller).await
        } else {
            compose::compose(&answer, crate::settings::budget(), &BTreeSet::new()).served
        };
        result.content = vec![ContentBlock::text(body.to_string())];
        result.into()
    }

    /// Keep the moment `caller` was handed its charter, which a charter change is told against.
    async fn acknowledge_charter(&self, caller: &Caller, at: jiff::Timestamp) {
        let run = caller.run.clone();
        let told = move |turn: &mut Turn<'_>| {
            Ok::<_, Unkept>((turn.charter_told(&run, at)?, String::new()))
        };
        let told = self.writes.decide(
            Actor::Bot(caller.bot.clone()),
            Some(caller.run.0.clone()),
            told,
        );
        if let Err(error) = told.await {
            tracing::warn!(%error, "the moment a charter was read could not be kept");
        }
    }

    pub(crate) async fn select_native_answer(&self, answer: Answer, caller: &Caller) -> Value {
        let domains = answer.domains();
        let candidate = answer.clone();
        let selected = Arc::new(Mutex::new(None));
        let output = selected.clone();
        let setting = self.call_budget(Some(caller));
        let (body, delivery) = match self
            .teachings
            .select_contacts(
                &caller.sid,
                &domains,
                Box::new(move |untaught| {
                    let domains = candidate.domains();
                    let taught = domains
                        .iter()
                        .filter(|domain| !untaught.contains(domain.as_str()))
                        .map(String::as_str)
                        .collect();
                    let composed = crate::settings::CALL_BUDGET.sync_scope(setting, || {
                        compose::compose(&candidate, crate::settings::budget(), &taught)
                    });
                    *output.lock().expect("an answer selection is poisoned") =
                        Some((composed.served, composed.delivery));
                    composed.kept_domains
                }),
                self.clock().now(),
            )
            .await
        {
            Ok(kept) => {
                self.remember_teaching_selection(caller, &kept);
                selected
                    .lock()
                    .expect("an answer selection is poisoned")
                    .take()
                    .expect("a successful selection ran the composer")
            }
            Err(error) => {
                tracing::warn!(%error, "answer teachings could not be recorded");
                let taught = domains.iter().map(String::as_str).collect();
                let chosen = compose::compose(&answer, crate::settings::budget(), &taught);
                (chosen.served, chosen.delivery)
            }
        };
        if let Some(delivery) = delivery {
            if let Some(at) = delivery.charter {
                self.acknowledge_charter(caller, at).await;
            }
            delivery.acknowledge(self, caller.sid.as_str());
        }
        body
    }
}
