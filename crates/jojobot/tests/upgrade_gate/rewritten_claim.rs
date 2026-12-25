//! **A claim the last deployed release rewrote keeps its history.** The recorder
//! keeps that release's answers beside its dump. This build gives them again.
use super::super::*;

#[tokio::test]
async fn the_last_deployed_store_gives_the_rewritten_claim_history_it_gave() {
    let directory = fixture_dir();
    let path = format!("{directory}/claim_behavior.json");
    let oracle: serde_json::Value = serde_json::from_slice(
        &std::fs::read(&path).unwrap_or_else(|e| panic!("reading {path}: {e}")),
    )
    .expect("the claim oracle is JSON");
    let reads = oracle["reads"].as_array().expect("the oracle holds reads");
    assert_eq!(reads.len(), 2, "the claim's writes and the key's writes");

    let restored = restore_a_fixture(&directory, "rewritten-claim").await;
    let booted = boot_current(&restored.state_dir, restored.store_port, &restored.git_ref).await;
    let surface = Surface::connect(&format!("http://127.0.0.1:{}/mcp", booted.http_port))
        .await
        .expect("connecting to the current binary");
    let boot = surface
        .call(
            "start_here",
            json!({"bot": "assistant", "brief": true, "resume": "new"}),
        )
        .await;
    let boot: serde_json::Value = serde_json::from_str(&boot).expect("a boot answers JSON");
    for read in reads {
        let mut args = read["args"].clone();
        args["sid"] = boot["session"]["sid"].clone();
        let text = surface.call("recall", args).await;
        let answer: serde_json::Value = serde_json::from_str(&text).expect("recall answers JSON");
        let part = read["part"].as_str().expect("a part of the answer");
        assert_eq!(answer["objects"][0][part], read["answer"], "{part}: {text}");
    }
    surface.finish().await;
    booted.stop().await;
}
