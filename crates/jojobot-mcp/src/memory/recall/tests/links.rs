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

/// A walk into one thing reads the documents of what links to it, and of
/// nothing else.
#[tokio::test]
async fn an_inbound_walk_reads_no_document_of_a_thing_that_does_not_link_in() {
    let mut jojobot = crate::harness::handler_shipped();
    let acting = run_on(&jojobot, "2026-03-15").await;
    make_bot(&jojobot, "delta").await;
    work_with(&jojobot, "work:alpha", &[("owner", "bot:otto")]).await;
    work_with(&jojobot, "work:gamma", &[("owner", "bot:delta")]).await;
    let reads = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    jojobot.reads = jojobot.reads.clone().with_subject_fault({
        let reads = reads.clone();
        move |name, subject| {
            if name == "recall" {
                reads.lock().unwrap().push(subject.to_string());
            }
            Ok(())
        }
    });

    let answer = recall_json(
        &jojobot,
        with_args(
            recall_args("bot:otto"),
            json!({"follow": with_args(no_follow(), json!({"direction": "in"})),"sid": acting}),
        ),
    )
    .await;

    let connected = answer["objects"][0]["connected"]
        .as_array()
        .expect("a walk nests what it reaches");
    assert!(
        connected.iter().any(|object| object["id"] == "work:alpha"),
        "{answer}"
    );
    let reads = reads.lock().unwrap();
    assert!(reads.iter().any(|read| read == "work:alpha"), "{reads:?}");
    assert!(!reads.iter().any(|read| read == "work:gamma"), "{reads:?}");
}

/// A link written between the pass that finds the candidates and the reads of
/// their documents is still in the answer: the walk reads what it left out.
// The hook joins the write, so the write needs a worker the hook does not hold.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_inbound_walk_answers_a_link_written_while_it_reads() {
    let mut jojobot = crate::harness::handler_shipped();
    let acting = run_on(&jojobot, "2026-03-15").await;
    make_bot(&jojobot, "delta").await;
    work_with(&jojobot, "work:alpha", &[("owner", "bot:otto")]).await;
    work_with(&jojobot, "work:gamma", &[("owner", "bot:delta")]).await;
    let writer = jojobot.clone();
    let sid = acting.clone();
    let written = std::sync::atomic::AtomicBool::new(false);
    jojobot.reads = jojobot
        .reads
        .clone()
        .with_subject_fault(move |name, subject| {
            if name == "recall"
                && subject == "work:alpha"
                && !written.swap(true, std::sync::atomic::Ordering::SeqCst)
            {
                let (writer, sid) = (writer.clone(), sid.clone());
                tokio::task::block_in_place(|| {
                    std::thread::spawn(move || {
                        tokio::runtime::Builder::new_current_thread()
                            .enable_all()
                            .build()
                            .expect("a runtime for the write")
                            .block_on(capture_ok(
                                &writer,
                                with_args(
                                    capture_args("work:gamma", "it waits on @bot:otto"),
                                    json!({"sid": sid}),
                                ),
                            ));
                    })
                    .join()
                    .expect("the write lands");
                });
            }
            Ok(())
        });

    let answer = recall_json(
        &jojobot,
        with_args(
            recall_args("bot:otto"),
            json!({"follow": with_args(no_follow(), json!({"direction": "in"})),"sid": acting}),
        ),
    )
    .await;

    let connected = answer["objects"][0]["connected"]
        .as_array()
        .expect("a walk nests what it reaches");
    assert!(
        connected.iter().any(|object| object["id"] == "work:gamma"),
        "{answer}"
    );
}

/// A write that lands while a walk reads, and links nothing to it, does not make
/// the walk read what it left out.
// The hook joins the write, so the write needs a worker the hook does not hold.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_inbound_walk_reads_no_more_after_a_write_that_links_nothing_in() {
    let mut jojobot = crate::harness::handler_shipped();
    let acting = run_on(&jojobot, "2026-03-15").await;
    make_bot(&jojobot, "delta").await;
    work_with(&jojobot, "work:alpha", &[("owner", "bot:otto")]).await;
    work_with(&jojobot, "work:gamma", &[("owner", "bot:delta")]).await;
    work_with(&jojobot, "work:tau", &[("owner", "bot:delta")]).await;
    let writer = jojobot.clone();
    let sid = acting.clone();
    let written = std::sync::atomic::AtomicBool::new(false);
    let reads = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    jojobot.reads = jojobot.reads.clone().with_subject_fault({
        let reads = reads.clone();
        move |name, subject| {
            if name != "recall" {
                return Ok(());
            }
            reads.lock().unwrap().push(subject.to_string());
            if subject == "work:alpha" && !written.swap(true, std::sync::atomic::Ordering::SeqCst) {
                let (writer, sid) = (writer.clone(), sid.clone());
                tokio::task::block_in_place(|| {
                    std::thread::spawn(move || {
                        tokio::runtime::Builder::new_current_thread()
                            .enable_all()
                            .build()
                            .expect("a runtime for the write")
                            .block_on(capture_ok(
                                &writer,
                                with_args(
                                    capture_args("work:tau", "it has a dent"),
                                    json!({"sid": sid}),
                                ),
                            ));
                    })
                    .join()
                    .expect("the write lands");
                });
            }
            Ok(())
        }
    });

    let answer = recall_json(
        &jojobot,
        with_args(
            recall_args("bot:otto"),
            json!({"follow": with_args(no_follow(), json!({"direction": "in"})),"sid": acting}),
        ),
    )
    .await;

    let connected = answer["objects"][0]["connected"]
        .as_array()
        .expect("a walk nests what it reaches");
    assert!(
        connected.iter().any(|object| object["id"] == "work:alpha"),
        "{answer}"
    );
    let reads = reads.lock().unwrap();
    assert!(
        !reads
            .iter()
            .any(|read| read == "work:gamma" || read == "work:tau"),
        "{reads:?}"
    );
}

/// A walk out reaches a thing through two links written while it reads, and
/// serves what that thing holds.
// The hook joins each write, so a write needs a worker the hook does not hold.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_outbound_walk_reads_what_two_writes_link_while_it_reads() {
    let mut jojobot = crate::harness::handler_shipped();
    let acting = run_on(&jojobot, "2026-03-15").await;
    make_bot(&jojobot, "delta").await;
    work_with(&jojobot, "work:alpha", &[("owner", "bot:otto")]).await;
    work_with(&jojobot, "work:gamma", &[("owner", "bot:delta")]).await;
    work_with(&jojobot, "work:tau", &[("owner", "bot:delta")]).await;
    let writer = jojobot.clone();
    let sid = acting.clone();
    // The read of each thing lands the link that reaches the next one.
    let pending = std::sync::Mutex::new(vec![
        ("work:alpha", "it waits on @work:gamma"),
        ("work:gamma", "it waits on @work:tau"),
    ]);
    jojobot.reads = jojobot
        .reads
        .clone()
        .with_subject_fault(move |name, subject| {
            if name != "recall" {
                return Ok(());
            }
            let due = {
                let mut pending = pending.lock().unwrap();
                pending
                    .iter()
                    .position(|(on, _)| *on == subject)
                    .map(|at| pending.remove(at))
            };
            if let Some((on, words)) = due {
                let (writer, sid) = (writer.clone(), sid.clone());
                tokio::task::block_in_place(|| {
                    std::thread::spawn(move || {
                        tokio::runtime::Builder::new_current_thread()
                            .enable_all()
                            .build()
                            .expect("a runtime for the write")
                            .block_on(capture_ok(
                                &writer,
                                with_args(capture_args(on, words), json!({"sid": sid})),
                            ));
                    })
                    .join()
                    .expect("the write lands");
                });
            }
            Ok(())
        });

    let answer = recall_json(
        &jojobot,
        with_args(
            recall_args("work:alpha"),
            json!({"follow": with_args(no_follow(), json!({"depth": 2})),"sid": acting}),
        ),
    )
    .await;

    let reached = |object: &serde_json::Value, id: &str| {
        object["connected"]
            .as_array()
            .and_then(|connected| connected.iter().find(|next| next["id"] == id))
            .cloned()
            .unwrap_or_else(|| panic!("{id} is reached: {answer}"))
    };
    let tau = reached(&reached(&answer["objects"][0], "work:gamma"), "work:tau");
    assert_eq!(tau["fields"]["owner"], "bot:delta", "{answer}");
}

/// A thing that links in and cannot be read is named under `unreadable`.
#[tokio::test]
async fn an_inbound_walk_names_a_thing_that_links_in_and_cannot_be_read() {
    let mut jojobot = crate::harness::handler_shipped();
    let acting = run_on(&jojobot, "2026-03-15").await;
    work_with(&jojobot, "work:alpha", &[("owner", "bot:otto")]).await;
    jojobot.reads = jojobot.reads.clone().with_subject_fault(|name, subject| {
        if name == "recall" && subject == "work:alpha" {
            return Err(MemoryError::Store("alpha does not read".into()));
        }
        Ok(())
    });

    let answer = recall_json(
        &jojobot,
        with_args(
            recall_args("bot:otto"),
            json!({"follow": with_args(no_follow(), json!({"direction": "in"})),"sid": acting}),
        ),
    )
    .await;

    assert_eq!(answer["unreadable"][0]["handle"], "work:alpha", "{answer}");
}
