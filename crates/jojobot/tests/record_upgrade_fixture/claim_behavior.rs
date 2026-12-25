//! What the deployed build answers about a claim it rewrote twice: the claim's
//! writes, and the writes of the key it sets. The upgrade gate asks this build
//! the same reads.
use super::RecordingSurface;
use serde_json::{Value, json};

const THING: &str = "thing:omicron";
const KEY: &str = "fixture_shelf";

pub(super) async fn record(surface: &RecordingSurface, sid: &str) -> Value {
    surface
        .must(
            "add_entity",
            json!({"kind": "thing", "handle": "omicron",
                   "name": "A Rewritten Kettle", "source": "test", "sid": sid}),
        )
        .await
        .expect("the thing of the rewritten claim is added");
    let captured = surface
        .must(
            "capture",
            json!({"subject": THING, "content": "the kettle sits on shelf 1",
                   "sets": {KEY: "1"}, "sid": sid}),
        )
        .await
        .expect("the claim to rewrite is captured");
    let address = &captured["address"];
    for shelf in ["2", "3"] {
        surface
            .must(
                "update_fact",
                json!({"address": address, "content": format!("the kettle sits on shelf {shelf}"),
                       "sets": {KEY: shelf}, "sid": sid}),
            )
            .await
            .expect("the claim is rewritten");
    }
    let mut reads = Vec::new();
    for (args, part) in [
        (
            json!({"history_record": address, "details": true}),
            "record_history",
        ),
        (json!({"subject": THING, "history": KEY}), "history"),
    ] {
        let mut asked = args.clone();
        asked["sid"] = sid.into();
        let answer = surface
            .must("recall", asked)
            .await
            .expect("the history reads");
        let held = &answer["objects"][0][part];
        assert_eq!(held["count"], 3, "a capture and two rewrites: {answer}");
        reads.push(json!({"args": args, "part": part, "answer": held}));
    }
    json!({"reads": reads})
}
