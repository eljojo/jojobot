use super::*;
use crate::harness::*;
use crate::memory::testing::*;
use jojobot_domain::testing::*;
use serde_json::json;

/// The refusal of `new` by the job every capture runs under, with nothing saved.
async fn refused_for_size(jojobot: &Jojobot, new: NewFact) -> Option<MemoryError> {
    let by = jojobot_domain::actor::Actor::Operator;
    let job = jojobot.capture_job(&by, Default::default());
    let checked = jojobot.writes.check_capture(new);
    jojobot_domain::log::claims::job::within(job, checked)
        .await
        .err()
}

/// The current and former names must face the same size guard, while a small
/// claim through the former name still lands on the renamed thing.
#[tokio::test]
async fn a_claim_through_a_former_handle_is_measured_before_capture() {
    let jojobot = handler();
    ensure(&jojobot, "person:alpha").await;
    let renamed = json_of(
        &jojobot
            .call(
                "rename_entity",
                json!({"handle": "person:alpha","to": "person:beta","sid": TEST_SID}),
            )
            .await
            .expect("rename answers"),
    );
    assert_ne!(renamed["status"], "blocked", "{renamed}");

    let small = json_of(
        &jojobot
            .call("capture", capture_args("person:alpha", "fits after rename"))
            .await
            .expect("capture answers"),
    );
    assert_ne!(small["status"], "blocked", "{small}");
    let current = EntityId("person:beta".into());
    let before = jojobot.reads.recall(&current).expect("claims read");
    assert!(
        before
            .iter()
            .any(|fact| fact.content == "fits after rename")
    );

    // The content alone spends the whole answer ceiling, before the row,
    // stamp and envelope which a whole record must also carry.
    let over = "x".repeat(jojobot_domain::text::ANSWER_CEILING);
    for subject in ["person:beta", "person:alpha"] {
        let refused = json_of(
            &jojobot
                .call("capture", capture_args(subject, &over))
                .await
                .expect("a refusal is an answer"),
        );
        assert_eq!(
            refused["status"], "blocked",
            "over-ceiling claim through {subject}"
        );
        assert_eq!(refused["wrote"], false, "{subject}: {refused}");
        assert_eq!(
            refused["refusal_code"], "ClaimTooLarge",
            "{subject}: {refused}"
        );
        assert_eq!(refused["what_is_over"], "the claim", "{subject}: {refused}");
    }
    let after = jojobot.reads.recall(&current).expect("claims read");
    assert_eq!(after, before, "neither oversized capture wrote a record");
}

/// **A claim through a shorter former handle is measured under the current one.**
/// A read serves the record under the thing's current handle, in its address and
/// its subject, so a record written through a shorter former spelling grows by
/// twice the difference once served. The boundary is found by asking the guard
/// itself, not by guessing a length: the longest content the current handle
/// admits is admitted through the former one, and one character more is refused
/// through both.
#[tokio::test]
async fn a_claim_through_a_shorter_former_handle_meets_the_room_of_the_current_one() {
    let jojobot = handler();
    ensure(&jojobot, "person:mu").await;
    let renamed = json_of(
        &jojobot
            .call(
                "rename_entity",
                json!({"handle": "person:mu","to": "person:epsilon","sid": TEST_SID}),
            )
            .await
            .expect("rename answers"),
    );
    assert_ne!(renamed["status"], "blocked", "{renamed}");

    let over = |subject: &'static str, length: usize| {
        let jojobot = &jojobot;
        async move {
            let new = build_new_fact(
                EntityId(subject.into()),
                "x".repeat(length),
                jiff::civil::date(2026, 11, 7),
            );
            refused_for_size(jojobot, new).await.is_some()
        }
    };
    // The longest content the current handle admits, found by halving.
    let (mut fits, mut over_by) = (1_usize, jojobot_domain::text::ANSWER_CEILING + 64);
    assert!(
        !over("person:epsilon", fits).await,
        "a claim of one letter fits"
    );
    assert!(
        over("person:epsilon", over_by).await,
        "a huge claim does not"
    );
    while over_by - fits > 1 {
        let middle = (fits + over_by) / 2;
        if over("person:epsilon", middle).await {
            over_by = middle;
        } else {
            fits = middle;
        }
    }
    assert!(
        !over("person:mu", fits).await,
        "the boundary fits through the former handle"
    );
    assert!(
        over("person:epsilon", fits + 1).await,
        "one more is refused through the current handle"
    );
    assert!(
        over("person:mu", fits + 1).await,
        "and through the former one: both spellings are one thing, served under the current handle"
    );
}

/// **A claim for a thing the State cannot read is refused with the read's own
/// error, and never passes in silence** (rule 130). A thing whose merge chain is
/// damaged is served by no read; a guard that takes that failed read for a thing it
/// cannot find lets an oversized claim in, unmeasured.
#[tokio::test]
async fn a_claim_for_a_thing_the_state_cannot_read_is_not_waved_through() {
    let (jojobot, served) = crate::harness::handler_staged();
    ensure(&jojobot, "person:milhouse").await;
    served.damage_the_merge_chain_of("person:milhouse");
    let huge = build_new_fact(
        EntityId("person:milhouse".into()),
        "x".repeat(jojobot_domain::text::ANSWER_CEILING + 64),
        jiff::civil::date(2026, 11, 7),
    );
    let refused = refused_for_size(&jojobot, huge).await;
    assert!(
        matches!(refused, Some(MemoryError::StoredDamage { .. })),
        "the guard did not refuse over a thing it could not read: {refused:?}"
    );
}

/// **Merging a duplicate that is already folded away reaches the merge's own refusal**,
/// as it did before the size guard read through the Reads handle: the answer is the
/// blocked body that says the duplicate is gone, not a store error from a guard.
#[tokio::test]
async fn a_merge_of_an_already_folded_duplicate_answers_the_merges_own_refusal() {
    let jojobot = handler();
    ensure(&jojobot, "person:nelson").await;
    ensure(&jojobot, "person:milhouse").await;
    let merge = || {
        jojobot.call(
            "merge_entities",
            json!({"duplicate": "person:nelson","survivor": "person:milhouse","sid": TEST_SID}),
        )
    };
    let first = json_of(&merge().await.expect("the first merge answers"));
    assert_ne!(first["status"], "blocked", "{first}");
    let again = json_of(
        &merge()
            .await
            .expect("a folded duplicate is an answer, not a protocol failure"),
    );
    assert_eq!(again["status"], "blocked", "{again}");
    assert_eq!(again["attempted"], "person:nelson", "{again}");
}

/// **The room of a thing a document is put on follows the same two answers**: an
/// outage is the error the put refuses with, and a read the State does not serve
/// leaves the sections unsplit, as before.
#[tokio::test]
async fn the_room_for_a_documents_sections_refuses_over_an_outage_and_passes_an_unserved_read() {
    let jojobot = handler();
    ensure(&jojobot, "document:homer").await;
    let id = EntityId("document:homer".into());
    let reads_over = |error: MemoryError| {
        jojobot
            .clone()
            .with_reads(jojobot_domain::log::claims::Reads::new(
                jojobot
                    .reads
                    .claims_lender()
                    .expect("the fake lends a State"),
                std::sync::Arc::new(move || Err(error.clone())),
            ))
    };
    let down = reads_over(MemoryError::Store("the rail is uncertain".into()));
    assert!(
        matches!(down.room_for_records(&id).await, Err(MemoryError::Store(_))),
        "an outage left the room unmeasured"
    );
}
