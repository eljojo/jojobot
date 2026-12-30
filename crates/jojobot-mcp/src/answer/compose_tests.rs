//! What ships of an answer, one case for each rule of the composer.

use std::collections::BTreeSet;

use serde_json::{Value, json};

use super::compose::*;
use super::{served_len, strip_nulls};

/// A layer of `size` served characters, its key and the quotes with it.
fn note(name: &'static str, size: usize) -> Layer {
    let around = served_len(&json!({ name: "" }));
    Layer::note(name, "x".repeat(size - around))
}

fn rows(sizes: &[usize]) -> Vec<Value> {
    let row = |(at, size): (usize, &usize)| json!({"id": at, "text": "r".repeat(*size)});
    sizes.iter().enumerate().map(row).collect()
}

fn answer(layers: Vec<Layer>) -> Answer {
    Answer::new(json!({"id": "thing:kettle"}), layers)
}

/// What ships with this much room for the layers, and what it teaches.
fn within_room(answer: &Answer, layers: usize) -> Composed {
    let ceiling = 28_000;
    compose(answer, Budget { layers, ceiling }, &BTreeSet::new(), None)
}

/// What ships under this ceiling, with the usual room for the layers.
fn under(answer: &Answer, ceiling: usize) -> Value {
    let layers = Budget::of_setting(false).layers;
    compose(answer, Budget { layers, ceiling }, &BTreeSet::new(), None).served
}

fn size(served: &Value) -> usize {
    served.to_string().chars().count()
}

fn left_out(served: &Value) -> Vec<&str> {
    let left = served[LEFT_OUT_KEY].as_array().into_iter().flatten();
    left.filter_map(|one| one["layer"].as_str()).collect()
}

fn ids(served: &Value) -> Vec<u64> {
    let rows = served["rows"].as_array().expect("the rows");
    rows.iter().map(|row| row["id"].as_u64().unwrap()).collect()
}

#[test]
fn the_core_ships_whole_whatever_the_room() {
    let served = within_room(&answer(vec![note("detail", 30)]), 0).served;
    assert_eq!(served["id"], "thing:kettle");
    assert_eq!(
        served[LEFT_OUT_KEY],
        json!([{"layer": "detail", "call": "recall"}]),
        "what stays out is named, with the call that returns it"
    );
}

/// **Weight first, then the first made**, while the room holds. The size of a layer moves
/// nothing.
#[test]
fn layers_ship_by_weight_and_then_as_they_were_made() {
    let made = vec![
        note("low", 100),
        note("dear", 200).weighing(Weight::High),
        note("cheap", 50),
    ];
    for (room, stays_out) in [
        (350, vec![]),
        (349, vec!["cheap"]),
        (299, vec!["low", "cheap"]),
        (199, vec!["dear", "low", "cheap"]),
    ] {
        let served = within_room(&answer(made.clone()), room).served;
        assert_eq!(left_out(&served), stays_out, "room {room}");
        for name in ["dear", "low", "cheap"] {
            let out = stays_out.contains(&name);
            assert_eq!(served.get(name).is_none(), out, "{name} at {room}");
        }
    }
}

/// **A smaller room only ever drops layers.** The core is the same at each, and what ships in
/// the smaller ships in the larger.
#[test]
fn a_smaller_room_only_drops_layers() {
    let made = answer(vec![
        note("a", 60),
        note("b", 90).weighing(Weight::High),
        note("c", 40).weighing(Weight::Suggestion),
        note("d", 70),
    ]);
    let mut smaller = within_room(&made, 0).served;
    for room in 1..=300 {
        let larger = within_room(&made, room).served;
        for name in ["id", "a", "b", "c", "d"] {
            let kept = smaller.get(name).is_none() || smaller.get(name) == larger.get(name);
            assert!(kept, "{name} ships at {} and not at {room}", room - 1);
        }
        smaller = larger;
    }
    assert!(left_out(&smaller).is_empty(), "all of them fit: {smaller}");
}

#[test]
fn a_bot_that_saves_tokens_has_less_room_and_the_same_ceiling() {
    let (usual, saving) = (Budget::of_setting(false), Budget::of_setting(true));
    assert_eq!((usual.layers, saving.layers), (2400, 160));
    assert_eq!(usual.ceiling, jojobot_domain::text::ANSWER_CEILING);
    assert_eq!(saving.ceiling, usual.ceiling);
}

#[test]
fn one_suggestion_ships_and_another_is_named() {
    let suggestion = |name| note(name, 40).weighing(Weight::Suggestion);
    let made = vec![suggestion("first"), suggestion("second"), note("note", 100)];
    let served = within_room(&answer(made.clone()), 1000).served;
    assert_eq!(left_out(&served), ["second"], "{served}");
    // It is the first to go: no room is taken from a note for it.
    let served = within_room(&answer(made), 120).served;
    assert_eq!(left_out(&served), ["first", "second"], "{served}");
}

/// **What is told once a run ships over the room, and is paid from it.**
#[test]
fn a_lesson_ships_over_the_room_and_leaves_less_of_it() {
    let lesson = Layer::lesson("lesson", "alpha", "x".repeat(200));
    let made = answer(vec![note("note", 100), lesson]);
    let composed = within_room(&made, 250);
    assert!(composed.served["teaching"].is_array());
    assert_eq!(left_out(&composed.served), ["note"]);
    assert_eq!(composed.lessons, BTreeSet::from(["alpha".to_string()]));
}

#[test]
fn a_lesson_the_run_was_told_is_not_in_the_answer_and_is_not_missing() {
    let made = answer(vec![
        Layer::lesson("known", "alpha", "known"),
        Layer::lesson("new", "beta", "new"),
        Layer::lesson("again", "beta", "the same lesson in other words"),
    ]);
    let told = BTreeSet::from(["alpha".to_string()]);
    let composed = compose(&made, Budget::of_setting(false), &told, None);
    assert_eq!(composed.served["teaching"], json!(["new"]));
    assert_eq!(composed.served.get(LEFT_OUT_KEY), None);
    assert_eq!(composed.lessons, BTreeSet::from(["beta".to_string()]));
}

/// **A note about a row ships with the row**, and one that no row calls for takes no room.
#[test]
fn a_note_that_no_shipped_row_calls_for_is_not_there_and_takes_no_room() {
    let about = |name, id: u64| {
        let note = Layer::lesson(name, name, "x".repeat(150));
        note.when_page(move |rows| rows.iter().any(|row| row["id"] == id))
    };
    let made = answer(vec![
        about("shown", 0),
        about("not_shown", 7),
        note("note", 100),
    ]);
    let made = made.with_rows(Rows::new("rows", "rows", rows(&[10, 10])));
    let composed = within_room(&made, 300);
    assert_eq!(composed.lessons, BTreeSet::from(["shown".to_string()]));
    assert_eq!(left_out(&composed.served), [""; 0], "{}", composed.served);
}

/// **Layers of one list stand in it by weight and then as they were made**, beside what the
/// core has there, and the layers left out join a list of what the read left out.
#[test]
fn layers_share_a_list_and_an_object() {
    let core = json!({"mail": {"searched": false}, "left_out": ["archived claims"]});
    let made = Answer::new(
        core,
        vec![
            Layer::lesson("one", "one", "first made"),
            Layer::lesson("two", "two", "second made"),
            Layer::note("mail", json!({"note": "not asked"}))
                .merged()
                .under_object("mail"),
            note("large", 3000),
        ],
    );
    let served = under(&made, 28_000);
    assert_eq!(served["teaching"], json!(["first made", "second made"]));
    assert_eq!(
        served["mail"],
        json!({"searched": false, "note": "not asked"})
    );
    assert_eq!(
        served["left_out"],
        json!(["archived claims", {"layer": "large", "call": "recall"}])
    );
}

/// **A cut page keeps every row that fits, in order, says how many it left out and where to
/// read on, and the pages have every row once.**
#[test]
fn pages_under_a_ceiling_have_every_row_once() {
    let sizes: Vec<usize> = (0..60).map(|at| 20 + at * 37 % 90).collect();
    let all = rows(&sizes);
    for ceiling in [600, 1000, 2500] {
        let (mut offset, mut read) = (0, Vec::new());
        loop {
            let page = |limit: usize| {
                let rest = all[offset..].to_vec();
                let rows = Rows::new("rows", "rows", rest).page(offset, limit, all.len());
                under(&answer(Vec::new()).with_rows(rows.counted()), ceiling)
            };
            let served = page(usize::MAX);
            let count = ids(&served).len();
            read.extend(ids(&served));
            assert!(size(&served) <= ceiling, "{} at {offset}", size(&served));
            assert_eq!(served["count"], count);
            let rest = all.len() - offset - count;
            if rest == 0 {
                assert_eq!(served.get("not_shown"), None);
                break;
            }
            offset += count;
            assert_eq!(served["not_shown"]["count"], rest);
            assert_eq!(served["not_shown"]["offset"], offset);
            let next = size(&json!(all[offset])) + 1;
            assert!(
                size(&served) + next > ceiling,
                "the next row had room at {offset}"
            );
        }
        assert_eq!(read, (0..60).collect::<Vec<_>>(), "ceiling {ceiling}");
    }
}

#[test]
fn a_page_has_at_most_the_rows_the_caller_asked_for() {
    let page = |offset: usize, limit| {
        let rest = rows(&[10; 9]).split_off(offset.min(9));
        let rows = Rows::new("rows", "rows", rest).page(offset, limit, 9);
        under(&answer(Vec::new()).with_rows(rows), 28_000)
    };
    assert_eq!(ids(&page(3, 4)), [3, 4, 5, 6]);
    assert_eq!(page(3, 4)["not_shown"]["offset"], 7);
    assert_eq!(ids(&page(3, 0)), [3], "a page has a row");
    // Past the last row is another answer than a list with nothing in it.
    let past = page(9, 4)["past_the_end"].to_string();
    assert!(past.contains("offset 9 is past the last of the 9 rows"));
    let none = Rows::new("rows", "rows", Vec::new());
    let empty = under(&answer(Vec::new()).with_rows(none), 28_000);
    assert_eq!(empty, json!({"id": "thing:kettle", "rows": []}));
}

/// **Rows go before notes**: a page that is cut has no note that could have been a row, and a
/// page that is whole lets notes go to fit.
#[test]
fn rows_go_before_notes() {
    let made = |count| {
        let rows = Rows::new("rows", "rows", rows(&vec![80; count]));
        answer(vec![note("note", 300)]).with_rows(rows)
    };
    let served = under(&made(10), 1200);
    assert_eq!(ids(&served).len(), 10, "{served}");
    assert_eq!(left_out(&served), ["note"]);
    let served = under(&made(40), 1200);
    assert_eq!(left_out(&served), ["note"]);
    assert!(ids(&served).len() > 6 && size(&served) <= 1200, "{served}");
}

/// **A row that does not fit whole comes in its short form**, and the page goes on with whole
/// rows behind it.
#[test]
fn a_row_too_large_for_its_page_comes_in_its_short_form() {
    let whole = rows(&[50, 900, 50]);
    let short = |row: &Value| Some(json!({"id": row["id"], "elided": true}));
    let forms: Vec<_> = whole.iter().map(|row| (row.clone(), short(row))).collect();
    let rows = Rows::with_short_forms("rows", "rows", forms);
    let served = under(&answer(Vec::new()).with_rows(rows), 700);
    let mut wanted = whole.clone();
    wanted[1] = json!({"id": 1, "elided": true});
    assert_eq!(served["rows"], json!(wanted));
}

/// **The first row ships whatever its size**, and an answer over the ceiling says how long it
/// is.
#[test]
fn a_first_row_over_the_ceiling_ships_and_the_answer_says_so() {
    let made = answer(vec![note("note", 100)]);
    let made = made.with_rows(Rows::new("rows", "rows", rows(&[900, 10])));
    let served = under(&made, 500);
    assert_eq!(ids(&served), [0]);
    assert_eq!(served["not_shown"]["count"], 1);
    assert_eq!(served[LEFT_OUT_KEY][0]["layers"], json!(["note"]));
    let mut without = served.clone();
    without.as_object_mut().unwrap().remove(OVER_BUDGET_KEY);
    assert_eq!(served[OVER_BUDGET_KEY], size(&without));
}

/// **What the rows change around them is part of the size**, and is made from the rows that
/// ship.
#[test]
fn the_frame_of_a_page_is_made_from_its_rows_and_counted() {
    let list = Rows::new("rows", "rows", rows(&[40; 30])).with_frame(|object, kept| {
        let said = kept.iter().map(|row| format!("row {} is here", row["id"]));
        object.insert("said".into(), said.collect::<Vec<_>>().join(", ").into());
    });
    let served = under(&answer(Vec::new()).with_rows(list), 1000);
    let count = ids(&served).len();
    assert!(count > 3 && count < 30 && size(&served) <= 1000, "{served}");
    let said = served["said"].as_str().unwrap();
    assert!(said.ends_with(&format!("row {} is here", count - 1)));
}

/// The served length is the characters of the text the surface sends: without
/// the null keys it drops, with the ones it keeps and the nulls in a list.
#[test]
fn the_served_length_counts_the_characters_that_ship() {
    for (value, ships) in [
        (
            json!({"a": "é—", "b": [null, {"c": null, "name": null}]}),
            json!({"a": "é—", "b": [null, {"name": null}]}),
        ),
        (
            json!({"a": "é—", "name": null}),
            json!({"a": "é—", "name": null}),
        ),
        (json!({"gone": null}), json!({})),
    ] {
        assert_eq!(served_len(&value), ships.to_string().chars().count());
    }
    // {"a":"é\"\n\u0001"}
    assert_eq!(served_len(&json!({"a": "é\"\n\u{1}"})), 19);
}

#[test]
fn only_null_keys_leave_an_answer() {
    let mut body = json!({"a": "", "b": [], "c": {}, "d": false, "e": 0, "f": null});
    strip_nulls(&mut body);
    assert_eq!(body, json!({"a": "", "b": [], "c": {}, "d": false, "e": 0}));
}

/// **What stays out is named in fewer words before a row goes for it.**
#[test]
fn a_full_page_names_each_call_once_and_keeps_its_rows() {
    let notes = ["one", "two", "three"].map(|name| note(name, 3_000));
    let page = answer(notes.into()).with_rows(Rows::new("rows", "rows", rows(&[200; 4])));
    let whole = under(&page, 28_000);
    assert_eq!(left_out(&whole), ["one", "two", "three"]);

    let ceiling = size(&whole) - 1;
    let tight = under(&page, ceiling);
    assert_eq!(ids(&tight), [0, 1, 2, 3]);
    assert_eq!(
        tight[LEFT_OUT_KEY],
        json!([{"call": "recall", "layers": ["one", "two", "three"]}])
    );
    assert!(size(&tight) <= ceiling);
}

/// **Two parts of one answer never write one key**, under their own name or among the fields.
/// A build with debug assertions panics at it. A build without them, which the shipped one is,
/// serves what was written first, and the last lines of each case say what that is.
#[test]
#[cfg_attr(
    debug_assertions,
    should_panic(expected = "two parts of an answer write detail")
)]
fn two_layers_of_one_key_are_a_defect() {
    let notes = vec![note("detail", 30), note("detail", 40)];
    let served = within_room(&answer(notes), 2_400).served;
    let first = 30 - served_len(&json!({"detail": ""}));
    assert_eq!(served["detail"], json!("x".repeat(first)));
}

#[test]
#[cfg_attr(
    debug_assertions,
    should_panic(expected = "two parts of an answer write id")
)]
fn a_field_that_the_core_has_is_a_defect() {
    let fields = Layer::note("more", json!({"id": "thing:teapot"})).merged();
    let served = within_room(&answer(vec![fields]), 2_400).served;
    assert_eq!(served["id"], json!("thing:kettle"));
}

#[test]
#[cfg_attr(
    debug_assertions,
    should_panic(expected = "two parts of an answer write id")
)]
fn rows_under_a_key_of_the_core_are_a_defect() {
    let served = under(
        &answer(Vec::new()).with_rows(Rows::new("id", "rows", rows(&[10]))),
        28_000,
    );
    assert_eq!(served["id"], json!("thing:kettle"));
}

#[test]
#[cfg_attr(
    debug_assertions,
    should_panic(expected = "two parts of an answer write id")
)]
fn a_frame_that_writes_a_key_of_the_core_is_a_defect() {
    let list = Rows::new("rows", "rows", rows(&[10])).with_frame(|object, _| {
        object.insert("id".into(), "thing:teapot".into());
    });
    let served = under(&answer(Vec::new()).with_rows(list), 28_000);
    assert_eq!(served["id"], json!("thing:kettle"));
}

#[test]
#[cfg_attr(
    debug_assertions,
    should_panic(expected = "two parts of an answer write not_shown")
)]
fn a_layer_beside_rows_that_were_cut_does_not_replace_what_they_say() {
    let list = || Rows::new("rows", "rows", rows(&[10; 3])).page(0, 1, 3);
    let page = answer(vec![note("not_shown", 30)]).with_rows(list());
    let served = within_room(&page, 2_400).served;
    let alone = within_room(&answer(Vec::new()).with_rows(list()), 2_400).served;
    assert!(!alone["not_shown"].is_null());
    assert_eq!(served["not_shown"], alone["not_shown"]);
}
