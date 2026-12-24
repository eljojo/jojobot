//! A recall of a card number that no work item is named for names the work item
//! that holds the number.

use serde_json::json;

use super::dsl::Story;

#[tokio::test]
async fn a_missed_card_number_names_the_work_item_that_holds_it() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("work:q-reference-link-rule", "Reference link rule")
        .await;
    s.add("person:milhouse", "Milhouse").await;
    s.add("work:q-2743", "Nearby numbered work").await;
    for subject in ["work:q-reference-link-rule", "person:milhouse"] {
        s.call(
            "capture",
            json!({"subject":subject, "content":"numbered card", "sets":{"card":"2742"}}),
        )
        .await;
    }
    let refused = s
        .refused("recall", json!({"subject":"work:q-2742"}))
        .await
        .json();
    assert_eq!(
        refused["candidates"][0]["handle"], "work:q-reference-link-rule",
        "{refused}"
    );
    assert_eq!(refused["candidates"][0]["reason"], "card-number");
    assert!(
        refused["candidates"]
            .as_array()
            .expect("candidates")
            .iter()
            .any(|candidate| candidate["handle"] == "work:q-2743"),
        "{refused}"
    );
    let advice = refused["how_to_proceed"].as_str().expect("a way forward");
    assert!(
        advice
            .split('.')
            .any(|line| line.contains("work:q-reference-link-rule") && line.contains("2742")),
        "{refused}"
    );
    let found = s
        .call(
            "recall",
            json!({"subject":refused["candidates"][0]["handle"]}),
        )
        .await
        .json();
    assert_eq!(found["objects"][0]["fields"]["card"], "2742", "{found}");
}
