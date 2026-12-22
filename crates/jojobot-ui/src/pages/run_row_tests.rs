//! The runs table's rows on a bot's page: a run whose imported record could not be
//! read is named with why, and a run that read prints its start.

use super::*;
use jojobot_domain::log::{RunId, SessionCardId, sessions::Summary, sessions::Unreadable};
use jojobot_domain::session::SessionState;

fn run() -> Summary {
    Summary {
        run: RunId("run-one".into()),
        id: SessionCardId("run-one".into()),
        sid: Some("run-one".into()),
        bot: jojobot_domain::log::ObjectId("bot:gamma".into()),
        focus: "shelving".into(),
        started_at: jiff::Timestamp::UNIX_EPOCH,
        started_on: None,
        state: SessionState::Abandoned,
        entry_count: 0,
        last_beat: jiff::Timestamp::UNIX_EPOCH,
        last_beat_on: None,
        stated_day: None,
        served_chars: 0,
        compactions: 0,
        served_set_back: 0,
    }
}

/// **A run whose record could not be read is named on the page, with why, and
/// prints no moment.** The pair is a run that read, which prints its start.
#[test]
fn an_unreadable_run_is_named_on_the_runs_table_and_a_sound_one_prints_its_start() {
    let named = unreadable_row(&Unreadable {
        run: RunId("damaged-run".into()),
        ordinal: 1,
        at: None,
        raw: Vec::new(),
        why: "its start time is no time".into(),
    });
    assert!(
        named.contains("unreadable: its start time is no time"),
        "{named}"
    );
    assert!(named.contains("damaged-run"), "{named}");
    assert!(!named.contains("1970"), "{named}");
    let sound = run_row(&run());
    assert!(
        sound.contains("1970"),
        "a sound run prints its start: {sound}"
    );
    assert!(!sound.contains("unreadable"), "{sound}");
}
