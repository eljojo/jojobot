//! "The notes service lost what I was writing halfway. Did it keep it or not?"
//!
//! Every other story runs over a log that always answers. In this one the log
//! takes a write and its answer is lost. Nobody can say then whether the write is
//! kept, so the server ends, and the next one reads the log to find out. Until it
//! has ended it answers every question from what it held before that write.

use serde_json::json;

use super::dsl::Story;

/// **A write whose outcome is unknown is not served and not lost.** The caller is told that
/// nobody knows. A search and a recall go on without it, and no later write is taken. The next
/// server holds it, because the log did.
#[tokio::test]
async fn a_write_that_was_lost_halfway_is_found_after_the_restart() {
    use jojobot_domain::log::testing::{Fault, FaultLog};

    let story = Story::begin("bot:otto").await;
    let s = story.session().await.asking_whole();
    s.add("person:milhouse", "Milhouse").await;
    s.fact("person:milhouse", "allergic to shellfish").await;

    // ── the log takes the write, and its answer is lost ─────────────────────
    let lost = |words: &str| json!({"subject": "person:milhouse", "content": words, "provenance": "testimony"});
    story.log().inject(Fault::LandedWithNoFence).await;
    s.refused("capture", lost("collects marbles"))
        .await
        .holds_at("/refusal_code", "Indeterminate");

    // ── the server still answers, from before that write ────────────────────
    s.find("shellfish").await.says("allergic to shellfish");
    let held = s.recall("person:milhouse").await;
    held.says("allergic to shellfish")
        .never_says("collects marbles");
    s.refused("capture", lost("collects spoons")).await;
    story.writer.ended().await;

    // ── the next one reads the log ──────────────────────────────────────────
    let restarted = story.restarted().await;
    let s = restarted.session_carried_from(&s).await;
    s.find("marbles").await.says("collects marbles");
    s.recall("person:milhouse")
        .await
        .says("allergic to shellfish")
        .says("collects marbles")
        .never_says("collects spoons");

    s.wrap("a write was lost halfway, and the restart found it")
        .await;
}

/// **A write the log committed is findable by search.** The server is restarted over the log
/// an earlier server wrote, and each kind of write is made here and searched for straight
/// after: a capture, a correction, a retraction and a merge. The index follows each one.
///
/// The story used to start over a store whose whole-corpus read failed. A production boot
/// cannot start that way over the log, and the assertions below never established that the
/// index was behind, so only the sequence of writes and searches is kept.
#[tokio::test]
async fn a_write_that_lands_with_the_fold_behind_is_found_by_search() {
    let story = Story::begin("bot:otto").await;
    let earlier = story.session().await.asking_whole();
    earlier.add("person:milhouse", "Milhouse").await;
    let restarted = story.restarted().await;
    let s = restarted.session_carried_from(&earlier).await;
    s.add("person:apu", "Apu").await;

    // ── a capture ───────────────────────────────────────────────────────────
    let thimbles = s.fact("person:apu", "collects thimbles").await;
    s.find("thimbles").await.says("collects thimbles");

    // ── a correction ────────────────────────────────────────────────────────
    s.fact("person:milhouse", "counts thimbles").await;
    s.correct(&thimbles, "collects spoons").await;
    s.find("spoons").await.says("collects spoons");
    s.call("search", json!({"query": "thimbles", "limit": 20}))
        .await
        .says("counts thimbles")
        .never_says("collects");

    // ── a retraction ────────────────────────────────────────────────────────
    s.fact("person:apu", "collects marbles").await;
    s.retract(&thimbles, "written in error").await;
    s.find("collects")
        .await
        .says("collects marbles")
        .never_says("spoons");

    // ── a merge ─────────────────────────────────────────────────────────────
    s.add("person:lisa", "Lisa").await;
    s.fact("person:lisa", "plays the saxophone").await;
    s.find("saxophone").await.says("plays the saxophone");
    s.merge_entities("person:lisa", "person:apu", "one person filed twice", None)
        .await;
    let merged = s.find("saxophone").await;
    merged.says("plays the saxophone");
    merged.says("\"id\":\"person:apu\"");
    merged.never_says("\"id\":\"person:lisa\"");

    // ── a creation that carries its first claim, and an edit that carries one ─
    s.call(
        "add_entity",
        json!({
            "kind": "person", "handle": "bart", "name": "Bart", "source": "user-named",
            "sets": {"hobby": "skateboards"},
        }),
    )
    .await;
    s.find("Bart").await.says("\"hit\":\"entity\"");
    s.call(
        "update_entity",
        json!({
            "handle": "person:apu", "name": "Apu Upholsterer",
            "sets": {"trade": "upholstery"},
        }),
    )
    .await;
    s.call("search", json!({"query": "Upholsterer", "limit": 20}))
        .await
        .says("\"hit\":\"entity\"");

    s.wrap("wrote while the fold was behind and found every write by search")
        .await;
}
