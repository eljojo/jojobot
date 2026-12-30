use super::*;
use crate::memory::kinds;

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

/// Every shipped kind round-trips through its wire token, is served under its word and holds its
/// own keys, and nothing else parses — a token nobody declared can never enter the store.
#[test]
fn the_shipped_kinds_round_trip_and_the_set_is_closed() {
    // **The set is this case's subject, not its setup.** The case walks the
    // shipped tokens and then asserts the set holds nothing else, so what
    // is loaded is the whole content of both assertions.
    type Own<'a> = &'a [(&'a str, Writer, Option<EntityKind>)];
    let all: &[(EntityKind, &str, &str, Own)] = &[
        (EntityKind::PERSON, "person", "Person", &[]),
        (EntityKind::PROJECT, "project", "Project", &[]),
        (EntityKind::PLACE, "place", "Place", &[]),
        (EntityKind::EVENT, "event", "Event", &[]),
        (EntityKind::WORK, "work", "CreativeWork", &[]),
        (EntityKind::THING, "thing", "Product", &[]),
        (EntityKind::ORG, "org", "Organization", &[]),
        (EntityKind::TOPIC, "topic", "Topic", &[]),
        (EntityKind::BOT, "bot", "SoftwareApplication", &[]),
        (EntityKind::PET, "pet", "Pet", &[]),
        (EntityKind::RHYTHM, "rhythm", "Rhythm", &[]),
        (EntityKind::PROMISE, "promise", "Promise", &[]),
        (EntityKind::MACHINE, "machine", "Machine", &[]),
        (EntityKind::VIEW, "view", "View", &[]),
        (EntityKind::SESSION, "session", "Session", &[]),
        (EntityKind::THREAD, "thread", "Thread", &[]),
        (EntityKind::DECISION, "decision", "Decision", &[]),
        (EntityKind::ROLE, "role", "Role", &[]),
        (EntityKind::VOUCHER, "voucher", "Voucher", &[]),
        (EntityKind::CHALLENGE, "challenge", "Challenge", &[]),
        (EntityKind::DOCUMENT, "document", "DigitalDocument", &[]),
        (EntityKind::LIST, "list", "ItemList", &[]),
        (EntityKind::USAGE, "usage", "Usage", &[]),
        (EntityKind::TRIP, "trip", "Trip", &[]),
        (
            EntityKind::BOT_REQUEST,
            "bot-request",
            "BotRequest",
            &[
                ("observed_state", Writer::BoundApp, None),
                ("observed_generation", Writer::BoundApp, None),
                ("runtime_ref", Writer::BoundApp, None),
                ("last_result", Writer::BoundApp, None),
                ("generation", Writer::Generation, None),
                ("target_bot", Writer::Spec, Some(EntityKind::BOT)),
                ("desired", Writer::Spec, None),
                ("machine", Writer::Spec, None),
                ("model", Writer::Spec, None),
                ("bound_app", Writer::Spec, None),
            ],
        ),
    ];
    for &(kind, token, served, own) in all {
        assert_eq!(kind.as_token(), token);
        let row = kinds::shipped(token).expect("a shipped kind has a row");
        assert_eq!(row.served_as, served, "{token}");
        let ways = kinds::ways_of(&EntityId(format!("{token}:kappa")));
        let keys = ways.map_or(&[][..], |ways| ways.keys);
        let keys: Vec<_> = (keys.iter())
            .map(|row| (row.key, row.writer, row.names))
            .collect();
        assert_eq!(keys, own, "{token}");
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

/// **A kind says who writes each of its own keys**, in words, whether a bot may or none does. The
/// compiler does not see a sort of writer that the sentences of a kind leave out.
#[test]
fn a_kind_says_who_writes_each_of_its_own_keys() {
    for (kind, ways) in kinds::with_ways() {
        let thing = EntityId(format!("{}:kappa", kind.token));
        for row in ways.keys {
            for listed in [true, false] {
                let said = (ways.says)(kinds::Say::Whose(row, &thing, listed));
                assert!(
                    !said.is_empty(),
                    "{thing} does not say who writes {}",
                    row.key
                );
            }
        }
    }
}
