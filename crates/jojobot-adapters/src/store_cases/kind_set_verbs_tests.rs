//! **The claim and archive verbs ask the kind set the State holds.** The process set is
//! filled with the shipped kinds, so a verb that asked it would refuse the kind the State
//! declares and name the shipped kinds in its refusal.
//!
//! A State with no kind at all answers `KindsNeverLoaded` to a claim and to an archive: the
//! write verbs do not fall back to the kinds the process holds, so `person:homer` is not
//! admitted as if the build's kinds were declared. `add_entity` and `built_on` are not
//! here: a new thing is judged in the claims domain's prepare, and a read decodes.

use jojobot_domain::testing::*;

use jojobot_domain::memory::{EntityId, Guarded, MemoryError};

use crate::testing::log_harness::LogHarness;

/// A log world whose State declares these kinds and no other.
async fn a_state_of(kinds: &[&str]) -> LogHarness {
    let harness = LogHarness::boot(&Default::default(), &[]).await;
    harness.declare_only_these_kinds(kinds).await;
    harness
}

fn id(handle: &str) -> EntityId {
    EntityId(handle.into())
}

/// What the kind half of a refusal says when the State declares `sloth` and no other kind:
/// it names the State's kinds, not the process's.
fn not_declared(what: &str, answer: Result<(), MemoryError>) {
    assert!(
        matches!(&answer, Err(MemoryError::InvalidSubject(why))
            if why.contains("no kind is named 'walrus'") && why.ends_with("The kinds here are: sloth")),
        "{what}: {answer:?}"
    );
}

#[tokio::test]
async fn each_write_verb_asks_the_kinds_the_state_holds() {
    let world = a_state_of(&["sloth"]).await;
    let sloths = &world.writes;
    let claim =
        |subject: &str| build_new_fact(id(subject), "a claim", jiff::civil::date(2026, 8, 1));

    // A claim written.
    not_declared(
        "capture",
        sloths.capture(claim("walrus:tusky")).await.map(drop),
    );
    // A thing archived.
    not_declared(
        "archive_entity",
        sloths
            .archive_entity(&id("walrus:tusky"), "done", None)
            .await
            .map(drop),
    );
    // And a kind the State declares gets past the kind check to the next refusal.
    assert!(matches!(
        sloths.archive_entity(&id("sloth:slow"), "done", None).await,
        Err(MemoryError::UnknownEntity { .. })
    ));
    assert!(matches!(
        sloths.capture(claim("sloth:slow")).await,
        Ok(Guarded::Blocked { .. }) | Err(MemoryError::UnknownEntity { .. })
    ));
}

/// **A State that declares no kind refuses a claim and an archive as an unseeded store.**
/// The kinds this process holds are not a stand-in: `person:homer` is refused, not admitted.
#[tokio::test]
async fn a_state_with_no_kind_refuses_a_claim_and_an_archive_as_unseeded() {
    let world = a_state_of(&[]).await;
    assert!(
        world.read_claims(|state| state.declared_kinds().is_empty()),
        "the State holds no kind"
    );
    let writes = &world.writes;
    let unseeded = |what: &str, answer: Result<(), MemoryError>| {
        assert!(
            matches!(answer, Err(MemoryError::KindsNeverLoaded { .. })),
            "{what} over a State with no kind says it is unseeded: {answer:?}"
        );
    };
    unseeded(
        "capture",
        writes
            .capture(build_new_fact(
                id("person:homer"),
                "a claim",
                jiff::civil::date(2026, 8, 1),
            ))
            .await
            .map(drop),
    );
    unseeded(
        "archive_entity",
        writes
            .archive_entity(&id("person:homer"), "done", None)
            .await
            .map(drop),
    );
}
