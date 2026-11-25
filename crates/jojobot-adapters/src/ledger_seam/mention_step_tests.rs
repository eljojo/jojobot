//! **The mention step in `Writes`, over the seam's port.** A write that holds a log
//! resolves what a text names once, over the claims State, as the `Mentioning` wrapper
//! does over a store: no `Memory` stands behind the handle, so nothing else could have.

use std::sync::Arc;

use jojobot_domain::clock::Clock;
use jojobot_domain::log::claims::Writes;
use jojobot_domain::log::testing::InMemoryLog;
use jojobot_domain::memory::EntityId;
use jojobot_domain::memory::kinds;
use jojobot_domain::memory::mention::MARK;

use super::logstore_tests::{booted, creating, reads_of};
use super::{Seam, SeamPort};
use crate::ledger_seam::fixtures::at;

/// A seam holding `person:homer` and `person:marge`, and a handle over its port alone.
async fn two_people() -> (Arc<Seam>, Writes, EntityId, EntityId) {
    kinds::load_shipped();
    let log = InMemoryLog::default();
    let seam = booted(&log).await;
    for (handle, badge) in [("person:homer", "abc111"), ("person:marge", "abc222")] {
        seam.submit(vec![], creating(&seam, handle, badge), at(1))
            .await
            .expect("the thing commits");
    }
    let writes = Writes::over_log(Arc::new(SeamPort(seam.clone())), Clock::Real);
    (
        seam,
        writes,
        EntityId("person:homer".into()),
        EntityId("person:marge".into()),
    )
}

/// The page as the State stores it, with no render over it.
fn stored_page(seam: &Seam, entity: &EntityId) -> String {
    seam.read_claims(|state| {
        let declared = state.declared_types();
        state
            .document_scan_named(entity, &declared)
            .expect("the thing has a document")
            .prose
    })
}

/// **A page that names a thing is stored as the mark the thing wears and answered as
/// the handle the author wrote.**
#[tokio::test]
async fn set_prose_through_the_writes_handle_stores_a_mention_as_a_mark_and_answers_the_handle() {
    let (seam, writes, homer, _) = two_people().await;
    let reads = reads_of(&seam);

    let answered = writes
        .set_prose(&homer, "Married to @person:marge.", None)
        .await
        .expect("the page commits");

    assert_eq!(answered, "Married to @person:marge.");
    let stored = stored_page(&seam, &homer);
    assert!(
        stored.contains(MARK),
        "the State holds the mark the thing wears, not the spelling: {stored}"
    );
    assert!(
        !stored.contains("@person:marge"),
        "no spelling is stored: {stored}"
    );
    let served = reads
        .scan_entity(&homer)
        .await
        .expect("the State reads")
        .expect("a document")
        .prose;
    assert_eq!(served, "Married to @person:marge.");
}

/// **A stored mark naming nothing the State knows is refused, and nothing is appended.**
#[tokio::test]
async fn set_prose_through_the_writes_handle_refuses_a_forged_mark() {
    let (seam, writes, homer, _) = two_people().await;
    let forged = format!("A page with {MARK}nosuchbadge in it.");

    let refused = writes.set_prose(&homer, &forged, None).await;

    assert!(refused.is_err(), "{refused:?}");
    assert_eq!(stored_page(&seam, &homer), "", "the page was not written");
}

/// **A text that names nothing asks the State nothing and is stored as written.**
#[tokio::test]
async fn set_prose_through_the_writes_handle_stores_plain_words_as_written() {
    let (seam, writes, homer, _) = two_people().await;

    writes
        .set_prose(&homer, "Keeps bees.", None)
        .await
        .expect("the page commits");

    assert_eq!(stored_page(&seam, &homer), "Keeps bees.");
}
