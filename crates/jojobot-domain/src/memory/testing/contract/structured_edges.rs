use super::base::{read_back, thing_fields};
use super::support::{add, capture, edit, ensure, other_caller, state, state_patch};
use super::*;
use crate::memory::{
    CLAIMS_ROLE, DEFAULT_THOUGHT_BODY_CAP, RULE_SEATS, THOUGHT_BODY_CAP, THOUGHT_CAPACITY,
    thought_room,
};

// --- structured edges at capture -----------------------------------------

/// An edge is written atomically with its fact and comes back on the read
/// path. This is what makes ask-across an edge walk instead of an AI reading
/// prose, so it is bound by the same read-back invariant as the row itself.
pub async fn capture_writes_an_edge_that_reads_back(store: &LogMemory) {
    let subject = EntityId::person("person:contract-edged");
    let edge = Edge::new(
        EdgeShape::Location,
        EntityId("place:contract-far-country".into()),
    );
    let captured = capture(
        store,
        NewFact {
            edge: Some(edge.clone()),
            ..NewFact::about(
                subject.clone(),
                "spending the winter away",
                date(2026, 7, 1),
            )
        },
    )
    .await;
    assert_eq!(captured.edge.as_ref(), Some(&edge));

    let seen = read_back(store, &subject, &captured.id).await;
    assert_eq!(
        seen, captured,
        "the edge must survive read-back byte-identical"
    );
    assert_eq!(seen.edge.map(|e| e.object), Some(edge.object));
}

/// 🚨 **A bot's room enforces its capacity, atomically with the write that
/// **A thought whose pointer is a `thread` lands in the room, structurally.**
/// `thought_room` filters on the edge's SHAPE alone — `Connection` — and
/// never on what kind the edge points at, so a `thread` needs no teaching to
/// the room: it is a kind like any other the moment it exists. The
/// assertion is on the pointer's own address landing in the room, never on
/// a match against the claim's words, which would pass on a room that reads
/// content instead of structure.
pub async fn a_thought_pointing_at_a_thread_is_in_the_room(store: &LogMemory) {
    let bot = EntityId("bot:contract-thread-room".into());
    let thread = EntityId("thread:milhouse-moves".into());
    ensure(store, &bot).await;

    let thought = capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, thread.clone())),
            ..NewFact::about(bot.clone(), "still on for the spring", date(2026, 7, 1))
        },
    )
    .await;

    let after = store.recall(&bot).await.expect("recall ok");
    let room = thought_room(&after);
    let in_room = room
        .iter()
        .find(|f| f.id == thought.id)
        .expect("a thought pointing at a thread must be in the room");
    assert_eq!(
        in_room.edge.as_ref().map(|e| &e.object),
        Some(&thread),
        "the room's own membership is the pointer's shape, not a read of the thread's own \
         kind or the claim's words: {in_room:?}"
    );
}

/// **A thing carrying no ceiling is refused nothing.** The positive
/// [`a_bots_room_enforces_its_capacity`] and
/// [`a_non_bots_room_enforces_its_capacity_too`] rest on: the room mechanism
/// only ever reads a capacity that is THERE, so a thing that never had one
/// written stays uncapped no matter how many connection-edged claims land
/// on it — never refused, never forced through `drop` or `borrow`.
pub async fn an_uncapped_thing_is_refused_nothing(store: &LogMemory) {
    let bot = EntityId("bot:contract-thought-uncapped".into());
    ensure(store, &bot).await;

    for (n, pointer) in [
        EntityId("thing:jukebox".into()),
        EntityId("thing:battery".into()),
        EntityId("thing:the-fern".into()),
        EntityId("thing:the-air-filter".into()),
        EntityId("thing:the-couch".into()),
    ]
    .into_iter()
    .enumerate()
    {
        ensure(store, &pointer).await;
        store
            .capture(NewFact {
                edge: Some(Edge::new(EdgeShape::Connection, pointer.clone())),
                ..NewFact::about(bot.clone(), format!("thought number {n}"), date(2026, 7, 1))
            })
            .await
            .unwrap_or_else(|e| panic!("an uncapped thing must refuse nothing: {e}"));
    }

    let after = store.recall(&bot).await.expect("recall ok");
    assert_eq!(
        thought_room(&after).len(),
        5,
        "every one of the five must have landed, none dropped and none refused"
    );
}

/// **A ceiling is a property of any thing, never a bot's alone.** The same
/// mechanism [`a_bots_room_enforces_its_capacity`] proves on a bot, proven
/// here on a `pet` — structurally, on the same key and the same edge shape,
/// with no kind check anywhere in between. A room at capacity with no drop
/// named is refused exactly as a bot's is.
pub async fn a_non_bots_room_enforces_its_capacity_too(store: &LogMemory) {
    let pet = EntityId("pet:contract-thought-capacity-not-a-bot".into());
    let a = EntityId("thing:jukebox".into());
    let b = EntityId("thing:battery".into());
    ensure(store, &pet).await;

    capture(
        store,
        state(NewFact {
            fields: [(THOUGHT_CAPACITY.to_string(), "1".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(pet.clone(), "capacity is one", date(2026, 7, 1))
        }),
    )
    .await;

    capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, a.clone())),
            ..NewFact::about(pet.clone(), "the jukebox needs a needle", date(2026, 7, 2))
        },
    )
    .await;

    // The room holds one, capacity is one — a second with no drop is
    // refused, exactly as it would be for a bot.
    ensure(store, &b).await;
    let refused = store
        .capture(NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, b.clone())),
            ..NewFact::about(pet.clone(), "the battery needs replacing", date(2026, 7, 3))
        })
        .await
        .expect_err("a full room on a non-bot thing must be refused too, not written");
    match refused {
        MemoryError::RoomFull { live, capacity, .. } => {
            assert_eq!(
                (live, capacity),
                (1, 1),
                "the refusal must say what the room holds, on a thing that is not a bot"
            );
        }
        other => panic!("expected RoomFull, got {other:?}"),
    }
}

/// 🚨 **A refusal names a thing the caller can address it by, never the
/// internal permanent id underneath.** Every entity wears a badge from the
/// moment it is created — see `write_entity`'s own comment on the real
/// store, and the fake's mirror — so `RoomFull`'s subject is at real risk
/// of carrying that opaque token instead of the handle the caller just used
/// to reach it. A refusal a caller cannot resolve is worse than no refusal:
/// it reads as an answer and is not one. The needle is EXACT EQUALITY
/// against the known handle, not a containment or non-empty check — a bare
/// badge is also a non-empty string, and only exact equality against the
/// real handle fails on one.
pub async fn a_room_fulls_subject_is_never_a_bare_badge(store: &LogMemory) {
    let bot = EntityId("bot:contract-thought-badge".into());
    let a = EntityId("thing:jukebox".into());
    let b = EntityId("thing:battery".into());
    ensure(store, &bot).await;

    capture(
        store,
        state(NewFact {
            fields: [(THOUGHT_CAPACITY.to_string(), "1".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(bot.clone(), "capacity is one", date(2026, 7, 1))
        }),
    )
    .await;
    capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, a.clone())),
            ..NewFact::about(bot.clone(), "the jukebox needs a needle", date(2026, 7, 2))
        },
    )
    .await;

    ensure(store, &b).await;
    let refused = store
        .capture(NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, b.clone())),
            ..NewFact::about(bot.clone(), "the battery needs replacing", date(2026, 7, 3))
        })
        .await
        .expect_err("a full room with no drop named must be refused");
    match refused {
        MemoryError::RoomFull { subject, .. } => {
            assert_eq!(
                subject,
                bot.to_string(),
                "the refusal must name the handle the caller addressed the thing by, not the \
                 permanent id underneath it"
            );
        }
        other => panic!("expected RoomFull, got {other:?}"),
    }
}

/// **A thought that carries a key only its relation may change cannot be dropped
/// to make room.** A full room's new thought names the one it replaces, and the
/// replaced thought is archived in the same act. A write that carries no caller
/// cannot ask who may change a manager, so when the thought named holds the bot's
/// `reports_to` the drop would take the manager off the fold with nobody asked.
/// The room refuses it, shows the room, and the thought stays.
///
/// The positive is the room's own working: a thought that carries no such key is
/// dropped as before, in the case above. The negative here also reads the fold
/// afterwards, so a refusal that still took the manager would not pass.
pub async fn a_thought_carrying_a_guarded_key_cannot_be_dropped_to_make_room(store: &LogMemory) {
    let bot = EntityId("bot:contract-room-guarded".into());
    let warden = EntityId("bot:contract-room-warden".into());
    let a = EntityId("thing:jukebox".into());
    let b = EntityId("thing:battery".into());
    for id in [&warden, &bot, &a, &b] {
        ensure(store, id).await;
    }
    capture(
        store,
        state(NewFact {
            fields: [(THOUGHT_CAPACITY.to_string(), "1".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(bot.clone(), "capacity is one", date(2026, 7, 1))
        }),
    )
    .await;
    // The only thought in the room names the bot's manager.
    let holding = capture(
        store,
        state(NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, a.clone())),
            fields: [(crate::memory::REPORTS_TO.to_string(), warden.to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(bot.clone(), "the warden has the jukebox", date(2026, 7, 2))
        }),
    )
    .await;

    let refused = store
        .capture(NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, b.clone())),
            drop: Some(holding.address()),
            drop_because: Some("making room".into()),
            ..NewFact::about(bot.clone(), "the battery is flat", date(2026, 7, 3))
        })
        .await;
    assert!(
        matches!(refused, Err(MemoryError::RoomFull { .. })),
        "a thought that carries reports_to must not be droppable to make room: {refused:?}",
    );
    let after = store.recall(&bot).await.expect("recall ok");
    let kept = after
        .iter()
        .find(|f| f.id == holding.id)
        .expect("the thought is still there");
    assert_eq!(
        kept.status,
        FactStatus::Active,
        "it was not archived: {kept:?}"
    );
    let fields = thing_fields(store, &bot).await;
    assert_eq!(
        fields.get(crate::memory::REPORTS_TO),
        Some(&warden.to_string()),
        "the manager is still on the fold: {fields:?}",
    );
}

/// **A thought that carries a word the request kind guards is dropped to make
/// room, when it is no request.** `model`, `machine` and `desired` are freeform
/// on every other thing, and a store from before the request kind holds them
/// there. The drop path asks only for the keys that bind a ceiling or the chart
/// (the positive beside `a_thought_carrying_a_guarded_key_cannot_be_dropped_to_make_room`).
pub async fn a_thought_carrying_a_request_word_is_dropped_to_make_room(store: &LogMemory) {
    let bot = EntityId("bot:contract-room-model".into());
    let a = EntityId("thing:jukebox".into());
    let b = EntityId("thing:battery".into());
    for id in [&bot, &a, &b] {
        ensure(store, id).await;
    }
    capture(
        store,
        state(NewFact {
            fields: [(THOUGHT_CAPACITY.to_string(), "1".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(bot.clone(), "capacity is one", date(2026, 7, 1))
        }),
    )
    .await;
    // The only thought in the room carries a word only a request guards.
    let holding = capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, a.clone())),
            fields: [("model".to_string(), "kettle".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(bot.clone(), "the jukebox runs a model", date(2026, 7, 2))
        },
    )
    .await;

    let landed = store
        .capture(NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, b.clone())),
            drop: Some(holding.address()),
            drop_because: Some("making room".into()),
            ..NewFact::about(bot.clone(), "the battery is flat", date(2026, 7, 3))
        })
        .await;
    assert!(
        landed.is_ok(),
        "a thought carrying model is no request's, so it is dropped to make room: {landed:?}",
    );
    let after = store.recall(&bot).await.expect("recall ok");
    let dropped = after
        .iter()
        .find(|f| f.id == holding.id)
        .expect("the dropped thought is still on record");
    assert_eq!(
        dropped.status,
        FactStatus::Archived,
        "it was archived: {dropped:?}"
    );
}

/// **A room at capacity, with a live thought and a way to name what leaves
/// would exceed it.** A write into a full room with no drop named is
/// refused, and the refusal carries the room so a caller can choose without
/// a second read. A write naming a live thought to drop lands the new one
/// and archives the named one in the SAME act — never two calls, because a
/// drop with nothing yet written in its place is a state the room must
/// never reach.
pub async fn a_bots_room_enforces_its_capacity(store: &LogMemory) {
    let bot = EntityId("bot:contract-thought-capacity".into());
    let a = EntityId("thing:jukebox".into());
    let b = EntityId("thing:battery".into());
    let c = EntityId("thing:the-fern".into());
    ensure(store, &bot).await;

    capture(
        store,
        state(NewFact {
            fields: [(THOUGHT_CAPACITY.to_string(), "2".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(bot.clone(), "capacity is two", date(2026, 7, 1))
        }),
    )
    .await;

    let first = capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, a.clone())),
            ..NewFact::about(bot.clone(), "the jukebox needs a needle", date(2026, 7, 2))
        },
    )
    .await;
    capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, b.clone())),
            ..NewFact::about(bot.clone(), "the kettle is descaling", date(2026, 7, 3))
        },
    )
    .await;

    // The room holds two, its capacity is two — a third with no drop is
    // refused, and the refusal shows the room.
    ensure(store, &c).await;
    let refused = store
        .capture(NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, c.clone())),
            ..NewFact::about(bot.clone(), "the fern needs water", date(2026, 7, 4))
        })
        .await
        .expect_err("a full room with no drop named must be refused, not written");
    match refused {
        MemoryError::RoomFull {
            live,
            capacity,
            room,
            ..
        } => {
            assert_eq!(
                (live, capacity),
                (2, 2),
                "the refusal must say what the room holds"
            );
            assert_eq!(
                room.len(),
                2,
                "the refusal must carry the room itself: {room:?}"
            );
            for thought in &room {
                assert_eq!(
                    thought.address().home,
                    bot,
                    "a thought in the refusal must be addressed by the handle, since a caller \
                     names one of them as its drop"
                );
            }
        }
        other => panic!("expected RoomFull, got {other:?}"),
    }

    // Named this time — the same write lands, and the named thought is
    // archived, in the one act.
    let landed = store
        .capture(NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, c.clone())),
            drop: Some(first.address()),
            drop_because: Some("the jukebox got fixed".into()),
            ..NewFact::about(bot.clone(), "the fern needs water", date(2026, 7, 4))
        })
        .await
        .expect("capture should succeed")
        .written()
        .expect("the guard must not block a write that names a valid drop");
    assert_eq!(landed.content, "the fern needs water");

    let after = store.recall(&bot).await.expect("recall ok");
    let dropped = after
        .iter()
        .find(|f| f.id == first.id)
        .expect("the dropped thought is still there, archived");
    assert_eq!(dropped.status, FactStatus::Archived, "{dropped:?}");
    assert_eq!(dropped.details.as_deref(), Some("the jukebox got fixed"));
    let room = thought_room(&after);
    assert_eq!(
        room.len(),
        2,
        "the room stays at two: the drop freed exactly the slot it took"
    );
    assert!(
        room.iter().any(|f| f.id == landed.id),
        "the new thought is in the room: {room:?}"
    );
}

/// **A drop is part of the capture that names it: when a later guard refuses the
/// capture, the thought it named stays live.** The capture below fills a full
/// room with a drop and also sets `working_on` to words that are no handle, which
/// the kind refuses. The refusal leaves the room as it was, with the named thought
/// live and not rewritten, and the same capture without the fault then lands and
/// drops it, which it could not if the first had archived it.
pub async fn a_refused_capture_does_not_drop_the_thought_it_named(store: &LogMemory) {
    // The keys each shipped kind holds, so the later guard has them to judge by:
    // the seed run again changes nothing.
    let bot = EntityId("bot:contract-drop-rolls-back".into());
    let a = EntityId("thing:jukebox".into());
    let b = EntityId("thing:battery".into());
    let c = EntityId("thing:the-fern".into());
    ensure(store, &bot).await;
    capture(
        store,
        state(NewFact {
            fields: [(THOUGHT_CAPACITY.to_string(), "2".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(bot.clone(), "capacity is two", date(2026, 7, 1))
        }),
    )
    .await;
    let first = capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, a.clone())),
            ..NewFact::about(bot.clone(), "the jukebox needs a needle", date(2026, 7, 2))
        },
    )
    .await;
    capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, b.clone())),
            ..NewFact::about(bot.clone(), "the kettle is descaling", date(2026, 7, 3))
        },
    )
    .await;
    ensure(store, &c).await;
    let before = store.recall(&bot).await.expect("recall ok");

    let faulty = NewFact {
        edge: Some(Edge::new(EdgeShape::Connection, c.clone())),
        drop: Some(first.address()),
        drop_because: Some("the jukebox got fixed".into()),
        fields: [(
            "working_on".to_string(),
            "some words, no handle".to_string(),
        )]
        .into_iter()
        .collect(),
        sets: ["working_on".to_string()].into_iter().collect(),
        ..NewFact::about(bot.clone(), "the fern needs water", date(2026, 7, 4))
    };
    store
        .capture(faulty.clone())
        .await
        .expect_err("words under a key that holds a handle are refused");

    let after = store.recall(&bot).await.expect("recall ok");
    let victim = after
        .iter()
        .find(|f| f.id == first.id)
        .expect("the named thought is still there");
    assert_eq!(
        victim.status,
        FactStatus::Active,
        "a refused capture archived the thought it named: {victim:?}"
    );
    assert_eq!(victim.details, None, "{victim:?}");
    assert_eq!(after.len(), before.len(), "nothing was written");

    // Paired: the same capture without the fault lands and drops it.
    let landed = store
        .capture(NewFact {
            fields: Default::default(),
            sets: Default::default(),
            ..faulty
        })
        .await
        .expect("capture ok")
        .written()
        .expect("not blocked");
    let after = store.recall(&bot).await.expect("recall ok");
    assert_eq!(
        after.iter().find(|f| f.id == first.id).map(|f| f.status),
        Some(FactStatus::Archived)
    );
    assert!(after.iter().any(|f| f.id == landed.id));
}

/// **A refused capture into a full room shows each thought whole**, as a recall
/// of it would: the fields it holds and the handle its connection points at
/// today, after the thing it points at was renamed. A caller reads the room in
/// the refusal to choose its drop, so a thought served bare would hide what it
/// holds.
pub async fn a_full_rooms_refusal_serves_each_thought_whole(store: &LogMemory) {
    let bot = EntityId("bot:contract-room-whole".into());
    let a = EntityId("thing:contract-room-whole-old".into());
    let renamed = EntityId("thing:contract-room-whole-new".into());
    let c = EntityId("thing:the-fern".into());
    ensure(store, &bot).await;
    ensure(store, &a).await;
    capture(
        store,
        state(NewFact {
            fields: [(THOUGHT_CAPACITY.to_string(), "1".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(bot.clone(), "capacity is one", date(2026, 7, 1))
        }),
    )
    .await;
    let held = capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, a.clone())),
            fields: [("mood".to_string(), "calm".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(bot.clone(), "the jukebox needs a needle", date(2026, 7, 2))
        },
    )
    .await;
    store
        .rename_entity(
            &a,
            &renamed,
            None,
            date(2026, 7, 3),
            crate::memory::Override::default(),
            None,
        )
        .await
        .expect("rename ok")
        .written()
        .expect("not blocked");
    ensure(store, &c).await;
    let refused = store
        .capture(NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, c.clone())),
            ..NewFact::about(bot.clone(), "the fern needs water", date(2026, 7, 4))
        })
        .await
        .expect_err("a full room with no drop named is refused");
    let MemoryError::RoomFull { room, .. } = refused else {
        panic!("expected RoomFull, got {refused:?}");
    };
    let shown = room
        .iter()
        .find(|f| f.id == held.id)
        .expect("the held thought is in the room");
    assert_eq!(
        shown.fields.get("mood").map(String::as_str),
        Some("calm"),
        "{shown:?}"
    );
    assert_eq!(
        shown.edge.as_ref().map(|edge| edge.object.clone()),
        Some(renamed),
        "the connection points at the handle the thing wears now: {shown:?}"
    );
}

/// **A claim made on a thing after a merge gets an id nobody holds.** The merge
/// moves the folded thing's claims under ids of the survivor's own and keeps an
/// account of the merge, so the ids the survivor holds are no longer a run from
/// one. A capture then mints the next id past the highest, never the count of the
/// records, which could name a claim the merge moved.
pub async fn a_claim_made_after_a_merge_gets_an_id_nobody_holds(store: &LogMemory) {
    let keeps = EntityId("thing:contract-ids-keep".into());
    let folds = EntityId("thing:contract-ids-fold".into());
    ensure(store, &keeps).await;
    ensure(store, &folds).await;
    capture(
        store,
        NewFact::about(keeps.clone(), "the survivor", date(2026, 7, 1)),
    )
    .await;
    for n in 0..3 {
        capture(
            store,
            NewFact::about(
                folds.clone(),
                format!("a folded claim {n}"),
                date(2026, 7, 2),
            ),
        )
        .await;
    }
    store
        .merge(
            &folds,
            &keeps,
            Some("one thing filed twice"),
            date(2026, 7, 3),
            &other_caller(),
            Some("session-ids"),
        )
        .await
        .expect("merge ok");

    let held = store.recall(&keeps).await.expect("recall ok");
    let made = capture(
        store,
        NewFact::about(keeps.clone(), "made after the merge", date(2026, 7, 4)),
    )
    .await;
    let after = store.recall(&keeps).await.expect("recall ok");
    assert_eq!(
        after.iter().filter(|f| f.id == made.id).count(),
        1,
        "the new claim's id names one claim: {made:?}"
    );
    assert!(
        held.iter().all(|f| f.id != made.id),
        "the new claim's id is one nobody held: {made:?}"
    );
    assert_eq!(after.len(), held.len() + 1, "exactly one claim was added");
    let number = |id: &FactId| -> u64 {
        id.0.strip_prefix('f')
            .and_then(|n| n.parse().ok())
            .unwrap_or_else(|| panic!("a claim id is f and a number: {id:?}"))
    };
    let highest = held
        .iter()
        .map(|f| number(&f.id))
        .max()
        .expect("held claims");
    assert_eq!(
        number(&made.id),
        highest + 1,
        "the new claim's id is the highest held plus one: {made:?}"
    );
}

/// **A capture with two faults is told the same fault by every store.** The
/// fields are judged before the receipt: a reserved key beside a receipt that
/// names nothing is refused for the key.
pub async fn a_capture_with_a_reserved_key_and_an_empty_receipt_is_told_the_key(store: &LogMemory) {
    let subject = EntityId("thing:contract-two-faults".into());
    ensure(store, &subject).await;
    let refused = store
        .capture(NewFact {
            receipt: Some(crate::memory::Receipt::Check("  ".into())),
            fields: [(
                RETRACTS.to_string(),
                "thing:contract-two-faults#f1".to_string(),
            )]
            .into_iter()
            .collect(),
            ..NewFact::about(subject.clone(), "two faults", date(2026, 7, 1))
        })
        .await
        .expect_err("a reserved key is refused");
    match refused {
        MemoryError::InvalidFact(why) => assert!(
            why.contains(RETRACTS),
            "the fields are judged first, so the key is named: {why}"
        ),
        other => panic!("expected InvalidFact, got {other:?}"),
    }
}

/// **A bot's own boot seats, and the role its boot claims, are not its own to
/// set.** The seat count is a ceiling the bot it binds cannot write, exactly as its room's capacity is:
/// an edit naming it is refused for the bot that owns the handle and lands for
/// another identity. Both halves, or a guard that refused every identity would
/// pass.
pub async fn a_bots_own_boot_seats_are_not_its_own_to_set(store: &LogMemory) {
    let bot = EntityId("bot:contract-ceiling-fold".into());
    ensure(store, &bot).await;
    // The seat count and the role the bot's boot claims are the same kind of
    // key: a thing the bot would be granting itself.
    for (key, value) in [(RULE_SEATS, "8"), (CLAIMS_ROLE, "dispatch")] {
        let record = capture(
            store,
            NewFact::about(
                bot.clone(),
                "a rule about nothing in particular",
                date(2026, 8, 1),
            ),
        )
        .await;
        let patch = state_patch(FactPatch {
            fields: [(key.to_string(), value.to_string())].into_iter().collect(),
            ..Default::default()
        });
        let refused = store
            .update_fact(&record.address(), patch.clone(), &bot)
            .await
            .expect_err("a bot cannot set its own ceiling");
        assert!(
            matches!(&refused, MemoryError::KeyNotYours { key: held, .. } if held == key),
            "expected KeyNotYours naming {key}, got {refused:?}"
        );
        store
            .update_fact(&record.address(), patch, &other_caller())
            .await
            .expect("the same change lands for another identity")
            .written()
            .expect("the setting changed");
        let fields = store.fields(&bot).await.expect("the changed setting");
        assert_eq!(fields.get(key).map(String::as_str), Some(value));
    }
}

/// **The ceiling guard reads the FOLD, not the key this write spells.**
/// Four paths change a subject's own folded [`THOUGHT_CAPACITY`] without
/// naming the key the way a fresh capture does: whitespace around the key,
/// [`FactPatch::clear_fields`], a status flip to archived, and a retraction.
/// Each is refused for the caller who owns the handle, and lands for
/// another identity making the same change — proving the guard reads who is
/// calling, not merely what changed.
pub async fn the_ceiling_guard_reads_the_fold_across_every_edit_and_retract_path(
    store: &LogMemory,
) {
    let bot = EntityId("bot:contract-ceiling-fold".into());
    ensure(store, &bot).await;

    // Path 1: a key that differs from the ceiling's only by whitespace.
    // `apply_patch` trims the key before it lands, so the fold sees
    // `THOUGHT_CAPACITY` even though this write never spells it exactly.
    let whitespace_target = capture(
        store,
        NewFact::about(
            bot.clone(),
            "nothing to do with capacity yet",
            date(2026, 8, 1),
        ),
    )
    .await;
    let whitespace_patch = state_patch(FactPatch {
        fields: [(format!(" {THOUGHT_CAPACITY}"), "5".to_string())]
            .into_iter()
            .collect(),
        ..Default::default()
    });
    let refused = store
        .update_fact(&whitespace_target.address(), whitespace_patch.clone(), &bot)
        .await
        .expect_err("a whitespace-padded ceiling key must still be refused for its own subject");
    assert!(
        matches!(refused, MemoryError::KeyNotYours { .. }),
        "expected KeyNotYours, got {refused:?}"
    );
    store
        .update_fact(
            &whitespace_target.address(),
            whitespace_patch,
            &other_caller(),
        )
        .await
        .expect("the same change lands for another identity")
        .written()
        .expect("the guard must not block another identity's write");

    // Path 2: `clear_fields`, which names the key to take off rather than a
    // new value — the raw-write guard this replaces only ever read `fields`.
    let cleared = capture(
        store,
        state(NewFact {
            fields: [(THOUGHT_CAPACITY.to_string(), "2".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(bot.clone(), "capacity is two", date(2026, 8, 2))
        }),
    )
    .await;
    let clear_patch = FactPatch {
        clear_fields: vec![THOUGHT_CAPACITY.to_string()],
        ..Default::default()
    };
    let refused = store
        .update_fact(&cleared.address(), clear_patch.clone(), &bot)
        .await
        .expect_err("clearing its own ceiling key must be refused for its own subject");
    assert!(
        matches!(refused, MemoryError::KeyNotYours { .. }),
        "expected KeyNotYours, got {refused:?}"
    );
    store
        .update_fact(&cleared.address(), clear_patch, &other_caller())
        .await
        .expect("clearing the key lands for another identity")
        .written()
        .expect("the guard must not block another identity's write");

    // Path 3: archiving the record that carries the newest write — the
    // fold drops the key exactly as a clear would.
    let archived_subject = capture(
        store,
        state(NewFact {
            fields: [(THOUGHT_CAPACITY.to_string(), "3".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(bot.clone(), "capacity is three", date(2026, 8, 3))
        }),
    )
    .await;
    let archive_patch = FactPatch {
        status: Some(FactStatus::Archived),
        ..Default::default()
    };
    let refused = store
        .update_fact(&archived_subject.address(), archive_patch.clone(), &bot)
        .await
        .expect_err("archiving the record that carries its own ceiling must be refused");
    assert!(
        matches!(refused, MemoryError::KeyNotYours { .. }),
        "expected KeyNotYours, got {refused:?}"
    );
    store
        .update_fact(&archived_subject.address(), archive_patch, &other_caller())
        .await
        .expect("archiving it lands for another identity")
        .written()
        .expect("the guard must not block another identity's write");

    // Path 4: retracting the record that carries the newest write — the
    // one-way twin of archiving, through its own verb.
    let retracted_subject = capture(
        store,
        state(NewFact {
            fields: [(THOUGHT_CAPACITY.to_string(), "4".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(bot.clone(), "capacity is four", date(2026, 8, 4))
        }),
    )
    .await;
    let refused = store
        .retract(
            &retracted_subject.address(),
            Some("testing the ceiling guard"),
            date(2026, 8, 5),
            &bot,
            None,
        )
        .await
        .expect_err("retracting the record that carries its own ceiling must be refused");
    assert!(
        matches!(refused, MemoryError::KeyNotYours { .. }),
        "expected KeyNotYours, got {refused:?}"
    );
    store
        .retract(
            &retracted_subject.address(),
            Some("testing the ceiling guard"),
            date(2026, 8, 5),
            &other_caller(),
            None,
        )
        .await
        .expect("retracting it lands for another identity");
}

/// **`update_fact` can turn an ordinary claim into a thought**, by drawing
/// the connection edge that makes it one — a path `capture`'s own room
/// check never sees, because nothing was ever added. A full room refuses
/// that edit exactly as it refuses a new thought with no drop named; a room
/// with space still takes it.
pub async fn update_fact_drawing_a_connection_edge_into_a_full_room_is_refused(store: &LogMemory) {
    let bot = EntityId("bot:contract-ceiling-room-via-edit".into());
    let a = EntityId("thing:jukebox".into());
    let c = EntityId("thing:the-fern".into());
    ensure(store, &bot).await;

    capture(
        store,
        state(NewFact {
            fields: [(THOUGHT_CAPACITY.to_string(), "1".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(bot.clone(), "capacity is one", date(2026, 8, 6))
        }),
    )
    .await;
    capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, a.clone())),
            ..NewFact::about(bot.clone(), "the jukebox needs a needle", date(2026, 8, 7))
        },
    )
    .await;

    // An ordinary claim, not yet a thought: it draws no edge.
    let plain = capture(
        store,
        NewFact::about(
            bot.clone(),
            "the fern is on the windowsill",
            date(2026, 8, 8),
        ),
    )
    .await;

    ensure(store, &c).await;
    let refused = store
        .update_fact(
            &plain.address(),
            FactPatch {
                edge: Some(Edge::new(EdgeShape::Connection, c.clone())),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect_err("drawing a connection edge into a full room must be refused, not written");
    assert!(
        matches!(refused, MemoryError::RoomFull { .. }),
        "expected RoomFull, got {refused:?}"
    );

    // With room to spare, the same edit lands.
    let roomy = EntityId("bot:contract-ceiling-room-with-space".into());
    ensure(store, &roomy).await;
    capture(
        store,
        state(NewFact {
            fields: [(THOUGHT_CAPACITY.to_string(), "2".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(roomy.clone(), "capacity is two", date(2026, 8, 6))
        }),
    )
    .await;
    capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, a.clone())),
            ..NewFact::about(
                roomy.clone(),
                "the jukebox needs a needle",
                date(2026, 8, 7),
            )
        },
    )
    .await;
    let plain_in_roomy = capture(
        store,
        NewFact::about(
            roomy.clone(),
            "the fern is on the windowsill",
            date(2026, 8, 8),
        ),
    )
    .await;
    let landed = store
        .update_fact(
            &plain_in_roomy.address(),
            FactPatch {
                edge: Some(Edge::new(EdgeShape::Connection, c.clone())),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect("a room with space still takes the edit")
        .written()
        .expect("the guard must not block a write that fits");
    assert_eq!(landed.id, plain_in_roomy.id);
}

/// **A thought's body is capped, at its container's own value or the
/// default.** [`DEFAULT_THOUGHT_BODY_CAP`] governs a container that carries
/// a [`THOUGHT_CAPACITY`] and has never written [`THOUGHT_BODY_CAP`] of its
/// own; a container that has written one governs at that value instead,
/// capacity or not. Either way the boundary is exact: at the cap lands, one
/// character over is refused. An ordinary claim — no connection edge — is
/// never capped, at any length.
pub async fn a_thoughts_body_is_capped_at_its_containers_own_value_or_the_default(
    store: &LogMemory,
) {
    let bot = EntityId("bot:contract-thought-body-cap-default".into());
    let a = EntityId("thing:jukebox".into());
    let b = EntityId("thing:battery".into());
    ensure(store, &bot).await;
    ensure(store, &a).await;
    ensure(store, &b).await;
    capture(
        store,
        state(NewFact {
            fields: [(THOUGHT_CAPACITY.to_string(), "10".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(bot.clone(), "capacity is ten", date(2026, 8, 9))
        }),
    )
    .await;

    let at_cap = "x".repeat(DEFAULT_THOUGHT_BODY_CAP);
    capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, a.clone())),
            ..NewFact::about(bot.clone(), &at_cap, date(2026, 8, 10))
        },
    )
    .await;

    let over_cap = "x".repeat(DEFAULT_THOUGHT_BODY_CAP + 1);
    let refused = store
        .capture(NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, b.clone())),
            ..NewFact::about(bot.clone(), &over_cap, date(2026, 8, 11))
        })
        .await
        .expect_err("a thought one character over the default cap must be refused");
    match refused {
        MemoryError::ThoughtTooLong { len, cap, .. } => {
            assert_eq!(
                (len, cap),
                (DEFAULT_THOUGHT_BODY_CAP + 1, DEFAULT_THOUGHT_BODY_CAP),
                "the refusal must say how long the thought is and what it is capped at"
            );
        }
        other => panic!("expected ThoughtTooLong, got {other:?}"),
    }

    // A container with its own field caps at its own value, not the default,
    // and it is bound by it with no capacity at all.
    let narrow = EntityId("bot:contract-thought-body-cap-custom".into());
    let c = EntityId("thing:the-fern".into());
    let d = EntityId("thing:teapot".into());
    ensure(store, &narrow).await;
    ensure(store, &c).await;
    ensure(store, &d).await;
    capture(
        store,
        state(NewFact {
            fields: [(THOUGHT_BODY_CAP.to_string(), "5".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(narrow.clone(), "cap is five", date(2026, 8, 12))
        }),
    )
    .await;
    capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, c.clone())),
            ..NewFact::about(narrow.clone(), "abcde", date(2026, 8, 13))
        },
    )
    .await;
    let refused = store
        .capture(NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, d.clone())),
            ..NewFact::about(narrow.clone(), "abcdef", date(2026, 8, 14))
        })
        .await
        .expect_err("a thought over the container's own cap must be refused");
    match refused {
        MemoryError::ThoughtTooLong { len, cap, .. } => {
            assert_eq!(
                (len, cap),
                (6, 5),
                "the container's own cap must govern, not the default"
            );
        }
        other => panic!("expected ThoughtTooLong, got {other:?}"),
    }

    // An ordinary claim — no edge — is never capped, at any length.
    let plain_len = DEFAULT_THOUGHT_BODY_CAP * 3;
    let long_plain = capture(
        store,
        NewFact::about(bot.clone(), "y".repeat(plain_len), date(2026, 8, 15)),
    )
    .await;
    assert_eq!(long_plain.content.chars().count(), plain_len);

    // A bot that wrote neither key is not capped: the default binds only a
    // container carrying a thought capacity, so the same long thought lands.
    let free = EntityId("bot:contract-thought-body-cap-none".into());
    ensure(store, &free).await;
    let long_thought = capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, d.clone())),
            ..NewFact::about(
                free.clone(),
                "z".repeat(DEFAULT_THOUGHT_BODY_CAP + 100),
                date(2026, 8, 16),
            )
        },
    )
    .await;
    assert_eq!(
        long_thought.content.chars().count(),
        DEFAULT_THOUGHT_BODY_CAP + 100,
        "a bot with neither key is not capped"
    );
}

/// **A thought's details count against its body cap, and an ordinary claim's do
/// not.** The cap measures content and details together, with the details as
/// they are stored (trimmed): at the cap lands, one character over is refused,
/// through a fresh capture and through an edit of the details. The same details
/// on a claim with no connection edge land at any length, and an edit that
/// touches neither content nor details still lands on a thought that was
/// seeded over the cap. Each refusal rests on the landing beside it.
pub async fn a_thoughts_details_count_against_its_body_cap(store: &LogMemory) {
    let bot = EntityId("bot:contract-thought-details-cap".into());
    let a = EntityId("thing:jukebox".into());
    let b = EntityId("thing:battery".into());
    let c = EntityId("thing:the-fern".into());
    for id in [&bot, &a, &b, &c] {
        ensure(store, id).await;
    }
    let cap_of = |cap: &str, day: i8| {
        state(NewFact {
            fields: [(THOUGHT_BODY_CAP.to_string(), cap.to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(bot.clone(), format!("cap is {cap}"), date(2026, 11, day))
        })
    };
    capture(store, cap_of("10", 1)).await;
    let thought = |to: &EntityId, content: &str, details: &str, day: i8| NewFact {
        edge: Some(Edge::new(EdgeShape::Connection, to.clone())),
        details: Some(details.to_string()),
        ..NewFact::about(bot.clone(), content, date(2026, 11, day))
    };

    // At the cap lands: five of content and five of details are ten. The
    // details' edge whitespace is not stored, so it is not counted.
    capture(store, thought(&a, "abcde", "  fghij  ", 2)).await;
    // One over is refused, and says the length of both together.
    let refused = store
        .capture(thought(&b, "abcde", "fghijk", 3))
        .await
        .expect_err("content and details one character over the cap must be refused");
    match refused {
        MemoryError::ThoughtTooLong { len, cap, .. } => {
            assert_eq!((len, cap), (11, 10), "the refusal counts both together");
        }
        other => panic!("expected ThoughtTooLong, got {other:?}"),
    }
    // The same details on an ordinary claim, with no connection edge, land.
    let long = "d".repeat(DEFAULT_THOUGHT_BODY_CAP * 4);
    let plain = capture(
        store,
        NewFact {
            details: Some(long.clone()),
            ..NewFact::about(bot.clone(), "abcde", date(2026, 11, 4))
        },
    )
    .await;
    assert_eq!(plain.details.as_deref(), Some(long.as_str()));

    // An edit of the details that pushes a thought over is refused; one that
    // keeps it under lands.
    let held = capture(store, thought(&c, "abc", "def", 5)).await;
    let refused = store
        .update_fact(
            &held.address(),
            FactPatch {
                details: Some("defghijklmnop".into()),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect_err("an edit of the details that passes the cap must be refused");
    assert!(
        matches!(
            refused,
            MemoryError::ThoughtTooLong {
                len: 16,
                cap: 10,
                ..
            }
        ),
        "expected ThoughtTooLong 16 over 10, got {refused:?}"
    );
    store
        .update_fact(
            &held.address(),
            FactPatch {
                details: Some("defg".into()),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect("update_fact ok")
        .written()
        .expect("details that keep the thought under the cap land");

    // A thought seeded over the cap, before the cap was written, still takes an
    // edit that touches neither its content nor its details, including a resend
    // of the same details with the edge whitespace the store trims.
    let seeded = EntityId("bot:contract-thought-details-seeded".into());
    ensure(store, &seeded).await;
    let over = capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, a.clone())),
            details: Some("s".repeat(30)),
            ..NewFact::about(seeded.clone(), "abcde", date(2026, 11, 6))
        },
    )
    .await;
    capture(
        store,
        state(NewFact {
            fields: [(THOUGHT_BODY_CAP.to_string(), "10".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(seeded.clone(), "cap is 10", date(2026, 11, 7))
        }),
    )
    .await;
    for (day, details) in [
        (1, None),
        (2, Some("s".repeat(30))),
        (3, Some(format!("  {}\n", "s".repeat(30)))),
    ] {
        store
            .update_fact(
                &over.address(),
                FactPatch {
                    stale_after: Some(date(2026, 12, day)),
                    details,
                    ..Default::default()
                },
                &other_caller(),
            )
            .await
            .expect("a metadata edit with unchanged normalized details must land")
            .written()
            .expect("nothing blocks the metadata edit");
        let read = read_back(store, &seeded, &over.id).await;
        assert_eq!(read.stale_after, Some(date(2026, 12, day)));
        assert_eq!(read.details, over.details, "the body stays as stored");
    }
    let refused = store
        .update_fact(
            &over.address(),
            FactPatch {
                details: Some("s".repeat(31)),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect_err("changed details still recheck the legacy thought's cap");
    assert!(
        matches!(
            refused,
            MemoryError::ThoughtTooLong {
                len: 36,
                cap: 10,
                ..
            }
        ),
        "expected ThoughtTooLong 36 over 10, got {refused:?}"
    );
}

/// **The default body cap binds only a thing that carries a thought
/// capacity of its own** (decision 347). The same long connection-edged
/// claim lands on a thing with no capacity and is refused on a thing that
/// has one, through a fresh capture and through the edit that makes an
/// ordinary claim a thought. Paired in one case: each refusal rests on the
/// landing beside it, so a store that never capped anything fails the
/// second half and a store that capped everything fails the first.
pub async fn the_default_body_cap_binds_only_a_thing_that_carries_a_capacity(store: &LogMemory) {
    let free = EntityId("person:contract-no-capacity-long-thought".into());
    let bound = EntityId("thing:contract-capacity-long-thought".into());
    let a = EntityId("thing:jukebox".into());
    let b = EntityId("thing:battery".into());
    let c = EntityId("thing:the-fern".into());
    let d = EntityId("thing:teapot".into());
    for id in [&free, &bound, &a, &b, &c, &d] {
        ensure(store, id).await;
    }
    capture(
        store,
        state(NewFact {
            fields: [(THOUGHT_CAPACITY.to_string(), "10".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(bound.clone(), "capacity is ten", date(2026, 10, 1))
        }),
    )
    .await;
    let long = "x".repeat(DEFAULT_THOUGHT_BODY_CAP + 1);

    // A fresh capture.
    let landed = capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, a.clone())),
            ..NewFact::about(free.clone(), &long, date(2026, 10, 2))
        },
    )
    .await;
    assert_eq!(landed.content.chars().count(), long.chars().count());
    let refused = store
        .capture(NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, a.clone())),
            ..NewFact::about(bound.clone(), &long, date(2026, 10, 3))
        })
        .await
        .expect_err("the same claim on a thing with a capacity is over the default cap");
    assert!(
        matches!(refused, MemoryError::ThoughtTooLong { .. }),
        "expected ThoughtTooLong, got {refused:?}"
    );

    // The edit that makes an ordinary claim a thought.
    let long_free = capture(
        store,
        NewFact::about(free.clone(), &long, date(2026, 10, 4)),
    )
    .await;
    store
        .update_fact(
            &long_free.address(),
            FactPatch {
                edge: Some(Edge::new(EdgeShape::Connection, b.clone())),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect("update_fact ok")
        .written()
        .expect("a thing with no capacity is not bound by the default cap on an edit either");
    let long_bound = capture(
        store,
        NewFact::about(bound.clone(), &long, date(2026, 10, 5)),
    )
    .await;
    let refused = store
        .update_fact(
            &long_bound.address(),
            FactPatch {
                edge: Some(Edge::new(EdgeShape::Connection, c.clone())),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect_err("the edit makes a thought over the default cap on a thing with a capacity");
    assert!(
        matches!(refused, MemoryError::ThoughtTooLong { .. }),
        "expected ThoughtTooLong, got {refused:?}"
    );

    // An explicit cap binds wherever it is set: the thing with no capacity
    // and a cap of its own is refused over that cap.
    capture(
        store,
        state(NewFact {
            fields: [(THOUGHT_BODY_CAP.to_string(), "5".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(free.clone(), "cap is five", date(2026, 10, 6))
        }),
    )
    .await;
    let refused = store
        .capture(NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, d.clone())),
            ..NewFact::about(free.clone(), "abcdef", date(2026, 10, 7))
        })
        .await
        .expect_err("an explicit cap binds a thing with no capacity");
    match refused {
        MemoryError::ThoughtTooLong { cap, .. } => assert_eq!(cap, 5),
        other => panic!("expected ThoughtTooLong, got {other:?}"),
    }
}

/// **`update_fact` faces the same cap capture does** — rewriting a thought's
/// content past its container's cap is refused exactly as a fresh capture
/// over the cap is, and so is an edit that draws the connection edge onto an
/// already-long claim, turning it into a thought that is over the cap the
/// moment it becomes one.
pub async fn update_fact_over_the_body_cap_is_refused_on_content_and_on_the_edge_that_makes_it_a_thought(
    store: &LogMemory,
) {
    let bot = EntityId("bot:contract-thought-body-cap-via-edit".into());
    let a = EntityId("thing:jukebox".into());
    let b = EntityId("thing:battery".into());
    ensure(store, &bot).await;
    ensure(store, &a).await;
    ensure(store, &b).await;
    capture(
        store,
        state(NewFact {
            fields: [(THOUGHT_BODY_CAP.to_string(), "10".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(bot.clone(), "cap is ten", date(2026, 8, 16))
        }),
    )
    .await;

    // Rewriting content past the cap on an existing thought.
    let thought = capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, a.clone())),
            ..NewFact::about(bot.clone(), "0123456789", date(2026, 8, 17))
        },
    )
    .await;
    let refused = store
        .update_fact(
            &thought.address(),
            FactPatch {
                content: Some("01234567890".to_string()),
                provenance: Some(Provenance::Inference),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect_err("rewriting a thought's content one character past its cap must be refused");
    assert!(
        matches!(refused, MemoryError::ThoughtTooLong { .. }),
        "expected ThoughtTooLong, got {refused:?}"
    );
    // The same length edit still lands.
    store
        .update_fact(
            &thought.address(),
            FactPatch {
                content: Some("9876543210".to_string()),
                provenance: Some(Provenance::Inference),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect("update_fact ok")
        .written()
        .expect("a same-length rewrite at the cap must still land");

    // An edit that draws the connection edge onto an already-long ordinary
    // claim turns it into a thought, over the cap the moment it becomes one.
    let long_plain = capture(
        store,
        NewFact::about(
            bot.clone(),
            "this claim is far longer than ten",
            date(2026, 8, 18),
        ),
    )
    .await;
    let refused = store
        .update_fact(
            &long_plain.address(),
            FactPatch {
                edge: Some(Edge::new(EdgeShape::Connection, b.clone())),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect_err("drawing a connection edge onto content already over the cap must be refused");
    assert!(
        matches!(refused, MemoryError::ThoughtTooLong { .. }),
        "expected ThoughtTooLong, got {refused:?}"
    );
}

/// **The body cap is a self-ceiling too, on the fold** — the same rule
/// [`the_ceiling_guard_reads_the_fold_across_every_edit_and_retract_path`]
/// proves for [`THOUGHT_CAPACITY`], proven here for [`THOUGHT_BODY_CAP`]:
/// once set, the container it binds cannot change it through an edit that
/// moves the fold, and another identity still can. (The raw check on a
/// fresh capture's own fields is `refuses_unlicensed_write`, which this suite
/// does not reach — it runs at the MCP boundary, not inside the domain
/// trait's `capture`, exactly as it already did for `THOUGHT_CAPACITY`
/// before this change.)
pub async fn a_thing_cannot_set_its_own_thought_body_cap_either(store: &LogMemory) {
    let bot = EntityId("bot:contract-thought-body-cap-self".into());
    ensure(store, &bot).await;

    // Clearing it out from under the fold is refused for the bot, and lands
    // for another identity — the same fold-based path proven for capacity.
    let setter = capture(
        store,
        state(NewFact {
            fields: [(THOUGHT_BODY_CAP.to_string(), "60".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(bot.clone(), "cap is sixty", date(2026, 8, 20))
        }),
    )
    .await;
    let clear_patch = FactPatch {
        clear_fields: vec![THOUGHT_BODY_CAP.to_string()],
        ..Default::default()
    };
    let refused = store
        .update_fact(&setter.address(), clear_patch.clone(), &bot)
        .await
        .expect_err("clearing its own body cap must be refused for its own subject");
    assert!(
        matches!(refused, MemoryError::KeyNotYours { .. }),
        "expected KeyNotYours, got {refused:?}"
    );
    store
        .update_fact(&setter.address(), clear_patch, &other_caller())
        .await
        .expect("clearing the key lands for another identity")
        .written()
        .expect("the guard must not block another identity's write");
}

/// **The cap runs on a content change, never on an edit that leaves an
/// existing thought's content exactly as it was.** A thought captured while
/// its container's cap was wide (or unset) can end up over a cap the
/// container is later given — the same shape old code would have left
/// behind before this guard existed. An edit that does not touch the
/// content must still land; a rewrite that names new content over the cap
/// is refused exactly as a fresh capture would be.
pub async fn an_edit_that_leaves_an_over_cap_thoughts_content_untouched_still_lands(
    store: &LogMemory,
) {
    let bot = EntityId("bot:contract-thought-cap-grandfathered".into());
    let a = EntityId("thing:jukebox".into());
    ensure(store, &bot).await;
    ensure(store, &a).await;

    // Captured while the container names no cap of its own — the default is
    // 200, and this content is well under it.
    //
    // **Written by a session, and rewritten by it**: the thought is promoted to
    // testimony below, and only the session that wrote testimony may rewrite it.
    let thought = capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, a.clone())),
            session: Some("contract-cap-session".to_string()),
            ..NewFact::about(
                bot.clone(),
                "the jukebox needs a needle today",
                date(2026, 8, 21),
            )
        },
    )
    .await;
    // Another identity narrows the cap under what this thought already
    // holds — the container's own field, set after the fact.
    capture(
        store,
        state(NewFact {
            fields: [(THOUGHT_BODY_CAP.to_string(), "10".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(bot.clone(), "cap is ten now", date(2026, 8, 22))
        }),
    )
    .await;

    // An edit that does not touch the content lands, even though the
    // content it leaves in place is already over the container's cap.
    store
        .update_fact(
            &thought.address(),
            FactPatch {
                provenance: Some(Provenance::Testimony),
                confirmed_by_user: true,
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect("update_fact ok")
        .written()
        .expect("an edit that does not touch the content must land over a cap set after capture");

    // A rewrite of the content to another over-cap text is refused.
    let refused = store
        .update_fact(
            &thought.address(),
            FactPatch {
                content: Some("a different needle, also too long for ten".to_string()),
                provenance: Some(Provenance::Inference),
                session: Some("contract-cap-session".to_string()),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect_err("rewriting the content to another over-cap text must be refused");
    assert!(
        matches!(refused, MemoryError::ThoughtTooLong { .. }),
        "expected ThoughtTooLong, got {refused:?}"
    );
}

/// **The room only grows when a record newly joins it, never on an edit to
/// a thought already counted.** A room can sit over its own capacity —
/// a borrow, spent and not yet repaid — and that is an allowed state an
/// unrelated edit must not re-judge. Drawing a NEW thought into that same
/// room is a different question, and it is still refused.
pub async fn an_edit_to_a_thought_already_in_an_over_capacity_room_still_lands(store: &LogMemory) {
    let bot = EntityId("bot:contract-room-over-capacity-edit".into());
    let a = EntityId("thing:jukebox".into());
    let b = EntityId("thing:battery".into());
    let c = EntityId("thing:the-fern".into());
    ensure(store, &bot).await;
    ensure(store, &a).await;
    ensure(store, &b).await;
    ensure(store, &c).await;

    capture(
        store,
        state(NewFact {
            fields: [(THOUGHT_CAPACITY.to_string(), "1".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(bot.clone(), "capacity is one", date(2026, 8, 23))
        }),
    )
    .await;
    capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, a.clone())),
            ..NewFact::about(bot.clone(), "the jukebox needs a needle", date(2026, 8, 24))
        },
    )
    .await;
    // Borrowed over the ceiling — the room now holds two against a capacity
    // of one, the allowed overdraw.
    let borrowed = store
        .capture(NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, b.clone())),
            borrow: true,
            ..NewFact::about(
                bot.clone(),
                "the battery needs replacing",
                date(2026, 8, 25),
            )
        })
        .await
        .expect("capture ok")
        .written()
        .expect("a borrow lands over the ceiling");

    // An edit to the borrowed thought that does not grow the room lands,
    // even though the room it sits in is already over capacity.
    store
        .update_fact(
            &borrowed.address(),
            FactPatch {
                provenance: Some(Provenance::Testimony),
                confirmed_by_user: true,
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect("update_fact ok")
        .written()
        .expect("an edit that does not grow the room must land even over capacity");

    // Drawing a NEW thought into that same room is still refused.
    let plain = capture(
        store,
        NewFact::about(
            bot.clone(),
            "the fern is on the windowsill",
            date(2026, 8, 26),
        ),
    )
    .await;
    let refused = store
        .update_fact(
            &plain.address(),
            FactPatch {
                edge: Some(Edge::new(EdgeShape::Connection, c.clone())),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect_err("drawing a new thought into an over-capacity room must be refused");
    // **The refusal lists the room by addresses a caller can edit by.** Its
    // way forward is to archive thoughts from this list, so an address under
    // the permanent id rather than the handle is one `update_fact` refuses.
    match refused {
        MemoryError::RoomFull { room, live, .. } => {
            assert_eq!(live, 2, "the room holds the thought and the borrowed one");
            assert_eq!(room.len(), live, "the refusal carries the room itself");
            for thought in &room {
                assert_eq!(
                    thought.address().home,
                    bot,
                    "a thought in the refusal must be addressed by the handle the caller \
                     reached the room by, not the permanent id underneath it"
                );
            }
        }
        other => panic!("expected RoomFull, got {other:?}"),
    }
}

/// **The emergency reserve — usable once, and only once.** A full room with
/// no drop named is ordinarily refused (proven by
/// [`a_bots_room_enforces_its_capacity`], this case's own positive twin);
/// naming `borrow` instead lets that write land anyway, over the ceiling —
/// visibly, since the room the very next read returns now holds one more
/// than its own capacity. A second write that also tries to borrow, with
/// the debt still outstanding, is refused exactly as an ordinary full room
/// is: the reserve does not stack.
pub async fn a_borrow_crosses_the_ceiling_exactly_once(store: &LogMemory) {
    let bot = EntityId("bot:contract-thought-borrow".into());
    let a = EntityId("thing:jukebox".into());
    let b = EntityId("thing:battery".into());
    let c = EntityId("thing:the-fern".into());
    ensure(store, &bot).await;

    capture(
        store,
        state(NewFact {
            fields: [(THOUGHT_CAPACITY.to_string(), "1".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(bot.clone(), "capacity is one", date(2026, 7, 1))
        }),
    )
    .await;
    capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, a.clone())),
            ..NewFact::about(bot.clone(), "the jukebox needs a needle", date(2026, 7, 2))
        },
    )
    .await;

    // The room holds one, capacity is one — borrowed rather than refused.
    ensure(store, &b).await;
    let borrowed = store
        .capture(NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, b.clone())),
            borrow: true,
            ..NewFact::about(bot.clone(), "the battery needs replacing", date(2026, 7, 3))
        })
        .await
        .expect("a borrow at exactly capacity must land, not refuse")
        .written()
        .expect("the guard must not block a genuine borrow");
    assert_eq!(borrowed.content, "the battery needs replacing");

    let after = store.recall(&bot).await.expect("recall ok");
    let room = thought_room(&after);
    assert_eq!(
        room.len(),
        2,
        "the room is visibly over its own capacity of one: {room:?}"
    );

    // The debt is outstanding — a second borrow is refused, not honoured.
    ensure(store, &c).await;
    let refused = store
        .capture(NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, c.clone())),
            borrow: true,
            ..NewFact::about(bot.clone(), "the fern needs water", date(2026, 7, 4))
        })
        .await
        .expect_err("a room already over capacity must refuse a second borrow");
    match refused {
        MemoryError::RoomFull { live, capacity, .. } => {
            assert_eq!(
                (live, capacity),
                (2, 1),
                "the refusal must show the debt still outstanding"
            );
        }
        other => panic!("expected RoomFull, got {other:?}"),
    }
}

/// 🚨 **An aged thought frees a room's slot without archiving anything.**
/// `aged_before` is an ordinary [`NewFact`] field — the caller's own
/// arithmetic, supplied directly here, since this test asks whether the
/// STORE'S OWN wiring (the touched-moment lookup and `split_by_age`) reads
/// it correctly, not whether `Sessions` computes it. A thought written
/// before the cutoff is excluded from the live count; one written after it
/// is not, and neither is ever archived by ageing alone.
pub async fn an_aged_thought_frees_the_room(store: &LogMemory) {
    let bot = EntityId("bot:contract-thought-aging".into());
    let a = EntityId("thing:the-couch".into());
    let b = EntityId("thing:the-air-filter".into());
    ensure(store, &bot).await;

    capture(
        store,
        state(NewFact {
            fields: [(THOUGHT_CAPACITY.to_string(), "1".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(bot.clone(), "capacity is one", date(2026, 7, 1))
        }),
    )
    .await;

    let old = capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, a.clone())),
            ..NewFact::about(bot.clone(), "the couch needs a leg fixed", date(2026, 7, 2))
        },
    )
    .await;

    let cutoff = jiff::Timestamp::now();

    // The room holds one, capacity is one — a plain count would refuse
    // this. The old thought was written before the cutoff, so it ages out
    // and the write lands with nothing dropped.
    ensure(store, &b).await;
    let fresh = store
        .capture(NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, b.clone())),
            aged_before: Some(cutoff),
            ..NewFact::about(bot.clone(), "the fern needs water", date(2026, 7, 3))
        })
        .await
        .expect("capture should succeed")
        .written()
        .unwrap_or_else(|| panic!("the aged thought must free the room without a drop"));
    assert_eq!(fresh.content, "the fern needs water");

    // **Not archived.** An aged-out thought is excluded from the count,
    // never touched.
    let after = store.recall(&bot).await.expect("recall ok");
    let old_read = after
        .iter()
        .find(|f| f.id == old.id)
        .expect("the aged thought is still there");
    assert_eq!(
        old_read.status,
        FactStatus::Active,
        "ageing must not archive a row: {old_read:?}"
    );

    // The room now nominally holds two, capacity is still one — a third
    // is refused, and the refusal must say one thought aged out of the
    // count.
    let c = EntityId("thing:the-furnace".into());
    ensure(store, &c).await;
    let refused = store
        .capture(NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, c.clone())),
            aged_before: Some(cutoff),
            ..NewFact::about(bot.clone(), "the furnace needs a filter", date(2026, 7, 4))
        })
        .await
        .expect_err("capacity one, with the fresh thought still live, must refuse a third");
    match refused {
        MemoryError::RoomFull { aged_out, .. } => {
            assert_eq!(
                aged_out, 1,
                "the refusal must say the aged thought is not counted against the room"
            );
        }
        other => panic!("expected RoomFull, got {other:?}"),
    }
}

/// 🚨 **An edit that makes a claim a thought counts the room the way a
/// capture counts it: a thought aged out of the room does not fill a slot.**
/// Paired in one case: the same edit, refused when nothing is aged out and
/// landed when the caller's cutoff ages the one live thought, and the
/// refusal that follows says how many aged thoughts it left out of the
/// count. Without the first half the second passes on a store that ignores
/// capacity on an edit.
pub async fn an_edit_into_a_room_counts_it_the_way_a_capture_does(store: &LogMemory) {
    let bot = EntityId("bot:contract-edit-ages-room".into());
    let a = EntityId("thing:the-couch".into());
    let b = EntityId("thing:the-air-filter".into());
    let c = EntityId("thing:the-furnace".into());
    ensure(store, &bot).await;
    ensure(store, &b).await;
    ensure(store, &c).await;

    capture(
        store,
        state(NewFact {
            fields: [(THOUGHT_CAPACITY.to_string(), "1".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(bot.clone(), "capacity is one", date(2026, 7, 1))
        }),
    )
    .await;
    let old = capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, a.clone())),
            ..NewFact::about(bot.clone(), "the couch needs a leg fixed", date(2026, 7, 2))
        },
    )
    .await;
    let plain = capture(
        store,
        NewFact::about(bot.clone(), "the filter is in the hall", date(2026, 7, 3)),
    )
    .await;

    let cutoff = jiff::Timestamp::now();
    let draw = |object: &EntityId, aged_before| FactPatch {
        edge: Some(Edge::new(EdgeShape::Connection, object.clone())),
        aged_before,
        ..Default::default()
    };

    // No cutoff: the one live thought fills the one slot.
    let refused = store
        .update_fact(&plain.address(), draw(&b, None), &other_caller())
        .await
        .expect_err("a full room refuses an edit that makes a second thought");
    match refused {
        MemoryError::RoomFull { aged_out, .. } => assert_eq!(aged_out, 0, "nothing is aged yet"),
        other => panic!("expected RoomFull, got {other:?}"),
    }

    // With a cutoff after the old thought's last write, the old thought is
    // aged out of the count and the same edit lands, with nothing dropped.
    let landed = store
        .update_fact(&plain.address(), draw(&b, Some(cutoff)), &other_caller())
        .await
        .expect("the aged thought frees the slot")
        .written()
        .unwrap_or_else(|| panic!("the guard must not block an edit into a room with a free slot"));
    assert_eq!(landed.content, "the filter is in the hall");
    let after = store.recall(&bot).await.expect("recall ok");
    let old_read = after
        .iter()
        .find(|f| f.id == old.id)
        .expect("the aged thought is still there");
    assert_eq!(
        old_read.status,
        FactStatus::Active,
        "ageing must not archive a row: {old_read:?}"
    );

    // The room now nominally holds two. A third is refused, and the refusal
    // names the one thought it did not count.
    let second_plain = capture(
        store,
        NewFact::about(
            bot.clone(),
            "the furnace is in the cellar",
            date(2026, 7, 4),
        ),
    )
    .await;
    let refused = store
        .update_fact(
            &second_plain.address(),
            draw(&c, Some(cutoff)),
            &other_caller(),
        )
        .await
        .expect_err("the fresh thought still fills the one slot");
    match refused {
        MemoryError::RoomFull { aged_out, live, .. } => {
            assert_eq!(aged_out, 1, "the refusal says one thought was not counted");
            assert_eq!(live, 1, "the room as it stands is the one fresh thought");
        }
        other => panic!("expected RoomFull, got {other:?}"),
    }
}

/// 🚨 **A thought that has aged out of a full room cannot be touched back into
/// it.** Touching a quiet thought (a keep, or any edit) puts it inside the window
/// again, so it is weighed against the room as a new thought is: refused when the
/// room is full, naming the live thoughts and how many it left out of the count,
/// and landed when a slot is free. A thought that is still live is never judged:
/// keeping it in a full room is an ordinary edit. Without the last half, the
/// first passes on a store that refuses every edit to a full room.
pub async fn touching_an_aged_thought_into_a_full_room_is_refused(store: &LogMemory) {
    let bot = EntityId("bot:contract-keep-aged-room".into());
    let a = EntityId("thing:the-couch".into());
    let b = EntityId("thing:the-air-filter".into());
    let c = EntityId("thing:the-furnace".into());
    ensure(store, &bot).await;
    ensure(store, &a).await;
    ensure(store, &b).await;
    ensure(store, &c).await;

    capture(
        store,
        state(NewFact {
            fields: [(THOUGHT_CAPACITY.to_string(), "2".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(bot.clone(), "capacity is two", date(2026, 7, 1))
        }),
    )
    .await;
    let thought = |object: &EntityId, words: &str, aged_before| NewFact {
        edge: Some(Edge::new(EdgeShape::Connection, object.clone())),
        aged_before,
        ..NewFact::about(bot.clone(), words, date(2026, 7, 2))
    };
    let quiet = capture(store, thought(&a, "the couch needs a leg fixed", None)).await;
    // Everything written after this moment is inside the window.
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    let cutoff = jiff::Timestamp::now();
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    let first = capture(
        store,
        thought(&b, "the filter is in the hall", Some(cutoff)),
    )
    .await;
    let second = capture(
        store,
        thought(&c, "the furnace is in the cellar", Some(cutoff)),
    )
    .await;
    let touch = |aged_before| FactPatch {
        aged_before,
        session: Some("keeper".to_string()),
        ..Default::default()
    };

    // The room is full of live thoughts and the old one is outside the count.
    let refused = store
        .update_fact(&quiet.address(), touch(Some(cutoff)), &other_caller())
        .await
        .expect_err("a full room refuses the quiet thought back");
    match refused {
        MemoryError::RoomFull {
            live,
            capacity,
            aged_out,
            ..
        } => {
            assert_eq!(live, 2, "the room as it stands is the two live thoughts");
            assert_eq!(capacity, 2);
            assert_eq!(
                aged_out, 0,
                "the thought being touched is not its own neighbour"
            );
        }
        other => panic!("expected RoomFull, got {other:?}"),
    }

    // A live thought is never judged: keeping it in the full room lands.
    store
        .update_fact(&first.address(), touch(Some(cutoff)), &other_caller())
        .await
        .expect("a live thought is kept in a full room")
        .written()
        .expect("not blocked");

    // With a slot free the same touch lands, and nothing was archived by ageing.
    store
        .update_fact(
            &second.address(),
            FactPatch {
                status: Some(FactStatus::Archived),
                details: Some("the furnace was moved".into()),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect("a live thought is archived")
        .written()
        .expect("not blocked");
    store
        .update_fact(&quiet.address(), touch(Some(cutoff)), &other_caller())
        .await
        .expect("a free slot takes the quiet thought back")
        .written()
        .expect("not blocked");
    let after = store.recall(&bot).await.expect("recall ok");
    assert_eq!(
        after.iter().find(|f| f.id == quiet.id).map(|f| f.status),
        Some(FactStatus::Active),
        "the quiet thought was never archived"
    );
}

/// 🚨 **An archived thought stops occupying a slot the moment it is
/// archived** — proven on its own, not assumed from the status filter a
/// capacity check happens to also use. An ordinary `update_fact` archive,
/// with no drop involved at all, is what frees the slot here.
pub async fn an_archived_thought_frees_its_slot(store: &LogMemory) {
    let bot = EntityId("bot:contract-thought-archive".into());
    let a = EntityId("thing:jukebox".into());
    let b = EntityId("thing:battery".into());
    ensure(store, &bot).await;

    capture(
        store,
        state(NewFact {
            fields: [(THOUGHT_CAPACITY.to_string(), "1".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(bot.clone(), "capacity is one", date(2026, 8, 1))
        }),
    )
    .await;
    let only = capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, a.clone())),
            ..NewFact::about(bot.clone(), "the jukebox needs a needle", date(2026, 8, 2))
        },
    )
    .await;

    ensure(store, &b).await;
    store
        .capture(NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, b.clone())),
            ..NewFact::about(bot.clone(), "the kettle is descaling", date(2026, 8, 3))
        })
        .await
        .expect_err("the one slot is already taken");

    // Archived the ORDINARY way — no drop, no capacity write involved.
    edit(
        store,
        &only.address(),
        FactPatch {
            status: Some(FactStatus::Archived),
            details: Some("fixed".into()),
            ..Default::default()
        },
    )
    .await;

    // The slot is free now, with no drop named.
    let landed = capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, b.clone())),
            ..NewFact::about(bot.clone(), "the kettle is descaling", date(2026, 8, 3))
        },
    )
    .await;
    assert_eq!(landed.content, "the kettle is descaling");
}

/// 🚨 **A dropped thought's edge survives the drop under the pointer's
/// permanent id, not under whatever it was called at the moment of the
/// drop.** An edge's object is stored as the badge it wears, never the
/// handle it answers to today (rule 268) — that is what makes a later
/// rename harmless everywhere else, and archiving a thought through the
/// capacity gate is an ordinary write like any other and must keep the
/// same promise. The pointer is renamed TWICE: once before the drop, so a
/// naive fix that merely stores whatever the room happened to serve would
/// still show the right name by coincidence, and once after, which only a
/// genuinely permanent id survives.
pub async fn a_dropped_thoughts_edge_survives_the_pointers_own_rename(store: &LogMemory) {
    let bot = EntityId("bot:contract-thought-rename".into());
    let pointer_v1 = EntityId("thing:contract-thought-pointer-v1".into());
    let pointer_v2 = EntityId("thing:contract-thought-pointer-v2".into());
    let pointer_v3 = EntityId("thing:contract-thought-pointer-v3".into());
    let other = EntityId("thing:contract-thought-other-pointer".into());
    ensure(store, &bot).await;
    ensure(store, &pointer_v1).await;
    ensure(store, &other).await;

    capture(
        store,
        state(NewFact {
            fields: [(THOUGHT_CAPACITY.to_string(), "1".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(bot.clone(), "capacity is one", date(2026, 9, 1))
        }),
    )
    .await;
    let dropped = capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, pointer_v1.clone())),
            ..NewFact::about(bot.clone(), "the pointer needs attention", date(2026, 9, 2))
        },
    )
    .await;

    // Renamed BEFORE the drop — a fix that merely carried the room's own
    // served value forward would already show this name, coincidentally.
    store
        .rename_entity(
            &pointer_v1,
            &pointer_v2,
            None,
            date(2026, 9, 3),
            crate::memory::Override::none(),
            None,
        )
        .await
        .expect("rename ok")
        .written()
        .expect("the guard must not block the rename");

    store
        .capture(NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, other.clone())),
            drop: Some(dropped.address()),
            drop_because: Some("moved on".into()),
            ..NewFact::about(bot.clone(), "a second thought", date(2026, 9, 4))
        })
        .await
        .expect("capture should succeed")
        .written()
        .expect("the guard must not block a write that names a valid drop");

    // Renamed AGAIN, AFTER the drop — only a permanent id, never a handle
    // the drop happened to see, survives this one.
    store
        .rename_entity(
            &pointer_v2,
            &pointer_v3,
            None,
            date(2026, 9, 5),
            crate::memory::Override::none(),
            None,
        )
        .await
        .expect("rename ok")
        .written()
        .expect("the guard must not block the second rename");

    let after = store.recall(&bot).await.expect("recall ok");
    let archived = after
        .iter()
        .find(|f| f.id == dropped.id)
        .expect("the dropped thought is still there, archived");
    assert_eq!(archived.status, FactStatus::Archived, "{archived:?}");
    assert_eq!(
        archived.edge.as_ref().map(|e| &e.object),
        Some(&pointer_v3),
        "the dropped thought's own edge must resolve to the pointer's CURRENT name, through \
         both renames — not the name the drop happened to see: {archived:?}"
    );
}

/// 🚨 **Reading a bot's own thoughts must never touch one.** A thought is an
/// ordinary claim on a bot's own handle drawing a `connection` edge at its
/// pointer — no new field, no new shape. What a future aging pass needs is
/// that a claim's own write history (`claim_history`'s `written_at`, stamped
/// by the store at the append, never copied off the claim) tells a real
/// re-assertion from one that never happened — and that a READ can never be
/// mistaken for one. If a read ever re-stamped a claim, a boot that merely
/// looks at a bot's thoughts would touch all of them, nothing would ever age,
/// and the whole mechanism would be a no-op that looks like it works. This
/// reads the same claim's history twice, around two ordinary reads of the
/// bot, and asserts nothing about it moved — not the count of writes, not the
/// moment of the newest one.
pub async fn reading_a_bots_thoughts_never_touches_their_history(store: &LogMemory) {
    let bot = EntityId("bot:contract-thought-touch".into());
    let pointer = EntityId("thing:jukebox".into());
    let thought = capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, pointer.clone())),
            ..NewFact::about(
                bot.clone(),
                "the jukebox needs a new needle",
                date(2026, 7, 1),
            )
        },
    )
    .await;
    let address = thought.address();

    let before = store
        .claim_history(&address)
        .await
        .expect("the claim's history reads");

    // "Reading the room" — twice, the way a boot or a search would.
    store.recall(&bot).await.expect("recall ok");
    store.recall(&bot).await.expect("recall ok");

    let after = store
        .claim_history(&address)
        .await
        .expect("the claim's history reads");
    assert_eq!(
        after.len(),
        before.len(),
        "a read appended a write to a claim nobody asked to change: {after:?}"
    );
    assert_eq!(
        after.last().map(|w| w.written_at),
        before.last().map(|w| w.written_at),
        "a read moved the newest write's own moment, which only a real write may do: {after:?}"
    );
}

/// Every shape survives the trip, each with an object of the kind it requires.
pub async fn every_edge_shape_reads_back(store: &LogMemory) {
    let shapes = [
        (EdgeShape::Location, EntityKind::PLACE),
        (EdgeShape::Membership, EntityKind::ORG),
        (EdgeShape::Attendance, EntityKind::EVENT),
        (EdgeShape::About, EntityKind::TOPIC),
    ];
    for (shape, kind) in shapes {
        let subject = EntityId::person(format!("contract-shape-{shape}"));
        let object = EntityId::new(kind, format!("contract-object-{shape}"));
        let captured = capture(
            store,
            NewFact {
                edge: Some(Edge::new(shape, object.clone())),
                ..NewFact::about(
                    subject.clone(),
                    format!("a {shape} claim"),
                    date(2026, 7, 1),
                )
            },
        )
        .await;
        let seen = read_back(store, &subject, &captured.id).await;
        assert_eq!(
            seen.edge,
            Some(Edge::new(shape, object)),
            "the {shape} edge must read back"
        );
    }
}

/// Nothing was recorded for `subject`: either its page reads empty or the
/// entity never came to exist at all — both prove a refused write did not
/// land. (Recalling a nonexistent entity is a miss by contract, so a spec
/// probing a subject it never ensured accepts the miss as its proof.)
pub(super) async fn assert_nothing_recorded(store: &LogMemory, subject: &EntityId) {
    match store.recall(subject).await {
        Ok(facts) => assert!(facts.is_empty(), "nothing must be written: {facts:?}"),
        Err(MemoryError::UnknownEntity { .. }) => {}
        Err(other) => panic!("unexpected recall error: {other:?}"),
    }
}

/// An object of the wrong kind for its shape is refused outright, and the
/// fact does not land either — the edge is part of the write, not a garnish.
pub async fn a_wrong_kind_edge_object_is_refused(store: &LogMemory) {
    let subject = EntityId::person("person:contract-miskinded");
    let err = store
        .capture(NewFact {
            // A `location` must point at a place; this one points at a person.
            edge: Some(Edge::new(
                EdgeShape::Location,
                EntityId::person("person:contract-alpha"),
            )),
            ..NewFact::about(subject.clone(), "should never be stored", date(2026, 7, 1))
        })
        .await
        .expect_err("a wrong-kind edge object must be refused");
    assert!(matches!(err, MemoryError::InvalidEdge(_)), "got {err:?}");
    assert_nothing_recorded(store, &subject).await;
}

/// The **object is screened by the write guard exactly as a subject is.** A
/// typo'd object is where ask-across quietly rots: the edge points at a node
/// nobody else references, so the walk comes back empty and nothing looks
/// wrong. It comes back as candidates instead, and nothing is written.
pub async fn an_edge_object_is_screened_by_the_guard(store: &LogMemory) {
    let object = EntityId("place:contract-shelbyville".into());
    add(
        store,
        NewEntity::new(object.clone(), "Shelbyville", "user-named"),
    )
    .await;

    let subject = EntityId::person("person:contract-edge-guarded");
    // The subject faces the gate too, so it is provisioned first: this spec
    // is about the object, and the guard reports the first handle it stops.
    add(
        store,
        NewEntity::new(subject.clone(), "Edge Guarded", "user-named"),
    )
    .await;

    let typo = EntityId("place:contract-shelbyvlle".into());
    let outcome = store
        .capture(NewFact {
            edge: Some(Edge::new(EdgeShape::Location, typo.clone())),
            ..NewFact::about(subject.clone(), "should not land yet", date(2026, 7, 1))
        })
        .await
        .expect("the call itself succeeds; the guard answers in the result");
    let Guarded::Blocked {
        attempted,
        candidates,
    } = outcome
    else {
        panic!("a near-miss edge object must be reported");
    };
    assert_eq!(attempted, typo, "the guard names the handle it stopped");
    assert!(
        candidates.iter().any(|m| m.handle == object),
        "the guard must name the place it suspects: {candidates:?}"
    );
    assert_nothing_recorded(store, &subject).await;

    // Confirming the existing object is the ordinary path out.
    let landed = capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Location, object.clone())),
            ..NewFact::about(subject.clone(), "now it lands", date(2026, 7, 1))
        },
    )
    .await;
    assert_eq!(landed.edge.map(|e| e.object), Some(object));
}

/// **`update_fact` sets and clears a field, and the store keeps both
/// moves.**
///
/// A contract case rather than a domain one, because the claim is about
/// STORAGE: the patch is applied to a record in memory either way, and only
/// a real store can say that a cleared key left the rows under the fact
/// rather than lingering there to be read back on the next call.
pub async fn update_fact_sets_and_clears_a_field(store: &LogMemory) {
    let subject = EntityId::person("person:contract-field-edit");
    let captured = capture(
        store,
        NewFact {
            fields: [
                ("cost".to_string(), "40".to_string()),
                ("done_on".to_string(), "2026-04-18".to_string()),
            ]
            .into_iter()
            .collect(),
            ..NewFact::about(subject.clone(), "the annual service", date(2026, 7, 1))
        },
    )
    .await;

    let edited = edit(
        store,
        &captured.address(),
        FactPatch {
            fields: [("cost".to_string(), "45".to_string())]
                .into_iter()
                .collect(),
            clear_fields: vec!["done_on".to_string()],
            ..Default::default()
        },
    )
    .await;
    assert_eq!(
        edited.fields,
        [("cost".to_string(), "45".to_string())]
            .into_iter()
            .collect(),
        "the key named is rewritten and the key cleared is gone"
    );

    let seen = read_back(store, &subject, &captured.id).await;
    assert_eq!(
        seen.fields.get("cost").map(String::as_str),
        Some("45"),
        "the new value is on the read path"
    );
    assert!(
        !seen.fields.contains_key("done_on"),
        "…and the cleared key did not survive the store: {seen:?}"
    );
}

/// **A thing says when the store took in what it holds.** Each held key carries
/// the moment of the write holding its value, and the thing carries the newest
/// moment of any write on it.
///
/// A key rewritten later carries the later moment; a key left alone keeps the
/// first. A claim with no fields, a claim moved past, and an edit to the thing's
/// own row each move the newest moment and move no key's. A thing nobody wrote
/// a key on has no key ages, and a thing that does not exist is a miss and not
/// an empty answer.
pub async fn field_ages_say_when_each_key_was_taken_in_and_when_anything_was(store: &LogMemory) {
    let subject = EntityId::person("person:contract-ages");
    let first = capture(
        store,
        state(NewFact {
            fields: [
                ("colour".to_string(), "red".to_string()),
                ("size".to_string(), "big".to_string()),
            ]
            .into_iter()
            .collect(),
            ..NewFact::about(subject.clone(), "the first look", date(2026, 7, 1))
        }),
    )
    .await;
    let before = store
        .field_ages(&subject)
        .await
        .expect("a thing that exists has ages");
    let colour_then = *before.keys.get("colour").expect("colour was stamped");
    let size_then = *before.keys.get("size").expect("size was stamped");

    // A key rewritten later: the later moment. The other keeps the first.
    capture(
        store,
        state(NewFact {
            fields: [("colour".to_string(), "blue".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(subject.clone(), "repainted", date(2026, 7, 2))
        }),
    )
    .await;
    let after = store.field_ages(&subject).await.expect("ages read");
    assert!(
        after.keys["colour"] > colour_then,
        "the rewritten key kept its first moment: {after:?}"
    );
    assert_eq!(
        after.keys["size"], size_then,
        "a key nobody touched changed its moment: {after:?}"
    );
    let newest = after.newest.expect("the thing was written");
    assert!(newest >= after.keys["colour"], "{after:?}");

    // A claim with no fields moves the newest moment and no key's.
    capture(
        store,
        NewFact::about(
            subject.clone(),
            "nothing to do with the keys",
            date(2026, 7, 3),
        ),
    )
    .await;
    let plain = store.field_ages(&subject).await.expect("ages read");
    assert!(plain.newest > after.newest, "{plain:?}");
    assert_eq!(plain.keys, after.keys, "a plain claim moved a key");

    // A claim moved past still counts: the store learned something.
    edit(
        store,
        &first.address(),
        FactPatch {
            status: Some(FactStatus::Archived),
            ..Default::default()
        },
    )
    .await;
    let archived = store.field_ages(&subject).await.expect("ages read");
    assert!(archived.newest > plain.newest, "{archived:?}");

    // An edit to the thing's own row counts too.
    store
        .update_entity(
            &subject,
            EntityPatch {
                crm: Some("kanban:ages".into()),
                ..Default::default()
            },
        )
        .await
        .expect("the row is edited");
    let edited = store.field_ages(&subject).await.expect("ages read");
    assert!(edited.newest > archived.newest, "{edited:?}");

    // An edit that writes a claim sets its keys as a capture does: the key it
    // set takes the later moment. Read straight after an ages read, so a store
    // that serves ages from a cache has to have dropped it on this verb too.
    store
        .update_entity_with_claim(
            &subject,
            EntityPatch::default(),
            state(NewFact {
                fields: [("colour".to_string(), "green".to_string())]
                    .into_iter()
                    .collect(),
                ..NewFact::about(subject.clone(), "repainted again", date(2026, 7, 4))
            }),
        )
        .await
        .expect("the call answers")
        .written()
        .expect("nothing blocks it");
    let repainted = store.field_ages(&subject).await.expect("ages read");
    assert!(
        repainted.keys["colour"] > edited.keys["colour"],
        "the key the edit set kept its old moment: {repainted:?}"
    );
    assert!(repainted.newest > edited.newest, "{repainted:?}");

    // A thing with no keys has no key ages, and a thing that is not there is a
    // miss.
    let bare = EntityId::person("person:contract-blank-slate");
    add(
        store,
        NewEntity::new(bare.clone(), "Blank Slate", "user-named"),
    )
    .await;
    let none = store.field_ages(&bare).await.expect("a bare thing reads");
    assert!(none.keys.is_empty(), "{none:?}");
    let missing = store
        .field_ages(&EntityId::person("person:contract-never-made"))
        .await
        .expect_err("a thing nobody made is a miss");
    assert!(
        matches!(missing, MemoryError::UnknownEntity { .. }),
        "{missing:?}"
    );
}

/// **A thing is born with the engine's own records, in the act that makes it.** The
/// first claim carries a record beside it ([`NewFact::also_written`]); both land
/// with the thing, and the key the record sets reaches the thing while the caller's
/// claim carries none. The refusals: a record about another thing makes nothing, and
/// no write but a creation takes the list.
pub async fn a_creation_writes_the_records_beside_its_first_claim_in_one_act(store: &LogMemory) {
    let subject = EntityId::person("person:contract-alongside");
    let record = NewFact {
        fields: [("kept".to_string(), "by the engine".to_string())]
            .into_iter()
            .collect(),
        sets: ["kept".to_string()].into_iter().collect(),
        ..NewFact::about(subject.clone(), "the engine keeps this", date(2026, 7, 1))
    };
    let first = NewFact {
        also_written: vec![record.clone()],
        ..NewFact::about(
            subject.clone(),
            "the caller's first claim",
            date(2026, 7, 1),
        )
    };
    let landed = store
        .add_entity_with_first_claim(
            NewEntity::new(subject.clone(), "Contract Alongside", "user-named"),
            first,
        )
        .await
        .expect("the creation answers")
        .written()
        .expect("nothing blocks it");
    assert_eq!(landed.1.content, "the caller's first claim");
    let held = store.recall(&subject).await.expect("the thing reads");
    assert_eq!(
        held.len(),
        2,
        "the claim and the record both landed: {held:?}"
    );
    let callers = held
        .iter()
        .find(|fact| fact.content == "the caller's first claim")
        .expect("the caller's claim is there");
    assert!(
        !callers.fields.contains_key("kept"),
        "the caller's claim carries the record's key: {callers:?}"
    );
    let fields = store.fields(&subject).await.expect("the fields read");
    assert_eq!(
        fields.get("kept").map(String::as_str),
        Some("by the engine")
    );

    // A record about another thing makes nothing.
    let other = EntityId::person("person:contract-alongside-refused");
    let wrong = NewFact {
        also_written: vec![NewFact::about(
            subject.clone(),
            "not about it",
            date(2026, 7, 1),
        )],
        ..NewFact::about(other.clone(), "a claim", date(2026, 7, 1))
    };
    assert!(
        store
            .add_entity_with_first_claim(
                NewEntity::new(other.clone(), "Contract Alongside Refused", "user-named"),
                wrong,
            )
            .await
            .is_err()
    );
    assert!(
        matches!(
            store.recall(&other).await,
            Err(MemoryError::UnknownEntity { .. })
        ),
        "a refused creation made the thing"
    );

    // No write but a creation takes the list.
    let stray = NewFact {
        also_written: vec![record],
        ..NewFact::about(subject.clone(), "a capture with a list", date(2026, 7, 2))
    };
    assert!(
        matches!(store.capture(stray).await, Err(MemoryError::InvalidFact(_))),
        "a capture took records written in the same act"
    );
}

/// **A write of jojobot's own bookkeeping is no change of the thing.** The record
/// of the release notes a bot was told is written at start and rewritten at every
/// start that sends a note; if it counted, every bot would come back to defrag's
/// queue, and its `as_of` would move, at each deploy. Writing the record, and
/// rewriting it, leave the newest moment as it was. The pair: a claim of the
/// thing's own, written after the record, moves it.
pub async fn a_bookkeeping_write_is_no_change_of_the_thing(store: &LogMemory) {
    use crate::memory::RELEASE_NOTES_TOLD;
    use crate::memory::capacity::{ENGINE_RECORD, RELEASE_NOTES_RECORD};
    let subject = EntityId::person("person:contract-bookkept");
    capture(
        store,
        state(NewFact {
            fields: [("colour".to_string(), "red".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(subject.clone(), "the first look", date(2026, 7, 1))
        }),
    )
    .await;
    let before = store.field_ages(&subject).await.expect("ages read");
    let newest = before.newest.expect("the thing was written");

    // The record is written: no change.
    let ledger = capture(
        store,
        NewFact {
            fields: [
                (ENGINE_RECORD.to_string(), RELEASE_NOTES_RECORD.to_string()),
                (RELEASE_NOTES_TOLD.to_string(), "first".to_string()),
            ]
            .into_iter()
            .collect(),
            sets: [RELEASE_NOTES_TOLD.to_string()].into_iter().collect(),
            ..NewFact::about(
                subject.clone(),
                "what this thing was told",
                date(2026, 7, 2),
            )
        },
    )
    .await;
    let written = store.field_ages(&subject).await.expect("ages read");
    assert_eq!(
        written.newest,
        Some(newest),
        "writing the record counted: {written:?}"
    );

    // The record is rewritten: no change.
    edit(
        store,
        &ledger.address(),
        FactPatch {
            fields: [(RELEASE_NOTES_TOLD.to_string(), "first, second".to_string())]
                .into_iter()
                .collect(),
            sets: [RELEASE_NOTES_TOLD.to_string()].into_iter().collect(),
            ..Default::default()
        },
    )
    .await;
    let rewritten = store.field_ages(&subject).await.expect("ages read");
    assert_eq!(
        rewritten.newest,
        Some(newest),
        "rewriting the record counted: {rewritten:?}"
    );

    // The pair: a claim of the thing's own is a change.
    capture(
        store,
        NewFact::about(subject.clone(), "repainted", date(2026, 7, 3)),
    )
    .await;
    let changed = store.field_ages(&subject).await.expect("ages read");
    assert!(changed.newest > Some(newest), "{changed:?}");
}

/// **A key written a hundred times holds one value and counts a hundred.**
///
/// The two questions the substrate exists to answer with one body of data.
/// Nobody wants the hundred sittings when they ask what the count is now;
/// one time in a hundred they want every one of them, with its date and the
/// record it arrived in.
///
/// **The address is the thing and the key.** Every sitting here is a record
/// of its own with an id of its own, so a history hanging off a record's id
/// would return a hundred histories of length one — which is the same
/// firehose the caller already had, and counts nothing.
pub async fn a_key_written_many_times_holds_one_value_and_counts(store: &LogMemory) {
    let subject = EntityId::person("person:contract-counted");
    let key = "donuts_eaten";
    let written = 100;
    for nth in 1..=written {
        capture(
            store,
            state(NewFact {
                fields: [(key.to_string(), nth.to_string())].into_iter().collect(),
                ..NewFact::about(subject.clone(), format!("ate one, number {nth}"), {
                    date(2026, 7, 1)
                })
            }),
        )
        .await;
    }

    assert_eq!(
        store
            .fields(&subject)
            .await
            .expect("the fields of a thing should succeed")
            .get(key)
            .map(String::as_str),
        Some(written.to_string().as_str()),
        "the ordinary read is current truth: the newest write, and one value"
    );

    let history = store
        .history(&subject, key)
        .await
        .expect("history should succeed");
    assert_eq!(
        history.len(),
        written,
        "the count of the writes IS the answer to how many times"
    );
    assert_eq!(
        history.first().map(|w| w.value.as_deref()),
        Some(Some("1")),
        "oldest first: {:?}",
        history.first()
    );
    assert_eq!(
        history.last().map(|w| w.value.as_deref()),
        Some(Some(written.to_string().as_str())),
        "…and the newest last"
    );
    assert!(
        history
            .iter()
            .all(|w| w.recorded_at == date(2026, 7, 1) && w.status == FactStatus::Active),
        "every write says when it happened and what became of the record that carried it"
    );
    // Each write names the record it arrived in, and the addresses differ:
    // that is what makes the history worth having rather than a list of
    // values, and what proves the writes were not gathered off one row.
    let records: std::collections::BTreeSet<String> =
        history.iter().map(|w| w.fact.to_string()).collect();
    assert_eq!(
        records.len(),
        written,
        "each sitting is its own record and the history says which"
    );
}

/// **A key declared a counter reads back as the total of its writes, and
/// the writes are all still there.**
///
/// The declaration is what buys it, so this asserts the fold both ways in
/// one case: the counter adds, and an undeclared key written the same
/// number of times on the same thing still takes its newest write. A case
/// that only looked at the counter would pass on a store that sums every
/// number it holds.
///
/// It also reads the declaration back, because the fold travels through the
/// store's own type rows: a store that dropped the column would keep every
/// key on newest-wins and give no other sign of it.
pub async fn a_counter_totals_its_writes_and_keeps_them(store: &LogMemory) {
    let subject = EntityId::person("person:contract-totalled");
    store
        .declare_type(
            crate::memory::types::DeclaredType::new(
                "contract-snacking",
                vec![
                    crate::memory::types::Field::summing("donuts").needed(),
                    crate::memory::types::Field::required(
                        "mood",
                        crate::memory::types::ValueType::Text,
                    ),
                ],
            ),
            None,
        )
        .await
        .expect("declaring a type should succeed");
    assert_eq!(
        store
            .declared_types()
            .await
            .expect("the roster reads")
            .iter()
            .find(|t| t.name == "contract-snacking")
            .and_then(|t| t.field("donuts"))
            .map(|f| f.folds),
        Some(crate::memory::types::Fold::Sum),
        "the fold survives the store, or nothing below is about a counter"
    );

    for (nth, mood) in [(1, "hopeful"), (2, "content"), (3, "queasy")] {
        capture(
            store,
            state(NewFact {
                fields: [
                    ("donuts".to_string(), "1".to_string()),
                    ("mood".to_string(), mood.to_string()),
                ]
                .into_iter()
                .collect(),
                ..NewFact::about(
                    subject.clone(),
                    format!("a donut, number {nth}"),
                    date(2026, 7, 1),
                )
            }),
        )
        .await;
    }

    let held = store
        .fields(&subject)
        .await
        .expect("the fields of a thing should succeed");
    assert_eq!(
        held.get("donuts").map(String::as_str),
        Some("3"),
        "three writes of one add up: {held:?}"
    );
    assert_eq!(
        held.get("mood").map(String::as_str),
        Some("queasy"),
        "and the key nobody declared a counter takes its newest write: {held:?}"
    );

    let history = store
        .history(&subject, "donuts")
        .await
        .expect("history should succeed");
    assert_eq!(
        history
            .iter()
            .map(|w| w.value.as_deref())
            .collect::<Vec<_>>(),
        vec![Some("1"), Some("1"), Some("1")],
        "the projection adds them up and the substrate keeps each one: {history:?}"
    );
}

/// **An edit appends; the value it replaced stays readable.**
///
/// Fix-the-source is the surface — the record reads back changed, with no
/// second copy beside it — and underneath, the write that put the old value
/// there is still a write that happened. Both halves in one case: the
/// projection alone passes on a store that overwrites, and the history
/// alone passes on one that never projects.
pub async fn an_edit_appends_and_the_value_it_replaced_stays_in_the_history(store: &LogMemory) {
    let subject = EntityId::person("person:contract-appended");
    let captured = capture(
        store,
        state(NewFact {
            fields: [("cost".to_string(), "40".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(subject.clone(), "the annual service", date(2026, 4, 18))
        }),
    )
    .await;
    edit(
        store,
        &captured.address(),
        state_patch(FactPatch {
            fields: [("cost".to_string(), "45".to_string())]
                .into_iter()
                .collect(),
            ..Default::default()
        }),
    )
    .await;

    let seen = read_back(store, &subject, &captured.id).await;
    assert_eq!(
        seen.fields.get("cost").map(String::as_str),
        Some("45"),
        "the record reads back edited, which is the surface"
    );

    let history = store
        .history(&subject, "cost")
        .await
        .expect("history should succeed");
    assert_eq!(
        history
            .iter()
            .map(|w| w.value.as_deref())
            .collect::<Vec<_>>(),
        vec![Some("40"), Some("45")],
        "both writes are there, oldest first: {history:?}"
    );
    assert!(
        history.iter().all(|w| w.fact == captured.address()),
        "an edit is a write on the record it edited"
    );
}

/// **Clearing a key is a write, not a removal.**
///
/// The key stops being current — the record reads back without it — and the
/// writes that put it there are still in its history, with the clear itself
/// recorded as the write that took it off. Nothing is deleted from the
/// substrate, which is the same one-way rule retraction runs on.
pub async fn clearing_a_key_leaves_its_writes_behind(store: &LogMemory) {
    let subject = EntityId::person("person:contract-cleared");
    let captured = capture(
        store,
        state(NewFact {
            fields: [("done_on".to_string(), "2026-04-18".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(subject.clone(), "the annual service", date(2026, 4, 18))
        }),
    )
    .await;
    edit(
        store,
        &captured.address(),
        FactPatch {
            clear_fields: vec!["done_on".to_string()],
            ..Default::default()
        },
    )
    .await;

    let seen = read_back(store, &subject, &captured.id).await;
    assert!(
        !seen.fields.contains_key("done_on"),
        "the cleared key is not current truth any more: {seen:?}"
    );
    let history = store
        .history(&subject, "done_on")
        .await
        .expect("history should succeed");
    assert_eq!(
        history
            .iter()
            .map(|w| w.value.as_deref())
            .collect::<Vec<_>>(),
        vec![Some("2026-04-18"), None],
        "the write that set it and the write that took it off, in that order: {history:?}"
    );
}

/// 🚨 **A correction leaves what it replaced readable, and a claim nobody
/// corrected has ONE write.**
///
/// Edit-in-place is the surface: the record reads back changed, with no
/// second copy beside it. Underneath, every write of the claim is kept, so
/// a session can tell a claim nobody ever made from one somebody made and
/// corrected.
///
/// ⚠️ **The negative is what gives it meaning.** A store that returned a
/// chain for everything would satisfy the positive and say nothing, and it
/// is what a reader would meet on every claim they ever looked at.
///
/// **The whole claim is versioned, not its words.** A correction that
/// promotes a guess to the operator's own word is a write like any other,
/// so the provenance of the earlier write is asserted here too.
pub async fn a_correction_keeps_what_the_claim_used_to_say(store: &LogMemory) {
    let subject = EntityId::person("person:contract-corrected");
    let corrected = capture(
        store,
        NewFact {
            provenance: Provenance::Inference,
            ..NewFact::about(subject.clone(), "was at the fair", date(2026, 4, 18))
        },
    )
    .await;
    let untouched = capture(
        store,
        NewFact::about(subject.clone(), "walked home afterwards", date(2026, 4, 18)),
    )
    .await;

    store
        .update_fact(
            &corrected.address(),
            FactPatch {
                content: Some("was never at the fair".into()),
                // The operator's own word, so the correction promotes the
                // claim — which is the second thing a write versions.
                provenance: Some(Provenance::Testimony),
                confirmed_by_user: true,
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect("update_fact should succeed")
        .written()
        .expect("the guard waves it through");

    let chain = store
        .claim_history(&corrected.address())
        .await
        .expect("claim_history should succeed");
    assert_eq!(
        chain
            .iter()
            .map(|write| write.content.as_str())
            .collect::<Vec<_>>(),
        vec!["was at the fair", "was never at the fair"],
        "oldest first: the words the correction replaced are gone: {chain:?}"
    );
    assert_eq!(
        chain.iter().map(|write| write.ordinal).collect::<Vec<_>>(),
        vec![1, 2],
        "the order is what the substrate knows in place of a moment: {chain:?}"
    );
    assert_eq!(
        chain
            .iter()
            .map(|write| write.provenance)
            .collect::<Vec<_>>(),
        vec![Provenance::Inference, Provenance::Testimony],
        "the whole claim is versioned, so a promoted guess reads as one: {chain:?}"
    );

    // **The claim itself is what its newest write says**, which is the
    // half that keeps the surface edit-in-place.
    let read = store
        .recall(&subject)
        .await
        .expect("recall should succeed")
        .into_iter()
        .find(|f| f.id == corrected.id)
        .expect("the corrected claim is still there");
    assert_eq!(read.content, "was never at the fair");

    // ⚠️ **The negative.**
    let alone = store
        .claim_history(&untouched.address())
        .await
        .expect("claim_history should succeed");
    assert_eq!(
        alone.len(),
        1,
        "a claim nobody corrected carries a chain, so every claim a reader meets would:              {alone:?}"
    );
    assert_eq!(alone[0].content, "walked home afterwards");
}

/// 🚨 **Each write of a claim records the moment IT happened.**
///
/// Every write row used to copy the claim's own first-recorded moment, so
/// a claim corrected three times reported three writes at one instant.
/// The history is readable now, and a reader takes a field at face value:
/// it read as *these happened at once*, which is false, where saying
/// nothing would have been true. **A wrong field is worse than an absent
/// one.**
///
/// ⚠️ **The negative is load-bearing**: the claim's own first-recorded
/// moment is NOT disturbed by a later write. A caller asking when jojobot
/// took a record in is asking a real question, and this must not answer it
/// with the day somebody corrected the wording.
pub async fn each_write_of_a_claim_records_its_own_moment(store: &LogMemory) {
    let subject = EntityId::person("person:contract-stamped");
    let claim = capture(
        store,
        NewFact::about(subject.clone(), "was at the fair", date(2026, 4, 18)),
    )
    .await;
    let taken_in = claim
        .inserted_at
        .expect("a store stamps when it took the record in");

    store
        .update_fact(
            &claim.address(),
            FactPatch {
                content: Some("was never at the fair".into()),
                provenance: Some(Provenance::Inference),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect("update_fact should succeed")
        .written()
        .expect("the guard waves it through");

    let chain = store
        .claim_history(&claim.address())
        .await
        .expect("claim_history should succeed");
    let moments: Vec<_> = chain.iter().map(|write| write.written_at).collect();
    assert!(
        moments.iter().all(Option::is_some),
        "a write does not say when it happened: {chain:?}"
    );
    assert!(
        moments[0] < moments[1],
        "both writes report one moment, so a chain reads as corrections made at once: \
         {chain:?}"
    );

    // ⚠️ **The claim's own moment is untouched.** It says when jojobot took
    // the record in, and a correction is not that.
    let read = store
        .recall(&subject)
        .await
        .expect("recall should succeed")
        .into_iter()
        .find(|f| f.id == claim.id)
        .expect("the claim is still there");
    assert_eq!(
        read.inserted_at,
        Some(taken_in),
        "the edit re-stamped when jojobot first took the record in",
    );
}

/// **A record nobody wrote is a miss, and a handle nobody created is an
/// entity miss** — the two nothings, and the positive they rest on.
///
/// A claim that stands has at least one write, so there is no such thing
/// here as a record with an empty chain: an empty answer would be a store
/// whose substrate was never filled, and reporting it as "this record says
/// nothing" would hide that.
pub async fn claim_history_of_no_record_is_a_miss_and_of_no_entity_is_an_entity_miss(
    store: &LogMemory,
) {
    let subject = EntityId::person("person:contract-chainless");
    let written = capture(
        store,
        NewFact::about(subject.clone(), "was at the yard", date(2026, 4, 18)),
    )
    .await;
    assert_eq!(
        store
            .claim_history(&written.address())
            .await
            .expect("claim_history should succeed")
            .len(),
        1,
        "the record that was written comes back — the positive the absences rest on"
    );

    let no_record = store
        .claim_history(&FactAddress::new(subject.clone(), FactId("f404".into())))
        .await;
    assert!(
        matches!(no_record, Err(MemoryError::UnknownFact { .. })),
        "a record nobody wrote is a miss, exactly as an edit of one answers: {no_record:?}"
    );
    let no_entity = store
        .claim_history(&FactAddress::new(
            EntityId::person("person:contract-no-such-chain"),
            FactId("f1".into()),
        ))
        .await;
    assert!(
        matches!(no_entity, Err(MemoryError::UnknownEntity { .. })),
        "a handle that names nothing is an entity miss, not a record one: {no_entity:?}"
    );
}

/// **A key nobody wrote is an empty history; an entity nobody created is a
/// miss.**
///
/// The two nothings a caller has to tell apart, and the positive they rest
/// on: an empty list means the thing is there and nothing was recorded
/// under that key, which is a different instruction from "that handle is
/// wrong".
pub async fn history_of_an_unwritten_key_is_empty_and_of_no_entity_is_a_miss(store: &LogMemory) {
    let subject = EntityId::person("person:contract-unwritten");
    capture(
        store,
        state(NewFact {
            fields: [("weight".to_string(), "11".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(subject.clone(), "weighed at the yard", date(2026, 4, 18))
        }),
    )
    .await;

    assert_eq!(
        store
            .history(&subject, "weight")
            .await
            .expect("history should succeed")
            .len(),
        1,
        "the key that was written comes back — the positive the absences rest on"
    );
    assert!(
        store
            .history(&subject, "height")
            .await
            .expect("a key nobody wrote is an answer, not a failure")
            .is_empty(),
        "nothing was recorded under that key, and the thing is still there"
    );
    let missed = store
        .history(&EntityId::person("person:contract-no-such"), "weight")
        .await;
    assert!(
        matches!(missed, Err(MemoryError::UnknownEntity { .. })),
        "a handle that names nothing is a miss, exactly as recall answers one: {missed:?}"
    );
}

/// `update_fact` attaches an edge to a fact that didn't have one — the
/// day-to-day path for an edge realized after the fact was captured.
pub async fn update_fact_attaches_an_edge(store: &LogMemory) {
    let subject = EntityId::person("person:contract-edge-later");
    let captured = capture(
        store,
        NewFact::about(subject.clone(), "was at the festival", date(2026, 7, 1)),
    )
    .await;
    assert_eq!(captured.edge, None);

    let edge = Edge::new(
        EdgeShape::Attendance,
        EntityId("event:contract-krusty-fest".into()),
    );
    let updated = edit(
        store,
        &captured.address(),
        FactPatch {
            edge: Some(edge.clone()),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(updated.edge.as_ref(), Some(&edge));
    assert_eq!(
        read_back(store, &subject, &captured.id).await.edge.as_ref(),
        Some(&edge),
        "the attached edge must be on the read path"
    );
}

/// **A record's fields survive capture through any store, and no label is
/// asked for.**
///
/// Every other spec for these fields in this workspace runs against
/// something that holds the record in memory, so all of them can pass while
/// the one store production actually writes to drops the bag on the floor.
/// That is not hypothetical: it is what the Outline adapter did — it built
/// its stored fact field by field and left the bag out, so a capture
/// answered with a record it had not written and a restart read back a
/// record with no fields.
///
/// **The read-back guard cannot catch this one**, which is why it needs a
/// spec of its own. Read-back compares what came back against what the
/// adapter *believed* it stored, so a write that drops the fields on both
/// halves passes its own invariant. The
/// comparison a dropped field cannot survive is against the CALLER's
/// record, and this is the only place that comparison is made.
pub async fn a_records_fields_survive_capture(store: &LogMemory) {
    let subject = EntityId::person("person:contract-evented");
    let touched = EntityId("place:contract-kiln-yard".into());
    ensure(store, &touched).await;

    let recorded: std::collections::BTreeMap<String, String> = [
        ("mood".to_string(), "delighted".to_string()),
        // A key no build has ever heard of, because the promise is that an
        // unknown field is kept as written rather than that known fields
        // survive.
        (
            "a-field-from-a-later-build".to_string(),
            "and its value".to_string(),
        ),
        // **The punctuation battery, and it is not decoration.** Every
        // character below was mangled by a real store at some point in this
        // record's short life: a space and an `=`, which a store rewrote
        // when it re-serialized the escapes around them, and a `~`, in
        // front of which a store INSERTED an escape of its own. A fake that
        // stores bytes verbatim finds none of this, which is why the battery
        // rides in the shared contract rather than in an adapter's own
        // tests.
        (
            "punctuation".to_string(),
            "a = b, c~d, <e> & \"f\" — 100% ünïcode".to_string(),
        ),
        // **The longest key a caller may write, and that is not
        // decoration.** A key crosses to a store as a column value, and
        // the column carrying it is part of a primary key — so keys do not
        // all cost the same, and a store that holds a short one can refuse
        // a long one on the write. A case that picks a short key answers
        // for short keys only. The fake keeps a map in memory and has no
        // cell to overflow, so it answers the same either way: only a
        // store can answer for this, which is why the key rides in the
        // contract both stores run.
        ("k".repeat(MAX_KEY_CHARS), "at the limit".to_string()),
    ]
    .into_iter()
    .collect();
    let captured = capture(
        store,
        NewFact {
            fields: recorded.clone(),
            refs: vec![touched.clone()],
            ..NewFact::about(
                subject.clone(),
                "the kiln was finally lit",
                date(2026, 7, 2),
            )
        },
    )
    .await;
    assert_eq!(
        captured.fields, recorded,
        "capture answered with fields it did not store"
    );

    let seen = read_back(store, &subject, &captured.id).await;
    assert_eq!(
        seen, captured,
        "the fields must survive read-back byte-identical"
    );
    assert_eq!(
        seen.fields, recorded,
        "…and they are what a later reader takes off the record"
    );
    assert_eq!(
        seen.refs,
        vec![touched],
        "the unnamed references survive with them"
    );
}

/// **An event's refs name entities, so the guard screens them too.**
///
/// The rule is not about edges, it is about naming: nothing a write
/// mentions is brought into being — or waved through unrecognized — as a
/// side effect of mentioning it. A store that screened the subject and the
/// edge object but not the refs would make the open hatch the one door on
/// this surface where naming a stranger is free, and the hatch is ungated
/// on its TYPE precisely so that everything else about it stays strict.
///
/// And it takes the whole write with it: a record is one write, so a ref
/// that cannot be resolved leaves no half-recorded fact behind.
pub async fn a_records_ref_is_screened_by_the_guard(store: &LogMemory) {
    let subject = EntityId::person("person:contract-ref-guarded");
    ensure(store, &subject).await;
    let stranger = EntityId::person("person:contract-nobody-created-this");

    let outcome = store
        .capture(NewFact {
            refs: vec![stranger.clone()],
            ..NewFact::about(subject.clone(), "should not land", date(2026, 7, 2))
        })
        .await
        .expect("the call itself succeeds; the guard answers in the result");
    let Guarded::Blocked { attempted, .. } = outcome else {
        panic!("a ref naming an entity nobody created must be blocked");
    };
    assert_eq!(attempted, stranger, "the guard names the handle it stopped");
    assert_nothing_recorded(store, &subject).await;
}

/// **The key jojobot writes itself is refused to a caller, not silently
/// eaten.**
///
/// `retracts` names the row a retraction takes back, and jojobot is the
/// only writer of it: a caller able to write that key could mark somebody
/// else's record taken back without going through the verb that decides
/// whether it may be.
///
/// **The spec belongs in the shared contract because the refusal is the
/// domain's**, so both stores answer for it: a rule one store enforces and
/// the other does not is a rule that holds until somebody switches stores.
pub async fn a_reserved_field_key_is_refused(store: &LogMemory) {
    let subject = EntityId::person("person:contract-reserved-key");
    ensure(store, &subject).await;

    let outcome = store
        .capture(NewFact {
            fields: [(
                "retracts".to_string(),
                "person:contract-someone-else#f1".to_string(),
            )]
            .into_iter()
            .collect(),
            ..NewFact::about(subject.clone(), "it happened", date(2026, 7, 3))
        })
        .await;
    assert!(
        matches!(outcome, Err(MemoryError::InvalidFact(_))),
        "a field named `retracts` must be refused rather than forging the marker \
         that says a record was taken back: {outcome:?}"
    );

    // **The refusal is served to the caller verbatim, so it teaches
    // whatever it says.** A record is a claim; whether this store keeps one
    // as a line in a table is the store's business and a word that stops
    // being true the day the product underneath is swapped. An agent taught
    // it has to unlearn a model rather than read a new sentence.
    let said = outcome.expect_err("refused above").to_string();
    assert!(
        said.contains("retracts"),
        "the refusal names the key it stopped, or the caller cannot act on it: {said}"
    );
    let word = |needle: &str| {
        said.split(|c: char| !c.is_alphanumeric())
            .any(|w| w.eq_ignore_ascii_case(needle))
    };
    assert!(
        !(word("row") || word("rows")),
        "the refusal calls the thing taken back a row, which is this store's furniture \
         rather than what a caller holds: {said}"
    );
    // **The noun on the thing taken back, not merely somewhere in the
    // sentence.** The refusal opens by saying what a record's fields are,
    // so a needle anywhere in the text is satisfied by that opening and
    // stays green while the clause at issue says anything at all — the fix
    // here is never deletion.
    assert!(
        said.contains("names the record"),
        "…and what the key names is a record, said where it is named: dropping the noun \
         costs the caller the only sentence that says what the key holds: {said}"
    );

    // …and the ordinary keys beside it are untouched, `type` and `ref`
    // included: those words belong to the edge grammar, not to a record's
    // own fields.
    let landed = capture(
        store,
        NewFact {
            fields: [
                ("kind".to_string(), "a value".to_string()),
                ("type".to_string(), "another".to_string()),
                ("ref".to_string(), "a third".to_string()),
            ]
            .into_iter()
            .collect(),
            ..NewFact::about(subject.clone(), "it happened later", date(2026, 7, 4))
        },
    )
    .await;
    assert_eq!(
        landed.fields.get("kind").map(String::as_str),
        Some("a value")
    );
    assert_eq!(
        landed.fields.get("type").map(String::as_str),
        Some("another")
    );
    assert_eq!(
        landed.fields.get("ref").map(String::as_str),
        Some("a third")
    );
}

/// **Retraction: the record stays, marked, and the reason lands beside
/// it.** Nothing is removed — that is the no-delete rule, and it is what
/// makes this different from every store where taking something back means
/// losing the evidence that it was ever said.
pub async fn retracting_a_record_marks_it_and_records_why(store: &LogMemory) {
    let subject = EntityId::person("person:contract-retracted");
    let event = capture(
        store,
        NewFact::about(subject.clone(), "moved to the 14th", date(2026, 7, 3)),
    )
    .await;

    let taken_back = store
        .retract(
            &event.address(),
            Some("it was rebooked twice"),
            date(2026, 7, 4),
            &other_caller(),
            None,
        )
        .await
        .expect("retracting a record should succeed");

    // The row it names: same id, same words, same place.
    assert_eq!(taken_back.retracted.id, event.id);
    assert_eq!(taken_back.retracted.content, event.content);
    assert_eq!(taken_back.retracted.fields, event.fields);
    assert_eq!(
        taken_back.retracted.status,
        FactStatus::Archived,
        "the row is marked rather than removed"
    );

    // And the account of why, as a record of its own.
    assert_eq!(taken_back.record.content, "it was rebooked twice");
    assert_eq!(taken_back.record.recorded_at, date(2026, 7, 4));
    assert_eq!(
        taken_back.record.retracts(),
        Some(event.address().to_string().as_str()),
        "the retraction names what it takes back, or the two are not one story"
    );

    // Both are on the read path, which is what makes any of it durable.
    let seen = read_back(store, &subject, &event.id).await;
    assert_eq!(seen.status, FactStatus::Archived);
    assert_eq!(
        seen.content, event.content,
        "the words are untouched: it is marked, not edited"
    );
    let account = read_back(store, &subject, &taken_back.record.id).await;
    assert_eq!(account, taken_back.record);
}

/// **A retraction with no reason still records the act, and says the
/// reason is missing rather than inventing one.**
///
/// The reason is optional and a row still has to carry content, so the
/// absent case writes a sentence either way. The risk it leaves behind is that the sentence is jojobot's
/// and not a caller's: it must state only what happened and that nobody
/// said why, because a plausible-sounding reason here would be
/// indistinguishable later from one somebody actually gave.
pub async fn a_retraction_needs_no_reason(store: &LogMemory) {
    let subject = EntityId::person("person:contract-unreasoned");
    let event = capture(
        store,
        NewFact::about(subject.clone(), "it happened", date(2026, 7, 3)),
    )
    .await;

    let taken_back = store
        .retract(
            &event.address(),
            None,
            date(2026, 7, 4),
            &other_caller(),
            None,
        )
        .await
        .expect("a retraction without a reason is still a retraction");

    // The act landed in full: the row is marked and the account is a real
    // record, linked, dated, and on the read path like any other.
    assert_eq!(taken_back.retracted.status, FactStatus::Archived);
    assert_eq!(
        taken_back.record.retracts(),
        Some(event.address().to_string().as_str()),
    );
    assert_eq!(
        read_back(store, &subject, &taken_back.record.id).await,
        taken_back.record,
    );

    // And the content says the reason is absent — it does not stand in for
    // one. Asserted as the two things a later reader needs to be able to
    // tell apart, rather than as an exact string nobody may reword.
    let content = taken_back.record.content.to_lowercase();
    assert!(
        content.contains("retracted"),
        "the record has to say what happened: {content:?}"
    );
    assert!(
        content.contains("no reason"),
        "…and that nobody gave a reason, rather than supplying one: {content:?}"
    );
}

/// **One-way, and the three ways of asking for the reverse are all
/// refused.** Retracting twice, retracting the retraction, and editing the
/// status back are the same wish wearing three faces — so no single one of
/// them is the whole test.
pub async fn a_retraction_is_one_way(store: &LogMemory) {
    let subject = EntityId::person("person:contract-oneway");
    let event = capture(
        store,
        NewFact::about(subject.clone(), "it happened", date(2026, 7, 3)),
    )
    .await;
    let taken_back = store
        .retract(
            &event.address(),
            Some("it did not, in fact"),
            date(2026, 7, 4),
            &other_caller(),
            None,
        )
        .await
        .expect("the first retraction lands");

    let again = store
        .retract(
            &event.address(),
            Some("again"),
            date(2026, 7, 5),
            &other_caller(),
            None,
        )
        .await;
    // **Refused as already-done, never as impossible.** The caller asked
    // for a state jojobot is holding: an answer that says the retraction
    // did not happen and cannot happen is false about the record and about
    // what to do next.
    assert!(
        matches!(again, Err(MemoryError::AlreadyRetracted { .. })),
        "a second retraction is refused because it is already so: {again:?}"
    );

    let the_record = store
        .retract(
            &taken_back.record.address(),
            Some("undo"),
            date(2026, 7, 5),
            &other_caller(),
            None,
        )
        .await;
    assert!(
        matches!(the_record, Err(MemoryError::NotRetractable { .. })),
        "a retraction is not itself retractable: {the_record:?}"
    );

    // The edit path is the third face, and the one a caller reaches for
    // without meaning anything by it.
    let edited = store
        .update_fact(
            &event.address(),
            FactPatch {
                status: Some(FactStatus::Active),
                ..Default::default()
            },
            &other_caller(),
        )
        .await;
    assert!(
        matches!(edited, Err(MemoryError::NotRetractable { .. })),
        "a retracted row is not editable back to active: {edited:?}"
    );
    assert_eq!(
        read_back(store, &subject, &event.id).await.status,
        FactStatus::Archived,
        "and none of the three moved it"
    );
}

/// **The marker is machinery, and machinery is not one of the thing's
/// properties.**
///
/// A retraction account is an active record, so its writes fold like any
/// other's — and the key it carries is the one no caller may write. Folded
/// into the dense row it reads as the thing's own property: an agent is
/// told that what this thing IS is a fact address, the operator's page
/// renders it under what the thing is, and the index takes a posting for
/// it.
///
/// The record keeps it. That is where the marker means something, and
/// [`Fact::is_retraction`] is read off it.
pub async fn the_retraction_marker_is_not_one_of_the_things_fields(store: &LogMemory) {
    let subject = EntityId("thing:contract-marker-not-a-field".into());
    let claim = capture(
        store,
        state(NewFact {
            fields: [("cost".to_string(), "40".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(subject.clone(), "bought at the counter", date(2026, 4, 18))
        }),
    )
    .await;
    assert_eq!(
        thing_fields(store, &subject).await.get("cost"),
        Some(&"40".to_string()),
        "the setup has to have landed, or what is asserted below passes on nothing"
    );

    let taken_back = store
        .retract(
            &claim.address(),
            Some("the receipt said otherwise"),
            date(2026, 4, 19),
            &other_caller(),
            None,
        )
        .await
        .expect("retracting the claim should succeed");

    let held = thing_fields(store, &subject).await;
    assert!(
        !held.contains_key(RETRACTS),
        "the key jojobot writes to mark a record taken back is not a property of the \
         thing: {held:?}"
    );
    assert!(
        !held.contains_key("cost"),
        "…and the retracted claim's own key went with it: {held:?}"
    );

    // The other half: it did not leave the record, which is the only place
    // it ever meant anything.
    let account = read_back(store, &subject, &taken_back.record.id).await;
    assert_eq!(
        account.retracts(),
        Some(claim.address().to_string().as_str()),
        "the account still names what it took back"
    );
    assert!(
        account.is_retraction(),
        "…and still reads as a retraction: {account:?}"
    );
}

/// **Taking the marker off is refused the way writing it is.**
///
/// The set path screens the reserved key so the marker cannot be forged.
/// The clear path is the same key on the same rail: an edit that removes it
/// makes [`Fact::is_retraction`] answer false, which lets the account be
/// retracted — the reversal the one-way rule exists to forbid — and takes
/// away the only machine-readable link from the marked row to its account.
///
/// **The refusal is one move, not a lockout.** The account is an ordinary
/// record otherwise, and the repairs any record gets still reach it.
pub async fn clearing_the_retraction_marker_is_refused(store: &LogMemory) {
    let subject = EntityId::person("person:contract-clear-marker");
    let event = capture(
        store,
        NewFact::about(subject.clone(), "it happened", date(2026, 7, 3)),
    )
    .await;
    let taken_back = store
        .retract(
            &event.address(),
            Some("it did not, in fact"),
            date(2026, 7, 4),
            &other_caller(),
            None,
        )
        .await
        .expect("the retraction lands");
    let account = taken_back.record.address();

    let refused = store
        .update_fact(
            &account,
            FactPatch {
                clear_fields: vec![RETRACTS.to_string()],
                ..Default::default()
            },
            &other_caller(),
        )
        .await;
    assert!(
        matches!(refused, Err(MemoryError::InvalidFact(_))),
        "clearing the reserved key must be refused as hard as writing it: {refused:?}"
    );

    // **The refusal is served verbatim, so it teaches whatever it says** —
    // the same pin the set path carries, because both are text an agent
    // reads and acts on. Read once and asserted on both halves at once: the
    // key it stopped, which is what says this refusal and not some other
    // error came back, and the way out, without which a caller holding a
    // retraction it regrets has nowhere to go but a second attempt at the
    // move that was just refused.
    let said = refused.expect_err("refused above").to_string();
    assert!(
        said.contains(RETRACTS),
        "the refusal names the key it stopped, or the caller cannot tell which \
         refusal this is: {said}"
    );
    assert!(
        said.contains("capture what is so now as a new record"),
        "…and it hands back the move that IS allowed — a new record saying what is \
         so — because the one it refused is the only one a caller would try next: {said}"
    );

    // And nothing moved: the account is still a retraction, so the row it
    // took back is still linked to it and it is still not retractable.
    let still = read_back(store, &subject, &taken_back.record.id).await;
    assert_eq!(
        still.retracts(),
        Some(event.address().to_string().as_str()),
        "the refused edit wrote nothing"
    );
    let reversal = store
        .retract(
            &account,
            Some("undo"),
            date(2026, 7, 5),
            &other_caller(),
            None,
        )
        .await;
    assert!(
        matches!(reversal, Err(MemoryError::NotRetractable { .. })),
        "a retraction of a retraction stays refused: {reversal:?}"
    );

    // The floor rule's other half: the screen refuses the one move, not the
    // record. An ordinary key on the account is set and cleared as usual.
    edit(
        store,
        &account,
        FactPatch {
            fields: [("filed_by".to_string(), "the desk".to_string())]
                .into_iter()
                .collect(),
            ..Default::default()
        },
    )
    .await;
    let repaired = edit(
        store,
        &account,
        FactPatch {
            clear_fields: vec!["filed_by".to_string()],
            ..Default::default()
        },
    )
    .await;
    assert!(
        !repaired.fields.contains_key("filed_by"),
        "an ordinary key on a retraction account is still the caller's to clear: {repaired:?}"
    );
    assert!(
        repaired.is_retraction(),
        "…and the repair left the marker where it was: {repaired:?}"
    );
}

/// An address naming nothing is the same miss an edit's is — never a new
/// record, and never a silent success.
pub async fn retracting_an_unknown_address_never_writes(store: &LogMemory) {
    let subject = EntityId::person("person:contract-retract-miss");
    ensure(store, &subject).await;
    let missed = FactAddress::new(subject.clone(), FactId("f404".into()));

    let refused = store
        .retract(
            &missed,
            Some("nothing here"),
            date(2026, 7, 4),
            &other_caller(),
            None,
        )
        .await;
    assert!(
        matches!(refused, Err(MemoryError::UnknownFact { .. })),
        "a missed address is a miss, not a create: {refused:?}"
    );
    assert!(
        !store
            .recall(&subject)
            .await
            .expect("recall should succeed")
            .iter()
            .any(|f| f.id == missed.local),
        "nothing was written at the address that missed"
    );
}
