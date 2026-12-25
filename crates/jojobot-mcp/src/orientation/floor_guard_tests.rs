//! **What the floor guard of a merge or a rename leaves alone**, beside the
//! cases that show it refusing.

use super::floor_merge_tests::a_bot_at_the_brink;
use crate::harness::*;
use crate::memory::merge_entities::MergeArgs;
use crate::memory::testing::*;
use rmcp::handler::server::wrapper::Parameters;
/// A readable merge and rename carry no unmeasured floor.
#[tokio::test]
async fn a_readable_merge_and_rename_have_no_unmeasured_floor() {
    let world = Served::plain();
    let healthy = handler_on(&world);
    for slug in ["gamma", "delta", "sigma", "omega"] {
        make_bot(&healthy, slug).await;
    }

    let measured = merged(&healthy, "bot:omega", "bot:delta").await;
    assert_ne!(measured["status"], "blocked", "{measured}");
    assert!(measured.get("reads_left").is_none(), "{measured}");
    let measured = renamed(&healthy, "bot:delta", "bot:rho").await;
    assert_ne!(measured["status"], "blocked", "{measured}");
    assert!(measured.get("reads_left").is_none(), "{measured}");
}

async fn merged(jojobot: &crate::Jojobot, duplicate: &str, survivor: &str) -> serde_json::Value {
    let args = MergeArgs {
        request_id: None,
        duplicate: duplicate.into(),
        survivor: survivor.into(),
        reason: None,
        recorded_at: None,
        sid: Some(writing_as(jojobot)),
    };
    json_of(
        &jojobot
            .merge_entities(Parameters(args))
            .await
            .expect("merge answers"),
    )
}

async fn renamed(jojobot: &crate::Jojobot, handle: &str, to: &str) -> serde_json::Value {
    let args = crate::memory::rename_entity::RenameEntityArgs {
        request_id: None,
        handle: handle.into(),
        to: to.into(),
        parent: None,
        recorded_at: None,
        override_token: None,
        override_reason: None,
        sid: Some(writing_as(jojobot)),
    };
    json_of(
        &jojobot
            .rename_entity(Parameters(args))
            .await
            .expect("rename answers"),
    )
}

#[tokio::test]
async fn a_rename_measure_counts_the_repointed_box_name() {
    use jojobot_domain::log::claims::{self, RenameRequest};
    use jojobot_domain::log::projection::{FamilyView, stage_claims};
    use jojobot_domain::memory::EntityId;

    let jojobot = crate::mailboxes::testing::mailbox_handler();
    make_bot(&jojobot, "mu").await;
    let to = EntityId("bot:epsilon".into());
    let day = jojobot.clock().today_in(&jiff::tz::TimeZone::UTC);
    let request = RenameRequest {
        inputs: Default::default(),
        from: EntityId("bot:mu".into()),
        to: to.clone(),
        parent: None,
        day,
        token: None,
        reason: None,
    };
    let (stored_name, rendered) = jojobot
        .reads
        .over(|view| {
            let events =
                claims::prepare_rename(view.claims, &view.claims.declared_types(), &request)
                    .expect("the rename is admitted");
            let state = stage_claims(
                view.claims,
                events
                    .into_iter()
                    .map(|event| claims::import::live(event, jojobot.clock().now(), None)),
            );
            let view = FamilyView {
                claims: &state,
                ..view
            };
            let boxes = jojobot_domain::log::mail::list_mailboxes(view.mail, &state);
            let owned: Vec<_> = boxes.iter().filter(|mailbox| mailbox.owner == to).collect();
            assert_eq!(owned.len(), 1, "{boxes:?}");
            let entity = state.entity(&to).expect("the renamed bot");
            let layers = [Some(&jojobot.reads), None].map(|reads| {
                let boot = super::orient::BootView {
                    view,
                    reads,
                    mail_available: true,
                    clock: *jojobot.clock(),
                };
                boot.identity(&entity, false, day)
                    .expect("the identity")
                    .into_iter()
                    .find(|layer| layer.name == "owned_mailbox")
                    .expect("the box block")
                    .body
            });
            (owned[0].name.to_string(), layers)
        })
        .expect("the held view");
    assert_eq!(stored_name, "mu");
    assert_eq!(rendered[0]["name"], "mu", "a boot reports the stored box");
    assert_eq!(
        rendered[1]["name"], "epsilon",
        "the measure counts the box after repointing: {rendered:?}"
    );
}

/// **The names a merge brings grow the survivor's boot too.** The duplicate holds
/// no rule at all, only a long name, and the survivor is at the ceiling, so the
/// refusal is the names' and not a rule's.
#[tokio::test]
async fn a_merge_that_brings_only_a_long_name_takes_a_bots_boot_over_the_ceiling() {
    let jojobot = crate::mailboxes::testing::mailbox_handler();
    make_bot(&jojobot, "sigma").await;
    a_bot_at_the_brink(&jojobot, "gamma").await;
    let long = "delta-with-a-name-that-is-long-and-carries-no-rule";
    make_bot(&jojobot, long).await;

    let reads = crate::memory::reads_left::ReadsLeft::default();
    let before = jojobot.boot_floors_of_bots(&reads).await;
    let refused = merged(&jojobot, &format!("bot:{long}"), "bot:gamma").await;
    assert_eq!(
        jojobot.boot_floors_of_bots(&reads).await,
        before,
        "a refused merge leaves every boot unchanged: {refused}"
    );
    assert_eq!(
        refused["status"], "blocked",
        "the names took the survivor over the ceiling and the merge landed: {refused}"
    );
    assert!(
        refused["floor"].as_u64() > refused["budget"].as_u64(),
        "the refusal is the boot floor's: {refused}"
    );
}

#[tokio::test]
async fn merging_the_only_other_bot_can_shrink_a_full_boot() {
    use jojobot_domain::memory::EntityId;

    let jojobot = crate::mailboxes::testing::mailbox_handler();
    a_bot_at_the_brink(&jojobot, "gamma").await;
    let long = "delta-with-a-name-that-is-long-and-carries-no-rule";
    make_bot(&jojobot, long).await;
    let bot = EntityId("bot:gamma".into());
    let floor = async || {
        let floor = jojobot
            .boot_floors_of_bots(&crate::memory::reads_left::ReadsLeft::default())
            .await
            .into_iter()
            .find(|(handle, _)| handle == &bot)
            .expect("gamma's floor")
            .1;
        let parts = jojobot
            .boot_parts(
                Some(&bot),
                super::Answering::Nothing,
                jojobot.clock().today_in(&jiff::tz::TimeZone::UTC),
                super::identity::Repair::No,
            )
            .await
            .unwrap()
            .unwrap();
        (floor, parts.snapshot)
    };
    let (before, snapshot) = floor().await;
    assert_eq!(snapshot["entities"]["bots_left_out"]["count"], 1);
    let merged = merged(&jojobot, &format!("bot:{long}"), "bot:gamma").await;
    assert_ne!(
        merged["status"], "blocked",
        "the last colleague leaves the roster: before={before}, {merged}"
    );
    let (after, snapshot) = floor().await;
    assert!(
        snapshot["entities"].get("bots_left_out").is_none(),
        "{snapshot}"
    );
    assert!(after < before, "before={before}, after={after}");
    assert_eq!(merged["survivor"]["foldedNames"], serde_json::json!([long]));
}

#[tokio::test]
async fn a_merge_counts_the_seat_count_carried_from_the_duplicate() {
    use jojobot_domain::memory::{EntityId, NewFact};

    let jojobot = crate::mailboxes::testing::mailbox_handler();
    for slug in ["gamma", "delta", "sigma"] {
        make_bot(&jojobot, slug).await;
    }
    let seats = |bot: &str| crate::memory::CaptureArgs {
        sets: Some([("rule_seats".into(), "6".into())].into()),
        ..capture_args(bot, "Carries six rules.")
    };
    let temporary = capture_ok(&jojobot, seats("bot:gamma")).await;
    capture_ok(&jojobot, seats("bot:delta")).await;
    let bot = EntityId("bot:gamma".into());
    let today = jojobot.clock().today_in(&jiff::tz::TimeZone::UTC);
    for index in 0..6 {
        let content = if index == 0 {
            "x".repeat(20_000)
        } else {
            format!("Rule {index}.")
        };
        let mut new = NewFact::about(bot.clone(), content, today);
        new.fields.insert("starred".into(), "true".into());
        jojobot
            .writes
            .capture(new)
            .await
            .unwrap()
            .written()
            .unwrap();
    }
    let lowered = json_of(
        &jojobot
            .update_fact(Parameters(crate::memory::update_fact::UpdateFactArgs {
                clear_fields: Some(vec!["rule_seats".into()]),
                ..update_args(temporary["address"].as_str().unwrap())
            }))
            .await
            .unwrap(),
    );
    assert_ne!(lowered["status"], "blocked", "{lowered}");
    let fields = jojobot.reads.fields(&bot).unwrap();
    assert!(!fields.contains_key("rule_seats"), "{fields:?}");
    let held = jojobot.reads.recall(&bot).unwrap();
    assert_eq!(
        held.iter()
            .filter(|fact| jojobot_domain::memory::seats::is_starred(&fact.fields))
            .count(),
        6
    );
    let before = jojobot
        .boot_floors_of_bots(&crate::memory::reads_left::ReadsLeft::default())
        .await
        .into_iter()
        .find(|(handle, _)| handle == &bot)
        .unwrap()
        .1;
    assert!(before < 28_000, "the five carried rules fit: {before}");
    let refused = merged(&jojobot, "bot:delta", "bot:gamma").await;
    assert_eq!(
        refused["refusal_code"], "BootTooHeavy",
        "before={before}: {refused}"
    );
    assert_eq!(jojobot.reads.fields(&bot).unwrap(), fields);
    assert_eq!(jojobot.reads.recall(&bot).unwrap(), held);
}

async fn a_full_bot_with_a_long_rule_waiting() -> (crate::Jojobot, String, String) {
    use jojobot_domain::memory::{EntityId, NewFact};

    let jojobot = crate::mailboxes::testing::mailbox_handler();
    make_bot(&jojobot, "gamma").await;
    let seats = capture_ok(
        &jojobot,
        crate::memory::CaptureArgs {
            sets: Some([("rule_seats".into(), "2".into())].into()),
            ..capture_args("bot:gamma", "Carries two rules.")
        },
    )
    .await;
    let seats = seats["address"].as_str().unwrap().to_string();
    let bot = EntityId("bot:gamma".into());
    let today = jojobot.clock().today_in(&jiff::tz::TimeZone::UTC);
    let mut short = String::new();
    for content in ["x".repeat(20_000), "Keep the rack tidy.".into()] {
        let mut new = NewFact::about(bot.clone(), content, today);
        new.fields.insert("starred".into(), "true".into());
        short = jojobot
            .writes
            .capture(new)
            .await
            .unwrap()
            .written()
            .unwrap()
            .address()
            .to_string();
    }
    let lowered = json_of(
        &jojobot
            .update_fact(Parameters(crate::memory::update_fact::UpdateFactArgs {
                sets: Some([("rule_seats".into(), "1".into())].into()),
                ..update_args(&seats)
            }))
            .await
            .unwrap(),
    );
    assert_ne!(lowered["status"], "blocked", "{lowered}");
    assert_eq!(jojobot.reads.fields(&bot).unwrap()["rule_seats"], "1");
    fill_charter(&jojobot, &bot).await;
    (jojobot, seats, short)
}

async fn fill_charter(jojobot: &crate::Jojobot, bot: &jojobot_domain::memory::EntityId) {
    let charter = async |length| {
        json_of(
            &jojobot
                .set_charter(Parameters(crate::memory::SetCharterArgs {
                    request_id: None,
                    bot: bot.to_string(),
                    prose: "x".repeat(length),
                    sid: Some(writing_as(jojobot)),
                }))
                .await
                .unwrap(),
        )
    };
    let heavy = charter(40_000).await;
    assert_eq!(heavy["refusal_code"], "BootTooHeavy", "{heavy}");
    let fits = charter(40_000 - heavy["over"].as_u64().unwrap() as usize).await;
    assert_ne!(fits["status"], "blocked", "{fits}");
}

#[tokio::test]
async fn clearing_a_seat_count_measures_the_default_seats() {
    let (jojobot, seats, _) = a_full_bot_with_a_long_rule_waiting().await;
    let bot = jojobot_domain::memory::EntityId("bot:gamma".into());
    let before = jojobot.reads.recall(&bot).unwrap();
    let refused = json_of(
        &jojobot
            .update_fact(Parameters(crate::memory::update_fact::UpdateFactArgs {
                clear_fields: Some(vec!["rule_seats".into()]),
                ..update_args(&seats)
            }))
            .await
            .unwrap(),
    );
    assert_eq!(refused["refusal_code"], "BootTooHeavy", "{refused}");
    assert_eq!(jojobot.reads.recall(&bot).unwrap(), before);
}

#[tokio::test]
async fn archiving_a_seated_rule_measures_the_rule_that_takes_its_seat() {
    let (jojobot, _, short) = a_full_bot_with_a_long_rule_waiting().await;
    let bot = jojobot_domain::memory::EntityId("bot:gamma".into());
    let before = jojobot.reads.recall(&bot).unwrap();
    let refused = json_of(
        &jojobot
            .update_fact(Parameters(crate::memory::update_fact::UpdateFactArgs {
                status: Some("archived".into()),
                ..update_args(&short)
            }))
            .await
            .unwrap(),
    );
    assert_eq!(refused["refusal_code"], "BootTooHeavy", "{refused}");
    assert_eq!(jojobot.reads.recall(&bot).unwrap(), before);
}

#[tokio::test]
async fn an_alias_edit_of_a_full_bot_is_refused() {
    let (jojobot, _, _) = a_full_bot_with_a_long_rule_waiting().await;
    let bot = jojobot_domain::memory::EntityId("bot:gamma".into());
    let before = jojobot.reads.scan_entity(&bot).unwrap();
    let refused = json_of(
        &jojobot
            .update_entity(Parameters(
                serde_json::from_value(serde_json::json!({
                    "handle": bot.as_str(),
                    "aliases": ["x".repeat(180)],
                    "sid": writing_as(&jojobot),
                }))
                .unwrap(),
            ))
            .await
            .unwrap(),
    );
    assert_eq!(refused["refusal_code"], "BootTooHeavy", "{refused}");
    assert_eq!(jojobot.reads.scan_entity(&bot).unwrap(), before);
}

#[tokio::test]
async fn a_topic_renamed_into_a_bot_is_measured() {
    use jojobot_domain::memory::{EntityId, NewFact};

    let jojobot = crate::mailboxes::testing::mailbox_handler();
    let today = jojobot.clock().today_in(&jiff::tz::TimeZone::UTC);
    for (slug, contents) in [
        ("delta", vec!["Keep the rack tidy.".into()]),
        ("gamma", vec!["x".repeat(20_000), "y".repeat(20_000)]),
    ] {
        let from = EntityId(format!("topic:{slug}"));
        let to = EntityId(format!("bot:{slug}"));
        ensure(&jojobot, from.as_str()).await;
        for content in contents {
            let mut new = NewFact::about(from.clone(), content, today);
            new.fields.insert("starred".into(), "true".into());
            jojobot
                .writes
                .capture(new)
                .await
                .unwrap()
                .written()
                .unwrap();
        }
        let before = jojobot.reads.scan_entity(&from).unwrap();
        let claims = jojobot.reads.recall(&from).unwrap();
        let answer = renamed(&jojobot, from.as_str(), to.as_str()).await;
        if slug == "delta" {
            assert_ne!(answer["status"], "blocked", "{answer}");
            assert_eq!(jojobot.reads.recall(&to).unwrap().len(), claims.len());
            let floors = jojobot
                .boot_floors_of_bots(&crate::memory::reads_left::ReadsLeft::default())
                .await;
            assert!(
                floors
                    .iter()
                    .any(|(bot, size)| bot == &to && *size <= 28_000)
            );
        } else {
            assert_eq!(answer["refusal_code"], "BootTooHeavy", "{answer}");
            assert_eq!(jojobot.reads.scan_entity(&from).unwrap(), before);
            assert_eq!(jojobot.reads.recall(&from).unwrap(), claims);
        }
    }
}

#[tokio::test]
async fn a_capture_measures_the_starred_rule_its_companion_rewrites() {
    use jojobot_domain::memory::EntityId;

    for full in [false, true] {
        let jojobot = crate::mailboxes::testing::mailbox_handler();
        make_bot(&jojobot, "gamma").await;
        let bot = EntityId("bot:gamma".into());
        let carried = capture_ok(
            &jojobot,
            crate::memory::CaptureArgs {
                fields: Some([("starred".into(), "true".into())].into()),
                sets: Some([("runs_out".into(), "2026-11-01".into())].into()),
                ..capture_args(bot.as_str(), "The rack needs a check before the term ends.")
            },
        )
        .await;
        let address = address_of(&carried);
        assert!(jojobot.reads.fields(&bot).unwrap().contains_key("due_on"));
        if full {
            fill_charter(&jojobot, &bot).await;
        }
        let before = jojobot.reads.recall(&bot).unwrap();
        let answer = json_of(
            &jojobot
                .capture(Parameters(crate::memory::CaptureArgs {
                    sets: Some([("ended".into(), "finished".into())].into()),
                    ..capture_args(bot.as_str(), "The rack check has ended.")
                }))
                .await
                .unwrap(),
        );
        if full {
            assert_eq!(answer["refusal_code"], "BootTooHeavy", "{answer}");
            assert_eq!(jojobot.reads.recall(&bot).unwrap(), before);
        } else {
            assert_ne!(answer["status"], "blocked", "{answer}");
            let after = jojobot.reads.recall(&bot).unwrap();
            let rule = after
                .iter()
                .find(|fact| fact.address().to_string() == address)
                .unwrap();
            assert!(jojobot_domain::memory::seats::is_starred(&rule.fields));
            assert!(!rule.fields.contains_key("due_on"));
            assert!(!jojobot.reads.fields(&bot).unwrap().contains_key("due_on"));
            assert_eq!(after.len(), before.len() + 1);
        }
    }
}

#[tokio::test]
async fn a_short_purpose_does_not_exempt_a_growing_companion() {
    use jojobot_domain::actor::Actor;
    use jojobot_domain::log::claims::{ChunkPatch, Companions, job};
    use jojobot_domain::memory::{EntityId, FactPatch, MemoryError, NewFact};
    use std::sync::Arc;

    let jojobot = crate::mailboxes::testing::mailbox_handler();
    make_bot(&jojobot, "gamma").await;
    let bot = EntityId("bot:gamma".into());
    let caller = EntityId("bot:otto".into());
    let today = jojobot.clock().today_in(&jiff::tz::TimeZone::UTC);
    let mut rules = Vec::new();
    for content in [
        "Keep the rack tidy.",
        "Keep the shelf clear.",
        "Label the bins.",
    ] {
        let mut new = NewFact::about(bot.clone(), content, today);
        new.fields.insert("starred".into(), "true".into());
        rules.push(
            jojobot
                .writes
                .capture(new)
                .await
                .unwrap()
                .written()
                .unwrap(),
        );
    }
    jojobot
        .writes
        .set_prose(&bot, &"x".repeat(40_000), None)
        .await
        .unwrap();
    assert!(
        jojobot
            .boot_floors_of_bots(&crate::memory::reads_left::ReadsLeft::default())
            .await
            .iter()
            .any(|(handle, size)| handle == &bot && *size > 28_000)
    );
    let filing = FactPatch {
        fields: [("purpose".into(), "tidy".into())].into(),
        ..Default::default()
    };
    let task = || jojobot.capture_job(&Actor::Bot(caller.clone()), Arc::new(Default::default()));
    let alone = job::within(
        task(),
        jojobot
            .writes
            .update_fact(&rules[2].address(), filing.clone(), &caller),
    )
    .await
    .unwrap()
    .written()
    .unwrap();
    assert_eq!(alone.fields["purpose"], "tidy");
    let before = jojobot.reads.recall(&bot).unwrap();
    let refused = job::within(
        task(),
        jojobot.writes.update_fact_with_companions(
            &rules[0].address(),
            filing,
            &caller,
            Companions {
                chunks: vec![ChunkPatch {
                    address: rules[1].address(),
                    patch: FactPatch {
                        content: Some("x".repeat(1_000)),
                        ..Default::default()
                    },
                    caller: caller.clone(),
                }],
                ..Default::default()
            },
        ),
    )
    .await;
    assert!(
        matches!(refused, Err(MemoryError::BootTooHeavy { .. })),
        "{refused:?}"
    );
    assert_eq!(jojobot.reads.recall(&bot).unwrap(), before);
}

/// **A bot already over the ceiling stays repairable by a write that does not
/// grow it.** Entities are added until the snapshot every boot carries takes the
/// bot over; a rename to a handle of the same length then lands, and one to a
/// longer handle is refused.
#[tokio::test]
async fn a_bot_over_the_ceiling_is_renamed_by_a_handle_that_does_not_grow_its_boot() {
    let jojobot = crate::mailboxes::testing::mailbox_handler();
    a_bot_at_the_brink(&jojobot, "gamma").await;
    let budget = jojobot_domain::text::BOOT_ANSWER.budget;
    let over = || async {
        jojobot
            .boot_floors_of_bots(&crate::memory::reads_left::ReadsLeft::default())
            .await
            .into_iter()
            .any(|(bot, floor)| bot.as_str() == "bot:gamma" && floor > budget)
    };
    for name in [
        "alpha", "beta", "gamma", "delta", "epsilon", "zeta", "eta", "theta", "iota", "kappa",
        "lambda", "mu", "nu", "xi", "omicron", "pi", "rho", "sigma", "tau", "upsilon", "phi",
        "chi", "psi", "omega",
    ] {
        if over().await {
            break;
        }
        jojobot
            .add_entity(Parameters(add_args(
                "thing",
                &format!("thing:{name}"),
                &format!("Filler {name}"),
            )))
            .await
            .expect("adds");
    }
    assert!(
        over().await,
        "the snapshot never took the bot over the ceiling, so the case proves nothing"
    );

    let longer = renamed(&jojobot, "bot:gamma", "bot:epsilon").await;
    assert_eq!(
        longer["status"], "blocked",
        "a growing rename landed: {longer}"
    );
    let same = renamed(&jojobot, "bot:gamma", "bot:alpha").await;
    assert_ne!(
        same["status"], "blocked",
        "a rename that does not grow the boot must stay possible: {same}"
    );
}

/// **A bot pushed over the ceiling by the off-the-tree warning can file the rules
/// the warning names.** Two starred rules name no purpose and the floor is over the
/// ceiling, with the warning counted in it. Giving one of them a purpose lands,
/// because the warning is what the filing is meant to remove; a write that makes a
/// rule itself longer is refused on the same bot.
#[tokio::test]
async fn a_bot_over_the_ceiling_by_the_warning_can_still_file_its_rules() {
    filing_over_the_ceiling(false).await;
}

#[tokio::test]
async fn a_bot_over_the_ceiling_can_file_a_purpose_that_names_an_entity() {
    filing_over_the_ceiling(true).await;
}

async fn filing_over_the_ceiling(linked: bool) {
    use jojobot_domain::memory::{EntityId, NewFact};
    let jojobot = crate::mailboxes::testing::mailbox_handler();
    a_bot_at_the_brink(&jojobot, "gamma").await;
    let bot = EntityId("bot:gamma".into());
    // **Written past the guard, as a store written before the guard holds it.**
    let mut second = NewFact::about(
        bot.clone(),
        "a second rule that names no purpose",
        jiff::civil::Date::constant(2026, 3, 10),
    );
    second.fields = [("starred".to_string(), "true".to_string())].into();
    jojobot
        .writes
        .capture(second)
        .await
        .expect("the rule is written");
    let budget = jojobot_domain::text::BOOT_ANSWER.budget;
    let floor = jojobot
        .boot_floors_of_bots(&crate::memory::reads_left::ReadsLeft::default())
        .await
        .into_iter()
        .find(|(held, _)| held == &bot)
        .expect("the bot's floor is measured")
        .1;
    assert!(
        floor > budget,
        "the floor is not over the ceiling, so the case proves nothing: {floor} of {budget}"
    );
    let held = jojobot.reads.recall(&bot).expect("the bot's claims");
    let address_of = |content: &str| {
        held.iter()
            .find(|fact| fact.content == content)
            .unwrap_or_else(|| panic!("no claim says {content}"))
            .address()
            .to_string()
    };
    let update = |args: crate::memory::update_fact::UpdateFactArgs| {
        let jojobot = &jojobot;
        async move {
            json_of(
                &jojobot
                    .update_fact(Parameters(crate::memory::update_fact::UpdateFactArgs {
                        sid: Some(writing_as(jojobot)),
                        ..args
                    }))
                    .await
                    .expect("update answers"),
            )
        }
    };

    let growing = update(crate::memory::update_fact::UpdateFactArgs {
        content: Some("x".repeat(3000)),
        provenance: Some("inference".into()),
        ..update_args(&address_of("a second rule that names no purpose"))
    })
    .await;
    assert_eq!(
        growing["status"], "blocked",
        "a write that grows a rule landed over the ceiling: {growing}"
    );
    // **The refusal is the floor's**, which names the floor and its parts; a claim
    // too big to read back is refused as blocked too, without them.
    assert!(
        growing.get("floor_parts").is_some(),
        "the refusal is not the boot floor's: {growing}"
    );
    // A purpose is a label: a long one is growth like any other.
    let long = update(crate::memory::update_fact::UpdateFactArgs {
        fields: Some([("purpose".to_string(), "x".repeat(400))].into()),
        ..update_args(&address_of("a second rule that names no purpose"))
    })
    .await;
    assert!(
        long.get("floor_parts").is_some(),
        "a long purpose was taken for a filing: {long}"
    );
    // **The refusal says the purpose is the part to cut, and by how much**: the cap
    // rides as a field, so the case asserts the number and not a sentence. A
    // purpose one character over is refused the same way.
    let cap = super::floor::PURPOSE_FILING_MAX;
    assert_eq!(
        long["purpose_cap"], cap,
        "the refusal names the cap: {long}"
    );
    let just_over = update(crate::memory::update_fact::UpdateFactArgs {
        fields: Some([("purpose".to_string(), "x".repeat(cap + 1))].into()),
        ..update_args(&address_of("a second rule that names no purpose"))
    })
    .await;
    assert_eq!(
        just_over["purpose_cap"], cap,
        "one over the cap is refused with it: {just_over}"
    );
    // The refusal of a write that is not a filing names no purpose cap.
    assert!(
        growing.get("purpose_cap").is_none(),
        "a refusal for growing the rule names a purpose cap: {growing}"
    );
    // A purpose of exactly the cap is the filing the warning asks for.
    let label = if linked {
        "bot:gamma".to_string()
    } else {
        "x".repeat(cap)
    };
    let filing = update(crate::memory::update_fact::UpdateFactArgs {
        fields: Some([("purpose".to_string(), label.clone())].into()),
        ..update_args(&address_of("a second rule that names no purpose"))
    })
    .await;
    assert_ne!(
        filing["status"], "blocked",
        "the filing the warning asks for was refused: {filing}"
    );
    let filed = jojobot.reads.recall(&bot).expect("the bot's claims");
    assert!(
        filed.iter().any(|fact| {
            fact.content == "a second rule that names no purpose"
                && fact.fields.get("purpose").map(String::as_str) == Some(label.as_str())
        }),
        "the purpose landed: {filed:?}"
    );
}

/// **A filing that also changes another attribute of the rule is judged as growth.**
/// The exemption is for the label the warning asks for, so a short purpose beside a
/// date, an edge or a lineage pointer is an ordinary edit on a bot already over the
/// ceiling: the floor refuses it and the stored claim is left as it was. Paired with
/// the filing above, which lands on the same bot.
#[tokio::test]
async fn a_filing_that_also_changes_another_attribute_is_refused_over_the_ceiling() {
    use jojobot_domain::memory::{EntityId, NewFact};
    let jojobot = crate::mailboxes::testing::mailbox_handler();
    a_bot_at_the_brink(&jojobot, "gamma").await;
    let bot = EntityId("bot:gamma".into());
    let mut second = NewFact::about(
        bot.clone(),
        "a second rule that names no purpose",
        jiff::civil::Date::constant(2026, 3, 10),
    );
    second.fields = [("starred".to_string(), "true".to_string())].into();
    jojobot
        .writes
        .capture(second)
        .await
        .expect("the rule is written");
    let budget = jojobot_domain::text::BOOT_ANSWER.budget;
    let floor = jojobot
        .boot_floors_of_bots(&crate::memory::reads_left::ReadsLeft::default())
        .await
        .into_iter()
        .find(|(held, _)| held == &bot)
        .expect("the bot's floor is measured")
        .1;
    assert!(
        floor > budget,
        "the floor is not over the ceiling, so the case proves nothing: {floor} of {budget}"
    );
    let held = jojobot.reads.recall(&bot).expect("the bot's claims");
    let rule = held
        .iter()
        .find(|fact| fact.content == "a second rule that names no purpose")
        .expect("the unfiled rule");
    let other = held
        .iter()
        .find(|fact| fact.id != rule.id)
        .expect("another claim of the bot")
        .address()
        .to_string();
    let address = rule.address().to_string();
    let update = |args: crate::memory::update_fact::UpdateFactArgs| {
        let jojobot = &jojobot;
        async move {
            json_of(
                &jojobot
                    .update_fact(Parameters(crate::memory::update_fact::UpdateFactArgs {
                        sid: Some(writing_as(jojobot)),
                        fields: Some([("purpose".to_string(), "boot".to_string())].into()),
                        ..args
                    }))
                    .await
                    .expect("update answers"),
            )
        }
    };

    let beside = [
        (
            "a date",
            crate::memory::update_fact::UpdateFactArgs {
                happened_at: Some("2026-02-01".into()),
                ..update_args(&address)
            },
        ),
        (
            "an edge",
            crate::memory::update_fact::UpdateFactArgs {
                shape: Some("about".into()),
                object: Some("bot:gamma".into()),
                ..update_args(&address)
            },
        ),
        (
            "a lineage pointer",
            crate::memory::update_fact::UpdateFactArgs {
                derived_from: Some(other),
                ..update_args(&address)
            },
        ),
    ];
    for (what, args) in beside {
        let answer = update(args).await;
        assert!(
            answer.get("floor_parts").is_some(),
            "a filing beside {what} was taken for a filing: {answer}"
        );
    }
    let after = jojobot.reads.recall(&bot).expect("the bot's claims");
    let kept = after
        .iter()
        .find(|fact| fact.id == rule.id)
        .expect("the rule is still there");
    assert_eq!(kept, rule, "a refused edit changed the stored claim");
}
