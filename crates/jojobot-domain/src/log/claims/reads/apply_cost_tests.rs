//! Read work is counted after replay. The reference answers use the full projections.

use super::super::tests::{body, claim, created, object, record, replay, write};
use super::super::{ClaimEvent, Reads, State};
use crate::memory::{EntityId, Wanted, WriteClass};

thread_local! {
    static WORK: std::cell::Cell<[usize; 4]> = const { std::cell::Cell::new([0; 4]) };
    static VISITED: std::cell::RefCell<std::collections::BTreeSet<crate::log::ObjectId>> = const { std::cell::RefCell::new(std::collections::BTreeSet::new()) };
    static SORTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl State {
    pub(crate) fn note_recall_visit(object: &crate::log::ObjectId) {
        VISITED.with(|visited| {
            visited.borrow_mut().insert(object.clone());
        });
    }

    pub(crate) fn note_recall_sort(count: usize) {
        SORTED.with(|sorted| sorted.set(sorted.get() + count));
    }
}

pub(in crate::log::claims) fn note(slot: usize) {
    WORK.with(|work| {
        let mut counts = work.get();
        counts[slot] += 1;
        work.set(counts);
    });
}

fn reset() {
    WORK.with(|work| work.set([0; 4]));
    State::reset_folds_counted();
    State::reset_listings_examined();
    super::super::counters::STREAMS_EXAMINED.with(|count| count.set(0));
    VISITED.with(|visited| visited.borrow_mut().clear());
    SORTED.with(|sorted| sorted.set(0));
}

fn costs() -> [usize; 4] {
    WORK.with(std::cell::Cell::get)
}

fn home() -> Vec<ClaimEvent> {
    vec![
        ClaimEvent::ObjectCreated {
            object: object("work:alpha"),
            body: body("work", "Alpha"),
        },
        ClaimEvent::AddressBound {
            object: object("work:alpha"),
            address: "work:alpha".into(),
        },
    ]
}

fn many_claims() -> State {
    let mut events = home();
    for n in 1..=200 {
        let id = format!("r{n}");
        events.push(created(
            &id,
            claim(&format!("f{n}"), "work:alpha", "a claim", 3),
        ));
        events.push(write(&id, "work:alpha", "mood", n, &n.to_string()));
    }
    let mut state = State::default();
    for (n, event) in events.into_iter().enumerate() {
        state.apply_at(
            &super::super::tests::envelope(event),
            crate::log::Position(n as u64 + 1),
        );
    }
    state
}

#[test]
fn fields_from_apply_snapshot_keeps_the_existing_membership_encoding() {
    let wire = serde_json::to_value(many_claims()).unwrap();
    let membership: std::collections::BTreeSet<(crate::log::ObjectId, super::super::KeyId)> =
        serde_json::from_value(wire["indexes"]["written_by"]["r1"].clone())
            .expect("the existing snapshot stores stream membership, without selector positions");
    assert_eq!(
        membership,
        [(object("work:alpha"), super::super::tests::key("mood"))]
            .into_iter()
            .collect()
    );
}

#[test]
fn fields_from_apply_snapshot_restores_a_merge_with_no_streams() {
    let mut events = home();
    events.extend([
        ClaimEvent::ObjectCreated {
            object: object("work:beta"),
            body: body("work", "Beta"),
        },
        ClaimEvent::AddressBound {
            object: object("work:beta"),
            address: "work:beta".into(),
        },
        ClaimEvent::ObjectsMerged {
            folded: object("work:beta"),
            survivor: object("work:alpha"),
            records: Vec::new(),
            writes: Vec::new(),
        },
    ]);
    let mut state = State::default();
    for (n, event) in events.into_iter().enumerate() {
        state.apply_at(
            &super::super::tests::envelope(event),
            crate::log::Position(n as u64 + 1),
        );
    }
    let decoded: State = serde_json::from_slice(&serde_json::to_vec(&state).unwrap()).unwrap();
    assert!(
        decoded.restored().unwrap() == state,
        "restore changed an empty merge's indexes"
    );
}

#[test]
fn fields_from_apply_selectors_are_restored_before_the_next_write() {
    let mut original = many_claims();
    let mut owner = write("r1", "work:alpha", "mood", 201, "work:alpha");
    if let ClaimEvent::FieldWritten { targets, .. } = &mut owner {
        targets.push(object("work:alpha"));
    }
    original.apply_at(
        &super::super::tests::envelope(owner),
        crate::log::Position(1000),
    );
    let snapshot = serde_json::to_vec(&original).unwrap();
    let decoded: State = serde_json::from_slice(&snapshot).unwrap();
    let mut restored = decoded.restored().unwrap();
    let answer = |state: &State| {
        let facts = Reads::recall_from(state, &EntityId("work:alpha".into())).unwrap();
        let links = state.held_targets(&object("work:alpha"));
        (serde_json::to_vec(&facts).unwrap(), format!("{links:?}"))
    };
    reset();
    assert!(
        answer(&restored) == answer(&original),
        "restored answers differ"
    );
    assert_eq!(costs()[1], 0, "restore rebuilt the holder selectors");
    assert_eq!(
        restored.fact(&record("r1")).unwrap().fields["mood"],
        "work:alpha"
    );
    let archived = super::super::tests::archived("r1", "f1", "work:alpha");
    for state in [&mut original, &mut restored] {
        state.apply_at(
            &super::super::tests::envelope(archived.clone()),
            crate::log::Position(1001),
        );
        assert!(state.held_targets(&object("work:alpha")).is_empty());
    }
    assert!(
        answer(&restored) == answer(&original),
        "answers after the next write differ"
    );
}

#[test]
fn fields_from_apply_fact_selectors_examine_one_write_per_fact() {
    let state = many_claims();
    let declared = state.declared_types_shared();
    let reference = state
        .document_scan(&object("work:alpha"), &declared)
        .unwrap()
        .facts;
    reset();
    let facts = Reads::recall_from(&state, &EntityId("work:alpha".into())).unwrap();
    assert_eq!(
        serde_json::to_vec(&facts).unwrap(),
        serde_json::to_vec(&reference).unwrap()
    );
    assert_eq!(facts.len(), 200);
    for (n, fact) in facts.iter().enumerate() {
        assert_eq!(fact.id.0, format!("f{}", n + 1));
        assert_eq!(fact.fields["mood"], (n + 1).to_string());
    }
    assert!(costs()[0] <= 200, "fact stream entries: {:?}", costs());
}

#[test]
fn fields_from_apply_current_holder_does_not_walk_its_history() {
    let mut events = home();
    events.push(created("r1", claim("f1", "work:alpha", "a claim", 3)));
    for n in 1..=200 {
        let mut event = write("r1", "work:alpha", "owner", n, "work:alpha");
        if let ClaimEvent::FieldWritten { targets, .. } = &mut event {
            targets.push(object("work:alpha"));
        }
        events.push(event);
    }
    let state = replay(&events);
    let reference = state
        .document_scan(&object("work:alpha"), &state.declared_types_shared())
        .unwrap()
        .field_links;
    reset();
    let links = state.held_targets(&object("work:alpha"));
    let rendered: std::collections::BTreeMap<_, _> = links
        .into_iter()
        .map(|(key, targets)| {
            (
                key,
                targets
                    .iter()
                    .map(|id| state.handle_of(id).unwrap())
                    .collect::<Vec<_>>(),
            )
        })
        .collect();
    assert_eq!(
        serde_json::to_vec(&rendered).unwrap(),
        serde_json::to_vec(&reference).unwrap()
    );
    assert_eq!(rendered["owner"], vec![EntityId("work:alpha".into())]);
    assert_eq!(costs()[1], 0, "holding stream entries: {:?}", costs());
}

#[test]
fn fields_from_apply_kept_off_keys_use_the_record_selector() {
    let mut events = home();
    events.push(created("r1", claim("f1", "work:alpha", "a claim", 3)));
    for n in 1..=200 {
        let mut event = write("r1", "work:alpha", "mood", n, "calm");
        if let ClaimEvent::FieldWritten { class, .. } = &mut event {
            *class = WriteClass::Stays;
        }
        events.push(event);
    }
    let state = replay(&events);
    let label = crate::memory::FactId("f1".into());
    let expected = state
        .key_trails(&object("work:alpha"))
        .kept_off
        .remove(&label)
        .unwrap();
    reset();
    assert_eq!(state.keys_kept_off(&object("work:alpha"), &label), expected);
    assert!(costs()[0] <= 1, "kept-off stream entries: {:?}", costs());
}

#[tokio::test]
async fn fields_from_apply_empty_damage_does_not_add_a_browse() {
    use crate::memory::{EntityKind, filter::Test};
    use std::sync::{Arc, Mutex};
    let reads = Reads::new(Arc::new(Mutex::new(many_claims())), Arc::new(|| Ok(())));
    reset();
    let held = reads
        .keys_holding("mood", &Test::Exists, Some(EntityKind::WORK))
        .unwrap();
    assert_eq!(held, vec![EntityId("work:alpha".into())]);
    assert!(
        State::visits_counted() <= 1,
        "empty damage added a browse: {} visits",
        State::visits_counted()
    );
}

#[test]
fn fields_from_apply_misses_build_one_inventory() {
    let state = many_claims();
    let wanted = Wanted {
        handles: (0..20)
            .map(|n| EntityId(format!("work:alpha{n}")))
            .collect(),
        ..Default::default()
    };
    let inventory = serde_json::to_vec(&state.listing()).unwrap();
    let expected: Vec<_> = wanted
        .handles
        .iter()
        .map(|asked| {
            let crate::memory::MemoryError::UnknownEntity { nearest, .. } =
                state.unknown_entity(asked)
            else {
                unreachable!()
            };
            (asked.clone(), nearest)
        })
        .collect();
    assert!(
        expected
            .iter()
            .all(|(_, offers)| offers.iter().any(|offer| offer.handle.0 == "work:alpha"))
    );
    reset();
    let names = state.names_read(&wanted);
    assert_eq!(names.missed.len(), 20);
    assert_eq!(serde_json::to_vec(&names.known).unwrap(), inventory);
    assert_eq!(
        serde_json::to_vec(&names.offers).unwrap(),
        serde_json::to_vec(&expected).unwrap()
    );
    assert_eq!(
        State::listings_examined(),
        1,
        "one inventory per resolution"
    );
}

#[test]
fn fields_from_apply_fact_only_recall_builds_only_facts() {
    let state = many_claims();
    let reference = state
        .document_scan(&object("work:alpha"), &state.declared_types_shared())
        .unwrap()
        .facts;
    reset();
    let facts = Reads::recall_from(&state, &EntityId("work:alpha".into())).unwrap();
    assert_eq!(
        serde_json::to_vec(&facts).unwrap(),
        serde_json::to_vec(&reference).unwrap()
    );
    assert_eq!(State::scans_counted(), 0, "no document or prose");
    assert_eq!(State::builds_counted(), 0, "no fields or entity");
    assert_eq!(costs()[1], 0, "no field links");
}

#[test]
fn fields_from_apply_key_history_seeks_one_stream_and_skips_record_writes() {
    let mut events = home();
    events.push(created("r1", claim("f1", "work:alpha", "a claim", 3)));
    for n in 0..200 {
        events.push(write("r1", "work:alpha", &format!("other{n}"), n + 1, "x"));
    }
    events.push(write("r1", "work:alpha", "mood", 201, "calm"));
    let mut stays = write("r1", "work:alpha", "mood", 202, "tired");
    if let ClaimEvent::FieldWritten { class, .. } = &mut stays {
        *class = WriteClass::Stays;
    }
    events.push(stays);
    let state = replay(&events);
    let reference = state
        .key_trails_served(&object("work:alpha"))
        .history
        .remove("mood")
        .unwrap();
    reset();
    let history = state.key_history(&object("work:alpha"), "mood");
    assert_eq!(history, reference);
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].value.as_deref(), Some("calm"));
    assert!(costs()[2] <= 1, "history streams: {:?}", costs());
    assert!(
        super::super::counters::STREAMS_EXAMINED.with(|count| count.get()) <= 1,
        "the key read did not seek its stream"
    );
    assert_eq!(costs()[3], 0, "record-only writes built");
    assert_eq!(state.fact(&record("r1")).unwrap().fields["mood"], "tired");
}

#[tokio::test]
async fn fields_from_apply_restricted_recall_visits_ten_and_sorts_the_head() {
    use crate::memory::{
        EntityKind,
        filter::{Direction, Order},
        graph,
    };
    use std::sync::{Arc, Mutex};
    let mut events = Vec::new();
    for n in 0..5000 {
        let id = format!("t{n}");
        events.extend([
            ClaimEvent::ObjectCreated {
                object: object(&id),
                body: body("work", "Alpha"),
            },
            ClaimEvent::AddressBound {
                object: object(&id),
                address: format!("work:alpha{n}"),
            },
        ]);
        if n < 10 {
            let record = format!("r{n}");
            events.push(created(&record, claim("f1", &id, "a claim", 3)));
            events.push(write(&record, &id, "mood", 1, &(n / 2).to_string()));
            events.push(write(
                &record,
                &id,
                "rank",
                1,
                if n % 2 == 0 { "2" } else { "10" },
            ));
        }
    }
    let mut state = replay(&events);
    super::super::tests::declare_shipped_kinds(&mut state);
    super::super::tests::apply(
        &mut state,
        &ClaimEvent::TypeDeclared {
            kind: object("alpha"),
            declaration: crate::memory::types::DeclaredType::new(
                "alpha",
                vec![crate::memory::types::Field::new(
                    "mood",
                    crate::memory::types::ValueType::Number,
                )],
            ),
        },
    );
    let reads = Reads::new(Arc::new(Mutex::new(state)), Arc::new(|| Ok(())));
    let mut query = graph::GraphQuery::default();
    query.select.kind = Some(EntityKind::WORK);
    query.select.candidates = Some(
        (0..10)
            .map(|n| EntityId(format!("work:alpha{n}")))
            .collect(),
    );
    query.select.candidates_exact = true;
    query.select.fields.push(graph::FieldFilter::key("mood"));
    query.select.order = Some(Order::new("mood", Direction::Ascending));
    for (shape, key) in [
        ("exact", "mood"),
        ("masked", "mood"),
        ("inexact", "mood"),
        ("text", "rank"),
        ("follow", "mood"),
        ("history", "mood"),
    ] {
        let mut query = query.clone();
        query.select.candidates_exact = shape != "inexact";
        if shape == "masked" {
            query.masked.insert(
                query.select.candidates.as_ref().unwrap()[0].clone(),
                vec!["rank".into()],
            );
        }
        if shape == "follow" {
            query.follow = Some(graph::Follow::hop());
        }
        if shape == "history" {
            query.history = Some(graph::History::of("mood"));
        }
        for direction in [Direction::Ascending, Direction::Descending] {
            query.select.order = Some(Order::new(key, direction));
            let reference = graph::walk(&reads, &[], &query).await.unwrap();
            assert_eq!(reference.objects.len(), 10);
            for offset in [0, 2, 10, 20] {
                reset();
                let answer = graph::walk_in_window(
                    &reads,
                    &[],
                    &query,
                    Some(graph::Window {
                        offset,
                        budget: 2,
                        size_of: &|_| 1,
                    }),
                    None,
                )
                .await
                .unwrap();
                let start = offset.min(reference.objects.len());
                let end = (start + 3).min(reference.objects.len());
                assert_eq!(answer.ordered, reference.ordered, "{shape}");
                if shape == "text" {
                    assert!(
                        answer
                            .ordered
                            .as_ref()
                            .unwrap()
                            .read_as_text_though_it_looks_otherwise
                    );
                }
                assert_eq!(answer.skipped, start, "{shape}, offset {offset}");
                assert_eq!(answer.left_over, reference.objects.len() - end);
                assert_eq!(answer.objects.len(), end - start);
                assert!(
                    format!("{:?}", answer.objects).as_bytes()
                        == format!("{:?}", &reference.objects[start..end]).as_bytes(),
                    "window differs, {shape}, {direction:?}, offset {offset}"
                );
                let visited = VISITED.with(|visited| visited.borrow().len());
                let sorted = SORTED.with(std::cell::Cell::get);
                assert!(
                    !matches!(shape, "exact" | "masked") || visited <= 10,
                    "recall visited {visited} objects and sorted {sorted} candidates"
                );
                assert!(
                    sorted <= 3,
                    "recall sorted {sorted} candidates for a head of three"
                );
            }
        }
    }
    // **A window over a selection that is read whole serves the window**, in
    // handle order, and counts the rest: no order asks for the head.
    let mut whole = query.clone();
    whole.select.order = None;
    whole.follow = Some(graph::Follow::hop());
    let reference = graph::walk(&reads, &[], &whole).await.unwrap();
    let answer = graph::walk_in_window(
        &reads,
        &[],
        &whole,
        Some(graph::Window {
            offset: 2,
            budget: 2,
            size_of: &|_| 1,
        }),
        None,
    )
    .await
    .unwrap();
    assert_eq!(answer.objects.len(), 3);
    assert_eq!((answer.skipped, answer.left_over), (2, 5));
    assert!(
        format!("{:?}", answer.objects) == format!("{:?}", &reference.objects[2..5]),
        "the window differs from the whole read"
    );
    let rest = [&reference.objects[..2], &reference.objects[5..]].concat();
    let handles = |objects: &[graph::Object]| -> Vec<_> {
        objects
            .iter()
            .map(|object| object.entity.id.clone())
            .collect()
    };
    assert_eq!(handles(&answer.uncut), handles(&rest));
}
