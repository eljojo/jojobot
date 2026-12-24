//! Refusal codes travel through the served router and its real counting exit.
use crate::{Jojobot, harness::*};
use jojobot_domain::usage::{call_fields, run_verbs, weeks};
use rmcp::{RoleServer, model::*, service::serve_directly, transport::OneshotTransport};
use serde_json::{Value, json};

/// A handler whose bot exists: a count lands under a bot the claims hold.
async fn served_by_otto() -> Jojobot {
    let server = handler();
    crate::memory::testing::ensure(&server, "bot:otto").await;
    server
}

async fn served(server: &Jojobot, verb: &str, mut args: Value) -> Value {
    args["sid"] = TEST_SID.into();
    let request = serde_json::from_value(json!({
        "jsonrpc":"2.0", "id":1, "method":"tools/call",
        "params":{"name":verb, "arguments":args}
    }))
    .unwrap();
    let (transport, mut replies) = OneshotTransport::<RoleServer>::new(request);
    let running = serve_directly(server.clone(), transport, Some(ClientInfo::default()));
    let response = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            let reply = replies.recv().await.expect("the router answers");
            let value = serde_json::to_value(reply).unwrap();
            if value.get("result").is_some() || value.get("error").is_some() {
                break value;
            }
        }
    })
    .await
    .expect("one in-memory call finishes");
    running.cancel().await.unwrap();
    response
}

async fn call(server: &Jojobot, verb: &str, args: Value) -> Value {
    let response = served(server, verb, args).await;
    if let Some(result) = response.get("result") {
        if let Some(body) = result.get("structuredContent") {
            return body.clone();
        }
        return serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap();
    }
    response["error"]["data"].clone()
}

async fn counted(server: &Jojobot, verb: &str, code: &str) {
    server.counting.settle().await;
    let (counts, runs) = server
        .session_log
        .read(|view| {
            use jojobot_domain::log::sessions as reads;
            (
                crate::memory::recall::usage::call_counts_of(
                    view.claims,
                    reads::call_counts(view.sessions).expect("the counts read"),
                ),
                reads::run_calls(
                    view.sessions,
                    &jojobot_domain::log::RunId(TEST_RUN.to_string()),
                )
                .expect("the run's counts read"),
            )
        })
        .expect("the State is lent");
    let today = counts[0].key.day;
    let week = weeks(
        &[],
        &counts,
        &[],
        &|at| at.to_zoned(jiff::tz::TimeZone::UTC).date(),
        today,
    );
    let fields = &week[0].projected().fields;
    let run_fields: std::collections::BTreeMap<_, _> = call_fields(&run_verbs(
        &runs,
        &jojobot_domain::log::RunId(TEST_RUN.to_string()),
    ))
    .into_iter()
    .collect();
    assert_eq!(
        run_fields
            .get(&format!("refused_{verb}_code_{code}"))
            .map(String::as_str),
        Some("1"),
        "{run_fields:?}"
    );
    assert_eq!(
        fields
            .get(&format!("refused_{verb}_code_{code}"))
            .map(String::as_str),
        Some("1"),
        "{fields:?}"
    );
}

#[tokio::test]
async fn refusal_statistics_invalid_fact_is_served_and_counted() {
    let server = served_by_otto().await;
    call(
        &server,
        "add_entity",
        json!({"kind":"list","handle":"errands","name":"Errands","source":"test"}),
    )
    .await;
    let body = call(
        &server,
        "capture",
        json!({"subject":"list:errands","content":""}),
    )
    .await;
    assert_eq!(body["refusal_code"], "InvalidFact", "{body}");
    counted(&server, "capture", "InvalidFact").await;
}

#[tokio::test]
async fn refusal_statistics_unknown_argument_is_served_and_counted() {
    let server = served_by_otto().await;
    let body = call(
        &server,
        "recall",
        json!({"subject":"bot:otto","not_an_argument":true}),
    )
    .await;
    assert_eq!(body["refusal_code"], "UnknownArgument", "{body}");
    counted(&server, "recall", "UnknownArgument").await;
}

#[tokio::test]
async fn refusal_statistics_near_name_is_served_and_counted() {
    let server = served_by_otto().await;
    call(
        &server,
        "add_entity",
        json!({"kind":"person","handle":"milhouse","name":"Milhouse","source":"test"}),
    )
    .await;
    let body = call(
        &server,
        "add_entity",
        json!({"kind":"person","handle":"milhouse-2","name":"Milhouse","source":"test"}),
    )
    .await;
    assert_eq!(body["refusal_code"], "NearName", "{body}");
    counted(&server, "add_entity", "NearName").await;
}

#[tokio::test]
async fn refusal_statistics_unlisted_code_never_becomes_a_count_key() {
    let server = served_by_otto().await;
    let result = Ok(CallToolResult::success(vec![ContentBlock::text(
        json!({"status":"blocked","fix_by":"change","refusal_code":"caller-chose-this"})
            .to_string(),
    )])
    .into());
    server
        .count_call(
            "capture".into(),
            server.caller(Some(TEST_SID)).unwrap(),
            None,
            &result,
        )
        .await;
    counted(&server, "capture", "unlisted").await;
}

#[test]
fn refusal_statistics_every_lane_sample_has_a_code() {
    let mut answers = Vec::new();
    for (_, error, _) in crate::memory::declined::tests::memory_refusal_rows() {
        answers.push(crate::memory::declined::memory_declined("capture", error));
    }
    for (_, error, _) in crate::mailboxes::declined::tests::mailbox_refusal_rows() {
        answers.push(crate::mailboxes::declined::mailbox_declined(error));
    }
    for (_, error, _) in crate::session::declined::tests::session_refusal_rows() {
        answers.push(crate::session::declined::session_declined(error, TEST_SID));
    }
    assert!(
        context_refusal_codes_are_declared(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src")
        ) > 0
    );
    for answer in answers {
        let body = match answer {
            Ok(answer) => json_of(&answer),
            Err(error) => error.data.unwrap_or_default(),
        };
        assert!(
            body["refusal_code"]
                .as_str()
                .is_some_and(crate::answer::listed_refusal_code),
            "missing/unlisted code: {body}"
        );
    }
}

fn context_refusal_codes_are_declared(root: &std::path::Path) -> usize {
    let mut checked = 0;
    for entry in std::fs::read_dir(root).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            checked += context_refusal_codes_are_declared(&path);
            continue;
        }
        if path.extension().is_none_or(|ext| ext != "rs")
            || path
                .file_name()
                .unwrap()
                .to_string_lossy()
                .ends_with("tests.rs")
        {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        let production = text.split("mod tests {").next().unwrap();
        for (at, _) in production.match_indices("\"status\": \"blocked\"") {
            let body = production[at..].split("});").next().unwrap();
            assert!(
                body.contains("\"refusal_code\":"),
                "blocked body has no code: {}",
                path.display()
            );
        }
        // The code is the first argument of the refusal builder; count each literal one.
        for (at, _) in production.match_indices("answer::refuse(") {
            let Some(rest) = production[at + "answer::refuse(".len()..]
                .trim_start()
                .strip_prefix('"')
            else {
                continue;
            };
            let code = rest.split('"').next().unwrap();
            assert!(
                crate::answer::listed_refusal_code(code),
                "unlisted code {code}: {}",
                path.display()
            );
            checked += 1;
        }
        for rest in production.split("\"refusal_code\": \"").skip(1) {
            let code = rest.split('"').next().unwrap();
            assert!(
                crate::answer::listed_refusal_code(code),
                "unlisted code {code}: {}",
                path.display()
            );
        }
    }
    checked
}

#[tokio::test]
async fn refusal_statistics_protocol_errors_also_have_a_bounded_code() {
    let server = served_by_otto().await;
    let body = call(&server, "not_a_verb", json!({})).await;
    assert_eq!(body["refusal_code"], "ProtocolError", "{body}");
    counted(&server, "unserved", "ProtocolError").await;
}

#[tokio::test]
async fn refusal_statistics_sdk_type_errors_are_served_counted_and_observed() {
    use crate::observe::{CallEnd, CallObserver};
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    struct Observed(Mutex<Vec<(String, CallEnd, String)>>);
    impl CallObserver for Observed {
        fn call_answered(&self, verb: &str, end: CallEnd, code: &str, _: std::time::Duration) {
            self.0.lock().unwrap().push((verb.into(), end, code.into()));
        }
    }
    let observed = Arc::new(Observed::default());
    let server = handler().with_call_observer(observed.clone());
    crate::memory::testing::ensure(&server, "person:alpha").await;
    crate::memory::testing::ensure(&server, "bot:otto").await;
    call(
        &server,
        "capture",
        json!({"subject":"person:alpha", "content":"Reads the map"}),
    )
    .await;
    let args = json!({"subject":"person:alpha", "content":17, "sid":TEST_SID});
    let message = serde_json::from_value::<crate::memory::capture::CaptureArgs>(args.clone())
        .unwrap_err()
        .to_string();
    let response = served(&server, "capture", args).await;
    let result = &response["result"];
    let events = observed.0.lock().unwrap().clone();
    assert_eq!(result["isError"], true, "{result}");
    assert!(
        result["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains(&message)
    );
    assert_eq!(
        result["structuredContent"]["refusal_code"], "InvalidArguments",
        "{result}; observer={events:?}"
    );
    counted(&server, "capture", "InvalidArguments").await;
    assert_eq!(
        events,
        [
            ("capture".into(), CallEnd::Answered, String::new()),
            (
                "capture".into(),
                CallEnd::Refused,
                "InvalidArguments".into()
            ),
        ]
    );
}

/// Replays have their own latency sample but spend no second usage count.
#[tokio::test]
async fn latency_repeated_and_concurrent_calls_sample_each_answer_once() {
    use crate::observe::{CallEnd, CallObserver};
    use std::sync::{Arc, Mutex};
    #[derive(Default)]
    struct Observed(Mutex<Vec<String>>);
    impl CallObserver for Observed {
        fn call_answered(&self, verb: &str, _: CallEnd, _: &str, _: std::time::Duration) {
            self.0.lock().unwrap().push(verb.into());
        }
    }
    let world = Served::plain();
    let observed = Arc::new(Observed::default());
    let server = handler_on(&world)
        .with_requests(world.requests())
        .with_call_observer(observed.clone());
    crate::memory::testing::ensure(&server, "bot:otto").await;
    crate::memory::testing::ensure(&server, "person:alpha").await;
    let args = json!({"subject":"person:alpha", "content":"Reads the map", "request_id":"alpha"});
    let (first, second) = tokio::join!(
        call(&server, "capture", args.clone()),
        call(&server, "capture", args.clone()),
    );
    assert!(first["address"].is_string(), "{first}");
    assert_eq!(first["address"], second["address"], "{second}");
    let repeat = call(&server, "capture", args).await;
    assert_eq!(repeat["repeat"], true, "{repeat}");
    assert_eq!(
        observed.0.lock().unwrap().as_slice(),
        ["capture", "capture", "capture"]
    );
    server.counting.settle().await;
    let calls = server
        .session_log
        .read(|view| {
            jojobot_domain::log::sessions::run_calls(
                view.sessions,
                &jojobot_domain::log::RunId(TEST_RUN.into()),
            )
            .unwrap()
        })
        .unwrap();
    assert_eq!(
        calls
            .iter()
            .filter(|count| count.verb == "capture")
            .map(|count| count.count)
            .sum::<u64>(),
        1
    );
}

/// The accounting enqueue is part of the call's sampled interval.
#[tokio::test]
async fn latency_accounting_enqueue_is_in_the_sample() {
    use crate::observe::{CallEnd, CallObserver};
    use jojobot_domain::usage::{Call, CountDay, Counter};
    use std::{
        sync::{Arc, Mutex},
        time::{Duration, Instant},
    };
    #[derive(Default)]
    struct Observed(Mutex<Vec<(Duration, Instant)>>);
    impl CallObserver for Observed {
        fn call_answered(&self, _: &str, _: CallEnd, _: &str, elapsed: Duration) {
            self.0.lock().unwrap().push((elapsed, Instant::now()));
        }
    }
    struct Timed {
        inner: Arc<dyn Counter>,
        queued: Arc<Mutex<Vec<(Instant, Instant)>>>,
    }
    #[async_trait::async_trait]
    impl Counter for Timed {
        fn count_call(&self, call: Call, day: CountDay) {
            let started = Instant::now();
            self.inner.count_call(call, day);
            self.queued.lock().unwrap().push((started, Instant::now()));
        }
        fn add_served(&self, run: &str, chars: u64, day: CountDay) {
            self.inner.add_served(run, chars, day);
        }
        async fn settle(&self) {
            self.inner.settle().await;
        }
    }
    let queued = Arc::new(Mutex::new(Vec::new()));
    let observed = Arc::new(Observed::default());
    let mut server = served_by_otto().await.with_call_observer(observed.clone());
    server.counting = Arc::new(Timed {
        inner: server.counting.clone(),
        queued: queued.clone(),
    });
    let body = call(&server, "ping", json!({})).await;
    assert_eq!(body["status"], "ok", "{body}");
    let queued = queued.lock().unwrap();
    let [(began, ended)] = queued.as_slice() else {
        panic!("one enqueue: {queued:?}")
    };
    let samples = observed.0.lock().unwrap();
    let [(elapsed, answered)] = samples.as_slice() else {
        panic!("one sample: {samples:?}")
    };
    assert!(
        *answered >= *ended,
        "the sample precedes the accounting enqueue"
    );
    assert!(
        answered.checked_sub(*elapsed).unwrap() <= *began,
        "the sample excludes the accounting enqueue"
    );
}

/// Shape samples cross the served router, including refused reads and a non-recall control.
#[tokio::test]
async fn latency_recall_shapes_follow_the_served_requests() {
    use crate::observe::{CallEnd, CallObserver, RecallShape};
    use RecallShape::*;
    use std::{
        sync::{Arc, Mutex},
        time::Duration,
    };
    #[derive(Default)]
    struct Observed {
        calls: Mutex<Vec<Duration>>,
        shapes: Mutex<Vec<(RecallShape, Duration)>>,
    }
    impl CallObserver for Observed {
        fn call_answered(&self, verb: &str, _: CallEnd, _: &str, elapsed: Duration) {
            if verb == "recall" {
                self.calls.lock().unwrap().push(elapsed);
            }
        }
        fn recall_answered(&self, shape: RecallShape, elapsed: Duration) {
            self.shapes.lock().unwrap().push((shape, elapsed));
        }
    }
    let observed = Arc::new(Observed::default());
    let server = served_by_otto().await.with_call_observer(observed.clone());
    crate::memory::testing::ensure(&server, "person:alpha").await;
    let written = call(
        &server,
        "capture",
        json!({"subject":"person:alpha", "content":"Reads the map"}),
    )
    .await;
    assert!(written["address"].is_string(), "{written}");
    let requests = [
        (json!({"subject":"person:alpha"}), Subject),
        (
            json!({"subject":"person:alpha", "facts":true}),
            SubjectFacts,
        ),
        (json!({"kind":"person"}), Kind),
        (json!({"view":"alpha"}), View),
        (
            json!({"subject":"person:alpha", "follow":{"depth":1}}),
            Follow,
        ),
        (json!({"records":[written["address"]]}), Records),
        (json!({"parent":"bot:otto"}), Selection),
    ];
    for (args, _) in &requests {
        let body = call(&server, "recall", args.clone()).await;
        assert!(body.is_object(), "{body}");
    }
    let ping = call(&server, "ping", json!({})).await;
    assert_eq!(ping["status"], "ok", "{ping}");
    let shapes = observed.shapes.lock().unwrap();
    assert_eq!(
        shapes.iter().map(|(shape, _)| *shape).collect::<Vec<_>>(),
        requests.iter().map(|(_, shape)| *shape).collect::<Vec<_>>()
    );
    assert_eq!(
        shapes
            .iter()
            .map(|(_, elapsed)| *elapsed)
            .collect::<Vec<_>>(),
        *observed.calls.lock().unwrap(),
        "each shape uses the total call's own sample"
    );
}

/// Accounting queues the answer moment without reading the instance on the answer path.
#[tokio::test]
async fn latency_accounting_does_not_read_instance_on_answer_path() {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    let reads = Arc::new(AtomicUsize::new(0));
    let server = served_by_otto().await;
    crate::memory::testing::ensure(&server, "person:alpha").await;
    let written = call(
        &server,
        "capture",
        json!({"subject":"person:alpha", "content":"Reads the map"}),
    )
    .await;
    assert!(written["address"].is_string(), "{written}");
    server.counting.settle().await;
    let before = crate::session::testing::run_named(&server, TEST_RUN).served_chars;
    let held = server.registry.lookup_key(TEST_SID).unwrap();
    assert!(
        held.card.is_some() && held.zone.is_none() && held.day.is_none(),
        "this run needs the instance frame for both call and served counts"
    );
    let server = server
        .clone()
        .with_reads(server.reads.clone().with_subject_fault({
            let reads = reads.clone();
            move |read, subject| {
                if read == "fields" && subject == "topic:instance" {
                    reads.fetch_add(1, Ordering::SeqCst);
                }
                Ok(())
            }
        }));
    let body = call(&server, "ping", json!({})).await;
    assert_eq!(body["status"], "ok", "{body}");
    assert_eq!(
        reads.load(Ordering::SeqCst),
        0,
        "date preparation reads the instance before handing back the answer"
    );
    server.counting.settle().await;
    assert!(
        crate::session::testing::run_named(&server, TEST_RUN).served_chars > before,
        "the served-character accounting path ran as well as the call counter"
    );
}
