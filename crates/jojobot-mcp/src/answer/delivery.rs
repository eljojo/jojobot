//! The call owns selection, teaching writes and the delivered held version.

use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex},
};

use rmcp::model::{CallToolResponse, CallToolResult, ContentBlock};
use serde_json::{Map, Value};

use super::compose::{self, Answer};
use crate::{Jojobot, caller::Caller};

impl Jojobot {
    pub(crate) async fn finish_answer(
        &self,
        answer: Answer,
        sid: Option<&str>,
        verb: &str,
        reship: bool,
        structured: bool,
    ) -> CallToolResponse {
        let mut answered = self.answer_call(answer, sid, verb, reship).await;
        self.finish_unshaped(&mut answered, sid).await;
        self.shape(&mut answered, structured);
        answered
    }

    pub(crate) async fn answer_call(
        &self,
        mut answer: Answer,
        sid: Option<&str>,
        verb: &str,
        reship: bool,
    ) -> CallToolResponse {
        if let Some(flight) = self.in_flight_candidate(&mut answer, sid).await {
            let layers = answer.take_layers();
            answer = flight.answer(answer.core()).with_layers(&layers);
        }
        let bar = self.status_bar_candidate(sid).await;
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
        let marks = crate::held::native_call_marks(&mut answer, verb, reship);
        let caller = self.caller(sid).ok().flatten();
        let receipt = if let Some(caller) = &caller {
            let (finish, receipt) = self
                .sample_held_changed(&answer.candidates(), caller.sid.as_str(), marks)
                .await
                .finish();
            let bot = caller.bot.as_str().to_string();
            let finish = if answer.charter_read_at.is_some() {
                finish.then(move |body| {
                    if charter_is_shown(body, &bot) {
                        let empty = body
                            .get_mut("status_bar")
                            .and_then(Value::as_object_mut)
                            .is_some_and(|bar| {
                                bar.remove("charter_changed");
                                bar.is_empty()
                            });
                        if empty {
                            body.remove("status_bar");
                        }
                    }
                })
            } else {
                finish
            };
            answer = answer.with_finisher(Some(&finish));
            Some(receipt)
        } else {
            None
        };
        let charter_read_at = answer.charter_read_at;
        let mut result = CallToolResult::success(Vec::new());
        result.meta = answer.meta.take();
        let body = if let Some(caller) = &caller {
            self.select_native_answer(answer, caller).await
        } else {
            compose::compose(&answer, crate::settings::budget(), &BTreeSet::new()).served
        };
        if let Some(caller) = &caller {
            if let Some(at) = charter_read_at
                && body
                    .as_object()
                    .is_some_and(|body| charter_is_shown(body, caller.bot.as_str()))
            {
                self.acknowledge_charter(caller, at).await;
            }
            if let Some(receipt) = receipt {
                receipt
                    .lock()
                    .expect("a held delivery is poisoned")
                    .take()
                    .expect("the final finish retains its delivery")
                    .acknowledge(self, caller.sid.as_str());
            }
            if matches!(verb, "recall" | "list_entities" | "search") {
                self.registry.note_shown(caller.sid.as_str(), &body);
            }
        }
        result.content = vec![ContentBlock::text(body.to_string())];
        result.into()
    }

    async fn acknowledge_charter(&self, caller: &Caller, at: jiff::Timestamp) {
        self.registry.note_charter_told(caller.sid.as_str(), at);
        if let Some(card) = &caller.card
            && let Some(run) = self.run_id_of_card(card)
            && let Err(error) = self
                .write_to_run(&run, move |view, held, _at| {
                    let decided = jojobot_domain::log::sessions::prepare_charter_told(
                        view.sessions,
                        held,
                        at,
                    )?;
                    Ok(jojobot_domain::log::command::Prepared {
                        events: decided.events,
                        answer: (),
                    })
                })
                .await
        {
            tracing::warn!(%error, "the moment a charter was read could not be kept");
        }
    }

    pub(crate) async fn select_native_answer(&self, answer: Answer, caller: &Caller) -> Value {
        let domains = answer.domains();
        let candidate = answer.clone();
        let selected = Arc::new(Mutex::new(None));
        let output = selected.clone();
        let setting = self.call_budget(Some(caller));
        match self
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
                        Some(composed.served);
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
                compose::compose(&answer, crate::settings::budget(), &taught).served
            }
        }
    }
}

fn charter_is_shown(body: &Map<String, Value>, bot: &str) -> bool {
    body.get("objects")
        .and_then(Value::as_array)
        .is_some_and(|objects| {
            objects.iter().any(|object| {
                object["id"] == bot
                    && (object["charter_elided"] == false || object["prose"].is_string())
            })
        })
}
