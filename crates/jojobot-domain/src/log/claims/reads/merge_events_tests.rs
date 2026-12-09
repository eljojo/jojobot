use super::super::tests::{body, claim, moment, object, record, under};
use super::super::{ClaimBody, ClaimEvent, MovedRecord, State};
use crate::log::Event;
use crate::memory::{EntityId, FactId, MergeEvent};

fn made(id: &str, handle: &str) -> [ClaimEvent; 2] {
    [
        ClaimEvent::ObjectCreated {
            object: object(id),
            body: body("person", handle),
        },
        ClaimEvent::AddressBound {
            object: object(id),
            address: handle.to_string(),
        },
    ]
}

fn state_of(events: impl IntoIterator<Item = Event<ClaimEvent>>) -> State {
    // A thing is served as an entity of the kind its handle names, and the kind
    // set is the process's.
    let mut state = State::default();
    for event in events {
        state.apply(&event);
    }
    state
}

fn plain(event: ClaimEvent) -> Event<ClaimEvent> {
    under(None, None, event)
}

fn handle(text: &str) -> EntityId {
    EntityId(text.to_string())
}

/// **The merges the State holds, read as the port serves them**: the handle each
/// thing wears itself, the moment and the run of the merge, and each claim that
/// took a new label, old then new, in the order the merges were made. A redirect
/// the store never numbered is no merge event.
#[test]
fn the_merges_of_the_state_are_the_merge_events_of_the_port() {
    let merge = Event {
        written_at: Some(moment("2026-04-02T00:00:00Z")),
        ..under(
            None,
            Some("run-m"),
            ClaimEvent::ObjectsMerged {
                folded: object("k2"),
                survivor: object("k1"),
                records: vec![MovedRecord {
                    record: record("k2/f1"),
                    label: "f4".into(),
                }],
                writes: Vec::new(),
            },
        )
    };
    let state = state_of(
        made("k1", "person:alpha")
            .into_iter()
            .chain(made("k2", "person:beta"))
            .chain(made("k3", "person:gamma"))
            .map(plain)
            .chain([
                plain(ClaimEvent::RecordCreated {
                    record: record("k2/f1"),
                    claim: super::super::tests::claim("f1", "k2", "claims", 1),
                }),
                merge,
                plain(ClaimEvent::ObjectRedirected {
                    folded: object("k3"),
                    survivor: object("k1"),
                }),
            ]),
    );
    let want = MergeEvent {
        folded: handle("person:beta"),
        survivor: handle("person:alpha"),
        merged_at: moment("2026-04-02T00:00:00Z"),
        session: Some("run-m".into()),
        claims: vec![(FactId("f1".into()), FactId("f4".into()))],
    };
    assert_eq!(state.merge_events(None), vec![want.clone()]);
    assert_eq!(
        state.merge_events(Some(&handle("person:alpha"))),
        vec![want]
    );
    assert!(state.merge_events(Some(&handle("person:gamma"))).is_empty());
}

/// **The listing holds every thing, folded rows too**, in the order of their
/// handles. A folded row names the thing it was folded into, and that thing
/// answers to the names of what was folded into it.
#[test]
fn the_listing_holds_the_folded_rows_and_names_what_was_folded_into_a_survivor() {
    let state = state_of(
        made("k1", "person:alpha")
            .into_iter()
            .chain(made("k2", "person:beta"))
            .chain(made("k3", "person:gamma"))
            .map(plain)
            .chain([
                plain(ClaimEvent::ObjectsMerged {
                    folded: object("k2"),
                    survivor: object("k1"),
                    records: Vec::new(),
                    writes: Vec::new(),
                }),
                plain(ClaimEvent::ObjectRedirected {
                    folded: object("k3"),
                    survivor: object("k1"),
                }),
            ]),
    );
    let rows = state.listing();
    let seen: Vec<(&str, Option<&str>)> = rows
        .iter()
        .map(|row| {
            (
                row.id.0.as_str(),
                row.merged_into.as_ref().map(|into| into.0.as_str()),
            )
        })
        .collect();
    assert_eq!(
        seen,
        vec![
            ("person:alpha", None),
            ("person:beta", Some("person:alpha")),
            ("person:gamma", Some("person:alpha")),
        ]
    );
    assert_eq!(
        rows[0].folded_names,
        vec!["person:beta".to_string(), "person:gamma".to_string()]
    );
}

/// **A claim a merge left unmapped names the merge that left it**, by the number
/// the merge holds: the order the numbered merges were made in. A redirect the
/// store never numbered takes no number.
#[test]
fn an_unmapped_claim_names_the_merge_that_left_it() {
    let state = state_of(
        made("k1", "person:alpha")
            .into_iter()
            .chain(made("k2", "person:beta"))
            .chain(made("k3", "person:gamma"))
            .chain(made("k4", "person:delta"))
            .map(plain)
            .chain([
                plain(ClaimEvent::ObjectRedirected {
                    folded: object("k4"),
                    survivor: object("k1"),
                }),
                plain(ClaimEvent::RecordCreated {
                    record: record("k2/f1"),
                    claim: super::super::tests::claim("f1", "k2", "left behind", 1),
                }),
                plain(ClaimEvent::ObjectsMerged {
                    folded: object("k3"),
                    survivor: object("k1"),
                    records: Vec::new(),
                    writes: Vec::new(),
                }),
                plain(ClaimEvent::ObjectsMerged {
                    folded: object("k2"),
                    survivor: object("k1"),
                    records: Vec::new(),
                    writes: Vec::new(),
                }),
            ]),
    );
    let scan = state
        .document_scan(&object("k1"), &[])
        .expect("the survivor");
    let left: Vec<(String, u64)> = scan
        .unmapped
        .iter()
        .map(|claim| (claim.address.to_string(), claim.merge_no))
        .collect();
    assert_eq!(left, vec![("person:beta#f1".to_string(), 2)]);
}

/// **The number a merge holds counts the numbers the store left empty.** Two
/// numbers the store never filled come before the merge, so the merge holds the
/// third, and the unmapped claim it left names that one, not its place among the
/// merges the State holds.
#[test]
fn an_unmapped_claim_names_its_merge_by_number_after_numbers_left_empty() {
    let state = state_of(
        made("k1", "person:alpha")
            .into_iter()
            .chain(made("k2", "person:beta"))
            .map(plain)
            .chain([
                plain(ClaimEvent::MergeNumbersLeftEmpty { count: 2 }),
                plain(ClaimEvent::RecordCreated {
                    record: record("k2/f1"),
                    claim: super::super::tests::claim("f1", "k2", "left behind", 1),
                }),
                plain(ClaimEvent::ObjectsMerged {
                    folded: object("k2"),
                    survivor: object("k1"),
                    records: Vec::new(),
                    writes: Vec::new(),
                }),
            ]),
    );
    assert_eq!(state.highest_merge_number(), 3);
    let scan = state
        .document_scan(&object("k1"), &[])
        .expect("the survivor");
    let left: Vec<(String, u64)> = scan
        .unmapped
        .iter()
        .map(|claim| (claim.address.to_string(), claim.merge_no))
        .collect();
    assert_eq!(left, vec![("person:beta#f1".to_string(), 3)]);
}

/// **A merge event names the survivor its event named**, not the end of the chain
/// the survivor was folded into since. The import orders marks by entity row, so
/// the mark that folds B into C can arrive before the mark that folds A into B.
/// The store holds A's merge under B, and the State serves it under B.
#[test]
fn a_merge_event_names_the_survivor_its_event_named() {
    let merged = |folded: &str, survivor: &str| {
        plain(ClaimEvent::ObjectsMerged {
            folded: object(folded),
            survivor: object(survivor),
            records: Vec::new(),
            writes: Vec::new(),
        })
    };
    let state = state_of(
        made("k1", "person:alpha")
            .into_iter()
            .chain(made("k2", "person:beta"))
            .chain(made("k3", "person:gamma"))
            .map(plain)
            .chain([merged("k2", "k3"), merged("k1", "k2")]),
    );
    let pairs = |events: Vec<MergeEvent>| -> Vec<(String, String)> {
        events
            .into_iter()
            .map(|event| (event.folded.0, event.survivor.0))
            .collect()
    };
    assert_eq!(
        pairs(state.merge_events(None)),
        vec![
            ("person:beta".to_string(), "person:gamma".to_string()),
            ("person:alpha".to_string(), "person:beta".to_string()),
        ]
    );
    assert_eq!(
        pairs(state.merge_events(Some(&handle("person:beta")))),
        pairs(state.merge_events(None)),
        "beta is a side of both merges"
    );
    assert_eq!(
        pairs(state.merge_events(Some(&handle("person:gamma")))),
        vec![("person:beta".to_string(), "person:gamma".to_string())],
        "gamma is a side of the merge that named it, and not of the one that named beta"
    );
}

fn claim_made(id: &str, label: &str, home: &str) -> Event<ClaimEvent> {
    plain(ClaimEvent::RecordCreated {
        record: record(id),
        claim: claim(label, home, &format!("{label} of {home}"), 1),
    })
}

fn merged(folded: &str, survivor: &str, moves: &[(&str, &str)]) -> Event<ClaimEvent> {
    plain(ClaimEvent::ObjectsMerged {
        folded: object(folded),
        survivor: object(survivor),
        records: moves
            .iter()
            .map(|(id, label)| MovedRecord {
                record: record(id),
                label: label.to_string(),
            })
            .collect(),
        writes: Vec::new(),
    })
}

/// **When two merge events give one folded claim an address, the claim is served
/// where the newest event put it.** The State holds one event for a thing it
/// folded, so the two events are the list a store edited by hand serves, and the
/// position of an event in the list is its order. **Paired**: the claim the
/// second event does not name keeps the label the first gave it.
#[test]
fn a_claim_given_an_address_by_two_events_is_served_where_the_newest_put_it() {
    use crate::memory::claim_walk::{MergeLoop, follow_claim, moves_in};
    let event = |claims: &[(&str, &str)]| MergeEvent {
        folded: handle("person:beta"),
        survivor: handle("person:alpha"),
        merged_at: moment("2026-04-02T00:00:00Z"),
        session: None,
        claims: claims
            .iter()
            .map(|(was, now)| (FactId(was.to_string()), FactId(now.to_string())))
            .collect(),
    };
    let events = [
        event(&[("f1", "f4"), ("f2", "f5")]),
        event(&[("f1", "f77")]),
    ];
    let walked = |local: &str| {
        follow_claim::<_, MergeLoop>(
            handle("person:beta"),
            FactId(local.into()),
            moves_in(&events),
        )
        .expect("the walk ends")
        .map(|(home, local)| (home.0, local.0))
    };
    assert_eq!(
        walked("f1"),
        Some(("person:alpha".to_string(), "f77".to_string())),
        "the newest merge decides"
    );
    assert_eq!(
        walked("f2"),
        Some(("person:alpha".to_string(), "f5".to_string())),
        "the claim the newest merge does not move keeps its first label"
    );
}

/// **The place the events say a claim went is the place the State serves it.** A
/// claim is moved by two merges, and the walk of its old address over the merge
/// events names the survivor of the last merge and the label it gave. The State
/// serves the claim there under that label. A read through the first survivor
/// forwards to that document; the first label no longer belongs to the claim.
#[test]
fn the_walk_of_an_address_ends_where_the_state_serves_the_claim() {
    use crate::memory::claim_walk::{MergeLoop, follow_claim, moves_in};
    let state = state_of(
        made("k1", "person:alpha")
            .into_iter()
            .chain(made("k2", "person:beta"))
            .chain(made("k3", "person:gamma"))
            .map(plain)
            .chain([
                claim_made("k2/f1", "f1", "k2"),
                merged("k2", "k1", &[("k2/f1", "f4")]),
                merged("k1", "k3", &[("k2/f1", "f7")]),
            ]),
    );
    let events = state.merge_events(None);
    let (home, local) = follow_claim::<_, MergeLoop>(
        handle("person:beta"),
        FactId("f1".into()),
        moves_in(&events),
    )
    .expect("the walk ends")
    .expect("the claim moved");
    assert_eq!(
        (home.0.as_str(), local.0.as_str()),
        ("person:gamma", "f7"),
        "the walk follows both merges"
    );
    let served = state
        .document_scan(&object("k3"), &[])
        .expect("the thing is served")
        .facts
        .iter()
        .map(|fact| (fact.id.0.clone(), fact.content.clone()))
        .collect::<Vec<_>>();
    assert_eq!(
        served,
        vec![("f7".to_string(), "f1 of k2".to_string())],
        "the last survivor serves the claim under the label the last merge gave"
    );
    assert!(
        !served.iter().any(|(label, _)| label == "f4"),
        "the label the first merge gave is no longer the claim's"
    );
    let forwarded = state
        .document_scan(&object("k1"), &[])
        .expect("the first survivor forwards to the last");
    assert_eq!(forwarded.doc_id, "k3");
    assert_eq!(
        forwarded
            .facts
            .iter()
            .map(|fact| (fact.id.as_str(), fact.content.as_str()))
            .collect::<Vec<_>>(),
        vec![("f7", "f1 of k2")]
    );
}

/// **A claim stored under the folded thing that no merge lists is named, not
/// dropped.** The survivor serves the claims the merge moved, names the one it
/// did not move with the merge that left it, and the address named reads it.
/// **Paired**: a thing nobody merged into names nothing, and the moved claim is
/// not named.
#[test]
fn a_claim_under_the_folded_thing_that_no_merge_lists_is_named() {
    let state = state_of(
        made("k1", "person:alpha")
            .into_iter()
            .chain(made("k2", "person:beta"))
            .chain(made("k3", "person:gamma"))
            .map(plain)
            .chain([
                claim_made("k2/f1", "f1", "k2"),
                merged("k2", "k1", &[("k2/f1", "f4")]),
                // The claim lands under the folded key after the merge.
                claim_made("k2/f9", "f9", "k2"),
            ]),
    );
    let number = state.merge_events(None).len() as u64;
    assert_eq!(number, 1, "the one merge");
    let named = state.unmapped_claims_of(&object("k1"));
    assert_eq!(named.len(), 1, "{named:?}");
    assert_eq!(named[0].address.to_string(), "person:beta#f9");
    assert_eq!(
        named[0].reason(),
        format!("unmapped by merge event {}", named[0].merge_no)
    );
    assert!(named[0].merge_no > 0, "the merge that left it is named");
    let chains = state.unmapped_chains_of(&object("k1"));
    let history = chains
        .get(&named[0].address)
        .expect("the address named is one the survivor reads");
    assert_eq!(
        history
            .iter()
            .map(|write| write.content.as_str())
            .collect::<Vec<_>>(),
        ["f9 of k2"],
        "the address named reads the claim, as one write holding its words"
    );
    let scan = state
        .document_scan(&object("k1"), &[])
        .expect("the survivor serves its moved claim beside the unmapped claim");
    assert_eq!(scan.doc_id, "k1");
    assert_eq!(
        scan.facts
            .iter()
            .map(|fact| (fact.id.as_str(), fact.content.as_str()))
            .collect::<Vec<_>>(),
        vec![("f4", "f1 of k2")]
    );
    assert_eq!(
        scan.unmapped
            .iter()
            .map(|claim| (claim.address.to_string(), claim.merge_no))
            .collect::<Vec<_>>(),
        vec![("person:beta#f9".to_string(), 1)]
    );
    assert!(
        state.unmapped_claims_of(&object("k3")).is_empty(),
        "a thing nobody merged into names nothing"
    );
}

/// **A claim's history follows a second merge.** A claim of a third thing that
/// stands for a folded claim, and the claim is moved by two merges: its history
/// names the survivor of the last and the label the claim has there.
#[test]
fn a_history_names_the_label_a_chain_of_merges_gave_the_claim() {
    let state = state_of(
        made("k1", "person:alpha")
            .into_iter()
            .chain(made("k2", "person:beta"))
            .chain(made("k3", "person:gamma"))
            .chain(made("k4", "person:delta"))
            .map(plain)
            .chain([
                claim_made("k2/f1", "f1", "k2"),
                plain(ClaimEvent::RecordCreated {
                    record: record("k4/f1"),
                    claim: ClaimBody {
                        stands_for: vec![record("k2/f1")],
                        refs: vec![object("k2")],
                        ..claim("f1", "k4", "points at the source", 2)
                    },
                }),
                merged("k2", "k1", &[("k2/f1", "f2")]),
                merged("k1", "k3", &[("k2/f1", "f3")]),
            ]),
    );
    let chains = state.claim_chains_of(&object("k4"));
    let write = &chains[&FactId("f1".into())][0];
    assert_eq!(
        write.stands_for,
        Some(vec![crate::memory::FactAddress::new(
            handle("person:gamma"),
            FactId("f3".into())
        )]),
        "the stand-in names the claim where the last merge put it"
    );
    assert_eq!(
        write.refs,
        Some(vec![handle("person:gamma")]),
        "the reference to the folded thing names the survivor of the last merge, as the stand-in does"
    );
}

/// **A corpus scan over a State that lists a thing it cannot place says so.** Every State the
/// events build binds a spelling and its address together, so a listed thing always places;
/// a snapshot is read back with both maps as they were written, and one whose address of a
/// listed handle is missing is damage. The scan names the thing and says the State
/// contradicts itself, and the same State with the address answers the document.
#[tokio::test]
async fn a_scan_over_a_state_that_lists_a_thing_it_cannot_place_says_the_state_contradicts_itself()
{
    use std::sync::{Arc, Mutex};
    let state = state_of(made("k1", "person:alpha").into_iter().map(plain));
    let whole = super::super::Reads::new(Arc::new(Mutex::new(state.clone())), Arc::new(|| Ok(())));
    let docs = whole.scan().await.expect("a sound State scans");
    assert_eq!(
        docs.iter()
            .filter_map(|doc| doc.entity.as_ref().map(|entity| entity.id.0.as_str()))
            .collect::<Vec<_>>(),
        ["person:alpha"],
        "the sound State serves the one thing"
    );

    let mut value = serde_json::to_value(&state).expect("the State serializes");
    value["addresses"]
        .as_object_mut()
        .expect("the addresses are a map")
        .remove("person:alpha")
        .expect("the handle was bound");
    let damaged: State = serde_json::from_value(value).expect("the damaged snapshot reads back");
    let blind = super::super::Reads::new(Arc::new(Mutex::new(damaged)), Arc::new(|| Ok(())));
    let refused = blind
        .scan()
        .await
        .expect_err("a thing the State cannot place is not served");
    assert!(
        matches!(&refused, crate::memory::MemoryError::StoredDamage { what, things }
            if what.contains("contradicts itself")
                && things.iter().map(|thing| thing.0.as_str()).collect::<Vec<_>>() == ["person:alpha"]),
        "{refused:?}"
    );
}

/// **The history of an address on a thing folded into another says where the thing
/// went when it names no claim there**, and a live thing with no such claim stays a
/// claim miss.
#[tokio::test]
async fn a_claim_history_at_an_address_on_a_folded_thing_names_the_survivor() {
    use std::sync::{Arc, Mutex};
    let mut state = state_of(
        made("k1", "person:alpha")
            .into_iter()
            .chain(made("k2", "person:beta"))
            .map(plain),
    );
    state.apply(&crate::log::claims::emit::merge(
        object("k1"),
        object("k2"),
        Vec::new(),
        Vec::new(),
        &Default::default(),
    ));
    let reads = super::super::Reads::new(Arc::new(Mutex::new(state)), Arc::new(|| Ok(())));
    let at = |home: &str| crate::memory::FactAddress::new(handle(home), FactId("f999".into()));
    match reads.claim_history(&at("person:alpha")).await {
        Err(crate::memory::MemoryError::AlreadyMerged { attempted, into }) => {
            assert_eq!(
                (attempted.as_str(), into.as_str()),
                ("person:alpha", "person:beta")
            );
        }
        other => panic!("an address on a folded thing names the survivor: {other:?}"),
    }
    assert!(
        matches!(
            reads.claim_history(&at("person:beta")).await,
            Err(crate::memory::MemoryError::UnknownFact { .. })
        ),
        "a live thing with no such claim is a claim miss"
    );
}
