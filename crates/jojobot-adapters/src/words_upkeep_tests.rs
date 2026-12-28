//! What a search reads again after a run changes.

use jojobot_domain::log::RunId;
use jojobot_domain::log::sessions::testing::Begin;
use jojobot_domain::log::sessions::{Change, SessionEvent};
use jojobot_domain::memory::EntityId;
use jojobot_domain::session::EntryId;

use crate::testing::log_harness::LogHarness;

#[tokio::test]
async fn one_line_of_a_long_run_is_the_one_text_read_again() {
    let world = LogHarness::boot(&Default::default(), &[]).await;
    let at = jiff::Timestamp::now();
    let run = RunId("run1".into());
    world
        .sessions
        .begin(Begin {
            run: run.clone(),
            bot: EntityId("bot:alpha".into()),
            focus: "alpha".into(),
            started_at: at,
            timezone: None,
            started_on: None,
            charter_told: None,
        })
        .await;
    for text in ["beta", "gamma", "delta"] {
        world.sessions.say("run1", text, at).await;
    }
    world.reads.read_words().expect("the words are read");

    world.sessions.say("run1", "epsilon", at).await;
    assert_eq!(world.reads.read_words(), Ok(1), "a line more");

    let amended = run.clone();
    world
        .sessions
        .put(move |_, _| {
            vec![SessionEvent::JournalEntryRevised {
                run: amended,
                entry: EntryId("e2".into()),
                wording_ordinal: 2,
                text: "zeta".into(),
                touched: Some(at),
                at,
            }]
        })
        .await;
    assert_eq!(world.reads.read_words(), Ok(1), "a line worded again");

    world
        .sessions
        .put(move |_, _| {
            vec![SessionEvent::SessionChanged {
                run,
                change: Change::Focus("eta".into()),
                at,
            }]
        })
        .await;
    assert_eq!(
        world.reads.read_words(),
        Ok(4),
        "every line carries the focus"
    );
}
