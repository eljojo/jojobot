//! What an unscoped walk reaches: edges, mentions, refs and field links, each labelled,
//! and the verb's own description of them.

use super::*;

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
        CaptureArgs {
            object: Some("topic:all-rules".into()),
            shape: Some("connection".into()),
            ..capture_args(
                "person:homer",
                "draws an edge, its own words never repeat the target's name",
            )
        },
    )
    .await;
    capture_ok(
        &jojobot,
        CaptureArgs {
            ..capture_args(
                "person:gayle",
                "mentions @topic:all-rules directly in its own words",
            )
        },
    )
    .await;
    capture_ok(
        &jojobot,
        CaptureArgs {
            refs: Some(vec!["topic:all-rules".into()]),
            ..capture_args("person:hugo", "touches it without saying how")
        },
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
        RecallArgs {
            subject: Some("topic:all-rules".into()),
            follow: Some(FollowArgs {
                direction: Some("in".into()),
                ..no_follow()
            }),
            ..of_nothing()
        },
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
        RecallArgs {
            subject: Some("topic:all-rules".into()),
            follow: Some(FollowArgs {
                shape: Some("connection".into()),
                direction: Some("in".into()),
                ..no_follow()
            }),
            ..of_nothing()
        },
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
        CaptureArgs {
            ..capture_args(
                "person:gayle",
                "mentions @topic:all-rules directly in its own words",
            )
        },
    )
    .await;

    let walked = recall_json(
        &jojobot,
        RecallArgs {
            subject: Some("person:gayle".into()),
            follow: Some(FollowArgs {
                direction: Some("out".into()),
                ..no_follow()
            }),
            ..of_nothing()
        },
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
/// answer cannot pass them: a handle naming nothing, one inside a longer
/// string, and a shape-scoped walk.
#[tokio::test]
async fn an_unscoped_follow_reaches_a_handle_held_under_an_undeclared_key() {
    let jojobot = handler_mentioning();
    ensure(&jojobot, "topic:all-rules").await;
    capture_ok(
        &jojobot,
        CaptureArgs {
            sets: Some([("favourite".to_string(), "topic:all-rules".to_string())].into()),
            ..capture_args("person:homer", "holds a handle under a key nobody declared")
        },
    )
    .await;
    capture_ok(
        &jojobot,
        CaptureArgs {
            sets: Some([("note".to_string(), "read topic:all-rules first".to_string())].into()),
            ..capture_args("person:hugo", "holds the handle inside a longer string")
        },
    )
    .await;

    let walk = |subject: &'static str, direction: &'static str, shape: Option<&'static str>| {
        let jojobot = &jojobot;
        async move {
            recall_json(
                jojobot,
                RecallArgs {
                    subject: Some(subject.into()),
                    follow: Some(FollowArgs {
                        shape: shape.map(Into::into),
                        direction: Some(direction.into()),
                        ..no_follow()
                    }),
                    ..of_nothing()
                },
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

/// **A handle under an undeclared key must name something that exists**, and
/// the refusal is the guard's own answer: the handle that missed and the
/// candidates, with nothing written. The same key naming a thing that exists
/// lands, and the walk reaches it from the other end. Each half alone passes on
/// a build nobody wants: a refusal with no landing is a wall, and a landing with
/// no refusal is the hole.
#[tokio::test]
async fn a_handle_naming_nothing_under_an_undeclared_key_is_blocked_with_candidates() {
    let jojobot = handler_mentioning();
    ensure(&jojobot, "work:sigma").await;
    ensure(&jojobot, "person:milhouse").await;

    let result = jojobot
        .capture(Parameters(CaptureArgs {
            sets: Some([("blocks".to_string(), "work:sigmo".to_string())].into()),
            ..capture_args("person:milhouse", "waits on work nobody has recorded")
        }))
        .await
        .expect("the call succeeds; the guard answers in the body");
    let body = blocked(&result);
    assert_eq!(body["attempted"], "work:sigmo", "{body}");
    assert_eq!(body["candidates"][0]["handle"], "work:sigma", "{body}");
    let held = recall_json(&jojobot, recall_args("person:milhouse")).await;
    assert!(
        held["objects"][0]["facts"]
            .as_array()
            .is_none_or(|facts| facts.is_empty()),
        "a blocked write leaves no claim behind: {held}"
    );

    capture_ok(
        &jojobot,
        CaptureArgs {
            sets: Some([("blocks".to_string(), "work:sigma".to_string())].into()),
            ..capture_args("person:milhouse", "waits on sigma")
        },
    )
    .await;
    let walked = recall_json(
        &jojobot,
        RecallArgs {
            subject: Some("work:sigma".into()),
            follow: Some(FollowArgs {
                direction: Some("in".into()),
                ..no_follow()
            }),
            ..of_nothing()
        },
    )
    .await;
    assert_eq!(
        walked["objects"][0]["connected"][0]["id"], "person:milhouse",
        "the thing that now waits on it is reached from the other end: {walked}"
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
        CaptureArgs {
            ..capture_args(
                "person:gayle",
                "mentions @topic:all-rules directly in its own words",
            )
        },
    )
    .await;

    let sid = writing_as(&jojobot);
    let renamed = jojobot
        .rename_entity(Parameters(RenameEntityArgs {
            request_id: None,
            handle: "topic:all-rules".into(),
            to: "topic:the-five-words".into(),
            parent: None,
            recorded_at: None,
            override_token: None,
            override_reason: None,
            sid: Some(sid),
        }))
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
        RecallArgs {
            subject: Some("topic:the-five-words".into()),
            follow: Some(FollowArgs {
                direction: Some("in".into()),
                ..no_follow()
            }),
            ..of_nothing()
        },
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
