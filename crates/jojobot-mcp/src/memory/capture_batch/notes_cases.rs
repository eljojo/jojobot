//! **A batch's receipt carries every note its items earned** (rules 130, 598).
//!
//! The items of a batch are written by the one path a single entry is written
//! by, so a note that path can put on a receipt is a note the batch carries.
//!
//! **No served-path case sends a note through the fold of unlisted keys today.**
//! The one that did, an unreadable instance record that left `due_on` unworked,
//! cannot happen on a list since the unread words decide only a work item or a
//! project at a word of the instance's own. The case below guards the other side:
//! the keys a plain entry's receipt holds are listed as the item's own, so a note
//! that a later change adds to a receipt reddens it and is either listed or
//! carried. `possible_subject_note` has its own batch cases and does not use this
//! fold.

use super::*;
use crate::harness::*;
use crate::memory::testing::*;

async fn capture_delivered(jojobot: &Jojobot, args: CaptureArgs) -> serde_json::Value {
    let sid = args.sid.clone();
    let answer = jojobot
        .capture(Parameters(args))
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

/// **What a batch does not carry is what only the item has.** A plain entry's
/// receipt holds nothing but the item's own keys, so a key a later change adds to
/// the receipt of a record reddens here and is listed as the item's own, or the
/// batch carries it as a note.
#[tokio::test]
async fn a_plain_entrys_receipt_holds_only_the_keys_a_batch_leaves_to_the_item() {
    let jojobot = handler();
    ensure(&jojobot, "list:homer-chores").await;
    let mut checked = 0;
    for _ in 0..2 {
        let receipt = capture_delivered(
            &jojobot,
            CaptureArgs {
                provenance: Some("testimony".into()),
                ..capture_args("list:homer-chores", "mow the lawn")
            },
        )
        .await;
        if receipt["teaching"].is_null() {
            checked += 1;
            let strangers: Vec<&String> = receipt
                .as_object()
                .expect("a receipt is an object")
                .keys()
                .filter(|key| !ITEM_OWN.contains(&key.as_str()))
                .collect();
            assert!(strangers.is_empty(), "{strangers:?} in {receipt}");
        }
    }
    assert!(
        checked > 0,
        "every receipt carried a teaching, so none was read for strangers"
    );
}

/// Two entries, each naming its own thing in words, under one `sets`.
async fn batch_naming_two_things(jojobot: &Jojobot) -> serde_json::Value {
    capture_delivered(
        jojobot,
        CaptureArgs {
            provenance: Some("testimony".into()),
            sets: Some(
                [("runs_out".to_string(), "2027-03-01".to_string())]
                    .into_iter()
                    .collect(),
            ),
            entries: Some(
                [
                    "The furnace's service is due in March",
                    "The kettle is descaled in March",
                ]
                .into_iter()
                .map(|text| crate::memory::capture::EntryItem::Text(text.to_string()))
                .collect(),
            ),
            ..capture_args("list:homer-chores", "")
        },
    )
    .await
}

/// The receipt lists both things and its sentence names each of them.
fn says_both_missed(receipt: &serde_json::Value) {
    assert_eq!(
        receipt["a_named_thing_did_not_receive_them"],
        serde_json::json!(["thing:the-furnace", "thing:kettle"]),
        "{receipt}"
    );
    let said = receipt["keys_missed_note"]
        .as_str()
        .unwrap_or_else(|| panic!("the sentence ships: {receipt}"));
    assert!(said.contains("thing:the-furnace"), "{said}");
    assert!(said.contains("thing:kettle"), "{said}");
}

/// **A batch joins the sentence of each item**, and a session that was told it
/// once is handed the things alone.
#[tokio::test]
async fn a_batch_says_what_each_item_named_and_missed_once_a_session() {
    let jojobot = handler();
    for thing in ["list:homer-chores", "thing:the-furnace", "thing:kettle"] {
        ensure(&jojobot, thing).await;
    }
    let first = batch_naming_two_things(&jojobot).await;
    says_both_missed(&first);

    let later = batch_naming_two_things(&jojobot).await;
    assert_eq!(
        later["a_named_thing_did_not_receive_them"],
        serde_json::json!(["thing:the-furnace", "thing:kettle"]),
        "{later}"
    );
    assert!(later.get("keys_missed_note").is_none(), "{later}");
}

/// A ledger in which another call of the session wins one possible-subject row
/// the batch writes, identified by its ledger domain: the row is
/// recorded as that call's, and this write answers that it was not the first.
pub(super) struct AnotherCallWinsTheFirstNote {
    inner: jojobot_domain::teaching::testing::InMemoryTeachings,
    wins: String,
}

impl AnotherCallWinsTheFirstNote {
    pub(super) fn winning(wins: String) -> Self {
        AnotherCallWinsTheFirstNote {
            inner: jojobot_domain::teaching::testing::InMemoryTeachings::new(),
            wins,
        }
    }
}

#[async_trait::async_trait]
impl jojobot_domain::teaching::Teachings for AnotherCallWinsTheFirstNote {
    async fn first_contact(
        &self,
        sid: &jojobot_domain::session::Sid,
        domain: &str,
        at: jiff::Timestamp,
    ) -> Result<bool, jojobot_domain::teaching::TeachingError> {
        let first = self.inner.first_contact(sid, domain, at).await?;
        if first && domain == self.wins {
            return Ok(false);
        }
        Ok(first)
    }

    async fn select_contacts(
        &self,
        sid: &jojobot_domain::session::Sid,
        domains: &[String],
        select: jojobot_domain::teaching::ContactSelection,
        at: jiff::Timestamp,
    ) -> Result<std::collections::BTreeSet<String>, jojobot_domain::teaching::TeachingError> {
        for domain in domains {
            if domain == &self.wins && !self.inner.has_contact(sid, domain).await? {
                self.inner.first_contact(sid, domain, at).await?;
            }
        }
        self.inner.select_contacts(sid, domains, select, at).await
    }

    async fn forget(
        &self,
        sid: &jojobot_domain::session::Sid,
    ) -> Result<(), jojobot_domain::teaching::TeachingError> {
        self.inner.forget(sid).await
    }

    async fn has_contact(
        &self,
        sid: &jojobot_domain::session::Sid,
        domain: &str,
    ) -> Result<bool, jojobot_domain::teaching::TeachingError> {
        self.inner.has_contact(sid, domain).await
    }

    async fn taught(
        &self,
    ) -> Result<
        Option<Vec<(jojobot_domain::session::Sid, String)>>,
        jojobot_domain::teaching::TeachingError,
    > {
        self.inner.taught().await
    }
}

/// **A batch that loses one row to another call of its session ships the note of
/// the rows no one spent.** Two entries name two people; another call spends the
/// first person's row between the batch's peek and its write. The note names the
/// second person alone and the batch spends nothing it did not ship.
#[tokio::test]
async fn a_batch_that_loses_one_note_row_ships_the_other_note() {
    let served = crate::harness::Served::plain();
    let mut jojobot = crate::Jojobot::new(
        served.ports(),
        std::sync::Arc::new(crate::memory::testing::SpySearch::default()),
        served.mail.clone(),
        std::sync::Arc::new(jojobot_domain::teaching::testing::InMemoryTeachings::new()),
        seeded_registry(),
    );
    ensure(&jojobot, "list:homer-chores").await;
    ensure(&jojobot, "person:marge").await;
    ensure(&jojobot, "person:lisa").await;
    let badge = jojobot
        .reads
        .scan_entity(&EntityId::person("person:marge"))
        .await
        .unwrap()
        .unwrap()
        .entity
        .unwrap()
        .badge
        .unwrap();
    let domain = crate::teaching::ledger_key(super::super::possible_subject::NOTED_DOMAIN, &badge);
    jojobot.teachings = std::sync::Arc::new(AnotherCallWinsTheFirstNote::winning(domain));
    // The session's first-contact teaching is outside the budget and crowds a
    // suggestion out of a receipt; an earlier capture says it.
    capture_delivered(&jojobot, capture_args("person:marge", "plays go")).await;
    let batch = capture_delivered(
        &jojobot,
        CaptureArgs {
            provenance: Some("testimony".into()),
            entries: Some(
                ["call marge", "email lisa"]
                    .iter()
                    .map(|text| crate::memory::capture::EntryItem::Text(text.to_string()))
                    .collect(),
            ),
            ..capture_args("list:homer-chores", "")
        },
    )
    .await;
    let note = batch["possible_subject_note"]
        .as_str()
        .unwrap_or_else(|| panic!("the free row's note ships: {batch}"));
    assert!(note.contains("person:lisa"), "{note}");
    assert!(!note.contains("person:marge"), "{note}");
}

fn two_items_naming_one_thing_each() -> Notes {
    let mut notes = Notes::default();
    for (address, thing, domain) in [
        (
            "list:homer-chores#f1",
            "thing:the-furnace",
            "possible-subject:taken",
        ),
        (
            "list:homer-chores#f2",
            "thing:the-air-filter",
            "possible-subject:free",
        ),
    ] {
        let possible = super::super::possible_subject::PossibleSubject::of(
            "list:homer-chores",
            address,
            &[(thing, domain)],
        );
        notes.collect(possible.on_answer(Answer::new(
            serde_json::json!({"address": address}),
            Vec::new(),
        )));
    }
    notes
}

/// A teaching gate filters each native child before its note joins the batch.
#[tokio::test]
async fn a_batch_that_loses_a_row_ships_the_parts_no_one_spent() {
    let jojobot = handler();
    let caller = jojobot.caller(Some(TEST_SID)).unwrap().unwrap();
    let notes = two_items_naming_one_thing_each();
    assert!(
        jojobot
            .first_contact("possible-subject:taken", Some(&caller))
            .await
    );
    let served = jojobot
        .select_native_answer(
            notes.deliver(
                "capture",
                None,
                serde_json::json!({"list": "list:homer-chores"}),
                Vec::new(),
            ),
            &caller,
        )
        .await;
    let note = served["possible_subject_note"].as_str().expect("the note");
    assert!(note.contains("thing:the-air-filter"), "{note}");
    assert!(!note.contains("thing:the-furnace"), "{note}");
    assert!(!jojobot.untaught("possible-subject:free", &caller).await);
}

#[tokio::test]
async fn a_batch_left_naming_nothing_gives_way_to_the_hint() {
    let jojobot = handler();
    let caller = jojobot.caller(Some(TEST_SID)).unwrap().unwrap();
    let notes = two_items_naming_one_thing_each();
    for domain in ["possible-subject:taken", "possible-subject:free"] {
        assert!(jojobot.first_contact(domain, Some(&caller)).await);
    }
    let hint = crate::answer::hint_layers(
        "a hint".into(),
        crate::answer::compose::Tier::Medium,
        "recall",
    )
    .into_iter()
    .map(|layer| layer.taught_once(super::super::list_carry::PLAN_CARRY_DOMAIN))
    .collect();
    let served = jojobot
        .select_native_answer(
            notes.deliver(
                "capture",
                None,
                serde_json::json!({"list": "list:homer-chores"}),
                hint,
            ),
            &caller,
        )
        .await;
    assert!(served.get("possible_subject_note").is_none(), "{served}");
    assert_eq!(served["hint"], "a hint", "{served}");
    assert!(
        !jojobot
            .untaught(super::super::list_carry::PLAN_CARRY_DOMAIN, &caller)
            .await
    );
}

#[tokio::test]
async fn a_batch_loses_a_teaching_line_for_its_lost_domain() {
    let jojobot = handler();
    let caller = jojobot.caller(Some(TEST_SID)).unwrap().unwrap();
    let mut notes = Notes::default();
    for (domain, text) in [
        ("batch-test:taken", "taken line"),
        ("batch-test:free", "free line"),
    ] {
        notes.collect(Answer::new(
            serde_json::json!({}),
            vec![
                crate::answer::teaching_layer(
                    domain,
                    crate::answer::compose::Tier::Medium,
                    "recall",
                    text,
                )
                .taught_once(domain)
                .outside_the_budget(),
            ],
        ));
    }
    assert!(
        jojobot
            .first_contact("batch-test:taken", Some(&caller))
            .await
    );
    let served = jojobot
        .select_native_answer(
            notes.deliver(
                "capture",
                None,
                serde_json::json!({"list": "list:homer-chores"}),
                Vec::new(),
            ),
            &caller,
        )
        .await;
    assert_eq!(
        served["teaching"],
        serde_json::json!(["free line"]),
        "{served}"
    );
    assert!(!jojobot.untaught("batch-test:free", &caller).await);
}

/// Earlier omission accounts remain beside the batch's new omission account.
#[test]
fn an_items_compact_account_joins_the_batchs_account() {
    use crate::answer::compose::{Budget, Tier, compose};
    for account in [
        serde_json::json!([{"call": "recall", "layers": ["scope_note"]}]),
        serde_json::json!({"layers": ["scope_note"], "calls": "recall"}),
    ] {
        let mut notes = Notes::default();
        notes.collect(Answer::new(
            serde_json::json!({"address":"list:homer-chores#f1", "left_out":account.clone()}),
            Vec::new(),
        ));
        let answer = notes.deliver(
            "capture",
            None,
            serde_json::json!({"list":"list:homer-chores"}),
            crate::answer::hint_layers("a hint".into(), Tier::Medium, "recall"),
        );
        let served = compose(
            &answer,
            Budget {
                layers: 0,
                ceiling: 1000,
            },
            &Default::default(),
        )
        .served;
        let omissions = served["left_out"].to_string();
        assert!(
            omissions.contains("scope_note") && omissions.contains("hint"),
            "{served}"
        );
        assert!(served.get("hint").is_none(), "{served}");
    }
}
