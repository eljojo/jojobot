//! **A thing stored under a kind that is no longer declared still reads** (rule 677: a
//! stored record's meaning is fixed when it is written). The kind's object is archived
//! when the build stops shipping the kind, and the State's declared kinds leave it out.
//! A read of the thing decodes its handle; only a write is judged against the kinds the
//! State declares now.

use std::sync::{Arc, Mutex};

use super::import::reconcile_kinds;
use super::tests::{body, object, under};
use super::{ClaimEvent, State};
use crate::memory::{EntityId, FactAddress, FactId, MemoryError, kinds};

const RETIRED: &str = "retired-walrus";

/// A State that declared the kind once, holds a thing of it, and then archived the kind.
fn a_thing_of_an_archived_kind() -> State {
    let mut state = State::default();
    let with: Vec<&str> = kinds::SHIPPED.iter().copied().chain([RETIRED]).collect();
    for event in reconcile_kinds(&state, &with, &[]) {
        state.apply(&event);
    }
    for event in [
        ClaimEvent::ObjectCreated {
            object: object("w1"),
            body: body(RETIRED, "morsel"),
        },
        ClaimEvent::AddressBound {
            object: object("w1"),
            address: format!("{RETIRED}:morsel"),
        },
    ] {
        state.apply(&under(None, None, event));
    }
    for event in reconcile_kinds(&state, &kinds::SHIPPED, &[]) {
        state.apply(&event);
    }
    assert!(
        !state
            .declared_kinds()
            .iter()
            .any(|(token, _)| token == RETIRED),
        "the kind is archived, so the State no longer declares it"
    );
    state
}

/// **No read of an existing thing is refused for its kind.** Any other answer, an
/// unknown fact or an empty list, is fine: the case is about the kind refusal.
fn not_a_kind_refusal<T>(read: &str, answer: Result<T, MemoryError>) {
    if let Err(refused) = answer {
        let said = refused.to_string();
        assert!(
            !said.contains("no kind is named") && !said.contains("never loaded"),
            "{read} refused a stored thing for its kind: {said}"
        );
    }
}

#[tokio::test]
async fn the_reads_of_a_stored_thing_decode_its_archived_kind() {
    let held = Arc::new(Mutex::new(a_thing_of_an_archived_kind()));
    let reads = super::Reads::new(held, Arc::new(|| Ok(())));
    let thing = EntityId(format!("{RETIRED}:morsel"));
    let address = FactAddress::new(thing.clone(), FactId("f1".into()));

    not_a_kind_refusal("numbering_of", reads.numbering_of(&thing).await);
    not_a_kind_refusal("thought_writers", reads.thought_writers(&thing).await);
    not_a_kind_refusal("built_on", reads.built_on(&address).await);
    not_a_kind_refusal("referring_to", reads.referring_to(&thing).await);
    not_a_kind_refusal("children", reads.children(&thing).await);

    // The control for the needles above: a WRITE under the same archived kind, against the same
    // State, is refused with the very words the reads are checked not to say.
    let kinds = reads
        .kind_set()
        .await
        .expect("the State declares its kinds");
    let refused =
        crate::memory::validate_write_subject_in(&kinds, &EntityId(format!("{RETIRED}:another")))
            .expect_err("a write under an archived kind is refused");
    assert!(
        refused.to_string().contains("no kind is named"),
        "the refusal the reads are held clear of reads as written: {refused}"
    );
}

#[test]
fn index_read_kinds_follow_apply_and_snapshot_restore() {
    let mut state = State::default();
    let key = object("not-a-kind-prefix");
    let mut row = body(super::KIND_OBJECT, "alpha");
    let apply = |state: &mut State, row: &super::ObjectBody, at| {
        state.apply_at(
            &under(
                None,
                None,
                ClaimEvent::ObjectBaselined {
                    object: key.clone(),
                    body: row.clone(),
                },
            ),
            crate::log::Position(at),
        );
    };
    apply(&mut state, &row, 1);
    assert_eq!(state.kind_objects().count(), 1);
    assert!(state.kind_set().standing("alpha").is_ok());
    row.name = "beta".into();
    apply(&mut state, &row, 2);
    assert!(state.kind_set().standing("alpha").is_err());
    assert!(state.kind_set().standing("beta").is_ok());
    let bytes = serde_json::to_vec(&state).unwrap();
    let restored = serde_json::from_slice::<State>(&bytes)
        .unwrap()
        .restored()
        .unwrap();
    assert_eq!(restored.declared_kinds(), state.declared_kinds());
    assert_eq!(restored.kind_objects().count(), 1);
    row.archived = true;
    apply(&mut state, &row, 3);
    assert!(state.declared_kinds().is_empty());
    assert_eq!(state.kind_objects().count(), 1);
    row.kind.0 = "work".into();
    apply(&mut state, &row, 4);
    assert_eq!(state.kind_objects().count(), 0);
}
