//! **The in-memory image of sessions (decision log 292),
//! held to the store it mirrors.**
//!
//! The walks in [`crate::fold_rails_battery`] write every kind of write through
//! the image and, after each, ask every read of the image and of the store.
//! These cases run them over the fakes; `tests/fold_rails_image_dolt.rs` runs
//! the same walks over the real store.

use std::sync::Arc;

use jojobot_domain::clock::Clock;
use jojobot_domain::session::testing::InMemorySessions;

use crate::counted_rails::CountedSessions;
use crate::fold::sessions::FoldedSessions;
use crate::fold_rails_battery::{SessionRails, walk_every_kind_of_session_write};

/// The session reads served from memory once the image has loaded. Each read is
/// added here in the commit that switches it.
const SWITCHED_SESSIONS: &[&str] = &[
    "read_session",
    "sessions_of",
    "summaries_of",
    "all_summaries",
    "summary_of",
    "run_counts",
    "call_counts",
    "run_calls",
    "served_days",
    "all_sessions",
    "charter_change_of",
    "session_history",
    "journal_history",
    "scan_session_history",
    "live_by_agent",
];

async fn session_walk(switched: &[&str]) {
    session_walk_over(Arc::new(InMemorySessions::new()), switched).await;
}

async fn session_walk_over(store: Arc<InMemorySessions>, switched: &[&str]) {
    let counted = Arc::new(CountedSessions::new(store.clone()));
    let folded = FoldedSessions::new(counted.clone(), store.write_stamp(), Clock::Real);
    folded.rebuild().await.expect("the image loads");
    let rails = SessionRails {
        folded: &folded,
        direct: &*store,
        counted: &counted,
        switched,
    };
    walk_every_kind_of_session_write(&rails).await;
}

/// **The instrument first.** With nothing switched the walk compares an image
/// that forwards every read with the store, so it can only pass; a failure here
/// is the battery disagreeing with itself and says nothing about the image.
#[tokio::test]
async fn the_session_battery_agrees_with_an_image_that_serves_nothing_from_memory() {
    session_walk(&[]).await;
}

/// **A store that keeps no list of its charter changes still has its runs in
/// memory.** The image holds the runs and their histories whatever the store can
/// list, so a write refills nothing and every switched read but the charter
/// change, which is asked of the store bot by bot, makes no call to the store.
#[tokio::test]
async fn a_store_with_no_charter_list_still_serves_the_other_session_reads_from_memory() {
    let store = Arc::new(InMemorySessions::new().without_a_charter_list());
    let switched: Vec<&str> = SWITCHED_SESSIONS
        .iter()
        .copied()
        .filter(|read| *read != "charter_change_of")
        .collect();
    session_walk_over(store, &switched).await;
}

/// **After startup the switched reads make no call to the store, and answer as
/// the store does, after every kind of write.**
#[tokio::test]
async fn switched_session_reads_answer_from_memory_exactly_as_the_store_does() {
    session_walk(SWITCHED_SESSIONS).await;
}

/// **How the first begin's answer is lost after its commit landed.**
#[derive(Clone, Copy)]
enum Lost {
    /// The caller stops waiting: the call is cancelled.
    Cancelled,
    /// The store answers with a failure: the outcome is not acknowledged.
    Unacknowledged,
}

/// A session store whose **first begin commits and then loses its answer**, in
/// one of the two ways [`Lost`] names. Every other call goes to the store.
struct CommitsThenLoses {
    inner: Arc<InMemorySessions>,
    lost: Lost,
    once: std::sync::atomic::AtomicBool,
    release: tokio::sync::Notify,
}

#[jojobot_domain::forward(jojobot_domain::forward_sessions, via = inner)]
impl jojobot_domain::session::Sessions for CommitsThenLoses {
    async fn begin(
        &self,
        new: jojobot_domain::session::NewSession,
    ) -> Result<jojobot_domain::session::Session, jojobot_domain::session::SessionError> {
        let begun = self.inner.begin(new).await?;
        if !self.once.swap(true, std::sync::atomic::Ordering::SeqCst) {
            match self.lost {
                Lost::Cancelled => self.release.notified().await,
                Lost::Unacknowledged => {
                    return Err(jojobot_domain::session::SessionError::Store(
                        "the row committed and the answer did not arrive".into(),
                    ));
                }
            }
        }
        Ok(begun)
    }
}

/// Lose the first begin's answer the way `lost` says, retry it with the same
/// sid through the image, and hand back what the store and the image hold.
async fn begin_lost_then_retried(
    lost: Lost,
) -> (
    Vec<jojobot_domain::session::history::SessionChange>,
    Vec<jojobot_domain::session::history::SessionChange>,
) {
    use jojobot_domain::session::{NewSession, Sessions, Sid};
    let store = Arc::new(InMemorySessions::new());
    let losing = Arc::new(CommitsThenLoses {
        inner: store.clone(),
        lost,
        once: std::sync::atomic::AtomicBool::new(false),
        release: tokio::sync::Notify::new(),
    });
    let folded = FoldedSessions::new(losing.clone(), store.write_stamp(), Clock::Real);
    folded.rebuild().await.expect("the image loads");
    let new = || NewSession {
        bot: jojobot_domain::memory::EntityId("bot:gamma".into()),
        sid: Sid("s001".into()),
        focus: "reading the hand-off".into(),
        started_at: jiff::Timestamp::from_second(1_780_000_000).expect("a valid instant"),
        timezone: None,
        started_on: None,
        id: None,
        key_hash: None,
    };
    match lost {
        Lost::Cancelled => {
            let waited =
                tokio::time::timeout(std::time::Duration::from_millis(50), folded.begin(new()))
                    .await;
            assert!(waited.is_err(), "the first begin is cancelled: {waited:?}");
            losing.release.notify_one();
            folded.wait_for_writes().await;
        }
        Lost::Unacknowledged => {
            let failed = folded.begin(new()).await;
            assert!(failed.is_err(), "the first begin fails: {failed:?}");
        }
    }
    let landed = store
        .sessions_of(&jojobot_domain::memory::EntityId("bot:gamma".into()))
        .await
        .expect("the store answers");
    assert_eq!(landed.len(), 1, "the first begin committed: {landed:?}");

    let retried = folded
        .begin(new())
        .await
        .expect("the retry hands the run back");

    assert_eq!(retried.id, landed[0].id, "the retry is the same run");
    let in_store = store
        .session_history(&retried.id)
        .await
        .expect("the store answers");
    let in_image = folded
        .session_history(&retried.id)
        .await
        .expect("the image answers");
    (in_store, in_image)
}

/// **A begin retried after a cancelled or unacknowledged commit records no
/// second Begin.** The first begin committed in the store and its answer never
/// reached the image; the retry under the same sid writes nothing in the store.
/// The image then holds the store's one Begin, at the moment of the commit.
#[tokio::test]
async fn a_begin_retried_after_an_uncertain_commit_holds_the_one_begin_the_store_holds() {
    use jojobot_domain::session::history::{ChangeKind, SessionChange};
    let begins = |changes: &[SessionChange]| {
        changes
            .iter()
            .filter(|c| c.changed == Some(ChangeKind::Begin))
            .count()
    };
    for lost in [Lost::Cancelled, Lost::Unacknowledged] {
        let (in_store, in_image) = begin_lost_then_retried(lost).await;
        assert_eq!(begins(&in_store), 1, "the store holds one Begin");
        assert_eq!(begins(&in_image), 1, "the image holds one Begin");
        assert_eq!(
            in_image, in_store,
            "the image holds the store's Begin, at the moment of the commit"
        );
    }
}

/// **A first fill that failed is filled again by the next write.** The store was
/// unreachable when the server booted and recovered a moment later. After one
/// write the next read comes from the image (the store counts none) and carries
/// that write.
#[tokio::test]
async fn a_sessions_image_that_failed_to_fill_is_filled_again_by_the_next_write() {
    use jojobot_domain::session::{NewSession, Sessions, Sid};
    let store = Arc::new(InMemorySessions::new());
    let counted = Arc::new(CountedSessions::new(store.clone()));
    let folded = FoldedSessions::new(counted.clone(), store.write_stamp(), Clock::Real);
    counted.calls.set_unreachable(true);
    folded
        .rebuild()
        .await
        .expect_err("the store cannot be reached");
    counted.calls.set_unreachable(false);

    let begun = folded
        .begin(NewSession {
            bot: jojobot_domain::memory::EntityId("bot:gamma".into()),
            sid: Sid("s001".into()),
            focus: "reading the hand-off".into(),
            started_at: jiff::Timestamp::from_second(1_780_000_000).expect("a valid instant"),
            timezone: None,
            started_on: None,
            id: None,
            key_hash: None,
        })
        .await
        .expect("the begin lands");

    counted.calls.reset();
    let read = folded
        .read_session(&begun.id)
        .await
        .expect("the image answers");
    assert_eq!(counted.calls.reads(), 0, "{:?}", counted.calls.seen());
    assert_eq!(read.focus, "reading the hand-off");
}

/// **A write whose future is dropped after the store committed leaves the next
/// read correct.** The runs image: an entry was appended in the store and the
/// caller left before the image followed it.
#[tokio::test]
async fn a_dropped_append_leaves_the_next_read_of_the_run_correct() {
    use jojobot_domain::session::{NewEntry, NewSession, Sessions, Sid};
    let store = Arc::new(InMemorySessions::new());
    let counted = Arc::new(CountedSessions::new(store.clone()));
    let folded = FoldedSessions::new(counted.clone(), store.write_stamp(), Clock::Real);
    folded.rebuild().await.expect("the image loads");
    let begun = folded
        .begin(NewSession {
            bot: jojobot_domain::memory::EntityId("bot:gamma".into()),
            sid: Sid("s001".into()),
            focus: "reading the hand-off".into(),
            started_at: jiff::Timestamp::from_second(1_780_000_000).expect("a valid instant"),
            timezone: None,
            started_on: None,
            id: None,
            key_hash: None,
        })
        .await
        .expect("the begin lands");

    counted.calls.hang_after_next("append");
    let waited = crate::fold_dropped_tests::cancelled_after_commit(
        counted.calls.hung(),
        folded.append(
            &begun.id,
            NewEntry::manual(
                "written, then the caller left",
                jiff::Timestamp::from_second(1_780_000_100).expect("a valid instant"),
                None,
            ),
        ),
    )
    .await;
    assert!(waited.is_err(), "the append is cancelled: {waited:?}");
    counted.calls.release_hung();
    folded.wait_for_writes().await;
    let in_store = store
        .read_session(&begun.id)
        .await
        .expect("the store answers");
    assert_eq!(
        in_store.entries.len(),
        1,
        "the append committed in the store"
    );

    let in_image = folded
        .read_session(&begun.id)
        .await
        .expect("the image answers");
    assert_eq!(
        in_image.entries, in_store.entries,
        "the image misses a committed append"
    );
}
