//! The composer's proof: one table per rule, the account's three forms, and the
//! subset property with the account counted.

use super::compose::*;
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;

fn within(answer: &Answer, ceiling: usize, taught: &BTreeSet<&str>) -> Composed {
    compose(
        answer,
        Budget {
            layers: usize::MAX,
            ceiling,
        },
        taught,
    )
}

/// A layer whose served cost is exactly `cost` characters: the text is padded
/// so that `{"name":"xxx"}` measures out.
fn sized(name: &'static str, kind: Kind, tier: Tier, cost: usize) -> Layer {
    let overhead = Layer::new(name, kind, tier, "recall", json!("")).cost;
    assert!(cost >= overhead, "{name} cannot cost less than {overhead}");
    let layer = Layer::new(
        name,
        kind,
        tier,
        "recall",
        json!("x".repeat(cost - overhead)),
    );
    assert_eq!(layer.cost, cost);
    layer
}

fn core() -> Value {
    json!({"id": "thing:kettle"})
}

fn core_len() -> usize {
    crate::answer::served_len(&core())
}

fn names(composed: &Composed) -> Vec<String> {
    let Value::Object(served) = &composed.served else {
        panic!("an object: {}", composed.served)
    };
    served
        .keys()
        .filter(|key| !["id", LEFT_OUT_KEY, OVER_BUDGET_KEY].contains(&key.as_str()))
        .cloned()
        .collect()
}

fn left(composed: &Composed) -> Vec<&'static str> {
    composed
        .left_out
        .iter()
        .map(|omitted| omitted.layer)
        .collect()
}

fn omission(layer: &'static str) -> LeftOut {
    LeftOut {
        layer,
        call: "recall",
    }
}

/// Characters the account of `omitted`, written in `form`, adds to the core.
fn account_cost(form: Form, omitted: &[LeftOut]) -> usize {
    let Value::Object(mut with) = core() else {
        unreachable!()
    };
    with.insert(LEFT_OUT_KEY.to_string(), account(omitted, form));
    crate::answer::served_len(&Value::Object(with)) - core_len()
}

/// The richest account of these layers, as a room to leave beside the layers.
fn full(names: &[&'static str]) -> usize {
    let omitted: Vec<LeftOut> = names.iter().map(|name| omission(name)).collect();
    account_cost(Form::Full, &omitted)
}

/// The layer names an account lists, whatever its form.
fn account_names(account: &Value) -> Vec<String> {
    let strings = |value: &Value| -> Vec<String> {
        value
            .as_array()
            .expect("an array of names")
            .iter()
            .map(|name| name.as_str().expect("a name").to_string())
            .collect()
    };
    match account {
        Value::Object(floor) => strings(&floor["layers"]),
        Value::Array(rows) => rows
            .iter()
            .flat_map(|row| match row.get("layers") {
                Some(layers) => strings(layers),
                None => vec![row["layer"].as_str().expect("a name").to_string()],
            })
            .collect(),
        other => panic!("not an account: {other}"),
    }
}

fn run(layers: Vec<Layer>, extra_room: usize, taught: &[&str]) -> Composed {
    let taught: BTreeSet<&str> = taught.iter().copied().collect();
    within(
        &Answer::new(core(), layers),
        core_len() + extra_room,
        &taught,
    )
}

/// Rule 1. Row names are the arms of `compose`: `core_over_budget`.
#[test]
fn rule_1_core_is_served_whole() {
    let layers = vec![sized("a", Kind::Detail, Tier::High, 30)];
    let whole = within(
        &Answer::new(core(), layers.clone()),
        usize::MAX,
        &BTreeSet::new(),
    );
    let cost = whole.served.to_string().chars().count() - core_len();
    // The joined field shares its enclosing object with the core.
    for (room, served) in [(0, false), (cost - 1, false), (cost, true)] {
        let composed = run(layers.clone(), room, &[]);
        assert_eq!(composed.served["id"], "thing:kettle");
        assert_eq!(
            names(&composed).len() == 1,
            served,
            "room {room} cost {cost}"
        );
    }
    // A core over the whole limit is served anyway.
    let composed = within(
        &Answer::new(core(), vec![sized("a", Kind::Detail, Tier::High, 30)]),
        0,
        &BTreeSet::new(),
    );
    assert_eq!(composed.served["id"], "thing:kettle");
    assert_eq!(left(&composed), ["a"]);
}

/// Rule 2. `rank_order`: tier first, then cost, then declared order.
#[test]
fn rule_2_layers_fill_by_tier_then_cost_then_declared_order() {
    // (layers as declared, room beside the account of the rest, served in rank order)
    type Row = (Vec<(&'static str, Tier, usize)>, usize, Vec<&'static str>);
    let rows: Vec<Row> = vec![
        // tier beats cost
        (
            vec![
                ("cheap_low", Tier::Low, 100),
                ("dear_high", Tier::High, 200),
            ],
            200,
            vec!["dear_high"],
        ),
        // inside a tier the cheaper goes first
        (
            vec![("dear", Tier::Medium, 200), ("cheap", Tier::Medium, 100)],
            100,
            vec!["cheap"],
        ),
        // equal cost keeps declared order
        (
            vec![("first", Tier::Medium, 100), ("second", Tier::Medium, 100)],
            100,
            vec!["first"],
        ),
        (
            vec![("second", Tier::Medium, 100), ("first", Tier::Medium, 100)],
            100,
            vec!["second"],
        ),
    ];
    for (declared, room, expected) in rows {
        let layers = declared
            .iter()
            .map(|(name, tier, cost)| sized(name, Kind::Detail, *tier, *cost))
            .collect();
        let omitted: Vec<&'static str> = declared
            .iter()
            .map(|(name, ..)| *name)
            .filter(|name| !expected.contains(name))
            .collect();
        let composed = run(layers, room + full(&omitted), &[]);
        let mut served = names(&composed);
        served.sort();
        let mut expected: Vec<String> = expected.iter().map(|name| name.to_string()).collect();
        expected.sort();
        assert_eq!(served, expected, "{declared:?} room {room}");
    }
}

/// Rule 3. `one_suggestion`: the best-ranked suggestion, or none.
#[test]
fn rule_3_at_most_one_suggestion_the_best_ranked_or_none() {
    // (suggestions as declared (name, tier, cost), room beside the account of
    // the rest, served suggestions, named omissions)
    type Row = (
        Vec<(&'static str, Tier, usize)>,
        usize,
        Vec<&'static str>,
        Vec<&'static str>,
    );
    let rows: Vec<Row> = vec![
        // two fit: only the higher tier ships, and the other is named
        (
            vec![("low", Tier::Low, 30), ("high", Tier::High, 30)],
            100,
            vec!["high"],
            vec!["low"],
        ),
        // the best does not fit: none, though the other would; both are named
        (
            vec![("high", Tier::High, 200), ("low", Tier::Low, 30)],
            40,
            vec![],
            vec!["high", "low"],
        ),
        // one suggestion alone fits
        (vec![("only", Tier::Low, 30)], 30, vec!["only"], vec![]),
    ];
    for (declared, room, expected, omitted) in rows {
        let layers = declared
            .iter()
            .map(|(name, tier, cost)| sized(name, Kind::Suggestion, *tier, *cost))
            .collect();
        let composed = run(layers, room + full(&omitted), &[]);
        assert_eq!(left(&composed), omitted, "{declared:?} room {room}");
        assert_eq!(names(&composed), expected, "{declared:?} room {room}");
    }
    // **A suggestion below the best is named, never silently dropped**: it
    // takes no room to serve and the call that returns it rides in the account.
    let composed = run(
        vec![
            sized("best", Kind::Suggestion, Tier::High, 30),
            sized("second", Kind::Suggestion, Tier::Medium, 30),
            sized("detail", Kind::Detail, Tier::Low, 30),
        ],
        60 + full(&["second"]),
        &[],
    );
    assert_eq!(left(&composed), ["second"], "{:?}", composed.left_out);
    assert_eq!(
        composed.served[LEFT_OUT_KEY],
        json!([{"layer": "second", "call": "recall"}])
    );
    assert_eq!(names(&composed), ["best", "detail"]);
}

#[test]
fn a_high_tier_suggestion_is_dropped_before_a_low_tier_note_or_detail() {
    for kind in [Kind::Note, Kind::Detail] {
        let composed = run(
            vec![
                sized("suggestion", Kind::Suggestion, Tier::High, 200),
                sized("needed", kind, Tier::Low, 200),
            ],
            200 + full(&["suggestion"]),
            &[],
        );
        assert_eq!(names(&composed), ["needed"], "{kind:?}");
        assert_eq!(left(&composed), ["suggestion"], "{kind:?}");
        assert_eq!(composed.over_budget, None);
    }
}

#[test]
fn a_taught_suggestion_is_silent_and_does_not_hide_a_fresh_suggestion() {
    let layers = || {
        vec![
            sized("taught", Kind::Suggestion, Tier::High, 200).taught_once("claims"),
            sized("fresh", Kind::Suggestion, Tier::Low, 30),
        ]
    };
    let composed = run(layers(), 30, &["claims"]);
    assert_eq!(names(&composed), ["fresh"]);
    assert!(left(&composed).is_empty());
    assert!(composed.served.get(LEFT_OUT_KEY).is_none());

    let not_taught = run(layers(), 200 + full(&["fresh"]), &["other"]);
    assert_eq!(names(&not_taught), ["taught"]);
    assert_eq!(left(&not_taught), ["fresh"]);
}

/// Rule 4. `taught_domain`: a taught once-per-session note vanishes, unlisted.
#[test]
fn rule_4_a_taught_domain_is_dropped_not_listed() {
    // (taught domains, served, left out)
    type Row = (Vec<&'static str>, Vec<&'static str>, Vec<&'static str>);
    let rows: Vec<Row> = vec![
        (vec![], vec!["claims_note"], vec![]),
        (vec!["claims"], vec![], vec![]),
        (vec!["other"], vec!["claims_note"], vec![]),
    ];
    for (taught, served, omitted) in rows {
        let note = sized("claims_note", Kind::Note, Tier::Low, 30).taught_once("claims");
        let composed = run(vec![note], 100, &taught);
        assert_eq!(names(&composed), served, "{taught:?}");
        assert_eq!(left(&composed), omitted, "{taught:?}");
        assert!(composed.served.get(LEFT_OUT_KEY).is_none() || !omitted.is_empty());
    }
    // A taught note takes no room from the layers behind it.
    let composed = run(
        vec![
            sized("claims_note", Kind::Note, Tier::High, 60).taught_once("claims"),
            sized("detail", Kind::Detail, Tier::Low, 30),
        ],
        30,
        &["claims"],
    );
    assert_eq!(names(&composed), ["detail"]);
}

/// Rule 5. `left_out_named`: every other layer not served, once, with its call.
#[test]
fn rule_5_every_omission_is_named_once_with_its_call() {
    let mut dear = sized("dear", Kind::Detail, Tier::Low, 200);
    dear.returned_by = "recall with facts: true";
    let account = [LeftOut {
        layer: "dear",
        call: "recall with facts: true",
    }];
    let composed = run(
        vec![sized("small", Kind::Detail, Tier::High, 30), dear],
        30 + account_cost(Form::Full, &account),
        &[],
    );
    assert_eq!(names(&composed), ["small"]);
    assert_eq!(
        composed.served[LEFT_OUT_KEY],
        json!([{"layer": "dear", "call": "recall with facts: true"}])
    );
    assert_eq!(left(&composed), ["dear"]);
    // Nothing left out, no key.
    let composed = run(vec![sized("small", Kind::Detail, Tier::High, 30)], 30, &[]);
    assert!(composed.served.get(LEFT_OUT_KEY).is_none());
}

/// Rule 6. `prefix_fill`: a layer that does not fit closes the fill.
#[test]
fn rule_6_a_tighter_budget_only_drops_layers() {
    // Room for the cheap layer and the account of both, with the dear one in a
    // better tier: the cheap one is the layer behind the gap, and does not ship.
    let composed = run(
        vec![
            sized("dear_high", Kind::Detail, Tier::High, 200),
            sized("cheap_low", Kind::Detail, Tier::Low, 30),
        ],
        30 + full(&["dear_high", "cheap_low"]),
        &[],
    );
    assert!(names(&composed).is_empty());
    assert_eq!(left(&composed), ["dear_high", "cheap_low"]);
    assert_eq!(composed.over_budget, None);
}

#[test]
fn the_two_budgets_are_two_levels_from_the_setting() {
    assert_eq!(Budget::of_setting(false).layers, 2400);
    assert_eq!(Budget::of_setting(true).layers, 160);
    assert_eq!(Budget::of_setting(false).ceiling, 28_000);
    assert_eq!(Budget::of_setting(true).ceiling, 28_000);
}

#[test]
fn a1_the_entry_uses_the_setting_budget_at_its_boundary() {
    for (saving, charged, kept) in [
        (false, 2400, true),
        (false, 2401, false),
        (true, 160, true),
        (true, 161, false),
    ] {
        let answer = Answer::new(core(), vec![sized("a", Kind::Detail, Tier::High, charged)]);
        let composed = compose(&answer, Budget::of_setting(saving), &BTreeSet::new());
        assert_eq!(composed.served["id"], "thing:kettle");
        assert_eq!(
            names(&composed),
            if kept { vec!["a"] } else { vec![] },
            "saving {saving}, charged {charged}"
        );
        assert_eq!(
            left(&composed),
            if kept { vec![] } else { vec!["a"] },
            "saving {saving}, charged {charged}"
        );
    }
}

/// The ruler: the core is identical under every budget, and the layers a
/// smaller limit serves are a subset of those a larger one serves, which are a
/// subset of all. Answers come from a fixed-seed generator: the same ones on
/// every run.
#[test]
fn the_core_is_identical_and_served_layers_nest_across_every_limit() {
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next = move |bound: u64| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state % bound
    };
    const NAMES: [&str; 6] = ["a", "b", "c", "d", "e", "f"];
    for _ in 0..300 {
        let count = next(6) as usize + 1;
        let layers: Vec<Layer> = NAMES[..count]
            .iter()
            .map(|name| {
                let kind = [Kind::Note, Kind::Suggestion, Kind::Detail][next(3) as usize];
                let tier = [Tier::High, Tier::Medium, Tier::Low][next(3) as usize];
                let layer = sized(name, kind, tier, 20 + next(60) as usize);
                if kind != Kind::Detail && next(3) == 0 {
                    layer.taught_once("claims")
                } else {
                    layer
                }
            })
            .collect();
        let answer = Answer::new(core(), layers);
        let taught: BTreeSet<&str> = if next(2) == 0 {
            ["claims"].into()
        } else {
            [].into()
        };
        let all = within(&answer, usize::MAX, &taught);
        let mut previous: Option<BTreeSet<String>> = None;
        for limit in (0..400).step_by(7) {
            let composed = within(&answer, limit, &taught);
            assert_eq!(composed.served["id"], all.served["id"]);
            let served: BTreeSet<String> = names(&composed).into_iter().collect();
            assert!(served.is_subset(&names(&all).into_iter().collect()));
            if let Some(smaller) = &previous {
                assert!(
                    smaller.is_subset(&served),
                    "limit {limit}: {smaller:?} {served:?}"
                );
            }
            // Served and left out together are every layer the session still needs.
            assert_eq!(
                served.len() + composed.left_out.len(),
                names(&all).len() + all.left_out.len()
            );
            // The account is inside the budget: the final text fits, or the
            // answer says it is over and by what floor (the ruler).
            let len = crate::answer::served_len(&composed.served);
            match composed.over_budget {
                None => assert!(len <= limit, "limit {limit}: served {len}"),
                Some(floor) => {
                    assert!(floor > limit, "limit {limit}: floor {floor}");
                    assert_eq!(composed.served[OVER_BUDGET_KEY], json!(floor));
                    assert!(served.is_empty(), "an over-budget answer serves no layer");
                }
            }
            // No omission is ever dropped: the account lists every one.
            let listed = composed.served.get(LEFT_OUT_KEY).map(account_names);
            let mut owed: Vec<String> = left(&composed).iter().map(|n| n.to_string()).collect();
            let mut listed = listed.unwrap_or_default();
            owed.sort();
            listed.sort();
            assert_eq!(listed, owed, "limit {limit}");
            previous = Some(served);
        }
    }
}

/// Six layers whose bodies are far over the room, all returned by one call.
fn six_dear() -> Vec<Layer> {
    ["a", "b", "c", "d", "e", "f"]
        .iter()
        .map(|name| sized(name, Kind::Detail, Tier::Medium, 160))
        .collect()
}

/// The read of g1 found: a 21-character core and six omissions served 214
/// characters under Strict 160, because the account was added after the fill.
#[test]
fn six_omissions_under_strict_fit_by_the_grouped_form() {
    assert_eq!(core_len(), 21);
    let answer = Answer::new(core(), six_dear());
    let composed = within(&answer, Budget::of_setting(true).layers, &BTreeSet::new());
    assert_eq!(composed.over_budget, None);
    assert!(crate::answer::served_len(&composed.served) <= Budget::of_setting(true).layers);
    assert_eq!(composed.form, Form::Grouped);
    assert_eq!(left(&composed), ["a", "b", "c", "d", "e", "f"]);
    assert_eq!(
        account_names(&composed.served[LEFT_OUT_KEY]),
        ["a", "b", "c", "d", "e", "f"]
    );
}

/// The three forms, richest first: the richest that fits is the one served,
/// and the floor's size is the signal when none fits.
#[test]
fn the_account_takes_the_richest_form_that_fits() {
    let omitted = [
        LeftOut {
            layer: "a",
            call: "recall with facts: true",
        },
        LeftOut {
            layer: "b",
            call: "recall with facts: true",
        },
        LeftOut {
            layer: "c",
            call: "search with include_mail: true",
        },
    ];
    let layers = || -> Vec<Layer> {
        omitted
            .iter()
            .map(|omitted| {
                let mut layer = sized(omitted.layer, Kind::Detail, Tier::Medium, 200);
                layer.returned_by = omitted.call;
                layer
            })
            .collect()
    };
    let cost = |form| account_cost(form, &omitted);
    assert!(cost(Form::Full) > cost(Form::Grouped) && cost(Form::Grouped) > cost(Form::Floor));
    // (room beside the core, form served, over budget by this floor)
    let rows = [
        (cost(Form::Full) - 1, Form::Grouped, None),
        (cost(Form::Grouped), Form::Grouped, None),
        (cost(Form::Grouped) - 1, Form::Floor, None),
        (cost(Form::Floor), Form::Floor, None),
        (
            cost(Form::Floor) - 1,
            Form::Floor,
            Some(core_len() + cost(Form::Floor)),
        ),
        (cost(Form::Full), Form::Full, None),
        (cost(Form::Full) + 1, Form::Full, None),
    ];
    for (room, form, over) in rows {
        let composed = run(layers(), room, &[]);
        assert_eq!(composed.form, form, "room {room}");
        assert_eq!(composed.over_budget, over, "room {room}");
        let expected = match form {
            Form::Full => json!([
                {"layer": "a", "call": "recall with facts: true"},
                {"layer": "b", "call": "recall with facts: true"},
                {"layer": "c", "call": "search with include_mail: true"},
            ]),
            Form::Grouped => json!([
                {"call": "recall with facts: true", "layers": ["a", "b"]},
                {"call": "search with include_mail: true", "layers": ["c"]},
            ]),
            Form::Floor => json!({
                "layers": ["a", "b", "c"],
                "calls": "recall with facts: true, search with include_mail: true",
            }),
        };
        assert_eq!(composed.served[LEFT_OUT_KEY], expected, "room {room}");
        assert_eq!(left(&composed), ["a", "b", "c"], "room {room}");
        assert!(names(&composed).is_empty(), "room {room}");
    }
}

/// **The floor names the call that returns what it left out.** Every form says
/// which call returns an omitted layer (the briefs: whatever is left out is named,
/// with the call that returns it), and the floor does it once per distinct call,
/// in the order the layers were left out, so it stays the smallest form. Paired
/// with the full form, which names the call beside each layer.
#[test]
fn the_floor_names_each_call_that_returns_what_it_left_out() {
    let omitted = [
        LeftOut {
            layer: "a",
            call: "recall with facts: true",
        },
        LeftOut {
            layer: "b",
            call: "search with include_mail: true",
        },
        LeftOut {
            layer: "c",
            call: "recall with facts: true",
        },
    ];
    let layers = || -> Vec<Layer> {
        omitted
            .iter()
            .map(|omitted| {
                let mut layer = sized(omitted.layer, Kind::Detail, Tier::Medium, 200);
                layer.returned_by = omitted.call;
                layer
            })
            .collect()
    };
    let room = account_cost(Form::Floor, &omitted);
    let floor = run(layers(), room, &[]);
    assert_eq!(floor.form, Form::Floor);
    assert_eq!(floor.over_budget, None);
    let calls = floor.served[LEFT_OUT_KEY]["calls"]
        .as_str()
        .expect("the floor says its calls");
    for call in ["recall with facts: true", "search with include_mail: true"] {
        assert_eq!(calls.matches(call).count(), 1, "{call}: {calls}");
    }
    assert_eq!(account_names(&floor.served[LEFT_OUT_KEY]), ["a", "b", "c"]);
    let full = run(layers(), account_cost(Form::Full, &omitted), &[]);
    assert_eq!(full.form, Form::Full);
    assert_eq!(full.served[LEFT_OUT_KEY][1]["call"], omitted[1].call);
}

/// Layers come before the richness of the account: a layer is served in the
/// grouped form rather than left out for the sake of the full one.
#[test]
fn a_layer_is_served_before_the_account_is_enriched() {
    let layers = || {
        vec![
            sized("kept", Kind::Detail, Tier::High, 60),
            sized("left_a", Kind::Detail, Tier::Low, 400),
            sized("left_b", Kind::Detail, Tier::Low, 400),
        ]
    };
    let omitted = [omission("left_a"), omission("left_b")];
    let kept = within(
        &Answer::new(core(), vec![layers()[0].clone()]),
        usize::MAX,
        &BTreeSet::new(),
    );
    let kept_cost = kept.served.to_string().chars().count() - core_len();
    let room = kept_cost + account_cost(Form::Full, &omitted) - 1;
    let composed = run(layers(), room, &[]);
    assert_eq!(names(&composed), ["kept"]);
    assert_eq!(composed.form, Form::Grouped);
    assert_eq!(composed.over_budget, None);
}

/// Even the floor does not fit: it is served whole and its size is said.
#[test]
fn a_floor_over_the_limit_is_served_and_its_size_said() {
    let answer = Answer::new(core(), six_dear());
    let all = within(&answer, 0, &BTreeSet::new()).left_out;
    let floor = core_len() + account_cost(Form::Floor, &all);
    let composed = within(&answer, core_len() + 10, &BTreeSet::new());
    assert_eq!(composed.over_budget, Some(floor));
    assert_eq!(composed.served[OVER_BUDGET_KEY], json!(floor));
    assert_eq!(composed.form, Form::Floor);
    assert!(names(&composed).is_empty());
    assert_eq!(
        account_names(&composed.served[LEFT_OUT_KEY]),
        ["a", "b", "c", "d", "e", "f"]
    );
    // A core with no layer at all, over the limit, says so as well.
    let bare = within(&Answer::new(core(), vec![]), 0, &BTreeSet::new());
    assert_eq!(bare.over_budget, Some(core_len()));
    assert_eq!(bare.served["id"], "thing:kettle");
}

/// Nothing outside this process declares these spellings, and a stored or
/// served record cannot fail a test: one case pins them as literals.
#[test]
fn the_served_spellings_of_the_account_are_pinned() {
    let composed = run(six_dear(), 0, &[]);
    let served = composed.served.as_object().expect("an object");
    assert!(served.contains_key("left_out"));
    assert!(served.contains_key("over_budget"));
}

/// A note whose text is `text`, served inside the `teaching` array.
fn teaching_note(name: &'static str, tier: Tier, text: &str) -> Layer {
    Layer::new(name, Kind::Note, tier, "recall", json!(text)).in_slot("teaching")
}

/// Layers that share a slot ride one array under its key, in ranked order, and
/// the account names each by its own name (rule 4 of the receipt owner's
/// architect ruling: one layer per text).
#[test]
fn notes_sharing_a_slot_ride_one_array_in_ranked_order() {
    let layers = || {
        vec![
            teaching_note("note_low", Tier::Low, &"low note ".repeat(20)),
            teaching_note("note_high", Tier::High, "high note"),
        ]
    };
    let both = run(layers(), 1000, &[]);
    assert_eq!(names(&both), ["teaching"], "{}", both.served);
    assert_eq!(
        both.served["teaching"],
        json!(["high note", "low note ".repeat(20)]),
        "{}",
        both.served
    );
    assert!(left(&both).is_empty(), "{}", both.served);

    // Room for one: the higher tier ships, the other is named under its own name.
    let one_cost = layers()[1].cost;
    let one = run(layers(), one_cost + full(&["note_low"]), &[]);
    assert_eq!(
        one.served["teaching"],
        json!(["high note"]),
        "{}",
        one.served
    );
    assert_eq!(left(&one), ["note_low"], "{}", one.served);
}

/// The subset property holds across a shared slot: a smaller limit serves a
/// subset of what a larger one serves.
#[test]
fn a_smaller_limit_serves_a_subset_of_a_shared_slot() {
    let first = "first note".repeat(30);
    let second = "second note, a little longer".repeat(30);
    let third = "third note".repeat(30);
    let layers = || {
        vec![
            teaching_note("a", Tier::High, &first),
            teaching_note("b", Tier::Medium, &second),
            teaching_note("c", Tier::Low, &third),
        ]
    };
    let served_at = |room: usize| -> Vec<String> {
        let composed = run(layers(), room, &[]);
        composed
            .served
            .get("teaching")
            .and_then(Value::as_array)
            .map(|notes| {
                notes
                    .iter()
                    .map(|note| note.as_str().expect("a note").to_string())
                    .collect()
            })
            .unwrap_or_default()
    };
    let whole = within(&Answer::new(core(), layers()), usize::MAX, &BTreeSet::new());
    let room_for_all = whole.served.to_string().chars().count() - core_len();
    // The notes are larger than the omission account, so an intermediate prefix fits.
    let mid = (0..room_for_all)
        .map(served_at)
        .find(|notes| notes.len() == 1)
        .expect("some room serves exactly one note");
    assert_eq!(
        mid,
        std::slice::from_ref(&first),
        "the best-ranked note is the one served"
    );
    // Walking the room down from a roomy limit, what is served only shrinks.
    let mut larger = served_at(room_for_all);
    assert_eq!(larger.len(), 3, "{larger:?}");
    for room in (0..room_for_all).rev() {
        let smaller = served_at(room);
        assert!(
            smaller.iter().all(|note| larger.contains(note)),
            "room {room} served {smaller:?}, not a subset of {larger:?}"
        );
        larger = smaller;
    }
}

/// A layer outside the budget is served over the limit, counts toward it, and so
/// crowds out a bounded layer, which is named. The answer is not over budget:
/// its core and its account fit.
#[test]
fn a_layer_outside_the_budget_ships_over_the_limit_and_crowds_out_a_suggestion() {
    let layers = || {
        vec![
            teaching_note("taught_note", Tier::Low, &"taught ".repeat(30)).outside_the_budget(),
            sized("hint", Kind::Suggestion, Tier::High, 30),
        ]
    };
    let composed = compose(
        &Answer::new(core(), layers()),
        Budget {
            layers: 100,
            ceiling: 1000,
        },
        &BTreeSet::new(),
    );
    assert_eq!(
        composed.served["teaching"],
        json!(["taught ".repeat(30)]),
        "{}",
        composed.served
    );
    assert_eq!(left(&composed), ["hint"], "{}", composed.served);
    assert_eq!(composed.over_budget, None, "{}", composed.served);
    assert!(
        composed.served.get(OVER_BUDGET_KEY).is_none(),
        "{}",
        composed.served
    );

    // With room for both, the suggestion ships beside the note.
    let roomy = compose(
        &Answer::new(core(), layers()),
        Budget {
            layers: 1000,
            ceiling: 1000,
        },
        &BTreeSet::new(),
    );
    assert_eq!(names(&roomy), ["hint", "teaching"], "{}", roomy.served);
}

#[test]
fn conditional_page_notes_do_not_displace_core_or_force_an_account_over_the_ceiling() {
    let page = Page {
        items: vec![PageItem::new(json!("alpha")), PageItem::new(json!("beta"))],
        what: "entities",
        offset: 0,
        limit: 2,
        total: 2,
        not_shown: "not_shown",
        by_id: None,
    };
    let expected = json!({"ok": true, "entities": ["alpha", "beta"]});
    let ceiling = super::served_len(&expected) + 2;
    let budget = Budget {
        layers: 1000,
        ceiling,
    };
    let fixed = Answer::new(
        json!({"ok": true}),
        vec![Layer::items(
            "entities",
            Kind::Core,
            Tier::High,
            "recall",
            page,
        )],
    );
    let run = |budget, notes| compose(&fixed.clone().with_notes(notes), budget, &BTreeSet::new());
    let note = || teaching_note("claims_note", Tier::Medium, &"note ".repeat(20));
    let tight = run(budget, vec![note().when_page(|_| true)]);
    assert_eq!(tight.served, expected);
    assert_eq!(left(&tight), ["claims_note"]);
    assert_eq!(tight.over_budget, None);

    let roomy = run(
        Budget {
            layers: 1000,
            ceiling: 1000,
        },
        vec![note().when_page(|_| true)],
    );
    assert_eq!(roomy.served["entities"], expected["entities"]);
    assert!(roomy.served["teaching"].is_array());
    assert!(roomy.left_out.is_empty());

    let absent = run(
        Budget {
            layers: 1000,
            ceiling: 1000,
        },
        vec![note().when_page(|items| items.iter().any(|item| item == "gamma"))],
    );
    assert_eq!(absent.served, expected);
    assert!(absent.left_out.is_empty());

    let accounted = run(
        Budget {
            layers: 0,
            ceiling: 1000,
        },
        vec![note().when_page(|_| true)],
    );
    assert_eq!(accounted.served["entities"], expected["entities"]);
    assert_eq!(accounted.served["left_out"][0]["layer"], "claims_note");
    assert!(accounted.served.get("teaching").is_none());
    assert_eq!(accounted.over_budget, None);
}

/// A conditional note outside the budget rides with the page that calls for it:
/// the layer allowance does not drop it, and the page leaves room for it under
/// the ceiling.
#[test]
fn a_conditional_note_outside_the_budget_ships_with_its_page() {
    let page = Page {
        items: ["alpha", "beta"]
            .into_iter()
            .map(|name| PageItem::new(json!(name.repeat(40))))
            .collect(),
        what: "entities",
        offset: 0,
        limit: usize::MAX,
        total: 2,
        not_shown: "not_shown",
        by_id: None,
    };
    let answer = Answer::new(
        json!({}),
        vec![Layer::items(
            "entities",
            Kind::Core,
            Tier::High,
            "recall",
            page,
        )],
    )
    .with_notes(vec![
        teaching_note("claims_note", Tier::Medium, &"note ".repeat(20))
            .outside_the_budget()
            .when_page(|_| true),
    ]);
    let whole = compose(
        &answer,
        Budget {
            layers: 1000,
            ceiling: 1000,
        },
        &BTreeSet::new(),
    );
    assert_eq!(whole.served["entities"].as_array().unwrap().len(), 2);

    // Both items fit under this ceiling, and both with the note do not.
    let cut = compose(
        &answer,
        Budget {
            layers: 0,
            ceiling: super::super::served_len(&whole.served) - 1,
        },
        &BTreeSet::new(),
    );
    assert_eq!(
        cut.served["entities"].as_array().unwrap().len(),
        1,
        "{}",
        cut.served
    );
    assert!(cut.served["teaching"].is_array(), "{}", cut.served);
    assert!(cut.left_out.is_empty(), "{}", cut.served);
}

#[test]
#[should_panic(expected = "conditional notes need exactly one page")]
fn conditional_notes_require_a_native_page() {
    Answer::new(json!({"ok": true}), Vec::new()).with_notes(vec![
        teaching_note("alpha_note", Tier::High, "alpha").when_page(|_| true),
    ]);
}

#[test]
fn conditional_notes_keep_only_triggered_and_delivered_domains() {
    let answer = Answer::new(
        json!({"ok": true}),
        vec![Layer::items(
            "entities",
            Kind::Core,
            Tier::High,
            "recall",
            Page {
                items: vec![PageItem::new(json!("alpha")), PageItem::new(json!("beta"))],
                what: "entities",
                offset: 0,
                limit: 2,
                total: 2,
                not_shown: "not_shown",
                by_id: None,
            },
        )],
    )
    .with_notes(vec![
        teaching_note("alpha_note", Tier::High, "alpha")
            .taught_once("alpha")
            .when_page(|items| items.iter().any(|item| item == "alpha")),
        teaching_note("beta_note", Tier::Medium, "beta")
            .taught_once("beta")
            .when_page(|items| items.iter().any(|item| item == "gamma")),
        teaching_note("delta_note", Tier::High, "delta")
            .taught_once("alpha")
            .when_page(|_| true),
        teaching_note("gamma_note", Tier::Low, &"gamma".repeat(1000))
            .taught_once("gamma")
            .when_page(|_| true),
    ]);
    let budget = Budget {
        layers: 1000,
        ceiling: 1000,
    };
    let delivered = compose(&answer, budget, &BTreeSet::new());
    assert_eq!(
        delivered.kept_domains,
        BTreeSet::from(["alpha".to_string()])
    );
    assert_eq!(delivered.served["teaching"], json!(["alpha"]));
    assert_eq!(delivered.served["entities"], json!(["alpha", "beta"]));
    assert_eq!(left(&delivered), ["gamma_note"]);
    let taught = compose(&answer, budget, &BTreeSet::from(["alpha"]));
    assert!(taught.kept_domains.is_empty());
    assert!(taught.served.get("teaching").is_none());
    assert_eq!(left(&taught), ["gamma_note"]);
}

#[test]
fn conditional_notes_measure_the_finish_without_reducing_data() {
    let answer = Answer::new(
        json!({"ok": true}),
        vec![Layer::items(
            "entities",
            Kind::Core,
            Tier::High,
            "recall",
            Page {
                items: vec![
                    PageItem::new(json!("alpha".repeat(200))),
                    PageItem::new(json!("beta".repeat(200))),
                ],
                what: "entities",
                offset: 0,
                limit: 2,
                total: 2,
                not_shown: "not_shown",
                by_id: None,
            },
        )],
    )
    .with_notes(vec![
        teaching_note("alpha_note", Tier::High, "alpha")
            .taught_once("alpha")
            .when_page(|_| true),
    ])
    .with_finish(|root| {
        for item in root.get_mut("entities").unwrap().as_array_mut().unwrap() {
            *item = if item.as_str().unwrap().starts_with("alpha") {
                "alpha"
            } else {
                "beta"
            }
            .into();
        }
    });
    let delivered = compose(
        &answer,
        Budget {
            layers: 1000,
            ceiling: 500,
        },
        &BTreeSet::new(),
    );
    assert_eq!(delivered.served["entities"], json!(["alpha", "beta"]));
    assert_eq!(delivered.served["teaching"], json!(["alpha"]));
    assert_eq!(delivered.over_budget, None);
    let accounted = compose(
        &answer,
        Budget {
            layers: 0,
            ceiling: 500,
        },
        &BTreeSet::new(),
    );
    assert_eq!(accounted.served["entities"], json!(["alpha", "beta"]));
    assert_eq!(accounted.served["left_out"][0]["layer"], "alpha_note");
    assert!(accounted.kept_domains.is_empty());
    assert_eq!(accounted.over_budget, None);
}

/// A page that continues by id names the items it left out by id and carries
/// its cut note; a page that fits whole carries neither.
#[test]
fn a_page_that_continues_by_id_names_what_it_left_out_by_id() {
    let page = || Page {
        items: ["a", "b", "c"]
            .into_iter()
            .map(|id| PageItem::new(json!("x".repeat(40))).named(id))
            .collect(),
        what: "messages",
        offset: 0,
        limit: 3,
        total: 3,
        not_shown: "not_shown",
        by_id: Some(ById {
            how_to_proceed: "read them by id",
            cut_note: ("how_to_read", "some were left out"),
        }),
    };
    let roomy = compose(
        &Answer::new(
            json!({}),
            vec![Layer::items(
                "messages",
                Kind::Core,
                Tier::High,
                "recall",
                page(),
            )],
        ),
        Budget {
            layers: 1000,
            ceiling: 1000,
        },
        &BTreeSet::new(),
    );
    assert_eq!(roomy.served["messages"].as_array().map(Vec::len), Some(3));
    assert!(roomy.served.get("not_shown").is_none(), "{}", roomy.served);
    assert!(
        roomy.served.get("how_to_read").is_none(),
        "{}",
        roomy.served
    );

    let tight = compose(
        &Answer::new(
            json!({}),
            vec![Layer::items(
                "messages",
                Kind::Core,
                Tier::High,
                "recall",
                page(),
            )],
        ),
        Budget {
            layers: 1000,
            ceiling: 140,
        },
        &BTreeSet::new(),
    );
    let kept = tight.served["messages"].as_array().map_or(0, Vec::len);
    assert!((1..3).contains(&kept), "{}", tight.served);
    let named: Vec<&str> = tight.served["not_shown"]["ids"]
        .as_array()
        .expect("the ids left out")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert_eq!(named, ["a", "b", "c"][kept..], "{}", tight.served);
    assert_eq!(tight.served["not_shown"]["count"], 3 - kept);
    assert!(tight.served["not_shown"].get("offset").is_none());
    assert!(
        tight.served.get("how_to_read").is_some(),
        "{}",
        tight.served
    );
}

fn by_id_page(items: Vec<PageItem>) -> Page {
    let total = items.len();
    Page {
        items,
        what: "messages",
        offset: 0,
        limit: total,
        total,
        not_shown: "not_shown",
        by_id: Some(ById {
            how_to_proceed: "read them by id",
            cut_note: ("how_to_read", "some were left out"),
        }),
    }
}

#[test]
fn s6_page_frames_measure_the_selected_item_forms() {
    let whole = json!({"id": "alpha", "body": "x".repeat(400)});
    let small = json!({"id": "alpha"});
    let page = by_id_page(vec![
        PageItem::new(whole.clone())
            .degrade(small.clone())
            .named("alpha"),
    ]);
    let full_size = super::served_len(&json!({
        "messages": [whole], "item_characters": super::served_len(&whole),
    }));
    let small_size = super::served_len(&json!({
        "messages": [small], "item_characters": super::served_len(&small),
        "how_to_read": "some were left out",
    }));
    for (ceiling, expected) in [
        (full_size, &whole),
        (full_size - 1, &small),
        (small_size, &small),
    ] {
        let layer = Layer::items("messages", Kind::Core, Tier::High, "recall", page.clone())
            .with_frame(|frame, selected| {
                assert_eq!(frame["messages"], json!(selected));
                let characters: usize = selected.iter().map(|item| super::served_len(item)).sum();
                frame.insert("item_characters".into(), characters.into());
            });
        let composed = compose(
            &Answer::new(json!({}), vec![layer]),
            Budget { layers: 0, ceiling },
            &BTreeSet::new(),
        );
        assert_eq!(composed.served["messages"], json!([expected]), "{ceiling}");
        assert_eq!(
            composed.served["item_characters"],
            super::served_len(expected),
            "{ceiling}: {}",
            composed.served,
        );
        assert!(
            super::served_len(&composed.served) <= ceiling,
            "{}",
            composed.served
        );
    }
}

fn finish_measures_selected_values(nested: bool) {
    let whole = json!({"id": "alpha", "body": "x".repeat(400)});
    let small = json!({"id": "alpha"});
    let page = Page {
        items: vec![PageItem::new(whole.clone()).degrade(small.clone())],
        what: "values",
        offset: 0,
        limit: 1,
        total: 1,
        not_shown: "not_shown",
        by_id: None,
    };
    let mut values =
        Layer::items("values", Kind::Core, Tier::High, "recall", page).with_count("count");
    let core = if nested {
        values = values.under_object("payload");
        json!({"tag": "alpha", "payload": {}})
    } else {
        json!({"tag": "alpha"})
    };
    let answer = Answer::new(core, vec![values])
        .with_finish(|root| {
            let fields = root
                .get("payload")
                .and_then(Value::as_object)
                .unwrap_or(root);
            let characters: usize = fields["values"]
                .as_array()
                .unwrap()
                .iter()
                .map(super::served_len)
                .sum();
            let context = json!({
                "tag": root["tag"], "characters": characters, "text": "x".repeat(180),
            });
            root.insert("context".into(), context);
        })
        .with_layers(&[]);
    let candidates = answer.candidates();
    assert!(candidates.get("context").is_none());
    let expected = |item: &Value| {
        let mut root = json!({
            "tag": "alpha",
            "context": {"tag": "alpha", "characters": super::served_len(item), "text": "x".repeat(180)},
        });
        let fields = json!({"values": [item], "count": 1});
        if nested {
            root["payload"] = fields;
        } else {
            root.as_object_mut()
                .unwrap()
                .extend(fields.as_object().unwrap().clone());
        }
        root
    };
    let full_size = super::served_len(&expected(&whole));
    let small_size = super::served_len(&expected(&small));
    for (ceiling, item) in [
        (full_size, &whole),
        (full_size - 1, &small),
        (small_size, &small),
        (1, &small),
    ] {
        let composed = compose(&answer, Budget { layers: 0, ceiling }, &BTreeSet::new());
        assert_eq!(composed.served["context"]["tag"], "alpha");
        assert_eq!(
            composed.served["context"]["characters"],
            super::served_len(item),
            "{ceiling}: {}",
            composed.served,
        );
        let fields = if nested {
            &composed.served["payload"]
        } else {
            &composed.served
        };
        assert_eq!(fields["values"], json!([item]), "{ceiling}");
        assert_eq!(fields["count"], 1);
        let mut counted = composed.served.clone();
        let over = counted.as_object_mut().unwrap().remove("over_budget");
        if ceiling < small_size {
            assert_eq!(over, Some(super::served_len(&counted).into()));
        } else {
            assert!(over.is_none());
            assert!(super::served_len(&counted) <= ceiling);
        }
    }
    assert_eq!(answer.candidates(), candidates);
}

#[test]
fn s6_finish_measures_the_selected_root() {
    finish_measures_selected_values(false);
}

#[test]
fn s6_finish_measures_the_selected_nested_root() {
    finish_measures_selected_values(true);
}

#[test]
fn s6_finish_charges_the_root_after_replacement() {
    let page = Page {
        items: ["alpha", "beta"]
            .into_iter()
            .map(|id| PageItem::new(json!({"id": id, "body": "x".repeat(400)})))
            .collect(),
        what: "values",
        offset: 0,
        limit: 2,
        total: 2,
        not_shown: "not_shown",
        by_id: None,
    };
    let answer = Answer::new(
        json!({}),
        vec![Layer::items("values", Kind::Core, Tier::High, "recall", page).with_count("count")],
    )
    .with_finish(|root| {
        for value in root.get_mut("values").unwrap().as_array_mut().unwrap() {
            value.as_object_mut().unwrap().remove("body");
        }
        root.insert("finished".into(), true.into());
    });
    let candidates = answer.candidates();
    let expected =
        json!({"values": [{"id": "alpha"}, {"id": "beta"}], "count": 2, "finished": true});
    let composed = compose(
        &answer,
        Budget {
            layers: 0,
            ceiling: super::served_len(&expected),
        },
        &BTreeSet::new(),
    );
    assert_eq!(composed.served, expected);
    assert_eq!(answer.candidates(), candidates);
}

#[test]
fn s6_finish_retains_the_final_pre_replacement_receipt() {
    let receipt = std::sync::Arc::new(std::sync::Mutex::new(None));
    let retained = receipt.clone();
    let answer = Answer::new(
        json!({"body": "x".repeat(400)}),
        vec![Layer::new(
            "detail",
            Kind::Detail,
            Tier::Low,
            "recall",
            json!("y".repeat(1000)),
        )],
    )
    .with_finish(move |root| {
        *retained.lock().unwrap() = Some(root.clone());
        root.remove("body");
        let finishes = root.get("finishes").and_then(Value::as_u64).unwrap_or(0);
        root.insert("finishes".into(), (finishes + 1).into());
    });
    let composed = compose(
        &answer,
        Budget {
            layers: usize::MAX,
            ceiling: 250,
        },
        &BTreeSet::new(),
    );
    assert_eq!(composed.served["finishes"], 1);
    assert!(composed.served.get("body").is_none());
    assert!(composed.served.get("detail").is_none());
    assert!(composed.served.get("over_budget").is_none());
    let receipt = receipt.lock().unwrap();
    let receipt = receipt.as_ref().expect("the final run retains its receipt");
    assert_eq!(receipt["body"], "x".repeat(400));
    assert!(!receipt.contains_key("detail"));
    assert!(!receipt.contains_key("finishes"));
}

#[test]
fn s6_finish_keeps_a_larger_prefix_that_fits() {
    let page = Page {
        items: ["alpha", "beta", "gamma"]
            .into_iter()
            .map(|id| PageItem::new(json!({"id": id, "body": "x".repeat(400)})))
            .collect(),
        what: "values",
        offset: 0,
        limit: 3,
        total: 3,
        not_shown: "not_shown",
        by_id: None,
    };
    let render = |limit| {
        let mut requested = page.clone();
        requested.limit = limit;
        let layer =
            Layer::items("values", Kind::Core, Tier::High, "recall", requested).with_count("count");
        compose(
            &Answer::new(json!({}), vec![layer]),
            Budget {
                layers: 0,
                ceiling: usize::MAX,
            },
            &BTreeSet::new(),
        )
        .served
    };
    let mut expected = render(2);
    assert_eq!(expected["values"].as_array().map(Vec::len), Some(2));
    expected["pressure"] = "".into();
    let ceiling = super::served_len(&expected);
    let mut one = render(1);
    assert_eq!(one["values"].as_array().map(Vec::len), Some(1));
    one["pressure"] = "x".repeat(1000).into();
    assert!(super::served_len(&one) > ceiling);
    let mut all = render(3);
    assert_eq!(all["values"].as_array().map(Vec::len), Some(3));
    all["pressure"] = "".into();
    assert!(super::served_len(&all) > ceiling);
    let finish = |root: &mut serde_json::Map<String, Value>| {
        let count = root
            .get("values")
            .and_then(Value::as_array)
            .map_or(0, Vec::len);
        root.insert(
            "pressure".into(),
            json!(if count == 1 {
                "x".repeat(1000)
            } else {
                String::new()
            }),
        );
    };
    let values = Layer::items("values", Kind::Core, Tier::High, "recall", page).with_count("count");
    let composed = compose(
        &Answer::new(json!({}), vec![values]).with_finish(finish),
        Budget { layers: 0, ceiling },
        &BTreeSet::new(),
    );
    assert_eq!(
        composed.served["values"].as_array().map(Vec::len),
        Some(2),
        "{}",
        composed.served
    );
    assert_eq!(composed.served, expected);
    assert!(composed.over_budget.is_none());
}

fn kept_ids(composed: &Composed) -> Vec<String> {
    composed.served["messages"]
        .as_array()
        .map(|kept| kept.iter().map(|item| item["id"].to_string()).collect())
        .unwrap_or_default()
}

/// After an item that is served in its smaller form, the page goes on to the
/// next item and serves it whole when it fits.
#[test]
fn a_page_goes_on_whole_after_an_item_served_in_its_smaller_form() {
    let item = |id: &str, long: usize| {
        let whole = json!({"id": id, "body": "x".repeat(long)});
        let small = json!({"id": id});
        PageItem::new(whole).degrade(small).named(id)
    };
    let page = by_id_page(vec![item("a", 10), item("b", 400), item("c", 10)]);
    let composed = compose(
        &Answer::new(
            json!({}),
            vec![Layer::items(
                "messages",
                Kind::Core,
                Tier::High,
                "recall",
                page,
            )],
        ),
        Budget {
            layers: 1000,
            ceiling: 260,
        },
        &BTreeSet::new(),
    );
    let served = composed.served["messages"].as_array().expect("messages");
    assert_eq!(served.len(), 3, "{}", composed.served);
    assert!(served[0]["body"].is_string(), "{}", composed.served);
    assert!(served[1]["body"].is_null(), "{}", composed.served);
    assert!(served[2]["body"].is_string(), "{}", composed.served);
    assert!(composed.served.get("how_to_read").is_some());
}

/// The cut falls exactly where the answer stops fitting: a ceiling equal to the
/// size of a two-item answer keeps two, and one less keeps one.
#[test]
fn a_cut_page_keeps_exactly_what_fits_under_the_ceiling() {
    let items = || {
        ["a", "b", "c"]
            .into_iter()
            .map(|id| PageItem::new(json!({"id": id, "pad": "x".repeat(200)})).named(id))
            .collect::<Vec<_>>()
    };
    let at = |ceiling| {
        let layer = Layer::items(
            "messages",
            Kind::Core,
            Tier::High,
            "recall",
            by_id_page(items()),
        )
        .with_count("count");
        compose(
            &Answer::new(json!({}), vec![layer]),
            Budget {
                layers: 1000,
                ceiling,
            },
            &BTreeSet::new(),
        )
    };
    let two = at(600);
    let kept_two = kept_ids(&two);
    assert!(kept_two.len() < 3, "{}", two.served);
    let exact = super::served_len(&two.served);
    assert_eq!(kept_ids(&at(exact)), kept_two);
    assert!(kept_ids(&at(exact - 1)).len() < kept_two.len());
}

fn page_layer(items: Vec<PageItem>, offset: usize, limit: usize, total: usize) -> Layer {
    Layer::items(
        "entities",
        Kind::Core,
        Tier::High,
        "list_entities",
        Page {
            items,
            what: "entities",
            offset,
            limit,
            total,
            not_shown: "not_shown",
            by_id: None,
        },
    )
}

fn paged(layer: Layer, ceiling: usize) -> Composed {
    compose(
        &Answer::new(core(), vec![layer]),
        Budget { layers: 0, ceiling },
        &BTreeSet::new(),
    )
}

#[test]
fn a1_pages_tile_with_a_limit_and_no_item_twice() {
    let all = ["alpha", "beta", "gamma", "delta", "epsilon"];
    let mut offset = 0;
    let mut seen = Vec::new();
    while offset < all.len() {
        let layer = page_layer(
            all[offset..]
                .iter()
                .map(|id| PageItem::new(json!({"id": id})))
                .collect(),
            offset,
            2,
            all.len(),
        );
        let composed = paged(layer, 400);
        let items = composed.served["entities"].as_array().unwrap();
        assert_eq!(items.len(), 2.min(all.len() - offset));
        seen.extend(
            items
                .iter()
                .map(|item| item["id"].as_str().unwrap().to_owned()),
        );
        offset += items.len();
        if offset < all.len() {
            assert_eq!(composed.served["not_shown"]["offset"], offset);
            assert_eq!(composed.served["not_shown"]["count"], all.len() - offset);
        } else {
            assert!(composed.served.get("not_shown").is_none());
        }
        assert!(composed.over_budget.is_none());
        assert!(crate::answer::served_len(&composed.served) <= 400);
    }
    assert_eq!(seen, all);
    let values: Vec<_> = all.iter().map(|id| json!({"id": id})).collect();
    let ceiling = crate::answer::served_len(&json!({"id": "thing:kettle", "entities": values}));
    let complete = paged(
        page_layer(
            values.into_iter().map(PageItem::new).collect(),
            0,
            all.len(),
            all.len(),
        ),
        ceiling,
    );
    assert_eq!(
        complete.served["entities"].as_array().unwrap().len(),
        all.len()
    );
    assert!(complete.served.get("not_shown").is_none());
    assert!(complete.over_budget.is_none());

    for (ceiling, beta_body) in [(100, 300), (63, 300), (100, 10)] {
        let complete = paged(
            page_layer(
                [("alpha", 300), ("beta", beta_body)]
                    .into_iter()
                    .map(|(id, size)| {
                        PageItem::new(json!({"id": id, "body": "x".repeat(size)}))
                            .degrade(json!({"id": id}))
                    })
                    .collect(),
                0,
                2,
                2,
            ),
            ceiling,
        );
        let items = complete.served["entities"].as_array().unwrap();
        assert_eq!(items.len(), 2, "ceiling {ceiling}: {}", complete.served);
        assert_eq!(items[0], json!({"id": "alpha"}));
        let beta = if beta_body == 10 {
            json!({"id": "beta", "body": "x".repeat(beta_body)})
        } else {
            json!({"id": "beta"})
        };
        assert_eq!(items[1], beta);
        assert!(complete.served.get("not_shown").is_none());
        assert!(complete.over_budget.is_none(), "{}", complete.served);
        assert!(crate::answer::served_len(&complete.served) <= ceiling);
    }
}

#[test]
fn a1_first_item_is_whole_then_degraded_then_the_smallest_over_budget_floor() {
    let whole = json!({"id": "alpha", "body": "x".repeat(300)});
    let small = json!({"id": "alpha"});
    let larger = json!({"id": "alpha", "body": "x".repeat(500)});
    let size = |item: &Value| {
        crate::answer::served_len(&json!({"id": "thing:kettle", "entities": [item]}))
    };
    for (degrade, ceiling, expected, over) in [
        (Some(small.clone()), size(&whole), whole.clone(), false),
        (Some(small.clone()), size(&whole) - 1, small.clone(), false),
        (Some(small.clone()), size(&small), small.clone(), false),
        (Some(small.clone()), size(&small) - 1, small.clone(), true),
        (None, size(&whole) - 1, whole.clone(), true),
        (Some(larger), 0, whole.clone(), true),
    ] {
        let mut item = PageItem::new(whole.clone());
        if let Some(degrade) = degrade {
            item = item.degrade(degrade);
        }
        let composed = paged(page_layer(vec![item], 0, 1, 1), ceiling);
        assert_eq!(
            composed.served["entities"],
            json!([expected]),
            "ceiling {ceiling}"
        );
        assert_eq!(composed.over_budget.is_some(), over, "ceiling {ceiling}");
        if over {
            assert_eq!(composed.served["over_budget"], size(&expected));
            assert_eq!(composed.over_budget, Some(size(&expected)));
        } else {
            assert!(crate::answer::served_len(&composed.served) <= ceiling);
        }
    }
}

#[test]
fn a1_a_tail_is_counted_inside_the_ceiling_and_keeps_its_named_key() {
    let values: Vec<_> = ["alpha", "beta", "gamma"]
        .into_iter()
        .map(|id| json!({"id": id, "body": "x".repeat(150)}))
        .collect();
    let ceiling = 450;
    let mut layer = page_layer(values.iter().cloned().map(PageItem::new).collect(), 0, 3, 3);
    layer.items.as_mut().unwrap().items[0] =
        PageItem::new(values[0].clone()).degrade(json!({"id": "alpha"}));
    layer.items.as_mut().unwrap().not_shown = "facts_not_shown";
    let composed = paged(layer, ceiling);
    let shown = composed.served["entities"].as_array().unwrap().len();
    assert_eq!(
        shown, 1,
        "the second record plus the continuation cannot fit"
    );
    assert!(crate::answer::served_len(&composed.served) <= ceiling);
    assert_eq!(composed.served["facts_not_shown"]["offset"], shown);
    assert_eq!(composed.served["facts_not_shown"]["count"], 3 - shown);
    assert!(
        composed.served["facts_not_shown"]["how_to_proceed"]
            .as_str()
            .unwrap()
            .contains(&shown.to_string())
    );
    assert!(composed.served.get("not_shown").is_none());
    assert!(composed.over_budget.is_none());
    let how = composed.served["facts_not_shown"]["how_to_proceed"]
        .as_str()
        .unwrap();
    assert!(!how.contains('\n') && !how.contains("  "));
    assert_eq!(
        composed.served["entities"][0], values[0],
        "the first whole form fits beside the continuation"
    );
}

#[test]
fn a1_past_the_end_differs_from_an_empty_population() {
    let past = paged(page_layer(vec![], 9, 2, 5), 500);
    assert_eq!(past.served["entities"], json!([]));
    assert!(past.served["past_the_end"].is_string());
    assert!(past.served["past_the_end"].as_str().unwrap().contains('5'));
    let text = past.served["past_the_end"].as_str().unwrap();
    assert!(!text.contains('\n') && !text.contains("  "));
    assert!(past.served.get("not_shown").is_none());
    let empty = paged(page_layer(vec![], 0, 2, 0), 500);
    assert_eq!(empty.served["entities"], json!([]));
    assert!(empty.served.get("past_the_end").is_none());
    assert!(empty.served.get("not_shown").is_none());
}

#[test]
fn a1_an_offset_inside_the_total_is_not_past_the_end() {
    let items = (4..=5).map(|n| PageItem::new(json!({"id": n}))).collect();
    let inside = paged(page_layer(items, 3, 2, 5), 500);
    assert_eq!(inside.served["entities"].as_array().map(Vec::len), Some(2));
    assert!(inside.served.get("past_the_end").is_none());
    let past = paged(page_layer(vec![], 5, 2, 5), 500);
    assert!(past.served["past_the_end"].is_string());
}

#[test]
fn a1_layer_budget_does_not_charge_the_core_but_the_ceiling_does() {
    let core = json!({"id": "thing:kettle", "body": "x".repeat(1000)});
    let layer = sized("a", Kind::Detail, Tier::High, 160);
    let expected = layer.body.clone();
    let answer = Answer::new(core.clone(), vec![layer]);
    let strict = compose(&answer, Budget::of_setting(true), &BTreeSet::new());
    assert_eq!(strict.served["a"], expected);
    assert_eq!(strict.served["body"], core["body"]);
    let capped = compose(
        &answer,
        Budget {
            layers: 2400,
            ceiling: 1100,
        },
        &BTreeSet::new(),
    );
    assert!(capped.served.get("a").is_none());
    assert_eq!(capped.served["body"], core["body"]);
    assert!(crate::answer::served_len(&capped.served) <= 1100);
}

#[test]
fn a1_core_pages_use_the_ceiling_and_auxiliary_pages_use_the_layer_allowance() {
    let make = |kind| {
        let mut layer = page_layer(
            (0..4)
                .map(|n| PageItem::new(json!({"id": n, "body": "x".repeat(150)})))
                .collect(),
            0,
            4,
            4,
        );
        layer.kind = kind;
        layer.outside_budget = false;
        layer
    };
    for layers in [0, 160] {
        let core = compose(
            &Answer::new(core(), vec![make(Kind::Core)]),
            Budget {
                layers,
                ceiling: 500,
            },
            &BTreeSet::new(),
        );
        assert_eq!(core.served["entities"].as_array().unwrap().len(), 1);
        assert!(core.over_budget.is_none());
        assert!(crate::answer::served_len(&core.served) <= 500);
    }
    let auxiliary = compose(
        &Answer::new(core(), vec![make(Kind::Detail)]),
        Budget {
            layers: 160,
            ceiling: 1000,
        },
        &BTreeSet::new(),
    );
    assert!(auxiliary.served.get("entities").is_none());
    assert_eq!(left(&auxiliary), ["entities"]);
    let partial = compose(
        &Answer::new(core(), vec![make(Kind::Detail)]),
        Budget {
            layers: 400,
            ceiling: 1000,
        },
        &BTreeSet::new(),
    );
    assert_eq!(partial.served["entities"].as_array().unwrap().len(), 1);
    assert_eq!(partial.served["not_shown"]["offset"], 1);
    let note = sized("note", Kind::Detail, Tier::High, 160);
    let expected = note.body.clone();
    let with_note = compose(
        &Answer::new(core(), vec![make(Kind::Core), note]),
        Budget {
            layers: 160,
            ceiling: 1000,
        },
        &BTreeSet::new(),
    );
    assert_eq!(with_note.served["note"], expected);
    assert_eq!(with_note.served["entities"].as_array().unwrap().len(), 4);
}

#[test]
fn a1_mandatory_pages_reserve_each_others_first_item_floor() {
    let alpha = json!({"id": "alpha", "body": "x".repeat(400)});
    let alpha_small = json!({"id": "alpha"});
    let beta = json!({"id": "beta", "body": "x".repeat(700)});
    let beta_small = json!({"id": "beta", "body": "x".repeat(200)});
    for (ceiling, first_whole, over) in
        [(500, false, false), (700, true, false), (284, false, true)]
    {
        let first = page_layer(
            vec![PageItem::new(alpha.clone()).degrade(alpha_small.clone())],
            0,
            1,
            1,
        );
        let second = Layer::items(
            "records",
            Kind::Core,
            Tier::High,
            "recall",
            Page {
                items: vec![PageItem::new(beta.clone()).degrade(beta_small.clone())],
                what: "records",
                offset: 0,
                limit: 1,
                total: 1,
                not_shown: "records_not_shown",
                by_id: None,
            },
        );
        let composed = compose(
            &Answer::new(core(), vec![first, second]),
            Budget { layers: 0, ceiling },
            &BTreeSet::new(),
        );
        assert_eq!(
            composed.served["entities"],
            json!([if first_whole { &alpha } else { &alpha_small }]),
            "ceiling {ceiling}: {}",
            composed.served,
        );
        assert_eq!(
            composed.served["records"],
            json!([beta_small]),
            "ceiling {ceiling}"
        );
        assert_eq!(composed.over_budget.is_some(), over, "ceiling {ceiling}");
        if over {
            assert_eq!(composed.over_budget, Some(285));
            assert_eq!(composed.served["over_budget"], 285);
        } else {
            assert!(crate::answer::served_len(&composed.served) <= ceiling);
        }
    }
}

#[test]
fn a1_page_metadata_cannot_overwrite_the_core_or_another_layer() {
    for key in ["not_shown", "past_the_end"] {
        let core = json!({key: "alpha"});
        assert!(
            std::panic::catch_unwind(|| Answer::new(core, vec![page_layer(vec![], 0, 1, 0)]))
                .is_err(),
            "core key {key}"
        );
    }
    let first = page_layer(vec![], 0, 1, 0);
    let second = Layer::items(
        "records",
        Kind::Detail,
        Tier::High,
        "recall",
        Page {
            items: vec![],
            what: "records",
            offset: 0,
            limit: 1,
            total: 0,
            not_shown: "not_shown",
            by_id: None,
        },
    );
    assert!(std::panic::catch_unwind(|| Answer::new(core(), vec![first, second])).is_err());
}

#[test]
fn a7c_refusal_core_uses_the_composer_floor() {
    let ceiling = jojobot_domain::text::ANSWER_CEILING;
    for size in [16, ceiling + 1] {
        let way = "x".repeat(size);
        let result = crate::answer::misused(way.clone());
        let body = compose(&result, Budget::of_setting(false), &BTreeSet::new()).served;
        assert_eq!(body["status"], "blocked");
        assert_eq!(body["wrote"], false);
        assert_eq!(body["how_to_proceed"], way);
        if size > ceiling {
            assert!(
                body["over_budget"]
                    .as_u64()
                    .is_some_and(|floor| floor > ceiling as u64),
                "{body}"
            );
        } else {
            assert!(body.get("over_budget").is_none(), "{body}");
        }
    }
}

#[test]
fn a7c_helper_layers_append_and_filter_taught_domains() {
    let layers = vec![
        super::teaching_layer("alpha_note", Tier::High, "recall", "alpha").taught_once("alpha"),
        super::teaching_layer("beta_note", Tier::High, "recall", "beta").taught_once("beta"),
    ];
    let answer = Answer::new(core(), layers);
    let ceiling = jojobot_domain::text::ANSWER_CEILING;
    let both = within(&answer, ceiling, &BTreeSet::new());
    assert_eq!(both.served["teaching"], json!(["beta", "alpha"]));
    let taught = within(&answer, ceiling, &BTreeSet::from(["alpha"]));
    assert_eq!(taught.served["teaching"], json!(["beta"]));
    assert!(taught.left_out.is_empty());
    let omitted = compose(&answer, Budget { layers: 0, ceiling }, &BTreeSet::new());
    assert!(omitted.served.get("teaching").is_none());
    assert_eq!(left(&omitted), vec!["beta_note", "alpha_note"]);
}

#[test]
fn scalar_slot_metadata_preserves_a_core_field_outside_teaching() {
    use jiff::civil::date;
    use jojobot_domain::memory::types::{Displaced, Field, ValueType};

    let layers = super::type_displaced_layers(
        "id",
        "roster-a",
        Some(&Displaced {
            name: "roster-a".into(),
            fields: vec![Field::new("shift_lead", ValueType::Reference)],
            replaced_on: date(2026, 4, 18),
        }),
        Tier::High,
        "recall",
    );
    let result = within(
        &Answer::new(core(), layers),
        jojobot_domain::text::ANSWER_CEILING,
        &BTreeSet::new(),
    );
    assert_eq!(result.served["id"], "thing:kettle");
    let notes = result.served["type_displaced"].as_array().unwrap();
    assert_eq!(notes.len(), 1);
    assert!(notes[0].as_str().unwrap().contains("shift_lead"));
    assert!(result.served.get("teaching").is_none());
}

#[test]
fn a7c_type_displaced_layers_preserve_both_arguments() {
    use jiff::civil::date;
    use jojobot_domain::memory::types::{Displaced, Field, ValueType};
    let mut layers = Vec::new();
    for (layer_name, name, key) in [
        ("answers_type_displaced", "roster-a", "shift_lead"),
        ("fits_type_displaced", "roster-b", "cover"),
    ] {
        layers.extend(super::type_displaced_layers(
            layer_name,
            name,
            Some(&Displaced {
                name: name.into(),
                fields: vec![Field::new(key, ValueType::Reference)],
                replaced_on: date(2026, 4, 18),
            }),
            Tier::High,
            "recall",
        ));
    }
    assert!(
        super::type_displaced_layers("absent", "roster-a", None, Tier::High, "recall").is_empty()
    );
    let answer = Answer::new(core(), layers);
    let result = within(
        &answer,
        jojobot_domain::text::ANSWER_CEILING,
        &BTreeSet::new(),
    );
    let notes = result.served["type_displaced"].as_array().unwrap();
    assert_eq!(notes.len(), 2);
    for (name, key) in [("roster-a", "shift_lead"), ("roster-b", "cover")] {
        let text = notes
            .iter()
            .filter_map(Value::as_str)
            .find(|text| text.contains(name))
            .expect("each argument has its note");
        assert!(text.contains(key), "{text}");
        assert!(!text.contains('\n') && !text.contains("  "), "{text}");
    }
}

#[test]
fn a7c_helper_facts_survive_a_zero_layer_budget() {
    use jiff::civil::date;
    let mut layers = super::delta_layers(vec![
        super::Difference::between("provenance", Some("inference"), "testimony").unwrap(),
    ]);
    layers.extend(super::recorded_at_mismatch_layers(
        date(2026, 3, 15),
        date(2026, 3, 1),
    ));
    layers.extend(super::reach_layers(
        vec!["status".into()],
        vec!["purpose".into()],
    ));
    layers.extend(super::postcondition_layers("alpha".into()));
    layers.extend(super::left_the_thing_layers(Vec::new()));
    let answer = Answer::new(core(), layers);
    let ceiling = jojobot_domain::text::ANSWER_CEILING;
    let tight = compose(&answer, Budget { layers: 0, ceiling }, &BTreeSet::new());
    assert_eq!(tight.served["delta"][0]["field"], "provenance");
    assert_eq!(tight.served["delta"][0]["sent"], "inference");
    assert_eq!(tight.served["delta"][0]["stored"], "testimony");
    assert_eq!(tight.served["reached_the_thing"], json!(["status"]));
    assert_eq!(tight.served["stayed_on_the_record"], json!(["purpose"]));
    assert_eq!(tight.served["postcondition"], "alpha");
    assert_eq!(tight.served["left_the_thing"], json!([]));
    for key in ["delta_note", "recorded_at_note"] {
        assert!(tight.served.get(key).is_none());
        assert!(left(&tight).contains(&key));
    }
    let normal = within(&answer, ceiling, &BTreeSet::new());
    assert_eq!(normal.served["delta"], tight.served["delta"]);
    let note = normal.served["recorded_at_note"].as_str().unwrap();
    assert!(note.contains("2026-03-15") && note.contains("2026-03-01"));
    assert!(!note.contains('\n') && !note.contains("  "));
    assert!(super::delta_layers(Vec::new()).is_empty());
    assert!(super::echoes_defaults_layers(&[]).is_empty());
}

#[test]
fn a7c_text_edit_layers_use_the_real_edit_result_and_keep_cut_marks() {
    use jojobot_domain::memory::text_edit::{TextEdit, TextField, apply_text_edit};
    use jojobot_domain::memory::{EntityId, FactAddress, FactId};
    let address = FactAddress::new(EntityId::person("person:alpha"), FactId("f1".into()));
    let before = "α".repeat(150);
    let after = "β".repeat(160);
    let (_, edited) = apply_text_edit(
        &address,
        &before,
        &TextEdit {
            field: TextField::Details,
            find: before.clone(),
            replace: after.clone(),
        },
    )
    .unwrap();
    let answer = Answer::new(core(), super::text_edit_layers(&edited));
    let served = compose(
        &answer,
        Budget {
            layers: 0,
            ceiling: 28000,
        },
        &BTreeSet::new(),
    )
    .served;
    assert_eq!(served["text_edit"]["field"], "details");
    assert_eq!(served["text_edit"]["bytes_before"], before.len());
    assert_eq!(served["text_edit"]["bytes_after"], after.len());
    assert_eq!(
        served["text_edit"]["changed_span"],
        json!({"start":0,"end":after.len()})
    );
    for (key, whole) in [("removed", before), ("inserted", after)] {
        let shown = served["text_edit"][key].as_str().unwrap();
        assert!(whole.starts_with(shown) && shown.len() < whole.len());
        assert_eq!(shown.len(), 240);
        assert_eq!(served["text_edit"][format!("{key}_cut")], true);
        assert_eq!(served["text_edit"][format!("{key}_bytes")], whole.len());
    }
}

#[test]
fn a7c_caller_refusals_use_the_composer_floor() {
    let ceiling = jojobot_domain::text::ANSWER_CEILING;
    for size in [16, ceiling + 1] {
        let way = "x".repeat(size);
        let result = crate::caller::handle_declined("alpha", way.clone());
        let body = crate::harness::json_of(&result);
        assert_eq!(body["attempted"], "alpha");
        assert_eq!(body["refusal_code"], "HandleDeclined");
        assert_eq!(body["status"], "blocked");
        assert_eq!(body["wrote"], false);
        assert_eq!(body["how_to_proceed"], way);
        if size > ceiling {
            assert!(
                body["over_budget"]
                    .as_u64()
                    .is_some_and(|floor| floor > ceiling as u64)
            );
        } else {
            assert!(body.get("over_budget").is_none());
        }
    }
    let unbound = crate::harness::json_of(&crate::caller::session_unbound());
    assert_eq!(unbound["status"], "blocked");
    assert_eq!(unbound["wrote"], false);
    assert!(unbound.get("attempted").is_none());
}

/// An untaught list in the exclusions slot and an omitted layer are served in
/// one `left_out`. A taught list leaves the omission there alone.
#[test]
fn an_untaught_list_and_an_omitted_layer_share_one_left_out() {
    let list = Layer::new(
        "default_exclusions",
        Kind::Note,
        Tier::High,
        "search",
        json!(["retracted claims"]),
    )
    .in_slot(LEFT_OUT_KEY)
    .taught_once("list")
    .outside_the_budget();
    let answer = Answer::new(
        core(),
        vec![list, sized("omitted", Kind::Detail, Tier::High, 30)],
    );
    for (taught, listed) in [(BTreeSet::new(), true), (BTreeSet::from(["list"]), false)] {
        let budget = Budget {
            layers: 0,
            ceiling: usize::MAX,
        };
        let served = compose(&answer, budget, &taught).served;
        let left_out = served[LEFT_OUT_KEY].to_string();
        assert!(left_out.contains("omitted"), "{served}");
        assert_eq!(left_out.contains("retracted"), listed, "{served}");
    }
}

// Set to add one record at a time from the first, the answer that halving has
// to match.
thread_local! {
    pub(super) static ONE_AT_A_TIME: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// A cut page halves to where it starts. It renders far fewer times than it
/// keeps records, and its bytes are those of adding one record at a time, at
/// every ceiling.
#[test]
fn a_halved_cut_page_answers_as_one_record_at_a_time_does() {
    let renders = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = renders.clone();
    let layer = page_layer(
        (0..200)
            .map(|at| PageItem::new(json!({"id": at, "pad": "x".repeat(80)})))
            .collect(),
        0,
        usize::MAX,
        200,
    )
    .with_frame(move |_, _| {
        counted.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    });
    let composed = paged(layer, 10_000);
    let kept = composed.served["entities"].as_array().unwrap().len();
    assert!((50..200).contains(&kept), "{kept}");
    let renders = renders.load(std::sync::atomic::Ordering::Relaxed);
    assert!(renders <= 20, "{renders} renders for {kept} records");

    let record = |at: usize| {
        let long = [10, 90, 30, 200, 5][at % 5];
        json!({"id": format!("alpha-{at}"), "body": "x".repeat(long)})
    };
    let plain = || {
        (0..24)
            .map(|at| PageItem::new(record(at)).named(format!("alpha-{at}")))
            .collect::<Vec<_>>()
    };
    let with_smaller_forms = || {
        (0..24)
            .map(|at| {
                let item = PageItem::new(record(at)).named(format!("alpha-{at}"));
                if at % 3 == 0 {
                    item.degrade(json!({"id": format!("alpha-{at}")}))
                } else {
                    item
                }
            })
            .collect::<Vec<_>>()
    };
    let framed = page_layer(plain(), 0, usize::MAX, 24).with_frame(|frame, selected| {
        let characters: usize = selected.iter().map(|item| super::served_len(item)).sum();
        frame.insert("item_characters".into(), characters.into());
    });
    let shapes = [
        ("plain", page_layer(plain(), 0, usize::MAX, 24)),
        (
            "smaller forms",
            page_layer(with_smaller_forms(), 0, usize::MAX, 24),
        ),
        (
            "read on from an offset",
            page_layer(plain(), 7, usize::MAX, 31),
        ),
        ("a limit below the items", page_layer(plain(), 0, 15, 24)),
        (
            "a window of more",
            page_layer(with_smaller_forms(), 100, 20, 900),
        ),
        ("framed", framed),
        (
            "left out by id",
            Layer::items(
                "messages",
                Kind::Core,
                Tier::High,
                "recall",
                by_id_page(with_smaller_forms()),
            ),
        ),
    ];
    for (shape, layer) in shapes {
        let whole = super::served_len(&paged(layer.clone(), usize::MAX).served);
        for ceiling in 0..=whole + 1 {
            let halved = paged(layer.clone(), ceiling);
            ONE_AT_A_TIME.set(true);
            let one_at_a_time = paged(layer.clone(), ceiling);
            ONE_AT_A_TIME.set(false);
            assert_eq!(
                halved.served.to_string(),
                one_at_a_time.served.to_string(),
                "{shape} at {ceiling}"
            );
        }
    }
}

/// **A page whose left-out ids alone pass the ceiling is not fitted one item at
/// a time.** Nothing fits, so the answer is one smaller item and every other id,
/// and finding that takes a number of measures that grows with the digits of the
/// page's length, not with the length.
#[test]
fn a_page_whose_left_out_ids_pass_the_ceiling_is_measured_a_few_times() {
    let items = (0..400)
        .map(|n| {
            let id = format!("message-{n:04}");
            PageItem::new(json!({"id": id, "body": "x".repeat(200)}))
                .named(id.clone())
                .degrade(json!({"id": id, "body_elided": true}))
        })
        .collect();
    let page = Page {
        items,
        what: "messages",
        offset: 0,
        limit: usize::MAX,
        total: 400,
        not_shown: "not_shown",
        by_id: Some(ById {
            how_to_proceed: "read one by its id",
            cut_note: ("how_to_read", "some were left out"),
        }),
    };
    let measures = std::cell::Cell::new(0);
    let widest = std::cell::Cell::new(0);
    let mut served = Map::new();
    page.fit_measured("messages", &mut served, 1_000, &|_, _| {}, &|fields| {
        measures.set(measures.get() + 1);
        let carried = fields["messages"].as_array().map_or(0, Vec::len);
        widest.set(widest.get().max(carried));
        super::served_len(&Value::Object(fields.clone()))
    });
    assert_eq!(
        served["messages"],
        json!([{"id": "message-0000", "body_elided": true}])
    );
    assert_eq!(served["not_shown"]["count"], 399);
    assert!(measures.get() <= 30, "measured {} times", measures.get());
    // Five items pass the ceiling by their own size, so no measure carries more.
    assert!(
        widest.get() <= 5,
        "a measure carried {} items",
        widest.get()
    );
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
        assert_eq!(super::served_len(&value), ships.to_string().chars().count());
    }
}

#[test]
fn served_length_counts_escaped_characters_and_not_bytes() {
    let value = json!({"a": "é\"\n\u{1}"});
    // {"a":"é\"\n\u0001"}
    assert_eq!(crate::answer::served_len(&value), 19);
}

#[test]
fn only_null_keys_leave_an_answer() {
    let mut body = json!({"a": "", "b": [], "c": {}, "d": false, "e": 0, "f": null});
    crate::answer::strip_nulls(&mut body);
    assert_eq!(body, json!({"a": "", "b": [], "c": {}, "d": false, "e": 0}));
}

#[test]
fn a_text_edit_is_cut_before_the_character_the_limit_falls_in() {
    use jojobot_domain::memory::text_edit::{TextEdit, TextField, apply_text_edit};
    use jojobot_domain::memory::{EntityId, FactAddress, FactId};
    let address = FactAddress::new(EntityId::person("person:alpha"), FactId("f1".into()));
    // One byte and then three each: the limit of 240 falls inside a character.
    let before = format!("a{}", "€".repeat(100));
    let (_, edited) = apply_text_edit(
        &address,
        &before,
        &TextEdit {
            field: TextField::Details,
            find: before.clone(),
            replace: "b".into(),
        },
    )
    .unwrap();
    let answer = Answer::new(core(), crate::answer::text_edit_layers(&edited));
    let served = paged_layers(answer, 0).served;
    let removed = served["text_edit"]["removed"].as_str().unwrap();
    assert_eq!(removed.len(), 238);
    assert!(before.starts_with(removed));
}

fn paged_layers(answer: Answer, layers: usize) -> Composed {
    compose(
        &answer,
        Budget {
            layers,
            ceiling: 28_000,
        },
        &BTreeSet::new(),
    )
}

fn one_page(notes: Vec<ConditionalNote>, extra: Vec<Layer>) -> Answer {
    let mut layers = vec![page_layer(vec![PageItem::new(json!("alpha"))], 0, 1, 1)];
    layers.extend(extra);
    Answer::new(core(), layers).with_notes(notes)
}

#[test]
fn conditional_notes_compete_by_tier_and_then_by_cost() {
    for (first, second, served) in [
        (
            (Tier::Medium, "cheap".to_string()),
            (Tier::High, "dear ".repeat(20)),
            "dear ".repeat(20),
        ),
        (
            (Tier::High, "dear ".repeat(20)),
            (Tier::High, "cheap".to_string()),
            "cheap".to_string(),
        ),
    ] {
        let first = teaching_note("first_note", first.0, &first.1);
        let second = teaching_note("second_note", second.0, &second.1);
        let room = first.cost.max(second.cost);
        let notes = vec![first.when_page(|_| true), second.when_page(|_| true)];
        let composed = paged_layers(one_page(notes, Vec::new()), room);
        assert_eq!(composed.served["teaching"], json!([served]));
    }
}

#[test]
fn a_detail_beside_the_page_is_charged_against_a_conditional_note() {
    let detail = || sized("held", Kind::Detail, Tier::High, 60);
    let note = || teaching_note("claims_note", Tier::Medium, "alpha");
    let both = detail().cost + note().cost;
    for (room, taught) in [(both, true), (both - 1, false)] {
        let answer = one_page(vec![note().when_page(|_| true)], vec![detail()]);
        let composed = paged_layers(answer, room);
        assert!(composed.served["held"].is_string(), "{}", composed.served);
        assert_eq!(
            composed.served.get("teaching").is_some(),
            taught,
            "room {room}"
        );
    }
}

#[test]
fn a_layer_sharing_a_domain_with_a_conditional_note_is_not_served() {
    let note = teaching_note("claims_note", Tier::Medium, "when paged")
        .taught_once("alpha")
        .when_page(|_| false);
    let beside = teaching_note("always_note", Tier::High, "always").taught_once("alpha");
    let composed = paged_layers(one_page(vec![note], vec![beside]), 28_000);
    assert!(
        composed.served.get("teaching").is_none(),
        "{}",
        composed.served
    );
}

#[test]
fn when_no_first_form_fits_alone_the_earlier_item_is_enriched_first() {
    let whole = |id: &str| json!({"id": id, "body": "x".repeat(20)});
    let small = |id: &str| json!({"id": id});
    let items = ["alpha", "beta"]
        .into_iter()
        .map(|id| PageItem::new(whole(id)).degrade(small(id)))
        .collect();
    let expected = [whole("alpha"), small("beta")];
    let ceiling = crate::answer::served_len(&json!({"id": "thing:kettle", "entities": expected}));
    let composed = paged(page_layer(items, 0, 2, 2), ceiling);
    assert_eq!(composed.served["entities"], json!(expected));
}

#[test]
fn a_page_stops_at_the_first_item_that_fits_in_no_form() {
    let items = [("alpha", 10), ("beta", 1000), ("gamma", 10)]
        .into_iter()
        .map(|(id, size)| PageItem::new(json!({"id": id, "body": "x".repeat(size)})))
        .collect();
    let composed = paged(page_layer(items, 0, 3, 3), 300);
    assert_eq!(
        composed.served["entities"],
        json!([{"id": "alpha", "body": "x".repeat(10)}])
    );
}

#[test]
fn a_whole_page_that_fits_is_not_cut_for_the_pointer_it_would_not_carry() {
    let items = || {
        vec![
            PageItem::new(json!({"id": "alpha", "body": "x".repeat(400)}))
                .degrade(json!({"id": "alpha"})),
            PageItem::new(json!({"id": "beta"})),
        ]
    };
    let expected = [
        json!({"id": "alpha", "body": "x".repeat(400)}),
        json!({"id": "beta"}),
    ];
    let ceiling = crate::answer::served_len(&json!({"id": "thing:kettle", "entities": expected}));
    let composed = paged(page_layer(items(), 0, 2, 2), ceiling);
    assert_eq!(composed.served["entities"], json!(expected));
}

#[test]
fn a_prefix_of_smaller_forms_is_tried_when_no_first_item_fits_and_is_then_enriched() {
    let item = |id: &str, extra: usize| {
        PageItem::new(json!({"id": id, "body": "x".repeat(extra)})).degrade(json!({"id": id}))
    };
    // Both items fit only as the complete page, which names nothing left out.
    let expected = json!([{"id": "alpha"}, {"id": "beta", "body": "y".repeat(20)}]);
    let beta = PageItem::new(expected[1].clone()).degrade(json!({"id": "beta"}));
    let ceiling = crate::answer::served_len(&json!({"id": "thing:kettle", "entities": expected}));
    let composed = paged(page_layer(vec![item("alpha", 400), beta], 0, 2, 2), ceiling);
    assert_eq!(composed.served["entities"], expected);
    assert!(
        composed.served.get("not_shown").is_none(),
        "{}",
        composed.served
    );
    assert_eq!(composed.over_budget, None);
}

#[test]
fn a_note_that_does_not_fit_joins_the_account_in_the_richest_form_that_holds_it() {
    let names = ["first_note", "second_note"];
    let omitted = names.map(omission);
    let grouped = json!({
        "id": "thing:kettle",
        "entities": ["alpha"],
        "left_out": crate::answer::compose::account(&omitted, Form::Grouped),
    });
    let ceiling = crate::answer::served_len(&grouped);
    let notes = names
        .map(|name| teaching_note(name, Tier::Medium, &"note ".repeat(60)).when_page(|_| true));
    let answer = Answer::new(
        core(),
        vec![page_layer(vec![PageItem::new(json!("alpha"))], 0, 1, 1)],
    )
    .with_notes(notes.to_vec());
    let composed = compose(
        &answer,
        Budget {
            layers: 1_000,
            ceiling,
        },
        &BTreeSet::new(),
    );
    assert_eq!(composed.form, Form::Grouped, "{}", composed.served);
    assert_eq!(composed.served, grouped);
    assert_eq!(composed.over_budget, None);
}
