//! **The mention step in `Writes`, over the seam's port.** A write that holds a log
//! resolves what a text names once, over the claims State, as the `Mentioning` wrapper
//! does over a store: no `Memory` stands behind the handle, so nothing else could have.

use std::sync::Arc;

use jojobot_domain::clock::Clock;
use jojobot_domain::log::claims::{Writes, job};
use jojobot_domain::log::testing::InMemoryLog;
use jojobot_domain::memory::mention::MARK;
use jojobot_domain::memory::{EntityId, Guarded, NewFact};

use super::Seam;
use super::logstore_tests::{booted, creating, reads_of};
use crate::ledger_seam::fixtures::at;

/// A seam holding `person:homer` and `person:marge`, and a handle over its port alone.
pub(super) async fn two_people() -> (Arc<Seam>, Writes, EntityId, EntityId) {
    let log = InMemoryLog::default();
    let seam = booted(&log).await;
    for (handle, badge) in [
        ("person:homer", "abc111"),
        ("person:marge", "abc222"),
        ("bot:homer", "abc333"),
    ] {
        seam.submit(vec![], creating(&seam, handle, badge), at(1))
            .await
            .expect("the thing commits");
    }
    let writes = crate::writer::Writer::holding(seam.clone()).writes(Clock::Real);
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
            .document_scan_named(entity, &declared, true)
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
            .document_scan_named(entity, &declared, true)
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

/// A claim about `homer` made through the handle.
async fn captured(writes: &Writes, homer: &EntityId, words: &str) -> jojobot_domain::memory::Fact {
    match writes
        .capture(about(homer, words))
        .await
        .expect("the claim commits")
    {
        Guarded::Written(fact) => fact,
        other => panic!("the claim is admitted: {other:?}"),
    }
}

async fn edited(
    writes: &Writes,
    fact: &jojobot_domain::memory::Fact,
    patch: jojobot_domain::memory::FactPatch,
) -> Guarded<jojobot_domain::memory::Fact> {
    writes
        .update_fact(&fact.address(), patch, &EntityId("bot:homer".into()))
        .await
        .expect("the edit answers")
}

/// **An edit that names a thing stores the mark the thing wears and answers the handle.**
#[tokio::test]
async fn update_fact_through_the_writes_handle_stores_a_mention_as_a_mark_and_answers_the_handle() {
    let (seam, writes, homer, _) = two_people().await;
    let fact = captured(&writes, &homer, "Likes donuts.").await;

    let answered = edited(
        &writes,
        &fact,
        jojobot_domain::memory::FactPatch {
            content: Some("Married to @person:marge.".into()),
            ..Default::default()
        },
    )
    .await;

    let Guarded::Written(stored) = answered else {
        panic!("the edit is admitted: {answered:?}");
    };
    assert_eq!(stored.content, "Married to @person:marge.");
    let held = stored_claims(&seam, &homer);
    assert!(held[0].contains(MARK), "the State holds a mark: {held:?}");
    assert!(!held[0].contains("@person:marge"), "{held:?}");
}

/// **An edit that names nothing blocks and leaves the claim as it was.**
#[tokio::test]
async fn update_fact_through_the_writes_handle_blocks_a_mention_that_names_nothing() {
    let (seam, writes, homer, _) = two_people().await;
    let fact = captured(&writes, &homer, "Likes donuts.").await;

    let answered = edited(
        &writes,
        &fact,
        jojobot_domain::memory::FactPatch {
            content: Some("Knows @person:zeta.".into()),
            ..Default::default()
        },
    )
    .await;

    assert!(matches!(answered, Guarded::Blocked { .. }), "{answered:?}");
    assert_eq!(stored_claims(&seam, &homer), vec!["Likes donuts."]);
}

/// **A find and replace is made over the words a reader is served and keeps the marks
/// the claim holds.** A mention the replacement brings is stored as a mark too.
#[tokio::test]
async fn update_fact_through_the_writes_handle_applies_a_text_edit_over_the_served_words() {
    use jojobot_domain::memory::text_edit::{TextEdit, TextField};
    let (seam, writes, homer, _) = two_people().await;
    let fact = captured(&writes, &homer, "Married to @person:marge.").await;

    let kept = edited(
        &writes,
        &fact,
        jojobot_domain::memory::FactPatch {
            text_edit: Some(TextEdit {
                field: TextField::Content,
                find: "Married".into(),
                replace: "Wed".into(),
            }),
            ..Default::default()
        },
    )
    .await;

    let Guarded::Written(stored) = kept else {
        panic!("the edit is admitted: {kept:?}");
    };
    assert_eq!(stored.content, "Wed to @person:marge.");
    let held = stored_claims(&seam, &homer);
    assert!(
        held[0].starts_with("Wed to") && held[0].contains(MARK),
        "{held:?}"
    );

    let brought = edited(
        &writes,
        &stored,
        jojobot_domain::memory::FactPatch {
            text_edit: Some(TextEdit {
                field: TextField::Content,
                find: "Wed to".into(),
                replace: "Knows @person:homer, wed to".into(),
            }),
            ..Default::default()
        },
    )
    .await;

    let Guarded::Written(brought) = brought else {
        panic!("the second edit is admitted: {brought:?}");
    };
    assert_eq!(
        brought.content,
        "Knows @person:homer, wed to @person:marge."
    );
    let held = stored_claims(&seam, &homer);
    assert_eq!(
        held,
        vec![format!("Knows {MARK}abc111, wed to {MARK}abc222.")],
        "the second replacement is persisted, including both resolved mentions"
    );
    assert!(
        !held[0].contains("@person:homer"),
        "the replacement's mention is stored as a mark: {held:?}"
    );
}

/// **A stored mark the State does not know is refused in every text a caller writes into
/// a claim, and nothing is appended.** The words, the details, the reason of a drop, the
/// first claim of a new thing and the claim written with an edit are each held to it.
#[tokio::test]
async fn a_forged_mark_is_refused_in_every_text_a_claim_carries() {
    use jojobot_domain::memory::{MemoryError, NewEntity};
    let (seam, writes, homer, _) = two_people().await;
    let held = captured(&writes, &homer, "A thought to drop.").await;
    let forged = format!("waits on {MARK}nosuchbadge");
    let refused = |what: &str, outcome: Result<Guarded<()>, MemoryError>| {
        assert!(
            matches!(outcome, Err(MemoryError::InvalidFact(_))),
            "{what} carrying an unknown stored mark is refused: {outcome:?}"
        );
    };

    refused(
        "claim words",
        writes
            .capture(about(&homer, &forged))
            .await
            .map(|_| Guarded::Written(())),
    );
    refused(
        "claim details",
        writes
            .capture(NewFact {
                details: Some(forged.clone()),
                ..about(&homer, "waits")
            })
            .await
            .map(|_| Guarded::Written(())),
    );
    refused(
        "a drop reason",
        writes
            .capture(NewFact {
                drop: Some(held.address()),
                drop_because: Some(forged.clone()),
                ..about(&homer, "a new thought")
            })
            .await
            .map(|_| Guarded::Written(())),
    );
    let created = EntityId("person:bart".into());
    refused(
        "a first claim",
        writes
            .add_entity_with_first_claim(
                NewEntity::new(created.clone(), "Bart", "test"),
                about(&created, &forged),
            )
            .await
            .map(|_| Guarded::Written(())),
    );
    refused(
        "a claim written with an edit",
        writes
            .update_entity_with_claim(
                &homer,
                jojobot_domain::memory::EntityPatch::default(),
                about(&homer, &forged),
            )
            .await
            .map(|_| Guarded::Written(())),
    );
    assert_eq!(
        stored_claims(&seam, &homer).len(),
        1,
        "only the claim held before the refusals is stored, and the dropped one still stands"
    );
    let listed = reads_of(&seam)
        .list_entities(None)
        .await
        .expect("the State reads");
    assert!(
        listed.iter().any(|entity| entity.id == homer),
        "the same listing holds the thing that was there before: {listed:?}"
    );
    assert!(
        listed.iter().all(|entity| entity.id != created),
        "the refused first claim created nothing: {listed:?}"
    );
}

/// **A mark with no badge after it is ordinary text**, and the same sentence written as
/// a handle is stored as the mark the thing wears. Both are the positives the refusals
/// above are measured against.
#[tokio::test]
async fn a_bare_mark_is_text_and_a_handle_beside_it_is_stored_as_a_mark() {
    let (seam, writes, homer, _) = two_people().await;
    let written = captured(&writes, &homer, "mail me @# today, and ask @person:marge.").await;

    assert_eq!(written.content, "mail me @# today, and ask @person:marge.");
    let held = stored_claims(&seam, &homer);
    assert!(
        held[0].contains("mail me @# today"),
        "a bare mark is stored as written: {held:?}"
    );
    assert!(
        held[0].contains(&format!("{MARK}abc222")) && !held[0].contains("@person:marge"),
        "the handle is stored as the mark its thing wears: {held:?}"
    );
}
