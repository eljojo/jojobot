//! **A mention that names nothing is refused on every verb that takes text, and nothing is
//! written**: a capture and an edit of the claim and of its nuance, and the reason of a
//! retraction and of a merge. Paired with the write that must still land.

use jiff::civil::date;
use jojobot_domain::memory::{
    EntityId, FactPatch, FactStatus, Guarded, MemoryError, NewEntity, NewFact,
};

use super::{add, capture, ensure, other_caller, raw, raw_count, world};

/// 🚨 **`retract` and `merge` screen their reason exactly as `capture` and `update_fact` screen
/// their content and nuance**: a mention naming nothing is refused as an unknown entity, and
/// nothing is written. Paired with the write that must still land, on both verbs, or a build
/// refusing every reason with an `@` in it passes half of this.
#[tokio::test]
async fn retract_and_merge_screen_their_reason_and_write_nothing_on_a_miss() {
    let harness = world().await;
    let author = EntityId::person("person:contract-refscreen-author");
    ensure(&harness, &author).await;
    let claim = capture(
        &harness,
        NewFact::about(author.clone(), "stands until retracted", date(2026, 4, 22)),
    )
    .await;

    let refused = harness
        .writes
        .retract(
            &claim.address(),
            Some("named @person:contract-mention-nobody"),
            date(2026, 4, 23),
            &other_caller(),
            None,
        )
        .await;
    match refused {
        Err(MemoryError::UnknownEntity { attempted, .. }) => assert_eq!(
            attempted, "person:contract-mention-nobody",
            "the refusal names the mention that could not be followed",
        ),
        other => panic!("a retraction reason naming something absent was not refused: {other:?}"),
    }
    assert_eq!(
        raw(&harness, &claim.address()).status,
        FactStatus::Active,
        "the refused retraction still landed",
    );

    let landed = harness
        .writes
        .retract(
            &claim.address(),
            Some("named @person:contract-refscreen-author"),
            date(2026, 4, 23),
            &other_caller(),
            None,
        )
        .await
        .expect("a retraction reason naming something real is not refused");
    assert!(
        landed
            .record
            .content
            .contains("person:contract-refscreen-author"),
        "the retraction's own account did not read back the mention it named: {:?}",
        landed.record,
    );

    // The same rule, over merge, with its own pair of entities.
    let folded = EntityId::person("person:contract-refscreen-duplicate");
    let survivor = EntityId::person("person:contract-refscreen-survivor");
    add(
        &harness,
        NewEntity::new(folded.clone(), "Ref Screen Duplicate", "the roster"),
    )
    .await;
    add(
        &harness,
        NewEntity::new(survivor.clone(), "Ref Screen Survivor", "the roster"),
    )
    .await;
    let refused = harness
        .writes
        .merge(
            &folded,
            &survivor,
            Some("named @person:contract-mention-nobody"),
            date(2026, 4, 23),
            &other_caller(),
            None,
        )
        .await;
    assert!(
        matches!(refused, Err(MemoryError::UnknownEntity { .. })),
        "a merge reason naming something absent was not refused: {refused:?}",
    );
    let still_two = harness
        .reads
        .list_entities(None)
        .await
        .expect("the State answers")
        .into_iter()
        .find(|e| e.id == folded)
        .expect("the duplicate is still there")
        .merged_into
        .is_none();
    assert!(still_two, "the refused merge folded the duplicate anyway");

    let landed = harness
        .writes
        .merge(
            &folded,
            &survivor,
            Some("named @person:contract-refscreen-survivor"),
            date(2026, 4, 24),
            &other_caller(),
            None,
        )
        .await
        .expect("a merge reason naming something real is not refused");
    assert!(
        landed
            .record
            .content
            .contains("person:contract-refscreen-survivor"),
        "the merge's own account did not read back the mention it named: {:?}",
        landed.record,
    );
}

/// 🚨 **A mention naming nothing is refused, and nothing is written**: the rule an edge's
/// object and a record's refs already face. The claim and the nuance are two lines of the
/// same guard, so each is refused on its own, and an edit names entities exactly as a capture
/// does. Paired with the write that must still land.
#[tokio::test]
async fn a_mention_naming_nothing_is_refused_and_writes_nothing() {
    let harness = world().await;
    let author = EntityId::person("person:contract-mention-typist");
    ensure(&harness, &author).await;
    let before = raw_count(&harness, &author).await;

    for fact in [
        NewFact::about(
            author.clone(),
            "the note named @person:contract-mention-nobody",
            date(2026, 4, 18),
        ),
        NewFact {
            details: Some("named @person:contract-mention-nobody underneath".into()),
            ..NewFact::about(author.clone(), "the note said nothing", date(2026, 4, 18))
        },
    ] {
        let refused = harness
            .writes
            .capture(fact)
            .await
            .expect("a refusal is an answer rather than an error");
        match &refused {
            Guarded::Blocked { attempted, .. } => assert_eq!(
                attempted.as_str(),
                "person:contract-mention-nobody",
                "the refusal names the mention that could not be followed",
            ),
            Guarded::Written(written) => panic!(
                "a claim naming something that is not there was stored: {}",
                written.content
            ),
        }
    }
    assert_eq!(
        raw_count(&harness, &author).await,
        before,
        "the refused write left a record behind",
    );

    let standing = capture(
        &harness,
        NewFact::about(author.clone(), "kept the books", date(2026, 4, 18)),
    )
    .await;
    for patch in [
        FactPatch {
            content: Some("kept the books for @person:contract-mention-nobody".into()),
            ..Default::default()
        },
        FactPatch {
            details: Some("for @person:contract-mention-nobody".into()),
            ..Default::default()
        },
    ] {
        let refused = harness
            .writes
            .update_fact(&standing.address(), patch, &other_caller())
            .await
            .expect("a refusal is an answer rather than an error");
        match &refused {
            Guarded::Blocked { attempted, .. } => assert_eq!(
                attempted.as_str(),
                "person:contract-mention-nobody",
                "the refused edit names the mention that could not be followed",
            ),
            Guarded::Written(written) => panic!(
                "an edit naming something that is not there was stored: {}",
                written.content
            ),
        }
    }
    assert_eq!(
        raw(&harness, &standing.address()).content,
        "kept the books",
        "the refused edit rewrote the claim anyway",
    );

    let landed = capture(
        &harness,
        NewFact::about(
            author.clone(),
            "the note named @person:contract-mention-typist",
            date(2026, 4, 18),
        ),
    )
    .await;
    assert!(
        landed.content.contains("person:contract-mention-typist"),
        "a mention of something that exists is written and read back: {}",
        landed.content,
    );
}
