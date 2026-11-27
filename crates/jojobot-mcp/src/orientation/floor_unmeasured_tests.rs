//! **A boot floor a write could not measure is said, and a seat count that is
//! no number is refused whether or not the fields read** (rule 130).
//!
//! Each case runs two handlers over one store, the second unable to read the
//! fields of `bot:gamma`, and puts the blind answer beside the healthy one.

use crate::harness::*;
use crate::memory::SetCharterArgs;
use crate::memory::testing::*;
use rmcp::handler::server::wrapper::Parameters;

fn blind_and_healthy() -> (crate::Jojobot, crate::Jojobot) {
    healthy_and_down(Down::FieldsOf("bot:gamma"))
}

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

/// **A charter written while the bot's fields cannot be read lands, and the
/// answer says the boot floor was not measured.** The healthy handler's answer
/// to the same call carries no such block, so the block is the read that failed
/// and nothing a charter always gets.
#[tokio::test]
async fn a_charter_written_over_unreadable_fields_says_the_floor_was_not_measured() {
    let (healthy, blind) = healthy_and_down(Down::Nothing);
    // The State cannot answer for the second handler: its rail is uncertain and
    // unfilled, so its measure of the floor reads nothing.
    let blind = blind.with_reads(jojobot_domain::log::claims::Reads::new(
        healthy
            .reads
            .claims_lender()
            .expect("the fake lends a State"),
        std::sync::Arc::new(|| {
            Err(jojobot_domain::memory::MemoryError::Store(
                "the rail is uncertain".into(),
            ))
        }),
    ));
    make_bot(&healthy, "gamma").await;

    let measured = charter_of(&healthy, "Gamma keeps the ledgers.").await;
    assert_ne!(measured["status"], "blocked", "{measured}");
    assert!(measured.get("reads_left").is_none(), "{measured}");

    let unmeasured = charter_of(&blind, "Gamma keeps the ledgers, and the shelves.").await;
    assert_ne!(unmeasured["status"], "blocked", "{unmeasured}");
    let left = unmeasured["reads_left"]["not_worked_out"]
        .as_array()
        .unwrap_or_else(|| panic!("the answer names no read it left: {unmeasured}"));
    assert!(
        left.iter()
            .any(|read| read["what"] == crate::memory::reads_left::BOOT_FLOOR),
        "{unmeasured}"
    );
}

/// **A seat count that is no number is refused, fields read or not.** The check
/// is asked directly: a capture over unreadable fields stops earlier with a store
/// error to retry, so the verb never reaches this check there. Both handlers
/// refuse the same capture for the number, and the blind one has said nothing
/// about a floor it never measured (the refusal is not a measurement).
#[tokio::test]
async fn a_seat_count_that_is_no_number_is_refused_whether_or_not_the_fields_read() {
    let (healthy, blind) = blind_and_healthy();
    make_bot(&healthy, "gamma").await;
    // The claims unreadable as well as the fields: the check stops at its first
    // read, and the number has to be judged before it.
    let (_, blind_to_claims) = healthy_and_down(Down::Recall);
    let gamma = jojobot_domain::memory::EntityId("bot:gamma".into());
    let writer = jojobot_domain::memory::EntityId("bot:otto".into());
    let today = healthy.clock().today_in(&jiff::tz::TimeZone::UTC);
    let mut new = jojobot_domain::memory::NewFact::about(gamma, "gamma carries abc seats", today);
    new.fields = [("rule_seats".to_string(), "abc".to_string())].into();
    for (who, jojobot) in [
        ("healthy", &healthy),
        ("blind to fields", &blind),
        ("blind to claims", &blind_to_claims),
    ] {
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
    let (healthy, _) = blind_and_healthy();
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

/// A handler over the same world as `healthy` whose reads fail the way `fault` says, by the name
/// of the read alone.
fn blind_by_read_name(
    healthy: &crate::Jojobot,
    fault: impl Fn(&'static str) -> Result<(), jojobot_domain::memory::MemoryError>
    + Send
    + Sync
    + 'static,
) -> crate::Jojobot {
    healthy
        .clone()
        .with_reads(healthy.reads.clone().with_read_fault(fault))
}

/// A handler over the same world as `healthy` whose claim reads of `bot:gamma` fail.
fn blind_to_the_claims_of_gamma() -> (crate::Jojobot, crate::Jojobot) {
    faulted_reads(&Served::bare(), |read, subject| {
        if read == "recall" && subject == "bot:gamma" {
            Err(jojobot_domain::memory::MemoryError::Store(
                "the claims of gamma cannot be read".into(),
            ))
        } else {
            Ok(())
        }
    })
}

fn names_gamma_unmeasured(reads: &crate::memory::reads_left::ReadsLeft) -> bool {
    reads.block().is_some_and(|block| {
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
    let (healthy, blind) = blind_to_the_claims_of_gamma();
    make_bot(&healthy, "gamma").await;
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
    let numeric = blind
        .refuses_a_boot_floor_for_edit(&address, &seats("3"), &writer, &reads)
        .await;
    assert!(numeric.is_none(), "{numeric:?}");
    assert!(names_gamma_unmeasured(&reads), "{:?}", reads.block());

    let reads = crate::memory::reads_left::ReadsLeft::default();
    match blind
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
    let (healthy, _) = healthy_and_down(Down::Nothing);
    make_bot(&healthy, "gamma").await;
    let blind = blind_by_read_name(&healthy, |read| match read {
        "scan_entity" => Err(jojobot_domain::memory::MemoryError::Store(
            "the scan cannot be read".into(),
        )),
        _ => Ok(()),
    });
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
    assert!(reads.block().is_none(), "{:?}", reads.block());

    let reads = crate::memory::reads_left::ReadsLeft::default();
    assert!(
        blind
            .refuses_a_boot_floor_for_relabelling(&gamma(), &patch, &reads)
            .await
            .is_none()
    );
    assert!(names_gamma_unmeasured(&reads), "{:?}", reads.block());
}

/// **Every bot whose floor could not be measured is named**, not left out of the count without a
/// word.
/// Sabotage: skip a bot whose claims cannot be read without naming it.
#[tokio::test]
async fn the_floors_of_bots_name_each_bot_they_could_not_measure() {
    let (healthy, blind) = blind_to_the_claims_of_gamma();
    make_bot(&healthy, "gamma").await;

    let reads = crate::memory::reads_left::ReadsLeft::default();
    let floors = healthy.boot_floors_of_bots(&reads).await;
    assert!(floors.iter().any(|(bot, _)| bot == &gamma()), "{floors:?}");
    assert!(reads.block().is_none(), "{:?}", reads.block());

    let reads = crate::memory::reads_left::ReadsLeft::default();
    let floors = blind.boot_floors_of_bots(&reads).await;
    assert!(!floors.iter().any(|(bot, _)| bot == &gamma()), "{floors:?}");
    assert!(names_gamma_unmeasured(&reads), "{:?}", reads.block());
}

/// **A list of bots that cannot be read is named as the read that failed**, and no bot is
/// measured from a list that was not read.
/// Sabotage: return no floors for a failed list without naming it.
#[tokio::test]
async fn the_floors_of_bots_name_the_list_of_bots_when_it_cannot_be_read() {
    let (healthy, _) = healthy_and_down(Down::Nothing);
    make_bot(&healthy, "gamma").await;
    let blind = blind_by_read_name(&healthy, |read| match read {
        "list_entities" => Err(jojobot_domain::memory::MemoryError::Store(
            "the list cannot be read".into(),
        )),
        _ => Ok(()),
    });

    let reads = crate::memory::reads_left::ReadsLeft::default();
    let floors = healthy.boot_floors_of_bots(&reads).await;
    assert!(floors.iter().any(|(bot, _)| bot == &gamma()), "{floors:?}");
    assert!(reads.block().is_none(), "{:?}", reads.block());

    let reads = crate::memory::reads_left::ReadsLeft::default();
    let floors = blind.boot_floors_of_bots(&reads).await;
    assert!(floors.is_empty(), "{floors:?}");
    let named = reads.block().is_some_and(|block| {
        block["not_worked_out"].as_array().is_some_and(|left| {
            left.iter().any(|read| {
                read["what"] == crate::memory::reads_left::BOOT_FLOOR
                    && read["read"] == "the list of bots"
            })
        })
    });
    assert!(named, "{:?}", reads.block());
}

/// **A bot whose boot the floor cannot be worked out for is named**, though its claims, fields
/// and the list of bots read. The scan of its prose fails inside the measure.
/// Sabotage: skip a bot whose floor the measure cannot give without naming it.
#[tokio::test]
async fn the_floors_of_bots_name_a_bot_whose_floor_the_measure_could_not_give() {
    let (healthy, _) = healthy_and_down(Down::Nothing);
    make_bot(&healthy, "gamma").await;
    let blind = blind_by_read_name(&healthy, |read| match read {
        "scan_entity" => Err(jojobot_domain::memory::MemoryError::Store(
            "the prose cannot be scanned".into(),
        )),
        _ => Ok(()),
    });

    let reads = crate::memory::reads_left::ReadsLeft::default();
    let floors = blind.boot_floors_of_bots(&reads).await;
    assert!(!floors.iter().any(|(bot, _)| bot == &gamma()), "{floors:?}");
    assert!(names_gamma_unmeasured(&reads), "{:?}", reads.block());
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
    let (healthy, blind) = blind_to_the_claims_of_gamma();
    make_bot(&healthy, "gamma").await;

    let created = json_of(
        &blind
            .add_entity(Parameters(crate::memory::AddEntityArgs {
                sid: Some(writing_as(&blind)),
                ..add_args("bot", "delta", "delta")
            }))
            .await
            .expect("add_entity answers"),
    );
    assert_eq!(gamma_entries(&created), 1, "{created}");
}

/// How many claim reads of `bot:gamma` one measure of the floors makes.
const FIRST_MEASURE_READS: usize = 1;

/// **A bot the write left unmeasurable is named though the first measure read it.** The claims of
/// `bot:gamma` read for the measure before the creation and stop reading after it, so only the
/// measure after the write fails. The receipt has to carry that read, once. The healthy handler's
/// receipt names nothing.
/// Sabotage: drop the reads of the measure after the write.
#[tokio::test]
async fn creating_a_bot_names_a_bot_only_the_second_measure_could_not_read() {
    let asked = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counting = asked.clone();
    let (healthy, blind) = faulted_reads(&Served::bare(), move |read, subject| {
        if read == "recall"
            && subject == "bot:gamma"
            && counting.fetch_add(1, std::sync::atomic::Ordering::SeqCst) >= FIRST_MEASURE_READS
        {
            Err(jojobot_domain::memory::MemoryError::Store(
                "the claims of gamma stopped reading".into(),
            ))
        } else {
            Ok(())
        }
    });
    make_bot(&healthy, "gamma").await;
    // Whatever the setup read, the count restarts for the measures this case makes.
    asked.store(0, std::sync::atomic::Ordering::SeqCst);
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

    asked.store(0, std::sync::atomic::Ordering::SeqCst);
    let created = create(&blind, "epsilon").await;
    assert_eq!(gamma_entries(&created), 1, "{created}");
}
