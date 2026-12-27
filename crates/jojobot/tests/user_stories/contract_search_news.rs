//! **A search page that held news pushes past the ceiling.** A size limit, not
//! a story: the news is charged to the page, the last hits leave it, and every
//! count beside the hits follows the ones that stayed.

use serde_json::{Value, json};

use super::dsl::Story;

fn hits(body: &Value) -> &Vec<Value> {
    body["results"].as_array().expect("results")
}

#[tokio::test]
async fn news_that_pushes_a_hit_off_a_search_page_takes_its_counts_with_it() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:gamma", "Gamma").await;
    let sender = story.as_bot("bot:gamma").await;
    s.add("person:homer", "Homer").await;
    let mut written = Vec::new();
    for n in 0..100 {
        let address = s
            .call(
                "capture",
                json!({"subject": "person:homer",
                    "content": format!("shipment {n:03} {}", "k".repeat(600)),
                    "details": "crated", "provenance": "testimony"}),
            )
            .await
            .field("address");
        written.push(address);
    }
    // Every claim is held, those the search page will not reach included.
    let mut offset = 0;
    loop {
        let part = s
            .call(
                "recall",
                json!({"subject": "person:homer", "facts": true, "reship": true,
                       "offset": offset}),
            )
            .await
            .json();
        match part["not_shown"]["offset"].as_u64() {
            Some(next) => offset = next,
            None => break,
        }
    }
    let args = json!({"query": "shipment", "limit": 100, "clock": "happened_at",
                      "reship": true});
    s.call("search", args.clone()).await;
    let quiet = s.call("search", args.clone()).await.json();
    let quiet_shown = hits(&quiet).len();

    // Claims off the page, on the person the page names: a search tells news
    // about those, and their hits were never going to be served.
    let on_page: Vec<&str> = hits(&quiet)
        .iter()
        .filter_map(|hit| hit["address"].as_str())
        .collect();
    let gone_elsewhere: Vec<&String> = written
        .iter()
        .filter(|address| !on_page.contains(&address.as_str()))
        .take(30)
        .collect();
    assert_eq!(gone_elsewhere.len(), 30, "{on_page:?}");
    for address in &gone_elsewhere {
        sender.retract(address, "it was another shipment").await;
    }
    let (told, size) = s.answer_and_size("search", args.clone()).await;

    let news = told["held_changed"].as_array().expect("held news");
    assert!(
        news.iter().all(|one| one["claim"] == "archived"
            && gone_elsewhere
                .iter()
                .any(|address| one["address"] == **address)),
        "{told}"
    );
    assert_eq!(news.len(), gone_elsewhere.len(), "{told}");
    assert!(size <= jojobot_domain::text::ANSWER_CEILING, "{size}");
    let shown = hits(&told).len();
    assert!(shown > 0 && shown < quiet_shown, "{shown} of {quiet_shown}");
    assert_eq!(told["not_shown"]["offset"], shown, "{told}");
    let count = |body: &Value, at: &str| body.pointer(at).and_then(Value::as_u64);
    let gone = (quiet_shown - shown) as u64;
    for (at, moved) in [
        (
            "/not_shown/count",
            count(&quiet, "/not_shown/count").map(|n| n + gone),
        ),
        (
            "/rank_fallbacks",
            count(&quiet, "/rank_fallbacks").map(|n| n - gone),
        ),
        (
            "/details_left_out/count",
            count(&quiet, "/details_left_out/count").map(|n| n - gone),
        ),
    ] {
        assert!(moved.is_some(), "{at}: {quiet}");
        assert_eq!(count(&told, at), moved, "{at}: {told}");
    }

    let mut next = args;
    next["offset"] = shown.into();
    let rest = s.call("search", next).await.json();
    assert_eq!(
        hits(&rest)[0]["address"],
        hits(&quiet)[shown]["address"],
        "the hit pushed out is the first of the next page"
    );
}
