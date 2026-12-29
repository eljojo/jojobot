//! **A merge of numbered collections is refused on a clash and otherwise lands**:
//! the survivor numbers by the same key and the two never issued one number,
//! held or taken back.

use crate::testing::*;
use std::collections::BTreeMap;

use jiff::civil::date;

use super::super::{CaptureRequest, prepare};
use super::{MergeRequest, prepare_merge};
use crate::actor::Actor;
use crate::log::claims::tests::{
    apply, archived, body, claim, created, declare_shipped_kinds, object, replay as replay_bare,
    under, write,
};
use crate::log::claims::{ClaimBody, ClaimEvent, ObjectBody, State};
use crate::memory::numbered::NUMBERS_BY;
use crate::memory::{EntityId, FactId, MemoryError};

/// Replay both histories, then apply the write placement the production merge
/// planner emits. The fixture does not choose which write wins.
fn spec_after_log_merge(
    survivor: &BTreeMap<String, Vec<crate::memory::FieldWrite>>,
    folded: &BTreeMap<String, Vec<crate::memory::FieldWrite>>,
) -> BTreeMap<String, String> {
    use crate::log::claims::tests::record;
    use crate::memory::bot_request::spec_of;
    let mut state = State::default();
    for home in ["bot-request:theta", "topic:scrapbook"] {
        let kind = home.split_once(':').expect("typed address").0;
        apply(
            &mut state,
            &ClaimEvent::ObjectCreated {
                object: object(home),
                body: body(kind, home),
            },
        );
        apply(
            &mut state,
            &ClaimEvent::AddressBound {
                object: object(home),
                address: home.into(),
            },
        );
    }
    let mut created_records = std::collections::BTreeSet::new();
    for history in [survivor, folded] {
        for (key, writes) in history {
            for (offset, held) in writes.iter().enumerate() {
                let home = held.fact.home.as_str();
                let label = &held.fact.local.0;
                let id = format!("{home}#{label}");
                if created_records.insert(id.clone()) {
                    let mut kept = claim(label, home, "a spec write", 1);
                    kept.status = held.status;
                    kept.provenance = held.provenance;
                    kept.standing = held.standing;
                    apply(&mut state, &created(&id, kept));
                }
                let ordinal = offset as u64 + 1;
                let payload = match &held.value {
                    Some(value) => write(&id, home, key, ordinal, value),
                    // A historical key clear removes it across claims (rule 677).
                    None => ClaimEvent::FieldRemoved {
                        record: record(&id),
                        subject: object(home),
                        key: crate::log::claims::KeyId(key.clone()),
                        ordinal,
                        class: crate::memory::WriteClass::Sets,
                        targets: Vec::new(),
                    },
                };
                let mut event = under(None, None, payload);
                event.written_at = held.written_at;
                state.apply(&event);
                assert!(
                    state.record(&record(&id)).is_some(),
                    "the history is replayed"
                );
            }
        }
    }
    let survivor = object("bot-request:theta");
    let folded = object("topic:scrapbook");
    let plan = super::plan_of(&state, &folded, &survivor, None);
    apply(
        &mut state,
        &ClaimEvent::ObjectsMerged {
            folded,
            survivor: survivor.clone(),
            records: plan.records,
            writes: plan.writes,
        },
    );
    spec_of(&state.fields(&survivor, &[]))
}

/// Judge PORT: the_spec_a_merge_leaves_is_read_from_both_histories.
/// Sabotage: append all duplicate writes after the survivor instead of interleaving by time.
#[test]
fn the_spec_a_merge_leaves_is_read_from_both_histories() {
    use crate::memory::bot_request::{DESIRED, MACHINE, MODEL};
    const REQUEST: &str = "bot-request:theta";
    let handle = |text: &str| EntityId(text.into());
    use crate::memory::{FactAddress, FactId, FactStatus, FieldWrite, Provenance, Standing};
    let at = |second: i64| jiff::Timestamp::from_second(1_800_000_000 + second).expect("a moment");
    let write =
        |home: &str, fact: &str, value: Option<&str>, moment: Option<i64>, status: FactStatus| {
            FieldWrite {
                written_at: moment.map(at),
                value: value.map(String::from),
                fact: FactAddress::new(handle(home), FactId(fact.into())),
                recorded_at: Default::default(),
                status,
                provenance: Provenance::Inference,
                standing: Standing::Open,
                note: None,
                recorded_by: None,
                writer: None,
                run: None,
            }
        };
    let history = |pairs: Vec<(&str, Vec<FieldWrite>)>| -> BTreeMap<String, Vec<FieldWrite>> {
        pairs
            .into_iter()
            .map(|(key, writes)| (key.to_string(), writes))
            .collect()
    };
    let held = |pairs: &[(&str, &str)]| -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    };
    let active = FactStatus::Active;
    let spec = spec_after_log_merge;
    let survivor = history(vec![
        (
            DESIRED,
            vec![write(REQUEST, "f1", Some("running"), Some(10), active)],
        ),
        (
            MODEL,
            vec![write(REQUEST, "f1", Some("alpha"), Some(10), active)],
        ),
    ]);

    let newer = history(vec![
        (
            DESIRED,
            vec![write(
                "topic:scrapbook",
                "f1",
                Some("stopped"),
                Some(20),
                active,
            )],
        ),
        (
            MACHINE,
            vec![write(
                "topic:scrapbook",
                "f1",
                Some("machine:theta"),
                Some(5),
                active,
            )],
        ),
    ]);
    assert_eq!(
        spec(&survivor, &newer),
        held(&[
            (DESIRED, "stopped"),
            (MODEL, "alpha"),
            (MACHINE, "machine:theta"),
        ]),
        "a newer write of the folded thing wins, and a key only it wrote arrives",
    );

    let older = history(vec![
        (
            DESIRED,
            vec![write(
                "topic:scrapbook",
                "f1",
                Some("stopped"),
                Some(5),
                active,
            )],
        ),
        (
            MODEL,
            vec![write(
                "topic:scrapbook",
                "f2",
                Some("beta"),
                Some(10),
                active,
            )],
        ),
    ]);
    assert_eq!(
        spec(&survivor, &older),
        held(&[(DESIRED, "running"), (MODEL, "alpha")]),
        "an older write loses, and a write at the same moment loses to the survivor's",
    );

    let unstamped = history(vec![(
        DESIRED,
        vec![write(
            "topic:scrapbook",
            "f1",
            Some("stopped"),
            None,
            active,
        )],
    )]);
    assert_eq!(
        spec(&survivor, &unstamped),
        held(&[(DESIRED, "running"), (MODEL, "alpha")]),
        "a write with no moment is older than a stamped one",
    );

    let archived = history(vec![(
        DESIRED,
        vec![write(
            "topic:scrapbook",
            "f1",
            Some("stopped"),
            Some(20),
            FactStatus::Archived,
        )],
    )]);
    assert_eq!(
        spec(&survivor, &archived),
        held(&[(DESIRED, "running"), (MODEL, "alpha")]),
        "a write of an archived claim does not count",
    );

    let cleared = history(vec![(
        MODEL,
        vec![write("topic:scrapbook", "f1", None, Some(20), active)],
    )]);
    assert_eq!(
        spec(&survivor, &cleared),
        held(&[(DESIRED, "running")]),
        "a newer clear leaves the key off the spec",
    );

    assert_eq!(
        spec(&survivor, &BTreeMap::new()),
        held(&[(DESIRED, "running"), (MODEL, "alpha")]),
        "a duplicate that wrote no spec key leaves the spec as it was",
    );
}

/// A State built by hand from `events`, declaring the shipped kinds as a booted
/// store's State does, because a handle is judged against the kinds the State holds.
fn replay<'a>(events: impl IntoIterator<Item = &'a ClaimEvent>) -> State {
    let mut state = replay_bare(events);
    declare_shipped_kinds(&mut state);
    state
}

fn handle(slug: &str) -> EntityId {
    EntityId(format!("thing:{slug}"))
}

/// A thing filed under `parent`, or under nothing.
fn thing(slug: &str, parent: Option<&str>) -> Vec<ClaimEvent> {
    let id = format!("thing:{slug}");
    vec![
        ClaimEvent::ObjectCreated {
            object: object(&id),
            body: ObjectBody {
                parent: parent.map(|p| object(&format!("thing:{p}"))),
                ..body("thing", &id)
            },
        },
        ClaimEvent::AddressBound {
            object: object(&id),
            address: id,
        },
    ]
}

/// One claim of `slug` that wrote `key`; the claim is taken back when `taken_back`.
fn holds(slug: &str, key: &str, value: &str, taken_back: bool) -> Vec<ClaimEvent> {
    let (record, label, home) = (
        format!("r-{slug}-{key}"),
        format!("f-{slug}-{key}"),
        format!("thing:{slug}"),
    );
    let mut events = vec![
        created(&record, claim(&label, &home, "c", 1)),
        write(&record, &home, key, 1, value),
    ];
    if taken_back {
        events.push(archived(&record, &label, &home));
    }
    events
}

/// Two collections numbering by `num` and what each holds: `(slug, number,
/// taken back)` under the first and the second.
fn world(
    under_a: &[(&str, &str, bool)],
    under_b: &[(&str, &str, bool)],
    b_numbers_by: Option<&str>,
) -> State {
    let mut events = [thing("alpha", None), thing("beta", None)].concat();
    events.extend(holds("alpha", NUMBERS_BY, "num", false));
    if let Some(key) = b_numbers_by {
        events.extend(holds("beta", NUMBERS_BY, key, false));
    }
    for (parent, members) in [("alpha", under_a), ("beta", under_b)] {
        for (slug, number, taken_back) in members {
            events.extend(thing(slug, Some(parent)));
            events.extend(holds(slug, "num", number, *taken_back));
        }
    }
    replay(&events)
}

fn merging(state: &State) -> Result<super::MergePlan, MemoryError> {
    prepare_merge(
        state,
        &[],
        &MergeRequest {
            folded: handle("alpha"),
            survivor: handle("beta"),
            reason: None,
            day: date(2026, 4, 10),
            caller: EntityId("bot:alpha".into()),
            runs: Default::default(),
        },
    )
}

fn refused(result: Result<super::MergePlan, MemoryError>) -> MemoryError {
    match result {
        Err(error) => error,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

/// **A holds 1 and 2 and took 3 back; B holds 4 and 5**: the merge lands, A/1
/// names the member B/1 names, B numbers on from 6, and 3 is not issued again.
#[test]
fn a_merge_of_numbered_collections_lands_when_no_number_was_issued_by_both() {
    let a = [
        ("gamma", "1", false),
        ("delta", "2", false),
        ("epsilon", "3", true),
    ];
    let b = [("zeta", "4", false), ("eta", "5", false)];
    let mut state = world(&a, &b, Some("num"));
    let plan = merging(&state).expect("the merge lands");
    apply(
        &mut state,
        &ClaimEvent::ObjectsMerged {
            folded: plan.folded,
            survivor: plan.survivor,
            records: plan.records,
            writes: plan.writes,
        },
    );
    let through = |spelling: &str| {
        state
            .resolved_entity(&EntityId(spelling.into()))
            .map(|entity| entity.id)
    };
    assert_eq!(through("thing:alpha/1"), Some(handle("gamma")));
    assert_eq!(through("thing:beta/1"), through("thing:alpha/1"));
    assert_eq!(through("thing:beta/4"), Some(handle("zeta")));
    let capture = |subject: &str, number: &str| CaptureRequest {
        fields: [("num".to_string(), number.to_string())].into(),
        sets: ["num".to_string()].into(),
        ..super::super::tests::request(subject)
    };
    for event in thing("theta", Some("beta")) {
        apply(&mut state, &event);
    }
    let refusal = prepare(&state, &[], &capture("thing:theta", "3"));
    assert!(
        refusal.says_no("NumberRetired", &["3", "6"]),
        "3 was issued and taken back, and the next number is 6: {refusal:?}"
    );
}

/// **A and B both hold 1**: refused, naming the member that holds it in B.
#[test]
fn a_merge_is_refused_when_both_collections_hold_one_number() {
    let state = world(
        &[("gamma", "1", false)],
        &[("zeta", "1", false)],
        Some("num"),
    );
    {
        let refused = refused(merging(&state));
        assert!(
            refused.says_no("NumberTaken", &["thing:zeta already holds 1. "]),
            "{refused:?}"
        );
    }
}

/// **A took 4 back and B holds 4**: refused; B's member is untouched and A's
/// members hold no 4, so only the numbers A issued tell the clash.
#[test]
fn a_merge_is_refused_when_one_collection_took_back_what_the_other_holds() {
    let state = world(
        &[("gamma", "1", false), ("epsilon", "4", true)],
        &[("zeta", "4", false)],
        Some("num"),
    );
    {
        let refused = refused(merging(&state));
        assert!(
            refused.says_no("NumberTaken", &["thing:zeta already holds 4. "]),
            "{refused:?}"
        );
    }
}

/// **Both took the same number back**: refused, because the number was issued by both.
#[test]
fn a_merge_is_refused_when_both_collections_took_back_one_number() {
    let state = world(
        &[("gamma", "1", false), ("epsilon", "4", true)],
        &[("zeta", "5", false), ("eta", "4", true)],
        Some("num"),
    );
    assert!(refused(merging(&state)).says_no("NumberRetired", &["4"]));
}

/// **B numbers by another key, or by none**: refused, naming A's member.
#[test]
fn a_merge_is_refused_when_the_survivor_numbers_by_another_key_or_none() {
    for key in [Some("rank"), None] {
        let state = world(&[("gamma", "1", false)], &[("zeta", "4", false)], key);
        {
            let refused = refused(merging(&state));
            assert!(
                refused.says_no("NumberFreed", &["thing:gamma without 1. "]),
                "{key:?}: {refused:?}"
            );
        }
    }
}

/// **A claim an earlier merge left unmapped on the duplicate is not served, so it
/// moves nowhere and takes no number**: the duplicate's own claim moves under the
/// next id, and the leftover that shares its label is not counted beside it.
#[test]
fn a_claim_an_earlier_merge_left_unmapped_is_not_moved_by_the_next_merge() {
    let mut events = [
        thing("alpha", None),
        thing("beta", None),
        thing("iota", None),
    ]
    .concat();
    events.push(created("r-alpha", claim("f1", "thing:alpha", "own", 1)));
    events.push(created("r-iota", claim("f1", "thing:iota", "left", 1)));
    events.push(ClaimEvent::ObjectsMerged {
        folded: object("thing:iota"),
        survivor: object("thing:alpha"),
        records: Vec::new(),
        writes: Vec::new(),
    });
    let state = replay(&events);
    let plan = merging(&state).expect("the merge lands");
    assert_eq!(
        plan.moves,
        vec![(FactId("f1".into()), FactId("f1".into()))],
        "only the claim the duplicate serves moves"
    );
    assert_eq!(plan.records.len(), 1);
    assert_eq!(plan.account, FactId("f2".into()));
}

/// Two documents. The survivor's last section holds an order key no key can follow,
/// so the folded section cannot be placed after it; the duplicate numbers a member
/// when `numbered`, which the survivor does not, so the merge also frees a number.
fn documents(numbered: bool) -> State {
    let document = |slug: &str| {
        let id = format!("document:{slug}");
        vec![
            ClaimEvent::ObjectCreated {
                object: object(&id),
                body: body("document", &id),
            },
            ClaimEvent::AddressBound {
                object: object(&id),
                address: id,
            },
        ]
    };
    let section = |slug: &str, order: &str| {
        let home = format!("document:{slug}");
        vec![
            created(
                &format!("s-{slug}"),
                claim(&format!("f-{slug}"), &home, "section", 1),
            ),
            write(
                &format!("s-{slug}"),
                &home,
                crate::memory::document::ORDER,
                1,
                order,
            ),
        ]
    };
    let mut events = [document("alpha"), document("beta")].concat();
    events.extend(section("alpha", "5"));
    events.extend(section("beta", "10"));
    if numbered {
        let mut member = thing("gamma", None);
        if let ClaimEvent::ObjectCreated { body, .. } = &mut member[0] {
            body.parent = Some(object("document:alpha"));
        }
        events.extend(member);
        events.extend(holds("gamma", "num", "1", false));
        let home = "document:alpha";
        events.push(created("n-alpha", claim("f-n-alpha", home, "c", 1)));
        events.push(write("n-alpha", home, NUMBERS_BY, 1, "num"));
    }
    replay(&events)
}

/// **A merge that breaks the numbering and the placement tells the numbering**: the
/// done rule and the numbering come before the place of a folded section, as they
/// did when each store asked its own rows.
#[test]
fn a_merge_that_breaks_numbering_and_placement_is_refused_for_the_numbering() {
    let request = |state: &State| {
        prepare_merge(
            state,
            &[],
            &MergeRequest {
                folded: EntityId("document:alpha".into()),
                survivor: EntityId("document:beta".into()),
                reason: None,
                day: date(2026, 4, 10),
                caller: EntityId("bot:alpha".into()),
                runs: Default::default(),
            },
        )
    };
    assert!(
        matches!(
            refused(request(&documents(false))),
            MemoryError::InvalidFact(_)
        ),
        "the placement alone is refused as a placement"
    );
    assert!(
        refused(request(&documents(true))).says_no("NumberFreed", &["1"]),
        "the numbering comes first"
    );
}

/// Every event applied as a live write would be, one second after the one before:
/// the stamps a stored log carries, which the unstamped cases above leave out.
fn apply_stamped(state: &mut State, events: &[ClaimEvent], from: i64) -> i64 {
    let mut at = from;
    for event in events {
        let mut stamped = under(Some(Actor::Operator), None, event.clone());
        stamped.written_at =
            Some(jiff::Timestamp::from_second(1_800_000_000 + at).expect("a moment"));
        state.apply(&stamped);
        at += 1;
    }
    at
}

/// **A number the duplicate issued and took back stays issued once a stamped merge
/// has moved its member under the survivor**: the merge records the member's new
/// parent at merge time, and the member's joining is the moment it first sat in
/// the collection that was folded, not the moment of the fold. The survivor's next
/// number is past 9.
#[test]
fn a_number_taken_back_before_a_stamped_merge_stays_issued_on_the_survivor() {
    let mut events = [
        thing("alpha", None),
        thing("beta", None),
        thing("gamma", Some("alpha")),
        thing("zeta", Some("beta")),
    ]
    .concat();
    events.extend(holds("alpha", NUMBERS_BY, "num", false));
    events.extend(holds("beta", NUMBERS_BY, "num", false));
    events.extend(holds("gamma", "num", "9", true));
    events.extend(holds("zeta", "num", "1", false));
    let mut state = crate::log::claims::tests::shipped_state();
    let next = apply_stamped(&mut state, &events, 0);
    let plan = merging(&state).expect("the merge lands");
    apply_stamped(
        &mut state,
        &[ClaimEvent::ObjectsMerged {
            folded: plan.folded,
            survivor: plan.survivor,
            records: plan.records,
            writes: plan.writes,
        }],
        next + 100,
    );
    // Reads and admission use the same collection record after the merge.
    let moved = super::super::numbering::collection(&state, &object("thing:beta"), "num");
    assert_eq!(
        moved.next(),
        10,
        "the admission: 9 was issued and taken back"
    );
    let served =
        crate::log::claims::reads_handle::testing::numbered_scope_in(&state, &handle("beta"))
            .expect("the numbering reads")
            .expect("the survivor numbers its members");
    assert_eq!(served.next(), 10, "the read: 9 was issued and taken back");
}

/// **The sections of a merged document are served in the order the merge placed
/// them**: the survivor holds two sections written earlier, the duplicate one
/// section written later, and the merge appends the duplicate's new order as a write
/// after the merge's plan was made. The plan names that write, so the served order
/// is the survivor's two sections and then the duplicate's, whichever write the
/// stream held first.
#[test]
fn a_placed_section_is_served_after_the_survivors_last_once_a_stamped_merge_has_landed() {
    use crate::memory::document::{ORDER, placed_in_order};
    let document = |slug: &str| {
        let id = format!("document:{slug}");
        vec![
            ClaimEvent::ObjectCreated {
                object: object(&id),
                body: body("document", &id),
            },
            ClaimEvent::AddressBound {
                object: object(&id),
                address: id,
            },
        ]
    };
    let section = |record: &str, label: &str, home: &str, order: &str| {
        vec![
            created(record, claim(label, home, "section", 1)),
            write(record, home, ORDER, 1, order),
        ]
    };
    let mut events = [document("alpha"), document("beta")].concat();
    events.extend(section("r-b1", "f1", "document:beta", "3"));
    events.extend(section("r-b2", "f2", "document:beta", "5"));
    events.extend(section("r-a1", "f1", "document:alpha", "4"));
    let mut state = crate::log::claims::tests::shipped_state();
    let next = apply_stamped(&mut state, &events, 0);
    let plan = prepare_merge(
        &state,
        &[],
        &MergeRequest {
            folded: EntityId("document:alpha".into()),
            survivor: EntityId("document:beta".into()),
            reason: None,
            day: date(2026, 4, 10),
            caller: EntityId("bot:alpha".into()),
            runs: Default::default(),
        },
    )
    .expect("the merge lands");
    assert_eq!(
        plan.placed.len(),
        1,
        "the duplicate's one section is placed"
    );
    // The store appends the placement before it appends the merge event.
    let at = apply_stamped(
        &mut state,
        &[write(
            "r-a1",
            "document:alpha",
            ORDER,
            2,
            &plan.placed[0].order,
        )],
        next + 50,
    );
    apply_stamped(
        &mut state,
        &[ClaimEvent::ObjectsMerged {
            folded: plan.folded,
            survivor: plan.survivor,
            records: plan.records,
            writes: plan.writes,
        }],
        at + 50,
    );
    let scan = state
        .document_scan(&object("document:beta"), &[])
        .expect("the survivor is a document");
    let served: Vec<String> = placed_in_order(&scan.facts)
        .iter()
        .map(|fact| fact.id.0.clone())
        .collect();
    assert_eq!(served, ["f1", "f2", "f3"], "the placed section comes last");
}

/// **A tick the merge places names the new id of its entry**, whichever write of
/// `tick_entry` the stream held first: the survivor holds a tick written earlier, the
/// duplicate a later one, and the merge appends the duplicate tick's new entry after
/// the plan was made.
#[test]
fn a_placed_tick_names_the_new_id_of_its_entry_once_a_stamped_merge_has_landed() {
    use crate::memory::document::ORDER;
    use crate::memory::entries::{TICK_ACT, TICK_ENTRY};
    let list = |slug: &str| {
        let id = format!("list:{slug}");
        vec![
            ClaimEvent::ObjectCreated {
                object: object(&id),
                body: body("list", &id),
            },
            ClaimEvent::AddressBound {
                object: object(&id),
                address: id,
            },
        ]
    };
    let entry = |record: &str, label: &str, home: &str, order: &str| {
        vec![
            created(record, claim(label, home, "entry", 1)),
            write(record, home, ORDER, 1, order),
        ]
    };
    let tick = |record: &str, label: &str, home: &str, entry: &str| {
        vec![
            created(record, claim(label, home, "tick", 1)),
            write(record, home, TICK_ENTRY, 1, entry),
            write(record, home, TICK_ACT, 1, "done"),
        ]
    };
    let mut events = [list("alpha"), list("beta")].concat();
    events.extend(entry("r-b1", "f1", "list:beta", "3"));
    events.extend(tick("r-b2", "f2", "list:beta", "f1"));
    events.extend(entry("r-a1", "f1", "list:alpha", "4"));
    events.extend(tick("r-a2", "f2", "list:alpha", "f1"));
    let mut state = crate::log::claims::tests::shipped_state();
    let next = apply_stamped(&mut state, &events, 0);
    let plan = prepare_merge(
        &state,
        &[],
        &MergeRequest {
            folded: EntityId("list:alpha".into()),
            survivor: EntityId("list:beta".into()),
            reason: None,
            day: date(2026, 4, 10),
            caller: EntityId("bot:alpha".into()),
            runs: Default::default(),
        },
    )
    .expect("the merge lands");
    assert_eq!(plan.ticks.len(), 1, "the duplicate's tick is moved");
    let mut appended: Vec<ClaimEvent> = plan
        .ticks
        .iter()
        .map(|moved| write("r-a2", "list:alpha", TICK_ENTRY, 2, &moved.entry))
        .collect();
    appended.extend(
        plan.placed
            .iter()
            .map(|place| write("r-a1", "list:alpha", ORDER, 2, &place.order)),
    );
    let at = apply_stamped(&mut state, &appended, next + 50);
    apply_stamped(
        &mut state,
        &[ClaimEvent::ObjectsMerged {
            folded: plan.folded,
            survivor: plan.survivor,
            records: plan.records,
            writes: plan.writes,
        }],
        at + 50,
    );
    let scan = state
        .document_scan(&object("list:beta"), &[])
        .expect("the survivor is a list");
    let moved = scan
        .facts
        .iter()
        .find(|fact| fact.id.0 == "f4")
        .expect("the duplicate's tick is the survivor's fourth claim");
    assert_eq!(
        moved.fields.get(TICK_ENTRY).map(String::as_str),
        Some("f3"),
        "the tick names its entry under the new id"
    );
}

/// **A chunk the merge places continues the heading under the id the heading takes
/// on the survivor**, whichever write of `continues` the stream held first: the
/// survivor holds a chunk that continued its own heading earlier, and the merge
/// appends the duplicate chunk's new `continues` after the plan was made.
#[test]
fn a_placed_chunk_continues_the_new_id_of_its_heading_once_a_stamped_merge_has_landed() {
    use crate::memory::document::{CONTINUES, ORDER};
    let document = |slug: &str| {
        let id = format!("document:{slug}");
        vec![
            ClaimEvent::ObjectCreated {
                object: object(&id),
                body: body("document", &id),
            },
            ClaimEvent::AddressBound {
                object: object(&id),
                address: id,
            },
        ]
    };
    let section = |record: &str, label: &str, home: &str, order: &str, head: Option<&str>| {
        let mut events = vec![
            created(record, claim(label, home, "section", 1)),
            write(record, home, ORDER, 1, order),
        ];
        if let Some(head) = head {
            events.push(write(record, home, CONTINUES, 1, head));
        }
        events
    };
    let mut events = [document("alpha"), document("beta")].concat();
    events.extend(section("r-b1", "f1", "document:beta", "3", None));
    events.extend(section("r-b2", "f2", "document:beta", "5", Some("f1")));
    events.extend(section("r-a1", "f1", "document:alpha", "4", None));
    events.extend(section("r-a2", "f2", "document:alpha", "6", Some("f1")));
    let mut state = crate::log::claims::tests::shipped_state();
    let next = apply_stamped(&mut state, &events, 0);
    let plan = prepare_merge(
        &state,
        &[],
        &MergeRequest {
            folded: EntityId("document:alpha".into()),
            survivor: EntityId("document:beta".into()),
            reason: None,
            day: date(2026, 4, 10),
            caller: EntityId("bot:alpha".into()),
            runs: Default::default(),
        },
    )
    .expect("the merge lands");
    let appended: Vec<ClaimEvent> = plan
        .placed
        .iter()
        .flat_map(|place| {
            let record = if place.fact.0 == "f1" { "r-a1" } else { "r-a2" };
            let mut writes = vec![write(record, "document:alpha", ORDER, 2, &place.order)];
            if let Some(head) = &place.continues {
                writes.push(write(record, "document:alpha", CONTINUES, 2, head));
            }
            writes
        })
        .collect();
    let at = apply_stamped(&mut state, &appended, next + 50);
    apply_stamped(
        &mut state,
        &[ClaimEvent::ObjectsMerged {
            folded: plan.folded,
            survivor: plan.survivor,
            records: plan.records,
            writes: plan.writes,
        }],
        at + 50,
    );
    let scan = state
        .document_scan(&object("document:beta"), &[])
        .expect("the survivor is a document");
    let chunk = scan
        .facts
        .iter()
        .find(|fact| fact.id.0 == "f4")
        .expect("the duplicate's chunk is the survivor's fourth claim");
    assert_eq!(
        chunk.fields.get(CONTINUES).map(String::as_str),
        Some("f3"),
        "the chunk continues the heading under its new id"
    );
}

/// **A collection the merge folds is its own scope even when an ancestor numbers by
/// the same key**: the duplicate and the survivor sit under one root that numbers by
/// `num`, the duplicate numbers a member and the survivor numbers nothing. The root
/// is in the chain of the survivor but is not the survivor, so the duplicate's own
/// numbering is still freed and the merge is refused.
#[test]
fn a_merge_into_an_unnumbered_survivor_under_a_numbering_root_frees_the_duplicates_numbers() {
    let mut events = [
        thing("kappa", None),
        thing("alpha", Some("kappa")),
        thing("beta", Some("kappa")),
        thing("gamma", Some("alpha")),
    ]
    .concat();
    events.extend(holds("kappa", NUMBERS_BY, "num", false));
    events.extend(holds("alpha", NUMBERS_BY, "num", false));
    events.extend(holds("gamma", "num", "1", false));
    let state = replay(&events);
    {
        let refused = refused(merging(&state));
        assert!(
            refused.says_no("NumberFreed", &["'thing:alpha' numbers", "without 1. "]),
            "{refused:?}"
        );
    }
}

/// **A merge places each key's writes by the moment the State holds for them, and
/// the newest holds the key.** The survivor wrote `status` as `now` and the duplicate
/// wrote it as `done`; the stamps are set on the writes as a stored log carries
/// them, covering the cases the store's own case cannot reach because the writer
/// stamps every write it takes: an exact tie, and a write with no stamp, which an
/// older build appended. The survivor wins a tie and an unstamped write is older
/// than a stamped one. The order is read back from the merged survivor, which is
/// where the fold decides by it.
#[test]
fn a_merge_places_a_keys_writes_by_the_stamp_the_state_holds() {
    let some = jiff::Timestamp::from_second(1_800_000_100).expect("a moment");
    // (what stands, the survivor's stamp, the duplicate's stamp, the order the
    // writes end up in oldest first, the value the survivor holds)
    type Scenario = (
        &'static str,
        Option<jiff::Timestamp>,
        Option<jiff::Timestamp>,
        [&'static str; 2],
        &'static str,
    );
    let scenarios: [Scenario; 4] = [
        (
            "an exact tie",
            Some(some),
            Some(some),
            ["done", "now"],
            "now",
        ),
        (
            "the survivor's has no stamp",
            None,
            Some(some),
            ["now", "done"],
            "done",
        ),
        (
            "the duplicate's has no stamp",
            Some(some),
            None,
            ["done", "now"],
            "now",
        ),
        ("neither has a stamp", None, None, ["done", "now"], "now"),
    ];
    for (what, survivors, duplicates, order, holds_value) in scenarios {
        let mut events = [thing("alpha", None), thing("beta", None)].concat();
        events.extend(holds("alpha", "status", "done", false));
        events.extend(holds("beta", "status", "now", false));
        let mut state = crate::log::claims::tests::shipped_state();
        for event in &events {
            let mut stamped = under(Some(Actor::Operator), None, event.clone());
            if let ClaimEvent::FieldWritten { subject, .. } = event {
                stamped.written_at = if subject == &object("thing:alpha") {
                    duplicates
                } else {
                    survivors
                };
            }
            state.apply(&stamped);
        }
        let plan = merging(&state).unwrap_or_else(|e| panic!("the merge lands when {what}: {e:?}"));
        let merged = under(
            Some(Actor::Operator),
            None,
            ClaimEvent::ObjectsMerged {
                folded: plan.folded,
                survivor: plan.survivor,
                records: plan.records,
                writes: plan.writes,
            },
        );
        state.apply(&merged);
        let writes: Vec<Option<String>> = state
            .key_history(&object("thing:beta"), "status")
            .into_iter()
            .map(|write| write.value)
            .collect();
        assert_eq!(
            writes,
            vec![Some(order[0].to_string()), Some(order[1].to_string())],
            "when {what}, the survivor serves the writes oldest first",
        );
        assert_eq!(
            writes.last().cloned().flatten().as_deref(),
            Some(holds_value),
            "when {what}, the survivor holds the newest write",
        );
    }
}

/// **A thing folded into one that was folded again answers with the one hop it
/// made**, as a forwarding row does: alpha went into beta and beta into gamma, so a
/// merge naming alpha, on either side, is refused as already merged into beta, the
/// thing alpha was folded into, and not into gamma.
#[test]
fn a_merge_naming_a_thing_in_a_chain_of_folds_names_the_one_hop() {
    let events = [
        thing("alpha", None),
        thing("beta", None),
        thing("gamma", None),
        thing("delta", None),
    ]
    .concat();
    let mut state = replay(&events);
    let request = |folded: &str, survivor: &str| MergeRequest {
        folded: handle(folded),
        survivor: handle(survivor),
        reason: None,
        day: date(2026, 4, 10),
        caller: EntityId("bot:alpha".into()),
        runs: Default::default(),
    };
    let mut at = 0;
    for (folded, survivor) in [("alpha", "beta"), ("beta", "gamma")] {
        let plan = prepare_merge(&state, &[], &request(folded, survivor))
            .unwrap_or_else(|e| panic!("{folded} folds into {survivor}: {e:?}"));
        at = apply_stamped(
            &mut state,
            &[ClaimEvent::ObjectsMerged {
                folded: plan.folded,
                survivor: plan.survivor,
                records: plan.records,
                writes: plan.writes,
            }],
            at + 100,
        );
    }
    for (folded, survivor) in [("alpha", "delta"), ("delta", "alpha")] {
        {
            let refused = refused(prepare_merge(&state, &[], &request(folded, survivor)));
            assert!(
                refused.says_no("AlreadyMerged", &["thing:alpha", "thing:beta"]),
                "{folded} into {survivor}: {refused:?}"
            );
        }
    }
}

/// **The account of a fold is a claim of the survivor, staged before the merge's
/// own event.** Applied in that order, the survivor holds a claim under the id the
/// plan gave the account, and the key writes it made are the survivor's.
#[test]
fn the_staged_events_of_a_merge_create_the_account_on_the_survivor() {
    let events = [
        thing("alpha", None),
        thing("beta", None),
        holds("alpha", "colour", "red", false),
    ]
    .concat();
    let mut state = replay(&events);
    let request = MergeRequest {
        folded: handle("alpha"),
        survivor: handle("beta"),
        reason: Some("the same thing".into()),
        day: date(2026, 4, 10),
        caller: EntityId("bot:alpha".into()),
        runs: Default::default(),
    };
    let plan = prepare_merge(&state, &[], &request).expect("the merge lands");
    let staged = super::merge_staged_events(
        &state,
        &plan,
        &request,
        jiff::Timestamp::from_second(1_800_000_000).expect("a moment"),
    )
    .expect("the merge stages its events");
    let Some(ClaimEvent::RecordCreated { record, claim }) = staged.first() else {
        panic!("the account is created first: {staged:?}");
    };
    assert_eq!(claim.label, plan.account.0, "the plan's id for the account");
    assert_eq!(claim.home, plan.survivor, "the account is the survivor's");
    assert_eq!(claim.content, "the same thing");
    for event in &staged {
        apply(&mut state, event);
    }
    apply(
        &mut state,
        &ClaimEvent::ObjectsMerged {
            folded: plan.folded.clone(),
            survivor: plan.survivor.clone(),
            records: plan.records.clone(),
            writes: plan.writes.clone(),
        },
    );
    assert!(
        state.record(record).is_some(),
        "the survivor holds the account"
    );
    let fields = state.fields(&plan.survivor, &[]);
    assert_eq!(
        fields.get("engine_record").map(String::as_str),
        Some("merge"),
        "the account's own key is the survivor's: {fields:?}"
    );
    assert_eq!(
        fields.get("colour").map(String::as_str),
        Some("red"),
        "what the duplicate held is served by the survivor: {fields:?}"
    );
}

/// **A plan that places a section or a tick the duplicate does not hold stops the
/// merge**: no event is staged for it, so the document is never left half placed.
#[test]
fn a_plan_that_places_what_the_duplicate_does_not_hold_stages_nothing() {
    let state = replay(&[thing("alpha", None), thing("beta", None)].concat());
    let request = MergeRequest {
        folded: handle("alpha"),
        survivor: handle("beta"),
        reason: None,
        day: date(2026, 4, 10),
        caller: EntityId("bot:alpha".into()),
        runs: Default::default(),
    };
    let plan = prepare_merge(&state, &[], &request).expect("the merge lands");
    let section = crate::memory::document::Relocated {
        fact: FactId("f9".into()),
        order: "5".into(),
        continues: None,
    };
    let tick = crate::memory::entries::TickMoved {
        fact: FactId("f9".into()),
        entry: "f1".into(),
    };
    for (what, placed, ticks) in [
        ("a section", vec![section], Vec::new()),
        ("a tick", Vec::new(), vec![tick]),
    ] {
        let wrong = super::MergePlan {
            placed,
            ticks,
            ..plan.clone()
        };
        let staged = super::merge_staged_events(
            &state,
            &wrong,
            &request,
            jiff::Timestamp::from_second(1_800_000_000).expect("a moment"),
        );
        assert!(
            matches!(&staged, Err(MemoryError::InvalidFact(_))),
            "{what}: {staged:?}"
        );
    }
}

/// A bot object, and the address it answers to.
fn bot(slug: &str) -> Vec<ClaimEvent> {
    let id = format!("bot:{slug}");
    vec![
        ClaimEvent::ObjectCreated {
            object: object(&id),
            body: body("bot", &id),
        },
        ClaimEvent::AddressBound {
            object: object(&id),
            address: id,
        },
    ]
}

/// **A thought another bot's run wrote takes no seat in the survivor's room.** The
/// duplicate's thought names the run that first wrote it and no bot; the request says
/// which bot the run belongs to, and only then is the thought read as another's. The
/// same merge with the run unnamed counts it, and the survivor's room of one is full.
#[test]
fn a_duplicates_thought_written_by_another_bots_run_takes_no_seat_in_the_survivors_room() {
    let thought = |label: &str, home: &str| {
        claim(label, home, "the kettle needs descaling", 1)
            .with_edge(Some(("connection".into(), object("thing:kettle"))))
    };
    let mut state = replay(&[bot("beta"), bot("eta"), bot("lisa")].concat());
    let own = EntityId("bot:beta".into());
    state.apply(&under(
        Some(Actor::Bot(own.clone())),
        None,
        created("r-own", thought("f1", "bot:beta")),
    ));
    apply(
        &mut state,
        &write("r-own", "bot:beta", "thought_capacity", 1, "1"),
    );
    state.apply(&under(
        None,
        Some("run-a"),
        created("r-theirs", thought("f1", "bot:eta")),
    ));
    let asking = |runs: BTreeMap<crate::log::RunId, EntityId>| {
        prepare_merge(
            &state,
            &[],
            &MergeRequest {
                folded: EntityId("bot:eta".into()),
                survivor: own.clone(),
                reason: None,
                day: date(2026, 4, 10),
                caller: own.clone(),
                runs,
            },
        )
    };
    let named = BTreeMap::from([(
        crate::log::RunId("run-a".into()),
        EntityId("bot:lisa".into()),
    )]);
    asking(named).expect("another bot's thought takes no seat, so the merge lands");
    {
        let refused = refused(asking(BTreeMap::new()));
        assert!(refused.says_no("MergeOverfillsRoom", &[]), "{refused:?}");
    }
}

/// **A merge brings the duplicate's thoughts into the survivor's room, and the
/// room and the body cap hold against them.** The refusal for the room serves it
/// by the survivor's handle; the refusal for the cap names the thought where it
/// is now. A free slot, and a thought exactly at the cap, land.
#[test]
fn a_merge_is_judged_by_the_survivors_room_and_body_cap() {
    let thought = |home: &str, content: &str| {
        claim("f1", home, content, 1).with_edge(Some(("connection".into(), object("thing:kettle"))))
    };
    let merged = |key: &str, limit: &str, held: bool, arriving: &str| {
        let mut state = replay(&[bot("beta"), bot("eta")].concat());
        apply(
            &mut state,
            &created("r-key", claim("f9", "bot:beta", "a limit", 1)),
        );
        apply(&mut state, &write("r-key", "bot:beta", key, 1, limit));
        if held {
            apply(&mut state, &created("r-own", thought("bot:beta", "held")));
        }
        apply(&mut state, &created("r-new", thought("bot:eta", arriving)));
        folding(&state, "bot:eta", "bot:beta")
    };
    {
        let refused = refused(merged("thought_capacity", "1", true, "arriving"));
        assert!(
            refused.says_no(
                "MergeOverfillsRoom",
                &["bot:beta", "holds 1 of", " of 1, and", "brings 1 more"]
            ),
            "{refused:?}"
        );
        let room = crate::testing::claims_shown(&refused, "room");
        let served: Vec<_> = room.iter().map(|f| f.address().to_string()).collect();
        assert_eq!(served, ["bot:beta#f1"]);
    }
    merged("thought_capacity", "1", false, "arriving").expect("a free slot takes it");
    {
        let refused = refused(merged("thought_body_cap", "5", false, "abcdef"));
        assert!(
            refused.says_no(
                "MergeThoughtTooLong",
                &["bot:beta", "bot:eta#f1", ", 6 characters long", "cap of 5"]
            ),
            "{refused:?}"
        );
    }
    merged("thought_body_cap", "5", false, "abcde").expect("at the cap it lands");
}

/// **A quiet thought counts in a merge.** A capture on the same bot finds room, because that count
/// leaves the quiet one out.
#[test]
fn a_quiet_thought_of_the_survivor_counts_in_a_merge() {
    let thought = |home: &str| {
        claim("f1", home, "held", 1).with_edge(Some(("connection".into(), object("thing:kettle"))))
    };
    let mut state = replay(&[bot("beta"), bot("eta")].concat());
    let long_ago: jiff::Timestamp = "2026-01-01T00:00:00Z".parse().unwrap();
    for payload in [
        created("r-own", thought("bot:beta")),
        write("r-own", "bot:beta", "thought_capacity", 1, "1"),
    ] {
        let mut event = under(None, None, payload);
        event.written_at = Some(long_ago);
        state.apply(&event);
    }
    apply(&mut state, &created("r-new", thought("bot:eta")));
    let now = "2026-04-01T00:00:00Z".parse().unwrap();
    let room = state.thought_room(&object("bot:beta"), &Default::default(), Some(now));
    assert!(
        room.expect("a room").live.is_empty(),
        "the thought is quiet"
    );
    let refused = refused(folding(&state, "bot:eta", "bot:beta"));
    let words = ["holds 1 of", "brings 1 more"];
    assert!(refused.says_no("MergeOverfillsRoom", &words), "{refused:?}");
}

/// **A merge is held to the lower of the two numbers of claims**, so the merged thing never ends
/// over a number it folds to. At the number it lands, and one past it is refused.
#[test]
fn a_merge_is_held_to_the_lower_of_the_two_numbers_of_claims() {
    //   (the kind, the survivor's number, the duplicate's, the number the merge is held to)
    for (kind, own, brought, held_to) in [
        ("thread", Some("4"), Some("3"), Some(3)),
        ("thread", Some("4"), Some("9"), Some(4)),
        ("thread", Some("4"), None, Some(4)),
        ("thread", None, Some("9"), Some(3)),
        ("thread", None, Some("2"), Some(2)),
        ("thread", Some("4"), Some("many"), Some(4)),
        ("topic", None, Some("4"), Some(4)),
        ("topic", None, None, None),
    ] {
        for over in [0, 1] {
            let mut events = Vec::new();
            let claims = held_to.unwrap_or(9) + over - 1;
            for (name, number, count) in [("beta", own, claims), ("eta", brought, 1)] {
                let home = format!("{kind}:{name}");
                events.push(ClaimEvent::ObjectCreated {
                    object: object(&home),
                    body: body(kind, &home),
                });
                events.push(ClaimEvent::AddressBound {
                    object: object(&home),
                    address: home.clone(),
                });
                for n in 1..=count {
                    let id = format!("{name}{n}");
                    events.push(created(&id, claim(&format!("f{n}"), &home, "held", 1)));
                }
                if let Some(number) = number {
                    let id = format!("{name}1");
                    events.push(write(&id, &home, "record_capacity", 1, number));
                }
            }
            let (folded, survivor) = (format!("{kind}:eta"), format!("{kind}:beta"));
            let answer = folding(&replay(&events), &folded, &survivor);
            let row = format!("{kind} {own:?} {brought:?} +{over}: {answer:?}");
            match held_to.filter(|_| over == 1) {
                Some(number) => {
                    let ceiling = format!("ceiling is {number} ");
                    let refused = refused(answer);
                    assert!(refused.says_no("OverCapacity", &[&ceiling]), "{row}");
                }
                None => assert!(answer.is_ok(), "{row}"),
            }
        }
    }
}

/// **A chained merge gives no two writes of a key one place on the survivor.** The
/// account of an earlier merge into the duplicate moves to the survivor, and the new
/// merge's own account is written beside it: the two hold different places for each key
/// they share.
#[test]
fn a_chained_merge_leaves_each_key_one_write_to_a_place() {
    let mut state = replay(
        &[
            thing("alpha", None),
            thing("beta", None),
            thing("gamma", None),
        ]
        .concat(),
    );
    let mut at = 0;
    for (folded, survivor) in [("alpha", "beta"), ("beta", "gamma")] {
        let request = MergeRequest {
            folded: handle(folded),
            survivor: handle(survivor),
            reason: None,
            day: date(2026, 4, 10),
            caller: EntityId("bot:alpha".into()),
            runs: Default::default(),
        };
        let plan = prepare_merge(&state, &[], &request).expect("the merge lands");
        let mut events = super::merge_staged_events(
            &state,
            &plan,
            &request,
            jiff::Timestamp::from_second(1_800_000_000 + at).expect("a moment"),
        )
        .expect("the merge stages its events");
        events.push(ClaimEvent::ObjectsMerged {
            folded: plan.folded,
            survivor: plan.survivor,
            records: plan.records,
            writes: plan.writes,
        });
        at = apply_stamped(&mut state, &events, at + 100);
    }
    let gamma = object("thing:gamma");
    for ((subject, key), stream) in &state.streams {
        if state.survivor(subject) != &gamma {
            continue;
        }
        let mut places: Vec<u64> = stream.iter().map(|write| write.ordinal).collect();
        places.sort_unstable();
        let mut distinct = places.clone();
        distinct.dedup();
        assert_eq!(
            places, distinct,
            "{key:?} on the survivor holds two writes at one place: {places:?}"
        );
    }
}

/// An object of any kind, and the address it answers to.
fn of_kind(kind: &str, slug: &str) -> Vec<ClaimEvent> {
    let id = format!("{kind}:{slug}");
    vec![
        ClaimEvent::ObjectCreated {
            object: object(&id),
            body: body(kind, &id),
        },
        ClaimEvent::AddressBound {
            object: object(&id),
            address: id,
        },
    ]
}

fn folding(state: &State, folded: &str, survivor: &str) -> Result<super::MergePlan, MemoryError> {
    prepare_merge(
        state,
        &[],
        &MergeRequest {
            folded: EntityId(folded.into()),
            survivor: EntityId(survivor.into()),
            reason: None,
            day: date(2026, 10, 4),
            caller: EntityId("bot:alpha".into()),
            runs: Default::default(),
        },
    )
}

/// **A merge names a side that does not exist, folds a thing into itself, or folds a
/// document into a thing: each is refused by the decision, with nothing planned.**
#[test]
fn a_merge_is_refused_for_a_missing_side_for_itself_and_for_a_document_against_a_thing() {
    let state = replay(
        &[
            of_kind("thing", "alpha"),
            of_kind("thing", "beta"),
            of_kind("document", "alpha"),
        ]
        .concat(),
    );
    match refused(folding(&state, "thing:alpha", "thing:gamma")) {
        MemoryError::UnknownEntity { attempted, .. } => assert_eq!(attempted, "thing:gamma"),
        other => panic!("a missing side is an unknown entity: {other:?}"),
    }
    assert!(
        refused(folding(&state, "thing:alpha", "thing:alpha")).says_no("NothingToMerge", &[]),
        "a thing folded into itself is nothing to merge"
    );
    assert!(
        refused(folding(&state, "thing:beta", "document:alpha"))
            .says_no("DocumentMergedWithAThing", &[]),
        "a document is not folded into a thing"
    );
    folding(&state, "thing:alpha", "thing:beta").expect("the control: two things merge");
    // A record the build supplies is refused as one, on either side.
    let supplied = replay(
        &[
            of_kind("view", "beta"),
            vec![
                ClaimEvent::ObjectCreated {
                    object: object("supplied/view:loops"),
                    body: body("view", "view:loops"),
                },
                ClaimEvent::AddressBound {
                    object: object("supplied/view:loops"),
                    address: "view:loops".into(),
                },
            ],
        ]
        .concat(),
    );
    for (folded, survivor) in [("view:loops", "view:beta"), ("view:beta", "view:loops")] {
        assert!(
            refused(folding(&supplied, folded, survivor))
                .says_no("SuppliedHandle", &["view:loops"]),
            "{folded} into {survivor}"
        );
    }
}

/// **A duplicate that holds a ceiling is not folded into the bot that asks for the merge.** The
/// ceiling on a bot's room is written by the bot above it, never by the bot itself, and a merge
/// carries every key the duplicate holds. The decision reads the duplicate's keys from the State
/// it decides over, so a ceiling written before the decision is refused, and a duplicate that
/// holds none merges.
#[test]
fn a_duplicates_ceiling_is_refused_when_the_survivor_is_the_callers_own_bot() {
    let own = EntityId("bot:beta".into());
    let merging_into_own = |state: &State, duplicate: &str| {
        prepare_merge(
            state,
            &[],
            &MergeRequest {
                folded: EntityId(format!("bot:{duplicate}")),
                survivor: own.clone(),
                reason: None,
                day: date(2026, 4, 10),
                caller: own.clone(),
                runs: Default::default(),
            },
        )
    };
    let mut state = replay(&[bot("beta"), bot("eta"), bot("lisa")].concat());
    merging_into_own(&state, "eta").expect("the control: a duplicate with no ceiling merges");

    apply(
        &mut state,
        &created("r-ceiling", claim("f1", "bot:eta", "a ceiling", 1)),
    );
    apply(
        &mut state,
        &write("r-ceiling", "bot:eta", "thought_capacity", 1, "5"),
    );
    {
        let refused = refused(merging_into_own(&state, "eta"));
        assert!(
            refused.says_no("MergeCarriesGuardedKeys", &["thought_capacity"]),
            "{refused:?}"
        );
    }
    merging_into_own(&state, "lisa").expect("a duplicate that holds none still merges");
}

/// One claim of `slug` filed as `record` under `label`, as `body` shapes it.
fn said(record: &str, label: &str, slug: &str, body: impl FnOnce(&mut ClaimBody)) -> ClaimEvent {
    let mut said = claim(label, &format!("thing:{slug}"), record, 1);
    body(&mut said);
    created(record, said)
}

/// A write by `slug` of `key` naming `targets`, kept as the marks a store keeps.
fn names(slug: &str, key: &str, targets: &[&str]) -> Vec<ClaimEvent> {
    let (record, home) = (format!("r-{slug}"), format!("thing:{slug}"));
    let ids: Vec<String> = targets.iter().map(|t| format!("thing:{t}")).collect();
    let value: Vec<String> = ids.iter().map(|id| format!("@#{id}")).collect();
    let ClaimEvent::FieldWritten {
        record: id,
        subject,
        key,
        ordinal,
        class,
        write,
        ..
    } = write(&record, &home, key, 1, &value.join(", "))
    else {
        unreachable!("a write is a field written");
    };
    vec![
        said(&record, "f1", slug, |_| {}),
        ClaimEvent::FieldWritten {
            record: id,
            subject,
            key,
            ordinal,
            class,
            write,
            targets: ids.iter().map(|id| object(id)).collect(),
        },
    ]
}

/// **Every pointer at a folded thing is served as its survivor**: a child's
/// parent, a claim's edge, refs and lineage, and a field or list that names it.
/// A list that named both sides names the survivor once, where the first of them
/// stood. What pointed elsewhere is served as it was.
#[test]
fn every_pointer_at_a_folded_thing_is_served_as_its_survivor() {
    use crate::log::claims::tests::record;
    let mut events: Vec<ClaimEvent> = [
        "alpha", "beta", "gamma", "delta", "middle", "both", "neither", "single", "aside",
    ]
    .iter()
    .flat_map(|slug| thing(slug, None))
    .collect();
    events.extend(thing("child", Some("alpha")));
    events.extend([
        said("r-moves", "f1", "alpha", |_| {}),
        said("r-stays", "f1", "beta", |_| {}),
        said("r-built", "f1", "gamma", |c| {
            c.derived_from = Some(record("r-moves"));
            c.edge = Some(("connection".into(), object("thing:alpha")));
            c.refs = vec![object("thing:alpha")];
        }),
        said("r-steady", "f2", "gamma", |c| {
            c.derived_from = Some(record("r-stays"));
        }),
        said("r-alone", "f3", "gamma", |_| {}),
    ]);
    events.extend(names("single", "points_at", &["alpha"]));
    events.extend(names("aside", "points_at", &["delta"]));
    events.extend(names("middle", "list", &["gamma", "alpha", "delta"]));
    events.extend(names("both", "list", &["alpha", "gamma", "beta"]));
    events.extend(names("neither", "list", &["gamma", "delta"]));
    let mut state = replay(&events);

    let plan = merging(&state).expect("the merge lands");
    apply(
        &mut state,
        &ClaimEvent::ObjectsMerged {
            folded: plan.folded.clone(),
            survivor: plan.survivor.clone(),
            records: plan.records,
            writes: plan.writes,
        },
    );

    let fact = |id: &str| state.fact(&record(id)).expect("the claim is held");
    let built = fact("r-built");
    assert_eq!(built.edge.map(|e| e.object), Some(handle("beta")), "edge");
    assert_eq!(built.refs, vec![handle("beta")], "refs");
    let moved = fact("r-moves").address();
    assert_eq!(moved.home, handle("beta"), "the source moved");
    assert_ne!(moved, fact("r-stays").address(), "under its own label");
    assert_eq!(built.derived_from, Some(moved), "the moved source");
    assert_eq!(
        fact("r-steady").derived_from,
        Some(fact("r-stays").address()),
        "a source the merge did not move"
    );
    assert_eq!(fact("r-alone").derived_from, None, "no source");

    let listing = state.listing(None);
    let under = |row: &&crate::memory::Entity| {
        row.parent == Some(handle("beta")) && row.merged_into.is_none()
    };
    let children: Vec<&EntityId> = listing.iter().filter(under).map(|row| &row.id).collect();
    assert_eq!(children, vec![&handle("child")], "parent");

    for (holder, key, served) in [
        ("single", "points_at", &["beta"][..]),
        ("aside", "points_at", &["delta"]),
        ("middle", "list", &["gamma", "beta", "delta"]),
        ("both", "list", &["beta", "gamma"]),
        ("neither", "list", &["gamma", "delta"]),
    ] {
        let links: Vec<EntityId> = served.iter().map(|slug| handle(slug)).collect();
        let text: Vec<&str> = links.iter().map(|link| link.0.as_str()).collect();
        let text = text.join(", ");
        let record = fact(&format!("r-{holder}"));
        assert_eq!(record.fields.get(key), Some(&text), "{holder}: the claim");
        assert_eq!(record.field_links.get(key), Some(&links), "{holder}: links");
        let held = state.fields_served(&object(&format!("thing:{holder}")), &[]);
        assert_eq!(held.get(key), Some(&text), "{holder}: the thing");
    }
}

/// **A collection issued only what was written on a member while it numbered.** A
/// number taken back before the thing numbered, or before its holder joined, is
/// not counted by the read; one taken back since is.
#[test]
fn the_next_number_counts_only_what_a_member_was_given_in_the_collection() {
    let mut events = [
        thing("alpha", None),
        thing("gamma", Some("alpha")),
        thing("zeta", None),
        thing("delta", Some("alpha")),
    ]
    .concat();
    events.extend(holds("gamma", "num", "99", true));
    events.extend(holds("alpha", NUMBERS_BY, "num", false));
    // Taken back while the collection numbers, before its holder is a member.
    events.extend(holds("zeta", "num", "98", true));
    let mut state = crate::log::claims::tests::shipped_state();
    let at = apply_stamped(&mut state, &events, 0);
    let next = |state: &State| {
        crate::log::claims::reads_handle::testing::numbered_scope_in(state, &handle("alpha"))
            .expect("the numbering reads")
            .expect("the thing numbers its members")
            .next()
    };
    let joined = [ClaimEvent::ObjectRevised {
        object: object("thing:zeta"),
        body: ObjectBody {
            parent: Some(object("thing:alpha")),
            ..body("thing", "thing:zeta")
        },
    }];
    let at = apply_stamped(&mut state, &joined, at);
    assert_eq!(next(&state), 1, "nothing was issued in the collection");
    apply_stamped(&mut state, &holds("delta", "num", "7", true), at);
    assert_eq!(next(&state), 8, "7 was issued and taken back");
}

/// **A session handle is refused on either side of a merge**, by its kind alone and
/// before either side is looked up. No row exists for the handle in this case.
#[test]
fn a_session_handle_is_refused_on_either_side_of_a_merge() {
    let state = replay(&[of_kind("thing", "alpha"), of_kind("thing", "beta")].concat());
    for (folded, survivor) in [
        ("session:alpha", "thing:alpha"),
        ("thing:alpha", "session:alpha"),
    ] {
        match refused(folding(&state, folded, survivor)) {
            MemoryError::InvalidSubject(said) => {
                assert!(said.contains("session"), "{folded} into {survivor}: {said}")
            }
            other => panic!("{folded} into {survivor}: {other:?}"),
        }
    }
    folding(&state, "thing:alpha", "thing:beta").expect("the control: two things merge");
}

/// **A merge of members is held to the numbers they carry.** Alpha numbers its
/// members: beta holds 2, gamma holds none, delta holds none but has a child
/// holding 11, and kappa carries 5, a number a retraction took back. Omega, outside,
/// holds 2. Each row folds one thing into another and says what the collection
/// says of it.
#[test]
fn a_merge_of_members_is_held_to_the_numbers_of_the_collection() {
    let mut events = [
        thing("alpha", None),
        thing("beta", Some("alpha")),
        thing("gamma", Some("alpha")),
        thing("delta", Some("alpha")),
        thing("eta", Some("delta")),
        thing("kappa", Some("alpha")),
        thing("omega", None),
        thing("sigma", None),
    ]
    .concat();
    events.extend(holds("alpha", NUMBERS_BY, "num", false));
    events.extend(holds("beta", "num", "2", false));
    events.extend(holds("eta", "num", "11", false));
    events.extend(holds("kappa", "num", "5", true));
    events.extend(holds("omega", "num", "2", false));
    let state = replay(&events);
    let rows = [
        (
            "a thing outside folded into a member, a number held twice",
            "omega",
            "gamma",
            Some("taken thing:beta 2"),
        ),
        (
            "a member folded out of the collection",
            "beta",
            "sigma",
            Some("freed thing:beta 2"),
        ),
        (
            "a member whose child holds a number folded out",
            "delta",
            "sigma",
            Some("freed thing:eta 11"),
        ),
        (
            "a member carrying a taken-back number folded out",
            "kappa",
            "sigma",
            None,
        ),
        (
            "a member that holds none folded into a numbered one",
            "gamma",
            "beta",
            None,
        ),
        (
            "a numbered member folded into one that holds none",
            "beta",
            "gamma",
            None,
        ),
        (
            "a member carrying a taken-back number folded into a sibling",
            "kappa",
            "gamma",
            None,
        ),
    ];
    for (rule, folded, survivor, expected) in rows {
        let answer = folding(
            &state,
            &format!("thing:{folded}"),
            &format!("thing:{survivor}"),
        );
        let said = match &answer {
            Ok(_) => None,
            Err(refused) => Some(crate::testing::numbering_said(refused)),
        };
        assert_eq!(said.as_deref(), expected, "{rule}");
    }
}

/// **What a folded thing's child holds is held with the survivor's numbers.**
/// Omega, outside the collection, has a child holding 12 and is folded into
/// beta, a member holding 5. The child is then served under beta, so a number
/// the collection holds is refused on it, the number it holds cannot be freed,
/// and a write that keeps its number lands.
#[test]
fn a_folded_things_child_is_held_to_the_survivors_numbers() {
    let mut events = [
        thing("alpha", None),
        thing("beta", Some("alpha")),
        thing("omega", None),
        thing("eta", Some("omega")),
    ]
    .concat();
    events.extend(holds("alpha", NUMBERS_BY, "num", false));
    events.extend(holds("beta", "num", "5", false));
    events.extend(holds("eta", "num", "12", false));
    let mut state = replay(&events);
    let plan = folding(&state, "thing:omega", "thing:beta").expect("a thing outside folds in");
    apply(
        &mut state,
        &ClaimEvent::ObjectsMerged {
            folded: plan.folded,
            survivor: plan.survivor,
            records: plan.records,
            writes: plan.writes,
        },
    );
    let writing = |fields: &[(&str, &str)]| CaptureRequest {
        fields: fields
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect(),
        sets: fields.iter().map(|(key, _)| key.to_string()).collect(),
        ..super::super::tests::request("thing:eta")
    };
    assert!(
        prepare(&state, &[], &writing(&[("num", "5")]))
            .says_no("NumberTaken", &["thing:beta already holds 5. "]),
        "a number the collection holds is refused on the child"
    );
    assert!(
        prepare(&state, &[], &writing(&[("num", "13")])).says_no("NumberFreed", &["12"]),
        "the number the child holds cannot be freed"
    );
    for kept in [&[("num", "12")][..], &[("note", "no number here")][..]] {
        assert!(
            prepare(&state, &[], &writing(kept)).is_ok(),
            "a write that keeps the numbers lands: {kept:?}"
        );
    }
}

/// **A merge may not leave the survivor without a key its kind requires.** The
/// promise holds its day; the duplicate wrote a day and later took it off, so
/// its newest write of the key is the removal and the survivor would serve it.
/// The merge is refused naming the key, and a duplicate that never wrote the key
/// folds in.
#[test]
fn a_merge_that_removes_the_day_a_promise_requires_is_refused() {
    use crate::log::claims::tests::clear;
    let mut events = [of_kind("promise", "alpha"), of_kind("thing", "omega")].concat();
    events.extend([
        created("r-alpha", claim("f1", "promise:alpha", "owed", 1)),
        write("r-alpha", "promise:alpha", "promised_by", 1, "2026-12-01"),
        created("r-omega", claim("f1", "thing:omega", "had a day", 1)),
        write("r-omega", "thing:omega", "promised_by", 1, "2026-12-02"),
        clear("r-omega", "thing:omega", "promised_by", 2),
    ]);
    events.extend(of_kind("thing", "sigma"));
    let mut state = crate::log::claims::tests::shipped_state();
    apply_stamped(&mut state, &events, 0);
    {
        let refused = folding(&state, "thing:omega", "promise:alpha");
        assert!(
            refused.says_no("BreaksFit", &["promise", "promised_by"]),
            "{refused:?}"
        );
    }
    assert!(
        folding(&state, "thing:sigma", "promise:alpha").is_ok(),
        "a duplicate that never wrote the key leaves the day alone"
    );
}

fn empty_collection_collision(withdrawn: bool, reverse: bool) {
    let mut state = replay(&[]);
    let events = [
        thing("alpha", None),
        thing("beta", None),
        holds("alpha", NUMBERS_BY, "num", false),
        holds("beta", NUMBERS_BY, "num", false),
        thing("gamma", Some("alpha")),
        holds("gamma", "num", "9", true),
        thing("zeta", Some("beta")),
        holds("zeta", "num", "9", withdrawn),
    ]
    .concat();
    let at = apply_stamped(&mut state, &events, 1_800_000_000);
    let child = object("thing:gamma");
    let mut body = state.object(&child).unwrap().clone();
    body.parent = None;
    // The old guard refuses this departure; the issued record must survive it.
    apply_stamped(
        &mut state,
        &[ClaimEvent::ObjectRevised {
            object: child,
            body,
        }],
        at,
    );
    assert!(state.members_below(&object("thing:alpha")).is_empty());
    for collection in ["thing:alpha", "thing:beta"] {
        assert!(state.number_issued(&object(collection), "num", 9));
    }
    let (folded, survivor) = if reverse {
        ("beta", "alpha")
    } else {
        ("alpha", "beta")
    };
    let error = refused(prepare_merge(
        &state,
        &[],
        &MergeRequest {
            folded: handle(folded),
            survivor: handle(survivor),
            reason: None,
            day: date(2026, 4, 10),
            caller: EntityId("bot:alpha".into()),
            runs: Default::default(),
        },
    ));
    if !reverse && !withdrawn {
        assert!(
            error.says_no("NumberTaken", &["thing:zeta already holds 9. "]),
            "{error:?}"
        );
    } else {
        assert!(error.says_no("NumberRetired", &["9"]), "{error:?}");
    }
}

#[test]
fn an_empty_collection_cannot_merge_into_a_collection_holding_its_withdrawn_number() {
    empty_collection_collision(false, false);
}

#[test]
fn an_empty_collection_cannot_merge_into_a_collection_that_withdrew_the_same_number() {
    empty_collection_collision(true, false);
}

#[test]
fn a_collection_holding_a_number_cannot_merge_into_an_empty_collection_that_issued_it() {
    empty_collection_collision(false, true);
}

#[test]
fn a_collection_that_withdrew_a_number_cannot_merge_into_an_empty_collection_that_issued_it() {
    empty_collection_collision(true, true);
}
