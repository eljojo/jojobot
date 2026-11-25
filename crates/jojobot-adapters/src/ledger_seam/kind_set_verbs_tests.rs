//! **The claim and archive verbs ask the kind set the State holds.** The process set is
//! filled with the shipped kinds, so a verb that asked it would refuse the kind the State
//! declares and name the shipped kinds in its refusal.
//!
//! `add_entity` and `built_on` are not here: a probe over a State declaring `sloth` showed
//! `add_entity` naming the shipped kinds in its refusal, and `built_on` validates its
//! subject against the process set (`reads_handle.rs`). A State with no kind at all answers
//! `capture` and `add_entity` as the shipped kinds would, so `KindsNeverLoaded` is no
//! longer reached over a State.

use std::sync::Arc;

use jojobot_domain::clock::Clock;
use jojobot_domain::log::claims::Writes;
use jojobot_domain::log::claims::import::reconcile_kinds;
use jojobot_domain::log::testing::InMemoryLog;
use jojobot_domain::memory::kinds;
use jojobot_domain::memory::types::Origin;
use jojobot_domain::memory::{EntityId, Guarded, MemoryError, NewFact};

use super::logstore_tests::booted;
use super::{Seam, SeamPort};
use crate::ledger_seam::fixtures::at;

/// A handle over a seam whose State declares `sloth` and no other kind.
async fn a_state_of_sloths() -> Writes {
    kinds::load_shipped();
    let handle = |seam: &Arc<Seam>| Writes::over_log(Arc::new(SeamPort(seam.clone())), Clock::Real);
    let sloths = booted(&InMemoryLog::default()).await;
    let declared = sloths.read_claims(|state| {
        reconcile_kinds(state, &[], &[("sloth".to_string(), Origin::Declared)])
    });
    sloths
        .submit(vec![], declared, at(1))
        .await
        .expect("the kind commits");
    handle(&sloths)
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
    let sloths = a_state_of_sloths().await;
    let claim =
        |subject: &str| NewFact::about(id(subject), "a claim", jiff::civil::date(2026, 8, 1));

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
