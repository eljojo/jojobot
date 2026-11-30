//! **Starting or resuming this bot's session** — the half of a boot that reads
//! the board and decides what to hand back.
//!
//! Booting an identity IS starting its session; there is no separate verb. The
//! sweep itself is domain policy and lives in `jojobot_domain::session`. What
//! is here is the decision on top of it: a handle at once when nothing
//! survives, or the choice and no handle when something does.

use super::*;

impl Jojobot {
    /// Start or resume this bot's session, and hand back the handle for it.
    ///
    /// **Booting an identity IS starting its session** — there is no separate
    /// verb, because there is no moment between "I am gamma" and "gamma is
    /// working" for one to sit in. The sweep runs first either way: any `active`
    /// session of THIS bot whose last beat is older than [`ABANDONED_AFTER`] is
    /// closed as `abandoned` — lazily, at boot, because there is no background
    /// runtime until M8 and a session left open forever would make "resume where
    /// you left off" resume something from last month.
    ///
    /// **Then the boot has two branches, and which one you get is not a
    /// preference.**
    ///
    /// * **Nothing survives the sweep** → the handle comes back immediately.
    ///   There is nothing to decide, and making the caller ask twice for an
    ///   address would invent the moment this verb exists to deny.
    /// * **Something does** → the CHOICE comes back and no handle: every
    ///   resumable run, each named by what it was working on, because that is
    ///   the only thing that tells two runs of one identity apart. The handle
    ///   arrives when the caller answers — `resume` with one of them, or `new`.
    ///   Never attach silently: that decides for the caller, and worse, for a
    ///   caller who deliberately left the run open for somebody else.
    ///
    /// Either way the **card stays lazy**: no card until the first write, so a
    /// boot that never works leaves no trace — which is what keeps "creation is
    /// an intentional act" true for a verb whose whole job is to start
    /// something. And **nothing here auto-wraps**: choosing `new` beside a
    /// running session leaves that session running.
    ///
    /// `Err` is a handle that addresses nothing — see [`handle_declined`].
    /// A session store that is down degrades exactly as the mailbox world does:
    /// the boot still lands, and the block says jojobot does not know rather
    /// than guessing.
    // TEMPORARY(9.3.6) `q-936-answer-path` off the composer, start_here.
    pub(crate) async fn attach(
        &self,
        bot: &EntityId,
        resume: Option<&str>,
        // **What this boot is an answer to.** Only the answer to a live offer
        // leaves out the handover story the offering call shipped.
        answering: Answering,
        // **The zone this run resolves days in**, already validated by the
        // door: an unresolvable name never reaches here. `None` is a boot that
        // supplied none, and on a RESUME that means keep what the run carries
        // rather than reframing it — a caller that said nothing has not asked
        // for the fallback, and silently moving a running session's frame is
        // the one thing this must not do.
        timezone: Option<&str>,
        today: Option<jiff::civil::Date>,
        // **The moment an offer made by this call is cut off at**, taken by the
        // door before the rules were read.
        offered_at: jiff::Timestamp,
    ) -> Result<serde_json::Value, CallToolResult> {
        // **A boot is a read-the-board → decide → write-the-registry span like
        // the write verbs, so it takes the same gate, on the same key.** Its
        // board read is full of awaits — sweeping a stale card is one — and a
        // first write running inside them commits a card the boot then sees
        // with no handle against it yet, which is a second handle minted for a
        // run that already has one. See [`Jojobot::gate_key`] for why the key
        // is the identity: it is the only name a boot and a write share.
        //
        // Taken here rather than inside `sweep_and_find`, which runs under it —
        // the mutex is not reentrant.
        let gate = self.registry.gate(bot.as_str());
        let _serialized = gate.lock().await;
        // **A wrap code is its own route and runs BEFORE the sweep.** It
        // reopens one wrapped run for one last change, so it abandons no other
        // run of the bot and mints no handle: the sweep is for a boot that
        // starts or resumes a live run.
        if let Some(answer) = resume
            && jojobot_domain::session::is_wrap_code(answer)
        {
            return self.resume_by_wrap_code(bot, answer).await;
        }
        // The clock is read HERE and handed down: the sweep is domain policy
        // and the domain is clock-free, so the instant it decides against is
        // stamped at the edge exactly as a capture's date is.
        // **The SERVER's now, which is not always the real one.** A server
        // acting out a day decides against that day, so this comparison and
        // the moments the runs it is judging were stamped with are on one
        // clock. The day itself arrives from the door.
        let swept_at = self.clock().now();
        let Board {
            live,
            offerable,
            handover,
            swept,
            unswept,
            windows_open,
        } = match sweep_and_find(self.sessions.as_ref(), bot, swept_at, today).await {
            Ok(found) => found,
            // **No handle is minted.** One handed out here would address
            // either a fresh session or one already running, and jojobot
            // cannot say which — so it hands out none and says so. A run the
            // store cannot read is told apart: it is a person's to repair.
            Err(e) => {
                return crate::session::window::board_unread(
                    &e,
                    bot,
                    boot_block::BOARD_UNREACHABLE,
                );
            }
        };
        // **An abandoned run holds no lease**, so each run the sweep closed
        // gives up the roles it held.
        for closed in &swept {
            let run = match self.sessions.read_session(&SessionId(closed.clone())).await {
                Ok(run) => run,
                Err(e) => {
                    tracing::warn!(error = %e, session = %closed, "a swept run could not be read to release its roles");
                    continue;
                }
            };
            if let Some(sid) = &run.sid {
                self.release_role_claims(bot, sid.as_str()).await;
            }
        }
        // **The domain named them; the log is this layer's.** A stale session
        // the store refused to close is left active for the next boot, and the
        // boot itself carries on — but it must not go quiet, because nothing
        // else on the surface will ever mention it.
        for (session, e) in &unswept {
            tracing::warn!(
                error = %e, %session,
                "a stale session could not be swept — left active for the next boot"
            );
        }

        let mut block = match resume {
            // ── the caller answered the offer ───────────────────────────────
            Some(answer) if answer.eq_ignore_ascii_case(sid::NEW) => {
                // The charter this run holds is the one the offering call shipped,
                // when the answer carries that offer's code.
                let told = match answering {
                    Answering::Offer(offered_at) => Some(offered_at),
                    _ => None,
                };
                let run = self.mint_or_say_why(bot, told)?;
                self.end_windows(&windows_open).await;
                self.registry
                    .set_zone(&run.name, timezone.map(str::to_string));
                self.registry.set_day(&run.name, today);
                self.note_minted(&run.name).await;
                // Bound to the identity with no session: the first write is
                // what begins the card, exactly as a first boot's is. **The run
                // that was offered is left running**: a new session closes
                // another run only by claiming the role that run holds.
                self.fresh_block(run)
            }
            Some(answer) => {
                let (handle, session, stopped) = self
                    .resumable(bot, answer, &live, offerable.as_ref())
                    .await?;
                // **The resume hands the run a new key**, written to its card
                // before the call returns: the sitting that held the old one is
                // refused from here on, and nobody else's key moves.
                // **Every voucher the run holds is void first**, and a failure to
                // void any of them refuses the resume: the old grants must not
                // outlive the sitting that held them.
                // **When the run last wrote, said to the one who took it over**,
                // read before anything below touches the card.
                let last_wrote = session.as_ref().map(|session| session.last_beat());
                if let Err(failure) = self.void_vouchers_held_by(handle.as_str(), bot).await {
                    tracing::warn!(
                        step = failure.step, voided = failure.voided, run = %handle,
                        "a resume could not void the run's vouchers"
                    );
                    return Err(boot_block::vouchers_not_voided(&handle));
                }
                // **A pick-up by name is a different agent holding an old run**,
                // so what jojobot taught the run and showed the run was true of
                // the agent that is gone. The teaching is forgotten before the
                // key moves, and a failure to forget it refuses the pick-up for
                // the same reason a voucher that cannot be voided does: the old
                // sitting's state must not outlive it. The shown-ledger lives in
                // this process and cannot fail, so it is cleared once the key is
                // new. A wrap code and a call with the live key take another
                // route and forget nothing.
                if let Err(e) = self.teachings.forget(&handle).await {
                    tracing::warn!(error = %e, run = %handle, "a resume could not forget what the run was taught");
                    return Err(boot_block::teachings_not_forgotten(&handle));
                }
                let key = self.rekey(&handle, sid::RetiredBy::Resumed).await?;
                self.registry.forget_shown(handle.as_str());
                // **The reopen is the last step that can refuse**, so every
                // refusal before it leaves a stopped run stopped.
                let session = match session {
                    Some(stopped_run) if stopped => {
                        Some(self.reopen_for_resume(&handle, &stopped_run.id).await?)
                    }
                    other => other,
                };
                // **A resume that names a zone moves the run into it**, card
                // included, because a run outlives a device hop and the zone it
                // began in is not always the zone it is being worked in. A
                // resume that names none keeps what the run had: see `attach`.
                //
                // **Independent of the day, on purpose.** These used to be one
                // `if let Some(zone) = timezone` block, which meant a resume
                // naming `today` alone never reached `set_day` at all, and one
                // naming `timezone` alone called `set_day(&handle, None)` —
                // clearing a day this call never asked to touch. Two callers
                // asking two different questions must not answer each other's.
                if let Some(zone) = timezone {
                    self.registry.set_zone(&handle, Some(zone.to_string()));
                    if let Some(session) = &session
                        && let Err(e) = self.sessions.set_timezone(&session.id, Some(zone)).await
                    {
                        tracing::warn!(
                            error = %e, session = %session.id,
                            "the resumed session's timezone could not be written — this run \
                             answers in the zone it was given, and a restart would read the old \
                             one back"
                        );
                    }
                }
                if let Some(day) = today {
                    self.registry.set_day(&handle, Some(day));
                    if let Some(session) = &session
                        && let Err(e) = self.sessions.set_stated_day(&session.id, Some(day)).await
                    {
                        tracing::warn!(
                            error = %e, session = %session.id,
                            "the resumed session's stated day could not be written — this run \
                             answers in the day it was given, and a restart would read the \
                             original one back"
                        );
                    }
                }
                let mut block = match session {
                    Some(session) => {
                        let mut block = Self::resumed_block(&session, &key, &handle, last_wrote);
                        // **Only when THIS call named no day of its own.** A
                        // caller stating its own day is answered in that
                        // frame already and has nothing to be told.
                        if today.is_none() {
                            // **Read from the registry, the same place a write
                            // reads `caller.day` from — never the session
                            // row's own `started_on`,** which is set once at
                            // creation and never moved by a resume that
                            // changes the day. Reading the row would let this
                            // note name a day no write will actually use.
                            let live_day = self
                                .registry
                                .lookup_name(handle.as_str())
                                .and_then(|h| h.day);
                            crate::answer::note_resumed_day(&mut block, live_day);
                        }
                        block
                    }
                    // A run that never wrote: theirs, still good, and still
                    // nothing behind it.
                    None => self.fresh_block(sid::Minted { name: handle, key }),
                };
                boot_block::mark_pickup(&mut block);
                block
            }
            // ── a first boot: the two branches ──────────────────────────────
            None if live.is_empty() && offerable.is_none() => {
                // This boot ships the charter, so the run holds it from now.
                let run = self.mint_or_say_why(bot, Some(self.clock().now()))?;
                self.end_windows(&windows_open).await;
                self.registry
                    .set_zone(&run.name, timezone.map(str::to_string));
                self.registry.set_day(&run.name, today);
                self.note_minted(&run.name).await;
                self.fresh_block(run)
            }
            None => {
                // Every live run, then the one stop worth bringing up. The
                // abandoned one comes last because it is the weaker claim on
                // the caller's attention, not because it is worse.
                let choices: Vec<serde_json::Value> = live
                    .iter()
                    .chain(offerable.iter())
                    .map(super::in_flight::choice_json)
                    .collect();
                self.choice_block(choices, self.registry.mint_offer(bot, offered_at))
            }
        };
        // **The frame is said only to a run that may be in another one.** A
        // boot on the real clock that sent its own zone and swept nothing has
        // judged every run in the frame it is itself in, so there is nothing to
        // tell it. A stated day, a swept run, a server acting out a day and a
        // zone the caller did not send (the instance's decided the day) each
        // keep the answer.
        let frame_is_news = today.is_some()
            || self.clock().stated().is_some()
            || !swept.is_empty()
            || timezone.is_none();
        if let Some(obj) = block.as_object_mut() {
            obj.insert("swept".into(), swept.into());
            // 🚨 **A sweep that closed nothing is not a sweep that could not
            // run.** Both leave `swept` empty, and only one of them means a
            // stale run is still standing. Said only in the log, the surface
            // reads the same for both and the caller meets that run again on
            // every boot with nothing saying why.
            obj.insert(
                "unswept".into(),
                unswept
                    .iter()
                    .map(|(session, _)| session.to_string())
                    .collect::<Vec<_>>()
                    .into(),
            );
            if frame_is_news {
                obj.insert("swept_in".into(), Self::frame(today, self.clock().stated()));
            }
            // **On every branch but the answer to the offer**, because the
            // sitting that most needs a handover is the one with nothing to
            // resume. The answer to the offer is the other one: the offering
            // call shipped the story, and `left_out` names it.
            if !answering.is_offer() {
                obj.insert("handover".into(), Self::handover(handover.as_ref()));
            }
        }
        Ok(block)
    }

    /// **End every wrap window this bot has open, because a newer run of it is
    /// starting.** A window is for one last change to the run that wrapped, and
    /// a run that starts after it is the work that came next. Best-effort: a
    /// store that cannot clear one leaves it for the use of its code, which
    /// checks for a newer run itself.
    ///
    /// **This one reads the bot's runs.** A caller that already holds them, as
    /// a boot does after its sweep, ends the windows through
    /// [`end_windows`](Self::end_windows) instead and reads nothing.
    pub(crate) async fn end_wrap_windows(&self, bot: &EntityId) {
        let runs = match self.sessions.sessions_of(bot).await {
            Ok(runs) => runs,
            Err(e) => {
                tracing::warn!(error = %e, %bot, "could not read the runs to end their windows");
                return;
            }
        };
        self.end_windows(&jojobot_domain::session::windows_open(&runs))
            .await;
    }

    /// Clear the wrap window of each run named, with no read of the store.
    pub(crate) async fn end_windows(&self, open: &[SessionId]) {
        for run in open {
            if let Err(e) = self.sessions.set_wrap_window(run, None).await {
                tracing::warn!(error = %e, %run, "a wrap window could not be ended");
            }
        }
    }

    /// **Answer a `resume` that is a wrap code.**
    ///
    /// The code names one wrapped run of this bot whose window is still there.
    /// Using it opens the window and hands back that run's own sid, with the
    /// run still `wrapped`. It starts no run, abandons no run, takes no role
    /// and renews no lease. A code with no window behind it, or one whose run
    /// a newer run has since followed, is refused with the way to a fresh run.
    // TEMPORARY(9.3.6) `q-936-answer-path` off the composer, start_here.
    async fn resume_by_wrap_code(
        &self,
        bot: &EntityId,
        code: &str,
    ) -> Result<serde_json::Value, CallToolResult> {
        let runs = match self.sessions.sessions_of(bot).await {
            Ok(runs) => runs,
            Err(e) => {
                let note = boot_block::WRAP_BOARD_UNREACHABLE;
                return crate::session::window::board_unread(&e, bot, note);
            }
        };
        // **A code is spent on its first use.** Only a window that is still
        // OFFERED answers to one: using the code opens the window, and a code
        // whose window is open is the spent one.
        let Some(wrapped) = runs.iter().find(|run| {
            run.state == SessionState::Wrapped
                && run
                    .wrap_window
                    .as_ref()
                    .is_some_and(|window| !window.is_open() && window.answers_to(code))
        }) else {
            return Err(boot_block::unknown_wrap_code(bot, code));
        };
        // **A newer run ends the window even when nothing cleared it.** The
        // clear is best-effort, so the use of the code decides for itself.
        if runs
            .iter()
            .any(|run| run.id != wrapped.id && run.started_at > wrapped.started_at)
        {
            self.end_windows(&jojobot_domain::session::windows_open(&runs))
                .await;
            return Err(boot_block::newer_run(bot, code));
        }
        // **The clock ends the window too.** A code used after the window closed
        // is refused in words that say when it closed.
        if let Some(ends) = wrapped
            .window_ends_at()
            .filter(|_| wrapped.window_lapsed_at(self.clock().now()))
        {
            let closed = self
                .window_end_in_words(wrapped.timezone.as_deref(), ends)
                .await;
            return Err(boot_block::expired_wrap_code(bot, code, &closed));
        }
        // **The key is issued before the code is spent.** The run is taken into
        // the registry first, because a run it does not hold has no entry to
        // set a key on, and a key that opens nothing is worse than a refusal.
        // The key is written to the card before the call returns, so a store
        // that refuses it leaves the window offered and the code still good.
        self.registry.adopt(wrapped);
        let name = wrapped
            .sid
            .clone()
            .unwrap_or_else(|| sid::Sid(wrapped.id.as_str().to_string()));
        let key = self.rekey(&name, sid::RetiredBy::Wrapped).await?;
        let opened = match self
            .sessions
            .set_wrap_window(
                &wrapped.id,
                Some(jojobot_domain::session::WrapWindow::Open(
                    jojobot_domain::session::hash_wrap_code(code),
                )),
            )
            .await
        {
            Ok(opened) => opened,
            Err(e) => {
                tracing::warn!(error = %e, run = %wrapped.id, "a wrap window could not be opened");
                // The window did not open, so the key just issued is taken away
                // again: the run is as the refusal says it is.
                self.registry.set_key(&name, sid::KeyState::Void, None);
                let trail = self
                    .registry
                    .lookup_name(name.as_str())
                    .map(|held| held.trail())
                    .unwrap_or_default();
                if let Err(e) = self
                    .sessions
                    .set_key_hash(&wrapped.id, jojobot_domain::session::KEY_VOID, &trail)
                    .await
                {
                    tracing::warn!(error = %e, run = %wrapped.id, "a key issued for a window that did not open could not be taken away");
                }
                return Err(boot_block::window_not_opened(bot, code));
            }
        };
        let window = match opened.window_ends_at() {
            Some(ends) => self.window_sentence(&opened, ends).await,
            None => String::new(),
        };
        Ok(boot_block::reopened_block(&opened, &key, &name, &window))
    }

    /// **Keep the key this boot handed out**, for a run that has no card until
    /// its first write. Without a note a restart between the boot and the first
    /// write leaves the caller holding a key that opens nothing. A store that
    /// refuses the note is logged and the boot goes on: the run works until the
    /// next restart, as every run did before the note existed.
    async fn note_minted(&self, name: &sid::Sid) {
        let Some(held) = self.registry.lookup_name(name.as_str()) else {
            return;
        };
        let sid::KeyState::Held(key_hash) = held.key else {
            return;
        };
        let run = jojobot_domain::session::MintedRun {
            name: held.name,
            key_hash,
            bot: held.bot,
            zone: held.zone,
            day: held.day,
            minted_at: self.clock().now(),
        };
        if let Err(e) = self.sessions.note_minted(&run).await {
            tracing::warn!(error = %e, run = %name, "a minted run's key could not be kept");
        }
    }

    /// Read an answer to the offer: the run it names, and the live session it
    /// addresses if it addresses one.
    ///
    /// **A name is not a way in; it is a way to ask.** The answer succeeds only
    /// for a run of this identity that has been quiet for a full lease by the
    /// server's clock, because a run still writing belongs to whoever holds its
    /// key. Every other case is refused in its own words, and none is repaired
    /// into a nearby name, which would be jojobot guessing which session
    /// somebody meant. **Nothing the caller sent is repeated in a refusal**:
    /// the run is named by what the registry holds.
    // TEMPORARY(9.3.6) `q-936-answer-path` off the composer, start_here.
    pub(crate) async fn resumable(
        &self,
        bot: &EntityId,
        answer: &str,
        live: &[Session],
        offerable: Option<&Session>,
    ) -> Result<(sid::Sid, Option<Session>, bool), CallToolResult> {
        // **A card on this bot's own board is a run the registry may not have
        // met**: it was begun by another writer, or since the last rebuild. Its
        // name is public, so it is taken in by the name it goes by.
        for session in live.iter().chain(offerable) {
            if session
                .sid
                .as_ref()
                .map_or(session.id.as_str(), |n| n.as_str())
                == answer
                && session.bot == *bot
            {
                self.registry.adopt(session);
            }
        }
        if !sid::is_readable(answer) {
            return Err(boot_block::invalid_run_name());
        }
        let Some(held) = self.registry.lookup_name(answer) else {
            return Err(boot_block::unknown_run());
        };
        if held.bot != *bot {
            // Refused without naming whose it is, and without offering a way
            // to switch: disclosing the other identity would prime
            // identity-switching as something an agent might do. A run that is
            // not yours is simply not yours; the way forward is your own
            // session.
            return Err(boot_block::foreign_run(bot));
        }
        let name = held.name.clone();
        let Some(card) = held.card else {
            // Minted, never written under: nothing records it and nothing says
            // it went quiet, so a name cannot take it.
            return Err(boot_block::unwritten_run(&name));
        };
        let existing = match live.iter().find(|s| s.id == card) {
            Some(session) => session.clone(),
            None => match self.sessions.read_session(&card).await {
                Ok(session) => session,
                Err(SessionError::UnknownSession { .. }) => {
                    return Err(boot_block::missing_run(&name));
                }
                Err(e) => {
                    tracing::warn!(error = %e, session = %card, "a session could not be read");
                    return Err(boot_block::store_refused());
                }
            },
        };
        // **Quiet is the server's own reading.** The caller's `today` plays no
        // part: a run acting out another day would otherwise age a live run into
        // being takeable.
        if let super::in_flight::Pickup::From { wrote, free_at } = super::in_flight::pickup_of(
            &existing,
            held.taken_at,
            self.clock().now(),
            self.quiet_after,
        ) {
            return Err(boot_block::recent_run(
                &name,
                wrote,
                free_at,
                self.quiet_after,
            ));
        }
        if let Some(session) = live.iter().find(|s| s.id == card) {
            return Ok((name, Some(session.clone()), false));
        }
        // **Not among the live runs, so it stopped — and stopping is not the
        // end.** Reopening is what makes "resume last session" always work, and
        // it is bounded by nothing but the state the run reached: the offer's
        // age window governs what jojobot VOLUNTEERS, never what a name
        // someone kept can still reach.
        //
        // **The one end that is the last word is refused here, before anything
        // is changed**: a run which told its story is over, and its chronology
        // stands as the record of what happened. The reopen itself comes last,
        // after the vouchers are void and the key is new, so a refusal before it
        // leaves the run as it was.
        if existing.state == SessionState::Wrapped {
            return Err(boot_block::wrapped_run(&name));
        }
        Ok((name, Some(existing), true))
    }

    /// **Reopen the stopped run a resume is taking back**, as the last step of
    /// the resume. By now the run's vouchers are void and its key is new, so a
    /// refusal here says what landed: the run is still stopped, and the same
    /// resume goes through once the store answers.
    // TEMPORARY(9.3.6) `q-936-answer-path` off the composer, start_here.
    async fn reopen_for_resume(
        &self,
        name: &sid::Sid,
        card: &SessionId,
    ) -> Result<Session, CallToolResult> {
        match self.sessions.reopen(card).await {
            Ok(session) => Ok(session),
            // The run was read as stopped a moment ago; a state that closed in
            // between is the last word.
            Err(SessionError::Closed { state, .. }) => Err(boot_block::closed_run(name, state)),
            Err(SessionError::UnknownSession { .. }) => Err(boot_block::missing_rekeyed_run(name)),
            // **Degrades the way the rest of a boot degrades**: the caller is
            // told plainly what landed, and the underlying fault goes to the
            // log where an operator reads it.
            Err(e) => {
                tracing::warn!(error = %e, session = %card, "a session could not be reopened");
                Err(boot_block::reopen_refused(name))
            }
        }
    }

    /// **Give a run a new key**, writing it to the card before it is returned.
    ///
    /// The old key stops opening the run at once and is remembered as retired
    /// with `by`, so the sitting that holds it is told why. If the card cannot
    /// be written nothing changes and the call is refused: a key the store does
    /// not hold would be brought back by the next restart.
    // TEMPORARY(9.3.6) `q-936-answer-path` off the composer, start_here.
    pub(crate) async fn rekey(
        &self,
        name: &sid::Sid,
        by: sid::RetiredBy,
    ) -> Result<String, CallToolResult> {
        // **Only a run the registry holds is given a key.** The registry is
        // where a key is looked up, so a key for a name it does not hold would
        // open nothing, and the caller would carry it as if it did.
        let Some(held) = self.registry.lookup_name(name.as_str()) else {
            return Err(boot_block::unknown_key_run());
        };
        let key = jojobot_domain::session::mint_key();
        let hash = jojobot_domain::session::hash_key(&key);
        let at = self.clock().now();
        // **The card gets the key and what it replaces in one write**: the
        // retired key and the pick-up mark are what a restart cannot rebuild.
        let trail = held.trail_after(Some((at, by)));
        if let Some(card) = &held.card
            && let Err(e) = self.sessions.set_key_hash(card, &hash, &trail).await
        {
            tracing::warn!(error = %e, session = %card, "a run's new key could not be written");
            return Err(boot_block::key_write_refused());
        }
        self.registry
            .set_key(name, sid::KeyState::Held(hash), Some((at, by)));
        Ok(key)
    }
}

#[cfg(test)]
include!("attach_tests.rs");
