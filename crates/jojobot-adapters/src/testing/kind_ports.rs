//! Store-local kind admission through the log handles.
use super::log_harness::LogHarness;
use jojobot_domain::memory::{EntityId, MemoryError, NewFact};
use jojobot_domain::testing::*;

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
    build_new_fact(id(subject), "a claim", jiff::civil::date(2026, 8, 1))
}

/// Judge PORT: each_verb_family_asks_the_stores_own_kinds.
/// The built_on assertions are omitted: judge row f304 retires that read's old kind gate.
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
    // And a declared kind gets past the kind check to the next refusal.
    assert!(matches!(
        sloths
            .writes
            .archive_entity(&id("sloth:slow"), "done", None)
            .await,
        Err(MemoryError::UnknownEntity { .. })
    ));
}

/// Judge PORT: two_fakes_each_see_only_the_kinds_they_declare, over two log worlds.
/// **Each store answers for the kinds its own State declares.** Two worlds in one process hold
/// different kinds. A claim naming the kind of its own world gets past the kind check to the next
/// refusal, a claim naming the other world's kind is refused for the kind, and the refusal names
/// only the kinds of the world that refuses. A set shared by the process would accept both or
/// neither.
/// Sabotage: skip the kind check of a capture.
#[tokio::test]
async fn two_logs_each_see_only_the_kinds_they_declare() {
    let sloths = LogHarness::boot(&Default::default(), &[]).await;
    sloths.declare_only_these_kinds(&["sloth"]).await;
    let walruses = LogHarness::boot(&Default::default(), &[]).await;
    walruses.declare_only_these_kinds(&["walrus"]).await;

    for (world, own, other) in [
        (&sloths, "sloth:slow", "walrus:tusky"),
        (&walruses, "walrus:tusky", "sloth:slow"),
    ] {
        let own_answer = world.writes.capture(claim(own)).await;
        assert!(
            matches!(
                own_answer,
                Ok(jojobot_domain::memory::Guarded::Blocked { .. })
            ),
            "a kind the world declares gets past the kind check to the next refusal: {own_answer:?}"
        );
        let Err(MemoryError::InvalidSubject(said)) = world.writes.capture(claim(other)).await
        else {
            panic!("a world refuses a kind only the other world declares: {other}");
        };
        let (own_kind, other_kind) = (
            own.split(':').next().expect("a kind"),
            other.split(':').next().expect("a kind"),
        );
        assert!(
            said.contains("no kind is named") && said.contains(&format!("'{other_kind}'")),
            "the refusal is the kind's: {said}"
        );
        assert!(
            said.ends_with(&format!("The kinds here are: {own_kind}")),
            "the refusal names the world's own kinds and no other: {said}"
        );
    }
}
