//! "I was about to get this wrong. Did anything tell me, and only once?"
//!
//! **A lesson reaches a session on the act that needs it, and not before.** Each
//! story here pairs the act that earns a lesson with an act near it that does
//! not, and then does the earning act again in the same session. A lesson is
//! recognised by the names it carries (a verb, a key, an address form), never
//! by its sentences.

use serde_json::{Value, json};

use super::dsl::{Answer, Session, Story};

/// Whether one line under `teaching` carries all of these names.
fn told(answer: &Answer, names: &[&str]) -> bool {
    answer
        .teachings()
        .iter()
        .any(|line| names.iter().all(|name| line.contains(name)))
}

async fn capture(who: &Session, mut claim: Value) -> Answer {
    claim["provenance"] = json!("testimony");
    who.call("capture", claim).await
}

/// A plain claim, which earns the lessons every capture earns. A story that
/// counts lines makes this call first.
async fn settle_in(who: &Session) {
    who.add("thing:kettle", "The kettle").await;
    capture(
        who,
        json!({"subject": "thing:kettle", "content": "keeps water hot"}),
    )
    .await;
}

#[tokio::test]
async fn which_side_a_claim_hangs_on_is_taught_by_the_first_claim_that_draws_an_edge() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    settle_in(&s).await;
    s.add("person:lisa", "Lisa").await;

    let plain = capture(
        &s,
        json!({"subject": "thing:kettle", "content": "has a whistle"}),
    )
    .await;
    assert!(plain.teachings().is_empty(), "{}", plain.raw());

    let edged = json!({"subject": "thing:kettle", "content": "a gift",
                       "shape": "about", "object": "person:lisa"});
    let first = capture(&s, edged.clone()).await;
    assert_eq!(first.teachings().len(), 1, "{}", first.raw());

    let again = capture(
        &s,
        json!({"subject": "thing:kettle", "content": "wrapped in paper",
               "shape": "about", "object": "person:lisa"}),
    )
    .await;
    assert!(again.teachings().is_empty(), "{}", again.raw());
}

#[tokio::test]
async fn a_key_that_is_also_an_argument_is_pointed_out_and_a_declared_column_is_not() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    settle_in(&s).await;
    s.add("person:lisa", "Lisa").await;
    s.add("work:alpha", "Sweep the flue").await;
    let named = ["update_fact", "status"];

    // `status` is a column of a piece of work, so writing it there is right.
    let column = capture(
        &s,
        json!({"subject": "work:alpha", "content": "queued",
               "sets": {"status": "next"}}),
    )
    .await;
    assert!(!told(&column, &named), "{}", column.raw());

    let shadow = capture(
        &s,
        json!({"subject": "person:lisa", "content": "moved away",
               "fields": {"status": "archived"}}),
    )
    .await;
    assert!(told(&shadow, &named), "{}", shadow.raw());

    let again = capture(
        &s,
        json!({"subject": "person:lisa", "content": "moved twice",
               "fields": {"status": "archived"}}),
    )
    .await;
    assert!(!told(&again, &named), "{}", again.raw());
}

#[tokio::test]
async fn words_that_name_a_stretch_of_days_are_pointed_at_the_two_day_keys() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    settle_in(&s).await;
    let named = ["happened_at", "happened_through"];

    let dated = capture(
        &s,
        json!({"subject": "thing:kettle", "content": "lent March 3 to March 5",
               "happened_at": "2026-03-03", "happened_through": "2026-03-05"}),
    )
    .await;
    assert!(!told(&dated, &named), "{}", dated.raw());

    let one_day = capture(
        &s,
        json!({"subject": "thing:kettle", "content": "descaled on March 9"}),
    )
    .await;
    assert!(!told(&one_day, &named), "{}", one_day.raw());

    let words = capture(
        &s,
        json!({"subject": "thing:kettle", "content": "lent April 3 to April 5"}),
    )
    .await;
    assert!(told(&words, &named), "{}", words.raw());

    let again = capture(
        &s,
        json!({"subject": "thing:kettle", "content": "lent May 3 to May 5"}),
    )
    .await;
    assert!(!told(&again, &named), "{}", again.raw());
}

#[tokio::test]
async fn how_to_repair_a_duplicate_is_told_when_one_is_forced_past_the_guard() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("person:lisa", "Lisa").await;
    let named = ["merge_entities", "archive_entity"];

    let ordinary = s
        .call(
            "add_entity",
            json!({"kind": "person", "handle": "milhouse", "name": "Milhouse",
                   "source": "user-named", "root": true}),
        )
        .await;
    assert!(!told(&ordinary, &named), "{}", ordinary.raw());

    let forced = force_past_the_guard(&s, "person", "lisa-jr", "Lisa Junior").await;
    assert!(told(&forced, &named), "{}", forced.raw());

    let again = force_past_the_guard(&s, "person", "milhouse-jr", "Milhouse Junior").await;
    assert!(!told(&again, &named), "{}", again.raw());
}

/// Make a thing whose name the guard refuses, with the token the refusal gives.
async fn force_past_the_guard(who: &Session, kind: &str, handle: &str, name: &str) -> Answer {
    let mut creation = json!({"kind": kind, "handle": handle, "name": name,
                              "source": "user-named", "root": true});
    let refusal = who.refused("add_entity", creation.clone()).await.json();
    let advice = refusal["how_to_proceed"].as_str().unwrap_or_default();
    let token = advice
        .split("override_token: \"")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .unwrap_or_else(|| panic!("the refusal names no override_token: {refusal}"));
    creation["override_token"] = json!(token);
    creation["override_reason"] = json!("a different person");
    who.call("add_entity", creation).await
}

#[tokio::test]
async fn how_to_quote_the_operator_is_told_on_the_first_post_to_the_operator() {
    let (story, setup) = Story::begin_with_session("bot:otto").await;
    story.permit_operator_posts("bot:otto").await;
    setup.add("bot:gamma", "Gamma").await;
    setup.names_lisa_the_operator().await;
    let s = story.as_bot("bot:otto").await;
    let named = ["@kind:slug#fN"];

    let to_a_bot = s
        .call(
            "post_message",
            json!({"to": "gamma", "body": "The flue is swept."}),
        )
        .await;
    assert!(!told(&to_a_bot, &named), "{}", to_a_bot.raw());

    let first = s
        .call(
            "post_message",
            json!({"to": "person:lisa", "body": "The flue is swept."}),
        )
        .await;
    assert!(told(&first, &named), "{}", first.raw());

    let again = s
        .call(
            "post_message",
            json!({"to": "person:lisa", "body": "The hinge is oiled."}),
        )
        .await;
    assert!(!told(&again, &named), "{}", again.raw());
}

async fn add_a_loop(who: &Session, slug: &str) -> Answer {
    who.call(
        "add_entity",
        json!({"kind": "rhythm", "handle": slug, "name": slug,
               "source": "user-named", "parent": "pet:snowball"}),
    )
    .await
}

/// A check-in on `rhythm:worming`, made on the first of September.
async fn check_in(who: &Session, happened_at: Option<&str>) -> Answer {
    let mut turn = json!({"subject": "rhythm:worming", "content": "gave the tablet",
                          "recorded_at": "2026-09-01", "check_in": "ran"});
    if let Some(day) = happened_at {
        turn["happened_at"] = json!(day);
    }
    capture(who, turn).await
}

async fn schedule(who: &Session, rhythm: &str) {
    who.event_with(
        rhythm,
        "the schedule",
        json!({"name": "Worming", "last_check_in": "2026-08-01",
               "cadence_days": "30", "advances_from": "due_date",
               "counts_from": "2026-08-01"}),
        &[],
    )
    .await;
}

#[tokio::test]
async fn which_day_dates_a_loop_is_told_once_at_its_creation_or_at_a_mis_dated_check_in() {
    let (story, maker) = Story::begin_with_session("bot:otto").await;
    let named = ["recorded_at", "happened_at"];

    let pet = maker
        .call(
            "add_entity",
            json!({"kind": "pet", "handle": "snowball", "name": "Snowball",
                   "source": "user-named", "root": true}),
        )
        .await;
    assert!(!told(&pet, &named), "{}", pet.raw());

    let first = add_a_loop(&maker, "worming").await;
    assert!(told(&first, &named), "{}", first.raw());
    let second = add_a_loop(&maker, "brushing").await;
    assert!(!told(&second, &named), "{}", second.raw());
    schedule(&maker, "rhythm:worming").await;

    // The maker was told at creation, so its mis-dated check-in adds nothing.
    let told_before = check_in(&maker, Some("2026-08-30")).await;
    assert!(!told(&told_before, &named), "{}", told_before.raw());

    // A session that made no loop is told when it mis-dates a check-in.
    let other = story.as_bot("bot:otto").await;
    let undated = check_in(&other, None).await;
    assert!(!told(&undated, &named), "{}", undated.raw());
    let agreeing = check_in(&other, Some("2026-09-01")).await;
    assert!(!told(&agreeing, &named), "{}", agreeing.raw());
    let disagreeing = check_in(&other, Some("2026-08-30")).await;
    assert!(told(&disagreeing, &named), "{}", disagreeing.raw());
    let again = check_in(&other, Some("2026-08-29")).await;
    assert!(!told(&again, &named), "{}", again.raw());
}

#[tokio::test]
async fn archiving_a_claim_on_a_loop_that_stays_due_says_how_to_silence_it() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("pet:snowball", "Snowball").await;
    s.add_under("pet:snowball", "rhythm:worming", "Worming")
        .await;
    schedule(&s, "rhythm:worming").await;
    let named = ["counts_from", "cadence_days"];
    let archive = |address: String| json!({"address": address, "status": "archived", "details": "a wrong note"});

    let elsewhere = s.fact("pet:snowball", "likes the tablet").await;
    let not_a_loop = s.call("update_fact", archive(elsewhere)).await;
    assert!(!told(&not_a_loop, &named), "{}", not_a_loop.raw());

    let note = s.fact("rhythm:worming", "the tablet is white").await;
    let on_the_loop = s.call("update_fact", archive(note)).await;
    assert!(told(&on_the_loop, &named), "{}", on_the_loop.raw());

    let another = s.fact("rhythm:worming", "the tablet is small").await;
    let again = s.call("update_fact", archive(another)).await;
    assert!(!told(&again, &named), "{}", again.raw());
}

#[tokio::test]
async fn a_runs_name_is_told_apart_from_its_key_on_the_first_journal_entry() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    let run = s.run().to_string();
    let named = [run.as_str(), "`sid`"];

    let first = s.call("journal", json!({"entry": "swept the flue"})).await;
    assert!(told(&first, &named), "{}", first.raw());
    let second = s.call("journal", json!({"entry": "oiled the hinge"})).await;
    assert!(!told(&second, &named), "{}", second.raw());
}

#[tokio::test]
async fn a_read_of_a_whole_kind_teaches_where_once_it_returns_six() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    for (handle, colour) in [
        ("thing:piano", "red"),
        ("thing:canoe", "red"),
        ("thing:jukebox", "blue"),
        ("thing:teapot", "blue"),
        ("thing:longboard", "green"),
    ] {
        s.add(handle, handle).await;
        s.event_with(handle, "on the shelf", json!({"colour": colour}), &[])
            .await;
    }
    let whole = json!({"kind": "thing"});
    let named = ["where:", "colour"];

    let five = s.call("recall", whole.clone()).await;
    assert!(!told(&five, &named), "{}", five.raw());

    s.add("thing:glasses", "thing:glasses").await;
    s.event_with(
        "thing:glasses",
        "on the shelf",
        json!({"colour": "red"}),
        &[],
    )
    .await;
    let narrowed = s
        .call("recall", json!({"kind": "thing", "where": "colour = red"}))
        .await;
    assert!(!told(&narrowed, &named), "{}", narrowed.raw());

    let six = s.call("recall", whole.clone()).await;
    assert!(told(&six, &named), "{}", six.raw());
    let again = s
        .call("recall", json!({"kind": "thing", "reship": true}))
        .await;
    assert!(!told(&again, &named), "{}", again.raw());
}

#[tokio::test]
async fn an_empty_read_of_a_shipped_type_says_once_how_to_keep_what_was_worked_out() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.call(
        "declare_type",
        json!({"name": "mug", "fields": [{"key": "colour", "holds": "text"}]}),
    )
    .await;
    let named = ["type_keys", "fits_type"];

    let own = s.call("recall", json!({"answers_type": "mug"})).await;
    assert!(!told(&own, &named), "{}", own.raw());

    let shipped = s
        .call("recall", json!({"answers_type": "entitlement"}))
        .await;
    assert!(told(&shipped, &named), "{}", shipped.raw());
    let again = s
        .call("recall", json!({"answers_type": "entitlement"}))
        .await;
    assert!(!told(&again, &named), "{}", again.raw());
}

/// Whether an answer offers this skill: the line names the verb that reads it
/// and the skill.
fn offers(answer: &Answer, skill: &str) -> bool {
    told(answer, &["start_here", &format!("\"{skill}\"")])
}

#[tokio::test]
async fn the_projects_skill_is_offered_on_the_first_write_about_a_project() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("thing:kettle", "The kettle").await;
    let about_a_thing = capture(
        &s,
        json!({"subject": "thing:kettle", "content": "keeps water hot"}),
    )
    .await;
    assert!(
        !offers(&about_a_thing, "projects"),
        "{}",
        about_a_thing.raw()
    );

    let flue = |handle: &str, name: &str| {
        json!({"kind": "work", "handle": handle, "name": name,
               "source": "user-named", "root": true})
    };
    let first = s.call("add_entity", flue("alpha", "Sweep the flue")).await;
    assert!(offers(&first, "projects"), "{}", first.raw());
    let second = s.call("add_entity", flue("beta", "Oil the hinge")).await;
    assert!(!offers(&second, "projects"), "{}", second.raw());

    // A session that read the skill is not offered it.
    let reader = story.as_bot("bot:otto").await;
    reader
        .call("start_here", json!({"skill": "projects"}))
        .await;
    let read = capture(
        &reader,
        json!({"subject": "work:alpha", "content": "needs a long brush"}),
    )
    .await;
    assert!(!offers(&read, "projects"), "{}", read.raw());
}
