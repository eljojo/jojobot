//! `set_charter` — Write a bot's charter: the prose layer of its own page.
//!
//! One verb, one file: its arguments, the description a caller reads,
//! and an entrypoint that chains the systems below it.

use super::*;
use jojobot_domain::actor::Actor;

/// Arguments to `set_charter`.
#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub struct SetCharterArgs {
    /// The bot whose charter this is: its bare slug, or its full handle.
    pub(crate) bot: String,
    /// The charter itself. Prose: paragraphs are fine.
    ///
    /// **It replaces what this bot had**, so send the whole thing rather than
    /// an addition.
    ///
    /// ⚠️ **Send what YOU are writing, not a charter you just read back.** Some
    /// of what a read hands you may be text the software already supplies, and
    /// sending that back comes back blocked with nothing written.
    ///
    /// Write `@kind:slug` to link to something that already exists, e.g.
    /// `@person:milhouse` — stored as the name that does not move, served as the
    /// handle that thing wears today, even after a rename.
    /// Use `@<collection>/<N>` to link the member holding N; a missing number
    /// is refused with the numbers held.
    /// Text inside backticks or a fenced block is literal: a handle there is
    /// kept as written and never becomes a link.
    pub(crate) prose: String,
    /// **Your session id**, exactly as the boot door returned it. Pass it on
    /// every call — it is what tells jojobot which bot is asking. Reads are
    /// attributed, never journalled.
    #[serde(default)]
    pub(crate) sid: Option<String>,
    /// **A name of your choosing for this write**, up to 128 bytes.
    /// **Send it on the first call of the write**, because a call sent without
    /// one cannot be repeated safely. If an answer is lost, send the
    /// same call again with the same `request_id`: if
    /// the first call wrote, you get its receipt back marked `repeat` and nothing
    /// is written a second time, so the charter is written once. It needs a `sid`, and a call that
    /// wrote nothing spends no id.
    // Read by the dispatch from the raw arguments, before the verb runs; the field
    // is here so the verb publishes the argument.
    #[allow(dead_code)]
    #[serde(default)]
    pub(crate) request_id: Option<String>,
}

/// Write a bot's charter — the prose layer of its own page.
#[tool_router(router = set_charter_router, vis = "pub(crate)")]
impl Jojobot {
    #[tool(
        description = "Write a bot's charter: the orienting text start_here hands a session that \
                       boots as this bot — what this identity is, its hard lines, where its work \
                       lives. A CHARTER THAT WOULD TAKE THE BOOT OVER ITS CEILING IS REFUSED, \
                       with floor_parts naming what the boot is made of; the way forward is a \
                       shorter charter. IT REPLACES RATHER THAN ADDS, so send the whole charter \
                       rather than an addition. SEND WHAT YOU ARE WRITING, never a charter you just \
                       read back: some of what a read hands you may be text the software \
                       already supplies, and a charter repeating it comes back status: \
                       blocked with nothing written and says so. \
                       IT ANSWERS WITH A RECEIPT, NOT THE CHARTER: the bot it landed on, how \
                       many bytes were stored — compare it with what you sent and you learn \
                       the store trimmed it — and a digest of about 120 characters of it, so you can tell which \
                       it was. The receipt's `changed` lists what moved. A bot that \
                       does not exist comes back status: blocked with the nearest handles — \
                       add_entity first; nothing is created here. Rules are not written here \
                       either: a rule is a claim about the bot: capture it. Neither is a short \
                       self-description for the colleagues view: capture sets.one_liner on \
                       this bot instead — that is the key view:colleagues reads, and a bot \
                       nobody has written one for shows up there with nothing to say. Who \
                       the bot reports to goes the same way: capture sets.reports_to on \
                       this bot, holding its manager's handle, and the colleagues view \
                       shows whom each bot reports to. The bot itself does not write it, \
                       except a bot that heads a chart, which has reports and no manager \
                       above it, and places itself: otherwise a bot above it on the chart \
                       does; only the operator's assistant adopts an existing bot with no manager. \
                       The refusal names who may. Who reports to a bot is the other \
                       direction, a second call: recall that bot with follow, relation \
                       reports_to, direction in."
    )]
    // TEMPORARY(9.3.6) `q-936-answer-path` off the composer, set_charter.
    pub(crate) async fn set_charter(
        &self,
        Parameters(args): Parameters<SetCharterArgs>,
    ) -> Result<CallToolResult, McpError> {
        // Refused here, before anything is written — see
        // [`Jojobot::attributable`].
        let caller = match self.identified_for_write(args.sid.as_deref()).await {
            Ok(caller) => caller,
            Err(refused) => return Ok(refused),
        };
        let bot = bot_id(&args.bot)?;
        let WrittenCharter {
            stored,
            before,
            reads,
        } = match self
            .set_charter_write(
                &Actor::Bot(caller.bot.clone()),
                &bot,
                &args.prose,
                Some(caller.sid.as_str()),
            )
            .await?
        {
            Ok(written) => written,
            Err(refused) => return Ok(refused),
        };
        self.beat("set_charter", bot.as_str(), args.sid.as_deref())
            .await;
        // **A receipt, not the charter.** The caller wrote this prose in the
        // call it is reading the answer to, and a charter is the largest block
        // this surface carries — the boot that ships one calls it that itself.
        // What comes back is what the caller cannot know: which bot it landed
        // on, how many bytes the store kept, and enough of the opening to tell
        // one charter from another.
        let mut body = serde_json::json!({ "bot": bot.as_str() });
        crate::answer::elide_prose(
            &mut body,
            "charter",
            &stored,
            // **The route a caller may actually take.** This named `start_here`
            // with the bot, which is how a session BOOTS as that bot — so the
            // receipt for a write proposed the one act the rules refuse,
            // reading another identity's data by becoming it. `recall` reads
            // the page and mints nothing.
            //
            // **It says what you wrote rather than the charter**, because on an
            // identity the software ships a charter is two layers and this call
            // writes one of them: `recall` returns the instance's own text, and
            // promising the whole would be wrong on exactly the identity a
            // fresh instance arrives holding.
            "you wrote this charter. recall this bot with prose: true returns what you wrote \
             here, in full.",
        );
        let resumed = crate::request::note_resumed(&mut body);
        let changed = match resumed {
            true => crate::changed::Changed::not_read(),
            false => self.changed_on(&before, &bot).await,
        };
        crate::changed::note_changed(&mut body, changed);
        reads.note(&mut body);
        json_result(&body)
    }
}

pub(crate) struct WrittenCharter {
    stored: String,
    before: Result<Option<jojobot_domain::memory::search::DocScan>, ()>,
    reads: super::reads_left::ReadsLeft,
}

impl Jojobot {
    pub(crate) async fn set_charter_write(
        &self,
        actor: &Actor,
        bot: &EntityId,
        prose: &str,
        by_session: Option<&str>,
    ) -> Result<Result<WrittenCharter, CallToolResult>, McpError> {
        // **A charter is a bot's to rewrite and the operator's.** An app is
        // granted none, and the operator and the system write none here yet.
        let Actor::Bot(author) = actor else {
            return memory_declined(
                "set_charter",
                MemoryError::InvalidFact("this actor does not write charters".into()),
            )
            .map(Err);
        };
        // **A charter is part of what a boot cannot cut**, so it is held to
        // the ceiling where it is written, as a star is — see
        // [`Jojobot::refuses_a_boot_floor_for_charter`].
        let reads = super::reads_left::ReadsLeft::default();
        if let Some(refused) = self
            .refuses_a_boot_floor_for_charter(bot, prose, &reads)
            .await
        {
            return memory_declined("set_charter", refused).map(Err);
        }
        let before = self.as_it_stands(bot).await;
        // **Two parts, each written once under a `request_id`**: the charter,
        // then the note that another identity rewrote it. A resend finds the
        // parts that landed, skips them, and writes the rest.
        use jojobot_domain::request::{Part, part};
        let stored = match part(
            "charter",
            None,
            self.writes.set_prose(bot, prose, by_session),
        )
        .await
        {
            Part::Ran(Ok(stored)) => stored,
            Part::Ran(Err(e)) => return memory_declined("set_charter", e).map(Err),
            // The store trimmed it the way it always does, so the same text in
            // is the same text stored.
            Part::Recorded(_) => jojobot_domain::memory::normalize_prose(prose),
        };
        // **Every rewrite is kept, so the bot's running sessions can be told of
        // another identity's.** The store tells a bot's own rewrite apart: it
        // needs no notice and replaces nothing the sessions are told from. Without
        // an id, a write that cannot be kept is logged and does not undo the
        // charter, which has landed. With one, the call is not finished: the
        // same call sent again writes the note.
        let noted = part(
            "charter_change",
            None,
            self.sessions.note_charter_change(
                bot,
                jojobot_domain::session::CharterChange {
                    by: author.clone(),
                    at: self.clock().now(),
                },
                by_session,
            ),
        )
        .await;
        if let Part::Ran(Err(e)) = noted {
            tracing::warn!(error = %e, bot = %bot, "a charter change could not be kept");
            if jojobot_domain::request::carries_an_id() {
                return Ok(Err(handle_declined(
                    "set_charter",
                    crate::stopped::Stopped::of_session(&e).unfinished(
                        "The charter was written, and the note that tells the bot's running \
                         sessions it changed was not.",
                        "Send the same call again with the same request_id and it writes the \
                         note and nothing else.",
                    ),
                )));
            }
        }
        jojobot_domain::request::finished();
        Ok(Ok(WrittenCharter {
            stored,
            before,
            reads,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::*;
    use crate::memory::testing::recall_args;

    /// **The description says the boot ceiling holds a charter**, so a caller
    /// learns that a long one is refused, and by what, before it sends one.
    /// Pinned on `floor_parts`, the field the refusal carries.
    #[test]
    fn the_description_names_the_ceiling_and_what_a_refusal_carries() {
        let tools = Jojobot::tool_router().list_all();
        let tool = tools
            .iter()
            .find(|t| t.name.as_ref() == "set_charter")
            .expect("set_charter is a tool");
        let description = tool.description.as_deref().unwrap_or_default();
        assert!(
            description.to_lowercase().contains("ceiling"),
            "{description}"
        );
        assert!(description.contains("floor_parts"), "{description}");
    }

    /// `set_charter` writes the orienting prose and reads it back — and it is
    /// the same text a boot hands over, so what an operator writes is what a
    /// session is told.
    #[tokio::test]
    async fn set_charter_writes_the_prose_that_a_boot_reads_back() {
        let jojobot = handler();
        make_bot(&jojobot, "gamma").await;

        let written = json_of(
            &jojobot
                .set_charter(Parameters(SetCharterArgs {
                    request_id: None,
                    bot: "gamma".into(),
                    prose: "  Holds the plan. Does not implement.  ".into(),
                    sid: Some(crate::harness::TEST_SID.into()),
                }))
                .await
                .expect("set_charter ok"),
        );
        assert_eq!(written["bot"], "bot:gamma");
        // **The charter is not shipped back to the session that wrote it.** A
        // charter is the largest block on this surface, and its author is the
        // one reader it teaches nothing.
        assert_eq!(
            written["charter"],
            serde_json::Value::Null,
            "the prose comes back to nobody who just sent it: {written}"
        );
        assert_eq!(written["charter_elided"], true, "{written}");
        assert_eq!(
            written["charter_bytes"],
            "Holds the plan. Does not implement.".len(),
            "the count is of what was STORED, so the trim is legible from it: {written}"
        );
        assert!(
            written["charter_head"]
                .as_str()
                .is_some_and(|head| head.starts_with("Holds the plan")),
            "…and enough to recognize which charter landed: {written}"
        );
        let how = written["how_to_read"]
            .as_str()
            .unwrap_or_else(|| panic!("eliding is never silent: {written}"))
            .to_string();
        assert!(
            how.contains("recall"),
            "eliding is never silent — the answer names the call that returns it: {written}"
        );

        // **The route the answer names is WALKED, not trusted.** A receipt that
        // sends a caller somewhere is only as good as what it finds there, and
        // a string nobody followed is how the last one shipped naming a call
        // the rules forbid.
        let followed = json_of(
            &jojobot
                .recall(Parameters(RecallArgs {
                    prose: Some(true),
                    sid: Some(TEST_SID.to_string()),
                    ..recall_args("bot:gamma")
                }))
                .await
                .expect("the call the answer names is one a caller may make"),
        );
        assert_eq!(
            followed["objects"][0]["prose"], "Holds the plan. Does not implement.",
            "following what the receipt says returns the charter in full: {followed}",
        );
        // 🚨 **And it boots nobody.** This is the property rather than the
        // sentence: a route that hands back a session handle is a route that
        // made the caller somebody, and reading another bot's data by becoming
        // it is the one act the rules refuse. Asserted over the WHOLE answer,
        // because a handle anywhere in it is a handle a caller will use — and
        // this stays true against a build that names some other booting verb,
        // where grepping for the absence of one word would not.
        assert!(
            !followed.to_string().contains("\"sid\""),
            "the route the receipt names hands back a session handle, so following it makes the \
             caller somebody: {followed}"
        );
        // **The write still landed whole**, which is the half the receipt must
        // not cost: a boot reads back every byte, trimmed as the store trims.
        assert_eq!(
            boot(&jojobot, "gamma").await["identity"]["charter"],
            "Holds the plan. Does not implement."
        );

        // A charter for a bot that does not exist misses — it never creates one,
        // and the miss wears the same blocked shape every other absence does.
        let missed = blocked(
            &jojobot
                .set_charter(Parameters(SetCharterArgs {
                    request_id: None,
                    bot: "nobody".into(),
                    prose: "a charter for nobody".into(),
                    sid: Some(crate::harness::TEST_SID.into()),
                }))
                .await
                .expect("an unknown bot is an answer, not a protocol failure"),
        );
        assert_eq!(missed["attempted"], "bot:nobody");
        assert!(
            missed["how_to_proceed"]
                .as_str()
                .is_some_and(|a| a.contains("add_entity")),
            "the way out names the verb that opens it: {missed}"
        );
    }
}
