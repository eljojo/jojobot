//! `list_runs` — See your own bot's past runs, in every state — a read that
//! begins, closes and sweeps none of them.
//!
//! One verb, one file: its arguments, the description a caller reads,
//! and an entrypoint that chains the systems below it.

use super::*;
use crate::answer::STATUS_BAR_ROOM;
use jojobot_domain::text::Capped;

/// How many runs come back when the caller does not say — the same twenty
/// `search` and `list_sent` answer with, and for the same reason: an answer
/// nobody sized is an answer that grows until it is unreadable.
const DEFAULT_LIMIT: usize = 20;

/// Arguments to `list_runs`.
#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub struct ListRunsArgs {
    /// How many runs to return, newest first. Defaults to twenty.
    #[serde(default)]
    #[schemars(range(min = 1))]
    pub(crate) limit: Option<u32>,
    /// **How many of the newest runs you have already read.** The answer names
    /// the `offset` that returns the next part whenever it left runs out;
    /// repeat the same call with it. Defaults to 0. An offset past the last run
    /// answers no runs and a `past_the_end` note naming it, so an empty page is
    /// never mistaken for a bot that has no runs.
    #[serde(default)]
    pub(crate) offset: Option<u32>,
    /// **Your session id**, exactly as the boot door returned it. It is what
    /// tells jojobot which bot is asking — there is no other way to name
    /// whose runs this reads, and no way to name a different one.
    #[serde(default)]
    pub(crate) sid: Option<String>,
}

/// See your own bot's past runs, in every state — a read that begins,
/// closes and sweeps none of them.
#[tool_router(router = list_runs_router, vis = "pub(crate)")]
impl Jojobot {
    #[tool(
        description = "See YOUR OWN bot's past runs — every one this identity has had, in \
                       whatever state it reached, what each was working on, and when. \
                       WHOSE RUNS IS NOT AN ARGUMENT: the `sid` you pass says which bot is \
                       asking, exactly as it does for journal, and there is no way to name a \
                       different identity's runs. \
                       It is a plain read: nothing here is begun, closed or swept. A bot with no \
                       runs comes back with an empty list. A run counted since the counts began \
                       carries `calls` and `refused`; recall of one run adds \
                       `calls_<verb>`, `refused_<verb>` and `refused_<verb>_<word>`. Each run \
                       carries its name (`run`, the name start_here takes to resume the run once it has gone quiet; a wrapped run reopens only through its wrap_code — \
                       never its key, which a list does not show), \
                       what it was working on last, its state (active · wrapped · abandoned), \
                       when it began, when it last had anything to show for itself, and how many \
                       beats its chronology holds — never the chronology itself. For a run's chronology \
                       without resuming it, read recall with kind: session and prose: true. Read a live or abandoned run's \
                       beats by resuming it through start_here; the most recently wrapped run's \
                       closing story arrives there too, as the handover. Each run also carries `served_since_compaction` and `served_lifetime`, which \
                       replace `served` (the characters answered since its last compaction, and \
                       over its whole life, each with a token estimate, never a real \
                       tokenisation), and `compactions`, how many it reported. A compaction \
                       resets served_since_compaction; the weekly totals are kind usage (view: \
                       usage). An unreadable run carries `unreadable`, `fix_by: person` and no moments. Newest first. Twenty newest by default: \
                       `limit` is the size of a page. An answer stops at the answer ceiling, never \
                       mid-run, and whatever it leaves out is counted under not_shown with the \
                       `offset` that reads the next part: repeat the same call with it. A call \
                       with no `sid` at all comes back status: blocked — \
                       jojobot will not guess whose runs to read."
    )]
    // TEMPORARY(9.3.6) `q-936-answer-path` off the composer, list_runs.
    pub(crate) async fn list_runs(
        &self,
        Parameters(args): Parameters<ListRunsArgs>,
    ) -> Result<CallToolResult, McpError> {
        let caller = match self.identified(args.sid.as_deref()) {
            Ok(caller) => caller,
            Err(refused) => return Ok(refused),
        };
        // **A page of no runs is refused**, as `search` and `list_sent` refuse
        // it. It cut every run and named the offset it was given as the one
        // that reads the rest, so following that pointer repeated the same call.
        if args.limit == Some(0) {
            return Ok(crate::caller::handle_declined(
                "",
                "limit must be at least 1: it is the size of a page. Leave it off for the \
                 twenty newest, or send a larger limit."
                    .to_string(),
            ));
        }
        // **A read that begins, closes and sweeps nothing.** It names which runs, in
        // what state, and two numbers about their beats, never the chronology; a
        // caller asking what it has run is not the caller starting one. Read by the
        // shared reader, which says who may read a bot's runs (rule 444).
        // A read that shows a count waits for the counts queued before it.
        self.counting.settle().await;
        let read = match crate::memory::view_run::read_runs(
            &self.session_log,
            &jojobot_domain::actor::Actor::Bot(caller.bot.clone()),
            &jojobot_query_api::RunsAsk {
                bot: Some(caller.bot.clone()),
                ..Default::default()
            },
        )
        .await
        {
            Ok(read) => read,
            Err(jojobot_query_api::RunsFailed::Unreadable(e)) => return Err(session_error(e)),
            // A bot asking for its own runs is never refused them.
            Err(jojobot_query_api::RunsFailed::NotYours) => Default::default(),
        };
        // **A run whose imported record could not be read is listed after the runs
        // that read**, named with why and with no moment (rule 130).
        let runs: Vec<Listed> = read
            .summaries
            .into_iter()
            .map(Listed::Run)
            .chain(read.unreadable.into_iter().map(Listed::Damaged))
            .collect();
        // `limit` is the size of a page and `offset` is how many runs the caller
        // has already read, so a page is a window of the ordered list and the
        // ceiling can make it shorter.
        let held = runs.len();
        let limit = args.limit.map_or(DEFAULT_LIMIT, |l| l as usize);
        let offset = args.offset.map_or(0, |o| o as usize);
        let page: Vec<_> = runs.into_iter().skip(offset).take(limit).collect();

        // **What each run on the page called and was refused**, in one read of the
        // runs on it.
        let calls = self
            .session_log
            .read(|view| {
                page.iter()
                    .filter_map(|listed| match listed {
                        Listed::Run(run) => Some(run),
                        Listed::Damaged(_) => None,
                    })
                    .map(|run| jojobot_domain::log::sessions::run_calls(view.sessions, &run.run))
                    .collect::<Result<Vec<_>, _>>()
            })
            .ok_or_else(|| {
                session_error(jojobot_domain::session::SessionError::Unreadable {
                    what: "the sessions State is not available".into(),
                })
            })?
            .map_err(session_error)?
            .concat();

        // **Rendered first, so the page can be filled against the ceiling.**
        let rendered: Vec<(serde_json::Value, usize)> = page
            .iter()
            .map(|listed| {
                let session = match listed {
                    Listed::Damaged(damaged) => {
                        let json = named_unreadable(damaged);
                        let size = json.to_string().chars().count() + 1;
                        return (json, size);
                    }
                    Listed::Run(session) => session,
                };
                let mut json = serde_json::json!({
                    // **The run's public name, read off the record — never
                    // minted, and never a key.** A key is shown once, to the
                    // run it opens. A card written before names were kept goes
                    // by its own id.
                    "run": session.run_name(),
                    "working_on": session.focus,
                    "state": session.state.as_token(),
                    "started_at": session.started_at.to_string(),
                    "last_beat": session.last_beat.to_string(),
                    "entry_count": session.entry_count,
                    "served_since_compaction": served_json(session.served_chars),
                    "served_lifetime": served_json(session.served_lifetime()),
                    "compactions": session.compactions,
                });
                // **A run with no count kept has no totals, and says nothing**
                // rather than saying none: the counts began after the first runs.
                let verbs = jojobot_domain::usage::run_verbs(&calls, &session.run);
                if !verbs.is_empty() {
                    let (made, refused) = jojobot_domain::usage::call_totals(&verbs);
                    json["calls"] = made.into();
                    json["refused"] = refused.into();
                }
                let size = json.to_string().chars().count() + 1;
                (json, size)
            })
            .collect();

        // The envelope with its run list empty, and the block that names what
        // was left out at its widest, so what ships is under the ceiling.
        let envelope = |count: usize| {
            serde_json::json!({
                "bot": caller.bot.as_str(),
                "count": count,
                "runs_total": held,
                "how_to_read": "this is which runs, in what state, and when — not their \
                                chronology, which grows without bound. Resume a live or \
                                abandoned run through start_here to read its beats; the most \
                                recently wrapped run's closing story arrives there too, as the \
                                handover.",
                "runs": [],
            })
        };
        // **The block is counted under its key**, as it rides the answer: the
        // key is characters the answer spends too.
        let rest = envelope(page.len()).to_string().chars().count()
            + crate::answer::under_key("not_shown", &crate::answer::not_shown(held, held, "runs"))
            + STATUS_BAR_ROOM;
        let kept = Capped::beside(rest).head(&rendered, |(_, size)| *size);
        let mut answer = envelope(kept.kept().len());
        answer["runs"] = kept
            .kept()
            .iter()
            .map(|(json, _)| json.clone())
            .collect::<Vec<_>>()
            .into();
        // **Eliding is never silent.** This says how many runs there are after
        // the ones above and which call reads them; it is absent when nothing
        // was cut rather than saying "0 left out".
        if held > offset + kept.kept().len() {
            answer["not_shown"] = crate::answer::not_shown(
                held - offset - kept.kept().len(),
                offset + kept.kept().len(),
                "runs",
            );
        }
        // **An empty page past the last run says so**, as `list_sent`, `search`,
        // `recall` and `list_entities` do: an empty page with no note reads as
        // "this bot has no runs".
        if page.is_empty() && offset > 0 && offset >= held {
            answer["past_the_end"] = format!(
                "offset {offset} is past the last of the {held} runs this read lists, so \
                 nothing is left to read"
            )
            .into();
        }
        json_result(&answer)
    }
}

/// **One entry of the list**: a run that read, or an imported record that could not.
enum Listed {
    Run(jojobot_domain::log::sessions::Summary),
    Damaged(jojobot_domain::log::sessions::Unreadable),
}

/// **A run whose imported record cannot be read, named with why and with no moment**
/// (rule 130). **It carries `fix_by: person`**, because a record that cannot be read
/// is stored damage and no call a session makes repairs it.
fn named_unreadable(damaged: &jojobot_domain::log::sessions::Unreadable) -> serde_json::Value {
    serde_json::json!({
        "run": damaged.run.0,
        "unreadable": damaged.why,
        "fix_by": crate::answer::FixBy::Person.as_token(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::*;
    use crate::session::testing::*;

    /// A run of `bot`, put straight onto the log so the fixture can give it whatever
    /// state and age the case needs without paying for a boot. The newer the `nth`, the
    /// newer the run.
    async fn run(
        jojobot: &Jojobot,
        bot: &str,
        nth: u32,
        focus: &str,
    ) -> jojobot_domain::log::RunId {
        seed_run(
            jojobot,
            bot,
            fixture_sid(nth).as_str(),
            focus,
            jiff::Timestamp::now() - jiff::SignedDuration::from_hours(48)
                + jiff::SignedDuration::from_secs(i64::from(nth)),
        )
        .await
    }

    /// **A page of runs is cut by the call's own budget**, as every pager is:
    /// at a ceiling no run fits under, each part serves its first run whole and
    /// says it is over budget, and the parts still read every run once.
    #[tokio::test]
    async fn a_page_of_runs_obeys_the_call_ceiling_and_tiles_the_history() {
        use crate::answer::compose::Budget;
        use crate::settings::{CALL_BUDGET, TokenSaving};

        let jojobot = with_sessions();
        make_bot(&jojobot, "gamma").await;
        for nth in 0..3u32 {
            run(&jojobot, "gamma", nth, &format!("checking kiln {nth}")).await;
        }
        let sid = as_bot(&jojobot, "gamma");
        let mut seen = Vec::new();
        for offset in 0..3u32 {
            let answer = CALL_BUDGET
                .scope(
                    TokenSaving::with_budget(Budget {
                        layers: 0,
                        ceiling: 1,
                    }),
                    async {
                        json_of(
                            &jojobot
                                .list_runs(Parameters(ListRunsArgs {
                                    limit: Some(20),
                                    offset: Some(offset),
                                    sid: Some(sid.clone()),
                                }))
                                .await
                                .expect("list_runs answers"),
                        )
                    },
                )
                .await;
            let runs = answer["runs"].as_array().expect("runs");
            assert_eq!(runs.len(), 1, "{answer}");
            assert_eq!(answer["count"], 1, "{answer}");
            assert_eq!(answer["runs_total"], 3, "{answer}");
            assert!(answer["over_budget"].as_u64().is_some(), "{answer}");
            seen.push(runs[0]["working_on"].as_str().expect("a focus").to_string());
            if offset < 2 {
                assert_eq!(answer["not_shown"]["offset"], offset + 1, "{answer}");
                assert_eq!(answer["not_shown"]["count"], 2 - offset, "{answer}");
            } else {
                assert!(answer.get("not_shown").is_none(), "{answer}");
            }
        }
        assert_eq!(seen, ["checking kiln 2", "checking kiln 1", "checking kiln 0"]);
    }

    /// **The paired case.** A bot with a run in every state comes back with
    /// all of them, correctly stated per-state, in the same batch as a bot
    /// that has never run coming back saying so — never two unrelated tests,
    /// because the failure this guards against is a build that gets one half
    /// right and never notices the other.
    #[tokio::test]
    async fn every_state_comes_back_for_a_bot_that_ran_and_nothing_for_one_that_never_did() {
        let jojobot = with_sessions();
        make_bot(&jojobot, "gamma").await;
        make_bot(&jojobot, "delta").await;

        let active = run(&jojobot, "gamma", 1, "chasing the flaky test").await;
        let wrapped = run(&jojobot, "gamma", 2, "a finished piece of work").await;
        close_seeded(
            &jojobot,
            &wrapped,
            SessionState::Wrapped,
            jiff::Timestamp::now(),
        )
        .await;
        let abandoned = run(&jojobot, "gamma", 3, "reading the hand-off").await;
        close_seeded(
            &jojobot,
            &abandoned,
            SessionState::Abandoned,
            jiff::Timestamp::now(),
        )
        .await;

        let sid = as_run(&jojobot, "gamma", &SessionId(active.0.clone()));
        let body = json_of(
            &jojobot
                .list_runs(Parameters(ListRunsArgs {
                    limit: None,
                    offset: None,
                    sid: Some(sid),
                }))
                .await
                .expect("list_runs ok"),
        );
        assert_eq!(body["bot"], "bot:gamma");
        assert_eq!(body["count"], 3, "all three of gamma's runs: {body}");
        let by_focus: std::collections::HashMap<&str, &str> = body["runs"]
            .as_array()
            .expect("a list")
            .iter()
            .map(|r| {
                (
                    r["working_on"].as_str().expect("a focus"),
                    r["state"].as_str().expect("a state"),
                )
            })
            .collect();
        assert_eq!(
            by_focus,
            std::collections::HashMap::from([
                ("chasing the flaky test", "active"),
                ("a finished piece of work", "wrapped"),
                ("reading the hand-off", "abandoned"),
            ]),
            "every state, told apart, not just counted: {body}"
        );

        // **The other half, in the same batch.** A bot that has never run
        // comes back reporting so — not a blocked answer, not an error.
        let never_ran = as_bot(&jojobot, "delta");
        let empty = json_of(
            &jojobot
                .list_runs(Parameters(ListRunsArgs {
                    limit: None,
                    offset: None,
                    sid: Some(never_ran),
                }))
                .await
                .expect("list_runs ok"),
        );
        assert_eq!(empty["bot"], "bot:delta");
        assert_eq!(empty["count"], 0, "delta has never run: {empty}");
        assert_eq!(
            empty["runs"].as_array().expect("a list").len(),
            0,
            "{empty}"
        );
    }

    /// **A card with no stored name goes by its own id.** A card written before names
    /// were kept has none, and the list names it by the id it has rather than minting a
    /// name for a plain read.
    #[test]
    fn a_card_with_no_stored_name_is_listed_by_its_own_id() {
        let mut summary = jojobot_domain::log::sessions::Summary {
            run: jojobot_domain::log::RunId("old1".into()),
            id: jojobot_domain::log::SessionCardId("old1".into()),
            sid: None,
            bot: jojobot_domain::log::ObjectId("o1".into()),
            focus: "from before names were stored".into(),
            started_at: jiff::Timestamp::UNIX_EPOCH,
            started_on: None,
            state: SessionState::Abandoned,
            entry_count: 0,
            last_beat: jiff::Timestamp::UNIX_EPOCH,
            served_chars: 0,
            compactions: 0,
            served_set_back: 0,
        };
        assert_eq!(summary.run_name(), "old1");
        summary.sid = Some("t900".into());
        assert_eq!(summary.run_name(), "t900", "a stored name wins over the id");
    }

    /// **A read that begins nothing.** A bot with no run at all is answered
    /// with an empty list, not an error — and the board still holds nothing
    /// to resume afterward, which is what proves this did not materialize one.
    #[tokio::test]
    async fn list_runs_begins_no_session_for_a_bot_that_has_never_run() {
        let jojobot = with_sessions();
        make_bot(&jojobot, "gamma").await;
        let sid = booted(&jojobot, "gamma").await;

        let body = json_of(
            &jojobot
                .list_runs(Parameters(ListRunsArgs {
                    limit: None,
                    offset: None,
                    sid: Some(sid),
                }))
                .await
                .expect("list_runs ok"),
        );
        assert_eq!(body["count"], 0, "{body}");
        assert_eq!(
            jojobot
                .session_log
                .read(|view| jojobot_domain::log::sessions::run_counts(view.sessions).len())
                .expect("the State is lent"),
            0,
            "reading what has run must not be the thing that starts one"
        );
    }

    /// **A read that sweeps nothing.** A run stale enough for the sweep to
    /// close it stays exactly as it was — `active`, on the record and in the
    /// answer — because reading a bot's runs is not booting it.
    #[tokio::test]
    async fn list_runs_does_not_sweep_a_stale_active_run() {
        let jojobot = with_sessions();
        make_bot(&jojobot, "gamma").await;

        // Past ABANDONED_AFTER, and never closed — what `start_here`'s own
        // sweep would mark abandoned on the next boot.
        let stale = seed_run(
            &jojobot,
            "gamma",
            "t900",
            "a run nobody has touched in days",
            jiff::Timestamp::now()
                - jojobot_domain::session::ABANDONED_AFTER
                - jiff::SignedDuration::from_hours(1),
        )
        .await;

        let sid = as_run(&jojobot, "gamma", &SessionId(stale.0.clone()));
        let body = json_of(
            &jojobot
                .list_runs(Parameters(ListRunsArgs {
                    limit: None,
                    offset: None,
                    sid: Some(sid),
                }))
                .await
                .expect("list_runs ok"),
        );
        assert_eq!(
            body["runs"][0]["state"], "active",
            "the answer must not report a sweep this call never ran: {body}"
        );
        assert_eq!(
            jojobot
                .session_log
                .read(|view| {
                    jojobot_domain::log::sessions::session(view.sessions, &stale)
                        .expect("the run is held")
                        .state
                })
                .expect("the State is lent"),
            SessionState::Active,
            "…and the record itself must be untouched"
        );
    }

    /// **Own runs only.** The bot is derived from the `sid`'s own binding —
    /// there is no argument that names one, so a caller holding a different
    /// identity's runs cannot reach them by asking.
    #[tokio::test]
    async fn list_runs_never_reaches_another_identitys_runs() {
        let jojobot = with_sessions();
        make_bot(&jojobot, "gamma").await;
        make_bot(&jojobot, "delta").await;

        let mine = run(&jojobot, "gamma", 1, "my own work").await;
        run(&jojobot, "delta", 2, "not mine to see").await;
        run(&jojobot, "delta", 3, "nor this one").await;

        let sid = as_run(&jojobot, "gamma", &SessionId(mine.0.clone()));
        let body = json_of(
            &jojobot
                .list_runs(Parameters(ListRunsArgs {
                    limit: None,
                    offset: None,
                    sid: Some(sid),
                }))
                .await
                .expect("list_runs ok"),
        );
        assert_eq!(body["count"], 1, "only gamma's one run: {body}");
        assert_eq!(body["runs"][0]["working_on"], "my own work");
    }

    /// **A page of no runs is refused**, as `search` and `list_sent` refuse it.
    /// It cut every run and named the offset it was given as the one that reads
    /// the rest, so following that pointer repeated the same call. A page of one
    /// run beside it still reads, so the refusal is about the size and not about
    /// the verb.
    #[tokio::test]
    async fn a_limit_of_no_runs_is_refused_and_a_limit_of_one_reads_one() {
        let jojobot = with_sessions();
        make_bot(&jojobot, "gamma").await;
        for n in 0..3u32 {
            run(&jojobot, "gamma", n, &format!("run number {n}")).await;
        }
        let sid = as_bot(&jojobot, "gamma");

        let refused = json_of(
            &jojobot
                .list_runs(Parameters(ListRunsArgs {
                    limit: Some(0),
                    offset: None,
                    sid: Some(sid.clone()),
                }))
                .await
                .expect("list_runs answers"),
        );
        assert_eq!(refused["status"], "blocked", "{refused}");
        assert!(
            refused.get("runs").is_none() && refused.get("not_shown").is_none(),
            "a refused page carries no runs and no pointer to follow: {refused}"
        );

        let one = json_of(
            &jojobot
                .list_runs(Parameters(ListRunsArgs {
                    limit: Some(1),
                    offset: None,
                    sid: Some(sid),
                }))
                .await
                .expect("list_runs ok"),
        );
        assert_eq!(one["count"], 1, "{one}");
        assert_eq!(one["not_shown"]["offset"], 1, "{one}");
    }

    /// **An empty page past the last run says so**, as `list_sent`, `search`,
    /// `recall` and `list_entities` do: an empty page with no note reads as "this
    /// bot has no runs". Paired in one case: an offset inside the list reads its
    /// last runs and carries no note, and a bot with no runs at offset 0 answers
    /// its ordinary empty answer.
    #[tokio::test]
    async fn an_offset_past_the_last_run_says_it_is_past_the_end() {
        let jojobot = with_sessions();
        make_bot(&jojobot, "gamma").await;
        make_bot(&jojobot, "delta").await;
        for n in 0..12u32 {
            run(&jojobot, "gamma", n, &format!("run number {n}")).await;
        }
        let list = |bot: &'static str, offset: u32| {
            let jojobot = &jojobot;
            async move {
                json_of(
                    &jojobot
                        .list_runs(Parameters(ListRunsArgs {
                            limit: None,
                            offset: Some(offset),
                            sid: Some(as_bot(jojobot, bot)),
                        }))
                        .await
                        .expect("list_runs ok"),
                )
            }
        };

        let past = list("gamma", 40).await;
        assert_eq!(past["count"], 0, "{past}");
        let note = past["past_the_end"]
            .as_str()
            .unwrap_or_else(|| panic!("an empty page past the last run says so: {past}"));
        assert!(
            note.contains("40") && note.contains("12"),
            "the note names the offset and the number of runs: {note}"
        );

        let at_end = list("gamma", 12).await;
        assert!(
            at_end["past_the_end"].is_string(),
            "an offset equal to the number of runs is past the last one: {at_end}"
        );

        let inside = list("gamma", 10).await;
        assert_eq!(inside["count"], 2, "the last two runs: {inside}");
        assert!(inside.get("past_the_end").is_none(), "{inside}");

        let none = list("delta", 0).await;
        assert_eq!(none["count"], 0, "{none}");
        assert!(
            none.get("past_the_end").is_none(),
            "a bot with no runs has nothing to be past: {none}"
        );
    }

    /// A limit cuts the list and names what it left out, exactly as
    /// `list_sent`'s does — and a list that fits carries no marker at all.
    #[tokio::test]
    async fn a_limit_cuts_the_list_and_names_what_it_left_out() {
        let jojobot = with_sessions();
        make_bot(&jojobot, "gamma").await;
        for n in 0..4u32 {
            run(&jojobot, "gamma", n, &format!("run number {n}")).await;
        }
        let sid = as_bot(&jojobot, "gamma");

        let cut = json_of(
            &jojobot
                .list_runs(Parameters(ListRunsArgs {
                    limit: Some(2),
                    offset: None,
                    sid: Some(sid.clone()),
                }))
                .await
                .expect("list_runs ok"),
        );
        assert_eq!(cut["count"], 2, "{cut}");
        assert_eq!(cut["runs_total"], 4);
        assert_eq!(cut["not_shown"]["count"], 2);
        assert_eq!(
            cut["not_shown"]["offset"], 2,
            "the part that reads the runs left out starts after the two shown: {cut}"
        );

        let whole = json_of(
            &jojobot
                .list_runs(Parameters(ListRunsArgs {
                    limit: None,
                    offset: None,
                    sid: Some(sid),
                }))
                .await
                .expect("list_runs ok"),
        );
        assert_eq!(whole["count"], 4);
        assert!(
            whole["not_shown"].is_null(),
            "nothing was cut, so nothing says it was: {whole}"
        );
    }

    /// The size of an answer as the surface serves it: the body, one newline
    /// and the status bar's room, counted in characters as the ceiling is.
    fn served_size(body: &serde_json::Value) -> usize {
        body.to_string().chars().count() + 1 + crate::answer::STATUS_BAR_ROOM
    }

    /// **A bot with more runs than one answer can hold is read in parts.** Every
    /// part is under the ceiling, the offset each names reads the next, and the
    /// parts together are exactly the runs that were begun, newest first, none
    /// twice and none skipped.
    #[tokio::test]
    async fn a_long_history_is_read_in_parts_under_the_ceiling_with_none_twice_and_none_skipped() {
        const RUNS: u32 = 150;
        let jojobot = with_sessions();
        make_bot(&jojobot, "gamma").await;
        for n in 0..RUNS {
            // A focus may hold 200 characters; this one is 176.
            let focus = format!(
                "run {n:03} {}",
                "weighing the kiln ledger against the flue ".repeat(4)
            );
            run(&jojobot, "gamma", n, &focus).await;
        }
        let sid = as_bot(&jojobot, "gamma");

        let mut seen: Vec<String> = Vec::new();
        let mut offset = 0u32;
        let mut parts = 0;
        loop {
            let part = json_of(
                &jojobot
                    .list_runs(Parameters(ListRunsArgs {
                        limit: Some(1000),
                        offset: Some(offset),
                        sid: Some(sid.clone()),
                    }))
                    .await
                    .expect("list_runs ok"),
            );
            parts += 1;
            assert!(
                served_size(&part) <= jojobot_domain::text::ANSWER_CEILING,
                "part {parts} passes the ceiling at {}",
                served_size(&part)
            );
            assert_eq!(part["runs_total"], RUNS, "{}", part["not_shown"]);
            let runs = part["runs"].as_array().expect("a list");
            assert!(
                !runs.is_empty(),
                "a part with no run cannot be walked on from"
            );
            seen.extend(
                runs.iter()
                    .map(|r| r["working_on"].as_str().expect("a focus")[..7].to_string()),
            );
            match part["not_shown"]["offset"].as_u64() {
                Some(next) => {
                    assert_eq!(
                        next as usize,
                        seen.len(),
                        "the offset named is the count of runs already read"
                    );
                    offset = next as u32;
                }
                None => break,
            }
        }
        assert!(
            parts >= 3,
            "a hundred and fifty long runs take three parts at least: {parts}"
        );
        let expected: Vec<String> = (0..RUNS).rev().map(|n| format!("run {n:03}")).collect();
        assert_eq!(seen, expected, "every run once, newest first");
    }

    /// An `offset` skips the runs already read even when nothing needs the
    /// ceiling, so a caller paging by `limit` reads the whole history.
    #[tokio::test]
    async fn an_offset_skips_the_runs_already_read() {
        let jojobot = with_sessions();
        make_bot(&jojobot, "gamma").await;
        for n in 0..5u32 {
            run(&jojobot, "gamma", n, &format!("run number {n}")).await;
        }
        let sid = as_bot(&jojobot, "gamma");
        let page = json_of(
            &jojobot
                .list_runs(Parameters(ListRunsArgs {
                    limit: Some(2),
                    offset: Some(2),
                    sid: Some(sid),
                }))
                .await
                .expect("list_runs ok"),
        );
        let focus: Vec<&str> = page["runs"]
            .as_array()
            .expect("a list")
            .iter()
            .map(|r| r["working_on"].as_str().expect("a focus"))
            .collect();
        assert_eq!(focus, vec!["run number 2", "run number 1"], "{page}");
        assert_eq!(page["not_shown"]["offset"], 4, "{page}");
        assert_eq!(page["not_shown"]["count"], 1, "{page}");
    }

    /// **An imported record that could not be read is named beside the runs that
    /// read**, with its reason and no moment, and the count includes both (rule 130).
    #[tokio::test]
    async fn list_runs_names_an_unreadable_record_beside_the_runs_that_read() {
        let jojobot = with_sessions();
        make_bot(&jojobot, "gamma").await;
        let sound = run(&jojobot, "gamma", 1, "shelving").await;
        let damaged = run(&jojobot, "gamma", 2, "a damaged import").await;
        seed_unreadable(
            &jojobot,
            &damaged,
            "the legacy change has no readable kind and time",
            jiff::Timestamp::now(),
        )
        .await;
        let sid = as_bot(&jojobot, "gamma");
        let body = json_of(
            &jojobot
                .list_runs(Parameters(ListRunsArgs {
                    limit: None,
                    offset: None,
                    sid: Some(sid),
                }))
                .await
                .expect("list_runs ok"),
        );
        let runs = body["runs"].as_array().expect("a list of runs");
        assert_eq!(runs.len(), 3, "two runs and the unreadable record: {body}");
        let named = runs
            .iter()
            .find(|run| run.get("unreadable").is_some())
            .unwrap_or_else(|| panic!("the unreadable record is named: {body}"));
        assert_eq!(named["run"], damaged.0, "{body}");
        assert_eq!(
            named["fix_by"],
            crate::answer::FixBy::Person.as_token(),
            "{body}"
        );
        assert!(named.get("started_at").is_none(), "no moment: {body}");
        let read = runs
            .iter()
            .find(|run| run["run"] == sound.0)
            .expect("the sound run");
        assert!(read.get("unreadable").is_none(), "{body}");
        assert!(read["started_at"].is_string(), "{body}");
    }

    /// A caller learns the argument exists from the tool's own description.
    #[test]
    fn list_runs_description_names_offset() {
        let tools = Jojobot::tool_router().list_all();
        let tool = tools
            .iter()
            .find(|t| t.name == "list_runs")
            .expect("list_runs is a tool");
        let description = tool.description.as_deref().unwrap_or_default();
        assert!(description.contains("offset"), "{description}");
    }

    /// **The served figure has no path but reading the diff, and that is no
    /// path at all.** `list_runs` renders `served_since_compaction`,
    /// `served_lifetime` and `compactions` on every run (see the map above), but
    /// a caller who has only ever read the tool's own description has no way to
    /// learn the fields exist or that the token counts are estimates rather than
    /// a real tokenisation.
    #[test]
    fn list_runs_description_names_the_served_figure_and_its_estimate() {
        let tools = Jojobot::tool_router().list_all();
        let tool = tools
            .iter()
            .find(|t| t.name == "list_runs")
            .expect("list_runs is a tool");
        let description = tool.description.as_deref().unwrap_or_default();
        for name in ["served_since_compaction", "served_lifetime", "compactions"] {
            assert!(
                description.contains(name),
                "must name {name}, which each run carries: {description}"
            );
        }
        assert!(
            description.contains("estimate"),
            "must say the token figure is an estimate derived from characters: {description}"
        );
    }

    /// A call with no `sid` at all is blocked with the way to get one — the
    /// same refusal every other session verb gives a connection that never
    /// booted.
    #[tokio::test]
    async fn list_runs_without_a_sid_is_blocked_with_the_way_forward() {
        let jojobot = with_sessions();
        let body = blocked(
            &jojobot
                .list_runs(Parameters(ListRunsArgs {
                    limit: None,
                    offset: None,
                    sid: None,
                }))
                .await
                .expect("an answer, not a protocol failure"),
        );
        let how = body["how_to_proceed"].as_str().expect("advice");
        assert!(how.contains("start_here"), "{how}");
    }
}

#[cfg(test)]
mod surface_tests;
