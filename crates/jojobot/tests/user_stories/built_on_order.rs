//! "What did we build on that ruling?"
//!
//! The claims worked out from one claim sit on several things. They are served
//! oldest first, so the same history reads the same on every build.

use serde_json::{Value, json};

use super::dsl::Story;

#[tokio::test]
async fn claims_built_on_one_claim_are_served_oldest_first() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("person:lisa", "Lisa").await;
    let ruling = s.fact("person:lisa", "the pie is served warm").await;
    let subjects = [
        "thing:teapot",
        "person:milhouse",
        "thing:kettle",
        "person:nelson",
        "person:bart",
        "person:homer",
    ];
    let mut made = Vec::new();
    for subject in subjects {
        let name = subject.split_once(':').expect("kind:slug").1;
        s.add(subject, name).await;
        made.push(
            s.guess_from(subject, &format!("{name} follows the ruling"), &ruling)
                .await,
        );
    }

    let served = async |s: &super::dsl::Session| {
        let read = s
            .call("recall", json!({"built_on": ruling, "reship": true}))
            .await
            .json();
        read["built_on"]["claims"]
            .as_array()
            .unwrap_or_else(|| panic!("the claims built on it: {read}"))
            .iter()
            .map(|claim| claim["address"].clone())
            .collect::<Vec<Value>>()
    };
    assert_eq!(served(&s).await, made);

    let later = story.restarted().await;
    assert_eq!(served(&later.as_bot("bot:otto").await).await, made);
}
