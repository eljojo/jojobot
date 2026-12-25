//! The run behavior oracle comes from the deployed MCP, not today's run reads.
use super::RecordingSurface;
use serde_json::{Value, json};

/// The word each journal beat carries, so a recorded chronology is never empty.
const BEAT: &str = "kettle";

/// Each recorded bot writes one journal beat in its run.
pub(super) async fn seed(surface: &RecordingSurface, sessions: &[(String, String)]) {
    for (bot, sid) in sessions {
        surface
            .must(
                "journal",
                json!({"sid": sid, "entry": format!("{BEAT} beat of {bot}")}),
            )
            .await
            .expect("the bot journals in its run");
    }
}

/// What the deployed build answers about every run of each recorded bot. The gate
/// reads the same runs with the same calls.
pub(super) async fn record(surface: &RecordingSurface, sessions: &[(String, String)]) -> Value {
    let mut bots = Vec::new();
    for (bot, sid) in sessions {
        let listed = surface
            .must("list_runs", json!({"sid": sid, "limit": 100}))
            .await
            .expect("the bot lists its runs");
        let listed = listed["runs"].as_array().expect("a list of runs");
        let mut runs = Vec::new();
        for held in listed {
            let name = held["run"].as_str().expect("a run has a name");
            let read = surface
                .must(
                    "recall",
                    json!({"sid": sid, "kind": "session", "prose": true,
                           "fields": [{"key": "sid", "value": name}]}),
                )
                .await
                .expect("the bot reads its run");
            let prose = read["objects"][0]["prose"]
                .as_str()
                .unwrap_or_else(|| panic!("the run {name} has no chronology: {read}"));
            runs.push(json!({"listed": held, "prose": prose}));
        }
        assert!(
            runs.iter().any(|run| run["prose"]
                .as_str()
                .is_some_and(|text| text.contains(BEAT))),
            "the recorded runs of {bot} hold its journal beat: {runs:?}"
        );
        bots.push(json!({"bot": bot, "runs": runs}));
    }
    json!({"version": 1, "bots": bots})
}
