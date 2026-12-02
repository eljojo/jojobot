//! A rule index names whole labels and leaves engine records out.

use super::identity::unseated_rules;
use super::{OrientArgs, Parameters};
use crate::harness::{Served, boot, handler_on, json_of, make_bot, text_of};
use crate::memory::testing::{capture_args, capture_ok};
use crate::session::testing::{fixture_sid, with_sessions};
use jojobot_domain::memory::{EntityId, Fact};
use jojobot_domain::session::SessionState;
use jojobot_domain::session::testing::InMemorySessions;
use std::sync::Arc;

async fn unseated_rule() -> Fact {
    Served::plain()
        .rules_index_records()
        .await
        .into_iter()
        .find(|fact| fact.content == "An unseated rule")
        .unwrap()
}

fn line(rule: &Fact) -> String {
    let index = unseated_rules(&rule.subject, std::slice::from_ref(rule), 1).unwrap();
    assert_eq!(index["listed"][0]["address"], rule.address().to_string());
    index["listed"][0]["line"].as_str().unwrap().into()
}

#[tokio::test]
async fn rules_index_boot_counts_and_lists_only_rules() {
    let world = Served::plain();
    let records = world.rules_index_records().await;
    let answer = boot(&handler_on(&world), records[0].subject.slug()).await;
    let identity = &answer["identity"];
    let carried = identity["rules"]
        .as_array()
        .expect("the boot carries rules");
    assert_eq!(carried.len(), 1, "{identity}");
    assert_eq!(carried[0]["content"], "A carried rule");
    assert!(
        identity["rules_note"]
            .as_str()
            .unwrap()
            .contains("1 of 2 rules in force"),
        "{identity}"
    );
    let listed = identity["unseated_rules"]["listed"].as_array().unwrap();
    assert_eq!(listed.len(), 1, "{identity}");
    let unseated = records
        .iter()
        .find(|f| f.content == "An unseated rule")
        .unwrap();
    assert_eq!(listed[0]["address"], unseated.address().to_string());
    assert_eq!(listed[0]["line"], "An unseated rule");
}

/// **The boot carries the domain's count, and counts rules only**: the fixture
/// holds two rules and three bookkeeping records, none of which names a purpose.
/// The table of the condition itself is the domain's (`unfiled_tests` in `seats.rs`).
#[tokio::test]
async fn off_the_tree_rides_the_boot_of_a_bot_with_unfiled_rules() {
    let world = Served::plain();
    let records = world.rules_index_records().await;
    let answer = boot(&handler_on(&world), records[0].subject.slug()).await;
    let identity = &answer["identity"];
    assert_eq!(
        identity["attention_rules_off_the_tree"]["count"], 2,
        "{identity}"
    );
    for key in ["warning", "how_to_fix"] {
        let text = identity["attention_rules_off_the_tree"][key]
            .as_str()
            .unwrap_or_else(|| panic!("{key} is readable text: {identity}"));
        assert!(!text.is_empty(), "{key}: {identity}");
        assert_eq!(
            text,
            text.split_whitespace().collect::<Vec<_>>().join(" "),
            "{key} is one readable line: {identity}"
        );
    }
    // **The fix names what a bot can reach**: the skill that teaches filing, and
    // the call that lists the rules the count means.
    let fix = identity["attention_rules_off_the_tree"]["how_to_fix"]
        .as_str()
        .expect("how_to_fix is text");
    assert!(
        fix.contains("organizing") && fix.contains("recall"),
        "the fix names the skill and the call: {fix}"
    );
    assert!(
        !fix.contains("root"),
        "the fix speaks no word the surface never teaches: {fix}"
    );
}

#[tokio::test]
async fn off_the_tree_is_absent_from_the_boot_of_a_bot_with_no_rules() {
    let jojobot = crate::harness::handler();
    make_bot(&jojobot, "gamma").await;
    let answer = boot(&jojobot, "gamma").await;
    assert_eq!(answer["identity"]["bot"]["id"], "bot:gamma", "{answer}");
    assert!(
        answer["identity"]
            .get("attention_rules_off_the_tree")
            .is_none(),
        "{}",
        answer["identity"]
    );
}

#[tokio::test]
async fn rules_index_never_cuts_an_unlabelled_rules_applicability() {
    let mut rule = unseated_rule().await;
    assert_eq!(line(&rule), "An unseated rule");
    rule.content = format!(
        "{} only when editing release workflows.",
        "Keep every assertion intact ".repeat(5)
    );
    let note = "Set a short subject label; recall this address for the whole rule.";
    assert_eq!(line(&rule), note);
    rule.fields
        .insert("subject".into(), "Before editing release workflows".into());
    assert_eq!(line(&rule), "Before editing release workflows");
}

#[tokio::test]
async fn rules_index_never_cuts_a_long_subject_label() {
    let mut rule = unseated_rule().await;
    rule.fields.insert("subject".into(), "界".repeat(80));
    assert_eq!(line(&rule), "界".repeat(80));
    rule.fields.insert("subject".into(), "界".repeat(81));
    assert_eq!(
        line(&rule),
        "Set a short subject label; recall this address for the whole rule."
    );
}

#[test]
fn rules_index_settings_label_is_engine_owned() {
    let jojobot = crate::harness::handler();
    let bot = EntityId("bot:gamma".into());
    let label = [("settings_record".into(), "true".into())].into();
    assert!(
        jojobot
            .refuses_a_hand_written_review_stamp(&bot, &label, &[])
            .is_some()
    );
    assert!(
        jojobot
            .refuses_a_hand_written_review_stamp(
                &bot,
                &Default::default(),
                &["settings_record".into()]
            )
            .is_some()
    );
    let setting = [("example_mode".into(), "on".into())].into();
    assert!(
        jojobot
            .refuses_a_hand_written_review_stamp(&bot, &setting, &[])
            .is_none()
    );
}

#[test]
fn rules_index_settings_label_cannot_be_smuggled_by_spaces() {
    let jojobot = crate::harness::handler();
    let bot = EntityId("bot:gamma".into());
    let label = [(" settings_record ".into(), "true".into())].into();
    assert!(
        jojobot
            .refuses_a_hand_written_review_stamp(&bot, &label, &[])
            .is_some()
    );
    assert!(
        jojobot
            .refuses_a_hand_written_review_stamp(
                &bot,
                &Default::default(),
                &[" settings_record ".into()]
            )
            .is_some()
    );
}

#[tokio::test]
async fn rules_index_engine_settings_are_marked_but_authored_sets_remain_rules() {
    use crate::harness::{json_of, writing_as};
    use crate::memory::testing::{add_args, capture_args, capture_ok};
    use crate::memory::{AddEntityArgs, CaptureArgs, UpdateEntityArgs};
    use rmcp::handler::server::wrapper::Parameters;

    let (jojobot, memory) = crate::harness::handler_staged();
    let created = json_of(
        &jojobot
            .add_entity(Parameters(AddEntityArgs {
                sets: Some([("example_mode".into(), "on".into())].into()),
                ..add_args("bot", "gamma", "Gamma rule index fixture")
            }))
            .await
            .unwrap(),
    );
    assert_ne!(created["status"], "blocked", "{created}");
    let gamma = EntityId("bot:gamma".into());
    let records = memory.reads.recall(&gamma).await.unwrap();
    let first = records
        .iter()
        .find(|f| f.content == "Gamma rule index fixture")
        .unwrap();
    assert_eq!(
        first.fields.get("settings_record").map(String::as_str),
        Some("true")
    );
    let writer = writing_as(&jojobot);
    crate::session::testing::stand_up_the_bot_of(&jojobot, &writer).await;
    for value in ["off", "on"] {
        let args: UpdateEntityArgs = serde_json::from_value(serde_json::json!({
            "handle": "bot:gamma", "sets": {"example_mode": value}, "sid": writer
        }))
        .unwrap();
        let answer = json_of(&jojobot.update_entity(Parameters(args)).await.unwrap());
        assert_ne!(answer["status"], "blocked", "{answer}");
    }
    let records = memory.reads.recall(&gamma).await.unwrap();
    let updates: Vec<_> = records
        .iter()
        .filter(|f| f.content == "Set example_mode on @bot:gamma.")
        .collect();
    assert_eq!(
        updates.len(),
        1,
        "repeated own settings still rewrite their claim"
    );
    assert_eq!(
        updates[0].fields.get("settings_record").map(String::as_str),
        Some("true")
    );
    capture_ok(
        &jojobot,
        CaptureArgs {
            sets: Some([("example_mode".into(), "on".into())].into()),
            ..capture_args(
                "bot:gamma",
                "Before editing workflows, keep every assertion.",
            )
        },
    )
    .await;
    let records = memory.reads.recall(&gamma).await.unwrap();
    let rules = jojobot_domain::memory::rules_in_force(&records);
    assert_eq!(rules.len(), 1, "{rules:?}");
    assert_eq!(
        rules[0].content,
        "Before editing workflows, keep every assertion."
    );
    assert!(
        !memory
            .reads
            .fields(&gamma)
            .await
            .unwrap()
            .contains_key("settings_record")
    );
}

/// **The off-the-tree warning reaches a bot on every named boot, and sits
/// before the charter, which can be long.** The bot holds two rules that name
/// no purpose and an abandoned run. The fresh boot, the answer to the offer and
/// the boot a compaction report is owed all carry the count, and in the served
/// text the warning comes ahead of the charter key. The paired case above gives
/// a bot with no rules none of it.
#[tokio::test]
async fn the_off_the_tree_warning_rides_every_named_boot_ahead_of_the_charter() {
    let jojobot = with_sessions(Arc::new(InMemorySessions::new()));
    make_bot(&jojobot, "gamma").await;
    for content in ["checks the board first", "reports at the end of each piece"] {
        capture_ok(&jojobot, capture_args("bot:gamma", content)).await;
    }
    let wrapped = crate::session::testing::seed_run(
        &jojobot,
        "gamma",
        fixture_sid(line!()).as_str(),
        "the run that wrapped",
        jiff::Timestamp::now() - jiff::SignedDuration::from_hours(3),
    )
    .await;
    crate::session::testing::seed_append(
        &jojobot,
        &wrapped,
        "wrapped half done",
        jiff::Timestamp::now(),
    )
    .await;
    crate::session::testing::close_seeded(
        &jojobot,
        &wrapped,
        SessionState::Wrapped,
        jiff::Timestamp::now(),
    )
    .await;
    crate::session::testing::seed_run(
        &jojobot,
        "gamma",
        fixture_sid(line!()).as_str(),
        "reading the hand-off",
        jiff::Timestamp::now(),
    )
    .await;
    // What a restart does: the registry learns the seeded runs from the log.
    jojobot
        .session_log
        .read(|view| {
            jojobot
                .registry
                .rebuild_from_log(&view, jiff::Timestamp::now())
        })
        .expect("the State is lent")
        .expect("the log rebuilds the registry");
    let key = "attention_rules_off_the_tree";

    let offering = boot(&jojobot, "gamma").await;
    assert_eq!(offering["identity"][key]["count"], 2, "{offering}");
    let run = offering["session"]["choices"][0]["run"]
        .as_str()
        .expect("the wrapped run is offered")
        .to_string();
    let code = offering["session"]["offer_code"]
        .as_str()
        .expect("the offer carries a code")
        .to_string();

    let call =
        |compacted: Option<bool>, resume: Option<String>, sid: Option<String>, offer_code| {
            jojobot.start_here(Parameters(OrientArgs {
                agent: None,
                request_id: None,
                compacted,
                claim: None,
                timezone: None,
                today: None,
                bot: Some("gamma".into()),
                brief: None,
                skill: None,
                section: None,
                resume,
                sid,
                ask_for_code: None,
                challenge: None,
                code: None,
                offer_code,
            }))
        };
    let answer = json_of(&call(None, Some(run), None, Some(code)).await.expect("ok"));
    assert_eq!(answer["identity"][key]["count"], 2, "{answer}");
    let sid = answer["session"]["sid"]
        .as_str()
        .expect("a key")
        .to_string();

    let compacted = call(Some(true), None, Some(sid), None).await.expect("ok");
    let text = text_of(&compacted);
    assert_eq!(json_of(&compacted)["identity"][key]["count"], 2, "{text}");
    let warning = text.find(key).expect("the warning is served");
    let charter = text.find("\"charter\":").expect("the charter is served");
    assert!(warning < charter, "the warning comes first: {text}");
}
