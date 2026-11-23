//! **A verb that reads through the Reads handle answers a State that cannot answer**
//! as the verb always answered a failed read, and answers a text edit on a merged or
//! supplied home as the store did.

use super::testing::*;
use super::update_fact::UpdateFactArgs;
use super::*;
use crate::harness::*;
use rmcp::handler::server::wrapper::Parameters;

const WORDS: &str = "first paragraph\n\nsecond paragraph has a typo in it\n\nthird paragraph";

fn typo_fix(address: &str) -> UpdateFactArgs {
    UpdateFactArgs {
        provenance: Some("inference".into()),
        find: Some("a typo".into()),
        replace: Some("a fix".into()),
        field: Some("details".into()),
        ..update_args(address)
    }
}

async fn claim_on(jojobot: &Jojobot, handle: &str) -> String {
    ensure(jojobot, handle).await;
    let claim = capture_ok(
        jojobot,
        CaptureArgs {
            details: Some(WORDS.into()),
            provenance: Some("inference".into()),
            ..capture_args(handle, "a line")
        },
    )
    .await;
    claim["address"].as_str().expect("an address").to_string()
}

/// **A text edit aimed at the address a merged-away thing had reaches the claim the
/// merge moved**: the edit lands on the survivor's claim.
#[tokio::test]
async fn a_text_edit_at_a_merged_away_address_lands_on_the_moved_claim() {
    let jojobot = handler_with_mentions();
    writing_as(&jojobot);
    ensure(&jojobot, "topic:pegs").await;
    let address = claim_on(&jojobot, "topic:tarps").await;
    jojobot
        .merge_entities(Parameters(crate::memory::merge_entities::MergeArgs {
            request_id: None,
            duplicate: "topic:tarps".into(),
            survivor: "topic:pegs".into(),
            reason: None,
            recorded_at: None,
            sid: Some(TEST_SID.into()),
        }))
        .await
        .expect("the merge answers");

    let edited = json_of(
        &jojobot
            .update_fact(Parameters(typo_fix(&address)))
            .await
            .expect("an answer"),
    );
    assert_ne!(edited["status"], "blocked", "{edited}");
    let survivor = jojobot
        .reads
        .recall(&EntityId("topic:pegs".into()))
        .await
        .expect("readable");
    assert!(
        survivor
            .iter()
            .any(|fact| fact.details.as_deref() == Some(&WORDS.replace("a typo", "a fix"))),
        "the survivor's claim holds the edited details: {survivor:?}"
    );
}

/// **A text edit on a claim written on a record the build supplies is answered**, as
/// the claim on any other record is.
#[tokio::test]
async fn a_text_edit_on_a_claim_of_a_supplied_record_is_answered() {
    let store = InMemoryMemory::seeded().knowing(crate::provisions());
    let jojobot = handler_over_mentions(Arc::new(store));
    writing_as(&jojobot);
    let address = {
        let claim = capture_ok(
            &jojobot,
            CaptureArgs {
                details: Some(WORDS.into()),
                provenance: Some("inference".into()),
                ..capture_args("view:colleagues", "a line")
            },
        )
        .await;
        claim["address"].as_str().expect("an address").to_string()
    };
    let edited = json_of(
        &jojobot
            .update_fact(Parameters(typo_fix(&address)))
            .await
            .expect("an answer"),
    );
    assert_ne!(edited["status"], "blocked", "{edited}");
    let held = jojobot
        .reads
        .recall(&EntityId("view:colleagues".into()))
        .await
        .expect("readable");
    assert!(
        held.iter()
            .any(|fact| fact.details.as_deref() == Some(&WORDS.replace("a typo", "a fix"))),
        "the claim holds the edited details: {held:?}"
    );
}

/// **A text edit whose claim history cannot be read is refused and writes nothing.**
#[tokio::test]
async fn a_text_edit_whose_claim_cannot_be_read_is_refused_and_writes_nothing() {
    let store = Arc::new(InMemoryMemory::seeded());
    let healthy = handler_over_mentions(store.clone());
    writing_as(&healthy);
    let address = claim_on(&healthy, "person:alpha").await;
    let blind = handler_over_mentions(store).with_reads(blind_reads(&healthy));
    writing_as(&blind);
    let refused = blind
        .update_fact(Parameters(typo_fix(&address)))
        .await
        .expect_err("a read that failed is an error, not a write");
    let data = refused.data.expect("the refusal says who fixes it");
    assert_eq!(data["fix_by"], "retry", "{data}");
    let held = healthy
        .reads
        .recall(&EntityId("person:alpha".into()))
        .await
        .expect("readable");
    assert!(
        held.iter()
            .all(|fact| fact.details.as_deref() == Some(WORDS)),
        "nothing was written: {held:?}"
    );
}

/// **The roster a write resolves its mentions against is the same set whether the
/// store or the State is asked.** Both are built by one function from one read of
/// names, so a handle one names the other names.
#[tokio::test]
async fn the_reads_roster_and_the_store_roster_name_the_same_things() {
    use jojobot_domain::memory::mention::{roster_for, roster_for_reads};
    let inner = Arc::new(InMemoryMemory::seeded());
    let jojobot = handler_over(inner.clone());
    ensure(&jojobot, "person:alpha").await;
    ensure(&jojobot, "topic:tarps").await;
    let texts = ["see @person:alpha and @topic:tarps", "and @topic:flea"];
    let ids = |roster: jojobot_domain::memory::mention::Roster| {
        let mut ids: Vec<String> = roster.known.iter().map(|e| e.id.0.clone()).collect();
        ids.sort();
        ids
    };
    let by_store = ids(roster_for(&*inner, &texts)
        .await
        .expect("the store answers"));
    let by_reads = ids(roster_for_reads(&jojobot.reads, &texts)
        .await
        .expect("the State answers"));
    assert!(
        by_store.iter().any(|id| id == "topic:tarps"),
        "the roster names what exists: {by_store:?}"
    );
    assert_eq!(by_reads, by_store);
}

/// **The target of a cut edit is found over a State that answers and named as unreadable
/// over one that cannot**: the owner on the receipt is a private badge, and only a read
/// of the things turns it back into the thing.
#[tokio::test]
async fn the_target_of_a_cut_edit_is_found_only_by_a_state_that_answers() {
    let store = Arc::new(InMemoryMemory::seeded());
    let healthy = handler_over_mentions(store.clone());
    writing_as(&healthy);
    let captured = capture_ok(&healthy, capture_args("work:handcart", "the cart is due")).await;
    let address = captured["address"].as_str().expect("the claim address");
    let entity = healthy
        .entity_now(&EntityId("work:handcart".into()))
        .await
        .expect("the thing reads");
    let recorded = jojobot_domain::request::Recorded {
        landed: serde_json::json!({"address": address, "entity": entity.badge}).to_string(),
        note: None,
    };
    let (found, _) = healthy
        .recorded_claim_target(&recorded)
        .await
        .expect("a State that answers finds the thing");
    assert_eq!(found.id.as_str(), "work:handcart");

    let blind = handler_over_mentions(store).with_reads(blind_reads(&healthy));
    let refused = blind
        .recorded_claim_target(&recorded)
        .await
        .expect_err("a State that cannot answer finds nothing");
    assert!(
        !refused.is_empty() && refused != crate::request::LEGACY_RECEIPT_REPAIR,
        "the refusal says the thing cannot be read, not that the receipt is old: {refused}"
    );
}
