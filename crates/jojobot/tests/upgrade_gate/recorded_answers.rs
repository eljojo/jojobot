//! **The answers the last deployed release gave over its mail and runs.** The recorder
//! asks that release and keeps the answers beside its dump. This build gives them again.
use super::super::*;

#[tokio::test]
async fn the_last_deployed_store_gives_the_mail_and_run_answers_it_gave() {
    let restored = restore_a_fixture(&fixture_dir(), "recorded-answers").await;
    // Before this build starts, which posts its release notes into a box.
    let mut store = open_the_store(&restored.state_dir, restored.store_port).await;
    old_rows::the_log_gives_the_recorded_mail_answers(store.pool(), &fixture_dir()).await;
    store.stop().await;

    let booted = boot_current(&restored.state_dir, restored.store_port, &restored.git_ref).await;
    let surface = Surface::connect(&format!("http://127.0.0.1:{}/mcp", booted.http_port))
        .await
        .expect("connecting to the current binary");
    the_recorded_runs_read_back(&surface, &fixture_dir()).await;
    surface.finish().await;
    booted.stop().await;
}

async fn answer(surface: &Surface, verb: &str, args: serde_json::Value) -> serde_json::Value {
    let text = surface.call(verb, args).await;
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{verb} answers JSON: {e}: {text}"))
}

async fn the_recorded_runs_read_back(surface: &Surface, fixture: &str) {
    let path = format!("{fixture}/run_behavior.json");
    let oracle: serde_json::Value = serde_json::from_slice(
        &std::fs::read(&path).unwrap_or_else(|e| panic!("reading {path}: {e}")),
    )
    .expect("the run oracle is JSON");
    assert_eq!(oracle["version"], 1);
    let bots = oracle["bots"].as_array().expect("the oracle holds bots");
    assert!(!bots.is_empty(), "the run oracle is not empty");
    for bot in bots {
        let name = bot["bot"].as_str().expect("a bot's handle");
        let runs = bot["runs"].as_array().expect("the bot's runs");
        assert!(!runs.is_empty(), "{name} has recorded runs");
        // **In the recording's day**, so this boot's sweep closes none of its runs.
        let today = runs
            .iter()
            .map(|run| run["listed"]["started_at"].as_str().expect("a start"))
            .max()
            .map(|at| &at[..10])
            .unwrap();
        let slug = name.strip_prefix("bot:").expect("a bot's handle");
        let boot = answer(
            surface,
            "start_here",
            json!({"bot": slug, "brief": true, "resume": "new", "today": today}),
        )
        .await;
        let sid = boot["session"]["sid"]
            .as_str()
            .unwrap_or_else(|| panic!("{name} boots: {boot}"));
        let listing = answer(surface, "list_runs", json!({"sid": sid, "limit": 100})).await;
        let listed = listing["runs"]
            .as_array()
            .unwrap_or_else(|| panic!("{name} lists its runs: {listing}"));
        for recorded in runs {
            let expected = &recorded["listed"];
            let run = expected["run"].as_str().expect("a run has a name");
            let actual = listed
                .iter()
                .find(|held| held["run"] == run)
                .unwrap_or_else(|| panic!("{name}: the recorded run {run} is listed: {listing}"));
            // The gate gives the holder's run a new key, which moves its newest beat.
            for key in ["working_on", "state", "started_at", "entry_count"] {
                assert_eq!(actual[key], expected[key], "{name} {run}: {key}");
            }
            let read = answer(
                surface,
                "recall",
                json!({"sid": sid, "kind": "session", "prose": true,
                       "fields": [{"key": "sid", "value": run}]}),
            )
            .await;
            assert_eq!(
                read["objects"][0]["prose"], recorded["prose"],
                "{name} {run}: chronology"
            );
        }
    }
}
