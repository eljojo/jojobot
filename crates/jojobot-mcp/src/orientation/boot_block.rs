//! Session boot envelopes and refusal words. Decisions and writes stay at the edge.

use super::*;
use jojobot_domain::challenge::ChallengeState;
use jojobot_domain::log::claims::turn::{Ask, Claim, Displaced, Refused, Start};

const COMPACTION_TEACHING: &str = "Your context was reported compacted, so what this run was shown and \
    taught before is forgotten: your answers from here teach and show as to a fresh session. \
    The run, its key and its chronology are as they were.";

const AGAIN: &str = "Call start_here with your bot name and no resume to see what there is.";

impl Jojobot {
    /// The role a start claims: the one it names, or else the one its bot carries.
    fn role_a_start_asked(&self, asked: &Start) -> Option<String> {
        let carried = || {
            let mut held = self.reads.fields(&asked.bot).ok()?;
            let role = held.remove(jojobot_domain::memory::CLAIMS_ROLE)?;
            Some(role.trim().to_string()).filter(|role| !role.is_empty())
        };
        asked.claim.clone().or_else(carried)
    }

    /// **What the last sitting that closed properly left for this one.**
    ///
    /// 🚨 **Wrapping used to be how a run disappeared.** Only live and
    /// abandoned runs are offered, so the one sitting that told its story
    /// vanished from the next boot while every sitting that merely stopped
    /// stayed on the list. **Closing cleanly was how you became invisible**,
    /// and the measured behaviour followed it.
    ///
    /// ⛔️ **This is not a resume candidate and must never become one.**
    /// `wrapped` is terminal: nothing appends to it. It is here to be READ.
    /// Offering it as something to pick up would break the never-auto-wrap
    /// rule and the resume rule at once.
    ///
    /// **Present with nothing in it rather than absent.** Most sittings never
    /// wrap, so "nobody left you anything" is the ordinary answer — and a
    /// missing key would make that read the same as a build that cannot say.
    pub(crate) fn handover(wrapped: Option<&Run>) -> serde_json::Value {
        let Some(run) = wrapped else {
            return serde_json::json!({
                "story": serde_json::Value::Null,
                "note": "no run of this identity has been wrapped up, so nobody has left you a \
                         closing story. That is an empty board rather than a story jojobot could \
                         not read.",
            });
        };
        serde_json::json!({
            // **The entry the wrap closed the run with**, because wrapping folds
            // the still-open focus into the chronology as one final beat and that
            // entry IS the story. A run reopened for one last change takes entries
            // after it, so the newest entry is not the story. A run from before the
            // closing mark has no marked entry, but a wrap of it recorded the run's
            // focus on its closing entry, and that entry is its story; with no focus
            // to record, nothing marks it and its last entry is the story.
            "story": run
                .closing_entry()
                .or_else(|| run.entries.last())
                .map(|e| e.text.clone()),
            "working_on": run.focus,
            "session": run.card.0,
            "wrapped_at": run.wrapped_at().to_string(),
            "note": "the last run of this identity that was wrapped up. It is here to READ: a \
                     wrapped run is read-only unless you hold its wrap_code, and it cannot be \
                     resumed as a running session. Read it, then start your own.",
        })
    }

    /// **The frame this boot decided staleness in**, said where a caller meets
    /// the decision.
    ///
    /// 🚨 **A caller that does not know the frame is its to state never will.**
    /// It is handed a list of its own runs, cannot tell which are over, and has
    /// nothing saying the list was decided on a clock — so a run acting out
    /// months in minutes reads every sitting it ever had as still working. The
    /// one place it can learn otherwise is the answer that is wrong, which is
    /// this one.
    ///
    /// A caller that stated a day is told which day and nothing more: it does
    /// not need to be sold an argument it already sent.
    ///
    /// ⛔️ **A server acting out a day gets a third answer, and the reason is
    /// the advice.** Every word of the note below stays true on such a server —
    /// no day was stated and the server's clock decided it — but the way out it
    /// names does not apply, because the clock the sweep used is already the
    /// day the caller is in. **Advice naming a way through that does not apply
    /// is the shape a reader treats as a fault**, and this is the sentence a
    /// run acting out a year meets sixteen times.
    pub(super) fn frame(
        today: Option<jiff::civil::Date>,
        stated: Option<jiff::civil::Date>,
    ) -> serde_json::Value {
        match (today, stated) {
            (Some(day), _) => serde_json::json!({ "day": day.to_string() }),
            (None, Some(day)) => serde_json::json!({
                "day": day.to_string(),
                "note": format!(
                    "this server is acting out {day}, so that is the day your runs were judged \
                     quiet against. Your run stated no day of its own and does not need to: \
                     send `today` only if the day YOU are in differs from the server's."
                ),
            }),
            (None, None) => serde_json::json!({
                "day": serde_json::Value::Null,
                "note": "no day was stated, so runs were judged quiet on this server's clock. \
                         If your run is not happening now — catching up on an earlier day, or \
                         acting out a stretch of time — send the day you are in as `today` and \
                         the decision is made in that frame instead.",
            }),
        }
    }

    /// **A run that has just begun.** With `record`, the agent that hosts it is on it already.
    pub(super) fn fresh_block(
        key: &str,
        run: &str,
        record: Option<(&Run, &EntityId)>,
    ) -> serde_json::Value {
        let note = match record {
            Some(_) => {
                "A fresh session. Its runtime agent is recorded on the run. `sid` is its key: send \
                 it on every call and tell it to nobody. `run` is its public name and opens nothing."
            }
            None => {
                "a fresh session. `sid` is its key: send it on every call and tell it to nobody. \
                 `run` is its name, which records may carry and which opens nothing. Only a note of \
                 the key is kept until the run writes — the record begins on your first journal \
                 entry or the first write you make."
            }
        };
        serde_json::json!({
            "available": true,
            "sid": key,
            "run": run,
            "resumed": false,
            "session": record.map(|(run, bot)| session_json(run, bot)),
            "note": note,
        })
    }

    /// **The run the caller is in already**, by its key or, for a caller that lost it, by its name.
    pub(super) fn running_block(
        key: Option<&str>,
        run: &str,
        compacted: bool,
    ) -> serde_json::Value {
        let note = match key {
            Some(_) => {
                "this is the session you are already running: the handle you sent still addresses \
                 it, so nothing was started, resumed or offered."
            }
            None => {
                "this is the one live run of the bot you named: it was reported compacted without a \
                 sid, so nothing was started, resumed or offered, and no key is handed back. Keep \
                 sending the sid you already hold, if you have it."
            }
        };
        let mut block = serde_json::json!({
            "available": true, "run": run, "resumed": false, "note": note,
        });
        if let Some(key) = key {
            block["sid"] = key.into();
        }
        if compacted {
            block["shown_and_taught"] = COMPACTION_TEACHING.into();
        }
        block
    }

    pub(super) fn choice_block(
        &self,
        choices: Vec<serde_json::Value>,
        offer_code: String,
    ) -> serde_json::Value {
        // **Bound as it has always been, to the newest run.** This
        // round moves what the DOOR hands back; the write path still
        // resolves an unaddressed write to the live session, and
        // binding to nothing here would make the next bare write fork a
        // second card beside the one being offered.
        serde_json::json!({
            "available": true,
            // **No handle until the choice is answered.** Its absence
            // is the question: there is more than one thing this boot
            // could mean, and jojobot is not picking.
            "sid": serde_json::Value::Null,
            "resumed": false,
            "session": serde_json::Value::Null,
            "choices": choices,
            // **The proof that the caller holds this answer.** Sent
            // back beside `resume`, once, it is what lets the answer
            // leave out what this boot shipped.
            "offer_code": offer_code,
            "how_to_proceed": format!(
                "This identity has work already in flight. Call start_here \
                 again with resume: the name of the run you are picking up, \
                 or resume: \"new\" for a fresh session, and send \
                 offer_code beside it to get an answer that carries only \
                 what is new. Without the code the answer is the full boot. \
                 Only a run that has been quiet for {} \
                 can be picked up by its name; a run still writing \
                 is continued with its own key. Nothing was closed; \
                 choosing new leaves the runs above running.",
                crate::windows::quiet(self.quiet_after),
            ),
        })
    }

    pub(super) fn resumed_block(
        session: &Run,
        bot: &EntityId,
        key: &str,
        name: &str,
        last_wrote: jiff::Timestamp,
    ) -> serde_json::Value {
        serde_json::json!({
            "available": true,
            "sid": key,
            "run": name,
            "resumed": true,
            "last_wrote": last_wrote.to_string(),
            "session": session_json(session, bot),
            "note": "you are resuming a session already in flight — its \
                     chronology is above. Read it before you start: somebody \
                     (you, before a disconnect) was part way through something. \
                     `sid` is the run's new key; the one it had is closed.",
            "shown_and_taught": "This run was taken over by its name, so what it was shown and \
                     taught before is forgotten: your answers from here teach and show as to a \
                     fresh session.",
        })
    }
}

/// **A wrapped run, reopened by its code**: what the wrap left, with the window as it stands.
pub(super) fn reopened_block(
    run: &Run,
    bot: &EntityId,
    key: &str,
    name: &str,
    window: &str,
) -> serde_json::Value {
    serde_json::json!({
        "available": true,
        "sid": key,
        "run": name,
        "resumed": true,
        "session": session_json(run, bot),
        "note": format!(
            "This run was wrapped and is reopened. {window} A second wrap adds a closing \
             entry beside the first unless its story is identical to a closing story already told. No \
             role was taken and no lease was renewed."
        ),
    })
}

/// What a claim of `role` came to, as its caller reads it.
pub(super) fn claim_block(
    role: &str,
    claim: &Claim,
    by_word: Option<&EntityId>,
) -> serde_json::Value {
    let refused = |how: WayForward, beside: serde_json::Value| {
        let mut said = beside;
        said["role"] = role.into();
        said["status"] = "refused".into();
        crate::answer::refuse("HandleDeclined", how, None, said)
    };
    match claim {
        Claim::Taken(displaced) => {
            let mut taken = serde_json::json!({ "role": role, "status": "taken" });
            if let Some(Displaced { run, was }) = displaced {
                taken["took_over_from"] = run.clone().into();
                taken["note"] = super::takeover_note::of(run, *was).into();
                if let Some(challenge) = by_word.filter(|_| *was == SessionState::Active) {
                    taken["abandoned_by"] = "the operator's word".into();
                    taken["challenge"] = challenge.as_str().into();
                }
            }
            taken
        }
        Claim::Held { holder, until } => {
            let renewed = (*until - jojobot_domain::session::LEASE_FRESHNESS).to_string();
            let until = until.to_string();
            let how = crate::memory::role_taken_way_forward(role, holder, &until, &renewed);
            refused(
                WayForward::retry(how),
                serde_json::json!({ "holder": holder, "until": until }),
            )
        }
        Claim::Owned(owner) => refused(
            crate::memory::role_owned_way_forward(role, owner.as_str()).into(),
            serde_json::json!({ "owner": owner.as_str() }),
        ),
        Claim::Archived(may) => {
            let may: Vec<String> = may.iter().map(ToString::to_string).collect();
            let object = format!("role:{role}");
            let how = crate::memory::role_archived_way_forward(role, &object, &may);
            refused(how.into(), serde_json::json!({}))
        }
        Claim::Failed(_) if crate::memory::names_no_role_handle(role) => refused(
            crate::memory::role_name_way_forward(role).into(),
            serde_json::json!({}),
        ),
        Claim::Failed(error) => {
            tracing::warn!(%error, role, "a role claim could not be decided");
            serde_json::json!({
                "role": role,
                "status": "unavailable",
                "note": "the claim could not be decided. Nothing is held.",
                "how_to_proceed": format!(
                    "Nothing is held. Call start_here again with the same claim for '{role}' in a \
                     moment. If it still comes back unavailable, the store cannot decide the claim \
                     now: carry on without holding '{role}', and tell the operator, because the \
                     store needs a person."
                ),
                FixBy::KEY: FixBy::Retry.as_token(),
            })
        }
    }
}

/// The session block of a start the store could not decide, and the role that start claims: the
/// run and its role are one save, so the same call asks for both again.
fn unreachable() -> serde_json::Value {
    serde_json::json!({ "available": false, "note": BOARD_UNREACHABLE })
}

impl Jojobot {
    /// **Why no run was started, in words its caller can act on.** A store that could not decide
    /// answers a block that says so, and the rest of the boot is served beside it.
    pub(super) async fn start_refused(
        &self,
        asked: &Start,
        resume: Option<&str>,
        refused: Refused,
    ) -> Result<serde_json::Value, Answer> {
        use jojobot_domain::challenge::{MAX_WRONG, Redemption, WINDOW};
        let (bot, hours) = (&asked.bot, crate::windows::fill(crate::windows::WRAP));
        let started = |why: String| {
            Err(handle_declined(
                "",
                format!("No session was started. {why}"),
            ))
        };
        let code = |why: String| {
            Err(handle_declined(
                resume.unwrap_or_default(),
                format!(
                    "{why} Nothing was reopened and nothing was written. To start a fresh run, \
                     call start_here with bot set to {bot} and no resume."
                ),
            ))
        };
        let anew = "To go on, ask for a new code with start_here and ask_for_code.";
        let word = |handle: &EntityId, why: String| Err(handle_declined(handle.as_str(), why));
        let admission = |session: serde_json::Value| {
            Err(Answer::from_selected(
                serde_json::json!({ "session": session }),
            ))
        };
        match refused {
            Refused::Run(SessionError::Unreadable { what }) => {
                tracing::warn!(%bot, what, "a run of the bot could not be read to list its runs");
                Err(crate::answer::refuse(
                    "BoardUnread",
                    WayForward::person(crate::boundary::damaged(
                        "start_here",
                        &format!("a run of {bot}: {what}"),
                    )),
                    Some(serde_json::json!(bot.as_str())),
                    serde_json::json!({}),
                ))
            }
            // Another write landed first, or a run could not be told that it lost its context: the
            // same call sent again is decided anew.
            Refused::Memory(MemoryError::Conflict) | Refused::Run(SessionError::Conflict) => {
                Err(unanswered())
            }
            Refused::Memory(MemoryError::Store(_) | MemoryError::Indeterminate)
            | Refused::Run(SessionError::Store(_) | SessionError::Indeterminate) => {
                tracing::warn!(error = %refused, %bot, "a start could not be decided or saved");
                // A fresh run waits, and the rest of the boot serves; what a caller asked about a
                // run it had is asked again.
                match (asked.compacted, &asked.ask) {
                    (false, Ask::Look | Ask::New { .. }) => {
                        let mut block = unreachable();
                        // The caller is told that it holds no role it asked for.
                        if let Some(role) = self.role_a_start_asked(asked) {
                            block["claim"] = claim_block(&role, &Claim::Failed(refused), None);
                        }
                        Ok(block)
                    }
                    _ => Err(unanswered()),
                }
            }
            Refused::Memory(damage @ MemoryError::StoredDamage { .. }) => {
                let told = format!("No session was started, and nothing was changed: {damage}.");
                Err(handle_declined("", WayForward::person(told)))
            }
            Refused::Memory(error) => Err(crate::memory::memory_declined("start_here", error)
                .unwrap_or_else(|_| unanswered())),
            Refused::Run(error) => {
                Err(crate::session::session_declined(error, "").unwrap_or_else(|_| unanswered()))
            }
            Refused::NoName => started(format!(
                "That is not a run name jojobot mints, and a name is not a key either. jojobot \
                 will not correct one, because correcting it means guessing which session you \
                 meant. {AGAIN}"
            )),
            Refused::NoRun => started(format!(
                "No run goes by that name: this jojobot is not holding one, and a run that never \
                 wrote has nothing to be recovered from. The work itself is untouched and still \
                 readable. {AGAIN}"
            )),
            Refused::AnotherBots => started(format!(
                "That run is not yours — a session is bound to its identity at boot and never \
                 switches. Call start_here as '{bot}' with no resume to see what is."
            )),
            Refused::Unwritten(run) => started(format!(
                "Run {run} has not written anything, so there is nothing to pick up and nothing \
                 says it went quiet. It is continued only with its own key. {AGAIN}"
            )),
            Refused::StillWriting {
                run,
                wrote,
                free_at,
            } => started(format!(
                "Run {run} wrote at {wrote}, so it is still its own: only its key continues it. A \
                 run quiet for {} can be picked up by its name, which for this one is from \
                 {free_at}.",
                crate::windows::quiet(self.quiet_after),
            )),
            Refused::Wrapped(run) => started(format!(
                "Run {run} is wrapped — its story has been told, so this end is the last word, \
                 except through the wrap_code its wrap handed back: pass that code as resume within \
                 {hours} hours of the wrap, and the run is a normal session again. Its chronology is \
                 the account of what happened. {AGAIN}"
            )),
            Refused::NoFreeName => started(
                "jojobot could not mint a free session handle, which means it is holding a great \
                 many of them. Nothing is wrong with your call and nothing was written."
                    .to_string(),
            ),
            Refused::WrapCodeUnknown => code(
                "That code is spent or unknown: its run was wrapped a second time, or a newer run \
                 of this bot started, or it was never handed out."
                    .to_string(),
            ),
            Refused::WrapCodeOutrun => code(
                "A newer run of this bot has started, which ends the window for the run that \
                 wrapped."
                    .to_string(),
            ),
            Refused::WrapCodeLate { at, zone } => {
                let closed = self.window_end_in_words(zone.as_deref(), at).await;
                code(format!(
                    "The window for that run closed at {closed}: a wrap code reopens a run for \
                     {hours} hours after the wrap."
                ))
            }
            Refused::NoChallenge(handle) => word(
                &handle,
                format!("'{handle}' is no challenge jojobot holds. {anew}"),
            ),
            Refused::AnotherBotsChallenge(handle, held) => word(
                &handle,
                format!(
                    "That challenge is for {held}, not for {bot}. A code boots only the bot it was \
                     asked for."
                ),
            ),
            Refused::ChallengeOver(handle, over) => {
                let why = match over {
                    Redemption::Spent => {
                        "That code was already used, and a code works once.".into()
                    }
                    Redemption::Replaced => {
                        format!("A newer request for {bot} replaced this challenge.")
                    }
                    Redemption::Expired => {
                        let minutes = WINDOW.as_secs() / 60;
                        format!("That code expired: it is good for {minutes} minutes.")
                    }
                    _ => "Too many wrong codes voided this challenge.".to_string(),
                };
                word(&handle, format!("{why} {anew}"))
            }
            Refused::WrongCode {
                challenge,
                tries,
                void,
            } => {
                let how: WayForward = match void {
                    true => format!(
                        "That code is not right, and {MAX_WRONG} wrong codes void the challenge. \
                         {anew}"
                    ),
                    false => format!(
                        "That code is not right. Check it against the operator's message. {} more \
                         wrong codes void the challenge, and then you must ask for a new code.",
                        MAX_WRONG - tries
                    ),
                }
                .into();
                let state = if void {
                    ChallengeState::Void
                } else {
                    ChallengeState::Issued
                };
                Err(crate::answer::refuse(
                    "VerifyCode",
                    how,
                    Some(serde_json::json!(challenge.as_str())),
                    serde_json::json!({
                        "wrote": true,
                        "recorded": { "wrong_tries": tries, "challenge_state": state.as_token() },
                    }),
                ))
            }
            Refused::AnotherAgent(request) => admission(serde_json::json!({
                "available": false, "request": request, "wrote": false,
                "error": "The boot agent does not match the request's runtime_ref.",
            })),
            Refused::AgentFinished(run, at) => {
                Err(crate::caller::finished_session_declined(&run, at))
            }
            Refused::NeedsAgent(role) => {
                let how = crate::memory::role_needs_agent_way_forward(&role);
                let said = serde_json::json!({ "role": role, "status": "refused" });
                let claim: serde_json::Value =
                    crate::answer::refuse("HandleDeclined", how, None, said);
                admission(serde_json::json!({ "available": false, "claim": claim }))
            }
            Refused::WhichRun(live) if live.is_empty() => Err(misused(format!(
                "{bot} has no live run to report for, and no `sid` was sent. Boot with start_here \
                 to begin a run, or send the `sid` of the run that was compacted."
            ))),
            Refused::WhichRun(live) => Err(misused(format!(
                "{bot} has {} live runs ({}), so a report with no `sid` could be about any of them \
                 and nothing was forgotten. Send the `sid` of the run that was compacted.",
                live.len(),
                live.join(", ")
            ))),
        }
    }
}

/// The refusal of a call the store gave no answer about.
fn unanswered() -> Answer {
    handle_declined(
        "",
        WayForward::memory_store_failure(
            "No session was started, and nothing was changed: the store could not answer. Send the \
             same call again in a moment.",
        ),
    )
}

const BOARD_UNREACHABLE: &str = "the session world is not reachable right now, so jojobot cannot say \
                     whether you have a session in flight, and has not started one. Send the \
                     same boot again in a moment. Everything else here is unaffected.";
