//! **A batch's receipt carries every note its items earned** (rules 130, 598).
//!
//! The items of a batch are written by the one path a single entry is written
//! by, so a note that path can put on a receipt is a note the batch carries.

use super::*;
use crate::harness::with_args;
use crate::harness::*;
use crate::memory::possible_subject::PossibleSubject;
use crate::memory::testing::*;
use serde_json::json;

async fn capture_delivered(jojobot: &Jojobot, args: serde_json::Value) -> serde_json::Value {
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

/// Two entries, each naming its own thing in words, under one `sets`.
async fn batch_naming_two_things(jojobot: &Jojobot) -> serde_json::Value {
    capture_delivered(
        jojobot,
        with_args(
            capture_args("list:homer-chores", ""),
            json!({"provenance": "testimony","sets": {"runs_out": "2027-03-01"},"entries": ([
                    "The furnace's service is due in March",
                    "The kettle is descaled in March",
                ]
                .into_iter()
                .map(|text| text.to_string())
                .collect::<Vec<_>>())}),
        ),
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
        served.teachings(),
        seeded_registry(),
    );
    ensure(&jojobot, "list:homer-chores").await;
    ensure(&jojobot, "person:marge").await;
    ensure(&jojobot, "person:lisa").await;
    let badge = jojobot
        .reads
        .scan_entity(&EntityId::person("person:marge"))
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
        with_args(
            capture_args("list:homer-chores", ""),
            json!({"provenance": "testimony","entries": (["call marge", "email lisa"]
                    .iter()
                    .map(|text| text.to_string())
                    .collect::<Vec<_>>())}),
        ),
    )
    .await;
    let note = batch["possible_subject_note"]
        .as_str()
        .unwrap_or_else(|| panic!("the free row's note ships: {batch}"));
    assert!(note.contains("person:lisa"), "{note}");
    assert!(!note.contains("person:marge"), "{note}");
}

fn two_items_naming_one_thing_each() -> Vec<PossibleSubject> {
    let items = [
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
    ];
    let named = |(address, thing, domain)| {
        PossibleSubject::of("list:homer-chores", address, &[(thing, domain)])
    };
    items.into_iter().map(named).collect()
}

/// **A thing two items name is named once.**
#[tokio::test]
async fn a_batch_names_a_thing_once_however_many_items_name_it() {
    let jojobot = handler();
    let caller = jojobot.caller(Some(TEST_SID)).unwrap().unwrap();
    let first = two_items_naming_one_thing_each().remove(0);
    let answer = Answer::new(json!({"list": "list:homer-chores"}), Vec::new());
    let answer = PossibleSubject::told(vec![first.clone(), first], answer);
    let served = jojobot.select_native_answer(answer, &caller).await;
    let note = served["possible_subject_note"].as_str().expect("the note");
    assert_eq!(
        note.matches("also name thing:the-furnace").count(),
        1,
        "{note}"
    );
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
            PossibleSubject::told(
                notes,
                Answer::new(json!({"list": "list:homer-chores"}), Vec::new()),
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
            PossibleSubject::told(
                notes,
                Answer::new(json!({"list": "list:homer-chores"}), hint),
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
