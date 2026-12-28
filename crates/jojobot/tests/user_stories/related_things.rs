//! "I told you about the fair and about the college's course in different
//! sittings, and I never said the two belong together."
//!
//! A read of one thing offers up to three others that share its rare words and
//! that it does not already reach, so a later session can link them. Once the
//! thing points at the other, the offer of that other goes.

use super::dsl::{Session, Story};

#[tokio::test]
async fn a_read_of_the_fair_offers_the_college_until_the_fair_points_at_it() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("event:wagstaff-fair", "Wagstaff Fair").await;
    s.add("org:quahog-community-college", "Quahog Community College")
        .await;
    s.fact(
        "event:wagstaff-fair",
        "still need the food-handling certificate",
    )
    .await;
    s.fact(
        "org:quahog-community-college",
        "the certificate course takes six weeks",
    )
    .await;

    // Nothing links them, and the read says what shares the fair's words.
    let before = s.recall("event:wagstaff-fair").await;
    before
        .says("\"related\":")
        .says("\"id\":\"org:quahog-community-college\"");

    // Linking is a capture with a ref, and it ends the offer.
    s.event_with(
        "event:wagstaff-fair",
        "the course for the certificate",
        serde_json::json!({}),
        &["org:quahog-community-college"],
    )
    .await;
    // Other things sharing the fair's new words may still be offered, so the
    // check names the college, which only the offer carries under `id`: the
    // fair's own ref to it is served in a `refs` list.
    s.recall("event:wagstaff-fair")
        .await
        .never_says("\"id\":\"org:quahog-community-college\"");
}

/// **A claim that is no longer current still joins the two things it linked.**
#[tokio::test]
async fn a_thing_that_an_archived_claim_points_from_is_not_offered() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("event:wagstaff-fair", "Wagstaff Fair").await;
    s.add("org:quahog-community-college", "Quahog Community College")
        .await;
    s.fact(
        "event:wagstaff-fair",
        "still need the food-handling certificate",
    )
    .await;
    s.fact(
        "org:quahog-community-college",
        "the certificate course takes six weeks",
    )
    .await;
    let link = s
        .fact_about(
            "org:quahog-community-college",
            "gives the lessons for the stalls",
            "about",
            "event:wagstaff-fair",
        )
        .await;
    s.supersede(&link).await;
    s.recall("event:wagstaff-fair")
        .await
        .never_says("\"id\":\"org:quahog-community-college\"");
}

/// The things a read of `subject` offers as alike, in the order it offers them.
async fn offered(s: &Session, subject: &str) -> Vec<String> {
    let read = s
        .call(
            "recall",
            serde_json::json!({"subject": subject, "reship": true}),
        )
        .await
        .json();
    read["related"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|thing| thing["id"].as_str().expect("an id").to_string())
        .collect()
}

/// Adds each thing with one claim on it, and gives the address of each claim.
async fn things(s: &Session, held: &[(&str, &str)]) -> Vec<String> {
    let mut claims = Vec::new();
    for (thing, says) in held {
        s.add(thing, "Quuxwort").await;
        claims.push(s.fact(thing, says).await);
    }
    claims
}

#[tokio::test]
async fn the_thing_that_shares_the_rarer_word_is_offered_first() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    // The one that shares the common word leads by name, and is written first.
    things(
        &s,
        &[
            ("thing:alpha", "kettle lantern"),
            ("thing:delta", "lantern"),
            ("thing:gamma", "kettle"),
        ],
    )
    .await;
    s.fact("thing:delta", "lantern again").await;

    assert_eq!(
        offered(&s, "thing:alpha").await,
        ["thing:gamma", "thing:delta"]
    );
}

#[tokio::test]
async fn things_that_are_alike_in_every_way_are_offered_in_the_order_of_their_names() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    things(
        &s,
        &[
            ("thing:alpha", "kettle lantern"),
            ("thing:kappa", "kettle"),
            ("thing:delta", "lantern"),
        ],
    )
    .await;

    assert_eq!(
        offered(&s, "thing:alpha").await,
        ["thing:delta", "thing:kappa"]
    );
}

/// **A read asks for its nine rarest words.** Nine said twice weigh more than a tenth said once.
#[tokio::test]
async fn a_tenth_rare_word_is_not_asked_for() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    let nine = "quuxwort zarbleflux mimblewort plonkett drizzlecog snurfle gribblet \
                vermilion damper";
    things(
        &s,
        &[
            ("thing:alpha", &format!("{nine} {nine} kiln")),
            ("thing:gamma", nine),
            ("thing:delta", "kiln"),
        ],
    )
    .await;

    assert_eq!(offered(&s, "thing:alpha").await, ["thing:gamma"]);
}

#[tokio::test]
async fn a_word_that_many_hold_relates_nothing_until_fewer_hold_it() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    let claims = things(
        &s,
        &[
            ("thing:alpha", "kettle"),
            ("thing:gamma", "kettle"),
            ("thing:delta", "kettle"),
            ("thing:kappa", "kettle"),
        ],
    )
    .await;
    assert_eq!(offered(&s, "thing:alpha").await, Vec::<String>::new());

    for claim in &claims[2..] {
        s.call(
            "update_fact",
            serde_json::json!({"address": claim, "content": "lantern"}),
        )
        .await;
    }

    assert_eq!(offered(&s, "thing:alpha").await, ["thing:gamma"]);
}

/// **Only what still holds relates**, on either side.
#[tokio::test]
async fn a_claim_that_was_replaced_relates_nothing() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    let claims = things(
        &s,
        &[
            ("thing:alpha", "kettle"),
            ("thing:gamma", "kettle"),
            ("thing:delta", "lantern"),
        ],
    )
    .await;
    let lantern = s.fact("thing:alpha", "lantern").await;
    assert_eq!(
        offered(&s, "thing:alpha").await,
        ["thing:delta", "thing:gamma"]
    );

    s.supersede(&claims[1]).await;
    assert_eq!(offered(&s, "thing:alpha").await, ["thing:delta"]);

    s.supersede(&lantern).await;
    assert_eq!(offered(&s, "thing:alpha").await, Vec::<String>::new());
}

/// **What a thing is already joined to is not offered**: what it points at, what it is filed
/// under and what is filed under it.
#[tokio::test]
async fn a_thing_that_is_already_joined_is_not_offered() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("thing:gamma", "Gamma").await;
    for (handle, parent) in [("alpha", "thing:gamma"), ("delta", "thing:alpha")] {
        s.call(
            "add_entity",
            serde_json::json!({"kind": "thing", "handle": handle, "name": "Quuxwort",
                               "source": "user-named", "parent": parent}),
        )
        .await;
    }
    s.add("thing:kappa", "Kappa").await;
    s.fact("thing:alpha", "kettle lantern damper").await;
    s.fact("thing:gamma", "kettle").await;
    s.fact("thing:delta", "lantern").await;
    s.fact("thing:kappa", "damper").await;
    assert_eq!(offered(&s, "thing:alpha").await, ["thing:kappa"]);

    s.fact_about("thing:alpha", "goes with it", "about", "thing:kappa")
        .await;

    assert_eq!(offered(&s, "thing:alpha").await, Vec::<String>::new());
}

/// **Of two things that are alike in the same degree, the newer one is offered first.**
#[tokio::test]
async fn of_two_things_alike_in_the_same_degree_the_newer_one_is_offered_first() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("event:wagstaff-fair", "Wagstaff Fair").await;
    s.fact("event:wagstaff-fair", "kettle lantern").await;
    // The older one leads by name, so only the day can put the other first.
    for (thing, word, day) in [
        ("person:alpha", "kettle", "2026-01-10"),
        ("person:gamma", "lantern", "2026-03-10"),
    ] {
        s.add(thing, "Quuxwort").await;
        s.call(
            "capture",
            serde_json::json!({"subject": thing, "content": word,
                               "provenance": "testimony", "recorded_at": day}),
        )
        .await;
    }

    let read = s
        .call(
            "recall",
            serde_json::json!({"subject": "event:wagstaff-fair"}),
        )
        .await
        .json();
    let offered: Vec<&str> = read["related"]
        .as_array()
        .expect("the read offers related things")
        .iter()
        .filter_map(|thing| thing["id"].as_str())
        .collect();
    assert_eq!(offered, ["person:gamma", "person:alpha"], "{read}");
}
