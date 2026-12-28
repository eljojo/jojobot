//! `journal` — Record one beat in this session's chronology, and move its focus.
//!
//! One verb, one file: its arguments, the description a caller reads,
//! and an entrypoint that chains the systems below it.

pub(crate) mod descriptions;

use super::*;
use crate::answer::compose::Layer;
use crate::changed::{Changed, ENTRY, FOCUS};
use crate::memory::receipt::composed_receipt;
use jojobot_domain::actor::Actor;
use jojobot_domain::log::claims::turn::{Refused, Said, Told, Turn};

/// Arguments to `journal`.
#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub struct JournalArgs {
    /// One high-level beat: what you did, what you found, what went
    /// wrong. Prose — paragraphs are fine.
    ///
    /// Write `@kind:slug` to link to something that already exists, e.g.
    /// `@person:milhouse` — stored as the name that does not move, served as
    /// the handle that thing wears today, even after a rename.
    /// Use `@<collection>/<N>` to link the member holding N; a missing number
    /// is kept as written and marked unresolved on read.
    /// Text inside backticks or a fenced block is literal: a handle there is
    /// kept as written and never becomes a link.
    pub(crate) entry: String,
    /// Optional: omit it to keep the session's current focus. What you are
    /// working on NOW, in one line (200 characters at most, no backtick). When
    /// sent it **replaces** the current focus, and a blank one is refused. Carries
    /// `@kind:slug` mentions as `entry` does.
    #[serde(default)]
    pub(crate) focus: Option<String>,
    /// **The thing your bot is working on, as its handle** (`work:sigma`), shown
    /// to any reader of the bot while this session is live. An empty string
    /// takes it off. Optional; moving work your bot owns to `now` with `capture`
    /// or `update_fact` points it for you.
    #[serde(default)]
    pub(crate) working_on: Option<String>,
    #[schemars(description = concat!(crate::arguments::clauses::sid_clause!(), " A session is bound to the bot that booted it; there is no way to write into another one."))]
    pub(crate) sid: String,
    #[schemars(description = crate::arguments::clauses::request_id_clause!())]
    // Read by the dispatch from the raw arguments, before the verb runs; the field
    // is here so the verb publishes the argument.
    #[allow(dead_code)]
    #[serde(default)]
    pub(crate) request_id: Option<String>,
}

/// Record one beat in this session's chronology, and optionally move what
/// it says it is working on.
impl Jojobot {
    pub(crate) fn journal_router() -> ToolRouter<Self> {
        ToolRouter::new().with_route((Self::journal_tool_attr(), Self::journal))
    }

    #[tool]
    #[doc = descriptions::description!()]
    pub(crate) async fn journal(
        &self,
        Parameters(args): Parameters<JournalArgs>,
    ) -> Result<Answer, McpError> {
        let caller = match self.identified(Some(&args.sid)) {
            Ok(caller) => caller,
            Err(refused) => return Ok(refused),
        };
        let focus = args.focus.as_deref().map(str::trim);
        if focus.is_some_and(str::is_empty) {
            return Ok(crate::caller::handle_declined(
                caller.sid.as_str(),
                "Nothing was written: a focus is empty. Omit `focus` to keep the current one, \
                 or send one line saying what you are working on now.",
            ));
        }
        if let Some(Err(refused)) = focus.map(jojobot_domain::session::validate_focus) {
            return session_declined(refused, caller.sid.as_str());
        }
        let pointed = args
            .working_on
            .as_deref()
            .map(str::trim)
            .map(str::to_string);
        if let Some(handle) = pointed
            .as_ref()
            .filter(|at| !at.is_empty() && !at.contains(':'))
        {
            let how = format!(
                "'{handle}' is no handle: `working_on` takes kind:slug, for example work:sigma"
            );
            return memory_declined("journal", MemoryError::InvalidSubject(how));
        }
        let today = self.dated_as(Some(&caller), None).await?;
        let (moved, headline) = (focus.map(str::to_string), display_line(&args.entry));
        let said = Said {
            entry: args.entry,
            focus: moved.clone(),
            headline,
            day: caller.day,
        };
        let bot = caller.bot.clone();
        // **The entry, the focus it moves and the thing its bot works on are one save.** A record
        // of the bot's work that cannot be written leaves it as it was, and the entry lands.
        let journal = move |turn: &mut Turn<'_>| {
            let told = turn.journal(said)?;
            let mut unpointed = None;
            if let Some(at) = pointed {
                let at = Some(EntityId(at)).filter(|at| !at.0.is_empty());
                at.as_ref().map(|at| turn.thing(at)).transpose()?;
                let marked = crate::memory::working_on::point(turn, &bot, at.as_ref(), today);
                unpointed = marked.err();
            }
            let entry = jojobot_domain::request::json_text(told.entry.id.as_str());
            Ok::<_, Refused>(((told, unpointed), format!("{{\"entry\":{entry}}}")))
        };
        let (
            Told {
                before,
                after,
                entry,
            },
            unpointed,
        ) = match self.in_the_run(&caller, journal).await {
            Ok(told) => told,
            Err(refused) => return self.run_declined("journal", refused, &caller),
        };
        let (session, now) = (after.card.0.as_str(), after.focus.as_str());
        if let Some(unread) = unpointed {
            tracing::error!(error = %unread, "the entry landed and working_on did not");
            let body = serde_json::json!({
                "status": "partial",
                "wrote": true,
                "recorded": "entry",
                "not_recorded": "working_on",
                "session": session,
                "entry": entry_receipt_json(&entry),
                "why": unread.to_string(),
                "how_to_proceed": "The entry IS recorded — do not send this call again, or the \
                                   entry lands twice. Send working_on again on your next journal \
                                   beat.",
            });
            let layers = Vec::from_iter(self.run_and_key(&caller, session).await);
            return Ok(composed_receipt(body, layers));
        }
        let body = serde_json::json!({
            "session": session,
            "entry": entry_receipt_json(&entry),
            "focus": moved.as_ref().map(|_| now),
        });
        let mut changed = match &before {
            Some(_) => Changed::default(),
            None => Changed::created(session),
        }
        .and(Changed::value(
            session,
            ENTRY,
            None,
            Some(entry.id.as_str()),
        ));
        if moved.is_some() || before.is_none() {
            let was = before.as_ref().map(|run| run.focus.as_str());
            changed = changed.and(Changed::value(session, FOCUS, was, Some(now)));
        }
        let mut layers = changed.layers();
        let entries = crate::answer::counted(after.entries.len(), "entry", "entries");
        layers.extend(crate::answer::postcondition_layers(format!(
            "Recorded as a new entry at the end of this session's chronology. Its chronology is \
             now {entries} long. No earlier entry was rewritten; only the newest one can be amended."
        )));
        layers.extend(self.run_and_key(&caller, session).await);
        Ok(composed_receipt(body, layers))
    }

    /// **One write of a run's own chronology.** It renews the leases its run holds, as every write
    /// does.
    pub(crate) async fn in_the_run<T: Send + 'static>(
        &self,
        caller: &Caller,
        say: impl FnOnce(&mut Turn<'_>) -> Result<(T, String), Refused> + Send + 'static,
    ) -> Result<T, Refused> {
        let job = self.capture_job(&Actor::Bot(caller.bot.clone()), Default::default());
        let said = self.decided(job, Some(caller.run.clone()), say).await?;
        self.renew_role_claims(&caller.bot, caller.sid.as_str(), self.clock().now())
            .await;
        Ok(said)
    }

    /// Why a run's own write was refused.
    pub(crate) fn run_declined(
        &self,
        verb: &'static str,
        refused: Refused,
        caller: &Caller,
    ) -> Result<Answer, McpError> {
        match refused {
            Refused::Run(refused) => session_declined(refused, caller.sid.as_str()),
            Refused::Memory(refused) => memory_declined(verb, refused),
            other => Err(crate::answer::lane_error(SessionError::Store(
                other.to_string(),
            ))),
        }
    }

    /// **That the `sid` and the `session` are one run**, told until it is taught.
    pub(crate) async fn run_and_key(&self, caller: &Caller, session: &str) -> Option<Layer> {
        let untaught = self
            .untaught(crate::teaching::SESSION_ID_DOMAIN, caller)
            .await;
        untaught.then(|| crate::teaching::session_id_layer(caller.sid.as_str(), session))
    }
}

impl Jojobot {
    /// **Renew the lease of every role this run holds.** Best-effort: the write it rides on has
    /// landed, so a renewal that fails is logged and the lease ends when it would have.
    pub(crate) async fn renew_role_claims(
        &self,
        bot: &EntityId,
        claimant: &str,
        now: jiff::Timestamp,
    ) {
        let job = crate::memory::capture_job::engine_capture_job(self.clock());
        let renewed = self.writes.renew_leases(claimant, now);
        let renewed = Box::pin(jojobot_domain::log::claims::job::within(job, renewed)).await;
        if let Err(error) = renewed {
            tracing::warn!(%error, %bot, "a role's lease could not be renewed");
        }
    }

    /// **The renewal a write makes, for the run behind `sid`**: every write
    /// renews, and every read of the caller's own box does, so each verb that is
    /// one of those and has no beat calls this. One place for the lookup
    /// (rule 498). A call that carries no handle, or one that opens no run,
    /// renews nothing. Best-effort, as [`Jojobot::renew_role_claims`] is.
    pub(crate) async fn renew_role_claims_of(&self, sid: Option<&str>) {
        if let Ok(Some(caller)) = self.caller(sid) {
            self.renew_role_claims(&caller.bot, caller.sid.as_str(), self.clock().now())
                .await;
        }
    }

    /// **The renewal a read makes, which the read does not wait for.**
    ///
    /// A due renewal is a memory write, and a write waits for the gate every
    /// write waits for. A poll that waited for it sat behind a merge for as long
    /// as the merge took. This starts the renewal on its own task, with the
    /// moment of the call, and returns at once; the task is not cut when the
    /// answer goes out. The renewal is best-effort already, and its failures are
    /// logged by [`Jojobot::renew_role_claims`] and never reach the answer. A
    /// claimant with a renewal running starts no second one, so polls that arrive
    /// while the gate is busy do not queue renewals behind it.
    pub(crate) fn renew_role_claims_after_answer(&self, caller: Option<&Caller>) {
        let Some(caller) = caller.cloned() else {
            return;
        };
        let claimant = caller.sid.as_str().to_string();
        let Some(running) = self.registry.role_renewals().begin(&claimant) else {
            tracing::debug!(bot = %caller.bot, role_renewal = "skipped", "a role renewal is already running; this poll starts none");
            return;
        };
        tracing::debug!(bot = %caller.bot, role_renewal = "after_the_answer", "the role renewal runs after the answer");
        let server = self.clone();
        let now = self.clock().now();
        tokio::spawn(async move {
            if tokio::time::timeout(
                super::renewals::RENEWAL_TIMEOUT,
                server.renew_role_claims(&caller.bot, &claimant, now),
            )
            .await
            .is_err()
            {
                tracing::warn!(bot = %caller.bot, "a role renewal ran past its timeout and was cut off");
            }
            drop(running);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::with_args;
    use crate::harness::*;
    use crate::memory::testing::*;
    use crate::session::probes::{runs_of, seeded_closed};
    use crate::session::testing::*;
    use serde_json::json;

    /// **A beat names the entry it added, the focus it moved and the record it
    /// brought into being** (card 1333), all on the run's public name.
    ///
    /// The first beat of a run creates its record; a later one does not. A beat
    /// that sends the focus the run already holds moves nothing, so it names no
    /// focus; one that sends a new focus names what it was and what it is.
    #[tokio::test]
    async fn a_beat_names_the_entry_the_focus_and_the_record_it_made() {
        let jojobot = handler();
        make_bot(&jojobot, "gamma").await;
        let sid = booted(&jojobot, "gamma").await;
        let beat = |entry: &str, focus: Option<&str>| {
            let (jojobot, sid) = (&jojobot, sid.clone());
            let (entry, focus) = (entry.to_string(), focus.map(str::to_string));
            async move {
                json_of(
                    &jojobot
                        .call("journal", json!({"entry": entry,"focus": focus,"sid": sid}))
                        .await
                        .expect("journal call ok"),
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

        let first = beat("set out to read the plan", Some("reading the plan")).await;
        let run = first["session"].clone();
        assert_eq!(
            first["changed"].as_array().map(Vec::len),
            Some(3),
            "{first}"
        );
        let created = named(&first, "created").unwrap_or_else(|| panic!("created: {first}"));
        assert_eq!(created["on"], run, "{first}");
        let entry = named(&first, "entry").unwrap_or_else(|| panic!("entry: {first}"));
        assert_eq!(entry["on"], run, "{first}");
        assert_eq!(entry["to"], first["entry"]["id"], "{first}");
        assert!(entry.get("from").is_none(), "{first}");
        let focus = named(&first, "focus").unwrap_or_else(|| panic!("focus: {first}"));
        assert_eq!(focus["on"], run, "{first}");
        assert_eq!(focus["to"], "reading the plan", "{first}");
        assert!(focus.get("from").is_none(), "{first}");

        // The same focus again: the entry is new, the record and the focus are not.
        let second = beat("read the first page", Some("reading the plan")).await;
        assert_eq!(
            second["changed"].as_array().map(Vec::len),
            Some(1),
            "{second}"
        );
        let entry = named(&second, "entry").unwrap_or_else(|| panic!("entry: {second}"));
        assert_eq!(entry["to"], second["entry"]["id"], "{second}");
        assert_ne!(entry["to"], first["entry"]["id"], "{second}");

        let third = beat("moved on to the budget", Some("reading the budget")).await;
        assert_eq!(
            third["changed"].as_array().map(Vec::len),
            Some(2),
            "{third}"
        );
        let focus = named(&third, "focus").unwrap_or_else(|| panic!("focus: {third}"));
        assert_eq!(focus["from"], "reading the plan", "{third}");
        assert_eq!(focus["to"], "reading the budget", "{third}");
        assert!(named(&third, "created").is_none(), "{third}");
    }

    /// **A first beat that sends no focus still names the focus the record
    /// took** (card 2347). The record is made with a focus derived from the
    /// entry, so the focus moved from nothing to that line. A later beat with no
    /// focus moves nothing, which is the control: it names the entry alone.
    #[tokio::test]
    async fn a_first_beat_with_no_focus_names_the_focus_it_derived() {
        let jojobot = handler();
        make_bot(&jojobot, "gamma").await;
        let sid = booted(&jojobot, "gamma").await;

        let first = journal_entry(&jojobot, &sid, "set out to read the plan").await;
        let changed = first["changed"]
            .as_array()
            .unwrap_or_else(|| panic!("a list of changes: {first}"));
        let focus = changed
            .iter()
            .find(|c| c["what"] == "focus")
            .unwrap_or_else(|| panic!("the derived focus is named: {first}"));
        assert_eq!(focus["on"], first["session"], "{first}");
        assert_eq!(focus["to"], "set out to read the plan", "{first}");
        assert!(focus.get("from").is_none(), "nothing was held: {first}");

        let second = journal_entry(&jojobot, &sid, "read the first page").await;
        assert!(
            second["changed"]
                .as_array()
                .unwrap_or_else(|| panic!("a list of changes: {second}"))
                .iter()
                .all(|c| c["what"] != "focus"),
            "a later beat with no focus moves none: {second}"
        );
    }

    /// **A caller who saves tokens is still told what its session id is.** The
    /// ledger spends the teaching when the answer is built, so a layer the
    /// budget dropped would be lost for good.
    #[tokio::test]
    async fn a_first_beat_under_token_saving_still_teaches_the_session_id() {
        let jojobot = handler();
        let sid = writing_as(&jojobot);

        let first = crate::settings::CALL_BUDGET
            .scope(
                crate::settings::TokenSaving::on(),
                journal_entry(&jojobot, &sid, "set out to read the plan"),
            )
            .await;
        assert!(first["teaching"].is_array(), "{first}");
    }

    /// **A beat says what now stands and what it left alone.**
    ///
    /// A chronology is append-only and only its newest entry can be amended,
    /// so a beat changes nothing that came before it. That is the same fear
    /// the memory writes answer — an agent that suspects a write overwrites
    /// what it already sent writes less than it knows — and a session's
    /// chronology is the one record whose whole value is that nothing thins it
    /// out.
    ///
    /// **The count is what makes the line worth reading**, so it is what this
    /// pins: a constant sentence cannot say the chronology got longer.
    #[tokio::test]
    async fn a_beat_says_the_chronology_only_grew() {
        let jojobot = handler();
        let sid = writing_as(&jojobot);

        let first = journal_entry(&jojobot, &sid, "set out to find why the boot is slow").await;
        let opening = first["postcondition"]
            .as_str()
            .unwrap_or_else(|| panic!("a write states what now stands: {first}"))
            .to_string();
        assert!(
            opening.contains('1'),
            "the line has to say how long the chronology now is: {first}",
        );

        let second =
            journal_entry(&jojobot, &sid, "found it: the index rebuilds on every read").await;
        assert!(
            second["postcondition"]
                .as_str()
                .expect("a write states what now stands")
                .contains('2'),
            "a second beat and the line still says one, so it is not counting: {second}",
        );
    }

    /// **The count reads as English at one and at none.**
    ///
    /// A real model read *"1 entries long"* off this line in a paid run. The
    /// line exists to be read by something that reasons about what it says, so
    /// prose that announces itself as generated spends the trust the line was
    /// added to build.
    #[tokio::test]
    async fn the_chronology_count_reads_as_english_at_one() {
        let jojobot = handler();
        let sid = writing_as(&jojobot);
        let first = journal_entry(&jojobot, &sid, "set out to find why the boot is slow").await;
        let line = first["postcondition"].as_str().expect("a line").to_string();
        assert!(
            line.contains("1 entry") && !line.contains("1 entries"),
            "the singular case reads as generated text: {line}",
        );

        let second = journal_entry(&jojobot, &sid, "found it").await;
        let plural = second["postcondition"].as_str().expect("a line");
        assert!(
            plural.contains("2 entries"),
            "…and the plural still has to be plural: {plural}",
        );
    }

    /// **A call that half succeeded says so, and says which half.**
    ///
    /// One journal call carries an entry and a focus. In production the entry
    /// committed, the focus rolled back, and the answer was a flat error —
    /// indistinguishable from nothing-happened, which is the safe reading
    /// everywhere else on this surface and the dangerous one here. The natural
    /// retry appends the entry a second time beside the one already recorded.
    ///
    /// Both halves are asserted, because the obvious one passes on its own:
    /// the caller learns the entry landed AND is told not to repeat the call.
    /// **A beat is answered with a receipt, not with the beat.**
    ///
    /// The caller wrote the entry in the call it is reading the answer to, so
    /// the text is the one thing in that answer it already holds — and a
    /// journal entry is prose at the length prose reaches, which makes this the
    /// most expensive echo a session pays for, once per beat, all run long.
    ///
    /// **Both halves.** What must go is the text; what must stay is everything
    /// the caller could not know — the id the entry was given, the moment
    /// jojobot stamped it, the session it landed in — plus the byte count and
    /// the opening, which is how a caller tells two beats apart without the
    /// bodies. A test for the absence alone passes on an empty answer.
    #[tokio::test]
    async fn a_beat_is_receipted_without_shipping_the_entry_back() {
        let jojobot = handler();
        make_bot(&jojobot, "gamma").await;
        let sid = booted(&jojobot, "gamma").await;
        let entry = "read the hand-off, scoped the slice, and found the guard already covered it";

        let body = json_of(
            &jojobot
                .call("journal", json!({"entry": entry,"sid": sid.clone()}))
                .await
                .expect("journal ok"),
        );

        assert_eq!(
            body["entry"]["text"],
            serde_json::Value::Null,
            "the author of the entry is the one reader it teaches nothing: {body}"
        );
        assert_eq!(body["entry"]["text_elided"], true, "{body}");
        assert_eq!(
            body["entry"]["text_bytes"],
            entry.len(),
            "the count is of what was stored, so a caller learns a trim happened: {body}"
        );
        assert!(
            body["entry"]["text_head"]
                .as_str()
                .is_some_and(|head| entry.starts_with(&head[..20])),
            "…and enough of the opening to tell two beats apart: {body}"
        );
        assert!(
            body["entry"]["id"].is_string(),
            "the id the entry was given is what a caller cannot know: {body}"
        );
        assert!(
            body["entry"]["at"].is_string(),
            "…and when it landed: {body}"
        );
        assert!(
            body["session"].is_string(),
            "the run the beat landed in is named: {body}"
        );

        // The whole thing is still reachable, and the answer says by which call.
        let how = body["entry"]["how_to_read"].as_str().expect("a way to it");
        assert!(
            how.contains("start_here"),
            "eliding is never silent — it names the call that returns it: {how}"
        );
    }

    /// Writing to a closed run must say something different depending on
    /// which end it reached, because the way forward is different: an
    /// abandoned run reopens, and telling its owner to start a new one
    /// instead sends them to fork the work they were trying to continue.
    #[tokio::test]
    async fn writing_to_a_closed_run_says_which_end_it_reached() {
        let jojobot = with_sessions();
        make_bot(&jojobot, "gamma").await;

        let stopped = seeded_closed(
            &jojobot,
            "gamma",
            "t030",
            "reading the hand-off",
            SessionState::Abandoned,
            30,
        )
        .await;
        let told = seeded_closed(
            &jojobot,
            "gamma",
            "t001",
            "a finished piece of work",
            SessionState::Wrapped,
            1,
        )
        .await;

        let advice = |session: &SessionId| {
            let jojobot = &jojobot;
            let sid = as_run(jojobot, "gamma", session);
            async move {
                let body = blocked(
                    &jojobot
                        .call("journal", json!({"entry": "one more thing","sid": sid}))
                        .await
                        .expect("a closed session is an answer, not a protocol failure"),
                );
                body["how_to_proceed"].as_str().expect("advice").to_string()
            }
        };

        let on_stopped = advice(&stopped).await;
        assert!(
            on_stopped.contains("resume") && on_stopped.contains("start_here"),
            "a run that stopped is picked back up, not replaced: {on_stopped}"
        );
        assert!(
            on_stopped.contains("no bot"),
            "…and a caller that lost its bot name is told which call lists the bots: {on_stopped}"
        );
        assert!(
            !on_stopped.contains("belongs to a new session"),
            "…and it must not send the caller off to fork the work: {on_stopped}"
        );

        // The description that calls a wrapped run the last word carries the
        // wrap_code in the same sentence: a wrap hands one back.
        let tools = crate::Jojobot::tool_router().list_all();
        let journal = tools
            .iter()
            .find(|t| t.name == "journal")
            .expect("journal is served");
        let description = journal.description.as_deref().unwrap_or_default();
        let at = description
            .find("is the last word")
            .expect("the description says a wrapped run is the last word");
        let sentence = description[at..].split(". ").next().expect("a sentence");
        assert!(
            sentence.contains("wrap_code"),
            "the exception rides in the sentence that states the rule: {sentence}"
        );

        let on_told = advice(&told).await;
        assert!(
            on_told.contains("story has been told"),
            "a told story names the reason this end is the last word: {on_told}"
        );
        assert!(
            on_told.contains("wrap_code") && on_told.contains("start_here"),
            "…and names the wrap_code route to one last change: {on_told}"
        );
        assert!(
            !on_told.contains("Journal"),
            "…and never a shared Journal, which is not a thing here: {on_told}"
        );
        assert!(
            on_told.contains("new run") && on_told.contains("no resume"),
            "…and there the next run really is the way forward: {on_told}"
        );
    }

    /// **A handle written into a beat is stored as a link and served as the handle
    /// the thing wears today.** The wrap's answer carries the chronology, so a
    /// rename between the beat and the wrap shows in the answer.
    #[tokio::test]
    async fn a_beat_naming_a_thing_reads_under_the_name_the_thing_wears_after_a_rename() {
        let jojobot = handler();
        make_bot(&jojobot, "gamma").await;
        let sid = booted(&jojobot, "gamma").await;
        jojobot
            .call(
                "add_entity",
                with_args(
                    add_args("thing", "kettle", "kettle"),
                    json!({"sid": sid.clone()}),
                ),
            )
            .await
            .expect("the thing is added");
        jojobot
            .call(
                "journal",
                json!({"entry": "looked at @thing:kettle again","sid": sid.clone()}),
            )
            .await
            .expect("journal answers");
        jojobot
            .call(
                "rename_entity",
                json!({"handle": "thing:kettle","to": "thing:teapot","sid": sid.clone()}),
            )
            .await
            .expect("rename answers");
        let wrapped = json_of(
            &jojobot
                .call("wrap_session", json!({"story": "done","sid": sid}))
                .await
                .expect("wrap answers"),
        );
        let told = wrapped.to_string();
        assert!(told.contains("@thing:teapot again"), "{told}");
        assert!(!told.contains("@thing:kettle"), "{told}");
    }

    /// **The way a link is stored belongs to jojobot**: a beat that carries it is refused
    /// with nothing written, and the same words as a handle land.
    #[tokio::test]
    async fn a_beat_written_the_way_a_link_is_stored_is_refused_and_writes_nothing() {
        let jojobot = handler();
        make_bot(&jojobot, "gamma").await;
        let sid = booted(&jojobot, "gamma").await;
        let refused = blocked(
            &jojobot
                .call(
                    "journal",
                    json!({"entry": "found @#k7h2mn","sid": sid.clone()}),
                )
                .await
                .expect("a refusal is an answer"),
        );
        assert!(refused.to_string().contains("@#"), "{refused}");
        assert!(
            runs_of(&jojobot, "bot:gamma").into_iter().all(|run| run
                .entries
                .iter()
                .all(|entry| !entry.text.contains("k7h2mn"))),
            "nothing was written"
        );
    }

    /// **A run's focus and its handover read a thing under the handle it wears now**, on a
    /// list of runs and at the next boot as on a wrap: the first write's focus is a link, and
    /// every read renders it.
    #[tokio::test]
    async fn a_focus_and_a_handover_read_a_renamed_thing_under_its_new_handle() {
        let jojobot = handler();
        make_bot(&jojobot, "gamma").await;
        let sid = booted(&jojobot, "gamma").await;
        jojobot
            .call(
                "add_entity",
                with_args(
                    add_args("thing", "kettle", "kettle"),
                    json!({"sid": sid.clone()}),
                ),
            )
            .await
            .expect("the thing is added");
        let other = as_bot(&jojobot, "gamma");
        jojobot
            .call(
                "journal",
                json!({"entry": "began","focus": "fixing @thing:kettle","sid": other.clone()}),
            )
            .await
            .expect("journal answers");
        jojobot
            .call(
                "wrap_session",
                json!({"story": "left @thing:kettle on the stove","sid": other}),
            )
            .await
            .expect("wrap answers");
        jojobot
            .call(
                "rename_entity",
                json!({"handle": "thing:kettle","to": "thing:teapot","sid": sid.clone()}),
            )
            .await
            .expect("rename answers");
        let listed = json_of(
            &jojobot
                .call("list_runs", serde_json::json!({"sid": sid}))
                .await
                .expect("the list answers"),
        )
        .to_string();
        assert!(listed.contains("fixing @thing:teapot"), "{listed}");
        let booted_again = json_of(
            &jojobot
                .call(
                    "start_here",
                    serde_json::json!({"bot": "gamma", "resume": "new"}),
                )
                .await
                .expect("the boot answers"),
        )
        .to_string();
        assert!(
            booted_again.contains("left @thing:teapot on the stove"),
            "{booted_again}"
        );
        assert!(!booted_again.contains("@#"), "{booted_again}");
        assert!(!listed.contains("@#"), "{listed}");
    }

    /// **A run's chronology reads a renamed thing under its new handle**: the whole
    /// chronology a recall of the run shows is rendered, never the stored link.
    #[tokio::test]
    async fn a_recalled_chronology_reads_a_renamed_thing_under_its_new_handle() {
        let jojobot = handler();
        make_bot(&jojobot, "gamma").await;
        let sid = booted(&jojobot, "gamma").await;
        jojobot
            .call(
                "add_entity",
                with_args(
                    add_args("thing", "kettle", "kettle"),
                    json!({"sid": sid.clone()}),
                ),
            )
            .await
            .expect("the thing is added");
        journal_entry(&jojobot, &sid, "looked at @thing:kettle again").await;
        jojobot
            .call(
                "rename_entity",
                json!({"handle": "thing:kettle","to": "thing:teapot","sid": sid.clone()}),
            )
            .await
            .expect("rename answers");
        let run = run_named(&jojobot, &jojobot.run_opened(&sid).expect("the run").sid.0);
        let recalled = json_of(
            &jojobot
                .call(
                    "recall",
                    json!({"subject": format!("session:{}", run.id.0),"prose": true,"sid": sid}),
                )
                .await
                .expect("recall answers"),
        )
        .to_string();
        assert!(recalled.contains("@thing:teapot again"), "{recalled}");
        assert!(!recalled.contains("@#"), "{recalled}");
    }

    /// **A beat's wordings in a run's journal history read a renamed thing under its new
    /// handle**: the history recall shows is rendered, never the stored link.
    #[tokio::test]
    async fn a_journal_history_reads_a_renamed_thing_under_its_new_handle() {
        let jojobot = handler();
        make_bot(&jojobot, "gamma").await;
        let sid = booted(&jojobot, "gamma").await;
        jojobot
            .call(
                "add_entity",
                with_args(
                    add_args("thing", "kettle", "kettle"),
                    json!({"sid": sid.clone()}),
                ),
            )
            .await
            .expect("the thing is added");
        journal_entry(&jojobot, &sid, "looked at @thing:kettle").await;
        jojobot
            .call(
                "amend_journal",
                json!({"entry": "looked at @thing:kettle twice","sid": sid.clone()}),
            )
            .await
            .expect("amend answers");
        jojobot
            .call(
                "rename_entity",
                json!({"handle": "thing:kettle","to": "thing:teapot","sid": sid.clone()}),
            )
            .await
            .expect("rename answers");
        let run = run_named(&jojobot, &jojobot.run_opened(&sid).expect("the run").sid.0);
        let history = json_of(
            &jojobot
                .call("recall", json!({"subject": format!("session:{}", run.id.0),"history": "journal","sid": sid}))
                .await
                .expect("recall answers"),
        )
        .to_string();
        assert!(history.contains("@thing:teapot twice"), "{history}");
        assert!(!history.contains("@#"), "{history}");
    }

    /// **A run whose card id is not its public name takes a beat**: an older build wrote cards
    /// under ids of their own, and a beat lands in the run the card belongs to.
    #[tokio::test]
    async fn a_run_whose_card_is_not_its_name_takes_a_beat() {
        let registry = Arc::new(crate::sid::SessionRegistry::new());
        let memory = crate::harness::Served::before_the_sessions_import();
        let jojobot = connection_sharing(memory.clone(), registry);
        seed_bot_in(&memory, "gamma").await;
        import_legacy_run_on_card(&memory, "gamma", "t901", "card-t901", "an older run").await;
        let sid = as_run(
            &jojobot,
            "gamma",
            &jojobot_domain::session::SessionId("card-t901".into()),
        );
        journal_entry(&jojobot, &sid, "one more beat").await;
        assert!(
            run_named(&jojobot, "t901")
                .entries
                .iter()
                .any(|entry| entry.text == "one more beat"),
            "the beat landed in the run the card belongs to"
        );
    }

    /// **The refusal must name the identifier the caller actually carries.**
    ///
    /// The handle a caller passes is their `sid` — the only public name they
    /// hold (rule 205) — never the store's own internal session id. A refusal
    /// that named the internal id instead would leave a caller unable to tell
    /// that the run `ping` just called `wrapped` is the same one this refusal
    /// is about, because the two answers would be talking in two different
    /// vocabularies about the same run.
    #[tokio::test]
    async fn the_closed_refusal_names_the_sid_the_caller_carries_not_the_internal_id() {
        let jojobot = with_sessions();
        make_bot(&jojobot, "gamma").await;

        let told = seeded_closed(
            &jojobot,
            "gamma",
            "t002",
            "a finished piece of work",
            SessionState::Wrapped,
            1,
        )
        .await;
        let sid = as_run(&jojobot, "gamma", &told);

        let body = blocked(
            &jojobot
                .call(
                    "journal",
                    json!({"entry": "one more thing","sid": sid.clone()}),
                )
                .await
                .expect("a closed session is an answer, not a protocol failure"),
        );

        assert_eq!(
            body["attempted"],
            run_name(&jojobot, &sid),
            "the refusal must name the caller's own run: {body}"
        );
        assert!(
            !body.to_string().contains(&sid),
            "…and never repeat the key it was sent: {body}"
        );
    }

    /// **A boot that does nothing leaves nothing behind.** The card materializes
    /// on the first write and never before, which is what keeps "creation is an
    /// intentional act" true for the one verb whose job is to start something.
    #[tokio::test]
    async fn booting_writes_no_session_card_until_the_first_write() {
        let jojobot = with_sessions();
        make_bot(&jojobot, "gamma").await;

        let booted = boot(&jojobot, "gamma").await;
        assert_eq!(booted["session"]["available"], true);
        assert_eq!(booted["session"]["resumed"], false, "nothing was in flight");
        assert!(
            booted["session"]["session"].is_null(),
            "…and no card was written"
        );
        assert!(
            runs_of(&jojobot, "bot:gamma").is_empty(),
            "a boot that never works must leave no card at all"
        );

        // The first beat is what brings it into being.
        let sid = sid_of(&booted).expect("a handle");
        let journalled = journal_entry(&jojobot, &sid, "read the hand-off").await;
        let live = runs_of(&jojobot, "bot:gamma");
        assert_eq!(live.len(), 1, "the first entry materializes the card");
        assert_eq!(journalled["session"], live[0].id.0.as_str());
        assert_eq!(live[0].entries.len(), 1);
        assert_eq!(live[0].entries[0].text, "read the hand-off");
        assert_eq!(
            live[0].focus, "read the hand-off",
            "with nothing else to go on, what it first recorded is what it is doing"
        );
    }

    /// **THE BLOCKER: a first write is prose, and prose is not a focus.** The
    /// card materializes with a focus derived from the entry, so the focus's
    /// rules — one line, 200 characters, no backtick — were being applied to
    /// text nobody offered as a focus. A multi-line entry, a long story, or a
    /// one-liner naming code in backticks failed with `invalid entry` naming a
    /// `focus` parameter the caller never passed; the entry was dropped and no
    /// card appeared at all.
    ///
    /// The entry reaches the chronology **whole**. The focus is a glance, so it
    /// is derived: flattened, cut, and stripped of what a one-line display field
    /// cannot carry.
    #[tokio::test]
    async fn a_first_entry_is_prose_and_still_lands_whole() {
        let backticked = "started on `working_session`, which was the wrong shape";
        let long = "x".repeat(400);
        let cut = format!("{}…", "x".repeat(199));
        // The derived focus in full, not just its shape — a flatten that joined
        // with nothing would glue the words either side of a paragraph break
        // into one, and every rule-shaped assertion (no newline, no backtick,
        // within the cap) still holds of the glued line.
        let cases: [(&str, &str, &str); 3] = [
            (
                "multi-line",
                "read the hand-off\n\nthen scoped the slice",
                "read the hand-off then scoped the slice",
            ),
            (
                "backticked",
                backticked,
                "started on working_session, which was the wrong shape",
            ),
            ("over-long", &long, &cut),
        ];
        for (shape, entry, focus) in cases {
            let jojobot = with_sessions();
            make_bot(&jojobot, "gamma").await;
            let sid = booted(&jojobot, "gamma").await;

            let body = json_of(
                &jojobot
                    .call("journal", json!({"entry": entry,"sid": sid}))
                    .await
                    .unwrap_or_else(|e| panic!("a {shape} first entry must not error: {e:?}")),
            );
            assert_ne!(body["status"], "blocked", "{shape}: {body}");

            let live = runs_of(&jojobot, "bot:gamma");
            assert_eq!(live.len(), 1, "{shape}: the card must materialize");
            assert_eq!(
                live[0].entries[0].text,
                jojobot_domain::session::normalize_entry(entry),
                "{shape}: the entry reaches the chronology whole"
            );
            assert_eq!(
                live[0].focus, focus,
                "{shape}: the derived focus is display text, word for word"
            );
            assert!(
                live[0].focus.chars().count() <= 200,
                "{shape}: …and it is cut to fit: {:?}",
                live[0].focus
            );
        }
    }

    /// A focus the caller passed IS validated as a focus — the rules were never
    /// wrong, only misapplied. Its refusal names the parameter they actually
    /// sent, and it is a blocked ANSWER rather than a protocol error: a caller
    /// mistake does not leave through the error channel (rule 68).
    ///
    /// **The whole call is refused, so nothing is written.** The screen runs
    /// before the entry is appended, which is what lets the caller fix the
    /// argument and send the same call again — the alternative left the entry
    /// recorded and the focus unmoved, and reported that as jojobot's own
    /// storage failing.
    #[tokio::test]
    async fn an_explicit_focus_is_still_held_to_the_focus_rules() {
        let jojobot = with_sessions();
        make_bot(&jojobot, "gamma").await;
        let sid = booted(&jojobot, "gamma").await;

        // **On a session that is already open**, which is the case that bites:
        // the entry appends before the focus moves, so a screen placed after
        // the append refuses the call with the entry already on the record.
        jojobot
            .call(
                "journal",
                json!({"entry": "read the hand-off","sid": sid.clone()}),
            )
            .await
            .expect("the first beat lands");

        let body = blocked(
            &jojobot
                .call(
                    "journal",
                    json!({"entry": "scoped the slice","focus": "two\nlines","sid": sid}),
                )
                .await
                .expect("a caller mistake is an answer, not a protocol failure"),
        );
        assert_eq!(body["wrote"], false, "{body}");
        let advice = body["how_to_proceed"].as_str().expect("advice");
        let said = jojobot_domain::session::validate_focus("two\nlines")
            .expect_err("a focus over two lines is refused")
            .to_string();
        assert!(
            advice.contains(&said),
            "the refusal names the fault.\n  wanted: {said}\n  got: {advice}"
        );

        let live = runs_of(&jojobot, "bot:gamma");
        let texts: Vec<&str> = live[0].entries.iter().map(|e| e.text.as_str()).collect();
        assert_eq!(
            texts,
            ["read the hand-off"],
            "a refused call writes nothing at all — not even the entry it carried"
        );
    }

    /// **A blank focus is refused before anything is written, and the refusal
    /// names the focus.** The screen used to skip a blank one, so the entry was
    /// appended and the focus then refused by the store, and the caller was told
    /// that jojobot's own storage had failed: a caller's mistake dressed as a
    /// fault (rule 130). Both shapes of a blank, on a run that is not open yet
    /// and on one that is. **The positive is in the same case**: a focus with
    /// words is taken, so the screen did not start refusing everything.
    #[tokio::test]
    async fn a_blank_focus_is_refused_before_the_entry_is_appended() {
        for blank in ["", "   "] {
            let jojobot = with_sessions();
            make_bot(&jojobot, "gamma").await;
            let sid = booted(&jojobot, "gamma").await;
            let journal = |entry: &str, focus: Option<&str>| {
                let jojobot = &jojobot;
                let sid = sid.clone();
                let args = json!({"entry": entry,"focus": focus.map(str::to_string),"sid": sid});
                async move { json_of(&jojobot.call("journal", args).await.expect("an answer")) }
            };

            // A run that is not open yet: the blank focus is refused, and no
            // record comes into being.
            let first = journal("scoped the slice", Some(blank)).await;
            assert_eq!(first["status"], "blocked", "{blank:?}: {first}");
            assert_eq!(first["wrote"], false, "{blank:?}: {first}");
            assert_eq!(
                first["fix_by"], "change",
                "{blank:?}: the call itself must change: {first}"
            );
            assert!(
                runs_of(&jojobot, "bot:gamma").is_empty(),
                "{blank:?}: a refused call brought no record into being"
            );

            // A run that is open: the entry is not appended either.
            let opened = journal("read the hand-off", Some("reading the hand-off")).await;
            assert_ne!(
                opened["status"], "blocked",
                "{blank:?}: a focus with words is taken: {opened}"
            );
            let second = journal("moved on", Some(blank)).await;
            assert_eq!(second["status"], "blocked", "{blank:?}: {second}");
            assert!(second.get("recorded").is_none(), "{blank:?}: {second}");
            let live = runs_of(&jojobot, "bot:gamma");
            let texts: Vec<&str> = live[0].entries.iter().map(|e| e.text.as_str()).collect();
            assert_eq!(
                texts,
                ["read the hand-off"],
                "{blank:?}: nothing was appended"
            );
            assert_eq!(
                live[0].focus, "reading the hand-off",
                "{blank:?}: the focus stands"
            );
        }
    }

    /// **The whole arc through the surface:** boot, journal with a focus, amend
    /// the beat, wrap. The focus is current truth and the chronology is history,
    /// and the wrap writes the story to both the session and the Journal.
    #[tokio::test]
    async fn the_session_arc_through_the_handler() {
        let jojobot = with_sessions();
        make_bot(&jojobot, "gamma").await;
        let sid = booted(&jojobot, "gamma").await;

        let first = json_of(
            &jojobot
                .call("journal", json!({"entry": "read the hand-off and scoped the slice","focus": "building the session context","sid": sid.clone()}))
                .await
                .expect("journal ok"),
        );
        assert_eq!(first["focus"], "building the session context");
        assert!(
            first["entry"]["beat"].is_null(),
            "a session's own entry is not a beat"
        );

        let amended = json_of(
            &jojobot
                .call("amend_journal", json!({"entry": "read the hand-off and scoped the slice properly","sid": sid.clone()}))
                .await
                .expect("amend ok"),
        );
        assert_eq!(amended["entry"]["id"], first["entry"]["id"], "in place");

        let wrapped = json_of(
            &jojobot
                .call("wrap_session", json!({"story": "built the session context; the sweep is lazy until M8","sid": sid.clone()}))
                .await
                .expect("wrap ok"),
        );
        assert_eq!(wrapped["session"]["state"], "wrapped");
        // **Wrapping publishes NOWHERE.** It told the story into a shared
        // Journal document, and the operator's ruling deletes that: the journal
        // goes dark until events land, and a wrap is the session's own record
        // closing.
        assert!(
            wrapped.get("journal").is_none(),
            "a wrap publishes nowhere, so it reports no publication: {wrapped}"
        );
        assert!(
            !jojobot
                .reads
                .scan()
                .expect("scan ok")
                .iter()
                .any(|doc| doc.title.trim() == "Journal"),
            "…and no shared Journal document was brought into being"
        );

        let read = jojobot
            .run_of_card(&SessionId(
                first["session"].as_str().expect("a session id").to_string(),
            ))
            .expect("read ok");
        let texts: Vec<&str> = read.entries.iter().map(|e| e.text.as_str()).collect();
        // The story is stored exactly as written; the closing entry's own
        // field carries the unpublished focus beside it, never folded in.
        assert_eq!(
            texts,
            vec![
                "read the hand-off and scoped the slice properly",
                "built the session context; the sweep is lazy until M8",
            ],
            "two entries: the amended one, and the story, unchanged"
        );
        assert_eq!(
            read.entries[1].closing_focus.as_deref(),
            Some("building the session context"),
            "…with the unpublished focus on the closing entry's own field"
        );
    }

    /// **The role a case holds, claimed through the door, and the handler's
    /// memory beside it** so the case can age the lease by writing its moment
    /// the way time would have left it.
    async fn holding_dev_dispatch() -> (Jojobot, crate::harness::Served, String) {
        let memory = crate::harness::Served::bare();
        let jojobot = handler_on(&memory);
        make_bot(&jojobot, "gamma").await;
        let booted = json_of(
            &jojobot
                .call(
                    "start_here",
                    json!({"claim": "dev-dispatch","bot": "gamma"}),
                )
                .await
                .expect("start_here ok"),
        );
        assert_eq!(booted["session"]["claim"]["status"], "taken", "{booted}");
        let sid = sid_of(&booted).expect("a handle");
        (jojobot, memory, sid)
    }

    /// **A beat renews the session's own role claim — no second mechanism.**
    /// The claim's own `claimed_at` field must actually move, not merely
    /// survive: a claim that renewed only in name would still read `stale`
    /// once its original threshold passed. The lease is aged past the renewal
    /// age first, because a write inside that age renews nothing.
    #[tokio::test]
    async fn a_beat_renews_the_session_s_own_role_claim() {
        let (jojobot, memory, sid) = holding_dev_dispatch().await;
        age_role_lease(&memory, "dev-dispatch", 10);

        let before = jojobot
            .reads
            .fields(&EntityId("role:dev-dispatch".into()))
            .expect("fields ok");
        let claimed_at_before = before
            .get("claimed_at")
            .cloned()
            .expect("the claim's own field is present");
        let holder_before = before
            .get("holder")
            .cloned()
            .expect("the claim's own holder is present");

        journal_entry(&jojobot, &sid, "did some of the work").await;

        let after = jojobot
            .reads
            .fields(&EntityId("role:dev-dispatch".into()))
            .expect("fields ok");
        assert_ne!(
            after.get("claimed_at"),
            Some(&claimed_at_before),
            "the beat must move the claim's own timestamp, not merely leave it standing: {after:?}"
        );
        assert_eq!(
            after.get("holder"),
            Some(&holder_before),
            "…and the holder is unchanged by a renewal: {after:?}"
        );
    }

    /// **A holder's many writes leave the lease record bounded.** Every write
    /// by the holder used to rewrite the lease moment, so the record gained a
    /// write per write for as long as the role was held. Twenty beats and
    /// twenty captures inside the renewal age write the moment no more than
    /// the claim itself did, the holder still holds, and the lease is still
    /// fresh. Paired with the aged case above, where the same beat DOES write.
    #[tokio::test]
    async fn a_holders_many_writes_leave_the_lease_record_bounded() {
        let (jojobot, _memory, sid) = holding_dev_dispatch().await;
        let role = EntityId("role:dev-dispatch".into());
        let key = "claimed_at";
        let written_by_the_claim = jojobot.reads.history(&role, key).expect("history ok");
        assert_eq!(
            written_by_the_claim.len(),
            1,
            "the case rests on the claim writing the moment once: {written_by_the_claim:?}"
        );

        for n in 0..20 {
            journal_entry(&jojobot, &sid, &format!("beat number {n}")).await;
            capture_ok(
                &jojobot,
                with_args(
                    capture_args("person:alpha", &format!("a claim number {n}")),
                    json!({"sid": sid.clone()}),
                ),
            )
            .await;
        }

        let writes = jojobot.reads.history(&role, key).expect("history ok");
        assert_eq!(
            writes.len(),
            1,
            "forty writes inside the renewal age rewrote the lease moment: {writes:?}"
        );
        let fields = jojobot.reads.fields(&role).expect("fields ok");
        assert_eq!(
            fields.get("holder"),
            Some(&run_name(&jojobot, &sid)),
            "the holder still holds: {fields:?}"
        );
    }

    /// **Renewals past the renewal age keep the lease moment in the heartbeat home.** The
    /// bounded case above stays inside the renewal age, where nothing is
    /// written. Here the lease is aged before each beat, so every beat renews:
    /// the moment moves each time, and the holder's history stays at the one
    /// write the claim made, because a renewal appends nothing.
    #[tokio::test]
    async fn renewals_past_the_renewal_age_add_no_write_to_the_claim() {
        let (jojobot, memory, sid) = holding_dev_dispatch().await;
        let role = EntityId("role:dev-dispatch".into());
        let mut seen = Vec::new();
        for n in 0..5 {
            age_role_lease(&memory, "dev-dispatch", 10);
            journal_entry(&jojobot, &sid, &format!("aged beat number {n}")).await;
            let fields = jojobot.reads.fields(&role).expect("fields ok");
            seen.push(fields.get("claimed_at").cloned().expect("a moment"));
        }
        let moved: std::collections::BTreeSet<_> = seen.iter().collect();
        assert_eq!(
            moved.len(),
            5,
            "every aged beat renewed, so every moment is new: {seen:?}"
        );
        let holder = jojobot.reads.history(&role, "holder").expect("history ok");
        assert_eq!(
            holder.len(),
            1,
            "five renewals rewrote no holder: {holder:?}"
        );
    }

    /// **A lease still lapses once it is old enough, and a write inside the
    /// renewal age does not stretch it.** Forty-six minutes after the last
    /// renewal a rival takes the role; forty-four minutes after, it is
    /// refused. The write the holder made at the start did not move the moment.
    #[tokio::test]
    async fn a_lease_still_lapses_after_the_lease_window_without_a_renewal() {
        let claim_as_rival = |jojobot: &Jojobot| {
            let jojobot = jojobot.clone();
            async move {
                json_of(
                    &jojobot
                        .call(
                            "start_here",
                            json!({"claim": "dev-dispatch","bot": "gamma","resume": "new"}),
                        )
                        .await
                        .expect("start_here ok"),
                )
            }
        };

        let (jojobot, memory, sid) = holding_dev_dispatch().await;
        journal_entry(&jojobot, &sid, "a write inside the renewal age").await;
        age_role_lease(&memory, "dev-dispatch", 44);
        let inside = claim_as_rival(&jojobot).await;
        // A lease 44 minutes old is still held.
        assert_eq!(inside["session"]["claim"]["status"], "refused", "{inside}");

        age_role_lease(&memory, "dev-dispatch", 46);
        let past = claim_as_rival(&jojobot).await;
        // A lease 46 minutes old with no renewal has lapsed.
        crate::harness::assert_lease_had_lapsed(&past);
    }

    /// A beat on a session holding no role claim does nothing extra and
    /// still lands — the renewal path is silent when there is nothing of
    /// this session's own to renew.
    #[tokio::test]
    async fn a_beat_with_no_role_claim_still_lands() {
        let jojobot = handler();
        make_bot(&jojobot, "gamma").await;
        let sid = booted(&jojobot, "gamma").await;

        let body = json_of(
            &jojobot
                .call(
                    "journal",
                    json!({"entry": "no role was ever claimed here","sid": sid.clone()}),
                )
                .await
                .expect("journal ok"),
        );
        assert!(body["entry"]["id"].is_string(), "{body}");
    }

    /// A session verb on a connection that never booted is blocked with the way
    /// forward — jojobot will not guess which identity made the call.
    #[tokio::test]
    async fn a_session_verb_without_a_boot_is_blocked_with_the_way_forward() {
        let jojobot = with_sessions();
        let body = json_of(
            &jojobot
                .call("journal", json!({"entry": "who am i","sid": String::new()}))
                .await
                .expect("call ok"),
        );
        assert_eq!(body["status"], "blocked");
        let how = body["how_to_proceed"].as_str().expect("advice");
        // The remedy must be one that works on the caller's next call: it
        // must name `bot`, the address that survives a fresh connection, or
        // the very next call lands back here.
        assert!(
            how.contains("`sid`"),
            "the way out names the address: {how}"
        );
    }
}

#[cfg(test)]
mod surface_tests;
