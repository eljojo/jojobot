//! "I closed the laptop on Friday. On Monday the client picked up where it
//! left off, still holding the handle it had."
//!
//! The handle a session carries is the only thing that says who is asking, and
//! it lives in the server process. A restart takes every live one with it, and
//! nothing tells the client: it just goes on sending the string it holds. So
//! the first move of a session that has been away is a call on a handle that
//! addresses nothing, and what comes back decides whether it recovers or
//! concludes the server is broken.
//!
//! Two stories, because the two halves of the surface answer differently and a
//! session hits whichever it reaches for first: one that writes, one that
//! reads.

use serde_json::json;

use super::dsl::Story;

/// The key jojobot could have minted and never did — a session that is gone,
/// rather than a string that was never a key. Spelled here so both stories send
/// the same thing and a reader can see it is well-formed: the prefix and 26
/// characters of the drawn alphabet.
const LOST: &str = "sk-zzzzzzzzzzzzzzzzzzzzzzzzzz";

#[tokio::test]
async fn a_write_on_a_handle_the_server_no_longer_holds_is_told_where_to_get_another() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    // ── friday · a session doing ordinary work ──────────────────────────────
    s.add("person:milhouse", "Milhouse").await;
    s.fact("person:milhouse", "allergic to shellfish").await;

    // The positive the refusal below depends on: this same verb, on the handle
    // this session actually holds, lands. Without it the refusal proves only
    // that journalling is broken.
    s.journal("recorded what was said, and stopping for the day")
        .await;
    s.wrap("friday's work, told and closed").await;

    // ── monday · the client sends the handle it kept ────────────────────────
    //
    // Nothing on the client changed over the weekend. The server did: it
    // restarted, and every handle it was holding went with it. So the first
    // thing it sends is the string it has been carrying since Friday.
    let s = story.session().await;
    let refusal = s
        .refused("journal", json!({"entry": "back at it", "sid": LOST}))
        .await;

    // The refusal has to do three things: say nothing was written, say that the
    // key opens nothing without repeating it, and say where the next one comes
    // from. A refusal that only said "no" would leave a session guessing
    // whether jojobot was down.
    refusal
        .says("\"wrote\":false")
        .never_says(LOST)
        // …and where the next handle comes from. The verb is named, not the
        // sentence around it: the wording is free to improve.
        .says("start_here");

    // ── the other way to arrive with no identity ────────────────────────────
    //
    // A handle that is gone and no handle at all are different situations, and
    // a caller in the second one is not helped by being told about the first.
    // A client that never booted sends nothing rather than something stale.
    let unbound = s
        .refused(
            "capture",
            json!({
                "subject": "person:milhouse",
                "content": "something learned before booting",
                "sid": null,
            }),
        )
        .await;
    unbound.says("\"wrote\":false").never_says(LOST);

    // ── monday, one call later · the way back works ─────────────────────────
    //
    // The advice is only worth anything if following it recovers the session,
    // so the story follows it rather than asserting the sentence and stopping.
    // The refusal cost this caller nothing: the same verb, on the handle the
    // door gave it, lands on the very next call.
    s.journal("booted again after the weekend, carrying on")
        .await;
    s.recall("person:milhouse")
        .await
        .says("allergic to shellfish");

    s.wrap("lost the handle over the weekend, went back to the door, carried on")
        .await;
}

#[tokio::test]
async fn a_read_on_a_lost_handle_is_refused_while_one_with_no_handle_is_served() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("person:milhouse", "Milhouse").await;
    s.fact("person:milhouse", "allergic to shellfish").await;

    // ── the two callers a read must serve, and it answers both in full ──────
    //
    // A session holding its own handle, and a caller holding none at all. The
    // second is legitimate: a read is attributed when there is an identity to
    // attribute it to, and refused for want of one it never required.
    s.recall("person:milhouse")
        .await
        .says("allergic to shellfish");
    s.call(
        "recall",
        json!({"subject": "person:milhouse", "facts": true, "sid": null}),
    )
    .await
    .says("allergic to shellfish");

    // ── and the one it must not ─────────────────────────────────────────────
    //
    // A handle that addresses nothing is not the same as no handle. Serving it
    // would tell a session its identity is still good, and the next thing it
    // writes would land unattributed or not at all.
    let refusal = s
        .refused("recall", json!({"subject": "person:milhouse", "sid": LOST}))
        .await;
    refusal
        .says("\"wrote\":false")
        .never_says(LOST)
        // The way back is the door here too.
        .says("start_here")
        // Refused means refused: the claim it would have served is not in the
        // answer beside the refusal.
        .never_says("allergic to shellfish");

    s.wrap("read on a handle that was gone, and got told so")
        .await;
}

/// "I came back to a bot that had a run in flight, and the refusal told me
/// where to go and not what I would meet there."
///
/// A boot naming only the bot hands back the choice and no handle when the bot
/// has a run worth picking up, so "call start_here with your bot name" does not
/// by itself end in a handle. The refusal names the whole route: the boot, then
/// the answer to its offer.
///
/// **The story follows the route the refusal names** rather than asserting the
/// sentence and stopping, because the advice is only worth what following it
/// recovers.
#[tokio::test]
async fn a_write_with_no_handle_is_told_the_whole_route_to_one() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("person:milhouse", "Milhouse").await;
    // A run in flight, which is what turns the next boot into an offer.
    s.journal("started on something and stopped without telling its story")
        .await;

    // ── a caller that holds nothing, and a handle that addresses nothing ────
    let write = json!({
        "subject": "person:milhouse",
        "content": "learned before booting",
        "provenance": "testimony",
    });
    let mut unbound = write.clone();
    unbound["sid"] = json!(null);
    let mut lost = write.clone();
    lost["sid"] = json!(LOST);
    for args in [unbound, lost] {
        let refusal = s.refused("capture", args).await;
        refusal
            .says("\"wrote\":false")
            .says("start_here")
            // The second step of the route, by its argument's name.
            .says("resume");
    }

    // ── follow it: the boot, which hands back the offer and no handle ───────
    let (offer, unanswered) = story
        .call("start_here", json!({"bot": "otto", "brief": true}))
        .await;
    offer.says("choices");
    assert!(
        unanswered.is_none(),
        "the boot the refusal names answers with an offer and no handle, which is why the \
         refusal has to name what comes after it"
    );

    // ── …and the answer to the offer, which ends in a handle that writes ────
    let (_, booted) = story
        .call(
            "start_here",
            json!({"bot": "otto", "brief": true, "resume": "new"}),
        )
        .await;
    let fresh = booted.expect("answering the offer with new hands back a handle");
    fresh
        .fact("person:milhouse", "learned after booting, with a handle")
        .await;
    fresh
        .recall("person:milhouse")
        .await
        .says("learned after booting");

    fresh.wrap("followed the refusal's route to a handle").await;
}

/// "I was never told which bot I am, and the refusal told me to call start_here
/// with my bot name."
///
/// A caller that holds no handle may hold no bot name either, a cold sitting
/// that was handed a task and nothing else. The refusal names the door that lists
/// the bots, so the caller reaches a booted session without guessing a name and
/// reading the real ones off a second refusal.
///
/// **The story follows the route the refusal names, and the name it boots with
/// is read off the door's own list**, not known in advance. Paired with the
/// caller that was told its bot name, which goes straight to the boot.
#[tokio::test]
async fn a_caller_with_no_handle_and_no_bot_name_is_sent_to_the_door_that_lists_them() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("person:milhouse", "Milhouse").await;

    // ── the cold caller: no handle, and no name to boot with ────────────────
    let mut unbound = json!({
        "subject": "person:milhouse",
        "content": "learned before booting",
        "provenance": "testimony",
    });
    unbound["sid"] = json!(null);
    s.refused("capture", unbound.clone())
        .await
        .says("\"wrote\":false")
        .says("start_here")
        // The step for a caller with no name: the boot that names no bot.
        .says("no bot");

    // ── follow it: the door that names no bot, and the list it hands back ───
    let (listing, no_handle) = story.call("start_here", json!({"brief": true})).await;
    assert!(
        no_handle.is_none(),
        "naming no bot boots nobody and hands back no handle"
    );
    let listed = listing.json();
    let bots: Vec<&str> = listed["snapshot"]["entities"]["bots"]
        .as_array()
        .unwrap_or_else(|| panic!("the door lists the bots: {listed}"))
        .iter()
        .filter_map(|bot| bot["handle"].as_str())
        .collect();
    assert!(
        bots.contains(&"bot:otto"),
        "the list names the bot to boot as: {bots:?}"
    );

    // ── boot as a bot the list named, and write with the handle it hands back ─
    let name = bots
        .iter()
        .find(|handle| **handle == "bot:otto")
        .expect("read off the list");
    let (_, booted) = story
        .call(
            "start_here",
            json!({"bot": name.trim_start_matches("bot:"), "brief": true, "resume": "new"}),
        )
        .await;
    let fresh = booted.expect("the bot read off the list boots");
    fresh
        .fact("person:milhouse", "learned after booting, with a handle")
        .await;
    fresh
        .recall("person:milhouse")
        .await
        .says("learned after booting");
    fresh
        .wrap("followed the refusal to the list and booted")
        .await;

    // ── the positive beside it: a caller that knows its bot goes straight there ─
    let (_, known) = story
        .call(
            "start_here",
            json!({"bot": "otto", "brief": true, "resume": "new"}),
        )
        .await;
    let known = known.expect("a caller that was told its bot name boots without the list");
    known.wrap("booted by name").await;
}

/// "I read my box before I had a handle, and the refusal sent me to a door that
/// answered with a choice and no handle."
///
/// The same dead end as the write's, reached from the other half of the
/// surface: a boot naming only the bot hands back an offer when the bot has a
/// run in flight. The refusal for a read of one's own box names the whole
/// route, and the story follows it to a handle that opens the box.
#[tokio::test]
async fn a_read_of_the_box_with_no_handle_is_told_the_whole_route_to_one() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:gamma", "Gamma").await;
    // **Mail is waiting before the handle is lost.** A box that opens empty
    // proves the box is there and nothing about the mail, so the recovery has
    // to end in the message coming back.
    let gamma = story.as_bot("bot:gamma").await;
    gamma.post("otto", "a note", "the kiln is relined").await;
    // A run in flight, which is what turns the next boot into an offer.
    s.journal("started on something and stopped without telling its story")
        .await;

    let refusal = s.refused("read_mailbox", json!({"sid": null})).await;
    refusal
        .says("\"wrote\":false")
        .says("start_here")
        // The second step of the route, by its argument's name.
        .says("resume");

    let (offer, unanswered) = story
        .call("start_here", json!({"bot": "otto", "brief": true}))
        .await;
    offer.says("choices");
    assert!(
        unanswered.is_none(),
        "the boot the refusal names answers with an offer and no handle"
    );
    let (_, booted) = story
        .call(
            "start_here",
            json!({"bot": "otto", "brief": true, "resume": "new"}),
        )
        .await;
    let fresh = booted.expect("answering the offer with new hands back a handle");
    // The refusal took nothing, so the mail it turned the caller away from is
    // still waiting, and it is the recovery that delivers it.
    fresh
        .drain()
        .await
        .says("\"mailbox\":\"otto\"")
        .says("the kiln is relined");

    fresh.wrap("followed the read's refusal to a handle").await;
}

/// "A key nobody was given wrote nothing, whichever verb it tried."
///
/// Each call is one the same session could make with its own key, so the key is
/// the only thing wrong with it.
#[tokio::test]
async fn a_key_nobody_was_given_is_refused_by_every_write_and_writes_nothing() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("person:milhouse", "Milhouse").await;
    s.fact("person:milhouse", "allergic to shellfish").await;
    s.add("bot:sigma", "Sigma").await;
    let sigma = story.as_bot("bot:sigma").await;
    let id = sigma.post("bot:otto", "a note", "the flue is cold").await;

    let before = story.log_events().await;
    for (tool, mut args) in [
        (
            "capture",
            json!({"subject": "person:milhouse", "content": "likes comics",
                   "provenance": "testimony"}),
        ),
        (
            "add_entity",
            json!({"kind": "person", "handle": "lisa", "name": "Lisa",
                   "source": "user-named"}),
        ),
        (
            "update_entity",
            json!({"handle": "person:milhouse", "name": "Milhouse Mussolini"}),
        ),
        (
            "update_fact",
            json!({"address": "person:milhouse#f1", "content": "allergic to kelp"}),
        ),
        (
            "set_charter",
            json!({"bot": "bot:sigma", "prose": "Holds the plan."}),
        ),
        ("mark_processed", json!({"message_id": id})),
    ] {
        args["sid"] = json!(LOST);
        s.refused(tool, args)
            .await
            .says("\"wrote\":false")
            .never_says(LOST)
            .says("start_here");
        assert_eq!(story.log_events().await, before, "{tool} wrote something");
    }
}
