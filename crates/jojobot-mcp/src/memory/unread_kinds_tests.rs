//! Receipt reads fail only after the record they describe is stored.
use super::testing::*;
use super::*;
use crate::harness::*;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

pub(super) fn blind_when(
    healthy: &Jojobot,
    landed: impl Fn(&jojobot_domain::log::claims::State) -> bool + Send + Sync + 'static,
    nth: usize,
) -> (Jojobot, Arc<AtomicUsize>) {
    let lender = healthy.reads.claims_lender().unwrap();
    let seen = Arc::new(AtomicUsize::new(0));
    let faults = Arc::new(AtomicUsize::new(0));
    let counted = faults.clone();
    let reads = healthy.reads.clone().with_read_fault(move |read| {
        if read == "kind_set" {
            let mut written = false;
            assert!(lender.lend_claims(&mut |state| written = landed(state)));
            if written && seen.fetch_add(1, Ordering::SeqCst) + 1 == nth {
                counted.fetch_add(1, Ordering::SeqCst);
                return Err(MemoryError::Store("the kinds cannot be read".into()));
            }
        }
        Ok(())
    });
    (healthy.clone().with_reads(reads), faults)
}

pub(super) fn has_claim(
    state: &jojobot_domain::log::claims::State,
    subject: &str,
    content: &str,
) -> bool {
    state.resolve(subject).is_some_and(|home| {
        state
            .active_records(home)
            .iter()
            .any(|id| state.fact(id).is_some_and(|fact| fact.content == content))
    })
}

pub(super) fn named(body: &serde_json::Value, faults: &AtomicUsize) {
    assert_eq!(
        faults.load(Ordering::SeqCst),
        1,
        "the intended kind read must fail"
    );
    assert!(
        body["reads_left"]["not_worked_out"]
            .as_array()
            .is_some_and(|left| {
                left.iter()
                    .any(|entry| entry["what"] == "receipt_kinds" && entry["read"] == "kind_set")
            }),
        "{body}"
    );
}

pub(super) fn caller() -> crate::caller::Caller {
    crate::caller::Caller {
        sid: crate::sid::Sid(TEST_RUN.into()),
        bot: EntityId("bot:otto".into()),
        card: None,
        zone: None,
        day: None,
    }
}

pub(super) async fn recorded(healthy: &Jojobot) -> (Fact, jojobot_domain::request::Recorded) {
    ensure(healthy, "thing:alpha").await;
    let told = capture_ok(healthy, capture_args("thing:alpha", "the stored claim")).await;
    let fact = healthy
        .reads
        .recall(&EntityId("thing:alpha".into()))
        .await
        .unwrap()
        .into_iter()
        .find(|fact| fact.address().to_string() == address_of(&told))
        .unwrap();
    let entity = healthy.entity_now(&fact.subject).await.unwrap();
    let recorded = jojobot_domain::request::Recorded {
        landed: serde_json::json!({"address": fact.address().to_string(), "entity": entity.badge})
            .to_string(),
        note: None,
    };
    (fact, recorded)
}

impl Jojobot {
    /// **The end of an edit, or of a section's `move`, that an earlier call began**,
    /// as the verb reaches it: through the call it opened.
    pub(super) async fn resumed_call(
        &self,
        args: &UpdateFactArgs,
        recorded: jojobot_domain::request::Recorded,
        moves: bool,
    ) -> Answer {
        let opened = self.writing("update_fact", args.sid.as_deref()).await;
        let call = Halt::split(opened)
            .unwrap()
            .unwrap_or_else(|_| panic!("a live key"));
        let outcome = match moves {
            true => self.finish_move(args, &call, recorded).await,
            false => self.finish_the_edit(args, &call, recorded).await,
        };
        Halt::settle(outcome).unwrap()
    }
}

async fn stored_content(healthy: &Jojobot, receipt: &serde_json::Value, expected: &str) {
    assert!(receipt["content"].is_null(), "{receipt}");
    assert_eq!(receipt["content_elided"], true, "{receipt}");
    assert_eq!(receipt["content_bytes"], expected.len(), "{receipt}");
    let address = FactAddress::parse(receipt["address"].as_str().expect("the receipt address"))
        .expect("an addressed claim");
    let held = healthy.reads.recall(&address.home).await.unwrap();
    let claim = held
        .iter()
        .find(|claim| claim.address() == address)
        .unwrap();
    assert_eq!(claim.content, expected);
}

#[tokio::test]
async fn unread_kinds_add_entity_first_claim() {
    let healthy = handler();
    let (blind, faults) = blind_when(
        &healthy,
        |state| state.entity(&EntityId("thing:alpha".into())).is_some(),
        1,
    );
    let args = AddEntityArgs {
        sets: Some([("colour".into(), "red".into())].into()),
        ..add_args("thing", "alpha", "Alpha")
    };
    let told = json_of(&blind.add_entity(Parameters(args)).await.unwrap());
    named(&told, &faults);
    assert_eq!(told["id"], "thing:alpha");
    assert!(told["first_claim"]["address"].is_string(), "{told}");
    assert_eq!(fields_of(&healthy, "thing:alpha").await["colour"], "red");
}

#[tokio::test]
async fn unread_kinds_capture_receipt() {
    let healthy = handler();
    ensure(&healthy, "thing:alpha").await;
    let (blind, faults) = blind_when(
        &healthy,
        |state| has_claim(state, "thing:alpha", "the stored claim"),
        1,
    );
    let told = json_of(
        &blind
            .capture(Parameters(capture_args("thing:alpha", "the stored claim")))
            .await
            .unwrap(),
    );
    named(&told, &faults);
    stored_content(&healthy, &told, "the stored claim").await;
    assert_eq!(told["subject"], "thing:alpha");
    assert!(told["address"].is_string());
}

#[tokio::test]
async fn unread_kinds_capture_entry_hint() {
    let healthy = handler();
    ensure(&healthy, "list:alpha").await;
    for handle in ["thing:alpha", "thing:beta"] {
        ensure(&healthy, handle).await;
    }
    let content = "thing:alpha and thing:beta";
    let (blind, faults) = blind_when(
        &healthy,
        move |state| has_claim(state, "list:alpha", content),
        2,
    );
    let told = json_of(
        &blind
            .capture(Parameters(capture_args("list:alpha", content)))
            .await
            .unwrap(),
    );
    named(&told, &faults);
    stored_content(&healthy, &told, content).await;
    assert_eq!(told["subject"], "list:alpha");
}

#[tokio::test]
async fn unread_kinds_update_entity_claim() {
    let healthy = handler();
    ensure(&healthy, "thing:alpha").await;
    let (blind, faults) = blind_when(
        &healthy,
        |state| {
            state.resolve("thing:alpha").is_some_and(|home| {
                state
                    .fields_served(home, &state.declared_types())
                    .get("colour")
                    .is_some_and(|colour| colour == "red")
            })
        },
        1,
    );
    let args = serde_json::from_value(
        serde_json::json!({"handle":"thing:alpha", "sets":{"colour":"red"}, "sid":TEST_SID}),
    )
    .unwrap();
    let told = json_of(&blind.update_entity(Parameters(args)).await.unwrap());
    named(&told, &faults);
    assert_eq!(told["id"], "thing:alpha");
    assert!(told["claim"]["address"].is_string(), "{told}");
    assert_eq!(fields_of(&healthy, "thing:alpha").await["colour"], "red");
}

#[tokio::test]
async fn unread_kinds_update_fact_receipt() {
    let healthy = handler();
    let (fact, _) = recorded(&healthy).await;
    let (blind, faults) = blind_when(
        &healthy,
        |state| has_claim(state, "thing:alpha", "the edited claim"),
        1,
    );
    let told = json_of(
        &blind
            .update_fact(Parameters(super::update_fact::UpdateFactArgs {
                content: Some("the edited claim".into()),
                provenance: Some("inference".into()),
                ..update_args(&fact.address().to_string())
            }))
            .await
            .unwrap(),
    );
    named(&told, &faults);
    stored_content(&healthy, &told, "the edited claim").await;
    assert_eq!(told["address"], fact.address().to_string());
}

#[tokio::test]
async fn unread_kinds_unknown_bot_orientation() {
    let healthy = handler();
    let (blind, faults) = blind_when(&healthy, |_| true, 1);
    let args = serde_json::from_value(serde_json::json!({"bot":"bot:omega"})).unwrap();
    let told = json_of(&blind.start_here(Parameters(args)).await.unwrap());
    named(&told, &faults);
    assert_eq!(told["refusal_code"], "BootingUnknown");
    assert_eq!(told["wrote"], false);
    assert_eq!(told["attempted"], "bot:omega");
}

pub(super) fn same_fields(told: &serde_json::Value, well: serde_json::Value) {
    let mut rest = told.clone();
    rest.as_object_mut().unwrap().remove("reads_left");
    assert_eq!(rest, well);
}
