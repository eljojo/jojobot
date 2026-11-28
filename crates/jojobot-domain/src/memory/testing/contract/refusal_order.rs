//! **Which refusal wins when a capture carries two faults.** The faults here are
//! names that no entity answers to: the subject, the edge's object, a ref and the
//! value of a reference-typed field. The store judges them in one order and a
//! caller is told the first miss, so a caller that fixes the named handle and
//! sends the call again meets the next.
//!
//! The decided order is the real store's: subject, edge, refs, reference fields.
//! The pairs where both stores already hold it are run by both. **A pair where the
//! fake judges in another order is run against the real store only**, and its doc
//! names the fake's run as the one that reddens until the admission moves.
//!
//! Run by one test of each store, not listed with the contract, so the contract's
//! file keeps its size.

use super::support::ensure;
use super::*;
use crate::memory::testing::LogMemory;

/// The handle a capture's refusal says missed, or a panic naming what came back.
async fn missed(store: &LogMemory, fact: NewFact) -> String {
    match store.capture(fact).await {
        Ok(Guarded::Blocked { attempted, .. }) => attempted.to_string(),
        other => panic!("a capture naming nobody must be blocked, got {other:?}"),
    }
}

/// The subject the malformed write is about, which nobody holds.
pub const MALFORMED_SUBJECT: &str = "thing:contract-order-malformed-subject";

/// The capture of a setting with no value on a subject nobody holds: the fault of
/// the write and the missing subject, in one call. Each store's answer to it is
/// pinned where the store is tested.
pub async fn a_setting_with_no_value_on_a_missing_subject(
    store: &LogMemory,
) -> Result<Guarded<Fact>, MemoryError> {
    let fact = NewFact {
        sets: ["contract_order_setting".to_string()].into(),
        ..NewFact::about(
            EntityId(MALFORMED_SUBJECT.into()),
            "a malformed write on nobody",
            date(2026, 7, 1),
        )
    };
    store.capture(fact).await
}

/// **A malformed write is refused before a missing subject is named.** A setting
/// that has no value is a fault of the write alone, and it is judged first, so the
/// answer is the refusal of the write and not a request to create the subject.
/// **The real store judges the subject first and answers `Blocked`**, so this case
/// reddens against it until the admission moves, and only the fake runs it.
pub async fn a_setting_with_no_value_is_refused_before_a_missing_subject(store: &LogMemory) {
    match a_setting_with_no_value_on_a_missing_subject(store).await {
        Err(MemoryError::InvalidFact(_)) => {}
        other => panic!("a malformed write is refused before the subject is judged, got {other:?}"),
    }
}

/// **The subject is judged before the edge's object.** Both name nobody; the
/// answer names the subject.
pub async fn a_missing_subject_is_refused_before_a_missing_edge_object(store: &LogMemory) {
    let fact = NewFact {
        edge: Some(Edge::new(
            EdgeShape::Location,
            EntityId("place:contract-order-no-place".into()),
        )),
        ..NewFact::about(
            EntityId("thing:contract-order-no-subject".into()),
            "two names that miss",
            date(2026, 7, 1),
        )
    };
    assert_eq!(
        missed(store, fact).await,
        "thing:contract-order-no-subject",
        "the subject is the first name judged"
    );
}

/// **The edge's object is judged before the refs.** The subject exists; the
/// edge's object and a ref both name nobody; the answer names the edge's object.
pub async fn a_missing_edge_object_is_refused_before_a_missing_ref(store: &LogMemory) {
    let subject = EntityId("thing:contract-order-edge-subject".into());
    ensure(store, &subject).await;
    let fact = NewFact {
        edge: Some(Edge::new(
            EdgeShape::Location,
            EntityId("place:contract-order-no-edge".into()),
        )),
        refs: vec![EntityId("person:contract-order-edge-ref".into())],
        ..NewFact::about(subject, "two names that miss", date(2026, 7, 1))
    };
    assert_eq!(
        missed(store, fact).await,
        "place:contract-order-no-edge",
        "the edge's object is judged before the refs"
    );
}

/// The value of the reference field, which nobody answers to.
pub const REFERENCE_FIELD_VALUE: &str = "person:contract-order-the-field-value";
/// The ref, which nobody answers to.
pub const FIRST_REF: &str = "person:contract-order-first-ref";

/// The handle the refusal of a capture says missed, when the capture names a ref
/// and a reference field's value that nobody answers to. The subject exists.
pub async fn the_name_missed_by_a_missing_ref_and_a_missing_reference_field(
    store: &LogMemory,
) -> String {
    store
        .declare_type(
            DeclaredType::new(
                "contract-order-loan",
                vec![Field::required("order_loaned_to", ValueType::Reference)],
            ),
            None,
        )
        .await
        .expect("declaring a type of my own is accepted");
    let subject = EntityId("thing:contract-order-field-subject".into());
    ensure(store, &subject).await;
    let fact = NewFact {
        fields: [(
            "order_loaned_to".to_string(),
            REFERENCE_FIELD_VALUE.to_string(),
        )]
        .into_iter()
        .collect(),
        refs: vec![EntityId(FIRST_REF.into())],
        ..NewFact::about(subject, "two names that miss", date(2026, 7, 1))
    };
    missed(store, fact).await
}

/// **The refs are judged before the value of a reference-typed field.** The
/// subject exists; a ref and a reference field both name nobody; the answer names
/// the ref. **The fake judges the field first**, so this case reddens against it
/// until the admission moves, and only the real store runs it.
pub async fn a_missing_ref_is_refused_before_a_missing_reference_field(store: &LogMemory) {
    assert_eq!(
        the_name_missed_by_a_missing_ref_and_a_missing_reference_field(store).await,
        FIRST_REF,
        "the refs are judged before a reference field's value"
    );
}

/// **A thought over its body cap is refused before a full room is.** The room
/// holds its one thought and the new thought is too long; the answer names the
/// cap, so a caller that shortens the thought then meets the full room.
pub async fn a_thought_over_its_cap_is_refused_before_a_full_room(store: &LogMemory) {
    let owner = EntityId("thing:contract-order-room-owner".into());
    let first = EntityId("thing:contract-order-room-first".into());
    let second = EntityId("thing:contract-order-room-second".into());
    for handle in [&owner, &first, &second] {
        ensure(store, handle).await;
    }
    let settings = super::support::state(NewFact {
        fields: [
            (crate::memory::THOUGHT_CAPACITY.to_string(), "1".to_string()),
            (crate::memory::THOUGHT_BODY_CAP.to_string(), "5".to_string()),
        ]
        .into_iter()
        .collect(),
        ..NewFact::about(owner.clone(), "room of one", date(2026, 7, 1))
    });
    store.capture(settings).await.expect("the settings land");
    let filling = NewFact {
        edge: Some(Edge::new(EdgeShape::Connection, first)),
        ..NewFact::about(owner.clone(), "fills", date(2026, 7, 2))
    };
    store
        .capture(filling)
        .await
        .expect("the room's one thought lands");
    let too_long = NewFact {
        edge: Some(Edge::new(EdgeShape::Connection, second)),
        ..NewFact::about(owner, "far too long for five", date(2026, 7, 3))
    };
    match store.capture(too_long).await {
        Err(MemoryError::ThoughtTooLong { .. }) => {}
        other => panic!("the cap is judged before the room, got {other:?}"),
    }
}

/// **A full room is refused before a full thread.** The thread holds its three
/// live records, one of them a thought, and its room of one thought is full; a
/// second thought breaks both limits. The answer names the room.
pub async fn a_full_room_is_refused_before_a_full_thread(store: &LogMemory) {
    let thread = EntityId("thread:contract-order-ceiling".into());
    let first = EntityId("thing:contract-order-ceiling-first".into());
    let second = EntityId("thing:contract-order-ceiling-second".into());
    for handle in [&thread, &first, &second] {
        ensure(store, handle).await;
    }
    let settings = super::support::state(NewFact {
        fields: [(crate::memory::THOUGHT_CAPACITY.to_string(), "1".to_string())]
            .into_iter()
            .collect(),
        ..NewFact::about(thread.clone(), "room of one", date(2026, 7, 1))
    });
    store.capture(settings).await.expect("the settings land");
    let filling = NewFact {
        edge: Some(Edge::new(EdgeShape::Connection, first)),
        ..NewFact::about(thread.clone(), "fills the room", date(2026, 7, 2))
    };
    store.capture(filling).await.expect("the one thought lands");
    let third = NewFact::about(thread.clone(), "a plain record", date(2026, 7, 3));
    store.capture(third).await.expect("the third record lands");
    let both = NewFact {
        edge: Some(Edge::new(EdgeShape::Connection, second)),
        ..NewFact::about(thread, "breaks both limits", date(2026, 7, 4))
    };
    match store.capture(both).await {
        Err(MemoryError::RoomFull { .. }) => {}
        other => panic!("the room is judged before the thread's records, got {other:?}"),
    }
}

/// **A claim's missing source is told before a taken role is.** A rival claims a
/// role whose lease is fresh, and the claim cites a claim nobody holds on a home
/// that exists. The answer names the claim, so a caller that fixes it then meets
/// the held role. **The home is known so that the fake's lowering of the citation
/// holds beneath the check**: with the home missing, an order change would stop at
/// that lowering and never reach the lease decision.
pub async fn a_missing_source_is_refused_before_a_held_role(store: &LogMemory) {
    let bot = EntityId("bot:contract-order-lease-bot".into());
    let role = EntityId("role:contract-order-lease".into());
    let source = EntityId("thing:contract-order-no-source".into());
    let cited = FactAddress::new(source.clone(), FactId("f99".into()));
    ensure(store, &bot).await;
    ensure(store, &source).await;
    super::support::add(
        store,
        NewEntity {
            parent: Some(bot),
            ..NewEntity::new(role.clone(), "contract-order-lease", "contract-fixture")
        },
    )
    .await;
    let now = crate::session::testing::contract::epoch();
    let claim = |claimant: &str| {
        super::support::computed(NewFact {
            fields: [
                (
                    crate::session::ROLE_HOLDER.to_string(),
                    claimant.to_string(),
                ),
                (crate::session::ROLE_CLAIMED_AT.to_string(), now.to_string()),
            ]
            .into_iter()
            .collect(),
            ..NewFact::about(role.clone(), "a claim on the role", date(2026, 7, 1))
        })
    };
    store
        .capture(claim("delta"))
        .await
        .expect("the first claim lands");
    let rival = NewFact {
        derived_from: Some(cited.clone()),
        ..claim("epsilon")
    };
    match store.capture(rival).await {
        Err(MemoryError::UnknownFact { attempted, .. }) if attempted == cited.to_string() => {}
        other => panic!("the missing source is judged before the held role, got {other:?}"),
    }
}

/// **A thought and the edit that frees or fills its seat are one act, judged in
/// order.** The room holds one thought. An edit that archives it makes room for
/// the thought written beside it; an edit that turns a plain record into a thought
/// takes the seat the thought beside it then finds held. Each is judged over what
/// the edit leaves, as two calls would be.
pub async fn an_edit_and_the_thought_beside_it_are_judged_over_what_the_edit_leaves(
    store: &LogMemory,
) {
    let owner = EntityId("thing:contract-order-companion-owner".into());
    let first = EntityId("thing:contract-order-companion-first".into());
    let second = EntityId("thing:contract-order-companion-second".into());
    let caller = EntityId("bot:contract-order-companion-caller".into());
    for handle in [&owner, &first, &second, &caller] {
        ensure(store, handle).await;
    }
    let settings = super::support::state(NewFact {
        fields: [(crate::memory::THOUGHT_CAPACITY.to_string(), "1".to_string())]
            .into_iter()
            .collect(),
        ..NewFact::about(owner.clone(), "room of one", date(2026, 7, 1))
    });
    store.capture(settings).await.expect("the settings land");
    let thought_about = |object: &EntityId, content: &str| NewFact {
        edge: Some(Edge::new(EdgeShape::Connection, object.clone())),
        ..NewFact::about(owner.clone(), content, date(2026, 7, 2))
    };
    let filling = store
        .capture(thought_about(&first, "fills the room"))
        .await
        .expect("the one thought lands")
        .written()
        .expect("not blocked");
    let archive = FactPatch {
        status: Some(FactStatus::Archived),
        ..Default::default()
    };
    let (archived, replacement) = store
        .update_fact_with_claim(
            &filling.address(),
            archive,
            &caller,
            thought_about(&second, "takes the freed seat"),
        )
        .await
        .expect("the act answers")
        .written()
        .expect("the archived thought leaves its seat to the new one");
    assert_eq!(archived.status, FactStatus::Archived);
    assert_eq!(replacement.content, "takes the freed seat");

    let plain = store
        .capture(NewFact::about(
            owner.clone(),
            "a plain record",
            date(2026, 7, 3),
        ))
        .await
        .expect("a plain record lands")
        .written()
        .expect("not blocked");
    // The room is full again with the replacement; free it, then fill it by edit.
    let freed = store
        .update_fact(
            &replacement.address(),
            FactPatch {
                status: Some(FactStatus::Archived),
                ..Default::default()
            },
            &caller,
        )
        .await
        .expect("the replacement is archived")
        .written();
    assert!(freed.is_some(), "the room is empty again");
    let make_a_thought = FactPatch {
        edge: Some(Edge::new(EdgeShape::Connection, first)),
        ..Default::default()
    };
    match store
        .update_fact_with_claim(
            &plain.address(),
            make_a_thought,
            &caller,
            thought_about(&second, "finds the seat held"),
        )
        .await
    {
        Err(MemoryError::RoomFull { .. }) => {}
        other => panic!("the edit took the one seat, got {other:?}"),
    }
}
