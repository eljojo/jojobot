//! **This file is a contract, not a story.**
//!
//! A receipt teaches its explanations once, using the session ledger.
use super::dsl::Story;
use serde_json::json;

/// **The lessons of one answer are saved in one batch**, however many it tells.
#[tokio::test]
async fn a6b_each_served_call_saves_its_lessons_at_once() {
    use jojobot_domain::clock::Clock;
    use jojobot_domain::log::{LogStore, Position};
    use rmcp::model::{ClientCapabilities, ClientInfo, Implementation, ProtocolVersion};
    use serde_json::Value;

    async fn call(handler: &jojobot_mcp::Jojobot, key: &str, verb: &str, mut args: Value) -> Value {
        args["sid"] = key.into();
        let request = serde_json::from_value(json!({
            "jsonrpc":"2.0", "id":1, "method":"tools/call",
            "params":{"name":verb, "arguments":args}
        }))
        .unwrap();
        let (transport, mut replies) =
            rmcp::transport::OneshotTransport::<rmcp::RoleServer>::new(request);
        let mut info = ClientInfo::new(
            ClientCapabilities::default(),
            Implementation::new("teaching-case", "0.0.1"),
        );
        info.protocol_version = ProtocolVersion::V_2024_11_05;
        let server = rmcp::service::serve_directly(handler.clone(), transport, Some(info));
        let reply = replies.recv().await.expect("a tool response");
        server.waiting().await.expect("the request ends");
        let reply = serde_json::to_value(reply).unwrap();
        let body: Value = serde_json::from_str(
            reply["result"]["content"][0]["text"]
                .as_str()
                .expect("a text answer"),
        )
        .unwrap();
        assert_eq!(body["success"], true, "{body}");
        body
    }

    let stack = crate::support::log_stack::LogStack::boot(Clock::default()).await;
    let log = stack.harness.log().clone();
    let writer = stack.harness.writer();
    // The writer saves the lessons of an answer after the answer, so a read of the log waits for
    // the writer first.
    let saved = async || {
        writer.drain().await;
        let batches = log.read_from(Position(0), 10_000).await.unwrap();
        let of_lessons = |member: &Vec<u8>| {
            let event: Value = serde_json::from_slice(member).expect("an event is JSON");
            event["event_kind"] == "TeachingRecorded"
        };
        let batches = batches.iter().map(|batch| batch.members().iter());
        let lessons = batches.map(|members| members.filter(|member| of_lessons(member)).count());
        lessons.filter(|lessons| *lessons > 0).collect::<Vec<_>>()
    };
    let key = "sk-alpha";
    let sessions = &stack.harness.sessions;
    sessions
        .note("aaaaaa", "bot:assistant", key, jiff::Timestamp::now())
        .await;
    let handler = jojobot_mcp::Jojobot::new(
        jojobot_mcp::MemoryPorts {
            reads: stack.harness.reads.clone(),
            writes: stack.harness.writes.clone(),
            counting: stack.harness.counting.clone(),
        },
        stack.registry.clone(),
    );
    for (verb, args) in [
        (
            "add_entity",
            json!({"kind":"person", "slug":"alpha", "name":"Alpha", "source":"fixture"}),
        ),
        (
            "capture",
            json!({"subject":"person:alpha", "content":"plays chess"}),
        ),
        (
            "capture",
            json!({"subject":"person:alpha", "content":"plays go"}),
        ),
    ] {
        let before = saved().await;
        let body = call(&handler, key, verb, args).await;
        let after = saved().await;
        assert!(after.len() <= before.len() + 1, "{verb}: {after:?}; {body}");
    }
    let saved = saved().await;
    assert!(saved.iter().any(|lessons| *lessons > 1), "{saved:?}");
}

#[tokio::test]
async fn lean_receipts_teach_read_and_revision_notes_once_per_session() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("person:alpha", "Alpha").await;
    let first = s
        .call(
            "capture",
            json!({"subject":"person:alpha", "content":"plays chess"}),
        )
        .await
        .json();
    let how = first["how_to_read"]
        .as_str()
        .expect("first read instruction")
        .to_string();
    let second = s
        .call(
            "capture",
            json!({"subject":"person:alpha", "content":"plays go"}),
        )
        .await
        .json();
    assert!(second.get("how_to_read").is_none(), "{second}");
    let address = first["address"].as_str().expect("claim address");
    let edited = s
        .call(
            "update_fact",
            json!({"address":address, "content":"plays cards"}),
        )
        .await
        .json();
    assert!(edited.get("how_to_read").is_none(), "{edited}");
    assert!(edited["revision_note"].is_string(), "{edited}");
    let again = s
        .call(
            "update_fact",
            json!({"address":address, "content":"plays darts"}),
        )
        .await
        .json();
    assert!(again.get("revision_note").is_none(), "{again}");
    assert!(
        again["revision"].is_number(),
        "the new revision remains: {again}"
    );
    s.wrap("Finished the first receipt session.").await;
    let fresh = story.session().await;
    let other = fresh
        .call(
            "capture",
            json!({"subject":"person:alpha", "content":"plays billiards"}),
        )
        .await
        .json();
    assert_eq!(other["how_to_read"], how, "{other}");
}

#[tokio::test]
async fn lean_receipts_replay_teaching_after_a_lost_answer() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("person:alpha", "Alpha").await;
    let args =
        json!({"subject":"person:alpha", "content":"plays chess", "request_id":"alpha-claim"});
    let first = s.call("capture", args.clone()).await.json();
    assert!(first["how_to_read"].is_string(), "{first}");
    assert!(first["teaching"].is_array(), "{first}");
    let again = s.call("capture", args).await.json();
    assert_eq!(again["repeat"], true, "{again}");
    assert_eq!(again["address"], first["address"], "{again}");
    assert_eq!(again["how_to_read"], first["how_to_read"], "{again}");
    assert_eq!(again["teaching"], first["teaching"], "{again}");
    let next = s
        .call(
            "capture",
            json!({"subject":"person:alpha", "content":"plays go"}),
        )
        .await
        .json();
    assert!(next.get("how_to_read").is_none(), "{next}");
    assert!(next.get("teaching").is_none(), "{next}");
}

#[tokio::test]
async fn lean_receipts_keep_each_calls_warning_while_teaching_the_static_note_once() {
    let story = Story::begin_pretending_it_is("bot:otto", "2026-10-23").await;
    let s = story.session_on("2026-10-23", None).await;
    s.add("person:alpha", "Alpha").await;
    let first = s
        .call(
            "capture",
            json!({"subject":"person:alpha", "content":"plays chess", "recorded_at":"2026-10-20"}),
        )
        .await
        .json();
    assert!(first["recorded_at_note"].is_string(), "{first}");
    assert!(first["how_to_read"].is_string(), "{first}");
    let second = s
        .call(
            "capture",
            json!({"subject":"person:alpha", "content":"plays go", "recorded_at":"2026-10-20"}),
        )
        .await
        .json();
    assert_eq!(
        second["recorded_at_note"], first["recorded_at_note"],
        "{second}"
    );
    assert!(second.get("how_to_read").is_none(), "{second}");
    assert!(second["address"].is_string(), "{second}");
}

#[tokio::test]
async fn the_first_capture_of_a_session_names_all_three_corrections() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("person:milhouse", "Milhouse").await;

    let first = s
        .call(
            "capture",
            json!({"subject": "person:milhouse", "content": "bakes on Sundays"}),
        )
        .await;
    let lines = first.teachings().join("\n");
    for verb in ["update_fact", "archive", "retract"] {
        assert!(lines.contains(verb), "{verb} is not taught: {lines}");
    }
}
