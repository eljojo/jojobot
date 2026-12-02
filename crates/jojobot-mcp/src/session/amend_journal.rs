//! `amend_journal` — Rewrite the newest entry in place.
//!
//! One verb, one file: its arguments, the description a caller reads,
//! and an entrypoint that chains the systems below it.

use super::*;

/// Arguments to `amend_journal`.
#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub struct AmendJournalArgs {
    /// What the most recent entry should say instead. It replaces that entry
    /// whole.
    ///
    /// Write `@kind:slug` to link to something that already exists, e.g.
    /// `@person:milhouse` — stored as the name that does not move, served as
    /// the handle that thing wears today, even after a rename.
    /// Use `@<collection>/<N>` to link the member holding N; a missing number
    /// is kept as written and marked unresolved on read.
    /// Text inside backticks or a fenced block is literal: a handle there is
    /// kept as written and never becomes a link.
    pub(crate) entry: String,
    /// Your session id — the session whose newest entry to rewrite.
    pub(crate) sid: String,
}

/// Rewrite the newest entry in place.
#[tool_router(router = amend_journal_router, vis = "pub(crate)")]
impl Jojobot {
    #[tool(
        description = "Rewrite your session's MOST RECENT entry that you wrote yourself, in place \
                       — for a beat you got wrong or want to finish saying. Never a line jojobot \
                       wrote about your calls, even when it is newer. Only the most recent one: \
                       everything older is append-only, because a journal that can be rewritten \
                       further back is not evidence of anything. A session with no entries of \
                       its own yet comes back status: blocked rather than quietly writing your text as a \
                       first entry — an amend that silently became an append leaves a chronology \
                       saying something you did not mean. A closed session comes back blocked \
                       too, except a wrapped run inside its {{wrap}}-hour wrap window, which takes it, the closing story included. Pass your `sid` on every call — it is the address, and it survives \
                       the fresh connection most clients open per tool call. This verb never \
                       STARTS a session: there is nothing to amend in one that does not exist \
                       yet. IT ANSWERS WITH A RECEIPT, NOT THE ENTRY: the id, the moment it \
                       was stamped, the byte count of what was stored and a digest of about 120 characters. You \
                       wrote the text; a resume through start_here returns the newest entries. The \
                       receipt's `changed` lists changes, or is `nothing` or `not_read`."
    )]
    // TEMPORARY(9.3.6) `q-936-answer-path` off the composer, amend_journal.
    pub(crate) async fn amend_journal(
        &self,
        Parameters(args): Parameters<AmendJournalArgs>,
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
        // **No lazy begin here, deliberately.** There is nothing to amend in a
        // session that has not been written yet, and minting a card to hold a
        // correction would be a card created by the one verb whose whole job is
        // to add nothing. A handle with no card behind it is told exactly that,
        // rather than "no such session" — the handle is real, the run simply has
        // not started writing.
        let Some(session) = caller.card.clone() else {
            return Ok(session_nothing_to_amend());
        };
        // The guard exists to be held across the amend, not merely taken.
        let _ = &_serialized;
        // **The newest entry as it stands, read before the rewrite**, so the
        // receipt can name its size on each side.
        let before = newest_entry(self.run_of_card(&session).ok());
        let text = args.entry.clone();
        let amended = async {
            let amended = self
                .write_to_run(
                    &jojobot_domain::log::RunId(session.as_str().to_string()),
                    move |view, run, at| {
                        let text = jojobot_domain::session::mention::stored_in(view.claims, &text)?;
                        let decided = jojobot_domain::log::sessions::prepare_amend_last(
                            view.sessions,
                            run,
                            &text,
                            at,
                        )?;
                        Ok(jojobot_domain::log::command::Prepared {
                            events: decided.events,
                            answer: decided.answer,
                        })
                    },
                )
                .await?;
            self.run_of_card(&session)?
                .entries
                .into_iter()
                .find(|held| held.id == amended)
                .ok_or_else(|| SessionError::Unreadable {
                    what: "the entry just amended".into(),
                })
        };
        match amended.await {
            Ok(entry) => {
                // **An amend is a write, and a write renews the caller's claim**,
                // as the beat it corrects does.
                self.renew_role_claims(&caller.bot, caller.sid.as_str(), self.clock().now())
                    .await;
                let mut body = serde_json::json!({
                    "session": session.as_str(),
                    "entry": entry_receipt_json(&entry),
                });
                crate::changed::note_changed(
                    &mut body,
                    match before {
                        Some(before) => crate::changed::Changed::text(
                            session.as_str(),
                            crate::changed::WORDS,
                            Some(entry.id.as_str()),
                            Some(before.as_str()),
                            Some(entry.text.as_str()),
                        ),
                        None => crate::changed::Changed::not_read(),
                    },
                );
                if self
                    .first_contact(crate::teaching::SESSION_ID_DOMAIN, Some(&caller))
                    .await
                {
                    crate::answer::note_teaching(
                        &mut body,
                        &crate::teaching::session_id_teaching(
                            caller.sid.as_str(),
                            session.as_str(),
                        ),
                    );
                }
                json_result(&body)
            }
            Err(e) => session_declined(e, caller.sid.as_str()),
        }
    }
}

/// **The words of the newest entry the session wrote itself**, the one an amend
/// rewrites, or nothing when the record could not be read or holds none.
fn newest_entry(read: Option<Run>) -> Option<String> {
    read?
        .entries
        .iter()
        .rev()
        .find(|entry| !entry.is_auto())
        .map(|entry| entry.text.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::*;
    use crate::memory::testing::ensure;
    use crate::session::testing::*;

    /// **An amendment names the entry it rewrote by the size of its words**
    /// (card 1333), never by the words, on the run's public name. Amending to
    /// the text the entry already holds changes nothing and says so.
    #[tokio::test]
    async fn an_amendment_names_the_size_of_the_entry_and_the_same_text_is_nothing() {
        let jojobot = handler();
        make_bot(&jojobot, "gamma").await;
        let sid = booted(&jojobot, "gamma").await;
        let first = journal_entry(&jojobot, &sid, "set out to read the box").await;
        let amend = |entry: &str| {
            let (jojobot, sid) = (&jojobot, sid.clone());
            let entry = entry.to_string();
            async move {
                json_of(
                    &jojobot
                        .amend_journal(Parameters(AmendJournalArgs { entry, sid }))
                        .await
                        .expect("amend ok"),
                )
            }
        };

        let amended_text = "read the hand-off and scoped the slice";
        let body = amend(amended_text).await;
        let changed = body["changed"]
            .as_array()
            .unwrap_or_else(|| panic!("a list of changes: {body}"));
        assert_eq!(changed.len(), 1, "{body}");
        assert_eq!(changed[0]["on"], first["session"], "{body}");
        assert_eq!(changed[0]["what"], "words", "{body}");
        assert_eq!(changed[0]["key"], first["entry"]["id"], "{body}");
        assert_eq!(
            changed[0]["bytes_before"],
            "set out to read the box".len(),
            "{body}"
        );
        assert_eq!(changed[0]["bytes_after"], amended_text.len(), "{body}");
        assert!(changed[0].get("to").is_none(), "no words come back: {body}");

        let again = amend(amended_text).await;
        assert_eq!(again["changed"], "nothing", "{again}");

        // A handle in the words is stored as the id it names, and the same
        // words again are still the same words.
        ensure(&jojobot, "person:milhouse").await;
        let linked = amend("met @person:milhouse about the plan").await;
        assert_eq!(linked["changed"][0]["what"], "words", "{linked}");
        let linked_again = amend("met @person:milhouse about the plan").await;
        assert_eq!(linked_again["changed"], "nothing", "{linked_again}");
    }

    /// **The amendment is receipted, and the receipt is what says it landed.**
    ///
    /// `journal` got this case and the verb beside it did not, so the answer
    /// this one returns had no assertion on its own fields at all: it could
    /// have shipped the text back, or dropped the id, and nothing here would
    /// have noticed.
    ///
    /// **Both halves.** The text goes, because its author wrote it in the call
    /// it is reading the answer to; the id, the moment and the run stay,
    /// because none of them is something the caller could know — and the id is
    /// the same one the entry already had, which is what makes this an
    /// amendment rather than an append.
    #[tokio::test]
    async fn an_amendment_is_receipted_without_shipping_the_entry_back() {
        let jojobot = handler();
        make_bot(&jojobot, "gamma").await;
        let sid = booted(&jojobot, "gamma").await;
        let first = json_of(
            &jojobot
                .journal(Parameters(crate::session::journal::JournalArgs {
                    request_id: None,
                    working_on: None,
                    entry: "set out to read the box".into(),
                    focus: None,
                    sid: sid.clone(),
                }))
                .await
                .expect("journal ok"),
        );

        let amended_text = "read the hand-off and scoped the slice properly";
        let body = json_of(
            &jojobot
                .amend_journal(Parameters(AmendJournalArgs {
                    entry: amended_text.into(),
                    sid: sid.clone(),
                }))
                .await
                .expect("amend ok"),
        );

        assert_eq!(
            body["entry"]["text"],
            serde_json::Value::Null,
            "the author of the amendment is the one reader it teaches nothing: {body}"
        );
        assert_eq!(body["entry"]["text_elided"], true, "{body}");
        assert_eq!(body["entry"]["text_bytes"], amended_text.len(), "{body}");
        assert!(
            body["entry"]["text_head"]
                .as_str()
                .is_some_and(|head| amended_text.starts_with(&head[..20])),
            "…and enough of the opening to tell one amendment from another: {body}"
        );
        assert_eq!(
            body["entry"]["id"], first["entry"]["id"],
            "the entry keeps its id, which is what makes this an amendment: {body}"
        );
        assert!(
            body["entry"]["at"].is_string(),
            "…and when it stands: {body}"
        );
        assert!(
            body["session"].is_string(),
            "…and the run it belongs to: {body}"
        );
    }

    /// **Amending a session that has not begun is refused, not turned into a
    /// first entry.** A correction that silently became an append leaves a
    /// chronology saying something nobody meant.
    #[tokio::test]
    async fn amending_before_the_first_entry_is_blocked_and_writes_nothing() {
        let store = Arc::new(InMemorySessions::new());
        let jojobot = with_sessions(store.clone());
        make_bot(&jojobot, "gamma").await;
        let sid = booted(&jojobot, "gamma").await;

        let body = json_of(
            &jojobot
                .amend_journal(Parameters(AmendJournalArgs {
                    entry: "there is nothing to correct".into(),
                    sid,
                }))
                .await
                .expect("call ok"),
        );
        assert_eq!(body["status"], "blocked");
        assert!(
            store
                .sessions_of(&EntityId("bot:gamma".into()))
                .await
                .expect("list ok")
                .is_empty(),
            "…and it did not mint a session to hold the correction"
        );
    }

    /// **amend_journal triages the same way the other two do.** A caller with no
    /// identity is told to boot — not told there is nothing to amend, which is a
    /// different fact about a different thing.
    #[tokio::test]
    async fn amending_without_a_boot_says_to_boot_rather_than_no_entries() {
        let jojobot = with_sessions(Arc::new(InMemorySessions::new()));
        let body = json_of(
            &jojobot
                .amend_journal(Parameters(AmendJournalArgs {
                    entry: "actually, it was the other thing".into(),
                    // No boot, so no handle to carry. `sid` is a required
                    // parameter now, so "never booted" reaches the verb as an
                    // empty one rather than as an absent field.
                    sid: String::new(),
                }))
                .await
                .expect("call ok"),
        );
        assert_eq!(body["status"], "blocked");
        let how = body["how_to_proceed"].as_str().expect("advice");
        // **The remedy has to be one that works.** This is the message a
        // stateless caller sees, and identity survives nothing but the handle —
        // so the advice has to name the handle and the door that mints it,
        // rather than pointing back into the loop this refusal exists to close.
        assert!(
            how.contains("`sid`"),
            "the way out names the parameter: {how}"
        );
        assert!(
            how.contains("start_here"),
            "…and the door that hands one over: {how}"
        );
        assert!(
            !how.contains("no entries"),
            "…and it does not answer about a session nobody looked for: {how}"
        );
    }
}
