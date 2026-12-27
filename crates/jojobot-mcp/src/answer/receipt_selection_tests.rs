//! Selection and teaching ownership over native receipt candidates.

use crate::answer::compose::{Answer, Budget, TeachingNote, Tier, compose};
use crate::harness::with_args;
use crate::harness::*;
use crate::memory::possible_subject::PossibleSubject;
use crate::memory::testing::*;
use serde_json::{Value, json};

fn native_parts(
    mut answer: Answer,
    carry: bool,
    possible: Option<PossibleSubject>,
    notes: Vec<TeachingNote>,
) -> Answer {
    let layers = answer
        .take_layers()
        .into_iter()
        .map(|layer| {
            if carry && layer.name == "hint" {
                layer.taught_once(crate::memory::list_carry::PLAN_CARRY_DOMAIN)
            } else {
                layer
            }
        })
        .chain(notes.into_iter().map(TeachingNote::into_layer))
        .collect::<Vec<_>>();
    answer = answer.with_layers(&layers);
    if let Some(possible) = possible {
        answer = crate::memory::possible_subject::PossibleSubject::told(vec![possible], answer);
    }
    answer
}

async fn capture_body(jojobot: &crate::Jojobot, args: serde_json::Value) -> Value {
    let sid = args["sid"].as_str().map(str::to_string);
    let answer = jojobot
        .call("capture", args)
        .await
        .expect("capture answers");
    let crate::CallToolResponse::Complete(answer) = jojobot
        .answer_call(
            answer,
            &jojobot.call_context(sid.as_deref(), "capture", false),
        )
        .await
    else {
        panic!("the capture completes");
    };
    json_of(&answer)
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

#[test]
fn s6_native_candidates_keep_one_layer_per_domain_before_construction() {
    use crate::answer::compose::{Answer, Kind, Layer};

    let first = Layer::new(
        "how_to_read",
        Kind::Note,
        Tier::Medium,
        "recall",
        json!("recall thing:alpha"),
    )
    .taught_once("receipt-note:how_to_read");
    let repeated = Layer::new(
        "how_to_read",
        Kind::Note,
        Tier::Medium,
        "recall",
        json!("recall thing:beta"),
    )
    .taught_once("receipt-note:how_to_read");
    let independent = Layer::new(
        "revision_note",
        Kind::Note,
        Tier::Medium,
        "recall",
        json!("recall thing:gamma"),
    )
    .taught_once("receipt-note:revision_note");
    let selection = Answer::new(json!({"id": "thing:alpha"}), vec![first.clone()])
        .with_layers(&[repeated, independent.clone()]);
    let candidates = selection.candidates();
    assert_eq!(candidates["how_to_read"], first.body);
    assert_eq!(candidates["revision_note"], independent.body);
    let delivered = compose(&selection, crate::settings::budget(), &Default::default()).served;
    assert_eq!(delivered["how_to_read"], candidates["how_to_read"]);
    assert_eq!(delivered["revision_note"], candidates["revision_note"]);
    assert!(delivered.get("left_out").is_none(), "{delivered}");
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

fn note(name: &'static str, domain: &'static str, text: &str, tier: Tier) -> TeachingNote {
    TeachingNote::new(name, domain, text, tier)
}

/// **A teaching note ships in the one `teaching` array, ranked by tier, and
/// its domain is spent by the receipt that served it**: the next receipt
/// finds it taught.
#[tokio::test]
async fn a_teaching_note_ships_ranked_and_is_spent_by_the_receipt_that_served_it() {
    let jojobot = handler();
    let caller = the_caller();
    let served = jojobot
        .select_native_answer(
            native_parts(
                Answer::new(json!({"address": "thing:delta#f1"}), Vec::new()),
                false,
                None,
                vec![
                    note("teaching:low", "owner-test:low", "low note", Tier::Low),
                    note("teaching:high", "owner-test:high", "high note", Tier::High),
                ],
            ),
            &caller,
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
        jojobot
            .first_contact("owner-test:taken", Some(&caller))
            .await,
        "the other receipt spends the domain first"
    );
    let served = jojobot
        .select_native_answer(
            native_parts(
                Answer::new(json!({"address": "thing:delta#f1"}), Vec::new()),
                false,
                None,
                vec![
                    note(
                        "teaching:taken",
                        "owner-test:taken",
                        "taken note",
                        Tier::High,
                    ),
                    note("teaching:free", "owner-test:free", "free note", Tier::Low),
                ],
            ),
            &caller,
        )
        .await;
    assert_eq!(served["teaching"], json!(["free note"]), "{served}");
    assert!(
        !jojobot.untaught("owner-test:free", &caller).await,
        "the note that shipped is spent"
    );
}

/// **Teaching another part of the receipt already carries ships first**,
/// ahead of the ranked notes, and is not ranked itself.
#[tokio::test]
async fn teaching_already_in_the_receipt_ships_ahead_of_the_ranked_notes() {
    let jojobot = handler();
    let served = jojobot
        .select_native_answer(
            native_parts(
                Answer::new(
                    json!({"address": "thing:delta#f1", "teaching": ["already there"]}),
                    Vec::new(),
                ),
                false,
                None,
                vec![note(
                    "teaching:one",
                    "owner-test:one",
                    "ranked note",
                    Tier::High,
                )],
            ),
            &the_caller(),
        )
        .await;
    assert_eq!(
        served["teaching"],
        json!(["already there", "ranked note"]),
        "{served}"
    );
}

fn naming(things: &[(&str, &str)]) -> (PossibleSubject, Answer) {
    let possible = PossibleSubject::of("work:atlas-root", "work:atlas-root#f1", things);
    let answer = Answer::new(json!({"address": "work:atlas-root#f1"}), Vec::new()).with_layers(
        &crate::answer::hint_layers("a hint".into(), Tier::Medium, "recall"),
    );
    (possible, answer)
}

#[tokio::test]
async fn a6b_concurrent_receipts_select_and_spend_their_final_domains_once() {
    use jojobot_domain::log::{LogStore, Position};
    use std::sync::Arc;

    let log = Arc::new(jojobot_domain::log::testing::InMemoryLog::default());
    let teachings = Arc::new(jojobot_adapters::counted_rails::CountedTeachings::new(
        Arc::new(
            jojobot_adapters::teaching_log::LoggedTeachings::open(log.clone())
                .await
                .unwrap(),
        ),
    ));
    let mut jojobot = handler();
    jojobot.teachings = teachings.clone();
    let caller = the_caller();
    let receipt = || async {
        let (possible, body) = naming(&[("thing:the-furnace", "possible-subject:one")]);
        jojobot
            .select_native_answer(
                native_parts(
                    body,
                    true,
                    Some(possible),
                    vec![note("teaching:one", "a6b:one", "a note", Tier::High)],
                ),
                &caller,
            )
            .await
    };
    let (first, second) = tokio::join!(receipt(), receipt());
    let receipts = [first, second];
    for key in ["possible_subject_note", "hint", "teaching"] {
        assert_eq!(
            receipts
                .iter()
                .filter(|body| body.get(key).is_some())
                .count(),
            1,
            "each candidate ships once; the lost suggestion gives way: {receipts:?}"
        );
    }
    assert_eq!(
        teachings.calls.writes(),
        2,
        "one writer selection per receipt: {:?}",
        teachings.calls.seen()
    );
    assert_eq!(teachings.calls.seen().get("select_contacts"), Some(&2));
    assert_eq!(log.read_from(Position(0), 10).await.unwrap().len(), 2);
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
    let served = jojobot
        .select_native_answer(
            native_parts(body, false, Some(possible), Vec::new()),
            &caller,
        )
        .await;
    let note = served["possible_subject_note"].as_str().expect("the note");
    assert!(note.contains("thing:the-furnace") && note.contains("thing:the-air-filter"));
    for key in ["possible-subject:one", "possible-subject:two"] {
        assert!(!jojobot.untaught(key, &caller).await, "{key} is spent");
    }
}

/// **A row another receipt spent first takes its thing out of the note**,
/// and the thing whose row was free is still named and spent.
#[tokio::test]
async fn a_thing_whose_row_another_receipt_spent_first_is_not_named() {
    let jojobot = handler();
    let caller = the_caller();
    let (possible, body) = naming(&[
        ("thing:the-furnace", "possible-subject:taken"),
        ("thing:the-air-filter", "possible-subject:free"),
    ]);
    assert!(
        jojobot
            .first_contact("possible-subject:taken", Some(&caller))
            .await
    );
    let served = jojobot
        .select_native_answer(
            native_parts(body, false, Some(possible), Vec::new()),
            &caller,
        )
        .await;
    let note = served["possible_subject_note"].as_str().expect("the note");
    assert!(note.contains("thing:the-air-filter"), "{note}");
    assert!(!note.contains("thing:the-furnace"), "{note}");
    assert!(
        !jojobot.untaught("possible-subject:free", &caller).await,
        "the row that shipped is spent"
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
            .first_contact("possible-subject:taken", Some(&caller))
            .await
    );
    let served = jojobot
        .select_native_answer(
            native_parts(body, false, Some(possible), Vec::new()),
            &caller,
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
    let served = jojobot
        .select_native_answer(
            native_parts(
                Answer::new(
                    json!({
                        "address": "thing:delta#f1",
                        "padding": "x".repeat(Budget::of_setting(false).layers - 200),

                    }),
                    Vec::new(),
                )
                .with_layers(&crate::answer::hint_layers(
                    ("a hint").into(),
                    Tier::Medium,
                    "recall",
                )),
                false,
                None,
                vec![note(
                    "teaching:one",
                    "owner-test:one",
                    &"taught ".repeat(420),
                    Tier::High,
                )],
            ),
            &caller,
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
            jojobot.select_native_answer(
                native_parts(
                    Answer::new(
                        json!({
                            "address": "thing:delta#f1",
                            "padding": "x".repeat(300),

                        }),
                        Vec::new(),
                    )
                    .with_layers(&crate::answer::hint_layers(
                        "a hint ".repeat(30),
                        Tier::Medium,
                        "recall",
                    )),
                    false,
                    None,
                    Vec::new(),
                ),
                &the_caller(),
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
    assert!(
        jojobot
            .first_contact("owner-test:taken", Some(&caller))
            .await
    );
    let served = jojobot
        .select_native_answer(
            native_parts(
                Answer::new(json!({"address": "thing:delta#f1"}), Vec::new()),
                false,
                None,
                vec![
                    note("teaching:free", "owner-test:free", "free note", Tier::High),
                    note(
                        "teaching:taken",
                        "owner-test:taken",
                        "taken note",
                        Tier::Low,
                    ),
                ],
            ),
            &caller,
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
    assert!(
        jojobot
            .first_contact("owner-test:taken", Some(&caller))
            .await
    );
    let (possible, body) = naming(&[("thing:the-furnace", "possible-subject:free")]);
    let served = jojobot
        .select_native_answer(
            native_parts(
                body,
                false,
                Some(possible),
                vec![note(
                    "teaching:taken",
                    "owner-test:taken",
                    "taken note",
                    Tier::High,
                )],
            ),
            &caller,
        )
        .await;
    assert!(served.get("possible_subject_note").is_some(), "{served}");
    assert!(served.get("teaching").is_none(), "{served}");
    assert!(!jojobot.untaught("possible-subject:free", &caller).await);
}

/// A real teaching commit that fails after selection uses the same composer again.
#[tokio::test]
async fn s7_a_failed_teaching_commit_recomposes_without_teaching() {
    use jojobot_domain::log::{
        LogStore, Position,
        testing::{Fault, FaultLog, InMemoryLog},
    };
    use jojobot_domain::teaching::Teachings;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    let log = Arc::new(InMemoryLog::default());
    let ledger = Arc::new(
        jojobot_adapters::teaching_log::LoggedTeachings::open(log.clone())
            .await
            .expect("the teaching ledger opens"),
    );
    let mut jojobot = handler();
    jojobot.teachings = ledger.clone();
    let count = Box::leak(Box::new(AtomicUsize::new(0)));
    jojobot.compositions = Some(count);
    let caller = the_caller();
    let core = json!({"success":true, "id":"person:alpha", "address":"person:alpha#f1"});
    let answer = Answer::new(
        core.clone(),
        vec![
            crate::answer::teaching_layer("failure_note", Tier::High, "recall", "a note")
                .taught_once("owner-test:failed-commit"),
        ],
    );
    log.inject(Fault::BetweenMembers).await;
    let served = crate::settings::CALL_BUDGET
        .scope(
            crate::settings::TokenSaving::on().with_composition_counter(Some(count)),
            jojobot.select_native_answer(answer, &caller),
        )
        .await;

    assert_eq!(served, core, "no unrecorded teaching ships");
    assert_eq!(count.load(Ordering::SeqCst), 2, "{served}");
    assert!(
        !ledger
            .has_contact(&caller.sid, "owner-test:failed-commit")
            .await
            .unwrap()
    );
    assert!(log.read_from(Position(0), 1).await.unwrap().is_empty());
}

/// A ledger write failure leaves only the core: no undelivered teaching,
/// possible-subject note or carry hint spends a domain.
#[tokio::test]
async fn a_receipt_that_cannot_spend_serves_its_core_and_no_teaching() {
    struct CannotSpend(jojobot_domain::teaching::testing::InMemoryTeachings);
    #[async_trait::async_trait]
    impl jojobot_domain::teaching::Teachings for CannotSpend {
        async fn select_contacts(
            &self,
            _sid: &jojobot_domain::session::Sid,
            _domains: &[String],
            _select: jojobot_domain::teaching::ContactSelection,
            _at: jiff::Timestamp,
        ) -> Result<std::collections::BTreeSet<String>, jojobot_domain::teaching::TeachingError>
        {
            Err(jojobot_domain::teaching::TeachingError::Store(
                "teaching write unavailable".into(),
            ))
        }

        async fn forget(
            &self,
            sid: &jojobot_domain::session::Sid,
        ) -> Result<(), jojobot_domain::teaching::TeachingError> {
            self.0.forget(sid).await
        }
        async fn has_contact(
            &self,
            sid: &jojobot_domain::session::Sid,
            domain: &str,
        ) -> Result<bool, jojobot_domain::teaching::TeachingError> {
            self.0.has_contact(sid, domain).await
        }
        async fn taught(
            &self,
        ) -> Result<
            Option<Vec<(jojobot_domain::session::Sid, String)>>,
            jojobot_domain::teaching::TeachingError,
        > {
            self.0.taught().await
        }
        async fn first_contact(
            &self,
            _sid: &jojobot_domain::session::Sid,
            _domain: &str,
            _at: jiff::Timestamp,
        ) -> Result<bool, jojobot_domain::teaching::TeachingError> {
            Err(jojobot_domain::teaching::TeachingError::Store(
                "teaching write unavailable".into(),
            ))
        }
    }
    let mut jojobot = handler();
    jojobot.teachings = std::sync::Arc::new(CannotSpend(
        jojobot_domain::teaching::testing::InMemoryTeachings::new(),
    ));
    let (possible, body) = naming(&[("thing:the-furnace", "possible-subject:one")]);
    let served = crate::settings::CALL_BUDGET
        .scope(
            crate::settings::TokenSaving::on(),
            jojobot.select_native_answer(
                native_parts(
                    body,
                    true,
                    Some(possible),
                    vec![note("teaching:one", "owner-test:one", "a note", Tier::High)],
                ),
                &the_caller(),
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
