//! **Tables for six rules of `memory.rs`, asked of the rule alone.** Each rule
//! has been proven only by a contract case that runs it through a store; these
//! tables ask the deciding function directly. They pin the variant a refusal
//! takes and the clause that fires, never the refusal's prose.

use super::*;
use jiff::civil::date;

fn who(handle: &str) -> EntityId {
    EntityId(handle.into())
}

fn day(offset: i8) -> Date {
    date(2026, 3, 10 + offset)
}

fn claim(content: &str) -> NewFact {
    NewFact::about(who("person:milhouse"), content, day(0))
}

/// A stored claim to retract: the shape the stores hand `retract`.
fn stored(id: &str, status: FactStatus, fields: &[(&str, &str)]) -> Fact {
    let milhouse = who("person:milhouse");
    Fact {
        app_stamp: None,
        written_by_another: false,
        sets: Default::default(),
        reaching: Default::default(),
        field_links: Default::default(),
        id: FactId(id.into()),
        home: milhouse.clone(),
        subject: milhouse,
        content: "keeps the ledger".into(),
        details: None,
        provenance: Provenance::Testimony,
        standing: Standing::Settled,
        status,
        recorded_at: day(0),
        happened_at: None,
        happened_through: None,
        edge: None,
        fields: fields
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect(),
        refs: Vec::new(),
        derived_from: None,
        stands_for: Vec::new(),
        inserted_at: None,
        stale_after: None,
        receipt: None,
    }
}

fn spanning(start: Option<Date>, end: Option<Date>) -> Fact {
    let mut fact = stored("f1", FactStatus::Active, &[]);
    fact.happened_at = start;
    fact.happened_through = end;
    fact
}

#[test]
fn text_bytes_content_normalization_trims_only_the_edges() {
    for (raw, expected) in [
        ("", ""),
        ("plain", "plain"),
        (" \t likes espresso \t ", "likes espresso"),
        ("  a|b\\café  ❓  ", "a|b\\café  ❓"),
    ] {
        assert_eq!(normalize_content(raw), expected, "{raw:?}");
    }
}

#[test]
fn text_bytes_details_normalization_keeps_interior_breaks_and_absence() {
    for (raw, expected) in [
        (None, None),
        (Some(""), None),
        (Some(" \t\r\n "), None),
        (Some("plain"), Some("plain")),
        (
            Some(" \nFirst.\n\n    indented\r\nLast.\n "),
            Some("First.\n\n    indented\r\nLast."),
        ),
    ] {
        assert_eq!(normalize_details(raw).as_deref(), expected, "{raw:?}");
    }
}

/// **A span covers every day from its start through its end; a single day
/// covers only itself; a claim that says nothing about when covers nothing.**
/// Both ends are inside the span, the day beside each end is outside it, and an
/// end with no start (a shape validation refuses, but a stored claim may hold)
/// covers nothing.
#[test]
fn a_claims_span_covers_exactly_the_days_it_names() {
    //   (start, end, [(day, covered)])
    type Span = (Option<Date>, Option<Date>, Vec<(Date, bool)>);
    let table: [Span; 5] = [
        (
            Some(day(0)),
            Some(day(3)),
            vec![
                (day(-1), false),
                (day(0), true),
                (day(2), true),
                (day(3), true),
                (day(4), false),
            ],
        ),
        (
            Some(day(2)),
            None,
            vec![(day(1), false), (day(2), true), (day(3), false)],
        ),
        (
            Some(day(2)),
            Some(day(2)),
            vec![(day(1), false), (day(2), true), (day(3), false)],
        ),
        (None, None, vec![(day(0), false)]),
        (None, Some(day(3)), vec![(day(0), false), (day(3), false)]),
    ];
    for (start, end, days) in table {
        let fact = spanning(start, end);
        for (asked, covered) in days {
            assert_eq!(
                fact.happened_covers(asked),
                covered,
                "span {start:?}..{end:?} asked of {asked}"
            );
        }
    }
}

#[test]
fn happened_span_admits_only_shapes_with_a_start_for_an_end() {
    for (start, end, admitted) in [
        (None, None, true),
        (Some(day(0)), None, true),
        (Some(day(0)), Some(day(2)), true),
        (None, Some(day(2)), false),
    ] {
        let answer = validate_happened_span(start, end);
        if admitted {
            assert_eq!(answer, Ok(()), "{start:?}..{end:?}");
        } else {
            assert!(
                matches!(&answer, Err(MemoryError::InvalidFact(reason)) if reason.contains("happened_at")),
                "the refusal names the missing start: {answer:?}"
            );
        }
    }
}

/// An omitted start in a patch is different from a start cleared off the claim.
#[test]
fn happened_span_patches_use_the_resulting_claim_and_leave_a_refusal_untouched() {
    let start = Some(day(0));
    let end = Some(day(2));
    let set_start = FactPatch {
        happened_at: start,
        ..Default::default()
    };
    let clear_start = FactPatch {
        clear_happened_at: true,
        ..Default::default()
    };
    let set_end = FactPatch {
        happened_through: end,
        ..Default::default()
    };
    let clear_end = FactPatch {
        clear_happened_through: true,
        ..Default::default()
    };
    for (held_start, held_end, patch, expected) in [
        (None, None, set_start, Some((start, None))),
        (start, None, clear_start.clone(), Some((None, None))),
        (start, None, set_end.clone(), Some((start, end))),
        (None, None, set_end, None),
        (start, end, clear_start, None),
        (start, end, clear_end, Some((start, None))),
        (start, end, FactPatch::default(), Some((start, end))),
        (
            start,
            end,
            FactPatch {
                clear_happened_at: true,
                clear_happened_through: true,
                ..Default::default()
            },
            Some((None, None)),
        ),
    ] {
        let mut fact = spanning(held_start, held_end);
        let before = fact.clone();
        let answer = apply_fact_patch(&mut fact, &patch);
        match expected {
            Some((start, end)) => {
                assert_eq!(answer, Ok(()), "{patch:?}");
                let mut expected = before;
                expected.happened_at = start;
                expected.happened_through = end;
                assert_eq!(fact, expected);
            }
            None => {
                assert!(
                    matches!(&answer, Err(MemoryError::InvalidFact(reason)) if reason.contains("happened_at")),
                    "{patch:?}: {answer:?}"
                );
                assert_eq!(fact, before, "a refused patch changes nothing");
            }
        }
    }
}

/// **Only the user's confirmation moves a claim to testimony, from anywhere**; every
/// other provenance move is free, and a refused patch changes nothing.
#[test]
fn a_patch_moves_to_testimony_only_with_the_users_confirmation() {
    let all = [
        Provenance::Testimony,
        Provenance::Observation,
        Provenance::Inference,
    ];
    for held in all {
        for requested in all {
            for confirmed_by_user in [false, true] {
                let mut fact = stored("f1", FactStatus::Active, &[(READ_FROM, "the till")]);
                fact.provenance = held;
                let before = fact.clone();
                let patch = FactPatch {
                    provenance: Some(requested),
                    confirmed_by_user,
                    ..Default::default()
                };
                let answer = apply_fact_patch(&mut fact, &patch);
                let refused = held != Provenance::Testimony
                    && requested == Provenance::Testimony
                    && !confirmed_by_user;
                if refused {
                    assert_eq!(answer, Err(MemoryError::UnconfirmedPromotion), "{held:?}");
                    assert_eq!(fact, before, "a refused promotion changes nothing");
                } else {
                    assert_eq!(answer, Ok(()), "{held:?} to {requested:?}");
                    assert_eq!(fact.provenance, requested);
                }
            }
        }
    }
}

/// **Settling an open claim needs a receipt, and nothing else about standing
/// does.** A patch that names only the standing leaves who backs the claim
/// alone, and a refused patch changes nothing.
#[test]
fn a_patch_settles_an_open_claim_only_with_a_receipt() {
    let standings = [Standing::Open, Standing::Settled];
    for backed in [Provenance::Testimony, Provenance::Inference] {
        for held in standings {
            for requested in standings {
                for receipted in [false, true] {
                    // A receipt rides only with a claim that will stand settled.
                    if receipted && requested == Standing::Open {
                        continue;
                    }
                    let mut fact = stored("f1", FactStatus::Active, &[]);
                    fact.provenance = backed;
                    fact.standing = held;
                    let before = fact.clone();
                    let patch = FactPatch {
                        standing: Some(requested),
                        receipt: receipted.then(|| Receipt::Confirmed {
                            on: day(1),
                            at: "message m4k9xz".into(),
                        }),
                        ..Default::default()
                    };
                    let answer = apply_fact_patch(&mut fact, &patch);
                    let case = format!("{backed:?} {held:?} to {requested:?}, {receipted}");
                    if held == Standing::Open && requested == Standing::Settled && !receipted {
                        assert_eq!(answer, Err(MemoryError::UnreceiptedSettling), "{case}");
                        assert_eq!(fact, before, "{case}: a refused settling changes nothing");
                    } else {
                        assert_eq!(answer, Ok(()), "{case}");
                        assert_eq!(fact.standing, requested, "{case}");
                        assert_eq!(fact.provenance, backed, "{case}");
                    }
                }
            }
        }
    }
}

/// **A rhythm's schedule is judged on what a write would leave.** A policy with
/// no cadence is refused naming the missing key; two ways of repeating, a rule
/// finer than a day and a rule that no day from the loop's own basis satisfies
/// are each refused for their own reason; a cadence, a rule, or no schedule at
/// all lands.
#[test]
fn a_rhythm_write_is_refused_by_the_schedule_it_would_leave() {
    enum Verdict {
        Lands,
        Breaks,
        Told(&'static [&'static str], &'static [&'static str]),
    }
    let leap = "FREQ=YEARLY;INTERVAL=2;BYMONTH=2;BYMONTHDAY=29";
    let monthly = "FREQ=MONTHLY;BYMONTHDAY=1";
    let bag = |pairs: &[(&str, &str)]| -> std::collections::BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect()
    };
    let policy = ("advances_from", "due_date");
    let cadence = ("cadence_days", "30");
    type Bag = Vec<(&'static str, &'static str)>;
    let rows: Vec<(Bag, Bag, Verdict)> = vec![
        (vec![], vec![policy], Verdict::Breaks),
        (vec![cadence, policy], vec![policy], Verdict::Breaks),
        (
            vec![],
            vec![cadence, ("rrule", monthly)],
            Verdict::Told(&["cadence_days", "rrule"], &[]),
        ),
        (
            vec![],
            vec![("rrule", "FREQ=HOURLY")],
            Verdict::Told(&["HOURLY"], &["cadence_days"]),
        ),
        (
            vec![],
            vec![("rrule", leap), ("counts_from", "2027-03-01")],
            Verdict::Told(&["2027-03-01", "counts_from"], &[]),
        ),
        (
            vec![],
            vec![("rrule", leap), ("counts_from", "2028-03-01")],
            Verdict::Lands,
        ),
        // A write that moves only the day the rule runs from is judged against
        // the stored rule: the basis alone, then the anchor alone.
        (
            vec![("rrule", leap), ("counts_from", "2028-03-01")],
            vec![("rrule", leap), ("counts_from", "2029-03-01")],
            Verdict::Told(&["2029-03-01", "counts_from"], &[]),
        ),
        (
            vec![("rrule", leap), ("counts_from", "2028-03-01")],
            vec![
                ("rrule", leap),
                ("counts_from", "2028-03-01"),
                ("anchored_on", "2029-03-01"),
            ],
            Verdict::Told(&["2029-03-01", "anchored_on"], &[]),
        ),
        (
            vec![("rrule", leap), ("counts_from", "2028-03-01")],
            vec![("rrule", leap), ("counts_from", "2030-03-01")],
            Verdict::Lands,
        ),
        (
            vec![("rrule", leap), ("counts_from", "2028-03-01")],
            vec![
                ("rrule", leap),
                ("counts_from", "2028-03-01"),
                ("anchored_on", "2030-03-01"),
            ],
            Verdict::Lands,
        ),
        // Once anchored, the basis is not the day the rule runs from.
        (
            vec![
                ("rrule", leap),
                ("counts_from", "2028-03-01"),
                ("anchored_on", "2028-03-01"),
            ],
            vec![
                ("rrule", leap),
                ("counts_from", "2029-03-01"),
                ("anchored_on", "2028-03-01"),
            ],
            Verdict::Lands,
        ),
        (vec![], vec![cadence], Verdict::Lands),
        (vec![], vec![("rrule", monthly)], Verdict::Lands),
        (
            vec![],
            vec![("last_check_in", "2026-08-01")],
            Verdict::Lands,
        ),
        (vec![], vec![cadence, policy], Verdict::Lands),
        (vec![cadence, policy], vec![cadence], Verdict::Lands),
    ];
    for (before, after, verdict) in rows {
        let outcome = guard_fit("rhythm", &bag(&before), &bag(&after), &[]);
        let case = format!("{before:?} to {after:?}: {outcome:?}");
        match verdict {
            Verdict::Lands => assert!(outcome.is_ok(), "{case}"),
            Verdict::Breaks => assert!(
                matches!(&outcome, Err(MemoryError::BreaksSchedule { missing, .. })
                    if missing == "cadence_days"),
                "{case}"
            ),
            Verdict::Told(named, unnamed) => {
                let Err(MemoryError::InvalidFact(why)) = &outcome else {
                    panic!("{case}");
                };
                assert!(named.iter().all(|word| why.contains(word)), "{case}");
                assert!(!unnamed.iter().any(|word| why.contains(word)), "{case}");
            }
        }
    }
}

/// **Only the session that wrote a testimony claim may change what it says**:
/// its words, details and values. A resend of what it holds, a key that only
/// describes it, the due moment jojobot works out, an archive with its reason
/// and a move of a document's section are nobody's rewrite, and an inference is
/// anybody's.
#[test]
fn only_the_writing_session_rewrites_what_testimony_says() {
    let bag = |pairs: &[(&str, &str)]| -> std::collections::BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect()
    };
    let declared = [types::DeclaredType::shipped(
        "testified-label",
        vec![types::Field::describing("label")],
    )];
    let said = {
        let mut fact = stored(
            "f1",
            FactStatus::Active,
            &[("mug", "blue"), ("due_on", "2026-10-01")],
        );
        fact.details = Some("brews it for four minutes".into());
        fact
    };
    let guessed = Fact {
        provenance: Provenance::Inference,
        ..said.clone()
    };
    let section = {
        let mut fact = stored(
            "f2",
            FactStatus::Active,
            &[(document::LEVEL, "1"), (document::ORDER, "V")],
        );
        fact.home = who("document:homer");
        fact.subject = who("document:homer");
        fact
    };
    let keeps_order = stored("f3", FactStatus::Active, &[(document::ORDER, "1")]);
    let values = |fields: &[(&str, &str)], clear: &[&str]| FactPatch {
        fields: bag(fields),
        clear_fields: clear.iter().map(|key| key.to_string()).collect(),
        ..Default::default()
    };
    let setting = {
        let mut fact = stored("f4", FactStatus::Active, &[("weight", "90")]);
        fact.sets = ["weight".to_string()].into_iter().collect();
        fact
    };
    let reset = FactPatch {
        sets: ["weight".to_string()].into_iter().collect(),
        ..values(&[("weight", "95")], &[])
    };
    let words = |content: &str| FactPatch {
        content: Some(content.to_string()),
        ..Default::default()
    };
    let details = |details: &str| FactPatch {
        details: Some(details.to_string()),
        ..Default::default()
    };
    let stating = |provenance| FactPatch {
        provenance: Some(provenance),
        ..details("brews it for ten minutes")
    };
    let archive = FactPatch {
        status: Some(FactStatus::Archived),
        ..details("the operator corrected this")
    };
    let resend = FactPatch {
        content: Some("keeps the ledger".into()),
        ..values(&[("mug", "blue"), ("label", "resent")], &[])
    };
    //   (claim, the session that wrote it, the caller, patch, refused)
    let rows = [
        (&said, Some("a"), "b", resend, false),
        // A key in the setting bag is a value the claim says, like any other.
        (&setting, Some("a"), "b", reset, true),
        (&said, Some("a"), "b", values(&[("mug", "red")], &[]), true),
        (
            &said,
            Some("a"),
            "b",
            values(&[("handle", "wooden")], &[]),
            true,
        ),
        (&said, Some("a"), "b", values(&[], &["mug"]), true),
        (&said, None, "a", values(&[("mug", "red")], &[]), true),
        (&said, Some("a"), "a", values(&[("mug", "red")], &[]), false),
        (&said, Some("a"), "a", values(&[], &["mug"]), false),
        (
            &said,
            Some("a"),
            "b",
            values(&[("label", "a note")], &[]),
            false,
        ),
        (&said, Some("a"), "b", values(&[], &["due_on"]), false),
        (
            &guessed,
            Some("a"),
            "b",
            values(&[("mug", "green")], &[]),
            false,
        ),
        (
            &said,
            Some("a"),
            "b",
            details("brews it for ten minutes"),
            true,
        ),
        (&said, Some("a"), "b", details(""), true),
        (&said, Some("a"), "b", stating(Provenance::Testimony), true),
        (&said, Some("a"), "b", stating(Provenance::Inference), true),
        (
            &said,
            Some("a"),
            "b",
            stating(Provenance::Observation),
            true,
        ),
        (&said, None, "a", details("brews it for ten minutes"), true),
        (
            &said,
            Some("a"),
            "b",
            details("  brews it for four minutes\n"),
            false,
        ),
        (
            &said,
            Some("a"),
            "a",
            details("brews it for five minutes"),
            false,
        ),
        (
            &guessed,
            Some("a"),
            "b",
            details("brews it for ten minutes"),
            false,
        ),
        (&said, Some("a"), "b", archive.clone(), false),
        (
            &section,
            Some("a"),
            "b",
            values(&[(document::ORDER, "W")], &[]),
            false,
        ),
        (
            &section,
            Some("a"),
            "b",
            words("# Said by somebody else"),
            true,
        ),
        (
            &section,
            Some("a"),
            "b",
            values(&[(document::ORDER, "X"), (document::LEVEL, "2")], &[]),
            true,
        ),
        (
            &keeps_order,
            Some("a"),
            "b",
            values(&[(document::ORDER, "2")], &[]),
            true,
        ),
    ];
    for (fact, written_in, caller, patch, refused) in rows {
        let patch = FactPatch {
            session: Some(caller.to_string()),
            ..patch
        };
        let case = format!("{} by {caller}: {patch:?}", fact.address());
        let outcome = settle_rewrite(&fact.address(), fact, patch, written_in, &declared);
        assert_eq!(
            matches!(outcome, Err(MemoryError::TestimonyRewritten { .. })),
            refused,
            "{case}: {outcome:?}"
        );
        assert!(outcome.is_ok() || refused, "{case}: {outcome:?}");
    }
    // The writer's own rewrite of the details keeps the claim testimony.
    let own = FactPatch {
        session: Some("a".to_string()),
        ..details("brews it for five minutes")
    };
    let own = settle_rewrite(&said.address(), &said, own, Some("a"), &declared)
        .expect("the writing session rewrites its details");
    let mut rewritten = said.clone();
    apply_fact_patch(&mut rewritten, &own).expect("the rewrite applies");
    assert_eq!(rewritten.provenance, Provenance::Testimony);
    assert_eq!(
        rewritten.details.as_deref(),
        Some("brews it for five minutes")
    );
    // The reason of an archive goes to its own field and leaves the details.
    let settled = settle_rewrite(&said.address(), &said, archive, Some("a"), &declared)
        .expect("an archive lands");
    assert_eq!(settled.details, None);
    assert_eq!(
        settled.fields.get(ARCHIVE_REASON).map(String::as_str),
        Some("the operator corrected this")
    );
}

/// **Only the keys jojobot writes itself are refused when cleared**: the one a
/// retraction writes and the one a merge writes. Every other key, however alike,
/// is the caller's to clear; the check is on the trimmed key, and one reserved
/// key among others is enough.
#[test]
fn only_the_reserved_keys_are_refused_when_cleared() {
    let keys = |list: &[&str]| list.iter().map(|k| k.to_string()).collect::<Vec<_>>();
    //   (cleared keys, refused)
    let table = [
        (keys(&[]), false),
        (keys(&["status"]), false),
        (keys(&["retracts_not"]), false),
        (keys(&[RETRACTS]), true),
        (keys(&["  retracts  "]), true),
        (keys(&["status", MERGED_FROM]), true),
        (keys(&[MERGED_FROM, "status"]), true),
    ];
    for (cleared, refused) in table {
        let outcome = validate_cleared_fields(&cleared);
        assert_eq!(
            matches!(outcome, Err(MemoryError::InvalidFact(_))),
            refused,
            "{cleared:?}: {outcome:?}"
        );
        assert!(outcome.is_ok() || refused, "{cleared:?}: {outcome:?}");
        // The refusal names the key it stopped, and the verb that records what
        // is so now.
        if let Err(MemoryError::InvalidFact(reason)) = &outcome {
            let stopped = cleared
                .iter()
                .map(|key| key.trim())
                .find(|key| [RETRACTS, MERGED_FROM].contains(key))
                .expect("a refused row clears a reserved key");
            assert!(reason.contains(stopped), "{cleared:?}: {reason}");
            assert!(reason.contains("capture"), "{cleared:?}: {reason}");
        }
    }
}

/// **What can be taken back.** An archived row is already so (its own
/// variant, not a second sentence of one refusal); a retraction cannot be
/// retracted; anything else active can. Archived wins over retraction when a
/// row is both, because the state is the first fact asked.
#[test]
fn a_row_can_be_retracted_once_and_a_retraction_never() {
    enum Verdict {
        Retractable,
        Already,
        Not,
    }
    let marker = (RETRACTS, "person:milhouse#f9");
    //   (row, verdict)
    let table = [
        (stored("f1", FactStatus::Active, &[]), Verdict::Retractable),
        (
            stored("f2", FactStatus::Active, &[("note", "x")]),
            Verdict::Retractable,
        ),
        (stored("f3", FactStatus::Archived, &[]), Verdict::Already),
        (stored("f4", FactStatus::Active, &[marker]), Verdict::Not),
        (
            stored("f5", FactStatus::Archived, &[marker]),
            Verdict::Already,
        ),
    ];
    for (row, verdict) in table {
        let outcome = check_retractable(&row);
        match (verdict, &outcome) {
            (Verdict::Retractable, Ok(())) => {}
            (Verdict::Already, Err(MemoryError::AlreadyRetracted { attempted }))
            | (Verdict::Not, Err(MemoryError::NotRetractable { attempted, .. })) => {
                assert_eq!(attempted, &row.address().to_string());
            }
            _ => panic!("{row:?}: {outcome:?}"),
        }
    }
}

/// **The account a retraction leaves.** It is homed with the row it takes
/// back, names it by address in the reserved key and nothing else in the bag,
/// carries the reason when one was given (trimmed, a blank one is none) and a
/// stated absence when none was; a multi-line reason is refused; a row that
/// cannot be retracted yields no account.
#[test]
fn a_retraction_account_names_its_target_and_carries_the_reason_or_its_absence() {
    let target = stored("f1", FactStatus::Active, &[]);
    let with_reason = retraction_of(&target, Some("  it was a mistake  "), day(1)).expect("builds");
    assert_eq!(with_reason.subject, target.subject);
    assert_eq!(with_reason.content, normalize_content("it was a mistake"));
    assert_eq!(with_reason.recorded_at, day(1));
    assert_eq!(
        with_reason.fields,
        BTreeMap::from([(RETRACTS.to_string(), target.address().to_string())]),
        "the link is the only field"
    );
    let reasons_that_are_none = [None, Some(""), Some("   ")];
    let absent: Vec<String> = reasons_that_are_none
        .into_iter()
        .map(|reason| {
            retraction_of(&target, reason, day(1))
                .expect("builds")
                .content
        })
        .collect();
    assert!(
        absent.iter().all(|content| content == &absent[0]),
        "no reason, a blank reason and a space are the same account: {absent:?}"
    );
    assert_ne!(absent[0], with_reason.content);
    // **Every account has content**: a row needs a sentence even when nobody said
    // why, so the account of an absent reason is one the content rule accepts.
    // Equal to each other and different from the reasoned one is satisfied by an
    // empty string, which the store would refuse to write.
    for content in &absent {
        assert_eq!(validate_content(content), Ok(()), "{content:?}");
    }
    assert!(matches!(
        retraction_of(&target, Some("one\ntwo"), day(1)),
        Err(MemoryError::InvalidFact(_))
    ));
    let archived = stored("f2", FactStatus::Archived, &[]);
    assert!(matches!(
        retraction_of(&archived, Some("why"), day(1)),
        Err(MemoryError::AlreadyRetracted { .. })
    ));
    let retraction = stored(
        "f3",
        FactStatus::Active,
        &[(RETRACTS, "person:milhouse#f1")],
    );
    assert!(matches!(
        retraction_of(&retraction, None, day(1)),
        Err(MemoryError::NotRetractable { .. })
    ));
}

/// **The checks a new claim faces, in the order they are made.** One fault at
/// a time names its own variant; two faults name the earlier. Records written
/// beside the claim are refused first, then the subject, the content, the edge,
/// the span, the fields, and last the source an observation owes.
#[test]
fn a_new_claim_is_refused_by_the_first_clause_it_breaks() {
    let mut beside = claim("keeps the ledger");
    beside.also_written = vec![claim("another")];
    let session = NewFact::about(who("session:alpha"), "keeps the ledger", day(0));
    let blank = claim("   ");
    let two_lines = claim("one\ntwo");
    let mut bad_edge = claim("keeps the ledger");
    bad_edge.edge = Some(Edge::new(EdgeShape::Location, who("person:homer")));
    let mut orphan_end = claim("keeps the ledger");
    orphan_end.happened_through = Some(day(2));
    let mut reserved = claim("keeps the ledger");
    reserved.fields.insert(RETRACTS.into(), "x".into());
    let mut unsourced = claim("keeps the ledger");
    unsourced.provenance = Provenance::Observation;
    let mut sourced = claim("keeps the ledger");
    sourced.provenance = Provenance::Observation;
    sourced.fields.insert(READ_FROM.into(), "the ledger".into());
    let mut blank_source = claim("keeps the ledger");
    blank_source.provenance = Provenance::Observation;
    blank_source.fields.insert(READ_FROM.into(), "  ".into());
    // Two faults of different variants: the earlier clause names the refusal.
    let mut subject_then_content = NewFact::about(who("session:alpha"), "   ", day(0));
    subject_then_content.provenance = Provenance::Observation;
    let mut content_then_edge = claim("   ");
    content_then_edge.edge = Some(Edge::new(EdgeShape::Location, who("person:homer")));
    let mut edge_then_source = claim("keeps the ledger");
    edge_then_source.edge = Some(Edge::new(EdgeShape::Location, who("person:homer")));
    edge_then_source.provenance = Provenance::Observation;
    let mut span_then_fields = claim("keeps the ledger");
    span_then_fields.happened_through = Some(day(2));
    span_then_fields
        .fields
        .insert(RETRACTS.into(), "person:milhouse#f1".into());
    let mut beside_then_content = claim("   ");
    beside_then_content.also_written = vec![claim("another")];
    // The adjacent pair the table lacked: a bad edge before an orphan span end. They
    // refuse as different variants, so the table tells them apart. Content before
    // the span follows from content before the edge and the edge before the span.
    let mut edge_then_span = claim("keeps the ledger");
    edge_then_span.edge = Some(Edge::new(EdgeShape::Location, who("person:homer")));
    edge_then_span.happened_through = Some(day(2));
    // The two adjacent pairs of different variants no other row holds: records
    // written beside the claim before the subject, and bad fields before the
    // source an observation owes.
    let mut beside_then_subject = NewFact::about(who("session:alpha"), "keeps the ledger", day(0));
    beside_then_subject.also_written = vec![claim("another")];
    let mut fields_then_source = claim("keeps the ledger");
    fields_then_source
        .fields
        .insert(RETRACTS.into(), "person:milhouse#f1".into());
    fields_then_source.provenance = Provenance::Observation;
    // The faults alone, to tell which clause decided a refusal of one variant.
    let (span_alone, fields_alone) = (orphan_end.clone(), reserved.clone());
    let (beside_alone, content_alone) = (beside.clone(), blank.clone());
    let (two_span_fields, two_beside_content) =
        (span_then_fields.clone(), beside_then_content.clone());

    #[derive(Debug)]
    enum Refused {
        Fact,
        Subject,
        Edge,
        Unsourced,
        Nothing,
    }
    //   (claim, what refuses it)
    let table = [
        (claim("keeps the ledger"), Refused::Nothing),
        (sourced, Refused::Nothing),
        (beside, Refused::Fact),
        (session, Refused::Subject),
        (blank, Refused::Fact),
        (two_lines, Refused::Fact),
        (bad_edge, Refused::Edge),
        (orphan_end, Refused::Fact),
        (reserved, Refused::Fact),
        (unsourced, Refused::Unsourced),
        (blank_source, Refused::Unsourced),
        (subject_then_content, Refused::Subject),
        (content_then_edge, Refused::Fact),
        (edge_then_source, Refused::Edge),
        (span_then_fields, Refused::Fact),
        (beside_then_subject, Refused::Fact),
        (fields_then_source, Refused::Fact),
        (edge_then_span, Refused::Edge),
    ];
    for (fact, refused) in table {
        let outcome = validate_new_fact(&fact);
        let held = matches!(
            (&refused, &outcome),
            (Refused::Nothing, Ok(()))
                | (Refused::Fact, Err(MemoryError::InvalidFact(_)))
                | (Refused::Subject, Err(MemoryError::InvalidSubject(_)))
                | (Refused::Edge, Err(MemoryError::InvalidEdge(_)))
                | (Refused::Unsourced, Err(MemoryError::UnsourcedObservation))
        );
        assert!(held, "{fact:?} expected {refused:?}, got {outcome:?}");
    }
    // **Faults of one variant are told apart by the refusal each makes alone**:
    // two faults must come back as the earlier clause's refusal, and that
    // refusal must differ from the later clause's, or the pair proves nothing.
    for (both, earlier, later) in [
        (two_span_fields, span_alone, fields_alone),
        (two_beside_content, beside_alone, content_alone),
    ] {
        let (first, second) = (validate_new_fact(&earlier), validate_new_fact(&later));
        assert!(first.is_err() && second.is_err() && first != second);
        assert_eq!(validate_new_fact(&both), first, "{both:?}");
    }
    let week = NewFact::about(who("usage:alpha"), "keeps the ledger", day(0));
    assert!(matches!(
        validate_new_fact(&week),
        Err(MemoryError::WeekOfUsageWritten(_))
    ));
}

/// **A new entity is judged by the kinds of the store it is given, not by the
/// process.** The process has loaded every shipped kind; a store that declares
/// `person` alone refuses a `thing` handle and a parent of a kind it lacks, and a
/// store that declares both takes them.
#[test]
fn a_new_entity_is_judged_against_the_kinds_of_its_own_store() {
    let only_people = kinds::KindSet::new(vec![("person".to_string(), types::Origin::Shipped)]);
    let both = kinds::KindSet::new(vec![
        ("person".to_string(), types::Origin::Shipped),
        ("thing".to_string(), types::Origin::Shipped),
    ]);
    let make = |set: &kinds::KindSet, id: &str, parent: Option<&str>| {
        let parent = parent.map(who);
        super::validate_entity(set, &who(id), "Name", &[], "src", None, parent.as_ref())
    };
    assert!(matches!(
        make(&only_people, "thing:alpha", None),
        Err(MemoryError::InvalidSubject(_))
    ));
    assert!(matches!(
        make(&only_people, "person:homer", Some("thing:alpha")),
        Err(MemoryError::InvalidSubject(_))
    ));
    assert!(make(&both, "thing:alpha", None).is_ok());
    assert!(make(&both, "person:homer", Some("thing:alpha")).is_ok());
}

/// **A manager is named by a handle in form, and no store is asked its kind.** A
/// walk up a chart has no store to ask: a value of a well-formed handle names the
/// manager whatever kind it wears, and what is no handle in form names none. The
/// process loaded only the shipped kinds, so `zebra` is declared nowhere here.
#[test]
fn a_manager_is_named_by_a_handle_in_form() {
    assert_eq!(manager_in("bot:homer"), Some(who("bot:homer")));
    assert_eq!(manager_in(" zebra:keeper "), Some(who("zebra:keeper")));
    for not_a_handle in [
        "homer",
        "bot:",
        "a manager",
        "zebra:Keeper",
        "two words:x",
        "",
    ] {
        assert_eq!(manager_in(not_a_handle), None, "{not_a_handle:?}");
    }
}

/// **An address parses by its form, and no store is asked its kind.** A
/// well-formed address of a kind nobody declared parses and the read or write that
/// takes it answers for the kind; a spelling that is no address in form is refused
/// at parse. The process loaded only the shipped kinds, so `zebra` is declared
/// nowhere here.
#[test]
fn an_address_parses_by_its_form_and_the_kind_is_the_stores_to_judge() {
    let parsed = FactAddress::parse("zebra:keeper#f12").expect("a well-formed address");
    assert_eq!(
        parsed,
        FactAddress::new(who("zebra:keeper"), FactId("f12".into()))
    );
    for refused in [
        "person:homer",
        "homer#f1",
        "person:homer#",
        "two words:homer#f1",
        "zebra:Keeper#f1",
        "person:homer#F1",
    ] {
        assert!(
            matches!(
                FactAddress::parse(refused),
                Err(MemoryError::InvalidAddress(_))
            ),
            "{refused}"
        );
    }
}

/// **A query judges the handles it names by form, and a write judges them by the
/// kinds of its store.** The process loaded only the shipped kinds, so `zebra` is
/// declared nowhere here: a search for that subject and an edge object of that
/// kind pass the form check that a read or a parse takes, and the store's own set
/// refuses the edge a write would store.
#[test]
fn a_query_judges_a_handle_by_form_and_a_write_by_the_kinds_of_its_store() {
    let query = search::SearchQuery {
        subject: Some(who("zebra:keeper")),
        ..Default::default()
    };
    assert!(
        query.validate().is_ok(),
        "a well-formed subject of any kind"
    );
    let no_form = search::SearchQuery {
        subject: Some(who("keeper")),
        ..Default::default()
    };
    assert!(matches!(
        no_form.validate(),
        Err(MemoryError::InvalidSubject(_))
    ));
    let edge = Edge::new(EdgeShape::Connection, who("zebra:keeper"));
    assert!(validate_edge(&edge).is_ok(), "by form");
    assert!(
        matches!(
            validate_edge_in(&kinds::KindSet::shipped(), &edge),
            Err(MemoryError::InvalidSubject(_))
        ),
        "a store that does not declare zebra refuses the edge a write would store"
    );
    let declared = kinds::KindSet::new(vec![("zebra".to_string(), types::Origin::Declared)]);
    assert!(validate_edge_in(&declared, &edge).is_ok());
}

/// A claim judged against a store that declares the shipped kinds.
fn validate_new_fact(fact: &NewFact) -> Result<(), MemoryError> {
    super::validate_new_fact_in(&kinds::KindSet::shipped(), fact)
}

/// An entity judged against a store that declares the shipped kinds.
fn validate_entity(
    id: &EntityId,
    name: &str,
    aliases: &[String],
    source: &str,
    crm: Option<&str>,
    parent: Option<&EntityId>,
) -> Result<(), MemoryError> {
    super::validate_entity(
        &kinds::KindSet::shipped(),
        id,
        name,
        aliases,
        source,
        crm,
        parent,
    )
}

/// **The shape of a new entity.** Each clause names the same variant, so the
/// table walks the inputs one fault at a time, plus the two kinds that must
/// name a parent and the rule that a parent must be a handle.
#[test]
fn a_new_entity_is_refused_by_the_clause_it_breaks() {
    let ok = |id: &str, name: &str| validate_entity(&who(id), name, &[], "the fixture", None, None);
    let long = "a".repeat(201);
    let edge = "a".repeat(200);
    assert!(ok("person:milhouse", "Milhouse").is_ok());
    assert!(ok("person:milhouse", &edge).is_ok(), "200 is the limit");
    //   (outcome, refused as an entity)
    let table = [
        (ok("person:milhouse", ""), true),
        (ok("person:milhouse", "   "), true),
        (ok("person:milhouse", &long), true),
        (ok("person:milhouse", "two\nlines"), true),
        (ok("person:milhouse", "back`tick"), true),
        (ok("person:milhouse/2", "Milhouse"), true),
        (
            validate_entity(
                &who("person:milhouse"),
                "M",
                &["a,b".into()],
                "src",
                None,
                None,
            ),
            true,
        ),
        (
            validate_entity(
                &who("person:milhouse"),
                "M",
                &["".into()],
                "src",
                None,
                None,
            ),
            true,
        ),
        (
            validate_entity(&who("person:milhouse"), "M", &[], "", None, None),
            true,
        ),
        (
            validate_entity(
                &who("person:milhouse"),
                "M",
                &[],
                "src",
                Some("card 4"),
                None,
            ),
            true,
        ),
        (
            validate_entity(&who("person:milhouse"), "M", &[], "src", Some("a,b"), None),
            true,
        ),
        (
            validate_entity(
                &who("person:milhouse"),
                "M",
                &[],
                "src",
                Some("card:4"),
                None,
            ),
            false,
        ),
        (
            validate_entity(
                &who("person:milhouse"),
                "M",
                &[],
                "src",
                Some("ENG-`421`"),
                None,
            ),
            true,
        ),
        (
            validate_entity(&who("person:milhouse"), "M", &[], "src", Some(""), None),
            true,
        ),
        (
            validate_entity(
                &who("person:milhouse"),
                "M",
                &[],
                "src",
                Some("ENG-421"),
                None,
            ),
            false,
        ),
        (
            validate_entity(&who("rhythm:alpha"), "Loop", &[], "src", None, None),
            true,
        ),
        (
            validate_entity(&who("promise:alpha"), "Promise", &[], "src", None, None),
            true,
        ),
        (
            validate_entity(
                &who("rhythm:alpha"),
                "Loop",
                &[],
                "src",
                None,
                Some(&who("thing:beta")),
            ),
            false,
        ),
        (
            validate_entity(
                &who("promise:alpha"),
                "Promise",
                &[],
                "src",
                None,
                Some(&who("person:homer")),
            ),
            false,
        ),
    ];
    for (outcome, refused) in table {
        match (refused, &outcome) {
            (true, Err(MemoryError::InvalidEntity(_))) | (false, Ok(())) => {}
            _ => panic!("expected refused={refused}, got {outcome:?}"),
        }
    }
    // A parent that is not a handle is refused as a subject, not as an entity:
    // the guard answers the other parent questions.
    let malformed = validate_entity(
        &who("thing:alpha"),
        "Alpha",
        &[],
        "src",
        None,
        Some(&who("not a handle")),
    );
    assert!(
        matches!(malformed, Err(MemoryError::InvalidSubject(_))),
        "{malformed:?}"
    );
    // A session is not an entity to create.
    assert!(matches!(
        ok("session:alpha", "Alpha"),
        Err(MemoryError::InvalidSubject(_))
    ));
}

/// **A reserved field key is refused by name**, and the words an edge is drawn
/// with are ordinary keys of a claim's own fields.
#[test]
fn a_reserved_field_key_is_refused_by_name_and_the_edge_words_are_not_reserved() {
    let one = |key: &str| BTreeMap::from([(key.to_string(), "a value".to_string())]);
    for reserved in [RETRACTS, MERGED_FROM] {
        let refused = validate_fields(&one(reserved));
        let Err(MemoryError::InvalidFact(reason)) = refused else {
            panic!("{reserved} is jojobot's to write: {refused:?}");
        };
        assert!(reason.contains(reserved), "{reason}");
        assert!(reason.contains("record"), "{reason}");
    }
    for ordinary in ["kind", "type", "ref"] {
        assert_eq!(validate_fields(&one(ordinary)), Ok(()), "{ordinary}");
    }
}

/// **A patch moves what it names and nothing else.** Each row names a patch and
/// the whole claim it leaves, so a day, a status, a standing or a backing that
/// moved unasked is seen.
#[test]
fn a_patch_moves_only_what_it_names() {
    let mut guess = stored("f1", FactStatus::Active, &[]);
    guess.provenance = Provenance::Inference;
    guess.standing = Standing::Open;
    let mut said = guess.clone();
    said.provenance = Provenance::Testimony;
    said.standing = Standing::Settled;
    let reworded = FactPatch {
        content: Some("does not keep the ledger".into()),
        provenance: Some(Provenance::Inference),
        ..Default::default()
    };
    let receipt = Receipt::Check("read it off the door".into());
    let reworded_again = reworded.clone();

    let mut refuted = guess.clone();
    refuted.content = "does not keep the ledger".into();
    let mut redated = refuted.clone();
    redated.recorded_at = day(5);
    let mut promoted = guess.clone();
    promoted.provenance = Provenance::Testimony;
    let mut settled = guess.clone();
    settled.standing = Standing::Settled;
    settled.receipt = Some(receipt.clone());
    let mut demoted = said.clone();
    demoted.provenance = Provenance::Inference;
    // A claim that holds an edge and a source, and what each clear leaves of it.
    let edge = Edge {
        shape: EdgeShape::About,
        object: who("person:nelson"),
    };
    let source = FactAddress::new(who("person:milhouse"), FactId("f2".into()));
    let mut linked = guess.clone();
    linked.edge = Some(edge.clone());
    linked.derived_from = Some(source);
    let mut edge_kept = refuted.clone();
    edge_kept.edge = linked.edge.clone();
    edge_kept.derived_from = linked.derived_from.clone();
    let mut edge_cleared = refuted.clone();
    edge_cleared.derived_from = linked.derived_from.clone();
    let older_edge = Edge {
        shape: EdgeShape::About,
        object: who("person:milhouse"),
    };
    let mut older = linked.clone();
    older.edge = Some(older_edge);
    let mut edge_replaced = linked.clone();
    edge_replaced.edge = Some(edge.clone());
    let mut source_cleared = guess.clone();
    source_cleared.edge = linked.edge.clone();

    //   (name, claim before, patch, claim after)
    let table = [
        ("new words", &guess, reworded.clone(), refuted),
        (
            "new words on a new day",
            &guess,
            FactPatch {
                recorded_at: Some(day(5)),
                ..reworded
            },
            redated,
        ),
        (
            "a promotion",
            &guess,
            FactPatch {
                provenance: Some(Provenance::Testimony),
                confirmed_by_user: true,
                ..Default::default()
            },
            promoted,
        ),
        (
            "a settling",
            &guess,
            FactPatch {
                standing: Some(Standing::Settled),
                receipt: Some(receipt),
                ..Default::default()
            },
            settled,
        ),
        (
            "a demotion",
            &said,
            FactPatch {
                provenance: Some(Provenance::Inference),
                ..Default::default()
            },
            demoted,
        ),
        (
            "new words leave the edge and the source",
            &linked,
            reworded_again.clone(),
            edge_kept,
        ),
        (
            "clearing the edge with new words",
            &linked,
            FactPatch {
                clear_edge: true,
                ..reworded_again
            },
            edge_cleared,
        ),
        (
            "an edge named beside its clear is the edge named",
            &older,
            FactPatch {
                clear_edge: true,
                edge: Some(edge),
                ..Default::default()
            },
            edge_replaced,
        ),
        (
            "clearing the source",
            &linked,
            FactPatch {
                clear_derived_from: true,
                ..Default::default()
            },
            source_cleared,
        ),
    ];
    for (name, before, patch, after) in table {
        let mut fact = before.clone();
        assert_eq!(apply_fact_patch(&mut fact, &patch), Ok(()), "{name}");
        assert_eq!(fact, after, "{name}");
    }
}

/// **A text edit is read off the claim's newest write, at that revision.** A
/// caller's own revision that is not the claim's is refused before the text is
/// looked at.
#[test]
fn a_text_edit_reads_the_newest_write_and_its_revision_first() {
    use super::text_edit::{TextEdit, TextField, read_text_edit};

    let mut first = stored("f1", FactStatus::Active, &[]);
    first.details = Some("one fish".into());
    let mut second = first.clone();
    second.details = Some("two fish".into());
    let chain = [
        ClaimWrite::of(&first, 1, None),
        ClaimWrite::of(&second, 2, None),
    ];
    let edit = |find: &str| TextEdit {
        field: TextField::Details,
        find: find.into(),
        replace: "red".into(),
    };

    let read = read_text_edit(&chain, &first.address(), &edit("two"), Some(2)).expect("current");
    assert_eq!((read.text.as_str(), read.revision), ("red fish", 2));
    assert!(matches!(
        read_text_edit(&chain, &first.address(), &edit("nowhere"), Some(1)),
        Err(MemoryError::StaleRevision {
            expected: 1,
            current: 2,
            ..
        })
    ));
}
