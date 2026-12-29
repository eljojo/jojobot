use super::super::tests::{
    archived, body, claim, clear, created, key, moment, object, record, stamped, write,
};
use super::super::{ClaimBody, ClaimEvent, FieldValue, ObjectBody, State};
use crate::log::claims::Reads;
use crate::memory::types::{DeclaredType, Field, Fold, ValueType};
use crate::memory::{
    EntityId, FactAddress, FactId, FactStatus, MemoryError, Provenance, Standing, WriteClass,
};
use crate::testing::*;

fn thing() -> Vec<ClaimEvent> {
    vec![
        ClaimEvent::ObjectCreated {
            object: object("work:alpha"),
            body: ObjectBody {
                ..body("work", "Alpha")
            },
        },
        ClaimEvent::AddressBound {
            object: object("work:alpha"),
            address: "work:alpha".to_string(),
        },
    ]
}

fn counter(key: &str) -> DeclaredType {
    DeclaredType::new(
        "tally",
        vec![Field {
            folds: Fold::Sum,
            ..Field::new(key, ValueType::Number)
        }],
    )
}

/// The state after the events, each wrapped in the envelope that carries the
/// moment it names; an event with none is taken in at no moment.
fn state_at(events: Vec<(Option<&str>, ClaimEvent)>) -> State {
    let mut state = State::default();
    for (at, event) in events {
        state.apply(&stamped(at.map(moment), None, event));
    }
    state
}

fn plain(events: &[ClaimEvent]) -> State {
    state_at(events.iter().cloned().map(|event| (None, event)).collect())
}

fn noted(label: &str, content: &str, details: &str) -> ClaimBody {
    claim(label, "work:alpha", content, 3)
        .with_details(Some(details.to_string()))
        .with_provenance(Provenance::Observation)
        .with_standing(Standing::Open)
}

/// **The backing of a key is the claim whose write holds the value**: its
/// label, who backs it, how sure anyone was and the note beside it.
#[test]
fn the_backing_of_a_key_is_the_claim_whose_write_holds_it() {
    let events = [
        thing(),
        vec![
            created("r1", claim("f1", "work:alpha", "old", 3)),
            write("r1", "work:alpha", "owner", 1, "bot:alpha"),
            created("r2", noted("f2", "new", "why")),
            write("r2", "work:alpha", "owner", 2, "bot:beta"),
        ],
    ]
    .concat();
    let state = plain(&events);
    let backing = state.backing(&object("work:alpha"), &[]);
    let held = &backing["owner"];
    assert_eq!(held.fact, FactId("f2".to_string()));
    assert_eq!(held.provenance, Provenance::Observation);
    assert_eq!(held.standing, Standing::Open);
    assert_eq!(held.note.as_deref(), Some("why"));
    assert_eq!(backing.len(), 1);
}

/// **A key the fold does not hold has no backing**: one taken off by a clear,
/// one whose only claim was taken back, one that is summed, and written again
/// the key is backed by the write that put it back.
#[test]
fn a_folded_key_that_is_not_held_has_no_backing() {
    let target = object("beta");
    let mut link = write(
        "r4",
        "work:alpha",
        "visits",
        2,
        &crate::memory::marked_stored_handle("beta"),
    );
    if let ClaimEvent::FieldWritten { targets, .. } = &mut link {
        targets.push(target.clone());
    }
    let counted = counter("visits");
    let events = [
        thing(),
        vec![
            created("r1", claim("f1", "work:alpha", "a", 3)),
            write("r1", "work:alpha", "owner", 1, "bot:alpha"),
            created("r2", claim("f2", "work:alpha", "b", 3)),
            write("r2", "work:alpha", "owner", 2, "bot:beta"),
            clear("r2", "work:alpha", "owner", 3),
            created("r3", claim("f3", "work:alpha", "c", 3)),
            write("r3", "work:alpha", "phase", 1, "now"),
            archived("r3", "f3", "work:alpha"),
            created("r4", claim("f4", "work:alpha", "d", 3)),
            write("r4", "work:alpha", "visits", 1, "2"),
        ],
    ]
    .concat();
    let mut state = plain(&events);
    state.apply(&stamped(Some(moment("2026-09-01T12:00:00Z")), None, link));
    let home = object("work:alpha");
    assert_eq!(
        state.backing(&home, &[]).into_keys().collect::<Vec<_>>(),
        vec!["visits".to_string()],
        "the cleared key and the taken back key are not here, and the counter is a newest key until a type counts it"
    );
    assert!(
        state
            .backing(&home, std::slice::from_ref(&counted))
            .is_empty(),
        "a summed key has no single winning write"
    );
    state.apply(&stamped(
        None,
        None,
        ClaimEvent::TypeDeclared {
            kind: object("tally"),
            declaration: counted,
        },
    ));
    let declared = state.declared_types_shared();
    assert_eq!(state.fields(&home, &declared)["visits"], "2");
    assert!(!state.held_since(&home, &declared).contains_key("visits"));
    assert_eq!(state.held_targets(&home)["visits"], vec![target]);
    let again = [
        events,
        vec![write("r1", "work:alpha", "owner", 3, "bot:gamma")],
    ]
    .concat();
    let backing = plain(&again).backing(&home, &[]);
    assert_eq!(backing["owner"].fact, FactId("f1".to_string()));
    assert_eq!(backing.len(), 2, "owner and visits");
    let beside = plain(&again).backing(&home, &[counter("visits")]);
    assert_eq!(
        beside.into_keys().collect::<Vec<_>>(),
        vec!["owner".to_string()],
        "a key beside the summed one keeps its backing"
    );
}

/// **The moment of a key is the moment of the write that holds it**, not of the
/// newest write of the thing, and a holding write with no moment leaves the key
/// out.
#[test]
fn a_key_is_as_old_as_the_write_that_holds_it() {
    let state = state_at(
        thing()
            .into_iter()
            .map(|event| (None, event))
            .chain([
                (None, created("r1", claim("f1", "work:alpha", "a", 3))),
                (
                    Some("2026-04-01T00:00:00Z"),
                    write("r1", "work:alpha", "owner", 1, "bot:alpha"),
                ),
                (
                    Some("2026-04-05T00:00:00Z"),
                    write("r1", "work:alpha", "phase", 1, "now"),
                ),
                (
                    Some("2026-04-02T00:00:00Z"),
                    write("r1", "work:alpha", "owner", 2, "bot:beta"),
                ),
                (None, write("r1", "work:alpha", "unstamped", 1, "x")),
            ])
            .collect(),
    );
    let ages = state.held_since(&object("work:alpha"), &[]);
    assert_eq!(ages["owner"], moment("2026-04-02T00:00:00Z"));
    assert_eq!(ages["phase"], moment("2026-04-05T00:00:00Z"));
    assert!(!ages.contains_key("unstamped"));
    assert_eq!(ages.len(), 2);
}

/// **A fact taken back is passed over by both reads**, and the status is read
/// from the claim now, not from when the write was made.
#[test]
fn a_write_of_a_taken_back_claim_backs_and_ages_nothing() {
    let events = [
        thing(),
        vec![
            created("r1", claim("f1", "work:alpha", "a", 3)),
            write("r1", "work:alpha", "owner", 1, "bot:alpha"),
            created("r2", claim("f2", "work:alpha", "b", 3)),
            write("r2", "work:alpha", "owner", 2, "bot:beta"),
            archived("r2", "f2", "work:alpha"),
        ],
    ]
    .concat();
    let state = state_at(
        events
            .into_iter()
            .map(|event| (Some("2026-04-03T00:00:00Z"), event))
            .collect(),
    );
    let home = object("work:alpha");
    assert_eq!(
        state.backing(&home, &[])["owner"].fact,
        FactId("f1".to_string())
    );
    assert_eq!(
        state
            .record(&super::super::tests::record("r2"))
            .map(|r| r.claim.status),
        Some(FactStatus::Archived)
    );
    assert!(state.held_since(&home, &[]).contains_key("owner"));
}

/// **A read costs the streams of its own thing**, however many other things the
/// State holds: the streams are looked up by subject and never scanned.
#[test]
fn a_read_looks_only_at_the_streams_of_its_own_thing() {
    let mut events = thing();
    events.extend([
        created("r0", claim("f1", "work:alpha", "a", 3)),
        write("r0", "work:alpha", "owner", 1, "bot:alpha"),
        write("r0", "work:alpha", "phase", 1, "now"),
    ]);
    for (n, name) in [
        "delta", "epsilon", "zeta", "eta", "theta", "iota", "kappa", "lambda", "mu", "nu",
    ]
    .into_iter()
    .enumerate()
    {
        let id = format!("work:{name}");
        events.extend([
            ClaimEvent::ObjectCreated {
                object: object(&id),
                body: body("work", "Other"),
            },
            created(&format!("o{n}"), claim("f1", &id, "x", 3)),
            write(&format!("o{n}"), &id, "owner", 1, "bot:beta"),
        ]);
    }
    let state = plain(&events);
    // The first thing in the map, and one in the middle of it, so a read that
    // starts from the front of the map is seen as well as one that never stops.
    // A stream past the thing's own is looked at once, to see it is another's.
    for (name, own_streams) in [("work:alpha", 2), ("work:lambda", 1)] {
        let home = object(name);
        for read in 0..2 {
            super::super::counters::STREAMS_EXAMINED.with(|n| n.set(0));
            match read {
                0 => drop(state.backing(&home, &[])),
                _ => drop(state.held_since(&home, &[])),
            };
            let examined = super::super::counters::STREAMS_EXAMINED.with(|n| n.get());
            // The ages are held with the thing and looked up: no stream is read.
            let allowed = if read == 0 {
                own_streams..=own_streams + 1
            } else {
                0..=0
            };
            assert!(
                allowed.contains(&examined),
                "read {read} of {name} looked at {examined} streams, its own are {own_streams}"
            );
        }
    }
}

fn read_handle_fixture() -> crate::log::claims::Reads {
    use crate::log::claims::Reads;
    use std::sync::Arc;
    let mut state = plain(
        &[
            thing(),
            vec![
                created("r1", claim("f1", "work:alpha", "seeded", 3)),
                write("r1", "work:alpha", "due_on", 1, "2026-09-14"),
            ],
        ]
        .concat(),
    );
    for event in
        crate::log::claims::import::reconcile_kinds(&state, &crate::memory::kinds::SHIPPED, &[])
    {
        state.apply(&event);
    }
    Reads::new(Arc::new(crate::log::testing::Unlogged::of(state)))
}

async fn count_read_handle(
    reads: &Reads,
    operation: &str,
    home: &EntityId,
) -> Result<usize, MemoryError> {
    match operation {
        "fields" => reads.fields(home).map(|v| v.len()),
        "recall" => reads.recall(home).map(|v| v.len()),
        "history" => reads.history(home, "due_on").map(|v| v.len()),
        "backing" => reads.backing(home).map(|v| v.len()),
        "claim_histories" => reads.claim_histories(home).map(|v| v.len()),
        "claim_history" => reads
            .claim_history(&FactAddress::new(home.clone(), FactId("f1".into())))
            .map(|v| v.len()),
        _ => unreachable!(),
    }
}

async fn read_handle_case(operation: &str) {
    use crate::memory::{EntityId, MemoryError};
    let reads = read_handle_fixture();
    let home = EntityId("work:alpha".into());
    let missing = EntityId("work:alpa".into());

    assert_eq!(
        count_read_handle(&reads, operation, &home).await.unwrap(),
        1,
        "{operation} hit"
    );
    match count_read_handle(&reads, operation, &missing)
        .await
        .unwrap_err()
    {
        MemoryError::UnknownEntity { nearest, .. } => {
            assert!(!nearest.is_empty(), "{operation} lost candidates")
        }
        other => panic!("{operation} returned {other:?}"),
    }
    assert_eq!(reads.fields(&home).unwrap()["due_on"], "2026-09-14");
    assert_eq!(reads.recall(&home).unwrap()[0].content, "seeded");
    let unknown_claim = reads
        .claim_history(&FactAddress::new(home, FactId("f99".into())))
        .unwrap_err();
    assert!(
        unknown_claim.says_no("UnknownFact", &[]),
        "{unknown_claim:?}"
    );
}

#[tokio::test]
async fn read_handles_fields_keeps_hits_and_candidates() {
    read_handle_case("fields").await;
}

#[tokio::test]
async fn read_handles_recall_keeps_hits_and_candidates() {
    read_handle_case("recall").await;
}

#[tokio::test]
async fn read_handles_history_keeps_hits_and_candidates() {
    read_handle_case("history").await;
    // A key nobody wrote, on a thing that is there, is an answer and not a miss.
    let home = crate::memory::EntityId("work:alpha".into());
    let unwritten = read_handle_fixture().history(&home, "height");
    assert!(unwritten.unwrap().is_empty());
}

#[tokio::test]
async fn read_handles_backing_keeps_hits_and_candidates() {
    read_handle_case("backing").await;
}

#[tokio::test]
async fn read_handles_claim_histories_keeps_hits_and_candidates() {
    read_handle_case("claim_histories").await;
}

#[tokio::test]
async fn read_handles_claim_history_keeps_hits_and_candidates() {
    read_handle_case("claim_history").await;
}

#[tokio::test]
async fn read_handles_hit_and_unknown_claim_control() {
    use crate::memory::{EntityId, FactAddress};
    let reads = read_handle_fixture();
    let home = EntityId("work:alpha".into());
    assert_eq!(reads.fields(&home).unwrap()["due_on"], "2026-09-14");
    assert_eq!(reads.recall(&home).unwrap()[0].content, "seeded");
    let absent = reads
        .claim_history(&FactAddress::new(home, FactId("f99".into())))
        .unwrap_err();
    assert!(absent.says_no("UnknownFact", &[]), "{absent:?}");
}

/// A State that supplies `view:loops` as the boot writes it (kinds, shipped
/// declarations and the supply list), beside a stored
/// `work:alpha`. Each holds a claim `f1` and a `holds` key; the stored claim is
/// built on the supplied one, and a second stored claim points at the supplied
/// record through a key.
fn supplying_fixture() -> Reads {
    use crate::log::claims::import::reconcile_kinds;
    use std::sync::Arc;
    let mut state = State::default();
    for event in reconcile_kinds(&state, &crate::memory::kinds::SHIPPED, &[]) {
        state.apply(&event);
    }
    for event in crate::log::claims::import::reconcile_shipped_declarations(
        &state,
        &crate::memory::kinds::shipped_declarations(),
        jiff::Timestamp::from_second(1_800_000_000).unwrap(),
    ) {
        state.apply(&event);
    }
    let supplied =
        crate::memory::owned::Provisions::new(vec![crate::memory::owned::Provision::record(
            crate::memory::Entity {
                id: EntityId("view:loops".into()),
                kind: crate::memory::EntityKind::VIEW,
                name: "Loops".into(),
                source: "jojobot".into(),
                aliases: vec![],
                folded_names: vec![],
                parent: None,
                crm: None,
                boot: Default::default(),
                merged_into: None,
                badge: None,
                archived: None,
            },
            Default::default(),
        )]);
    let day = jiff::civil::date(2026, 5, 11);
    for event in crate::log::claims::supply::reconcile(&state, &supplied, day) {
        state.apply(&event);
    }
    let shipped = crate::log::claims::import::supply_identity("view:loops");
    let events = [
        thing(),
        vec![
            created(
                "r1",
                claim("f1", &shipped.0, "written on the shipped record", 3),
            ),
            write("r1", &shipped.0, "holds", 1, "the operator's own"),
            created(
                "r2",
                claim("f1", "work:alpha", "built on the shipped one", 4)
                    .with_derived_from(Some(record("r1"))),
            ),
            write("r2", "work:alpha", "holds", 1, "the operator's own"),
            created(
                "r3",
                claim("f2", "work:alpha", "points at the shipped one", 5),
            ),
            ClaimEvent::FieldWritten {
                record: record("r3"),
                subject: object("work:alpha"),
                key: key("asks"),
                ordinal: 1,
                class: WriteClass::Sets,
                write: FieldValue::Set("view:loops".into()),
                targets: vec![shipped],
            },
        ],
    ]
    .concat();
    for event in events {
        state.apply(&stamped(None, None, event));
    }
    Reads::new(Arc::new(crate::log::testing::Unlogged::of(state)))
}

/// **Every read that gates on a thing existing answers alike for a record the
/// build supplies and a stored one, and misses a handle nobody has.** The miss
/// half carries the case: a read with no gate of its own answers everything.
/// `built_on` and `referring_to` select by a pointer, so for a handle nobody has
/// the right answer is an empty one.
#[tokio::test]
async fn every_gated_read_answers_alike_for_a_supplied_and_a_stored_thing_and_misses_a_nobodys() {
    let reads = supplying_fixture();
    assert!(
        reads.declared_types().iter().any(|t| t.name == "view"),
        "the shipped view type is declared"
    );
    let first = FactId("f1".into());
    for home in ["view:loops", "work:alpha"].map(|h| EntityId(h.into())) {
        let at = FactAddress::new(home.clone(), first.clone());
        let recalled = reads.recall(&home).unwrap();
        assert!(recalled.iter().any(|f| f.id == first), "recall of {home}");
        assert_eq!(
            reads
                .fields(&home)
                .unwrap()
                .get("holds")
                .map(String::as_str),
            Some("the operator's own"),
            "fields of {home}"
        );
        assert_eq!(
            reads.history(&home, "holds").unwrap().len(),
            1,
            "history of {home}"
        );
        assert_eq!(
            reads.claim_history(&at).unwrap().len(),
            1,
            "claim_history of {home}"
        );
        assert!(
            reads.claim_histories(&home).unwrap().contains_key(&first),
            "claim_histories of {home}"
        );
        assert!(
            reads.backing(&home).unwrap().contains_key("holds"),
            "backing of {home}"
        );
    }

    let nobodys = EntityId("view:contract-no-such-view".into());
    let misses = [
        ("recall", reads.recall(&nobodys).map(|_| ())),
        ("fields", reads.fields(&nobodys).map(|_| ())),
        ("history", reads.history(&nobodys, "holds").map(|_| ())),
        (
            "claim_history",
            reads
                .claim_history(&FactAddress::new(nobodys.clone(), first.clone()))
                .map(|_| ()),
        ),
        (
            "claim_histories",
            reads.claim_histories(&nobodys).map(|_| ()),
        ),
        ("backing", reads.backing(&nobodys).map(|_| ())),
    ];
    for (read, answer) in misses {
        assert!(
            matches!(answer, Err(MemoryError::UnknownEntity { .. })),
            "{read} of a handle nobody has: {answer:?}"
        );
    }

    let supplied = EntityId("view:loops".into());
    let built = reads
        .built_on(&FactAddress::new(supplied.clone(), first.clone()))
        .unwrap();
    assert!(
        built
            .iter()
            .any(|f| f.home.0 == "work:alpha" && f.id == first),
        "built_on of a claim on a supplied record: {built:?}"
    );
    assert!(
        reads
            .built_on(&FactAddress::new(nobodys.clone(), first))
            .unwrap()
            .is_empty()
    );
    let pointing = reads.referring_to(&supplied).unwrap();
    assert!(
        pointing.iter().any(|f| f.id == FactId("f2".into())),
        "referring_to a supplied record: {pointing:?}"
    );
    assert!(reads.referring_to(&nobodys).unwrap().is_empty());
}
