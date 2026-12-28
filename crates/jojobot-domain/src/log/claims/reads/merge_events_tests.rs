use super::super::tests::{body, claim, moment, object, record, under};
use super::super::{ClaimEvent, MovedRecord, State};
use crate::log::Event;
use crate::memory::{EntityId, FactId, MergeEvent};
use crate::testing::*;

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
    let rows = state.listing(None);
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

/// A thing called by a name and its aliases.
fn called(id: &str, handle: &str, name: &str, aliases: &[&str]) -> [ClaimEvent; 2] {
    let mut made = made(id, handle);
    if let ClaimEvent::ObjectCreated { body, .. } = &mut made[0] {
        body.name = name.into();
        body.aliases = aliases.iter().map(|alias| alias.to_string()).collect();
    }
    made
}

/// **A survivor answers to each folded name once**, the folded things in the order of their
/// handles, each with its name before its aliases: without a name the survivor wears, whatever its
/// case, and without a repeat. What was folded into the folded thing is named too, and a thing that
/// was folded away answers for nobody.
#[test]
fn a_survivor_is_named_each_folded_name_once() {
    let state = state_of(
        called("k1", "person:alpha", "Kept", &["Shared"])
            .into_iter()
            .chain(called(
                "k2",
                "person:gamma",
                "Spare",
                &["SHARED", "Extra", "extra"],
            ))
            .chain(called("k3", "person:beta", "Older", &["Ancient"]))
            .chain(called("k4", "person:sigma", "Alone", &["Solo"]))
            .map(plain)
            .chain([merged("k3", "k2", &[]), merged("k2", "k1", &[])]),
    );
    let rows = state.listing(None);
    let named: Vec<_> = rows
        .iter()
        .map(|row| (row.id.as_str(), row.folded_names.join(" ")))
        .collect();
    assert_eq!(
        named,
        [
            ("person:alpha", "Older Ancient Spare Extra".to_string()),
            ("person:beta", String::new()),
            ("person:gamma", String::new()),
            ("person:sigma", String::new()),
        ]
    );
    assert_eq!(rows[0].aliases, ["Shared"], "no alias was moved");
}

/// **A merge that closes a loop folds nothing**: each thing is still listed, and the listing is
/// the one the merges before it made.
#[test]
fn a_merge_that_closes_a_loop_changes_no_row_of_the_listing() {
    let listed = |merges: Vec<Event<ClaimEvent>>| {
        let things = called("k1", "person:alpha", "Kept", &[])
            .into_iter()
            .chain(called("k2", "person:beta", "Spare", &[]))
            .chain(called("k3", "person:gamma", "Older", &[]));
        state_of(things.map(plain).chain(merges)).listing(None)
    };
    let before = listed(vec![merged("k2", "k3", &[])]);
    assert_eq!(before.len(), 3);
    assert_eq!(before[2].folded_names, ["Spare"]);
    let after = listed(vec![merged("k2", "k3", &[]), merged("k3", "k2", &[])]);
    assert_eq!(after, before);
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

/// **The place the events say a claim went is the place the State serves it.** A
/// claim is moved by two merges, and its old address names the survivor of the last
/// merge and the label it gave. The State
/// serves the claim there under that label. A read through the first survivor
/// forwards to that document; the first label no longer belongs to the claim.
#[test]
fn an_old_address_ends_where_the_state_serves_the_claim() {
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
    let filed = crate::memory::FactAddress::new(handle("person:beta"), FactId("f1".into()));
    let now = state.address_now(&filed).expect("the thing can be read");
    assert_eq!(
        now.to_string(),
        "person:gamma#f7",
        "both merges are followed"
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

/// Alpha, beta and gamma, and what happened to them.
fn three_things(events: impl IntoIterator<Item = Event<ClaimEvent>>) -> State {
    let things = made("k1", "person:alpha")
        .into_iter()
        .chain(made("k2", "person:beta"))
        .chain(made("k3", "person:gamma"));
    state_of(things.map(plain).chain(events))
}

/// **A thing that an old log folds twice belongs to the second survivor alone**, with all that
/// was folded into it before.
#[test]
fn a_second_fold_takes_a_thing_and_its_names_from_the_first_survivor() {
    let folds = [
        merged("k4", "k3", &[]),
        merged("k3", "k1", &[]),
        merged("k3", "k2", &[]),
    ];
    let state = three_things(
        made("k4", "person:delta")
            .map(plain)
            .into_iter()
            .chain(folds),
    );
    let named = |handle: &str| {
        let row = state.resolved_entity(&EntityId(handle.into()));
        row.expect("it is there").folded_names
    };
    assert_eq!(named("person:alpha"), Vec::<String>::new());
    assert_eq!(named("person:beta"), ["person:delta", "person:gamma"]);
}

/// **The newest of two merges that moved one claim says where it went.** Each of them names the
/// label it had under the thing it came from.
#[test]
fn the_newest_of_two_merges_of_one_claim_says_where_it_went() {
    let state = three_things([
        claim_made("k3/f1", "f1", "k3"),
        merged("k3", "k1", &[("k3/f1", "f4")]),
        merged("k3", "k2", &[("k3/f1", "f7")]),
    ]);
    let filed = crate::memory::FactAddress::new(handle("person:gamma"), FactId("f1".into()));
    let now = state.address_now(&filed).expect("the thing can be read");
    assert_eq!(now.to_string(), "person:beta#f7");
}

/// **A claim that the newest merge does not name keeps the address the older merge gave it.**
#[test]
fn a_claim_the_newest_merge_does_not_name_keeps_the_label_the_first_gave() {
    let state = three_things([
        claim_made("k3/f1", "f1", "k3"),
        claim_made("k3/f2", "f2", "k3"),
        merged("k3", "k1", &[("k3/f1", "f4"), ("k3/f2", "f5")]),
        merged("k3", "k2", &[("k3/f1", "f7")]),
    ]);
    let filed = crate::memory::FactAddress::new(handle("person:gamma"), FactId("f2".into()));
    let now = state.address_now(&filed).expect("the thing can be read");
    assert_eq!(now.to_string(), "person:alpha#f5");
}

/// **A source that a merge left on the folded thing is named by the address it has there.** The
/// survivor has another claim under that label.
#[test]
fn a_source_that_a_merge_left_behind_is_not_named_as_the_survivors_claim() {
    let mut built = claim("f2", "k1", "worked out", 1);
    built.derived_from = Some(record("k2/f1"));
    built.stands_for = vec![record("k2/f1")];
    let state = three_things([
        claim_made("k1/f1", "f1", "k1"),
        claim_made("k2/f1", "f1", "k2"),
        plain(ClaimEvent::RecordCreated {
            record: record("k1/f2"),
            claim: built,
        }),
        merged("k2", "k1", &[]),
    ]);
    let built = state.fact(&record("k1/f2")).expect("it is there");
    let source = built.derived_from.expect("it names its source");
    assert_eq!(source.to_string(), "person:beta#f1");
    assert_eq!(built.stands_for, std::slice::from_ref(&source));
    let named = state.record_named(&source);
    assert_eq!(
        named,
        Some(&record("k2/f1")),
        "the address reads that claim"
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
                    claim: claim("f1", "k4", "points at the source", 2)
                        .with_stands_for(vec![record("k2/f1")])
                        .with_refs(vec![object("k2")]),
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
    {
        let refused = reads.claim_history(&at("person:alpha"));
        assert!(
            refused.says_no("AlreadyMerged", &["person:alpha", "person:beta"]),
            "{refused:?}"
        );
    }
    assert!(
        reads
            .claim_history(&at("person:beta"))
            .says_no("UnknownFact", &[]),
        "a live thing with no such claim is a claim miss"
    );
}
