//! **A query costs about what it returns (rule 432), and answers what it did.**
//!
//! `where` leaves and key filters are routed to the index of the keys a thing
//! holds, and the leaves that index cannot hold (`!=`, `contains`, the four
//! orderings, and the order of an answer) to the store, which keeps its values by
//! key. A routed answer reads only the page that fits under the answer ceiling.
//! These cases hold both halves: every routed shape answers exactly as the read
//! of everyone does, page after page, and the reads of the State a query makes
//! follow what it returns and not the size of the store.

use std::sync::Arc;

use jojobot_domain::mailbox::testing::InMemoryMailboxes;
use jojobot_domain::memory::types::{DeclaredType, Field, ValueType};
use jojobot_domain::memory::{EntityId, NewEntity, NewFact};
use jojobot_domain::session::testing::InMemorySessions;
use jojobot_domain::teaching::testing::InMemoryTeachings;
use rmcp::handler::server::wrapper::Parameters;
use serde_json::{Value, json};

use crate::harness::{
    Served, TEST_SID, handler_indexed_on, handler_indexed_reading, json_of, seeded_registry,
};
use crate::memory::testing::SpySearch;
use crate::{Jojobot, memory::recall::RecallArgs};
use jojobot_domain::memory::search::Coverage;

/// A handle slug that is far from every other, so the near-miss screen has
/// nothing to say about a fixture of hundreds.
fn slug(n: u64) -> String {
    let mut x = n.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    format!("{:016x}", x ^ (x >> 31))
}

fn handle(kind: &str, n: u64) -> EntityId {
    EntityId(format!("{kind}:{}", slug(n)))
}

/// **A store of `n` pieces of tracked work.** A quarter are `now`, a quarter
/// `next`, a tenth `waiting` and the rest `done`; every seventh is Bea's. Each
/// carries three records, its points, its due day and its tags among the first.
/// Every thirteenth thing that is `now` is archived, and every eleventh that is
/// `waiting` too, so a routed browse and the read of everyone have archived
/// matches to count and shapes with none.
async fn tracked(n: usize) -> Served {
    let store = Served::plain();
    let writes = store.writes.clone();
    writes
        .declare_type(
            DeclaredType::new(
                "ticket",
                vec![
                    Field::new("status", ValueType::Text),
                    Field::new("assignee", ValueType::Text),
                    Field::new("points", ValueType::Number),
                    Field::new("due", ValueType::Date),
                    Field::listing("tags", ValueType::Text),
                ],
            ),
            None,
        )
        .await
        .expect("the type is declared");
    for i in 0..n {
        let id = handle("thing", 1_000 + i as u64);
        writes
            .add_entity(NewEntity::new(
                id.clone(),
                format!("Piece {}", slug(5_000 + i as u64)),
                "fixture",
            ))
            .await
            .expect("added")
            .written()
            .expect("not blocked");
        let status = match i % 20 {
            0..=4 => "now",
            5..=9 => "next",
            10 | 11 => "waiting",
            _ => "done",
        };
        let who = if i % 7 == 0 { "bea" } else { "carl" };
        // A value that is no value of its type is there to be left out of every
        // range and every ordering, as the evaluator leaves it.
        let points = if i % 47 == 0 {
            "lots".to_string()
        } else {
            (i % 9).to_string()
        };
        let due = if i % 53 == 0 {
            "soon".to_string()
        } else {
            format!("2026-{:02}-{:02}", 1 + i % 12, 1 + i % 27)
        };
        let tags = match i % 10 {
            0 => "kitchen, garden",
            1 => "garden",
            2 => "kitchen",
            _ => "other",
        };
        let mut first =
            NewFact::about(id.clone(), "where it stands", jiff::civil::date(2026, 2, 1));
        for (key, value) in [
            ("status", status),
            ("assignee", who),
            ("points", points.as_str()),
            ("due", due.as_str()),
            ("tags", tags),
        ] {
            first.fields.insert(key.into(), value.into());
            first.sets.insert(key.into());
        }
        first.session = Some("fixture".into());
        writes
            .capture(first)
            .await
            .expect("captured")
            .written()
            .expect("not blocked");
        for note in ["a second record", "a third record"] {
            let mut more = NewFact::about(id.clone(), note, jiff::civil::date(2026, 2, 1));
            more.session = Some("fixture".into());
            writes
                .capture(more)
                .await
                .expect("captured")
                .written()
                .expect("not blocked");
        }
        if (status == "now" && i % 13 == 0) || (status == "waiting" && i % 11 == 0) {
            writes
                .archive_entity(&id, "finished early", None)
                .await
                .expect("archived");
        }
    }
    store
}

/// A recall, asked as a caller sends it.
async fn asked(jojobot: &Jojobot, mut args: Value) -> Value {
    args["sid"] = json!(TEST_SID);
    let parsed: RecallArgs = serde_json::from_value(args).expect("the arguments read");
    json_of(
        &jojobot
            .recall(Parameters(parsed))
            .await
            .expect("recall answers"),
    )
}

/// The handles an answer lists, in order.
fn listed(answer: &Value) -> Vec<String> {
    answer["objects"]
        .as_array()
        .expect("an answer lists its objects")
        .iter()
        .map(|object| object["id"].as_str().expect("an id").to_string())
        .collect()
}

/// **Every routed shape.** Each is asked with the `where` line or the key filter
/// a caller sends.
fn shapes() -> Vec<(&'static str, Value)> {
    vec![
        ("an equality", json!({"where": "status = now"})),
        (
            "an equality on most of the store",
            json!({"where": "status = done"}),
        ),
        ("a set", json!({"where": "status in (now, waiting)"})),
        ("a bare key", json!({"where": "assignee"})),
        ("an and", json!({"where": "status = now && assignee = bea"})),
        (
            "an and with a conjunct the index cannot serve",
            json!({"where": "status = done && assignee != bea"}),
        ),
        (
            "an and with a conjunct the index cannot serve, over archived matches",
            json!({"where": "status = waiting && assignee != bea"}),
        ),
        (
            "an or",
            json!({"where": "status = now || status = waiting"}),
        ),
        (
            "an or with a branch the index cannot serve",
            json!({"where": "status = now || !(assignee = carl)"}),
        ),
        (
            "an and over an or",
            json!({"where": "(status = now || status = next) && assignee = bea"}),
        ),
        (
            "a key filter",
            json!({"fields": [{"key": "status", "value": "now"}]}),
        ),
        ("a !=", json!({"where": "status != done"})),
        (
            "a != beside an equality",
            json!({"where": "status = now && assignee != bea"}),
        ),
        ("a contains", json!({"where": "tags contains kitchen"})),
        (
            "a range of dates, a word among them",
            json!({"where": "due <= 2026-02-01"}),
        ),
        (
            "a range of numbers, a word among them",
            json!({"where": "points >= 5"}),
        ),
        (
            "a range and an equality",
            json!({"where": "due > 2026-06-01 && status = now"}),
        ),
        (
            "an or of two asks of the store",
            json!({"where": "tags contains kitchen || due < 2026-01-20"}),
        ),
        (
            "an order by a date",
            json!({"kind": "thing", "order": {"key": "due"}}),
        ),
        (
            "an order by a date, largest first",
            json!({"kind": "thing", "order": {"key": "due", "direction": "descending"}}),
        ),
        (
            "an order by a number, a word among them",
            json!({"kind": "thing", "order": {"key": "points"}}),
        ),
        (
            "an order by a key nobody declared a type for",
            json!({"kind": "thing", "order": {"key": "assignee"}}),
        ),
        (
            "an equality and an order",
            json!({"where": "status = now", "order": {"key": "points", "direction": "descending"}}),
        ),
        (
            "a leaf the store answers and an order",
            json!({"where": "tags contains kitchen", "order": {"key": "due"}}),
        ),
        ("a type", json!({"answers_type": "ticket"})),
        (
            "a type and a key filter",
            json!({"answers_type": "ticket", "fields": [{"key": "status", "value": "now"}]}),
        ),
    ]
}

/// **The read of everyone**: the same store behind an index that has not read it,
/// whose candidates are never believed, so every thing is read and asked.
fn reference(store: &Served) -> Jojobot {
    Jojobot::new(
        store.ports(),
        Arc::new(SpySearch::over_memory(Coverage::Unread, Vec::new())),
        Arc::new(InMemoryMailboxes::knowing_any_owner()),
        Arc::new(InMemorySessions::new()),
        Arc::new(InMemoryTeachings::new()),
        seeded_registry(),
    )
}

/// **A routed answer is the answer the read of everyone gives, on every page.**
/// The store is the same; the reference is a handler whose index is never
/// believed, so every candidate is read.
///
/// **What is compared**: the objects both answers show, in order (one answer may
/// show one more than the other, because a routed answer says
/// `candidates_capped` and a few bytes of that move the cut at the ceiling), and
/// how many things the call selected in all: the objects before the page, the
/// objects on it and the objects left. Each page is asked at an offset the
/// reference named.
async fn one_routed_shape_answers_as_the_read_of_everyone_does(index: usize) {
    let (name, shape) = shapes().swap_remove(index);
    let store = tracked(160).await;
    let reference = reference(&store);
    let selected_in_all = |answer: &Value, offset: u64| {
        offset
            + answer["count"].as_u64().unwrap_or(0)
            + answer["not_shown"]["count"].as_u64().unwrap_or(0)
    };
    // **The index over the State answers**, and is held to the read of everyone.
    for (stack, routed) in [("over the State", handler_indexed_on(&store))] {
        let mut offset = 0;
        for page in 0..2 {
            let mut args = shape.clone();
            args["offset"] = json!(offset);
            let want = asked(&reference, args.clone()).await;
            let got = asked(&routed, args).await;
            let (got_ids, want_ids) = (listed(&got), listed(&want));
            let shared = got_ids.len().min(want_ids.len());
            assert!(
                shared + 1 >= got_ids.len().max(want_ids.len()),
                "{stack}, {name}, page {page}: {} objects routed and {} by the read of \
                 everyone",
                got_ids.len(),
                want_ids.len()
            );
            assert_eq!(
                got_ids[..shared],
                want_ids[..shared],
                "{stack}, {name}, page {page}: the objects"
            );
            assert_eq!(
                selected_in_all(&got, offset),
                selected_in_all(&want, offset),
                "{stack}, {name}, page {page}: how many things the call selected"
            );
            for count in ["archived_excluded", "merged_excluded", "excluded_note"] {
                assert_eq!(
                    got[count], want[count],
                    "{stack}, {name}, page {page}: {count}"
                );
            }
            assert!(
                !want_ids.is_empty() || page > 0,
                "{name}: the first page is empty, so this compares nothing"
            );
            match want["not_shown"]["offset"].as_u64() {
                Some(next) => offset = next,
                None => break,
            }
        }
    }
}

jojobot_domain::contract_parts!(tokio::test, one_routed_shape_answers_as_the_read_of_everyone_does:
    a_routed_shape_answers_as_the_read_of_everyone_does_page_after_page_shape_00 = 0,
    a_routed_shape_answers_as_the_read_of_everyone_does_page_after_page_shape_01 = 1,
    a_routed_shape_answers_as_the_read_of_everyone_does_page_after_page_shape_02 = 2,
    a_routed_shape_answers_as_the_read_of_everyone_does_page_after_page_shape_03 = 3,
    a_routed_shape_answers_as_the_read_of_everyone_does_page_after_page_shape_04 = 4,
    a_routed_shape_answers_as_the_read_of_everyone_does_page_after_page_shape_05 = 5,
    a_routed_shape_answers_as_the_read_of_everyone_does_page_after_page_shape_06 = 6,
    a_routed_shape_answers_as_the_read_of_everyone_does_page_after_page_shape_07 = 7,
    a_routed_shape_answers_as_the_read_of_everyone_does_page_after_page_shape_08 = 8,
    a_routed_shape_answers_as_the_read_of_everyone_does_page_after_page_shape_09 = 9,
    a_routed_shape_answers_as_the_read_of_everyone_does_page_after_page_shape_10 = 10,
    a_routed_shape_answers_as_the_read_of_everyone_does_page_after_page_shape_11 = 11,
    a_routed_shape_answers_as_the_read_of_everyone_does_page_after_page_shape_12 = 12,
    a_routed_shape_answers_as_the_read_of_everyone_does_page_after_page_shape_13 = 13,
    a_routed_shape_answers_as_the_read_of_everyone_does_page_after_page_shape_14 = 14,
    a_routed_shape_answers_as_the_read_of_everyone_does_page_after_page_shape_15 = 15,
    a_routed_shape_answers_as_the_read_of_everyone_does_page_after_page_shape_16 = 16,
    a_routed_shape_answers_as_the_read_of_everyone_does_page_after_page_shape_17 = 17,
    a_routed_shape_answers_as_the_read_of_everyone_does_page_after_page_shape_18 = 18,
    a_routed_shape_answers_as_the_read_of_everyone_does_page_after_page_shape_19 = 19,
    a_routed_shape_answers_as_the_read_of_everyone_does_page_after_page_shape_20 = 20,
    a_routed_shape_answers_as_the_read_of_everyone_does_page_after_page_shape_21 = 21,
    a_routed_shape_answers_as_the_read_of_everyone_does_page_after_page_shape_22 = 22,
    a_routed_shape_answers_as_the_read_of_everyone_does_page_after_page_shape_23 = 23,
    a_routed_shape_answers_as_the_read_of_everyone_does_page_after_page_shape_24 = 24,
    a_routed_shape_answers_as_the_read_of_everyone_does_page_after_page_shape_25 = 25,
);

/// **Every shape has its test**, so a shape added to the list without one is
/// red rather than never run.
#[test]
fn every_routed_shape_has_a_test_of_its_own() {
    assert_eq!(shapes().len(), 26, "a shape was added or removed");
}

/// **Some shape is cut at the ceiling**, or no page of any shape compared. The
/// read of everyone decides where a page is cut, so it is asked alone.
#[tokio::test]
async fn some_routed_shape_is_cut_at_the_ceiling() {
    let reference = reference(&tracked(160).await);
    let mut cut_somewhere = false;
    for (_, shape) in shapes() {
        let answer = asked(&reference, shape).await;
        cut_somewhere |= answer["not_shown"]["offset"].as_u64().is_some();
    }
    assert!(
        cut_somewhere,
        "no shape was cut at the ceiling, so no page compared"
    );
}

/// **A routed query makes about as many reads of the State as it shows objects**, and the
/// number does not follow the size of the store or of the candidate set. Read
/// twice: the first read of a fresh stack pays for the index and is not the cost
/// of the query.
#[tokio::test]
async fn a_routed_query_reads_about_what_it_returns() {
    let world = tracked(400).await;
    let reads = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = reads.clone();
    let jojobot = handler_indexed_reading(
        &world,
        world.reads.clone().with_read_fault(move |_| {
            counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(())
        }),
    );
    for (name, shape) in [
        ("an equality", json!({"where": "status = now"})),
        (
            "an equality on most of the store",
            json!({"where": "status = done"}),
        ),
        (
            "an or",
            json!({"where": "status = now || status = waiting"}),
        ),
        (
            "a key filter",
            json!({"fields": [{"key": "status", "value": "done"}]}),
        ),
        ("a !=", json!({"where": "status != done"})),
        ("a contains", json!({"where": "tags contains kitchen"})),
        ("a range of dates", json!({"where": "due <= 2026-04-01"})),
        (
            "a != beside an equality",
            json!({"where": "status = now && assignee != bea"}),
        ),
        (
            "an order by a date",
            json!({"kind": "thing", "order": {"key": "due"}}),
        ),
        (
            "an order by a number, largest first",
            json!({"kind": "thing", "order": {"key": "points", "direction": "descending"}}),
        ),
        (
            "a leaf the store answers and an order",
            json!({"where": "tags contains kitchen", "order": {"key": "due"}}),
        ),
        ("a type", json!({"answers_type": "ticket"})),
    ] {
        asked(&jojobot, shape.clone()).await;
        let before = reads.load(std::sync::atomic::Ordering::SeqCst);
        let answer = asked(&jojobot, shape).await;
        let shown = listed(&answer).len();
        let calls = reads.load(std::sync::atomic::Ordering::SeqCst) - before;
        assert!(
            shown >= 20,
            "{name}: only {shown} shown, so the bound is loose"
        );
        // Five reads hydrate an object. A page and the fixed cost of a read, and
        // nothing for the candidates behind it.
        assert!(
            calls <= 8 * shown + 80,
            "{name}: {calls} reads for {shown} objects shown"
        );
    }
}

/// **A leaf the store answers is still licensed by a declaration.** The shells a
/// decided answer is cut from are asked none of the filters, so the licence is
/// checked before they are, and a `contains` of a key no type calls a list, or an
/// ordering of a key no type calls a date or a number, is refused as it is when
/// every thing is read.
#[tokio::test]
async fn a_leaf_the_store_answers_is_refused_when_no_declaration_licenses_it() {
    let store = tracked(40).await;
    let reference = reference(&store);
    for (name, routed) in [("over the State", handler_indexed_on(&store))] {
        for (leaf, shape) in [
            (
                "a contains of a key that is no list",
                "assignee contains bea",
            ),
            ("an ordering of a key that is text", "status > now"),
            ("an ordering of a key nobody declared", "unknown_key > 3"),
        ] {
            let want = asked(&reference, json!({"where": shape})).await;
            let got = asked(&routed, json!({"where": shape})).await;
            assert_eq!(
                want["status"], "blocked",
                "{leaf}: the read of everyone: {want}"
            );
            assert_eq!(got["status"], "blocked", "{name}, {leaf}: {got}");
            assert_eq!(got["wrote"], false, "{name}, {leaf}: {got}");
        }
    }
}
