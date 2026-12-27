//! The answer ceiling on a recall: a cut subject or kind read counts the block it adds
//! and is full to within one record, and a cut thread keeps room for both of its
//! blocks.

use super::*;
use crate::harness::with_args;
use serde_json::json;

/// A slug of ten letters that depends on nothing but the index, spread far
/// enough apart that no two screen as near-misses of each other.
fn spread_slug(i: usize) -> String {
    let mut state = (i as u64)
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    (0..10)
        .map(|_| {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (b'a' + ((state >> 33) % 26) as u8) as char
        })
        .collect()
}

/// **A recall of one subject counts the block it adds when it cuts, at every
/// size of fact.** Cutting adds `not_shown` to the answer after the facts are
/// chosen. A fill that leaves room for the block and not for the key it rides
/// under passes the ceiling by that key, but only when the facts add up inside
/// that window, so the length of a fact is swept in steps finer than the window.
#[tokio::test]
async fn a_subject_recall_counts_the_block_it_adds_when_it_cuts_at_every_size_of_fact() {
    let held = 300;
    for content_len in 20..=140 {
        let memory = shared_memory();
        let jojobot = handler_on(memory.clone(), Arc::new(SpySearch::default()));
        let subject = EntityId::new(EntityKind::THING, spread_slug(0));
        memory
            .writes
            .add_entity(NewEntity::new(subject.clone(), "Gizmo", "user-named"))
            .await
            .expect("a thing lands");
        for i in 0..held {
            let fact = build_new_fact(
                subject.clone(),
                format!("{i:04} {}", "x".repeat(content_len)),
                "2026-10-01".parse().expect("a day"),
            );
            memory.writes.capture(fact).await.expect("a fact lands");
        }
        let body = recall_json(&jojobot, recall_args(subject.as_str())).await;
        let size = crate::answer::served_len(&body);
        assert!(
            size <= jojobot_domain::text::ANSWER_CEILING,
            "facts of {content_len}: the answer is {size} characters"
        );
        let carried = body["objects"][0]["facts"].as_array().expect("facts").len();
        let left = body["not_shown"]["count"].as_u64().unwrap_or(0) as usize;
        assert_eq!(carried + left, held, "facts of {content_len}: {body}");
        assert!(left > 0, "facts of {content_len} did not make the fill cut");
    }
}

/// **A recall of a kind counts the block it adds when it cuts, at every size of
/// object.** The same sweep for the fill that chooses whole objects. Nine
/// objects of about three thousand characters each: the answer keeps eight, and
/// every step of one character in the size of an object moves the room that is
/// left by eight, which is less than the width of the key, so the sweep has to
/// land in the window.
#[tokio::test]
async fn a_kind_recall_counts_the_block_it_adds_when_it_cuts_at_every_size_of_object() {
    let held = 9;
    for name_len in 2_700..=3_300 {
        let memory = shared_memory();
        let jojobot = handler_on(memory.clone(), Arc::new(SpySearch::default()));
        for i in 0..held {
            let id = EntityId::new(EntityKind::THING, spread_slug(i));
            let added = memory
                .writes
                .add_entity(NewEntity::new(
                    id.clone(),
                    format!("Gizmo {}", spread_slug(i)),
                    "user-named",
                ))
                .await;
            assert!(
                matches!(added, Ok(Guarded::Written(_))),
                "a thing lands: {added:?}"
            );
            let mut fact = build_new_fact(
                id,
                "a note".to_string(),
                "2026-10-01".parse().expect("a day"),
            );
            fact.fields = [("note".to_string(), "x".repeat(name_len))]
                .into_iter()
                .collect();
            fact.sets = ["note".to_string()].into_iter().collect();
            let noted = memory.writes.capture(fact).await;
            assert!(
                matches!(noted, Ok(Guarded::Written(_))),
                "a note lands: {noted:?}"
            );
        }
        let body = recall_json(&jojobot, with_args(of_nothing(), json!({"kind": "thing"}))).await;
        let size = crate::answer::served_len(&body);
        assert!(
            size <= jojobot_domain::text::ANSWER_CEILING,
            "names of {name_len}: the answer is {size} characters"
        );
        let carried = body["objects"].as_array().expect("objects").len();
        let left = body["not_shown"]["count"].as_u64().unwrap_or(0) as usize;
        assert_eq!(carried + left, held, "names of {name_len}: {body}");
        assert!(left > 0, "names of {name_len} did not make the fill cut");
    }
}

/// **The characters a recall page may differ from the sum of its parts by**:
/// the digits of `count` and the brackets of the list the fill did not render.
const PAGE_EDGE_SLACK: usize = 4;

/// **The block a fill reserved for naming what it left out, at its widest, less
/// the block the page really carries**: the room the fill keeps that the page
/// does not spend.
fn reserved_beyond(page: &serde_json::Value) -> usize {
    crate::answer::widest_not_shown("objects")
        - serde_json::json!({"not_shown": page["not_shown"]})
            .to_string()
            .chars()
            .count()
}

/// **A recall of one subject carries every fact that fits under the ceiling as
/// the answer is served.** The surface drops null keys from what it ships, so a
/// page filled against each fact with its nulls in stops short by the length of
/// those keys on every fact it carries. This reads the page as served and the
/// fact that begins the next page the same way, and holds that the page was
/// under the ceiling and full to within that one fact, at every size of fact.
#[tokio::test]
async fn a_subject_recall_is_full_to_within_one_fact_as_the_answer_is_served() {
    let held = 300;
    for content_len in (20..=140).step_by(2) {
        let memory = shared_memory();
        let jojobot = handler_on(memory.clone(), Arc::new(SpySearch::default()));
        let subject = EntityId::new(EntityKind::THING, spread_slug(0));
        memory
            .writes
            .add_entity(NewEntity::new(subject.clone(), "Gizmo", "user-named"))
            .await
            .expect("a thing lands");
        for i in 0..held {
            let fact = build_new_fact(
                subject.clone(),
                format!("{i:04} {}", "x".repeat(content_len)),
                "2026-10-01".parse().expect("a day"),
            );
            memory.writes.capture(fact).await.expect("a fact lands");
        }
        let mut page = recall_json(&jojobot, recall_args(subject.as_str())).await;
        let shown = page["objects"][0]["facts"].as_array().expect("facts").len();
        let mut after = recall_json(
            &jojobot,
            with_args(
                recall_args(subject.as_str()),
                json!({"offset": shown as u32}),
            ),
        )
        .await;
        let reserved = reserved_beyond(&page);
        crate::answer::strip_nulls(&mut page);
        crate::answer::strip_nulls(&mut after);
        let served = page.to_string().chars().count();
        let next = after["objects"][0]["facts"][0].to_string().chars().count() + 1;
        assert!(
            shown > 1 && shown < held,
            "{content_len}: not a page: {shown}"
        );
        assert!(
            served <= jojobot_domain::text::ANSWER_CEILING,
            "{content_len}: the page is {served} characters as served"
        );
        assert!(
            served + next + reserved + PAGE_EDGE_SLACK > jojobot_domain::text::ANSWER_CEILING,
            "{content_len}: another fact of {next} characters would have fit: the page is \
             {served} of {} as served, with {shown} facts",
            jojobot_domain::text::ANSWER_CEILING
        );
    }
}

/// **A teaching gives way before a fact does.** The first read of a session
/// carries a teaching the later reads do not, and the teaching fills only what
/// the facts leave. A read that fills the ceiling serves the same facts as a
/// later one and names the teaching it left out; a read with room, later in the
/// same session, serves it, so the row was not spent.
#[tokio::test]
async fn a_teaching_gives_way_before_a_fact_at_the_edge_of_the_ceiling() {
    let read = |held: usize| async move {
        let memory = shared_memory();
        let jojobot = handler_on(memory.clone(), Arc::new(SpySearch::default()));
        make_bot(&jojobot, "gamma").await;
        let sid = booted(&jojobot, "gamma").await;
        let subject = EntityId::new(EntityKind::THING, spread_slug(0));
        memory
            .writes
            .add_entity(NewEntity::new(subject.clone(), "Gizmo", "user-named"))
            .await
            .expect("a thing lands");
        for i in 0..held {
            let fact = build_new_fact(
                subject.clone(),
                format!("{i:04} {}", "x".repeat(80)),
                "2026-10-01".parse().expect("a day"),
            );
            memory.writes.capture(fact).await.expect("a fact lands");
        }
        let ask = || async {
            recall_json(
                &jojobot,
                with_args(recall_args(subject.as_str()), json!({"sid": sid.clone()})),
            )
            .await
        };
        let (first, later) = (ask().await, ask().await);
        let small = EntityId::new(EntityKind::THING, spread_slug(1));
        memory
            .writes
            .add_entity(NewEntity::new(small.clone(), "Widget", "user-named"))
            .await
            .expect("a thing lands");
        let fact = build_new_fact(
            small.clone(),
            "one short claim",
            "2026-10-01".parse().expect("a day"),
        );
        memory.writes.capture(fact).await.expect("a fact lands");
        let roomy = recall_json(
            &jojobot,
            with_args(recall_args(small.as_str()), json!({"sid": sid.clone()})),
        )
        .await;
        (first, later, roomy)
    };
    let (first, later, roomy) = read(300).await;
    let facts = |answer: &serde_json::Value| answer["objects"][0]["facts"].as_array().map(Vec::len);
    assert!(first["not_shown"].is_object(), "the case needs a full page");
    assert_eq!(facts(&first), facts(&later), "the teaching cost a fact");
    assert!(first.get("teaching").is_none(), "{first}");
    assert!(
        first["left_out"]
            .as_array()
            .is_some_and(|omitted| omitted.iter().any(|note| note["layer"] == "claims_note")),
        "the teaching left out is named: {first}"
    );
    assert!(
        roomy["teaching"].is_array(),
        "the same session is taught once a read has room: {roomy}"
    );
}

/// **A recall of a kind carries every object that fits under the ceiling as the
/// answer is served.** The same hold for the fill that chooses whole objects:
/// the page was under the ceiling as served and full to within the object that
/// begins the next page. The size of an object is swept, because the edge of the
/// page has to land inside the few characters an object's null keys take.
#[tokio::test]
async fn a_kind_recall_is_full_to_within_one_object_as_the_answer_is_served() {
    let held = 9;
    for name_len in (2_700..=3_300).step_by(2) {
        let memory = shared_memory();
        let jojobot = handler_on(memory.clone(), Arc::new(SpySearch::default()));
        for i in 0..held {
            let id = EntityId::new(EntityKind::THING, spread_slug(i));
            memory
                .writes
                .add_entity(NewEntity::new(
                    id.clone(),
                    format!("Gizmo {}", spread_slug(i)),
                    "user-named",
                ))
                .await
                .expect("a thing lands");
            let mut fact = build_new_fact(
                id,
                "a note".to_string(),
                "2026-10-01".parse().expect("a day"),
            );
            fact.fields = [("note".to_string(), "x".repeat(name_len))]
                .into_iter()
                .collect();
            fact.sets = ["note".to_string()].into_iter().collect();
            memory.writes.capture(fact).await.expect("a note lands");
        }
        let recalled = |offset: Option<u32>| {
            with_args(of_nothing(), json!({"kind": "thing","offset": offset}))
        };
        let mut page = recall_json(&jojobot, recalled(None)).await;
        let shown = page["objects"].as_array().expect("objects").len();
        let mut after = recall_json(&jojobot, recalled(Some(shown as u32))).await;
        let reserved = reserved_beyond(&page);
        crate::answer::strip_nulls(&mut page);
        crate::answer::strip_nulls(&mut after);
        let served = page.to_string().chars().count();
        let next = after["objects"][0].to_string().chars().count() + 1;
        assert!(shown > 1 && shown < held, "{name_len}: not a page: {shown}");
        assert!(
            served <= jojobot_domain::text::ANSWER_CEILING,
            "{name_len}: the page is {served} characters as served"
        );
        assert!(
            served + next + reserved + PAGE_EDGE_SLACK > jojobot_domain::text::ANSWER_CEILING,
            "{name_len}: another object of {next} characters would have fit: the page is \
             {served} of {} as served, with {shown} objects",
            jojobot_domain::text::ANSWER_CEILING
        );
    }
}

/// **A thread read with four standing decisions, as the served answer**: each
/// decision `decision_words` words long and the thread holding `findings`
/// records of `finding_words` words. Returns the answer before the status bar.
async fn a_kitchen_answer(
    decisions: usize,
    decision_words: usize,
    findings: usize,
    finding_words: usize,
) -> serde_json::Value {
    let (jojobot, sid) = a_kitchen(decisions, decision_words, findings, finding_words).await;
    recall_json(
        &jojobot,
        with_args(recall_args("thread:simpson-kitchen"), json!({"sid": sid})),
    )
    .await
}

/// The thread those answers read, and the session that wrote it.
async fn a_kitchen(
    decisions: usize,
    decision_words: usize,
    findings: usize,
    finding_words: usize,
) -> (crate::Jojobot, String) {
    let jojobot = crate::harness::handler_shipped();
    let sid = writing_as(&jojobot);
    ensure(&jojobot, "thread:simpson-kitchen").await;
    for n in 0..decisions {
        // Long and unlike each other, so the near-slug screen waves each through.
        let mut state = 0x9e37_79b9_u64.wrapping_mul(n as u64 + 1);
        let name: String = (0..24)
            .map(|_| {
                state = state
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                char::from(b'a' + ((state >> 33) % 26) as u8)
            })
            .collect();
        let name = name.as_str();
        jojobot
            .call(
                "add_entity",
                with_args(
                    add_args("decision", name, name),
                    json!({"parent": "thread:simpson-kitchen","sid": sid.clone()}),
                ),
            )
            .await
            .expect("add ok");
        let reasons: String = (0..decision_words)
            .map(|word| format!("r{word} "))
            .collect();
        capture_ok(
            &jojobot,
            with_args(
                capture_args(&format!("decision:{name}"), &format!("decided: {reasons}")),
                json!({"sid": sid.clone()}),
            ),
        )
        .await;
    }
    for finding in 0..findings {
        let words: String = (0..finding_words)
            .map(|word| format!("f{finding}w{word} "))
            .collect();
        // **The thread is given room for its findings by the first of them**: a
        // thread holds three live records unless it sets its own number.
        let room = (finding == 0).then(|| {
            [("record_capacity".to_string(), findings.to_string())]
                .into_iter()
                .collect::<std::collections::BTreeMap<String, String>>()
        });
        capture_ok(
            &jojobot,
            with_args(
                capture_args(
                    "thread:simpson-kitchen",
                    &format!("finding {finding}: {words}"),
                ),
                json!({"sid": sid.clone(),"sets": room}),
            ),
        )
        .await;
    }
    (jojobot, sid)
}

/// **A thread cut in its standing decisions AND in its own records keeps room
/// for both blocks that say what was left out.** The two cuts each add a block
/// to the answer, so the room kept for blocks is spent twice. Swept over the
/// size of the thread's records, because the edge of the fill falls in a
/// different place for each size, and a block left unreserved only shows where
/// the last record ends within its width of the edge.
#[tokio::test]
async fn a_thread_cut_in_decisions_and_in_records_keeps_room_for_both_blocks() {
    for pad in 0..40 {
        let answer = a_kitchen_answer(4, 1800, 30, 60 + pad).await;
        assert!(
            answer["decisions_not_shown"].is_object() && answer["not_shown"].is_object(),
            "{pad}: the case needs both cuts: {}",
            answer.to_string().chars().take(300).collect::<String>()
        );
        let served = crate::answer::served_len(&answer);
        assert!(
            served <= jojobot_domain::text::ANSWER_CEILING,
            "{pad}: the answer is {served} of {} as served",
            jojobot_domain::text::ANSWER_CEILING
        );
    }
}

/// **The block that names the decisions left out says how many, and is absent
/// when they all fit.** Decisions that fit carry no block; decisions cut carry a
/// count that, with the ones served, is every decision the thread has.
#[tokio::test]
async fn a_thread_names_the_standing_decisions_it_left_out_by_count_and_only_then() {
    let whole = a_kitchen_answer(3, 90, 0, 0).await;
    assert!(
        whole.get("decisions_not_shown").is_none(),
        "every decision fit, so none is named: {whole}"
    );
    assert_eq!(whole["count"], 4, "three decisions and the thread: {whole}");
    let cut = a_kitchen_answer(60, 600, 0, 0).await;
    let served = cut["objects"].as_array().map_or(0, Vec::len) - 1;
    assert!(served > 0 && served < 60, "the case needs a cut: {served}");
    assert_eq!(
        cut["decisions_not_shown"]["count"],
        60 - served,
        "the count left out and the ones served are all of them"
    );
}

/// **A thread cut in its standing decisions still fills what is left with its
/// records.** The block that names the decisions left out is charged once, so
/// no record that fits is left for the next part. Swept over the size of a
/// record, because the edge of the fill falls differently for each.
#[tokio::test]
async fn a_thread_cut_in_decisions_serves_every_record_that_fits() {
    for pad in 0..40 {
        let answer = a_kitchen_answer(4, 1800, 30, 60 + pad).await;
        let thread = answer["objects"]
            .as_array()
            .and_then(|objects| objects.last())
            .expect("the thread follows its decisions");
        let last = thread["facts"]
            .as_array()
            .and_then(|facts| facts.last())
            .expect("the thread serves records");
        assert!(
            answer["decisions_not_shown"].is_object() && answer["not_shown"].is_object(),
            "{pad}: the case needs both cuts"
        );
        let served = crate::answer::served_len(&answer);
        let next = crate::answer::served_len(last) + 1;
        assert!(
            served + next + 4 > jojobot_domain::text::ANSWER_CEILING,
            "{pad}: another record of {next} would have fit: {served}"
        );
    }
}

/// **A thread with no records of its own, cut in its standing decisions, keeps
/// room for the block that names them.** The thread has no fill after the
/// decisions, so the room kept before them is the only room the block has.
/// Swept over the size of a decision for the same reason as the case above.
#[tokio::test]
async fn a_thread_with_only_decisions_keeps_room_for_the_block_naming_the_rest() {
    for pad in 0..40 {
        let answer = a_kitchen_answer(60, 90 + pad, 0, 0).await;
        assert!(
            answer["decisions_not_shown"].is_object(),
            "{pad}: the case needs the cut: {}",
            answer.to_string().chars().take(300).collect::<String>()
        );
        let served = crate::answer::served_len(&answer);
        assert!(
            served <= jojobot_domain::text::ANSWER_CEILING,
            "{pad}: the answer is {served} of {} as served",
            jojobot_domain::text::ANSWER_CEILING
        );
    }
}

/// **A thread read on with `offset` serves its records and no decision**, so
/// the offset counts records whether or not decisions lead the first part.
#[tokio::test]
async fn a_thread_read_on_with_offset_counts_records_and_leads_with_no_decision() {
    let (jojobot, sid) = a_kitchen(2, 20, 5, 20).await;
    let on = recall_json(
        &jojobot,
        with_args(
            recall_args("thread:simpson-kitchen"),
            json!({"sid": sid, "offset": 2}),
        ),
    )
    .await;
    assert_eq!(on["count"], 1, "{on}");
    assert_eq!(on["objects"][0]["id"], "thread:simpson-kitchen", "{on}");
    assert_eq!(
        on["objects"][0]["facts"].as_array().map(Vec::len),
        Some(3),
        "{on}"
    );
}

/// **The first object of a browse that cannot fit whole says how many of its
/// facts were cut**, and the call that reads them.
#[tokio::test]
async fn a_browse_cuts_the_facts_of_a_first_object_and_counts_the_rest() {
    let jojobot = handler();
    for handle in ["person:bart", "person:lisa"] {
        ensure(&jojobot, handle).await;
    }
    let filler = "a long note ".repeat(100);
    for n in 0..60 {
        capture_ok(
            &jojobot,
            capture_args("person:bart", &format!("finding {n}: {filler}")),
        )
        .await;
    }
    let browse = recall_json(
        &jojobot,
        with_args(
            recall_args("alpha"),
            json!({"subject": null, "kind": "person", "facts": true}),
        ),
    )
    .await;
    let leading = &browse["objects"][0];
    assert_eq!(leading["id"], "person:bart", "{browse}");
    let shown = leading["facts"].as_array().map_or(0, Vec::len);
    assert!(shown > 0 && shown < 60, "some facts, not all: {shown}");
    let left = &leading["facts_not_shown"];
    assert_eq!(left["count"], (60 - shown) as u64, "{left}");
    assert!(
        left["how_to_proceed"]
            .as_str()
            .is_some_and(|how| how.contains("person:bart")),
        "{left}"
    );
}

/// **A list whose entries are cut still counts its ticks over every entry.**
#[tokio::test]
async fn a_cut_list_counts_its_ticks_over_every_entry() {
    let jojobot = handler();
    ensure(&jojobot, "list:homer-chores").await;
    let filler = "with a note on where it lives in the shed ".repeat(3);
    for first in (0..400).step_by(50) {
        capture_ok(
            &jojobot,
            with_args(
                capture_args("list:homer-chores", ""),
                json!({"provenance": "testimony", "entries": (first..first + 50)
                        .map(|n| format!("item {n:03} {filler}"))
                        .collect::<Vec<_>>()}),
            ),
        )
        .await;
    }
    let read = recall_json(&jojobot, recall_args("list:homer-chores")).await;
    let entry = read["objects"][0]["entries"][0]["address"]
        .as_str()
        .expect("an entry address")
        .to_string();
    capture_ok(
        &jojobot,
        with_args(
            capture_args("list:homer-chores", "swept"),
            json!({"tick": {"entry": entry, "act": "done"}}),
        ),
    )
    .await;

    let after = recall_json(&jojobot, recall_args("list:homer-chores")).await;
    assert!(
        after["not_shown"].is_object(),
        "the case needs a cut: {after}"
    );
    let ticked = &after["objects"][0]["ticked"];
    assert_eq!(ticked["of"], 400, "{ticked}");
    assert_eq!(ticked["done"], 1, "{ticked}");
}

/// Exercise the session owner as well as the raw recall tool. A probe of the
/// whole result must never make the next page look like a repeat.
#[tokio::test]
async fn only_the_page_delivered_is_held_and_its_backing_is_for_the_whole_thing() {
    let app = handler();
    make_bot(&app, "gamma").await;
    let reader = booted(&app, "gamma").await;
    for nth in 1..=4 {
        capture_ok(
            &app,
            with_args(
                capture_args("alpha", &format!("round {nth}")),
                json!({"sets":{"donuts_eaten":nth.to_string()}, "details":format!("receipt {nth}")}),
            ),
        )
        .await;
    }
    let ask = async |offset: usize, details: bool| {
        let args = json!({
            "sid":reader, "subject":"person:alpha", "facts":true, "held":true,
            "history":"donuts_eaten", "backing":true, "details":details,
            "offset":offset, "limit":2,
        });
        let answer = app.call("recall", args).await.unwrap();
        delivered(&app, answer, Some(&reader), "recall").await
    };
    let first = ask(0, false).await;
    assert_eq!(first["not_shown"]["offset"], 2, "{first}");
    assert_eq!(first["details_left_out"]["count"], 4);
    let one = &first["objects"][0];
    assert_eq!(one["history"]["count"], 4);
    assert_eq!(one["held"]["count"], 0);
    assert_eq!(one["facts"].as_array().unwrap().len(), 2);
    let second = ask(2, false).await;
    assert!(second.get("not_shown").is_none(), "{second}");
    let two = &second["objects"][0];
    assert_eq!(one["fields_backing"], two["fields_backing"]);
    assert!(two["fields_backing"]["donuts_eaten"]["claim"].is_string());
    let mut addresses = std::collections::BTreeSet::new();
    for obj in [one, two] {
        for row in obj["facts"].as_array().unwrap() {
            assert!(row["content"].is_string(), "{row}");
            addresses.insert(row["address"].as_str().unwrap());
        }
    }
    assert_eq!(addresses.len(), 4);
    let rich = ask(2, true).await;
    assert!(
        rich["objects"][0]["facts"][0]["details"].is_string(),
        "{rich}"
    );
    let again = ask(2, true).await;
    assert_eq!(
        again["objects"][0]["held"], "unchanged since served",
        "{again}"
    );
}

#[tokio::test]
async fn a_fact_limit_renders_only_the_requested_window() {
    use crate::memory::wire::FACT_RENDERS;
    let app = handler();
    for n in 1..=8 {
        capture_ok(&app, capture_args("alpha", &format!("round {n}"))).await;
    }
    FACT_RENDERS
        .scope(std::cell::Cell::new(0), async {
            let args = json!({"subject":"person:alpha","facts":true,"offset":3,"limit":2});
            let page = recall_json(&app, args).await;
            assert_eq!(page["not_shown"]["offset"], 5, "{page}");
            assert_eq!(page["not_shown"]["count"], 3);
            assert_eq!(page["objects"][0]["facts"].as_array().unwrap().len(), 2);
            assert_eq!(FACT_RENDERS.with(std::cell::Cell::get), 2);
        })
        .await;
}

/// Unbounded by the caller, but no record may be collapsed. Only the record
/// that proves the prefix too long should have to be costed beyond the page.
#[tokio::test]
async fn a_fact_limit_from_the_ceiling_stops_rendering_even_without_a_requested_limit() {
    use crate::memory::wire::FACT_RENDERS;
    let memory = shared_memory();
    let app = handler_on(memory.clone(), Arc::new(SpySearch::default()));
    let subject = EntityId("thing:alpha".into());
    memory
        .writes
        .add_entity(NewEntity::new(subject.clone(), "Alpha", "fixture"))
        .await
        .unwrap()
        .written()
        .unwrap();
    for n in 1..=40 {
        let fact = build_new_fact(
            subject.clone(),
            format!("{n:02} {}", "λ".repeat(1800)),
            "2026-10-01".parse().unwrap(),
        );
        memory
            .writes
            .capture(fact)
            .await
            .unwrap()
            .written()
            .unwrap();
    }
    FACT_RENDERS
        .scope(std::cell::Cell::new(0), async {
            let page = recall_json(&app, recall_args(subject.as_str())).await;
            let kept = page["objects"][0]["facts"].as_array().unwrap().len();
            let rendered = FACT_RENDERS.with(std::cell::Cell::get);
            assert!(kept > 10 && kept < 20, "{kept}");
            assert_eq!(page["not_shown"]["count"], 40 - kept);
            assert!(rendered <= kept + 2, "{kept} served, {rendered} rendered");
        })
        .await;
}

/// The ceiling cuts a candidate fact after selection. If a sizing probe gave
/// it credit, an edit to it would now be reported as news about a held claim.
#[tokio::test]
async fn a_cut_candidate_does_not_earn_its_own_edit_notice() {
    let app = handler();
    make_bot(&app, "gamma").await;
    let reader = booted(&app, "gamma").await;
    let mut addresses = Vec::new();
    for n in 0..8 {
        let fact = capture_ok(
            &app,
            with_args(
                capture_args("alpha", &format!("segment {n}")),
                json!({"details":"a".repeat(5_000)}),
            ),
        )
        .await;
        addresses.push(fact["address"].as_str().unwrap().to_owned());
    }

    let ask = async |full: bool| {
        let args = json!({"sid":reader, "subject":"person:alpha", "facts":full, "details":full});
        let page = app.call("recall", args).await.unwrap();
        delivered(&app, page, Some(&reader), "recall").await
    };
    let page = ask(true).await;
    let rows = page["objects"][0]["facts"].as_array().unwrap();
    assert!(!rows.is_empty() && rows.len() < addresses.len());
    assert_eq!(page["not_shown"]["offset"], rows.len());
    let shown = rows[0]["address"].as_str().unwrap();
    let missed = addresses
        .iter()
        .find(|addr| rows.iter().all(|r| r["address"] != addr.as_str()))
        .unwrap();
    for (i, address) in [shown, missed.as_str()].into_iter().enumerate() {
        let edit = with_args(
            update_args(address),
            json!({
                "content":format!("revision {i}"),"provenance":"inference"
            }),
        );
        let answer = json_of(&app.call("update_fact", edit).await.unwrap());
        assert_ne!(answer["status"], "blocked", "{answer}");
    }

    // Read the subject itself so the claims cannot hide in a parent notice.
    let next = ask(false).await;
    let news = next["held_changed"]
        .as_array()
        .expect("an edit of a held claim");
    assert_eq!(news.len(), 1, "{news:?}");
    assert_eq!(news[0]["address"], shown);
    assert!(ask(false).await.get("held_changed").is_none());
}

/// Over the ceiling, first without a ledger, then with one. The source of
/// the backed field need not be on this page. A holder sits on another row.
#[tokio::test]
async fn key_history_pays_for_only_the_page_of_facts_that_ships() {
    let app = handler_shipped();
    make_bot(&app, "gamma").await;
    let reader = booted(&app, "gamma").await;
    for n in 0..8 {
        let args = with_args(
            capture_args("person:alpha", &format!("segment {n}")),
            json!({"sets":{"donuts_eaten":n.to_string()}, "details":"λ".repeat(5_000)}),
        );
        capture_ok(&app, args).await;
    }
    capture_ok(
        &app,
        with_args(
            capture_args("person:delta", "a ticket"),
            json!({"sets":{"admits":"person:alpha"}, "provenance":"testimony"}),
        ),
    )
    .await;

    for session in [None, Some(reader.as_str())] {
        for (window, count) in [
            (json!({"limit":1}), 1),
            (json!({"offset":3,"limit":2}), 2),
            (json!({"offset":99}), 0),
        ] {
            let mut args = with_args(
                json!({"subject":"person:alpha","facts":true, "details":true,
                "history":"donuts_eaten","backing":true,"held":true}),
                window,
            );
            if let Some(sid) = session {
                args["sid"] = json!(sid);
            }
            let answer = app.call("recall", args).await.unwrap();
            let body = delivered(&app, answer, session, "recall").await;
            let object = &body["objects"][0];
            assert_eq!(object["held"]["count"], 1);
            assert!(object["fields_backing"]["donuts_eaten"].is_object());
            assert_eq!(object["facts"].as_array().unwrap().len(), count);
            let history = &object["history"];
            assert_eq!(history["count"], 8);
            assert_eq!(history["shown"], 8);
            assert_eq!(history["writes"].as_array().unwrap().len(), 8);
            assert!(history.get("not_shown").is_none());
        }
    }
}

/// A private omission counter must not crowd out a neighbour. Both walks
/// show identical fact bodies. Only the second owes a details notice.
#[tokio::test]
async fn a_walk_charges_neighbours_only_for_their_visible_rows() {
    use jojobot_domain::memory::{Edge, EdgeShape};
    async fn walk(details: bool) -> serde_json::Value {
        let memory = shared_memory();
        let app = handler_on(memory.clone(), Arc::new(SpySearch::default()));
        let target = EntityId::new(EntityKind::THING, spread_slug(0));
        for n in 0..=48 {
            let slug = spread_slug(n);
            let id = EntityId::new(EntityKind::THING, &slug);
            memory
                .writes
                .add_entity(NewEntity::new(id.clone(), &slug, "fixture"))
                .await
                .unwrap()
                .written()
                .unwrap();
            if n != 0 {
                let mut fact = build_new_fact(id, "a short link", "2026-10-01".parse().unwrap());
                fact.edge = Some(Edge::new(EdgeShape::About, target.clone()));
                fact.details = details.then(|| "a longer explanation".to_owned());
                memory
                    .writes
                    .capture(fact)
                    .await
                    .unwrap()
                    .written()
                    .unwrap();
            }
        }
        recall_json(
            &app,
            json!({
                "subject":target.as_str(), "facts":true,
                "follow":{"direction":"in","shape":"about"}
            }),
        )
        .await
    }
    let plain = walk(false).await;
    let detailed = walk(true).await;
    let shown =
        |body: &serde_json::Value| body["objects"][0]["connected"].as_array().unwrap().len();
    let count = shown(&plain);
    assert!((1..48).contains(&count));
    assert_eq!(shown(&detailed), count);
    assert_eq!(detailed["details_left_out"]["count"], count);
    assert!(plain.get("details_left_out").is_none());
    assert_eq!(
        plain["objects"][0]["connected_left_out"],
        detailed["objects"][0]["connected_left_out"]
    );
}

/// A large first list in a browse must not recompose the entire answer once
/// per included record. Count the expensive probes independently of the host.
#[test]
fn first_browse_row_finds_the_cut_across_entries_and_facts() {
    let probes = std::cell::Cell::new(0);
    let row = json!({"id":"list:alpha", "entries":vec![1; 80], "facts":vec![2; 176]});
    let kept = cut_to_fit(row, &|candidate| {
        probes.set(probes.get() + 1);
        candidate["entries"].as_array().unwrap().len()
            + candidate["facts"].as_array().unwrap().len()
            <= 159
    });
    assert_eq!(kept["entries"].as_array().unwrap().len(), 80);
    assert_eq!(kept["facts"].as_array().unwrap().len(), 79);
    assert_eq!(kept["facts_not_shown"]["count"], 97);
    assert!(probes.get() <= 16, "measured {} times", probes.get());
}

/// **What a walk's neighbours take from the first part is read on by offset.** A
/// very large answer under a walk shows fewer of the subject's own records
/// first, names how many are left, and serves each of them once further on.
#[tokio::test]
async fn a_very_large_walk_reads_every_record_of_its_subject_by_offset() {
    use jojobot_domain::memory::{Edge, EdgeShape};
    let held = 40;
    let memory = shared_memory();
    let app = handler_on(memory.clone(), Arc::new(SpySearch::default()));
    let target = EntityId::new(EntityKind::THING, spread_slug(0));
    for n in 0..=48 {
        let slug = spread_slug(n);
        let id = EntityId::new(EntityKind::THING, &slug);
        memory
            .writes
            .add_entity(NewEntity::new(id.clone(), &slug, "fixture"))
            .await
            .unwrap()
            .written()
            .unwrap();
        if n != 0 {
            let mut fact = build_new_fact(id, "a short link", "2026-10-01".parse().unwrap());
            fact.edge = Some(Edge::new(EdgeShape::About, target.clone()));
            memory
                .writes
                .capture(fact)
                .await
                .unwrap()
                .written()
                .unwrap();
        }
    }
    for n in 0..held {
        let fact = build_new_fact(
            target.clone(),
            format!("{n:02} {}", "x".repeat(900)),
            "2026-10-01".parse().unwrap(),
        );
        memory
            .writes
            .capture(fact)
            .await
            .unwrap()
            .written()
            .unwrap();
    }
    let walked = json!({"follow": {"direction": "in", "shape": "about"}});
    let records = |page: &serde_json::Value| -> Vec<String> {
        page["objects"][0]["facts"]
            .as_array()
            .expect("facts")
            .iter()
            .map(|fact| fact["address"].as_str().expect("an address").to_string())
            .collect()
    };

    let plain = recall_json(&app, recall_args(target.as_str())).await;
    let first = recall_json(
        &app,
        with_args(recall_args(target.as_str()), walked.clone()),
    )
    .await;
    assert!(
        first["objects"][0]["connected_left_out"].is_string(),
        "{first}"
    );
    assert!(
        records(&first).len() < records(&plain).len(),
        "the walk takes no room from the subject: {first}"
    );

    let mut seen = records(&first);
    let mut page = first;
    while page["not_shown"].is_object() {
        assert_eq!(page["not_shown"]["offset"], seen.len(), "{page}");
        assert_eq!(page["not_shown"]["count"], held - seen.len(), "{page}");
        page = recall_json(
            &app,
            with_args(
                with_args(recall_args(target.as_str()), walked.clone()),
                json!({"offset": seen.len()}),
            ),
        )
        .await;
        assert!(!records(&page).is_empty(), "a part serves nothing: {page}");
        seen.extend(records(&page));
    }
    assert_eq!(seen.len(), held, "{seen:?}");
    let once: std::collections::BTreeSet<&String> = seen.iter().collect();
    assert_eq!(once.len(), held, "a record is served twice: {seen:?}");
}
