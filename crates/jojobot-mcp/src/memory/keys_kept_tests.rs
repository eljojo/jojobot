//! A receipt lists settings that reached the thing without listing the claim's own fields.

use super::testing::*;
use crate::harness::with_args;
use serde_json::json;

/// A claim field stays on the claim while its setting reaches the thing.
#[tokio::test]
async fn a_receipt_lists_only_the_settings_that_reached_the_thing() {
    let (healthy, _) = healthy_and_down(Down::Nothing);
    ensure(&healthy, "person:homer").await;
    let write = || {
        with_args(
            capture_args("person:homer", "homer likes donuts"),
            json!({"fields": {"mood": "glad"},"sets": {"favourite": "donuts"}}),
        )
    };

    let told = capture_ok(&healthy, write()).await;
    assert!(told.get("reads_left").is_none(), "{told}");
    assert_eq!(
        told["reached_the_thing"],
        serde_json::json!(["favourite"]),
        "the setting reached the thing, and the receipt lists it: {told}"
    );
    assert!(
        told["postcondition"]
            .as_str()
            .unwrap_or_default()
            .contains("favourite"),
        "the setting reached the thing: {told}"
    );
}
