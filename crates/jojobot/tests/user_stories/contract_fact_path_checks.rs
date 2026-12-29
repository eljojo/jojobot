//! **What a write of records keeps, asked from outside**: who counts as having
//! filled a thing, what a write sent again answers, what a moved section reads
//! as, what two callers leave in one list, and what a key rewrite leaves alone.

use serde_json::{Value, json};

use super::dsl::{Session, Story};

const THREAD: &str = "thread:alpha";

/// A record that bounds the thread at five records.
fn a_record_ceiling() -> Value {
    json!({
        "subject": THREAD, "content": "how many records it holds",
        "sets": {"record_capacity": "5"},
    })
}

/// Each of `placed` is a bot, its name and its manager, and there is a thread
/// nobody has written on.
async fn bots_in_the_chart(placed: &[(&str, &str, &str)]) -> (Story, Session) {
    let (story, root) = Story::begin_with_session("bot:otto").await;
    for (bot, name) in [("bot:sigma", "Sigma"), ("bot:kappa", "Kappa")] {
        root.add(bot, name).await;
    }
    // Only the assistant places a bot in the chart.
    let assistant = story.as_bot("bot:assistant").await;
    for &(bot, name, manager) in placed {
        root.add(bot, name).await;
        assistant
            .call(
                "update_entity",
                json!({"handle": bot, "sets": {"reports_to": manager}}),
            )
            .await;
    }
    root.add(THREAD, "Alpha").await;
    (story, root)
}

const GAMMA: (&str, &str, &str) = ("bot:gamma", "Gamma", "bot:sigma");
const OMEGA: (&str, &str, &str) = ("bot:omega", "Omega", "bot:kappa");

/// **A record filed under the run of a bot, naming no bot itself, makes that bot
/// a writer of the thing**: the bot may not raise the thing's record ceiling and
/// its manager may.
#[tokio::test]
async fn an_old_record_of_a_bots_run_counts_the_bot_as_a_writer() {
    let (story, _root) = bots_in_the_chart(&[GAMMA, OMEGA]).await;
    let gamma = story.as_bot("bot:gamma").await;
    gamma.call("journal", json!({"entry": "filing"})).await;
    story
        .claim_filed_under_run(THREAD, "a record of gamma's run", gamma.run(), None)
        .await;

    gamma
        .refused("capture", a_record_ceiling())
        .await
        .says("record_capacity");
    let sigma = story.as_bot("bot:sigma").await;
    sigma.call("capture", a_record_ceiling()).await;
}

/// **A record filed under a run no session answers to still names the bot the
/// write recorded.**
#[tokio::test]
async fn a_record_under_a_run_with_no_session_names_the_bot_that_filed_it() {
    let (story, _root) = bots_in_the_chart(&[GAMMA, OMEGA]).await;
    story
        .claim_filed_under_run(
            THREAD,
            "a record gamma filed",
            "no-such-run",
            Some("bot:gamma"),
        )
        .await;

    let gamma = story.as_bot("bot:gamma").await;
    gamma
        .refused("capture", a_record_ceiling())
        .await
        .says("record_capacity");
    let sigma = story.as_bot("bot:sigma").await;
    sigma.call("capture", a_record_ceiling()).await;
}

/// **A record filed under the run of a bot that was folded into another counts
/// the survivor as its writer**: the survivor's manager may raise the ceiling
/// after the fold, and may not before it.
#[tokio::test]
async fn a_record_of_a_folded_bots_run_names_the_survivor() {
    // Gamma is in no chart, so the fold carries no place in it to the survivor.
    let (story, root) = bots_in_the_chart(&[OMEGA]).await;
    root.add("bot:gamma", "Gamma").await;
    let gamma = story.as_bot("bot:gamma").await;
    gamma.call("journal", json!({"entry": "filing"})).await;
    story
        .claim_filed_under_run(THREAD, "a record of gamma's run", gamma.run(), None)
        .await;
    let kappa = story.as_bot("bot:kappa").await;
    kappa
        .refused("capture", a_record_ceiling())
        .await
        .says("record_capacity");

    story
        .as_bot("bot:assistant")
        .await
        .call(
            "merge_entities",
            json!({"duplicate": "bot:gamma", "survivor": "bot:omega"}),
        )
        .await;

    kappa.call("capture", a_record_ceiling()).await;
}

/// **A batch sent again after its receipt was lost answers every outcome** the
/// first answer gave, and writes nothing twice.
#[tokio::test]
async fn a_batch_sent_again_answers_every_outcome() {
    let (_story, s) = Story::begin_with_session("bot:gamma").await;
    s.add("list:packing", "Packing").await;
    let batch = json!({
        "subject": "list:packing", "provenance": "testimony", "request_id": "batch-1",
        "entries": ["tent", "stove", "axe"],
    });

    let first = s.call("capture", batch.clone()).await.json();
    let again = s.call("capture", batch).await.json();

    assert_eq!(again["repeat"], true, "{again}");
    assert_eq!(
        first["entries"].as_array().map(Vec::len),
        Some(3),
        "{first}"
    );
    assert_eq!(again["entries"], first["entries"], "{again}");
    assert_eq!(again["count"], first["count"], "{again}");
    assert_eq!(contents(&s, "list:packing").await, ["tent", "stove", "axe"]);
}

/// The words of every entry of a list, in the order the list is read.
async fn contents(s: &Session, list: &str) -> Vec<String> {
    let read = s.call("recall", json!({"subject": list})).await.json();
    read["objects"][0]["entries"]
        .as_array()
        .unwrap_or_else(|| panic!("the list holds entries: {read}"))
        .iter()
        .map(|entry| {
            entry["text"]
                .as_str()
                .unwrap_or_else(|| panic!("an entry has text: {read}"))
                .to_string()
        })
        .collect()
}

/// **A section moved past the one right behind it changes that section's two
/// edges in one call**, and both stay: the page reads with each section whole and
/// one blank line between each two.
#[tokio::test]
async fn a_section_moved_past_its_neighbour_keeps_both_edges() {
    let (_story, s) = Story::begin_with_session("bot:gamma").await;
    s.add("document:homer", "Fryer manual").await;
    s.call(
        "put_document",
        json!({
            "document": "document:homer",
            "markdown": "# A\n\nalpha.\n\n# B\n\nbeta.\n\n# C\n\ngamma.\n",
        }),
    )
    .await;
    let held = s.recall("document:homer").await.json();
    let address_of = |heading: &str| {
        held["objects"][0]["facts"]
            .as_array()
            .and_then(|facts| facts.iter().find(|fact| fact["content"] == heading))
            .and_then(|fact| fact["address"].as_str())
            .unwrap_or_else(|| panic!("no section {heading}: {held}"))
            .to_string()
    };

    s.call(
        "update_fact",
        json!({"address": address_of("# A"), "after": address_of("# B")}),
    )
    .await;

    let read = s
        .call("read_document", json!({"document": "document:homer"}))
        .await
        .json();
    assert_eq!(
        read["markdown"], "# B\n\nbeta.\n\n# A\n\nalpha.\n\n# C\n\ngamma.\n",
        "{read}"
    );
}

/// **Two calls that add entries to one list at once each keep their order**, and
/// neither lands inside the other.
#[tokio::test]
async fn two_calls_at_once_keep_their_order_in_one_list() {
    let (story, one) = Story::begin_with_session("bot:gamma").await;
    one.add("bot:omega", "Omega").await;
    one.add("list:packing", "Packing").await;
    let two = story.as_bot("bot:omega").await;
    let batch = |entries: [&str; 3]| json!({"subject": "list:packing", "provenance": "testimony", "entries": entries});

    tokio::join!(
        one.call("capture", batch(["alpha", "beta", "gamma"])),
        two.call("capture", batch(["delta", "epsilon", "zeta"])),
    );

    let read = contents(&one, "list:packing").await;
    let either = [
        ["alpha", "beta", "gamma", "delta", "epsilon", "zeta"],
        ["delta", "epsilon", "zeta", "alpha", "beta", "gamma"],
    ];
    assert!(either.iter().any(|order| read == *order), "{read:?}");
}

/// How many times the claim at `address` was written.
async fn writes_of(s: &Session, address: &str) -> usize {
    let read = s
        .call("recall", json!({"history_record": address}))
        .await
        .json();
    read["objects"][0]["record_history"]["writes"]
        .as_array()
        .unwrap_or_else(|| panic!("the claim has a history: {read}"))
        .len()
}

/// **A record another one displaced as the holder of a key is not rewritten** by
/// the next write of that key. Paired: before it is displaced, the same write
/// rewrites it.
#[tokio::test]
async fn a_displaced_record_is_not_rewritten_by_the_next_write_of_its_key() {
    let (_story, s) = Story::begin_with_session("bot:gamma").await;
    s.add("thing:kettle", "The Kettle").await;
    let set = |colour: &str| json!({"handle": "thing:kettle", "sets": {"colour": colour}});
    s.call("update_entity", set("red")).await;
    let held = s.recall("thing:kettle").await.json();
    let older = held["objects"][0]["facts"][0]["address"]
        .as_str()
        .unwrap_or_else(|| panic!("the write kept a record: {held}"))
        .to_string();
    s.call("update_entity", set("amber")).await;
    assert_eq!(writes_of(&s, &older).await, 2, "rewritten while it holds");

    s.call(
        "capture",
        json!({"subject": "thing:kettle", "content": "painted blue", "sets": {"colour": "blue"}}),
    )
    .await;
    s.call("update_entity", set("green")).await;

    assert_eq!(writes_of(&s, &older).await, 2, "left alone once displaced");
    let after = s.recall("thing:kettle").await.json();
    assert_eq!(after["objects"][0]["fields"]["colour"], "green", "{after}");
}
