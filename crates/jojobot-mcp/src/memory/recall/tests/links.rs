//! What an unscoped walk reaches: edges, mentions, refs and field links, each labelled,
//! and the verb's own description of them.

use super::*;
use crate::harness::with_args;
use serde_json::json;

/// **`follow`'s own served description names what an unscoped walk now
/// reaches** — a capability whose own verb description does not mention
/// it has no path to it.
#[test]
fn an_unscoped_follow_names_mention_and_ref_on_the_verbs_own_description() {
    let tools = Jojobot::tool_router().list_all();
    let recall = tools
        .iter()
        .find(|t| t.name.as_ref() == "recall")
        .expect("recall is a tool");
    // What a client is served for recall: the description and the argument
    // descriptions, where the walk is explained.
    let tool_description = format!(
        "{} {}",
        recall.description.as_deref().unwrap_or_default(),
        serde_json::to_string(&*recall.input_schema).expect("a schema serialises")
    );
    assert!(
        tool_description.contains("MENTION"),
        "recall's served text does not name mention: {tool_description}"
    );
    assert!(
        tool_description.contains("REF"),
        "recall's served text does not name ref: {tool_description}"
    );
}

/// **recall's served text names the `unreadable` key an answer can carry**, with
/// `fix_by`, so a bot that reads no refusal as "this is everything" learns an
/// answer may leave a damaged thing out. The key is the wire's own
/// (`unreadable_things_json`), so the needle is an identifier. It is said on the
/// `limit` argument, not in the description: the description is at the length
/// clients read before they cut it (`no_description_passes_the_length_clients_cut_at`).
#[test]
fn recalls_description_names_the_unreadable_key_and_its_fix_by() {
    let tools = Jojobot::tool_router().list_all();
    let recall = tools
        .iter()
        .find(|t| t.name.as_ref() == "recall")
        .expect("recall is a tool");
    let served = format!(
        "{}\n{}",
        recall.description.as_deref().unwrap_or_default(),
        serde_json::to_string(&*recall.input_schema).expect("the schema serializes")
    );
    assert!(
        served.contains("`unreadable`") && served.contains("fix_by"),
        "recall's description and arguments do not name the unreadable key: {served}"
    );
}

/// **`topic:all-rules` reached by three routes at once**, over the production mention stack:
/// an edge from one writer, a mention in the words of another and a ref from a third.
async fn three_routes_into_all_rules() -> Jojobot {
    let jojobot = handler_mentioning();
    ensure(&jojobot, "topic:all-rules").await;
    capture_ok(
        &jojobot,
        with_args(
            capture_args(
                "person:homer",
                "draws an edge, its own words never repeat the target's name",
            ),
            json!({"object": "topic:all-rules","shape": "connection"}),
        ),
    )
    .await;
    capture_ok(
        &jojobot,
        capture_args(
            "person:gayle",
            "mentions @topic:all-rules directly in its own words",
        ),
    )
    .await;
    capture_ok(
        &jojobot,
        with_args(
            capture_args("person:hugo", "touches it without saying how"),
            json!({"refs": ["topic:all-rules"]}),
        ),
    )
    .await;
    jojobot
}

/// **An unscoped `follow` reaches an edge, a mention and a ref at once,
/// each labelled apart from the others** — proven over the production
/// stack (`mention::Mentioning` in front of memory), because a bare
/// store would pass this for the wrong reason: an unrendered mention is
/// ordinary text, not a link.
#[tokio::test]
async fn an_unscoped_follow_in_reaches_the_edge_the_mention_and_the_ref_labelled_apart() {
    let jojobot = three_routes_into_all_rules().await;

    let walked = recall_json(
        &jojobot,
        with_args(of_nothing(), json!({"subject": "topic:all-rules","follow": with_args(no_follow(), json!({"direction": "in"}))})),
    )
    .await;
    let reached = walked["objects"][0]["connected"]
        .as_array()
        .expect("connected objects");
    assert_eq!(reached.len(), 3, "all three routes are reached: {walked}");
    let via_of = |handle: &str| {
        reached
            .iter()
            .find(|o| o["id"] == handle)
            .unwrap_or_else(|| panic!("{handle} was not reached: {walked}"))["via"]
            .clone()
    };
    assert_eq!(
        via_of("person:homer")["type"],
        "connection",
        "the edge writer is labelled as its edge shape: {walked}"
    );
    assert_eq!(
        via_of("person:gayle")["mention"],
        true,
        "the mention writer is labelled as a mention, never as an edge: {walked}"
    );
    assert_eq!(
        via_of("person:hugo")["ref"],
        true,
        "the ref writer is labelled as a ref: {walked}"
    );
}

/// **A shaped walk answers exactly as it always has**: only the edge
/// claim, the negative paired with the positive above so a version that
/// dropped the shape filter entirely could not pass both.
#[tokio::test]
async fn a_follow_scoped_to_one_edge_shape_never_returns_a_mention_or_a_ref() {
    let jojobot = three_routes_into_all_rules().await;

    let walked = recall_json(
        &jojobot,
        with_args(of_nothing(), json!({"subject": "topic:all-rules","follow": with_args(no_follow(), json!({"shape": "connection","direction": "in"}))})),
    )
    .await;
    let reached = walked["objects"][0]["connected"]
        .as_array()
        .expect("connected objects");
    assert_eq!(
        reached.iter().map(|o| o["id"].clone()).collect::<Vec<_>>(),
        vec!["person:homer"],
        "only the edge claim answers a walk scoped to its own shape: {walked}"
    );
}

/// **The outbound mirror**: from the subject whose claim mentions the
/// target, an unscoped walk out reaches it, labelled as a mention.
#[tokio::test]
async fn an_unscoped_follow_out_reaches_the_target_of_its_own_mention() {
    let jojobot = handler_mentioning();
    ensure(&jojobot, "topic:all-rules").await;
    capture_ok(
        &jojobot,
        capture_args(
            "person:gayle",
            "mentions @topic:all-rules directly in its own words",
        ),
    )
    .await;

    let walked = recall_json(
        &jojobot,
        with_args(of_nothing(), json!({"subject": "person:gayle","follow": with_args(no_follow(), json!({"direction": "out"}))})),
    )
    .await;
    let reached = walked["objects"][0]["connected"]
        .as_array()
        .expect("connected objects");
    assert_eq!(
        reached.iter().map(|o| o["id"].clone()).collect::<Vec<_>>(),
        vec!["topic:all-rules"],
        "the mentioned target is reached going out: {walked}"
    );
    assert_eq!(
        reached[0]["via"]["mention"], true,
        "labelled as a mention: {walked}"
    );
}

/// **`follow`'s served descriptions name the field link** — the verb's own
/// text and the `follow` argument's schema, which a caller reads at different
/// moments.
#[test]
fn an_unscoped_follow_names_the_field_link_on_the_verbs_own_description() {
    let tools = Jojobot::tool_router().list_all();
    let recall = tools
        .iter()
        .find(|t| t.name.as_ref() == "recall")
        .expect("recall is a tool");
    let tool_description = format!(
        "{} {}",
        recall.description.as_deref().unwrap_or_default(),
        serde_json::to_string(&*recall.input_schema).expect("a schema serialises")
    );
    assert!(
        tool_description.contains("FIELD LINK"),
        "recall's served text does not name the field link: {tool_description}"
    );
    let schema = serde_json::to_string(&*recall.input_schema).expect("a schema serialises");
    assert!(
        schema.contains("field link"),
        "the follow argument's schema does not name the field link: {schema}"
    );
}

/// **An unscoped `follow` reaches a handle held in a field under a key nobody
/// declared, both ways, labelled as a field link** — travelled through the
/// verb a caller uses. The negatives sit beside the positive so an empty
/// answer cannot pass them: a handle inside a longer string, and a
/// shape-scoped walk.
#[tokio::test]
async fn an_unscoped_follow_reaches_a_handle_held_under_an_undeclared_key() {
    let jojobot = handler_mentioning();
    ensure(&jojobot, "topic:all-rules").await;
    capture_ok(
        &jojobot,
        with_args(
            capture_args("person:homer", "holds a handle under a key nobody declared"),
            json!({"sets": {"favourite": "topic:all-rules"}}),
        ),
    )
    .await;
    capture_ok(
        &jojobot,
        with_args(
            capture_args("person:hugo", "holds the handle inside a longer string"),
            json!({"sets": {"note": "read topic:all-rules first"}}),
        ),
    )
    .await;

    let walk = |subject: &'static str, direction: &'static str, shape: Option<&'static str>| {
        let jojobot = &jojobot;
        async move {
            recall_json(
                jojobot,
                with_args(of_nothing(), json!({"subject": subject,"follow": with_args(no_follow(), json!({"shape": shape,"direction": direction}))})),
            )
            .await
        }
    };
    let inbound = walk("topic:all-rules", "in", None).await;
    let reached = inbound["objects"][0]["connected"]
        .as_array()
        .expect("connected objects");
    assert_eq!(
        reached.iter().map(|o| o["id"].clone()).collect::<Vec<_>>(),
        vec!["person:homer"],
        "only the whole-handle value is a link: {inbound}"
    );
    assert_eq!(
        reached[0]["via"]["field"], true,
        "labelled as a field link: {inbound}"
    );

    let outbound = walk("person:homer", "out", None).await;
    assert_eq!(
        outbound["objects"][0]["connected"][0]["id"], "topic:all-rules",
        "and going out from the holder: {outbound}"
    );

    let shaped = walk("topic:all-rules", "in", Some("connection")).await;
    assert!(
        shaped["objects"][0]["connected"]
            .as_array()
            .is_none_or(|c| c.is_empty()),
        "a walk scoped to a shape never returns a field link: {shaped}"
    );
}

/// **A rename of the target is still followed through a mention** — the
/// reversal is rebuilt fresh from already-rendered facts on every walk,
/// so it never holds a stale handle to begin with.
#[tokio::test]
async fn a_rename_of_the_target_is_still_followed_through_a_mention() {
    let jojobot = handler_mentioning();
    ensure(&jojobot, "topic:all-rules").await;
    capture_ok(
        &jojobot,
        capture_args(
            "person:gayle",
            "mentions @topic:all-rules directly in its own words",
        ),
    )
    .await;

    let sid = writing_as(&jojobot);
    let renamed = jojobot
        .call(
            "rename_entity",
            json!({"handle": "topic:all-rules","to": "topic:the-five-words","sid": sid}),
        )
        .await
        .expect("rename_entity call ok");
    assert_ne!(
        json_of(&renamed)["status"],
        "blocked",
        "{}",
        text_of(&renamed)
    );

    let walked = recall_json(
        &jojobot,
        with_args(of_nothing(), json!({"subject": "topic:the-five-words","follow": with_args(no_follow(), json!({"direction": "in"}))})),
    )
    .await;
    let reached = walked["objects"][0]["connected"]
        .as_array()
        .expect("connected objects");
    assert_eq!(
        reached.iter().map(|o| o["id"].clone()).collect::<Vec<_>>(),
        vec!["person:gayle"],
        "the mention still resolves through the rename: {walked}"
    );
    assert_eq!(reached[0]["via"]["mention"], true, "{walked}");
}

/// 🚨 **Discoverability: the verb's own description names the
/// argument.** A capability whose only path is that somebody read the
/// diff has no path.
#[test]
fn stood_for_is_named_on_the_verbs_own_description() {
    let tools = Jojobot::tool_router().list_all();
    let recall = tools
        .iter()
        .find(|t| t.name.as_ref() == "recall")
        .expect("recall is a tool");
    let tool_description = recall.description.as_deref().unwrap_or_default();
    assert!(
        tool_description.contains("stood_for"),
        "the tool-level description does not name the argument: {tool_description}"
    );
    let schema = serde_json::to_value(&recall.input_schema).expect("the schema serializes");
    assert!(
        schema["properties"]["stood_for"]["description"]
            .as_str()
            .is_some_and(|d| !d.is_empty()),
        "stood_for carries no schema description of its own: {schema}"
    );
}

/// **A status asked of a call binds the thing it names and not the things the walk reaches.**
/// Read by name under the claims that stand, an archived claim that stands for another is left
/// out and folds nothing away. Reached by a walk under the same call, the thing lists every
/// status, so that claim is there and what it stands for is folded into it.
#[tokio::test]
async fn a_status_binds_the_named_thing_and_not_the_walked_one() {
    let jojobot = handler();
    let mut kept = Vec::new();
    for said in ["eats no meat", "a summary of it"] {
        let landed = capture_ok(&jojobot, capture_args("person:ralph", said)).await;
        kept.push(landed["address"].as_str().expect("an address").to_string());
    }
    for change in [
        json!({"stands_for": [kept[0]]}),
        json!({"status": "archived"}),
    ] {
        let edited = jojobot
            .call("update_fact", with_args(update_args(&kept[1]), change))
            .await;
        assert_eq!(json_of(&edited.expect("the edit lands"))["success"], true);
    }
    ensure(&jojobot, "event:birthday-party").await;
    let there = json!({"shape": "attendance", "object": "event:birthday-party"});
    capture_ok(
        &jojobot,
        with_args(capture_args("person:ralph", "was there"), there),
    )
    .await;

    let listed = |thing: &serde_json::Value| -> Vec<String> {
        let facts = thing["facts"].as_array().into_iter().flatten();
        facts
            .map(|fact| fact["content"].as_str().unwrap_or_default().to_string())
            .collect()
    };
    let named = json!({"facts": true, "status": "active"});
    let named = recall_json(&jojobot, with_args(recall_args("person:ralph"), named)).await;
    assert_eq!(
        listed(&named["objects"][0]),
        ["eats no meat", "was there"],
        "{named}"
    );

    let follow = with_args(
        no_follow(),
        json!({"shape": "attendance", "direction": "in"}),
    );
    let walk = json!({"facts": true, "status": "active", "follow": follow});
    let walked = recall_json(
        &jojobot,
        with_args(recall_args("event:birthday-party"), walk),
    )
    .await;
    let reached = &walked["objects"][0]["connected"][0];
    assert_eq!(
        listed(reached),
        ["a summary of it", "was there"],
        "{walked}"
    );
}
