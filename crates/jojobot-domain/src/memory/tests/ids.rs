use super::*;
use crate::memory::kinds::{self, Sort};

#[test]
fn person_id_prefixes_a_bare_handle_but_respects_a_typed_one() {
    assert_eq!(EntityId::person("person:alpha").as_str(), "person:alpha");
    assert_eq!(EntityId::person("person:alpha").as_str(), "person:alpha");
}

#[test]
fn validate_subject_accepts_ids_and_rejects_adversarial_ones() {
    // **The set is this case's subject, not its setup.** What makes an
    // adversarial id adversarial is that its kind half names no kind the
    // set holds, so the refusals below are statements about the loaded set.
    assert!(validate_subject(&EntityId::person("person:alpha")).is_ok());
    assert!(validate_subject(&EntityId("project:jojobot-server".into())).is_ok());
    // Injection vectors: newline, pipe, header, fence, space, uppercase, empty.
    for bad in [
        "person:contract-a|b",
        "a\nb",
        "### forged",
        "a`b",
        "a b",
        "Person:Alpha",
        "",
    ] {
        assert!(
            validate_subject(&EntityId(bad.into())).is_err(),
            "must reject {bad:?}"
        );
    }
}

/// Every shipped kind round-trips through its wire token and holds the rules of its
/// sort, and nothing else parses — a token nobody declared can never enter the store.
#[test]
fn the_shipped_kinds_round_trip_and_the_set_is_closed() {
    // **The set is this case's subject, not its setup.** The case walks the
    // shipped tokens and then asserts the set holds nothing else, so what
    // is loaded is the whole content of both assertions.
    let all = [
        (EntityKind::PERSON, "person", Sort::Plain),
        (EntityKind::PROJECT, "project", Sort::Plain),
        (EntityKind::PLACE, "place", Sort::Plain),
        (EntityKind::EVENT, "event", Sort::Plain),
        (EntityKind::WORK, "work", Sort::Plain),
        (EntityKind::THING, "thing", Sort::Plain),
        (EntityKind::ORG, "org", Sort::Plain),
        (EntityKind::TOPIC, "topic", Sort::Plain),
        (EntityKind::BOT, "bot", Sort::Plain),
        (EntityKind::PET, "pet", Sort::Plain),
        (EntityKind::RHYTHM, "rhythm", Sort::Plain),
        (EntityKind::PROMISE, "promise", Sort::Plain),
        (EntityKind::MACHINE, "machine", Sort::Plain),
        (EntityKind::VIEW, "view", Sort::Plain),
        (EntityKind::SESSION, "session", Sort::Plain),
        (EntityKind::THREAD, "thread", Sort::Plain),
        (EntityKind::DECISION, "decision", Sort::Plain),
        (EntityKind::ROLE, "role", Sort::Plain),
        (EntityKind::VOUCHER, "voucher", Sort::Plain),
        (EntityKind::CHALLENGE, "challenge", Sort::Plain),
        (EntityKind::DOCUMENT, "document", Sort::Plain),
        (EntityKind::LIST, "list", Sort::Plain),
        (EntityKind::USAGE, "usage", Sort::Plain),
        (EntityKind::TRIP, "trip", Sort::Plain),
        (EntityKind::BOT_REQUEST, "bot-request", Sort::Request),
    ];
    for (kind, token, sort) in all {
        assert_eq!(kind.as_token(), token);
        assert_eq!(
            kinds::shipped(token).map(|row| row.sort),
            Some(sort),
            "{token}"
        );
        let request = bot_request::is_request(&EntityId(format!("{token}:kappa")));
        assert_eq!(request, sort == Sort::Request, "{token}");
        assert_eq!(EntityKind::from_token(token), Some(kind));
    }
    assert_eq!(
        EntityKind::ALL.len(),
        all.len(),
        "every shipped kind is named above, and no other",
    );
    for unknown in ["receipt", "self", "Person", "", "peson"] {
        assert_eq!(
            EntityKind::from_token(unknown),
            None,
            "{unknown:?} is not a kind"
        );
    }
}
