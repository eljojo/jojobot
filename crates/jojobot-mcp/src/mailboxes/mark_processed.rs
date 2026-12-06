//! `mark_processed` — Retire a message once it has actually been acted on.
//!
//! One verb, one file: its arguments, the description a caller reads,
//! and an entrypoint that chains the systems below it.

mod descriptions;

use super::*;

mod many;

/// Arguments to `mark_processed`.
#[derive(Debug, Default, serde::Deserialize, schemars::JsonSchema)]
pub struct MarkProcessedArgs {
    /// The message's id, exactly as `read_mailbox` returned it. Send this or
    /// `message_ids`, one of them.
    #[serde(default)]
    pub(crate) message_id: String,
    /// **Many messages closed in one call**, each id exactly as `read_mailbox`
    /// returned it, up to 200. **All or nothing for a refusal**: an id that names
    /// nothing, that is in another box or that cannot be read refuses the whole
    /// call, names that id and closes none. **All chosen messages close together.**
    /// If the store cannot finish the call, send the same call again.
    /// A message already processed is not an error and is
    /// left as it is, counted under `already_processed`. `notes` is recorded on
    /// every message the call closes. Not beside `quarantine`.
    #[serde(default)]
    pub(crate) message_ids: Option<Vec<String>>,
    /// What happened — including a failure. Optional, one plain line.
    ///
    /// Write `@kind:slug` to link to something that already exists, e.g.
    /// `@person:milhouse` — stored as the name that does not move, served as
    /// the handle that thing wears today, even after a rename.
    /// Use `@<collection>/<N>` to link the member holding N; a missing number
    /// is kept as written and marked unresolved on read.
    /// A note is one plain line, so no code is literal in it: one with a
    /// backtick or a line break is refused and nothing is written.
    ///
    /// Write the outcome you actually have: a note longer than the record holds is
    /// CUT to fit and says so (a trailing ellipsis, and a delta naming what was
    /// stored), never refused, because the verb that retires a message will not
    /// fail over the length of its own record.
    #[serde(default)]
    pub(crate) notes: Option<String>,
    /// **Your session id**, exactly as the boot door returned it. Pass it on
    /// every call — it is what tells jojobot which bot is asking, and a retire
    /// or a quarantine acts on the box that bot owns, so a call with none is
    /// refused.
    #[serde(default)]
    pub(crate) sid: Option<String>,
    /// **A name of your choosing for this write**, up to 128 bytes.
    /// **Send it on the first call of the write**, because a call sent without
    /// one cannot be repeated safely. If an answer is lost, send the
    /// same call again with the same `request_id`: if
    /// the first call wrote, you get its receipt back marked `repeat` and nothing
    /// is written a second time, so the message is retired once. It needs a `sid`, and a call that
    /// wrote nothing spends no id.
    // Read by the dispatch from the raw arguments, before the verb runs; the field
    // is here so the verb publishes the argument.
    #[allow(dead_code)]
    #[serde(default)]
    pub(crate) request_id: Option<String>,
    /// **Quarantine this message instead of retiring it — a decision, not
    /// damage.** Give the reason here and the message becomes unreadable from
    /// every future delivery, exactly like storage damage, except the refusal
    /// names who decided and why instead of asking for repair. Only your own
    /// mail: naming a message sitting in another box is refused, and nothing
    /// is written. **A processed message is never quarantined**: it is an
    /// archive and stays readable, and the call is refused. Mutually exclusive
    /// with `notes` — a quarantine records no
    /// processing outcome, because none happened.
    #[serde(default)]
    pub(crate) quarantine: Option<String>,
}

/// Retire a message once it has actually been acted on.
#[tool_router(router = mark_processed_router, vis = "pub(crate)")]
impl Jojobot {
    #[tool]
    #[doc = descriptions::description!()]
    // TEMPORARY(9.3.6) `q-936-answer-s6-post-verb-joins-as-layers` off the composer, mark_processed.
    pub(crate) async fn mark_processed(
        &self,
        Parameters(args): Parameters<MarkProcessedArgs>,
    ) -> Result<CallToolResult, McpError> {
        // Refused here, before anything is written — see
        // [`Jojobot::attributable`].
        if let Err(refused) = self.attributable_for_write(args.sid.as_deref()).await {
            return Ok(refused);
        }
        // **The run this change is recorded under**, by its public name, and the
        // moment on the server's own clock.
        let run = match self.acting_run(args.sid.as_deref()) {
            Ok(run) => run,
            Err(refused) => return Ok(refused),
        };
        let acting = jojobot_domain::mailbox::Acting {
            session: run.as_deref(),
            at: self.clock().now(),
        };
        let one = args.message_id.trim();
        let id = match (one.is_empty(), args.message_ids.as_deref()) {
            (false, None) => MessageId(one.to_string()),
            (true, Some(many)) => return self.close_many(&args, many, acting).await,
            _ => {
                return Ok(misused(
                    "Nothing was written: send `message_id` for one message or `message_ids` \
                     for many, one of the two and not both.",
                ));
            }
        };
        // **Mail in a person's box is moved by that person alone.** Neither the
        // retirement nor the quarantine below is asked of a bot, whoever wrote
        // the message: retiring one would tell its writer, and anyone else who
        // asked after it, that the person had dealt with it. Asked before
        // either branch so no path reaches the store first.
        let located = self
            .mailboxes
            .message_by_id(&id)
            .await
            .map_err(mailbox_error)?;
        if let Some(refused) = self
            .privacy_refusal(&id, located.as_ref())
            .await
            .map_err(mailbox_error)?
        {
            return Ok(refused);
        }
        // **A blank reason is refused, never read as absent.** `notes` may be
        // blank-is-absent because leaving it off retires the message anyway.
        // A quarantine is a decision that needs its reason: reading a blank one
        // as "no quarantine" retired a message nobody had handled, with
        // whatever `notes` rode along.
        let quarantine_reason = args.quarantine.as_deref().map(str::trim);
        if quarantine_reason.is_some_and(str::is_empty) {
            return Ok(misused(
                "Nothing was written: `quarantine` was sent blank, and a quarantine records a \
                 decision, so it needs the reason. Send the reason in `quarantine`, or leave \
                 `quarantine` off to retire the message with `notes` instead.",
            ));
        }
        if let Some(reason) = quarantine_reason {
            // **The two are mutually exclusive, and the pair is refused rather
            // than one half dropped.** A quarantine records no processing
            // outcome, so `notes` beside it has nowhere to go; taking the
            // quarantine and losing the text without a word would cost the
            // caller what it wrote and teach it nothing.
            if args
                .notes
                .as_deref()
                .map(str::trim)
                .is_some_and(|notes| !notes.is_empty())
            {
                return Ok(misused(
                    "Nothing was written: `quarantine` and `notes` were both sent, and a \
                     quarantine records no outcome, so there is nowhere to keep the notes. Send \
                     `quarantine` alone to set the message aside, or `notes` alone to retire it \
                     with the outcome.",
                ));
            }
            let mine = match self.my_box(args.sid.as_deref()).await {
                Ok(mine) => mine,
                Err(refused) => return Ok(refused),
            };
            return match jojobot_domain::request::armed(jojobot_domain::log::claims::job::within(
                self.mail_job(args.sid.as_deref()),
                self.mailboxes.quarantine(&id, &mine.name, reason, acting),
            ))
            .await
            {
                Ok(quarantined) => {
                    self.beat("quarantine", quarantined.id.as_str(), args.sid.as_deref())
                        .await;
                    let mut body = quarantine_receipt_json(&quarantined);
                    crate::changed::note_changed(
                        &mut body,
                        match &located {
                            Some(before) => crate::changed::Changed::value(
                                quarantined.id.as_str(),
                                crate::changed::STATE,
                                Some(before.state.as_token()),
                                Some(mailbox::QUARANTINE_STATE_TOKEN),
                            ),
                            None => crate::changed::Changed::not_read(),
                        },
                    );
                    receipt_answer(body)
                }
                Err(e) => mailbox_declined(e),
            };
        }
        // What the caller asked to record, blank-is-absent.
        let asked = args
            .notes
            .as_deref()
            .map(str::trim)
            .filter(|n| !n.is_empty());
        // **The same box the quarantine above resolves**: mail is finished by
        // the bot whose box it is in, and by nobody else.
        let mine = match self.my_box(args.sid.as_deref()).await {
            Ok(mine) => mine,
            Err(refused) => return Ok(refused),
        };
        match jojobot_domain::request::armed(jojobot_domain::log::claims::job::within(
            self.mail_job(args.sid.as_deref()),
            self.mailboxes
                .mark_processed(&id, &mine.name, args.notes.as_deref(), acting),
        ))
        .await
        {
            Ok(processed) => {
                self.beat("mark_processed", processed.id.as_str(), args.sid.as_deref())
                    .await;
                let mut body = message_receipt_json(
                    &processed,
                    Some(
                        "you had this body from the read that handed it to you. read_message \
                         returns it, and a processed message comes back unchanged — processed \
                         is terminal",
                    ),
                );
                // **The caller read this message a moment ago**, so its
                // subject and its opening line are not restated: the answer
                // confirms the id, the state and the notes. `read_message`
                // still returns both.
                if let Some(object) = body.as_object_mut() {
                    object.remove("subject");
                    object.remove("body_head");
                }
                // **The cut is a substitution, announced the way every
                // other one is.** It had a flag of its own, so a caller who
                // had learnt to read `delta` for what jojobot changed had
                // to learn a second field for this one verb.
                //
                // **Only a record this call OFFERED can have been cut.**
                // Both stores carry a pre-existing note forward when the
                // caller supplies none, and nothing gates re-processing, so
                // comparing unconditionally made a second call report a cut
                // of a record it never sent.
                crate::answer::write_legacy_layers(
                    &mut body,
                    crate::answer::delta_layers(
                        crate::answer::Difference::between(
                            "notes",
                            asked,
                            processed.notes.as_deref().unwrap_or(""),
                        )
                        .into_iter()
                        .collect(),
                        crate::answer::compose::Tier::Medium,
                        "recall",
                    ),
                );
                crate::answer::note_postcondition(
                    &mut body,
                    what_a_retirement_left_standing(&processed),
                );
                crate::changed::note_changed(
                    &mut body,
                    match &located {
                        Some(before) => crate::changed::Changed::value(
                            processed.id.as_str(),
                            crate::changed::STATE,
                            Some(before.state.as_token()),
                            Some(processed.state.as_token()),
                        )
                        .and(crate::changed::Changed::text(
                            processed.id.as_str(),
                            crate::changed::NOTES,
                            None,
                            before.notes.as_deref(),
                            processed.notes.as_deref(),
                        )),
                        None => crate::changed::Changed::not_read(),
                    },
                );
                receipt_answer(body)
            }
            // Both misses here are answers, not failures: an id that names
            // nothing, and an id naming a card jojobot cannot read. They stay
            // different answers — one is repairable by a better id, the other
            // only by a person on the board — in the guards' one shape.
            Err(e) => mailbox_declined(e),
        }
    }
}

/// **What a caller's own retirement did to the message.**
///
/// ⚠️ **`processed` is terminal and it is an archive.** The message is not
/// deleted — this rail has no verb that deletes anything — and it stays
/// readable from any box, because reading history moves nothing. A caller that
/// believes a retirement throws work away handles the next one differently.
///
/// The outcome record is named only when this call carries one, so the line
/// does not claim an account that was never written.
/// The receipt for a deliberate quarantine — never `message_receipt_json`,
/// because the row it describes is now unreadable: there is no body to elide,
/// only the decision and who made it.
fn quarantine_receipt_json(quarantined: &mailbox::Quarantined) -> serde_json::Value {
    serde_json::json!({
        "id": quarantined.id.as_str(),
        "mailbox": quarantined.mailbox.as_str(),
        "state": mailbox::QUARANTINE_STATE_TOKEN,
        "quarantined_by": quarantined.by,
        "quarantine_reason": quarantined.reason,
        "quarantined_at": quarantined.at.to_string(),
    })
}

fn what_a_retirement_left_standing(processed: &Message) -> String {
    // **A final state the store left as it was** is named as it stands: this call
    // retired nothing. Which states are final is the state's own question
    // (`is_unprocessed`), the one the other two closing consumers ask.
    if processed.state != mailbox::MessageState::Processed && !processed.state.is_unprocessed() {
        return format!(
            "{} is {}, a final state, and nothing was written. It stays as it is: \
             read_message returns it.",
            processed.id.as_str(),
            processed.state.as_token(),
        );
    }
    let recorded = match processed.notes.as_deref() {
        Some(_) => " Your outcome record is stored on it.",
        None => "",
    };
    format!(
        "{} is processed, which is the last state on this rail. It is archived and not deleted: \
         it stays readable, and a read of it moves nothing.{recorded}",
        processed.id.as_str(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::*;
    use crate::mailboxes::read_message::ReadMessageArgs;
    use crate::mailboxes::testing::*;

    /// The same, for the terminal verb — whose caller got the body from the
    /// read that handed it to them.
    #[tokio::test]
    async fn processing_receipts_without_shipping_the_body_back() {
        let jojobot = mailbox_handler();
        make_box(&jojobot, "inbox").await;
        let posted = send(&jojobot, "inbox", "epsilon", "the shipment landed at dawn").await;

        let body = json_of(
            &jojobot
                .mark_processed(Parameters(MarkProcessedArgs {
                    request_id: None,
                    message_id: posted["id"].as_str().expect("an id").to_string(),
                    notes: Some("filed under shipments".into()),
                    sid: Some(as_bot(&jojobot, "inbox")),
                    quarantine: None,
                    message_ids: None,
                }))
                .await
                .expect("mark_processed ok"),
        );
        assert_eq!(
            body["state"], "processed",
            "the proof that matters: it moved"
        );
        assert_eq!(
            body["notes"], "filed under shipments",
            "…and what was recorded"
        );
        assert!(body["body"].is_null());
        assert_eq!(body["body_elided"], true);
        assert_eq!(body["body_bytes"], "the shipment landed at dawn".len());
        assert!(
            body["how_to_read"]
                .as_str()
                .expect("a pointer")
                .contains("read_message")
        );
    }

    /// **Retiring a message names the state it moved through and the notes it
    /// stored by their size** (card 1333). A message already read moves from
    /// `read`; processing the same message again with the same notes changes
    /// nothing; a retirement that stores no notes has no notes entry.
    #[tokio::test]
    async fn retiring_a_message_names_the_state_and_the_notes() {
        let jojobot = mailbox_handler();
        make_box(&jojobot, "inbox").await;
        let sid = as_bot(&jojobot, "inbox");
        let process = |id: String, notes: Option<&str>| {
            let (jojobot, sid) = (&jojobot, sid.clone());
            let notes = notes.map(str::to_string);
            async move {
                json_of(
                    &jojobot
                        .mark_processed(Parameters(MarkProcessedArgs {
                            request_id: None,
                            message_id: id,
                            notes,
                            sid: Some(sid),
                            quarantine: None,
                            message_ids: None,
                        }))
                        .await
                        .expect("mark_processed ok"),
                )
            }
        };

        let first = send(&jojobot, "inbox", "epsilon", "the first crate").await;
        let id = first["id"].as_str().expect("an id").to_string();
        let done = process(id.clone(), Some("filed under crates")).await;
        let changed = done["changed"]
            .as_array()
            .unwrap_or_else(|| panic!("a list of changes: {done}"));
        assert_eq!(changed.len(), 2, "{done}");
        assert_eq!(changed[0]["on"], id.as_str(), "{done}");
        assert_eq!(changed[0]["what"], "state", "{done}");
        assert_eq!(changed[0]["from"], "new", "{done}");
        assert_eq!(changed[0]["to"], "processed", "{done}");
        assert_eq!(changed[1]["on"], id.as_str(), "{done}");
        assert_eq!(changed[1]["what"], "notes", "{done}");
        assert!(changed[1].get("bytes_before").is_none(), "{done}");
        assert_eq!(
            changed[1]["bytes_after"],
            "filed under crates".len(),
            "{done}"
        );
        assert!(changed[1].get("to").is_none(), "no words come back: {done}");

        let again = process(id.clone(), Some("filed under crates")).await;
        assert_eq!(again["changed"], "nothing", "{again}");

        let second = send(&jojobot, "inbox", "epsilon", "the second crate").await;
        let id = second["id"].as_str().expect("an id").to_string();
        jojobot
            .read_message(Parameters(ReadMessageArgs {
                history: None,
                message_id: id.clone(),
                sid: Some(sid.clone()),
            }))
            .await
            .expect("read_message ok");
        let bare = process(id.clone(), None).await;
        let changed = bare["changed"]
            .as_array()
            .unwrap_or_else(|| panic!("a list of changes: {bare}"));
        assert_eq!(changed.len(), 1, "{bare}");
        assert_eq!(changed[0]["what"], "state", "{bare}");
        assert_eq!(changed[0]["from"], "read", "{bare}");
        assert_eq!(changed[0]["to"], "processed", "{bare}");
    }

    /// **A note with a backtick is refused and nothing is written**: the message
    /// stays in `new`, and the same call with a plain note retires it.
    #[tokio::test]
    async fn a_note_with_a_backtick_is_refused_and_the_message_stays_waiting() {
        let jojobot = mailbox_handler();
        make_box(&jojobot, "inbox").await;
        let sid = as_bot(&jojobot, "inbox");
        let sent = send(&jojobot, "inbox", "epsilon", "the first crate").await;
        let id = sent["id"].as_str().expect("an id").to_string();
        let process = |notes: &str| {
            let args = MarkProcessedArgs {
                request_id: None,
                message_id: id.clone(),
                notes: Some(notes.to_string()),
                sid: Some(sid.clone()),
                quarantine: None,
                message_ids: None,
            };
            let jojobot = &jojobot;
            async move {
                json_of(
                    &jojobot
                        .mark_processed(Parameters(args))
                        .await
                        .expect("mark_processed ok"),
                )
            }
        };
        let refused = process("filed under `crates`").await;
        assert_eq!(refused["status"], "blocked", "{refused}");
        assert_eq!(refused["wrote"], false, "{refused}");
        let waiting = counts(&jojobot, "inbox").await;
        assert_eq!(waiting["counts"]["new"], 1, "{waiting}");
        assert_eq!(waiting["counts"]["processed"], 0, "{waiting}");

        let plain = process("filed under crates").await;
        assert_ne!(plain["status"], "blocked", "{plain}");
        let done = counts(&jojobot, "inbox").await;
        assert_eq!(done["counts"]["processed"], 1, "{done}");
    }

    /// **A quarantine receipt past the ceiling is served whole and says it is
    /// over.** The reason has no cap and the receipt serves it, so a long one
    /// carries `over_budget`, keeps every character and still sets the message
    /// aside. A short reason carries no such key.
    #[tokio::test]
    async fn a_quarantine_with_a_reason_past_the_ceiling_is_served_over_budget() {
        let jojobot = mailbox_handler();
        make_box(&jojobot, "inbox").await;
        let sid = as_bot(&jojobot, "inbox");
        let short = "the count cannot be trusted".to_string();
        let long = "x".repeat(jojobot_domain::text::ANSWER_CEILING + 1_000);

        let mut receipts = Vec::new();
        for reason in [&short, &long] {
            let target = send(&jojobot, "inbox", "epsilon", "a crate").await;
            let id = target["id"].as_str().expect("an id").to_string();
            let receipt = json_of(
                &jojobot
                    .mark_processed(Parameters(MarkProcessedArgs {
                        request_id: None,
                        message_id: id.clone(),
                        notes: None,
                        sid: Some(sid.clone()),
                        quarantine: Some(reason.clone()),
                        message_ids: None,
                    }))
                    .await
                    .expect("quarantining is an answer"),
            );
            receipts.push((id, receipt));
        }

        let (_, control) = &receipts[0];
        assert!(control.get("over_budget").is_none(), "{control}");
        let (id, over) = &receipts[1];
        assert_eq!(over["quarantine_reason"].as_str(), Some(long.as_str()));
        assert!(
            over["over_budget"].as_u64().unwrap_or(0) > jojobot_domain::text::ANSWER_CEILING as u64,
            "a receipt past the ceiling says how big it is: {}",
            over["over_budget"]
        );
        let counted = counts(&jojobot, "inbox").await;
        assert!(
            counted["quarantined"]["ids"]
                .as_array()
                .is_some_and(|ids| ids.iter().any(|held| held == id.as_str())),
            "the message is set aside: {counted}"
        );
    }

    /// **A quarantine names the state the message left**, to `quarantined`
    /// (card 1333), and writes no notes entry: a quarantine records none.
    #[tokio::test]
    async fn a_quarantine_names_the_state_it_left() {
        let jojobot = mailbox_handler();
        make_box(&jojobot, "inbox").await;
        let target = send(&jojobot, "inbox", "epsilon", "the third crate").await;
        let id = target["id"].as_str().expect("an id").to_string();

        let receipt = json_of(
            &jojobot
                .mark_processed(Parameters(MarkProcessedArgs {
                    request_id: None,
                    message_id: id.clone(),
                    notes: None,
                    sid: Some(as_bot(&jojobot, "inbox")),
                    quarantine: Some("the count cannot be trusted".into()),
                    message_ids: None,
                }))
                .await
                .expect("quarantining is an answer"),
        );
        let changed = receipt["changed"]
            .as_array()
            .unwrap_or_else(|| panic!("a list of changes: {receipt}"));
        assert_eq!(changed.len(), 1, "{receipt}");
        assert_eq!(changed[0]["on"], id.as_str(), "{receipt}");
        assert_eq!(changed[0]["what"], "state", "{receipt}");
        assert_eq!(changed[0]["from"], "new", "{receipt}");
        assert_eq!(changed[0]["to"], "quarantined", "{receipt}");
    }

    /// **Retiring a message confirms the move and does not restate the
    /// message.** The caller read it a moment ago, so its subject and its
    /// opening line are what it already holds. The id, the state and the
    /// notes are what the call changed.
    ///
    /// Paired with the same message read back through `read_message`, which
    /// still carries both: the receipt left them out and the record did not
    /// lose them.
    #[tokio::test]
    async fn retiring_a_message_does_not_restate_its_subject_or_its_opening_line() {
        let jojobot = mailbox_handler();
        make_box(&jojobot, "inbox").await;
        let posted = send_titled(
            &jojobot,
            "inbox",
            "epsilon",
            Some("the shipment"),
            "it landed at dawn",
        )
        .await;
        let id = posted["id"].as_str().expect("an id").to_string();

        let body = json_of(
            &jojobot
                .mark_processed(Parameters(MarkProcessedArgs {
                    request_id: None,
                    message_id: id.clone(),
                    notes: Some("filed".into()),
                    sid: Some(as_bot(&jojobot, "inbox")),
                    quarantine: None,
                    message_ids: None,
                }))
                .await
                .expect("mark_processed ok"),
        );
        assert_eq!(body["id"], id.as_str(), "{body}");
        assert_eq!(body["state"], "processed", "{body}");
        assert_eq!(body["notes"], "filed", "{body}");
        for restated in ["subject", "body_head"] {
            assert!(
                body.get(restated).is_none(),
                "the receipt restates {restated}: {body}"
            );
        }

        let kept = json_of(
            &jojobot
                .read_message(Parameters(ReadMessageArgs {
                    history: None,
                    message_id: id,
                    sid: Some(as_bot(&jojobot, "inbox")),
                }))
                .await
                .expect("read_message ok"),
        );
        assert_eq!(kept["subject"], "the shipment", "{kept}");
        assert_eq!(kept["body"], "it landed at dawn", "{kept}");
    }

    /// **Retiring a message says it is archived and still there.**
    ///
    /// ⚠️ **`processed` is terminal and it is an ARCHIVE, not a deletion.**
    /// There is no delete verb on this rail at all — a promise the surface
    /// makes and that nothing in the answer to a retirement repeated. A caller
    /// who believes it has thrown something away handles the next one
    /// differently, and the message is exactly as readable afterwards as it
    /// was before.
    ///
    /// **The outcome record is what makes the line worth computing**: a
    /// retirement that recorded one says so and one that recorded none does
    /// not claim to. A constant cannot tell the two apart.
    ///
    /// **The promise is checked against the rail in the same case.** A line
    /// saying the message is still readable is worth nothing unless it is, and
    /// a case pinning only the wording would keep passing on the day it
    /// stopped being true.
    #[tokio::test]
    async fn retiring_a_message_says_it_is_archived_and_not_gone() {
        let jojobot = mailbox_handler();
        make_box(&jojobot, "inbox").await;
        let posted = send(&jojobot, "inbox", "epsilon", "the shipment landed at dawn").await;
        let id = posted["id"].as_str().expect("an id").to_string();

        let retired = json_of(
            &jojobot
                .mark_processed(Parameters(MarkProcessedArgs {
                    request_id: None,
                    message_id: id.clone(),
                    notes: Some("filed under shipments".into()),
                    sid: Some(as_bot(&jojobot, "inbox")),
                    quarantine: None,
                    message_ids: None,
                }))
                .await
                .expect("mark_processed ok"),
        );
        let line = retired["postcondition"]
            .as_str()
            .unwrap_or_else(|| panic!("a write states what now stands: {retired}"))
            .to_string();
        assert!(
            line.contains(&id),
            "the line has to name the message it retired: {retired}",
        );
        assert!(
            line.contains("notes") || line.contains("outcome") || line.contains("recorded"),
            "this retirement recorded an outcome and the line does not mention one: {retired}",
        );

        // The pairing: nothing was sent, so the line does not say an outcome
        // was recorded. A constant sentence says it either way.
        let second = send(&jojobot, "inbox", "epsilon", "and the second crate too").await;
        let bare = json_of(
            &jojobot
                .mark_processed(Parameters(MarkProcessedArgs {
                    request_id: None,
                    message_id: second["id"].as_str().expect("an id").to_string(),
                    notes: None,
                    sid: Some(as_bot(&jojobot, "inbox")),
                    quarantine: None,
                    message_ids: None,
                }))
                .await
                .expect("mark_processed ok"),
        );
        assert_ne!(
            bare["postcondition"], retired["postcondition"],
            "one sentence for both, so it promises on the bare call what only the other did: \
             {bare}",
        );
    }

    /// **A long outcome record is cut, and the caller is told it was cut.** The
    /// crash contract asks for an account of what happened; refusing the whole
    /// call over its length left the message unprocessed and cost exactly the
    /// record the cap was policing — which is what it did to a caller in
    /// production. Cutting silently would be the other half of the same
    /// mistake: notes that stop mid-sentence read as a consumer who trailed
    /// off, not a store that ran out of room.
    #[tokio::test]
    async fn a_long_outcome_record_is_cut_and_says_so_rather_than_failing() {
        let jojobot = mailbox_handler();
        make_box(&jojobot, "inbox").await;
        let posted = send(&jojobot, "inbox", "epsilon", "the shipment landed").await;
        let id = posted["id"].as_str().expect("an id").to_string();

        let long = "counted the crates and reconciled them against the manifest ".repeat(200);
        let body = json_of(
            &jojobot
                .mark_processed(Parameters(MarkProcessedArgs {
                    request_id: None,
                    message_id: id.clone(),
                    notes: Some(long.clone()),
                    sid: Some(as_bot(&jojobot, "inbox")),
                    quarantine: None,
                    message_ids: None,
                }))
                .await
                .expect("a long note must not fail the terminal verb"),
        );
        assert_eq!(
            body["state"], "processed",
            "the message WAS handled: {body}"
        );
        // **The cut is said out loud, the way every other substitution is.**
        assert_eq!(body["delta"][0]["field"], "notes", "{body}");
        assert_eq!(
            body["delta"][0]["stored"], body["notes"],
            "the delta names what the store kept: {body}"
        );
        let kept = body["notes"].as_str().expect("the outcome is recorded");
        assert!(
            kept.ends_with('…'),
            "the record itself says it was cut: {kept:?}"
        );
        assert!(kept.chars().count() < long.chars().count());
    }

    /// **The caller's own text appears once in the answer to a cut record.**
    /// `delta` holds what was sent and what was kept, whole, so the line beside
    /// it names the fields and points at `delta` instead of printing both
    /// values a second time. The end of the long text is found once, in
    /// `delta.sent`, and the line names `notes` and `delta`.
    #[tokio::test]
    async fn a_cut_outcome_record_carries_the_callers_text_once() {
        let jojobot = mailbox_handler();
        make_box(&jojobot, "inbox").await;
        let posted = send(&jojobot, "inbox", "epsilon", "the shipment landed").await;
        let id = posted["id"].as_str().expect("an id").to_string();

        let long = format!(
            "{}zebraend",
            "counted the crates and reconciled them against the manifest ".repeat(200)
        );
        let body = json_of(
            &jojobot
                .mark_processed(Parameters(MarkProcessedArgs {
                    request_id: None,
                    message_id: id,
                    notes: Some(long),
                    sid: Some(as_bot(&jojobot, "inbox")),
                    quarantine: None,
                    message_ids: None,
                }))
                .await
                .expect("a long note must not fail the terminal verb"),
        );
        assert_eq!(
            body["delta"][0]["sent"]
                .as_str()
                .expect("delta keeps what was sent")
                .matches("zebraend")
                .count(),
            1,
            "{body}"
        );
        assert_eq!(
            body.to_string().matches("zebraend").count(),
            1,
            "the caller's text is in the answer once, in delta and nowhere else"
        );
        let line = body["delta_note"].as_str().expect("a line beside delta");
        assert!(
            line.contains("notes") && line.contains("delta"),
            "the line names the field and points at delta: {line}"
        );
    }

    /// **A caller who recorded nothing was cut off from nothing.** The flag
    /// compared the stored notes against what this call asked to store, on the
    /// premise that the store applies the same rule — but both stores carry a
    /// PRE-EXISTING note forward when the caller supplies none, and
    /// `mark_processed` has no state gate, so re-processing is reachable. The
    /// second call then saw notes it had not sent and reported a cut nobody
    /// made: the same wrong inference this line exists to prevent, pointing the
    /// other way.
    #[tokio::test]
    async fn processing_again_without_notes_reports_no_cut() {
        let jojobot = mailbox_handler();
        make_box(&jojobot, "inbox").await;
        let posted = send(&jojobot, "inbox", "epsilon", "the shipment landed").await;
        let id = posted["id"].as_str().expect("an id").to_string();

        let processed = |notes: Option<String>| {
            let id = id.clone();
            async {
                json_of(
                    &jojobot
                        .mark_processed(Parameters(MarkProcessedArgs {
                            request_id: None,
                            message_id: id,
                            notes,
                            sid: Some(as_bot(&jojobot, "inbox")),
                            quarantine: None,
                            message_ids: None,
                        }))
                        .await
                        .expect("mark_processed ok"),
                )
            }
        };

        let first = processed(Some("filed under shipments".into())).await;
        assert!(first.get("delta").is_none(), "{first}");

        // Again, recording nothing. The store keeps the earlier note.
        let again = processed(None).await;
        assert_eq!(
            again["notes"], "filed under shipments",
            "the record stands: {again}"
        );
        assert!(
            again.get("delta").is_none(),
            "no record was offered, so none was cut: {again}"
        );
    }

    /// **A record that fits is stored whole and carries no delta at all.**
    ///
    /// The paired half of the cut above, and the one that keeps the line
    /// meaning something: a receipt that named a difference on every call is
    /// one a reader learns to skip, and it would be gone from view on the call
    /// that needed it.
    #[tokio::test]
    async fn an_outcome_record_that_fits_reports_no_cut() {
        let jojobot = mailbox_handler();
        make_box(&jojobot, "inbox").await;
        let posted = send(&jojobot, "inbox", "epsilon", "the shipment landed").await;
        let body = json_of(
            &jojobot
                .mark_processed(Parameters(MarkProcessedArgs {
                    request_id: None,
                    message_id: posted["id"].as_str().expect("an id").to_string(),
                    notes: Some("filed under shipments".into()),
                    sid: Some(as_bot(&jojobot, "inbox")),
                    quarantine: None,
                    message_ids: None,
                }))
                .await
                .expect("mark_processed ok"),
        );
        assert_eq!(body["notes"], "filed under shipments");
        assert!(body.get("delta").is_none(), "{body}");
    }

    /// An id that names nothing is an answer, not a protocol error: naming
    /// something that does not exist is the same kind of answer whichever
    /// gate catches it, so it wears one shape.
    #[tokio::test]
    async fn processing_an_unknown_message_is_blocked_not_an_error() {
        let jojobot = mailbox_handler();
        make_box(&jojobot, "inbox").await;
        let result = jojobot
            .mark_processed(Parameters(MarkProcessedArgs {
                request_id: None,
                message_id: "999999".into(),
                notes: None,
                sid: Some(as_bot(&jojobot, "inbox")),
                quarantine: None,
                message_ids: None,
            }))
            .await
            .expect("an id that names nothing is an answer, not a protocol failure");
        let body = blocked(&result);
        assert_eq!(body["attempted"], "999999");
        assert!(
            body["candidates"].as_array().is_some_and(|c| c.is_empty()),
            "nothing resembles a message id: {body}"
        );
        let advice = body["how_to_proceed"].as_str().expect("advice");
        assert!(
            advice.contains("read_mailbox"),
            "the way out is a delivery that hands back real ids: {advice}"
        );
    }

    /// **A retire with no `sid` is refused in the words of a retire, not of a
    /// read.** The refusal that says there is no box behind the call used to open
    /// "Nothing was delivered", which tells a caller who retired a message that a
    /// delivery failed. It says nothing was done, and the `sid` is what to send.
    #[tokio::test]
    async fn a_retire_with_no_sid_is_refused_as_a_retire_and_not_as_a_read() {
        let jojobot = mailbox_handler();
        make_box(&jojobot, "inbox").await;
        let result = jojobot
            .mark_processed(Parameters(MarkProcessedArgs {
                request_id: None,
                message_id: "999999".into(),
                notes: None,
                sid: None,
                quarantine: None,
                message_ids: None,
            }))
            .await
            .expect("a call with no sid is an answer, not a protocol failure");
        let body = blocked(&result);
        let advice = body["how_to_proceed"].as_str().expect("advice");
        assert!(
            !advice.contains("delivered") && !advice.contains("a read"),
            "a retire is not told that a read failed: {advice}"
        );
        assert!(advice.contains("`sid`"), "the way out is the sid: {advice}");
    }

    /// **`mark_processed` on a quarantined id says so.** Answering "no message
    /// with that id" — for an id `list_mailboxes` published one call ago — is a
    /// false statement about jojobot's own output, and it sends the caller
    /// hunting for a lost message instead of at the card sitting on the board.
    /// The answer takes the blocked shape the guards use, so one client-side
    /// branch handles every "declined, here is what to do" in this context.
    #[tokio::test]
    async fn processing_a_quarantined_card_is_blocked_without_the_stores_words() {
        let (jojobot, store) = mailbox_world();
        make_box(&jojobot, "inbox").await;
        store.unreadable_mail(
            &MailboxName("inbox".into()),
            &MessageId("4212".into()),
            "its row on the page cannot be read — a state or a sender has been edited past parsing",
        ).await;

        let result = jojobot
            .mark_processed(Parameters(MarkProcessedArgs {
                request_id: None,
                message_id: "4212".into(),
                notes: Some("filed".into()),
                sid: Some(as_bot(&jojobot, "inbox")),
                quarantine: None,
                message_ids: None,
            }))
            .await
            .expect("a quarantined card is a structured answer, not a protocol error");
        let body = blocked(&result);
        assert_eq!(body["attempted"], "4212");
        assert_eq!(body["wrote"], false);
        let reason = body["reason"].as_str().expect("a reason");
        // The store's own account does NOT come through: it names which
        // field of which row failed to parse, which an operator repairing it
        // needs and an agent must never be handed. It is logged instead.
        assert!(
            !reason.contains("edited past parsing"),
            "the adapter's own words must not reach a caller: {reason}"
        );
        assert!(
            reason.contains("only a person can put it back"),
            "…and what the caller gets instead has to be an answer: {reason}"
        );
        let advice = body["how_to_proceed"].as_str().expect("advice");
        assert!(
            advice.contains("4212")
                && advice.contains("retrying will not help")
                && advice.contains("operator"),
            "…and that the way out is a person, not a retry: {advice}"
        );
        // The advice must never describe repair in the store's own
        // vocabulary — not an agent's business, and not accurate either.
        for retired in ["card", "board", "column", "label"] {
            assert!(
                !advice.to_lowercase().contains(retired),
                "the advice teaches the retired store ({retired:?}): {advice}"
            );
        }

        // Both wear the blocked shape now — but they are still different
        // answers, and the difference is the one that matters: a quarantined
        // card is a real card no retry can reach, while an unknown id names
        // nothing at all.
        let unknown = blocked(
            &jojobot
                .mark_processed(Parameters(MarkProcessedArgs {
                    request_id: None,
                    message_id: "999999".into(),
                    notes: None,
                    sid: Some(as_bot(&jojobot, "inbox")),
                    quarantine: None,
                    message_ids: None,
                }))
                .await
                .expect("an id nothing answers to is still an answer"),
        );
        assert!(
            unknown["reason"].is_null(),
            "there is no card to explain — that field belongs to the quarantine answer: {unknown}"
        );
        assert!(
            !unknown["how_to_proceed"]
                .as_str()
                .expect("advice")
                .contains("PERSON"),
            "and its way out is not a human on the board: {unknown}"
        );
    }

    /// **A deliberate quarantine names who decided and why, and stops
    /// serving the message everywhere else — but only that one.** The
    /// readable neighbour is the proof the reach is scoped to the id named,
    /// not to the whole box.
    #[tokio::test]
    async fn quarantining_a_message_names_who_and_why_and_stops_serving_it() {
        let jojobot = mailbox_handler();
        make_box(&jojobot, "inbox").await;
        let target = send(
            &jojobot,
            "inbox",
            "epsilon",
            "the shipment is short a crate",
        )
        .await;
        let neighbor = send(
            &jojobot,
            "inbox",
            "epsilon",
            "the second crate arrived whole",
        )
        .await;
        let sid = as_bot(&jojobot, "inbox");

        let receipt = json_of(
            &jojobot
                .mark_processed(Parameters(MarkProcessedArgs {
                    request_id: None,
                    message_id: target["id"].as_str().expect("an id").to_string(),
                    notes: None,
                    sid: Some(sid.clone()),
                    quarantine: Some("the count on this one cannot be trusted".into()),
                    message_ids: None,
                }))
                .await
                .expect("quarantining is an answer, not a protocol failure"),
        );
        assert_eq!(receipt["state"], "quarantined");
        assert_eq!(receipt["quarantined_by"], "inbox");
        assert_eq!(
            receipt["quarantine_reason"],
            "the count on this one cannot be trusted"
        );
        assert!(
            receipt["quarantined_at"]
                .as_str()
                .is_some_and(|s| !s.is_empty()),
            "when it happened has to be on the receipt: {receipt}"
        );

        // read_message on the quarantined id is blocked, and the refusal
        // names the decision — never the damage wording that a parse
        // failure gets.
        let read = blocked(
            &jojobot
                .read_message(Parameters(ReadMessageArgs {
                    history: None,
                    message_id: target["id"].as_str().expect("an id").to_string(),
                    sid: Some(sid.clone()),
                }))
                .await
                .expect("a quarantined id is a structured answer"),
        );
        assert_eq!(read["quarantined_by"], "inbox");
        assert_eq!(
            read["quarantine_reason"],
            "the count on this one cannot be trusted"
        );
        let advice = read["how_to_proceed"].as_str().expect("advice");
        assert!(
            advice.contains("decision") && !advice.contains("operator"),
            "a decision is not damage, and it needs no person to repair it: {advice}"
        );

        // read_mailbox omits the quarantined message and still delivers the
        // one beside it, unaffected.
        let delivery = json_of(
            &jojobot
                .read_mailbox(Parameters(ReadMailboxArgs {
                    counts_only: None,
                    new_only: Some(false),
                    sid: Some(sid),
                }))
                .await
                .expect("read_mailbox ok"),
        );
        let ids: Vec<&str> = delivery["messages"]
            .as_array()
            .expect("messages")
            .iter()
            .map(|m| m["id"].as_str().expect("an id"))
            .collect();
        assert!(
            !ids.contains(&target["id"].as_str().expect("an id")),
            "the quarantined message must not be delivered: {delivery}"
        );
        assert!(
            ids.contains(&neighbor["id"].as_str().expect("an id")),
            "…and the readable one beside it still must be: {delivery}"
        );
    }

    /// **A bot may quarantine only its own mail.** Naming a message sitting
    /// in somebody else's box is refused, and the message stays exactly as
    /// readable as it was.
    #[tokio::test]
    async fn a_bot_cannot_quarantine_another_boxs_message() {
        let jojobot = mailbox_handler();
        make_box(&jojobot, "inbox").await;
        make_box(&jojobot, "dev").await;
        let theirs = send(&jojobot, "dev", "epsilon", "dev's own shipment").await;
        let mine = as_bot(&jojobot, "inbox");

        let refused = blocked(
            &jojobot
                .mark_processed(Parameters(MarkProcessedArgs {
                    request_id: None,
                    message_id: theirs["id"].as_str().expect("an id").to_string(),
                    notes: None,
                    sid: Some(mine),
                    quarantine: Some("not mine to decide".into()),
                    message_ids: None,
                }))
                .await
                .expect("reaching another box's mail is an answer, not a protocol failure"),
        );
        assert_eq!(refused["mailbox"], "dev");
        let advice = refused["how_to_proceed"].as_str().expect("advice");
        assert!(
            advice.contains("post_message"),
            "the way to reach another box is the one verb that does: {advice}"
        );

        // Nothing was written: dev can still read its own message.
        let dev_sid = as_bot(&jojobot, "dev");
        let read = json_of(
            &jojobot
                .read_message(Parameters(ReadMessageArgs {
                    history: None,
                    message_id: theirs["id"].as_str().expect("an id").to_string(),
                    sid: Some(dev_sid),
                }))
                .await
                .expect("read_message ok"),
        );
        assert_eq!(read["body"], "dev's own shipment");
    }

    /// **No bot retires a message in a person's box, nor sets it aside.** The
    /// bot that wrote it and a different bot both meet the refusal, for the
    /// retirement and for the quarantine, and the message stays where it was:
    /// only the person's own surface moves mail in that box. The refusal carries
    /// none of the message, and is paired with the post that landed, counted
    /// from the store.
    #[tokio::test]
    async fn a_message_in_a_persons_box_is_retired_by_no_bot() {
        let jojobot = mailbox_handler();
        let writer = owning(&jojobot, "epsilon").await;
        let held = a_persons_box(&jojobot, "milhouse").await;
        let other = owning(&jojobot, "sigma").await;
        let posted = send_titled(
            &jojobot,
            "person:milhouse",
            "epsilon",
            Some("the quarterly figure"),
            "the secret figure is upsilon",
        )
        .await;
        let id = posted["id"].as_str().expect("an id").to_string();
        assert_eq!(
            store_counts(&jojobot, &held).await,
            (1, 0, 0),
            "the post landed, counted from the store"
        );

        for sid in [writer, other] {
            for (notes, quarantine) in [(Some("handled"), None), (None, Some("not for me"))] {
                let refused = json_of(
                    &jojobot
                        .mark_processed(Parameters(MarkProcessedArgs {
                            request_id: None,
                            message_id: id.clone(),
                            notes: notes.map(str::to_string),
                            sid: Some(sid.clone()),
                            quarantine: quarantine.map(str::to_string),
                            message_ids: None,
                        }))
                        .await
                        .expect("a refusal is an answer"),
                );
                assert_eq!(refused["status"], "blocked", "{refused}");
                for leaked in ["upsilon", "quarterly", "epsilon"] {
                    assert!(
                        !refused.to_string().contains(leaked),
                        "the refusal carries {leaked}: {refused}"
                    );
                }
            }
        }
        assert_eq!(
            store_counts(&jojobot, &held).await,
            (1, 0, 0),
            "no refusal moved the message"
        );
    }

    /// **A person renamed while a message is retired does not hand their mail
    /// to a bot.** The verb locates the message, then reads the board to learn
    /// whose box it sits in; a rename of the owner between the two leaves the
    /// board without the name the lookup found. A box the board does not list is
    /// judged by nothing: the call is refused with the word that says to send it
    /// again, and the message stays where it was. Sent again, the box is refused
    /// as a person's.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_person_renamed_while_a_message_is_retired_does_not_hand_it_to_a_bot() {
        let (jojobot, store) = renaming_handler();
        owning(&jojobot, "epsilon").await;
        a_persons_box(&jojobot, "milhouse").await;
        let other = owning(&jojobot, "sigma").await;
        let posted = send_titled(
            &jojobot,
            "person:milhouse",
            "epsilon",
            Some("the quarterly figure"),
            "the secret figure is upsilon",
        )
        .await;
        let id = posted["id"].as_str().expect("an id").to_string();
        let retire = || async {
            json_of(
                &jojobot
                    .mark_processed(Parameters(MarkProcessedArgs {
                        request_id: None,
                        message_id: id.clone(),
                        notes: Some("handled".into()),
                        sid: Some(other.clone()),
                        quarantine: None,
                        message_ids: None,
                    }))
                    .await
                    .expect("a refusal is an answer"),
            )
        };

        crate::memory::testing::ensure(&jojobot, "person:lisa").await;
        store.arm("person:milhouse", "person:lisa");
        let midway = retire().await;
        assert_eq!(midway["status"], "blocked", "{midway}");
        assert_eq!(midway["fix_by"], "retry", "{midway}");
        assert_eq!(
            store_counts(&jojobot, &mailbox::MailboxName("person-lisa".into())).await,
            (1, 0, 0),
            "the box now wears its new name and its message was not retired"
        );

        let again = retire().await;
        assert_eq!(again["status"], "blocked", "{again}");
        assert_eq!(again["fix_by"], "change", "{again}");
        assert_eq!(
            store_counts(&jojobot, &mailbox::MailboxName("person-lisa".into())).await,
            (1, 0, 0),
            "the second refusal moved nothing either"
        );
    }
}

#[cfg(test)]
mod surface_tests;
