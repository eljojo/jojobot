//! Compatibility tables for the words callers and stored records already use.

#[test]
fn closed_set_words_outcome() {
    use crate::attention::Outcome;

    let cases = [
        (Outcome::Ran, "ran"),
        (Outcome::Skipped, "skipped"),
        (Outcome::Snoozed, "snoozed"),
    ];
    assert_eq!(Outcome::ALL, cases.map(|(variant, _)| variant));
    for (variant, word) in cases {
        assert_eq!(variant.as_token(), word);
        assert_eq!(Outcome::of_token(&format!(" {word} ")), Some(variant));
    }
    assert_eq!(Outcome::of_token("unknown"), None);
}

#[test]
fn closed_set_words_advances_from() {
    use crate::attention::AdvancesFrom;

    let cases = [
        (AdvancesFrom::DueDate, "due_date"),
        (AdvancesFrom::CheckInDate, "check_in_date"),
    ];
    assert_eq!(AdvancesFrom::ALL, cases.map(|(variant, _)| variant));
    for (variant, word) in cases {
        assert_eq!(variant.as_token(), word);
        assert_eq!(AdvancesFrom::of_token(&format!(" {word} ")), Some(variant));
    }
    assert_eq!(AdvancesFrom::of_token("unknown"), None);
}

#[test]
fn closed_set_words_challenge_state() {
    use crate::challenge::ChallengeState;

    let cases = [
        (ChallengeState::Issued, "issued"),
        (ChallengeState::Redeemed, "redeemed"),
        (ChallengeState::Replaced, "replaced"),
        (ChallengeState::Void, "void"),
    ];
    assert_eq!(ChallengeState::ALL, cases.map(|(variant, _)| variant));
    for (variant, word) in cases {
        assert_eq!(variant.as_token(), word);
        assert_eq!(ChallengeState::from_token(word), Some(variant));
        assert_eq!(ChallengeState::from_token(&format!(" {word} ")), None);
    }
    assert_eq!(ChallengeState::from_token("unknown"), None);
}

#[test]
fn closed_set_words_left_out() {
    use crate::log::claims::LeftOut;

    let cases = [
        (LeftOut::NotDueYet, "not_due_yet"),
        (LeftOut::NotYetOpened, "not_yet_opened"),
        (LeftOut::Finished, "finished"),
        (LeftOut::NoSchedule, "no_schedule"),
    ];
    assert_eq!(LeftOut::ALL, cases.map(|(variant, _)| variant));
    for (variant, word) in cases {
        assert_eq!(variant.token(), word);
    }
}

#[test]
fn closed_set_words_rail() {
    use crate::log::watch::Rail;

    let cases = [
        (Rail::Memory, "memory"),
        (Rail::Mailboxes, "mailboxes"),
        (Rail::Requests, "requests"),
        (Rail::Bookkeeping, "bookkeeping"),
    ];
    for (variant, word) in cases {
        assert_eq!(variant.as_str(), word);
    }
}

#[test]
fn closed_set_words_operation() {
    use crate::log::watch::Operation;

    let cases = [
        (Operation::Write, "write"),
        (Operation::Lookup, "lookup"),
        (Operation::Fill, "fill"),
    ];
    assert_eq!(Operation::ALL, cases.map(|(variant, _)| variant));
    for (variant, word) in cases {
        assert_eq!(variant.as_str(), word);
    }
}

#[test]
fn closed_set_words_message_state() {
    use crate::mailbox::MessageState;

    let cases = [
        (MessageState::New, "new"),
        (MessageState::Read, "read"),
        (MessageState::Processed, "processed"),
        (MessageState::Superseded, "superseded"),
    ];
    for (variant, word) in cases {
        assert_eq!(variant.as_token(), word);
    }
}

#[test]
fn closed_set_words_taken_by() {
    use crate::mailbox::TakenBy;

    let cases = [(TakenBy::Reading, "reading"), (TakenBy::Posting, "posting")];
    for (variant, word) in cases {
        assert_eq!(variant.as_token(), word);
    }
}

#[test]
fn closed_set_words_message_event_kind() {
    use crate::mailbox::MessageEventKind;

    let cases = [
        (MessageEventKind::Read, "read"),
        (MessageEventKind::Processed, "processed"),
        (MessageEventKind::Quarantined, "quarantined"),
    ];
    for (variant, word) in cases {
        assert_eq!(variant.as_token(), word);
    }
}

#[test]
fn closed_set_words_provenance() {
    use crate::memory::Provenance;

    let cases = [
        (Provenance::Testimony, "testimony"),
        (Provenance::Observation, "observation"),
        (Provenance::Inference, "inference"),
    ];
    for (variant, word) in cases {
        assert_eq!(variant.as_token(), word);
        assert_eq!(
            Provenance::parse_input(&format!(" {word} ")).unwrap(),
            variant
        );
    }
    assert_eq!(
        Provenance::parse_input(" unknown ").unwrap_err(),
        "provenance must be 'testimony', 'observation' or 'inference', got 'unknown'"
    );
}

#[test]
fn closed_set_words_standing() {
    use crate::memory::Standing;

    let cases = [(Standing::Settled, "settled"), (Standing::Open, "open")];
    for (variant, word) in cases {
        assert_eq!(variant.as_token(), word);
        assert_eq!(
            Standing::parse_input(&format!(" {word} ")).unwrap(),
            variant
        );
    }
    assert_eq!(
        Standing::parse_input(" unknown ").unwrap_err(),
        "standing must be 'settled' or 'open', got 'unknown'"
    );
}

#[test]
fn closed_set_words_edge_shape() {
    use crate::memory::EdgeShape;

    let cases = [
        (EdgeShape::Location, "location", "location"),
        (EdgeShape::Membership, "membership", "memberOf"),
        (EdgeShape::Attendance, "attendance", "attendee"),
        (EdgeShape::About, "about", "about"),
        (EdgeShape::Connection, "connection", "relatedTo"),
    ];
    assert_eq!(EdgeShape::ALL, cases.map(|(variant, _, _)| variant));
    for (variant, word, other) in cases {
        assert_eq!(variant.as_token(), word);
        assert_eq!(variant.as_name(), other);
        assert_eq!(EdgeShape::asked(other).unwrap(), variant);
        assert_eq!(EdgeShape::from_token(&format!(" {word} ")), Some(variant));
    }
    assert_eq!(EdgeShape::from_token("unknown"), None);
    assert_eq!(EdgeShape::from_token("relatedTo"), None);
    assert_eq!(
        EdgeShape::asked(" unknown ").unwrap_err(),
        "shape must be one of location, membership, attendance, about, connection, got ' unknown '"
    );
}

#[test]
fn closed_set_words_fact_status() {
    use crate::memory::FactStatus;

    let cases = [
        (FactStatus::Active, "active"),
        (FactStatus::Archived, "archived"),
    ];
    for (variant, word) in cases {
        assert_eq!(variant.as_token(), word);
        assert_eq!(
            FactStatus::parse_input(&format!(" {word} ")).unwrap(),
            variant
        );
    }
    assert_eq!(
        FactStatus::parse_input(" unknown ").unwrap_err(),
        "status must be 'active' or 'archived', got 'unknown'"
    );
}

#[test]
fn closed_set_words_fix_by() {
    use crate::memory::FixBy;

    let cases = [
        (FixBy::Retry, "retry"),
        (FixBy::Change, "change"),
        (FixBy::Person, "person"),
    ];
    for (variant, word) in cases {
        assert_eq!(variant.as_token(), word);
    }
}

#[test]
fn closed_set_words_setting() {
    use crate::memory::entries::Setting;

    let cases = [
        (Setting::Sink, "sink"),
        (Setting::Leave, "leave"),
        (Setting::Back, "back"),
    ];
    for (variant, word) in cases {
        assert_eq!(variant.as_token(), word);
    }
}

#[test]
fn closed_set_words_act() {
    use crate::memory::entries::Act;

    let cases = [
        (Act::Done, "done"),
        (Act::Undone, "undone"),
        (Act::Rotated, "rotated"),
        (Act::Dropped, "dropped"),
    ];
    assert_eq!(Act::ALL, cases.map(|(variant, _)| variant));
    for (variant, word) in cases {
        assert_eq!(variant.as_token(), word);
        assert_eq!(Act::of(&format!(" {word} ")), Some(variant));
    }
    assert_eq!(Act::of("unknown"), None);
}

#[test]
fn closed_set_words_scope() {
    use crate::memory::graph::Scope;

    let cases = [(Scope::Thing, "thing"), (Scope::Record, "record")];
    for (variant, word) in cases {
        assert_eq!(variant.as_token(), word);
        assert_eq!(Scope::asked(Some(&format!(" {word} "))).unwrap(), variant);
    }
    assert_eq!(Scope::asked(None).unwrap(), cases[0].0);
    assert_eq!(Scope::asked(Some(" ")).unwrap(), cases[0].0);
    assert!(Scope::asked(Some("unknown")).is_err());
}

#[test]
fn closed_set_words_direction() {
    use crate::memory::graph::Direction;

    let cases = [(Direction::Out, "out"), (Direction::In, "in")];
    for (variant, word) in cases {
        assert_eq!(variant.as_token(), word);
        assert_eq!(
            Direction::asked(Some(&format!(" {word} "))).unwrap(),
            variant
        );
    }
    assert_eq!(Direction::asked(None).unwrap(), cases[0].0);
    assert_eq!(Direction::asked(Some(" ")).unwrap(), cases[0].0);
    assert!(Direction::asked(Some("unknown")).is_err());
}

#[test]
fn closed_set_words_boot() {
    use crate::memory::Boot;

    let cases = [(Boot::Always, "always"), (Boot::OnDemand, "on-demand")];
    for (variant, word) in cases {
        assert_eq!(variant.as_token(), word);
        assert_eq!(Boot::parse_input(&format!(" {word} ")).unwrap(), variant);
    }
    let refusal = Boot::parse_input(" unknown ").unwrap_err();
    assert!(refusal.starts_with("boot must be `always` or `on-demand`, got 'unknown'"));
}

#[test]
fn closed_set_words_text_field() {
    use crate::memory::text_edit::TextField;

    let cases = [
        (TextField::Content, "content"),
        (TextField::Details, "details"),
    ];
    for (variant, word) in cases {
        assert_eq!(variant.as_str(), word);
        assert_eq!(TextField::parse(word), Some(variant));
        assert_eq!(TextField::parse(&format!(" {word} ")), None);
    }
    assert_eq!(TextField::parse("unknown"), None);
}

#[test]
fn closed_set_words_fold() {
    use crate::memory::types::Fold;

    let cases = [
        (Fold::Newest, "newest"),
        (Fold::Sum, "sum"),
        (Fold::Describes, "describes"),
    ];
    for (variant, word) in cases {
        assert_eq!(variant.as_token(), word);
        assert_eq!(Fold::of_token(&format!(" {word} ")), Some(variant));
    }
    assert_eq!(Fold::of_token("unknown"), None);
}

#[test]
fn closed_set_words_value_type() {
    use crate::memory::types::ValueType;

    let cases = [
        (ValueType::Text, "text"),
        (ValueType::Number, "number"),
        (ValueType::Date, "date"),
        (ValueType::DateRange, "date_range"),
        (ValueType::Period, "period"),
        (ValueType::Boolean, "boolean"),
        (ValueType::Reference, "reference"),
        (ValueType::Expression, "expression"),
    ];
    for (variant, word) in cases {
        assert_eq!(variant.as_token(), word);
        assert_eq!(ValueType::of_token(&format!(" {word} ")), Some(variant));
    }
    assert_eq!(ValueType::of_token("unknown"), None);
}

#[test]
fn closed_set_words_origin() {
    use crate::memory::types::Origin;

    let cases = [(Origin::Shipped, "shipped"), (Origin::Declared, "declared")];
    for (variant, word) in cases {
        assert_eq!(variant.as_token(), word);
        assert_eq!(Origin::of_token(&format!(" {word} ")), Some(variant));
    }
    assert_eq!(Origin::of_token("unknown"), None);
}

#[test]
fn closed_set_words_write_class() {
    use crate::memory::WriteClass;

    let cases = [
        (WriteClass::Legacy, "legacy"),
        (WriteClass::Own, "own"),
        (WriteClass::Sets, "sets"),
        (WriteClass::Stays, "stays"),
    ];
    for (variant, word) in cases {
        assert_eq!(variant.as_token(), word);
    }
}

#[test]
fn closed_set_words_change_kind() {
    use crate::session::history::ChangeKind;

    let cases = [
        (ChangeKind::Begin, "begin", "focus"),
        (ChangeKind::Entry, "entry", "journal"),
        (ChangeKind::AmendLast, "amend_last", "journal"),
        (ChangeKind::AmendBeat, "amend_beat", "journal"),
        (ChangeKind::Focus, "focus", "focus"),
        (ChangeKind::Timezone, "timezone", "timezone"),
        (ChangeKind::Agent, "agent", "agent"),
        (ChangeKind::StatedDay, "stated_day", "stated_day"),
        (ChangeKind::WrapWindow, "wrap_window", "wrap_window"),
        (ChangeKind::State, "state", "state"),
        (ChangeKind::ServedReset, "served_reset", "served_chars"),
        (ChangeKind::Key, "key", "key"),
        (ChangeKind::CharterTold, "charter_told", "charter_told"),
    ];
    assert_eq!(ChangeKind::ALL, cases.map(|(variant, _, _)| variant));
    for (variant, word, other) in cases {
        assert_eq!(variant.as_token(), word);
        assert_eq!(variant.field(), other);
        assert_eq!(ChangeKind::from_token(word), Some(variant));
        assert_eq!(ChangeKind::from_token(&format!(" {word} ")), None);
    }
    assert_eq!(ChangeKind::from_token("unknown"), None);
}

#[test]
fn closed_set_words_session_state() {
    use crate::session::SessionState;

    let cases = [
        (SessionState::Active, "active"),
        (SessionState::Wrapped, "wrapped"),
        (SessionState::Abandoned, "abandoned"),
    ];
    for (variant, word) in cases {
        assert_eq!(variant.as_token(), word);
    }
}

#[test]
fn closed_set_words_voucher_state() {
    use crate::voucher::VoucherState;

    let cases = [
        (VoucherState::Issued, "issued"),
        (VoucherState::Held, "held"),
        (VoucherState::Escrow, "escrow"),
        (VoucherState::Spent, "spent"),
        (VoucherState::Void, "void"),
    ];
    assert_eq!(VoucherState::ALL, cases.map(|(variant, _)| variant));
    for (variant, word) in cases {
        assert_eq!(variant.as_token(), word);
    }
}
