//! **The metrics listener, as a scraper meets it.**
//!
//! These cases start the real binary, because the second listener is bound in
//! `main` and nowhere else: a router built in the test would prove the router
//! and not that the binary serves it. Each scrape is read with a strict
//! OpenMetrics parser, so a line a scraper would drop fails the case.

use std::collections::{BTreeMap, BTreeSet};
use std::process::Stdio;

use jojobot_adapters::testing::{Scratch, free_port};
use jojobot_mcp::observe::CallEnd;
use serde_json::{Value, json};
use tokio::io::AsyncBufReadExt;

/// A running binary and what it printed up to its serving line.
struct Running {
    child: tokio::process::Child,
    http_port: u16,
    printed: Vec<String>,
    _scratch: Scratch,
}

/// **The real binary over a store of its own**, with `metrics_port` set as its
/// metrics address when there is one. Returns once the serving line is printed.
async fn running(name: &str, metrics_port: Option<u16>) -> Running {
    let state_dir = jojobot_adapters::testing::scratch_path(name);
    let _ = std::fs::remove_dir_all(&state_dir);
    std::fs::create_dir_all(&state_dir).expect("a scratch directory");
    let scratch = Scratch(state_dir.clone());
    let binary = jojobot_exercise::room::server_binary().expect("a jojobot binary to run");
    let mut command = tokio::process::Command::new(&binary);
    command
        .env("STATE_DIRECTORY", &state_dir)
        .env("JOJOBOT_STORE_PORT", free_port().to_string())
        .env("JOJOBOT_BIND", "127.0.0.1:0")
        .env("JOJOBOT_ALLOW_NO_AUTH", "1")
        .env_remove("JOJOBOT_ISSUER")
        .env_remove("JOJOBOT_METRICS_BIND")
        .env("RUST_LOG", "info")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    if let Some(port) = metrics_port {
        command.env("JOJOBOT_METRICS_BIND", format!("127.0.0.1:{port}"));
    }
    let mut child = command.spawn().expect("the binary runs");
    let stdout = child.stdout.take().expect("stdout was piped");
    let mut lines = tokio::io::BufReader::new(stdout).lines();
    let mut printed = Vec::new();
    let served = tokio::time::timeout(jojobot_exercise::room::READY_TIMEOUT, async {
        while let Ok(Some(line)) = lines.next_line().await {
            let serving = line.contains("serving http://");
            printed.push(line);
            if serving {
                return true;
            }
        }
        false
    })
    .await
    .unwrap_or(false);
    assert!(
        served,
        "the binary never reached its serving line: {printed:#?}"
    );
    let http_port = printed
        .last()
        .and_then(|line| jojobot_adapters::testing::served_port(line))
        .expect("the serving line names a port");
    // The rest of what it prints is not read; draining it keeps a full pipe
    // from stopping the server.
    tokio::spawn(async move { while let Ok(Some(_)) = lines.next_line().await {} });
    Running {
        child,
        http_port,
        printed,
        _scratch: scratch,
    }
}

fn parse(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("an answer in JSON ({e}): {text}"))
}

/// Every sample of a scrape, as its family's name and its labels.
fn samples(text: &str) -> Vec<(String, BTreeMap<String, String>)> {
    let exposition = openmetrics_parser::openmetrics::parse_openmetrics(text)
        .unwrap_or_else(|e| panic!("a scrape a strict parser reads ({e}):\n{text}"));
    let mut all = Vec::new();
    for (name, family) in &exposition.families {
        for sample in family.iter_samples() {
            let labels = sample
                .get_labelset()
                .unwrap_or_else(|e| panic!("labels that fit their family ({e})"))
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            all.push((name.clone(), labels));
        }
    }
    all
}

fn has(
    samples: &[(String, BTreeMap<String, String>)],
    family: &str,
    labels: &[(&str, &str)],
) -> bool {
    samples.iter().any(|(name, held)| {
        name == family
            && labels
                .iter()
                .all(|(k, v)| held.get(*k).map(String::as_str) == Some(*v))
    })
}

/// The values the `site` label of the seam lock histograms can take.
const SEAM_SITES: [&str; 33] = [
    "admit_behind",
    "admit_check",
    "admit_import",
    "apply",
    "behind",
    "boot_report",
    "catch_up_apply",
    "catch_up_cursor",
    "catch_up_finish",
    "catch_up_reset",
    "claims_check",
    "claims_settle_apply",
    "claims_settle",
    "claims_settle_cursor",
    "claims_settle_finish",
    "commit_check",
    "commit_head",
    "commit_unknown",
    "conflict_after",
    "conflict_before",
    "family_lend",
    "holds_through",
    "import_check",
    "import_plan",
    "ledger_read",
    "members_check",
    "number_claims",
    "served_read",
    "session_mark",
    "settle",
    "snapshot",
    "spend_id",
    "staged_unknown",
];

/// The values the `rail` label of the store operation series can take.
const STORE_RAILS: [&str; 4] = ["teachings", "mailboxes", "sessions", "requests"];

#[tokio::test]
async fn a_scrape_reads_the_numbers_of_the_calls_made_and_the_main_listener_has_no_metrics() {
    let metrics_port = free_port();
    let server = running("jojobot-metrics-on", Some(metrics_port)).await;
    assert!(
        server.printed.iter().any(|line| line.contains(&format!(
            "serving metrics http://127.0.0.1:{metrics_port}/metrics"
        ))),
        "the metrics listener is bound before the serving line: {:#?}",
        server.printed
    );

    let surface = jojobot_exercise::surface::Surface::connect(&format!(
        "http://127.0.0.1:{}/mcp",
        server.http_port
    ))
    .await
    .expect("connecting to the real binary");
    let booted = parse(
        &surface
            .call("start_here", json!({"bot": "assistant", "brief": true}))
            .await,
    );
    let sid = booted
        .pointer("/session/sid")
        .and_then(Value::as_str)
        .unwrap_or_else(|| panic!("a boot hands back a sid: {booted}"))
        .to_string();
    let run = booted
        .pointer("/session/run")
        .and_then(Value::as_str)
        .unwrap_or_else(|| panic!("a boot names its run: {booted}"))
        .to_string();
    let made = parse(
        &surface
            .call(
                "add_entity",
                json!({
                    "kind": "person", "handle": "milhouse", "name": "Milhouse",
                    "source": "user-named", "sid": sid,
                }),
            )
            .await,
    );
    assert_ne!(made["status"], "blocked", "{made}");
    // A bot a caller made: its box is counted, and never under its name.
    let colleague = parse(
        &surface
            .call(
                "add_entity",
                json!({
                    "kind": "bot", "handle": "nelson", "name": "Nelson",
                    "source": "user-named", "sid": sid,
                }),
            )
            .await,
    );
    assert_ne!(colleague["status"], "blocked", "{colleague}");
    let captured = parse(
        &surface
            .call(
                "capture",
                json!({
                    "subject": "person:milhouse", "content": "lends Bart a quartzite marble",
                    "provenance": "testimony", "sid": sid, "request_id": "marble-one",
                }),
            )
            .await,
    );
    assert_ne!(captured["status"], "blocked", "{captured}");
    // A capture on a thing nobody made is refused, and the call is counted with
    // the word that says who fixes it.
    let refused = parse(
        &surface
            .call(
                "capture",
                json!({
                    "subject": "person:nelson", "content": "says haw-haw",
                    "provenance": "testimony", "sid": sid,
                }),
            )
            .await,
    );
    assert_eq!(refused["status"], "blocked", "{refused}");
    let refused_with = refused["fix_by"]
        .as_str()
        .unwrap_or_else(|| panic!("a refusal names who fixes it: {refused}"))
        .to_string();
    let posted = parse(
        &surface
            .call(
                "post_message",
                json!({"to": "assistant", "subject": "a note", "body": "the marble is back", "sid": sid}),
            )
            .await,
    );
    let message = posted["id"]
        .as_str()
        .unwrap_or_else(|| panic!("a post names its message: {posted}"))
        .to_string();
    let verbs: BTreeSet<String> = surface
        .tools_for_the_model()
        .await
        .expect("the verb list")
        .iter()
        .filter_map(|tool| tool["name"].as_str().map(str::to_string))
        .collect();

    let client = reqwest::Client::new();
    let main = client
        .get(format!("http://127.0.0.1:{}/metrics", server.http_port))
        .send()
        .await
        .expect("the main listener answers");
    assert_eq!(main.status(), 404, "the main listener serves no metrics");

    let scraped = client
        .get(format!("http://127.0.0.1:{metrics_port}/metrics"))
        .send()
        .await
        .expect("the metrics listener answers");
    assert_eq!(scraped.status(), 200);
    let content_type = scraped
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_string();
    assert!(
        content_type.starts_with("application/openmetrics-text"),
        "{content_type}"
    );
    let text = scraped.text().await.expect("a body");
    let all = samples(&text);

    // **Every label value is from a closed set**, and nothing a caller wrote
    // or the store holds rides on one.
    let ends: BTreeSet<&str> = CallEnd::ALL.iter().map(|end| end.as_str()).collect();
    let words_written = [
        "milhouse",
        "nelson",
        "quartzite",
        "marble",
        sid.as_str(),
        run.as_str(),
        message.as_str(),
    ];
    for (family, labels) in &all {
        for (key, value) in labels {
            assert!(
                !words_written.iter().any(|word| value.contains(word)),
                "{family}{{{key}={value:?}}} carries something a caller wrote or the store holds"
            );
            let closed = match key.as_str() {
                "route" => {
                    value == "/healthz"
                        || value == "/.well-known/oauth-protected-resource"
                        || value.starts_with("/mcp")
                }
                "status" => value.len() == 3 && value.chars().all(|c| c.is_ascii_digit()),
                "verb" => verbs.contains(value) || value == "unserved",
                "refusal_code" => {
                    jojobot_mcp::observe::bounded_refusal_code(value) == value.as_str()
                }
                "outcome" if family.starts_with("jojobot_store_operation") => {
                    matches!(value.as_str(), "ok" | "refused" | "store_error")
                }
                "outcome" => ends.contains(value.as_str()),
                "rail" => STORE_RAILS.contains(&value.as_str()),
                "site" => SEAM_SITES.contains(&value.as_str()),
                "operation" => {
                    use jojobot_adapters::observe::TeachingOperation;
                    use jojobot_domain::log::watch::Operation;
                    TeachingOperation::ALL.iter().any(|op| op.as_str() == value)
                        || Operation::ALL.iter().any(|op| op.as_str() == value)
                }
                "kind" => {
                    jojobot_domain::memory::kinds::SHIPPED.contains(&value.as_str())
                        || value == "other"
                }
                "mailbox" => {
                    jojobot_mcp::seed::SHIPPED_BOTS
                        .iter()
                        .any(|(handle, _)| handle.strip_prefix("bot:") == Some(value.as_str()))
                        || value == "operator"
                        || value == "other"
                }
                "state" => matches!(value.as_str(), "new" | "read" | "processed"),
                "read" => matches!(
                    value.as_str(),
                    "sessions" | "mail" | "things" | "payload" | "allocator"
                ),
                "family" => value == "referring_to",
                "reason" => jojobot_adapters::log_snapshot::Skip::ALL
                    .iter()
                    .any(|skip| skip.name() == value),
                "version" => value == jojobot_mcp::observe::VERSION,
                "build" => value == jojobot_mcp::observe::BUILD,
                "le" => value == "+Inf" || value.parse::<f64>().is_ok(),
                _ => false,
            };
            assert!(
                closed,
                "{family}{{{key}={value:?}}} is not from a closed set:\n{text}"
            );
        }
    }

    for family in [
        "jojobot_seam_lock_wait_seconds",
        "jojobot_seam_lock_hold_seconds",
    ] {
        // The sites a served write and a served read pass through.
        for site in [
            "admit_behind",
            "admit_check",
            "admit_import",
            "apply",
            "claims_check",
            "claims_settle",
            "commit_check",
            "commit_head",
            "members_check",
            "number_claims",
            "served_read",
            "session_mark",
        ] {
            assert!(has(&all, family, &[("site", site)]), "{site}: {text}");
        }
    }
    assert!(has(&all, "jojobot_build", &[]), "{text}");
    let silent: Vec<_> = STORE_RAILS
        .into_iter()
        .filter(|rail| {
            !has(
                &all,
                "jojobot_store_operation_duration_seconds",
                &[("rail", rail), ("outcome", "ok")],
            )
        })
        .collect();
    assert!(
        silent.is_empty(),
        "the production assembly times no operation on {silent:?}: {text}"
    );
    assert!(has(&all, "jojobot_uptime_seconds", &[]), "{text}");
    assert!(
        has(
            &all,
            "jojobot_mcp_calls",
            &[("verb", "add_entity"), ("outcome", "answered")]
        ),
        "{text}"
    );
    assert!(
        has(
            &all,
            "jojobot_mcp_calls",
            &[("verb", "capture"), ("outcome", "answered")]
        ),
        "{text}"
    );
    let post_calls: f64 = text
        .lines()
        .filter(|line| {
            line.starts_with("jojobot_mcp_calls_total{")
                && line.contains("verb=\"post_message\"")
                && line.contains("outcome=\"answered\"")
        })
        .map(|line| {
            line.split_whitespace()
                .nth(1)
                .expect("a counter value")
                .parse::<f64>()
                .expect("a numeric counter")
        })
        .sum();
    assert_eq!(
        post_calls, 1.0,
        "the one served Mail post is counted: {text}"
    );
    assert!(
        has(
            &all,
            "jojobot_mcp_calls",
            &[("verb", "capture"), ("outcome", refused_with.as_str())]
        ),
        "{text}"
    );
    assert!(
        has(
            &all,
            "jojobot_mcp_call_duration_seconds",
            &[("verb", "capture")]
        ),
        "{text}"
    );
    assert!(
        has(&all, "jojobot_http_requests", &[("status", "200")]),
        "{text}"
    );
    assert!(
        has(&all, "jojobot_http_request_duration_seconds", &[]),
        "{text}"
    );
    assert!(has(&all, "jojobot_things", &[("kind", "person")]), "{text}");
    assert!(
        has(
            &all,
            "jojobot_mail_messages",
            &[("mailbox", "assistant"), ("state", "new")]
        ),
        "{text}"
    );
    assert!(
        has(
            &all,
            "jojobot_mail_messages",
            &[("mailbox", "other"), ("state", "new")]
        ),
        "a box a caller made is counted as other: {text}"
    );
    assert!(has(&all, "jojobot_sessions_live", &[]), "{text}");
    for read in ["sessions", "mail", "things", "payload", "allocator"] {
        assert!(
            has(&all, "jojobot_scrape_read_ok", &[("read", read)]),
            "{text}"
        );
    }
    // **The State a real store lends is counted**: the server held things and claims.
    assert!(
        text.lines()
            .find(|line| line.starts_with("jojobot_payload_bytes "))
            .and_then(|line| line.rsplit(' ').next()?.parse::<f64>().ok())
            .is_some_and(|bytes| bytes > 0.0),
        "the payload of a real store's State: {text}"
    );
    assert!(
        text.lines()
            .filter(|line| line.starts_with("jojobot_scrape_read_ok"))
            .all(|line| line.ends_with(" 1")),
        "every read a scrape made answered: {text}"
    );

    surface.finish().await;
    let mut child = server.child;
    let _ = child.start_kill();
    let _ = child.wait().await;
}

#[tokio::test]
async fn with_no_metrics_address_the_binary_binds_no_metrics_listener() {
    let server = running("jojobot-metrics-off", None).await;
    assert!(
        !server
            .printed
            .iter()
            .any(|line| line.contains("serving metrics")),
        "no metrics listener is bound: {:#?}",
        server.printed
    );
    let main = reqwest::get(format!("http://127.0.0.1:{}/metrics", server.http_port))
        .await
        .expect("the main listener answers");
    assert_eq!(main.status(), 404);
    let mut child = server.child;
    let _ = child.start_kill();
    let _ = child.wait().await;
}

/// **The binary with a metrics address boots to its serving line.** The metrics
/// wrappers sit under every port, so the frames of the boot and of the first jobs
/// of the writer are deeper than without them; a worker thread with too small a
/// stack aborts the process there, before it prints that it serves.
#[tokio::test]
async fn with_a_metrics_address_the_binary_reaches_its_serving_line() {
    let served = running("jojobot-metrics-boots", Some(free_port())).await;
    assert!(
        served
            .printed
            .iter()
            .any(|line| line.contains("serving http://")),
        "the binary printed its serving line: {:?}",
        served.printed
    );
}

/// **The heap series describe jemalloc's heap, in the binary that runs on it.** The
/// server allocates through jemalloc, so the bytes in use and the bytes the allocator
/// keeps beyond them are jemalloc's own statistics (`stats.allocated`, and
/// `stats.resident` less it). glibc's totals described an idle arena there: a heap of a
/// few kilobytes that read as healthy. A booted server's live heap is megabytes, and it
/// cannot exceed what the process holds resident, nor can heap plus retained.
/// The live heap also holds at least the bytes of text the State holds, which
/// `jojobot_payload_bytes` counts.
#[tokio::test]
async fn the_binary_reports_the_heap_jemalloc_holds_and_what_it_keeps_beyond_it() {
    let metrics_port = free_port();
    let _server = running("jojobot-metrics-heap", Some(metrics_port)).await;
    let text = reqwest::get(format!("http://127.0.0.1:{metrics_port}/metrics"))
        .await
        .expect("the metrics listener answers")
        .text()
        .await
        .expect("a body");
    let value = |name: &str| -> f64 {
        text.lines()
            .find(|line| line.starts_with(&format!("{name} ")))
            .and_then(|line| line.split_whitespace().last()?.parse().ok())
            .unwrap_or_else(|| panic!("no {name} on the scrape:\n{text}"))
    };
    let heap = value("process_heap_in_use_bytes");
    let retained = value("process_allocator_retained_bytes");
    let resident = value("process_resident_memory_bytes");
    let payload = value("jojobot_payload_bytes");
    assert!(
        heap >= payload,
        "the live heap {heap} is below the payload bytes {payload} the State holds"
    );
    assert!(
        heap > 2.0 * 1024.0 * 1024.0,
        "a booted server's live heap is more than 2 MiB, the reading is {heap}"
    );
    assert!(
        heap <= resident,
        "the live heap {heap} exceeds the resident bytes {resident}"
    );
    assert!(
        heap + retained <= resident,
        "heap {heap} and what the allocator keeps beyond it {retained} exceed resident {resident}"
    );
}
