//! **The order an edit meets its refusals in, and what it admits.** Each row of
//! the table sends a request with the faults named and reads which one comes
//! back first.

use std::collections::{BTreeMap, BTreeSet};

use super::super::tests::{archived, body, claim, created, object, replay, write};
use super::super::{ClaimBody, ClaimEvent, ObjectBody, State};
use super::{Door, PatchRequest, Refusal, prepare_patch};
use crate::actor::Actor;
use crate::memory::types::{DeclaredType, Field, ValueType};
use crate::memory::{Edge, EdgeShape, EntityId, FactPatch, MemoryError, Provenance, Standing};

fn thing(id: &str) -> Vec<ClaimEvent> {
    vec![
        ClaimEvent::ObjectCreated {
            object: object(id),
            body: ObjectBody {
                ..body("thing", id)
            },
        },
        ClaimEvent::AddressBound {
            object: object(id),
            address: id.to_string(),
        },
    ]
}

/// `alpha` holds a live claim `f1` that set `colour`, and a claim `f2` already
/// archived.
fn world() -> State {
    let mut events = thing("thing:alpha");
    events.push(created("r1", claim("f1", "thing:alpha", "first", 1)));
    events.push(write("r1", "thing:alpha", "colour", 1, "red"));
    events.push(created("r2", claim("f2", "thing:alpha", "second", 1)));
    events.push(archived("r2", "f2", "thing:alpha"));
    events.push(created(
        "r3",
        ClaimBody {
            provenance: Provenance::Inference,
            standing: Standing::Open,
            ..claim("f3", "thing:alpha", "third", 1)
        },
    ));
    events.push(write("r3", "thing:alpha", "size", 1, "small"));
    let mut state = replay(&events);
    super::super::tests::declare_shipped_kinds(&mut state);
    state
}

fn request(address: &str, patch: FactPatch) -> PatchRequest {
    PatchRequest {
        address: address.to_string(),
        patch,
        door: Door {
            actor: Actor::Operator,
            owned_keys: BTreeSet::new(),
            owner_revoked: false,
            measures: Default::default(),
            runs: BTreeMap::new(),
            run: None,
            aged_before: None,
            creating: false,
        },
        retraction: false,
    }
}

/// **An edit may not leave a machine read without its source.** A move to
/// observation is refused with no source and admitted with one, and the source
/// of a claim that stays an observation cannot be taken off. A claim that stops
/// being one may drop it.
#[test]
fn an_edit_may_not_leave_a_machine_read_without_its_source() {
    use super::super::tests::{apply, declare_shipped_kinds};

    let mut state = world();
    for event in [
        created(
            "r4",
            ClaimBody {
                provenance: Provenance::Observation,
                ..claim("f4", "thing:alpha", "fourth", 1)
            },
        ),
        write("r4", "thing:alpha", "read_from", 1, "the ledger"),
    ] {
        apply(&mut state, &event);
    }
    declare_shipped_kinds(&mut state);
    let edit = |address: &str, patch: FactPatch| {
        prepare_patch(&state, &[], &request(address, patch)).map(|_| ())
    };
    let to = |provenance| FactPatch {
        provenance: Some(provenance),
        ..Default::default()
    };
    let source = BTreeMap::from([("read_from".to_string(), "the ledger".to_string())]);
    let clear = vec!["read_from".to_string()];

    assert!(matches!(
        edit("thing:alpha#f3", to(Provenance::Observation)),
        Err(Refusal::Invalid(MemoryError::UnsourcedObservation))
    ));
    edit(
        "thing:alpha#f3",
        FactPatch {
            fields: source,
            ..to(Provenance::Observation)
        },
    )
    .expect("a move that names its source lands");
    assert!(matches!(
        edit(
            "thing:alpha#f4",
            FactPatch {
                clear_fields: clear.clone(),
                ..Default::default()
            }
        ),
        Err(Refusal::Invalid(MemoryError::UnsourcedObservation))
    ));
    edit(
        "thing:alpha#f4",
        FactPatch {
            clear_fields: clear,
            ..to(Provenance::Inference)
        },
    )
    .expect("a claim that is no machine read may drop its source");
}

/// **An own field named like a ceiling stays on its claim**, so the thing's fold
/// does not change; the bot the ceiling binds is still refused the key by name.
#[test]
fn an_own_field_named_like_a_ceiling_leaves_the_fold_unchanged() {
    use super::super::tests::{apply, declare_shipped_kinds, record};

    let events = vec![
        ClaimEvent::ObjectCreated {
            object: object("bot:alpha"),
            body: body("bot", "Alpha"),
        },
        ClaimEvent::AddressBound {
            object: object("bot:alpha"),
            address: "bot:alpha".to_string(),
        },
        created(
            "r1",
            ClaimBody {
                provenance: Provenance::Inference,
                standing: Standing::Open,
                ..claim("f1", "bot:alpha", "a claim about alpha", 1)
            },
        ),
    ];
    let mut state = replay(&events);
    declare_shipped_kinds(&mut state);
    let before = state.fields(&object("bot:alpha"), &[]);
    let mut asked = request(
        "bot:alpha#f1",
        FactPatch {
            fields: [("thought_capacity".to_string(), "5".to_string())].into(),
            ..FactPatch::default()
        },
    );
    // The bot itself may not name its own ceiling, even where the key would stay
    // on the claim.
    asked.door.actor = Actor::Bot(EntityId("bot:alpha".to_string()));
    let refused = prepare_patch(&state, &[], &asked);
    assert!(
        matches!(&refused, Err(Refusal::Unlicensed(MemoryError::KeyNotYours { key, .. })) if key == "thought_capacity"),
        "{refused:?}"
    );
    asked.door.actor = Actor::Operator;
    let changes =
        prepare_patch(&state, &[], &asked).expect("an own field does not change the ceiling");
    for event in &changes {
        apply(&mut state, event);
    }
    assert_eq!(
        state.fact(&record("r1")).unwrap().fields["thought_capacity"],
        "5"
    );
    assert_eq!(state.fields(&object("bot:alpha"), &[]), before);
}

/// A case: its name, the request, and what the refusal must be.
type Row = (&'static str, PatchRequest, fn(&Refusal) -> bool);

fn reworded(content: &str) -> FactPatch {
    FactPatch {
        content: Some(content.to_string()),
        provenance: Some(Provenance::Inference),
        ..FactPatch::default()
    }
}

/// **A request with two faults is told the first one the order names.** Each row
/// breaks the rule in its first column and the rule in its second, and the answer
/// is the first.
#[test]
fn an_edit_with_two_faults_is_told_the_first_in_the_order() {
    let state = world();
    let nowhere = EntityId("thing:sigma".to_string());
    let edge_to_nowhere = Edge {
        shape: EdgeShape::About,
        object: nowhere,
    };
    //   (name, request, the refusal that must come back)
    let rows: Vec<Row> = vec![
        (
            "an edge to nothing, on an address that names nothing: the edge",
            request(
                "thing:omega#f1",
                FactPatch {
                    edge: Some(edge_to_nowhere.clone()),
                    ..reworded("x")
                },
            ),
            |refusal| matches!(refusal, Refusal::UnknownEdgeObject(..)),
        ),
        (
            "an archived claim, on a stale revision: the archive",
            request(
                "thing:alpha#f2",
                FactPatch {
                    expected_revision: Some(9),
                    ..reworded("x")
                },
            ),
            |refusal| {
                matches!(
                    refusal,
                    Refusal::Invalid(MemoryError::NotRetractable { .. })
                )
            },
        ),
        (
            "a stale revision, on words sent with no provenance: the revision",
            request(
                "thing:alpha#f1",
                FactPatch {
                    expected_revision: Some(9),
                    content: Some("x".to_string()),
                    ..FactPatch::default()
                },
            ),
            |refusal| matches!(refusal, Refusal::Invalid(MemoryError::StaleRevision { .. })),
        ),
        (
            "testimony rewritten by another run, on words with no provenance: testimony",
            request(
                "thing:alpha#f1",
                FactPatch {
                    content: Some("x".to_string()),
                    session: Some("other".to_string()),
                    ..FactPatch::default()
                },
            ),
            |refusal| {
                matches!(
                    refusal,
                    Refusal::Invalid(MemoryError::TestimonyRewritten { .. })
                )
            },
        ),
    ];
    for (name, sent, expected) in rows {
        let answered = prepare_patch(&state, &[], &sent);
        match answered {
            Err(refusal) => assert!(expected(&refusal), "{name}: {refusal:?}"),
            Ok(events) => panic!("{name}: admitted {events:?}"),
        }
    }
}

/// **An address that names nothing is told apart**: a handle nothing holds is
/// not a claim nothing holds.
#[test]
fn an_address_is_refused_as_a_missing_handle_or_a_missing_claim() {
    let state = world();
    assert!(matches!(
        prepare_patch(&state, &[], &request("thing:omega#f1", reworded("x"))),
        Err(Refusal::UnknownSourceHome(_))
    ));
    assert!(matches!(
        prepare_patch(&state, &[], &request("thing:alpha#f9", reworded("x"))),
        Err(Refusal::UnknownSourceClaim(_))
    ));
}

/// **A declared type takes no key away.** A thing holds every key a caller's type
/// names, and an edit clears one of them.
/// Sabotage: a thing whose kind names no keys is governed by the declared types.
#[test]
fn an_edit_may_clear_a_key_that_a_declared_type_names() {
    use super::super::tests::{apply, declare_shipped_kinds};

    let mut state = replay(&thing("thing:alpha"));
    for event in [
        created(
            "r1",
            ClaimBody {
                provenance: Provenance::Inference,
                standing: Standing::Open,
                ..claim("f1", "thing:alpha", "the annual service", 1)
            },
        ),
        write("r1", "thing:alpha", "cost", 1, "40"),
        write("r1", "thing:alpha", "done_on", 1, "2026-04-18"),
    ] {
        apply(&mut state, &event);
    }
    declare_shipped_kinds(&mut state);
    let vocabulary = DeclaredType::new(
        "vocabulary",
        vec![
            Field::required("cost", ValueType::Number),
            Field::required("done_on", ValueType::Date),
        ],
    );
    apply(
        &mut state,
        &ClaimEvent::TypeDeclared {
            kind: object("vocabulary"),
            declaration: vocabulary.clone(),
        },
    );

    let cleared = FactPatch {
        clear_fields: vec!["cost".to_string()],
        ..Default::default()
    };
    let declared = [vocabulary];
    let held = state.fields(&object("thing:alpha"), &declared);
    assert_eq!(held.get("cost").map(String::as_str), Some("40"));
    let events = prepare_patch(&state, &declared, &request("thing:alpha#f1", cleared))
        .expect("a declared type is a vocabulary to ask with, so the key goes");
    for event in &events {
        apply(&mut state, event);
    }
    let held = state.fields(&object("thing:alpha"), &declared);
    assert_eq!(held.get("cost"), None, "{held:?}");
    assert_eq!(held.get("done_on").map(String::as_str), Some("2026-04-18"));
}

/// **An edit of words appends one revision and no write of a key**, and an edit of a
/// key appends the write at the next place of the key's stream.
#[test]
fn an_admitted_edit_is_one_revision_and_the_writes_of_the_keys_it_names() {
    let state = world();
    let sent = request(
        "thing:alpha#f3",
        FactPatch {
            fields: [("size".to_string(), "large".to_string())].into(),
            sets: ["size".to_string()].into(),
            ..reworded("second thoughts")
        },
    );
    let events = prepare_patch(&state, &[], &sent).expect("an own claim is edited by the operator");
    assert!(matches!(
        &events[0],
        ClaimEvent::RecordRevised { claim, .. } if claim.content == "second thoughts"
    ));
    assert!(matches!(
        &events[1],
        ClaimEvent::FieldWritten { ordinal: 2, .. }
    ));
    assert_eq!(events.len(), 2);
    let words_only = prepare_patch(&state, &[], &request("thing:alpha#f3", reworded("again")))
        .expect("words alone are admitted");
    assert_eq!(words_only.len(), 1);
}

/// A bot `alpha` with room for two thoughts: `kept` of them held, and a plain
/// claim `f9` that is no thought.
fn room_with_a_plain_claim(kept: usize) -> State {
    let mut state = super::tests::roomy(
        kept,
        Actor::Operator,
        "2026-04-01T10:00:00Z".parse().unwrap(),
    );
    for payload in [
        created("p1", claim("f9", "bot:alpha", "a plain claim", 1)),
        write("p1", "bot:alpha", "note", 1, "y"),
    ] {
        state.apply(&super::super::tests::under(
            Some(Actor::Operator),
            None,
            payload,
        ));
    }
    state
}

/// The edit and the thought written beside it, decided as the one act the caller
/// asked for: the edit first, then the thought over the State the edit leaves.
fn the_act(state: &State, edit: FactPatch, address: &str) -> Result<Vec<ClaimEvent>, Refusal> {
    let at: jiff::Timestamp = "2026-04-02T10:00:00Z".parse().unwrap();
    let edited = prepare_patch(state, &[], &request(address, edit))?;
    let mut thought = super::tests::request("bot:alpha");
    thought.edge = Some((EdgeShape::Connection, "bot:alpha".into()));
    super::prepare_after_edit(state, &[], &edited, &Actor::Operator, None, at, &thought)
}

/// **A thought archived by the edit frees its seat for the thought beside it.**
/// The room is full before the act; read before the edit, it still counts the
/// archived thought and refuses the replacement.
#[test]
fn a_thought_archived_by_the_edit_frees_its_seat_for_the_claim_beside_it() {
    let state = room_with_a_plain_claim(2);
    let archive = FactPatch {
        status: Some(crate::memory::FactStatus::Archived),
        ..FactPatch::default()
    };
    let landed = the_act(&state, archive, "bot:alpha#f2");
    assert!(
        landed.is_ok(),
        "the seat is free once the edit lands: {landed:?}"
    );
}

/// **A claim the edit makes a thought takes a seat the claim beside it finds
/// held.** One seat is free before the act; the edit takes it.
#[test]
fn a_thought_the_edit_makes_takes_a_seat_the_claim_beside_it_finds_held() {
    let state = room_with_a_plain_claim(1);
    let make_a_thought = FactPatch {
        edge: Some(Edge {
            shape: EdgeShape::Connection,
            object: EntityId("bot:alpha".to_string()),
        }),
        ..FactPatch::default()
    };
    let landed = the_act(&state, make_a_thought, "bot:alpha#f9");
    assert!(
        matches!(landed, Err(Refusal::RoomFull { .. })),
        "the room is full once the edit lands: {landed:?}"
    );
}

/// **An edit or a retraction that moves a bot's own ceiling is refused for that
/// bot and lands for another**, whichever way it moves the fold: a key padded
/// with a space, a cleared key, an archive or a retraction of the claim that
/// holds it, and the other ceilings a bot would grant itself.
#[test]
fn an_edit_that_moves_a_bots_own_ceiling_is_refused_for_that_bot_alone() {
    // Both claims are inferences, so an edit meets the ceiling and not the rule
    // for testimony.
    let inferred = |address: &str| ClaimBody {
        provenance: Provenance::Inference,
        standing: Standing::Open,
        ..claim(address, "bot:alpha", "a claim about alpha", 1)
    };
    let mut state = replay(&[
        ClaimEvent::ObjectCreated {
            object: object("bot:alpha"),
            body: body("bot", "Alpha"),
        },
        ClaimEvent::AddressBound {
            object: object("bot:alpha"),
            address: "bot:alpha".to_string(),
        },
        created("r1", inferred("f1")),
        write("r1", "bot:alpha", "thought_capacity", 1, "2"),
        created("r2", inferred("f2")),
        write("r2", "bot:alpha", "thought_body_cap", 1, "60"),
        created("p1", inferred("f9")),
    ]);
    super::super::tests::declare_shipped_kinds(&mut state);
    let set = |key: &str| FactPatch {
        fields: [(key.to_string(), "5".to_string())].into(),
        sets: [key.to_string()].into(),
        ..FactPatch::default()
    };
    let uncapped = FactPatch {
        clear_fields: vec!["thought_body_cap".into()],
        ..FactPatch::default()
    };
    let archived = FactPatch {
        status: Some(crate::memory::FactStatus::Archived),
        ..FactPatch::default()
    };
    // `f9` holds no key; `f1` holds the bot's capacity and `f2` its body cap.
    for (address, patch, retraction, moved) in [
        (
            "bot:alpha#f9",
            set(" thought_capacity"),
            false,
            "thought_capacity",
        ),
        ("bot:alpha#f9", set("claims_role"), false, "claims_role"),
        ("bot:alpha#f1", archived.clone(), false, "thought_capacity"),
        ("bot:alpha#f1", archived, true, "thought_capacity"),
        ("bot:alpha#f2", uncapped, false, "thought_body_cap"),
    ] {
        let mut asked = request(address, patch);
        asked.retraction = retraction;
        asked.door.actor = Actor::Bot(EntityId("bot:alpha".into()));
        let refused = prepare_patch(&state, &[], &asked);
        assert!(
            matches!(&refused, Err(Refusal::Unlicensed(MemoryError::KeyNotYours { key, .. }))
                if key == moved),
            "{moved} {retraction}: {refused:?}"
        );
        asked.door.actor = Actor::Bot(EntityId("bot:beta".into()));
        let admitted = prepare_patch(&state, &[], &asked);
        assert!(admitted.is_ok(), "{moved} {retraction}: {admitted:?}");
    }
}

/// **On another session's testimony a ceiling key answers first**: the bot the
/// ceiling binds is told the key is not its to write, a bot the key admits meets
/// the testimony refusal, and a value key meets it for anybody.
#[test]
fn a_ceiling_key_on_testimony_is_refused_for_the_key_before_the_words() {
    let mut state = replay(&[
        ClaimEvent::ObjectCreated {
            object: object("bot:alpha"),
            body: body("bot", "Alpha"),
        },
        ClaimEvent::AddressBound {
            object: object("bot:alpha"),
            address: "bot:alpha".to_string(),
        },
        created("r1", claim("f1", "bot:alpha", "keeps a mug", 1)),
    ]);
    super::super::tests::declare_shipped_kinds(&mut state);
    for (key, bot, ceiling) in [
        ("rule_seats", "bot:alpha", true),
        ("rule_seats", "bot:beta", false),
        ("mug", "bot:alpha", false),
    ] {
        let mut asked = request(
            "bot:alpha#f1",
            FactPatch {
                fields: [(key.to_string(), "9".to_string())].into(),
                ..FactPatch::default()
            },
        );
        asked.door.actor = Actor::Bot(EntityId(bot.into()));
        let refused = prepare_patch(&state, &[], &asked);
        let told = match &refused {
            Err(Refusal::Invalid(MemoryError::KeyNotYours { key: named, .. })) => {
                ceiling && named == key
            }
            Err(Refusal::Invalid(MemoryError::TestimonyRewritten { .. })) => !ceiling,
            _ => false,
        };
        assert!(told, "{key} by {bot}: {refused:?}");
    }
}

/// **An edit that draws a connection edge makes a thought, and a full room
/// refuses it**; a room with a seat free takes it.
#[test]
fn an_edit_that_makes_a_thought_is_refused_by_a_full_room() {
    for (kept, full) in [(2, true), (1, false)] {
        let state = room_with_a_plain_claim(kept);
        let draw = FactPatch {
            edge: Some(Edge {
                shape: EdgeShape::Connection,
                object: EntityId("bot:alpha".to_string()),
            }),
            ..FactPatch::default()
        };
        let answer = prepare_patch(&state, &[], &request("bot:alpha#f9", draw));
        assert_eq!(
            matches!(answer, Err(Refusal::RoomFull { .. })),
            full,
            "{kept}: {answer:?}"
        );
        assert_eq!(answer.is_ok(), !full, "{kept}: {answer:?}");
    }
}

/// **An edit counts a room as a capture does.** It is weighed when it makes a
/// claim a thought or brings a quiet thought back, never when it keeps a thought
/// already counted, and thoughts gone quiet are outside the count. The refusal
/// serves the room by the thing's handle.
#[test]
fn an_edit_into_a_room_is_weighed_when_a_thought_joins_or_comes_back() {
    let cutoff: jiff::Timestamp = "2026-04-02T00:00:00Z".parse().unwrap();
    // `quiet` thoughts last written before the cutoff, `fresh` ones after it, and
    // the plain claim `f9`. The thoughts take `f2` on, the quiet ones first.
    let room = |capacity: &str, quiet: usize, fresh: usize| {
        let inferred = |address: &str| ClaimBody {
            provenance: Provenance::Inference,
            standing: Standing::Open,
            ..claim(address, "o-alpha", "a claim", 1)
        };
        let mut state = replay(&[
            ClaimEvent::ObjectCreated {
                object: object("o-alpha"),
                body: body("bot", "Alpha"),
            },
            ClaimEvent::AddressBound {
                object: object("o-alpha"),
                address: "bot:alpha".to_string(),
            },
            created("r1", inferred("f1")),
            write("r1", "o-alpha", "thought_capacity", 1, capacity),
            created("p1", inferred("f9")),
        ]);
        super::super::tests::declare_shipped_kinds(&mut state);
        for n in 0..quiet + fresh {
            let thought = ClaimBody {
                edge: Some((EdgeShape::Connection.to_string(), object("o-alpha"))),
                ..inferred(&format!("f{}", n + 2))
            };
            let mut event = super::super::tests::under(
                Some(Actor::Operator),
                None,
                created(&format!("t{n}"), thought),
            );
            let at = if n < quiet { "01" } else { "03" };
            event.written_at = Some(format!("2026-04-{at}T10:00:00Z").parse().unwrap());
            state.apply(&event);
        }
        state
    };
    let draw = || FactPatch {
        edge: Some(Edge {
            shape: EdgeShape::Connection,
            object: EntityId("bot:alpha".to_string()),
        }),
        ..FactPatch::default()
    };
    let keep = || FactPatch {
        session: Some("keeper".to_string()),
        ..FactPatch::default()
    };
    let confirm = || FactPatch {
        provenance: Some(Provenance::Testimony),
        confirmed_by_user: true,
        ..FactPatch::default()
    };
    let aged = |address: &str, patch: FactPatch, aged_before| {
        let mut asked = request(address, patch);
        asked.door.aged_before = aged_before;
        asked.patch.aged_before = aged_before;
        asked
    };
    let since = Some(cutoff);
    // Each row: the room, the edit, the cutoff, and `(live, capacity, aged_out)`
    // when the edit is refused.
    for (held, address, patch, before, full) in [
        (("1", 1, 0), "bot:alpha#f9", draw(), None, Some((1, 1, 0))),
        (("1", 1, 0), "bot:alpha#f9", draw(), since, None),
        (("1", 1, 1), "bot:alpha#f9", draw(), since, Some((1, 1, 1))),
        (("2", 1, 2), "bot:alpha#f2", keep(), since, Some((2, 2, 0))),
        (("2", 1, 2), "bot:alpha#f3", keep(), since, None),
        (("2", 1, 1), "bot:alpha#f2", keep(), since, None),
        (("1", 0, 2), "bot:alpha#f3", confirm(), None, None),
        (("1", 0, 2), "bot:alpha#f9", draw(), None, Some((2, 1, 0))),
    ] {
        let state = room(held.0, held.1, held.2);
        let answer = prepare_patch(&state, &[], &aged(address, patch, before));
        let Some(full) = full else {
            // Only the claim the edit names is written: ageing archives nothing.
            let events = answer.unwrap_or_else(|refused| panic!("{held:?}: {refused:?}"));
            assert!(
                events.iter().all(|event| !matches!(event,
                    ClaimEvent::RecordRevised { claim, .. }
                        if claim.status == crate::memory::FactStatus::Archived)),
                "{held:?}: {events:?}"
            );
            continue;
        };
        let refused = answer.expect_err("a full room");
        let MemoryError::RoomFull {
            live,
            capacity,
            aged_out,
            room,
            ..
        } = refused.error(&state)
        else {
            panic!("{held:?}: expected a full room");
        };
        assert_eq!((live, capacity, aged_out), full, "{held:?}");
        assert_eq!(room.len(), live, "{held:?}");
        assert!(
            room.iter()
                .all(|f| f.address().home.as_str() == "bot:alpha"),
            "{held:?}: {room:?}"
        );
    }
}

/// **An edit that draws an edge at a name nothing holds is blocked**, naming it,
/// and the same edit at a thing that exists is admitted.
#[test]
fn an_edit_whose_edge_object_nobody_holds_is_blocked_and_names_it() {
    let state = world();
    let drawn = |object: &str| {
        let edge = Edge {
            shape: EdgeShape::About,
            object: EntityId(object.to_string()),
        };
        let patch = FactPatch {
            edge: Some(edge),
            ..FactPatch::default()
        };
        prepare_patch(&state, &[], &request("thing:alpha#f3", patch))
    };
    let refused = drawn("thing:sigma").expect_err("nothing holds the name");
    assert_eq!(
        refused.error(&state),
        MemoryError::Blocked {
            attempted: EntityId("thing:sigma".to_string()),
            candidates: Vec::new(),
        }
    );
    let admitted = drawn("thing:alpha");
    assert!(admitted.is_ok(), "{admitted:?}");
}

/// **A claim of a role by edit is judged against the lease the role holds.** A
/// rival is refused naming the holder while the lease is fresh and takes it once
/// it has lapsed; after that the former holder's own release and renewal are
/// refused, naming the new one.
#[test]
fn a_role_claimed_by_edit_is_judged_against_the_lease_it_holds() {
    let inferred = ClaimBody {
        provenance: Provenance::Inference,
        standing: Standing::Open,
        ..claim("f1", "role:alpha", "a claim of the role", 1)
    };
    let mut state = replay(&[
        ClaimEvent::ObjectCreated {
            object: object("role:alpha"),
            body: body("role", "alpha"),
        },
        ClaimEvent::AddressBound {
            object: object("role:alpha"),
            address: "role:alpha".to_string(),
        },
        created("r1", inferred),
        write("r1", "role:alpha", "holder", 1, "sa01"),
        write("r1", "role:alpha", "claimed_at", 1, "2026-04-03T10:00:00Z"),
    ]);
    super::super::tests::declare_shipped_kinds(&mut state);
    let claiming = |holder: &str, at: &str| {
        let fields: BTreeMap<String, String> = BTreeMap::from([
            ("holder".to_string(), holder.to_string()),
            ("claimed_at".to_string(), at.to_string()),
        ]);
        let patch = FactPatch {
            derived: fields.keys().cloned().collect(),
            fields,
            ..FactPatch::default()
        };
        // The engine writes a lease; the same edit by a caller is refused for the
        // key itself.
        let mut asked = request("role:alpha#f1", patch);
        asked.door.actor = Actor::System("jojobot".into());
        asked
    };
    let taken = |state: &State, holder: &str, at: &str, by: &str| {
        let answer = prepare_patch(state, &[], &claiming(holder, at));
        assert!(
            matches!(&answer, Err(Refusal::Invalid(MemoryError::RoleTaken { role, holder, .. }))
                if role == "alpha" && holder == by),
            "{holder} at {at}: {answer:?}"
        );
    };
    taken(&state, "sb01", "2026-04-03T10:10:00Z", "sa01");
    let events = prepare_patch(&state, &[], &claiming("sb01", "2026-04-03T12:00:00Z"))
        .expect("a lapsed lease is taken");
    for event in &events {
        super::super::tests::apply(&mut state, event);
    }
    // The former holder's release writes the epoch and its renewal a later moment.
    taken(&state, "sa01", "1970-01-01T00:00:00Z", "sb01");
    taken(&state, "sa01", "2026-04-03T12:00:01Z", "sb01");
    assert_eq!(state.fields(&object("role:alpha"), &[])["holder"], "sb01");
}

/// **The account of a retraction names the claim it takes back**, under a key only
/// jojobot writes, and says why when the caller did. A claim already taken back
/// and one that names nothing are refused before any account exists.
#[test]
fn the_account_of_a_retraction_names_the_claim_it_takes_back() {
    let state = world();
    let day = jiff::civil::date(2026, 11, 18);
    let account = super::retraction_account(&state, "thing:alpha#f1", Some("written wrong"), day)
        .expect("a live claim can be taken back");
    assert_eq!(account.subject, EntityId("thing:alpha".to_string()));
    assert_eq!(account.content, "written wrong");
    assert_eq!(
        account
            .fields
            .get(crate::memory::RETRACTS)
            .map(String::as_str),
        Some("thing:alpha#f1")
    );
    let unsaid = super::retraction_account(&state, "thing:alpha#f1", None, day).unwrap();
    assert_eq!(unsaid.content, "retracted; no reason was given");
    assert!(matches!(
        super::retraction_account(&state, "thing:alpha#f2", None, day),
        Err(Refusal::Invalid(MemoryError::AlreadyRetracted { .. }))
    ));
    assert!(matches!(
        super::retraction_account(&state, "thing:alpha#f99", None, day),
        Err(Refusal::UnknownSourceClaim(_))
    ));
    assert!(matches!(
        super::retraction_account(&state, "thing:omega#f1", None, day),
        Err(Refusal::UnknownSourceHome(_))
    ));
}

fn bookkeeping_world(kind: &str) -> State {
    use crate::session::role_write::RoleWrite;
    let now = "2026-04-01T00:00:00Z".parse().expect("a moment");
    let fields = match kind {
        "role" => {
            RoleWrite::Claim {
                claimant: "alpha",
                now,
                agent: Some("alpha-agent"),
                runs_agent: None,
            }
            .patch("alpha")
            .fields
        }
        "voucher" => crate::voucher::Voucher {
            right: "boot-as".into(),
            target: "bot:marge".into(),
            holder: "alpha".into(),
            issuer: "beta".into(),
            parent: None,
            state: crate::voucher::VoucherState::Held,
        }
        .fields(),
        "challenge" => crate::challenge::Challenge {
            bot: EntityId("bot:marge".into()),
            code_hash: "0".repeat(64),
            state: crate::challenge::ChallengeState::Issued,
            issued_at: now,
            wrong_tries: 0,
        }
        .fields(),
        _ => unreachable!(),
    };
    let mut events = vec![
        ClaimEvent::ObjectCreated {
            object: object("bookkeeping-bot"),
            body: body("bot", "Marge"),
        },
        ClaimEvent::AddressBound {
            object: object("bookkeeping-bot"),
            address: "bot:marge".into(),
        },
        ClaimEvent::ObjectCreated {
            object: object("bookkeeping-home"),
            body: ObjectBody {
                parent: (kind == "role").then(|| object("bookkeeping-bot")),
                ..body(kind, "Alpha")
            },
        },
        ClaimEvent::AddressBound {
            object: object("bookkeeping-home"),
            address: format!("{kind}:alpha"),
        },
        created(
            "r1",
            ClaimBody {
                provenance: Provenance::Inference,
                standing: Standing::Open,
                ..claim("f1", "bookkeeping-home", "engine record", 1)
            },
        ),
    ];
    for (key, value) in fields {
        events.push(write("r1", "bookkeeping-home", &key, 1, &value));
    }
    replay(&events)
}

fn bookkeeping_grant_guard(kind: &str) {
    let state = bookkeeping_world(kind);
    let home = format!("{kind}:alpha");
    let mut sent = request(
        &format!("{home}#f1"),
        FactPatch {
            fields: [("state".into(), "void".into())].into(),
            sets: ["state".into()].into(),
            ..FactPatch::default()
        },
    );
    let refused = if kind == "voucher" {
        MemoryError::VoucherIssued { subject: home }
    } else {
        MemoryError::ChallengeIssued { subject: home }
    };
    assert_eq!(
        prepare_patch(&state, &[], &sent),
        Err(Refusal::Invalid(refused))
    );
    sent.door.actor = Actor::System("jojobot".into());
    assert!(prepare_patch(&state, &[], &sent).is_ok());
}

#[test]
fn bookkeeping_patch_keeps_vouchers_engine_only() {
    bookkeeping_grant_guard("voucher");
}

#[test]
fn bookkeeping_patch_keeps_challenges_engine_only() {
    bookkeeping_grant_guard("challenge");
}

fn bookkeeping_role_guard(patch: FactPatch, key: &str) {
    let state = bookkeeping_world("role");
    assert_eq!(
        prepare_patch(&state, &[], &request("role:alpha#f1", patch)),
        Err(Refusal::Invalid(MemoryError::RoleFieldGuarded {
            role: "alpha".into(),
            key: key.into()
        }))
    );
}

#[test]
fn bookkeeping_patch_guards_a_role_setting() {
    bookkeeping_role_guard(
        FactPatch {
            fields: [("holder".into(), "beta".into())].into(),
            sets: ["holder".into()].into(),
            ..FactPatch::default()
        },
        "holder",
    );
}

#[test]
fn bookkeeping_patch_guards_a_role_clear() {
    bookkeeping_role_guard(
        FactPatch {
            clear_fields: vec!["claimed_at".into()],
            ..FactPatch::default()
        },
        "claimed_at",
    );
}

#[test]
fn bookkeeping_patch_guards_a_role_archive() {
    bookkeeping_role_guard(
        FactPatch {
            status: Some(crate::memory::FactStatus::Archived),
            ..FactPatch::default()
        },
        "claimed_at",
    );
}

/// **A role's own record cannot be archived through the handle its role object
/// wore before a rename.** The guard judges the object the address resolves to,
/// not the spelling sent. Paired with the same archive through the current
/// handle, which is refused the same way, and with a record that is not the
/// role's own, which lands through the former handle.
#[test]
fn bookkeeping_patch_guards_a_role_archive_through_a_former_handle() {
    use super::super::tests::{apply, day};

    let mut state = bookkeeping_world("role");
    for event in [
        ClaimEvent::AddressRetired {
            object: object("bookkeeping-home"),
            address: "role:alpha".into(),
            day: day(4),
        },
        ClaimEvent::AddressBound {
            object: object("bookkeeping-home"),
            address: "role:delta".into(),
        },
        created(
            "r2",
            ClaimBody {
                provenance: Provenance::Inference,
                standing: Standing::Open,
                ..claim("f2", "bookkeeping-home", "an ordinary claim", 1)
            },
        ),
    ] {
        apply(&mut state, &event);
    }
    let archive = FactPatch {
        status: Some(crate::memory::FactStatus::Archived),
        ..FactPatch::default()
    };
    for address in ["role:alpha#f1", "role:delta#f1"] {
        assert_eq!(
            prepare_patch(&state, &[], &request(address, archive.clone())),
            Err(Refusal::Invalid(MemoryError::RoleFieldGuarded {
                role: "delta".into(),
                key: "claimed_at".into()
            })),
            "{address}"
        );
    }
    assert!(prepare_patch(&state, &[], &request("role:alpha#f2", archive)).is_ok());
}

#[test]
fn bookkeeping_patch_keeps_engine_and_ordinary_record_edits() {
    let state = bookkeeping_world("role");
    let mut engine = request(
        "role:alpha#f1",
        crate::session::role_write::RoleWrite::Release { claimant: "alpha" }.patch("alpha"),
    );
    engine.door.actor = Actor::System("jojobot".into());
    assert!(prepare_patch(&state, &[], &engine).is_ok());
    assert!(
        prepare_patch(
            &state,
            &[],
            &request(
                "role:alpha#f1",
                FactPatch {
                    fields: [("agent".into(), "beta-agent".into())].into(),
                    sets: ["agent".into()].into(),
                    ..FactPatch::default()
                },
            ),
        )
        .is_ok()
    );
    assert!(
        prepare_patch(
            &world(),
            &[],
            &request(
                "thing:alpha#f3",
                FactPatch {
                    fields: [("holder".into(), "beta".into())].into(),
                    ..FactPatch::default()
                }
            )
        )
        .is_ok()
    );
}

/// **An edit of a claim of a thing in a merge loop is refused, and an edit outside the
/// loop lands.** The damage is a person's to repair, as a capture to the thing is told
/// (rule 130: a refusal that lives in one verb only is a hole).
#[test]
fn an_edit_of_a_claim_of_a_thing_in_a_merge_loop_is_refused() {
    let mut state = world();
    for event in thing("thing:beta") {
        super::super::tests::apply(&mut state, &event);
    }
    let merge = |folded: &str, survivor: &str| ClaimEvent::ObjectsMerged {
        folded: object(folded),
        survivor: object(survivor),
        records: Vec::new(),
        writes: Vec::new(),
    };
    super::super::tests::apply(&mut state, &merge("thing:alpha", "thing:beta"));
    super::super::tests::apply(&mut state, &merge("thing:beta", "thing:alpha"));
    let edit = || FactPatch {
        content: Some("edited".into()),
        ..FactPatch::default()
    };
    let refused = prepare_patch(&state, &[], &request("thing:alpha#f3", edit()));
    assert!(
        matches!(
            &refused,
            Err(Refusal::Invalid(MemoryError::StoredDamage { .. }))
        ),
        "an edit of a claim in the loop: {refused:?}"
    );
    let outside = prepare_patch(&world(), &[], &request("thing:alpha#f3", edit()));
    assert!(
        outside.is_ok(),
        "the same edit without the loop lands: {outside:?}"
    );
}

/// **An edit of a claim a merge moved, addressed where the survivor serves it,
/// revises the claim's own record.** The record stays the one it was made as, so the
/// write lands in that claim's history and no second claim stands at the served
/// address.
#[test]
fn an_edit_of_a_moved_claim_at_the_survivors_address_revises_its_own_record() {
    let mut state = world();
    for event in thing("thing:beta") {
        super::super::tests::apply(&mut state, &event);
    }
    super::super::tests::apply(
        &mut state,
        &ClaimEvent::ObjectsMerged {
            folded: object("thing:alpha"),
            survivor: object("thing:beta"),
            records: vec![super::super::MovedRecord {
                record: super::super::tests::record("r3"),
                label: "f1".into(),
            }],
            writes: Vec::new(),
        },
    );
    let edited = prepare_patch(
        &state,
        &[],
        &request(
            "thing:beta#f1",
            FactPatch {
                content: Some("edited after the merge".into()),
                ..FactPatch::default()
            },
        ),
    )
    .expect("the moved claim is edited where the survivor serves it");
    let revised: Vec<_> = edited
        .iter()
        .filter_map(|event| match event {
            ClaimEvent::RecordRevised { record, claim } => {
                Some((record.clone(), claim.label.clone()))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        revised,
        vec![(super::super::tests::record("r3"), "f1".to_string())],
        "the edit revises the record the claim was made as, under the id the survivor serves"
    );
}

/// A promise whose day an inference claim holds, and a thing whose price an inference
/// claim holds. Both claims are the caller's own to edit.
fn a_promise_and_a_priced_thing() -> State {
    let own = |home: &str| ClaimBody {
        provenance: Provenance::Inference,
        standing: Standing::Open,
        ..claim("f1", home, "held", 1)
    };
    let mut events = thing("thing:alpha");
    events.push(ClaimEvent::ObjectCreated {
        object: object("promise:alpha"),
        body: body("promise", "promise:alpha"),
    });
    events.push(ClaimEvent::AddressBound {
        object: object("promise:alpha"),
        address: "promise:alpha".to_string(),
    });
    events.push(created("r1", own("promise:alpha")));
    events.push(write("r1", "promise:alpha", "promised_by", 1, "2026-07-01"));
    events.push(created("r2", own("thing:alpha")));
    events.push(write("r2", "thing:alpha", "cost", 1, "40"));
    replay(&events)
}

/// **An edit that clears a key the thing's kind requires is refused, and an edit that
/// clears a key nothing requires goes through.** A floor is what a kind asks for, and
/// the pair is the point: a build that refused both would make a half-described thing
/// unrepairable. The refusal names the kind and the key.
#[test]
fn an_edit_that_clears_a_key_its_kind_requires_is_refused_and_one_that_clears_a_free_key_is_not() {
    let state = a_promise_and_a_priced_thing();
    let clearing = |address: &str, key: &str| {
        request(
            address,
            FactPatch {
                clear_fields: vec![key.to_string()],
                ..FactPatch::default()
            },
        )
    };
    assert!(
        matches!(
            prepare_patch(&state, &[], &clearing("promise:alpha#f1", "promised_by")),
            Err(Refusal::BreaksKind(MemoryError::BreaksFit { name, keys }))
                if name == "promise" && keys == ["promised_by"]
        ),
        "the day a promise is owed on is what makes it one"
    );
    assert!(
        prepare_patch(&state, &[], &clearing("thing:alpha#f1", "cost")).is_ok(),
        "a thing nothing requires a price of has nothing to protect"
    );
    // A retraction sends the claim archived. It takes back what the claim gave and
    // writes nothing new, so the kind's floor does not judge it; the same archive
    // sent as an ordinary edit is judged.
    let archive = FactPatch {
        status: Some(crate::memory::FactStatus::Archived),
        ..FactPatch::default()
    };
    let mut retracting = request("promise:alpha#f1", archive.clone());
    retracting.retraction = true;
    assert!(
        prepare_patch(&state, &[], &retracting).is_ok(),
        "a retraction may take back the claim that gave the day a promise is owed on"
    );
    assert!(
        matches!(
            prepare_patch(&state, &[], &request("promise:alpha#f1", archive)),
            Err(Refusal::BreaksKind(MemoryError::BreaksFit { name, keys }))
                if name == "promise" && keys == ["promised_by"]
        ),
        "an archive that is no retraction is held to the floor"
    );
}

#[test]
fn an_unapplied_edit_is_refused_before_a_patch_can_be_prepared() {
    use crate::memory::text_edit::{TextEdit, TextField};
    let state = world();
    let patch = FactPatch {
        text_edit: Some(TextEdit {
            field: TextField::Details,
            find: "typo".into(),
            replace: "fix".into(),
        }),
        ..FactPatch::default()
    };
    let refused = prepare_patch(&state, &[], &request("thing:alpha#f3", patch));
    assert!(
        matches!(refused, Err(Refusal::Invalid(MemoryError::InvalidFact(ref reason)))
        if reason == "a find and replace of the details reached a store that does not apply it: it is applied by the layer that holds both spellings of a mention, so send the edit through that layer"),
        "{refused:?}"
    );
    let admitted = prepare_patch(&state, &[], &request("thing:alpha#f3", reworded("fixed")));
    assert!(admitted.is_ok(), "{admitted:?}");
}

#[test]
fn an_edit_reads_the_seats_after_another_write() {
    let mut events = vec![
        ClaimEvent::ObjectCreated {
            object: object("bot:alpha"),
            body: body("bot", "alpha"),
        },
        ClaimEvent::AddressBound {
            object: object("bot:alpha"),
            address: "bot:alpha".into(),
        },
        created(
            "r1",
            ClaimBody {
                provenance: Provenance::Inference,
                ..claim("f1", "bot:alpha", "first", 1)
            },
        ),
        created(
            "r2",
            ClaimBody {
                provenance: Provenance::Inference,
                ..claim("f2", "bot:alpha", "second", 2)
            },
        ),
        write("r1", "bot:alpha", "rule_seats", 1, "1"),
    ];
    let star = request(
        "bot:alpha#f2",
        FactPatch {
            fields: [("starred".into(), "true".into())].into(),
            ..FactPatch::default()
        },
    );
    let mut before = replay(&events);
    super::super::tests::declare_shipped_kinds(&mut before);
    let admitted = prepare_patch(&before, &[], &star);
    assert!(admitted.is_ok(), "{admitted:?}");
    events.push(write("r1", "bot:alpha", "starred", 2, "true"));
    let mut after = replay(&events);
    super::super::tests::declare_shipped_kinds(&mut after);
    assert!(matches!(
        prepare_patch(&after, &[], &star),
        Err(Refusal::SeatsFull { .. })
    ));
    let own = request(
        "bot:alpha#f1",
        FactPatch {
            content: Some("revised".into()),
            ..FactPatch::default()
        },
    );
    assert!(prepare_patch(&after, &[], &own).is_ok());
}

/// **An edit is held to the job's one size measure, asked of the claim before and
/// after.** The measure here reads a claim's size as its content's length, so the
/// case can tell which claim it was asked of: growth past the room is refused, and
/// an edit that does not grow a claim already over lands.
#[test]
fn an_edit_is_refused_when_its_measured_record_exceeds_the_answer() {
    use super::super::job::SizeOf;
    let state = world();
    let measure = |room: usize| {
        move |_: &State, claim: SizeOf<'_>| match claim {
            SizeOf::Held(fact) => Some(super::ClaimSize {
                size: fact.content.len(),
                room,
                row: None,
            }),
            SizeOf::New(_) => None,
        }
    };
    let edit = |content: &str, room: usize| {
        super::prepare_patch_sized(
            &state,
            &[],
            &request("thing:alpha#f3", reworded(content)),
            Some(&measure(room)),
        )
    };
    assert!(matches!(
        edit("third and more", 5),
        Err(Refusal::Invalid(MemoryError::ClaimTooLarge {
            size: 14,
            room: 5,
            ..
        }))
    ));
    assert!(edit("THIRD", 3).is_ok(), "no growth over the room lands");
    assert!(
        edit("third and more", 14).is_ok(),
        "a claim within its room lands"
    );
}

#[test]
fn a_request_edit_refuses_a_callers_generation_set_or_clear() {
    let mut state = replay(&[
        ClaimEvent::ObjectCreated {
            object: object("bot-request:alpha"),
            body: body("bot-request", "Alpha"),
        },
        ClaimEvent::AddressBound {
            object: object("bot-request:alpha"),
            address: "bot-request:alpha".into(),
        },
        created(
            "r1",
            ClaimBody {
                provenance: Provenance::Inference,
                ..claim("f1", "bot-request:alpha", "request", 1)
            },
        ),
        write("r1", "bot-request:alpha", "generation", 1, "1"),
    ]);
    super::super::tests::declare_shipped_kinds(&mut state);
    for patch in [
        FactPatch {
            fields: [("generation".into(), "1".into())].into(),
            ..FactPatch::default()
        },
        FactPatch {
            clear_fields: vec!["generation".into()],
            ..FactPatch::default()
        },
    ] {
        let mut asked = request("bot-request:alpha#f1", patch);
        asked.door.actor = Actor::Bot(EntityId("bot:otto".into()));
        assert!(
            matches!(prepare_patch(&state, &[], &asked), Err(Refusal::Invalid(MemoryError::KeyNotYours { key, .. })) if key == "generation")
        );
    }
    let ordinary = request(
        "bot-request:alpha#f1",
        FactPatch {
            content: Some("revised".into()),
            ..FactPatch::default()
        },
    );
    assert!(prepare_patch(&state, &[], &ordinary).is_ok());
}

/// **A bot's record names its writer in the envelope, with no run lookup.** Marge
/// fills a thread under a run that no lookup answers, so the envelope is the only
/// place her name is. She is a writer of the thread, so she may not raise its
/// record ceiling; otto, above her, may.
#[test]
fn a_fill_is_written_by_the_bot_its_envelope_names_with_no_run_lookup() {
    use super::super::tests::{declare_shipped_kinds, under};

    let mut events = Vec::new();
    for (handle, kind) in [
        ("bot:marge", "bot"),
        ("bot:otto", "bot"),
        ("thread:milhouse-moves", "thread"),
    ] {
        events.extend([
            ClaimEvent::ObjectCreated {
                object: object(handle),
                body: body(kind, handle),
            },
            ClaimEvent::AddressBound {
                object: object(handle),
                address: handle.to_string(),
            },
        ]);
    }
    events.push(created(
        "r1",
        claim("f1", "bot:marge", "marge reports up", 1),
    ));
    events.push(write("r1", "bot:marge", "reports_to", 1, "bot:otto"));
    events.push(created(
        "r2",
        ClaimBody {
            provenance: Provenance::Inference,
            standing: Standing::Open,
            ..claim("f1", "thread:milhouse-moves", "how many notes", 1)
        },
    ));
    events.push(write(
        "r2",
        "thread:milhouse-moves",
        "record_capacity",
        1,
        "3",
    ));
    let mut state = replay(&events);
    declare_shipped_kinds(&mut state);
    let marge = Some(Actor::Bot(EntityId("bot:marge".into())));
    state.apply(&under(
        marge,
        Some("run-marge"),
        created("r3", claim("f2", "thread:milhouse-moves", "a note", 1)),
    ));
    let mut raise = request(
        "thread:milhouse-moves#f1",
        FactPatch {
            fields: [("record_capacity".to_string(), "50".to_string())].into(),
            sets: ["record_capacity".to_string()].into(),
            ..FactPatch::default()
        },
    );
    raise.door.actor = Actor::Bot(EntityId("bot:marge".into()));
    let refused = prepare_patch(&state, &[], &raise);
    assert!(
        matches!(&refused, Err(Refusal::Unlicensed(MemoryError::KeyNotYours { key, allowed, .. }))
            if key == "record_capacity" && allowed.iter().any(|bot| bot == "bot:otto")),
        "{refused:?}"
    );
    raise.door.actor = Actor::Bot(EntityId("bot:otto".into()));
    let admitted = prepare_patch(&state, &[], &raise);
    assert!(admitted.is_ok(), "{admitted:?}");
}

/// **An edit meets the body cap when it changes a thought's words or makes a
/// claim a thought, and never otherwise.** The words already held by a thought
/// over a cap written later stay editable around. A thing with a capacity and no
/// cap of its own is bound by the default; a thing with neither is not bound.
#[test]
fn an_edit_meets_the_body_cap_on_new_words_or_a_new_thought_only() {
    let at: jiff::Timestamp = "2026-04-01T10:00:00Z".parse().unwrap();
    // `f2` is a thought of nine characters and `f9` a plain claim of thirteen,
    // both inferences, so a rewrite meets the cap and not the testimony rule.
    let own = || {
        let mut state = super::tests::roomy(0, Actor::Operator, at);
        let inferred = |address: &str, content: &str| ClaimBody {
            provenance: Provenance::Inference,
            standing: Standing::Open,
            ..claim(address, "bot:alpha", content, 1)
        };
        let thought = ClaimBody {
            edge: Some((EdgeShape::Connection.to_string(), object("bot:alpha"))),
            ..inferred("f2", "a thought")
        };
        for payload in [
            created("t0", thought),
            created("p1", inferred("f9", "a plain claim")),
        ] {
            super::super::tests::apply(&mut state, &payload);
        }
        state
    };
    let capped = |cap: &str| {
        let mut state = own();
        super::super::tests::apply(
            &mut state,
            &write("r0", "bot:alpha", "thought_body_cap", 1, cap),
        );
        state
    };
    let drawn = || FactPatch {
        edge: Some(Edge {
            shape: EdgeShape::Connection,
            object: EntityId("bot:alpha".to_string()),
        }),
        ..FactPatch::default()
    };
    let moved = FactPatch {
        stale_after: Some(jiff::civil::date(2026, 12, 1)),
        ..FactPatch::default()
    };
    let try_on = |state: &State, address: &str, patch: FactPatch| {
        let asked = request(address, patch);
        prepare_patch(state, &[], &asked)
    };
    let too_long = |got: &Result<_, Refusal>| {
        matches!(
            got,
            Err(Refusal::Invalid(MemoryError::ThoughtTooLong { .. }))
        )
    };

    let narrow = capped("5");
    let kept = try_on(&narrow, "bot:alpha#f2", moved);
    assert!(
        kept.is_ok(),
        "unchanged words are not judged again: {kept:?}"
    );
    let over = try_on(&narrow, "bot:alpha#f2", reworded("123456"));
    assert!(too_long(&over), "new words over the cap: {over:?}");

    let ten = capped("10");
    assert!(try_on(&ten, "bot:alpha#f2", reworded("0123456789")).is_ok());
    assert!(too_long(&try_on(
        &ten,
        "bot:alpha#f2",
        reworded("01234567890")
    )));
    assert!(too_long(&try_on(&ten, "bot:alpha#f9", drawn())));

    // The default cap, on a thing that holds a capacity and no cap of its own.
    let bound = own();
    let long = "x".repeat(crate::memory::DEFAULT_THOUGHT_BODY_CAP + 1);
    assert!(too_long(&try_on(&bound, "bot:alpha#f2", reworded(&long))));

    // Details count with the words. A thought over a cap written later takes a
    // resend of its details, edge whitespace and all, and keeps them as stored.
    let mut seeded = capped("10");
    let held = "s".repeat(30);
    super::super::tests::apply(
        &mut seeded,
        &created(
            "t1",
            ClaimBody {
                provenance: Provenance::Inference,
                standing: Standing::Open,
                edge: Some((EdgeShape::Connection.to_string(), object("bot:alpha"))),
                details: Some(held.clone()),
                ..claim("f3", "bot:alpha", "abcde", 1)
            },
        ),
    );
    let detailed = |details: &str| FactPatch {
        details: Some(details.to_string()),
        stale_after: Some(jiff::civil::date(2026, 12, 1)),
        ..FactPatch::default()
    };
    assert!(try_on(&ten, "bot:alpha#f2", detailed("x")).is_ok());
    assert!(too_long(&try_on(&ten, "bot:alpha#f2", detailed("xx"))));
    let resent = try_on(&seeded, "bot:alpha#f3", detailed(&format!("  {held}\n")))
        .expect("unchanged details are not judged again");
    assert!(
        matches!(&resent[0], ClaimEvent::RecordRevised { claim, .. }
            if claim.details.as_deref() == Some(held.as_str())),
        "{resent:?}"
    );
    let changed = try_on(&seeded, "bot:alpha#f3", detailed(&"s".repeat(31)));
    assert!(
        matches!(
            changed,
            Err(Refusal::Invalid(MemoryError::ThoughtTooLong {
                len: 36,
                cap: 10,
                ..
            }))
        ),
        "{changed:?}"
    );

    // A thing with neither key takes the same words and the same edge.
    let free = world();
    let edge_to_itself = FactPatch {
        edge: Some(Edge {
            shape: EdgeShape::Connection,
            object: EntityId("thing:alpha".to_string()),
        }),
        ..reworded(&long)
    };
    let landed = try_on(&free, "thing:alpha#f3", edge_to_itself);
    assert!(landed.is_ok(), "no cap and no capacity: {landed:?}");
}

/// **An edit may not clear a key jojobot writes**, so the marker of a retraction
/// account stays on it. An ordinary key beside it is the caller's to clear.
#[test]
fn an_edit_that_clears_the_retraction_marker_is_refused() {
    let state = world();
    let clear = |key: &str| FactPatch {
        clear_fields: vec![key.to_string()],
        ..FactPatch::default()
    };
    let refused = prepare_patch(
        &state,
        &[],
        &request("thing:alpha#f3", clear(crate::memory::RETRACTS)),
    );
    assert!(
        matches!(refused, Err(Refusal::Invalid(MemoryError::InvalidFact(_)))),
        "{refused:?}"
    );
    let ordinary = prepare_patch(&state, &[], &request("thing:alpha#f3", clear("size")));
    assert!(ordinary.is_ok(), "{ordinary:?}");
}

/// **A retraction account stays repairable**: clearing an ordinary key takes
/// that key off the account and leaves the marker that makes it an account.
#[test]
fn clearing_an_ordinary_key_of_a_retraction_account_keeps_its_marker() {
    use super::super::{FieldValue, WriteClass};
    let mut state = world();
    let own = |key: &str, value: &str| ClaimEvent::FieldWritten {
        record: super::super::tests::record("r9"),
        subject: object("thing:alpha"),
        key: super::super::tests::key(key),
        ordinal: 1,
        class: WriteClass::Own,
        write: FieldValue::Set(value.to_string()),
        targets: Vec::new(),
    };
    let account = ClaimBody {
        provenance: Provenance::Inference,
        standing: Standing::Open,
        ..claim("f9", "thing:alpha", "written wrong", 1)
    };
    for event in [
        created("r9", account),
        own(crate::memory::RETRACTS, "thing:alpha#f1"),
        own("filed_by", "the desk"),
    ] {
        super::super::tests::apply(&mut state, &event);
    }
    let held = |state: &State| {
        state
            .document_scan(&object("thing:alpha"), &[])
            .expect("the thing is held")
            .facts
            .into_iter()
            .find(|fact| fact.id.0 == "f9")
            .expect("the account is held")
    };
    assert!(held(&state).fields.contains_key("filed_by"), "the setup");

    let clear = FactPatch {
        clear_fields: vec!["filed_by".to_string()],
        ..FactPatch::default()
    };
    let events = prepare_patch(&state, &[], &request("thing:alpha#f9", clear))
        .expect("an ordinary key of an account is the caller's to clear");
    for event in &events {
        super::super::tests::apply(&mut state, event);
    }
    let after = held(&state);
    assert!(!after.fields.contains_key("filed_by"), "{after:?}");
    assert!(after.is_retraction(), "{after:?}");
}

/// **An edit lands on the revision it names, or on none.** The claim has been
/// written twice, so every other number is refused with both.
#[test]
fn an_edit_naming_a_revision_is_taken_only_at_that_revision() {
    use super::super::tests::apply;

    let mut state = world();
    apply(
        &mut state,
        &ClaimEvent::RecordRevised {
            record: super::super::tests::record("r3"),
            claim: ClaimBody {
                provenance: Provenance::Inference,
                standing: Standing::Open,
                ..claim("f3", "thing:alpha", "third, again", 2)
            },
        },
    );
    //   (revision named, the revision refused as stale)
    let table = [
        (None, None),
        (Some(2), None),
        (Some(1), Some(1)),
        (Some(3), Some(3)),
    ];
    for (named, stale) in table {
        let patch = FactPatch {
            expected_revision: named,
            ..reworded("x")
        };
        let answered = prepare_patch(&state, &[], &request("thing:alpha#f3", patch));
        match (stale, answered) {
            (None, Ok(_)) => {}
            (
                Some(sent),
                Err(Refusal::Invalid(MemoryError::StaleRevision {
                    expected, current, ..
                })),
            ) => assert_eq!((expected, current), (sent, 2)),
            (_, answered) => panic!("{named:?}: {answered:?}"),
        }
    }
}

/// **An address that names nothing says which half is missing.** A thing that
/// exists answers with the claims it does hold, and an unknown handle with the
/// things it resembles. A list with nothing in it does not trail off.
#[test]
fn an_edit_of_an_address_that_names_nothing_says_which_half_is_missing() {
    use super::super::tests::apply;

    let mut state = world();
    for event in thing("thing:omega") {
        apply(&mut state, &event);
    }
    let declined = |address: &str| {
        prepare_patch(&state, &[], &request(address, reworded("x")))
            .expect_err("an address that names nothing is refused")
            .error(&state)
    };

    let MemoryError::UnknownFact { nearest, .. } = declined("thing:alpha#f999") else {
        panic!("a real thing with no such claim is a claim miss");
    };
    assert!(
        nearest.contains(&"thing:alpha#f1".to_string()),
        "{nearest:?}"
    );

    let error @ MemoryError::UnknownFact { .. } = declined("thing:omega#f1") else {
        panic!("a real thing with no claims is a claim miss");
    };
    assert!(
        matches!(&error, MemoryError::UnknownFact { nearest, .. } if nearest.is_empty()),
        "{error:?}"
    );
    assert!(!error.to_string().trim_end().ends_with(':'), "{error}");

    let MemoryError::UnknownEntity { nearest, .. } = declined("thing:alpha-beta#f1") else {
        panic!("a handle that names nothing is a thing miss");
    };
    assert!(
        nearest
            .iter()
            .any(|near| near.handle.as_str() == "thing:alpha"),
        "{nearest:?}"
    );
}

/// **What a thing holds after an edit is the edit's newest write**: an edit of
/// the older claim wins over the newer claim, a clear by the claim that holds
/// the key takes it off with nothing older returning, and a clear sent to a
/// claim that never carried the key writes nothing.
#[test]
fn an_edit_moves_what_the_thing_holds_only_where_its_claim_reaches() {
    use super::super::tests::{apply, declare_shipped_kinds};

    let mut events = thing("thing:alpha");
    for (id, label, ordinal, value) in [("r1", "f1", 1, "10"), ("r2", "f2", 2, "20")] {
        // An inference, so no rule about who wrote a testimony decides the row.
        let sitting = ClaimBody {
            provenance: Provenance::Inference,
            standing: Standing::Open,
            ..claim(label, "thing:alpha", "a sitting", 1)
        };
        events.push(created(id, sitting));
        events.push(write(id, "thing:alpha", "distance", ordinal, value));
    }
    events.push(created("r3", claim("f3", "thing:alpha", "bare", 1)));
    let mut before = replay(&events);
    declare_shipped_kinds(&mut before);

    let rewrite = FactPatch {
        fields: [("distance".to_string(), "30".to_string())].into(),
        sets: ["distance".to_string()].into(),
        ..Default::default()
    };
    let clear = FactPatch {
        clear_fields: vec!["distance".to_string()],
        ..Default::default()
    };
    for (what, address, patch, holds) in [
        (
            "the older claim rewritten",
            "thing:alpha#f1",
            rewrite,
            Some("30"),
        ),
        (
            "the holding claim cleared",
            "thing:alpha#f2",
            clear.clone(),
            None,
        ),
        (
            "a claim without the key",
            "thing:alpha#f3",
            clear,
            Some("20"),
        ),
    ] {
        let mut state = before.clone();
        let changes = prepare_patch(&state, &[], &request(address, patch)).expect(what);
        for event in &changes {
            apply(&mut state, event);
        }
        let fields = state.fields(&object("thing:alpha"), &[]);
        assert_eq!(fields.get("distance").map(String::as_str), holds, "{what}");
        let last = state.key_history(&object("thing:alpha"), "distance");
        let last = last.last().expect("written").value.clone();
        match what {
            "the holding claim cleared" => assert_eq!(last, None, "{what}"),
            _ => assert_eq!(last.as_deref(), holds, "{what}"),
        }
    }
}

/// **An edit names things too**: a handle that names nothing is refused with the
/// handle, and one that names a held thing lands.
#[test]
fn an_edit_that_sets_a_handle_naming_nothing_is_refused() {
    let state = world();
    let setting = |value: &str| {
        let patch = FactPatch {
            fields: [("blocks".to_string(), value.to_string())].into(),
            ..Default::default()
        };
        prepare_patch(&state, &[], &request("thing:alpha#f3", patch))
    };
    assert!(matches!(
        setting("thing:omega"),
        Err(Refusal::UnknownFieldTarget(target)) if target == "thing:omega"
    ));
    setting("thing:alpha").expect("a held handle lands");
}

/// **An address that names no claim on a thing folded into another says where the
/// thing went**, for an edit and for a retraction, and a live thing with no such
/// claim stays a claim miss.
#[test]
fn an_address_on_a_folded_thing_that_names_no_claim_says_where_it_went() {
    let mut state = replay(&[thing("thing:alpha"), thing("thing:beta")].concat());
    super::super::tests::declare_shipped_kinds(&mut state);
    super::super::tests::apply(
        &mut state,
        &created("r1", claim("f1", "thing:beta", "kept", 1)),
    );
    state.apply(&crate::log::claims::emit::merge(
        object("thing:alpha"),
        object("thing:beta"),
        Vec::new(),
        Vec::new(),
        &Default::default(),
    ));
    for retraction in [false, true] {
        let mut asked = request("thing:alpha#f999", reworded("x"));
        asked.retraction = retraction;
        match prepare_patch(&state, &[], &asked) {
            Err(Refusal::Invalid(MemoryError::AlreadyMerged { attempted, into })) => {
                assert_eq!(
                    (attempted.as_str(), into.as_str()),
                    ("thing:alpha", "thing:beta"),
                    "retraction {retraction}"
                );
            }
            other => panic!("retraction {retraction}: {other:?}"),
        }
    }
    let mut live = request("thing:beta#f999", reworded("x"));
    for retraction in [false, true] {
        live.retraction = retraction;
        let refused = prepare_patch(&state, &[], &live)
            .expect_err("a live thing with no such claim is refused");
        assert!(
            matches!(refused, Refusal::UnknownSourceClaim(_)),
            "a live thing with no such claim is a claim miss, retraction {retraction}"
        );
        assert!(
            matches!(refused.error(&state), MemoryError::UnknownFact { .. }),
            "and it reaches the caller as an unknown fact, retraction {retraction}"
        );
    }
}

/// **A resend of a handle a field already holds is no rewrite of another
/// session's testimony.** The State stores the link as a marked handle and serves
/// it as the handle it names, and the edit compares what it is sent with what is
/// served. Paired: a field sent a different handle is the rewrite.
#[test]
fn a_resent_handle_on_testimony_is_not_a_rewrite_and_another_handle_is() {
    let mut events = [
        thing("thing:alpha"),
        thing("thing:beta"),
        thing("thing:gamma"),
    ]
    .concat();
    events.push(created(
        "r1",
        claim("f1", "thing:alpha", "keeps with a friend", 1),
    ));
    events.push(ClaimEvent::FieldWritten {
        record: super::super::tests::record("r1"),
        subject: object("thing:alpha"),
        key: super::super::tests::key("keeps_with"),
        ordinal: 1,
        class: crate::memory::WriteClass::Stays,
        write: super::super::FieldValue::Set(crate::memory::marked_stored_handle("thing:beta")),
        targets: Vec::new(),
    });
    let mut state = replay(&events);
    super::super::tests::declare_shipped_kinds(&mut state);
    let sending = |handle: &str| {
        let patch = FactPatch {
            fields: [("keeps_with".to_string(), handle.to_string())].into(),
            session: Some("other".to_string()),
            ..Default::default()
        };
        prepare_patch(&state, &[], &request("thing:alpha#f1", patch))
    };
    sending("thing:beta").expect("a resend of the handle the field holds is not a rewrite");
    assert!(
        matches!(
            sending("thing:gamma"),
            Err(Refusal::Invalid(MemoryError::TestimonyRewritten { .. }))
        ),
        "another handle is a rewrite of the testimony"
    );
}

/// **An edit that moves only the day a rule runs from is judged against the rule
/// the loop already holds.** The basis moved to a year the stored rule never
/// recurs from is refused naming the day, and a year it does recur from lands.
#[test]
fn an_edit_moving_only_the_basis_meets_the_stored_rule() {
    let mut events = vec![
        ClaimEvent::ObjectCreated {
            object: object("rhythm:alpha"),
            body: body("rhythm", "rhythm:alpha"),
        },
        ClaimEvent::AddressBound {
            object: object("rhythm:alpha"),
            address: "rhythm:alpha".to_string(),
        },
    ];
    events.push(created(
        "r1",
        ClaimBody {
            provenance: Provenance::Inference,
            standing: Standing::Open,
            ..claim("f1", "rhythm:alpha", "every other leap day", 1)
        },
    ));
    events.push(write(
        "r1",
        "rhythm:alpha",
        "rrule",
        1,
        "FREQ=YEARLY;INTERVAL=2;BYMONTH=2;BYMONTHDAY=29",
    ));
    events.push(write("r1", "rhythm:alpha", "counts_from", 2, "2028-03-01"));
    let mut state = replay(&events);
    super::super::tests::declare_shipped_kinds(&mut state);
    let moved = |day: &str| {
        prepare_patch(
            &state,
            &[],
            &request(
                "rhythm:alpha#f1",
                FactPatch {
                    fields: [("counts_from".to_string(), day.to_string())].into(),
                    sets: ["counts_from".to_string()].into(),
                    ..FactPatch::default()
                },
            ),
        )
    };
    let odd = moved("2029-03-01");
    assert!(
        matches!(&odd, Err(Refusal::BreaksKind(MemoryError::InvalidFact(why)))
            if why.contains("2029-03-01") && why.contains("counts_from")),
        "{odd:?}"
    );
    assert!(
        moved("2030-03-01").is_ok(),
        "a day the rule recurs from lands"
    );
}

/// **Testimony is rewritten only by the session that wrote its first record**,
/// and an edit by another session does not make it the owner. The State keeps
/// the run of a claim's first write; a claim written under no run belongs to no
/// session. An inference is anybody's, and a writer that names no provenance
/// keeps the one the claim holds. A key that only describes a claim is no
/// rewrite.
#[test]
fn the_session_of_the_first_write_is_the_owner_of_testimony() {
    use super::super::tests::{record, under};
    use crate::memory::types::{DeclaredType, Field};

    let declared = vec![DeclaredType::shipped(
        "owned-label",
        vec![Field::describing("label")],
    )];
    let mut state = world();
    for (label, content, provenance, run) in [
        (
            "f10",
            "prefers tea",
            Provenance::Testimony,
            Some("session-a"),
        ),
        (
            "f11",
            "rides a bicycle",
            Provenance::Inference,
            Some("session-a"),
        ),
        ("f12", "owns a ferret", Provenance::Testimony, None),
    ] {
        let record = format!("r{label}");
        let body = ClaimBody {
            provenance,
            standing: if provenance == Provenance::Testimony {
                Standing::Settled
            } else {
                Standing::Open
            },
            ..claim(label, "thing:alpha", content, 1)
        };
        state.apply(&under(None, run, created(&record, body)));
    }
    let rewrite = |state: &State,
                   label: &str,
                   session: Option<&str>,
                   words: &str,
                   provenance: Option<Provenance>| {
        prepare_patch(
            state,
            &declared,
            &request(
                &format!("thing:alpha#{label}"),
                FactPatch {
                    content: Some(words.to_string()),
                    provenance,
                    session: session.map(str::to_string),
                    ..FactPatch::default()
                },
            ),
        )
    };
    let owned = |outcome: &Result<Vec<ClaimEvent>, Refusal>| {
        !matches!(
            outcome,
            Err(Refusal::Invalid(MemoryError::TestimonyRewritten { .. }))
        )
    };

    // Another session, no session, and a claim no session wrote are refused.
    for (label, session, provenance) in [
        ("f10", Some("session-b"), Some(Provenance::Testimony)),
        ("f10", Some("session-b"), Some(Provenance::Inference)),
        ("f10", None, Some(Provenance::Testimony)),
        ("f12", Some("session-a"), Some(Provenance::Testimony)),
    ] {
        let outcome = rewrite(&state, label, session, "prefers coffee", provenance);
        assert!(!owned(&outcome), "{label} {session:?}: {outcome:?}");
    }

    // Another session's edit of a describing key lands, and it does not make that
    // session the owner.
    let label = prepare_patch(
        &state,
        &declared,
        &request(
            "thing:alpha#f10",
            FactPatch {
                fields: [("label".to_string(), "a note".to_string())].into(),
                session: Some("session-b".to_string()),
                ..FactPatch::default()
            },
        ),
    )
    .expect("a describing key is no rewrite of the operator's words");
    for event in &label {
        state.apply(&under(None, Some("session-b"), event.clone()));
    }
    let after = rewrite(
        &state,
        "f10",
        Some("session-b"),
        "prefers coffee",
        Some(Provenance::Testimony),
    );
    assert!(!owned(&after), "{after:?}");

    // The first writer rewrites it and keeps what it is without saying so.
    let own = rewrite(&state, "f10", Some("session-a"), "prefers green tea", None)
        .expect("the writing session rewrites its own claim");
    for event in &own {
        state.apply(&under(None, Some("session-a"), event.clone()));
    }
    let kept = state.fact(&record("rf10")).expect("the claim reads");
    assert_eq!(
        (kept.content.as_str(), kept.provenance),
        ("prefers green tea", Provenance::Testimony),
        "the words changed and the claim stayed testimony"
    );
    // An inference is anybody's, and stays an inference whoever rewrites it.
    for (session, words) in [
        ("session-b", "rides a tricycle"),
        ("session-a", "rides a unicycle"),
    ] {
        let outcome = rewrite(&state, "f11", Some(session), words, None)
            .unwrap_or_else(|refused| panic!("{session}: {refused:?}"));
        for event in &outcome {
            state.apply(&under(None, Some(session), event.clone()));
        }
        let held = state.fact(&record("rf11")).expect("the claim reads");
        assert_eq!(
            (held.content.as_str(), held.provenance),
            (words, Provenance::Inference),
            "{session}"
        );
    }
    // Promotion to testimony stays gated for the session that wrote it.
    let promote = rewrite(
        &state,
        "f11",
        Some("session-a"),
        "rides a bicycle",
        Some(Provenance::Testimony),
    );
    assert!(
        matches!(
            promote,
            Err(Refusal::Invalid(MemoryError::UnconfirmedPromotion))
        ),
        "{promote:?}"
    );
}

/// Mark admission belongs to the writer. Applying an admitted edit changes only
/// the mark; each source keeps its complete fact, including its active status.
#[test]
fn patch_mark_admission() {
    use super::super::tests::{apply, record};

    enum Expected {
        Missing,
        Invalid,
        Mark(&'static [&'static str]),
    }
    let mark = |labels: &[&str]| FactPatch {
        stands_for: Some(
            labels
                .iter()
                .map(|label| {
                    crate::memory::FactAddress::parse(&format!("thing:alpha#{label}"))
                        .expect("an address")
                })
                .collect(),
        ),
        ..FactPatch::default()
    };
    let rows = [
        ("missing", "f4", mark(&["f99"]), Expected::Missing),
        ("empty", "f4", mark(&[]), Expected::Invalid),
        ("self", "f4", mark(&["f4"]), Expected::Invalid),
        ("nested", "f4", mark(&["f3"]), Expected::Invalid),
        ("source", "f1", mark(&["f2"]), Expected::Invalid),
        (
            "sources",
            "f4",
            mark(&["f1", "f2"]),
            Expected::Mark(&["f1", "f2"]),
        ),
        (
            "clear",
            "f3",
            FactPatch {
                clear_stands_for: true,
                ..FactPatch::default()
            },
            Expected::Mark(&[]),
        ),
    ];
    for (name, label, patch, expected) in rows {
        let mut events = thing("thing:alpha");
        for (id, label) in [("r1", "f1"), ("r2", "f2"), ("r3", "f3"), ("r4", "f4")] {
            events.push(created(id, claim(label, "thing:alpha", "held", 1)));
        }
        let mut state = replay(&events);
        let admitted = prepare_patch(&state, &[], &request("thing:alpha#f3", mark(&["f1"])))
            .expect("a mark over an ordinary source");
        for event in admitted.iter() {
            apply(&mut state, event);
        }
        let sources = [state.fact(&record("r1")), state.fact(&record("r2"))];
        let outcome = prepare_patch(
            &state,
            &[],
            &request(&format!("thing:alpha#{label}"), patch),
        );
        match expected {
            Expected::Missing => assert!(
                matches!(outcome, Err(Refusal::UnknownSourceClaim(ref address))
                    if address == "thing:alpha#f99"),
                "{name}: {outcome:?}"
            ),
            Expected::Invalid => assert!(
                matches!(outcome, Err(Refusal::Invalid(MemoryError::InvalidFact(_)))),
                "{name}: {outcome:?}"
            ),
            Expected::Mark(labels) => {
                for event in outcome.expect(name).iter() {
                    apply(&mut state, event);
                }
                let edited = state
                    .fact(&record(if label == "f3" { "r3" } else { "r4" }))
                    .expect("the edited claim");
                let addresses: Vec<_> = edited.stands_for.iter().map(ToString::to_string).collect();
                let expected: Vec<_> = labels
                    .iter()
                    .map(|label| format!("thing:alpha#{label}"))
                    .collect();
                assert_eq!(addresses, expected, "{name}");
            }
        }
        assert_eq!(
            [state.fact(&record("r1")), state.fact(&record("r2"))],
            sources,
            "{name}: sources stay unchanged"
        );
    }
}

/// A rewrite keeps its writer's provenance. Another run must name an
/// observation's provenance when changing its content; details keep it.
#[test]
fn patch_rewrite_provenance_transitions() {
    use super::super::tests::{record, under};

    for provenance in [Provenance::Observation, Provenance::Inference] {
        for own in [true, false] {
            for content in [true, false] {
                for explicit in [true, false] {
                    let row =
                        format!("{provenance:?} own={own} content={content} explicit={explicit}");
                    let mut state = replay(&thing("thing:alpha"));
                    let standing = if provenance == Provenance::Observation {
                        Standing::Settled
                    } else {
                        Standing::Open
                    };
                    let mut source = write("r1", "thing:alpha", "read_from", 1, "the kiln log");
                    if let ClaimEvent::FieldWritten { class, .. } = &mut source {
                        *class = crate::memory::WriteClass::Stays;
                    }
                    for event in [
                        created(
                            "r1",
                            ClaimBody {
                                provenance,
                                standing,
                                ..claim("f1", "thing:alpha", "works at the old place", 1)
                            },
                        ),
                        source,
                    ] {
                        state.apply(&under(Some(Actor::Operator), Some("first"), event));
                    }
                    let before = state.fact(&record("r1")).expect("the original claim");
                    let sent = request(
                        "thing:alpha#f1",
                        FactPatch {
                            content: content.then(|| "works at the new place".to_string()),
                            details: (!content).then(|| "a note about the old place".to_string()),
                            provenance: explicit.then_some(provenance),
                            session: Some(if own { "first" } else { "other" }.to_string()),
                            ..FactPatch::default()
                        },
                    );
                    let outcome = prepare_patch(&state, &[], &sent);
                    if provenance == Provenance::Observation && !own && content && !explicit {
                        assert!(
                            matches!(
                                outcome,
                                Err(Refusal::Invalid(MemoryError::UnstatedProvenance))
                            ),
                            "{row}: {outcome:?}"
                        );
                        assert_eq!(state.fact(&record("r1")), Some(before), "{row}");
                        continue;
                    }
                    for event in outcome
                        .unwrap_or_else(|error| panic!("{row}: {error:?}"))
                        .iter()
                    {
                        state.apply(&under(Some(Actor::Operator), Some("edit"), event.clone()));
                    }
                    let after = state.fact(&record("r1")).expect("the projected edit");
                    assert_eq!(after.provenance, provenance, "{row}");
                    assert_eq!(after.standing, standing, "{row}");
                    assert_eq!(
                        after.content,
                        if content {
                            "works at the new place"
                        } else {
                            "works at the old place"
                        },
                        "{row}"
                    );
                    assert_eq!(
                        after.details.as_deref(),
                        (!content).then_some("a note about the old place"),
                        "{row}"
                    );
                    assert_eq!(
                        after.fields.get("read_from").map(String::as_str),
                        Some("the kiln log"),
                        "{row}"
                    );
                }
            }
        }
    }
}

/// A bot's own write of a ceiling key is refused by name, as the claim's own
/// field and as a setting. Another bot's write about it lands: an own field stays
/// on the claim, and a setting reaches the thing's fold.
#[test]
fn patch_guarded_ceiling_licence() {
    use super::super::tests::{apply, declare_shipped_kinds, record};
    use crate::memory::WriteClass;

    enum Edit {
        Field,
        Set,
        Clear,
    }
    use Edit::{Clear, Field, Set};
    use WriteClass::{Sets, Stays};
    // A row: its name, what the claim holds before, the edit, and what the
    // claim's field and the thing's fold read after another bot's edit.
    let rows = [
        ("add own field", None, Field, Some("5"), None),
        ("add setting", None, Set, Some("5"), Some("5")),
        ("edit own field", Some((Stays, "3")), Field, Some("5"), None),
        ("edit setting", Some((Sets, "3")), Set, Some("5"), Some("5")),
        (
            "move to settings",
            Some((Stays, "3")),
            Set,
            Some("5"),
            Some("5"),
        ),
        ("clear own field", Some((Stays, "3")), Clear, None, None),
        ("clear setting", Some((Sets, "3")), Clear, None, None),
        (
            "resend setting",
            Some((Sets, "5")),
            Set,
            Some("5"),
            Some("5"),
        ),
    ];
    let mut wrong = Vec::new();
    for key in ["thought_capacity", "rule_seats", "thought_ages_after_runs"] {
        for (name, initial, edit, expected_field, expected_fold) in &rows {
            for own in [true, false] {
                let row = format!("{key} {name} own={own}");
                let mut events = Vec::new();
                for handle in ["bot:alpha", "bot:beta"] {
                    events.extend([
                        ClaimEvent::ObjectCreated {
                            object: object(handle),
                            body: body("bot", handle),
                        },
                        ClaimEvent::AddressBound {
                            object: object(handle),
                            address: handle.to_string(),
                        },
                    ]);
                }
                events.push(created(
                    "r1",
                    ClaimBody {
                        provenance: Provenance::Inference,
                        standing: Standing::Open,
                        ..claim("f1", "bot:alpha", "a claim about alpha", 1)
                    },
                ));
                if let Some((class, value)) = initial {
                    let mut event = write("r1", "bot:alpha", key, 1, value);
                    if let ClaimEvent::FieldWritten { class: written, .. } = &mut event {
                        *written = *class;
                    }
                    events.push(event);
                }
                let mut state = replay(&events);
                declare_shipped_kinds(&mut state);
                let value = || [(key.to_string(), "5".to_string())].into();
                let patch = match edit {
                    Field => FactPatch {
                        fields: value(),
                        ..FactPatch::default()
                    },
                    Set => FactPatch {
                        fields: value(),
                        sets: [key.to_string()].into(),
                        ..FactPatch::default()
                    },
                    Clear => FactPatch {
                        clear_fields: vec![key.to_string()],
                        ..FactPatch::default()
                    },
                };
                let caller = if own { "bot:alpha" } else { "bot:beta" };
                let mut asked = request("bot:alpha#f1", patch);
                asked.door.actor = Actor::Bot(EntityId(caller.to_string()));
                let outcome = prepare_patch(&state, &[], &asked);
                if own {
                    if !matches!(&outcome, Err(Refusal::Unlicensed(MemoryError::KeyNotYours { subject, key: named, .. }))
                        if subject == "bot:alpha" && named == key)
                    {
                        wrong.push(format!(
                            "{row}: {}",
                            if outcome.is_ok() {
                                "admitted"
                            } else {
                                "refused otherwise"
                            }
                        ));
                    }
                    continue;
                }
                let Ok(events) = outcome else {
                    wrong.push(format!("{row}: refused"));
                    continue;
                };
                for event in &events {
                    apply(&mut state, event);
                }
                let after = state.fact(&record("r1")).expect("the edited record");
                let fold = state.fields(&object("bot:alpha"), &[]);
                let read = (
                    after.fields.get(key).map(String::as_str),
                    fold.get(key).map(String::as_str),
                );
                if read != (*expected_field, *expected_fold) {
                    wrong.push(format!("{row}: {read:?}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Promotion changes who backs a claim; settlement changes how sure it is.
/// The flag licenses testimony, and a receipt licenses settlement independently.
#[test]
fn patch_promotion_and_settlement_transitions() {
    use super::super::tests::{apply, record};
    use crate::memory::{Receipt, WriteClass};

    let initial = |provenance| {
        let mut source = write("r1", "thing:alpha", "read_from", 1, "the kiln log");
        if let ClaimEvent::FieldWritten { class, .. } = &mut source {
            *class = WriteClass::Stays;
        }
        let mut events = thing("thing:alpha");
        events.extend([
            created(
                "r1",
                ClaimBody {
                    provenance,
                    standing: Standing::Open,
                    ..claim("f1", "thing:alpha", "prefers mornings", 1)
                },
            ),
            source,
        ]);
        replay(&events)
    };
    for provenance in [
        Provenance::Inference,
        Provenance::Observation,
        Provenance::Testimony,
    ] {
        for confirmed_by_user in [false, true] {
            let row = format!("promotion {provenance:?} flag={confirmed_by_user}");
            let mut state = initial(provenance);
            let outcome = prepare_patch(
                &state,
                &[],
                &request(
                    "thing:alpha#f1",
                    FactPatch {
                        provenance: Some(Provenance::Testimony),
                        confirmed_by_user,
                        ..FactPatch::default()
                    },
                ),
            );
            if provenance != Provenance::Testimony && !confirmed_by_user {
                assert!(
                    matches!(
                        outcome,
                        Err(Refusal::Invalid(MemoryError::UnconfirmedPromotion))
                    ),
                    "{row}: {outcome:?}"
                );
                continue;
            }
            for event in outcome
                .unwrap_or_else(|error| panic!("{row}: {error:?}"))
                .iter()
            {
                apply(&mut state, event);
            }
            let after = state.fact(&record("r1")).expect("the promoted claim");
            assert_eq!(after.provenance, Provenance::Testimony, "{row}");
            assert_eq!(after.standing, Standing::Open, "{row}");
            assert_eq!(after.receipt, None, "{row}");
        }
        for (name, confirmed_by_user, receipt) in [
            ("absent", false, None),
            ("flag only", true, None),
            (
                "check",
                false,
                Some(Receipt::Check("read the kiln log".to_string())),
            ),
            (
                "confirmation",
                false,
                Some(Receipt::Confirmed {
                    on: jiff::civil::date(2026, 3, 14),
                    at: "message m4k9xz".to_string(),
                }),
            ),
        ] {
            let row = format!("settlement {provenance:?} {name}");
            let mut state = initial(provenance);
            let outcome = prepare_patch(
                &state,
                &[],
                &request(
                    "thing:alpha#f1",
                    FactPatch {
                        standing: Some(Standing::Settled),
                        confirmed_by_user,
                        receipt: receipt.clone(),
                        ..FactPatch::default()
                    },
                ),
            );
            if receipt.is_none() {
                assert!(
                    matches!(
                        outcome,
                        Err(Refusal::Invalid(MemoryError::UnreceiptedSettling))
                    ),
                    "{row}: {outcome:?}"
                );
                continue;
            }
            for event in outcome
                .unwrap_or_else(|error| panic!("{row}: {error:?}"))
                .iter()
            {
                apply(&mut state, event);
            }
            let after = state.fact(&record("r1")).expect("the settled claim");
            assert_eq!(after.standing, Standing::Settled, "{row}");
            assert_eq!(after.provenance, provenance, "{row}");
            assert_eq!(after.receipt, receipt, "{row}");
            assert_eq!(after.content, "prefers mornings", "{row}");
        }
    }
}

/// **The kind guard judges the fold the admitted writes leave, and a new own field
/// stays on its claim.** A blank `promised_by` written as an own field of a second
/// claim never reaches the promise, so the promise keeps its day and the edit is
/// not refused for breaking the kind. Folding it in would refuse an edit that
/// changes nothing the kind requires. The ceiling case above no longer reaches
/// this fold: a bot is refused its own ceiling by name before it.
#[test]
fn a_new_own_field_that_stays_on_its_claim_is_not_judged_as_a_write_to_the_thing() {
    let mut state = a_promise_and_a_priced_thing();
    super::super::tests::apply(
        &mut state,
        &created(
            "r3",
            ClaimBody {
                provenance: Provenance::Inference,
                standing: Standing::Open,
                ..claim("f2", "promise:alpha", "beside", 2)
            },
        ),
    );
    let edit = request(
        "promise:alpha#f2",
        FactPatch {
            fields: [("promised_by".to_string(), String::new())].into(),
            ..FactPatch::default()
        },
    );
    let admitted = prepare_patch(&state, &[], &edit);
    assert!(admitted.is_ok(), "{admitted:?}");
}

/// **An edit is held to the numbers of the collection its thing sits under, as a
/// capture is, and a retraction is held to none.** The same claim is edited five
/// ways and each answer is read: a number a member holds is refused naming its
/// holder, another number or none frees the one held, a blank is no number, and
/// the key a collection numbers by cannot be changed or taken off while members
/// hold numbers or be given to members that break it.
#[test]
fn an_edit_is_held_to_the_numbers_its_thing_sits_under() {
    use super::super::tests::{Thing, state_of};
    use crate::memory::numbered::NUMBERS_BY;
    fn member<'a>(handle: &'a str, under: &'a str, sets: &'a [(&'a str, &'a str)]) -> Thing<'a> {
        Thing {
            handle,
            under: Some(under),
            sets,
            ..Default::default()
        }
    }
    let mut state = state_of(&[
        Thing {
            handle: "thing:alpha",
            sets: &[(NUMBERS_BY, "number")],
            ..Default::default()
        },
        member("thing:beta", "thing:alpha", &[("number", "1")]),
        member("thing:gamma", "thing:alpha", &[("number", "2")]),
        member("thing:delta", "thing:alpha", &[("title", "Delta")]),
        Thing {
            handle: "thing:rho",
            sets: &[("title", "Rho")],
            ..Default::default()
        },
        member("thing:sigma", "thing:rho", &[("number", "5")]),
        member("thing:tau", "thing:rho", &[("number", "5")]),
    ]);
    // A claim somebody testified to is not rewritten by an edit, so the claims
    // under test are an assistant's own.
    for handle in [
        "thing:alpha",
        "thing:beta",
        "thing:gamma",
        "thing:delta",
        "thing:rho",
        "thing:sigma",
        "thing:tau",
    ] {
        super::super::tests::apply(
            &mut state,
            &ClaimEvent::RecordRevised {
                record: super::super::tests::record(&format!("{handle}#f1")),
                claim: ClaimBody {
                    provenance: Provenance::Inference,
                    standing: Standing::Open,
                    ..claim("f1", handle, "what it holds", 1)
                },
            },
        );
    }
    let setting = |key: &str, value: &str| FactPatch {
        fields: BTreeMap::from([(key.to_string(), value.to_string())]),
        sets: BTreeSet::from([key.to_string()]),
        ..FactPatch::default()
    };
    let clearing = |key: &str| FactPatch {
        clear_fields: vec![key.to_string()],
        ..FactPatch::default()
    };
    // What each answer says, as one line a row can be read against.
    let said = |result: Result<_, Refusal>| match result {
        Ok(_) => "lands".to_string(),
        Err(Refusal::NumberHeld { holder, number, .. }) => format!("held {} {number}", holder.0),
        Err(Refusal::Numbering(MemoryError::NumberFreed { holder, number, .. })) => {
            format!("freed {holder} {number}")
        }
        Err(Refusal::Numbering(MemoryError::NotANumber { value, .. })) => {
            format!("not a number {value:?}")
        }
        Err(Refusal::Numbering(MemoryError::MembersBreakNumbering { members, .. })) => {
            format!("members break it {}", members.len())
        }
        Err(other) => panic!("{other:?}"),
    };
    // What a retraction sends: the claim archived, as `retract` builds it.
    let archive = FactPatch {
        status: Some(crate::memory::FactStatus::Archived),
        ..FactPatch::default()
    };
    type Row<'a> = (&'a str, &'a str, FactPatch, bool, &'a str);
    let rows: Vec<Row> = vec![
        (
            "a free number on a member with none",
            "thing:delta#f1",
            setting("number", "3"),
            false,
            "lands",
        ),
        (
            "a number another member holds",
            "thing:delta#f1",
            setting("number", "1"),
            false,
            "held thing:beta 1",
        ),
        (
            "a member moved onto a held number",
            "thing:gamma#f1",
            setting("number", "1"),
            false,
            "held thing:beta 1",
        ),
        (
            "another number frees the one held",
            "thing:beta#f1",
            setting("number", "7"),
            false,
            "freed thing:beta 1",
        ),
        (
            "no number frees the one held",
            "thing:beta#f1",
            clearing("number"),
            false,
            "freed thing:beta 1",
        ),
        (
            "the number it holds, sent again",
            "thing:beta#f1",
            setting("number", "1"),
            false,
            "lands",
        ),
        (
            "a blank where a number goes",
            "thing:delta#f1",
            setting("number", ""),
            false,
            "not a number \"\"",
        ),
        (
            "a whitespace-only value where a number goes",
            "thing:delta#f1",
            setting("number", " \t"),
            false,
            "not a number \"\"",
        ),
        (
            "the key a collection numbers by, sent again over its members",
            "thing:alpha#f1",
            setting(NUMBERS_BY, "number"),
            false,
            "lands",
        ),
        (
            "a blank of a key that is no number",
            "thing:delta#f1",
            setting("title", ""),
            false,
            "lands",
        ),
        (
            "archiving the claim that gave a number frees it",
            "thing:beta#f1",
            archive.clone(),
            false,
            "freed thing:beta 1",
        ),
        (
            "a retraction is never refused for what the claim gave",
            "thing:beta#f1",
            archive.clone(),
            true,
            "lands",
        ),
        (
            "the key taken off a collection with numbers",
            "thing:alpha#f1",
            clearing(NUMBERS_BY),
            false,
            "freed thing:beta 1",
        ),
        (
            "another key over a collection with numbers",
            "thing:alpha#f1",
            setting(NUMBERS_BY, "ordinal"),
            false,
            "freed thing:beta 1",
        ),
        (
            "the key given over members that hold one number twice",
            "thing:rho#f1",
            setting(NUMBERS_BY, "number"),
            false,
            "members break it 2",
        ),
        (
            "archiving the claim that gave the key frees the numbers under it",
            "thing:alpha#f1",
            archive.clone(),
            false,
            "freed thing:beta 1",
        ),
        (
            "a retraction of the key",
            "thing:alpha#f1",
            archive,
            true,
            "lands",
        ),
    ];
    for (rule, address, patch, retraction, expected) in rows {
        let asked = PatchRequest {
            retraction,
            ..request(address, patch)
        };
        assert_eq!(said(prepare_patch(&state, &[], &asked)), expected, "{rule}");
    }
}
