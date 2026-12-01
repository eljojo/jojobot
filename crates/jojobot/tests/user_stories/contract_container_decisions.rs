//! **This file is a contract, not a story.** It pins that a container holding
//! more decisions than one answer can carry stays under the one ceiling, leads
//! with the lowest numbers in number order, and counts the rest with the call
//! that reads on. The use case, reading what the town decided, is told in
//! `container_decisions.rs`.

use serde_json::json;

use super::dsl::Story;
use super::thread_decisions::{
    KITCHEN, a_kitchen_with_two_decisions_and_ten_findings, handles, the_object,
};
use jojobot_domain::text::ANSWER_CEILING;

/// Six letters for each number, from a fixed generator, so no two slugs sit a
/// letter apart and the near-slug screen has nothing to ask about.
fn spelled(n: usize) -> String {
    let mut state = (n as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    (0..6)
        .map(|_| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            char::from(b'a' + ((state >> 33) % 26) as u8)
        })
        .collect()
}

#[tokio::test]
async fn a_topic_of_sixty_decisions_stays_under_the_ceiling_and_says_how_to_read_on() {
    let (_story, s) = Story::begin_with_session("bot:gamma").await;
    s.add("topic:rules-shelbyville", "Shelbyville rules").await;
    s.call(
        "capture",
        json!({"subject": "topic:rules-shelbyville", "content": "numbers its members",
               "provenance": "testimony", "sets": {"numbers_by": "number"}}),
    )
    .await;
    let long = "The council recorded this rule at length, with its reasons and its exceptions, \
                so that nobody reading it later has to ask what was meant. "
        .repeat(3);
    for n in 1..=60 {
        let slug = format!("sv-{}", spelled(n));
        s.call(
            "add_entity",
            json!({"kind": "decision", "handle": slug, "name": format!("Edict {}", spelled(n)),
                   "source": "user-named", "parent": "topic:rules-shelbyville",
                   "sets": {"number": n.to_string()}}),
        )
        .await;
        s.call(
            "capture",
            json!({"subject": format!("decision:{slug}"), "content": format!("{long} ({n})"),
                   "provenance": "testimony"}),
        )
        .await;
    }
    let answer = s
        .call("recall", json!({"subject": "topic:rules-shelbyville"}))
        .await;
    let read = answer.json();
    assert!(
        answer.raw().chars().count() <= jojobot_domain::text::ANSWER_CEILING,
        "the answer is under the ceiling: {} characters",
        answer.raw().chars().count()
    );
    let shown = read["objects"].as_array().expect("objects").len();
    assert!(
        shown > 1 && shown < 61,
        "some decisions lead, not all: {shown}"
    );
    // The handles are scrambled letters, so handle order is not number order: the
    // ones that lead are the lowest numbers, in order.
    let numbers: Vec<u64> = read["objects"]
        .as_array()
        .expect("objects")
        .iter()
        .take(shown - 1)
        .map(|object| {
            object["fields"]["number"]
                .as_str()
                .and_then(|held| held.parse().ok())
                .unwrap_or_else(|| panic!("a decision carries its number: {object}"))
        })
        .collect();
    assert_eq!(
        numbers,
        (1..shown as u64).collect::<Vec<_>>(),
        "number order, not handle order: {read}"
    );
    let left = read["decisions_not_shown"]["count"]
        .as_u64()
        .unwrap_or_else(|| panic!("the rest are counted: {read}"));
    assert_eq!(left as usize + shown - 1, 60, "{read}");
    assert!(
        read["decisions_not_shown"]["how_to_proceed"]
            .as_str()
            .is_some_and(|how| how.contains("recall")),
        "never a bare count: {read}"
    );
}

/// **With the research grown past the ceiling, the decisions still come back and
/// the answer names what it left out.** The thread holds three findings that
/// together are larger than one answer; asked for its records, the decisions
/// fill first, the thread comes after with the findings that fit, and the count
/// of findings it left out is on the thread beside the call that returns them.
#[tokio::test]
async fn research_past_the_ceiling_leaves_the_decisions_in_and_counts_the_research_out() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    a_kitchen_with_two_decisions_and_ten_findings(&s).await;
    for bulk in 1..=3 {
        let page: String = (0..1000)
            .map(|word| format!("report{bulk}word{word} "))
            .collect();
        s.fact(KITCHEN, &format!("bulky finding {bulk}: {page}"))
            .await;
    }

    let (answer, size) = s
        .answer_and_size("recall", json!({"subject": KITCHEN, "facts": true}))
        .await;
    assert!(
        size <= ANSWER_CEILING,
        "the answer fits one ceiling: {size}"
    );
    let ids = handles(&answer);
    assert_eq!(
        ids[..2],
        ["decision:cabinets-oak", "decision:floor-tile"],
        "the decisions survive the cut: {ids:?}"
    );
    assert_eq!(ids[2], KITCHEN, "the thread follows them: {ids:?}");
    let thread = the_object(&answer, KITCHEN);
    let shown = thread["facts"].as_array().map_or(0, Vec::len);
    let left_out = answer["not_shown"]["count"]
        .as_u64()
        .unwrap_or_else(|| panic!("the answer names what it left out: {answer}"));
    assert!(
        left_out >= 1,
        "something of the research was left out: {answer}"
    );
    assert_eq!(
        shown as u64 + left_out,
        13,
        "what is shown and what is left out are the thread's thirteen findings: {answer}"
    );
    assert_eq!(
        answer["not_shown"]["offset"].as_u64(),
        Some(shown as u64),
        "and the offset that reads on starts after the last one shown: {answer}"
    );

    // Repeating the call with that offset reads the research on, and only the
    // research: the decisions were in the first part and are not sent twice.
    let (next, size) = s
        .answer_and_size(
            "recall",
            json!({"subject": KITCHEN, "facts": true, "offset": shown}),
        )
        .await;
    assert!(
        size <= ANSWER_CEILING,
        "the next part fits one ceiling: {size}"
    );
    assert_eq!(handles(&next), vec![KITCHEN], "{next}");
    assert_eq!(
        the_object(&next, KITCHEN)["facts"][0]["address"],
        format!("{KITCHEN}#f{}", shown + 1),
        "and it starts where the first part stopped: {next}"
    );
}

/// **Decisions that together pass the ceiling are cut like any list**: those
/// that fit lead the thread, the answer counts the rest and names the browse
/// that returns them. The thread keeps room for itself, so the first part still
/// says where its research is.
#[tokio::test]
async fn decisions_past_the_ceiling_are_counted_and_a_browse_returns_them() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add(KITCHEN, "The Simpsons' kitchen renovation").await;
    s.fact(KITCHEN, "finding 1: the old cabinets are rotten")
        .await;
    for (handle, name) in [
        ("decision:cabinets-oak", "Cabinets"),
        ("decision:floor-tile", "Floor"),
        ("decision:paint-cream", "Paint"),
        ("decision:sink-copper", "Sink"),
    ] {
        s.add_under(KITCHEN, handle, name).await;
        let reasons: String = (0..900)
            .map(|word| format!("{}reason{word} ", name.to_lowercase()))
            .collect();
        s.fact(handle, &format!("{name} decided, because {reasons}"))
            .await;
    }

    let (answer, size) = s
        .answer_and_size("recall", json!({"subject": KITCHEN}))
        .await;
    assert!(
        size <= ANSWER_CEILING,
        "the answer fits one ceiling: {size}"
    );
    let ids = handles(&answer);
    assert_eq!(ids.last().map(String::as_str), Some(KITCHEN), "{ids:?}");
    let led = ids.len() - 1;
    assert!(
        (1..4).contains(&led),
        "some decisions lead and some do not fit: {ids:?}"
    );
    let left = answer["decisions_not_shown"]["count"]
        .as_u64()
        .unwrap_or_else(|| panic!("the answer counts the decisions it left out: {answer}"));
    assert_eq!(led as u64 + left, 4, "{answer}");

    let mut browsed = Vec::new();
    let mut offset = 0;
    for _ in 0..4 {
        let rest = s
            .call(
                "recall",
                json!({"kind": "decision", "parent": KITCHEN, "facts": true, "offset": offset}),
            )
            .await
            .json();
        let page = handles(&rest);
        assert!(!page.is_empty(), "{rest}");
        assert!(page.iter().all(|id| !browsed.contains(id)), "{rest}");
        browsed.extend(page);
        let Some(next) = rest["not_shown"]["offset"].as_u64() else {
            break;
        };
        assert!(next > offset, "{rest}");
        offset = next;
    }
    browsed.sort();
    assert_eq!(
        browsed,
        [
            "decision:cabinets-oak",
            "decision:floor-tile",
            "decision:paint-cream",
            "decision:sink-copper"
        ],
        "the browse must reach decisions omitted from the container answer"
    );
}
