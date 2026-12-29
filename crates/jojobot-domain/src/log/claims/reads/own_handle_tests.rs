use super::super::tests::{body, claim, created, day, object, record, under, write};
use super::super::{ClaimEvent, State};
use crate::memory::guard::MatchReason;
use crate::memory::{EntityId, MemoryError};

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

fn merged(folded: &str, survivor: &str) -> ClaimEvent {
    ClaimEvent::ObjectsMerged {
        folded: object(folded),
        survivor: object(survivor),
        records: Vec::new(),
        writes: Vec::new(),
    }
}

fn state_of(events: impl IntoIterator<Item = ClaimEvent>) -> State {
    let mut state = State::default();
    for event in events {
        state.apply(&under(None, None, event));
    }
    state
}

/// **A survivor keeps the handle it wore, and a folded thing keeps its own.**
/// The folded thing's spellings answer to the survivor after a merge, so a read
/// that served the first spelling of them all would serve a survivor under the
/// handle of the thing folded into it whenever that sorts first.
#[test]
fn a_merge_leaves_each_thing_its_own_handle() {
    let state = state_of(
        made("k1", "person:gamma")
            .into_iter()
            .chain(made("k2", "person:alpha"))
            .chain(made("k3", "person:beta"))
            .chain([merged("k2", "k1"), merged("k1", "k3")]),
    );
    let handle = |id: &str| state.own_handle_of(&object(id)).map(|h| h.0);
    assert_eq!(handle("k2").as_deref(), Some("person:alpha"));
    assert_eq!(handle("k1").as_deref(), Some("person:gamma"));
    assert_eq!(handle("k3").as_deref(), Some("person:beta"));
}

/// **Every read serves a survivor under the handle it wore itself**, whichever
/// handle sorts first among the things folded into it. The store serves
/// `person:gamma` here; the listing, the entity, the fact's home and the scan
/// must all agree, or a read finds the survivor under a name nothing else uses.
#[test]
fn every_read_serves_a_survivor_under_its_own_handle() {
    let state = state_of(
        made("k1", "person:gamma")
            .into_iter()
            .chain(made("k2", "person:alpha"))
            .chain([
                created("k1/f1", claim("f1", "k1", "says", 1)),
                merged("k2", "k1"),
            ]),
    );
    let gamma = EntityId("person:gamma".into());
    let listed = state.listing(None).into_iter();
    let standing = listed.filter(|row| row.merged_into.is_none());
    let handles: Vec<String> = standing.map(|row| row.id.to_string()).collect();
    assert_eq!(handles, ["person:gamma"]);
    assert!(state.entity(&gamma).is_some(), "the survivor is served");
    let fact = state.fact(&record("k1/f1")).unwrap();
    assert_eq!(fact.home, gamma);
    let scan = state.document_scan(&object("k1"), &[]).unwrap();
    assert_eq!(scan.entity.unwrap().id, gamma);
}

/// **The offer after a missed number names every number that is taken.** A thing whose handle was
/// retired is not listed, but a member under it still holds its number: a write of that number is
/// refused, and its address answers, so the offer names it too.
#[test]
fn a_member_under_a_thing_the_listing_leaves_out_is_offered() {
    let filed = |id: &str, handle: &str, parent: Option<&str>| {
        let (kind, _) = handle.split_once(':').expect("a handle names its kind");
        let mut body = body(kind, handle);
        body.parent = parent.map(object);
        [
            ClaimEvent::ObjectCreated {
                object: object(id),
                body,
            },
            ClaimEvent::AddressBound {
                object: object(id),
                address: handle.to_string(),
            },
        ]
    };
    let holds = |record: &str, home: &str, key: &str, value: &str| {
        [
            created(record, claim(record, home, "held", 1)),
            write(record, home, key, 1, value),
        ]
    };
    let mut state = state_of(
        filed("k1", "topic:alpha", None)
            .into_iter()
            .chain(filed("k2", "topic:beta", Some("k1")))
            .chain(filed("k3", "decision:gamma", Some("k2")))
            .chain(holds("r1", "k1", "numbers_by", "number"))
            .chain(holds("r2", "k3", "number", "7")),
    );
    let missed = EntityId("topic:alpha/99".into());
    let held = |state: &State| {
        let MemoryError::UnknownEntity { nearest, .. } = state.unknown_entity(&missed) else {
            panic!("a number nobody holds is a miss");
        };
        let held = nearest
            .into_iter()
            .filter(|offer| matches!(offer.reason, MatchReason::HeldNumber(_)));
        held.map(|offer| offer.handle.0).collect::<Vec<_>>()
    };
    assert_eq!(held(&state), ["topic:alpha/7"]);

    let retired = ClaimEvent::AddressRetired {
        object: object("k2"),
        address: "topic:beta".to_string(),
        day: day(2),
    };
    state.apply(&under(None, None, retired));
    assert_eq!(held(&state), ["topic:alpha/7"]);
    let answers = state.member_numbered(&EntityId("topic:alpha/7".into()));
    assert_eq!(answers, Some(&object("k3")));
}
