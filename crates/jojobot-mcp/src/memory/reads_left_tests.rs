//! **A read that fails never reads as nothing on a receipt.** Each case writes with
//! a store that cannot read one thing, and the receipt names what it could not
//! work out; the same write over a healthy store carries its note.

use super::testing::*;
use super::update_fact::UpdateFactArgs;
use super::*;
use crate::harness::*;
/// Judge PORT: a_status_word_over_an_unreadable_board_is_not_called_unmapped.
/// Sabotage: report an unmapped word after the board fields read fails.
#[tokio::test]
async fn a_status_word_over_an_unreadable_board_is_not_called_unmapped() {
    let (healthy, blind) = healthy_and_down(Down::FieldsOf("project:atlas"));
    ensure(&healthy, "project:atlas").await;
    capture_ok(
        &healthy,
        CaptureArgs {
            sets: Some(
                [(
                    "columns".to_string(),
                    "someday, next, now, waiting, done, review".to_string(),
                )]
                .into(),
            ),
            ..capture_args("project:atlas", "the board has a review column")
        },
    )
    .await;
    let mut under = jojobot_domain::memory::NewEntity::new(
        jojobot_domain::memory::EntityId("work:phi".into()),
        "Phi",
        "the fixture roster",
    );
    under.parent = Some(jojobot_domain::memory::EntityId("project:atlas".into()));
    healthy.writes.add_entity(under).await.expect("added");
    let in_review = || CaptureArgs {
        sets: Some([("status".to_string(), "review".to_string())].into()),
        ..capture_args("work:phi", "the roof is in review")
    };

    let told = capture_ok(&healthy, in_review()).await;
    assert!(told.get("status_word_note").is_none(), "{told}");
    assert!(told.get("reads_left").is_none(), "{told}");

    let blind_told = json_of(
        &blind
            .capture(rmcp::handler::server::wrapper::Parameters(in_review()))
            .await
            .expect("the write lands"),
    );
    assert!(
        blind_told.get("status_word_note").is_none(),
        "no false note about the word: {blind_told}"
    );
    let left: Vec<&str> = blind_told["reads_left"]["not_worked_out"]
        .as_array()
        .map(|left| left.iter().filter_map(|l| l["what"].as_str()).collect())
        .unwrap_or_default();
    assert!(left.contains(&"status_word_note"), "{blind_told}");
}

/// Judge PORT: defrags_queue_over_an_unlistable_store_says_it_is_not_known.
/// Sabotage: report an empty counted queue after a failed listing.
#[tokio::test]
async fn defrags_queue_over_an_unlistable_store_says_it_is_not_known() {
    let (healthy, blind) = healthy_and_failing_read_of("list_entities");
    make_bot(&healthy, "defrag").await;
    ensure(&healthy, "thread:alpha").await;

    let well = healthy.review_queue_block().await.expect("a queue block");
    assert!(well["count"].is_number(), "{well}");
    assert!(well.get("unread").is_none(), "{well}");

    let told = blind
        .review_queue_block()
        .await
        .expect("a block, not an absence");
    assert!(
        told["unread"].is_string(),
        "the queue is said to be unknown: {told}"
    );
    assert!(
        told.get("count").is_none(),
        "no count worked out from nothing: {told}"
    );
}

/// Judge PORT: a_boot_over_unreadable_fields_names_the_seats_and_the_role_it_assumed.
/// Sabotage: omit the assumed seat count after the bot fields read fails.
#[tokio::test]
async fn a_boot_over_unreadable_fields_names_the_seats_and_the_role_it_assumed() {
    use crate::orientation::OrientArgs;
    let boot = || OrientArgs {
        agent: None,
        request_id: None,
        compacted: None,
        claim: None,
        timezone: None,
        bot: Some("gamma".into()),
        brief: Some(true),
        skill: None,
        section: None,
        resume: None,
        sid: None,
        today: None,
        ask_for_code: None,
        challenge: None,
        code: None,
        offer_code: None,
    };
    let (healthy, blind) = healthy_and_down(Down::FieldsOf("bot:gamma"));
    make_bot(&healthy, "gamma").await;
    capture_ok(
        &healthy,
        CaptureArgs {
            sets: Some(
                [
                    ("rule_seats".to_string(), "20".to_string()),
                    ("claims_role".to_string(), "dev-dispatch".to_string()),
                ]
                .into(),
            ),
            ..capture_args("bot:gamma", "twenty seats and a role")
        },
    )
    .await;

    let well = json_of(
        &healthy
            .start_here(rmcp::handler::server::wrapper::Parameters(boot()))
            .await
            .expect("the boot answers"),
    );
    assert_eq!(well["session"]["claim"]["status"], "taken", "{well}");
    assert!(well.get("reads_left").is_none(), "{well}");
    assert!(well["identity"].get("reads_left").is_none(), "{well}");

    let told = json_of(
        &blind
            .start_here(rmcp::handler::server::wrapper::Parameters(boot()))
            .await
            .expect("the boot answers"),
    );
    let named = |block: &serde_json::Value| -> Vec<String> {
        block["not_worked_out"]
            .as_array()
            .map(|left| {
                left.iter()
                    .filter_map(|l| l["what"].as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default()
    };
    assert!(
        named(&told["reads_left"]).contains(&"carried_role".to_string()),
        "the boot says it claimed no role for want of a read: {told}"
    );
    assert!(
        named(&told["identity"]["reads_left"]).contains(&"seat_count".to_string()),
        "the identity says its seats are the default for want of a read: {told}"
    );
}

/// Judge PORT: a_boot_naming_a_bot_nobody_created_logs_no_failed_read.
/// Sabotage: log an unknown bot as a failed read, or suppress the actual read warning.
#[tokio::test]
async fn a_boot_naming_a_bot_nobody_created_logs_no_failed_read() {
    use crate::orientation::OrientArgs;
    #[derive(Clone, Default)]
    struct Lines(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);
    impl std::io::Write for Lines {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0
                .lock()
                .expect("the log lock")
                .extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let boot = |bot: &str| OrientArgs {
        agent: None,
        request_id: None,
        compacted: None,
        claim: None,
        timezone: None,
        bot: Some(bot.into()),
        brief: Some(true),
        skill: None,
        section: None,
        resume: None,
        sid: None,
        today: None,
        ask_for_code: None,
        challenge: None,
        code: None,
        offer_code: None,
    };
    let (healthy, blind) = healthy_and_down(Down::FieldsOf("bot:gamma"));
    make_bot(&healthy, "gamma").await;
    let lines = Lines::default();
    let writer = lines.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::WARN)
        .with_writer(move || writer.clone())
        .with_ansi(false)
        .finish();
    let (unknown, known, healthy_log) = {
        let _for_this_thread = tracing::subscriber::set_default(subscriber);
        let unknown = json_of(
            &healthy
                .start_here(rmcp::handler::server::wrapper::Parameters(boot(
                    "no-such-bot",
                )))
                .await
                .expect("an unknown bot is an answer"),
        );
        let known = json_of(
            &healthy
                .start_here(rmcp::handler::server::wrapper::Parameters(boot("gamma")))
                .await
                .expect("the boot answers"),
        );
        let healthy_log = lines.0.lock().expect("the log lock").clone();
        blind
            .start_here(rmcp::handler::server::wrapper::Parameters(boot("gamma")))
            .await
            .expect("a failed annotation still answers");
        (unknown, known, healthy_log)
    };
    assert!(unknown.get("identity").is_none(), "{unknown}");
    assert!(known["session"]["sid"].is_string(), "{known}");
    let healthy_log = String::from_utf8(healthy_log).expect("text");
    assert_eq!(
        healthy_log.matches("a read failed").count(),
        0,
        "{healthy_log}"
    );
    let failed_log =
        String::from_utf8(lines.0.lock().expect("the log lock").clone()).expect("text");
    assert!(
        failed_log.contains("a read failed") && failed_log.contains("bot:gamma"),
        "{failed_log}"
    );
}

/// A rule starred on a bot, as the bot's own claim.
fn a_starred_rule(content: &str) -> CaptureArgs {
    CaptureArgs {
        fields: Some([("starred".to_string(), "true".to_string())].into()),
        ..capture_args("bot:gamma", content)
    }
}

/// A bot whose own `rule_seats` hold more than the default carries `seats` on a
/// write only when its rules pass THAT number.
async fn gamma_with_twenty_seats(healthy: &Jojobot) {
    make_bot(healthy, "gamma").await;
    capture_ok(
        healthy,
        CaptureArgs {
            sets: Some([("rule_seats".to_string(), "20".to_string())].into()),
            ..capture_args("bot:gamma", "twenty seats")
        },
    )
    .await;
}

/// **A rule starred on a bot that holds twenty seats lands as the eighth.** The bot's
/// own `rule_seats` hold more than the default seven, so the eighth star is not refused as
/// if the bot held the default. The seat count is decided over the State inside the write,
/// where no read of the fields can fail on its own, so the case holds the count itself:
/// seven stars land, and the eighth lands beside them.
///
/// **This is a renamed property and not the fault coverage of the case it replaced.** The old
/// case (judge row f151) is DELETE-OBSOLETE on the condition that the seat count has no read
/// of its own to fail: the write reads the count from the State it decides over, and a fault
/// on the fields of the bot fails the whole write through the read that charts its subject.
#[tokio::test]
async fn an_eighth_star_lands_on_a_bot_that_holds_twenty_seats() {
    let (healthy, _) = healthy_and_down(Down::Nothing);
    gamma_with_twenty_seats(&healthy).await;
    for n in 0..7 {
        let landed = capture_ok(&healthy, a_starred_rule(&format!("rule number {n}"))).await;
        assert!(
            landed.get("address").is_some(),
            "twenty seats hold them: {landed}"
        );
    }
    let eighth = capture_ok(&healthy, a_starred_rule("rule number 8")).await;
    assert!(eighth.get("address").is_some(), "the star lands: {eighth}");
}

/// **A failed read of the claim a capture was derived from is said on the receipt,
/// never a receipt that reads as a citation of a claim that stands** (rule 130). The
/// write has landed; the note that the source is archived is advisory. Each read the
/// call makes fails once in turn: where the note is absent, the receipt names it.
#[tokio::test]
async fn a_failed_read_of_the_source_is_said_where_the_archived_note_would_have_been() {
    let mut said = false;
    for failing in 0..40 {
        let (healthy, blind, _) = healthy_and_failing_reads(move |read| read == failing);
        writing_as(&healthy);
        writing_as(&blind);
        ensure(&healthy, "person:alpha").await;
        let source = capture_ok(
            &healthy,
            capture_args("person:alpha", "the ferry leaves at six"),
        )
        .await["address"]
            .as_str()
            .expect("an address")
            .to_string();
        healthy
            .update_fact(Parameters(UpdateFactArgs {
                status: Some("archived".into()),
                ..update_args(&source)
            }))
            .await
            .expect("the source is archived");
        let Ok(answered) = blind
            .capture(Parameters(CaptureArgs {
                derived_from: Some(source.clone()),
                ..capture_args("person:alpha", "so the ferry is early")
            }))
            .await
        else {
            continue;
        };
        let receipt = json_of(&answered);
        if receipt["status"] == "blocked" {
            continue;
        }
        let noted = receipt.to_string().contains("is archived");
        let left = left_unworked(&receipt).contains(&"source_archived_note".to_string());
        assert!(
            noted || left,
            "read {failing} failed and the receipt neither notes the archive nor says it did not check: {receipt}"
        );
        said |= left;
    }
    assert!(said, "no failed read reached the source");
}

/// A bot with a room of one and a thought in it, in a store whose State stops
/// answering from the `from`th read of the second handler on. Returns the handler
/// that holds the failure and the one that does not, and the borrowing thought.
async fn a_full_room(from: usize) -> (Jojobot, Jojobot, CaptureArgs) {
    let (healthy, blind, _) = healthy_and_failing_reads(move |read| read >= from);
    make_bot(&healthy, "gamma").await;
    capture_ok(
        &healthy,
        CaptureArgs {
            sets: Some([("thought_capacity".to_string(), "1".to_string())].into()),
            ..capture_args("bot:gamma", "capacity is one")
        },
    )
    .await;
    for handle in ["thing:jukebox", "thing:battery"] {
        ensure(&healthy, handle).await;
    }
    let thought = |object: &str, content: &str, sid: String, borrow: bool| CaptureArgs {
        sid: Some(sid),
        shape: Some("connection".into()),
        object: Some(object.into()),
        borrow: Some(borrow),
        ..capture_args("bot:gamma", content)
    };
    capture_ok(
        &healthy,
        thought(
            "thing:jukebox",
            "the jukebox needs a needle",
            writing_as_bot(&healthy, "bot:gamma"),
            false,
        ),
    )
    .await;
    let borrowing = thought(
        "thing:battery",
        "the battery needs replacing",
        writing_as_bot(&healthy, "bot:gamma"),
        true,
    );
    (healthy, blind, borrowing)
}

/// **A borrowed thought whose claims cannot be read for the receipt is not
/// receipted as one that used nothing.** The write lands, and a read after it
/// fails: the write is not refused (rule 130), and the receipt names the account
/// count and the reserve note it could not work out. The State fails every read
/// from the Nth on, and the first N at which the write lands is the one where only
/// the receipt's own reads fail. Paired with the same write over a State that
/// reads, which carries the reserve note and no such block.
#[tokio::test]
async fn a_borrow_whose_receipt_cannot_read_the_claims_names_what_it_left_off() {
    let mut landed = None;
    for from in 0..40 {
        let (_, blind, borrowing) = a_full_room(from).await;
        if let Ok(answered) = blind
            .capture(rmcp::handler::server::wrapper::Parameters(borrowing))
            .await
        {
            landed = Some((from, json_of(&answered)));
            break;
        }
    }
    let (from, told) = landed.expect("a count of reads at which only the receipt fails");
    let left = left_unworked(&told);
    for what in ["account_count", "reserve_note", "record_reserve_note"] {
        assert!(
            left.contains(&what.to_string()),
            "reads from {from} failed and {what} is not named: {told}"
        );
    }
    assert!(
        !told["postcondition"]
            .as_str()
            .unwrap_or_default()
            .contains("emergency reserve"),
        "no reserve note worked out from nothing: {told}"
    );

    // Paired: the healthy handler, over the same world, says the reserve.
    let (healthy, _, borrowing) = a_full_room(from).await;
    let said = json_of(
        &healthy
            .capture(rmcp::handler::server::wrapper::Parameters(borrowing))
            .await
            .expect("the write lands"),
    );
    assert!(said.get("reads_left").is_none(), "{said}");
    assert!(
        said["postcondition"]
            .as_str()
            .unwrap_or_default()
            .contains("emergency reserve"),
        "{said}"
    );
}

/// **A boot over a State that cannot answer says what it did not do.** The bot
/// carries twenty seats and a role to claim. The boot goes on, because a boot that
/// refused would leave the bot blind, and names the role it could not claim. Paired
/// with the healthy boot, which claims the role and carries no block.
#[tokio::test]
async fn a_boot_over_a_state_that_cannot_answer_names_the_role_it_could_not_claim() {
    use crate::orientation::OrientArgs;
    let boot = || OrientArgs {
        agent: None,
        request_id: None,
        compacted: None,
        claim: None,
        timezone: None,
        bot: Some("gamma".into()),
        brief: Some(true),
        skill: None,
        section: None,
        resume: None,
        sid: None,
        today: None,
        ask_for_code: None,
        challenge: None,
        code: None,
        offer_code: None,
    };
    let (healthy, blind) = healthy_and_down(Down::Nothing);
    // The State cannot answer for the second handler: its rail is uncertain and
    // unfilled.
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
    capture_ok(
        &healthy,
        CaptureArgs {
            sets: Some(
                [
                    ("rule_seats".to_string(), "20".to_string()),
                    ("claims_role".to_string(), "dev-dispatch".to_string()),
                ]
                .into(),
            ),
            ..capture_args("bot:gamma", "twenty seats and a role")
        },
    )
    .await;

    let well = json_of(
        &healthy
            .start_here(rmcp::handler::server::wrapper::Parameters(boot()))
            .await
            .expect("the boot answers"),
    );
    assert_eq!(well["session"]["claim"]["status"], "taken", "{well}");
    assert!(well.get("reads_left").is_none(), "{well}");
    assert!(well["identity"].get("reads_left").is_none(), "{well}");

    let told = json_of(
        &blind
            .start_here(rmcp::handler::server::wrapper::Parameters(boot()))
            .await
            .expect("the boot answers"),
    );
    let named = |block: &serde_json::Value| -> Vec<String> {
        block["not_worked_out"]
            .as_array()
            .map(|left| {
                left.iter()
                    .filter_map(|l| l["what"].as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default()
    };
    assert!(
        named(&told["reads_left"]).contains(&"carried_role".to_string()),
        "the boot says it claimed no role for want of a read: {told}"
    );
}

/// **A read the star check cannot make refuses the star only when it failed.** The bot
/// holds five long starred rules and has been cut to one seat, so only the seat check
/// stops one more star. The State fails ONE read, counted from the first the second
/// handler makes, with `fault`; every other read answers. Answers whether the star
/// landed, and what the call said. `by_edit` stars an unstarred rule; otherwise a new
/// starred rule is captured.
async fn an_over_seat_star_lands(
    at: usize,
    fault: fn() -> MemoryError,
    by_edit: bool,
) -> (bool, String) {
    let (healthy, blind) = healthy_and_failing_at(at, fault);
    make_bot(&healthy, "gamma").await;
    let seats = |n: &str| CaptureArgs {
        sets: Some([("rule_seats".to_string(), n.to_string())].into()),
        ..capture_args("bot:gamma", &format!("{n} seats"))
    };
    capture_ok(&healthy, seats("20")).await;
    for n in 0..5 {
        capture_ok(
            &healthy,
            a_starred_rule(&format!("{n} {}", "a long rule. ".repeat(150))),
        )
        .await;
    }
    let plain = capture_ok(&healthy, capture_args("bot:gamma", "a plain rule")).await;
    capture_ok(&healthy, seats("1")).await;
    let said = if by_edit {
        let star = UpdateFactArgs {
            fields: Some([("starred".to_string(), "true".to_string())].into()),
            ..update_args(&address_of(&plain))
        };
        format!(
            "{:?}",
            blind
                .update_fact(rmcp::handler::server::wrapper::Parameters(star))
                .await
        )
    } else {
        let star = a_starred_rule(&format!("8 {}", "a long rule. ".repeat(400)));
        format!(
            "{:?}",
            blind
                .capture(rmcp::handler::server::wrapper::Parameters(star))
                .await
        )
    };
    let held = healthy
        .reads
        .recall(&jojobot_domain::memory::EntityId("bot:gamma".into()))
        .await
        .expect("the State reads");
    let starred = |fact: &&jojobot_domain::memory::Fact| {
        fact.fields.get("starred").is_some_and(|v| v == "true")
    };
    let landed = match by_edit {
        true => held
            .iter()
            .filter(starred)
            .any(|fact| fact.content == "a plain rule"),
        false => held
            .iter()
            .filter(starred)
            .any(|fact| fact.content.starts_with("8 ")),
    };
    (landed, said)
}

/// **A read the star check cannot make refuses the star only when it failed** (rule 130), over
/// full seats (rule 591). Whichever of its reads fails, a star over full seats does not land over
/// an outage. A read the State does not serve, as of a merged or supplied thing, is no failed
/// read, so the verb's own check lets the star on. A captured star is then judged again by the
/// write's decision, over the State it decides on, and refused there for the seats; an edit
/// that stars a rule has no decision of its own for the seats, so it lands, and the pass is
/// logged. At the read where the two differ, the outage refuses as a Store error, the read's own
/// kind. (A refusal carries its code and not the text of the error, so the code is what can be
/// asserted.)
async fn a_star_over_full_seats_meets_an_outage_and_a_declined_read(by_edit: bool) {
    fn outage() -> MemoryError {
        MemoryError::Store("the rail turned uncertain".into())
    }
    fn declined() -> MemoryError {
        MemoryError::StateDeclines("a merged thing".into())
    }
    // The positive these depart from: with no read failing the seats refuse the star.
    let (landed, said) = an_over_seat_star_lands(usize::MAX, outage, by_edit).await;
    assert!(!landed, "the seats let a star over full seats land: {said}");
    let mut differ = false;
    for at in 0..40 {
        let (landed, said) = an_over_seat_star_lands(at, outage, by_edit).await;
        assert!(
            !landed,
            "a star over full seats landed over an outage at read {at}: {said}"
        );
        let (passed, said_declined) = an_over_seat_star_lands(at, declined, by_edit).await;
        let store_error = said.contains("refusal_code") && said.contains("Store");
        if by_edit {
            if passed {
                differ = true;
                assert!(
                    store_error,
                    "the outage at read {at} did not refuse as the read's own Store error: {said}"
                );
            }
        } else {
            assert!(
                !passed,
                "a captured star over full seats landed over a declined read at read {at}: \
                 {said_declined}"
            );
            if store_error && said_declined.contains("seats") {
                differ = true;
            }
        }
    }
    assert!(
        differ,
        "no read of the star check is refused as an outage and passed or refused for the seats \
         when the State does not serve it"
    );
}

/// **A captured star** meets an outage and a declined read as above.
#[tokio::test]
async fn a_captured_star_is_refused_over_an_outage_and_passes_a_declined_read() {
    a_star_over_full_seats_meets_an_outage_and_a_declined_read(false).await;
}

/// **A star put on a rule by an edit** meets an outage and a declined read as above.
#[tokio::test]
async fn an_edit_that_stars_a_rule_is_refused_over_an_outage_and_passes_a_declined_read() {
    a_star_over_full_seats_meets_an_outage_and_a_declined_read(true).await;
}

/// **Two collectors that name one pair put it on a receipt once.** `left_for` holds
/// a pair once within a collector, and `note` joins the entries of a second
/// collector onto a block the first already put there.
#[test]
fn two_collectors_naming_one_pair_put_it_on_the_receipt_once() {
    let first = reads_left::ReadsLeft::default();
    first.left_for(reads_left::BOOT_FLOOR, "the fields of bot:gamma");
    let second = reads_left::ReadsLeft::default();
    second.left_for(reads_left::BOOT_FLOOR, "the fields of bot:gamma");
    second.left_for(reads_left::SEAT_COUNT, "the fields of bot:gamma");
    let mut receipt = serde_json::json!({});
    first.note(&mut receipt);
    second.note(&mut receipt);
    let named: Vec<(&str, &str)> = receipt[reads_left::KEY]["not_worked_out"]
        .as_array()
        .expect("the block lists what was left")
        .iter()
        .map(|entry| {
            (
                entry["what"].as_str().expect("what"),
                entry["read"].as_str().expect("read"),
            )
        })
        .collect();
    assert_eq!(
        named,
        [
            (reads_left::BOOT_FLOOR, "the fields of bot:gamma"),
            (reads_left::SEAT_COUNT, "the fields of bot:gamma"),
        ]
    );
}

/// **The receipt of the first count of reads at which the write lands and the receipt
/// alone cannot work `wanted` out.** Each count is tried over a store of its own; a
/// write that is refused for a failed guard read is not the case.
async fn receipt_naming<F, Fut>(wanted: &str, attempt: F) -> serde_json::Value
where
    F: Fn(Jojobot, Jojobot) -> Fut,
    Fut: std::future::Future<Output = Option<serde_json::Value>>,
{
    for reads in 0..64 {
        let (healthy, blind) = healthy_and_blind_at(reads);
        if let Some(told) = attempt(healthy, blind).await
            && told["reads_left"]["not_worked_out"]
                .as_array()
                .is_some_and(|left| left.iter().any(|entry| entry["what"] == wanted))
        {
            return told;
        }
    }
    panic!("no count of reads lands the write and leaves only {wanted} off the receipt");
}

/// **A receipt over a State that cannot place the keys does not claim they reached.**
/// A key sent as the claim's own field stays on the claim; with the State silent
/// about which, the receipt claims no key reached the thing and names the account it
/// could not make.
#[tokio::test]
async fn a_receipt_over_a_state_that_cannot_place_the_keys_does_not_claim_they_reached() {
    let (healthy, _) = healthy_and_down(Down::Nothing);
    ensure(&healthy, "person:homer").await;
    let healthy_told = capture_ok(
        &healthy,
        CaptureArgs {
            fields: Some([("mood".to_string(), "glad".to_string())].into()),
            sets: Some([("favourite".to_string(), "donuts".to_string())].into()),
            ..capture_args("person:homer", "homer likes donuts")
        },
    )
    .await;
    assert!(healthy_told.get("reads_left").is_none(), "{healthy_told}");
    assert_eq!(
        healthy_told["reached_the_thing"],
        serde_json::json!(["favourite"]),
        "the setting reached the thing, and the receipt lists it: {healthy_told}"
    );
    assert!(
        healthy_told["postcondition"]
            .as_str()
            .unwrap_or_default()
            .contains("favourite"),
        "the setting reached the thing: {healthy_told}"
    );
    let told = receipt_naming(reads_left::REACH_NOTE, |healthy, blind| async move {
        ensure(&healthy, "person:homer").await;
        let write = CaptureArgs {
            fields: Some([("mood".to_string(), "glad".to_string())].into()),
            sets: Some([("favourite".to_string(), "donuts".to_string())].into()),
            ..capture_args("person:homer", "homer likes donuts")
        };
        blind
            .capture(rmcp::handler::server::wrapper::Parameters(write))
            .await
            .ok()
            .map(|answered| json_of(&answered))
    })
    .await;
    assert!(
        told["reached_the_thing"]
            .as_array()
            .is_none_or(Vec::is_empty),
        "no key is listed as having reached the thing: {told}"
    );
}

/// **A rhythm whose fields cannot be read names the policy note it left off.** The
/// receipt of a healthy write names the policy jojobot applied because the write
/// named none; when the State cannot say what the rhythm holds, the receipt names
/// the note instead of saying nothing.
#[tokio::test]
async fn a_rhythm_whose_fields_cannot_be_read_names_the_policy_note_it_left_off() {
    let (healthy, blind) = healthy_and_down(Down::FieldsOf("rhythm:descale"));
    ensure(&healthy, "thing:kettle").await;
    healthy
        .add_entity(rmcp::handler::server::wrapper::Parameters(AddEntityArgs {
            parent: Some("thing:kettle".into()),
            ..add_args("rhythm", "descale", "descale")
        }))
        .await
        .expect("the rhythm is added");
    let schedule = |content: &str| CaptureArgs {
        sets: Some(
            [
                ("cadence_days".to_string(), "30".to_string()),
                ("counts_from".to_string(), "2026-08-01".to_string()),
            ]
            .into(),
        ),
        ..capture_args("rhythm:descale", content)
    };

    // The healthy write applies the default for a number of days and says so.
    let told = capture_ok(&healthy, schedule("every thirty days")).await;
    assert!(
        told.to_string().contains("check_in_date"),
        "the receipt names the policy it applied: {told}"
    );
    assert!(
        told.get("reads_left").is_none(),
        "a healthy read leaves nothing: {told}"
    );

    // The same write where the rhythm's fields cannot be read lands, names no
    // policy it did not work out, and names the note it left off.
    let blind_told = json_of(
        &blind
            .capture(rmcp::handler::server::wrapper::Parameters(schedule(
                "every thirty days, again",
            )))
            .await
            .expect("the write lands"),
    );
    assert!(
        !blind_told.to_string().contains("check_in_date"),
        "no policy is named that was not worked out: {blind_told}"
    );
    let left: Vec<&str> = blind_told["reads_left"]["not_worked_out"]
        .as_array()
        .map(|left| left.iter().filter_map(|l| l["what"].as_str()).collect())
        .unwrap_or_default();
    assert!(
        left.contains(&"policy_note"),
        "the receipt names the note it left off: {blind_told}"
    );
}

/// **An archive over fields that cannot be read names the keys it could not account
/// for.** The receipt of an archive says which keys left the thing; when the State
/// cannot say what the thing held, it names the note it left off and claims no key
/// left.
#[tokio::test]
async fn an_archive_over_unreadable_fields_names_the_keys_it_could_not_account_for() {
    let (healthy, blind) = healthy_and_down(Down::FieldsOf("person:homer"));
    ensure(&healthy, "person:homer").await;
    let mut addresses = Vec::new();
    for n in 0..2 {
        let said = capture_ok(
            &healthy,
            CaptureArgs {
                sets: Some([("mood".to_string(), format!("glad {n}"))].into()),
                ..capture_args("person:homer", &format!("homer is glad {n}"))
            },
        )
        .await;
        addresses.push(address_of(&said));
    }
    let archive = |address: &str| UpdateFactArgs {
        status: Some("archived".into()),
        details: Some("no longer so".into()),
        ..update_args(address)
    };

    let blind_told = json_of(
        &blind
            .update_fact(rmcp::handler::server::wrapper::Parameters(archive(
                &addresses[0],
            )))
            .await
            .expect("the archive lands"),
    );
    assert!(blind_told.get("left_the_thing").is_none(), "{blind_told}");
    let left: Vec<&str> = blind_told["reads_left"]["not_worked_out"]
        .as_array()
        .map(|left| left.iter().filter_map(|l| l["what"].as_str()).collect())
        .unwrap_or_default();
    assert!(left.contains(&"keys_left_note"), "{blind_told}");

    let told = json_of(
        &healthy
            .update_fact(rmcp::handler::server::wrapper::Parameters(archive(
                &addresses[1],
            )))
            .await
            .expect("the archive lands"),
    );
    assert!(told.get("reads_left").is_none(), "{told}");
    assert!(told.get("left_the_thing").is_some(), "{told}");
}
