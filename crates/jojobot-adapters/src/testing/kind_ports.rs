//! Store-local kind admission through the log handles.
use super::log_harness::LogHarness;
use jojobot_domain::memory::{EntityId, FactAddress, FactId, MemoryError, NewFact};

fn id(handle: &str) -> EntityId {
    EntityId(handle.to_string())
}

/// What a refusal of the kind half is, with the wording left to the display.
#[derive(Debug, PartialEq)]
enum Refusal {
    Never,
    NotDeclared,
    Shape,
    Fine,
}

fn refusal(answer: Result<(), MemoryError>) -> Refusal {
    match answer {
        Ok(()) => Refusal::Fine,
        Err(MemoryError::KindsNeverLoaded { attempted: Some(_) }) => Refusal::Never,
        Err(MemoryError::InvalidSubject(why)) if why.contains("no kind is named") => {
            Refusal::NotDeclared
        }
        Err(MemoryError::InvalidSubject(_)) => Refusal::Shape,
        Err(other) => panic!("not a subject refusal: {other:?}"),
    }
}

fn claim(subject: &str) -> NewFact {
    NewFact::about(id(subject), "a claim", jiff::civil::date(2026, 8, 1))
}

/// Judge PORT: each_verb_family_asks_the_stores_own_kinds.
/// Sabotage: validate capture or archive against the process kinds instead of the State.
#[tokio::test]
async fn each_verb_family_asks_the_stores_own_kinds() {
    let _process = LogHarness::boot(&Default::default(), &[]).await;
    let never_seeded = LogHarness::boot(&Default::default(), &[]).await;
    never_seeded.declare_only_these_kinds(&[]).await;
    let sloths = LogHarness::boot(&Default::default(), &[]).await;
    sloths.declare_only_these_kinds(&["sloth"]).await;

    // A claim written.
    assert_eq!(
        refusal(
            never_seeded
                .writes
                .capture(claim("person:homer"))
                .await
                .map(drop)
        ),
        Refusal::Never
    );
    assert_eq!(
        refusal(sloths.writes.capture(claim("walrus:tusky")).await.map(drop)),
        Refusal::NotDeclared
    );
    // An entity written.
    assert_eq!(
        refusal(
            never_seeded
                .writes
                .archive_entity(&id("person:homer"), "done", None)
                .await
                .map(drop)
        ),
        Refusal::Never
    );
    assert_eq!(
        refusal(
            sloths
                .writes
                .archive_entity(&id("walrus:tusky"), "done", None)
                .await
                .map(drop)
        ),
        Refusal::NotDeclared
    );
    // A read.
    let address = |handle: &str| FactAddress::new(id(handle), FactId("f1".into()));
    assert_eq!(
        refusal(
            never_seeded
                .reads
                .built_on(&address("person:homer"))
                .await
                .map(drop)
        ),
        Refusal::Never
    );
    assert_eq!(
        refusal(
            sloths
                .reads
                .built_on(&address("walrus:tusky"))
                .await
                .map(drop)
        ),
        Refusal::NotDeclared
    );
    // And a declared kind gets past the kind check to the next refusal.
    assert!(matches!(
        sloths
            .writes
            .archive_entity(&id("sloth:slow"), "done", None)
            .await,
        Err(MemoryError::UnknownEntity { .. })
    ));
}
