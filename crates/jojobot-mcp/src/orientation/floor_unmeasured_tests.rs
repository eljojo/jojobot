//! **A boot floor a write could not measure is said, and a seat count that is
//! no number is refused whether or not the fields read** (rule 130).
//!
//! The cases compare readable floors with omitted measurements and check that
//! an invalid seat count is refused before a State read.

use crate::harness::*;
use crate::memory::SetCharterArgs;
use crate::memory::testing::*;
use rmcp::handler::server::wrapper::Parameters;

async fn charter_of(jojobot: &crate::Jojobot, prose: &str) -> serde_json::Value {
    json_of(
        &jojobot
            .set_charter(Parameters(SetCharterArgs {
                bot: "bot:gamma".into(),
                prose: prose.into(),
                sid: Some(writing_as(jojobot)),
                request_id: None,
            }))
            .await
            .expect("set_charter answers"),
    )
}

/// **A charter written over a readable bot lands without an unmeasured floor.**
#[tokio::test]
async fn a_charter_written_over_a_readable_bot_has_no_unmeasured_floor() {
    let (healthy, _) = healthy_and_down(Down::Nothing);
    make_bot(&healthy, "gamma").await;

    let measured = charter_of(&healthy, "Gamma keeps the ledgers.").await;
    assert_ne!(measured["status"], "blocked", "{measured}");
    assert!(measured.get("reads_left").is_none(), "{measured}");
}

/// **A seat count that is no number is refused before reading State.** A valid
/// count reaches the same State-read counter, so zero means validation did not
/// read, rather than that the counter cannot observe the floor check.
#[tokio::test]
async fn a_seat_count_that_is_no_number_is_refused_before_reading_state() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let (healthy, watching) = healthy_and_down(Down::Nothing);
    make_bot(&healthy, "gamma").await;
    let state_reads = Arc::new(AtomicUsize::new(0));
    let counted = state_reads.clone();
    let watching = watching.with_reads(jojobot_domain::log::claims::Reads::new(
        healthy
            .reads
            .claims_lender()
            .expect("the world lends its State"),
        Arc::new(move || {
            counted.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }),
    ));
    let gamma = jojobot_domain::memory::EntityId("bot:gamma".into());
    let writer = jojobot_domain::memory::EntityId("bot:otto".into());
    let today = healthy.clock().today_in(&jiff::tz::TimeZone::UTC);
    let mut new = jojobot_domain::memory::NewFact::about(gamma, "gamma carries abc seats", today);
    new.fields = [("rule_seats".to_string(), "abc".to_string())].into();
    for (who, jojobot) in [("healthy", &healthy), ("watching", &watching)] {
        let reads = crate::memory::reads_left::ReadsLeft::default();
        let refused = jojobot
            .refuses_a_boot_floor_for_capture(&new, &writer, &reads)
            .await;
        match refused {
            Some(jojobot_domain::memory::MemoryError::InvalidFact(words)) => {
                assert!(words.contains("rule_seats"), "{who}: {words}");
                assert!(words.contains("'abc'"), "{who}: {words}");
            }
            other => panic!("{who}: expected the seat count refused, got {other:?}"),
        }
    }
    assert_eq!(state_reads.load(Ordering::SeqCst), 0);

    new.fields.insert("rule_seats".into(), "5".into());
    let reads = crate::memory::reads_left::ReadsLeft::default();
    let refused = watching
        .refuses_a_boot_floor_for_capture(&new, &writer, &reads)
        .await;
    assert!(refused.is_none(), "{refused:?}");
    assert!(state_reads.load(Ordering::SeqCst) > 0);
}

fn gamma() -> jojobot_domain::memory::EntityId {
    jojobot_domain::memory::EntityId("bot:gamma".into())
}

/// **A seat count that is no number is judged before the claim is looked up.** An
/// edit aimed at an address naming no claim, with a bad count, is refused for the
/// count and not passed on to the missing-claim path. The order is deliberate: the
/// number is judged before any read.
#[tokio::test]
async fn an_edit_with_a_bad_seat_count_aimed_at_no_claim_is_refused_for_the_count() {
    let (healthy, _) = healthy_and_down(Down::Nothing);
    make_bot(&healthy, "gamma").await;
    let address = jojobot_domain::memory::FactAddress {
        home: gamma(),
        local: jojobot_domain::memory::FactId("f999".into()),
    };
    let writer = jojobot_domain::memory::EntityId("bot:otto".into());
    let patch = jojobot_domain::memory::FactPatch {
        fields: [("rule_seats".to_string(), "abc".to_string())].into(),
        ..Default::default()
    };
    let reads = crate::memory::reads_left::ReadsLeft::default();
    match healthy
        .refuses_a_boot_floor_for_edit(&address, &patch, &writer, &reads)
        .await
    {
        Some(jojobot_domain::memory::MemoryError::InvalidFact(words)) => {
            assert!(words.contains("'abc'"), "{words}");
        }
        other => panic!("expected the seat count refused, got {other:?}"),
    }
}

fn names_gamma_unmeasured(reads: &crate::memory::reads_left::ReadsLeft) -> bool {
    reads
        .block_layers()
        .into_iter()
        .next()
        .is_some_and(|layer| {
            let block = layer.body;
            block["not_worked_out"].as_array().is_some_and(|left| {
                left.iter().any(|read| {
                    read["what"] == crate::memory::reads_left::BOOT_FLOOR
                        && read["read"]
                            .as_str()
                            .is_some_and(|r| r.contains("bot:gamma"))
                })
            })
        })
}

/// **An edit naming a seat count that is no number is refused when the bot's claims cannot be
/// read.** A count that is a number is not refused for the number, and the unread claims are
/// named on the answer: the refusal is the number's, not the measurement's.
/// Sabotage: read the held claims before the number is judged.
#[tokio::test]
async fn an_edit_naming_a_seat_count_that_is_no_number_is_refused_over_unreadable_claims() {
    let (healthy, world) = handler_staged();
    make_bot(&healthy, "gamma").await;
    world.damage_the_merge_chain_of("bot:gamma");
    let address = jojobot_domain::memory::FactAddress {
        home: gamma(),
        local: jojobot_domain::memory::FactId("f1".into()),
    };
    let writer = jojobot_domain::memory::EntityId("bot:otto".into());
    let seats = |written: &str| jojobot_domain::memory::FactPatch {
        fields: [("rule_seats".to_string(), written.to_string())].into(),
        ..Default::default()
    };

    let reads = crate::memory::reads_left::ReadsLeft::default();
    let numeric = healthy
        .refuses_a_boot_floor_for_edit(&address, &seats("3"), &writer, &reads)
        .await;
    assert!(numeric.is_none(), "{numeric:?}");
    assert!(names_gamma_unmeasured(&reads), "{:?}", reads.block_layers());

    let reads = crate::memory::reads_left::ReadsLeft::default();
    match healthy
        .refuses_a_boot_floor_for_edit(&address, &seats("abc"), &writer, &reads)
        .await
    {
        Some(jojobot_domain::memory::MemoryError::InvalidFact(words)) => {
            assert!(words.contains("'abc'"), "{words}");
        }
        other => panic!("expected the seat count refused, got {other:?}"),
    }
}

/// **A relabelling whose bot cannot be scanned says the floor was not measured.** The healthy
/// handler's answer to the same patch carries no such note.
/// Sabotage: end the relabelling check on a scan failure without naming it.
#[tokio::test]
async fn a_relabelling_over_an_unreadable_scan_says_the_floor_was_not_measured() {
    let (healthy, world) = handler_staged();
    make_bot(&healthy, "gamma").await;
    let patch = jojobot_domain::memory::EntityPatch {
        name: Some("Gamma, renamed".into()),
        ..Default::default()
    };

    let reads = crate::memory::reads_left::ReadsLeft::default();
    assert!(
        healthy
            .refuses_a_boot_floor_for_relabelling(&gamma(), &patch, &reads)
            .await
            .is_none()
    );
    assert!(
        reads.block_layers().is_empty(),
        "{:?}",
        reads.block_layers()
    );

    world.damage_the_merge_chain_of("bot:gamma");
    let reads = crate::memory::reads_left::ReadsLeft::default();
    assert!(
        healthy
            .refuses_a_boot_floor_for_relabelling(&gamma(), &patch, &reads)
            .await
            .is_none()
    );
    assert!(names_gamma_unmeasured(&reads), "{:?}", reads.block_layers());
}

/// **Every bot whose floor could not be measured is named**, not left out of the count without a
/// word.
/// Sabotage: skip a bot whose claims cannot be read without naming it.
#[tokio::test]
async fn the_floors_of_bots_name_each_bot_they_could_not_measure() {
    let (healthy, world) = handler_staged();
    make_bot(&healthy, "gamma").await;

    let reads = crate::memory::reads_left::ReadsLeft::default();
    let floors = healthy.boot_floors_of_bots(&reads).await;
    assert!(floors.iter().any(|(bot, _)| bot == &gamma()), "{floors:?}");
    assert!(
        reads.block_layers().is_empty(),
        "{:?}",
        reads.block_layers()
    );

    world.damage_the_merge_chain_of("bot:gamma");
    let reads = crate::memory::reads_left::ReadsLeft::default();
    let floors = healthy.boot_floors_of_bots(&reads).await;
    assert!(!floors.iter().any(|(bot, _)| bot == &gamma()), "{floors:?}");
    assert!(names_gamma_unmeasured(&reads), "{:?}", reads.block_layers());
}

/// The receipt's entries that name `bot:gamma` as an unmeasured floor.
fn gamma_entries(receipt: &serde_json::Value) -> usize {
    receipt["reads_left"]["not_worked_out"]
        .as_array()
        .unwrap_or_else(|| panic!("the receipt names no unmeasured bot: {receipt}"))
        .iter()
        .filter(|read| {
            read["what"] == crate::memory::reads_left::BOOT_FLOOR
                && read["read"]
                    .as_str()
                    .is_some_and(|r| r.contains("bot:gamma"))
        })
        .count()
}

/// **A bot created over unreadable claims names the unmeasured bot once, on the receipt of the
/// verb.** The floors are measured before the write and again after it, into one collector, and
/// both fail on `bot:gamma` here: the receipt lists the read once, not once for each measure.
/// Sabotage: carry the second measure's reads on a collector of its own.
#[tokio::test]
async fn creating_a_bot_over_unreadable_claims_names_each_unmeasured_bot_once() {
    let (healthy, world) = handler_staged();
    make_bot(&healthy, "gamma").await;
    world.damage_the_merge_chain_of("bot:gamma");

    let created = json_of(
        &healthy
            .add_entity(Parameters(crate::memory::AddEntityArgs {
                sid: Some(writing_as(&healthy)),
                ..add_args("bot", "delta", "delta")
            }))
            .await
            .expect("add_entity answers"),
    );
    assert_eq!(gamma_entries(&created), 1, "{created}");
}

/// **A bot the write left unmeasurable is named though the first measure read it.** The claims of
/// `bot:gamma` read for the measure before the creation and stop reading after it, so only the
/// measure after the write fails. The receipt has to carry that read, once. The healthy handler's
/// receipt names nothing.
/// Sabotage: drop the reads of the measure after the write.
#[tokio::test]
async fn creating_a_bot_names_a_bot_only_the_second_measure_could_not_read() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    let (healthy, world) = handler_staged();
    make_bot(&healthy, "gamma").await;
    let create = |jojobot: &crate::Jojobot, slug: &'static str| {
        let args = crate::memory::AddEntityArgs {
            sid: Some(writing_as(jojobot)),
            ..add_args("bot", slug, slug)
        };
        let jojobot = jojobot.clone();
        async move {
            json_of(
                &jojobot
                    .add_entity(Parameters(args))
                    .await
                    .expect("add_entity answers"),
            )
        }
    };

    let measured = create(&healthy, "delta").await;
    assert!(measured.get("reads_left").is_none(), "{measured}");

    let before = Arc::new(AtomicBool::new(false));
    let damaged = Arc::new(AtomicBool::new(false));
    // The first measure has read gamma by the time the creation enters the queue: that is
    // where the case shows it, and from then on only the measure after the write is read.
    let writes = healthy.writes.clone().with_before_write({
        let world = world.clone();
        let saw_before = before.clone();
        move || {
            let world = world.clone();
            let saw_before = saw_before.clone();
            async move {
                world
                    .reads
                    .recall(&gamma())
                    .await
                    .expect("the first measure can read gamma");
                saw_before.store(true, Ordering::SeqCst);
            }
        }
    });
    // The first read of gamma after the creation finds its merge chain damaged.
    let reads = healthy.reads.clone().with_subject_fault({
        let saw_before = before.clone();
        let did_damage = damaged.clone();
        move |_, subject| {
            if subject == "bot:gamma"
                && saw_before.load(Ordering::SeqCst)
                && !did_damage.swap(true, Ordering::SeqCst)
            {
                world.damage_the_merge_chain_of("bot:gamma");
            }
            Ok(())
        }
    });
    let changing = healthy.clone().with_reads(reads).with_writes(writes);
    let created = create(&changing, "epsilon").await;
    assert!(before.load(Ordering::SeqCst));
    assert!(damaged.load(Ordering::SeqCst));
    assert_eq!(gamma_entries(&created), 1, "{created}");
}

/// **A capture whose floor the decision could not measure says so on the answer's collector.**
/// The measure reads the decision's State; over a readable bot it weighs the boot and leaves no
/// note, and over unreadable claims it weighs none and names the bot. A claim that cannot grow
/// the floor reads nothing and names nothing.
/// Sabotage: drop the collector the job is given.
#[tokio::test]
async fn a_capture_measured_over_unreadable_claims_says_the_floor_was_not_measured() {
    use std::sync::Arc;

    let (healthy, world) = handler_staged();
    make_bot(&healthy, "gamma").await;
    let today = healthy.clock().today_in(&jiff::tz::TimeZone::UTC);
    let now = healthy.clock().now();
    let mut starred = jojobot_domain::memory::NewFact::about(gamma(), "Label the rack.", today);
    starred.fields = [("starred".to_string(), "true".to_string())].into();
    let plain = jojobot_domain::memory::NewFact::about(gamma(), "The rack is green.", today);
    let measure = async |new: &jojobot_domain::memory::NewFact| {
        let reads = Arc::new(crate::memory::reads_left::ReadsLeft::default());
        let job = healthy.capture_job(
            &jojobot_domain::actor::Actor::Bot(gamma()),
            Arc::clone(&reads),
        );
        let state = healthy
            .session_log
            .read(|view| view.to_owned())
            .expect("the decision's State");
        let request =
            jojobot_domain::log::claims::capture_write::request_of_fact(&state, new, &job, now)
                .await
                .expect("the capture request");
        (request.door.measures.boot_floor.is_some(), reads)
    };

    let (weighed, reads) = measure(&starred).await;
    assert!(weighed, "the readable bot's boot is weighed");
    assert!(
        reads.block_layers().is_empty(),
        "{:?}",
        reads.block_layers()
    );

    world.damage_the_merge_chain_of("bot:gamma");
    let (weighed, reads) = measure(&starred).await;
    assert!(!weighed, "unreadable claims weigh no boot");
    assert!(names_gamma_unmeasured(&reads), "{:?}", reads.block_layers());

    let (weighed, reads) = measure(&plain).await;
    assert!(!weighed);
    assert!(
        reads.block_layers().is_empty(),
        "{:?}",
        reads.block_layers()
    );
}

/// **A capture through the former handle of a renamed bot, whose boot the roster does not list
/// under that handle, says the floor was not measured.** The bot's claims read through either
/// handle, so the claims read succeeds and only the floor itself comes back absent; the answer
/// still names the handle the claim was written through.
/// Sabotage: drop the note the absent floor leaves on the collector.
#[tokio::test]
async fn a_capture_through_a_former_handle_says_the_floor_was_not_measured() {
    use jojobot_domain::memory::NewFact;
    use rmcp::handler::server::wrapper::Parameters;
    use std::sync::Arc;

    let (healthy, _) = handler_staged();
    make_bot(&healthy, "gamma").await;
    let renamed = json_of(
        &healthy
            .rename_entity(Parameters(crate::memory::rename_entity::RenameEntityArgs {
                request_id: None,
                handle: "bot:gamma".into(),
                to: "bot:epsilon".into(),
                parent: None,
                recorded_at: None,
                override_token: None,
                override_reason: None,
                sid: Some(writing_as(&healthy)),
            }))
            .await
            .expect("rename answers"),
    );
    assert_ne!(renamed["status"], "blocked", "{renamed}");

    let today = healthy.clock().today_in(&jiff::tz::TimeZone::UTC);
    let now = healthy.clock().now();
    let measure = async |handle: &str| {
        let mut new = NewFact::about(
            jojobot_domain::memory::EntityId(handle.into()),
            "Label the rack.",
            today,
        );
        new.fields = [("starred".to_string(), "true".to_string())].into();
        let reads = Arc::new(crate::memory::reads_left::ReadsLeft::default());
        let job = healthy.capture_job(
            &jojobot_domain::actor::Actor::Bot(gamma()),
            Arc::clone(&reads),
        );
        let state = healthy
            .session_log
            .read(|view| view.to_owned())
            .expect("the decision's State");
        let request =
            jojobot_domain::log::claims::capture_write::request_of_fact(&state, &new, &job, now)
                .await
                .expect("the capture request");
        (request.door.measures.boot_floor.is_some(), reads)
    };

    let (weighed, reads) = measure("bot:epsilon").await;
    assert!(weighed, "the current handle's boot is weighed");
    assert!(
        reads.block_layers().is_empty(),
        "{:?}",
        reads.block_layers()
    );

    let (weighed, reads) = measure("bot:gamma").await;
    assert!(!weighed, "a handle the roster does not list weighs no boot");
    assert!(names_gamma_unmeasured(&reads), "{:?}", reads.block_layers());
}

/// **A starred capture through the former handle of a renamed bot lands and its receipt names the
/// bot whose floor was not measured.** The case travels the served `capture` verb: the job the
/// verb builds, not a job built by the case, meets the handle the roster does not list and fills
/// the collector the receipt reads. The same capture through the current handle names nothing.
/// Sabotage: drop the note the absent floor leaves on the collector.
#[tokio::test]
async fn a_served_capture_through_a_former_handle_names_the_unmeasured_floor_on_its_receipt() {
    use rmcp::handler::server::wrapper::Parameters;

    let (healthy, _) = handler_staged();
    make_bot(&healthy, "gamma").await;
    let renamed = json_of(
        &healthy
            .rename_entity(Parameters(crate::memory::rename_entity::RenameEntityArgs {
                request_id: None,
                handle: "bot:gamma".into(),
                to: "bot:epsilon".into(),
                parent: None,
                recorded_at: None,
                override_token: None,
                override_reason: None,
                sid: Some(writing_as(&healthy)),
            }))
            .await
            .expect("rename answers"),
    );
    assert_ne!(renamed["status"], "blocked", "{renamed}");

    let starred = |handle: &str, content: &str| crate::memory::CaptureArgs {
        fields: Some([("starred".to_string(), "true".to_string())].into()),
        ..capture_args(handle, content)
    };
    let current = capture_ok(&healthy, starred("bot:epsilon", "Label the rack.")).await;
    assert_ne!(current["status"], "blocked", "{current}");
    assert!(left_unworked(&current).is_empty(), "{current}");

    let former = capture_ok(&healthy, starred("bot:gamma", "Label the shelf.")).await;
    assert_ne!(former["status"], "blocked", "{former}");
    assert_eq!(gamma_entries(&former), 1, "{former}");
}
