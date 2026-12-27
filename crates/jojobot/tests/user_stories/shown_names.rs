//! "Did you not just show me one of those?"
//!
//! A creation is asked about the thing the session was shown last. A read that
//! hands a thing back as its handle alone does not count as showing it again.

use serde_json::{Value, json};

use super::dsl::{Session, Story};

async fn shown_two_then_first_again(reship: bool) -> (Value, Value) {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("place:wonder-wharf", "Wonder Wharf").await;
    s.add("place:leftorium", "Harbour Road").await;
    for handle in ["place:wonder-wharf", "place:leftorium"] {
        s.call("recall", json!({"subject": handle})).await;
    }
    let again = first_again(&s, reship).await;
    // Two words with each of the two things, so the later showing decides.
    let made = s
        .call(
            "add_entity",
            json!({"kind": "place", "handle": "place:contract-wonder-road",
                   "name": "Wharf Harbour", "source": "user-named"}),
        )
        .await
        .json();
    (again, made)
}

async fn first_again(s: &Session, reship: bool) -> Value {
    s.call(
        "recall",
        json!({"subject": "place:wonder-wharf", "reship": reship}),
    )
    .await
    .json()
}

#[tokio::test]
async fn a_thing_handed_back_as_its_handle_keeps_its_old_place_among_the_shown() {
    let (again, made) = shown_two_then_first_again(false).await;
    assert_eq!(again["held_collapsed"]["count"], 1, "{again}");
    let said = made.to_string();
    assert!(
        said.contains("shown place:leftorium (Harbour Road) 2 calls ago"),
        "{said}"
    );
}

#[tokio::test]
async fn a_thing_served_whole_again_is_the_one_shown_last() {
    let (again, made) = shown_two_then_first_again(true).await;
    assert!(again.get("held_collapsed").is_none(), "{again}");
    let said = made.to_string();
    assert!(
        said.contains("shown place:wonder-wharf (Wonder Wharf) 1 call ago"),
        "{said}"
    );
}
