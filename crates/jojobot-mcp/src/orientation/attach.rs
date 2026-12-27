//! **The run a boot answers with.**
//!
//! Booting an identity IS starting its session; there is no separate verb. The whole start is one
//! decision of the domain, saved as one ([`jojobot_domain::log::claims::turn::Start`]), so what is
//! here is only the call and what its caller reads.

use super::*;
use jojobot_domain::log::claims::turn::{Ask, Begun, Door, How, Refused, Start, Turn};

impl Jojobot {
    /// **Start, take up or go on in a run**, and hand back the block that says so. A bot with work
    /// in flight that named none of it is handed the CHOICE and no key: each run by what it was
    /// working on, which is the only thing that tells two runs of one identity apart.
    pub(super) async fn begin_run(
        &self,
        start: Start,
        sid: Option<&str>,
        answering: Answering,
        asked_at: jiff::Timestamp,
    ) -> Result<serde_json::Value, Answer> {
        let asked = start.clone();
        let (bot, word) = (&asked.bot, asked.word.as_ref());
        let resume = match &asked.ask {
            Ask::Look => None,
            Ask::New { .. } => Some(sid::NEW),
            Ask::PickUp(name) | Ask::Reopen(name) => Some(name.as_str()),
        };
        if asked.compacted {
            // An answer counted before the report lands before the count restarts, never after it.
            self.counting.settle().await;
        }
        let job = crate::memory::capture_job::engine_capture_job(self.clock());
        let decide = |turn: &mut Turn<'_>| Ok::<_, Refused>((turn.start(start)?, String::new()));
        // Only a compaction report keeps its answer under a request id: a start's answer
        // holds a session key, and nothing stores that.
        let decided = match asked.compacted {
            true => self.decided(job, None, decide).await,
            false => self.decided_without_id(job, None, decide).await,
        };
        let mut block = match decided.and_then(std::convert::identity) {
            Ok(Door::Begun(begun)) => self.begun_block(&asked, *begun, sid, answering).await,
            Ok(Door::Choice(board)) => {
                let runs = board.live.iter().chain(&board.offerable);
                let choices = runs.map(super::in_flight::choice_json).collect();
                let mut block = self.choice_block(choices, self.registry.mint_offer(bot, asked_at));
                self.framed(&mut block, &asked, answering, board.handover.as_ref());
                block
            }
            Err(refused) => self.start_refused(&asked, resume, refused).await?,
        };
        if block["trust"].is_null() {
            block["trust"] = self.trust(None);
        }
        // **No run was started, so the code stands**, and the answer says what to send next.
        if word.is_some() && block["sid"].is_null() {
            let (because, next) = match block["available"] == false {
                true => (
                    "session_store_unavailable",
                    "No run was started, so the code is still good. Send the same challenge and \
                     code again in a moment.",
                ),
                false => (
                    "choice_offered",
                    "This boot was handed a choice and no handle. Answer it with `resume` and send \
                     the same challenge and code.",
                ),
            };
            block["trust"]["code"] =
                serde_json::json!({ "spent": false, "because": because, "next": next });
        }
        Ok(block)
    }

    async fn begun_block(
        &self,
        asked: &Start,
        begun: Begun,
        sid: Option<&str>,
        answering: Answering,
    ) -> serde_json::Value {
        let Begun {
            run,
            how,
            record,
            board,
            role,
            granted,
            request,
        } = begun;
        let (bot, name, key) = (&asked.bot, run.0.as_str(), asked.key.as_str());
        if asked.compacted || matches!(how, How::PickedUp { .. }) {
            self.registry.forget_shown(name);
            self.forgot_teachings(name);
        }
        let mut block = match (how, &record) {
            (How::Reopened, Some(run)) => {
                let window = match run.window_ends_at() {
                    Some(ends) => self.window_sentence(run, ends).await,
                    None => String::new(),
                };
                boot_block::reopened_block(run, bot, key, name, &window)
            }
            (How::PickedUp { last_wrote }, Some(run)) => {
                let mut block = Self::resumed_block(run, bot, key, name, last_wrote);
                if asked.day.is_none() {
                    // **The day a resumed run is in is told only where the call moved none.**
                    let held = run.stated_day.or(run.started_on);
                    for layer in crate::answer::resumed_day_layers(held) {
                        block[layer.name] = layer.body;
                    }
                }
                block
            }
            (How::Reported, _) => Self::running_block(None, name, true),
            (How::GoesOn, _) => Self::running_block(sid.map(str::trim), name, asked.compacted),
            (_, record) => {
                let hosted = record.as_ref().filter(|_| asked.agent.is_some());
                Self::fresh_block(key, name, hosted.map(|run| (run, bot)))
            }
        };
        if matches!(how, How::New | How::PickedUp { .. }) {
            self.framed(&mut block, asked, answering, board.handover.as_ref());
        }
        if let Some(request) = request {
            block["bound_request"] = serde_json::json!(request);
        }
        if let Some((role, claim)) = &role {
            let word = asked.word.as_ref().map(|word| &word.challenge);
            block["claim"] = boot_block::claim_block(role, claim, word);
            if asked.claim.is_none() {
                block["claim"]["claimed_because"] = "this bot's claims_role".into();
            }
        }
        block["trust"] = self.trust(granted.map(|(voucher, granted)| {
            serde_json::json!({
                "voucher": voucher,
                "right": granted.right,
                "target": granted.target,
                "state": granted.state.as_token(),
                "challenge": asked.word.as_ref().map(|word| &word.challenge),
            })
        }));
        block
    }

    /// **The day the bot's runs were judged in**, where that is news, and the last story one told.
    fn framed(
        &self,
        block: &mut serde_json::Value,
        asked: &Start,
        answering: Answering,
        handover: Option<&Run>,
    ) {
        let stated = self.clock().stated();
        if asked.day.is_some() || stated.is_some() || asked.zone.is_none() {
            block["judged_in"] = Self::frame(asked.day, stated);
        }
        // An answer to the offer leaves out the story the offer shipped.
        if !answering.is_offer() {
            block["handover"] = Self::handover(handover);
        }
    }
}

#[cfg(test)]
include!("attach_tests.rs");
