//! "I asked the board and it said no. What do I send instead?"
//!
//! **A refusal of a question over keys names the call that fixes it, and the
//! story makes that call.** Each case reads the refusal, makes the call it
//! names, and asserts the answer, so the advice is proven to work and not only
//! printed. The negative stands beside each: a refusal that says one thing does
//! not say it for a caller who made a different mistake.
//!
//! The board is a list of chores: the gate is open and due soon, the fence is
//! open and due later, the porch is done, and the shelf holds no status.

use serde_json::json;

use super::dsl::{Answer, Session, Story};

/// The chores board, and the declaration that makes `due` a date, `size` a
/// number and `touches` a list.
async fn a_board(s: &Session) {
    s.call(
        "declare_type",
        json!({
            "name": "board",
            "fields": [
                { "key": "due", "holds": "date" },
                { "key": "size", "holds": "number" },
                { "key": "touches", "holds": "list:text" },
            ],
        }),
    )
    .await
    .says("\"name\":\"board\"");
    s.add("person:milhouse", "Milhouse").await;
    for (handle, name) in [
        ("thing:fix-the-gate", "Fix the gate"),
        ("thing:paint-the-fence", "Paint the fence"),
        ("thing:sweep-the-porch", "Sweep the porch"),
        ("thing:sort-the-shelf", "Sort the shelf"),
    ] {
        s.add(handle, name).await;
    }
    s.event_with(
        "thing:fix-the-gate",
        "open, due in three days",
        json!({
            "status": "now", "size": "10", "due": "2026-10-12", "rank": "10",
            "touches": "hammer, ladder", "owner": "person:milhouse",
        }),
        &[],
    )
    .await;
    s.event_with(
        "thing:paint-the-fence",
        "open, due next month",
        json!({
            "status": "next", "size": "2", "due": "2026-11-20", "rank": "2",
            "touches": "hammer", "owner": "person:milhouse",
        }),
        &[],
    )
    .await;
    s.event_with(
        "thing:sweep-the-porch",
        "finished last week",
        json!({ "status": "done", "due": "2026-10-01", "owner": "person:milhouse" }),
        &[],
    )
    .await;
    s.event_with(
        "thing:sort-the-shelf",
        "nobody gave it a status",
        json!({ "note": "holds no status" }),
        &[],
    )
    .await;
}

/// The advice a refusal carries, as one string.
fn advice(refusal: &Answer) -> String {
    refusal.json()["how_to_proceed"]
        .as_str()
        .unwrap_or_else(|| panic!("a refusal carries advice: {}", refusal.raw()))
        .to_string()
}

/// The text of `advice` between `start` and the next `end` after it, so a story
/// makes the call the refusal names rather than the one it already knew.
fn between<'a>(advice: &'a str, start: &str, end: &str) -> &'a str {
    let from = advice
        .find(start)
        .unwrap_or_else(|| panic!("the advice has no {start:?}: {advice}"))
        + start.len();
    let rest = &advice[from..];
    let to = rest
        .find(end)
        .unwrap_or_else(|| panic!("the advice has no {end:?} after {start:?}: {advice}"));
    &rest[..to]
}

/// A board whose keys no type declares, so an ordering on them is not licensed.
async fn an_undeclared_board(s: &Session) {
    for (handle, name, size, touches) in [
        ("thing:fix-the-gate", "Fix the gate", "10", "hammer, ladder"),
        ("thing:paint-the-fence", "Paint the fence", "2", "hammer"),
    ] {
        s.add(handle, name).await;
        s.event_with(
            handle,
            "a record",
            json!({ "size": size, "touches": touches }),
            &[],
        )
        .await;
    }
}

/// **A doubled equals sign and a quoted date are refused with what to write**, and
/// the call they name answers.
#[tokio::test]
async fn a_parse_refusal_names_the_spelling_that_works() {
    let story = Story::begin("bot:otto").await;
    let s = story.session_on("2026-10-09", None).await;
    a_board(&s).await;

    let refusal = s
        .refused(
            "recall",
            json!({ "kind": "thing", "where": "status == done" }),
        )
        .await;
    // The spelling is read from the refusal, not from the sent query: the sent
    // query holds the doubled sign itself, so a needle on it proves nothing.
    let advice = advice(&refusal);
    let fix = between(&advice, "equality is written with one: ", ", not ");
    let fixed = s
        .call("recall", json!({ "kind": "thing", "where": fix }))
        .await;
    assert_eq!(fixed.ids(), ["thing:sweep-the-porch"], "{}", fixed.raw());

    s.refused(
        "recall",
        json!({ "kind": "thing", "where": "due < \"2026-10-15\"" }),
    )
    .await
    .says("literal");
    let fixed = s
        .call(
            "recall",
            json!({ "kind": "thing", "where": "due < 2026-10-15" }),
        )
        .await;
    assert_eq!(
        fixed.ids(),
        ["thing:fix-the-gate", "thing:sweep-the-porch"],
        "{}",
        fixed.raw()
    );
}

/// **A key held on records and not on the thing is refused with the scope that
/// asks it**, through a plain call and through a view. A misspelt key is refused
/// without that advice.
#[tokio::test]
async fn a_key_held_on_records_names_the_scope_that_asks_it() {
    let story = Story::begin("bot:otto").await;
    let s = story.session_on("2026-10-09", None).await;
    for (handle, name, colour) in [
        ("thing:fix-the-gate", "Fix the gate", "red"),
        ("thing:paint-the-fence", "Paint the fence", "blue"),
    ] {
        s.add(handle, name).await;
        // An own field: it stays on the record and never reaches the thing.
        s.call(
            "capture",
            json!({"subject": handle, "content": "painted", "provenance": "testimony",
                   "fields": {"colour": colour}}),
        )
        .await;
    }
    s.call(
        "add_entity",
        json!({"kind": "view", "handle": "marked-things", "name": "Red things",
               "source": "user-named",
               "sets": {"selects": "thing", "where": "colour = red"}}),
    )
    .await;

    // The plain call: the refusal names the scope, and that call answers.
    s.refused("recall", json!({"kind": "thing", "where": "colour = red"}))
        .await
        .says("scope")
        .says("record");
    let fixed = s
        .call(
            "recall",
            json!({"kind": "thing", "where": "colour = red", "scope": "record"}),
        )
        .await;
    assert_eq!(fixed.ids(), ["thing:fix-the-gate"], "{}", fixed.raw());

    // Through the view: the refusal names the view, and the scope beside it answers.
    s.refused("recall", json!({"view": "marked-things"}))
        .await
        .says("marked-things")
        .says("scope");
    let fixed = s
        .call(
            "recall",
            json!({"view": "marked-things", "scope": "record"}),
        )
        .await;
    assert_eq!(fixed.ids(), ["thing:fix-the-gate"], "{}", fixed.raw());

    // The negative: a key no scope holds is a spelling mistake, and the refusal
    // does not send the caller to a scope.
    let misspelt = s
        .refused("recall", json!({"kind": "thing", "where": "colur = red"}))
        .await;
    assert!(
        !misspelt.raw().contains("scope"),
        "a misspelt key is not a scope mistake: {}",
        misspelt.raw()
    );
}

/// **A comparison no declaration licenses is refused with the declaration to make**,
/// and making it answers.
#[tokio::test]
async fn a_licence_refusal_names_the_type_to_declare() {
    let story = Story::begin("bot:otto").await;
    let s = story.session_on("2026-10-09", None).await;
    an_undeclared_board(&s).await;

    // The declaration is read from the refusal: its type, its key and what the
    // key holds. The sent query holds `size` itself, so a needle on it proves
    // nothing about what the refusal advises.
    let refusal = s
        .refused("recall", json!({"kind": "thing", "where": "size > 3"}))
        .await;
    refusal.says("declare_type");
    let advice_for_size = advice(&refusal);
    let advised = between(&advice_for_size, "name \"", "\" with a field key");
    let declared = advised;
    let size = json!({
        "key": between(&advice_for_size, "field key \"", "\" holding"),
        "holds": between(&advice_for_size, "holding \"", "\""),
    });
    s.call(
        "declare_type",
        json!({"name": declared, "fields": [size.clone()]}),
    )
    .await;
    let fixed = s
        .call("recall", json!({"kind": "thing", "where": "size > 3"}))
        .await;
    assert_eq!(fixed.ids(), ["thing:fix-the-gate"], "{}", fixed.raw());

    let refusal = s
        .refused(
            "recall",
            json!({"kind": "thing", "where": "touches contains hammer"}),
        )
        .await;
    refusal.says("declare_type");
    let advice_for_touches = advice(&refusal);
    let declared = between(&advice_for_touches, "name \"", "\" with a field key");
    let touches = json!({
        "key": between(&advice_for_touches, "field key \"", "\" holding"),
        "holds": between(&advice_for_touches, "holding \"", "\""),
    });
    s.call(
        "declare_type",
        json!({"name": declared, "fields": [size, touches]}),
    )
    .await;
    let fixed = s
        .call(
            "recall",
            json!({"kind": "thing", "where": "touches contains hammer"}),
        )
        .await;
    assert_eq!(
        fixed.ids(),
        ["thing:fix-the-gate", "thing:paint-the-fence"],
        "{}",
        fixed.raw()
    );
}

/// A kind-owned date needs a date comparison, and the refusal's advice leads
/// to that query without a vocabulary declaration that cannot change the field.
#[tokio::test]
async fn a_kind_owned_field_refusal_names_the_comparison_to_use() {
    let story = Story::begin("bot:otto").await;
    let s = story.session_on("2026-10-09", None).await;
    s.add("person:bart", "Bart").await;
    for (handle, name, due) in [
        ("promise:gamma", "Call the plumber", "2026-10-12"),
        ("promise:delta", "Return the ladder", "2026-11-30"),
    ] {
        s.add_under("person:bart", handle, name).await;
        s.event_with(handle, "due", json!({"promised_by": due}), &[])
            .await;
    }

    let refused = s
        .refused(
            "recall",
            json!({"kind": "promise", "where": "promised_by < 3"}),
        )
        .await;
    let advice = advice(&refused);
    assert!(!advice.contains("declare_type"), "{advice}");
    assert!(!advice.contains('\n') && !advice.contains("  "), "{advice}");
    let kind = between(&advice, "Kind \"", "\"");
    let key = between(&advice, "field key \"", "\" holding");
    let holds = between(&advice, "holding \"", "\"");
    assert_eq!((kind, key, holds), ("promise", "promised_by", "date"));
    let value = match holds {
        "date" => "2026-10-15",
        other => panic!("no date comparison advised: {other}"),
    };
    let fixed = s
        .call(
            "recall",
            json!({"kind": kind, "where": format!("{key} < {value}")}),
        )
        .await;
    assert_eq!(fixed.ids(), ["promise:gamma"], "{}", fixed.raw());
}

/// **An order on a key nothing holds is refused as a term on it is**, naming the
/// keys that are held, and an order on a key some hold still puts the rest last.
#[tokio::test]
async fn an_order_on_a_key_nothing_holds_is_refused_not_tied() {
    let story = Story::begin("bot:otto").await;
    let s = story.session_on("2026-10-09", None).await;
    a_board(&s).await;

    let refusal = s
        .refused(
            "recall",
            json!({"kind": "thing", "order": {"key": "duedate"}}),
        )
        .await;
    // The keys held are read from the refusal as a list. `due` is a prefix of the
    // key sent, so a needle on it is satisfied by the sent query; as an element of
    // the list it is the refusal's own word, and the misspelling is not in it.
    let advice = advice(&refusal);
    let held: Vec<&str> = between(&advice, "the keys held among them are: ", ".")
        .split(", ")
        .collect();
    assert!(held.contains(&"due"), "the held keys name due: {held:?}");
    assert!(
        !held.contains(&"duedate"),
        "duedate is no held key: {held:?}"
    );
    // The positive: the key spelt as held orders them, and the thing holding none
    // comes last.
    let key = held.iter().find(|key| **key == "due").expect("due is held");
    let ordered = s
        .call(
            "recall",
            json!({"kind": "thing", "order": {"key": key, "direction": "ascending"}}),
        )
        .await;
    assert_eq!(
        ordered.ids(),
        [
            "thing:sweep-the-porch",
            "thing:fix-the-gate",
            "thing:paint-the-fence",
            "thing:sort-the-shelf"
        ],
        "{}",
        ordered.raw()
    );
}

/// **A walk's `keeping` is checked for its keys as a selection's `where` is.**
///
/// What the walk drops for want of a licence, and the declaration that would keep it,
/// needs a type named for a kind that licenses one kind and not another; the kinds with a
/// type of their own ship with the software and a caller cannot declare one, so a caller's
/// vocabulary licenses every kind and that beat has no caller to reach it. It is held by
/// `a_walks_keeping_counts_what_a_kind_without_a_licence_dropped` in jojobot-mcp's recall
/// tests, over a world declared as the build declares it.
#[tokio::test]
async fn a_walks_keeping_is_checked_for_its_keys() {
    let story = Story::begin("bot:otto").await;
    let s = story.session_on("2026-10-09", None).await;
    a_board(&s).await;
    let walk = |keeping: &str| {
        json!({
            "subject": "person:milhouse",
            "follow": { "direction": "in", "keeping": keeping },
        })
    };

    // A key nothing among the things the walk reaches holds is refused, naming the
    // keys held; spelt as held, the same walk answers.
    // The keys are judged against every thing the store holds, so the refusal
    // claims no selection.
    s.refused("recall", walk("statuz != done"))
        .await
        .says("statuz")
        .says("status")
        .never_says("selected");
    let fixed = s.call("recall", walk("status != done")).await;
    fixed.says("thing:fix-the-gate");
}

/// **A recall that narrows nothing is refused, naming `where` among what narrows**,
/// and a `where` alone answers.
#[tokio::test]
async fn the_refusal_of_a_recall_that_narrows_nothing_lists_where() {
    let story = Story::begin("bot:otto").await;
    let s = story.session_on("2026-10-09", None).await;
    a_board(&s).await;
    s.refused("recall", json!({})).await.says("where");
    let fixed = s.call("recall", json!({"where": "status = done"})).await;
    assert_eq!(fixed.ids(), ["thing:sweep-the-porch"], "{}", fixed.raw());
}

/// **A view and a caller combine as the view's comment says.** A caller's `where`
/// takes the view's place whole. A `scope` beside a question that has no `where`
/// is refused, not ignored. A view whose own `where` does not parse is refused
/// naming the view, where it is declared.
#[tokio::test]
async fn a_view_and_a_caller_combine_without_silence() {
    let story = Story::begin("bot:otto").await;
    let s = story.session_on("2026-10-09", None).await;
    a_board(&s).await;
    s.call(
        "add_entity",
        json!({"kind": "view", "handle": "marked-things", "name": "Marked things",
               "source": "user-named",
               "sets": {"selects": "thing", "where": "status = next"}}),
    )
    .await;
    // The view's own question, and a caller's where in its place, whole.
    let own = s.call("recall", json!({"view": "marked-things"})).await;
    assert_eq!(own.ids(), ["thing:paint-the-fence"], "{}", own.raw());
    let replaced = s
        .call(
            "recall",
            json!({"view": "marked-things", "where": "status = done"}),
        )
        .await;
    assert_eq!(
        replaced.ids(),
        ["thing:sweep-the-porch"],
        "{}",
        replaced.raw()
    );

    // A scope beside no where is refused; with a where it is the way forward.
    s.refused("recall", json!({"kind": "thing", "scope": "record"}))
        .await
        .says("where");
    let scoped = s
        .call(
            "recall",
            json!({"view": "marked-things", "scope": "record"}),
        )
        .await;
    assert!(scoped.json()["count"].is_number(), "{}", scoped.raw());

    // A view whose where does not parse is refused where it is declared, naming
    // the view and the key; spelt right, the same declaration lands.
    let declare = |line: &str| {
        json!({"kind": "view", "handle": "matches-nothing", "name": "Matches nothing",
               "source": "user-named",
               "sets": {"selects": "thing", "where": line}})
    };
    s.refused("add_entity", declare("status == next"))
        .await
        .says("matches-nothing")
        .says("where")
        .says("==");
    s.call("add_entity", declare("status = next")).await;
}

/// A thing under `parent` (or at the root) that holds `colour`, when one is given.
async fn a_thing_under(s: &Session, handle: &str, parent: Option<&str>, colour: Option<&str>) {
    let (kind, slug) = handle.split_once(':').expect("a handle is kind:slug");
    let mut add = json!({"kind": kind, "handle": slug, "name": slug, "source": "user-named"});
    match parent {
        Some(parent) => add["parent"] = json!(parent),
        None => add["root"] = json!(true),
    }
    s.call("add_entity", add).await;
    if let Some(colour) = colour {
        s.event_with(handle, "painted", json!({"colour": colour}), &[])
            .await;
    }
}

/// **A key an archived thing holds is a real question.** The answer is empty,
/// because the thing is archived, and a misspelt key is still refused.
#[tokio::test]
async fn an_unknown_key_is_not_one_only_an_archived_thing_holds() {
    let story = Story::begin("bot:otto").await;
    let s = story.session_on("2026-10-09", None).await;
    a_thing_under(&s, "thing:alpha", None, Some("red")).await;
    a_thing_under(&s, "thing:beta", None, None).await;
    let asked = json!({"kind": "thing", "where": "colour = red"});
    assert_eq!(s.call("recall", asked.clone()).await.ids(), ["thing:alpha"]);

    s.call(
        "archive_entity",
        json!({"handle": "thing:alpha", "reason": "a mistaken filing"}),
    )
    .await;

    let after = s.call("recall", asked).await;
    assert_eq!(after.ids(), Vec::<String>::new(), "{}", after.raw());
    s.refused("recall", json!({"kind": "thing", "where": "colur = red"}))
        .await
        .says("colur");
}

/// **A key held only outside the named parent is refused**, and the same
/// question with no parent answers.
#[tokio::test]
async fn an_unknown_key_is_one_held_only_outside_the_named_parent() {
    let story = Story::begin("bot:otto").await;
    let s = story.session_on("2026-10-09", None).await;
    a_thing_under(&s, "project:atlas", None, None).await;
    a_thing_under(&s, "thing:alpha", Some("project:atlas"), None).await;
    a_thing_under(&s, "thing:beta", None, Some("red")).await;

    s.refused(
        "recall",
        json!({"kind": "thing", "parent": "project:atlas", "where": "colour = red"}),
    )
    .await
    .says("colour");

    let wide = s
        .call("recall", json!({"kind": "thing", "where": "colour = red"}))
        .await;
    assert_eq!(wide.ids(), ["thing:beta"], "{}", wide.raw());
}

/// **A call with an unknown key in its term and in its order is refused for the
/// term.**
#[tokio::test]
async fn an_unknown_key_in_a_term_is_named_before_one_in_the_order() {
    let story = Story::begin("bot:otto").await;
    let s = story.session_on("2026-10-09", None).await;
    a_board(&s).await;
    let refusal = s
        .refused(
            "recall",
            json!({"kind": "thing", "where": "statuz = done", "order": {"key": "duedate"}}),
        )
        .await;
    let advice = advice(&refusal);
    assert!(advice.contains("statuz"), "{advice}");
    assert!(!advice.contains("duedate"), "{advice}");
}

/// **A call with an unknown key in a walk's `keeping` and in its own term is
/// refused for the walk.**
#[tokio::test]
async fn an_unknown_key_in_a_walk_is_named_before_one_in_a_term() {
    let story = Story::begin("bot:otto").await;
    let s = story.session_on("2026-10-09", None).await;
    a_board(&s).await;
    let refusal = s
        .refused(
            "recall",
            json!({"kind": "thing", "where": "statuz = done",
                   "follow": {"direction": "out", "keeping": "ownr = person:milhouse"}}),
        )
        .await;
    let advice = advice(&refusal);
    assert!(advice.contains("ownr"), "{advice}");
    assert!(!advice.contains("statuz"), "{advice}");
}
