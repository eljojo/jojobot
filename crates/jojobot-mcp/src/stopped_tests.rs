//! **One decision of a stopped call's advice, held by cases that name each cause.**
//! The verbs' own cases (`resend_advice`, `request_ids_in_parts`) travel the
//! surface; these hold the decision where it is made.

use crate::answer::{FixBy, WayForward};
use crate::stopped::Stopped;
use jojobot_domain::mailbox::MailboxError;
use jojobot_domain::memory::MemoryError;
use jojobot_domain::session::SessionError;

fn word_and_text(way: WayForward) -> (Option<FixBy>, String) {
    let mut body = serde_json::json!({});
    way.write_into(&mut body);
    (
        [FixBy::Retry, FixBy::Change, FixBy::Person]
            .into_iter()
            .find(|word| Some(word.as_token()) == body[FixBy::KEY].as_str()),
        body["how_to_proceed"].as_str().unwrap_or_default().into(),
    )
}

/// **Each error type maps its word to a cause, and a refusal keeps its words.**
#[test]
fn a_store_failure_is_store_a_refusal_keeps_its_words_and_damage_is_unexplained() {
    assert!(matches!(
        Stopped::of_lane(&MemoryError::Conflict),
        Stopped::Store
    ));
    assert!(matches!(
        Stopped::of_lane(&SessionError::Conflict),
        Stopped::Store
    ));
    assert!(matches!(
        Stopped::of_lane(&MailboxError::Conflict),
        Stopped::Store
    ));
    match Stopped::of_lane(&MemoryError::Refused("a rule broke".into())) {
        Stopped::Refused(why) => assert!(why.contains("a rule broke"), "{why}"),
        other => panic!("a refusal is not {other:?}"),
    }
    assert!(matches!(
        Stopped::of_lane(&MailboxError::Refused("a rule broke".into())),
        Stopped::Refused(_)
    ));
    assert!(matches!(
        Stopped::of_lane(&SessionError::Refused("a rule broke".into())),
        Stopped::Refused(_)
    ));
    assert!(matches!(
        Stopped::of_lane(&MemoryError::StoredDamage {
            what: "x".into(),
            things: Vec::new()
        }),
        Stopped::Unexplained
    ));
}

/// **The advice for each cause is the word that cause earns**, and only a store
/// failure promises that a resend finishes the step.
#[test]
fn only_a_store_failure_is_told_that_a_resend_finishes_the_step() {
    let landed = "The rename was written, and the box was not moved.";
    let resend = "Send the same call again with the same request_id and it moves the box.";
    let (word, text) = word_and_text(Stopped::Store.unfinished(landed, resend));
    assert_eq!(word, Some(FixBy::Retry));
    assert!(text.contains(landed) && text.contains(resend), "{text}");

    let (word, text) =
        word_and_text(Stopped::Refused("the box is named twice".into()).unfinished(landed, resend));
    assert_eq!(word, Some(FixBy::Change));
    assert!(text.contains("the box is named twice"), "{text}");
    assert!(
        !text.contains(resend),
        "a refusal is not told to resend: {text}"
    );

    let (word, text) = word_and_text(Stopped::Unexplained.unfinished(landed, resend));
    assert_eq!(word, Some(FixBy::Person));
    assert!(!text.contains(resend), "{text}");
}
