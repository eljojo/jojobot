//! Compare the served reads of a run after its bot merges into another.

use serde_json::json;

use super::dsl::Story;

#[tokio::test]
async fn two_answers_survivor_reads_the_folded_run_consistently() {
    let story = Story::begin_pretending_it_is("bot:otto", "2026-10-07").await;
    let s = story.session().await;
    s.add("bot:lisa", "Lisa").await;
    s.add("bot:marge", "Marge").await;
    s.add("bot:delta", "Delta").await;
    let folded = story.as_bot("bot:lisa").await;
    folded
        .call("journal", json!({"focus": "soldering", "entry": "working"}))
        .await;
    let survivor = story.as_bot("bot:marge").await;
    survivor.journal("working").await;
    let unrelated = story.as_bot("bot:delta").await;
    unrelated.journal("working").await;
    let recall = |parent: Option<&str>| {
        let mut ask = json!({"kind": "session", "reship": true});
        if let Some(parent) = parent {
            ask["parent"] = json!(parent);
        }
        ask
    };
    // Its run is one more run withheld once it has written, so it writes before the first count.
    let head = story.as_bot("bot:assistant").await;
    head.journal("working").await;
    let before = survivor.call("recall", recall(None)).await.json();
    head.merge_entities("bot:lisa", "bot:marge", "one bot, two records", None)
        .await;

    let all = survivor.call("recall", recall(None)).await.json();
    let own = survivor
        .call("recall", recall(Some("bot:marge")))
        .await
        .json();
    let other = survivor
        .call("recall", recall(Some("bot:delta")))
        .await
        .json();
    let inherited = format!("session:{}", folded.run());
    let hidden = format!("session:{}", unrelated.run());
    for answer in [&all, &own] {
        let rows = answer["objects"].as_array().unwrap();
        assert!(rows.iter().any(|row| row["id"] == inherited), "{answer}");
        assert!(!rows.iter().any(|row| row["id"] == hidden), "{answer}");
    }
    assert_eq!(
        (all["withheld"].as_u64(), own["withheld"].as_u64()),
        (Some(before["withheld"].as_u64().unwrap() - 1), Some(0)),
        "the inherited run is visible and leaves the withheld count: {all}\n{own}"
    );
    assert_eq!(other["withheld"], 1, "{other}");
    assert_eq!(other["objects"], json!([]), "{other}");

    let list = survivor.call("list_runs", json!({})).await.json();
    let page = story.page("bot:marge").await.section("sessions");
    let search = survivor
        .call("search", json!({"query": "soldering"}))
        .await
        .json();
    let later = story.restarted_pretending_it_is("2026-10-08").await;
    let (pickup, resumed) = later
        .call_either(
            "start_here",
            json!({
                "bot": "marge", "brief": true, "resume": folded.run()
            }),
        )
        .await;

    let listed = |name: &str| {
        list["runs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|run| run["run"] == name)
    };
    assert!(listed(survivor.run()), "{list}");
    page.says(survivor.run());
    let seen = [
        listed(folded.run()),
        page.raw().contains(folded.run()),
        search["results"].as_array().is_some_and(|hits| {
            hits.iter()
                .any(|hit| hit["hit"] == "session" && hit["session"] == folded.run())
        }),
        resumed
            .as_ref()
            .is_some_and(|run| run.run() == folded.run()),
    ];
    assert!(
        seen.iter().all(|answer| *answer),
        "list_runs, board, search, pick-up: {seen:?}\nlist: {list}\nsearch: {search}\npick-up: {}",
        pickup.raw()
    );
}
