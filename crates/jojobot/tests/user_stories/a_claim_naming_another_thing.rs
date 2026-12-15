//! "I told my assistant the furnace's service is due in March, and it filed
//! that under the company that services it. Does anything tell it the furnace
//! is a place the claim could belong?"
//!
//! The write is never refused: the claim may be exactly where it belongs. The
//! receipt of a claim whose words say another known thing's whole name or
//! alias says so and names the route that moves a claim.

use serde_json::json;

use super::dsl::Story;

#[tokio::test]
async fn a_receipt_names_another_known_thing_the_claims_words_name() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.past_first_contact().await;
    s.add("thing:the-furnace", "The furnace").await;
    s.add("org:mr-plow", "Mr. Plow").await;

    // The furnace is named in the words, and the claim is filed on the company.
    let filed = s
        .call(
            "capture",
            json!({
                "subject": "org:mr-plow",
                "content": "The furnace's service is due in March",
                "provenance": "testimony",
            }),
        )
        .await
        .json();
    let address = filed["address"].as_str().expect("the claim's address");
    let note = filed["possible_subject_note"]
        .as_str()
        .unwrap_or_else(|| panic!("the receipt names the furnace: {filed}"));
    assert!(note.contains("thing:the-furnace"), "{note}");
    assert!(
        note.contains(address),
        "the note names the claim to move: {note}"
    );
}
