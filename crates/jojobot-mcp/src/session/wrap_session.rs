//! `wrap_session` — End the session and tell its story.
//!
//! One verb, one file: its arguments, the description a caller reads,
//! and an entrypoint that chains the systems below it.

use super::*;

/// Arguments to `wrap_session`.
#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub struct WrapSessionArgs {
    /// The story of this session, for somebody with none of your context: what
    /// it was for, what happened, what is left. It becomes the final entry in
    /// this session's own chronology, and the next boot of this identity is
    /// handed it as the handover, so it is not private to the session.
    ///
    /// Write `@kind:slug` to link to something that already exists, e.g.
    /// `@person:milhouse`, or `@<collection>/<N>` for its numbered member.
    /// Missing numbers are kept as written and marked unresolved on read; links keep the
    /// name that does not move and serve today's handle, even after a rename. Text inside
    /// backticks or a fenced block is literal, kept as written and never becomes a link.
    pub(crate) story: String,
    /// Your session id — the session to wrap.
    pub(crate) sid: String,
}

/// End the session, telling its story into its own chronology.
#[tool_router(router = wrap_session_router, vis = "pub(crate)")]
impl Jojobot {
    #[tool(
        description = "End your session and tell its story. Two things happen \
                       together: the story is recorded in your chronology as its final \
                       entry, and the session moves to `wrapped` — terminal both ways: \
                       nothing appends to it or reopens it except through the \
                       wrap_code below, and a later journal, amend_journal or \
                       wrap_session on that id comes back blocked unless its wrap \
                       window is open. A retried \
                       wrap finishes the first one. The next boot of this identity is handed the story \
                       as the handover, so it is not private. A session that stops without \
                       wrapping is not lost: the next boot sweeps it to `abandoned` \
                       after a day (two stated days if it states them) and offers it back to resume for \
                       {{offer}}; its story was never told. \
                       Wrapping is also how you ROTATE a long run (wrap, then a NEW \
                       runtime agent boots fresh) and how work moves to another agent NOW: \
                       the wrap frees your role at once (a role still held is in the \
                       answer's `roles`, with `held_until` and the reason), and the \
                       next agent boots fresh and reads your story. A wrap ends every voucher your run holds, and \
                       so does picking a run up by name with start_here's resume; a \
                       session that needs one again asks for a code with start_here's \
                       ask_for_code. A resume note in `journal` is for a run \
                       that goes quiet; it is picked up by name once the lease has \
                       passed, and a key never travels. THE FIRST WRAP ALSO HANDS BACK \
                       A `wrap_code`: start_here with it as resume reopens the run for 2 \
                       hours as a normal session, any write and the closing story \
                       included, with no second wrap needed; a second wrap or a newer run \
                       ends it early. A second wrap's answer carries no `wrap_code`. THE ANSWER IS A RECEIPT: it omits the story; \
                       the chronology it hands back is the newest of the record, \
                       story included (`entry_count` is the whole length; `chronology_elided` \
                       and `entries_omitted` say how much is not here, and nothing was \
                       dropped). `closing_focus` holds the focus, unless the story repeats it. The receipt's `changed` lists changes, or is `nothing` or `not_read`. Pass your `sid`."
    )]
    // TEMPORARY(9.3.6) `q-936-answer-path` off the composer, wrap_session.
    pub(crate) async fn wrap_session(
        &self,
        Parameters(args): Parameters<WrapSessionArgs>,
    ) -> Result<CallToolResult, McpError> {
        let gate = self.registry.gate(&self.gate_key(Some(&args.sid)));
        let _serialized = gate.lock().await;
        let caller = match self.identified(Some(&args.sid)) {
            Ok(caller) => caller,
            Err(refused) => return Ok(refused),
        };
        if let Some(card) = caller.card.as_ref()
            && let Err(refused) = self.end_a_lapsed_window(card).await
        {
            return Ok(refused);
        }
        // A run that never wrote anything can still tell its story: the card is
        // created here, exactly as a first journal entry would create it, so
        // "I booted, did the work elsewhere, and I am done" is not a dead end.
        let record_is_new = caller.card.is_none();
        let session = self
            .session_for(&_serialized, &caller, None, Some(&args.story))
            .await?;

        // **A retry must not tell the story twice.** The order below is the
        // right one — the story reaches the session's own record before
        // anything else, so a failure anywhere after it leaves the story safe
        // and the session open — but the step most likely to fail transiently is
        // the LAST one, the close. After that failure the story is already in
        // both places and the only move left is to wrap again, which without
        // this would append it to both a second time. So each write is guarded
        // by whether its own half is already done, and a retry finishes what the
        // first attempt started rather than repeating it.
        let story = jojobot_domain::session::normalize_entry(&args.story);
        // **The run's own focus rides beside the story, as a FIELD, never
        // glued onto its front as text.** A session's focus is a machine
        // label — set as a side effect by several verbs, "posted to
        // mailboxes", "wrote charters for" — not prose a reader with no
        // context should meet as the opening line of the one entry written
        // for them. The story is the text exactly as written; what the run
        // was doing at the close rides on `closing_focus` instead.
        //
        // Read before the guard below, so the retry looks for the story alone
        // — which is now the whole of what a retry could have written twice.
        let before = self.sessions.read_session(&session).await.ok();
        let focus = match &before {
            Some(read) => jojobot_domain::session::normalize_entry(&read.focus),
            // Unreadable is not "no focus", but the append below fails in that
            // verb's own words; guessing an empty one here only risks losing a
            // line, never duplicating the story.
            None => String::new(),
        };
        // **A wrap on a run whose window is open is the SECOND wrap**: it adds
        // its closing entry beside the first and ends the window. It mints no
        // code, because the one the first wrap handed back is spent by it.
        // **So is its retry.** A second wrap that landed its story and could not
        // end the key leaves the run wrapped with the window already ended, which
        // reads like a first wrap that failed at the same step. The two differ
        // by how many entries a wrap closed the run with: a run that holds two
        // has been wrapped before, and its retry offers no new window.
        // **A second wrap with the same story adds no entry**, so the entries
        // cannot tell its retry from a first wrap's: the run's own record of
        // closes can ([`Jojobot::was_wrapped_twice`]).
        let second_wrap = match before.as_ref() {
            Some(read) if read.state == SessionState::Wrapped => {
                read.takes_writes()
                    || read.entries.iter().filter(|e| e.closing).count() >= 2
                    || self.was_wrapped_twice(&session).await
            }
            _ => false,
        };
        // **A focus DERIVED from this same story carries nothing new.** A
        // wrap that is the session's first write creates the card with a
        // focus made out of the story itself (`display_line`), so keeping it
        // as a field would say, in other words, exactly what the story
        // already says — and it would not compare equal on the nose, because
        // the derived form is flattened to one display line. Compared through
        // the same derivation, which is the only form the two can meet in.
        // Either way, `None` adds no field, rather than one that repeats the
        // entry it sits on.
        // **The story as the chronology will read it back**: the entry comes back
        // through the mention wrapper, which renders a handle that names nothing
        // as other words. A story is the same story told whichever way it is
        // spelled. A read that fails (kinds not loaded, a store error) falls back
        // to the story as sent, and the guard below then compares as it did
        // before this existed.
        let story_as_read = jojobot_domain::session::mention::as_read(&self.reads, &story)
            .await
            .unwrap_or_else(|_| story.clone());
        let closing_focus = if focus.is_empty() || display_line(&story) == focus {
            None
        } else {
            Some(focus)
        };
        // **Anywhere in the chronology, not just at its tail.** The retry is the
        // move left after a failed close, and the natural thing to write between
        // the two is a beat saying the wrap failed — which made the story no
        // longer the newest entry, and the retry told it again.
        // **Only a CLOSING entry counts as the story told.** A journal entry that
        // happens to carry the same words is not the wrap's one closing entry, so
        // matching it would leave the run with no closing entry and lose the
        // focus that rides on it.
        let already = match self.sessions.read_session(&session).await {
            Ok(read) => read
                .entries
                .iter()
                .rev()
                .find(|e| e.closing && !e.is_auto() && (e.text == story || e.text == story_as_read))
                .cloned(),
            // Not fatal: an unreadable session fails the append below, in that
            // verb's own words rather than this guard's.
            Err(_) => None,
        };
        let story_is_new = already.is_none();
        let entry = match already {
            Some(told) => told,
            None => match self
                .sessions
                .append(
                    &session,
                    NewEntry::manual(&story, self.clock().now(), caller.day).closing(closing_focus),
                )
                .await
            {
                Ok(entry) => entry,
                Err(e) => return session_declined(e, caller.sid.as_str()),
            },
        };

        // **A wrap ends every voucher its run holds, and fails closed.** Done
        // before the run closes: a listing, a read or a write that fails stops
        // the wrap with the step named, the run stays active, and a retry with
        // the same story finishes it without telling the story twice.
        let vouchers_voided = match self
            .void_vouchers_held_by(caller.sid.as_str(), &caller.bot)
            .await
        {
            Ok(voided) => voided,
            Err(failure) => {
                let mut body = serde_json::json!({
                    "status": "blocked", "refusal_code": "WrapSession",
                    "attempted": caller.sid.as_str(),
                    "wrote": true,
                    "recorded": {"story_entry": entry.id.as_str()},
                    "revocation": {
                        "failed": failure.step,
                        "voided_before_failing": failure.voided,
                    },
                });
                WayForward::retry(format!(
                    "The wrap was stopped: the {} of this run's vouchers failed, so it could not \
                     be shown that none is still held. The run is still active and your story is \
                     recorded. Call wrap_session again with the same story to finish.",
                    failure.step
                ))
                .write_into(&mut body);
                return Ok(CallToolResult::success(vec![ContentBlock::text(
                    body.to_string(),
                )]));
            }
        };
        // **A run the first attempt already closed is not closed again.** The
        // attempt that landed the close and then could not end the key left the
        // run wrapped with a live key; closing a wrapped run is refused, so the
        // retry would never reach the key without this.
        let already_closed = before
            .as_ref()
            .filter(|read| read.state == SessionState::Wrapped && !read.takes_writes());
        let wrapped = match already_closed {
            Some(closed) => closed.clone(),
            None => match self.sessions.close(&session, SessionState::Wrapped).await {
                Ok(wrapped) => wrapped,
                Err(e) => return session_declined(e, caller.sid.as_str()),
            },
        };
        // **A wrap takes the run's key away**, and the card is written before
        // the call returns: a restart must not bring a closed run's key back.
        // The wrap's story and close have landed, so a store that refuses this
        // write is reported as the refusal it is and a retry finishes it.
        let ended_at = self.clock().now();
        let trail = self
            .registry
            .lookup_name(caller.sid.as_str())
            .map(|held| held.trail_after(Some((ended_at, sid::RetiredBy::Wrapped))))
            .unwrap_or_default();
        if let Err(e) = self
            .sessions
            .set_key_hash(&session, jojobot_domain::session::KEY_VOID, &trail)
            .await
        {
            tracing::warn!(error = %e, %session, "a wrapped run's key could not be ended");
            let mut body = serde_json::json!({
                "status": "blocked", "refusal_code": "WrapSession",
                "attempted": caller.sid.as_str(),
                "wrote": true,
                "recorded": {"story_entry": entry.id.as_str(), "run_state": "wrapped"},
                "key_ended": false,
            });
            WayForward::retry(
                "The story is recorded and the run is wrapped, but the store refused to end \
                 the run's key, so the key still opens it. Call wrap_session again with the \
                 same story to end the key. The story is not told twice.",
            )
            .write_into(&mut body);
            return Ok(CallToolResult::success(vec![ContentBlock::text(
                body.to_string(),
            )]));
        }
        self.registry.set_key(
            &caller.sid,
            sid::KeyState::Void,
            Some((ended_at, sid::RetiredBy::Wrapped)),
        );
        // **A wrapped session releases every role it held.** After the close:
        // the wrap itself already landed, so a release that fails does not undo
        // it, and the answer says which roles are still held (rule 345).
        let released = self
            .release_role_claims(&caller.bot, caller.sid.as_str())
            .await;

        // **The handle outlives the run it named, and stops addressing it.** The
        // registry keeps the mapping — re-issuing a wrapped run's handle would
        // send somebody's next call into an archive — so nothing is removed
        // here. What changes is what the store will accept: `wrapped` is the
        // last word, and every later write on this handle comes back blocked in
        // those words.
        //
        // A bot continues after a wrap through a new runtime agent, which boots
        // fresh and reads the story. The wrapped agent cannot boot again.
        let mut receipt = serde_json::json!({
            "session": session_json(&wrapped),
            "entry": entry_receipt_json(&entry),
        });
        // **Only what this call did.** A retry that finds the story already
        // told adds no entry, and one that finds the run already closed moves
        // no state.
        let mut changed = if record_is_new {
            crate::changed::Changed::created(session.as_str())
        } else {
            crate::changed::Changed::default()
        };
        if story_is_new {
            changed = changed.and(crate::changed::Changed::value(
                session.as_str(),
                crate::changed::ENTRY,
                None,
                Some(entry.id.as_str()),
            ));
        }
        changed = changed.and(match &before {
            Some(read) => crate::changed::Changed::value(
                session.as_str(),
                crate::changed::STATE,
                Some(read.state.as_token()),
                Some(wrapped.state.as_token()),
            ),
            None => crate::changed::Changed::not_read(),
        });
        crate::changed::note_changed(&mut receipt, changed);
        if let Some(roles) = crate::session::journal::roles_json(&released)
            && let Some(obj) = receipt.as_object_mut()
        {
            obj.insert("roles".into(), roles);
        }
        if vouchers_voided > 0
            && let Some(obj) = receipt.as_object_mut()
        {
            obj.insert(
                "trust".into(),
                serde_json::json!({ "vouchers_voided": vouchers_voided }),
            );
        }
        // **The first wrap hands back the code that reopens this run for one
        // last change.** Best-effort: the wrap has landed, and a store that
        // cannot keep the window costs the caller the code, not the wrap.
        if !second_wrap {
            let code = jojobot_domain::session::mint_wrap_code();
            match self
                .sessions
                .set_wrap_window(
                    &session,
                    Some(jojobot_domain::session::WrapWindow::Offered(
                        jojobot_domain::session::hash_wrap_code(&code),
                    )),
                )
                .await
            {
                Ok(_) => {
                    let window = match self.sessions.read_session(&session).await {
                        Ok(read) => match read.window_ends_at() {
                            Some(ends) => self.window_sentence(&read, ends).await,
                            None => String::new(),
                        },
                        Err(_) => String::new(),
                    };
                    if let Some(obj) = receipt.as_object_mut() {
                        obj.insert("wrap_code".into(), code.into());
                        obj.insert(
                            "reopen".into(),
                            format!(
                                "To reopen this run, call start_here with bot set to this bot \
                                 and resume set to the wrap_code. {window}"
                            )
                            .into(),
                        );
                    }
                }
                Err(e) => tracing::warn!(
                    error = %e, %session,
                    "a wrapped run's window could not be stored — the wrap landed and the \
                     caller was handed no code"
                ),
            }
        }
        json_result(&receipt)
    }

    /// **Whether the run's own record says it was closed as wrapped twice.** Every
    /// close writes a change, so two changes to `wrapped` are two wraps whatever
    /// the stories were. **A record that cannot be read counts as two**: the cost
    /// is a code not offered, never a window reopened that a second wrap had ended.
    async fn was_wrapped_twice(&self, card: &SessionId) -> bool {
        match self.sessions.session_history(card).await {
            Ok(changes) => {
                changes
                    .iter()
                    .filter(|change| {
                        change.changed == Some(jojobot_domain::session::history::ChangeKind::State)
                            && change.value.as_deref() == Some(SessionState::Wrapped.as_token())
                    })
                    .count()
                    >= 2
            }
            Err(_) => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::*;
    use crate::mailboxes::{MarkProcessedArgs, PostMessageArgs};
    use crate::memory::archive_entity::ArchiveEntityArgs;
    use crate::memory::merge_entities::MergeArgs;
    use crate::memory::testing::{add_args, capture_args, recall_args, update_args};
    use crate::memory::{
        DeclareTypeArgs, RecallArgs, RenameEntityArgs, RetractArgs, SetCharterArgs,
    };
    use crate::session::testing::*;
    use jojobot_domain::session::Sid;

    /// **A wrap names the state the run left, the closing entry it added and,
    /// when the wrap is the run's first write, the record it brought into
    /// being** (card 1333), all on the run's public name.
    ///
    /// Paired: a run that wrote before has no `created`, a run whose first
    /// write is the wrap has one.
    #[tokio::test]
    async fn a_wrap_names_the_state_and_the_closing_entry() {
        let jojobot = handler();
        make_bot(&jojobot, "gamma").await;
        make_bot(&jojobot, "delta").await;
        let wrap = |sid: String| {
            let jojobot = &jojobot;
            async move {
                json_of(
                    &jojobot
                        .wrap_session(Parameters(WrapSessionArgs {
                            story: "Read the plan and stopped.".into(),
                            sid,
                        }))
                        .await
                        .expect("wrap_session ok"),
                )
            }
        };
        let named = |body: &serde_json::Value, what: &str| -> Option<serde_json::Value> {
            body["changed"]
                .as_array()
                .unwrap_or_else(|| panic!("a list of changes: {body}"))
                .iter()
                .find(|c| c["what"] == what)
                .cloned()
        };

        let sid = booted(&jojobot, "gamma").await;
        journal_entry(&jojobot, &sid, "set out to read the plan").await;
        let wrapped = wrap(sid).await;
        let run = wrapped["session"]["id"].clone();
        assert_eq!(
            wrapped["changed"].as_array().map(Vec::len),
            Some(2),
            "{wrapped}"
        );
        let state = named(&wrapped, "state").unwrap_or_else(|| panic!("state: {wrapped}"));
        assert_eq!(state["on"], run, "{wrapped}");
        assert_eq!(state["from"], "active", "{wrapped}");
        assert_eq!(state["to"], "wrapped", "{wrapped}");
        let entry = named(&wrapped, "entry").unwrap_or_else(|| panic!("entry: {wrapped}"));
        assert_eq!(entry["on"], run, "{wrapped}");
        assert_eq!(entry["to"], wrapped["entry"]["id"], "{wrapped}");
        assert!(named(&wrapped, "created").is_none(), "{wrapped}");

        let first_write = wrap(booted(&jojobot, "delta").await).await;
        let run = first_write["session"]["id"].clone();
        assert_eq!(
            first_write["changed"].as_array().map(Vec::len),
            Some(3),
            "{first_write}"
        );
        let created =
            named(&first_write, "created").unwrap_or_else(|| panic!("created: {first_write}"));
        assert_eq!(created["on"], run, "{first_write}");
        let state = named(&first_write, "state").unwrap_or_else(|| panic!("state: {first_write}"));
        assert_eq!(state["from"], "active", "{first_write}");
        assert_eq!(state["to"], "wrapped", "{first_write}");
    }

    /// **Wrapping releases every role the wrapping session held, and a fresh
    /// claimant is granted the same role at once** — through the served
    /// surface. A role held by a DIFFERENT sid is left alone, which is the
    /// pair that tells "release" from "clear every claim on the bot".
    #[tokio::test]
    async fn wrapping_releases_the_sessions_own_role_claims_and_leaves_others_alone() {
        let jojobot = handler();
        make_bot(&jojobot, "gamma").await;

        let claimed = json_of(
            &jojobot
                .start_here(Parameters(OrientArgs {
                    agent: None,
                    request_id: None,
                    compacted: None,
                    claim: Some("dev-dispatch".into()),
                    timezone: None,
                    bot: Some("gamma".into()),
                    brief: None,
                    skill: None,
                    section: None,
                    resume: None,
                    sid: None,
                    today: None,
                    ask_for_code: None,
                    challenge: None,
                    code: None,
                    offer_code: None,
                }))
                .await
                .expect("start_here ok"),
        );
        let holder_sid = sid_of(&claimed).expect("a handle");
        assert_eq!(claimed["session"]["claim"]["status"], "taken", "{claimed}");

        // A second, unrelated role, held by a DIFFERENT session of the same
        // bot — the control that tells release from "clear everything".
        let other = json_of(
            &jojobot
                .start_here(Parameters(OrientArgs {
                    agent: None,
                    request_id: None,
                    compacted: None,
                    claim: Some("reviewer-dispatch".into()),
                    timezone: None,
                    bot: Some("gamma".into()),
                    brief: None,
                    skill: None,
                    section: None,
                    resume: Some("new".into()),
                    sid: None,
                    today: None,
                    ask_for_code: None,
                    challenge: None,
                    code: None,
                    offer_code: None,
                }))
                .await
                .expect("start_here ok"),
        );
        let other_sid = sid_of(&other).expect("a handle");
        assert_eq!(other["session"]["claim"]["status"], "taken", "{other}");

        jojobot
            .wrap_session(Parameters(WrapSessionArgs {
                story: "done with dev-dispatch for now".into(),
                sid: holder_sid.clone(),
            }))
            .await
            .expect("wrap ok");

        // A fresh session claims the released role at once and is granted it.
        // `resume: "new"` for the same reason `other`'s own claim above needs
        // it: `other`'s session is still live, so a bare `resume: None` here
        // would meet that unrelated choice rather than a claimant to decide.
        let fresh = json_of(
            &jojobot
                .start_here(Parameters(OrientArgs {
                    agent: None,
                    request_id: None,
                    compacted: None,
                    claim: Some("dev-dispatch".into()),
                    timezone: None,
                    bot: Some("gamma".into()),
                    brief: None,
                    skill: None,
                    section: None,
                    resume: Some("new".into()),
                    sid: None,
                    today: None,
                    ask_for_code: None,
                    challenge: None,
                    code: None,
                    offer_code: None,
                }))
                .await
                .expect("start_here ok"),
        );
        assert_eq!(
            fresh["session"]["claim"]["status"], "taken",
            "the wrap must have released dev-dispatch, or a fresh claimant meets a lease its \
             old holder never gave up: {fresh}"
        );

        // The other session's own, unrelated role is untouched.
        let rival_on_other = json_of(
            &jojobot
                .start_here(Parameters(OrientArgs {
                    agent: None,
                    request_id: None,
                    compacted: None,
                    claim: Some("reviewer-dispatch".into()),
                    timezone: None,
                    bot: Some("gamma".into()),
                    brief: None,
                    skill: None,
                    section: None,
                    resume: Some("new".into()),
                    sid: None,
                    today: None,
                    ask_for_code: None,
                    challenge: None,
                    code: None,
                    offer_code: None,
                }))
                .await
                .expect("start_here ok"),
        );
        // Wrapping one session must not release a DIFFERENT session's role.
        assert_lease_was_held(&rival_on_other, &run_name(&jojobot, &other_sid));
    }

    /// **A write that was in flight when its session wrapped cannot lease the
    /// role again.** The renewal such a write ends in runs after the wrap has
    /// released the claim, and a renewal that took the role back would hold it
    /// for a session that is over. The release clears the holder, and a renewal
    /// applies only while the holder is still the renewing sid.
    ///
    /// **Paired**: before the wrap, the same renewal is accepted and keeps the
    /// role against a rival, which is what tells "renewal refused after a wrap"
    /// from "renewal never works".
    #[tokio::test]
    async fn a_renewal_after_a_wrap_does_not_lease_the_role_again() {
        let jojobot = handler();
        make_bot(&jojobot, "gamma").await;
        let boot = |claim: &str| OrientArgs {
            agent: None,
            request_id: None,
            compacted: None,
            claim: Some(claim.into()),
            timezone: None,
            bot: Some("gamma".into()),
            brief: None,
            skill: None,
            section: None,
            resume: Some("new".into()),
            sid: None,
            today: None,
            ask_for_code: None,
            challenge: None,
            code: None,
            offer_code: None,
        };
        let claimed = json_of(
            &jojobot
                .start_here(Parameters(boot("dev-dispatch")))
                .await
                .expect("start_here ok"),
        );
        let holder_sid = sid_of(&claimed).expect("a handle");
        // Read before the wrap: a wrap takes the key away, and the name is all
        // that is left to cite the run by.
        let holder_name = run_name(&jojobot, &holder_sid);
        assert_eq!(claimed["session"]["claim"]["status"], "taken", "{claimed}");
        let bot = EntityId("bot:gamma".into());

        // The positive: a live holder's renewal is accepted, so a rival is
        // still refused afterwards.
        jojobot
            .renew_role_claims(&bot, &holder_name, jiff::Timestamp::now())
            .await;
        let rival = json_of(
            &jojobot
                .start_here(Parameters(boot("dev-dispatch")))
                .await
                .expect("start_here ok"),
        );
        assert_lease_was_held(&rival, &holder_name);

        jojobot
            .wrap_session(Parameters(WrapSessionArgs {
                story: "done".into(),
                sid: holder_sid.clone(),
            }))
            .await
            .expect("wrap ok");

        // The write that was in flight renews now.
        jojobot
            .renew_role_claims(&bot, &holder_name, jiff::Timestamp::now())
            .await;
        let fresh = json_of(
            &jojobot
                .start_here(Parameters(boot("dev-dispatch")))
                .await
                .expect("start_here ok"),
        );
        assert_eq!(
            fresh["session"]["claim"]["status"], "taken",
            "a renewal from a wrapped session leased the role to it again: {fresh}"
        );

        // **The claim record is the same record throughout**: a release and a
        // fresh claim do not multiply it, and a released one is still lease
        // bookkeeping rather than a rule the bot is held to.
        let held = jojobot
            .reads
            .recall(&EntityId("role:dev-dispatch".into()))
            .await
            .expect("recall ok")
            .into_iter()
            .filter(|fact| {
                fact.fields
                    .contains_key(jojobot_domain::session::ROLE_HOLDER)
                    || fact
                        .fields
                        .contains_key(jojobot_domain::session::ROLE_CLAIMED_AT)
            })
            .count();
        assert_eq!(held, 1, "a claim record was written again");
        assert!(
            jojobot_domain::memory::rules_in_force(
                &jojobot.reads.recall(&bot).await.expect("recall ok")
            )
            .is_empty(),
            "lease bookkeeping read as a rule"
        );
    }

    /// **A wrap whose close landed but whose key could not be ended is finished
    /// by the same call again.** The first attempt is put on the record the way
    /// it leaves it: the story told, the run wrapped, the key still live. The
    /// retry ends the key and hands back the code; without that it would be
    /// refused for closing a run twice and the key would stay live for good.
    #[tokio::test]
    async fn a_wrap_that_closed_the_run_but_not_its_key_is_finished_by_a_retry() {
        let store = Arc::new(InMemorySessions::new());
        let jojobot = with_sessions(store.clone());
        make_bot(&jojobot, "gamma").await;
        let sid = booted(&jojobot, "gamma").await;
        let card = SessionId(
            journal_entry(&jojobot, &sid, "started").await["session"]
                .as_str()
                .expect("the run it landed in")
                .to_string(),
        );
        store
            .append(
                &card,
                NewEntry::manual("done", jiff::Timestamp::now(), None).closing(None),
            )
            .await
            .expect("the first attempt told the story");
        store
            .close(&card, SessionState::Wrapped)
            .await
            .expect("…and closed the run");
        assert!(
            jojobot.caller(Some(&sid)).is_ok(),
            "the first attempt left the key live"
        );

        let retried = json_of(
            &jojobot
                .wrap_session(Parameters(WrapSessionArgs {
                    story: "done".into(),
                    sid: sid.clone(),
                }))
                .await
                .expect("wrap answers"),
        );
        assert_ne!(retried["status"], "blocked", "{retried}");
        assert!(retried["wrap_code"].is_string(), "{retried}");
        assert!(
            jojobot.caller(Some(&sid)).is_err(),
            "the retry ended the key"
        );
        let entries = store.read_session(&card).await.expect("read").entries;
        assert_eq!(
            entries.iter().filter(|e| e.text == "done").count(),
            1,
            "the story was told once"
        );
    }

    /// **The closing entries a wrap's retry leaves when the first attempt told the story
    /// and the run is still active (the close failed).** A closed run takes no entry.
    /// The story names a handle that names nothing, so the chronology reads it back as
    /// other words; the retry recognises its own entry by those words, which it can
    /// work out only when the State answers. `failing` is the number of the read the
    /// retry makes that fails, counting from the retry's first; `None` for a State that
    /// answers every read. `None` is answered when the retry is refused for a read that
    /// is not the story's.
    async fn closing_entries_after_a_retry(failing: Option<usize>) -> Option<usize> {
        let store = Arc::new(InMemorySessions::new());
        let jojobot = with_sessions(store.clone());
        make_bot(&jojobot, "gamma").await;
        let sid = booted(&jojobot, "gamma").await;
        let card = SessionId(
            journal_entry(&jojobot, &sid, "started").await["session"]
                .as_str()
                .expect("the run it landed in")
                .to_string(),
        );
        let story = "see @topic:flea";
        let as_read = jojobot_domain::session::mention::as_read(&jojobot.reads, story)
            .await
            .expect("a healthy State reads the story back");
        assert_ne!(as_read, story, "the story reads back as other words");
        store
            .append(
                &card,
                NewEntry::manual(&as_read, jiff::Timestamp::now(), None).closing(None),
            )
            .await
            .expect("the first attempt told the story");
        let retrying = match failing {
            None => jojobot,
            Some(read) => {
                let failing = crate::memory::testing::reads_failing_read(&jojobot, read);
                jojobot.with_reads(failing)
            }
        };
        let retried = json_of(
            &retrying
                .wrap_session(Parameters(WrapSessionArgs {
                    story: story.into(),
                    sid,
                }))
                .await
                .expect("wrap answers"),
        );
        if retried["status"] == "blocked" {
            return None;
        }
        let entries = store.read_session(&card).await.expect("read").entries;
        Some(entries.iter().filter(|e| e.closing && !e.is_auto()).count())
    }

    /// **A retry whose story cannot be read back tells the story a second time.**
    /// Told once when the State answers; told twice when the read of the story fails,
    /// because the entry cannot be matched. The port read failed the same way and fell
    /// back the same way: the fallback is the story as sent, and the cost is one more
    /// closing entry on a failure of that read only. The retry makes other reads (the
    /// vouchers it ends) whose failure refuses the wrap, so the failing read is found by
    /// counting: the one count at which the wrap lands is the story's own read.
    #[tokio::test]
    async fn a_retry_that_cannot_read_its_story_back_tells_it_a_second_time() {
        assert_eq!(closing_entries_after_a_retry(None).await, Some(1));
        let mut told_twice = false;
        for read in 0..64 {
            if closing_entries_after_a_retry(Some(read)).await == Some(2) {
                told_twice = true;
                break;
            }
        }
        assert!(
            told_twice,
            "no failing read of the retry makes it tell its story a second time"
        );
    }

    /// **A retry whose run history cannot be read offers no code.** The run holds
    /// one closing entry, so only its change history can tell a first wrap from an
    /// identical second one. When that read fails, the answer is no code: a code
    /// handed to a second wrap reopens a window it already ended.
    #[tokio::test]
    async fn a_retry_whose_run_history_cannot_be_read_offers_no_code() {
        let store = Arc::new(Refusing::refusing_nothing());
        let (jojobot, _memory) = with_sessions_port_and_memory(store.clone());
        make_bot(&jojobot, "gamma").await;
        let sid = booted(&jojobot, "gamma").await;
        let card = SessionId(
            journal_entry(&jojobot, &sid, "started").await["session"]
                .as_str()
                .expect("the run it landed in")
                .to_string(),
        );
        store
            .inner
            .append(
                &card,
                NewEntry::manual("done", jiff::Timestamp::now(), None).closing(None),
            )
            .await
            .expect("the first attempt told the story");
        store
            .inner
            .close(&card, SessionState::Wrapped)
            .await
            .expect("…and closed the run");
        store
            .history_fails
            .store(true, std::sync::atomic::Ordering::SeqCst);

        let retried = json_of(
            &jojobot
                .wrap_session(Parameters(WrapSessionArgs {
                    story: "done".into(),
                    sid: sid.clone(),
                }))
                .await
                .expect("wrap answers"),
        );
        assert_ne!(retried["status"], "blocked", "{retried}");
        assert!(
            retried.get("wrap_code").is_none(),
            "a retry that could not tell its wrap offered a code: {retried}"
        );
    }

    /// **A second wrap whose key could not be ended says what landed, and its
    /// retry carries no new wrap code.** The run was wrapped once and reopened by
    /// its code. The second wrap told its story and closed the run, and the store
    /// refused to end the key. The refusal says the story is recorded and the run
    /// is wrapped, and not that the store failed. The same call again ends the
    /// key. A second wrap offers no window, so the retry hands back no code.
    #[tokio::test]
    async fn a_second_wrap_whose_key_cannot_be_ended_says_what_landed_and_its_retry_offers_no_code()
    {
        let store = Arc::new(Refusing::refusing_nothing());
        let (jojobot, _memory) = with_sessions_port_and_memory(store.clone());
        make_bot(&jojobot, "gamma").await;
        let first_key = booted(&jojobot, "gamma").await;
        journal_entry(&jojobot, &first_key, "started").await;
        let first = json_of(
            &jojobot
                .wrap_session(Parameters(WrapSessionArgs {
                    story: "first story".into(),
                    sid: first_key.clone(),
                }))
                .await
                .expect("wrap answers"),
        );
        let code = first["wrap_code"].as_str().expect("a code").to_string();
        let reopened = boot_answering(&jojobot, "gamma", &code).await;
        let key = reopened["session"]["sid"]
            .as_str()
            .unwrap_or_else(|| panic!("the code reopens the run: {reopened}"))
            .to_string();

        store
            .void_fails
            .store(true, std::sync::atomic::Ordering::SeqCst);
        let refused = json_of(
            &jojobot
                .wrap_session(Parameters(WrapSessionArgs {
                    story: "second story".into(),
                    sid: key.clone(),
                }))
                .await
                .expect("wrap answers"),
        );
        assert_eq!(refused["status"], "blocked", "{refused}");
        assert_eq!(refused["wrote"], true, "{refused}");
        assert!(
            refused["recorded"]["story_entry"].is_string(),
            "the refusal does not say the story landed: {refused}"
        );
        assert_eq!(refused["recorded"]["run_state"], "wrapped", "{refused}");
        assert_eq!(refused["key_ended"], false, "{refused}");
        assert!(
            jojobot.caller(Some(&key)).is_ok(),
            "the key is still live, as the refusal says"
        );

        store
            .void_fails
            .store(false, std::sync::atomic::Ordering::SeqCst);
        let retried = json_of(
            &jojobot
                .wrap_session(Parameters(WrapSessionArgs {
                    story: "second story".into(),
                    sid: key.clone(),
                }))
                .await
                .expect("wrap answers"),
        );
        assert_ne!(retried["status"], "blocked", "{retried}");
        assert!(
            retried.get("wrap_code").is_none(),
            "a retried second wrap offered a new window: {retried}"
        );
        assert!(
            jojobot.caller(Some(&key)).is_err(),
            "the retry ended the key"
        );
    }

    /// **An identical second wrap whose key cannot be ended offers no code on its
    /// retry.** The second story equals the first, so it adds no closing entry and
    /// the run holds one, as it does after a first wrap. The second close has still
    /// ended the window, and the retry must not hand back a code that reopens it.
    #[tokio::test]
    async fn an_identical_second_wrap_whose_key_cannot_be_ended_offers_no_code_on_its_retry() {
        let store = Arc::new(Refusing::refusing_nothing());
        let (jojobot, _memory) = with_sessions_port_and_memory(store.clone());
        make_bot(&jojobot, "gamma").await;
        let first_key = booted(&jojobot, "gamma").await;
        journal_entry(&jojobot, &first_key, "started").await;
        let first = json_of(
            &jojobot
                .wrap_session(Parameters(WrapSessionArgs {
                    story: "first story".into(),
                    sid: first_key,
                }))
                .await
                .expect("wrap answers"),
        );
        let code = first["wrap_code"].as_str().expect("a code").to_string();
        let reopened = boot_answering(&jojobot, "gamma", &code).await;
        let key = reopened["session"]["sid"]
            .as_str()
            .unwrap_or_else(|| panic!("the code reopens the run: {reopened}"))
            .to_string();
        let run = store
            .inner
            .sessions_of(&EntityId("bot:gamma".into()))
            .await
            .expect("the runs")[0]
            .id
            .clone();

        store
            .void_fails
            .store(true, std::sync::atomic::Ordering::SeqCst);
        let refused = json_of(
            &jojobot
                .wrap_session(Parameters(WrapSessionArgs {
                    story: "first story".into(),
                    sid: key.clone(),
                }))
                .await
                .expect("wrap answers"),
        );
        assert_eq!(refused["status"], "blocked", "{refused}");
        assert_eq!(refused["key_ended"], false, "{refused}");
        let stopped = store.inner.read_session(&run).await.expect("read ok");
        assert!(
            stopped.wrap_window.is_none(),
            "the second close ended the window: {:?}",
            stopped.wrap_window
        );
        assert_eq!(
            stopped.entries.iter().filter(|e| e.closing).count(),
            1,
            "the identical story is not told twice"
        );

        store
            .void_fails
            .store(false, std::sync::atomic::Ordering::SeqCst);
        let retried = json_of(
            &jojobot
                .wrap_session(Parameters(WrapSessionArgs {
                    story: "first story".into(),
                    sid: key.clone(),
                }))
                .await
                .expect("wrap answers"),
        );
        assert_ne!(retried["status"], "blocked", "{retried}");
        assert!(
            retried.get("wrap_code").is_none(),
            "a retried second wrap offered a new window: {retried}"
        );
        assert!(
            jojobot.caller(Some(&key)).is_err(),
            "the retry ended the key"
        );
        let ended = store.inner.read_session(&run).await.expect("read ok");
        assert!(
            ended.wrap_window.is_none(),
            "the retry left a window: {:?}",
            ended.wrap_window
        );
        assert_eq!(ended.entries.iter().filter(|e| e.closing).count(), 1);
    }

    /// **A wrapped run whose wrap window is open takes `journal`,
    /// `amend_journal` and a second `wrap_session`**; once the second wrap ends
    /// the window, all three are blocked. The served sentences about a closed
    /// session carry this exception.
    #[tokio::test]
    async fn an_open_wrap_window_takes_all_three_session_writes_until_the_second_wrap() {
        let store = Arc::new(Refusing::refusing_nothing());
        let (jojobot, _memory) = with_sessions_port_and_memory(store);
        make_bot(&jojobot, "gamma").await;
        let first_key = booted(&jojobot, "gamma").await;
        journal_entry(&jojobot, &first_key, "started").await;
        let first = json_of(
            &jojobot
                .wrap_session(Parameters(WrapSessionArgs {
                    story: "first story".into(),
                    sid: first_key,
                }))
                .await
                .expect("wrap answers"),
        );
        let code = first["wrap_code"].as_str().expect("a code").to_string();
        let reopened = boot_answering(&jojobot, "gamma", &code).await;
        let key = reopened["session"]["sid"]
            .as_str()
            .unwrap_or_else(|| panic!("the code reopens the run: {reopened}"))
            .to_string();

        let journaled = json_of(
            &jojobot
                .journal(Parameters(JournalArgs {
                    request_id: None,
                    working_on: None,
                    entry: "one last change".into(),
                    focus: None,
                    sid: key.clone(),
                }))
                .await
                .expect("call ok"),
        );
        assert_ne!(journaled["status"], "blocked", "{journaled}");
        let amended = json_of(
            &jojobot
                .amend_journal(Parameters(
                    crate::session::amend_journal::AmendJournalArgs {
                        entry: "one last change, amended".into(),
                        sid: key.clone(),
                    },
                ))
                .await
                .expect("call ok"),
        );
        assert_ne!(amended["status"], "blocked", "{amended}");
        let second = json_of(
            &jojobot
                .wrap_session(Parameters(WrapSessionArgs {
                    story: "second story".into(),
                    sid: key.clone(),
                }))
                .await
                .expect("wrap answers"),
        );
        assert_ne!(second["status"], "blocked", "{second}");

        // The second wrap ended the key itself, so a write on it no longer
        // opens a caller at all.
        assert!(jojobot.caller(Some(&key)).is_err(), "the key is spent");
    }

    /// The texts of the entries a run wrote itself, oldest first, and how many of
    /// them close the run.
    async fn what_the_run_wrote(store: &InMemorySessions) -> (Vec<String>, usize) {
        let runs = store
            .sessions_of(&EntityId("bot:gamma".into()))
            .await
            .expect("the runs");
        let read = store.read_session(&runs[0].id).await.expect("read ok");
        let own: Vec<_> = read.entries.iter().filter(|e| !e.is_auto()).collect();
        (
            own.iter().map(|e| e.text.clone()).collect(),
            own.iter().filter(|e| e.closing).count(),
        )
    }

    /// **After a wrap_code reopen, amend_journal rewrites the closing story.** The
    /// run is a normal session inside its window: the newest entry it wrote is the
    /// story, and the amend lands on it; once an entry is written the amend lands
    /// on that entry and the story stands as it was last said.
    #[tokio::test]
    async fn an_amend_after_a_reopen_rewrites_the_closing_story_and_then_the_new_entry() {
        let store = Arc::new(InMemorySessions::new());
        let jojobot = with_sessions(store.clone());
        make_bot(&jojobot, "gamma").await;
        let first_key = booted(&jojobot, "gamma").await;
        journal_entry(&jojobot, &first_key, "started").await;
        let first = json_of(
            &jojobot
                .wrap_session(Parameters(WrapSessionArgs {
                    story: "first story".into(),
                    sid: first_key,
                }))
                .await
                .expect("wrap answers"),
        );
        let code = first["wrap_code"].as_str().expect("a code").to_string();
        let reopened = boot_answering(&jojobot, "gamma", &code).await;
        let key = reopened["session"]["sid"]
            .as_str()
            .unwrap_or_else(|| panic!("the code reopens the run: {reopened}"))
            .to_string();
        let amend = |entry: &str| {
            let jojobot = jojobot.clone();
            let args = crate::session::amend_journal::AmendJournalArgs {
                entry: entry.into(),
                sid: key.clone(),
            };
            async move {
                json_of(
                    &jojobot
                        .amend_journal(Parameters(args))
                        .await
                        .expect("an answer"),
                )
            }
        };

        let amended = amend("the story, rewritten").await;
        assert_ne!(amended["status"], "blocked", "{amended}");
        let (texts, closings) = what_the_run_wrote(&store).await;
        assert_eq!(
            texts,
            ["started", "the story, rewritten"],
            "the story is the entry amended"
        );
        assert_eq!(closings, 1, "and it is still the closing story");

        journal_entry(&jojobot, &key, "one last change").await;
        let amended = amend("one last change, amended").await;
        assert_ne!(amended["status"], "blocked", "{amended}");
        let (texts, _) = what_the_run_wrote(&store).await;
        assert_eq!(
            texts,
            [
                "started",
                "the story, rewritten",
                "one last change, amended"
            ],
            "the entry written since the reopen is the one amended"
        );
    }

    /// **The clock ends an open window at the next write, whichever verb makes
    /// it.** A run reopened with its code writes inside the window; the same
    /// server two days later (the same handles, a stated clock) refuses the journal,
    /// the amend and a second wrap, ends the window it found run out, and leaves
    /// what the run wrote as it was. The write inside the window is the positive
    /// the refusals depend on.
    #[tokio::test]
    async fn the_clock_ends_an_open_window_at_the_next_write_of_any_verb() {
        let store = Arc::new(InMemorySessions::new());
        let jojobot = with_sessions(store.clone());
        make_bot(&jojobot, "gamma").await;
        let first_key = booted(&jojobot, "gamma").await;
        journal_entry(&jojobot, &first_key, "started").await;
        let first = json_of(
            &jojobot
                .wrap_session(Parameters(WrapSessionArgs {
                    story: "first story".into(),
                    sid: first_key,
                }))
                .await
                .expect("wrap answers"),
        );
        let code = first["wrap_code"].as_str().expect("a code").to_string();
        let reopened = boot_answering(&jojobot, "gamma", &code).await;
        let key = reopened["session"]["sid"]
            .as_str()
            .unwrap_or_else(|| panic!("the code reopens the run: {reopened}"))
            .to_string();
        journal_entry(&jojobot, &key, "inside the window").await;
        let written = what_the_run_wrote(&store).await;
        assert_eq!(written.0, ["started", "first story", "inside the window"]);

        // A stated day's clock starts at its midnight, so only the day after
        // tomorrow is always more than two hours after a wrap made now.
        let two_days_on = jiff::Timestamp::now()
            .to_zoned(jiff::tz::TimeZone::UTC)
            .date()
            .tomorrow()
            .and_then(|day| day.tomorrow())
            .expect("a day");
        let later = jojobot
            .clone()
            .on_clock(jojobot_domain::clock::Clock::stating(two_days_on));
        let blocked = |answer: serde_json::Value| {
            assert_eq!(answer["status"], "blocked", "{answer}");
            assert_eq!(answer["wrote"], false, "{answer}");
        };
        blocked(json_of(
            &later
                .journal(Parameters(crate::session::JournalArgs {
                    request_id: None,
                    working_on: None,
                    entry: "too late".into(),
                    focus: None,
                    sid: key.clone(),
                }))
                .await
                .expect("an answer"),
        ));
        assert!(
            store
                .all_sessions()
                .await
                .expect("the runs")
                .iter()
                .all(|run| run.wrap_window.is_none()),
            "the next write found the window run out and ended it"
        );
        blocked(json_of(
            &later
                .amend_journal(Parameters(crate::session::AmendJournalArgs {
                    entry: "too late, amended".into(),
                    sid: key.clone(),
                }))
                .await
                .expect("an answer"),
        ));
        blocked(json_of(
            &later
                .wrap_session(Parameters(WrapSessionArgs {
                    story: "a second story, too late".into(),
                    sid: key,
                }))
                .await
                .expect("an answer"),
        ));
        assert_eq!(
            what_the_run_wrote(&store).await,
            written,
            "nothing was written after the window ran out"
        );
    }

    /// **A lapsed window the store will not end refuses the write, with retry.**
    /// The store here cannot clear a window. A run reopened with its code
    /// writes inside the window; a server two days later refuses the journal, the
    /// amend, a second wrap and a capture, each with retry, and nothing is
    /// written. Letting them through would land them after the window closed.
    #[tokio::test]
    async fn a_lapsed_window_the_store_cannot_end_refuses_every_write_with_retry() {
        let store = Arc::new(RefusingWindowClear(InMemorySessions::new()));
        let (jojobot, _memory) = with_sessions_port_and_memory(store.clone());
        make_bot(&jojobot, "gamma").await;
        let first_key = booted(&jojobot, "gamma").await;
        journal_entry(&jojobot, &first_key, "started").await;
        let first = json_of(
            &jojobot
                .wrap_session(Parameters(WrapSessionArgs {
                    story: "first story".into(),
                    sid: first_key,
                }))
                .await
                .expect("wrap answers"),
        );
        let code = first["wrap_code"].as_str().expect("a code").to_string();
        let reopened = boot_answering(&jojobot, "gamma", &code).await;
        let key = reopened["session"]["sid"]
            .as_str()
            .unwrap_or_else(|| panic!("the code reopens the run: {reopened}"))
            .to_string();
        journal_entry(&jojobot, &key, "inside the window").await;
        let written = what_the_run_wrote(&store.0).await;

        // A stated day's clock starts at its midnight, so only the day after
        // tomorrow is always more than two hours after a wrap made now.
        let two_days_on = jiff::Timestamp::now()
            .to_zoned(jiff::tz::TimeZone::UTC)
            .date()
            .tomorrow()
            .and_then(|day| day.tomorrow())
            .expect("a day");
        let later = jojobot
            .clone()
            .on_clock(jojobot_domain::clock::Clock::stating(two_days_on));
        let retry = |answer: serde_json::Value, verb: &str| {
            assert_eq!(answer["status"], "blocked", "{verb}: {answer}");
            assert_eq!(answer["wrote"], false, "{verb}: {answer}");
            assert_eq!(answer["fix_by"], "retry", "{verb}: {answer}");
        };
        retry(
            json_of(
                &later
                    .journal(Parameters(crate::session::JournalArgs {
                        request_id: None,
                        working_on: None,
                        entry: "too late".into(),
                        focus: None,
                        sid: key.clone(),
                    }))
                    .await
                    .expect("an answer"),
            ),
            "journal",
        );
        retry(
            json_of(
                &later
                    .amend_journal(Parameters(crate::session::AmendJournalArgs {
                        entry: "too late, amended".into(),
                        sid: key.clone(),
                    }))
                    .await
                    .expect("an answer"),
            ),
            "amend_journal",
        );
        retry(
            json_of(
                &later
                    .wrap_session(Parameters(WrapSessionArgs {
                        story: "a second story, too late".into(),
                        sid: key.clone(),
                    }))
                    .await
                    .expect("an answer"),
            ),
            "wrap_session",
        );
        retry(
            json_of(
                &later
                    .capture(Parameters(CaptureArgs {
                        sid: Some(key.clone()),
                        ..capture_args("bot:gamma", "too late")
                    }))
                    .await
                    .expect("an answer"),
            ),
            "capture",
        );
        assert_eq!(
            what_the_run_wrote(&store.0).await,
            written,
            "nothing was written after the window ran out"
        );
    }

    /// **The note on a reopened run says what a second wrap writes.** A second
    /// wrap adds a closing entry beside the first unless its story is identical to
    /// one already told, which it does not tell twice. Both halves are checked
    /// against what the wrap wrote, and the note names the exception.
    #[tokio::test]
    async fn the_reopen_note_matches_what_an_identical_and_a_different_second_wrap_write() {
        for (second_story, closings) in [("first story", 1), ("another story", 2)] {
            let store = Arc::new(InMemorySessions::new());
            let jojobot = with_sessions(store.clone());
            make_bot(&jojobot, "gamma").await;
            let first_key = booted(&jojobot, "gamma").await;
            journal_entry(&jojobot, &first_key, "started").await;
            let first = json_of(
                &jojobot
                    .wrap_session(Parameters(WrapSessionArgs {
                        story: "first story".into(),
                        sid: first_key,
                    }))
                    .await
                    .expect("wrap answers"),
            );
            let code = first["wrap_code"].as_str().expect("a code").to_string();
            let reopened = boot_answering(&jojobot, "gamma", &code).await;
            assert!(
                reopened["session"]["note"]
                    .as_str()
                    .is_some_and(|note| note.contains("identical")),
                "the note names the story that is not told twice: {reopened}"
            );
            let key = reopened["session"]["sid"]
                .as_str()
                .expect("a handle")
                .to_string();
            let second = json_of(
                &jojobot
                    .wrap_session(Parameters(WrapSessionArgs {
                        story: second_story.into(),
                        sid: key,
                    }))
                    .await
                    .expect("wrap answers"),
            );
            assert_ne!(second["status"], "blocked", "{second}");
            let (_, closing) = what_the_run_wrote(&store).await;
            assert_eq!(
                closing, closings,
                "a second wrap with {second_story:?} leaves {closings} closing entr(ies)"
            );
        }
    }

    /// **The wrap code is stored as a hash, like the key.** The wrap hands the
    /// code back once. What the card keeps is something the code cannot be read
    /// from, so a read of the store does not produce a code that reopens a run.
    /// The code still reopens the run, and a window an older build stored in
    /// plain still answers to its code and is written back hashed when it is
    /// used.
    #[tokio::test]
    async fn the_wrap_code_is_stored_as_a_hash_and_an_older_plain_window_is_migrated_when_used() {
        let store = Arc::new(InMemorySessions::new());
        let jojobot = with_sessions(store.clone());
        make_bot(&jojobot, "gamma").await;
        let key = booted(&jojobot, "gamma").await;
        journal_entry(&jojobot, &key, "started").await;
        let wrapped = json_of(
            &jojobot
                .wrap_session(Parameters(WrapSessionArgs {
                    story: "done".into(),
                    sid: key,
                }))
                .await
                .expect("wrap answers"),
        );
        let code = wrapped["wrap_code"].as_str().expect("a code").to_string();
        let card = store
            .sessions_of(&EntityId("bot:gamma".into()))
            .await
            .expect("the runs")[0]
            .id
            .clone();
        let stored = store
            .read_session(&card)
            .await
            .expect("read ok")
            .wrap_window
            .expect("the wrap offered a window");
        assert!(
            !stored.code().contains(&code) && !stored.to_stored().contains(&code),
            "the card keeps the wrap code it handed back: {stored:?}"
        );
        // The positive the absence rests on: the code reopens the run, and the
        // window it opened is not plain either.
        let reopened = boot_answering(&jojobot, "gamma", &code).await;
        assert!(reopened["session"]["sid"].is_string(), "{reopened}");
        let opened = store
            .read_session(&card)
            .await
            .expect("read ok")
            .wrap_window
            .expect("the window is open");
        assert!(opened.is_open());
        assert!(
            !opened.to_stored().contains(&code),
            "the open window keeps the code: {opened:?}"
        );

        // An older build stored the code as it handed it out.
        let older = Arc::new(InMemorySessions::new());
        let jojobot = with_sessions(older.clone());
        make_bot(&jojobot, "gamma").await;
        let run = older
            .begin(NewSession {
                timezone: None,
                bot: EntityId("bot:gamma".into()),
                sid: Sid("bcd345".into()),
                focus: "the run that wrapped".into(),
                started_at: jiff::Timestamp::now() - jiff::SignedDuration::from_mins(30),
                started_on: None,
                id: None,
                key_hash: Some(jojobot_domain::session::KEY_VOID.to_string()),
            })
            .await
            .expect("begin ok");
        older
            .close(&run.id, SessionState::Wrapped)
            .await
            .expect("wrap ok");
        let plain = jojobot_domain::session::mint_wrap_code();
        older
            .set_wrap_window(
                &run.id,
                Some(jojobot_domain::session::WrapWindow::Offered(plain.clone())),
            )
            .await
            .expect("offered");
        let reopened = boot_answering(&jojobot, "gamma", &plain).await;
        assert!(
            reopened["session"]["sid"].is_string(),
            "a window stored plain by an older build no longer answers to its code: {reopened}"
        );
        let migrated = older
            .read_session(&run.id)
            .await
            .expect("read ok")
            .wrap_window
            .expect("the window is open");
        assert!(
            !migrated.to_stored().contains(&plain),
            "a plain window used by its code was written back plain: {migrated:?}"
        );
    }

    /// **A window an older build left is over two hours after its wrap.** The
    /// older build stored the code plain and no end; a server two days later (a stated
    /// clock) refuses the code. The same code on the wrap's own day is the
    /// positive.
    #[tokio::test]
    async fn a_window_an_older_build_left_is_closed_two_hours_after_its_wrap() {
        let older = Arc::new(InMemorySessions::new());
        let jojobot = with_sessions(older.clone());
        make_bot(&jojobot, "gamma").await;
        let run = older
            .begin(NewSession {
                timezone: None,
                bot: EntityId("bot:gamma".into()),
                sid: Sid("bcd345".into()),
                focus: "the run that wrapped".into(),
                started_at: jiff::Timestamp::now() - jiff::SignedDuration::from_mins(30),
                started_on: None,
                id: None,
                key_hash: Some(jojobot_domain::session::KEY_VOID.to_string()),
            })
            .await
            .expect("begin ok");
        older
            .close(&run.id, SessionState::Wrapped)
            .await
            .expect("wrap ok");
        let plain = jojobot_domain::session::mint_wrap_code();
        older
            .set_wrap_window(
                &run.id,
                Some(jojobot_domain::session::WrapWindow::Offered(plain.clone())),
            )
            .await
            .expect("stored");

        // A stated day's clock starts at its midnight, so only the day after
        // tomorrow is always more than two hours after a wrap made now.
        let two_days_on = jiff::Timestamp::now()
            .to_zoned(jiff::tz::TimeZone::UTC)
            .date()
            .tomorrow()
            .and_then(|day| day.tomorrow())
            .expect("a day");
        let later = jojobot
            .clone()
            .on_clock(jojobot_domain::clock::Clock::stating(two_days_on));
        let refused = boot_answering(&later, "gamma", &plain).await;
        assert_eq!(refused["status"], "blocked", "{refused}");
        assert!(
            refused["session"]["sid"].is_null(),
            "a window older than two hours reopened the run: {refused}"
        );

        // The positive: the same window on the wrap's own day reopens the run.
        let reopened = boot_answering(&jojobot, "gamma", &plain).await;
        assert!(reopened["session"]["sid"].is_string(), "{reopened}");
    }

    /// **Wrapping keeps the current unpublished focus beside the story, as a
    /// FIELD on the closing entry — never glued onto its front as text.** The
    /// operator's ruling. A session's `focus` is a machine label, set as a
    /// side effect of several verbs (`journal`'s own `focus` argument among
    /// them), not prose a reader with no context should meet as the opening
    /// line of the one entry written for them.
    ///
    /// **Both halves, in one read**: the story is stored exactly as written,
    /// with nothing prepended, and the unpublished focus still reaches the
    /// record — as `closing_focus`, not inside `text`.
    #[tokio::test]
    async fn wrapping_keeps_the_unpublished_focus_as_a_field_and_the_story_unchanged() {
        let store = Arc::new(InMemorySessions::new());
        let jojobot = with_sessions(store.clone());
        make_bot(&jojobot, "gamma").await;
        let sid = booted(&jojobot, "gamma").await;

        let started = json_of(
            &jojobot
                .journal(Parameters(JournalArgs {
                    request_id: None,
                    working_on: None,
                    entry: "read the hand-off".into(),
                    focus: Some("cutting the codec seam".into()),
                    sid: sid.clone(),
                }))
                .await
                .expect("journal ok"),
        );
        let session = SessionId(
            started["session"]
                .as_str()
                .expect("a session id")
                .to_string(),
        );

        let wrapped = json_of(
            &jojobot
                .wrap_session(Parameters(WrapSessionArgs {
                    story: "the seam is cut and the suite is green".into(),
                    sid,
                }))
                .await
                .expect("wrap ok"),
        );
        assert_eq!(
            wrapped["entry"]["closing_focus"], "cutting the codec seam",
            "the receipt names it too, not only the stored record: {wrapped}"
        );

        let read = store.read_session(&session).await.expect("read ok");
        let told: Vec<&jojobot_domain::session::JournalEntry> =
            read.entries.iter().filter(|e| !e.is_auto()).collect();
        assert_eq!(
            told.len(),
            2,
            "the beat, then ONE closing entry — never two for one moment: {told:?}"
        );
        let last = told[1];
        assert_eq!(
            last.text, "the seam is cut and the suite is green",
            "the story is stored exactly as written, with nothing prepended",
        );
        assert_eq!(
            last.closing_focus.as_deref(),
            Some("cutting the codec seam"),
            "…and the unpublished focus still reaches the record, as a field beside it",
        );
    }

    /// **A wrap's answer is capped like a boot's, and this pins the decision
    /// rather than discovering it.**
    ///
    /// The cap lives in the one session renderer, so `wrap_session` inherited
    /// it: no card scoped that, and a behaviour nobody decided is one anybody
    /// may unpick by accident. It is the right answer here for the reason it is
    /// right at a boot — a long run's whole chronology is a response no client
    /// reads — and nothing is lost, because the store holds the record whole and
    /// the answer states what it left out.
    #[tokio::test]
    async fn a_long_runs_wrap_serves_the_newest_of_its_chronology_and_says_so() {
        let store = Arc::new(InMemorySessions::new());
        let jojobot = with_sessions(store.clone());
        make_bot(&jojobot, "gamma").await;
        let sid = booted(&jojobot, "gamma").await;
        for nth in 0..20 {
            jojobot
                .journal(Parameters(JournalArgs {
                    request_id: None,
                    working_on: None,
                    entry: format!("beat {nth:02} {}", "w".repeat(1500)),
                    focus: None,
                    sid: sid.clone(),
                }))
                .await
                .expect("journal ok");
        }

        let wrapped = json_of(
            &jojobot
                .wrap_session(Parameters(WrapSessionArgs {
                    story: "the run is over and the story is told".into(),
                    sid,
                }))
                .await
                .expect("wrap ok"),
        );
        let session = &wrapped["session"];
        let chronology = session["chronology"].as_array().expect("a chronology");

        // The positive first: the story a wrap exists to tell is in the answer.
        // Asserting only that entries were dropped would pass on an answer that
        // dropped the one entry this verb wrote.
        assert!(
            chronology.last().expect("a wrap carries its own entry")["text"]
                .as_str()
                .expect("an entry's text")
                .contains("the run is over and the story is told"),
            "{session}"
        );
        assert_eq!(session["chronology_elided"], true, "{session}");
        assert!(
            session["entries_omitted"]
                .as_u64()
                .expect("what was left out is counted")
                > 0,
            "{session}"
        );
        assert!(
            chronology.len() < session["entry_count"].as_u64().expect("a length") as usize,
            "entry_count is the whole record and the answer carries less: {session}"
        );
    }

    /// **The elision names the way back, and the way it names really reaches
    /// what it left out.** Rule 306 refused truncate-then-hunt-by-grep; the
    /// fix is an ordinary addressable read, not a search, not a raised cap,
    /// and not a sibling verb. `recall` already reads a session's own handle
    /// whole (`session::projected`, unbounded) — this proves the note names
    /// exactly that call, and that the call it names lands on the oldest
    /// entry the wrap answer itself dropped.
    #[tokio::test]
    async fn the_chronology_note_names_a_call_that_actually_reaches_what_it_left_out() {
        let store = Arc::new(InMemorySessions::new());
        let jojobot = with_sessions(store.clone());
        make_bot(&jojobot, "gamma").await;
        let sid = booted(&jojobot, "gamma").await;
        for nth in 0..20 {
            jojobot
                .journal(Parameters(JournalArgs {
                    request_id: None,
                    working_on: None,
                    entry: format!("beat {nth:02} {}", "w".repeat(1500)),
                    focus: None,
                    sid: sid.clone(),
                }))
                .await
                .expect("journal ok");
        }

        let wrapped = json_of(
            &jojobot
                .wrap_session(Parameters(WrapSessionArgs {
                    story: "the run is over and the story is told".into(),
                    sid: sid.clone(),
                }))
                .await
                .expect("wrap ok"),
        );
        let session = &wrapped["session"];
        assert_eq!(session["chronology_elided"], true, "{session}");
        let session_id = session["id"].as_str().expect("a session id").to_string();

        // The note names an address and a verb — structure, not prose: a
        // rewording would not break this, a renamed handle scheme or a
        // renamed verb would.
        let note = session["chronology_note"]
            .as_str()
            .expect("an elision says how to reach the rest");
        assert!(
            note.contains(&session_id) && note.contains("recall"),
            "the note does not name an addressable way back: {note}"
        );

        // The oldest beat is the control: it must be the one thing this
        // wrap's own answer did NOT carry, or the round trip below proves
        // nothing. The needle is the entry's own body, not the bare "beat
        // 00" prefix — the wrap's closing entry legitimately flushes a
        // stale, never-updated focus derived from that same prefix, and a
        // needle that matched it would make this control pass for the wrong
        // reason.
        let oldest_body = format!("beat 00 {}", "w".repeat(1500));
        let kept_chronology = session["chronology"].as_array().expect("a chronology");
        assert!(
            !kept_chronology.iter().any(|e| e["text"]
                .as_str()
                .unwrap_or_default()
                .contains(&oldest_body)),
            "the fixture is only a control if the oldest beat was really left out: {session}"
        );

        // The wrap took the run's key away, so the way back is read from a later
        // run of the same bot, which is how a bot reads its own past runs.
        let reader = booted(&jojobot, "gamma").await;
        let recalled = json_of(
            &jojobot
                .recall(Parameters(RecallArgs {
                    unreviewed: None,
                    roots: None,
                    details: None,
                    view: None,
                    inputs: None,
                    subject: Some(format!("session:{session_id}")),
                    kind: None,
                    parent: None,
                    answers_type: None,
                    fields: None,
                    expression: None,
                    scope: None,
                    order: None,
                    facts: None,
                    stood_for: None,
                    counted: None,
                    review_marks: None,
                    status: None,
                    prose: Some(true),
                    charter: None,
                    keys: None,
                    record_keys: None,
                    follow: None,
                    overdue: None,
                    near: None,
                    sid: Some(reader),
                    reship: None,
                    history: None,
                    history_record: None,
                    records: None,
                    history_most: None,
                    ticks: None,
                    ticks_offset: None,
                    offset: None,
                    limit: None,
                    values: None,
                    values_most: None,
                    built_on: None,
                    backing: None,
                    held: None,
                }))
                .await
                .expect("recall answers rather than failing the protocol"),
        );
        let prose = recalled["objects"][0]["prose"]
            .as_str()
            .expect("the session's own prose, asked for by name");
        assert!(
            prose.contains(&oldest_body),
            "the call the note names did not reach the entry the wrap answer left out: {prose}"
        );
    }

    /// A run that set no focus wraps on the story alone — nothing empty is
    /// folded in, and no blank line is left where a flush would have been.
    #[tokio::test]
    async fn wrapping_with_no_unpublished_focus_tells_the_story_alone() {
        let store = Arc::new(InMemorySessions::new());
        let jojobot = with_sessions(store.clone());
        make_bot(&jojobot, "gamma").await;
        let sid = booted(&jojobot, "gamma").await;

        let wrapped = json_of(
            &jojobot
                .wrap_session(Parameters(WrapSessionArgs {
                    story: "booted, found nothing to do".into(),
                    sid,
                }))
                .await
                .expect("wrap ok"),
        );
        // **Read off the chronology, which is the half the caller does not
        // hold.** The receipt says the entry landed; the record says what it
        // says, and with no focus to fold in it is the story alone.
        assert_eq!(
            wrapped["entry"]["text"],
            serde_json::Value::Null,
            "the story is not read back to the session that just told it: {wrapped}"
        );
        let chronology = wrapped["session"]["chronology"]
            .as_array()
            .expect("the record's own chronology");
        let closing = chronology.last().expect("the closing entry");
        assert_eq!(
            closing["text"], "booted, found nothing to do",
            "with nothing open to fold in, the closing entry is the story alone: {wrapped}"
        );
        assert_eq!(
            closing["closing_focus"],
            serde_json::Value::Null,
            "a run with no focus adds no field, not an empty one: {wrapped}"
        );
    }

    /// **A wrapped `sid` stays closed, and the bot behind it boots its next
    /// run.** Those are different questions and the answers have to differ: a
    /// `sid` names one run, and closed is terminal both ways for that record —
    /// while the identity outlives any run of it, so booting again is ordinary
    /// rather than a way back in.
    #[tokio::test]
    async fn a_wrapped_sid_stays_closed_while_its_bot_boots_the_next_run() {
        let client = NoAffinity::new();
        make_bot(&client.call(), "gamma").await;
        let first = booted(&client.call(), "gamma").await;

        client
            .call()
            .journal(Parameters(JournalArgs {
                request_id: None,
                working_on: None,
                entry: "the first run".into(),
                focus: None,
                sid: first.clone(),
            }))
            .await
            .expect("journal ok");
        let wrapped = json_of(
            &client
                .call()
                .wrap_session(Parameters(WrapSessionArgs {
                    story: "the first run is over".into(),
                    sid: first.clone(),
                }))
                .await
                .expect("wrap ok"),
        );
        let closed = wrapped["session"]["id"]
            .as_str()
            .expect("an id")
            .to_string();

        // Naming THAT session is blocked — you meant that record.
        let named = json_of(
            &client
                .call()
                .journal(Parameters(JournalArgs {
                    request_id: None,
                    working_on: None,
                    entry: "one more thing".into(),
                    focus: None,
                    sid: first.clone(),
                }))
                .await
                .expect("call ok"),
        );
        assert_eq!(
            named["status"], "blocked",
            "a closed session takes no more entries: {named}"
        );

        // Booting the BOT again starts its next run — the identity outlives the
        // run, and the door is where the name is given now.
        let second = booted(&client.call(), "gamma").await;
        let next = json_of(
            &client
                .call()
                .journal(Parameters(JournalArgs {
                    request_id: None,
                    working_on: None,
                    entry: "the second run".into(),
                    focus: None,
                    sid: second,
                }))
                .await
                .expect("journal ok"),
        );
        assert_ne!(
            next["session"],
            closed.as_str(),
            "a new run, not the closed one: {next}"
        );

        let all = client
            .sessions
            .sessions_of(&EntityId("bot:gamma".into()))
            .await
            .expect("list ok");
        assert_eq!(all.len(), 2, "two runs of one role: {all:?}");
        assert_eq!(
            all.iter().filter(|s| !s.state.is_terminal()).count(),
            1,
            "…and exactly one of them is open"
        );
    }

    /// **A wrap as a first write is the same bug, and it is always prose.** A
    /// story written for somebody with none of your context is never one short
    /// line, so this path was broken for every caller who wrapped without
    /// journalling first.
    #[tokio::test]
    async fn a_wrap_can_be_a_first_write_and_the_story_is_prose() {
        let store = Arc::new(InMemorySessions::new());
        let jojobot = with_sessions(store.clone());
        make_bot(&jojobot, "gamma").await;
        let sid = booted(&jojobot, "gamma").await;

        let story = "read the hand-off and found nothing to do.\n\nWrapping without a beat: the \
                     `dev` box was empty and there was no slice to build.";
        let body = json_of(
            &jojobot
                .wrap_session(Parameters(WrapSessionArgs {
                    story: story.into(),
                    sid,
                }))
                .await
                .expect("a wrap as a first write must not error"),
        );
        assert_eq!(body["session"]["state"], "wrapped");

        let live = store
            .sessions_of(&EntityId("bot:gamma".into()))
            .await
            .expect("list ok");
        assert_eq!(live.len(), 1);
        assert_eq!(
            live[0].entries[0].text,
            jojobot_domain::session::normalize_entry(story),
            "the story is the record — it must not be cut to fit a display field"
        );
    }

    /// **Wrapped is terminal both ways, through the surface.** Every session
    /// verb on a closed id comes back blocked, in the guards' one shape.
    #[tokio::test]
    async fn a_wrapped_session_refuses_every_further_write() {
        let store = Arc::new(InMemorySessions::new());
        let jojobot = with_sessions(store.clone());
        make_bot(&jojobot, "gamma").await;
        let sid = booted(&jojobot, "gamma").await;
        journal_entry(&jojobot, &sid, "read the hand-off").await;
        let name = run_name(&jojobot, &sid);
        jojobot
            .wrap_session(Parameters(WrapSessionArgs {
                story: "done".into(),
                sid: sid.clone(),
            }))
            .await
            .expect("wrap ok");

        let refused = |body: serde_json::Value, verb: &str| {
            assert_eq!(body["status"], "blocked", "{verb} must be blocked: {body}");
            assert_eq!(body["wrote"], false);
            let how = body["how_to_proceed"].as_str().expect("advice");
            // The wrap took the key away: this run ends its turn, and the
            // next holder starts a new agent from the runtime procedure.
            assert!(
                how.contains(name.as_str())
                    && how.contains("end the turn")
                    && how.contains("start a new agent for it")
                    && !how.contains("@document:")
                    && !how.contains("wrap_code"),
                "{verb} has to say why: {how}"
            );
            assert!(
                !how.contains("Journal"),
                "{verb} must not cite a Journal that is gone: {how}"
            );
        };
        refused(
            json_of(
                &jojobot
                    .journal(Parameters(JournalArgs {
                        request_id: None,
                        working_on: None,
                        entry: "one more thing".into(),
                        focus: None,
                        sid: sid.clone(),
                    }))
                    .await
                    .expect("call ok"),
            ),
            "journal",
        );
        refused(
            json_of(
                &jojobot
                    .amend_journal(Parameters(AmendJournalArgs {
                        entry: "actually".into(),
                        sid: sid.clone(),
                    }))
                    .await
                    .expect("call ok"),
            ),
            "amend_journal",
        );
        refused(
            json_of(
                &jojobot
                    .wrap_session(Parameters(WrapSessionArgs {
                        story: "done again".into(),
                        sid: sid.clone(),
                    }))
                    .await
                    .expect("call ok"),
            ),
            "wrap_session",
        );
    }

    /// **Wrapped is terminal for every write, not only the three session
    /// verbs.** `journal`, `amend_journal` and `wrap_session` already refuse
    /// through the store's own close/append check — this proves the rest of
    /// the surface, which carries a wrapped sid only for attribution, refuses
    /// too. Each write is proven to land BEFORE the wrap and refuse AFTER
    /// it, which is the pair that tells "this verb checks" from "this verb
    /// never worked". A read stays answered either side: it is attributed,
    /// never journalled.
    #[tokio::test]
    async fn a_wrapped_session_refuses_every_write_outside_the_session_surface() {
        let store = Arc::new(InMemorySessions::new());
        let jojobot = with_sessions(store.clone());
        make_bot(&jojobot, "gamma").await;
        let sid = booted(&jojobot, "gamma").await;

        let before = json_of(
            &jojobot
                .capture(Parameters(CaptureArgs {
                    sid: Some(sid.clone()),
                    ..capture_args("bot:gamma", "before the wrap")
                }))
                .await
                .expect("capture call ok"),
        );
        assert_ne!(
            before["status"], "blocked",
            "a write before wrap must land: {before}"
        );

        journal_entry(&jojobot, &sid, "read the hand-off").await;
        let name = run_name(&jojobot, &sid);
        jojobot
            .wrap_session(Parameters(WrapSessionArgs {
                story: "done".into(),
                sid: sid.clone(),
            }))
            .await
            .expect("wrap ok");

        let refused = |body: serde_json::Value, verb: &str| {
            assert_eq!(body["status"], "blocked", "{verb} must be blocked: {body}");
            assert_eq!(body["wrote"], false, "{verb}: {body}");
            let how = body["how_to_proceed"].as_str().expect("advice");
            // A different write surface cannot reopen the finished run.
            assert!(
                how.contains(name.as_str())
                    && how.contains("end the turn")
                    && how.contains("start a new agent for it")
                    && !how.contains("@document:")
                    && !how.contains("wrap_code"),
                "{verb} has to say why: {how}"
            );
        };

        refused(
            json_of(
                &jojobot
                    .capture(Parameters(CaptureArgs {
                        sid: Some(sid.clone()),
                        ..capture_args("bot:gamma", "after the wrap")
                    }))
                    .await
                    .expect("call ok"),
            ),
            "capture",
        );
        refused(
            json_of(
                &jojobot
                    .update_fact(Parameters(UpdateFactArgs {
                        sid: Some(sid.clone()),
                        ..update_args("bot:gamma#f1")
                    }))
                    .await
                    .expect("call ok"),
            ),
            "update_fact",
        );
        refused(
            json_of(
                &jojobot
                    .add_entity(Parameters(AddEntityArgs {
                        sid: Some(sid.clone()),
                        ..add_args("topic", "widgets", "Widgets")
                    }))
                    .await
                    .expect("call ok"),
            ),
            "add_entity",
        );
        refused(
            json_of(
                &jojobot
                    .put_document(Parameters(crate::memory::PutDocumentArgs {
                        request_id: None,
                        document: "document:homer".into(),
                        markdown: Some("# After the wrap\n".into()),
                        restore_to: None,
                        confirmed_by_user: None,
                        after: None,
                        provenance: None,
                        source: None,
                        source_ref: None,
                        recorded_at: None,
                        sid: Some(sid.clone()),
                    }))
                    .await
                    .expect("call ok"),
            ),
            "put_document",
        );
        refused(
            json_of(
                &jojobot
                    .archive_entity(Parameters(ArchiveEntityArgs {
                        request_id: None,
                        handle: "bot:gamma".into(),
                        reason: "test".into(),
                        restore: None,
                        sid: Some(sid.clone()),
                    }))
                    .await
                    .expect("call ok"),
            ),
            "archive_entity",
        );
        refused(
            json_of(
                &jojobot
                    .merge_entities(Parameters(MergeArgs {
                        request_id: None,
                        duplicate: "bot:gamma".into(),
                        survivor: "bot:gamma".into(),
                        reason: None,
                        recorded_at: None,
                        sid: Some(sid.clone()),
                    }))
                    .await
                    .expect("call ok"),
            ),
            "merge_entities",
        );
        refused(
            json_of(
                &jojobot
                    .rename_entity(Parameters(RenameEntityArgs {
                        request_id: None,
                        handle: "bot:gamma".into(),
                        to: "gamma2".into(),
                        parent: None,
                        recorded_at: None,
                        override_token: None,
                        override_reason: None,
                        sid: Some(sid.clone()),
                    }))
                    .await
                    .expect("call ok"),
            ),
            "rename_entity",
        );
        refused(
            json_of(
                &jojobot
                    .retract(Parameters(RetractArgs {
                        request_id: None,
                        address: "bot:gamma#f1".into(),
                        reason: None,
                        recorded_at: None,
                        sid: Some(sid.clone()),
                    }))
                    .await
                    .expect("call ok"),
            ),
            "retract",
        );
        refused(
            json_of(
                &jojobot
                    .update_entity(Parameters(UpdateEntityArgs {
                        reviewed: None,
                        request_id: None,
                        handle: "bot:gamma".into(),
                        name: None,
                        aliases: None,
                        source: None,
                        crm: None,
                        sets: None,
                        override_token: None,
                        override_reason: None,
                        sid: Some(sid.clone()),
                    }))
                    .await
                    .expect("call ok"),
            ),
            "update_entity",
        );
        refused(
            json_of(
                &jojobot
                    .set_charter(Parameters(SetCharterArgs {
                        request_id: None,
                        bot: "bot:gamma".into(),
                        prose: "a new charter".into(),
                        sid: Some(sid.clone()),
                    }))
                    .await
                    .expect("call ok"),
            ),
            "set_charter",
        );
        refused(
            json_of(
                &jojobot
                    .post_message(Parameters(PostMessageArgs {
                        request_id: None,
                        to: "gamma".into(),
                        body: "hi".into(),
                        sid: sid.clone(),
                        subject: None,
                        in_reply_to: None,
                        supersedes: None,
                    }))
                    .await
                    .expect("call ok"),
            ),
            "post_message",
        );
        refused(
            json_of(
                &jojobot
                    .mark_processed(Parameters(MarkProcessedArgs {
                        message_id: "whatever".into(),
                        sid: Some(sid.clone()),
                        ..Default::default()
                    }))
                    .await
                    .expect("call ok"),
            ),
            "mark_processed",
        );
        refused(
            json_of(
                &jojobot
                    .declare_type(Parameters(DeclareTypeArgs {
                        must: None,
                        request_id: None,
                        override_token: None,
                        override_reason: None,
                        name: "whatever".into(),
                        fields: Vec::new(),
                        sid: Some(sid.clone()),
                    }))
                    .await
                    .expect("call ok"),
            ),
            "declare_type",
        );

        // The wrap took the key away, so a read that carries it is refused
        // like every other call — and the same read with no session still
        // answers, which is what keeps the refusal from reading as an outage.
        let with_the_old_key = json_of(
            &jojobot
                .recall(Parameters(RecallArgs {
                    sid: Some(sid.clone()),
                    ..recall_args("bot:gamma")
                }))
                .await
                .expect("recall answers rather than failing the protocol"),
        );
        assert_eq!(
            with_the_old_key["status"], "blocked",
            "a read under a key the wrap ended must be refused: {with_the_old_key}"
        );
        let anonymous = json_of(
            &jojobot
                .recall(Parameters(RecallArgs {
                    sid: None,
                    ..recall_args("bot:gamma")
                }))
                .await
                .expect("recall answers rather than failing the protocol"),
        );
        assert_ne!(
            anonymous["status"], "blocked",
            "a read with no session must still answer: {anonymous}"
        );
    }

    /// **Every write that reaches this list, not the list somebody wrote by
    /// hand.** `update_entity` carried a wrapped sid to a write for one whole
    /// slice because the test above named eleven verbs somebody chose, and a
    /// twelfth verb outside that choice was never asked. This reads the
    /// SERVED surface — the same list
    /// [`crate::surface::the_tool_surface_is_exactly_this_list`] pins — and
    /// requires every verb on it to be named in exactly one of the two lists
    /// below. A verb in neither fails the case: a new write verb that
    /// forgets the guard, or forgets to be named here, fails closed instead
    /// of passing silently.
    ///
    /// `WRITES` are proven refused above, in this test or its sibling
    /// (`journal`, `amend_journal` and `wrap_session` refuse through the
    /// store's own close/append check, proven by
    /// `a_wrapped_session_refuses_every_further_write`; the rest are proven
    /// by `a_wrapped_session_refuses_every_write_outside_the_session_surface`,
    /// directly above). `READS` stay answered on a wrapped sid because a
    /// read is attributed and never journalled — `start_here` is the boot
    /// door and out of scope for this rule, so it is named here rather than
    /// left to fall through unclassified.
    const WRITES: &[&str] = &[
        "add_entity",
        "amend_journal",
        "archive_entity",
        "capture",
        "declare_type",
        "journal",
        "mark_processed",
        "merge_entities",
        "post_message",
        "put_document",
        "rename_entity",
        "retract",
        "set_charter",
        "update_entity",
        "update_fact",
        "wrap_session",
    ];
    const READS: &[&str] = &[
        "list_entities",
        "list_runs",
        "list_sent",
        "ping",
        "read_document",
        "read_mailbox",
        "read_message",
        "recall",
        "search",
        "start_here",
    ];

    #[test]
    fn every_served_verb_is_named_as_a_write_or_a_read() {
        let tools = crate::Jojobot::tool_router().list_all();
        assert!(!tools.is_empty(), "the served surface named no verbs");
        for tool in &tools {
            let name = tool.name.as_ref();
            assert!(
                WRITES.contains(&name) || READS.contains(&name),
                "{name} is served but is named in neither WRITES nor READS — a new write \
                 verb has to gain the wrapped guard and a line here, or a new read verb \
                 has to be named in READS",
            );
        }
    }

    /// **The description that calls a wrapped run terminal names the
    /// `wrap_code` in the same sentence**, because a wrap hands one back and the
    /// run it closed takes one last change through it.
    #[test]
    fn the_description_names_the_wrap_code_where_it_calls_a_wrap_terminal() {
        let tools = crate::Jojobot::tool_router().list_all();
        let wrap = tools
            .iter()
            .find(|t| t.name == "wrap_session")
            .expect("wrap_session is served");
        let description = wrap.description.as_deref().unwrap_or_default();
        let at = description
            .find("terminal both ways")
            .expect("the description says a wrapped run is terminal");
        let sentence = description[at..]
            .split(", and a later")
            .next()
            .expect("a clause");
        assert!(
            sentence.contains("wrap_code"),
            "the exception rides in the sentence that states the rule: {sentence}"
        );
    }

    /// Wrapping one session leaves every other one running: a wrap reaches
    /// exactly the run its handle addresses — the session it closes, the story
    /// it tells, and nothing else. Closing somebody else's run must leave this
    /// one's card, tally and chronology exactly where they were.
    #[tokio::test]
    async fn wrapping_another_session_leaves_this_one_running() {
        let store = Arc::new(InMemorySessions::new());
        let jojobot = with_sessions(store.clone());
        make_bot(&jojobot, "gamma").await;

        // Somebody else's session, on the same board.
        let theirs = store
            .begin(NewSession {
                timezone: None,
                bot: EntityId("bot:delta".into()),
                sid: Sid("d001".into()),
                focus: "their run".into(),
                started_at: jiff::Timestamp::now(),
                started_on: None,
                id: None,
                key_hash: None,
            })
            .await
            .expect("begin ok");
        store
            .append(
                &theirs.id,
                NewEntry::manual("their beat", jiff::Timestamp::now(), None),
            )
            .await
            .expect("append ok");

        let sid = booted(&jojobot, "gamma").await;
        let mine = journal_entry(&jojobot, &sid, "my first beat").await;
        let my_id = mine["session"].as_str().expect("a session id").to_string();

        jojobot
            .wrap_session(Parameters(WrapSessionArgs {
                story: "wrapping theirs".into(),
                sid: as_run(&jojobot, "delta", &theirs.id),
            }))
            .await
            .expect("wrap ok");

        // My next beat continues MY session rather than minting a second card.
        journal_entry(&jojobot, &sid, "my second beat").await;
        let live = store
            .sessions_of(&EntityId("bot:gamma".into()))
            .await
            .expect("list ok");
        assert_eq!(live.len(), 1, "one card for this run, not two: {live:?}");
        assert_eq!(live[0].id.as_str(), my_id);
        assert_eq!(
            live[0].entries.len(),
            2,
            "…and it kept accruing: {:?}",
            live[0].entries
        );
    }

    /// **A retried wrap finishes what the first one started.** The close is the
    /// step most likely to fail transiently, and by then the story is already in
    /// the chronology AND the operator's Journal — so the only move left, wrap
    /// again, told the story twice in both places.
    ///
    /// The ordering is deliberately unchanged: the story reaches the session's
    /// own record first, so a failure after it loses nothing. What changed is
    /// that each write asks whether its own half is already done.
    #[tokio::test]
    async fn a_wrap_retried_after_a_failed_close_tells_the_story_once() {
        let (jojobot, store, _memory, sid) = refusing_close().await;
        journal_entry(&jojobot, &sid, "read the hand-off").await;

        let story = "built the thing; the close is what failed";
        let wrap = || {
            jojobot.wrap_session(Parameters(WrapSessionArgs {
                story: story.into(),
                sid: sid.clone(),
            }))
        };
        assert!(
            wrap().await.is_err(),
            "the close refused, so the wrap failed"
        );

        // The retry, with the close working this time.
        store.allow_close();
        let second = json_of(&wrap().await.expect("the retry must land"));
        assert_eq!(second["session"]["state"], "wrapped");

        let live = store
            .inner
            .sessions_of(&EntityId("bot:gamma".into()))
            .await
            .expect("list ok");
        // **Counted as occurrences, not as whole entries.** A wrap folds the
        // session's unpublished focus into the story, so the closing entry is
        // the story plus that line — the guard is about telling the story once,
        // not about the entry equalling it.
        assert_eq!(
            live[0]
                .entries
                .iter()
                .filter(|e| e.text.contains(story))
                .count(),
            1,
            "the story is told once in the chronology: {:?}",
            live[0].entries
        );
    }

    /// **A retry tells a story that names nothing once.** The sessions port is
    /// wrapped in the mention wrapper, as the served stack wraps it, so a handle
    /// that names nothing reads back as `@thing:omega (no such handle)` and is
    /// not equal to the story as it was sent. The guard looked for the story as
    /// sent, did not find it, and told it a second time.
    #[tokio::test]
    async fn a_wrap_retried_over_a_mention_that_names_nothing_tells_the_story_once() {
        use super::super::testing::refusing_close_mentioned;
        let (jojobot, store, _memory, sid) = refusing_close_mentioned().await;
        journal_entry(&jojobot, &sid, "read the hand-off").await;

        let story = "looked at @thing:omega and found nothing";
        let wrap = || {
            jojobot.wrap_session(Parameters(WrapSessionArgs {
                story: story.into(),
                sid: sid.clone(),
            }))
        };
        assert!(
            wrap().await.is_err(),
            "the close refused, so the wrap failed"
        );

        store.allow_close();
        let second = json_of(&wrap().await.expect("the retry must land"));
        assert_eq!(second["session"]["state"], "wrapped");

        // Read through the wrapped port: the run is stored under its bot's
        // badge, which the bare store is not asked by handle.
        let live = jojobot
            .sessions
            .sessions_of(&EntityId("bot:gamma".into()))
            .await
            .expect("list ok");
        assert_eq!(
            live[0]
                .entries
                .iter()
                .filter(|e| e.closing && e.text.contains("found nothing"))
                .count(),
            1,
            "the story is told once in the chronology: {:?}",
            live[0].entries
        );
    }

    /// **A retry finishes what the first attempt started, wherever the story now
    /// sits.** The chronology half of the guard looked only at the newest entry,
    /// so anything written between the failed close and the retry — a journal
    /// entry saying the wrap failed, which is the natural thing to write — pushed
    /// the story off the tail and the retry told it a second time.
    #[tokio::test]
    async fn a_wrap_retried_after_an_intervening_entry_tells_the_story_once() {
        let (jojobot, store, _memory, sid) = refusing_close().await;
        journal_entry(&jojobot, &sid, "read the hand-off").await;

        let story = "built the thing; the close is what failed";
        let wrap = || {
            jojobot.wrap_session(Parameters(WrapSessionArgs {
                story: story.into(),
                sid: sid.clone(),
            }))
        };
        assert!(
            wrap().await.is_err(),
            "the close refused, so the wrap failed"
        );

        // The natural next beat: saying so. It is now the tail, not the story.
        journal_entry(&jojobot, &sid, "the wrap failed at the close — retrying").await;

        store.allow_close();
        let second = json_of(&wrap().await.expect("the retry must land"));
        assert_eq!(second["session"]["state"], "wrapped");

        let live = store
            .inner
            .sessions_of(&EntityId("bot:gamma".into()))
            .await
            .expect("list ok");
        // **Counted as occurrences, not as whole entries.** A wrap folds the
        // session's unpublished focus into the story, so the closing entry is
        // the story plus that line — the guard is about telling the story once,
        // not about the entry equalling it.
        assert_eq!(
            live[0]
                .entries
                .iter()
                .filter(|e| e.text.contains(story))
                .count(),
            1,
            "the story is told once in the chronology: {:?}",
            live[0].entries
        );
    }

    /// **A new run of `bot` that claims `role` at the door**, and its sid.
    async fn claiming(jojobot: &Jojobot, bot: &str, role: &str) -> String {
        let booted = json_of(
            &jojobot
                .start_here(Parameters(OrientArgs {
                    agent: None,
                    request_id: None,
                    compacted: None,
                    claim: Some(role.into()),
                    timezone: None,
                    bot: Some(bot.into()),
                    brief: None,
                    skill: None,
                    section: None,
                    resume: Some("new".into()),
                    sid: None,
                    today: None,
                    ask_for_code: None,
                    challenge: None,
                    code: None,
                    offer_code: None,
                }))
                .await
                .expect("start_here ok"),
        );
        assert_eq!(booted["session"]["claim"]["status"], "taken", "{booted}");
        sid_of(&booted).expect("a handle")
    }

    async fn wrapped(jojobot: &Jojobot, sid: String) -> serde_json::Value {
        json_of(
            &jojobot
                .wrap_session(Parameters(WrapSessionArgs {
                    story: "done with the dispatch for now".into(),
                    sid,
                }))
                .await
                .expect("wrap ok"),
        )
    }

    mod role_release;
}
