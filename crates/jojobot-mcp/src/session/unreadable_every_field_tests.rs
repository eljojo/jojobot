//! **A State the writer cannot lend is answered with retry, never with a person.** A run is
//! held whole in the log: a damaged start time, state or entry cannot be written to it, and an
//! imported cell that could not be read is kept as an observation that `list_runs` names. What
//! is left to prove is the outage: a write on a run, while the State cannot be lent, comes back
//! as one to send again.

use super::testing::*;
use crate::harness::*;
use crate::memory::testing::{capture_args, ensure};
use crate::session::WrapSessionArgs;
use rmcp::handler::server::wrapper::Parameters;
use std::sync::Arc;

async fn capture_as(jojobot: &crate::Jojobot, key: &str, content: &str) -> serde_json::Value {
    json_of(
        &jojobot
            .capture(Parameters(crate::memory::CaptureArgs {
                sid: Some(key.to_string()),
                ..capture_args("thread:alpha", content)
            }))
            .await
            .expect("capture answers"),
    )
}

/// **A State that cannot be lent is still `retry`.** A run reopened with its wrap code writes
/// inside its window; the same write, with the State refused, is blocked with retry and
/// nothing is written.
#[tokio::test]
async fn an_unreachable_state_is_still_retry() {
    let (jojobot, served) = with_sessions_port_and_memory(Arc::new(InMemorySessions::new()));
    let (jojobot, faults) = crate::session::faults::SessionFaults::over(&served, jojobot);
    make_bot(&jojobot, "gamma").await;
    ensure(&jojobot, "thread:alpha").await;
    let first = booted(&jojobot, "gamma").await;
    journal_entry(&jojobot, &first, "started").await;
    let wrapped = json_of(
        &jojobot
            .wrap_session(Parameters(WrapSessionArgs {
                story: "done".into(),
                sid: first,
            }))
            .await
            .expect("wrap answers"),
    );
    let code = wrapped["wrap_code"].as_str().expect("a code").to_string();
    let reopened = boot_answering(&jojobot, "gamma", &code).await;
    let key = reopened["session"]["sid"]
        .as_str()
        .unwrap_or_else(|| panic!("the code reopens the run: {reopened}"))
        .to_string();
    let inside = capture_as(&jojobot, &key, "the bus leaves at eight").await;
    assert_ne!(inside["status"], "blocked", "{inside}");

    faults.read_down(true);
    let refused = capture_as(&jojobot, &key, "the bus leaves at nine").await;
    assert_eq!(refused["status"], "blocked", "{refused}");
    assert_eq!(refused["wrote"], false, "{refused}");
    assert_eq!(refused["fix_by"], "retry", "{refused}");
}
