//! The runs table's rows on a bot's page: a run whose imported record could not be
//! read is named with why.

use super::*;
use jojobot_domain::log::{RunId, sessions::Unreadable};

/// **A run whose record could not be read is named on the page, with why, and
/// prints no moment.**
#[test]
fn an_unreadable_run_is_named_on_the_runs_table() {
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
}
