//! Selection and teaching ownership over native receipt candidates.

use crate::answer::compose::{Answer, Budget, Layer, Weight};
use crate::harness::with_args;
use crate::harness::*;
use crate::memory::possible_subject::testing::note_of;
use crate::memory::testing::*;
use serde_json::{Value, json};

/// The parts of one receipt as a write hands them over.
async fn native_parts(
    mut answer: Answer,
    carry: bool,
    possible: Option<Layer>,
    notes: Vec<Layer>,
) -> Answer {
    for layer in &mut answer.layers {
        if carry && layer.name == "hint" {
            *layer = layer
                .clone()
                .taught_once(crate::memory::list_carry::PLAN_CARRY_DOMAIN);
        }
    }
    // The product puts the note ahead of the hint.
    answer.layers.splice(0..0, possible);
    answer.with_layers(notes)
}

/// The answer as the run of `the_caller` is handed it.
async fn select(jojobot: &crate::Jojobot, answer: Answer) -> Value {
    let call = crate::caller::CallContext {
        sid: Some(TEST_RUN.into()),
        verb: "capture".into(),
        reship: false,
        structured: false,
        resolved: Ok(Some(the_caller())),
    };
    jojobot.answered(answer, &call).await
}

async fn capture_body(jojobot: &crate::Jojobot, args: serde_json::Value) -> Value {
    let sid = args["sid"].as_str().map(str::to_string);
    let answer = jojobot
        .call("capture", args)
        .await
        .expect("capture answers");
    delivered(jojobot, answer, sid.as_deref(), "capture").await
}

fn the_caller() -> crate::caller::Caller {
    crate::caller::Caller {
        sid: jojobot_domain::session::Sid(TEST_RUN.into()),
        run: jojobot_domain::log::RunId(TEST_RUN.into()),
        bot: jojobot_domain::memory::EntityId("bot:gamma".into()),
        card: None,
        zone: None,
        day: None,
        charter_told: jiff::Timestamp::UNIX_EPOCH,
    }
}

/// **Two suggestions on one write: only the top-ranked ships, and the other
/// is named in `left_out` with the call that returns it.** A heading written onto a document gets the
/// "this is a claim about the document" hint, and its words name a known
/// thing, which gets the "possible subject" note. A wrong subject outranks a
/// feature hint. The keys are the wire's own and nothing outside this
/// process declares them, so the literals are pinned here.
#[tokio::test]
async fn two_suggestions_on_one_write_ship_the_top_ranked_and_name_the_other() {
    let jojobot = handler();
    ensure(&jojobot, "thing:the-furnace").await;
    ensure(&jojobot, "document:alpha").await;
    make_bot(&jojobot, "gamma").await;
    let sid = booted(&jojobot, "gamma").await;
    after_the_first_contact_teaching(&jojobot, &sid).await;
    let receipt = capture_body(
        &jojobot,
        with_args(
            capture_args("document:alpha", "# The furnace's service is due in March"),
            json!({"sid": sid}),
        ),
    )
    .await;
    assert_ne!(receipt["status"], "blocked", "the write lands: {receipt}");
    assert!(
        receipt["possible_subject_note"].is_string(),
        "the top-ranked suggestion ships: {receipt}"
    );
    assert!(
        receipt.get("hint").is_none(),
        "the lower suggestion does not: {receipt}"
    );
    assert_eq!(
        receipt["left_out"],
        json!([{"layer": "hint", "call": "recall"}]),
        "the lower suggestion is named with the call that returns it: {receipt}"
    );
}

/// **A fact about how the write stands ships beside a suggestion.** A status
/// outside the vocabulary lands and counts as not finished, and the receipt
/// says so in `status_word_note`. The words also name a known thing, which
/// earns the suggestion. Both are served: the fact is core, never ranked.
#[tokio::test]
async fn a_status_word_note_ships_beside_a_suggestion() {
    let jojobot = handler();
    ensure(&jojobot, "thing:the-furnace").await;
    ensure(&jojobot, "work:atlas-root").await;
    make_bot(&jojobot, "gamma").await;
    let sid = booted(&jojobot, "gamma").await;
    after_the_first_contact_teaching(&jojobot, &sid).await;
    let receipt = capture_body(
        &jojobot,
        with_args(
            capture_args("work:atlas-root", "The furnace's service is due in March"),
            json!({"sid": sid,"fields": {"status": "nonsense"}}),
        ),
    )
    .await;
    assert!(
        receipt["status_word_note"].is_string(),
        "the fact about the status ships: {receipt}"
    );
    assert!(
        receipt["possible_subject_note"].is_string(),
        "the suggestion ships beside it: {receipt}"
    );
}

/// A session's first-contact teaching is outside the budget and crowds a
/// suggestion out of its first receipts; an earlier capture says it, so the
/// write under test is left with the suggestion and the facts.
async fn after_the_first_contact_teaching(jojobot: &crate::Jojobot, sid: &str) {
    capture_body(
        jojobot,
        with_args(
            capture_args("thing:the-furnace", "keeps the house warm"),
            json!({"sid": sid.to_string()}),
        ),
    )
    .await;
}

/// A lesson of this weight under `teaching`.
fn note(name: &'static str, lesson: &'static str, text: &str, weight: Weight) -> Layer {
    Layer::note(name, text)
        .weighing(weight)
        .in_slot("teaching")
        .taught_once(lesson)
}

/// A lesson that ships in any case, once a run.
fn lesson(name: &'static str, domain: &'static str, text: &str) -> Layer {
    Layer::lesson(name, domain, text)
}

/// **A teaching note ships in the one `teaching` array, ranked by weight, and
/// its domain is spent by the receipt that served it**: the next receipt
/// finds it taught.
#[tokio::test]
async fn a_teaching_note_ships_ranked_and_is_spent_by_the_receipt_that_served_it() {
    let jojobot = handler();
    let caller = the_caller();
    let served = select(
        &jojobot,
        native_parts(
            Answer::new(json!({"address": "thing:delta#f1"}), Vec::new()),
            false,
            None,
            vec![
                note("teaching:low", "owner-test:low", "low note", Weight::Medium),
                note(
                    "teaching:high",
                    "owner-test:high",
                    "high note",
                    Weight::High,
                ),
            ],
        )
        .await,
    )
    .await;
    assert_eq!(
        served["teaching"],
        json!(["high note", "low note"]),
        "{served}"
    );
    for domain in ["owner-test:low", "owner-test:high"] {
        assert!(
            !jojobot.untaught(domain, &caller).await,
            "{domain} is spent by the receipt that served it"
        );
    }
}

/// **A note whose domain another receipt spent first is not served**, and
/// the note beside it still is, and is spent.
#[tokio::test]
async fn a_note_another_receipt_spent_first_is_not_served() {
    let jojobot = handler();
    let caller = the_caller();
    assert!(
        jojobot.first_contact("owner-test:taken", &caller).await,
        "the other receipt spends the domain first"
    );
    let served = select(
        &jojobot,
        native_parts(
            Answer::new(json!({"address": "thing:delta#f1"}), Vec::new()),
            false,
            None,
            vec![
                note(
                    "teaching:taken",
                    "owner-test:taken",
                    "taken note",
                    Weight::High,
                ),
                note(
                    "teaching:free",
                    "owner-test:free",
                    "free note",
                    Weight::Medium,
                ),
            ],
        )
        .await,
    )
    .await;
    assert_eq!(served["teaching"], json!(["free note"]), "{served}");
    assert!(
        !jojobot.untaught("owner-test:free", &caller).await,
        "the note that shipped is spent"
    );
}

fn naming(things: &[(&str, &str)]) -> (Layer, Answer) {
    let possible = note_of(things);
    let answer = Answer::new(
        json!({"address": "work:atlas-root#f1"}),
        vec![crate::answer::hint("a hint".into())],
    );
    (possible, answer)
}

#[tokio::test]
async fn a6b_concurrent_receipts_select_and_spend_their_final_domains_once() {
    let world = Served::plain();
    let jojobot = handler_on(&world);
    let caller = the_caller();
    let receipt = || async {
        let (possible, body) = naming(&[("thing:the-furnace", "possible-subject:one")]);
        select(
            &jojobot,
            native_parts(
                body,
                true,
                Some(possible),
                vec![note("teaching:one", "a6b:one", "a note", Weight::High)],
            )
            .await,
        )
        .await
    };
    let (first, second) = tokio::join!(receipt(), receipt());
    let receipts = [first, second];
    let shipped = |key| {
        receipts
            .iter()
            .filter(|body| body.get(key).is_some())
            .count()
    };
    for key in ["possible_subject_note", "teaching"] {
        assert_eq!(shipped(key), 1, "each lesson ships once: {receipts:?}");
    }
    assert!(shipped("hint") <= 1, "{receipts:?}");
    assert_eq!(
        jojobot
            .untaught(crate::memory::list_carry::PLAN_CARRY_DOMAIN, &caller)
            .await,
        shipped("hint") == 0,
        "the hint's lesson is spent by the receipt that carried it: {receipts:?}"
    );
    let written = world.lessons_written().concat();
    let distinct: std::collections::BTreeSet<_> = written.iter().collect();
    assert!(!written.is_empty(), "{receipts:?}");
    assert_eq!(
        written.len(),
        distinct.len(),
        "each lesson is kept once: {written:?}"
    );
}

/// **A possible-subject note spends the row of each thing it names when it
/// ships**, and not before: the next receipt finds the rows taught.
#[tokio::test]
async fn a_possible_subject_note_that_ships_spends_its_rows() {
    let jojobot = handler();
    let caller = the_caller();
    let (possible, body) = naming(&[
        ("thing:the-furnace", "possible-subject:one"),
        ("thing:the-air-filter", "possible-subject:two"),
    ]);
    for key in ["possible-subject:one", "possible-subject:two"] {
        assert!(jojobot.untaught(key, &caller).await, "{key} is fresh");
    }
    let served = select(
        &jojobot,
        native_parts(body, false, Some(possible), Vec::new()).await,
    )
    .await;
    let note = served["possible_subject_note"].as_str().expect("the note");
    assert!(note.contains("thing:the-furnace") && note.contains("thing:the-air-filter"));
    for key in ["possible-subject:one", "possible-subject:two"] {
        assert!(!jojobot.untaught(key, &caller).await, "{key} is spent");
    }
}

/// **A row another receipt spends in the same moment takes the whole note
/// with it**, and no thing of it is spent.
#[tokio::test]
async fn a_thing_whose_row_another_receipt_spent_first_is_not_named() {
    let jojobot = handler();
    let caller = the_caller();
    let things = [
        ("thing:the-furnace", "possible-subject:taken"),
        ("thing:the-air-filter", "possible-subject:free"),
    ];
    let (possible, body) = naming(&things);
    let answer = native_parts(body, false, Some(possible), Vec::new()).await;
    assert!(
        jojobot
            .first_contact("possible-subject:taken", &caller)
            .await
    );
    let served = select(&jojobot, answer).await;
    assert!(served.get("possible_subject_note").is_none(), "{served}");
    assert!(
        jojobot.untaught("possible-subject:free", &caller).await,
        "a note that did not ship spends no row"
    );
}

/// **A note left naming nothing goes, and the hint it outranked ships in
/// its place.**
#[tokio::test]
async fn a_note_left_naming_nothing_gives_way_to_the_next_suggestion() {
    let jojobot = handler();
    let caller = the_caller();
    let (possible, body) = naming(&[("thing:the-furnace", "possible-subject:taken")]);
    assert!(
        jojobot
            .first_contact("possible-subject:taken", &caller)
            .await
    );
    let served = select(
        &jojobot,
        native_parts(body, false, Some(possible), Vec::new()).await,
    )
    .await;
    assert!(served.get("possible_subject_note").is_none(), "{served}");
    assert_eq!(served["hint"], "a hint", "{served}");
}

/// **A first capture whose teaching passes the layer allowance keeps its
/// teaching and carries no suggestion**: the budget bounds the suggestion,
/// which drops and is named, and the teaching ships and is spent.
#[tokio::test]
async fn a_receipt_over_the_budget_keeps_its_teaching_and_drops_the_suggestion() {
    let jojobot = handler();
    let caller = the_caller();
    let served = select(
        &jojobot,
        native_parts(
            Answer::new(
                json!({
                    "address": "thing:delta#f1",
                    "padding": "x".repeat(Budget::of_setting(false).layers - 200),

                }),
                Vec::new(),
            )
            .with_layers([crate::answer::hint("a hint".into())]),
            false,
            None,
            vec![lesson(
                "teaching:one",
                "owner-test:one",
                &"taught ".repeat(420),
            )],
        )
        .await,
    )
    .await;
    assert_eq!(
        served["teaching"],
        json!(["taught ".repeat(420)]),
        "the teaching ships over the budget: {served}"
    );
    assert!(
        served.get("hint").is_none(),
        "the suggestion is what the budget drops: {served}"
    );
    assert!(
        served["left_out"].to_string().contains("hint"),
        "and it is named: {served}"
    );
    assert!(
        served.get("over_budget").is_none(),
        "the core and the account fit: {served}"
    );
    assert!(
        !jojobot.untaught("owner-test:one", &caller).await,
        "the teaching that shipped is spent"
    );
}

/// **A token-saving bot's receipt is composed at the strict limit.** Single
/// writes are compacted afterwards, but a batch is not, so the owner's own
/// answer is what the bot reads: the suggestion drops and is named, and a
/// its core stays whole without being charged to the layer allowance.
#[tokio::test]
async fn a_token_saving_receipt_is_composed_at_the_strict_limit() {
    let jojobot = handler();
    let served = crate::settings::CALL_BUDGET
        .scope(
            crate::settings::TokenSaving::on(),
            select(
                &jojobot,
                native_parts(
                    Answer::new(
                        json!({
                            "address": "thing:delta#f1",
                            "padding": "x".repeat(300),

                        }),
                        Vec::new(),
                    )
                    .with_layers([crate::answer::hint("a hint ".repeat(30))]),
                    false,
                    None,
                    Vec::new(),
                )
                .await,
            ),
        )
        .await;
    assert!(served.get("hint").is_none(), "{served}");
    assert!(served["left_out"].to_string().contains("hint"), "{served}");
    assert_eq!(served["padding"], "x".repeat(300));
    assert!(served.get("over_budget").is_none(), "{served}");
}

/// **A note that spent stays spent when the note after it is lost**: the
/// receipt is composed again and the first note is not spent a second time,
/// which would read as lost.
#[tokio::test]
async fn a_note_ahead_of_a_lost_note_stays_served_and_spent() {
    let jojobot = handler();
    let caller = the_caller();
    assert!(jojobot.first_contact("owner-test:taken", &caller).await);
    let served = select(
        &jojobot,
        native_parts(
            Answer::new(json!({"address": "thing:delta#f1"}), Vec::new()),
            false,
            None,
            vec![
                note(
                    "teaching:free",
                    "owner-test:free",
                    "free note",
                    Weight::High,
                ),
                note(
                    "teaching:taken",
                    "owner-test:taken",
                    "taken note",
                    Weight::Medium,
                ),
            ],
        )
        .await,
    )
    .await;
    assert_eq!(served["teaching"], json!(["free note"]), "{served}");
    assert!(!jojobot.untaught("owner-test:free", &caller).await);
}

/// **A part spent in one pass stays spent when another part is lost in the
/// next**: a free possible-subject note ships and is spent, a teaching note
/// another receipt took comes out, and the note is still served.
#[tokio::test]
async fn a_part_spent_before_a_loss_stays_served() {
    let jojobot = handler();
    let caller = the_caller();
    assert!(jojobot.first_contact("owner-test:taken", &caller).await);
    let (possible, body) = naming(&[("thing:the-furnace", "possible-subject:free")]);
    let served = select(
        &jojobot,
        native_parts(
            body,
            false,
            Some(possible),
            vec![note(
                "teaching:taken",
                "owner-test:taken",
                "taken note",
                Weight::High,
            )],
        )
        .await,
    )
    .await;
    assert!(served.get("possible_subject_note").is_some(), "{served}");
    assert!(served.get("teaching").is_none(), "{served}");
    assert!(!jojobot.untaught("possible-subject:free", &caller).await);
}

/// **An answer does not wait until its lesson is saved**, so a save that fails takes nothing off
/// it. The session is not told the lesson again until the next start.
#[tokio::test]
async fn s7_a_lesson_whose_save_fails_is_served_and_stays_told() {
    use jojobot_domain::log::testing::{Fault, FaultLog};

    let world = Served::plain();
    let jojobot = handler_on(&world);
    let core = json!({"success":true, "id":"person:alpha", "address":"person:alpha#f1"});
    let answer = Answer::new(
        core,
        vec![lesson("failure_note", "owner-test:failed-commit", "a note")],
    );
    world.beneath().log().inject(Fault::BetweenMembers).await;
    let served = crate::settings::CALL_BUDGET
        .scope(crate::settings::TokenSaving::on(), select(&jojobot, answer))
        .await;

    assert_eq!(served["teaching"], json!(["a note"]), "{served}");
    assert!(world.lessons_written().is_empty());
    assert!(
        !jojobot
            .untaught("owner-test:failed-commit", &the_caller())
            .await
    );
}

/// A failed write of the lessons leaves only the core: no undelivered teaching,
/// possible-subject note or carry hint spends a lesson.
#[tokio::test]
async fn a_receipt_that_cannot_spend_serves_its_core_and_no_teaching() {
    let world = Served::plain();
    // Every write of the lessons is refused, the second choice of the answer too.
    let jojobot = handler_on(&world.over(FailsFromCommit::wrapping(1)));
    let (possible, body) = naming(&[("thing:the-furnace", "possible-subject:one")]);
    let served = crate::settings::CALL_BUDGET
        .scope(
            crate::settings::TokenSaving::on(),
            select(
                &jojobot,
                native_parts(
                    body,
                    true,
                    Some(possible),
                    vec![note(
                        "teaching:one",
                        "owner-test:one",
                        "a note",
                        Weight::High,
                    )],
                )
                .await,
            ),
        )
        .await;
    for key in ["teaching", "possible_subject_note", "hint"] {
        assert!(served.get(key).is_none(), "{key} shipped: {served}");
    }
    assert_eq!(served["address"], "work:atlas-root#f1", "{served}");
}

#[tokio::test]
async fn each_write_that_sets_a_status_names_only_an_outside_word() {
    let jojobot = handler();
    for (slug, word) in [("phi", "considering"), ("tau", "now")] {
        let made = json_of(
            &jojobot
                .call(
                    "add_entity",
                    json!({
                        "kind": "work", "handle": slug, "name": "Alpha",
                        "source": "user-named", "sid": TEST_SID, "sets": {"status": word}
                    }),
                )
                .await
                .unwrap(),
        );
        let handle = format!("work:{slug}");
        let captured = capture_ok(
            &jojobot,
            with_args(
                capture_args(&handle, "where it stands"),
                json!({"sets": {"status": word}}),
            ),
        )
        .await;
        let edited = json_of(
            &jojobot
                .call(
                    "update_entity",
                    json!({
                        "handle": handle, "sid": TEST_SID, "sets": {"status": word}
                    }),
                )
                .await
                .unwrap(),
        );
        let rewritten = json_of(
            &jojobot
                .call(
                    "update_fact",
                    with_args(
                        update_args(&address_of(&captured)),
                        json!({"sets": {"status": word}}),
                    ),
                )
                .await
                .unwrap(),
        );
        for answer in [made, edited, rewritten] {
            assert_eq!(
                answer["status_word_note"]
                    .as_str()
                    .is_some_and(|s| s.contains(word)),
                word == "considering",
                "{answer}"
            );
        }
    }
}
