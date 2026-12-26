use crate::harness::handler;
use crate::harness::with_args;
use crate::memory::testing::*;
use serde_json::json;

#[tokio::test]
async fn a_write_receipt_offers_no_unlocks() {
    let jojobot = handler();
    ensure(&jojobot, "thing:kettle").await;
    capture_ok(
        &jojobot,
        capture_args("thing:kettle", "keeps the water hot"),
    )
    .await;
    jojobot
        .call(
            "add_entity",
            with_args(
                add_args("rhythm", "rhythm:descale", "Descale"),
                json!({"parent": "thing:kettle"}),
            ),
        )
        .await
        .unwrap();
    let receipt = capture_ok(
        &jojobot,
        with_args(
            capture_args("rhythm:descale", "runs weekly"),
            json!({"sets": {"cadence_days": "7", "advances_from": "check_in_date"}}),
        ),
    )
    .await;
    assert!(receipt.get("unlocks").is_none(), "{receipt}");
}
