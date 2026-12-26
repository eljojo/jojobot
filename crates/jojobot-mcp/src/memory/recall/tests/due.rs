//! The shipped `due` view: what is coming up by a day, what is late, and why the rest
//! was left out.

use super::*;
use crate::harness::with_args;
use serde_json::json;
use std::collections::BTreeMap;

// ---------------------------------------------------------------------------
// view:due — what is coming up by a day, and what is already late
// ---------------------------------------------------------------------------

/// **What is coming up by a day, and what is already late, in one honest list.**
/// A promise due in three days, a loop gone quiet a week ago and a promise due next
/// month, on a run that states its day. With no input `due` looks a week ahead:
/// the loop and the near promise, the loop first, each saying how late or how soon
/// it is from the run's day; not the far promise. A `by` past next month brings
/// all three.
#[tokio::test]
async fn the_due_view_lists_what_is_coming_by_a_day_and_what_is_late() {
    let jojobot = crate::harness::handler_shipped();
    let acting = run_on(&jojobot, "2026-03-15").await;
    a_rhythm(&jojobot, "descale", "7", "2026-03-01").await;
    a_promise_due(&jojobot, "delta", "2026-03-18").await;
    a_promise_due(&jojobot, "gamma", "2026-04-20").await;

    let week = view_asked(&jojobot, "due", &acting, &[]).await;
    assert_ne!(week["status"], "blocked", "{week}");
    assert_eq!(
        handles(&week),
        ["rhythm:descale", "promise:delta"],
        "a week ahead, the late one first: {week}"
    );
    assert_eq!(week["overdue_as_of"], "2026-03-22", "{week}");
    let late = listed_object(&week, "rhythm:descale");
    assert_eq!(late["overdue_by_days"], 7, "{late}");
    assert!(late.get("due_in_days").is_none(), "{late}");
    let coming = listed_object(&week, "promise:delta");
    assert_eq!(coming["due_in_days"], 3, "{coming}");
    assert!(coming.get("overdue_by_days").is_none(), "{coming}");

    let all = view_asked(&jojobot, "due", &acting, &[("by", "2026-05-01")]).await;
    assert_eq!(
        handles(&all),
        ["rhythm:descale", "promise:delta", "promise:gamma"],
        "{all}"
    );
    assert_eq!(
        listed_object(&all, "promise:gamma")["due_in_days"],
        36,
        "{all}"
    );

    // A day already past: only what is late, measured from the run's day.
    let past = view_asked(&jojobot, "due", &acting, &[("by", "2026-03-10")]).await;
    assert_eq!(handles(&past), ["rhythm:descale"], "{past}");
    assert_eq!(
        listed_object(&past, "rhythm:descale")["overdue_by_days"],
        7,
        "{past}"
    );
}

/// **An input with no default still drops its terms, and a view that asks what is
/// overdue needs no `selects`.** The same promises and loop, a view the operator
/// declares whose `by` has no default: left out, the question is asked as of the
/// run's own day, so only the loop is late; with a `by`, the near promise joins it.
#[tokio::test]
async fn a_view_whose_input_has_no_default_still_drops_its_term() {
    let jojobot = crate::harness::handler_shipped();
    let acting = run_on(&jojobot, "2026-03-15").await;
    a_rhythm(&jojobot, "descale", "7", "2026-03-01").await;
    a_promise_due(&jojobot, "delta", "2026-03-18").await;
    let made = jojobot
        .call(
            "add_entity",
            with_args(
                add_args("view", "my-bikes", "my-bikes"),
                json!({"sets": ([
                    ("asks", "overdue"),
                    ("inputs", "by: date?"),
                    ("as_of", "$by"),
                ]
                .into_iter()
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect::<std::collections::BTreeMap<_, _>>())}),
            ),
        )
        .await
        .expect("add ok");
    assert_ne!(json_of(&made)["status"], "blocked", "{}", json_of(&made));

    let left_out = view_asked(&jojobot, "my-bikes", &acting, &[]).await;
    assert_eq!(handles(&left_out), ["rhythm:descale"], "{left_out}");
    let given = view_asked(&jojobot, "my-bikes", &acting, &[("by", "2026-03-22")]).await;
    assert_eq!(
        handles(&given),
        ["rhythm:descale", "promise:delta"],
        "{given}"
    );
}

/// **A due view that left things out says why, by kind, and the call that
/// lists them; following that call returns them.**
///
/// The shipped view names no kind, so the count of what it left out is every
/// other thing in the store. The note groups those by why (not due yet, nothing
/// that falls due, finished) and by kind, so a caller can tell a quiet loop from
/// a person who owes nothing, and the counts add up to `overdue_excluded`.
#[tokio::test]
async fn a_due_view_names_why_it_left_things_out_and_the_call_that_lists_them() {
    let jojobot = crate::harness::handler_shipped();
    let acting = run_on(&jojobot, "2026-03-15").await;
    a_rhythm(&jojobot, "descale", "7", "2026-03-01").await;
    a_rhythm(&jojobot, "deep-clean", "90", "2026-03-01").await;
    a_promise_due(&jojobot, "delta", "2026-06-18").await;
    ensure(&jojobot, "person:milhouse").await;
    work_with(
        &jojobot,
        "work:sigma",
        &[("status", "done"), ("decide_by", "2026-03-01")],
    )
    .await;
    // A cadence with no day to count from is a loop never checked in. A
    // rhythm cannot be left so, but any other kind carrying the keys can.
    let unopened = jojobot
        .call(
            "add_entity",
            with_args(
                add_args("thing", "fern", "fern"),
                json!({"sets": {"cadence_days": "7", "advances_from": "due_date"}}),
            ),
        )
        .await
        .expect("add ok");
    assert_ne!(
        json_of(&unopened)["status"],
        "blocked",
        "{}",
        json_of(&unopened)
    );

    let due = view_asked(&jojobot, "due", &acting, &[("by", "2026-03-22")]).await;
    assert_eq!(handles(&due), ["rhythm:descale"], "{due}");
    let because = &due["overdue_excluded_because"];
    let reasons = because["reasons"]
        .as_object()
        .unwrap_or_else(|| panic!("the left-out things are grouped by why: {due}"));
    assert_eq!(
        reasons["not_due_yet"],
        serde_json::json!({"count": 2, "kinds": {"rhythm": 1, "promise": 1}}),
        "{due}",
    );
    assert_eq!(
        reasons["finished"],
        serde_json::json!({"count": 1, "kinds": {"work": 1}}),
        "{due}",
    );
    assert_eq!(
        reasons["not_yet_opened"],
        serde_json::json!({"count": 1, "kinds": {"thing": 1}}),
        "{due}",
    );
    assert_eq!(
        reasons["no_schedule"]["kinds"]["person"], 1,
        "a person carries nothing that falls due: {due}",
    );
    let grouped: u64 = reasons
        .values()
        .map(|reason| reason["count"].as_u64().expect("each reason has a count"))
        .sum();
    assert_eq!(
        grouped, due["overdue_excluded"],
        "the groups add up to the count, which is unchanged: {due}",
    );
    let how = because["how_to_read"].as_str().expect("the call is named");
    assert!(
        how.contains("overdue") && how.contains("kind"),
        "it names the argument to leave out and the one that narrows: {how}",
    );
    assert!(
        !how.contains("  ") && !how.contains('\n'),
        "the call is one line a reader can read: {how:?}",
    );

    // **Following the call.** A recall of a kind named in the note, with no
    // overdue question, returns the things the note counted.
    let rhythms = recall_json(
        &jojobot,
        with_args(
            of_nothing(),
            json!({"kind": "rhythm","sid": acting.clone()}),
        ),
    )
    .await;
    assert_eq!(
        handles(&rhythms).len(),
        2,
        "both loops come back, the late one and the one left out: {rhythms}",
    );
    assert_eq!(rhythms["overdue_excluded"], serde_json::Value::Null);
    assert!(rhythms["overdue_excluded_because"].is_null(), "{rhythms}");
    let people = recall_json(
        &jojobot,
        with_args(of_nothing(), json!({"kind": "person","sid": acting})),
    )
    .await;
    assert_eq!(handles(&people), ["person:milhouse"], "{people}");
}

/// **A thing whose carrier reads `ended` is left out of an overdue read as
/// finished, and a thing with no due key stays under no schedule.** One read
/// carries both, so the two reasons are told apart on the same answer: a return
/// window that ended with its day in the past, and a thing that carries nothing
/// that falls due, even though it holds an ending word too.
#[tokio::test]
async fn an_ended_thing_is_left_out_as_finished_and_a_keyless_one_as_no_schedule() {
    let jojobot = crate::harness::handler_shipped();
    let acting = run_on(&jojobot, "2026-03-15").await;
    for (slug, sets) in [
        (
            "epsilon",
            vec![("runs_out", "2026-03-01"), ("ended", "renewed")],
        ),
        (
            "zeta",
            vec![("note", "carries no due key"), ("ended", "renewed")],
        ),
    ] {
        let made = jojobot
            .call(
                "add_entity",
                with_args(
                    add_args("thing", slug, slug),
                    json!({"sets": (sets.iter()
                        .map(|(key, value)| (key.to_string(), value.to_string()))
                        .collect::<std::collections::BTreeMap<_, _>>())}),
                ),
            )
            .await
            .expect("add ok");
        assert_ne!(json_of(&made)["status"], "blocked", "{}", json_of(&made));
    }

    let due = view_asked(&jojobot, "due", &acting, &[("by", "2026-03-22")]).await;
    assert!(
        !handles(&due).contains(&"thing:epsilon".to_string()),
        "an ended thing owes nothing: {due}"
    );
    let reasons = &due["overdue_excluded_because"]["reasons"];
    assert_eq!(
        reasons["finished"],
        serde_json::json!({"count": 1, "kinds": {"thing": 1}}),
        "the ended thing is finished, not unscheduled: {due}",
    );
    assert_eq!(
        reasons["no_schedule"]["kinds"]["thing"], 1,
        "the keyless thing stays unscheduled, and the ended one is not counted there: {due}",
    );
}

/// Selection leaves future and unscheduled things unread; the due object still
/// travels through the served recall path and is read once.
#[tokio::test]
async fn the_due_view_does_not_read_documents_it_will_drop() {
    let mut jojobot = crate::harness::handler_shipped();
    let acting = run_on(&jojobot, "2026-03-15").await;
    a_promise_due(&jojobot, "delta", "2026-03-18").await;
    a_promise_due(&jojobot, "gamma", "2026-04-20").await;
    let reads = Arc::new(std::sync::Mutex::new(BTreeMap::<String, usize>::new()));
    jojobot.reads = jojobot.reads.clone().with_subject_fault({
        let reads = reads.clone();
        move |name, subject| {
            if name == "recall" {
                *reads
                    .lock()
                    .unwrap()
                    .entry(subject.to_string())
                    .or_default() += 1;
            }
            Ok(())
        }
    });
    let due = view_asked(&jojobot, "due", &acting, &[]).await;
    assert_eq!(handles(&due), ["promise:delta"], "{due}");
    assert_eq!(listed_object(&due, "promise:delta")["due_in_days"], 3);
    let reads = reads.lock().unwrap();
    for (subject, expected) in [
        ("promise:delta", 1),
        ("promise:gamma", 0),
        ("thing:kettle", 0),
    ] {
        assert_eq!(
            reads.get(subject).copied().unwrap_or_default(),
            expected,
            "documents read for {subject}: {reads:?}"
        );
    }
}

/// **A read the overdue question empties is an empty selection**: it drops what
/// the selection found, and the answer says what it looked through.
#[tokio::test]
async fn a_read_emptied_by_the_overdue_question_says_what_it_searched() {
    let jojobot = crate::harness::handler_shipped();
    work_with(&jojobot, "work:sigma", &[("decide_by", "2027-06-01")]).await;
    let owed = recall_json(
        &jojobot,
        json!({
            "sid": writing_as(&jojobot),
            "kind": "work",
            "overdue": {"as_of": "2026-10-01"},
        }),
    )
    .await;
    assert!(listed(&owed).is_empty(), "{owed}");
    assert!(owed["searched"].is_string(), "{owed}");
}

/// **A read the ready view empties is an empty selection** in the same way.
#[tokio::test]
async fn a_read_emptied_by_the_ready_view_says_what_it_searched() {
    let jojobot = crate::harness::handler_shipped();
    work_with(&jojobot, "work:tau", &[("status", "next")]).await;
    work_with(&jojobot, "work:phi", &[("depends_on", "work:tau")]).await;
    let ready = recall_json(
        &jojobot,
        json!({"sid": writing_as(&jojobot), "view": "ready", "where": "depends_on"}),
    )
    .await;
    assert!(listed(&ready).is_empty(), "{ready}");
    assert!(ready["searched"].is_string(), "{ready}");
}

/// **A page past the end of a ready view is not an empty selection**: work was
/// selected and the window left it out, so the answer names no search and gives no
/// advice about the filter.
#[tokio::test]
async fn a_page_past_the_end_of_the_ready_view_is_not_an_empty_selection() {
    let jojobot = crate::harness::handler_shipped();
    work_with(&jojobot, "work:chi", &[("status", "next")]).await;
    let past = recall_json(
        &jojobot,
        json!({
            "sid": writing_as(&jojobot),
            "view": "ready",
            "fields": [{"key": "status"}],
            "offset": 5,
        }),
    )
    .await;
    assert!(listed(&past).is_empty(), "{past}");
    assert!(past.get("searched").is_none(), "{past}");
    assert!(past.get("scope_note").is_none(), "{past}");
}
