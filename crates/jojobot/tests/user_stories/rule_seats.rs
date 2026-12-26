//! "Gamma's floor is eight rules. Why does its boot carry five?"
//!
//! A boot carries a bot's marked rules up to a number of seats. The number is
//! a property of the bot: somebody else writes `rule_seats` on it, and a bot
//! that carries none boots with the default. The bot cannot write it about
//! itself — a ceiling holds only if raising it costs something other than
//! asking.

use serde_json::json;

use super::dsl::Story;

/// **Starred rules written beneath the server, as a store written before rule
/// 591 holds them.** No served write stars a rule into full seats any more, so
/// a bot holding more starred rules than seats is the state an older store left;
/// a story that needs one writes it here and tells the server the store changed.
/// Each rule's own fields are the star plus `fields`, and the addresses come
/// back in the order written.
async fn starred_beneath(
    story: &Story,
    bot: &str,
    rules: &[(String, serde_json::Value)],
) -> Vec<String> {
    let mut addresses = Vec::new();
    for (content, fields) in rules {
        let mut written: Vec<(String, String)> = vec![("starred".into(), "true".into())];
        for (key, value) in fields.as_object().into_iter().flatten() {
            written.push((key.clone(), value.as_str().unwrap_or_default().to_string()));
        }
        let keys: Vec<(&str, &str)> = written
            .iter()
            .map(|(key, value)| (key.as_str(), value.as_str()))
            .collect();
        addresses.push(story.claim_past_the_guard(bot, content, &keys).await);
    }
    addresses
}

fn plain_rules(contents: impl IntoIterator<Item = String>) -> Vec<(String, serde_json::Value)> {
    contents.into_iter().map(|c| (c, json!({}))).collect()
}

#[tokio::test]
async fn a_bot_whose_floor_is_eight_rules_boots_with_eight_once_somebody_else_says_so() {
    let (story, s) = Story::begin_with_session("bot:otto").await;

    s.add("bot:gamma", "Gamma").await;
    s.add("bot:delta", "Delta").await;
    // Eight rules each, all marked to ride the boot, as an older store holds
    // them: no served write stars a rule into full seats.
    for bot in ["bot:gamma", "bot:delta"] {
        starred_beneath(
            &story,
            bot,
            &plain_rules((0..8).map(|n| format!("rule number {n}"))),
        )
        .await;
    }

    // ── no key: the default holds, for both ─────────────────────────────────
    let (gamma, _) = story
        .call("start_here", json!({"bot": "gamma", "brief": true}))
        .await;
    assert_eq!(
        gamma.json()["identity"]["rules"].as_array().unwrap().len(),
        5
    );
    let (delta, _) = story
        .call("start_here", json!({"bot": "delta", "brief": true}))
        .await;
    assert_eq!(
        delta.json()["identity"]["rules"].as_array().unwrap().len(),
        5
    );

    // ── another identity gives Gamma eight seats ────────────────────────────
    let seats = s
        .event_with(
            "bot:gamma",
            "gamma's floor is eight rules",
            json!({"rule_seats": "8"}),
            &[],
        )
        .await;
    let (gamma, _) = story
        .call("start_here", json!({"bot": "gamma", "brief": true}))
        .await;
    assert_eq!(
        gamma.json()["identity"]["rules"].as_array().unwrap().len(),
        8
    );
    // **The negative the positive rests on**: Delta holds the same eight
    // marked rules and carries no key, so it still boots with five.
    let (delta, _) = story
        .call("start_here", json!({"bot": "delta", "brief": true}))
        .await;
    assert_eq!(
        delta.json()["identity"]["rules"].as_array().unwrap().len(),
        5
    );

    // ── Gamma cannot give itself more ───────────────────────────────────────
    let gamma_run = story.as_bot("bot:gamma").await;
    gamma_run
        .refused(
            "capture",
            json!({
                "subject": "bot:gamma",
                "content": "i would like twenty",
                "fields": {"rule_seats": "20"},
            }),
        )
        .await
        .says("rule_seats")
        .says("\"wrote\":false");
    // The edit path is held to the same line.
    gamma_run
        .refused(
            "update_fact",
            json!({"address": seats, "fields": {"rule_seats": "20"}}),
        )
        .await
        .says("rule_seats")
        .says("\"wrote\":false");
    // Nothing moved: the boot still carries eight.
    let (gamma, _) = story
        .call("start_here", json!({"bot": "gamma", "brief": true}))
        .await;
    assert_eq!(
        gamma.json()["identity"]["rules"].as_array().unwrap().len(),
        8
    );

    s.wrap("gave gamma its seats").await;
}

/// **A boot never declines, so what it cannot cut is held to the ceiling where
/// it is written.** Words that cannot be ranked down — a rule's own content —
/// are what a star or a seat count adds, and a write that takes the boot over
/// the ceiling is refused, naming the key that lowers it.
#[tokio::test]
async fn a_floor_the_boot_cannot_carry_is_refused_when_it_is_written() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:epsilon", "Epsilon").await;

    // Four rules of 2400 characters each: the floor fits and one seat stays
    // free, so only the boot ceiling can refuse the next star. The next star is
    // well inside the room for one claim: that room falls with each release
    // note the build ships, because a new bot lists them all.
    let rule = "w ".repeat(1200);
    starred_beneath(
        &story,
        "bot:epsilon",
        &plain_rules((0..4).map(|n| format!("{n} {rule}"))),
    )
    .await;

    // ── a star that grows the floor past the ceiling ────────────────────────
    s.refused(
        "capture",
        json!({
            "subject": "bot:epsilon",
            "content": "heavyrule ".repeat(1700),
            "fields": {"starred": "true"},
        }),
    )
    .await
    .says("rule_seats")
    .says("set_charter")
    // The way to take a star off is the claim's own edit, named with the key.
    .says("starred:")
    .says("\"wrote\":false");
    // Nothing was written.
    s.call("recall", json!({"subject": "bot:epsilon", "facts": true}))
        .await
        .never_says("heavyrule");
}

/// **An edit to a bot is held to the boot ceiling as a capture is.** The seat
/// count `update_entity` sets on a bot, and the name and aliases it changes,
/// ride in that bot's boot, so a write that takes the floor over is refused
/// naming the overage, and the same edit shrinking the floor lands.
#[tokio::test]
async fn an_edit_to_a_bot_that_would_take_its_boot_over_the_ceiling_is_refused() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:epsilon", "Epsilon").await;
    // Eight starred rules at the default five seats: the floor fits, so every
    // one of these lands.
    let rule = "w ".repeat(1000);
    starred_beneath(
        &story,
        "bot:epsilon",
        &plain_rules((0..8).map(|n| format!("{n} {rule}"))),
    )
    .await;
    // Then a charter that takes the boot to the ceiling and not past it, so
    // every write below that grows the floor by any amount crosses it, and
    // the refusal can only be the floor's.
    fill_the_ceiling_with_a_charter(&s, "bot:epsilon").await;
    let carried = |booted: serde_json::Value| booted["identity"]["rules"].as_array().unwrap().len();

    // ── a seat count set through update_entity ──────────────────────────────
    let refusal = s
        .refused(
            "update_entity",
            json!({"handle": "bot:epsilon", "sets": {"rule_seats": "8"}}),
        )
        .await;
    refusal.says("floor_parts").says("\"wrote\":false");
    assert!(
        refusal.json()["over"].as_u64().unwrap_or(0) > 0,
        "{}",
        refusal.raw()
    );
    let (booted, _) = story
        .call("start_here", json!({"bot": "epsilon", "brief": true}))
        .await;
    assert_eq!(
        carried(booted.json()),
        5,
        "the refused count changed nothing"
    );

    // ── the paired positives: an edit that lowers the floor, or leaves it ───
    s.call(
        "update_entity",
        json!({"handle": "bot:epsilon", "sets": {"rule_seats": "3"}}),
    )
    .await;
    let (booted, _) = story
        .call("start_here", json!({"bot": "epsilon", "brief": true}))
        .await;
    assert_eq!(carried(booted.json()), 3, "the lower count landed");
    s.wrap("held edits to a bot to the boot ceiling").await;
}

/// **The ceiling a boot may not cross**, as the refusal itself states it.
const BOOT_CEILING: u64 = 28_000;

/// A charter of `n` characters that costs exactly `n` in the boot: one letter
/// has no escape and does not collapse, so the floor moves one for one.
fn charter_of(n: u64) -> String {
    "x".repeat(n as usize)
}

/// **Write `bot` a charter that takes its boot to the ceiling and not past
/// it**, reading the size off the refusal of one too big rather than guessing
/// the weight of everything else a boot carries. Returns the charter's length.
pub(super) async fn fill_the_ceiling_with_a_charter(s: &super::dsl::Session, bot: &str) -> u64 {
    let probe = 40_000;
    let refused = s
        .refused(
            "set_charter",
            json!({"bot": bot, "prose": charter_of(probe)}),
        )
        .await
        .json();
    let fits = probe
        - refused["over"]
            .as_u64()
            .expect("the refusal says by how much");
    s.call(
        "set_charter",
        json!({"bot": bot, "prose": charter_of(fits)}),
    )
    .await;
    fits
}

#[tokio::test]
async fn a_charter_keeps_trimmed_mentions_and_checks_both_sides_of_its_boot_limit() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:gamma", "Gamma").await;
    s.add("thing:alpha", "Alpha").await;
    s.call(
        "set_charter",
        json!({"bot":"bot:gamma","prose":"  Read @thing:alpha.  "}),
    )
    .await;
    let read = async |s: &super::dsl::Session| {
        s.call(
            "recall",
            json!({"subject":"bot:gamma","prose":true,"reship":true}),
        )
        .await
        .json()["objects"][0]["prose"]
            .clone()
    };
    assert_eq!(read(&s).await, "Read @thing:alpha.");
    s.call(
        "rename_entity",
        json!({"handle":"thing:alpha","to":"thing:epsilon"}),
    )
    .await;
    assert_eq!(read(&s).await, "Read @thing:epsilon.");
    let gamma = story.as_bot("bot:gamma").await;
    let fits = fill_the_ceiling_with_a_charter(&s, "bot:gamma").await;
    let under = charter_of(fits - 1);
    gamma
        .call("set_charter", json!({"bot":"bot:gamma","prose":under}))
        .await;
    assert_eq!(read(&s).await, under);
    let refused = gamma
        .refused(
            "set_charter",
            json!({"bot":"bot:gamma","prose":charter_of(fits + 1)}),
        )
        .await
        .json();
    assert_eq!(
        refused["floor"].as_u64(),
        Some(BOOT_CEILING + 1),
        "{refused}"
    );
    assert_eq!(refused["budget"], BOOT_CEILING, "{refused}");
    assert_eq!(read(&s).await, under);
}

/// How many bots the instance holds, as the boot's snapshot counts them.
async fn bots_on_the_instance(story: &Story) -> u64 {
    let (booted, _) = story.call("start_here", json!({})).await;
    booted.json()["snapshot"]["entities"]["by_kind"]["bot"]
        .as_u64()
        .expect("the snapshot counts the bots")
}

/// **A charter is part of what a boot cannot cut, so it is held to the ceiling
/// where it is written** — as a star is.
#[tokio::test]
async fn a_charter_that_would_take_the_boot_over_the_ceiling_is_refused_naming_the_overage() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:omega", "Omega").await;
    s.call(
        "set_charter",
        json!({"bot": "omega", "prose": "Holds the plan."}),
    )
    .await;

    // ── a charter far past the ceiling is refused, with the sizes ───────────
    let refused = s
        .refused(
            "set_charter",
            json!({"bot": "omega", "prose": charter_of(40_000)}),
        )
        .await;
    refused.says("\"wrote\":false");
    let body = refused.json();
    let floor = body["floor"].as_u64().expect("the refusal names the floor");
    assert_eq!(body["budget"].as_u64(), Some(BOOT_CEILING), "{body}");
    assert_eq!(
        body["over"].as_u64(),
        Some(floor - BOOT_CEILING),
        "the overage is the floor less the ceiling: {body}"
    );
    // Nothing was written.
    s.call("recall", json!({"subject": "bot:omega", "prose": true}))
        .await
        .says("Holds the plan.")
        .never_says("xxxxxxxx");
}

/// **Creating a bot grows every other bot's snapshot, and never refuses.** A
/// new colleague is not a mistake, so the answer says which bots it took over
/// the ceiling and the write stands.
#[tokio::test]
async fn creating_a_bot_says_which_bots_it_pushes_over_the_ceiling() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:omega", "Omega").await;

    // ── nobody is near the ceiling, so nobody is named ──────────────────────
    let roomy = s
        .call(
            "add_entity",
            json!({"kind": "bot", "handle": "upsilon", "name": "Upsilon", "source": "user-named"}),
        )
        .await;
    assert_eq!(roomy.json()["id"], "bot:upsilon");
    roomy.never_says("pushes_over");

    // ── omega sits at the ceiling, and the next colleague takes it over ─────
    //
    // A named boot lists the bot that booted and counts the rest, so a new
    // colleague grows another bot's boot by the digits of the counts only. The
    // roster is brought to nine bots, so the tenth makes `by_kind.bot` one
    // character longer: the one place a colleague still shows in a boot.
    let mut filler = 0;
    while bots_on_the_instance(&story).await < 9 {
        s.add(
            &format!("bot:{}", super::boot::slug(filler)),
            &super::boot::slug(filler + 500),
        )
        .await;
        filler += 1;
    }
    fill_the_ceiling_with_a_charter(&s, "bot:omega").await;
    let crowded = s
        .call(
            "add_entity",
            json!({"kind": "bot", "handle": "psi", "name": "Psi", "source": "user-named"}),
        )
        .await;
    let body = crowded.json();
    assert_eq!(body["id"], "bot:psi", "the creation stands: {body}");
    let pushed = body["pushes_over"]
        .as_array()
        .expect("the bots it pushed over are named");
    assert_eq!(pushed.len(), 1, "{body}");
    assert_eq!(pushed[0]["bot"], "bot:omega", "{body}");
    let note = body["pushes_over_note"]
        .as_str()
        .expect("the creation explains the new floor");
    assert!(
        !note.is_empty() && !note.contains('\n') && !note.contains("  "),
        "{body}"
    );
    assert!(pushed[0]["over"].as_u64().unwrap() > 0, "{body}");
    assert!(
        pushed[0]["floor"].as_u64().unwrap() > BOOT_CEILING,
        "{body}"
    );

    // ── a bot already over is not pushed again ──────────────────────────────
    //
    // Omega is over the ceiling since the creation above. Another colleague
    // grows its snapshot further, but it was not that creation that took it
    // over, so the answer does not name it.
    let again = s
        .call(
            "add_entity",
            json!({"kind": "bot", "handle": "rho", "name": "Rho", "source": "user-named"}),
        )
        .await;
    assert_eq!(again.json()["id"], "bot:rho");
    again.never_says("pushes_over");

    s.wrap("added colleagues beside a full boot").await;
}

/// **A boot the world grew past the ceiling says so, and names what to drop.**
/// Any entity grows every bot's snapshot, so a write that cannot be refused for
/// it can still leave a bot's boot over. The ceiling is a property of the boot
/// answer, so the answer reports it: the same sizes the refusals carry, and the
/// ways down.
///
/// Paired with the same bot one write earlier, exactly at the ceiling, where
/// the answer says nothing: a build that always said it passes the second half
/// alone.
#[tokio::test]
async fn a_boot_the_world_grew_past_the_ceiling_says_so_and_names_what_to_drop() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:omega", "Omega").await;

    // ── omega's boot sits exactly at the ceiling ────────────────────────────
    //
    // A write measures the floor without the session block a boot carries, so a
    // charter that fills the ceiling at the write boots a little over. The
    // boot's own answer says by how much, and that is what is taken back off.
    let filled = fill_the_ceiling_with_a_charter(&s, "bot:omega").await;
    let (probe, _) = story.call("start_here", json!({"bot": "omega"})).await;
    let session_block = probe.json()["over_the_ceiling"]["over"]
        .as_u64()
        .expect("a boot over its ceiling says by how much");
    s.call(
        "set_charter",
        json!({"bot": "omega", "prose": charter_of(filled - session_block)}),
    )
    .await;
    let (at, _) = story.call("start_here", json!({"bot": "omega"})).await;
    at.never_says("over_the_ceiling");

    // ── a person arrives, which no rule refuses ─────────────────────────────
    s.add("person:milhouse", "Milhouse").await;
    let (over, _) = story.call("start_here", json!({"bot": "omega"})).await;
    let body = over.json();
    let said = &body["over_the_ceiling"];
    assert!(said["over"].as_u64().unwrap_or(0) >= 1, "{body}");
    assert_eq!(said["budget"].as_u64(), Some(BOOT_CEILING), "{body}");
    let parts = said["floor_parts"].as_array().expect("the parts are named");
    assert_eq!(parts[0]["part"], "charter", "{body}");
    assert_eq!(
        parts
            .iter()
            .map(|p| p["characters"].as_u64().unwrap())
            .sum::<u64>(),
        said["floor"].as_u64().unwrap(),
        "the parts add up to the floor: {body}"
    );
    // The ways down are named by the verb that does each.
    let how = said["how_to_proceed"].as_str().expect("a way forward");
    for verb in ["set_charter", "update_fact"] {
        assert!(how.contains(verb), "{verb} is a way down: {how}");
    }

    s.wrap("added a person beside a full boot").await;
}

/// One rule on `bot`, written by the session's own bot — a claim with the
/// fields it is given, in force until somebody archives it.
pub(super) async fn rule(
    s: &super::dsl::Session,
    bot: &str,
    content: &str,
    fields: serde_json::Value,
) -> String {
    let receipt = s
        .call(
            "capture",
            json!({"subject": bot, "content": content, "provenance": "testimony", "fields": fields}),
        )
        .await;
    receipt.json()["address"]
        .as_str()
        .expect("a write hands back the address")
        .to_string()
}

/// **A boot lists every rule in force that has no seat, one line each, so a
/// session can tell which one to load.** Seats stay all-or-nothing in what they
/// carry whole; the line is the map of the rest. The subject field is the line
/// when the rule has one, and the head of its words when it has not. A retired
/// rule is never listed, and a listed rule is fetched exactly, by its address.
#[tokio::test]
async fn a_boot_lists_each_unseated_rule_and_a_session_fetches_one_by_its_address() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:omega", "Omega").await;

    // Eight starred rules and the default five seats: the three oldest are not
    // seated. Two more in force, with no star, and one retired. They read like
    // rules a bot would hold, each with an area for its line.
    let starred_rules = [
        (
            "Check the oven timer before leaving the kitchen",
            "the oven",
        ),
        (
            "Sleep on any message that sounds angry before replying",
            "angry mail",
        ),
        (
            "Confirm a booking by the next morning or it does not count",
            "bookings",
        ),
        ("Keep a spare charger in the bag on any trip", "chargers"),
        ("Put the bins out on the evening before collection", "bins"),
        (
            "Back up the photos on the first of the month",
            "photo backups",
        ),
        (
            "Ask before moving anything on the shared shelf",
            "the shared shelf",
        ),
        (
            "Re-read a contract's dates before signing it",
            "contract dates",
        ),
    ];
    let starred = starred_beneath(
        &story,
        "bot:omega",
        &starred_rules
            .iter()
            .map(|(words, area)| (words.to_string(), json!({"subject": area})))
            .collect::<Vec<_>>(),
    )
    .await;
    let plain = rule(
        &s,
        "bot:omega",
        "Keep the recycling out by Thursday night",
        json!({"subject": "recycling"}),
    )
    .await;
    let bare = rule(
        &s,
        "bot:omega",
        "Lock the shed after using the mower",
        json!({}),
    )
    .await;
    let retired = rule(
        &s,
        "bot:omega",
        "Feed the cat at six, before the post arrives",
        json!({"subject": "the cat"}),
    )
    .await;
    s.call(
        "update_fact",
        json!({"address": retired, "status": "archived"}),
    )
    .await;

    let (booted, _) = story.call("start_here", json!({"bot": "omega"})).await;
    let body = booted.json();
    let listed = body["identity"]["unseated_rules"]["listed"]
        .as_array()
        .unwrap_or_else(|| panic!("a boot with unseated rules lists them: {body}"));
    let line_of = |address: &str| {
        listed
            .iter()
            .find(|entry| entry["address"] == address)
            .map(|entry| entry["line"].as_str().unwrap_or_default().to_string())
    };
    // The three oldest starred rules, and the two plain ones: five lines.
    assert_eq!(listed.len(), 5, "{body}");
    for old in &starred[..3] {
        assert!(line_of(old).is_some(), "{old} has no line: {body}");
    }
    assert_eq!(line_of(&plain).as_deref(), Some("recycling"), "{body}");
    assert!(
        line_of(&bare)
            .expect("a rule with no subject is listed too")
            .starts_with("Lock the shed"),
        "the head of its words is the line: {body}"
    );
    // A seated rule is carried whole and not listed again; a retired one is
    // neither.
    for seated in &starred[3..] {
        assert!(line_of(seated).is_none(), "{seated} is seated: {body}");
    }
    booted.never_says("Feed the cat");
    booted.never_says("the cat");
    // The note names the call that loads one rule by its address.
    let how = body["identity"]["unseated_rules"]["how_to_load"]
        .as_str()
        .expect("the note says how to load");
    assert!(how.contains("history_record"), "{how}");
    // The call that loads everything returns every active record, so the note
    // says the rules are among them rather than that it loads only rules.
    assert!(how.contains("among"), "{how}");

    // ── one rule, fetched exactly by the address its line carries ───────────
    let one = s
        .call("recall", json!({"history_record": starred[0]}))
        .await;
    one.says("Check the oven timer");
    one.never_says("Sleep on any message");
    one.never_says("Keep the recycling");

    s.wrap("saw the unseated rules and fetched one").await;
}

/// **The call a boot names for loading rules returns the ones in force, and
/// says what it left out.** `recall` on a bot with `facts: true` hands back
/// every record it holds, retired ones included, because going straight to a
/// known address is the direct door. The boot names the same call with
/// `status: "active"`: the retired records stay out, and the answer says how
/// many and which call returns them.
#[tokio::test]
async fn loading_a_bots_rules_by_status_active_leaves_out_the_retired_and_counts_them() {
    let story = Story::begin("bot:otto").await;
    let s = story.session().await.asking_whole();
    s.add("bot:omega", "Omega").await;
    rule(
        &s,
        "bot:omega",
        "a rule in force",
        json!({"subject": "one"}),
    )
    .await;
    let retired = rule(
        &s,
        "bot:omega",
        "a rule retired long ago",
        json!({"subject": "two"}),
    )
    .await;
    s.call(
        "update_fact",
        json!({"address": retired, "status": "archived"}),
    )
    .await;

    // ── unchanged without the argument: every record, retired included ──────
    s.call("recall", json!({"subject": "bot:omega", "facts": true}))
        .await
        .says("a rule in force")
        .says("a rule retired long ago");

    // ── with it: the retired record is out, and the count and the way back ──
    let active = s
        .call(
            "recall",
            json!({"subject": "bot:omega", "facts": true, "status": "active"}),
        )
        .await;
    active
        .says("a rule in force")
        .never_says("a rule retired long ago");
    let body = active.json();
    let left_out = &body["objects"][0]["archived_left_out"];
    assert_eq!(left_out["count"], 1, "{body}");
    assert!(
        left_out["how_to_read"]
            .as_str()
            .is_some_and(|how| how.contains("archived")),
        "the call that returns them is named: {body}"
    );

    // ── and the other way: asking for the retired ones returns only those ───
    s.call(
        "recall",
        json!({"subject": "bot:omega", "facts": true, "status": "archived"}),
    )
    .await
    .says("a rule retired long ago")
    .never_says("a rule in force");

    s.wrap("loaded a bot's rules in force").await;
}

/// **The refusal at the floor names the summary that keeps its sources, and a
/// writer who follows it lands.** A bot whose boot is full is refused a star that
/// would take it over the ceiling. The way out the refusal offers is not only to
/// shorten or to fetch by skill: it is to write one record that stands for the
/// others, keep the others unstarred, and read the boot back. The story follows
/// it, and the sources of the summary come back when they are asked for.
#[tokio::test]
async fn a_refusal_at_the_floor_names_the_summary_that_keeps_its_sources_and_following_it_lands() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:epsilon", "Epsilon").await;

    // Four rules of 2400 characters each: the floor fits, with one seat free.
    // The sizes are those of the case above, for the same reason.
    let rule = "w ".repeat(1200);
    let sources = starred_beneath(
        &story,
        "bot:epsilon",
        &plain_rules((0..4).map(|n| format!("{n} {rule}"))),
    )
    .await;

    // ── the star that does not fit, and the move the refusal names ──────────
    s.refused(
        "capture",
        json!({
            "subject": "bot:epsilon",
            "content": "heavyrule ".repeat(1700),
            "fields": {"starred": "true"},
        }),
    )
    .await
    .says("stands_for")
    .says("\"wrote\":false");

    // ── follow it: the four kept but no longer starred, then one short
    //    record, marked as standing for them. The four are unstarred first:
    //    a star into full seats is refused (rule 591) ──────────────────────────
    for address in &sources {
        s.call(
            "update_fact",
            json!({"address": address, "fields": {"starred": "false"}}),
        )
        .await;
    }
    let summary = s
        .call(
            "capture",
            json!({
                "subject": "bot:epsilon",
                "content": "the four working rules, in short",
                "fields": {"starred": "true"},
            }),
        )
        .await
        .field("address");
    s.call(
        "update_fact",
        json!({"address": &summary, "stands_for": &sources}),
    )
    .await;

    // ── read the boot back: the summary rides it, the four do not ───────────
    let (booted, _) = story
        .call("start_here", json!({"bot": "epsilon", "brief": true}))
        .await;
    let rules = booted.json()["identity"]["rules"]
        .as_array()
        .expect("the boot carries the bot's rules")
        .clone();
    assert_eq!(rules.len(), 1, "only the summary rides the boot: {rules:?}");
    assert!(
        rules[0]["content"]
            .as_str()
            .is_some_and(|content| content.contains("the four working rules")),
        "the rule that rides is the summary: {rules:?}"
    );

    // ── and its sources come back when they are asked for ───────────────────
    let whole = s
        .shape(
            "the summary, sources included",
            json!({"subject": "bot:epsilon", "facts": true, "stood_for": true}),
        )
        .await;
    whole
        .says("the four working rules")
        .says("0 w w")
        .says("3 w w");

    s.wrap("summarised the rules and kept their sources").await;
}

/// **A rule written plain is starred afterwards through the claim's own
/// edit.** `starred` describes its claim and never folds onto the bot, so
/// `update_entity` cannot reach it; `update_fact` with the key in `fields`
/// is the route, and the next boot carries the rule.
#[tokio::test]
async fn a_plain_rule_is_starred_later_through_update_fact_and_the_next_boot_carries_it() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:psi", "Psi").await;
    let plain = s
        .event_with(
            "bot:psi",
            "check the receipt before moving on",
            json!({}),
            &[],
        )
        .await;

    // ── written plain: the boot does not carry it ───────────────────────────
    let (before, _) = story
        .call("start_here", json!({"bot": "psi", "brief": true}))
        .await;
    assert_eq!(
        before.json()["identity"]["rules"].as_array().map(Vec::len),
        Some(0),
        "{}",
        before.json()
    );

    // ── starred by editing the claim, and the next boot carries it ──────────
    s.call(
        "update_fact",
        json!({"address": plain, "fields": {"starred": "true"}}),
    )
    .await;
    let (after, _) = story
        .call("start_here", json!({"bot": "psi", "brief": true}))
        .await;
    let rules = after.json()["identity"]["rules"].clone();
    assert_eq!(rules.as_array().map(Vec::len), Some(1), "{rules}");
    assert!(rules.to_string().contains("receipt"), "{rules}");

    // ── and the same route takes the star off again ─────────────────────────
    s.call(
        "update_fact",
        json!({"address": plain, "fields": {"starred": "false"}}),
    )
    .await;
    let (gone, _) = story
        .call("start_here", json!({"bot": "psi", "brief": true}))
        .await;
    assert_eq!(
        gone.json()["identity"]["rules"].as_array().map(Vec::len),
        Some(0),
        "{}",
        gone.json()
    );
}

/// The addresses a refused star names as seated.
fn seated_named(refusal: &serde_json::Value) -> Vec<String> {
    let mut seated: Vec<String> = refusal["seated"]
        .as_array()
        .unwrap_or_else(|| panic!("the refusal names the seated rules: {refusal}"))
        .iter()
        .filter_map(|rule| rule["address"].as_str().map(str::to_string))
        .collect();
    seated.sort();
    seated
}

/// The addresses a boot carries as rules, sorted.
fn carried_rules(boot: &serde_json::Value) -> Vec<String> {
    let mut carried: Vec<String> = boot["identity"]["rules"]
        .as_array()
        .unwrap_or_else(|| panic!("the boot carries rules: {boot}"))
        .iter()
        .filter_map(|rule| rule["address"].as_str().map(str::to_string))
        .collect();
    carried.sort();
    carried
}

fn sorted(addresses: &[&String]) -> Vec<String> {
    let mut all: Vec<String> = addresses.iter().map(|a| a.to_string()).collect();
    all.sort();
    all
}

/// **A star into full seats is refused, naming the seated rules, until the
/// writer unstars one (rule 591).** Sigma has two seats and two starred rules.
/// A third star is refused with nothing written, by capture and by update_fact
/// alike. Once one rule is unstarred, the same star lands, and the boot carries
/// the two that are starred.
#[tokio::test]
async fn a_star_into_full_seats_is_refused_until_the_writer_unstars_one() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:sigma", "Sigma").await;
    s.call(
        "capture",
        json!({"subject": "bot:sigma", "content": "sigma has two seats",
               "provenance": "testimony", "sets": {"rule_seats": "2"}}),
    )
    .await;
    let star = |content: &'static str| {
        let s = &s;
        async move {
            s.attempt(
                "capture",
                json!({"subject": "bot:sigma", "content": content,
                       "provenance": "testimony", "fields": {"starred": "true"}}),
            )
            .await
        }
    };
    let first = star("sigma checks the receipt").await;
    let second = star("sigma names the run").await;
    let [first, second] = [&first, &second].map(|said| {
        said["address"]
            .as_str()
            .unwrap_or_else(|| panic!("a star into free seats lands: {said}"))
            .to_string()
    });

    // ── a third star by capture is refused, naming the two seated ──────────
    let refused = star("sigma reads the brief first").await;
    assert_eq!(refused["status"], "blocked", "{refused}");
    assert_eq!(refused["wrote"], false, "{refused}");
    assert_eq!(refused["fix_by"], "change", "{refused}");
    assert_eq!(seated_named(&refused), sorted(&[&first, &second]));

    // A record-sized star also exceeds the boot ceiling; full seats refuse it first.
    let heavy = s
        .refused(
            "capture",
            json!({"subject": "bot:sigma", "content": "heavyrule ".repeat(2600),
                   "provenance": "testimony", "fields": {"starred": "true"}}),
        )
        .await
        .json();
    assert_eq!(heavy["refusal_code"], "SeatsFull", "{heavy}");
    assert_eq!(heavy["wrote"], false, "{heavy}");

    // ── and by update_fact on a plain rule ──────────────────────────────────
    let plain = s
        .call(
            "capture",
            json!({"subject": "bot:sigma", "content": "sigma reads the brief first",
                   "provenance": "testimony"}),
        )
        .await
        .json();
    let plain = plain["address"]
        .as_str()
        .expect("a plain rule lands")
        .to_string();
    let refused = s
        .refused(
            "update_fact",
            json!({"address": plain, "fields": {"starred": "true"}}),
        )
        .await
        .json();
    assert_eq!(refused["status"], "blocked", "{refused}");
    assert_eq!(seated_named(&refused), sorted(&[&first, &second]));
    let (boot, _) = story
        .call("start_here", json!({"bot": "sigma", "brief": true}))
        .await;
    assert_eq!(
        carried_rules(&boot.json()),
        sorted(&[&first, &second]),
        "nothing was written: {}",
        boot.json()
    );

    // ── unstarring lands and names nothing as dropped ───────────────────────
    let unstarred = s
        .call(
            "update_fact",
            json!({"address": first, "fields": {"starred": "false"}}),
        )
        .await
        .json();
    assert_eq!(unstarred["address"], json!(first), "{unstarred}");
    assert!(unstarred.get("seats").is_none(), "{unstarred}");

    // ── the same star now lands ─────────────────────────────────────────────
    let landed = s
        .call(
            "update_fact",
            json!({"address": plain, "fields": {"starred": "true"}}),
        )
        .await
        .json();
    assert_eq!(landed["address"], json!(plain), "{landed}");
    assert!(
        landed.get("seats").is_none(),
        "no receipt names a drop: {landed}"
    );
}

/// **A bot already over its seats, as a store written before rule 591 holds,
/// still boots.** Sigma holds three starred rules and two seats. The boot
/// carries the two newest and says how many to unstar. A new star is refused
/// until the bot is back within its seats; unstarring lands.
#[tokio::test]
async fn a_bot_over_its_seats_boots_with_the_newest_and_takes_no_star_until_it_fits() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:sigma", "Sigma").await;
    s.call(
        "capture",
        json!({"subject": "bot:sigma", "content": "sigma has two seats",
               "provenance": "testimony", "sets": {"rule_seats": "2"}}),
    )
    .await;
    let mut starred = Vec::new();
    for content in ["sigma rule one", "sigma rule two", "sigma rule three"] {
        starred.push(
            story
                .claim_past_the_guard("bot:sigma", content, &[("starred", "true")])
                .await,
        );
    }
    let [oldest, middle, newest] = [&starred[0], &starred[1], &starred[2]];

    let (boot, _) = story
        .call("start_here", json!({"bot": "sigma", "brief": true}))
        .await;
    let boot = boot.json();
    assert_eq!(carried_rules(&boot), sorted(&[middle, newest]), "{boot}");
    assert_eq!(boot["identity"]["unstar_to_fit"], 1, "{boot}");

    let refused = s
        .refused(
            "capture",
            json!({"subject": "bot:sigma", "content": "sigma rule four",
                   "provenance": "testimony", "fields": {"starred": "true"}}),
        )
        .await
        .json();
    assert_eq!(refused["status"], "blocked", "{refused}");
    assert_eq!(seated_named(&refused), sorted(&[oldest, middle, newest]));

    let unstarred = s
        .call(
            "update_fact",
            json!({"address": oldest, "fields": {"starred": "false"}}),
        )
        .await
        .json();
    assert_eq!(unstarred["address"], json!(oldest), "{unstarred}");
    let (boot, _) = story
        .call("start_here", json!({"bot": "sigma", "brief": true}))
        .await;
    let boot = boot.json();
    assert_eq!(carried_rules(&boot), sorted(&[middle, newest]), "{boot}");
    assert!(boot["identity"].get("unstar_to_fit").is_none(), "{boot}");
}

#[tokio::test]
async fn lean_receipts_keep_call_specific_notes_on_each_write() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("event:birthday-party", "The Birthday Party").await;
    let mut missing = Vec::new();
    for (index, words) in ["the party happened in May", "the party started at noon"]
        .into_iter()
        .enumerate()
    {
        let address = s.guess("event:birthday-party", words).await;
        let edited = s
            .call(
                "update_fact",
                json!({"address":address, "content":format!("not so: {words}")}),
            )
            .await
            .json();
        if !edited["event_negation_note"].is_string() {
            missing.push(format!("event rewrite {index}: {edited}"));
        }
        assert_eq!(edited["revision_note"].is_string(), index == 0, "{edited}");
    }

    assert!(
        missing.is_empty(),
        "missing contextual warnings: {missing:?}"
    );
}

/// An edit beside three unstars is taught unless it records the rules it stands for.
#[tokio::test]
async fn an_edit_beside_three_unstars_is_taught_unless_it_stands_for_them() {
    for stands_for in [false, true] {
        let (_story, s) = Story::begin_with_session("bot:otto").await;
        s.add("bot:gamma", "Gamma").await;
        let mut rules = Vec::new();
        for n in 0..3 {
            rules.push(
                rule(
                    &s,
                    "bot:gamma",
                    &format!("rule {n}"),
                    json!({"starred": "true"}),
                )
                .await,
            );
        }
        let summary = s
            .call(
                "capture",
                json!({
                    "subject": "bot:gamma", "content": "the three rules, in short"
                }),
            )
            .await
            .field("address");
        for address in &rules {
            s.call(
                "update_fact",
                json!({"address": address, "fields": {"starred": "false"}}),
            )
            .await;
        }
        let edit = if stands_for {
            json!({"address": &summary, "stands_for": &rules})
        } else {
            json!({"address": &summary, "content": "the three rules, reworded"})
        };
        let edited = s.call("update_fact", edit).await;
        let taught = edited.json()["teaching"].as_array().is_some_and(|lines| {
            lines.iter().any(|line| {
                line.as_str()
                    .is_some_and(|text| text.contains("organizing"))
            })
        });
        assert_eq!(taught, !stands_for, "{}", edited.raw());
        if stands_for {
            let read = s.recall("bot:gamma").await;
            for source in &rules {
                read.claim(&summary).says(source);
            }
        }
    }
}

/// **A creation names every bot it pushes over the ceiling**, not only one.
#[tokio::test]
async fn creating_a_bot_names_every_bot_it_pushes_over_the_ceiling() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:omega", "Omega").await;
    s.add("bot:upsilon", "Upsilon").await;
    // The tenth bot makes `by_kind.bot` one character longer in every boot.
    let mut filler = 0;
    while bots_on_the_instance(&story).await < 9 {
        s.add(
            &format!("bot:{}", super::boot::slug(filler)),
            &super::boot::slug(filler + 500),
        )
        .await;
        filler += 1;
    }
    fill_the_ceiling_with_a_charter(&s, "bot:omega").await;
    fill_the_ceiling_with_a_charter(&s, "bot:upsilon").await;

    let crowded = s
        .call(
            "add_entity",
            json!({"kind": "bot", "handle": "psi", "name": "Psi", "source": "user-named"}),
        )
        .await;
    let body = crowded.json();
    let mut named: Vec<&str> = body["pushes_over"]
        .as_array()
        .expect("the bots it pushed over are named")
        .iter()
        .filter_map(|one| one["bot"].as_str())
        .collect();
    named.sort_unstable();
    assert_eq!(named, ["bot:omega", "bot:upsilon"], "{body}");
}

/// **One character over the ceiling is said as over by one.**
#[tokio::test]
async fn a_boot_one_character_over_the_ceiling_says_it_is_over_by_one() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:omega", "Omega").await;
    let filled = fill_the_ceiling_with_a_charter(&s, "bot:omega").await;
    let (probe, _) = story.call("start_here", json!({"bot": "omega"})).await;
    let session_block = probe.json()["over_the_ceiling"]["over"]
        .as_u64()
        .expect("a boot over its ceiling says by how much");

    s.call(
        "set_charter",
        json!({"bot": "omega", "prose": charter_of(filled - session_block + 1)}),
    )
    .await;
    let (one, _) = story.call("start_here", json!({"bot": "omega"})).await;
    let one = one.json();
    assert_eq!(one["over_the_ceiling"]["over"], 1, "{one}");
    assert_eq!(one["over_the_ceiling"]["floor"], BOOT_CEILING + 1, "{one}");
}
