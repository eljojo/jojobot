//! **The mention step in `Writes`, over the seam's port.** A write that holds a log
//! resolves what a text names once, over the claims State, as the `Mentioning` wrapper
//! does over a store: no `Memory` stands behind the handle, so nothing else could have.

use std::sync::Arc;

use jojobot_domain::clock::Clock;
use jojobot_domain::log::claims::{Writes, job};
use jojobot_domain::log::testing::InMemoryLog;
use jojobot_domain::memory::kinds;
use jojobot_domain::memory::mention::MARK;
use jojobot_domain::memory::{EntityId, Guarded, NewFact};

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

/// The claims on `entity` as the State stores them, with no render over them.
fn stored_claims(seam: &Seam, entity: &EntityId) -> Vec<String> {
    seam.read_claims(|state| {
        let declared = state.declared_types();
        state
            .document_scan_named(entity, &declared)
            .expect("the thing has a document")
            .facts
            .into_iter()
            .map(|fact| fact.content)
            .collect()
    })
}

fn about(entity: &EntityId, words: &str) -> NewFact {
    NewFact::about(entity.clone(), words, jiff::civil::date(2026, 11, 1))
}

/// **A claim that names a thing is stored as the mark the thing wears and answered as
/// the handle the author wrote.**
#[tokio::test]
async fn capture_through_the_writes_handle_stores_a_mention_as_a_mark_and_answers_the_handle() {
    let (seam, writes, homer, _) = two_people().await;

    let written = writes
        .capture(about(&homer, "Married to @person:marge."))
        .await
        .expect("the claim commits");

    let Guarded::Written(fact) = written else {
        panic!("the claim is admitted: {written:?}");
    };
    assert_eq!(fact.content, "Married to @person:marge.");
    let stored = stored_claims(&seam, &homer);
    assert_eq!(stored.len(), 1, "{stored:?}");
    assert!(
        stored[0].contains(MARK),
        "the State holds a mark: {stored:?}"
    );
    assert!(
        !stored[0].contains("@person:marge"),
        "no spelling is stored: {stored:?}"
    );
}

/// **A mention that names nothing blocks the claim and writes nothing.**
#[tokio::test]
async fn capture_through_the_writes_handle_blocks_a_mention_that_names_nothing() {
    let (seam, writes, homer, _) = two_people().await;

    let written = writes
        .capture(about(&homer, "Knows @person:zeta."))
        .await
        .expect("a block is an answer");

    assert!(matches!(written, Guarded::Blocked { .. }), "{written:?}");
    assert!(stored_claims(&seam, &homer).is_empty());
}

/// **A group of claims resolves each one's mentions and answers them rendered.**
#[tokio::test]
async fn capture_many_through_the_writes_handle_stores_marks_and_answers_handles() {
    let (seam, writes, homer, _) = two_people().await;

    let written = job::within(
        jojobot_domain::log::claims::capture_write::jobless_job(
            &jojobot_domain::actor::Actor::Operator,
        ),
        writes.capture_many(
            vec![
                about(&homer, "Married to @person:marge."),
                about(&homer, "Plain words."),
            ],
            std::collections::BTreeMap::new(),
        ),
    )
    .await
    .expect("the group commits");

    let Guarded::Written(facts) = written else {
        panic!("the group is admitted: {written:?}");
    };
    assert_eq!(facts[0].content, "Married to @person:marge.");
    let stored = stored_claims(&seam, &homer);
    assert!(
        stored.iter().any(|content| content.contains(MARK)),
        "{stored:?}"
    );
}

/// The reason a thing was archived for, as the State stores it with no render over it.
fn stored_reason(seam: &Seam, entity: &EntityId) -> String {
    seam.read_claims(|state| {
        state
            .listing()
            .into_iter()
            .find(|row| &row.id == entity)
            .and_then(|row| row.archived)
            .expect("the thing is archived")
            .reason
    })
}

/// **A reason that names a thing is stored as the mark the thing wears, answered as the
/// handle the author wrote, and answered so again when the thing is restored.**
#[tokio::test]
async fn archive_and_restore_through_the_writes_handle_resolve_a_mention_in_the_reason() {
    let (seam, writes, homer, _) = two_people().await;

    let archived = writes
        .archive_entity(&homer, "a duplicate of @person:marge", None)
        .await
        .expect("the archive commits");

    assert_eq!(
        archived.archived.as_ref().map(|a| a.reason.as_str()),
        Some("a duplicate of @person:marge")
    );
    let stored = stored_reason(&seam, &homer);
    assert!(stored.contains(MARK), "the State holds a mark: {stored}");
    assert!(!stored.contains("@person:marge"), "{stored}");

    let (_, was, _) = writes
        .restore_entity(&homer, None, None)
        .await
        .expect("the restore commits");
    assert_eq!(was.reason, "a duplicate of @person:marge");
}

/// **A stored mark that names nothing is refused in a reason, and nothing is archived.**
#[tokio::test]
async fn archive_through_the_writes_handle_refuses_a_forged_mark_in_the_reason() {
    let (seam, writes, homer, _) = two_people().await;
    let forged = format!("because {MARK}nosuchbadge");

    let refused = writes.archive_entity(&homer, &forged, None).await;

    assert!(refused.is_err(), "{refused:?}");
    let listed = seam.read_claims(|state| state.listing());
    assert!(
        listed
            .iter()
            .any(|row| row.id == homer && row.archived.is_none()),
        "the thing was not archived"
    );
}
