//! "I only noted it as a detail of another thing. Can I still find it by that link?"

use super::dsl::*;
use serde_json::json;

/// The addresses a search by a link to `object` finds, with and without words.
async fn linked(s: &Session, object: &str) -> [Vec<String>; 4] {
    let mut found = Vec::new();
    for (query, shape) in [
        (None, None),
        (Some("dirigible"), None),
        (Some("dirigible"), Some("connection")),
        (Some("dirigible"), Some("about")),
    ] {
        let mut edge = json!({ "object": object });
        if let Some(shape) = shape {
            edge["shape"] = shape.into();
        }
        let mut args = json!({ "edge": edge, "reship": true });
        if let Some(query) = query {
            args["query"] = query.into();
        }
        let answer = s.call("search", args).await.json();
        let hits = answer["results"].as_array().cloned().unwrap_or_default();
        found.push(
            hits.iter()
                .filter_map(|hit| hit["address"].as_str().map(str::to_string))
                .collect(),
        );
    }
    found.try_into().unwrap()
}

/// **A claim that holds a link only in a field is found by that link**, under the name the thing
/// has now: after a rename and after a merge. Such a link is a connection and no other shape.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_claim_linked_only_by_a_field_is_found_by_that_link() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    for name in ["person:milhouse", "pet:sigma", "pet:theta"] {
        s.add(name, name.split(':').nth(1).unwrap()).await;
    }
    for (bag, says) in [("fields", "one dirigible"), ("sets", "two dirigible")] {
        s.call(
            "capture",
            json!({"subject":"person:milhouse","content":says, bag:{"walks":"pet:sigma"}}),
        )
        .await;
    }
    let both = ["person:milhouse#f1", "person:milhouse#f2"]
        .map(str::to_string)
        .to_vec();
    let found = [both.clone(), both.clone(), both, Vec::new()];
    let none = [const { Vec::<String>::new() }; 4];
    assert_eq!(linked(&s, "pet:sigma").await, found);
    s.call(
        "rename_entity",
        json!({"handle":"pet:sigma","to":"pet:omega"}),
    )
    .await;
    assert_eq!(linked(&s, "pet:omega").await, found);
    assert_eq!(linked(&s, "pet:sigma").await, none);
    s.call(
        "merge_entities",
        json!({"duplicate":"pet:omega","survivor":"pet:theta"}),
    )
    .await;
    assert_eq!(linked(&s, "pet:theta").await, found);
}
