use super::*;
use crate::harness::*;
use crate::memory::testing::*;

/// The current and former names must face the same size guard, while a small
/// claim through the former name still lands on the renamed thing.
#[tokio::test]
async fn a_claim_through_a_former_handle_is_measured_before_capture() {
    let jojobot = handler();
    ensure(&jojobot, "person:alpha").await;
    let renamed = json_of(
        &jojobot
            .rename_entity(Parameters(crate::memory::rename_entity::RenameEntityArgs {
                request_id: None,
                handle: "person:alpha".into(),
                to: "person:beta".into(),
                parent: None,
                recorded_at: None,
                override_token: None,
                override_reason: None,
                sid: Some(TEST_SID.into()),
            }))
            .await
            .expect("rename answers"),
    );
    assert_ne!(renamed["status"], "blocked", "{renamed}");

    let small = json_of(
        &jojobot
            .capture(Parameters(capture_args(
                "person:alpha",
                "fits after rename",
            )))
            .await
            .expect("capture answers"),
    );
    assert_ne!(small["status"], "blocked", "{small}");
    let current = EntityId("person:beta".into());
    let before = jojobot.memory.recall(&current).await.expect("claims read");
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
                .capture(Parameters(capture_args(subject, &over)))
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
    let after = jojobot.memory.recall(&current).await.expect("claims read");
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
            .rename_entity(Parameters(crate::memory::rename_entity::RenameEntityArgs {
                request_id: None,
                handle: "person:mu".into(),
                to: "person:epsilon".into(),
                parent: None,
                recorded_at: None,
                override_token: None,
                override_reason: None,
                sid: Some(TEST_SID.into()),
            }))
            .await
            .expect("rename answers"),
    );
    assert_ne!(renamed["status"], "blocked", "{renamed}");

    let over = |subject: &'static str, length: usize| {
        let jojobot = &jojobot;
        async move {
            let new = jojobot_domain::memory::NewFact::about(
                EntityId(subject.into()),
                "x".repeat(length),
                jiff::civil::date(2026, 11, 7),
            );
            jojobot
                .refuses_a_new_claim_too_big_to_read(&new, None)
                .await
                .is_some()
        }
    };
    // The longest content the current handle admits, found by halving.
    let (mut fits, mut over_by) = (0_usize, jojobot_domain::text::ANSWER_CEILING + 64);
    assert!(!over("person:epsilon", fits).await, "an empty claim fits");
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

/// **The size of a claim read from the claims State is the size the store route
/// reads**: the same record, the same thing, the same room.
#[tokio::test]
async fn a_claim_is_measured_from_the_state_as_the_store_measures_it() {
    use jojobot_domain::log::claims::{ClaimEvent, KindId, ObjectBody, State};
    use jojobot_domain::log::{Event, ObjectId};

    let jojobot = handler();
    ensure(&jojobot, "person:alpha").await;
    let id = EntityId("person:alpha".into());
    let entity = jojobot
        .memory
        .scan_entity(&id)
        .await
        .expect("the thing is read")
        .expect("the thing exists")
        .entity
        .expect("the thing has a row");
    let envelope = |payload| Event {
        event_kind: String::new(),
        meaning_version: 1,
        actor: None,
        run: None,
        session_card: None,
        request: None,
        part: None,
        occurred_at: None,
        written_at: None,
        imported_source_time: None,
        payload,
    };
    let state = State::replay(&[
        envelope(ClaimEvent::ObjectCreated {
            object: ObjectId("k1".into()),
            body: ObjectBody {
                kind: KindId(entity.kind.as_token().to_string()),
                parent: None,
                name: entity.name.clone(),
                source: entity.source.clone(),
                aliases: entity.aliases.clone(),
                boot: None,
                metadata: Default::default(),
                archived: false,
                bound_to: None,
            },
        }),
        envelope(ClaimEvent::AddressBound {
            object: ObjectId("k1".into()),
            address: id.0.clone(),
        }),
    ]);

    let now = jojobot.clock().now();
    for content in ["short", &"y".repeat(500)] {
        let new = NewFact::about(id.clone(), content, jiff::civil::date(2026, 4, 19));
        let room = jojobot
            .room_for_records(&id)
            .await
            .expect("the read answers")
            .expect("the thing is measurable");
        let (size, room_for_one) = jojobot.record_size_and_room(&room, &new, 1);
        let measured =
            Jojobot::measure_new_claim(&state, &new, now).expect("the State holds the thing");
        assert_eq!(
            (measured.size, measured.room),
            (size, room_for_one),
            "the State measures {content:?} as the store route does"
        );
        assert_eq!(measured.row, None);
    }
}

/// **A claim through a former handle shorter than the current one is measured as
/// the record the State will serve**, under the current handle: the address and
/// the subject of the served record are spelt with it, so a measure that kept the
/// short spelling understates the record and admits one that is over its room.
#[tokio::test]
async fn a_claim_through_a_shorter_former_handle_is_measured_under_the_current_one() {
    use jojobot_domain::log::claims::{ClaimEvent, KindId, ObjectBody, State};
    use jojobot_domain::log::{Event, ObjectId};

    let jojobot = handler();
    let envelope = |payload| Event {
        event_kind: String::new(),
        meaning_version: 1,
        actor: None,
        run: None,
        session_card: None,
        request: None,
        part: None,
        occurred_at: None,
        written_at: None,
        imported_source_time: None,
        payload,
    };
    let state = State::replay(&[
        envelope(ClaimEvent::ObjectCreated {
            object: ObjectId("k1".into()),
            body: ObjectBody {
                kind: KindId("person".into()),
                parent: None,
                name: "Alpha".into(),
                source: "fixture".into(),
                aliases: Vec::new(),
                boot: None,
                metadata: Default::default(),
                archived: false,
                bound_to: None,
            },
        }),
        envelope(ClaimEvent::AddressBound {
            object: ObjectId("k1".into()),
            address: "person:beta".into(),
        }),
        envelope(ClaimEvent::AddressRetired {
            object: ObjectId("k1".into()),
            address: "person:beta".into(),
            day: jiff::civil::date(2026, 4, 20),
        }),
        envelope(ClaimEvent::AddressBound {
            object: ObjectId("k1".into()),
            address: "person:alpha".into(),
        }),
    ]);
    let now = jojobot.clock().now();
    let about = |subject: &str| {
        NewFact::about(
            EntityId(subject.into()),
            "a claim",
            jiff::civil::date(2026, 4, 19),
        )
    };
    let through_current = Jojobot::measure_new_claim(&state, &about("person:alpha"), now)
        .expect("the State holds the thing");
    let through_former = Jojobot::measure_new_claim(&state, &about("person:beta"), now)
        .expect("the State resolves the former handle");
    assert_eq!(
        through_former.size, through_current.size,
        "the record is served under the current handle, whichever the caller typed"
    );
}

/// **A claim for a thing the State cannot read is refused with the read's own
/// error, and never passes in silence** (rule 130). A thing whose merge chain is
/// damaged is served by no read; a guard that takes that failed read for a thing it
/// cannot find lets an oversized claim in, unmeasured.
#[tokio::test]
async fn a_claim_for_a_thing_the_state_cannot_read_is_not_waved_through() {
    let memory = std::sync::Arc::new(jojobot_domain::memory::testing::InMemoryMemory::seeded());
    let jojobot = handler_over(memory.clone());
    ensure(&jojobot, "person:milhouse").await;
    memory.damage_the_merge_chain_of(&EntityId("person:milhouse".into()));
    let huge = jojobot_domain::memory::NewFact::about(
        EntityId("person:milhouse".into()),
        "x".repeat(jojobot_domain::text::ANSWER_CEILING + 64),
        jiff::civil::date(2026, 11, 7),
    );
    let refused = jojobot
        .refuses_a_new_claim_too_big_to_read(&huge, None)
        .await;
    assert!(
        matches!(refused, Some(MemoryError::StoredDamage { .. })),
        "the guard did not refuse over a thing it could not read: {refused:?}"
    );
}

/// **A read the State does not serve does not refuse a write; an outage does.** A
/// `StateDeclines` says this read does not serve this thing (a mention of a member of a
/// merged or archived collection, a merged chain), as the port always could; the size
/// guards of a claim, an edit and a relabelling let such a write pass. The same guards
/// refuse over an outage (`Store`), with its own error.
#[tokio::test]
async fn a_read_the_state_does_not_serve_passes_the_size_guards_and_an_outage_refuses() {
    let jojobot = handler();
    ensure(&jojobot, "person:milhouse").await;
    let said = capture_ok(&jojobot, capture_args("person:milhouse", "plays chess")).await;
    let address = FactAddress::new(
        EntityId("person:milhouse".into()),
        jojobot_domain::memory::FactId(
            address_of(&said)
                .rsplit('#')
                .next()
                .unwrap_or_default()
                .into(),
        ),
    );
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
    let huge = "x".repeat(jojobot_domain::text::ANSWER_CEILING + 64);
    let new = jojobot_domain::memory::NewFact::about(
        EntityId("person:milhouse".into()),
        huge.clone(),
        jiff::civil::date(2026, 11, 7),
    );
    let edit = jojobot_domain::memory::FactPatch {
        content: Some(huge.clone()),
        ..Default::default()
    };
    let relabel = jojobot_domain::memory::EntityPatch {
        name: Some(huge),
        ..Default::default()
    };
    let milhouse = EntityId("person:milhouse".into());

    let declining = reads_over(MemoryError::StateDeclines(
        "a numbered address through a merged or archived collection".into(),
    ));
    assert!(
        declining
            .refuses_a_new_claim_too_big_to_read(&new, None)
            .await
            .is_none(),
        "a read the State does not serve refused a new claim"
    );
    assert!(
        declining
            .refuses_an_edit_too_big_to_read(&address, &edit)
            .await
            .is_none(),
        "a read the State does not serve refused an edit"
    );
    assert!(
        declining
            .refuses_a_relabelling_too_big_to_read(&milhouse, &relabel)
            .await
            .is_none(),
        "a read the State does not serve refused a relabelling"
    );

    let down = reads_over(MemoryError::Store("the rail is uncertain".into()));
    assert!(
        matches!(
            down.refuses_a_new_claim_too_big_to_read(&new, None).await,
            Some(MemoryError::Store(_))
        ),
        "an outage did not refuse a new claim"
    );
    assert!(
        matches!(
            down.refuses_an_edit_too_big_to_read(&address, &edit).await,
            Some(MemoryError::Store(_))
        ),
        "an outage did not refuse an edit"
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
        jojobot.merge_entities(Parameters(crate::memory::merge_entities::MergeArgs {
            request_id: None,
            duplicate: "person:nelson".into(),
            survivor: "person:milhouse".into(),
            reason: None,
            recorded_at: None,
            sid: Some(TEST_SID.into()),
        }))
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
    let declining = reads_over(MemoryError::StateDeclines(
        "a numbered address through a merged or archived collection".into(),
    ));
    assert!(
        matches!(declining.room_for_records(&id).await, Ok(None)),
        "a read the State does not serve refused the room"
    );
}
