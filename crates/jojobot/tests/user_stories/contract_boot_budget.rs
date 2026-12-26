//! **This file is a contract, not a story.** It pins how much the boot may
//! weigh. Nothing here is a use case in a person's words: each case builds a
//! heavy instance, boots it, and measures the answer against the ceiling the
//! boot is built to stay under, and against what it must name when it leaves
//! something out. The stories in `boot.rs` ask what a fresh session finds; these
//! ask how big the answer is allowed to get.

use serde_json::json;

use super::boot::slug;
use super::dsl::{Session, Story};
use super::rule_seats::{fill_the_ceiling_with_a_charter, rule};

fn creation_aliases(width: u64) -> Vec<String> {
    (0..160)
        .map(|index| {
            let length = width / 160 + u64::from(index < width % 160);
            let alias = format!("{index:03}{}", "x".repeat(length as usize));
            assert!(alias.len() <= 200);
            alias
        })
        .collect()
}

fn creation(width: u64, sets: bool) -> serde_json::Value {
    let mut args = json!({"kind":"bot","handle":"gamma","name":"Gamma",
        "source":"user-named","aliases":creation_aliases(width)});
    if sets {
        args["sets"] = json!({"rank":"1"});
    }
    args
}

async fn creation_with_room(s: &Session, room: i64) -> u64 {
    let probe = 18_000_i64;
    let large = s
        .refused("add_entity", creation(probe as u64, true))
        .await
        .json();
    assert_eq!(large["refusal_code"], "BootTooHeavy", "{large}");
    (probe - large["over"].as_i64().expect("the boot overage") - room) as u64
}

/// What the boot of `bot:gamma` weighs besides its charter, read from a refused charter.
async fn gamma_without_its_charter(s: &Session) -> u64 {
    let heavy = json!({"bot":"bot:gamma","prose":"x".repeat(40_000)});
    let weighed = s.refused("set_charter", heavy).await.json();
    let parts = weighed["floor_parts"].as_array().unwrap();
    let charter = parts.iter().find(|part| part["part"] == "charter").unwrap();
    weighed["floor"].as_u64().unwrap() - charter["characters"].as_u64().unwrap()
}

async fn facts_of(s: &Session, bot: &str) -> serde_json::Value {
    let args = json!({"subject":bot,"facts":true,"reship":true});
    s.call("recall", args).await.json()["objects"][0]["facts"].clone()
}

#[tokio::test]
async fn a_star_counts_the_normalized_text_the_store_keeps() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:gamma", "Gamma").await;
    let fits = fill_the_ceiling_with_a_charter(&s, "bot:gamma").await;
    let starred = |content: &str| {
        json!({"subject":"bot:gamma","content":content,
        "provenance":"testimony","fields":{"starred":"true"}})
    };
    let heavy = s.refused("capture", starred("Rule.")).await.json();
    let room = fits - heavy["over"].as_u64().unwrap();
    s.call(
        "set_charter",
        json!({"bot":"bot:gamma","prose":"x".repeat(room as usize)}),
    )
    .await;
    let mut padded = starred("  Rule.  ");
    padded["sid"] = s.sid().into();
    let (answer, _) = story.call_either("capture", padded).await;
    let answer = answer.json();
    assert_ne!(
        answer["status"], "blocked",
        "the stored text fits: {answer}"
    );
    let address = answer["address"].as_str().unwrap();
    let second = s.refused("capture", starred("Rule.")).await.json();
    assert_eq!(second["refusal_code"], "BootTooHeavy", "{second}");
    let held = facts_of(&s, "bot:gamma").await;
    let stored = held
        .as_array()
        .unwrap()
        .iter()
        .find(|fact| fact["address"] == address)
        .unwrap();
    assert_eq!(stored["content"], "Rule.");
    let actual = gamma_without_its_charter(&s).await + room + 2;
    assert!(actual <= 28_000, "the stored boot floor is {actual}");
}

#[tokio::test]
async fn a_creation_without_settings_counts_only_the_records_it_stores() {
    a_creation_leaves_a_boot_with_room(false).await;
}

#[tokio::test]
async fn a_creation_with_settings_counts_the_box_its_first_boot_will_read() {
    a_creation_leaves_a_boot_with_room(true).await;
}

async fn a_creation_leaves_a_boot_with_room(settings: bool) {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    let budget = 28_000_u64;
    let width = creation_with_room(&s, 100).await;
    let mut args = creation(width, settings);
    args["sid"] = s.sid().into();
    let (made, _) = story.call_either("add_entity", args).await;
    let made = made.json();
    assert_ne!(made["status"], "blocked", "the stored boot fits: {made}");
    assert_eq!(made["id"], "bot:gamma", "{made}");
    let absent = serde_json::Value::Null.to_string().chars().count() as u64;
    let actual = gamma_without_its_charter(&s).await + absent;
    assert!(actual <= budget, "the stored boot floor is {actual}");
}

#[tokio::test]
async fn a_creation_whose_stored_boot_is_too_large_is_refused_with_or_without_settings() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    let width = creation_with_room(&s, -1).await;
    for sets in [false, true] {
        let args = creation(width, sets);
        let refused = s.refused("add_entity", args).await.json();
        let floor = refused["floor"].as_u64().expect("the boot floor refuses");
        assert!(floor > 28_000, "{refused}");
        assert_eq!(refused["over"].as_u64(), Some(floor - 28_000), "{refused}");
        s.refused("recall", json!({"subject":"bot:gamma"})).await;
    }
}

#[tokio::test]
async fn a_creation_with_an_invalid_alias_is_refused_before_its_boot_is_measured() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    let refused = s
        .refused(
            "add_entity",
            json!({
                "kind":"bot", "handle":"gamma", "name":"Gamma", "source":"user-named",
                "aliases":["x".repeat(28_000)]
            }),
        )
        .await
        .json();
    assert_eq!(refused["refusal_code"], "ThingTooLarge", "{refused}");
    s.refused("recall", json!({"subject":"bot:gamma"})).await;
}

#[tokio::test]
async fn a_star_under_a_former_handle_is_measured_like_the_current_handle() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:gamma", "Gamma").await;
    fill_the_ceiling_with_a_charter(&s, "bot:gamma").await;
    s.call(
        "rename_entity",
        json!({"handle":"bot:gamma", "to":"bot:delta"}),
    )
    .await;
    let before = facts_of(&s, "bot:delta").await;
    let (answer, _) = story
        .call_either(
            "capture",
            json!({
                "subject":"bot:gamma", "content":"Rule.", "provenance":"testimony",
                "fields":{"starred":"true"}, "sid":s.sid()
            }),
        )
        .await;
    let answer = answer.json();
    assert_eq!(answer["refusal_code"], "BootTooHeavy", "{answer}");
    assert_eq!(answer["wrote"], false, "{answer}");
    let after = facts_of(&s, "bot:delta").await;
    assert_eq!(before, after);

    let restarted = story.restarted().await;
    let later = restarted.as_bot("bot:otto").await;
    let (answer, _) = restarted
        .call_either(
            "capture",
            json!({
                "subject":"bot:gamma", "content":"Rule.", "provenance":"testimony",
                "fields":{"starred":"true"}, "sid":later.sid()
            }),
        )
        .await;
    let answer = answer.json();
    assert_eq!(answer["refusal_code"], "BootTooHeavy", "{answer}");
    assert_eq!(answer["wrote"], false, "{answer}");
    assert_eq!(before, facts_of(&later, "bot:delta").await);
}

/// **An instance as heavy as a real one gets**: many bots, and one thing of each
/// kind that can stand alone. The anonymous boot names every bot, so this is
/// what takes room from the essay's remainder.
/// How many bots the heavy instance has: enough that the anonymous boot, which
/// names every one, has to leave part of the essay out.
const HEAVY_BOTS: usize = 150;

async fn make_the_instance_heavy(story: &Story) -> super::dsl::Session {
    let s = story.session().await;
    for i in 0..HEAVY_BOTS {
        s.add(&format!("bot:{}", slug(i)), &slug(i + 10_000)).await;
    }
    for (n, kind) in [
        "person", "project", "place", "event", "work", "thing", "org", "topic", "pet", "machine",
        "thread",
    ]
    .iter()
    .enumerate()
    {
        s.add(&format!("{kind}:{}", slug(n + 20_000)), &slug(n + 30_000))
            .await;
    }
    s
}

/// The quoted names in a refusal that lists them: the remainder's sections, by
/// the exact heading each is fetched with, and `opening` for the paragraphs
/// before the first heading.
fn quoted_section_names(refusal: &serde_json::Value) -> Vec<String> {
    refusal["how_to_proceed"]
        .as_str()
        .unwrap_or_default()
        .split('"')
        .skip(1)
        .step_by(2)
        .filter(|name| *name == "opening" || name.starts_with("## "))
        .map(str::to_string)
        .collect()
}

/// **What the anonymous boot of this instance leaves out of the essay, checked
/// against everything it promises.** The core ships whole (it is what a named
/// boot is served as its orientation); whatever remainder follows is whole
/// sections in order; every section it did not ship is named in the note and
/// comes back whole from `start_here` with `section`, and the shipped part and
/// the fetched parts together are the remainder, each heading once and in order.
/// Returns how many sections it left out.
async fn the_anonymous_boot_names_everything_it_leaves_out(story: &Story) -> usize {
    let (named, _) = story
        .call("start_here", json!({"bot": "assistant", "brief": false}))
        .await;
    let core = named.json()["orientation"]
        .as_str()
        .expect("a named boot is served the core as its orientation")
        .to_string();
    let (anon, _) = story.call("start_here", json!({})).await;
    let booted = anon.json();
    let shipped = booted["orientation"]
        .as_str()
        .expect("the anonymous boot ships an orientation");
    assert!(
        shipped.starts_with(&core),
        "the anonymous boot does not open with the whole core: {booted}"
    );
    let rest = &shipped[core.len()..];

    let listing = story
        .refused_at_the_door("start_here", json!({"section": "## No such section"}))
        .await;
    let names = quoted_section_names(&listing.json());
    assert!(
        names.len() > 3,
        "the essay's sections could not be listed from the refusal: {}",
        listing.json()
    );
    let note = booted["orientation_note"].as_str().unwrap_or_default();
    let opening_shipped = !rest.trim().is_empty();
    let mut left_out = 0;
    let mut rebuilt = rest.to_string();
    for name in &names {
        let shipped_whole = if name == "opening" {
            opening_shipped
        } else {
            rest.lines().any(|line| line.trim() == name)
        };
        if shipped_whole {
            continue;
        }
        left_out += 1;
        assert!(
            note.contains(name.as_str()),
            "the boot left out {name:?} and did not name it: {note}"
        );
        let (fetched, _) = story.call("start_here", json!({"section": name})).await;
        let body = fetched.json()["section"]["body"]
            .as_str()
            .unwrap_or_else(|| {
                panic!(
                    "{name:?} does not come back from section: {}",
                    fetched.json()
                )
            })
            .to_string();
        assert!(
            name == "opening" || body.trim_start().starts_with(name.as_str()),
            "{name:?} comes back without its own heading: {body}"
        );
        assert!(!body.trim().is_empty(), "{name:?} comes back empty");
        rebuilt.push_str(&body);
    }
    assert_eq!(
        booted["orientation_elided"],
        left_out > 0,
        "the boot's own flag disagrees with what it left out: {booted}"
    );
    // The shipped part and the fetched parts are the remainder: each heading
    // appears once, in the order the essay lists them.
    let mut at = 0;
    for name in names.iter().filter(|name| name.as_str() != "opening") {
        let found = rebuilt[at..]
            .find(&format!("\n{name}"))
            .or_else(|| rebuilt[at..].starts_with(name.as_str()).then_some(0))
            .unwrap_or_else(|| panic!("{name:?} is not in the remainder, in order: {rebuilt}"));
        at += found + name.len();
    }
    left_out
}

/// **Pin (a): the anonymous boot ships the core whole and names every section it
/// leaves out, on a fresh real instance and on a heavy one.** The essay is
/// ranked against the room the instance leaves, so the whole of it is not a
/// promise: what is promised is that nothing is dropped unnamed and that every
/// dropped section is one call away, whole. The heavy instance must actually
/// cut, or the pin would hold over a boot that never had to name anything.
#[tokio::test]
async fn the_anonymous_boot_names_every_section_it_leaves_out_on_a_fresh_and_a_heavy_instance() {
    let fresh = Story::begin_with_nothing_written().await;
    let fresh_left_out = the_anonymous_boot_names_everything_it_leaves_out(&fresh).await;
    assert_eq!(
        fresh_left_out, 0,
        "the shipped store's anonymous boot ships every section of the essay"
    );
    drop(fresh);

    let heavy = Story::begin("bot:otto").await;
    let _writer = make_the_instance_heavy(&heavy).await;
    let left_out = the_anonymous_boot_names_everything_it_leaves_out(&heavy).await;
    eprintln!("the heavy instance's anonymous boot left out {left_out} section(s)");
    assert!(
        left_out >= 1,
        "the heavy instance left nothing out, so this pin proved nothing about naming"
    );
}

/// **Pin (b): a named boot of a heavy identity fits the core and its floor under
/// the ceiling, with the margin printed.** A named boot is served the core and
/// what cannot be cut. The identity here is a heavy one on a heavy instance:
/// the roster of a hundred and fifty bots in the snapshot, a long charter, and
/// starred rules until the guard on a star refuses one or the seats run out.
///
/// **`MARGIN` is the room the answer keeps under the ceiling** for the next
/// additions to the core and for the characters a serialized answer spends on
/// escapes. A change that eats it fails here before a boot is cut.
///
/// **The margin is 450, the PM's call, overturnable.** Each shipped type adds
/// its name to the vocabulary every boot carries, about 26 characters, and the
/// sixth type (`computed-dates`) took the room under 500. 450 leaves room for
/// one more shipped type of that size. The pressure underneath is that every
/// shipped type costs every boot, which is a design question and not this pin's.
#[tokio::test]
async fn a_named_boot_of_a_heavy_identity_fits_core_and_floor_with_a_margin() {
    const MARGIN: usize = 450;
    const CHARTER_CHARS: usize = 6_000;
    const STARRED_RULES: usize = 3;
    let story = Story::begin("bot:otto").await;
    let s = make_the_instance_heavy(&story).await;
    let prose: String = (0..CHARTER_CHARS / 12)
        .map(|word| format!("{}c ", slug(word + 40_000)))
        .collect();
    s.call("set_charter", json!({"bot": "bot:otto", "prose": prose}))
        .await;
    let paragraph: String = (0..60)
        .map(|word| format!("{}rule{word} ", slug(word)))
        .collect();
    for rule in 0..STARRED_RULES {
        s.call(
            "capture",
            json!({"subject": "bot:otto", "content": format!("{rule}: {paragraph}"),
                   "provenance": "testimony", "fields": {"starred": "true"}}),
        )
        .await;
    }
    // No `resume`: a boot that sends one withholds the charter, and the charter
    // is what makes this identity heavy.
    let (named, _) = story.call("start_here", json!({"bot": "otto"})).await;
    let whole = named.raw().chars().count();
    let budget = jojobot_domain::text::BOOT_ANSWER.budget;
    assert_eq!(
        named.json()["identity"]["charter_elided"],
        false,
        "the charter is part of the weight this pin measures: {}",
        named.json()["identity"]
    );
    assert!(
        named.json().get("over_the_ceiling").is_none(),
        "the named boot says its floor is over the ceiling: {}",
        named.json()["over_the_ceiling"]
    );
    eprintln!(
        "named boot of a heavy identity (a charter of {CHARTER_CHARS} characters, {STARRED_RULES} \
         starred rules, {HEAVY_BOTS} bots on the roster): {whole} of {budget} characters, margin {}",
        budget.saturating_sub(whole)
    );
    assert!(
        whole + MARGIN <= budget,
        "the named boot is {whole} of {budget} characters, which leaves {} and the pin keeps \
         {MARGIN}",
        budget.saturating_sub(whole),
    );
}

/// **A charter is measured as the boot composes it.** The boot serves the
/// build's own layer joined to what the instance wrote, so a charter that fits
/// alone can still leave the boot over. The shipped identity carries a layer
/// and a bot nobody shipped for does not: filled to the ceiling by the same
/// check, their boots are the same size within what names and records weigh.
/// Counting the proposed charter alone left the shipped identity several
/// thousand characters over.
#[tokio::test]
async fn a_charter_is_measured_with_the_layer_the_build_ships() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:omega", "Omega").await;

    fill_the_ceiling_with_a_charter(&s, "bot:omega").await;
    fill_the_ceiling_with_a_charter(&s, "bot:assistant").await;
    let (omega, _) = story.call("start_here", json!({"bot": "omega"})).await;
    let (assistant, _) = story.call("start_here", json!({"bot": "assistant"})).await;
    let (omega, assistant) = (omega.size(), assistant.size());
    assert!(
        omega.abs_diff(assistant) < 1_000,
        "the check lets the shipped identity's boot run {assistant} against {omega}"
    );

    s.wrap("filled two bots to the ceiling and compared their boots")
        .await;
}

/// **The floor a write measures counts the unseated listing**, because the
/// listing rides every boot. Two bots filled to the ceiling by the same check,
/// one holding thirty rules with no seat and one holding none, boot over it by
/// nearly the same amount — what a boot carries beyond what a write measures.
/// A floor that left the listing out would let the first boot over by the whole
/// listing as well.
#[tokio::test]
async fn the_floor_a_write_measures_counts_the_unseated_listing() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:omega", "Omega").await;
    s.add("bot:upsilon", "Upsilon").await;
    for n in 0..30 {
        rule(
            &s,
            "bot:omega",
            &format!("an unseated rule {n}"),
            json!({"subject": format!("area {n}")}),
        )
        .await;
    }
    fill_the_ceiling_with_a_charter(&s, "bot:omega").await;
    fill_the_ceiling_with_a_charter(&s, "bot:upsilon").await;
    let over = |answer: super::dsl::Answer| {
        answer.json()["over_the_ceiling"]["over"]
            .as_u64()
            .expect("a boot filled to the write's ceiling is over by what the write omits")
    };
    let (omega, _) = story.call("start_here", json!({"bot": "omega"})).await;
    let (upsilon, _) = story.call("start_here", json!({"bot": "upsilon"})).await;
    let (omega, upsilon) = (over(omega), over(upsilon));
    // The two differ by the note a boot adds when some rules are not carried,
    // which a write does not measure, and by nothing else: the listing alone
    // is several times that.
    assert!(
        omega.abs_diff(upsilon) < 700,
        "the listing is outside the floor a write measures: omega boots {omega} over, \
         upsilon {upsilon}"
    );

    s.wrap("filled two bots to the ceiling, one holding many rules")
        .await;
}
