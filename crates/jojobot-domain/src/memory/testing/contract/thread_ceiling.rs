//! **Who may set a thread's ceiling, proven against any [`Memory`] adapter.**
//!
//! A thread is a container, and a ceiling is only a ceiling if raising it costs
//! the bots it binds something other than asking. The bots a thread's ceiling
//! binds are the ones that have written a thought into it: a claim on the bot
//! that draws a `connection` edge at the thread, whatever has become of the
//! claim since. Such a bot never changes the ceiling. A bot above one of them on
//! the chart does, and a bot on another chart does not.
//!
//! A bot's own ceiling stays what it was: any different identity may write it.
//! Every refusal here sits beside the same write made where it is allowed, so a
//! store that refused every write of the key would not pass.

use super::support::{capture, ensure, state, state_patch};
use super::*;
use crate::memory::testing::LogMemory;
use crate::memory::{Edge, EdgeShape, THOUGHT_AGES_AFTER_RUNS, THOUGHT_CAPACITY};

/// **The ceiling of a thread is set above the bots that write into it.**
pub async fn a_threads_ceiling_is_set_only_above_the_bots_that_write_into_it(store: &LogMemory) {
    the_key_is_set_only_above_the_bots_that_write_into_the_thread(
        store,
        THOUGHT_CAPACITY,
        [
            "thread:contract-ceiling-line",
            "thread:contract-ceiling-unwritten",
            "bot:contract-ceiling-writer",
            "bot:contract-ceiling-boss",
            "bot:contract-ceiling-head",
            "bot:contract-ceiling-outsider",
            "bot:contract-ceiling-rival",
        ],
    )
    .await;
}

/// **How long a thought may go untouched on a thread is set the same way**, for
/// the same reason: the bots that write into the thread are the ones the ageing
/// threshold is for, and a threshold they could move is none.
pub async fn a_threads_ageing_is_set_only_above_the_bots_that_write_into_it(store: &LogMemory) {
    the_key_is_set_only_above_the_bots_that_write_into_the_thread(
        store,
        THOUGHT_AGES_AFTER_RUNS,
        [
            "thread:contract-ageing-line",
            "thread:contract-ageing-unwritten",
            "bot:contract-ageing-writer",
            "bot:contract-ageing-boss",
            "bot:contract-ageing-head",
            "bot:contract-ageing-outsider",
            "bot:contract-ageing-rival",
        ],
    )
    .await;
}

/// The one case both keys are held to, on the handles each names: the thread, a
/// thread nobody writes into, the writer, its manager, the head above that, a
/// bot on another chart and the head of that chart.
async fn the_key_is_set_only_above_the_bots_that_write_into_the_thread(
    store: &LogMemory,
    ceiling_key: &str,
    handles: [&str; 7],
) {
    let [thread, empty, writer, boss, head, outsider, rival] =
        handles.map(|handle| EntityId(handle.into()));
    for id in [&thread, &empty, &writer, &boss, &head, &outsider, &rival] {
        ensure(store, id).await;
    }
    for (who, to) in [(&writer, &boss), (&boss, &head), (&outsider, &rival)] {
        capture(
            store,
            state(NewFact {
                fields: [(crate::memory::REPORTS_TO.to_string(), to.to_string())]
                    .into_iter()
                    .collect(),
                ..NewFact::about(who.clone(), "reports up", date(2026, 10, 1))
            }),
        )
        .await;
    }
    let ceiling = |value: &str| {
        state_patch(FactPatch {
            fields: [(ceiling_key.to_string(), value.to_string())]
                .into_iter()
                .collect(),
            ..Default::default()
        })
    };
    let clear = FactPatch {
        clear_fields: vec![ceiling_key.to_string()],
        ..Default::default()
    };
    // The bots a refusal names as the ones that may make the write.
    let refused = |err: MemoryError, what: &str| -> Vec<String> {
        match err {
            MemoryError::KeyNotYours { key, allowed, .. } if key == ceiling_key => allowed,
            other => panic!("{what}: expected KeyNotYours for the ceiling, got {other:?}"),
        }
    };
    let held_on = |id: EntityId| async move {
        store
            .fields(&id)
            .await
            .expect("readable")
            .get(ceiling_key)
            .cloned()
    };
    let claim = capture(
        store,
        NewFact::about(thread.clone(), "the thread's ceiling", date(2026, 10, 2)),
    )
    .await;
    let unwritten = capture(
        store,
        NewFact::about(empty.clone(), "the thread's ceiling", date(2026, 10, 2)),
    )
    .await;

    // ── nobody has written into a thread: nothing is bound, any bot sets it ─
    store
        .update_fact(&unwritten.address(), ceiling("3"), &outsider)
        .await
        .expect("a thread nobody has written into takes a ceiling from any bot")
        .written()
        .expect("nothing blocks it");
    assert_eq!(held_on(empty.clone()).await, Some("3".to_string()));

    // ── the writer's thought makes the thread its own ───────────────────────
    let thought = capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, thread.clone())),
            ..NewFact::about(writer.clone(), "still on for the spring", date(2026, 10, 3))
        },
    )
    .await;

    // ── the writer never changes it, and the refusal names who may ──────────
    let err = store
        .update_fact(&claim.address(), ceiling("50"), &writer)
        .await
        .expect_err("a bot bound by the ceiling does not set it");
    let allowed = refused(err, "the writer raising");
    assert!(allowed.contains(&boss.to_string()), "{allowed:?}");
    assert!(allowed.contains(&head.to_string()), "{allowed:?}");
    assert!(!allowed.contains(&writer.to_string()), "{allowed:?}");
    assert_eq!(held_on(thread.clone()).await, None);

    // ── a bot on another chart does not either ──────────────────────────────
    let err = store
        .update_fact(&claim.address(), ceiling("50"), &outsider)
        .await
        .expect_err("a bot above none of the writers does not set it");
    assert!(
        refused(err, "the outsider raising").contains(&boss.to_string()),
        "the refusal names the bots that may"
    );
    assert_eq!(held_on(thread.clone()).await, None);

    // ── the writer's superior raises it, and so does the head above ─────────
    store
        .update_fact(&claim.address(), ceiling("5"), &boss)
        .await
        .expect("the writer's manager sets the ceiling")
        .written()
        .expect("nothing blocks the manager");
    assert_eq!(held_on(thread.clone()).await, Some("5".to_string()));
    store
        .update_fact(&claim.address(), ceiling("8"), &head)
        .await
        .expect("a bot higher on the chain sets it too")
        .written()
        .expect("nothing blocks the head");
    assert_eq!(held_on(thread.clone()).await, Some("8".to_string()));

    // ── taking it off follows the same rule ─────────────────────────────────
    let err = store
        .update_fact(&claim.address(), clear.clone(), &writer)
        .await
        .expect_err("the writer does not take its own ceiling off");
    refused(err, "the writer clearing");
    let err = store
        .update_fact(&claim.address(), clear.clone(), &outsider)
        .await
        .expect_err("a bot on another chart does not take it off");
    refused(err, "the outsider clearing");
    assert_eq!(held_on(thread.clone()).await, Some("8".to_string()));

    // ── nor can the writer retract the claim that holds it ──────────────────
    let err = store
        .retract(
            &claim.address(),
            Some("a mistake"),
            date(2026, 10, 4),
            &writer,
            None,
        )
        .await
        .expect_err("the writer does not retract the claim that sets its ceiling");
    refused(err, "the writer retracting");
    assert_eq!(held_on(thread.clone()).await, Some("8".to_string()));

    // ── a thought taken out of the room leaves the bot a writer ─────────────
    //
    // Archiving a thought is how a full room makes way. If it also freed the bot
    // from the ceiling, a bot could archive, raise the ceiling and write again.
    store
        .update_fact(
            &thought.address(),
            FactPatch {
                status: Some(FactStatus::Archived),
                ..Default::default()
            },
            &writer,
        )
        .await
        .expect("a thought can be archived")
        .written()
        .expect("nothing blocks it");
    store
        .update_fact(&claim.address(), ceiling("500"), &writer)
        .await
        .expect_err("a bot that wrote into the thread stays bound after archiving");
    assert_eq!(held_on(thread.clone()).await, Some("8".to_string()));

    // ── a bot above a writer is bound too once it writes into the thread ────
    //
    // Being above a writer licenses nothing for a bot the ceiling binds.
    capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, thread.clone())),
            ..NewFact::about(head.clone(), "watching the spring", date(2026, 10, 4))
        },
    )
    .await;
    let err = store
        .update_fact(&claim.address(), ceiling("500"), &head)
        .await
        .expect_err("a bot above a writer is refused once it writes into the thread itself");
    assert!(
        refused(err, "the head raising").contains(&boss.to_string()),
        "the refusal names the bot that still may"
    );
    assert_eq!(held_on(thread.clone()).await, Some("8".to_string()));
    store
        .update_fact(&claim.address(), ceiling("6"), &boss)
        .await
        .expect("the manager, which writes nothing there, still sets it")
        .written()
        .expect("nothing blocks the manager");
    assert_eq!(held_on(thread.clone()).await, Some("6".to_string()));

    // ── the manager takes it off ────────────────────────────────────────────
    store
        .update_fact(&claim.address(), clear, &boss)
        .await
        .expect("the manager takes the ceiling off")
        .written()
        .expect("nothing blocks the manager");
    assert_eq!(held_on(thread.clone()).await, None);

    // ── a bot's own ceiling is still any different identity's to write ──────
    let own = capture(
        store,
        NewFact::about(writer.clone(), "the writer's room", date(2026, 10, 5)),
    )
    .await;
    store
        .update_fact(&own.address(), ceiling("4"), &writer)
        .await
        .expect_err("a bot does not set its own ceiling");
    store
        .update_fact(&own.address(), ceiling("4"), &outsider)
        .await
        .expect("any different identity sets a bot's ceiling")
        .written()
        .expect("nothing blocks it");
    assert_eq!(held_on(writer.clone()).await, Some("4".to_string()));
}

/// **The bots that wrote into a thread are the ones the store names, whichever
/// way it is asked.** A bot with a claim that draws a connection edge at the
/// thread is a writer, and stays one when it archives the claim. A bot that is
/// itself archived is not one. A person with the
/// same edge, and a bot whose edge points at another thread, are not, and a thread
/// nobody wrote into has none. Beside each other, or a store that named every bot
/// would pass.
pub async fn thought_writers_are_the_bots_whose_claims_point_at_the_thread(store: &LogMemory) {
    let thread = EntityId("thread:contract-writers-line".into());
    let other = EntityId("thread:contract-writers-other".into());
    let quiet = EntityId("thread:contract-writers-quiet".into());
    let writer = EntityId("bot:contract-writers-bot".into());
    let archivist = EntityId("bot:contract-writers-archivist".into());
    let elsewhere = EntityId("bot:contract-writers-elsewhere".into());
    let person = EntityId("person:contract-writers-person".into());
    let retired = EntityId("bot:contract-writers-retired".into());
    for id in [
        &thread, &other, &quiet, &writer, &archivist, &elsewhere, &person, &retired,
    ] {
        ensure(store, id).await;
    }
    let pointing = |home: &EntityId, at: &EntityId, said: &str| NewFact {
        edge: Some(Edge::new(EdgeShape::Connection, at.clone())),
        ..NewFact::about(home.clone(), said, date(2026, 10, 6))
    };
    capture(store, pointing(&writer, &thread, "the line goes on")).await;
    let kept = capture(
        store,
        pointing(&archivist, &thread, "a thought, later let go"),
    )
    .await;
    capture(store, pointing(&elsewhere, &other, "another line")).await;
    capture(store, pointing(&person, &thread, "a person's own note")).await;
    capture(
        store,
        pointing(&retired, &thread, "a thought, then the bot went"),
    )
    .await;
    store
        .update_fact(
            &kept.address(),
            FactPatch {
                status: Some(FactStatus::Archived),
                ..Default::default()
            },
            &archivist,
        )
        .await
        .expect("a thought can be archived")
        .written()
        .expect("nothing blocks it");

    // **The positive the archived bot's absence depends on**: while it stands,
    // it is named, so its absence below is the archive's doing.
    let mut standing = store
        .thought_writers(&thread)
        .await
        .expect("the writers are readable");
    standing.sort();
    let mut with_retired = vec![writer.clone(), archivist.clone(), retired.clone()];
    with_retired.sort();
    assert_eq!(standing, with_retired, "a live bot is a writer");
    store
        .archive_entity(&retired, "no longer a seat", None)
        .await
        .expect("a bot can be archived");

    let mut named = store
        .thought_writers(&thread)
        .await
        .expect("the writers are readable");
    named.sort();
    let mut expected = vec![writer.clone(), archivist.clone()];
    expected.sort();
    assert_eq!(
        named, expected,
        "the bots with a claim at the thread, its claim archived or not, and no one else: an \
         archived bot writes nothing, so it is not a writer, and its thoughts stay where they are"
    );
    assert_eq!(
        store
            .thought_writers(&other)
            .await
            .expect("the writers are readable"),
        vec![elsewhere],
        "a bot is named for the thread its edge points at and no other"
    );
    assert!(
        store
            .thought_writers(&quiet)
            .await
            .expect("the writers are readable")
            .is_empty(),
        "a thread nobody wrote into has no writers"
    );
}
