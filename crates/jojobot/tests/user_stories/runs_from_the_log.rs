//! "What does jojobot say about a run, and does a restart change it?"
//!
//! **A restarted server has only the sessions State, and nothing an earlier
//! process remembered.** Each case below asks its questions of the running server
//! and of a restarted one, so the two answers are compared by what a caller reads.
//! A story's restart serves the same State again: it does not replay a log.

use serde_json::{Value, json};

use super::chain_of_trust::{an_instance_with_an_operator, ask_and_read};
use super::chart::reporting_to;
use super::dsl::{Session, Story};

/// The one run record a read of `run` answers with.
async fn run_record(reader: &Session, run: &str, history: Option<&str>) -> Value {
    let mut args = json!({"subject": format!("session:{run}"), "prose": true});
    if let Some(key) = history {
        args["history"] = key.into();
    }
    let read = reader.call("recall", args).await.json();
    read["objects"][0].clone()
}

/// What a ping says of a key.
async fn standing(probe: &Session, key: &str) -> Value {
    probe.call("ping", json!({"sid": key})).await.json()["carried_session"].clone()
}

/// **A run that booted and never wrote is a run for a compaction report and not
/// for a resume or a listing.** `lone` has one such run, and `pair` has it beside
/// a run that wrote.
async fn asks_about_unwritten_runs(
    story: &Story,
    lone: (&str, &Session),
    pair: (&str, &Session, &Session),
) {
    let (lone_bot, only) = lone;
    let (pair_bot, written, unwritten) = pair;

    let listed = written
        .call("recall", json!({"kind": "session"}))
        .await
        .json();
    let ids: Vec<&str> = listed["objects"]
        .as_array()
        .expect("the runs come back as a list")
        .iter()
        .filter_map(|run| run["id"].as_str())
        .collect();
    assert_eq!(ids, [format!("session:{}", written.run())], "{listed}");

    let by_name = story
        .refused_at_the_door(
            "start_here",
            json!({"bot": pair_bot, "brief": true, "resume": unwritten.run()}),
        )
        .await;
    by_name.says(unwritten.run());
    assert_eq!(by_name.json()["wrote"], false, "{}", by_name.raw());

    story
        .refused_at_the_door("start_here", json!({"compacted": true, "bot": pair_bot}))
        .await
        .says(written.run())
        .says(unwritten.run());

    let (reported, handed) = story
        .call("start_here", json!({"compacted": true, "bot": lone_bot}))
        .await;
    assert!(handed.is_none(), "{}", reported.raw());
    assert_eq!(
        reported.json()["session"]["run"],
        only.run(),
        "{}",
        reported.raw()
    );
}

#[tokio::test]
async fn a_run_that_never_wrote_answers_the_same_after_a_restart() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    for (bot, name) in [
        ("bot:gamma", "Gamma"),
        ("bot:delta", "Delta"),
        ("bot:bart", "Bart"),
        ("bot:marge", "Marge"),
    ] {
        s.add(bot, name).await;
    }
    let gamma_alone = story.as_bot("bot:gamma").await;
    let delta_written = story.as_bot("bot:delta").await;
    delta_written.journal("working").await;
    let delta_unwritten = story.as_bot("bot:delta").await;
    let bart_alone = story.as_bot("bot:bart").await;
    let marge_written = story.as_bot("bot:marge").await;
    marge_written.journal("working").await;
    let marge_unwritten = story.as_bot("bot:marge").await;

    asks_about_unwritten_runs(
        &story,
        ("gamma", &gamma_alone),
        ("delta", &delta_written, &delta_unwritten),
    )
    .await;

    // The second pair of bots is asked only after the restart, because a
    // compaction report writes the run's first record.
    let again = story.restarted().await;
    let marge_written = again.session_carried_from(&marge_written).await;
    asks_about_unwritten_runs(
        &again,
        ("bart", &bart_alone),
        ("marge", &marge_written, &marge_unwritten),
    )
    .await;
}

/// **Every key a run was moved off is told why while the server runs**, and a
/// wrap ends every one of them as wrapped. A restart keeps the newest of them.
#[tokio::test]
async fn a_run_taken_over_twice_tells_both_earlier_keys_why() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:gamma", "Gamma").await;
    let first = story.as_bot("bot:gamma").await;
    first.journal("working").await;
    let second = story.session_resuming("bot:gamma", &first).await;
    let third = story.session_resuming("bot:gamma", &second).await;
    let probe = story.as_bot("bot:otto").await;

    let mut moments = Vec::new();
    for old in [&first, &second] {
        let refused = probe
            .refused("recall", json!({"subject": "bot:gamma", "sid": old.sid()}))
            .await;
        refused.says(first.run()).never_says(old.sid());
        assert!(refused.json()["in_flight"].is_object(), "{}", refused.raw());
        let moment = refused
            .raw()
            .split(|c: char| !(c.is_ascii_digit() || "-:.TZ".contains(c)))
            .find_map(|word| word.trim_end_matches('.').parse::<jiff::Timestamp>().ok())
            .unwrap_or_else(|| panic!("the refusal says when: {}", refused.raw()));
        moments.push(moment);
        assert_eq!(standing(&probe, old.sid()).await, "gone");
    }
    assert!(
        moments[0] < moments[1],
        "each key has its own moment: {moments:?}"
    );
    assert_eq!(standing(&probe, third.sid()).await, "held");

    third.call("wrap_session", json!({"story": "done"})).await;
    for key in [&first, &second, &third] {
        assert_eq!(standing(&probe, key.sid()).await, "wrapped");
    }

    let again = story.restarted().await;
    let probe = again.as_bot("bot:otto").await;
    assert_eq!(standing(&probe, third.sid()).await, "wrapped");
    for forgotten in [&first, &second] {
        assert_eq!(standing(&probe, forgotten.sid()).await, "gone");
    }
}

/// **A run wrapped, reopened by its code and wrapped again is one run with both
/// stories**, and reads the same after a restart.
#[tokio::test]
async fn a_run_closed_twice_reads_the_same_after_a_restart() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:gamma", "Gamma").await;
    let run = story.as_bot("bot:gamma").await;
    run.journal("working").await;
    let wrapped = run
        .call("wrap_session", json!({"story": "the first story"}))
        .await
        .json();
    let code = wrapped["wrap_code"]
        .as_str()
        .unwrap_or_else(|| panic!("the wrap hands back a code: {wrapped}"));
    let (_, reopened) = story
        .call(
            "start_here",
            json!({"bot": "gamma", "brief": true, "resume": code}),
        )
        .await;
    let reopened = reopened.expect("the code hands back a key");
    reopened
        .call("wrap_session", json!({"story": "the second story"}))
        .await;

    let reader = story.as_bot("bot:gamma").await;
    story.settle_counts().await;
    let record = run_record(&reader, run.run(), None).await;
    let keys = run_record(&reader, run.run(), Some("key")).await;
    let prose = record["prose"].as_str().unwrap_or_default();
    assert!(
        prose.contains("the first story") && prose.contains("the second story"),
        "{record}"
    );
    assert_eq!(standing(&reader, run.sid()).await, "wrapped");
    assert_eq!(standing(&reader, reopened.sid()).await, "wrapped");

    let again = story.restarted().await;
    let reader = again.as_bot("bot:gamma").await;
    assert_eq!(run_record(&reader, run.run(), None).await, record);
    assert_eq!(run_record(&reader, run.run(), Some("key")).await, keys);
    // The newest key that ended is the one a restart keeps.
    assert_eq!(standing(&reader, reopened.sid()).await, "wrapped");
    assert_eq!(standing(&reader, run.sid()).await, "gone");
}

/// **An entry corrected twice keeps each wording and its place**, the same after
/// a restart.
#[tokio::test]
async fn an_amended_run_reads_the_same_after_a_restart() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:gamma", "Gamma").await;
    let run = story.as_bot("bot:gamma").await;
    run.journal("read the card").await;
    run.call(
        "journal",
        json!({"entry": "found the cause", "focus": "writing the fix"}),
    )
    .await;
    for wording in ["found the cause, said better", "found the cause, said best"] {
        run.call("amend_journal", json!({"entry": wording})).await;
    }

    let reader = story.as_bot("bot:gamma").await;
    story.settle_counts().await;
    let record = run_record(&reader, run.run(), None).await;
    let journal = run_record(&reader, run.run(), Some("journal")).await;
    let prose = record["prose"].as_str().unwrap_or_default();
    assert!(
        prose.contains("said best") && !prose.contains("said better"),
        "{record}"
    );
    assert!(
        journal.to_string().contains("said better"),
        "the earlier wording is kept: {journal}"
    );

    let again = story.restarted().await;
    let reader = again.as_bot("bot:gamma").await;
    assert_eq!(run_record(&reader, run.run(), None).await, record);
    assert_eq!(
        run_record(&reader, run.run(), Some("journal")).await,
        journal
    );
}

/// **A week the reader is still in reads as partial and the week before it does
/// not**, a run that never wrote is not counted as begun, and a restart changes
/// neither week.
#[tokio::test]
async fn the_weeks_of_a_bot_read_the_same_after_a_restart() {
    let story = Story::begin_pretending_it_is("bot:otto", "2026-10-07").await;
    let s = story.session().await;
    s.add("bot:bart", "Bart").await;
    story
        .as_bot("bot:assistant")
        .await
        .call("capture", reporting_to("bot:bart", "bot:otto"))
        .await;
    let first = story.as_bot("bot:bart").await;
    first.journal("working").await;
    story.settle_counts().await;

    let later = story.restarted_pretending_it_is("2026-10-14").await;
    let second = later.as_bot("bot:bart").await;
    second.journal("working").await;
    let _never_writes = later.as_bot("bot:bart").await;

    let weeks = async |story: &Story| -> Value {
        story.settle_counts().await;
        let reader = story.as_bot("bot:assistant").await;
        reader
            .call(
                "recall",
                json!({"view": "usage", "inputs": {"bot": "bot:bart"}}),
            )
            .await
            .json()["objects"]
            .clone()
    };
    let read = weeks(&later).await;
    let shown: Vec<(&str, &str, &str)> = read
        .as_array()
        .expect("the weeks come back as a list")
        .iter()
        .map(|week| {
            let field = |key: &str| week["fields"][key].as_str().unwrap_or_default();
            (field("week"), field("partial"), field("runs"))
        })
        .collect();
    assert_eq!(
        shown,
        [("2026-W42", "true", "1"), ("2026-W41", "false", "1")],
        "{read}"
    );

    let again = later.restarted_pretending_it_is("2026-10-14").await;
    assert_eq!(weeks(&again).await, read);
}

/// **A run that lost its role cannot journal, and its memory writes and its mail
/// still land.** The write check asks only whether a run is quiet or wrapped.
#[tokio::test]
async fn a_run_that_lost_its_role_still_writes_memory_and_mail() {
    let story = Story::begin("bot:otto").await;
    let s = story.session().await.asking_whole();
    an_instance_with_an_operator(&s).await;
    s.add("bot:gamma", "Gamma").await;
    s.add("bot:delta", "Delta").await;
    s.add("topic:widgets", "Widgets").await;
    let claim = json!({"bot": "gamma", "brief": true, "claim": "carpool", "resume": "new"});
    let (_, holder) = story.call("start_here", claim.clone()).await;
    let holder = holder.expect("a run");
    holder.journal("holding").await;

    let (challenge, code) = ask_and_read(&story, "gamma").await;
    let mut with_code = claim;
    with_code["challenge"] = challenge.into();
    with_code["code"] = code.into();
    let (_, taker) = story.call("start_here", with_code).await;
    let taker = taker.expect("the coded boot hands back a run");

    holder
        .refused("journal", json!({"entry": "still here"}))
        .await
        .says(taker.run());
    holder
        .call(
            "capture",
            json!({"subject": "topic:widgets", "content": "written after losing the role"}),
        )
        .await;
    holder
        .call(
            "post_message",
            json!({"to": "bot:delta", "body": "sent after losing the role"}),
        )
        .await;

    s.call("recall", json!({"subject": "topic:widgets", "facts": true}))
        .await
        .says("written after losing the role");
    story
        .as_bot("bot:delta")
        .await
        .call("read_mailbox", json!({}))
        .await
        .says("sent after losing the role");
}

/// The run names one list of runs holds.
fn names(listed: &Value) -> Vec<&str> {
    listed["runs"]
        .as_array()
        .unwrap_or_else(|| panic!("a list of runs: {listed}"))
        .iter()
        .filter_map(|run| run["run"].as_str())
        .collect()
}

/// **A folded bot's runs stay its own.** The survivor's list and board leave them
/// out and its weeks count them. The calls of a run that is still going are not
/// counted, and the number of runs another bot is shown is one bot's, not the sum.
#[tokio::test]
async fn a_folded_bots_runs_are_in_the_survivors_weeks_and_not_in_its_list() {
    let story = Story::begin_pretending_it_is("bot:otto", "2026-10-07").await;
    let s = story.session().await;
    s.add("bot:lisa", "Lisa").await;
    s.add("bot:marge", "Marge").await;
    let mut lisa = Vec::new();
    for _ in 0..2 {
        let run = story.as_bot("bot:lisa").await;
        run.journal("working").await;
        lisa.push(run);
    }
    let mut marge = Vec::new();
    for _ in 0..3 {
        let run = story.as_bot("bot:marge").await;
        run.journal("working").await;
        marge.push(run);
    }
    // Counts are saved after the answer, and a count still queued at the fold
    // is refused with the ones made after it.
    story.settle_counts().await;
    s.merge_entities("bot:lisa", "bot:marge", "one bot, two records", None)
        .await;
    let going = &lisa[1];
    going.journal("still going").await;
    going.journal("and again").await;
    story.settle_counts().await;

    let listed = marge[0].call("list_runs", json!({})).await.json();
    let held = names(&listed);
    assert!(
        marge.iter().all(|run| held.contains(&run.run())),
        "{listed}"
    );
    assert!(
        lisa.iter().all(|run| !held.contains(&run.run())),
        "{listed}"
    );
    let (offer, _) = story
        .call("start_here", json!({"bot": "marge", "brief": true}))
        .await;
    offer.says(marge[0].run());
    for run in &lisa {
        offer.never_says(run.run());
    }

    let weeks = marge[0]
        .call(
            "recall",
            json!({"view": "usage", "inputs": {"bot": "bot:marge"}}),
        )
        .await
        .json();
    let fields = &weeks["objects"][0]["fields"];
    assert_eq!(fields["runs"], "5", "{weeks}");
    assert_eq!(fields["calls_journal"], "5", "{weeks}");

    let browsed = s
        .call("recall", json!({"kind": "session", "parent": "bot:marge"}))
        .await
        .json();
    let shown = browsed["withheld"].as_u64();
    assert!(shown == Some(2) || shown == Some(3), "{browsed}");
}

/// **The wanted difference, first half: a run of a folded bot answers under the
/// folded name until a restart.** Card 9 makes it the present name at once, so
/// the first assertion changes there and the second does not.
#[tokio::test]
async fn a_run_of_a_folded_bot_keeps_the_folded_name_until_a_restart() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:lisa", "Lisa").await;
    s.add("bot:marge", "Marge").await;
    s.add("bot:delta", "Delta").await;
    let run = story.as_bot("bot:lisa").await;
    run.journal("working").await;
    s.merge_entities("bot:lisa", "bot:marge", "one bot, two records", None)
        .await;
    let post = json!({"to": "bot:delta", "body": "from the folded run"});

    let live = run.call("post_message", post.clone()).await.json();
    assert_eq!(live["sender"], "bot:lisa", "{live}");

    let again = story.restarted().await;
    let run = again.session_carried_from(&run).await;
    let restarted = run.call("post_message", post).await.json();
    assert_eq!(restarted["sender"], "bot:marge", "{restarted}");
}

/// **The wanted difference, second half: a replaced key names the old handle
/// after a rename, until a restart.** The old handle names no bot, so the
/// refusal lists no runs in flight either. Card 9 names the present handle at
/// once.
#[tokio::test]
async fn a_replaced_key_names_the_old_handle_after_a_rename_until_a_restart() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:gamma", "Gamma").await;
    let first = story.as_bot("bot:gamma").await;
    first.journal("working").await;
    let _second = story.session_resuming("bot:gamma", &first).await;
    s.call(
        "rename_entity",
        json!({"handle": "bot:gamma", "to": "bot:epsilon"}),
    )
    .await;
    let ask = json!({"subject": "bot:otto", "sid": first.sid()});

    let other = story.as_bot("bot:otto").await;
    let live = other.refused("recall", ask.clone()).await;
    live.says("as bot:gamma");
    assert!(live.json()["in_flight"].is_null(), "{}", live.raw());

    let again = story.restarted().await;
    let probe = again.as_bot("bot:otto").await;
    let restarted = probe.refused("recall", ask).await;
    restarted.says("as bot:epsilon");
    let listed = restarted.json();
    assert_eq!(listed["in_flight"]["bot"], "bot:epsilon", "{listed}");
}

/// **A report by name is about the runs that still read active.** A run gone
/// quiet is left out though its key still opens it, and the runs that are left
/// are named in the order of their names.
#[tokio::test]
async fn a_report_by_name_leaves_out_a_quiet_run_and_names_the_rest_in_order() {
    let story = Story::begin_pretending_it_is("bot:otto", "2026-10-07").await;
    let s = story.session().await;
    s.add("bot:gamma", "Gamma").await;
    let quiet = story.as_bot("bot:gamma").await;
    quiet.journal("working").await;
    story.settle_counts().await;

    let later = story.restarted_pretending_it_is("2026-10-10").await;
    let mut fresh = Vec::new();
    for _ in 0..2 {
        let run = later.as_bot("bot:gamma").await;
        run.journal("working").await;
        fresh.push(run);
    }
    fresh.sort_by(|a, b| a.run().cmp(b.run()));
    let report = json!({"compacted": true, "bot": "gamma"});

    later
        .refused_at_the_door("start_here", report.clone())
        .await
        .says(&format!("{}, {}", fresh[0].run(), fresh[1].run()))
        .never_says(quiet.run());

    fresh[0]
        .call("wrap_session", json!({"story": "done"}))
        .await;
    let (reported, _) = later.call("start_here", report).await;
    assert_eq!(
        reported.json()["session"]["run"],
        fresh[1].run(),
        "{}",
        reported.raw()
    );
}

/// **A key that was replaced is only text**, and the key that replaced it is
/// not.
#[tokio::test]
async fn a_replaced_key_in_text_is_taken() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:gamma", "Gamma").await;
    s.add("topic:widgets", "Widgets").await;
    let first = story.as_bot("bot:gamma").await;
    first.journal("working").await;
    let second = story.session_resuming("bot:gamma", &first).await;
    let saying = |key: &str| {
        json!({"subject": "topic:widgets", "provenance": "inference",
               "content": format!("the notes mention {key}")})
    };

    s.refused("capture", saying(second.sid()))
        .await
        .says(second.run())
        .never_says(second.sid());
    s.call("capture", saying(first.sid()))
        .await
        .says("topic:widgets");
}

/// **A renamed bot keeps its runs, and a new bot under the old handle reads
/// none of them.**
#[tokio::test]
async fn a_bot_that_takes_an_old_handle_reads_none_of_its_runs() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:gamma", "Gamma").await;
    let earlier = story.as_bot("bot:gamma").await;
    earlier.journal("a private errand").await;
    s.call(
        "rename_entity",
        json!({"handle": "bot:gamma", "to": "bot:epsilon"}),
    )
    .await;
    s.add_over_the_screen("bot:gamma", "Delta").await;

    let renamed = story.as_bot("bot:epsilon").await;
    let kept = renamed.call("list_runs", json!({})).await.json();
    assert!(names(&kept).contains(&earlier.run()), "{kept}");

    let taker = story.as_bot("bot:gamma").await;
    taker.journal("working").await;
    let listed = taker.call("list_runs", json!({})).await.json();
    assert!(!names(&listed).contains(&earlier.run()), "{listed}");
    taker
        .call("recall", json!({"kind": "session", "prose": true}))
        .await
        .never_says("a private errand");
}

/// **A restart keeps a displaced run displaced.** The refusal of its journal
/// names the run that took its role, and its memory writes and its mail still
/// land. The taker wraps first: a refusal also lists the runs in flight, so a
/// running taker is named there whatever the refusal says of it.
#[tokio::test]
async fn a_displaced_run_still_names_its_successor_after_a_restart() {
    let story = Story::begin("bot:otto").await;
    let s = story.session().await.asking_whole();
    an_instance_with_an_operator(&s).await;
    s.add("bot:gamma", "Gamma").await;
    s.add("bot:delta", "Delta").await;
    s.add("topic:widgets", "Widgets").await;
    let claim = json!({"bot": "gamma", "brief": true, "claim": "carpool", "resume": "new"});
    let (_, holder) = story.call("start_here", claim.clone()).await;
    let holder = holder.expect("a run");
    holder.journal("holding").await;
    let (challenge, code) = ask_and_read(&story, "gamma").await;
    let mut with_code = claim;
    with_code["challenge"] = challenge.into();
    with_code["code"] = code.into();
    let (_, taker) = story.call("start_here", with_code).await;
    let taker = taker.expect("the coded boot hands back a run");
    let successor = taker.run().to_string();
    taker.wrap("took the role").await;
    holder
        .refused("journal", json!({"entry": "still here"}))
        .await
        .says(&successor);

    let again = story.restarted().await;
    let holder = again.session_carried_from(&holder).await;
    holder
        .refused("journal", json!({"entry": "still here"}))
        .await
        .says(&successor);
    holder
        .call(
            "capture",
            json!({"subject": "topic:widgets", "content": "written after the restart"}),
        )
        .await;
    holder
        .call(
            "post_message",
            json!({"to": "bot:delta", "body": "sent after the restart"}),
        )
        .await;

    again
        .as_bot("bot:otto")
        .await
        .call("recall", json!({"subject": "topic:widgets", "facts": true}))
        .await
        .says("written after the restart");
    again
        .as_bot("bot:delta")
        .await
        .call("read_mailbox", json!({}))
        .await
        .says("sent after the restart");
}

/// **A fold stays scoped to the folded bot's own runs across a restart.** The
/// survivor's list leaves them out and its weeks count them.
#[tokio::test]
async fn a_folded_bots_runs_stay_out_of_the_survivors_list_after_a_restart() {
    let story = Story::begin_pretending_it_is("bot:otto", "2026-10-07").await;
    let s = story.session().await;
    s.add("bot:lisa", "Lisa").await;
    s.add("bot:marge", "Marge").await;
    let lisa = story.as_bot("bot:lisa").await;
    lisa.journal("working").await;
    let marge = story.as_bot("bot:marge").await;
    marge.journal("working").await;
    story.settle_counts().await;
    s.merge_entities("bot:lisa", "bot:marge", "one bot, two records", None)
        .await;

    let again = story.restarted_pretending_it_is("2026-10-07").await;
    let marge = again.session_carried_from(&marge).await;
    let listed = marge.call("list_runs", json!({})).await.json();
    let held = names(&listed);
    assert!(held.contains(&marge.run()), "{listed}");
    assert!(!held.contains(&lisa.run()), "{listed}");
    let weeks = marge
        .call(
            "recall",
            json!({"view": "usage", "inputs": {"bot": "bot:marge"}}),
        )
        .await
        .json();
    assert_eq!(weeks["objects"][0]["fields"]["runs"], "2", "{weeks}");
}

/// **The server keeps 1,024 replaced keys and forgets the oldest.** One run is
/// picked up 1,025 times. At 1,024 replaced keys the first is still told why.
/// At 1,025 it is told nothing and the second is told why.
#[tokio::test]
async fn the_1025th_replaced_key_drops_the_oldest_one() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:gamma", "Gamma").await;
    let first = story.as_bot("bot:gamma").await;
    first.journal("working").await;
    let second = story.session_resuming("bot:gamma", &first).await;
    let mut latest = story.session_resuming("bot:gamma", &second).await;
    for _ in 2..1024 {
        latest = story.session_resuming("bot:gamma", &latest).await;
    }
    let probe = story.as_bot("bot:otto").await;
    let ask = |old: &Session| json!({"subject": "bot:gamma", "sid": old.sid()});

    let kept = probe.refused("recall", ask(&first)).await;
    assert!(kept.json()["in_flight"].is_object(), "{}", kept.raw());

    story.session_resuming("bot:gamma", &latest).await;
    let dropped = probe.refused("recall", ask(&first)).await;
    assert!(dropped.json()["in_flight"].is_null(), "{}", dropped.raw());
    let next = probe.refused("recall", ask(&second)).await;
    assert!(next.json()["in_flight"].is_object(), "{}", next.raw());
}
