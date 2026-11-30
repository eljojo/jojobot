//! The configured binary frees a seat when the writer unstars the oldest rule.
//! A star into full seats is decided over the claims State, so the unstar the
//! refusal asks for has to reach that State and not only the rows.

use std::process::Stdio;

use jojobot_adapters::testing::{Scratch, free_port, wait_for_serving_line};
use jojobot_exercise::surface::Surface;
use serde_json::{Value, json};

#[tokio::test]
async fn the_real_binary_lets_a_star_in_after_the_oldest_rule_is_unstarred() {
    let scratch = Scratch::new("binary-unstar-seat");
    let http_port = free_port();
    let store_port = free_port();
    let binary = jojobot_exercise::room::server_binary().expect("the built jojobot binary");
    let mut child = tokio::process::Command::new(binary)
        .env("STATE_DIRECTORY", &scratch.0)
        .env("JOJOBOT_STORE_PORT", store_port.to_string())
        .env("JOJOBOT_BIND", format!("127.0.0.1:{http_port}"))
        .env("JOJOBOT_ALLOW_NO_AUTH", "1")
        .env("JOJOBOT_TODAY", "2026-09-30")
        .env_remove("JOJOBOT_ISSUER")
        .env("RUST_LOG", "info")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .expect("the binary runs");
    let _serving = wait_for_serving_line(
        &mut child,
        jojobot_exercise::room::READY_TIMEOUT,
        "serving http://",
    )
    .await
    .unwrap_or_else(|failure| panic!("the configured binary {failure}"));
    let surface = Surface::connect(&format!("http://127.0.0.1:{http_port}/mcp"))
        .await
        .expect("connecting to the binary");
    let started = surface
        .must("start_here", json!({"bot": "assistant", "brief": true}))
        .await
        .expect("the shipped assistant boots");
    let sid = started["session"]["sid"]
        .as_str()
        .unwrap_or_else(|| panic!("the boot hands back a session: {started}"))
        .to_string();

    let rules = [
        "Nothing before 10am.",
        "Keep every reply short.",
        "Never book on a Sunday.",
        "Ask before spending.",
        "Say the day of the week.",
        "Write times in twenty-four hours.",
    ];
    let mut addresses = Vec::new();
    for rule in &rules[..5] {
        let said = surface
            .must(
                "capture",
                json!({"subject": "bot:assistant", "content": rule,
                       "provenance": "testimony", "fields": {"starred": "true"},
                       "sid": sid}),
            )
            .await
            .expect("each of the first five stars lands");
        assert_eq!(said["success"], true, "{said}");
        addresses.push(
            said["address"]
                .as_str()
                .expect("the landed rule has an address")
                .to_string(),
        );
    }
    let refused: Value = serde_json::from_str(
        &surface
            .call(
                "capture",
                json!({"subject": "bot:assistant", "content": rules[5],
                   "provenance": "testimony", "fields": {"starred": "true"}, "sid": sid}),
            )
            .await,
    )
    .expect("the sixth capture answers");
    assert_eq!(refused["status"], "blocked", "{refused}");
    assert_eq!(refused["wrote"], false, "{refused}");
    let seated: Vec<&str> = refused["seated"]
        .as_array()
        .expect("the seated rules are named")
        .iter()
        .map(|rule| rule["address"].as_str().expect("a seated address"))
        .collect();
    assert_eq!(seated.len(), 5, "{refused}");
    for address in &addresses {
        assert!(seated.contains(&address.as_str()), "{refused}");
    }
    let oldest = &addresses[0];
    let unstarred = surface
        .must(
            "update_fact",
            json!({"address": oldest, "fields": {"starred": "false"}, "sid": sid}),
        )
        .await
        .expect("the oldest rule is unstarred");
    assert_eq!(unstarred["success"], true, "{unstarred}");
    assert_eq!(unstarred["address"], oldest.as_str(), "{unstarred}");
    let again = surface
        .must(
            "capture",
            json!({"subject": "bot:assistant", "content": rules[5],
                   "provenance": "testimony", "fields": {"starred": "true"}, "sid": sid}),
        )
        .await
        .expect("the sixth star lands once a seat is free");
    assert_eq!(again["success"], true, "{again}");
    let address = again["address"]
        .as_str()
        .expect("the sixth rule has an address");
    assert!(!addresses.iter().any(|old| old == address), "{again}");
    let recalled = surface
        .must(
            "recall",
            json!({"subject": "bot:assistant", "facts": true, "sid": sid}),
        )
        .await
        .expect("the starred rule reads back");
    let rule = recalled["objects"][0]["facts"]
        .as_array()
        .expect("the rules are returned")
        .iter()
        .find(|rule| rule["address"] == address)
        .expect("the sixth rule was stored");
    assert_eq!(rule["fields"]["starred"], "true", "{recalled}");
    assert_eq!(rule["content"], rules[5], "{recalled}");
    surface.finish().await;
    child.start_kill().expect("the binary stops");
    child.wait().await.expect("the binary is reaped");
}
