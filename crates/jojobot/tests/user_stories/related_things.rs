//! "I told you about the fair and about the college's course in different
//! sittings, and I never said the two belong together."
//!
//! A read of one thing offers up to three others that share its rare words and
//! that it does not already reach, so a later session can link them. Once the
//! thing points at the other, the offer of that other goes.

use super::dsl::Story;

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
