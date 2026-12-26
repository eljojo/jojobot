#[cfg(test)]
mod tests {
use serde_json::json;
use crate::harness::with_args;
    use super::*;
    use crate::harness::*;
    use crate::mailboxes::testing::*;
    use crate::memory::testing::*;
    use crate::session::faults::SessionFaults;
    use crate::session::testing::*;
    use jojobot_domain::session::Sid;
    use jojobot_domain::teaching::{TeachingError, Teachings};
    use jojobot_domain::testing::NewFactSetters;

    /// **A resume that names a zone moves the run into it; one that names none
    /// leaves it where it was.**
    ///
    /// A run outlives a device hop, so the zone it began in is not always the
    /// zone it is being worked in — and a caller that said nothing has not
    /// asked for the fallback. Silently reframing a running session is the one
    /// thing this must not do, because nothing about it would be visible to the
    /// caller until a date came out wrong.
    ///
    /// **Both halves in one case**, because a build that always overwrote and a
    /// build that never did are each told apart by only one of them. The card
    /// is read back rather than the answer to the write: a zone the door
    /// changed in the process and not on the record is one a restart loses.
    #[tokio::test]
    async fn a_resume_moves_the_zone_only_when_it_names_one() {
        let jojobot = with_sessions();
        make_bot(&jojobot, "gamma").await;

        let sid = booted_in(&jojobot, "gamma", "Europe/Madrid", None).await;
        let name = run_name(&jojobot, &sid);
        // The record is lazy, so a write is what puts the run on it.
        journal_entry(&jojobot, &sid, "started").await;

        let zone_on_record = async || {
            runs_of(&jojobot, "gamma")
                .into_iter()
                .find(|s| s.sid.as_deref() == Some(name.as_str()))
                .expect("the run is on the record")
                .timezone
        };
        assert_eq!(zone_on_record().await.as_deref(), Some("Europe/Madrid"));

        // Picked up somewhere else, naming the new zone.
        let sid = booted_in(&jojobot, "gamma", "America/New_York", Some(&sid)).await;
        assert_eq!(
            zone_on_record().await.as_deref(),
            Some("America/New_York"),
            "a resume that names a zone moves the run into it",
        );

        // Picked up again, naming none: the run keeps what it had.
        boot_answering(&jojobot, "gamma", &sid).await;
        assert_eq!(
            zone_on_record().await.as_deref(),
            Some("America/New_York"),
            "…and a resume that names none leaves it where it was",
        );
    }

    /// **A resume names `today` and `timezone` independently — neither
    /// clears the other, and naming neither keeps both.** These used to
    /// share one `if let Some(zone) = timezone` guard, so a resume naming
    /// `today` alone never reached `set_day` at all, and one naming
    /// `timezone` alone cleared the day by calling `set_day(&handle, None)`.
    #[tokio::test]
    async fn a_resume_moves_the_day_independently_of_the_zone() {
        let jojobot = handler();
        make_bot(&jojobot, "gamma").await;
        ensure(&jojobot, "person:milhouse").await;

        let booted = boot_on(&jojobot, "gamma", "2026-03-15").await;
        let sid = sid_of(&booted).expect("a handle");
        journal_entry(&jojobot, &sid, "started").await;

        let day_of = async |sid: &str| {
            let mut args = capture_args("milhouse", "dated by the run");
            args["sid"] = serde_json::json!(sid.to_string());
            args["recorded_at"] = serde_json::json!(null);
            capture_ok(&jojobot, args).await["recorded_at"]
                .as_str()
                .expect("a capture is stamped with a day")
                .to_string()
        };
        assert_eq!(day_of(&sid).await, "2026-03-15");

        // `today` alone moves the day.
        let sid =
            sid_of(&boot_answering_dated(&jojobot, "gamma", &sid, Some("2026-04-01"), None).await)
                .expect("a resume hands back the run's new key");
        assert_eq!(
            day_of(&sid).await,
            "2026-04-01",
            "a resume naming today alone must move the day"
        );

        // `timezone` alone must not clear a day this call never named.
        let sid = sid_of(
            &boot_answering_dated(&jojobot, "gamma", &sid, None, Some("Europe/Madrid")).await,
        )
        .expect("a resume hands back the run's new key");
        assert_eq!(
            day_of(&sid).await,
            "2026-04-01",
            "a resume naming a zone alone must leave the day exactly where it was"
        );

        // Naming neither keeps both.
        let sid = sid_of(&boot_answering_dated(&jojobot, "gamma", &sid, None, None).await)
            .expect("a resume hands back the run's new key");
        assert_eq!(
            day_of(&sid).await,
            "2026-04-01",
            "a resume naming neither must leave the day exactly where it was"
        );
    }

    /// **`day_note` names the day a write will actually use, never the
    /// session row's own stale `started_on`.** After a resume moves the day,
    /// a further resume naming no day of its own must report — and a
    /// following capture must record under — the SAME day, read from the
    /// receipt rather than recomputed here.
    #[tokio::test]
    async fn a_resumed_days_note_names_the_day_a_capture_actually_records_under() {
        let jojobot = handler();
        make_bot(&jojobot, "gamma").await;
        ensure(&jojobot, "person:milhouse").await;

        let booted = boot_on(&jojobot, "gamma", "2026-03-15").await;
        let sid = sid_of(&booted).expect("a handle");
        journal_entry(&jojobot, &sid, "started").await;

        // Move the day.
        let sid =
            sid_of(&boot_answering_dated(&jojobot, "gamma", &sid, Some("2026-04-01"), None).await)
                .expect("a resume hands back the run's new key");

        // Resume again, naming no day of its own: the note must read the
        // moved day.
        let resumed = boot_answering(&jojobot, "gamma", &sid).await;
        let noted = resumed["session"]["day_note"]
            .as_str()
            .unwrap_or_else(|| panic!("a day note: {resumed}"));
        assert!(noted.contains("2026-04-01"), "{noted}");

        // And a capture on this same run, naming no day, must land on that
        // same day. The resume gave the run a new key; the old one is closed.
        let sid = sid_of(&resumed).expect("a resume hands back the run's new key");
        let mut args = capture_args("milhouse", "after the moved day");
        args["sid"] = serde_json::json!(sid.clone());
        args["recorded_at"] = serde_json::json!(null);
        let captured = capture_ok(&jojobot, args).await;
        assert_eq!(
            captured["recorded_at"], "2026-04-01",
            "the note and the write must agree: {captured}"
        );
    }

    /// **An anonymous boot is an orientation preview: nothing usable behind
    /// it.** The world and the snapshot, no identity, and above all no handle —
    /// a caller who was handed one would reasonably believe it addressed
    /// something, and there is nothing for it to address.
    #[tokio::test]
    async fn an_anonymous_boot_hands_back_no_handle_at_all() {
        let jojobot = with_sessions();
        make_bot(&jojobot, "gamma").await;

        let body = json_of(
            &jojobot
                .call("start_here", json!({}))
                .await
                .expect("start_here ok"),
        );
        assert!(
            body["identity"].is_null(),
            "no identity was claimed: {body}"
        );
        assert!(
            body["session"].is_null(),
            "and no session was begun: {body}"
        );
        // Asserted over the whole payload, not over the one key it would sit
        // on: a handle smuggled anywhere in this answer is a handle a caller
        // will try to use.
        assert!(
            !body.to_string().contains("\"sid\""),
            "an anonymous boot carries no handle anywhere: {body}"
        );

        // The arguments that act for a bot change nothing when none is named.
        let with_more = json_of(
            &jojobot
                .call(
                    "start_here",
                    json!({"claim": "dev-dispatch","agent": "gamma-agent","offer_code": "abc"}),
                )
                .await
                .expect("start_here ok"),
        );
        let without_clock = |of: &serde_json::Value| {
            let mut of = of.clone();
            of.as_object_mut().expect("an object").remove("clock");
            of
        };
        assert_eq!(without_clock(&with_more), without_clock(&body));
        let gamma = jojobot_domain::memory::EntityId("bot:gamma".into());
        assert!(jojobot.registry.held_runs_of(&gamma).is_empty());
    }

    /// **A wrapped run's story is what the door hands the next sitting — and
    /// it is never a session to resume.**
    ///
    /// 🚨 **Wrapping a run correctly used to make it disappear.** Only live and
    /// abandoned runs are offered, so the one sitting that closed properly —
    /// a real closing story, told for somebody with none of its context —
    /// vanished from the next boot, while every sitting that just stopped was
    /// still on the list. **Closing cleanly was how you became invisible**, and
    /// the measured behaviour followed: nobody wrapped a session again.
    ///
    /// ⚠️ **This is a design change and not a missed case.** `wrapped` stays
    /// terminal: nothing appends to it and it is NOT offered as something to
    /// resume. It is offered as a handover to READ. Conflating the two would
    /// break the never-auto-wrap rule and the resume rule at once.
    ///
    /// ⭐ **The pairing is the whole case**: the story reaches the door, and
    /// the run it came from is absent from `choices`. A build that simply added
    /// wrapped runs to the offer would pass the first half and break both
    /// rules.
    #[tokio::test]
    async fn a_wrapped_runs_story_reaches_the_door_and_is_not_offered_to_resume() {
        let jojobot = with_sessions();
        make_bot(&jojobot, "gamma").await;

        let sid = booted(&jojobot, "gamma").await;
        let wrapped_run = run_name(&jojobot, &sid);
        jojobot
            .call("journal", json!({"sid": sid.clone(),"entry": "found the boot spends nine seconds rebuilding the index","focus": "chasing the slow boot"}))
            .await
            .expect("journal ok");
        let story = "the index rebuild is the whole nine seconds. Next run should cache it \
                     rather than reading the store twice.";
        jojobot
            .call("wrap_session", json!({"sid": sid.clone(),"story": story}))
            .await
            .expect("wrap ok");

        let body = boot(&jojobot, "gamma").await;
        let handover = &body["session"]["handover"];
        assert!(
            handover["story"]
                .as_str()
                .is_some_and(|told| told.contains("cache it")),
            "the closing story never reaches the next sitting: {body}",
        );

        // ⛔️ **Terminal stays terminal.** The run is readable, not resumable.
        let offered: Vec<&str> = body["session"]["choices"]
            .as_array()
            .map(|cs| {
                cs.iter()
                    .filter_map(|c| c["run"].as_str())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        assert!(
            !offered.contains(&wrapped_run.as_str()),
            "a wrapped run is being offered as something to resume: {body}",
        );
    }

    /// **The handover is the run that WRAPPED last, not the one that STARTED
    /// last.**
    ///
    /// The list of a bot's runs sorts newest-start-first, and the handover used to take
    /// the first `Wrapped` run off that list — the newest START among the
    /// wrapped runs, not the newest CLOSE. A run started Monday, worked all
    /// week and wrapped Friday lost to a same-evening run started Wednesday,
    /// because Wednesday sorts ahead of Monday — so the next boot read the
    /// older story and never saw the newer one.
    ///
    /// **Both halves asserted**, because a build that always returned the
    /// week-long run's story would pass the first half by accident.
    #[tokio::test]
    async fn the_handover_is_the_run_that_wrapped_most_recently_not_the_one_that_started_most_recently()
     {
        let jojobot = with_sessions();
        make_bot(&jojobot, "gamma").await;
        let now = jiff::Timestamp::now();

        // Started Monday, worked all week, and is the run that wrapped LAST.
        let long_running = seed_run(
            &jojobot,
            "gamma",
            "t001",
            "the week-long piece of work",
            now - jiff::SignedDuration::from_hours(60),
        )
        .await;
        // A day of quiet abandons a run for a write, so the week has a beat in every day.
        for hours in [40, 20] {
            seed_append(
                &jojobot,
                &long_running,
                "still at it",
                now - jiff::SignedDuration::from_hours(hours),
            )
            .await;
        }
        seed_append(
            &jojobot,
            &long_running,
            "wrapped Friday evening — the story that must win",
            now - jiff::SignedDuration::from_hours(2),
        )
        .await;
        close_seeded(
            &jojobot,
            &long_running,
            SessionState::Wrapped,
            now - jiff::SignedDuration::from_hours(2),
        )
        .await;

        // Started Wednesday — AFTER the run above — and wrapped that same
        // evening, well BEFORE it: the newer start, the older close.
        let short_run = seed_run(
            &jojobot,
            "gamma",
            "t002",
            "a same-day errand",
            now - jiff::SignedDuration::from_hours(48),
        )
        .await;
        seed_append(
            &jojobot,
            &short_run,
            "wrapped Wednesday evening — the older close",
            now - jiff::SignedDuration::from_hours(46),
        )
        .await;
        close_seeded(
            &jojobot,
            &short_run,
            SessionState::Wrapped,
            now - jiff::SignedDuration::from_hours(46),
        )
        .await;

        let body = boot(&jojobot, "gamma").await;
        let story = body["session"]["handover"]["story"]
            .as_str()
            .expect("a story");
        assert!(
            story.contains("must win"),
            "the run that wrapped LAST must be the handover: {body}"
        );
        assert!(
            !story.contains("older close"),
            "…not the run that merely started later: {body}"
        );
        // A wrapped run is read-only unless its wrap_code is held, and the note
        // on every handover has to say so rather than call the run closed for good.
        let note = body["session"]["handover"]["note"]
            .as_str()
            .expect("a handover carries its note");
        assert!(
            note.contains("wrap_code"),
            "the handover note names the way a wrapped run reopens: {note}"
        );
    }

    /// **The handover is the run that was WRAPPED last, by the moment of its
    /// closing entry, and not the run that was WRITTEN to last.** The older run
    /// is wrapped first, then the newer one, then the older one is reopened for
    /// one last change: its last write is now the newest in the board, and its
    /// wrap is still the older. The handover is the newer run's story, at the
    /// newer run's wrap. Without the closing mark both halves would name the
    /// reopened run and the afterthought.
    #[tokio::test]
    async fn the_handover_follows_the_wrap_and_not_the_last_write_of_a_reopened_run() {
        let jojobot = with_sessions();
        make_bot(&jojobot, "gamma").await;
        let now = jiff::Timestamp::now();
        // A reopened run takes writes only inside its two hours, so the wraps and the
        // afterthoughts all sit within the last two hours.
        let minutes = |m: i64| now - jiff::SignedDuration::from_mins(m);

        // Each run is wrapped, reopened and given its afterthought before the next
        // one starts: starting a run ends the windows of the bot's older runs.
        let reopened =
            async |sid: &str, started: i64, story: &str, wrapped_at: i64, entry: &str, at: i64| {
                let run =
                    seed_run(&jojobot, "gamma", sid, "a piece of work", minutes(started)).await;
                seed_entry(
                    &jojobot,
                    &run,
                    NewEntry::manual(story, minutes(wrapped_at), None).closing(None),
                )
                .await;
                close_seeded(&jojobot, &run, SessionState::Wrapped, minutes(wrapped_at)).await;
                seed_window(
                    &jojobot,
                    &run,
                    "wc-testtesttest",
                    true,
                    minutes(wrapped_at - 1),
                )
                .await;
                seed_append(&jojobot, &run, entry, minutes(at)).await;
            };
        // The older run's afterthought is the newest in the board; the newer run's
        // comes after its own wrap, so the handover's moment has to be the wrap and
        // not that entry.
        reopened(
            "t001",
            300,
            "older story: wrapped first",
            90,
            "an afterthought on the older run",
            10,
        )
        .await;
        reopened(
            "t002",
            200,
            "newer story: wrapped second",
            60,
            "an afterthought on the newer run",
            20,
        )
        .await;

        let body = boot(&jojobot, "gamma").await;
        let handover = &body["session"]["handover"];
        let story = handover["story"].as_str().expect("a story");
        assert!(
            story.contains("newer story"),
            "the handover is the run wrapped last, not the one written to last: {handover}"
        );
        assert_eq!(
            handover["wrapped_at"].as_str(),
            Some(minutes(60).to_string().as_str()),
            "and it was wrapped at its own closing entry's moment: {handover}"
        );
    }

    /// **A run reopened in the shape an older build stored it hands over its
    /// closing entry, not its afterthought.** Before the closing mark existed a
    /// wrap carried the run's focus on its closing entry and marked nothing, and a
    /// run could already be reopened by its wrap code. Such a run holds entries
    /// after its closing one, none of them marked. Its story is the newest entry
    /// that carries the focus the wrap recorded, at that entry's moment; the pair
    /// beside it is a run with no such entry, whose last entry is still its story.
    #[tokio::test]
    async fn the_handover_of_a_run_reopened_in_the_old_shape_is_its_closing_entry() {
        let jojobot = with_sessions();
        make_bot(&jojobot, "gamma").await;
        let now = jiff::Timestamp::now();
        let minutes = |m: i64| now - jiff::SignedDuration::from_mins(m);

        // The older run: wrapped in the old shape (a focus, no mark), then
        // reopened and given an afterthought. Its story is the closing entry.
        let reopened = seed_run(&jojobot, "gamma", "t001", "a piece of work", minutes(300)).await;
        seed_entry(
            &jojobot,
            &reopened,
            NewEntry {
                closing_focus: Some("the piece of work, at the close".into()),
                ..NewEntry::manual("reopened story: the wrap", minutes(90), None)
            },
        )
        .await;
        close_seeded(&jojobot, &reopened, SessionState::Wrapped, minutes(90)).await;
        seed_window(&jojobot, &reopened, "wc-testtesttest", true, minutes(89)).await;
        seed_append(
            &jojobot,
            &reopened,
            "an afterthought on the reopened run",
            minutes(60),
        )
        .await;

        let body = boot(&jojobot, "gamma").await;
        let handover = &body["session"]["handover"];
        assert!(
            handover["story"]
                .as_str()
                .is_some_and(|story| story.contains("reopened story")),
            "the handover is the closing entry and not the afterthought: {handover}"
        );
        assert_eq!(
            handover["wrapped_at"].as_str(),
            Some(minutes(90).to_string().as_str()),
            "and it was wrapped at that entry's moment, not at the last beat: {handover}"
        );

        // The pair: a newer run wrapped in the old shape with no focus to carry
        // and never reopened. Nothing marks its closing entry, so its last entry
        // is its story, as it always was.
        let plain = seed_run(&jojobot, "gamma", "t002", "a piece of work", minutes(200)).await;
        seed_append(&jojobot, &plain, "plain story: the last entry", minutes(30)).await;
        close_seeded(&jojobot, &plain, SessionState::Wrapped, minutes(30)).await;
        let body = boot(&jojobot, "gamma").await;
        let handover = &body["session"]["handover"];
        assert!(
            handover["story"]
                .as_str()
                .is_some_and(|story| story.contains("plain story")),
            "a run that was never reopened hands over its last entry: {handover}"
        );
    }

    /// **A sitting that left nothing says so, and does not read as silence.**
    ///
    /// ⭐ **On the measured evidence this is the COMMON path, not an edge**:
    /// most sittings never wrapped and never journalled, so the door's usual
    /// answer is that there is no handover. **A missing key would make "nobody
    /// left you anything" and "this build cannot tell you" render identically**
    /// — and a reader who has to infer which will eventually infer wrong.
    #[tokio::test]
    async fn a_door_with_no_handover_says_so_rather_than_omitting_it() {
        let jojobot = with_sessions();
        make_bot(&jojobot, "gamma").await;

        let body = boot(&jojobot, "gamma").await;
        let handover = &body["session"]["handover"];
        assert!(
            !handover.is_null(),
            "nothing to hand over and nothing said about it: {body}",
        );
        assert_eq!(
            handover["story"],
            serde_json::Value::Null,
            "a story appeared where no run has been wrapped: {body}",
        );
        assert!(
            handover["note"].is_string(),
            "…and no words saying which kind of nothing this is: {body}",
        );
    }

    /// **Nothing to resume, so the handle comes back immediately.** There is no
    /// moment between "I am gamma" and "gamma is working", and a boot that made
    /// the caller ask a second time for the address would invent one.
    #[tokio::test]
    async fn a_boot_with_nothing_to_resume_hands_back_a_handle_at_once() {
        let jojobot = with_sessions();
        make_bot(&jojobot, "gamma").await;

        let body = boot(&jojobot, "gamma").await;
        let handle = sid_of(&body).unwrap_or_else(|| panic!("a handle comes back: {body}"));
        assert!(
            jojobot_domain::session::is_key(&handle),
            "…and it is a key: {handle}"
        );
        assert!(
            sid::is_readable(&run_of(&body).expect("the run is named")),
            "…beside a readable name: {body}"
        );
        assert_eq!(body["session"]["resumed"], false);
        assert!(
            body["session"]["choices"].is_null(),
            "there was nothing to choose: {body}"
        );

        // **The card stays lazy.** A boot that does nothing leaves nothing
        // behind, handle or no handle.
        assert!(
            runs_of(&jojobot, "gamma").is_empty(),
            "the handle is minted here; the card waits for the first write"
        );
    }

    /// Something to resume, so the choice comes first and the handle waits.
    /// Never attach silently — that decides for the caller. Each option is
    /// named by what it was working on, because that is the only thing that
    /// tells two runs of one identity apart.
    #[tokio::test]
    async fn a_resumable_session_comes_back_as_a_choice_and_no_handle() {
        let jojobot = with_sessions();
        make_bot(&jojobot, "gamma").await;

        // A distinct handle per run — see the note in the two-handles test: one
        // `line!()` inside a loop is one handle, and two runs cannot share one.
        for (nth, focus) in ["reading the hand-off", "chasing the flaky test"]
            .into_iter()
            .enumerate()
        {
            seed_run(
                &jojobot,
                "gamma",
                fixture_sid(line!() + nth as u32).as_str(),
                focus,
                jiff::Timestamp::now(),
            )
            .await;
        }
        rebuild_into(&jojobot, &jojobot.registry);

        let body = boot(&jojobot, "gamma").await;
        assert!(
            sid_of(&body).is_none(),
            "the handle arrives with the answer, not before it: {body}"
        );

        let choices = body["session"]["choices"]
            .as_array()
            .expect("the offer is a list");
        assert_eq!(
            choices.len(),
            2,
            "a bot may have several runs at once: {body}"
        );
        let mut working_on: Vec<&str> = choices
            .iter()
            .map(|c| c["working_on"].as_str().expect("what it was working on"))
            .collect();
        working_on.sort_unstable();
        assert_eq!(
            working_on,
            ["chasing the flaky test", "reading the hand-off"]
        );
        for choice in choices {
            let handle = choice["run"].as_str().expect("each option is addressable");
            assert!(
                sid::is_readable(handle),
                "{handle} is not a readable handle"
            );
        }
        assert!(
            body["session"]["how_to_proceed"]
                .as_str()
                .is_some_and(|h| h.contains("resume") && h.contains("new")),
            "…and the way to answer is stated: {body}"
        );
    }

    /// Answering it: resume returns that session's handle and its chronology;
    /// choosing new returns a different handle and leaves the old run alone.
    #[tokio::test]
    async fn resuming_returns_that_session_s_handle_and_new_returns_another() {
        let jojobot = with_sessions();
        make_bot(&jojobot, "gamma").await;
        let begun = seed_run(
            &jojobot,
            "gamma",
            "t001",
            "reading the hand-off",
            jiff::Timestamp::now(),
        )
        .await;
        rebuild_into(&jojobot, &jojobot.registry);

        let offered = boot(&jojobot, "gamma").await;
        let offer = offered["session"]["choices"][0]["run"]
            .as_str()
            .expect("one option")
            .to_string();

        let resumed = boot_answering(&jojobot, "gamma", &offer).await;
        assert_eq!(
            run_of(&resumed).as_deref(),
            Some(offer.as_str()),
            "the run keeps its name: {resumed}"
        );
        assert!(
            sid_of(&resumed).is_some_and(|key| jojobot_domain::session::is_key(&key)),
            "…and is handed a key: {resumed}"
        );
        assert_eq!(resumed["session"]["resumed"], true);
        assert_eq!(
            resumed["session"]["session"]["focus"], "reading the hand-off",
            "resuming hands back the run itself, chronology and all: {resumed}"
        );

        // **The offer is stable**: the same card keeps the handle it was first
        // given, so a caller who boots twice before answering is not looking at
        // two addresses for one run.
        assert_eq!(
            boot(&jojobot, "gamma").await["session"]["choices"][0]["run"],
            offer.as_str()
        );

        let fresh = boot_answering(&jojobot, "gamma", sid::NEW).await;
        let minted = run_of(&fresh).unwrap_or_else(|| panic!("new mints one: {fresh}"));
        assert_ne!(
            minted, offer,
            "choosing new is a different session: {fresh}"
        );
        assert_eq!(fresh["session"]["resumed"], false);

        // **Nothing auto-wrapped.** A new session never closes an old one.
        let all = runs_of(&jojobot, "gamma");
        assert_eq!(all.len(), 1, "and new stays lazy until it writes: {all:?}");
        assert_eq!(all[0].run, begun);
        assert_eq!(
            all[0].state,
            SessionState::Active,
            "the old run is untouched"
        );
    }

    /// **A run survives the process that minted it, because the card holds its
    /// name and the hash of its key.** This is the restart cliff closed: the
    /// registry is rebuilt from the board before anything is served, so the key
    /// a caller wrote down yesterday still opens its run today.
    ///
    /// It matters beyond convenience. The key is the credential every later
    /// verb carries, so a key that died with the process meant a deploy
    /// silently re-pointed every agent at nothing.
    #[tokio::test]
    async fn a_handle_written_on_the_card_survives_a_restart() {
        let memory = crate::harness::Served::bare();
        let jojobot = connection_sharing(memory.clone(), Arc::new(sid::SessionRegistry::new()));
        seed_bot_in(&memory, "gamma").await;

        let handle = sid_of(&boot(&jojobot, "gamma").await).expect("a handle");
        journal_entry(&jojobot, &handle, "read the hand-off").await;
        let card = runs_of(&jojobot, "gamma")
            .into_iter()
            .next()
            .expect("a card");
        assert_eq!(
            card.sid.as_deref(),
            Some(run_name(&jojobot, &handle).as_str()),
            "the card carries the name the door handed out: {card:?}"
        );
        assert_eq!(
            key_of(&jojobot, &card.run.0).as_deref(),
            Some(jojobot_domain::session::hash_key(&handle).as_str()),
            "…and the hash of the key, never the key: {card:?}"
        );

        // A restart: same board, an empty registry, filled from the board before
        // the first request — exactly what the composition root does.
        let rebuilt = Arc::new(sid::SessionRegistry::new());
        assert_eq!(
            rebuild_into(&jojobot, &rebuilt).recovered,
            1,
            "one handle recovered"
        );
        let restarted = connection_sharing(memory, rebuilt);

        // The key still opens the run it opened before the restart.
        assert_eq!(
            run_name(&restarted, &handle),
            run_name(&jojobot, &handle),
            "the same key, still opening the same run"
        );
        let resumed = boot_answering(&restarted, "gamma", &handle).await;
        assert_eq!(
            run_of(&resumed),
            Some(run_name(&jojobot, &handle)),
            "the same run, still addressed by the same name: {resumed}"
        );
        assert_eq!(resumed["session"]["session"]["id"], card.id.0.as_str());
        assert_eq!(
            resumed["session"]["session"]["chronology"][0]["text"],
            "read the hand-off"
        );
    }

    /// **A moved day survives a restart, exactly as a moved zone already
    /// does.** Before this, a resume's `today` only ever reached the
    /// in-process registry — `rebuild_from` reads `started_on`, the creation
    /// day, off the board, so a restart silently reverted any day a resume
    /// had moved. Mirrors
    /// [`a_handle_written_on_the_card_survives_a_restart`]'s own shape.
    #[tokio::test]
    async fn a_moved_day_survives_a_restart() {
        let memory = crate::harness::Served::bare();
        let jojobot = connection_sharing(memory.clone(), Arc::new(sid::SessionRegistry::new()));
        seed_bot_in(&memory, "gamma").await;

        let handle = sid_of(&boot_on(&jojobot, "gamma", "2026-03-15").await).expect("a handle");
        journal_entry(&jojobot, &handle, "started").await;

        // Picked up again, stating a different day — the device hop a
        // resume's `today` argument is for.
        let handle = sid_of(
            &boot_answering_dated(&jojobot, "gamma", &handle, Some("2026-04-01"), None).await,
        )
        .expect("a resume hands back the run's new key");

        // A restart: same board, an empty registry, filled from the board
        // before the first request.
        let rebuilt = Arc::new(sid::SessionRegistry::new());
        rebuild_into(&jojobot, &rebuilt);
        let restarted = connection_sharing(memory, rebuilt);

        let resumed = boot_answering(&restarted, "gamma", &handle).await;
        let note = resumed["session"]["day_note"]
            .as_str()
            .unwrap_or_else(|| panic!("a day note: {resumed}"));
        assert!(
            note.contains("2026-04-01"),
            "the moved day did not survive the restart: {note}"
        );
    }

    /// **A card is born with the handle its caller is holding**, on a client
    /// with no session affinity — which is every real client.
    ///
    /// One round ago this was the gap: the write arrived carrying a bot name and
    /// nothing else, so jojobot minted the card a handle of its own rather than
    /// guessing which of possibly several booted agents was writing, and the
    /// caller's own handle stayed card-less. The sid rides the write now, so
    /// there is nothing to guess and the two are the same handle.
    #[tokio::test]
    async fn a_card_is_born_with_the_handle_its_caller_is_holding() {
        let client = NoAffinity::new();
        make_bot(&client.call(), "gamma").await;
        let door_gave = sid_of(&boot(&client.call(), "gamma").await).expect("a handle");

        json_of(
            &client
                .call()
                .call("journal", json!({"entry": "read the hand-off","sid": door_gave.clone()}))
                .await
                .expect("journal ok"),
        );

        let card = runs_of(&client.call(), "gamma")
            .into_iter()
            .next()
            .expect("a card");
        let stored = card.sid.as_ref().expect("a card is never born handle-less");
        assert!(sid::is_readable(stored.as_str()));
        assert_eq!(
            stored.as_str(),
            run_name(&client.call(), &door_gave),
            "…and it is the caller's OWN run, because the key rides the write: jojobot no \
             longer has to guess which of several booted agents is writing"
        );
        assert_eq!(
            key_of(&client.call(), &card.run.0).as_deref(),
            Some(jojobot_domain::session::hash_key(&door_gave).as_str()),
            "…and the card holds the hash of the key the door handed out, never the key"
        );

        // The card's own handle is what survives a restart and addresses the run.
        //
        // **Counted over THIS bot's cards, not the whole board.** Standing the
        // fixture bot up is itself an attributed write now, so it materializes
        // a card of its own — a raw board count would be measuring the fixture
        // as much as the subject.
        let rebuilt = Arc::new(sid::SessionRegistry::new());
        assert_eq!(rebuild_into(&client.call(), &rebuilt).recovered, 1);
        assert_eq!(
            rebuilt.lookup_name(stored.as_str()).expect("held").card,
            Some(jojobot_domain::session::SessionId(card.id.0.clone()))
        );
    }

    /// **A card written before names were persisted carries none**, and that is
    /// not a broken card: it goes by its own id, holds no key, and is offered
    /// by that name. The migration is a no-op *only because* the id already is
    /// a public name — stated here so nobody later "simplifies" the offer into
    /// requiring a stored name.
    #[tokio::test]
    async fn a_card_with_no_stored_handle_is_offered_one_on_the_spot() {
        let registry = Arc::new(sid::SessionRegistry::new());
        let memory = crate::harness::Served::before_the_sessions_import();
        let jojobot = connection_sharing(memory.clone(), registry.clone());
        seed_bot_in(&memory, "gamma").await;
        // What an older jojobot's card looks like: it carries no stored handle.
        import_legacy_run(&memory, "gamma", "t900", "from before handles were stored").await;
        assert_eq!(
            rebuild_into(&jojobot, &registry).recovered,
            1,
            "a card with no stored name is taken in under its own id"
        );
        assert_eq!(
            registry.lookup_name("t900").expect("held under its id").key,
            sid::KeyState::Void,
            "…holding no key"
        );

        let offered = boot(&jojobot, "gamma").await;
        let choice = &offered["session"]["choices"][0];
        let minted = choice["run"]
            .as_str()
            .expect("a handle, minted on the spot");
        assert!(sid::is_readable(minted));
        assert_eq!(choice["working_on"], "from before handles were stored");

        let resumed = boot_answering(&jojobot, "gamma", minted).await;
        assert_eq!(resumed["session"]["session"]["id"], "t900");
    }

    /// **A key the boot failed to keep is kept by the first write**, so a restart still takes
    /// it. The boot goes on when the note of its key is refused.
    #[tokio::test]
    async fn the_first_write_keeps_a_key_the_boot_could_not() {
        let (jojobot, memory) = with_sessions_port_and_memory();
        make_bot(&jojobot, "gamma").await;
        let (jojobot, faults) = SessionFaults::over(&memory, jojobot);
        faults.refuse(crate::session::faults::changes_a_key);
        let sid = booted(&jojobot, "gamma").await;
        faults.lift();
        let name = run_name(&jojobot, &sid);
        assert_eq!(key_of(&jojobot, &name), None, "the boot kept no key");

        journal_entry(&jojobot, &sid, "before the restart").await;

        // A restart: the same log, and a registry filled again from it.
        let mut restarted = jojobot.clone();
        restarted.registry = Arc::new(sid::SessionRegistry::new());
        rebuild_registry(&restarted);

        journal_entry(&restarted, &sid, "after the restart").await;
        assert_eq!(run_named(&restarted, &name).entries.len(), 2);
    }

    /// **A handle that never reached a card is picked up after a restart, by its key.**
    ///
    /// A card is written lazily, so a boot that did no work leaves the handle with no card. The
    /// boot kept the key it handed out on the log, so a restart puts the run back and the key
    /// still opens it: the run is picked up where it was. A name cannot take it, because
    /// nothing says the run went quiet, and the refusal says so in those words rather than that
    /// no run goes by the name. What no note on the log holds, a name nothing minted, is
    /// refused as unknown.
    #[tokio::test]
    async fn a_handle_that_never_reached_a_card_is_picked_up_after_a_rebuild() {
        let client = NoAffinity::new();
        make_bot(&client.call(), "gamma").await;
        let booted_run = boot(&client.call(), "gamma").await;
        let handle = run_of(&booted_run).expect("a run name");
        let key = sid_of(&booted_run).expect("a key");

        // Same world, new process: the registry is what a restart empties, and filling it back
        // from the log is what a restart then does.
        let rebuilt = Arc::new(sid::SessionRegistry::new());
        assert_eq!(
            rebuild_into(&client.call(), &rebuilt).recovered,
            1,
            "the boot kept its key on the log, so the rebuild puts the run back"
        );
        let restarted = Jojobot::new(
            client.served.ports(),
            Arc::new(SpySearch::default()),
            client.mailboxes.clone(),
            client.teachings.clone(),
            rebuilt,
        )
        .with_reads(client.served.reads.clone())
        .with_writes(client.served.writes.clone());

        assert!(
            restarted.caller(Some(&key)).is_ok(),
            "the key the boot kept opens its run after a restart"
        );

        // A name cannot take a run nothing says went quiet.
        let by_name = blocked(
            &restarted
                .call("start_here", json!({"bot": "gamma","resume": handle.clone()}))
                .await
                .expect("a refused name is an answer"),
        );
        assert!(
            by_name["how_to_proceed"]
                .as_str()
                .is_some_and(|how| how.contains("continued only with its own key")),
            "the refusal says the run is continued only with its key: {by_name}"
        );
        assert!(
            !by_name.to_string().contains(&key),
            "the refusal repeats nothing it was sent: {by_name}"
        );

        // The key still picks the run up where it was, and writes on it.
        journal_entry(&restarted, &key, "the first beat after the restart").await;
        assert_eq!(
            run_named(&restarted, &handle).entries.len(),
            1,
            "the beat landed in the run the key opened"
        );

        // A name nothing minted is refused, and the refusal repeats nothing it was sent.
        let mistyped = blocked(
            &restarted
                .call("start_here", json!({"bot": "gamma","resume": "k3fo"}))
                .await
                .expect("an unreadable handle is an answer too"),
        );
        assert!(
            !mistyped.to_string().contains("k3fo"),
            "the refusal repeats nothing it was sent: {mistyped}"
        );
    }

    /// **A handle is bound to its identity at boot and never switches.** Naming
    /// somebody else's session is refused rather than quietly honoured — the
    /// whole bug class deleted instead of guarded against downstream.
    #[tokio::test]
    async fn a_handle_belonging_to_another_identity_is_refused() {
        let jojobot = with_sessions();
        make_bot(&jojobot, "gamma").await;
        make_bot(&jojobot, "delta").await;

        let gammas = run_of(&boot(&jojobot, "gamma").await).expect("a run name");
        let body = blocked(
            &jojobot
                .call("start_here", json!({"bot": "delta","resume": gammas.clone()}))
                .await
                .expect("somebody else's handle is an answer, not a protocol failure"),
        );
        let advice = body["how_to_proceed"].as_str().expect("advice");
        // It refuses without naming whose it is, and without offering a way
        // to switch: disclosing the other identity would prime
        // identity-switching, which rule 22 forbids. A session is bound to
        // its identity at boot and never switches; the way forward is the
        // caller's own session, not somebody else's.
        assert!(
            !advice.contains("gamma"),
            "the refusal must not disclose the other identity: {advice}"
        );
        assert!(
            !advice.to_lowercase().contains("boot as"),
            "…nor offer booting as it: {advice}"
        );
        assert!(
            advice.contains("delta"),
            "…and it still points the caller at what IS theirs: {advice}"
        );
    }

    /// **The handle says nothing about the work.** Two runs of one identity on
    /// the same focus get different handles, and no handle carries anything
    /// derived from what its session is doing.
    #[tokio::test]
    async fn two_sessions_on_one_focus_get_different_and_opaque_handles() {
        let jojobot = with_sessions();
        make_bot(&jojobot, "gamma").await;

        let focus = "chasing the flaky test";
        // **A distinct handle per run, and the `nth` is why.** `fixture_sid`
        // was called with `line!()` inside this loop, so both iterations asked
        // for the SAME handle — and the store let a second run be created under
        // it, which is the fork batch 2 removed. The test passed for the wrong
        // reason: it was asserting two handles differ while setting up one.
        for nth in 0..2 {
            seed_run(
                &jojobot,
                "gamma",
                fixture_sid(line!() + nth).as_str(),
                focus,
                jiff::Timestamp::now(),
            )
            .await;
        }
        rebuild_into(&jojobot, &jojobot.registry);

        let offered = boot(&jojobot, "gamma").await;
        let handles: Vec<&str> = offered["session"]["choices"]
            .as_array()
            .expect("the offer")
            .iter()
            .map(|c| c["run"].as_str().expect("a handle"))
            .collect();
        assert_eq!(handles.len(), 2);
        assert_ne!(handles[0], handles[1], "identical work, different handles");

        for handle in &handles {
            assert!(sid::is_readable(handle));
            // Nothing of the focus survives into the handle: not a slug, not a
            // word, not even a run of three of its characters.
            let slug = focus.to_lowercase();
            for window in slug.as_bytes().windows(3) {
                let fragment = String::from_utf8(window.to_vec()).expect("ascii");
                assert!(
                    !handle.contains(&fragment),
                    "{handle} carries {fragment:?} out of the focus it is for"
                );
            }
        }
    }

    /// **An abandoned run is picked up, not recovered from.** It stopped without
    /// telling its story — a disconnect, a closed laptop — so the boot offers it
    /// back, resuming REOPENS it, and the record continues where it stopped
    /// instead of starting again beside it.
    ///
    /// Without this, an interrupted run could never be wrapped at all: the verb
    /// that tells the story refuses a closed session, so the story was lost by
    /// construction.
    #[tokio::test]
    async fn resuming_an_abandoned_run_reopens_it_and_continues_the_record() {
        let jojobot = with_sessions();
        make_bot(&jojobot, "gamma").await;
        let stopped = abandoned_seed(&jojobot, "gamma", "reading the hand-off", 30).await;
        rebuild_into(&jojobot, &jojobot.registry);

        let offered = boot(&jojobot, "gamma").await;
        assert!(
            sid_of(&offered).is_none(),
            "there is something to choose: {offered}"
        );
        let choice = &offered["session"]["choices"][0];
        assert_eq!(choice["working_on"], "reading the hand-off");
        assert_eq!(
            choice["state"], "abandoned",
            "**marked, never silently mixed in with the live runs**: {offered}"
        );

        let resumed = boot_answering(
            &jojobot,
            "gamma",
            choice["run"].as_str().expect("an addressable option"),
        )
        .await;
        assert_eq!(resumed["session"]["resumed"], true);
        assert_eq!(resumed["session"]["session"]["id"], stopped.0.as_str());
        assert_eq!(
            resumed["session"]["session"]["state"], "active",
            "resuming reopens it — it is running again: {resumed}"
        );
        let sid = sid_of(&resumed).expect("the resumed handle");

        // The proof it meant something: the write that would have been refused
        // a moment ago lands, on the same record.
        journal_entry(&jojobot, &sid, "picked it back up").await;
        let read = run_named(&jojobot, &stopped.0);
        assert_eq!(read.state, SessionState::Active);
        assert_eq!(
            read.entries.last().expect("an entry").text,
            "picked it back up"
        );
        let all = runs_of(&jojobot, "gamma");
        assert_eq!(all.len(), 1, "continued, not forked beside: {all:?}");
    }

    /// **A run stored active that went quiet is resumed like a stopped one.** It is offered as
    /// abandoned, the resume takes it back, and the write that its old key was refused lands.
    #[tokio::test]
    async fn resuming_a_quiet_run_takes_it_back_and_continues_the_record() {
        let jojobot = with_sessions();
        make_bot(&jojobot, "gamma").await;
        let quiet = seed_run(
            &jojobot,
            "gamma",
            "t030",
            "reading the hand-off",
            jiff::Timestamp::now() - jiff::SignedDuration::from_hours(30),
        )
        .await;
        rebuild_into(&jojobot, &jojobot.registry);

        let offered = boot(&jojobot, "gamma").await;
        let choice = &offered["session"]["choices"][0];
        assert_eq!(choice["state"], "abandoned", "{offered}");

        let resumed = boot_answering(
            &jojobot,
            "gamma",
            choice["run"].as_str().expect("an addressable option"),
        )
        .await;
        assert_eq!(resumed["session"]["resumed"], true, "{resumed}");
        let sid = sid_of(&resumed).expect("the resumed handle");
        journal_entry(&jojobot, &sid, "picked it back up").await;
        let read = run_named(&jojobot, &quiet.0);
        assert_eq!(read.state, SessionState::Active);
        assert_eq!(runs_of(&jojobot, "gamma").len(), 1, "continued, not forked");
    }

    /// **Bounded attention, unbounded reachability.** A run nobody has touched
    /// in months is not something to bring up — but a handle its caller still
    /// holds still addresses it, and resuming it still works.
    #[tokio::test]
    async fn an_old_abandoned_run_is_not_offered_and_is_still_resumable() {
        let registry = crate::harness::seeded_registry();
        let memory = crate::harness::Served::bare();
        let jojobot = connection_sharing(memory.clone(), registry.clone());
        seed_bot_in(&memory, "gamma").await;
        let ancient =
            abandoned_seed(&jojobot, "gamma", "something from last winter", 24 * 240).await;

        let booted = boot(&jojobot, "gamma").await;
        assert!(
            booted["session"]["choices"].is_null(),
            "nothing recent enough to offer, so the sid comes back at once: {booted}"
        );
        assert!(sid_of(&booted).is_some());

        // The caller kept the handle from when this process issued it.
        let held = registry.mint_on_card(
            &EntityId("bot:gamma".into()),
            jojobot_domain::session::SessionId(ancient.0.clone()),
        );
        let resumed = boot_answering(&jojobot, "gamma", held.name.as_str()).await;
        assert_eq!(
            resumed["session"]["resumed"], true,
            "age bounds what is volunteered, never what a handle reaches: {resumed}"
        );
        assert_eq!(resumed["session"]["session"]["id"], ancient.0.as_str());
        assert_eq!(resumed["session"]["session"]["state"], "active");
    }

    /// The offer reaches **at most one** abandoned run — the most recent — while
    /// every live run is offered. One is a memory jog; a list of them is a
    /// history nobody asked for.
    #[tokio::test]
    async fn the_offer_carries_every_live_run_and_only_the_newest_abandoned_one() {
        let jojobot = with_sessions();
        make_bot(&jojobot, "gamma").await;

        abandoned_seed(&jojobot, "gamma", "the oldest stop", 100).await;
        abandoned_seed(&jojobot, "gamma", "the middle stop", 70).await;
        abandoned_seed(&jojobot, "gamma", "the newest stop", 40).await;
        seed_run(
            &jojobot,
            "gamma",
            "t001",
            "still going",
            jiff::Timestamp::now(),
        )
        .await;

        let offered = boot(&jojobot, "gamma").await;
        let choices = offered["session"]["choices"].as_array().expect("the offer");
        let shown: Vec<(&str, &str)> = choices
            .iter()
            .map(|c| {
                (
                    c["working_on"].as_str().expect("a focus"),
                    c["state"].as_str().expect("a state"),
                )
            })
            .collect();
        assert_eq!(
            shown,
            [("still going", "active"), ("the newest stop", "abandoned")],
            "every live run, and only the most recent stop: {offered}"
        );
    }

    /// **A wrapped run is over, both in the offer and by handle.** It told its
    /// story and ended; reopening it would reopen something that said it was
    /// finished.
    #[tokio::test]
    async fn a_wrapped_run_is_never_offered_and_never_reopens() {
        let registry = crate::harness::seeded_registry();
        let memory = crate::harness::Served::bare();
        let jojobot = connection_sharing(memory.clone(), registry.clone());
        seed_bot_in(&memory, "gamma").await;

        let told = seed_run(
            &jojobot,
            "gamma",
            "t001",
            "a finished piece of work",
            jiff::Timestamp::now() - jiff::SignedDuration::from_hours(2),
        )
        .await;
        close_seeded(
            &jojobot,
            &told,
            SessionState::Wrapped,
            jiff::Timestamp::now(),
        )
        .await;

        let booted = boot(&jojobot, "gamma").await;
        assert!(
            booted["session"]["choices"].is_null(),
            "a told story is not on offer: {booted}"
        );

        let held = registry.mint_on_card(
            &EntityId("bot:gamma".into()),
            jojobot_domain::session::SessionId(told.0.clone()),
        );
        let refused = blocked(
            &jojobot
                .call("start_here", json!({"bot": "gamma","resume": held.name.as_str()}))
                .await
                .expect("a wrapped run is an answer, not a protocol failure"),
        );
        let how = refused["how_to_proceed"].as_str().expect("advice");
        assert!(
            how.contains("wrapped") && how.contains("story"),
            "the refusal says why this end is the last word: {how}"
        );
        assert!(
            how.contains("wrap_code"),
            "…and names the one way a wrapped run takes another change: {how}"
        );
        assert_eq!(
            run_named(&jojobot, &told.0).state,
            SessionState::Wrapped,
            "and nothing moved"
        );
    }

    /// **A reconnect is OFFERED the work in flight.** A session is the unit of
    /// work, not of connection, so a second boot of the same identity finds the
    /// live run and hands back its chronology rather than forking a new one —
    /// which is the whole reason a device hop is survivable.
    ///
    /// It is offered rather than attached: the run comes back as a choice named
    /// by what it was working on, and resuming it is the caller's answer. The
    /// difference matters most for the case the offer exists for — a run left
    /// open on purpose, for somebody who has not arrived yet.
    #[tokio::test]
    async fn booting_again_is_offered_the_session_in_flight() {
        let memory = crate::harness::Served::bare();
        let registry = crate::harness::seeded_registry();
        let first = connection_sharing(memory.clone(), registry.clone());
        make_bot(&first, "gamma").await;
        let sid = booted(&first, "gamma").await;
        let started = journal_entry(&first, &sid, "read the hand-off").await;

        // A different connection over the same worlds, exactly as a reconnect
        // builds one — a fresh binding, so anything it knows it read.
        let second = connection_sharing(memory, registry);
        let offered = boot(&second, "gamma").await;
        assert!(
            sid_of(&offered).is_none(),
            "the choice comes first: {offered}"
        );
        let choice = &offered["session"]["choices"][0];
        assert_eq!(choice["working_on"], "read the hand-off");

        let resumed = boot_answering(
            &second,
            "gamma",
            choice["run"].as_str().expect("an addressable option"),
        )
        .await;
        assert_eq!(resumed["session"]["resumed"], true);
        assert_eq!(resumed["session"]["session"]["id"], started["session"]);
        assert_eq!(
            resumed["session"]["session"]["chronology"][0]["text"], "read the hand-off",
            "the work in flight comes back with it: {resumed}"
        );

        // …and writing on the new connection continues the same session.
        let again = sid_of(&resumed).expect("the resumed handle");
        journal_entry(&second, &again, "picked it back up").await;
        let live = runs_of(&second, "gamma");
        assert_eq!(live.len(), 1, "one session, not two: {live:?}");
        assert_eq!(live[0].entries.len(), 2);
    }

    /// **Two sequential boots of one identity, with nothing written between
    /// them, do not see each other.** The second gets a fresh handle, not a
    /// choice. Paired with
    /// [`a_granted_claim_alone_leaves_the_session_live_for_the_next_boot`]:
    /// naming a claim is what tells the two apart, because a GRANTED claim
    /// is itself a write.
    #[tokio::test]
    async fn two_sequential_boots_with_nothing_written_between_them_do_not_see_each_other() {
        let memory = crate::harness::Served::bare();
        let registry = crate::harness::seeded_registry();

        // A name other than "otto" — the harness's own fixture-writer
        // identity, whose boot inside `make_bot` would otherwise land a
        // session card on the very bot this case is trying to leave
        // untouched.
        let first = connection_sharing(memory.clone(), registry.clone());
        make_bot(&first, "milhouse").await;
        boot(&first, "milhouse").await;

        let second = connection_sharing(memory, registry);
        let after = boot(&second, "milhouse").await;
        assert!(
            sid_of(&after).is_some(),
            "two sequential boots with nothing written between them do not see each other: \
             {after}"
        );
        assert!(after["session"]["choices"].is_null(), "{after}");
    }

    /// **A GRANTED claim is itself a write, so it materializes a session
    /// record — the same lazy path any other first write uses.** A second
    /// boot of the same identity, with nothing else written, now finds that
    /// run live and is offered it, exactly as
    /// [`booting_again_is_offered_the_session_in_flight`] shows for a
    /// journal beat.
    #[tokio::test]
    async fn a_granted_claim_alone_leaves_the_session_live_for_the_next_boot() {
        let memory = crate::harness::Served::bare();
        let registry = crate::harness::seeded_registry();

        let first = connection_sharing(memory.clone(), registry.clone());
        make_bot(&first, "gamma").await;
        let claimed = json_of(
            &first
                .call("start_here", json!({"claim": "dev-dispatch","bot": "gamma"}))
                .await
                .expect("the boot call is ok"),
        );
        assert_eq!(claimed["session"]["claim"]["status"], "taken", "{claimed}");
        let holder_run = run_of(&claimed).expect("a run name");

        let second = connection_sharing(memory, registry);
        let offered = boot(&second, "gamma").await;
        assert!(
            sid_of(&offered).is_none(),
            "the choice comes first: {offered}"
        );
        let choice = &offered["session"]["choices"][0];
        assert_eq!(choice["run"], holder_run, "{offered}");
        assert_eq!(choice["working_on"], "claimed the dev-dispatch role");
        // The record the claim made holds the focus and no journal entry.
        let runs = crate::session::probes::runs_of(&second, "bot:gamma");
        assert_eq!(runs.len(), 1, "{runs:?}");
        assert!(runs[0].entries.is_empty(), "{runs:?}");
    }

    /// **A REFUSED claim writes nothing new — the caller that lost the race
    /// gets no card for a run that never did anything.** Paired with the
    /// positive: the holder's own claim, granted moments earlier, does leave
    /// one.
    #[tokio::test]
    async fn a_refused_claim_leaves_no_session_record_beside_the_granted_one() {
        let jojobot = with_sessions();
        make_bot(&jojobot, "gamma").await;
        make_bot(&jojobot, "delta").await;

        let first = json_of(
            &jojobot
                .call("start_here", json!({"claim": "dev-dispatch","bot": "gamma"}))
                .await
                .expect("start_here ok"),
        );
        assert_eq!(first["session"]["claim"]["status"], "taken", "{first}");
        let holder_sid = sid_of(&first).expect("a handle");

        // Another bot naming the same role while the first lease is still
        // fresh: refused, because the role is gamma's.
        let second = json_of(
            &jojobot
                .call("start_here", json!({"claim": "dev-dispatch","bot": "delta","resume": "new"}))
                .await
                .expect("start_here ok"),
        );
        assert_eq!(second["session"]["claim"]["status"], "refused", "{second}");
        assert_ne!(
            sid_of(&second).as_deref(),
            Some(holder_sid.as_str()),
            "a distinct session: {second}"
        );

        let rows = runs_of(&jojobot, "gamma");
        assert_eq!(rows.len(), 1, "the granted claim left one row: {rows:?}");
        let refused_rows = runs_of(&jojobot, "delta");
        assert!(
            refused_rows.is_empty(),
            "the refused claim added none: {refused_rows:?}"
        );
    }

    /// **A resumed run's own day, told to a caller that named none of its
    /// own on THIS call.** Two shapes: the run already has one, set by an
    /// earlier call — and the run has none, so the server's clock answers.
    #[tokio::test]
    async fn a_resumed_run_names_its_own_day_when_the_caller_states_none() {
        let jojobot = handler();
        make_bot(&jojobot, "gamma").await;
        make_bot(&jojobot, "milhouse").await;

        // A run that stated its own day, then was resumed without one.
        let dated_boot = boot_on(&jojobot, "gamma", "2026-03-15").await;
        let dated_sid = sid_of(&dated_boot).expect("a handle");
        journal_entry(&jojobot, &dated_sid, "started").await;

        let resumed = boot_answering(&jojobot, "gamma", &dated_sid).await;
        let note = resumed["session"]["day_note"]
            .as_str()
            .unwrap_or_else(|| panic!("a day note: {resumed}"));
        assert!(
            note.contains("2026-03-15") && note.to_lowercase().contains("earlier call"),
            "{note}"
        );

        // A run with no stated day, resumed the same way.
        let undated_boot = boot(&jojobot, "milhouse").await;
        let undated_sid = sid_of(&undated_boot).expect("a handle");
        journal_entry(&jojobot, &undated_sid, "started").await;

        let resumed_undated = boot_answering(&jojobot, "milhouse", &undated_sid).await;
        let note = resumed_undated["session"]["day_note"]
            .as_str()
            .unwrap_or_else(|| panic!("a day note: {resumed_undated}"));
        assert!(
            note.to_lowercase().contains("no stated day") && note.to_lowercase().contains("clock"),
            "{note}"
        );
    }

    /// **A wrapped run for the cases below, with its window offered**, built
    /// below the surface: the run, its code, and the sid the registry addresses
    /// it by.
    async fn wrapped_with_a_code(
        jojobot: &Jojobot,
        tens_of_minutes_ago: i64,
        sid: &str,
    ) -> (jojobot_domain::log::RunId, String) {
        // Ten-minute units, so the run was wrapped inside its window.
        let at = jiff::Timestamp::now() - jiff::SignedDuration::from_mins(tens_of_minutes_ago * 10);
        let run = seed_run(jojobot, "gamma", sid, "the run that wrapped", at).await;
        close_seeded(
            jojobot,
            &run,
            jojobot_domain::session::SessionState::Wrapped,
            at,
        )
        .await;
        let code = jojobot_domain::session::mint_wrap_code();
        seed_window(
            jojobot,
            &run,
            &code,
            false,
            at + jiff::SignedDuration::from_mins(1),
        )
        .await;
        rebuild_into(jojobot, &jojobot.registry);
        (run, code)
    }

    /// **Using a wrap code abandons no other run, takes no role and sweeps
    /// nothing.** A live run of the bot that is stale enough for the sweep is
    /// still active afterwards, which it would not be if the code went through
    /// the ordinary boot. A claim sent beside the code is not decided: the
    /// answer carries none, and no holder is written. Paired with the same
    /// boot WITHOUT the code, which sweeps the stale run: the sweep is real, so
    /// its absence above is the code's doing.
    #[tokio::test]
    async fn a_wrap_code_sweeps_nothing_and_takes_no_role() {
        let jojobot = with_sessions();
        make_bot(&jojobot, "gamma").await;
        let stale = seed_run(
            &jojobot,
            "gamma",
            "t001",
            "left open two days ago",
            jiff::Timestamp::now() - jiff::SignedDuration::from_hours(48),
        )
        .await;
        let (wrapped, code) = wrapped_with_a_code(&jojobot, 1, "t002").await;

        let opened = json_of(
            &jojobot
                .call("start_here", json!({"claim": "dev-dispatch","bot": "gamma","resume": code.clone()}))
                .await
                .expect("start_here ok"),
        );
        assert_eq!(opened["session"]["resumed"], true, "{opened}");
        assert_eq!(opened["session"]["session"]["state"], "wrapped", "{opened}");
        assert!(
            opened["session"].get("claim").is_none(),
            "a claim sent beside a wrap code is not decided: {opened}"
        );
        let fields = jojobot
            .reads
            .fields(&EntityId("bot:gamma".into()))
            .expect("fields ok");
        assert!(
            !fields.contains_key("role/dev-dispatch/holder"),
            "no role was taken: {fields:?}"
        );
        assert_eq!(
            run_named(&jojobot, &stale.0).state,
            jojobot_domain::session::SessionState::Active,
            "the stale live run was left alone"
        );
        let after = run_named(&jojobot, &wrapped.0);
        assert_eq!(after.state, jojobot_domain::session::SessionState::Wrapped);
        assert!(
            matches!(after.window, jojobot_domain::log::sessions::Window::Open(_)),
            "the window is open: {after:?}"
        );

        // The paired boot, with no code: the stale run reads as abandoned.
        let ordinary = boot(&jojobot, "gamma").await;
        assert_eq!(
            ordinary["session"]["choices"][0]["state"], "abandoned",
            "without the code the same boot offers the stale run as abandoned: {ordinary}"
        );
    }

    /// **A newer run ends the window even when the store could not clear it.**
    /// The clear is best-effort, so using the code checks for a newer run
    /// itself. The store here refuses to clear a window; the newer run exists;
    /// the code is refused anyway, with the route to a fresh run.
    #[tokio::test]
    async fn a_code_is_refused_when_a_newer_run_exists_even_if_its_window_could_not_be_cleared() {
        // On the log a newer run's start ends the windows of the bot's older runs in its own
        // batch, so the clear cannot fail apart from the start: the code is refused all the same.
        let (jojobot, _served) = with_sessions_port_and_memory();
        make_bot(&jojobot, "gamma").await;
        let (_, code) = wrapped_with_a_code(&jojobot, 5, "t003").await;
        seed_run(
            &jojobot,
            "gamma",
            "t004",
            "the newer run",
            jiff::Timestamp::now(),
        )
        .await;
        rebuild_into(&jojobot, &jojobot.registry);

        let refused = boot_answering(&jojobot, "gamma", &code).await;
        assert_eq!(refused["status"], "blocked", "{refused}");
        assert!(
            refused["how_to_proceed"]
                .as_str()
                .unwrap_or_default()
                .contains("start_here"),
            "the refusal names the way to a fresh run: {refused}"
        );
    }

    /// **Abandonment, and what it is measured from.** A session that has gone a
    /// day without a beat reads as `abandoned` at the next boot of its bot —
    /// never deleted, never wrapped, because its story was never told, and
    /// nothing is written for it: its record stays as the run left it.
    ///
    /// **And the same boot offers it straight back**: a run that stopped
    /// yesterday is the archetypal thing a returning agent means by "resume
    /// last session", so marking it and then hiding it would lose work.
    #[tokio::test]
    async fn a_stale_session_reads_as_abandoned_at_the_next_boot_and_nothing_is_written() {
        let jojobot = with_sessions();
        make_bot(&jojobot, "gamma").await;

        // Begun two days ago and never touched since.
        let stale = seed_run(
            &jojobot,
            "gamma",
            "t001",
            "something from the day before yesterday",
            jiff::Timestamp::now() - jiff::SignedDuration::from_hours(48),
        )
        .await;
        rebuild_into(&jojobot, &jojobot.registry);

        let booted = boot(&jojobot, "gamma").await;
        assert_eq!(
            booted["session"]["resumed"], false,
            "reading the board resumes nothing by itself — the caller still chooses"
        );

        let read = run_named(&jojobot, &stale.0);
        assert_eq!(
            read.state,
            SessionState::Active,
            "the boot wrote no close for it"
        );
        assert_eq!(
            read.focus, "something from the day before yesterday",
            "…and its record is untouched"
        );

        // **The run that went quiet is the one the boot offers back.** It
        // stopped the day before yesterday, which is exactly the run a
        // returning agent means by "resume last session".
        let choice = &booted["session"]["choices"][0];
        assert_eq!(
            choice["state"], "abandoned",
            "offered, and marked: {booted}"
        );
        assert_eq!(
            choice["working_on"],
            "something from the day before yesterday"
        );

        let resumed = boot_answering(
            &jojobot,
            "gamma",
            choice["run"].as_str().expect("an addressable option"),
        )
        .await;
        assert_eq!(resumed["session"]["session"]["id"], stale.0.as_str());
        assert_eq!(
            resumed["session"]["session"]["state"], "active",
            "…and taking the offer reopens it: {resumed}"
        );
    }

    /// 🚨 **The boot says which frame it swept in, and names the way to change
    /// it.**
    ///
    /// The frame belongs to the caller, and a caller that does not know it may
    /// state one never will: it meets a list of its own runs, cannot tell which
    /// are over, and has nothing to tell it the list was decided on a clock. A
    /// run acting out months in minutes reads every sitting it ever had as
    /// still working, and the only place it could learn otherwise is here —
    /// **at the moment it is looking at the answer that is wrong.**
    ///
    /// ⛔️ **The essay is not where this lands.** A session that never reads it
    /// closely still meets this, because it is in the answer it already asked
    /// for.
    ///
    /// **Both halves.** A caller that stated nothing is told what was used and
    /// what to send; a caller that stated a day is told which day, and is not
    /// handed advice about an argument it already used.
    #[tokio::test]
    async fn a_boot_says_which_frame_it_judged_in_and_how_to_state_another() {
        let jojobot = with_sessions();
        make_bot(&jojobot, "gamma").await;

        let quiet = boot(&jojobot, "gamma").await;
        let said = quiet["session"]["judged_in"].to_string();
        // **The argument name is read off the served schema**, so a rename
        // reaches this case and a name no verb publishes fails it.
        let published = crate::arguments::testing::published_argument_names();
        assert!(
            published.contains("today"),
            "no verb publishes `today`, so this case is pinning an argument that does not \
             exist: {published:?}",
        );
        assert!(
            said.contains("today"),
            "a boot that swept on the clock does not name the argument that would have stated \
             a frame, so a run acting out months has no way to learn the list is wrong: {said}",
        );

        let stated = boot_on(&jojobot, "gamma", "2026-09-13").await;
        let told = stated["session"]["judged_in"].to_string();
        assert!(
            told.contains("2026-09-13"),
            "a boot that stated a day is not told which day it swept in: {told}",
        );
        assert!(
            !told.contains("today"),
            "a caller that already sent the argument is being told to send it: {told}",
        );
    }

    /// **A plain boot carries no `judged_in`; every boot that needs the frame
    /// still does.** The note exists for a run that may be in a different frame
    /// than the one the board was judged by. A boot on the real clock that sent its
    /// own zone has no such run, so it is not told. A boot that
    /// stated a day, one on a server acting out a day and
    /// one that sent no zone of its own (the day then came from the instance's
    /// zone, not from the caller) each keep it.
    #[tokio::test]
    async fn a_plain_boot_carries_no_judged_in_and_each_boot_that_needs_it_does() {
        let zone = "America/New_York";
        let jojobot = with_sessions();
        make_bot(&jojobot, "gamma").await;

        let plain = boot_in_zone(&jojobot, "gamma", zone, None).await;
        assert!(
            plain["session"]["sid"].is_string(),
            "the plain boot began a run, so the absence below is about the note: {plain}"
        );
        assert!(plain["session"].get("judged_in").is_none(), "{plain}");

        // A day was stated: the answer says which day the sweep used.
        let stated = boot_in_zone(&jojobot, "gamma", zone, Some("2026-09-13")).await;
        assert_eq!(
            stated["session"]["judged_in"]["day"], "2026-09-13",
            "{stated}"
        );

        // The caller sent no zone: the instance's own decided the day.
        let no_zone = boot(&jojobot, "gamma").await;
        assert!(
            no_zone["session"]["judged_in"]["note"].is_string(),
            "{no_zone}"
        );

        // A run read as abandoned is no news of its own: the choices say so.
        make_bot(&jojobot, "delta").await;
        seed_run(
            &jojobot,
            "delta",
            "t002",
            "something from the day before yesterday",
            jiff::Timestamp::now() - jiff::SignedDuration::from_hours(48),
        )
        .await;
        let quiet = boot_in_zone(&jojobot, "delta", zone, None).await;
        assert_eq!(quiet["session"]["choices"][0]["state"], "abandoned", "{quiet}");
        assert!(quiet["session"].get("judged_in").is_none(), "{quiet}");

        // A server acting out a day.
        let day: jiff::civil::Date = "2026-06-01".parse().expect("a day");
        let acting = with_sessions().on_clock(jojobot_domain::clock::Clock::stating(day));
        make_bot(&acting, "gamma").await;
        let booted = boot_in_zone(&acting, "gamma", zone, None).await;
        assert_eq!(
            booted["session"]["judged_in"]["day"], "2026-06-01",
            "{booted}"
        );
    }

    /// ⛔️ **A server acting out a day does not advise sending the day it is
    /// already in.**
    ///
    /// Every word of the clock note is TRUE on such a server — the run stated
    /// nothing and the server's clock decided the sweep — and it is still
    /// wrong to serve, because the way out it names is a thing the caller does
    /// not need to do. **Advice pointing at a step that does not apply reads as
    /// a fault**, and a run acting out a year meets this sentence at every
    /// sitting.
    ///
    /// **Three halves, because the third is what makes it a change rather than
    /// a rewording**: the server's day is named, the argument is not pressed on
    /// a caller who does not need it, and the ordinary server still gets the
    /// advice it always did.
    #[tokio::test]
    async fn a_boot_on_a_server_acting_out_a_day_names_that_day_rather_than_asking_for_one() {
        let day: jiff::civil::Date = "2026-06-01".parse().expect("a day");
        let jojobot = with_sessions().on_clock(jojobot_domain::clock::Clock::stating(day));
        make_bot(&jojobot, "gamma").await;

        let acting = boot(&jojobot, "gamma").await;
        let said = acting["session"]["judged_in"].to_string();
        assert!(
            said.contains(&day.to_string()),
            "a boot on a server acting out a day does not say which day it swept in: {said}",
        );
        assert!(
            !said.contains("send the day you are in as `today` and"),
            "a caller on a server already in its day is being told to send that day: {said}",
        );

        // The ordinary server is unchanged, which is what says the arm above is
        // an addition rather than the advice being dropped for everybody.
        let ordinary = with_sessions();
        make_bot(&ordinary, "gamma").await;
        let plain = boot(&ordinary, "gamma").await["session"]["judged_in"].to_string();
        assert!(
            plain.contains("send the day you are in as `today` and"),
            "a boot on the real clock stopped naming the way to state a frame: {plain}",
        );
    }

    /// A session that is merely quiet — an hour, not a day — is still yours, and
    /// being offered it back is the point.
    #[tokio::test]
    async fn a_recent_session_is_offered_back_rather_than_swept() {
        let jojobot = with_sessions();
        make_bot(&jojobot, "gamma").await;
        let recent = seed_run(
            &jojobot,
            "gamma",
            "t001",
            "still going",
            jiff::Timestamp::now() - jiff::SignedDuration::from_hours(1),
        )
        .await;
        rebuild_into(&jojobot, &jojobot.registry);

        let booted = boot(&jojobot, "gamma").await;
        assert_eq!(booted["session"]["choices"][0]["working_on"], "still going");
        assert_eq!(booted["session"]["choices"][0]["state"], "active");

        let resumed = boot_answering(
            &jojobot,
            "gamma",
            booted["session"]["choices"][0]["run"]
                .as_str()
                .expect("an option"),
        )
        .await;
        assert_eq!(resumed["session"]["resumed"], true);
        assert_eq!(resumed["session"]["session"]["id"], recent.0.as_str());
    }

    /// **The acceptance case: "start jojobot as the PM" and the session knows
    /// who it is.** One call answers all of it — the world (the same orientation
    /// an anonymous session gets), what exists, and *which identity this is*:
    /// the charter, the rules with their provenance showing, and the state of
    /// the box whose mail is this bot's.
    #[tokio::test]
    async fn booting_lands_a_session_knowing_which_identity_it_is() {
        let jojobot = handler();
        make_bot(&jojobot, "otto").await;
        ensure_bot(&jojobot, "epsilon").await;
        send(&jojobot, "otto", "epsilon", "the shipment landed").await;

        jojobot
            .call("set_charter", json!({"bot": "otto","prose": "Keeps the schedule.\n\nHard line: never writes to the ledger.","sid": crate::harness::TEST_SID}))
            .await
            .expect("set_charter ok");
        jojobot
            .call("capture", with_args(capture_args("bot:otto", "answers before noon"), json!({"provenance": "testimony",// A boot only carries a marked rule (rule 306) — this test
// is about the rule arriving at all, not about the cap.
"fields": {"starred": "true"}})))
            .await
            .expect("capture ok");

        let body = boot(&jojobot, "otto").await;
        assert_ne!(body["status"], "blocked", "a bot that exists boots: {body}");

        // The world, and what is in it — everything start_here hands over.
        assert!(
            body["orientation"]
                .as_str()
                .is_some_and(|o| o.contains("provenance"))
        );
        assert_eq!(body["snapshot"]["entities"]["by_kind"]["bot"], 2);
        assert_eq!(
            body["snapshot"]["entities"]["bots"]
                .as_array()
                .unwrap()
                .len(),
            1
        );

        let me = &body["identity"];
        assert_eq!(me["bot"]["id"], "bot:otto");
        assert_eq!(me["bot"]["type"], "SoftwareApplication");
        assert!(
            me["charter"]
                .as_str()
                .is_some_and(|c| c.contains("never writes to the ledger")),
            "the charter is the orienting text, and it arrives: {me}"
        );

        let rules = me["rules"].as_array().expect("rules are a list");
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0]["content"], "answers before noon");
        assert_eq!(
            rules[0]["provenance"], "testimony",
            "a rule arrives with its provenance showing, or it reads as settled when it is a guess"
        );
        assert!(
            rules[0]["address"].as_str().is_some(),
            "and with the address that edits it"
        );

        let owned = &me["owned_mailbox"];
        assert_eq!(owned["name"], "otto", "a bot's box is named for it");
        assert_eq!(
            owned["counts"]["new"], 1,
            "the state of its own box: {owned}"
        );
        assert_eq!(owned["available"], true, "the box is there and says so");
    }

    /// **A boot writes nothing a concurrent first write can lose.** A boot reads
    /// the board, sweeps what is stale and answers; a write on a handle already
    /// held reads that handle's card and begins one if there is none. The two
    /// overlap: sweeping a stale card is an await sitting inside the boot's
    /// board read, and that is exactly when the racing write gets to run.
    ///
    /// The boot writes no identity anywhere a write reads from, so there is
    /// nothing for it to clobber. What is pinned here: whatever the
    /// interleaving between a boot and a racing first write, the handle keeps
    /// addressing one card and the next write keeps accruing to it. The
    /// remaining overlap between the two — a boot reading the board inside
    /// the gap a first write leaves — is a different defect with its own
    /// test below.
    ///
    /// **Both orders, because only one of them forked.** `tokio::join!` rotates
    /// which future it polls first, so a single ordering proves whichever
    /// interleaving it happened to produce; the invariant is that neither
    /// produces two cards.
    #[tokio::test]
    async fn a_racing_boot_writes_nothing_the_first_write_can_lose() {
        for boot_first in [true, false] {
            let (jojobot, served) = with_sessions_port_and_memory();
            let (jojobot, faults) = SessionFaults::over(&served, jojobot);
            faults.yielding(true);
            make_bot(&jojobot, "gamma").await;
            let sid = booted(&jojobot, "gamma").await;

            // Something for the racing boot to sweep. Closing it is an await
            // inside the boot's board read — the gap the racing write slips
            // through.
            seed_run(
                &jojobot,
                "gamma",
                fixture_sid(line!()).as_str(),
                "from the day before yesterday",
                jiff::Timestamp::now() - jiff::SignedDuration::from_hours(48),
            )
            .await;
            rebuild_into(&jojobot, &jojobot.registry);

            let booting = jojobot.call("start_here", json!({"bot": "gamma"}));
            let writing = jojobot.call("journal", json!({"entry": "the first beat","sid": sid.clone()}));
            if boot_first {
                let (b, w) = tokio::join!(booting, writing);
                b.expect("boot ok");
                w.expect("journal ok");
            } else {
                let (w, b) = tokio::join!(writing, booting);
                b.expect("boot ok");
                w.expect("journal ok");
            }

            // The next write must continue that session rather than mint a second.
            journal_entry(&jojobot, &sid, "the second beat").await;

            let now = jiff::Timestamp::now();
            let live: Vec<jojobot_domain::log::sessions::Run> = runs_of(&jojobot, "gamma")
                .into_iter()
                .filter(|s| !s.read_state(now, None).is_terminal())
                .collect();
            assert_eq!(
                live.len(),
                1,
                "boot_first={boot_first}: one card, not one per racing boot: {live:?}"
            );
            assert_eq!(
                live[0].entries.len(),
                2,
                "boot_first={boot_first}: …and it kept accruing: {:?}",
                live[0].entries
            );
        }
    }

    /// **One run answers to one handle, even when a boot reads the board in the
    /// middle of the write that creates it.**
    ///
    /// A first write begins the card and then tells the registry which handle it
    /// landed on, and those two are not one step: the card is on the board the
    /// moment the store commits it, and the registry learns of it only when the
    /// write's own future is polled again. A boot reading the board inside that
    /// gap finds a live run no handle addresses and mints a second one for it —
    /// so the offer names an address the run's own writer has never heard of,
    /// and one session answers to two names. That is the fork the per-run gate
    /// exists to prevent, one layer up.
    ///
    /// **The gate has to be keyed on the identity rather than the handle**,
    /// because that is the only key the two callers share: the boot knows the
    /// bot, the write knows its sid, and they are talking about the same run.
    /// Keying the boot on the bot and the write on its handle put them in
    /// different queues, which is a lock that excludes the pair it was for.
    ///
    /// **Both orders, and only one of them forks.** Polled boot-first, the board
    /// read lands before the card exists and the boot legitimately hands back a
    /// fresh handle with nothing behind it; polled write-first, the boot reads
    /// inside the gap. `tokio::join!` rotates which future it polls first, so a
    /// single ordering proves only whichever it happened to produce.
    #[tokio::test]
    async fn a_boot_reading_the_board_mid_write_offers_the_handle_the_run_has() {
        for boot_first in [true, false] {
            let (jojobot, served) = with_sessions_port_and_memory();
            let (jojobot, faults) = SessionFaults::over(&served, jojobot);
            faults.yielding(true);
            make_bot(&jojobot, "gamma").await;
            let sid = booted(&jojobot, "gamma").await;

            let booting = jojobot.call("start_here", json!({"bot": "gamma"}));
            let writing = jojobot.call("journal", json!({"entry": "the first beat, which is what mints the card","sid": sid.clone()}));
            let booted_answer = if boot_first {
                let (b, w) = tokio::join!(booting, writing);
                w.expect("journal ok");
                json_of(&b.expect("boot ok"))
            } else {
                let (w, b) = tokio::join!(writing, booting);
                w.expect("journal ok");
                json_of(&b.expect("boot ok"))
            };

            // A boot that saw the card offers it back. Whether it saw one is the
            // interleaving's business; what it may never do is offer it under a
            // handle minted beside the one its writer is already using.
            if let Some(choices) = booted_answer["session"]["choices"].as_array() {
                for choice in choices {
                    assert_eq!(
                        choice["run"].as_str(),
                        Some(run_name(&jojobot, &sid).as_str()),
                        "boot_first={boot_first}: the offer minted a second handle for a run that \
                         already has one: {choice}"
                    );
                }
            }
        }
    }

    /// **The bound is on the payload, so the payload is what is measured.**
    ///
    /// An entry does not travel as its text. It travels as an object with an
    /// id, a timestamp and a beat around it, and that envelope is most of a
    /// short entry. Sized by the text alone, a chronology of short beats served
    /// several times the budget while every other check on it passed — the cap
    /// was there, the number it held was not the number that ships.
    #[tokio::test]
    async fn short_beats_are_bounded_by_what_they_render_as() {
        let jojobot = with_sessions();
        make_bot(&jojobot, "gamma").await;
        let sid = booted(&jojobot, "gamma").await;
        // Short enough that the text alone fits the budget several times over:
        // whatever is over it comes from the envelope.
        for nth in 0..200 {
            journal_entry(&jojobot, &sid, &format!("beat {nth:03}")).await;
        }

        let resumed = boot_answering(&jojobot, "gamma", &sid).await;
        let chronology = resumed["session"]["session"]["chronology"]
            .as_array()
            .expect("a chronology")
            .clone();

        let text: usize = chronology
            .iter()
            .map(|e| e["text"].as_str().expect("an entry's text").chars().count())
            .sum();
        let served: usize = chronology
            .iter()
            .map(|e| e.to_string().chars().count())
            .sum();
        assert!(
            served <= jojobot_domain::text::SESSION_CHRONOLOGY.budget,
            "the served entries are {served} characters against a budget of {}, and their text \
             is only {text} of it",
            jojobot_domain::text::SESSION_CHRONOLOGY.budget
        );
        // The positive the bound depends on: a cap that served nothing, or that
        // dropped the newest beat, would satisfy the assertion above.
        assert!(
            chronology.last().expect("a resume carries beats")["text"]
                .as_str()
                .expect("an entry's text")
                .starts_with("beat 199"),
            "the newest beat survives the cap: {chronology:?}"
        );
    }

    /// **A resume comes back readable.** A chronology grows with every beat and
    /// nothing bounded it, so the longer a run was worth resuming the more
    /// certainly its own boot was a payload the caller could not read — and a
    /// response the caller cannot read is a failed response.
    ///
    /// The tail is what is kept: a resuming run reads the newest beats first,
    /// and the oldest are the ones it is least likely to need.
    ///
    /// **The positive comes first and the negative depends on it**: the newest
    /// beat is present and the kept entries are the run of beats that ends at
    /// it, in order. "Fewer than all" asserted alone would pass on an empty
    /// chronology.
    #[tokio::test]
    async fn a_resumed_boot_carries_the_newest_beats_and_says_what_it_left_out() {
        let jojobot = with_sessions();
        make_bot(&jojobot, "gamma").await;
        let sid = booted(&jojobot, "gamma").await;
        // Dense beats, the shape a real chronology has: a resume note runs to
        // thousands of characters, which is why a cap counted in entries would
        // bound nothing.
        for nth in 0..20 {
            journal_entry(
                &jojobot,
                &sid,
                &format!("beat {nth:02} {}", "w".repeat(1500)),
            )
            .await;
        }

        let resumed = boot_answering(&jojobot, "gamma", &sid).await;
        let session = &resumed["session"]["session"];
        let kept: Vec<&str> = session["chronology"]
            .as_array()
            .expect("a chronology")
            .iter()
            .map(|e| e["text"].as_str().expect("an entry's text"))
            .collect();

        assert!(
            kept.last()
                .expect("the newest beat is what a resume is for")
                .starts_with("beat 19"),
            "the newest beat is the one that must survive: {kept:?}"
        );
        let oldest_kept = 20 - kept.len();
        assert!(
            kept[0].starts_with(&format!("beat {oldest_kept:02}")),
            "the kept beats are the tail, in order: {kept:?}"
        );
        assert!(
            kept.len() < 20,
            "…and it is a tail rather than the whole record: {} entries kept",
            kept.len()
        );

        // The elision is stated, and the record's own size is not restated as
        // the number served: a reader has to be able to tell how much it is
        // not looking at.
        assert_eq!(session["chronology_elided"], true, "{session}");
        assert_eq!(
            session["entry_count"], 20,
            "entry_count is the whole record: {session}"
        );
        assert_eq!(
            session["entries_omitted"],
            (20 - kept.len()) as u64,
            "what was left out is counted: {session}"
        );
        // The note is about THIS elision, not a fixed sentence: it names the
        // number that was dropped. Its wording is not pinned — that would break
        // the day somebody improves it and would prove nothing about behaviour.
        let note = session["chronology_note"]
            .as_str()
            .expect("an elision says what it did");
        assert!(
            note.contains(&(20 - kept.len()).to_string()),
            "the note names how much is missing: {note}"
        );

        // **And the payload is one a client can read**, which is the whole
        // reason for the cap. This bot carries no rules and, being named,
        // never gets the essay's remainder at all — only the core, riding in
        // the floor — so this is [`text::BOOT_ANSWER`]'s own declared
        // ceiling, the real architectural bound, not a looser one: a named
        // boot's answer was never going to approach it once the remainder
        // stopped being a candidate for one.
        let whole = resumed.to_string().chars().count();
        assert!(
            whole <= jojobot_domain::text::BOOT_ANSWER.budget,
            "a resumed boot is {whole} characters"
        );
    }

    /// 🚨 **The strict-cap bar: a rules-free identity's boot fits the ONE
    /// declared ceiling, and still carries the essay's core.**
    ///
    /// A rules-free named bot with a long chronology is the exact shape that
    /// used to defeat the ceiling: the essay's remainder was the one
    /// candidate `Capped::head` ranked here, and `head` always takes its
    /// first candidate whatever it costs — so the remainder shipped whole
    /// however far past the budget it went. **A named boot no longer ranks
    /// the remainder at all** — see `essay_for_boot` — so this case is now
    /// unconditional rather than a close call: the core rides in the floor
    /// regardless of chronology weight, and the chronology's own cap
    /// (`SESSION_CHRONOLOGY`) is what keeps the rest of the answer inside
    /// the ceiling.
    ///
    /// **The positive is not optional**: a build that served no orientation
    /// at all for every rules-free bot would pass the ceiling assertion
    /// alone. The core is what a session needs to do anything, and a named
    /// boot always gets it.
    #[tokio::test]
    async fn a_rules_free_bot_with_a_long_chronology_fits_the_ceiling_and_still_gets_its_core() {
        let jojobot = with_sessions();
        make_bot(&jojobot, "gamma").await;
        let sid = booted(&jojobot, "gamma").await;
        for nth in 0..20 {
            journal_entry(
                &jojobot,
                &sid,
                &format!("beat {nth:02} {}", "w".repeat(1500)),
            )
            .await;
        }

        let resumed = boot_answering(&jojobot, "gamma", &sid).await;
        let whole = resumed.to_string().chars().count();
        assert!(
            whole <= jojobot_domain::text::BOOT_ANSWER.budget,
            "the whole answer must fit the one declared ceiling: {whole} chars"
        );

        let orientation = resumed["orientation"]
            .as_str()
            .expect("a rules-free bot still gets the essay's core: {resumed}");
        assert_eq!(
            orientation,
            crate::orientation::essay::ORIENTATION_CORE.as_str(),
            "the core must ride whole even when the remainder is declined entirely",
        );
    }

    /// …and a chronology that fits comes back whole, with the marker saying so.
    /// Without this, the test above passes on a build that serves one entry and
    /// calls the rest elided.
    #[tokio::test]
    async fn a_short_chronology_comes_back_whole() {
        let jojobot = with_sessions();
        make_bot(&jojobot, "gamma").await;
        let sid = booted(&jojobot, "gamma").await;
        for nth in 0..3 {
            journal_entry(&jojobot, &sid, &format!("beat {nth}")).await;
        }

        let session = boot_answering(&jojobot, "gamma", &sid).await["session"]["session"].clone();
        let kept: Vec<&str> = session["chronology"]
            .as_array()
            .expect("a chronology")
            .iter()
            .map(|e| e["text"].as_str().expect("an entry's text"))
            .collect();
        assert_eq!(kept, ["beat 0", "beat 1", "beat 2"], "{session}");
        assert_eq!(session["chronology_elided"], false, "{session}");
        assert!(
            session["entries_omitted"].is_null(),
            "nothing was left out, so there is no count to report: {session}"
        );
        assert!(session["chronology_note"].is_null(), "{session}");
    }

    /// **A boot reads the runs of its bot once, whichever way it goes.** The
    /// sweep already holds every run, so ending the wrap windows of an older
    /// run has to use that read rather than ask the store for the same list
    /// again. Three routes end windows — a first boot, the answer `new` to an
    /// offer, and a wrap code refused because a newer run exists — and each is
    /// counted and paired with the windows actually having ended, so a boot
    /// that read once and ended nothing does not pass.
    #[tokio::test]
    async fn a_boot_reads_the_state_a_bounded_number_of_times_however_many_runs_it_sweeps() {
        // A boot sweeping one stale run and a boot sweeping four lend the State the same
        // number of times: nothing in it reads once for each run.
        async fn lends_for(stale: usize) -> usize {
            let (jojobot, served) = with_sessions_port_and_memory();
            let (jojobot, faults) = SessionFaults::over(&served, jojobot);
            make_bot(&jojobot, "gamma").await;
            for nth in 0..stale {
                seed_run(
                    &jojobot,
                    "gamma",
                    &format!("t10{nth}"),
                    "long over",
                    jiff::Timestamp::now() - jiff::SignedDuration::from_hours(48 + nth as i64),
                )
                .await;
            }
            rebuild_into(&jojobot, &jojobot.registry);
            let before = faults.reads();
            let booted = boot(&jojobot, "gamma").await;
            assert_eq!(
                booted["session"]["choices"][0]["state"], "abandoned",
                "the stale runs read as abandoned ({stale} of them): {booted}"
            );
            faults.reads() - before
        }
        assert_eq!(lends_for(1).await, lends_for(4).await);
    }

    /// **A resume whose revocation fails is refused, issues no key, and leaves the run exactly as
    /// it was.** A write of the run's vouchers fails. The
    /// sitting that holds the old key goes on working with it, the voucher it holds is still held,
    /// and once the store answers again the same resume goes through and the old key stops
    /// opening the run.
    /// Sabotage: carry on past a failed write of the run's vouchers.
    #[tokio::test]
    async fn a_resume_whose_voucher_write_fails_issues_no_key() {
        use crate::harness::FailsFromCommit;
        use jojobot_domain::voucher::{Voucher, VoucherState};
        {
            let world = Served::plain();
            let registry = seeded_registry();
            let jojobot = connection_sharing(world.clone(), registry.clone());
            name_the_operator(&jojobot, "milhouse").await;
            make_bot(&jojobot, "gamma").await;
            let key = booted(&jojobot, "gamma").await;
            journal_entry(&jojobot, &key, "started").await;
            let name = run_name(&jojobot, &key);
            let held = Voucher {
                right: "boot-as".into(),
                target: "bot:gamma".into(),
                holder: name.clone(),
                issuer: "person:milhouse".into(),
                parent: None,
                state: VoucherState::Held,
            };
            let day = jiff::civil::date(2026, 10, 9);
            let grant = jojobot.issue_voucher(&held, day).await.expect("issued");

            // The same handler, over the same world, whose reads or commits fail at one step.
            let failing = jojobot
                .clone()
                .with_writes(world.over(FailsFromCommit::wrapping(1)).writes);

            let refused = boot_answering(&failing, "gamma", &name).await;
            assert_eq!(refused["status"], "blocked", "{refused}");
            assert!(
                refused["session"]["sid"].is_null() && refused.get("sid").is_none(),
                "a refused resume handed out a key: {refused}"
            );
            assert!(
                !refused.to_string().contains(&key),
                "the refusal repeats the key"
            );
            // The sitting that holds the key goes on, and the voucher is as it was.
            journal_entry(&jojobot, &key, "still here").await;
            let state = world.reads.fields(&grant).expect("fields")["state"].clone();
            assert_eq!(state, "held");

            // The positive: the same resume, once the store answers.
            let taken = boot_answering(&jojobot, "gamma", &name).await;
            let new_key = taken["session"]["sid"]
                .as_str()
                .unwrap_or_else(|| panic!("the resume goes through: {taken}"))
                .to_string();
            assert_ne!(new_key, key);
            let state = world.reads.fields(&grant).expect("fields")["state"].clone();
            assert_eq!(state, "void");
            assert!(
                jojobot.caller(Some(&key)).is_err(),
                "the old key still opens the run"
            );
            assert_eq!(run_name(&jojobot, &new_key), name);
        }
    }

    /// **A wrap code for a run the registry has not met hands back a key that
    /// opens it.** The wrapped run is on the board and the registry never
    /// learned it, as when another writer began it after the last rebuild. The
    /// code takes the run in before it issues the key, so the key it hands back
    /// is held by the registry and opens the run.
    #[tokio::test]
    async fn a_wrap_code_for_a_run_the_registry_never_met_hands_back_a_key_that_opens_it() {
        let (jojobot, _memory) = with_sessions_port_and_memory();
        make_bot(&jojobot, "gamma").await;
        let (_wrapped, code) = wrapped_with_a_code(&jojobot, 5, "bcd345").await;
        rebuild_into(&jojobot, &jojobot.registry);

        let answered = boot_answering(&jojobot, "gamma", &code).await;
        assert_eq!(answered["session"]["resumed"], true, "{answered}");
        let key = answered["session"]["sid"]
            .as_str()
            .unwrap_or_else(|| panic!("the code hands back a key: {answered}"))
            .to_string();
        assert_eq!(
            run_name(&jojobot, &key),
            "bcd345",
            "the key opens the run it was issued for"
        );
    }

    /// **A wrap code is good for two hours after the wrap and no longer.** The
    /// same window, offered by the same call, differs only in how long ago the run
    /// was wrapped: fifty minutes opens the run, five hours is refused, and the
    /// refusal says when the window closed and leaves the window as it was. A
    /// window an older build left standing is judged the same way, because nothing
    /// is stored of it beyond the wrap's own moment.
    #[tokio::test]
    async fn a_wrap_code_is_good_for_two_hours_after_the_wrap_and_not_after() {
        for (tens_of_minutes, opens) in [(5, true), (30, false)] {
            let jojobot = with_sessions();
            make_bot(&jojobot, "gamma").await;
            let (wrapped, code) = wrapped_with_a_code(&jojobot, tens_of_minutes, "bcd345").await;

            let window_before = run_named(&jojobot, &wrapped.0).window;
            let answer = boot_answering(&jojobot, "gamma", &code).await;
            if opens {
                assert!(
                    answer["session"]["sid"].is_string(),
                    "a wrap inside the window answers to its code: {answer}"
                );
                continue;
            }
            assert_eq!(answer["status"], "blocked", "{answer}");
            let closed = run_named(&jojobot, &wrapped.0)
                .wrapped_at()
                .checked_add(jiff::SignedDuration::from_hours(
                    jojobot_domain::session::WRAP_WINDOW_HOURS,
                ))
                .expect("a window has an end")
                .to_zoned(jiff::tz::TimeZone::UTC)
                .strftime("%Y-%m-%d %H:%M")
                .to_string();
            assert!(
                answer["how_to_proceed"]
                    .as_str()
                    .is_some_and(|how| how.contains(&closed)),
                "the refusal says when the window closed ({closed}): {answer}"
            );
            assert_eq!(
                run_named(&jojobot, &wrapped.0).window,
                window_before,
                "the refused code left the window as it was"
            );
        }
    }

    #[tokio::test]
    async fn a_wrap_code_opens_at_119_minutes_and_is_refused_at_121() {
        for (minutes, opens) in [(119, true), (121, false)] {
            let jojobot = with_sessions();
            make_bot(&jojobot, "gamma").await;
            let at = jiff::Timestamp::now() - jiff::SignedDuration::from_mins(minutes);
            let run = seed_run(&jojobot, "gamma", "bcd345", "the run that wrapped", at).await;
            close_seeded(
                &jojobot,
                &run,
                jojobot_domain::session::SessionState::Wrapped,
                at,
            )
            .await;
            let code = jojobot_domain::session::mint_wrap_code();
            seed_window(&jojobot, &run, &code, false, at).await;
            rebuild_into(&jojobot, &jojobot.registry);
            let answer = boot_answering(&jojobot, "gamma", &code).await;
            if opens {
                assert!(answer["session"]["sid"].is_string(), "{answer}");
            } else {
                assert_eq!(answer["status"], "blocked", "{answer}");
            }
            assert_eq!(
                run_named(&jojobot, &run.0).state,
                jojobot_domain::session::SessionState::Wrapped
            );
        }
    }

    /// **A key that cannot be issued leaves the code unspent.** The store
    /// refuses the new key, so the code is refused with its window as it was and
    /// no key handed out, and the holder of the code can try again once the
    /// store answers.
    #[tokio::test]
    async fn a_wrap_code_whose_key_cannot_be_issued_is_not_spent() {
        let (jojobot, served) = with_sessions_port_and_memory();
        let (jojobot, faults) = SessionFaults::over(&served, jojobot);
        make_bot(&jojobot, "gamma").await;
        let (wrapped, code) = wrapped_with_a_code(&jojobot, 5, "bcd345").await;
        let window = run_named(&jojobot, &wrapped.0).window;
        faults.refuse(crate::session::faults::changes_a_key);

        let refused = boot_answering(&jojobot, "gamma", &code).await;
        assert_eq!(refused["status"], "blocked", "{refused}");
        assert!(
            refused["session"]["sid"].is_null() && refused.get("sid").is_none(),
            "a refused code handed out a key: {refused}"
        );
        assert_eq!(
            run_named(&jojobot, &wrapped.0).window,
            window,
            "the code was spent although no key was issued"
        );
    }

    /// **A window that cannot be opened takes the key it just issued away.** The
    /// key is written before the window opens, so a store that then refuses the
    /// window must not leave a live key on a run whose code was refused: the
    /// refusal says nothing was reopened. The code is still good, and the same
    /// call goes through once the store answers.
    #[tokio::test]
    async fn a_wrap_code_whose_window_cannot_be_opened_leaves_no_live_key_and_goes_through_on_retry()
     {
        let (jojobot, served) = with_sessions_port_and_memory();
        let (jojobot, faults) = SessionFaults::over(&served, jojobot);
        make_bot(&jojobot, "gamma").await;
        let (wrapped, code) = wrapped_with_a_code(&jojobot, 5, "bcd345").await;
        faults.refuse(crate::session::faults::opens_a_window);

        let refused = boot_answering(&jojobot, "gamma", &code).await;
        assert_eq!(refused["status"], "blocked", "{refused}");
        assert!(
            refused["session"]["sid"].is_null() && refused.get("sid").is_none(),
            "a refused code handed out a key: {refused}"
        );
        assert_eq!(
            jojobot
                .registry
                .lookup_name("bcd345")
                .expect("the registry holds the run")
                .key,
            sid::KeyState::Void,
            "the key issued for the window that did not open is still live"
        );
        assert_eq!(
            key_of(&jojobot, "bcd345"),
            None,
            "the log holds a key for a run whose window did not open"
        );
        assert!(
            !matches!(
                run_named(&jojobot, &wrapped.0).window,
                jojobot_domain::log::sessions::Window::Open(_)
            ),
            "the window opened although the store refused"
        );

        faults.lift();
        let taken = boot_answering(&jojobot, "gamma", &code).await;
        let key = taken["session"]["sid"]
            .as_str()
            .unwrap_or_else(|| panic!("the code goes through on retry: {taken}"))
            .to_string();
        assert_eq!(run_name(&jojobot, &key), "bcd345");
    }

    /// **A key is issued only for a run the registry holds.** A name nothing
    /// holds has no entry to set a key on and no card to write it to, so a key
    /// for it would open nothing.
    #[tokio::test]
    async fn rekey_refuses_a_name_the_registry_does_not_hold() {
        let mail_world = crate::harness::Served::plain();
        let jojobot = Jojobot::new(
            mail_world.ports(),
            Arc::new(crate::memory::testing::SpySearch::default()),
            mail_world.mail.clone(),
            Arc::new(jojobot_domain::teaching::testing::InMemoryTeachings::new()),
            seeded_registry(),
        );
        let refused = jojobot
            .rekey(&Sid("zzzzzz".into()), sid::RetiredBy::Wrapped, None)
            .await;
        assert!(
            refused.is_err(),
            "a key was issued for a name nothing holds"
        );
    }

    /// **A resume refused before the key moves leaves a stopped run stopped.**
    /// The run was abandoned; what it was taught cannot be forgotten, so the
    /// resume is refused and says the run is as it was. The run must be as it
    /// was: still abandoned, and still opened by its old key.
    #[tokio::test]
    async fn a_resume_refused_before_the_key_moves_leaves_a_stopped_run_stopped() {
        struct CannotForget(jojobot_domain::teaching::testing::InMemoryTeachings);
        #[async_trait::async_trait]
        impl Teachings for CannotForget {
            async fn first_contact(
                &self,
                sid: &jojobot_domain::session::Sid,
                domain: &str,
                at: jiff::Timestamp,
            ) -> Result<bool, jojobot_domain::teaching::TeachingError> {
                self.0.first_contact(sid, domain, at).await
            }
            async fn select_contacts(
                &self,
                sid: &jojobot_domain::session::Sid,
                domains: &[String],
                select: jojobot_domain::teaching::ContactSelection,
                at: jiff::Timestamp,
            ) -> Result<std::collections::BTreeSet<String>, jojobot_domain::teaching::TeachingError>
            {
                self.0.select_contacts(sid, domains, select, at).await
            }
            async fn has_contact(
                &self,
                sid: &jojobot_domain::session::Sid,
                domain: &str,
            ) -> Result<bool, jojobot_domain::teaching::TeachingError> {
                self.0.has_contact(sid, domain).await
            }
            async fn taught(
                &self,
            ) -> Result<
                Option<Vec<(jojobot_domain::session::Sid, String)>>,
                jojobot_domain::teaching::TeachingError,
            > {
                self.0.taught().await
            }
            async fn forget(&self, _sid: &Sid) -> Result<(), TeachingError> {
                Err(TeachingError::Store("the store is down".into()))
            }
        }

        let mail_world = crate::harness::Served::plain();
        let jojobot = Jojobot::new(
            mail_world.ports(),
            Arc::new(crate::memory::testing::SpySearch::default()),
            mail_world.mail.clone(),
            Arc::new(CannotForget(
                jojobot_domain::teaching::testing::InMemoryTeachings::new(),
            )),
            seeded_registry(),
        );
        name_the_operator(&jojobot, "milhouse").await;
        make_bot(&jojobot, "gamma").await;
        let key = booted(&jojobot, "gamma").await;
        journal_entry(&jojobot, &key, "started").await;
        let name = run_name(&jojobot, &key);
        let card = runs_of(&jojobot, "gamma")[0].run.clone();
        close_seeded(
            &jojobot,
            &card,
            SessionState::Abandoned,
            jiff::Timestamp::now(),
        )
        .await;

        let refused = boot_answering(&jojobot, "gamma", &name).await;
        assert_eq!(refused["status"], "blocked", "{refused}");
        assert!(
            refused["session"]["sid"].is_null() && refused.get("sid").is_none(),
            "a refused resume handed out a key: {refused}"
        );
        assert_eq!(
            run_named(&jojobot, &card.0).state,
            SessionState::Abandoned,
            "a refusal that says the run is as it was reopened it"
        );
        assert!(
            jojobot.caller(Some(&key)).is_ok(),
            "the old key stopped opening a run the refusal left alone"
        );
    }

    /// **A reopen that the store refuses comes after the key moved, and the
    /// same resume goes through once the store answers.** The refusal hands out
    /// no key and leaves the run stopped; the next resume reopens it.
    #[tokio::test]
    async fn a_resume_whose_reopen_is_refused_leaves_the_run_stopped_and_goes_through_on_retry() {
        let (jojobot, served) = with_sessions_port_and_memory();
        let (jojobot, faults) = SessionFaults::over(&served, jojobot);
        name_the_operator(&jojobot, "milhouse").await;
        make_bot(&jojobot, "gamma").await;
        let key = booted(&jojobot, "gamma").await;
        journal_entry(&jojobot, &key, "started").await;
        let name = run_name(&jojobot, &key);
        let card = runs_of(&jojobot, "gamma")[0].run.clone();
        close_seeded(
            &jojobot,
            &card,
            SessionState::Abandoned,
            jiff::Timestamp::now(),
        )
        .await;
        faults.refuse(crate::session::faults::reopens);

        let refused = boot_answering(&jojobot, "gamma", &name).await;
        assert_eq!(refused["status"], "blocked", "{refused}");
        assert!(
            refused["session"]["sid"].is_null() && refused.get("sid").is_none(),
            "a refused resume handed out a key: {refused}"
        );
        assert_eq!(
            run_named(&jojobot, &card.0).state,
            SessionState::Abandoned,
            "the run was reopened although the store refused"
        );

        faults.lift();
        let taken = boot_answering(&jojobot, "gamma", &name).await;
        let new_key = taken["session"]["sid"]
            .as_str()
            .unwrap_or_else(|| panic!("the resume goes through: {taken}"))
            .to_string();
        assert_eq!(run_name(&jojobot, &new_key), name);
        assert_eq!(run_named(&jojobot, &card.0).state, SessionState::Active);
    }

    /// **A wrapped run is refused before anything about it changes.** Its story
    /// is told and the end is the last word, so the resume says so up front: the
    /// vouchers it holds, what it was taught and its key state are as they were.
    #[tokio::test]
    async fn a_wrapped_run_resumed_by_its_name_is_refused_with_its_key_state_as_it_was() {
        let (jojobot, _memory) = with_sessions_port_and_memory();
        make_bot(&jojobot, "gamma").await;
        // A run whose key the wrap took away: keyed while it ran, then wrapped with its
        // window offered.
        let at = jiff::Timestamp::now() - jiff::SignedDuration::from_mins(50);
        let wrapped = seed_run(&jojobot, "gamma", "bcd345", "the run that wrapped", at).await;
        seed_key_taken(&jojobot, &wrapped, at).await;
        close_seeded(&jojobot, &wrapped, SessionState::Wrapped, at).await;
        seed_window(
            &jojobot,
            &wrapped,
            &jojobot_domain::session::mint_wrap_code(),
            false,
            at + jiff::SignedDuration::from_mins(1),
        )
        .await;
        rebuild_into(&jojobot, &jojobot.registry);

        let refused = boot_answering(&jojobot, "gamma", "bcd345").await;
        assert_eq!(refused["status"], "blocked", "{refused}");
        assert!(
            refused["session"]["sid"].is_null() && refused.get("sid").is_none(),
            "a refused resume handed out a key: {refused}"
        );
        assert_eq!(
            jojobot
                .registry
                .lookup_name("bcd345")
                .expect("the registry holds the run")
                .key,
            sid::KeyState::Void,
            "a refused resume replaced the key of a wrapped run"
        );
    }

    /// **A pick-up whose teaching cannot be forgotten is refused and changes
    /// nothing.** The old key still opens the run, so the sitting that holds it
    /// is not cut off by a store that was down.
    #[tokio::test]
    async fn a_pick_up_that_cannot_forget_what_the_run_was_taught_is_refused() {
        struct CannotForget(jojobot_domain::teaching::testing::InMemoryTeachings);
        #[async_trait::async_trait]
        impl Teachings for CannotForget {
            async fn first_contact(
                &self,
                sid: &jojobot_domain::session::Sid,
                domain: &str,
                at: jiff::Timestamp,
            ) -> Result<bool, jojobot_domain::teaching::TeachingError> {
                self.0.first_contact(sid, domain, at).await
            }
            async fn select_contacts(
                &self,
                sid: &jojobot_domain::session::Sid,
                domains: &[String],
                select: jojobot_domain::teaching::ContactSelection,
                at: jiff::Timestamp,
            ) -> Result<std::collections::BTreeSet<String>, jojobot_domain::teaching::TeachingError>
            {
                self.0.select_contacts(sid, domains, select, at).await
            }
            async fn has_contact(
                &self,
                sid: &jojobot_domain::session::Sid,
                domain: &str,
            ) -> Result<bool, jojobot_domain::teaching::TeachingError> {
                self.0.has_contact(sid, domain).await
            }
            async fn taught(
                &self,
            ) -> Result<
                Option<Vec<(jojobot_domain::session::Sid, String)>>,
                jojobot_domain::teaching::TeachingError,
            > {
                self.0.taught().await
            }
            async fn forget(&self, _sid: &Sid) -> Result<(), TeachingError> {
                Err(TeachingError::Store("the store is down".into()))
            }
        }

        let mail_world = crate::harness::Served::plain();
        let jojobot = Jojobot::new(
            mail_world.ports(),
            Arc::new(crate::memory::testing::SpySearch::default()),
            mail_world.mail.clone(),
            Arc::new(CannotForget(
                jojobot_domain::teaching::testing::InMemoryTeachings::new(),
            )),
            seeded_registry(),
        );
        name_the_operator(&jojobot, "milhouse").await;
        make_bot(&jojobot, "gamma").await;
        let key = booted(&jojobot, "gamma").await;
        journal_entry(&jojobot, &key, "started").await;
        let name = run_name(&jojobot, &key);

        let refused = boot_answering(&jojobot, "gamma", &name).await;
        assert_eq!(refused["status"], "blocked", "{refused}");
        assert_eq!(refused["wrote"], false, "{refused}");
        assert!(refused.to_string().contains(&name), "{refused}");
        assert!(
            refused["session"]["sid"].is_null(),
            "no key was handed out: {refused}"
        );
        assert!(
            jojobot.caller(Some(&key)).is_ok(),
            "the old key still opens the run"
        );
    }

    /// **Two pick-ups of one quiet run, started together, hand a key to one.**
    /// The first is parked in the gap between the quiet check and the new key —
    /// the forgetting of what the run was taught, which comes between them, waits
    /// on a hold — and the
    /// second is started while it is there. Without the bot's lock the second
    /// meets a run that still reads as quiet and is handed a key too; with it
    /// the second waits, and when the first is let go it meets a run that was
    /// just taken and is refused.
    ///
    /// **Nothing here waits on a clock or a scheduler.** The gap is held open
    /// by the case, and the second pick-up either finishes while the first is
    /// parked or is stuck behind the lock; the case lets the first go after the
    /// second has had every turn it can use.
    #[tokio::test]
    async fn two_pick_ups_of_one_quiet_run_are_not_both_handed_a_key() {
        use crate::session::scripted::Hold;
        let hold = Hold::new();
        struct HoldsForget(
            jojobot_domain::teaching::testing::InMemoryTeachings,
            Arc<Hold>,
        );
        #[async_trait::async_trait]
        impl Teachings for HoldsForget {
            async fn first_contact(
                &self,
                sid: &jojobot_domain::session::Sid,
                domain: &str,
                at: jiff::Timestamp,
            ) -> Result<bool, jojobot_domain::teaching::TeachingError> {
                self.0.first_contact(sid, domain, at).await
            }
            async fn select_contacts(
                &self,
                sid: &jojobot_domain::session::Sid,
                domains: &[String],
                select: jojobot_domain::teaching::ContactSelection,
                at: jiff::Timestamp,
            ) -> Result<std::collections::BTreeSet<String>, jojobot_domain::teaching::TeachingError>
            {
                self.0.select_contacts(sid, domains, select, at).await
            }
            async fn has_contact(
                &self,
                sid: &jojobot_domain::session::Sid,
                domain: &str,
            ) -> Result<bool, jojobot_domain::teaching::TeachingError> {
                self.0.has_contact(sid, domain).await
            }
            async fn taught(
                &self,
            ) -> Result<
                Option<Vec<(jojobot_domain::session::Sid, String)>>,
                jojobot_domain::teaching::TeachingError,
            > {
                self.0.taught().await
            }
            async fn forget(&self, sid: &Sid) -> Result<(), TeachingError> {
                self.1.pass().await;
                self.0.forget(sid).await
            }
        }
        let mail_world = crate::harness::Served::plain();
        let jojobot = Jojobot::new(
            mail_world.ports(),
            Arc::new(crate::memory::testing::SpySearch::default()),
            mail_world.mail.clone(),
            Arc::new(HoldsForget(
                jojobot_domain::teaching::testing::InMemoryTeachings::new(),
                hold.clone(),
            )),
            seeded_registry(),
        )
        .quiet_after(jiff::SignedDuration::from_millis(200));
        name_the_operator(&jojobot, "milhouse").await;
        make_bot(&jojobot, "gamma").await;
        let key = booted(&jojobot, "gamma").await;
        journal_entry(&jojobot, &key, "started").await;
        let name = run_name(&jojobot, &key);
        // The run goes quiet by the clock the quiet rule reads.
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;

        let second_is_over = std::sync::atomic::AtomicBool::new(false);
        let first = boot_answering(&jojobot, "gamma", &name);
        let second = async {
            let answer = boot_answering(&jojobot, "gamma", &name).await;
            second_is_over.store(true, std::sync::atomic::Ordering::SeqCst);
            answer
        };
        let letting_go = async {
            hold.parked().await;
            // The first is in the gap. The second has every turn there is to
            // run to its end; when nothing lets it, it is waiting on the lock.
            for _ in 0..1000 {
                if second_is_over.load(std::sync::atomic::Ordering::SeqCst) {
                    break;
                }
                tokio::task::yield_now().await;
            }
            hold.release();
        };
        let (first, second, ()) = tokio::join!(first, second, letting_go);

        let keys: Vec<String> = [&first, &second]
            .into_iter()
            .filter_map(|answer| answer["session"]["sid"].as_str().map(str::to_string))
            .collect();
        assert_eq!(
            keys.len(),
            1,
            "exactly one pick-up is handed a key: {first} / {second}"
        );
        // The refusal of the other says whose run it is, and hands out nothing.
        let refused = if first["session"]["sid"].is_null() {
            &first
        } else {
            &second
        };
        assert_eq!(refused["status"], "blocked", "{refused}");
        assert!(refused.to_string().contains(&name), "{refused}");
        // The positive the count depends on: the key handed out opens the run,
        // and the one it replaced does not.
        assert_eq!(run_name(&jojobot, &keys[0]), name);
        assert!(jojobot.caller(Some(&key)).is_err());
    }
    /// **A second pick-up of a run that began before keys existed is refused
    /// inside the lease.** The first pick-up replaces nothing, because the run
    /// held no key, and it was the replaced key that marked the run as taken.
    /// The mark is made whatever the run held, so the second asker meets a run
    /// that was just taken and is handed no key.
    #[tokio::test]
    async fn a_second_pick_up_of_a_keyless_run_inside_the_lease_is_handed_no_key() {
        let (jojobot, _memory) = with_sessions_port_and_memory();
        let jojobot = jojobot.quiet_after(jiff::SignedDuration::from_mins(45));
        name_the_operator(&jojobot, "milhouse").await;
        make_bot(&jojobot, "gamma").await;
        seed_run(
            &jojobot,
            "gamma",
            "bcd345",
            "a run the older build began",
            jiff::Timestamp::now() - jiff::SignedDuration::from_hours(5),
        )
        .await;
        rebuild_into(&jojobot, &jojobot.registry);

        let first = boot_answering(&jojobot, "gamma", "bcd345").await;
        let key = first["session"]["sid"]
            .as_str()
            .unwrap_or_else(|| panic!("the first pick-up is handed a key: {first}"))
            .to_string();
        let second = boot_answering(&jojobot, "gamma", "bcd345").await;
        assert_eq!(second["status"], "blocked", "{second}");
        assert!(
            second["session"]["sid"].is_null() && second.get("sid").is_none(),
            "a second pick-up inside the lease was handed a key: {second}"
        );
        assert!(
            second.to_string().contains("bcd345"),
            "the refusal names the run: {second}"
        );
        // The positive the refusal rests on: the first key still opens the run.
        assert_eq!(run_name(&jojobot, &key), "bcd345");
    }
    /// **A run that began before keys existed is refused a resume inside its lease
    /// as a keyed run is.** It holds no key, and the refusal points neither it nor
    /// a keyed run at a swap of its name for a key: there is none.
    #[tokio::test]
    async fn a_resume_refused_for_a_keyless_run_is_refused_as_a_keyed_run_is() {
        let (jojobot, _memory) = with_sessions_port_and_memory();
        let jojobot = jojobot.quiet_after(jiff::SignedDuration::from_mins(45));
        name_the_operator(&jojobot, "milhouse").await;
        make_bot(&jojobot, "gamma").await;
        seed_run(
            &jojobot,
            "gamma",
            "bcd345",
            "a run the older build began",
            jiff::Timestamp::now(),
        )
        .await;
        rebuild_into(&jojobot, &jojobot.registry);

        let keyless = boot_answering(&jojobot, "gamma", "bcd345").await;
        assert_eq!(keyless["status"], "blocked", "{keyless}");
        let how = keyless["how_to_proceed"].as_str().unwrap_or_default();
        assert!(!how.contains("exchange"), "{keyless}");

        make_bot(&jojobot, "delta").await;
        let key = booted(&jojobot, "delta").await;
        journal_entry(&jojobot, &key, "started").await;
        let name = run_name(&jojobot, &key);
        let keyed = boot_answering(&jojobot, "delta", &name).await;
        assert_eq!(keyed["status"], "blocked", "{keyed}");
        let how = keyed["how_to_proceed"].as_str().unwrap_or_default();
        assert!(!how.contains("exchange"), "{keyed}");
    }

    /// **The quiet period the offer and the refusal state is the one the decision
    /// uses.** A handler whose period is set back to seven minutes says seven in
    /// the offer of a stopped run and in the refusal of a name picked up too soon.
    #[tokio::test]
    async fn the_offer_and_the_refusal_state_the_handlers_quiet_period() {
        let jojobot = with_sessions().quiet_after(jiff::SignedDuration::from_mins(7));
        a_bot_whose_boot_offers_a_run(&jojobot).await;

        let offering = boot(&jojobot, "gamma").await;
        let how = offering["session"]["how_to_proceed"]
            .as_str()
            .unwrap_or_else(|| panic!("the offer says how to proceed: {offering}"));
        assert!(how.contains("quiet for 7 minutes"), "{how}");
        assert!(!how.contains("45"), "{how}");

        make_bot(&jojobot, "delta").await;
        seed_run(
            &jojobot,
            "delta",
            "cde456",
            "a run that just wrote",
            jiff::Timestamp::now(),
        )
        .await;
        rebuild_into(&jojobot, &jojobot.registry);
        let refused = boot_answering(&jojobot, "delta", "cde456").await;
        assert_eq!(refused["status"], "blocked", "{refused}");
        assert!(
            refused.to_string().contains("quiet for 7 minutes"),
            "{refused}"
        );
    }

    /// The parts of a boot an answer to the offer leaves out, by the name the
    /// answer's `left_out` gives each.
    const OFFER_ELIDES: [&str; 5] = [
        "orientation",
        "snapshot",
        "rules",
        "unseated_rules",
        "handover",
    ];

    /// **A bot with a wrapped run behind it, a run to pick up, one carried rule
    /// and one rule at home**: the shape whose offering boot ships every part an
    /// answer to the offer then leaves out.
    async fn a_bot_whose_boot_offers_a_run(jojobot: &Jojobot) {
        make_bot(jojobot, "gamma").await;
        capture_ok(
            jojobot,
            with_args(capture_args("bot:gamma", "checks the board before starting"), json!({"fields": {"starred": "true"}})),
        )
        .await;
        capture_ok(
            jojobot,
            capture_args("bot:gamma", "reports at the end of each piece of work"),
        )
        .await;
        let wrapped = seed_run(
            jojobot,
            "gamma",
            fixture_sid(line!()).as_str(),
            "the run that wrapped",
            jiff::Timestamp::now() - jiff::SignedDuration::from_hours(3),
        )
        .await;
        seed_append(
            jojobot,
            &wrapped,
            "wrapped with the plan half done",
            jiff::Timestamp::now() - jiff::SignedDuration::from_hours(2),
        )
        .await;
        close_seeded(
            jojobot,
            &wrapped,
            SessionState::Wrapped,
            jiff::Timestamp::now(),
        )
        .await;
        seed_run(
            jojobot,
            "gamma",
            fixture_sid(line!()).as_str(),
            "reading the hand-off",
            jiff::Timestamp::now(),
        )
        .await;
    }

    /// An answer to the offer, naming a role and a zone on the same call, and
    /// sending the code the offer carried when it is given one.
    async fn answer_the_offer(
        jojobot: &Jojobot,
        answer: &str,
        brief: Option<bool>,
        offer_code: Option<&str>,
    ) -> serde_json::Value {
        answer_the_offer_of(jojobot, "gamma", answer, brief, offer_code).await
    }

    /// The same, as the named bot.
    async fn answer_the_offer_of(
        jojobot: &Jojobot,
        bot: &str,
        answer: &str,
        brief: Option<bool>,
        offer_code: Option<&str>,
    ) -> serde_json::Value {
        json_of(
            &jojobot
                .call("start_here", json!({"claim": "dev-dispatch","timezone": "America/New_York","bot": bot,"brief": brief,"resume": answer,"offer_code": offer_code.map(str::to_string)}))
                .await
                .expect("start_here ok"),
        )
    }

    /// The code an offering boot carries, beside its choices.
    fn the_offer_code(offering: &serde_json::Value) -> String {
        offering["session"]["offer_code"]
            .as_str()
            .unwrap_or_else(|| panic!("the offer carries a code to send back: {offering}"))
            .to_string()
    }

    /// Everything an answer to the offer leaves out is present in the boot that
    /// made the offer, and absent from the answer.
    fn assert_every_part_shipped(boot: &serde_json::Value) {
        assert!(boot["orientation"].is_string(), "{boot}");
        assert!(boot["snapshot"]["entities"].is_object(), "{boot}");
        assert!(
            boot["identity"]["rules"]
                .as_array()
                .is_some_and(|rules| !rules.is_empty()),
            "{boot}"
        );
        assert!(boot["identity"]["unseated_rules"].is_object(), "{boot}");
        assert!(boot["session"]["handover"]["story"].is_string(), "{boot}");
        assert!(boot.get("left_out").is_none(), "{boot}");
    }

    /// **The answer to the resume-or-new offer carries what is new and leaves
    /// out what the offering call just shipped.** The essay, the snapshot, the
    /// carried rules, the map of the rules at home and the handover story are
    /// each absent, and one `left_out` block names each of them and the call
    /// that returns them. The run, its key, the role claim and the zone are
    /// still in it.
    ///
    /// **Paired**: the offering boot ships every one of those parts (the
    /// positive the absence depends on), and the call `left_out` names, run
    /// as named, ships them again.
    #[tokio::test]
    async fn the_answer_to_the_offer_leaves_out_what_the_offer_shipped() {
        let jojobot = with_sessions();
        a_bot_whose_boot_offers_a_run(&jojobot).await;
        rebuild_into(&jojobot, &jojobot.registry);

        let offering = boot(&jojobot, "gamma").await;
        assert_every_part_shipped(&offering);
        let run = offering["session"]["choices"][0]["run"]
            .as_str()
            .expect("one option")
            .to_string();

        let code = the_offer_code(&offering);
        let answer = answer_the_offer(&jojobot, &run, None, Some(&code)).await;
        // What the answer exists to deliver.
        assert_eq!(answer["session"]["resumed"], true, "{answer}");
        assert!(answer["session"]["sid"].is_string(), "{answer}");
        assert_eq!(answer["session"]["claim"]["status"], "taken", "{answer}");
        assert_eq!(answer["timezone"]["zone"], "America/New_York", "{answer}");

        // What it leaves out, each part by the name `left_out` gives it.
        assert!(answer["orientation"].is_null(), "{answer}");
        assert_eq!(answer["orientation_elided"], true, "{answer}");
        assert!(answer["snapshot"].is_null(), "{answer}");
        assert!(answer["identity"].get("rules").is_none(), "{answer}");
        assert!(
            answer["identity"].get("unseated_rules").is_none(),
            "{answer}"
        );
        assert!(answer["session"].get("handover").is_none(), "{answer}");
        let mut parts: Vec<&str> = answer["left_out"][0]["parts"]
            .as_array()
            .unwrap_or_else(|| panic!("an elision names its parts: {answer}"))
            .iter()
            .filter_map(|part| part.as_str())
            .collect();
        parts.sort_unstable();
        let mut expected = OFFER_ELIDES.to_vec();
        expected.sort_unstable();
        assert_eq!(parts, expected, "{answer}");
        // The rules at home still say they exist: the count is what a reader
        // needs to know there is more to read.
        assert_eq!(answer["identity"]["rules_elided"], true, "{answer}");

        // The call it names is a boot of this bot with no `resume`, and that
        // boot ships every part again.
        let call = &answer["left_out"][0]["returned_by"];
        assert_eq!(call["tool"], "start_here", "{answer}");
        assert_eq!(
            call["arguments"],
            serde_json::json!({"bot": "bot:gamma"}),
            "{answer}"
        );
        let again = boot(&jojobot, "gamma").await;
        assert_every_part_shipped(&again);

        // The point of it: the answer is smaller by at least the essay.
        let (offered, answered) = (offering.to_string().len(), answer.to_string().len());
        println!("offering boot {offered} bytes, answer to the offer {answered} bytes");
        assert!(
            answered + crate::orientation::essay::ORIENTATION_CORE.len() <= offered,
            "the answer ({answered}) is not smaller than the offer ({offered}) by the essay"
        );

        // Exactly these keys leave the identity, one is added, and the box stays.
        let keys = |of: &serde_json::Value| -> std::collections::BTreeSet<String> {
            let identity = of["identity"].as_object().expect("an identity");
            identity.keys().cloned().collect()
        };
        let gone: Vec<String> = keys(&offering)
            .difference(&keys(&answer))
            .cloned()
            .collect();
        assert_eq!(gone, ["rules", "rules_note", "unseated_rules"], "{answer}");
        let added: Vec<String> = keys(&answer)
            .difference(&keys(&offering))
            .cloned()
            .collect();
        assert_eq!(added, ["note"], "{answer}");
        assert_eq!(answer["identity"]["owned_mailbox"]["name"], "gamma");
        assert_eq!(
            answer["identity"]["owned_mailbox"],
            offering["identity"]["owned_mailbox"]
        );

        // The served offer entry also survives a later layer omission in the same account.
        use crate::answer::compose::{self, Answer, Budget, Tier};
        let boot_entry = answer["left_out"][0].clone();
        assert_eq!(
            answer["left_out"].as_array().map(Vec::len),
            Some(1),
            "{answer}"
        );
        assert!(answer.get("over_budget").is_none(), "{answer}");
        let optional = crate::answer::teaching_layer(
            "conditional_teaching",
            Tier::Low,
            "start_here",
            &"gamma".repeat(1000),
        );
        let mixed = compose::compose(
            &Answer::new(answer, vec![optional]),
            Budget {
                layers: 1024,
                ceiling: jojobot_domain::text::ANSWER_CEILING,
            },
            &std::collections::BTreeSet::new(),
        )
        .served;
        assert!(mixed.get("teaching").is_none(), "{mixed}");
        let omissions = mixed["left_out"].as_array().expect("one omission array");
        assert_eq!(
            omissions.len(),
            2,
            "the boot entry survives the layer omission: {mixed}"
        );
        assert_eq!(omissions[0], boot_entry, "{mixed}");
        assert_eq!(
            omissions[1],
            serde_json::json!({
                "layer": "conditional_teaching", "call": "start_here"
            }),
            "{mixed}"
        );
    }

    /// **`new` answers the same offer, so it leaves out the same parts**, and
    /// `brief` changes nothing about what is named: a caller that sent it is
    /// still told where the essay went.
    #[tokio::test]
    async fn answering_the_offer_with_new_leaves_out_the_same_parts() {
        let jojobot = with_sessions();
        a_bot_whose_boot_offers_a_run(&jojobot).await;
        let offering = boot(&jojobot, "gamma").await;
        assert_every_part_shipped(&offering);
        let code = the_offer_code(&offering);

        let answer = answer_the_offer(&jojobot, "new", Some(true), Some(&code)).await;
        assert!(answer["session"]["sid"].is_string(), "{answer}");
        assert!(answer["snapshot"].is_null(), "{answer}");
        assert!(answer["identity"].get("rules").is_none(), "{answer}");
        assert!(answer["session"].get("handover").is_none(), "{answer}");
        assert_eq!(
            answer["left_out"][0]["parts"].as_array().map(Vec::len),
            Some(OFFER_ELIDES.len()),
            "{answer}"
        );
    }

    /// **A wrap code is not an answer to the offer.** It reopens one wrapped
    /// run and has no offer behind it, so its answer ships the parts the offer
    /// answer leaves out. Paired with the offer answer above, which leaves them
    /// out on the same bot.
    #[tokio::test]
    async fn a_wrap_code_answer_still_ships_every_part() {
        let jojobot = with_sessions();
        make_bot(&jojobot, "gamma").await;
        capture_ok(
            &jojobot,
            with_args(capture_args("bot:gamma", "checks the board before starting"), json!({"fields": {"starred": "true"}})),
        )
        .await;
        let (_wrapped, code) = wrapped_with_a_code(&jojobot, 1, "t002").await;

        let opened = answer_the_offer(&jojobot, &code, None, None).await;
        assert_eq!(opened["session"]["resumed"], true, "{opened}");
        assert!(opened["orientation"].is_string(), "{opened}");
        assert!(opened["snapshot"]["entities"].is_object(), "{opened}");
        assert!(
            opened["identity"]["rules"]
                .as_array()
                .is_some_and(|rules| !rules.is_empty()),
            "{opened}"
        );
        assert!(opened.get("left_out").is_none(), "{opened}");
    }

    /// **An answer that sends no code is a full boot.** `resume` is an ordinary
    /// argument and a client that kept no offer can send it on its first call,
    /// so the answer cannot claim that an offering call shipped anything. Every
    /// part ships, `left_out` is absent, and the charter keeps its own note.
    ///
    /// **Paired** with the answer that sends the code, which leaves the same
    /// parts out on the same bot.
    #[tokio::test]
    async fn an_answer_with_no_code_is_the_full_boot() {
        let jojobot = with_sessions();
        a_bot_whose_boot_offers_a_run(&jojobot).await;
        rebuild_into(&jojobot, &jojobot.registry);
        let offering = boot(&jojobot, "gamma").await;
        let run = offering["session"]["choices"][0]["run"]
            .as_str()
            .expect("one option")
            .to_string();

        for answer in [run.as_str(), "new"] {
            let whole = answer_the_offer(&jojobot, answer, None, None).await;
            assert!(whole["session"]["sid"].is_string(), "{answer}: {whole}");
            assert_every_part_shipped(&whole);
            assert_eq!(whole["identity"]["charter_elided"], true, "{whole}");
        }

        // The code was never presented, so it is still good for its owner.
        let code = the_offer_code(&offering);
        let short = answer_the_offer(&jojobot, "new", None, Some(&code)).await;
        assert!(short["snapshot"].is_null(), "{short}");
        assert!(short.get("left_out").is_some(), "{short}");
    }

    /// **A call that is refused after the code is taken spends it.** The run
    /// name opens nothing, so the call is blocked, and the same code then
    /// gives the full boot.
    #[tokio::test]
    async fn a_refused_answer_spends_the_offer_code() {
        let jojobot = with_sessions();
        a_bot_whose_boot_offers_a_run(&jojobot).await;
        let code = the_offer_code(&boot(&jojobot, "gamma").await);

        let refused = answer_the_offer(&jojobot, "t999", None, Some(&code)).await;
        assert_eq!(refused["status"], "blocked", "{refused}");

        let after = answer_the_offer(&jojobot, "new", None, Some(&code)).await;
        assert!(after["orientation"].is_string(), "{after}");
        assert!(after.get("left_out").is_none(), "{after}");
    }

    /// **The answer to the offer keeps defrag's queue and the count to unstar.**
    #[tokio::test]
    async fn the_answer_to_the_offer_keeps_the_review_queue_and_unstar_to_fit() {
        let jojobot = with_sessions();
        make_bot(&jojobot, "defrag").await;
        ensure(&jojobot, "thread:alpha").await;
        for content in ["checks the board first", "reports at the end"] {
            capture_ok(
                &jojobot,
                with_args(
                    capture_args("bot:defrag", content),
                    json!({"fields": {"starred": "true"}}),
                ),
            )
            .await;
        }
        // A seat count under what is starred, written past the guard.
        jojobot
            .writes
            .capture(
                jojobot_domain::testing::build_new_fact(
                    EntityId("bot:defrag".into()),
                    "defrag has one seat",
                    jiff::civil::date(2026, 10, 7),
                )
                .with_sets(["rule_seats".to_string()].into_iter().collect())
                .with_fields(
                    [("rule_seats".to_string(), "1".to_string())]
                        .into_iter()
                        .collect(),
                ),
            )
            .await
            .expect("the seat count is written")
            .written()
            .expect("nothing blocks it");
        seed_run(
            &jojobot,
            "defrag",
            fixture_sid(line!()).as_str(),
            "reading the hand-off",
            jiff::Timestamp::now(),
        )
        .await;

        let offering = boot(&jojobot, "defrag").await;
        let code = the_offer_code(&offering);
        let answer = json_of(
            &jojobot
                .call(
                    "start_here",
                    json!({"bot": "defrag","resume": "new","offer_code": code}),
                )
                .await
                .expect("start_here ok"),
        );
        assert!(answer.get("left_out").is_some(), "{answer}");
        assert_eq!(answer["identity"]["unstar_to_fit"], 1, "{answer}");
        assert!(
            answer["identity"]["review_queue"]["count"]
                .as_u64()
                .is_some_and(|count| count > 0),
            "{answer}"
        );
    }

    /// **The rules the answer to the offer carries are fitted newest first**:
    /// past the ceiling the oldest loses its details and the newest keeps them.
    #[tokio::test]
    async fn the_rules_since_the_offer_are_fitted_newest_first() {
        let jojobot = with_sessions();
        a_bot_whose_boot_offers_a_run(&jojobot).await;
        let code = the_offer_code(&boot(&jojobot, "gamma").await);
        for n in 0..12 {
            capture_ok(
                &jojobot,
                with_args(
                    capture_args("bot:gamma", &format!("rule {n}")),
                    json!({"details": "x".repeat(3_000)}),
                ),
            )
            .await;
        }

        let answer = answer_the_offer(&jojobot, "new", None, Some(&code)).await;
        let rules = answer["identity"]["rules"]
            .as_array()
            .unwrap_or_else(|| panic!("the newer rules ride: {answer}"));
        assert_eq!(rules.len(), 12, "{answer}");
        assert_eq!(rules[0]["content"], "rule 0", "{answer}");
        assert_eq!(rules[0]["details_elided"], true, "{answer}");
        assert_eq!(rules[11]["content"], "rule 11", "{answer}");
        assert!(rules[11]["details"].is_string(), "{answer}");
    }

    /// **A code binds one bot and one answer.** A code another bot's offer gave
    /// is not this bot's, a code already spent is gone, and each answer is the
    /// full boot. **Paired**: the owner's code, untouched by the other bot's
    /// try, still gives the short answer, and a second use of it does not.
    #[tokio::test]
    async fn a_code_of_another_bot_or_one_already_used_gives_the_full_boot() {
        let jojobot = with_sessions();
        a_bot_whose_boot_offers_a_run(&jojobot).await;
        make_bot(&jojobot, "delta").await;
        let code = the_offer_code(&boot(&jojobot, "gamma").await);

        let other = answer_the_offer_of(&jojobot, "delta", "new", None, Some(&code)).await;
        assert!(other["session"]["sid"].is_string(), "{other}");
        assert!(other["orientation"].is_string(), "{other}");
        assert!(other["snapshot"]["entities"].is_object(), "{other}");
        assert!(other.get("left_out").is_none(), "{other}");

        let owner = answer_the_offer(&jojobot, "new", None, Some(&code)).await;
        assert!(owner["snapshot"].is_null(), "{owner}");
        assert!(owner.get("left_out").is_some(), "{owner}");

        let reused = answer_the_offer(&jojobot, "new", None, Some(&code)).await;
        assert!(reused["orientation"].is_string(), "{reused}");
        assert!(reused["snapshot"]["entities"].is_object(), "{reused}");
        assert!(reused.get("left_out").is_none(), "{reused}");
    }

    /// **A run that reports a compaction is owed the whole orientation, whatever
    /// else the call sends**, a `resume` and a live code included. **Paired**:
    /// the same code on a call that reports no compaction gives the short
    /// answer, so the whole boot comes from the report and not from the code.
    #[tokio::test]
    async fn a_compaction_report_gets_the_full_boot_even_with_resume_and_a_live_code() {
        let jojobot = with_sessions();
        a_bot_whose_boot_offers_a_run(&jojobot).await;
        let code = the_offer_code(&boot(&jojobot, "gamma").await);
        let live = answer_the_offer(&jojobot, "new", None, None).await;
        let sid = live["session"]["sid"].as_str().expect("a key").to_string();

        let compacted = json_of(
            &jojobot
                .call("start_here", json!({"compacted": true,"bot": "gamma","brief": true,"resume": "new","sid": sid,"offer_code": code.clone()}))
                .await
                .expect("start_here ok"),
        );
        assert!(compacted["orientation"].is_string(), "{compacted}");
        assert!(compacted["snapshot"]["entities"].is_object(), "{compacted}");
        assert!(compacted.get("left_out").is_none(), "{compacted}");

        let short = answer_the_offer(&jojobot, "new", None, Some(&code)).await;
        assert!(short["snapshot"].is_null(), "{short}");
    }

    /// **A compaction report keeps the run it reports**, a `resume` beside it
    /// included: the same run, the same key, and no new run started. **Paired**:
    /// the same `resume: new` with no report starts another run.
    #[tokio::test]
    async fn a_compaction_report_keeps_its_run_even_with_resume_new() {
        let jojobot = with_sessions();
        a_bot_whose_boot_offers_a_run(&jojobot).await;
        let live = answer_the_offer(&jojobot, "new", None, None).await;
        let sid = live["session"]["sid"].as_str().expect("a key").to_string();
        let run = live["session"]["run"].as_str().expect("a run").to_string();

        let compacted = json_of(
            &jojobot
                .call("start_here", json!({"compacted": true,"bot": "gamma","resume": "new","sid": sid.clone()}))
                .await
                .expect("start_here ok"),
        );
        assert_eq!(compacted["session"]["sid"], sid, "{compacted}");
        assert_eq!(compacted["session"]["run"], run, "{compacted}");

        let another = answer_the_offer(&jojobot, "new", None, None).await;
        assert_ne!(another["session"]["run"], run, "{another}");
    }

    /// **A run that reports a compaction always gets its charter back**, a
    /// `resume` beside the report included: the charter is the first thing a run
    /// that lost its context needs. **Paired**: the same `resume` with no report
    /// leaves the charter out and says so.
    #[tokio::test]
    async fn a_compaction_report_carries_the_charter_even_with_resume() {
        let jojobot = with_sessions();
        a_bot_whose_boot_offers_a_run(&jojobot).await;
        jojobot
            .call("set_charter", json!({"bot": "gamma","prose": "Holds the plan.","sid": crate::harness::TEST_SID}))
            .await
            .expect("set_charter ok");
        let bare = answer_the_offer(&jojobot, "new", None, None).await;
        assert!(bare["identity"]["charter"].is_null(), "{bare}");
        assert_eq!(bare["identity"]["charter_elided"], true, "{bare}");
        let sid = bare["session"]["sid"].as_str().expect("a key").to_string();

        let compacted = json_of(
            &jojobot
                .call("start_here", json!({"compacted": true,"bot": "gamma","resume": "new","sid": sid}))
                .await
                .expect("start_here ok"),
        );
        assert_eq!(
            compacted["identity"]["charter"], "Holds the plan.",
            "{compacted}"
        );
        assert_eq!(
            compacted["identity"]["charter_elided"], false,
            "{compacted}"
        );
        assert!(compacted["identity"].get("note").is_none(), "{compacted}");
    }

    /// Rename a bot. A near-miss against a name another bot still wears is
    /// blocked with a token, and the rename is sent again with it.
    async fn rename_bot(jojobot: &Jojobot, from: &str, to: &str) {
        let mut override_token = None;
        for _ in 0..2 {
            let answer = json_of(
                &jojobot
                    .call("rename_entity", json!({"handle": from,"to": to,"override_token": override_token.take(),"sid": crate::harness::TEST_SID}))
                    .await
                    .expect("rename ok"),
            );
            // The token rides the refusal's own instruction, quoted.
            let token = answer["how_to_proceed"]
                .as_str()
                .and_then(|way| way.split("override_token: \"").nth(1))
                .and_then(|rest| rest.split('"').next());
            match token {
                Some(token) if answer["status"] == "blocked" => {
                    override_token = Some(token.to_string())
                }
                _ => {
                    assert_eq!(answer["id"], to, "{answer}");
                    return;
                }
            }
        }
        panic!("the rename of {from} to {to} was blocked twice");
    }

    /// **An offer belongs to the bot it was made for, not to the handle that bot
    /// wore.** The code follows its bot through a rename, so the bot that now
    /// wears the old handle cannot spend it. **Paired**: the bot that was
    /// renamed spends the same code under its new handle and gets the short
    /// answer.
    #[tokio::test]
    async fn an_offer_follows_its_bot_through_a_rename_and_not_the_handle() {
        let jojobot = with_sessions();
        a_bot_whose_boot_offers_a_run(&jojobot).await;
        make_bot(&jojobot, "delta").await;
        let code = the_offer_code(&boot(&jojobot, "gamma").await);

        rename_bot(&jojobot, "bot:gamma", "bot:sigma").await;
        rename_bot(&jojobot, "bot:delta", "bot:gamma").await;

        let former_delta = answer_the_offer_of(&jojobot, "gamma", "new", None, Some(&code)).await;
        assert!(former_delta["orientation"].is_string(), "{former_delta}");
        assert!(
            former_delta["snapshot"]["entities"].is_object(),
            "{former_delta}"
        );
        assert!(former_delta.get("left_out").is_none(), "{former_delta}");

        let renamed = answer_the_offer_of(&jojobot, "sigma", "new", None, Some(&code)).await;
        assert!(renamed["snapshot"].is_null(), "{renamed}");
        assert!(renamed.get("left_out").is_some(), "{renamed}");
    }

    /// **A rule written after the offer rides the short answer**, because the
    /// offering call could not have shipped it. **Paired**: a rule written before
    /// the offer does not ride, and the answer says that rules were left out.
    #[tokio::test]
    async fn a_rule_written_after_the_offer_rides_the_answer() {
        let jojobot = with_sessions();
        a_bot_whose_boot_offers_a_run(&jojobot).await;
        let code = the_offer_code(&boot(&jojobot, "gamma").await);
        capture_ok(
            &jojobot,
            capture_args("bot:gamma", "asks the operator before it deletes a branch"),
        )
        .await;

        let answer = answer_the_offer(&jojobot, "new", None, Some(&code)).await;
        let rules: Vec<&str> = answer["identity"]["rules"]
            .as_array()
            .unwrap_or_else(|| panic!("the newer rule rides: {answer}"))
            .iter()
            .filter_map(|rule| rule["content"].as_str())
            .collect();
        assert_eq!(
            rules,
            ["asks the operator before it deletes a branch"],
            "{answer}"
        );
        assert_eq!(answer["identity"]["rules_elided"], true, "{answer}");
        assert!(answer["snapshot"].is_null(), "{answer}");
    }

    /// **A rule written while the offering boot is still running rides the
    /// short answer**, because neither answer shipped it. The boot reads its
    /// rules, then waits at the bot's gate; a rule lands there, and the gate
    /// opens. **Paired**: a rule the offering boot did read does not ride, so the
    /// cutoff is not moved past everything.
    #[tokio::test]
    async fn a_rule_written_while_the_offering_boot_waits_rides_the_answer() {
        let jojobot = with_sessions();
        a_bot_whose_boot_offers_a_run(&jojobot).await;

        let gate = jojobot.registry.gate("bot:gamma");
        let held = gate.lock().await;
        let offering = tokio::spawn({
            let jojobot = jojobot.clone();
            async move { boot(&jojobot, "gamma").await }
        });
        for _ in 0..200 {
            tokio::task::yield_now().await;
        }
        assert!(
            !offering.is_finished(),
            "the boot has read its rules and waits at the gate"
        );
        capture_ok(
            &jojobot,
            capture_args("bot:gamma", "writes the handover before the standup"),
        )
        .await;
        drop(held);
        let offer = offering.await.expect("the boot ran");
        let shipped: Vec<&str> = offer["identity"]["rules"]
            .as_array()
            .unwrap_or_else(|| panic!("the offer carries rules: {offer}"))
            .iter()
            .filter_map(|rule| rule["content"].as_str())
            .collect();
        assert!(
            !shipped.iter().any(|rule| rule.contains("standup")),
            "the offer read its rules before this one was written: {offer}"
        );

        let code = the_offer_code(&offer);
        let answer = answer_the_offer(&jojobot, "new", None, Some(&code)).await;
        let rules: Vec<&str> = answer["identity"]["rules"]
            .as_array()
            .unwrap_or_else(|| panic!("the newer rule rides: {answer}"))
            .iter()
            .filter_map(|rule| rule["content"].as_str())
            .collect();
        assert_eq!(
            rules,
            ["writes the handover before the standup"],
            "{answer}"
        );
    }

    /// **A rule rewritten after the offer rides the short answer as well**: the
    /// offering call shipped its earlier words.
    #[tokio::test]
    async fn a_rule_rewritten_after_the_offer_rides_the_answer() {
        let jojobot = with_sessions();
        a_bot_whose_boot_offers_a_run(&jojobot).await;
        let offering = boot(&jojobot, "gamma").await;
        let address = offering["identity"]["rules"][0]["address"]
            .as_str()
            .expect("a carried rule")
            .to_string();
        let code = the_offer_code(&offering);
        let rewritten = jojobot
            .call("update_fact", with_args(update_args(&address), json!({"content": "checks the board twice before starting"})))
            .await
            .expect("update_fact ok");
        assert_ne!(json_of(&rewritten)["status"], "blocked");

        let answer = answer_the_offer(&jojobot, "new", None, Some(&code)).await;
        let rules: Vec<&str> = answer["identity"]["rules"]
            .as_array()
            .unwrap_or_else(|| panic!("the rewritten rule rides: {answer}"))
            .iter()
            .filter_map(|rule| rule["content"].as_str())
            .collect();
        assert_eq!(
            rules,
            ["checks the board twice before starting"],
            "{answer}"
        );
    }

    /// **The block naming what the answer left out is counted in the ceiling.**
    /// It ships whatever the ranking decides, so it belongs to what cannot be
    /// cut. A newer rule is padded until the answer, less the notice about the
    /// ceiling, is over the ceiling by less than that block: the floor without
    /// the block fits and the floor with it does not. The answer must then say
    /// it is over.
    ///
    /// **Paired**: the same bot's answer with a short rule fits, says nothing
    /// about the ceiling, and sizes the padding.
    #[tokio::test]
    async fn the_left_out_block_of_the_answer_to_the_offer_counts_toward_the_ceiling() {
        let jojobot = with_sessions();
        a_bot_whose_boot_offers_a_run(&jojobot).await;
        let budget = jojobot_domain::text::BOOT_ANSWER.budget;

        let code = the_offer_code(&boot(&jojobot, "gamma").await);
        for _ in 0..2 {
            capture_ok(&jojobot, capture_args("bot:gamma", "w")).await;
        }
        let fitting = answer_the_offer(&jojobot, "new", None, Some(&code)).await;
        let base = fitting.to_string().chars().count();
        assert!(base < budget, "{base}");
        assert!(fitting.get("over_the_ceiling").is_none(), "{fitting}");

        // Over the ceiling by half the block, so the block alone decides it. A
        // long rule serializes with more than its words, so the padding is
        // corrected by what the last round overshot until it lands in the
        // window.
        let block = crate::answer::under_key("left_out", &fitting["left_out"]);
        let target = budget + block / 2;
        let mut padding = target - base;
        let mut landed = None;
        for _ in 0..4 {
            let code = the_offer_code(&boot(&jojobot, "gamma").await);
            // Two rules, since one record can carry only so much.
            for share in [padding / 2, padding - padding / 2] {
                capture_ok(
                    &jojobot,
                    capture_args("bot:gamma", &format!("w{}", "w".repeat(share))),
                )
                .await;
            }
            let answer = answer_the_offer(&jojobot, "new", None, Some(&code)).await;
            let mut without_notice = answer.clone();
            without_notice
                .as_object_mut()
                .expect("an object")
                .remove("over_the_ceiling");
            let shipped = without_notice.to_string().chars().count();
            if shipped > budget && shipped - block <= budget {
                landed = Some((answer, shipped));
                break;
            }
            padding = (padding + target).saturating_sub(shipped);
        }
        let (answer, shipped) = landed.expect("the padding reached the window");
        assert!(
            answer.get("over_the_ceiling").is_some(),
            "an answer over the ceiling says so: {shipped} characters"
        );
    }

    /// **The session block is one core layer under `session`**: a fresh boot
    /// carries its new key and public run name.
    #[tokio::test]
    async fn the_session_block_has_a_core_layer_with_a_fresh_run() {
        use crate::answer::compose::Kind;
        let jojobot = with_sessions();
        make_bot(&jojobot, "gamma").await;
        let bot = EntityId("bot:gamma".into());
        let at = jojobot.clock().now();
        let layers = jojobot
            .attach_layers(&bot, None, Answering::Nothing, None, None, at)
            .await
            .expect("a boot of a bot with no run");
        assert_eq!(layers.len(), 1, "{layers:?}");
        assert_eq!((layers[0].name, layers[0].kind), ("session", Kind::Core));
        assert_eq!(layers[0].body["available"], true);
        assert_eq!(layers[0].body["resumed"], false);
        let key = layers[0].body["sid"].as_str().expect("new session key");
        let run = layers[0].body["run"].as_str().expect("public run name");
        let held = jojobot.registry.lookup_key(key).expect("a registered run");
        assert_eq!(held.name.as_str(), run);

        let refused = jojobot
            .attach_layers(
                &bot,
                Some("wc-0123456789"),
                Answering::WrapCode,
                None,
                None,
                at,
            )
            .await;
        let refusal = refused.expect_err("a wrap code no window stands behind is refused");
        let said = crate::harness::json_of(&refusal);
        assert_eq!(said["status"], "blocked", "{said}");
    }

    /// **A board that cannot be read answers as an outage, never as a boot.** A boot
    /// that cannot read the runs of the bot cannot say whether one is running, so it
    /// hands out no handle and says the session world is not reachable.
    #[tokio::test]
    async fn a_board_that_cannot_be_read_answers_as_an_outage_and_hands_out_no_handle() {
        let mut served = crate::harness::Served::bare();
        served.sessions = jojobot_domain::log::testing::unlent_sessions();
        let jojobot = connection(served);
        make_bot(&jojobot, "gamma").await;

        let bot = EntityId("bot:gamma".into());
        let at = jojobot.clock().now();
        let layers = jojobot
            .attach_layers(&bot, None, Answering::Nothing, None, None, at)
            .await
            .expect("an outage is an answer");
        assert_eq!(layers[0].body["available"], false, "{:?}", layers[0].body);
        assert!(
            layers[0].body.get("sid").is_none_or(|sid| sid.is_null()),
            "no handle is minted: {:?}",
            layers[0].body
        );
        // The note is the boot's own, not the wrap's: a boot that cannot read its board says
        // it cannot say whether a run is running.
        let note = layers[0].body["note"].as_str().unwrap_or_default();
        assert!(!note.is_empty(), "{:?}", layers[0].body);
        assert_ne!(note, boot_block::WRAP_BOARD_UNREACHABLE, "{:?}", layers[0].body);
    }

    /// The server as a restart leaves it: the same world, a registry rebuilt from the log.
    fn restarted_over(jojobot: &Jojobot, served: &crate::harness::Served) -> Jojobot {
        let registry = Arc::new(sid::SessionRegistry::new());
        rebuild_into(jojobot, &registry);
        connection_sharing(served.clone(), registry)
    }

    /// Wrap the run `key` holds and hand back its wrap code.
    async fn wrapped_for_its_code(jojobot: &Jojobot, key: &str) -> String {
        let wrapped = json_of(
            &jojobot
                .call("wrap_session", json!({"story": "done with the dispatch","sid": key}))
                .await
                .expect("wrap answers"),
        );
        wrapped["wrap_code"]
            .as_str()
            .unwrap_or_else(|| panic!("a wrap hands back a code: {wrapped}"))
            .to_string()
    }

    /// Wrap the run of `gamma` that `key` holds and reopen it: its name and its new key.
    async fn wrapped_and_reopened(jojobot: &Jojobot, key: &str) -> (String, String) {
        let name = run_name(jojobot, key);
        let code = wrapped_for_its_code(jojobot, key).await;
        let reopened = boot_answering(jojobot, "gamma", &code).await;
        let key = sid_of(&reopened).unwrap_or_else(|| panic!("the code hands back a key: {reopened}"));
        (name, key)
    }

    async fn report_from(jojobot: &Jojobot, key: &str) -> serde_json::Value {
        json_of(
            &jojobot
                .call("start_here", json!({"compacted": true,"bot": "gamma","claim": "dev-dispatch","sid": key}))
                .await
                .expect("the report answers"),
        )
    }

    fn compaction_marks(jojobot: &Jojobot, name: &str) -> usize {
        run_named(jojobot, name)
            .entries
            .iter()
            .filter(|entry| entry.beat.as_deref() == Some("compaction"))
            .count()
    }

    /// **A report from a reopened run marks that run and then starts another**: the reopened
    /// run reads `wrapped`, so it is not answered as itself, its claim goes to the new run and
    /// the new run ends the window. The same after a restart.
    #[tokio::test]
    async fn a_report_from_a_reopened_run_marks_it_and_starts_another() {
        for restart in [false, true] {
            let (jojobot, served) = with_sessions_port_and_memory();
            make_bot(&jojobot, "gamma").await;
            let first = booted(&jojobot, "gamma").await;
            journal_entry(&jojobot, &first, "started").await;
            let (name, key) = wrapped_and_reopened(&jojobot, &first).await;
            let jojobot = if restart {
                restarted_over(&jojobot, &served)
            } else {
                jojobot
            };

            let answer = report_from(&jojobot, &key).await;
            assert_eq!(answer["carried_session"], "wrapped", "{answer}");
            let new_key = sid_of(&answer).unwrap_or_else(|| panic!("a new key: {answer}"));
            assert_ne!(new_key, key, "{answer}");
            assert_ne!(answer["session"]["run"], name.as_str(), "{answer}");
            assert_ne!(answer["session"]["resumed"], true, "{answer}");
            assert_eq!(answer["session"]["claim"]["status"], "taken", "{answer}");
            assert_eq!(compaction_marks(&jojobot, &name), 1);
            assert_eq!(run_named(&jojobot, &name).state, SessionState::Wrapped);

            let again = restarted_over(&jojobot, &served);
            for server in [&jojobot, &again] {
                let refused = json_of(
                    &server
                        .call("journal", json!({"entry": "one more","sid": key.clone()}))
                        .await
                        .expect("journal answers"),
                );
                assert_eq!(refused["status"], "blocked", "restart {restart}: {refused}");
            }
            journal_entry(&again, &new_key, "the new run writes").await;
        }
    }

    /// **With an older run still live the same report is offered it**: the reopened run is
    /// marked, no key and no claim are handed out, and its window stays open. The same after a
    /// restart.
    #[tokio::test]
    async fn a_report_from_a_reopened_run_is_offered_an_older_live_run() {
        for restart in [false, true] {
            let (jojobot, served) = with_sessions_port_and_memory();
            make_bot(&jojobot, "gamma").await;
            let older = booted(&jojobot, "gamma").await;
            journal_entry(&jojobot, &older, "left open").await;
            let older_name = run_name(&jojobot, &older);
            let newer = sid_of(&boot_answering(&jojobot, "gamma", "new").await).expect("a key");
            journal_entry(&jojobot, &newer, "the run that wraps").await;
            let (name, key) = wrapped_and_reopened(&jojobot, &newer).await;
            let jojobot = if restart {
                restarted_over(&jojobot, &served)
            } else {
                jojobot
            };

            let answer = report_from(&jojobot, &key).await;
            assert_eq!(answer["carried_session"], "wrapped", "{answer}");
            assert!(sid_of(&answer).is_none(), "{answer}");
            assert!(answer["session"]["claim"].is_null(), "{answer}");
            assert!(
                answer["session"]["choices"]
                    .as_array()
                    .is_some_and(|choices| choices.iter().any(|c| c["run"] == older_name.as_str())),
                "{answer}"
            );
            assert_eq!(compaction_marks(&jojobot, &name), 1);
            assert_eq!(compaction_marks(&jojobot, &older_name), 0);
            journal_entry(&jojobot, &key, "the window is still open").await;
            journal_entry(&restarted_over(&jojobot, &served), &key, "and after a restart").await;
        }
    }

    /// **A boot answering `new` ends the window at once**, before that run writes anything.
    #[tokio::test]
    async fn a_run_started_with_new_ends_an_offered_window_before_it_writes() {
        let jojobot = with_sessions();
        make_bot(&jojobot, "gamma").await;
        let older = booted(&jojobot, "gamma").await;
        journal_entry(&jojobot, &older, "left open").await;
        let newer = sid_of(&boot_answering(&jojobot, "gamma", "new").await).expect("a key");
        journal_entry(&jojobot, &newer, "the run that wraps").await;
        let code = wrapped_for_its_code(&jojobot, &newer).await;

        boot_answering(&jojobot, "gamma", "new").await;

        let refused = boot_answering(&jojobot, "gamma", &code).await;
        assert_eq!(refused["status"], "blocked", "{refused}");
    }

    /// **Only the refusal of a retired key lists what is in flight**: a finished agent and a
    /// live key of a wrapped run whose window ended carry no mark for the list.
    #[tokio::test]
    async fn a_finished_agent_and_a_live_key_of_a_wrapped_run_list_nothing() {
        let jojobot = with_sessions();
        make_bot(&jojobot, "gamma").await;
        let hosted = json_of(
            &jojobot
                .call("start_here", json!({"bot": "gamma","resume": "new","agent": "gamma-agent"}))
                .await
                .expect("start_here ok"),
        );
        let first = sid_of(&hosted).expect("a key");
        journal_entry(&jojobot, &first, "started").await;
        let (name, reopened) = wrapped_and_reopened(&jojobot, &first).await;
        let run = run_named(&jojobot, &name).run;
        jojobot.end_windows(&[run]).await;

        for (args, key, listed) in [
            (json!({"bot": "gamma","sid": reopened.clone()}), &reopened, false),
            (json!({"bot": "gamma","resume": "new","agent": "gamma-agent"}), &first, false),
            (json!({"bot": "gamma","sid": first.clone()}), &first, true),
        ] {
            let mut answer = jojobot
                .call("start_here", args)
                .await
                .expect("start_here ok");
            assert_eq!(json_of(&answer)["status"], "blocked", "{}", json_of(&answer));
            assert_eq!(
                jojobot
                    .in_flight_candidate(&mut answer, Some(key))
                    .await
                    .is_some(),
                listed,
                "{}",
                json_of(&answer)
            );
        }
    }

    /// **A `resume` beside a report changes no run, by name or by key**, and a wrap code there
    /// still blocks the role.
    #[tokio::test]
    async fn a_resume_beside_a_report_changes_no_run_and_a_wrap_code_blocks_the_role() {
        let jojobot = with_sessions();
        make_bot(&jojobot, "gamma").await;
        let sid = booted(&jojobot, "gamma").await;
        journal_entry(&jojobot, &sid, "working").await;
        let name = run_name(&jojobot, &sid);

        let by_name = json_of(
            &jojobot
                .call("start_here", json!({"compacted": true,"bot": "gamma","resume": "new"}))
                .await
                .expect("start_here ok"),
        );
        assert_eq!(by_name["session"]["run"], name.as_str(), "{by_name}");
        assert!(sid_of(&by_name).is_none(), "{by_name}");

        let code = jojobot_domain::session::mint_wrap_code();
        let coded = json_of(
            &jojobot
                .call("start_here", json!({"compacted": true,"bot": "gamma","claim": "dev-dispatch","sid": sid.clone(),"resume": code}))
                .await
                .expect("start_here ok"),
        );
        assert_eq!(coded["session"]["sid"], sid.as_str(), "{coded}");
        assert!(coded["session"]["claim"].is_null(), "{coded}");

        let plain = report_from(&jojobot, &sid).await;
        assert_eq!(plain["session"]["claim"]["status"], "taken", "{plain}");
    }

    /// **A run whose record cannot be read counts as live for a report by name**: the stopped
    /// run is left out while its record reads, and makes two when it does not.
    #[tokio::test]
    async fn a_run_that_cannot_be_read_counts_as_live_for_a_report_by_name() {
        let (jojobot, served) = with_sessions_port_and_memory();
        let (jojobot, faults) = SessionFaults::over(&served, jojobot);
        make_bot(&jojobot, "gamma").await;
        let stopped = booted(&jojobot, "gamma").await;
        journal_entry(&jojobot, &stopped, "stops here").await;
        let stopped_name = run_name(&jojobot, &stopped);
        let live = sid_of(&boot_answering(&jojobot, "gamma", "new").await).expect("a key");
        journal_entry(&jojobot, &live, "working").await;
        let live_name = run_name(&jojobot, &live);
        let run = run_named(&jojobot, &stopped_name).run;
        close_seeded(&jojobot, &run, SessionState::Abandoned, jiff::Timestamp::now()).await;
        let report = json!({"compacted": true,"bot": "gamma"});

        let answered = json_of(
            &jojobot
                .call("start_here", report.clone())
                .await
                .expect("start_here ok"),
        );
        assert_eq!(answered["session"]["run"], live_name.as_str(), "{answered}");

        faults.read_down(true);
        let refused = json_of(
            &jojobot
                .call("start_here", report)
                .await
                .expect("start_here ok"),
        );
        assert_eq!(refused["status"], "blocked", "{refused}");
        let said = refused["how_to_proceed"].as_str().unwrap_or_default();
        assert!(
            said.contains(&stopped_name) && said.contains(&live_name),
            "{refused}"
        );
    }

    /// **One damaged bot request stops every named start**, after what comes before the request
    /// read has taken effect: the offer code is spent and a compaction report has marked its
    /// run. No run starts and no box is repaired. An anonymous start and a wrap code still
    /// answer. The same after a restart.
    #[tokio::test]
    async fn one_damaged_request_stops_every_named_start() {
        use jojobot_domain::usage::Counter as _;

        let (mut jojobot, served) = handler_staged();
        writing_as(&jojobot);
        make_bot(&jojobot, "gamma").await;
        make_bot(&jojobot, "delta").await;
        seed_bot_in(&served, "epsilon").await;
        let live = booted(&jojobot, "gamma").await;
        journal_entry(&jojobot, &live, "working").await;
        let name = run_name(&jojobot, &live);
        let wrapping = booted(&jojobot, "delta").await;
        journal_entry(&jojobot, &wrapping, "working").await;
        let code = wrapped_for_its_code(&jojobot, &wrapping).await;
        let sent = the_offer_code(&boot(&jojobot, "gamma").await);
        let unsent = the_offer_code(&boot(&jojobot, "gamma").await);
        ensure(&jojobot, "bot-request:theta").await;
        let held = HeldUntilSettled::over(&mut jojobot);
        served.damage_the_merge_chain_of("bot-request:theta");

        let gamma = EntityId("bot:gamma".into());
        let epsilon = EntityId("bot:epsilon".into());
        let runs = runs_of(&jojobot, "gamma").len();
        let minted = jojobot.registry.held_runs_of(&gamma).len();
        for args in [
            json!({"bot": "gamma","resume": "new","offer_code": sent.clone()}),
            json!({"bot": "epsilon"}),
        ] {
            let error = jojobot
                .call("start_here", args)
                .await
                .expect_err("a named start stops");
            assert!(error.message.contains("bot-request:theta"), "{error:?}");
        }
        assert_eq!(runs_of(&jojobot, "gamma").len(), runs);
        assert_eq!(jojobot.registry.held_runs_of(&gamma).len(), minted);
        assert!(runs_of(&jojobot, "epsilon").is_empty());
        assert!(
            jojobot
                .mailboxes
                .list_mailboxes()
                .await
                .expect("the boxes list")
                .iter()
                .all(|mailbox| mailbox.owner != epsilon)
        );
        assert!(jojobot.registry.take_offer(&sent, &gamma).is_none());
        assert!(jojobot.registry.take_offer(&unsent, &gamma).is_some());

        let today = jojobot.clock().today_in(&jiff::tz::TimeZone::UTC);
        held.add_served(&name, 100_000, jojobot_domain::usage::CountDay::Known(today));
        let error = jojobot
            .call("start_here", json!({"compacted": true,"sid": live.clone()}))
            .await
            .expect_err("a report stops too");
        assert!(error.message.contains("bot-request:theta"), "{error:?}");
        assert_eq!(compaction_marks(&jojobot, &name), 1);
        held.settle().await;
        assert!(run_named(&jojobot, &name).served_chars < 100_000);

        jojobot
            .call("start_here", json!({}))
            .await
            .expect("an anonymous start answers");
        let reopened = boot_answering(&jojobot, "delta", &code).await;
        assert_eq!(reopened["session"]["resumed"], true, "{reopened}");

        let error = restarted_over(&jojobot, &served)
            .call("start_here", json!({"bot": "gamma"}))
            .await
            .expect_err("the damage outlives a restart");
        assert!(error.message.contains("bot-request:theta"), "{error:?}");
    }
}
