//! **The differential battery for the in-memory image of sessions** (decision log 292, 435).
//!
//! Every read the two ports answer is asked twice: of the image, and of the
//! store the image wraps. The two answers must be the same bytes. Beside each
//! answer from the image, a counting port says how many calls reached the store
//! while it was given, and the reads named in `switched` must have made none. A
//! count with no answer beside it proves nothing — a read that never looked
//! would also make no call — so the two checks live in one function and cannot
//! be run apart.
//!
//! The battery is asked after every kind of write, because the image of the
//! store is correct at startup by construction and wrong later only through a
//! write that did not reach it. **A write that the image follows from the
//! store's own answer makes no read either**, so each write below is also held
//! to that.

use std::fmt::Debug;
use std::future::Future;

use jiff::Timestamp;
use jiff::civil::date;
use jojobot_domain::memory::EntityId;
use jojobot_domain::session::{
    CharterChange, EntryId, NewEntry, NewSession, SessionId, SessionState, Sessions, Sid,
    WrapWindow,
};
use jojobot_domain::usage::{CallKey, CallOutcome};

use crate::counted_rails::{Calls, CountedSessions};

/// One read, asked of both, compared as bytes, with the calls it made counted.
async fn check<T, A, B>(
    when: &str,
    name: &'static str,
    subject: &str,
    calls: &Calls,
    switched: &[&str],
    via_image: A,
    via_store: B,
) where
    T: Debug,
    A: Future<Output = T>,
    B: Future<Output = T>,
{
    calls.reset();
    let from_image = format!("{:?}", via_image.await);
    let made = calls.reads() + calls.writes();
    let seen = calls.seen();
    let from_store = format!("{:?}", via_store.await);
    assert_eq!(
        from_image, from_store,
        "{when}: {name}({subject}) answered differently from the image than from the store"
    );
    if switched.contains(&name) {
        assert_eq!(
            made, 0,
            "{when}: {name}({subject}) reached the store {made} time(s): {seen:?}"
        );
    }
}

/// A write followed by the claim that it read nothing from the store.
fn wrote_without_reading(when: &str, calls: &Calls) {
    assert_eq!(
        calls.reads(),
        0,
        "{when}: the write read the store to bring the image up to date: {:?}",
        calls.seen()
    );
}

fn at(second: i64) -> Timestamp {
    Timestamp::from_second(1_790_000_000 + second).expect("a valid instant")
}

fn bot(slug: &str) -> EntityId {
    EntityId(format!("bot:{slug}"))
}

// ── sessions ─────────────────────────────────────────────────────────────────

/// What one run of the sessions battery is asked of.
pub struct SessionRails<'a> {
    /// The image under test, which wraps `counted`.
    pub folded: &'a dyn Sessions,
    /// The store itself, reached without passing the image or the counter.
    pub direct: &'a dyn Sessions,
    /// The counter between the image and the store.
    pub counted: &'a CountedSessions,
    /// The reads that must make no call to the store.
    pub switched: &'a [&'a str],
}

impl SessionRails<'_> {
    /// Every read, for every run and bot the store answers to and a few it does
    /// not.
    pub async fn agree(&self, when: &str) {
        let f = self.folded;
        let d = self.direct;
        let calls = &self.counted.calls;
        let s = self.switched;

        let all = d.all_sessions().await.expect("the store lists");
        let mut bots: Vec<EntityId> = all.iter().map(|r| r.bot.clone()).collect();
        bots.push(bot("nobody"));
        bots.sort();
        bots.dedup();
        let mut ids: Vec<SessionId> = all.iter().map(|r| r.id.clone()).collect();
        // Shaped like a run's name and addressing none, and shaped like nothing.
        ids.push(SessionId("zzzzzz".into()));
        ids.push(SessionId("NOT AN ID".into()));
        ids.push(SessionId(String::new()));

        check(
            when,
            "all_sessions",
            "",
            calls,
            s,
            f.all_sessions(),
            d.all_sessions(),
        )
        .await;
        check(
            when,
            "all_summaries",
            "",
            calls,
            s,
            f.all_summaries(),
            d.all_summaries(),
        )
        .await;
        check(
            when,
            "run_counts",
            "",
            calls,
            s,
            f.run_counts(),
            d.run_counts(),
        )
        .await;
        check(
            when,
            "served_days",
            "",
            calls,
            s,
            f.served_days(),
            d.served_days(),
        )
        .await;
        check(
            when,
            "call_counts",
            "",
            calls,
            s,
            f.call_counts(),
            d.call_counts(),
        )
        .await;
        check(
            when,
            "run_calls",
            "",
            calls,
            s,
            f.run_calls(None),
            d.run_calls(None),
        )
        .await;
        for b in &bots {
            check(
                when,
                "sessions_of",
                b.as_str(),
                calls,
                s,
                f.sessions_of(b),
                d.sessions_of(b),
            )
            .await;
            check(
                when,
                "summaries_of",
                b.as_str(),
                calls,
                s,
                f.summaries_of(b),
                d.summaries_of(b),
            )
            .await;
            check(
                when,
                "charter_change_of",
                b.as_str(),
                calls,
                s,
                f.charter_change_of(b),
                d.charter_change_of(b),
            )
            .await;
        }
        for id in &ids {
            check(
                when,
                "read_session",
                id.as_str(),
                calls,
                s,
                f.read_session(id),
                d.read_session(id),
            )
            .await;
            check(
                when,
                "summary_of",
                id.as_str(),
                calls,
                s,
                f.summary_of(id),
                d.summary_of(id),
            )
            .await;
            check(
                when,
                "session_history",
                id.as_str(),
                calls,
                s,
                f.session_history(id),
                d.session_history(id),
            )
            .await;
        }
        // **Who hosts a live run**: every agent a run holds now, the agents the walk
        // moves runs between, and one no run ever had.
        let mut agents: Vec<String> = all.iter().filter_map(|r| r.agent.clone()).collect();
        agents.extend(
            ["agent-x", "agent-y", "agent-z", "agent-nobody"]
                .into_iter()
                .map(String::from),
        );
        agents.sort();
        agents.dedup();
        for agent in &agents {
            check(
                when,
                "live_by_agent",
                agent,
                calls,
                s,
                f.live_by_agent(agent),
                d.live_by_agent(agent),
            )
            .await;
        }
        // **The wordings of every entry the runs hold**, and of ids that are no
        // entry of the run, beside a run that does not exist.
        for run in &all {
            let mut entries: Vec<EntryId> = run.entries.iter().map(|e| e.id.clone()).collect();
            entries.push(EntryId("nonesuch".into()));
            for entry in &entries {
                check(
                    when,
                    "journal_history",
                    &format!("{}/{}", run.id.as_str(), entry.as_str()),
                    calls,
                    s,
                    f.journal_history(&run.id, entry),
                    d.journal_history(&run.id, entry),
                )
                .await;
            }
        }
        check(
            when,
            "journal_history",
            "no run",
            calls,
            s,
            f.journal_history(&SessionId("zzzzzz".into()), &EntryId("e1".into())),
            d.journal_history(&SessionId("zzzzzz".into()), &EntryId("e1".into())),
        )
        .await;
        check(
            when,
            "scan_session_history",
            "",
            calls,
            s,
            f.scan_session_history(),
            d.scan_session_history(),
        )
        .await;
    }
}

/// **Every kind of write on a run, each followed by the whole battery.**
/// `p.folded` takes the writes; `p.direct` is the oracle.
pub async fn walk_every_kind_of_session_write(p: &SessionRails<'_>) {
    let w = p.folded;
    let calls = &p.counted.calls;
    p.agree("an empty store").await;

    let new = |slug: &str, sid: &str, id: &str, second: i64| NewSession {
        bot: bot(slug),
        sid: Sid(sid.into()),
        id: Some(SessionId(id.into())),
        key_hash: Some(format!("hash-of-{sid}")),
        focus: format!("{slug} starts"),
        started_at: at(second),
        timezone: Some("America/New_York".into()),
        started_on: Some(date(2026, 9, 1)),
    };
    calls.reset();
    let homer = w
        .begin(new("homer", "h0m3", "hhhhh1", 10))
        .await
        .expect("begin");
    wrote_without_reading("begin", calls);
    p.agree("after a run begins").await;
    calls.reset();
    w.begin(new("homer", "h0m3", "hhhhh2", 20))
        .await
        .expect("a retried begin returns the run that is open");
    wrote_without_reading("begin again", calls);
    p.agree("after a begin offered the handle an open run holds")
        .await;
    w.begin(new("bart", "b4rt", "bbbbb1", 15))
        .await
        .expect("begin");
    w.begin(new("lisa", "k15a", "lllll1", 15))
        .await
        .expect("begin");
    p.agree("after three runs, two starting at one instant")
        .await;
    // **Runs that start earlier than runs already held, and one that starts at
    // the same instant with a name that sorts before**: the store lists newest
    // start first with the name breaking a tie, so neither goes first.
    w.begin(new("marge", "m4rg", "mmmmm1", 5))
        .await
        .expect("begin an older run");
    w.begin(new("maggie", "m499", "aaaaa1", 15))
        .await
        .expect("begin a run with a name that sorts before");
    p.agree("after runs that start before and at the same instant as the others")
        .await;

    // **Hosts of runs.** Three runs share one agent and the newest start answers; the newest
    // then moves to another agent, so the first is an earlier host of it and answers with
    // the next newest.
    for run in [
        &SessionId("mmmmm1".into()),
        &homer.id,
        &SessionId("aaaaa1".into()),
    ] {
        w.set_agent(run, "agent-x").await.expect("host a run");
    }
    p.agree("after three runs share a host").await;
    w.set_agent(&SessionId("aaaaa1".into()), "agent-y")
        .await
        .expect("move a run to another host");
    p.agree("after the newest run moves to another host").await;

    calls.reset();
    let first = w
        .append(
            &homer.id,
            NewEntry::manual("homer eats a donut", at(30), Some(date(2026, 9, 1))),
        )
        .await
        .expect("append");
    wrote_without_reading("append", calls);
    p.agree("after a manual entry").await;
    let beat = w
        .append(
            &homer.id,
            NewEntry::beat("memory", "homer wrote 1 time", at(40), None),
        )
        .await
        .expect("append a beat");
    p.agree("after a beat").await;
    calls.reset();
    w.amend_last(&homer.id, "homer wrote 2 times")
        .await
        .expect("amend_last");
    wrote_without_reading("amend_last", calls);
    p.agree("after the newest entry is amended").await;
    calls.reset();
    w.amend_beat(&homer.id, &beat.id, "homer wrote 3 times", at(50))
        .await
        .expect("amend_beat");
    wrote_without_reading("amend_beat", calls);
    p.agree("after a beat is touched").await;
    assert!(
        w.amend_beat(&homer.id, &first.id, "not a beat", at(60))
            .await
            .is_err(),
        "an entry the run wrote is not a beat"
    );
    p.agree("after a refused amend").await;

    calls.reset();
    w.set_focus(&homer.id, "homer naps")
        .await
        .expect("set_focus");
    wrote_without_reading("set_focus", calls);
    p.agree("after the focus moves").await;
    calls.reset();
    w.set_timezone(&homer.id, Some("Europe/Berlin"))
        .await
        .expect("set_timezone");
    wrote_without_reading("set_timezone", calls);
    p.agree("after the zone is set").await;
    w.set_timezone(&homer.id, None)
        .await
        .expect("clear the zone");
    p.agree("after the zone is cleared").await;
    calls.reset();
    w.set_stated_day(&homer.id, Some(date(2026, 9, 2)))
        .await
        .expect("set_stated_day");
    wrote_without_reading("set_stated_day", calls);
    p.agree("after the day is stated").await;
    calls.reset();
    w.add_served(&homer.id, 120, jiff::civil::date(2026, 9, 2))
        .await
        .expect("add_served");
    w.add_served(&homer.id, 30, jiff::civil::date(2026, 9, 3))
        .await
        .expect("add_served");
    wrote_without_reading("add_served", calls);
    p.agree("after the served total grows").await;
    calls.reset();
    w.reset_served(&homer.id).await.expect("reset_served");
    wrote_without_reading("reset_served", calls);
    p.agree("after the served total restarts").await;
    calls.reset();
    w.add_served(&homer.id, 40, jiff::civil::date(2026, 9, 2))
        .await
        .expect("add_served");
    p.agree("after the served total grows again").await;
    // **Calls are counted under a bot, a day, a verb and an outcome**, and one
    // that carried no session is counted under none. Two calls under one key add.
    calls.reset();
    let counted_under = |who: Option<&str>, verb: &str, outcome: CallOutcome| CallKey {
        bot: who.map(bot),
        day: date(2026, 9, 2),
        verb: verb.to_string(),
        outcome,
        run: None,
    };
    for key in [
        counted_under(Some("homer"), "recall", CallOutcome::Landed),
        counted_under(Some("homer"), "recall", CallOutcome::Landed),
        counted_under(
            Some("homer"),
            "capture",
            CallOutcome::Refused {
                fix_by: Some("change".into()),
                code: None,
            },
        ),
        counted_under(None, "start_here", CallOutcome::Landed),
        // **A call that names a run is also counted for the run.**
        CallKey {
            run: Some("ab12cd".into()),
            ..counted_under(Some("homer"), "recall", CallOutcome::Landed)
        },
    ] {
        w.count_call(&key).await.expect("count_call");
    }
    wrote_without_reading("count_call", calls);
    p.agree("after calls are counted").await;
    calls.reset();
    // **A trail that says something**, so an image that kept the hash and
    // forgot the retired key or the pick-up mark disagrees with the store.
    let trail = jojobot_domain::session::KeyTrail {
        retired: Some(jojobot_domain::session::RetiredKey {
            hash: "the-key-before".into(),
            at: at(60),
            by: jojobot_domain::session::RetiredBy::Resumed,
        }),
        taken_at: Some(at(61)),
        displaced_by: None,
    };
    w.set_key_hash(&homer.id, "another-hash", &trail)
        .await
        .expect("set_key_hash");
    wrote_without_reading("set_key_hash", calls);
    p.agree("after the key hash changes").await;
    calls.reset();
    w.set_charter_told(&homer.id, at(70))
        .await
        .expect("set_charter_told");
    wrote_without_reading("set_charter_told", calls);
    p.agree("after the charter is told").await;
    calls.reset();
    w.note_charter_change(
        &bot("homer"),
        CharterChange {
            by: bot("lisa"),
            at: at(80),
        },
        None,
    )
    .await
    .expect("note_charter_change");
    wrote_without_reading("note_charter_change", calls);
    p.agree("after a charter change is noted").await;
    w.note_charter_change(
        &bot("homer"),
        CharterChange {
            by: bot("bart"),
            at: at(90),
        },
        None,
    )
    .await
    .expect("note_charter_change again");
    w.note_charter_change(
        &bot("marge"),
        CharterChange {
            by: bot("bart"),
            at: at(91),
        },
        None,
    )
    .await
    .expect("a change to a bot with no run");
    p.agree("after a second change to one bot and one to a bot with no run")
        .await;
    // A bot rewriting its own charter replaces nothing the reads answer with,
    // in the image as in the store.
    w.note_charter_change(
        &bot("homer"),
        CharterChange {
            by: bot("homer"),
            at: at(95),
        },
        None,
    )
    .await
    .expect("a bot's own rewrite");
    p.agree("after a bot rewrote its own charter").await;

    // A run abandoned, taken back, then wrapped, with the window reopened.
    let bart = SessionId("bbbbb1".into());
    w.set_agent(&bart, "agent-z").await.expect("host the run");
    p.agree("after a run is hosted before it ends").await;
    calls.reset();
    w.close(&bart, SessionState::Abandoned)
        .await
        .expect("abandon");
    wrote_without_reading("close", calls);
    p.agree("after a run is abandoned").await;
    calls.reset();
    w.reopen(&bart).await.expect("reopen");
    wrote_without_reading("reopen", calls);
    p.agree("after an abandoned run is reopened").await;
    w.append(
        &bart,
        NewEntry::manual("bart wraps", at(100), None).closing(Some("bart starts".into())),
    )
    .await
    .expect("closing entry");
    w.close(&bart, SessionState::Wrapped).await.expect("wrap");
    p.agree("after a run is wrapped").await;
    assert!(
        w.append(&bart, NewEntry::manual("too late", at(110), None))
            .await
            .is_err(),
        "a wrapped run takes nothing"
    );
    p.agree("after a refused append to a wrapped run").await;
    calls.reset();
    w.set_wrap_window(&bart, Some(WrapWindow::Open("wc-code".into())))
        .await
        .expect("open the window");
    wrote_without_reading("set_wrap_window", calls);
    p.agree("after the wrap window opens").await;
    w.append(&bart, NewEntry::manual("one last change", at(120), None))
        .await
        .expect("a wrapped run with an open window takes a write");
    w.close(&bart, SessionState::Wrapped)
        .await
        .expect("wrap again");
    p.agree("after the window closes").await;
    assert!(
        w.reopen(&bart).await.is_err(),
        "a wrapped run is the last word"
    );
    p.agree("after a refused reopen").await;
    assert!(
        w.add_served(
            &SessionId("zzzzzz".into()),
            5,
            jiff::civil::date(2026, 9, 2)
        )
        .await
        .is_err(),
        "a served total for no run is refused"
    );
    p.agree("after a refused add_served").await;
    assert!(
        w.reset_served(&SessionId("zzzzzz".into())).await.is_err(),
        "a restarted total for no run is refused"
    );
    p.agree("after a refused reset_served").await;
}
