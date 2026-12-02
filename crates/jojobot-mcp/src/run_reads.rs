//! **A write reads its run once**, and a run that cannot be read still refuses
//! the write (rule 130).
//!
//! The write path identifies its caller and judges the run's wrap window. It reads
//! the run once for both, and a batch reads it once for every item. The
//! counting store counts the reads of one run as a summary, which is the read the
//! check makes of a live run. The tally of the beat that follows a write reads the
//! run whole, and is not the check.

use std::sync::Arc;

use crate::harness::*;
use crate::memory::capture::EntryItem;
use crate::memory::testing::*;
use crate::session::faults::SessionFaults;
use jojobot_domain::session::testing::InMemorySessions;

/// A handler whose reads of the sessions State are counted, a bot with a run that has written
/// once (so the run has its card), and a list for the writes.
async fn a_run_with_a_card() -> (crate::Jojobot, Arc<SessionFaults>, String) {
    let (jojobot, world) =
        crate::session::testing::with_sessions_port_and_memory(Arc::new(InMemorySessions::new()));
    let (jojobot, counting) = SessionFaults::over(&world, jojobot);
    let bot = "bot:lisa";
    ensure(&jojobot, bot).await;
    ensure(&jojobot, "list:homer-chores").await;
    let sid = booted(&jojobot, bot).await;
    capture_ok(
        &jojobot,
        crate::memory::CaptureArgs {
            sid: Some(sid.clone()),
            provenance: Some("testimony".into()),
            ..capture_args("list:homer-chores", "warm the run up")
        },
    )
    .await;
    (jojobot, counting, sid)
}

fn entries(count: usize, sid: &str) -> crate::memory::CaptureArgs {
    crate::memory::CaptureArgs {
        sid: Some(sid.to_string()),
        provenance: Some("testimony".into()),
        entries: Some(
            (0..count)
                .map(|at| EntryItem::Text(format!("chore number {at}")))
                .collect(),
        ),
        ..capture_args("list:homer-chores", "")
    }
}

/// **Identifying a caller to write reads the run once**, and only as its
/// summary: a live run is judged by its state, so no chronology is read.
#[tokio::test]
async fn identifying_a_caller_to_write_reads_the_run_once() {
    let (jojobot, counting, sid) = a_run_with_a_card().await;
    let before = counting.reads();
    assert!(jojobot.identified_for_write(Some(&sid)).await.is_ok());
    assert_eq!(counting.reads() - before, 1);
}

/// **A run that cannot be read refuses the write, one capture or a batch**, and
/// the same writes land when it reads again. The paired negative of the cases
/// above: reading less never means letting a write through unread.
#[tokio::test]
async fn a_run_that_cannot_be_read_still_refuses_the_write() {
    let (jojobot, counting, sid) = a_run_with_a_card().await;
    counting.read_down(true);
    for args in [
        entries(2, &sid),
        crate::memory::CaptureArgs {
            sid: Some(sid.clone()),
            provenance: Some("testimony".into()),
            ..capture_args("list:homer-chores", "mow the lawn")
        },
    ] {
        let refused = json_of(
            &jojobot
                .capture(rmcp::handler::server::wrapper::Parameters(args))
                .await
                .expect("an answer"),
        );
        assert_eq!(refused["status"], "blocked", "{refused}");
        assert_eq!(refused["fix_by"], "retry", "{refused}");
        assert_eq!(refused["wrote"], false, "{refused}");
    }
    counting.read_down(false);
    let landed = capture_ok(&jojobot, entries(2, &sid)).await;
    assert_eq!(landed["count"], 2, "{landed}");
}
