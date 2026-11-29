//! A write records its data without offering more keys to write.
use super::dsl::Story;
use serde_json::json;

#[tokio::test]
async fn write_receipts_offer_no_unlocks() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.past_first_contact().await;
    s.add("thing:the-air-filter", "The air filter").await;
    s.add_under(
        "thing:the-air-filter",
        "rhythm:swap-the-air-filter",
        "Filter change",
    )
    .await;
    let receipt = s.call("capture", json!({
        "subject": "rhythm:swap-the-air-filter", "content": "runs quarterly",
        "provenance": "testimony", "sets": {"cadence_days": "90", "advances_from": "check_in_date"}
    })).await;
    assert!(receipt.json().get("unlocks").is_none(), "{}", receipt.raw());
    let address = receipt.field("address");
    let edited = s
        .call(
            "update_fact",
            json!({"address": address, "content": "runs every quarter"}),
        )
        .await;
    assert!(edited.json().get("unlocks").is_none(), "{}", edited.raw());
    let read = s
        .call("recall", json!({"subject": "rhythm:swap-the-air-filter"}))
        .await;
    assert_eq!(read.json()["objects"][0]["fields"]["cadence_days"], "90");
}
