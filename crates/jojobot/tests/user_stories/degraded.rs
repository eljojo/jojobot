//! "The notes service was down when I started this morning. It came back, and
//! then it went away again."
//!
//! Every other story runs against a store that is always there. This one is
//! about the half of the surface that only exists when it is not: `search`
//! reads an in-process index, so a store it could not read leaves material
//! missing, and an answer that came back without saying so would read as
//! "nothing says that".
//!
//! The session never learns the store is a store. What it gets is its own
//! position — whether this answer covered everything, and which way it is
//! behind when it did not — and the verb that reads past the index.

use serde_json::json;

use super::dsl::Story;

/// **A search while the State may be behind the log says which way it is behind.** The
/// claims State answers every read, so a store that goes away leaves an answer whole; what
/// an answer can miss is a commit whose outcome is unknown, which the State may not hold.
/// While the State is like that the answer says `unsettled`, and says so beside the hits it
/// found; once the State is level with the log it says nothing. `recall` of a person is the State's and
/// still answers, and it may miss the same write, so the note does not call it complete.
/// The `unscanned` half is gone: a boot cannot complete without the store, so no production
/// server starts with its corpus unread. **Staging, not production**: the story holds the
/// coverage condition of a commit with an unknown outcome until it clears it. A normal
/// writer turn can settle the real seam and must not erase this fixture.
#[tokio::test]
async fn a_session_searching_a_degraded_jojobot_is_told_what_its_answer_is_missing() {
    let story = Story::begin("bot:otto").await;
    let s = story.session().await.asking_whole();

    // ── something recorded while everything worked, and a merge beside it ────
    s.add("person:milhouse", "Milhouse").await;
    s.fact("person:milhouse", "allergic to shellfish").await;
    s.add("person:homer", "Homer").await;
    s.add("person:marge", "Marge").await;
    s.merge_entities(
        "person:marge",
        "person:homer",
        "one person filed twice",
        None,
    )
    .await;
    let whole = s.find("shellfish").await;
    whole.says("\"searched\":true").never_says("\"behind\"");
    whole.says("allergic to shellfish");

    // ── a commit of unknown outcome ─────────────────────────────────────────
    //
    // The index holds what it read and the State answers, but the last commit may have
    // written what neither holds: the answer says it is behind.
    story.writer.set_behind(true);
    story.writer.run_as_a_job(async {}).await;
    let unsettled = s.find("shellfish").await;
    unsettled.says("\"searched\":true");
    unsettled.says("\"behind\":\"unsettled\"");
    unsettled.says("allergic to shellfish");
    // `recall` of a person is the State's: the store is not asked.
    s.recall("person:milhouse")
        .await
        .says("allergic to shellfish");

    // ── the log is settled again ──────────────────────────────────────────────
    story.writer.set_behind(false);
    let again = s.find("shellfish").await;
    again.says("\"searched\":true").never_says("\"behind\"");
    again.says("allergic to shellfish");

    s.wrap("searched through a store that came and went, and was told so")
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
