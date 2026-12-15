//! "What did I decide about the kiln last week? I know I wrote it down
//! somewhere."
//!
//! A bot's own working history is a thing it should be able to find the way it
//! finds everything else — through the front door, without knowing which store
//! the answer sits in. Search is the bot's Spotlight: what is its own, and what
//! is the operator's and shared.
//!
//! And the half that has no equivalent anywhere else on the surface: **a run is
//! its owner's alone.** Another bot's chronology is not this one's to read, and
//! a bot searching its own history must be able to tell "there is nothing"
//! from "that is not yours" — which it cannot, if both come back empty.

use super::dsl::Story;

#[tokio::test]
async fn a_bot_finds_its_own_past_work_and_not_another_bots() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    // ── last week · a run that wrote something down ─────────────────────────
    s.add("thing:gravel-bike", "The Gravel Bike").await;
    // The colleague, stood up from inside a session: the door mints no
    // identity, so somebody has to create one before it can be booted.
    s.add("bot:gamma", "Gamma").await;
    s.journal("settled the damper question: it stays hand-cut for now")
        .await;
    s.wrap("the damper decision, recorded").await;

    // ── another bot, working on its own thing the same week ─────────────────
    let other = story.as_bot("bot:gamma").await;
    other
        .journal("looked at the damper too and came to the opposite view")
        .await;
    other.wrap("gamma's own reading of the damper").await;

    // ── today · a new run of the first bot goes looking ─────────────────────
    let s = story.session().await;

    let found = s.find("damper").await;

    // The positive first, and everything below depends on it: the bot's own
    // beat comes back through the ordinary front door, with no second verb and
    // no flag to know about.
    found.says("\"hit\":\"session\"");
    found.says("it stays hand-cut for now");

    // …and the half that has to hold in the same answer: gamma's beat is not
    // in it. Asserted here rather than in a search of its own, because an
    // empty answer would satisfy the absence on its own — this one is absent
    // from a list that just proved it is not empty.
    found.never_says("came to the opposite view");

    // The hit says whose run it is and which run, so a reader can act on it.
    found.says("\"bot\":\"bot:otto\"");

    s.wrap("went looking for last week's decision and found it")
        .await;
}
