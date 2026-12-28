//! The `records` form: claims on several subjects in one call, read whole or in parts
//! under the ceiling, and refused beside another selection.

use super::*;
use crate::harness::{delivered, with_args};
use jojobot_domain::log::claims::ClaimEvent;
use jojobot_domain::log::{ObjectId, RecordId};
use jojobot_domain::testing::build_claim_body;
use serde_json::json;

/// 🚨 **Records on two subjects come back in one call, each as it stands now.**
///
/// Three records, two subjects, and one of them written three times. The
/// positive half: the rewritten record answers with its newest wording and says
/// it was written three times. The negative half, on the same answer: neither
/// earlier wording is anywhere in it, and no chain of writes rides beside it.
/// Each half alone passes on a build that is useless: an answer that always
/// carries the chain costs every caller who wanted the wording, and an answer
/// with the wording but not the count hides that the record was ever rewritten.
#[tokio::test]
async fn recall_reads_records_on_two_subjects_in_one_call_with_only_their_current_wording() {
    let jojobot = handler();
    capture_ok(&jojobot, capture_args("alpha", "works at the old place")).await;
    capture_ok(&jojobot, capture_args("alpha", "rides to work")).await;
    capture_ok(&jojobot, capture_args("beta", "keeps bees")).await;
    for wording in ["works at the new place", "works from home"] {
        jojobot
            .call(
                "update_fact",
                with_args(
                    update_args("person:alpha#f1"),
                    json!({"provenance": "inference","content": wording}),
                ),
            )
            .await
            .expect("update ok");
    }

    let answered = recall_json(
        &jojobot,
        of_records(&["person:alpha#f1", "person:alpha#f2", "person:beta#f1"]),
    )
    .await;
    let records = answered["records"]
        .as_array()
        .unwrap_or_else(|| panic!("the records come back as a list: {answered}"));
    assert_eq!(
        records
            .iter()
            .map(|record| record["address"].as_str().unwrap_or_default().to_string())
            .collect::<Vec<_>>(),
        vec!["person:alpha#f1", "person:alpha#f2", "person:beta#f1"],
        "one answer per address, in the order asked: {answered}"
    );
    assert_eq!(records[0]["content"], "works from home");
    assert_eq!(
        records[0]["revisions"], 3,
        "the record was written three times and the answer says so: {answered}"
    );
    assert_eq!(records[0]["subject"], "person:alpha");
    assert_eq!(records[0]["provenance"], "inference");
    assert!(
        records[0]["standing"].is_string() && records[0]["recorded_at"].is_string(),
        "standing and the day it was recorded ride with the wording: {answered}"
    );
    assert_eq!(records[1]["content"], "rides to work");
    assert_eq!(records[1]["revisions"], 1);
    assert_eq!(records[2]["content"], "keeps bees");
    assert_eq!(records[2]["subject"], "person:beta");

    let text = answered.to_string();
    for earlier in ["old place", "new place"] {
        assert!(
            !text.contains(earlier),
            "an earlier wording ({earlier}) came back with the current one: {answered}"
        );
    }
    assert!(
        !text.contains("record_history") && !text.contains("\"writes\""),
        "the chain rode along with the wording: {answered}"
    );
}

/// **An address that names nothing is named, and the rest are still served.**
///
/// Three kinds of nothing in one list: a record number the thing never had, a
/// thing that does not exist, and text that is no address at all. Each is named
/// in its own place in the list; the two real records beside them are served.
#[tokio::test]
async fn recall_names_an_address_that_names_nothing_and_serves_the_rest() {
    let jojobot = handler();
    capture_ok(&jojobot, capture_args("alpha", "rides to work")).await;
    capture_ok(&jojobot, capture_args("beta", "keeps bees")).await;

    let answered = recall_json(
        &jojobot,
        of_records(&[
            "person:alpha#f1",
            "person:alpha#f9",
            "person:zeta#f1",
            "not an address",
            "person:beta#f1",
        ]),
    )
    .await;
    let records = answered["records"]
        .as_array()
        .unwrap_or_else(|| panic!("the records come back as a list: {answered}"));
    assert_eq!(records.len(), 5, "every address is answered: {answered}");
    assert_eq!(records[0]["content"], "rides to work");
    assert_eq!(records[4]["content"], "keeps bees");
    for at in [1, 2, 3] {
        assert!(
            records[at]["missing"].is_string() && records[at].get("content").is_none(),
            "address {at} names nothing and is named missing, with no wording: {answered}"
        );
    }
    assert_eq!(records[1]["address"], "person:alpha#f9");
    assert_eq!(records[2]["address"], "person:zeta#f1");
    assert_eq!(records[3]["address"], "not an address");
}

/// **A list longer than the answer ceiling stops at it, says how many it left
/// out, and the `offset` it names reads on.** Every address is read exactly once
/// across the parts, in the order asked.
#[tokio::test]
async fn recall_reads_records_in_parts_under_the_answer_ceiling() {
    let jojobot = handler();
    let wide = "a long claim ".repeat(300);
    let mut addresses = Vec::new();
    for at in 1..=12 {
        capture_ok(&jojobot, capture_args("alpha", &format!("{at} {wide}"))).await;
        addresses.push(format!("person:alpha#f{at}"));
    }
    let asked: Vec<&str> = addresses.iter().map(String::as_str).collect();

    let mut read: Vec<String> = Vec::new();
    let mut offset = 0u32;
    let mut parts = 0;
    loop {
        let part = recall_json(
            &jojobot,
            with_args(of_records(&asked), json!({"offset": offset})),
        )
        .await;
        parts += 1;
        assert!(
            part.to_string().chars().count() <= jojobot_domain::text::ANSWER_CEILING,
            "part {parts} is over the answer ceiling"
        );
        read.extend(
            part["records"]
                .as_array()
                .unwrap_or_else(|| panic!("the records come back as a list: {part}"))
                .iter()
                .map(|record| record["address"].as_str().unwrap_or_default().to_string()),
        );
        match part["not_shown"]["offset"].as_u64() {
            Some(next) => {
                assert!(part["not_shown"]["count"].as_u64().unwrap_or(0) > 0);
                offset = next as u32;
            }
            None => break,
        }
        assert!(parts < 20, "the parts never end: {part}");
    }
    assert!(
        parts > 1,
        "twelve wide records fit one answer, so the case proves nothing"
    );
    assert_eq!(
        read, addresses,
        "each address is read once, in the order asked"
    );
}

/// **A list whose records left their details out keeps room for the line that
/// says so.** The line is added after the fit, so a fit that counted only the
/// records let a whole answer run past the ceiling by the width of the line.
/// Only one record has details, so the marks the fit counts and the answer
/// later strips are small beside the line. Swept over the width of that record
/// across the edge of the fit, because the overrun shows only where the records
/// end within the width of the line from the edge.
#[tokio::test]
async fn recall_reads_records_whole_with_room_for_the_details_line() {
    let jojobot = handler();
    let filler = "a long claim ".repeat(300);
    let mut addresses = Vec::new();
    for _ in 0..5 {
        capture_ok(&jojobot, capture_args("alpha", &filler)).await;
    }
    for at in 1..=5 {
        addresses.push(format!("person:alpha#f{at}"));
    }
    capture_ok(
        &jojobot,
        with_args(
            capture_args("beta", "swings"),
            json!({"details": "why it is so"}),
        ),
    )
    .await;
    addresses.push("person:beta#f1".into());
    let asked: Vec<&str> = addresses.iter().map(String::as_str).collect();
    let ask = || async { recall_json(&jojobot, of_records(&asked)).await };

    let served = crate::answer::served_len;
    // The first answer to a session carries a teaching the later ones do not.
    ask().await;
    let headroom = jojobot_domain::text::ANSWER_CEILING - served(&ask().await);
    assert!(headroom > 200, "the case needs room to sweep: {headroom}");
    let mut whole = 0;
    for width in (headroom - 120)..=(headroom + 100) {
        jojobot
            .call(
                "update_fact",
                with_args(
                    update_args("person:beta#f1"),
                    json!({"content": "z".repeat("swings".len() + width)}),
                ),
            )
            .await
            .expect("update ok");
        let answer = ask().await;
        if answer["records"].as_array().map(Vec::len) == Some(6) {
            whole += 1;
            assert!(
                answer["details_left_out"].is_object(),
                "{width}: the case needs the line"
            );
        }
        assert!(
            served(&answer) <= jojobot_domain::text::ANSWER_CEILING,
            "{width}: the answer is {} of {} as served",
            served(&answer),
            jojobot_domain::text::ANSWER_CEILING
        );
    }
    assert!(whole > 0, "no width served every record in one answer");
}

/// **A page of records fills the answer to the ceiling exactly.** The pager
/// charges one separator for each gap between records, so the last record stays
/// whole at the width that makes the served answer equal the
/// ceiling, and one character more puts that record on the next page.
#[tokio::test]
async fn a_page_of_records_keeps_the_last_record_whole_up_to_the_exact_ceiling() {
    let jojobot = handler();
    let filler = "a long claim ".repeat(300);
    let mut addresses = Vec::new();
    for at in 1..=5 {
        capture_ok(&jojobot, capture_args("alpha", &filler)).await;
        addresses.push(format!("person:alpha#f{at}"));
    }
    capture_ok(&jojobot, capture_args("beta", "swings")).await;
    addresses.push("person:beta#f1".into());
    let asked: Vec<&str> = addresses.iter().map(String::as_str).collect();
    let ask = || async { recall_json(&jojobot, of_records(&asked)).await };
    let served = crate::answer::served_len;
    // The first answer to a session carries a teaching the later ones do not.
    ask().await;
    let base = ask().await;
    assert_eq!(base["records"].as_array().map(Vec::len), Some(6), "{base}");
    let headroom = jojobot_domain::text::ANSWER_CEILING - served(&base);
    for (extra, kept) in [(headroom, 6), (headroom + 1, 5)] {
        jojobot
            .call(
                "update_fact",
                with_args(
                    update_args("person:beta#f1"),
                    json!({"content": "z".repeat("swings".len() + extra)}),
                ),
            )
            .await
            .expect("update ok");
        let answer = ask().await;
        assert_eq!(
            answer["records"].as_array().map(Vec::len),
            Some(kept),
            "{extra} characters past the base width: {answer}"
        );
        if kept == 6 {
            assert_eq!(
                served(&answer),
                jojobot_domain::text::ANSWER_CEILING,
                "the answer fills the ceiling to the character"
            );
        }
    }
}

/// **A first record longer than the ceiling is served whole and marked with
/// the size of its served floor.**
#[tokio::test]
async fn a_first_record_over_the_ceiling_is_served_whole_and_marked() {
    let jojobot = handler();
    let long = "z".repeat(400);
    capture_ok(&jojobot, capture_args("alpha", &long)).await;
    let tight = crate::settings::CALL_BUDGET
        .scope(
            crate::settings::TokenSaving::with_budget(crate::answer::compose::Budget {
                layers: 2400,
                ceiling: 100,
            }),
            recall_json(&jojobot, of_records(&["person:alpha#f1"])),
        )
        .await;
    assert_eq!(tight["records"][0]["content"], long, "{tight}");
    let mut floor = tight.clone();
    let mark = floor
        .as_object_mut()
        .unwrap()
        .remove(crate::answer::compose::OVER_BUDGET_KEY);
    assert_eq!(
        mark,
        Some(crate::answer::served_len(&floor).into()),
        "{tight}"
    );
    assert!(crate::answer::served_len(&floor) > 100);
}

/// **`records` is its own question**, so a conflicting subject or another
/// selection beside it is refused rather than ignored, and so is an empty list.
#[tokio::test]
async fn recall_refuses_records_beside_another_selection_or_with_none() {
    let jojobot = handler();
    capture_ok(&jojobot, capture_args("alpha", "rides to work")).await;

    let beside = recall_json(
        &jojobot,
        with_args(
            of_records(&["person:alpha#f1"]),
            json!({"subject": "person:beta"}),
        ),
    )
    .await;
    assert!(
        beside["status"] == "blocked"
            && beside["wrote"] == false
            && beside.to_string().contains("subject"),
        "a conflicting subject was not refused, naming it: {beside}"
    );
    let shaped = recall_json(
        &jojobot,
        with_args(of_records(&["person:alpha#f1"]), json!({"kind": "person"})),
    )
    .await;
    assert!(
        shaped["status"] == "blocked" && shaped.to_string().contains("kind"),
        "an argument that shapes another question was dropped without a word: {shaped}"
    );
    for (ticks, ticks_offset) in [(Some(false), None), (Some(true), None), (None, Some(0))] {
        let answer = recall_json(
            &jojobot,
            with_args(
                of_records(&["person:alpha#f1"]),
                json!({"ticks": ticks,"ticks_offset": ticks_offset}),
            ),
        )
        .await;
        assert_eq!(answer["status"], "blocked", "{answer}");
        assert_eq!(answer["wrote"], false, "{answer}");
        assert!(answer.to_string().contains("ticks"), "{answer}");
    }
    let empty = recall_json(&jojobot, of_records(&[])).await;
    assert!(
        empty["status"] == "blocked" && empty["wrote"] == false,
        "an empty list was not refused: {empty}"
    );
    let alone = recall_json(&jojobot, of_records(&["person:alpha#f1"])).await;
    assert_eq!(
        alone["records"][0]["content"], "rides to work",
        "the same list, sent alone, is served: {alone}"
    );
}

/// **A claim stored with no moment of its own reads it as null, and the short form of a
/// record has no such key.** A claim stamped at its capture carries its moment on the
/// same full read.
#[tokio::test]
async fn a_claim_stored_without_its_moment_reads_null_or_leaves_the_key_out() {
    let (jojobot, served) = crate::harness::handler_staged();
    capture_ok(&jojobot, capture_args("alpha", "captured today")).await;
    let claim = build_claim_body(
        "f9",
        ObjectId(served.key_of("person:alpha")),
        "kept from before the moment was stored",
        jiff::civil::date(2026, 1, 1),
    );
    served
        .submit_events(vec![jojobot_domain::log::claims::import::live(
            ClaimEvent::RecordCreated {
                record: RecordId("stampless".into()),
                claim,
            },
            jiff::Timestamp::now(),
            None,
        )])
        .await;

    let answered = recall_json(&jojobot, recall_args("alpha")).await;
    let facts = answered["objects"][0]["facts"]
        .as_array()
        .unwrap_or_else(|| panic!("the claims of the subject: {answered}"));
    let of = |address: &str| {
        facts
            .iter()
            .find(|fact| fact["address"] == address)
            .unwrap_or_else(|| panic!("{address} is read: {answered}"))
    };
    assert!(
        of("person:alpha#f1")["inserted_at"].is_string(),
        "{answered}"
    );
    assert_eq!(
        of("person:alpha#f9").get("inserted_at"),
        Some(&serde_json::Value::Null),
        "{answered}"
    );

    let short = recall_json(&jojobot, of_records(&["person:alpha#f9"])).await;
    let record = &short["records"][0];
    assert_eq!(record["address"], "person:alpha#f9", "{short}");
    assert_eq!(record.get("inserted_at"), None, "{short}");
}

/// **A session holds a record as it was read**, so an edit between the read and its delivery is
/// news on the next answer.
#[tokio::test]
async fn an_edit_after_the_read_of_a_record_is_told_on_the_next_answer() {
    let jojobot = handler();
    make_bot(&jojobot, "otto").await;
    make_bot(&jojobot, "gamma").await;
    let claim = address_of(&capture_ok(&jojobot, capture_args("alpha", "keeps bees")).await);
    let (otto, other) = (as_bot(&jojobot, "otto"), as_bot(&jojobot, "gamma"));
    let asked = with_args(of_records(&[&claim]), json!({ "sid": otto }));
    let asked: RecallArgs = serde_json::from_value(asked).expect("the arguments");

    let answer = jojobot.recall(Parameters(asked)).await;
    let answer = answer.expect("the record is read");
    jojobot
        .call(
            "update_fact",
            with_args(
                update_args(&claim),
                json!({"sid": other, "content": "keeps wasps", "provenance": "inference"}),
            ),
        )
        .await
        .expect("the edit lands");
    let served = delivered(&jojobot, answer, Some(&otto), "recall").await;
    assert_eq!(served["records"][0]["content"], "keeps bees", "{served}");

    let next = json!({"subject": "person:alpha", "sid": otto});
    let next = jojobot
        .call("recall", next)
        .await
        .expect("the thing is read");
    let next = delivered(&jojobot, next, Some(&otto), "recall").await;
    let told = json!([{"address": claim, "claim": "edited"}]);
    assert_eq!(next["held_changed"], told, "{next}");
}
