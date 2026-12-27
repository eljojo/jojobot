use super::*;
use crate::log::claims::Moment;
use crate::log::claims::tests::{Thing, state_from, state_of};
use crate::memory::search::DocScan;
use crate::memory::testing::walked::{Object, Selected, walked};
use crate::memory::{
    Boot, ClaimAttributes, Edge, Entity, FactId, FactStatus, Provenance, Standing,
};
use crate::testing::*;

/// What a question finds in the memory these documents describe.
fn resolve(
    scanned: &[DocScan],
    declarations: &[types::DeclaredType],
    query: &GraphQuery,
) -> Result<Selected, MemoryError> {
    walked(&Moment::of_state(state_from(scanned, declarations)), query)
}

mod ask;
mod fixtures;
mod roots;
use ask::*;
use fixtures::*;

// ---------------------------------------------------------------------------
// A. A view is a question: `asked_by_view`, `Asked::filled`, `view_narrows`, `Narrowing`
// ---------------------------------------------------------------------------

/// 🚨 **A filter is a record on the view, its own fields carrying the
/// key, the value, the comparison and the scope** — the same shape
/// every other claim on this store already is, so a view needs no
/// filter syntax of its own and no cap of one filter per key: several
/// filters are several records.
///
/// **Equals needs no `compare` field; `scope` defaults to `thing`.**
/// Both are named explicitly on the second filter here, to prove the
/// non-default path rather than only the common one.
#[test]
fn a_views_own_records_become_its_filters() {
    let held: std::collections::BTreeMap<String, String> = kv(&[("selects", "rhythm")]);
    let facts = vec![
        fact("view:contract-asked-by-view", "f1", "status is active")
            .with_fields(kv(&[("key", "status"), ("value", "active")])),
        fact(
            "view:contract-asked-by-view",
            "f2",
            "more than three donuts",
        )
        .with_fields(kv(&[
            ("key", "donuts_eaten"),
            ("value", "3"),
            ("compare", "greater"),
            ("scope", "record"),
        ])),
    ];
    let asked = asked_by_view(&held, &facts);
    assert_eq!(asked.selects.as_deref(), Some("rhythm"));
    assert_eq!(
        asked.filters.len(),
        2,
        "both records must become filters: {:?}",
        asked.filters
    );
    let status = asked
        .filters
        .iter()
        .find(|f| f.key.as_deref() == Some("status"))
        .expect("the status record must be a filter");
    assert_eq!(status.value.as_deref(), Some("active"));
    assert_eq!(status.compare, types::Compare::Equals);
    assert_eq!(status.scope, Scope::Thing);
    let donuts = asked
        .filters
        .iter()
        .find(|f| f.key.as_deref() == Some("donuts_eaten"))
        .expect("the donuts_eaten record must be a filter");
    assert_eq!(donuts.value.as_deref(), Some("3"));
    assert_eq!(donuts.compare, types::Compare::Greater);
    assert_eq!(donuts.scope, Scope::Record);
}

/// **A retracted filter record stops filtering.** The view's records
/// are read the same way any object's records are: an archived one is
/// history, not a live question.
#[test]
fn a_retracted_filter_record_is_not_asked() {
    let held = std::collections::BTreeMap::new();
    let facts = vec![
        fact("view:contract-asked-by-view", "f1", "status is active")
            .with_status(FactStatus::Archived)
            .with_fields(kv(&[("key", "status"), ("value", "active")])),
    ];
    let asked = asked_by_view(&held, &facts);
    assert!(
        asked.filters.is_empty(),
        "a retracted filter record must not be asked: {:?}",
        asked.filters
    );
}

/// 🚨 **A view can name a type to select structurally, and a relation
/// walk with its own direction, depth and fits_type** — both unresolved,
/// because resolving a name to a declaration needs a read this pure
/// function cannot make.
///
/// **Paired with the absence**: a view naming neither must answer
/// `None` for the walk, not a walk that names nothing — those are
/// different questions, the same distinction `args.follow` already
/// draws for a caller.
#[test]
fn a_views_own_fields_name_a_type_and_a_walk() {
    let held: std::collections::BTreeMap<String, String> = kv(&[
        ("selects", "person"),
        ("answers_type", "pet-owner"),
        ("follow_relation", "owner"),
        ("follow_direction", "in"),
        ("follow_depth", "2"),
        ("follow_fits_type", "pet"),
    ]);
    let asked = asked_by_view(&held, &[]);
    assert_eq!(asked.answers_type.as_deref(), Some("pet-owner"));
    let follow = asked.follow.expect("a walk was named");
    assert_eq!(follow.relation.as_deref(), Some("owner"));
    assert_eq!(follow.shape, None);
    assert_eq!(follow.direction.as_deref(), Some("in"));
    assert_eq!(follow.depth, Some(2));
    assert_eq!(follow.fits_type.as_deref(), Some("pet"));

    let bare: std::collections::BTreeMap<String, String> = kv(&[("selects", "person")]);
    let unasked = asked_by_view(&bare, &[]);
    assert_eq!(unasked.answers_type, None);
    assert_eq!(
        unasked.follow, None,
        "a view naming no walk must answer no walk, not one that names nothing",
    );
}

/// **A view names the keys of each object it shows, as a list in one field.**
/// `shows_keys` is read as the comma-separated list `shows` is, trimmed, and
/// a view naming none — or only blanks — answers `None`: every key, which is the
/// ordinary read and a different question from an empty list.
#[test]
fn a_views_own_fields_name_the_keys_to_show() {
    let named: std::collections::BTreeMap<String, String> = kv(&[
        ("selects", "bot"),
        ("shows_keys", " one_liner , reports_to ,"),
    ]);
    assert_eq!(
        asked_by_view(&named, &[]).keys,
        Some(vec!["one_liner".to_string(), "reports_to".to_string()]),
    );

    let bare: std::collections::BTreeMap<String, String> = kv(&[("selects", "bot")]);
    assert_eq!(asked_by_view(&bare, &[]).keys, None);

    let blank: std::collections::BTreeMap<String, String> =
        kv(&[("selects", "bot"), ("shows_keys", " , ")]);
    assert_eq!(
        asked_by_view(&blank, &[]).keys,
        None,
        "a list of blanks names no key, so it narrows nothing",
    );
}

fn worn(handle: &str) -> Thing<'_> {
    Thing {
        handle,
        ..Default::default()
    }
}

/// **A view is filled from the inputs of a call**: its `where` takes the values,
/// its `parent` is the thing the input names, and a left-out input drops the
/// terms that use it. **Paired**: the same view asked with nothing is the view
/// with those terms gone, and a view with no inputs asked with nothing comes back
/// as it was.
#[test]
fn a_view_is_filled_from_the_inputs_of_a_call() {
    let day = jiff::civil::date(2026, 10, 14);
    let state = state_of(&[worn("project:atlas"), worn("bot:gamma")]);
    let (filled, parent) = a_view_with_an_input()
        .filled(
            "view:ready",
            &kv(&[("project", "project:atlas"), ("who", "bot:gamma")]),
            &state,
            day,
        )
        .expect("a call that fits");
    assert_eq!(
        filled.expression.as_deref(),
        Some("status != done && owner = bot:gamma")
    );
    assert_eq!(parent.as_ref().map(EntityId::as_str), Some("project:atlas"));

    let (left_out, no_parent) = a_view_with_an_input()
        .filled("view:ready", &kv(&[]), &state, day)
        .expect("every input is optional");
    assert_eq!(left_out.expression.as_deref(), Some("status != done"));
    assert_eq!(no_parent, None);

    let plain = asked_by_view(
        &kv(&[("selects", "work"), ("where", "status != done")]),
        &[],
    );
    let (same, nothing) = plain
        .clone()
        .filled("view:colleagues", &kv(&[]), &state, day)
        .expect("nothing asked of a view that takes nothing");
    assert_eq!(same.expression, plain.expression);
    assert_eq!(nothing, None);
}

/// **A view's `answers_type` may be an input**, bound the way its `parent` is: the
/// call's words become the name of the type, and a left-out input asks for no type.
#[test]
fn a_view_takes_the_type_it_asks_for_from_an_input() {
    let day = jiff::civil::date(2026, 10, 14);
    let view = || {
        asked_by_view(
            &kv(&[
                ("selects", "thing"),
                ("inputs", "type: text"),
                ("answers_type", "$type"),
            ]),
            &[],
        )
    };
    let (filled, _) = view()
        .filled(
            "view:of-type",
            &kv(&[("type", "bike")]),
            &State::default(),
            day,
        )
        .expect("a call that fits");
    assert_eq!(filled.answers_type.as_deref(), Some("bike"));

    let optional = asked_by_view(
        &kv(&[
            ("selects", "thing"),
            ("inputs", "type: text?"),
            ("answers_type", "$type"),
        ]),
        &[],
    );
    let (left_out, _) = optional
        .filled("view:of-type", &kv(&[]), &State::default(), day)
        .expect("the input is optional");
    assert_eq!(left_out.answers_type, None);

    // A type written into the view is the type, whatever a call sends.
    let named = asked_by_view(&kv(&[("selects", "thing"), ("answers_type", "bike")]), &[]);
    let (same, _) = named
        .filled("view:my-bikes", &kv(&[]), &State::default(), day)
        .expect("a view that names its type");
    assert_eq!(same.answers_type.as_deref(), Some("bike"));
}

/// **A call that does not fit is refused and the view is not run**, and a view
/// that names a thing as its `parent` reaches it through the handles it wore.
#[test]
fn a_call_that_does_not_fit_a_view_is_refused_and_a_named_parent_follows_a_rename() {
    let day = jiff::civil::date(2026, 10, 14);
    let state = state_of(&[Thing {
        wore: &["project:the-move"],
        ..worn("project:atlas")
    }]);
    let refused = a_view_with_an_input()
        .filled(
            "view:ready",
            &kv(&[("projekt", "project:atlas")]),
            &state,
            day,
        )
        .expect_err("an input nobody declared");
    assert!(refused.words.contains("projekt"), "{}", refused.words);
    assert!(
        refused.words.contains("project: kind project?"),
        "{}",
        refused.words
    );

    let named = asked_by_view(
        &kv(&[("selects", "work"), ("parent", "project:the-move")]),
        &[],
    );
    let (_, parent) = named
        .filled("view:loops", &kv(&[]), &state, day)
        .expect("a view that names its parent");
    assert_eq!(
        parent.as_ref().map(EntityId::as_str),
        Some("project:atlas"),
        "the handle it was saved under still reaches the thing"
    );
}

/// 🚨 **A selection narrowed in any one way asks a question, and the list of ways
/// is the one `narrows_nothing` reads.** Each way is built by hand here and not
/// read from `Narrowing::ALL`, so a way left off that list reads as a selection
/// that narrows nothing and this case goes red on it. Paired: a selection with no
/// way at all narrows nothing.
#[test]
fn a_selection_narrowed_in_any_one_way_asks_a_question() {
    let ways = [
        (
            "subject",
            Selection {
                subject: Some(EntityId("thing:gamma".into())),
                ..Selection::default()
            },
        ),
        (
            "kind",
            Selection {
                kind: Some(EntityKind::THING),
                ..Selection::default()
            },
        ),
        (
            "parent",
            Selection {
                parent: Some(EntityId("project:atlas".into())),
                ..Selection::default()
            },
        ),
        (
            "roots",
            Selection {
                roots: true,
                ..Selection::default()
            },
        ),
        (
            "overdue",
            Selection {
                owed: true,
                ..Selection::default()
            },
        ),
        (
            "readiness",
            Selection {
                ready: true,
                ..Selection::default()
            },
        ),
        (
            "unreviewed",
            Selection {
                unreviewed: true,
                ..Selection::default()
            },
        ),
        (
            "answers_type",
            Selection {
                answers_type: Some(types::DeclaredType::new("pet", Vec::new())),
                ..Selection::default()
            },
        ),
        (
            "filter",
            Selection {
                fields: vec![FieldFilter::key("status")],
                ..Selection::default()
            },
        ),
        (
            "near",
            Selection {
                near: Some(Nearness {
                    day: "2026-03-15".parse().expect("a day"),
                    within_days: 3,
                    clock: Clock::RecordedOn,
                }),
                ..Selection::default()
            },
        ),
    ];
    assert_eq!(
        ways.len(),
        Narrowing::ALL.len(),
        "every way a recall narrows is built here"
    );
    for (named, selection) in &ways {
        assert!(
            !selection.narrows_nothing(),
            "a selection narrowed by {named} alone narrows something"
        );
    }
    assert!(Selection::default().narrows_nothing());
}

/// **What narrows a view is the same list, spelled as the view holds it.** Each
/// key is built by hand, and a key that is not one of them narrows nothing. The
/// refusals name exactly these keys.
#[test]
fn a_view_narrows_by_the_keys_the_one_list_spells() {
    for held in [
        &[("selects", "work")][..],
        &[("parent", "project:atlas")],
        &[("asks", "overdue")],
        &[("asks", "ready")],
        &[("asks", "plan")],
        &[("answers_type", "bike")],
        &[("where", "status = now")],
    ] {
        assert!(view_narrows(&kv(held)), "{held:?} narrows a view");
    }
    for held in [
        &[][..],
        &[("shows", "facts")],
        &[("selects", "  ")],
        &[("order", "name ascending"), ("scope", "record")],
    ] {
        assert!(!view_narrows(&kv(held)), "{held:?} narrows nothing");
    }
    assert_eq!(
        Narrowing::view_keys(),
        [
            "selects",
            "parent",
            "asks: overdue",
            "asks: ready or asks: plan",
            "asks: unreviewed",
            "answers_type",
            "where"
        ]
    );
}

// ---------------------------------------------------------------------------
// B. Who may read: the owner check, `withheld`, `readable_for_screen`
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// C. Near a day: `Nearness`, `Clock`, `unplaced`
// ---------------------------------------------------------------------------

/// **What else was recorded around this day.**
///
/// Every claim carries the day it is true of, and nothing could be asked
/// about it associatively. Real questions arrive shaped as *when plus
/// who* — *what was said back in August* — and the store held the answer
/// with no way to be asked for it.
///
/// **Both halves in one case.** A window that kept everything would pass a
/// check that only looked for the near record, and a dead build that kept
/// nothing would pass one that only looked for the far one missing.
#[test]
fn a_selection_near_a_day_keeps_the_records_in_its_window_and_drops_the_rest() {
    shipped_kinds();
    let dated = |id: &str, day: &str, content: &str| {
        fact("person:milhouse", id, content).with_recorded_at(civil(day))
    };
    let scanned = vec![doc(
        entity("person:milhouse", "Milhouse"),
        "His page.",
        vec![
            dated("f1", "2026-08-16", "said the thing about the committee"),
            dated("f2", "2026-02-01", "said something in February"),
        ],
    )];
    let query = selecting(Selection {
        near: Some(Nearness {
            day: civil("2026-08-18"),
            within_days: 7,
            clock: Clock::RecordedOn,
        }),
        ..Selection::default()
    });
    let objects = resolved(&scanned, &[], &query).expect("a read, not an error");
    let content: Vec<&str> = objects
        .iter()
        .flat_map(|o| o.facts.iter())
        .map(|f| f.content.as_str())
        .collect();
    assert!(
        content.iter().any(|c| c.contains("committee")),
        "a record two days from the day asked about is not in the answer: {content:?}",
    );
    assert!(
        !content.iter().any(|c| c.contains("February")),
        "a record six months away came back, so the window keeps everything: {content:?}",
    );

    // 🚨 **A thing planned for next year does not sit in next year.** The
    // booking below is recorded today and carries 2027 as the day it
    // happens. Before the split there was one date field, so recording it
    // put 2027 on the claim — and the claim then answered a window around
    // 2027 and NOT one around the day it was written, which is where a
    // caller asking what was recorded this week looks for it.
    //
    // **Both halves**: it comes back for the day it was recorded on, and
    // it does not come back for the day it happens.
    let booking = dated("f3", "2026-08-16", "booked the trip for next June").with_attributes(
        ClaimAttributes {
            happened_at: Some(civil("2027-06-01")),
            ..Default::default()
        },
    );
    let with_booking = vec![doc(
        entity("person:milhouse", "Milhouse"),
        "His page.",
        vec![booking],
    )];
    let recorded_week = resolve(&with_booking, &[], &query).expect("a read");
    assert_eq!(
        facts_in(&recorded_week),
        1,
        "a claim recorded two days from the day asked about did not come back",
    );
    let next_year = resolve(
        &with_booking,
        &[],
        &query.clone().near(Nearness {
            day: civil("2027-06-01"),
            within_days: 7,
            clock: Clock::RecordedOn,
        }),
    )
    .expect("a read");
    assert_eq!(
        facts_in(&next_year),
        0,
        "the day the thing HAPPENS placed the claim, so a booking sits in next year",
    );

    // 🚨 **`Clock::HappenedAt` is the clock that DOES place a claim by the
    // day it happens.** Both halves, on the same booking: it comes back
    // for a window around the day it happens, and it does NOT come back
    // for a window around the day it was recorded — the mirror image of
    // `RecordedOn` above, proving this clock reads its own field rather
    // than falling back to another one.
    let asking_happened_at = |day: &str| {
        selecting(Selection {
            near: Some(Nearness {
                day: civil(day),
                within_days: 7,
                clock: Clock::HappenedAt,
            }),
            ..Selection::default()
        })
    };
    let near_the_event =
        resolve(&with_booking, &[], &asking_happened_at("2027-06-04")).expect("a read");
    assert_eq!(
        facts_in(&near_the_event),
        1,
        "a window around the day the booking HAPPENS did not find it",
    );
    let near_the_recording =
        resolve(&with_booking, &[], &asking_happened_at("2026-08-18")).expect("a read");
    assert_eq!(
        facts_in(&near_the_recording),
        0,
        "a window around the day the booking was RECORDED found it on the happened-at \
             clock, so this clock is reading the wrong field",
    );
}

/// 🚨 **A span is near across its whole length, not only at its start.**
///
/// A fact whose `happened_through` names an end used to be placed by
/// `happened_at` alone, so a day squarely inside the recorded span read as
/// far from it once the window no longer reached back to the start.
///
/// **Four states in one case**: a day inside the span, the span's own end
/// day, a day genuinely outside the window on either side, and a
/// single-day fact with no span at all — any of the first three passing
/// alone is what a window widened until everything matches would also
/// produce, and the fourth is the regression the fix must not cause.
#[test]
fn a_happened_at_window_reaches_the_whole_span_not_only_its_start() {
    shipped_kinds();
    let spanning = fact(
        "person:milhouse",
        "f1",
        "the conference ran a stretch of June",
    )
    .with_attributes(ClaimAttributes {
        happened_at: Some(civil("2027-06-01")),
        happened_through: Some(civil("2027-06-10")),
        ..Default::default()
    });
    let scanned = vec![doc(
        entity("person:milhouse", "Milhouse"),
        "His page.",
        vec![spanning],
    )];
    let asking = |day: &str| {
        selecting(Selection {
            near: Some(Nearness {
                day: civil(day),
                within_days: 1,
                clock: Clock::HappenedAt,
            }),
            ..Selection::default()
        })
    };
    let found = |scanned: &[DocScan], day: &str| {
        facts_in(&resolve(scanned, &[], &asking(day)).expect("a read"))
    };

    assert_eq!(
        found(&scanned, "2027-06-05"),
        1,
        "a day squarely inside the recorded span was not found near it",
    );
    assert_eq!(
        found(&scanned, "2027-06-10"),
        1,
        "the span's own end day was not found near it",
    );
    assert_eq!(
        found(&scanned, "2027-06-11"),
        1,
        "a day just past the span's END, inside the window of that end, was measured from \
             the START instead and read as far away",
    );
    assert_eq!(
        found(&scanned, "2027-06-12"),
        0,
        "a day outside the span by more than the window came back anyway",
    );
    assert_eq!(
        found(&scanned, "2027-05-30"),
        0,
        "a day before the span by more than the window came back anyway",
    );

    let single_day = vec![doc(
        entity("person:homer", "Homer"),
        "His page.",
        vec![
            fact("person:homer", "f2", "a claim about one day, no span").with_attributes(
                ClaimAttributes {
                    happened_at: Some(civil("2027-06-01")),
                    ..Default::default()
                },
            ),
        ],
    )];
    assert_eq!(
        found(&single_day, "2027-06-01"),
        1,
        "a single-day fact stopped being found on its own day",
    );
    assert_eq!(
        found(&single_day, "2027-06-12"),
        0,
        "a single-day fact was found eleven days from the only day it names",
    );
}

/// 🚨 **A day with nothing around it, and a clock that could not look, must
/// not read alike.**
///
/// The taken-in stamp is absent on every record written before it existed,
/// and it stays absent deliberately. So a read on that clock can come back
/// empty for two entirely different reasons: nothing was recorded near that
/// day, or nothing could be placed at all. **The count is what tells them
/// apart**, and without it the second silently reads as the first.
///
/// **Three states in one case**, because any two of them alone pass against
/// a build that has the third wrong.
#[test]
fn a_clock_that_cannot_place_a_record_counts_it_rather_than_dropping_it() {
    shipped_kinds();
    let scanned = vec![doc(
        entity("person:milhouse", "Milhouse"),
        "His page.",
        vec![
            fact("person:milhouse", "f1", "written before the stamp existed"),
            fact("person:milhouse", "f2", "also written before it"),
        ],
    )];
    let asking = |clock| {
        selecting(Selection {
            near: Some(Nearness {
                day: civil("2026-08-10"),
                within_days: 7,
                clock,
            }),
            ..Selection::default()
        })
    };

    // The claim's own date places every record, so nothing is unreadable
    // and the records really are near the day.

    let by_day = resolve(&scanned, &[], &asking(Clock::RecordedOn)).expect("a read");
    assert_eq!(
        by_day.picked.unplaced, 0,
        "the claim's own date is never absent, so nothing can be unplaceable on it",
    );
    assert_eq!(
        facts_in(&by_day),
        2,
        "the records are two days from the day asked about and did not come back",
    );

    // The same store on the other clock reaches nothing — and says so.
    let by_stamp = resolve(&scanned, &[], &asking(Clock::TakenIn)).expect("a read");
    assert_eq!(
        facts_in(&by_stamp),
        0,
        "a record with no stamp was placed on a clock that cannot place it",
    );
    assert_eq!(
        by_stamp.picked.unplaced, 2,
        "the read came back empty and said nothing about what it could not look at, which \
             reads exactly like a day with nothing around it",
    );
}

/// 🚨 **The count answers the question that was asked, not the store.**
///
/// A caller who named a subject or a kind asked about those records. A
/// count taken over every document the walk happened to scan tells them
/// their own records could not be placed when every one of them was — and
/// because a walk with a near-day read scans every entity, one unrelated
/// stampless record anywhere makes zero unreachable forever.
///
/// **Both halves in one read, because the negative alone is satisfied by a
/// count that is always zero**: a selection whose own records are all
/// placeable reports none, and a selection whose own records cannot be
/// placed still reports them.
#[test]
fn the_unplaceable_count_is_narrowed_the_way_the_selection_is() {
    shipped_kinds();
    let stamped = |home: &str, id: &str, content: &str| {
        fact(home, id, content)
            .with_inserted_at(Some("2026-08-09T12:00:00Z".parse().expect("a timestamp")))
    };
    let scanned = vec![
        // Every record placeable on the taken-in clock, and near the day.
        doc(
            entity("person:milhouse", "Milhouse"),
            "His page.",
            vec![
                stamped("person:milhouse", "f1", "taken in the day before"),
                stamped("person:milhouse", "f2", "and so was this one"),
            ],
        ),
        // Unrelated, and written before the stamp existed — the backfilled
        // corpus a real instance is mostly made of.
        doc(
            entity("place:moes", "Moe's Tavern"),
            "The tavern's page.",
            vec![
                fact("place:moes", "f1", "written before the stamp existed"),
                fact("place:moes", "f2", "also written before it"),
            ],
        ),
    ];
    let asking = |select: Selection| {
        selecting(Selection {
            near: Some(Nearness {
                day: civil("2026-08-10"),
                within_days: 7,
                clock: Clock::TakenIn,
            }),
            ..select
        })
    };
    let read = |select: Selection| resolve(&scanned, &[], &asking(select)).expect("a read");

    let his = read(Selection {
        subject: Some(EntityId("person:milhouse".to_string())),
        ..Selection::default()
    });
    assert_eq!(
        facts_in(&his),
        2,
        "his records are placeable and near the day"
    );
    assert_eq!(
        his.picked.unplaced, 0,
        "every record he has was placed, so the read that named him has nothing to report \
             about records it could not look at",
    );

    let theirs = read(Selection {
        kind: Some(EntityKind::PLACE),
        ..Selection::default()
    });
    assert_eq!(
        facts_in(&theirs),
        0,
        "no record of the tavern's can be placed"
    );
    assert_eq!(
        theirs.picked.unplaced, 2,
        "the tavern's own records are the ones this clock cannot look at, and a narrowed \
             count must still report them",
    );

    let people = read(Selection {
        kind: Some(EntityKind::PERSON),
        ..Selection::default()
    });
    assert_eq!(
        facts_in(&people),
        2,
        "the kind reaches the same placed records"
    );
    assert_eq!(
        people.picked.unplaced, 0,
        "a kind narrows the count the way a handle does",
    );

    let places = read(Selection {
        kind: Some(EntityKind::PLACE),
        ..Selection::default()
    });
    assert_eq!(
        places.picked.unplaced, 2,
        "the tavern drops out of the answer entirely because none of its records could be \
             placed, which is exactly why the count cannot be taken over the answer",
    );
}

// ---------------------------------------------------------------------------
// D. Selection: kind, subject, key, scope, type, expression, order, licence, refusals
// ---------------------------------------------------------------------------

/// **A kind selects every object of it, and prose comes back whole.**
///
/// The acceptance case, in the general words that serve it: objects of a
/// kind, with their pages. Nothing here is a bot and nothing is a charter —
/// a charter IS an entity's prose, so the case falls out of `kind` and
/// `prose` rather than out of anything that knows what a charter is.
///
/// Paired with the negative it rests on: without `prose` the same query
/// answers `None`, so "the page came back" is a fact about this query and
/// not about every query.
#[test]
fn a_kind_selects_its_objects_and_prose_comes_back_whole() {
    let scanned = store();
    let query = browse(EntityKind::PERSON).bare().with_prose();
    let found = resolved(&scanned, &[], &query).expect("a kind is a selection");
    assert_eq!(
        handles(&found),
        vec![
            "person:barney-gumble",
            "person:ned-flanders",
            "person:ralph"
        ],
        "every person and nothing else, in handle order",
    );
    assert_eq!(
        found[1].prose.as_deref(),
        Some("Ned's page."),
        "the page comes back whole: {:?}",
        found[1],
    );
    assert!(
        found[1].facts.is_empty(),
        "facts were not asked for: {:?}",
        found[1],
    );

    let unasked = resolved(&scanned, &[], &query.clone().including(Include::default()))
        .expect("the same selection");
    assert_eq!(
        unasked[1].prose, None,
        "prose that was not asked for is absent rather than empty: {:?}",
        unasked[1],
    );
}

/// **A record-scoped filter narrows which records come back — it must
/// not narrow how many the answer claims are behind them.**
///
/// `facts_held` is documented and already tested as "the true total,
/// unaffected by elision" (see the shape-fold case above). A record
/// filter is exactly as much an elision as shape-folding is: it decides
/// which of the object's own records are served, never how many exist.
/// An answer that let `facts_held` shrink to match a record filter would
/// be a smaller number that reads as "this is everything", which is
/// indistinguishable from an object that only ever held the one record.
#[test]
fn a_record_scoped_filter_narrows_what_comes_back_and_not_the_held_count() {
    let matching = fact("person:milhouse", "f1", "said yes").with_fields(kv(&[("rsvp", "yes")]));
    let other = fact("person:milhouse", "f2", "said no, a different sitting")
        .with_fields(kv(&[("rsvp", "no")]));
    let scanned = vec![doc(
        entity("person:milhouse", "Milhouse"),
        "His page.",
        vec![matching, other],
    )];

    // The unscoped question: every record on the thing.
    let unscoped = about("person:milhouse");
    let found = resolved(&scanned, &[], &unscoped).expect("a named subject always comes back");
    assert_eq!(
        found[0].facts.len(),
        2,
        "the unscoped question returns the full set: {:?}",
        found[0].facts,
    );
    assert_eq!(found[0].facts_held, 2);

    // The scoped question: only the record that answers the filter.
    let scoped = unscoped
        .clone()
        .filtering(vec![FieldFilter::holding("rsvp", "yes").on_a_record()]);
    let found = resolved(&scanned, &[], &scoped).expect("a named subject always comes back");
    assert_eq!(
        found[0]
            .facts
            .iter()
            .map(|f| f.id.as_str())
            .collect::<Vec<_>>(),
        vec!["f1"],
        "the scoped question narrows what comes back: {:?}",
        found[0].facts,
    );
    assert_eq!(
        found[0].facts_held, 2,
        "the held count must still say the true total — the caller's own filter is not the \
             store's whole picture of the thing: {:?}",
        found[0],
    );
}

/// **A key and its value select the objects holding such a record**, and
/// the value half is what makes it a filter rather than a key check.
///
/// Both directions in one case: the same key with the other value selects
/// the other object. A build that matched on the key alone passes the
/// first assertion and fails the second.
#[test]
fn a_key_and_its_value_select_the_objects_that_hold_it() {
    let scanned = store();
    let by_value = |value: &str| {
        let query = selecting(Selection {
            fields: vec![FieldFilter::holding("rsvp", value)],
            ..Selection::default()
        });
        resolved(&scanned, &[], &query).expect("a key filter is a selection")
    };
    assert_eq!(handles(&by_value("yes")), vec!["person:ralph"]);
    assert_eq!(handles(&by_value("no")), vec!["person:barney-gumble"]);

    let any = resolved(
        &scanned,
        &[],
        &selecting(Selection {
            fields: vec![FieldFilter::key("rsvp")],
            ..Selection::default()
        }),
    )
    .expect("a key alone is a selection");
    assert_eq!(
        handles(&any),
        vec!["person:barney-gumble", "person:ralph"],
        "the key with no value asked for holds for either value",
    );
    // **A filter says which OBJECTS, and by default it says nothing about
    // which of an object's records come back.** Ralph holds two, one of
    // which carries no key at all, and both are hers.
    assert_eq!(
        any[1].facts.len(),
        2,
        "a selection filter does not narrow the object's page: {:?}",
        any[1],
    );

    // **Asked of a record, the same filter also narrows the page** — the
    // other question, and the pair is what says the two are apart. Without
    // the assertion above, this one passes on a build where every filter is
    // still the record's.
    let on_a_record = resolved(
        &scanned,
        &[],
        &selecting(Selection {
            fields: vec![FieldFilter::key("rsvp").on_a_record()],
            ..Selection::default()
        }),
    )
    .expect("a key filter asked of a record is a selection too");
    assert_eq!(
        handles(&on_a_record),
        vec!["person:barney-gumble", "person:ralph"],
        "the same objects: each holds a record carrying the key",
    );
    assert_eq!(
        on_a_record[1].facts.len(),
        1,
        "and it comes back with the record that answered, not its whole page: {:?}",
        on_a_record[1],
    );
}

/// 🚨 **The two scopes disagree about WHICH OBJECTS when the fold and a
/// record disagree about the value.**
///
/// The cases above ask both scopes of a store where every key was written
/// once, so both select the same object and the only difference on show is
/// which records ride along. **That leaves the load-bearing half untested:
/// a key written twice, where the thing no longer holds what a record of it
/// still says.**
///
/// Asked of the THING, the old value selects nothing — the newest write won
/// the fold. Asked of a RECORD, it selects, because a record did carry it.
/// **A caller that reads one as the other writes a filter that goes empty
/// the moment anybody rewrites the key.**
///
/// The positive is the third read: the thing IS selected by what it holds
/// now, so the negative above is a fact about the value rather than about a
/// store nothing can be found in.
#[test]
fn the_scopes_part_company_when_the_fold_and_a_record_disagree() {
    let wrote = |id: &str, content: &str, rsvp: &str| {
        fact("person:ralph", id, content).with_fields(kv(&[("rsvp", rsvp)]))
    };
    // Two writes of one key, and the thing holds the newer of them. The
    // fields are stated rather than folded from the rows, because that is
    // what the store does and a fixture that recomputed it could not put
    // the two out of step.
    let scanned = vec![doc_holding(
        entity("person:ralph", "Ralph"),
        "Ralph's page.",
        vec![
            wrote("f1", "coming to the party", "yes"),
            wrote("f2", "cannot make it after all", "no"),
        ],
        kv(&[("rsvp", "no")]),
    )];
    let by = |filter: FieldFilter| {
        resolved(
            &scanned,
            &[],
            &selecting(Selection {
                fields: vec![filter],
                ..Selection::default()
            }),
        )
        .expect("a key filter is a selection")
    };

    assert!(
        handles(&by(FieldFilter::holding("rsvp", "yes"))).is_empty(),
        "the thing does not hold the value it used to, so asked of the thing it is not \
             selected",
    );
    assert_eq!(
        handles(&by(FieldFilter::holding("rsvp", "yes").on_a_record())),
        vec!["person:ralph"],
        "asked of a record, the write that happened still answers",
    );
    assert_eq!(
        handles(&by(FieldFilter::holding("rsvp", "no"))),
        vec!["person:ralph"],
        "and the thing is selected by what it holds now, so the empty answer above is about \
             the value rather than about an unreachable store",
    );
}

/// **A filter and a kind combine into one set**, rather than being two
/// questions asked in turn.
#[test]
fn a_kind_and_a_key_narrow_one_set() {
    let scanned = store();
    let query = |kind: EntityKind| {
        selecting(Selection {
            kind: Some(kind),
            fields: vec![FieldFilter::key("rsvp")],
            ..Selection::default()
        })
    };
    assert_eq!(
        handles(&resolved(&scanned, &[], &query(EntityKind::PERSON)).expect("both filters")),
        vec!["person:barney-gumble", "person:ralph"],
    );
    assert!(
        resolved(&scanned, &[], &query(EntityKind::PLACE))
            .expect("both filters")
            .is_empty(),
        "the kind narrows the same set the key does, so a kind holding no such record is empty",
    );
}

/// **A type selects structurally**, over the keys a record carries and
/// never over what anybody declared it to be.
#[test]
fn a_type_selects_the_records_that_answer_it() {
    let scanned = store();
    let declared = types::DeclaredType::new(
        "reply",
        vec![types::Field::required("rsvp", types::ValueType::Text)],
    );
    let found = resolved(
        &scanned,
        &[],
        &selecting(Selection {
            answers_type: Some(declared),
            ..Selection::default()
        }),
    )
    .expect("a type is a selection");
    assert_eq!(
        handles(&found),
        vec!["person:barney-gumble", "person:ralph"],
    );

    let unheld = types::DeclaredType::new(
        "shipment",
        vec![types::Field::required("weight", types::ValueType::Number)],
    );
    assert!(
        resolved(
            &scanned,
            &[],
            &selecting(Selection {
                answers_type: Some(unheld),
                ..Selection::default()
            }),
        )
        .expect("a type is a selection")
        .is_empty(),
        "a type no record answers selects nothing — or 'it matched' says nothing",
    );
}

/// **A THING answers a type, across everything recorded about it.**
///
/// The question is not whether one record carries the type's keys. It is
/// whether the thing does, and a thing's fields are every write on it,
/// folded, the newest write of each key winning. Asking it of a record makes
/// a thing that was described over two sittings answer nothing, which is how
/// most things get written down.
#[test]
fn a_thing_answers_a_type_its_records_answer_only_together() {
    let declared = types::DeclaredType::new(
        "crate",
        vec![
            types::Field::required("weight", types::ValueType::Number),
            types::Field::required("arrives", types::ValueType::Date),
        ],
    );
    // One key each, and neither record answers the type on its own.
    let halves = |home: &str| {
        vec![
            fact(home, "f1", "somebody weighed it").with_fields(kv(&[("weight", "12")])),
            fact(home, "f2", "and somebody else was told when")
                .with_fields(kv(&[("arrives", "2026-08-10")])),
        ]
    };
    let scanned = vec![
        doc(
            entity("thing:folding-chairs", "The Folding Chairs"),
            "",
            halves("thing:folding-chairs"),
        ),
        // The negative: a thing carrying one of the keys and no more. It is
        // what stops "the fold reached it" from meaning "everything comes
        // back".
        doc(
            entity("thing:torque-wrench", "The Torque Wrench"),
            "",
            vec![
                fact("thing:torque-wrench", "f1", "a lighter thing")
                    .with_fields(kv(&[("weight", "3")])),
            ],
        ),
    ];

    let found = resolved(
        &scanned,
        &[],
        &selecting(Selection {
            answers_type: Some(declared),
            ..Selection::default()
        }),
    )
    .expect("a type is a selection");
    assert_eq!(
        handles(&found),
        vec!["thing:folding-chairs", "thing:torque-wrench"],
        "both answer; the fold is what lets the first one answer at all"
    );
    // …and the object says how it answers, which is the thing the caller
    // asked for. Reported at the object, because that is the unit the
    // question was asked of.
    let whole = found
        .iter()
        .find(|o| o.entity.id.as_str() == "thing:folding-chairs")
        .expect("the whole one is in the answer");
    let answered = whole.answers.as_ref().expect("it answered a type");
    assert!(
        answered.complete(),
        "two records between them hold every key: {answered:?}"
    );
    let partial = found
        .iter()
        .find(|o| o.entity.id.as_str() == "thing:torque-wrench")
        .expect("the partial one is in the answer");
    assert_eq!(
        partial
            .answers
            .as_ref()
            .expect("it answered a type")
            .lacking,
        vec!["arrives".to_string()],
        "a partial answer names what it lacks rather than being dropped"
    );
}

/// **The type question is asked of what the THING holds, never of the
/// records under it.**
///
/// A key written twice is not a conflict to report — it is the key being
/// written twice, and which write won is the store's answer, not a walk's
/// to work out. So the fixture hands over a thing whose standing value is
/// the newer one while both records are still there, and the walk must read
/// the standing value: a walk that folded the records for itself would find
/// the other one.
///
/// Read through the declared value type, because that is where a folded
/// VALUE surfaces: the value the thing holds is not a number and is
/// reported as mistyped, where the one it replaced would have passed
/// silently.
#[test]
fn the_type_question_reads_what_the_thing_holds() {
    let declared = types::DeclaredType::new(
        "crate",
        vec![types::Field::required("weight", types::ValueType::Number)],
    );
    let weighed = |id: &str, weight: &str| {
        fact("thing:bike-chain", id, "somebody weighed it").with_fields(kv(&[("weight", weight)]))
    };
    let scanned = vec![doc_holding(
        entity("thing:bike-chain", "The Chain"),
        "",
        // Out of order on purpose: the records say nothing about which
        // write won, and the walk must not read them as if they did.
        vec![
            weighed("f2", "heavier than the last one"),
            weighed("f1", "12"),
        ],
        kv(&[("weight", "heavier than the last one")]),
    )];

    let found = resolved(
        &scanned,
        &[],
        &selecting(Selection {
            answers_type: Some(declared),
            ..Selection::default()
        }),
    )
    .expect("a type is a selection");
    let answered = found
        .first()
        .expect("the thing answers the type either way")
        .answers
        .as_ref()
        .expect("it answered a type");
    assert_eq!(
        answered
            .mistyped
            .iter()
            .map(|m| m.value.as_str())
            .collect::<Vec<_>>(),
        vec!["heavier than the last one"],
        "the type was asked of the value the thing holds: {answered:?}"
    );
}

/// **A named subject comes back even when the filters keep none of its
/// facts** — naming a handle asks for that object, and a filter asks which
/// objects. Paired with the miss it must not be confused with.
#[test]
fn a_named_subject_is_not_filtered_away_and_an_unknown_one_is_a_miss() {
    let scanned = store();
    let found = resolved(
        &scanned,
        &[],
        &selecting(Selection {
            subject: Some(EntityId("person:ned-flanders".into())),
            fields: vec![FieldFilter::holding("rsvp", "yes").on_a_record()],
            ..Selection::default()
        }),
    )
    .expect("a named subject");
    assert_eq!(handles(&found), vec!["person:ned-flanders"]);
    assert!(
        found[0].facts.is_empty(),
        "and it comes back with the records that answered, which is none: {:?}",
        found[0],
    );

    let missed = resolved(
        &scanned,
        &[],
        &GraphQuery::subject(EntityId("person:ned-flander".into())),
    )
    .expect_err("a handle that names nothing is a miss");
    match missed {
        MemoryError::UnknownEntity { attempted, nearest } => {
            assert_eq!(attempted, "person:ned-flander");
            assert_eq!(
                nearest.first().map(|n| n.handle.as_str()),
                Some("person:ned-flanders"),
                "the near candidate comes back: {nearest:?}",
            );
        }
        other => panic!("a miss must name the handle and its candidates: {other:?}"),
    }
}

/// **The narrows-nothing refusal names every way forward, including the
/// two a caller reaches by an address alone** — `history_record` and
/// `built_on` each select without a subject, by filling one in from the
/// address's own home entity, so a refusal that omits them from its list
/// of options misleads a caller into thinking a subject, a kind, a type
/// or a key are the only ways to select something. A parent selects too:
/// its direct children are a question on their own.
#[test]
fn the_narrows_nothing_refusal_names_a_record_address_as_a_way_forward() {
    let refused = resolved(&store(), &[], &GraphQuery::default())
        .expect_err("an empty query cannot be served");
    let message = refused.to_string();
    assert!(message.contains("history_record"), "{message}");
    assert!(message.contains("built_on"), "{message}");
    assert!(message.contains("parent"), "{message}");
}

/// **A query that narrows nothing is refused**, and so is a walk of no
/// hops and one past the ceiling. Each is a malformed argument rather than
/// an unlucky one, so each reads as the caller's mistake instead of as an
/// honest empty answer.
#[test]
fn a_query_that_narrows_nothing_is_refused() {
    let refused = |query: GraphQuery| {
        resolved(&store(), &[], &query).expect_err("this query cannot be served");
    };
    refused(GraphQuery::default());
    refused(browse(EntityKind::PERSON).walking().deep(0));
    refused(browse(EntityKind::PERSON).walking().deep(MAX_DEPTH + 1));

    // The positive the three refusals rest on: the same walk one hop
    // shallower is served, so "refused" is about the argument and not
    // about walks.
    resolved(
        &store(),
        &[],
        &browse(EntityKind::PERSON).walking().deep(MAX_DEPTH),
    )
    .expect("a walk within the ceiling is served");
}

/// **The declared value type licenses the operator.** A key declared to
/// hold a date can be asked what is before a date; the same key with
/// nothing declared has equality and the ordering is refused.
///
/// Both halves matter: refusing is what stops a caller reading an equality
/// answer as an ordering one.
#[test]
fn a_declaration_licenses_an_ordering_and_nothing_else_does() {
    let scanned = kennel();
    let born_before = |declarations: &[types::DeclaredType]| {
        resolved(
            &scanned,
            declarations,
            &selecting(Selection {
                fields: vec![FieldFilter::comparing(
                    "born",
                    types::Compare::Before,
                    "2020-01-01",
                )],
                ..Selection::default()
            }),
        )
    };
    let found = born_before(&[pet()]).expect("the declaration licenses it");
    assert_eq!(
        handles(&found),
        vec!["pet:santas-little-helper"],
        "the older pet is before the date and the younger one is not: {found:?}",
    );

    born_before(&[]).expect_err("with nothing declared, an ordering is refused");

    // The number half of the same rule, and its own negative: `less` is
    // licensed by a declared number, and asking it of the date key is not.
    let lighter = resolved(
        &scanned,
        &[pet()],
        &selecting(Selection {
            fields: vec![FieldFilter::comparing("weight", types::Compare::Less, "10")],
            ..Selection::default()
        }),
    )
    .expect("a declared number licenses an ordering");
    assert_eq!(handles(&lighter), vec!["pet:snowball"]);

    resolved(
        &scanned,
        &[pet()],
        &selecting(Selection {
            fields: vec![FieldFilter::comparing("born", types::Compare::Less, "10")],
            ..Selection::default()
        }),
    )
    .expect_err("a date key does not license a number's ordering");
}

/// **An undeclared record keeps equality.** Matching stays structural: a
/// record is found by the keys it carries whether or not anybody declared a
/// type for it, and nothing about the ordering above narrows that.
#[test]
fn an_undeclared_record_keeps_equality() {
    let found = resolved(
        &kennel(),
        &[],
        &selecting(Selection {
            fields: vec![FieldFilter::holding("born", "2024-11-02")],
            ..Selection::default()
        }),
    )
    .expect("equality needs no declaration");
    assert_eq!(handles(&found), vec!["pet:snowball"]);
}

/// **An expression selects through the tree it is.** A negation keeps the
/// things that hold the key with another value, and the complement keeps the
/// ones that hold no such key too: the pair is what says `!=` is not `!`.
#[test]
fn an_expression_selects_what_the_tree_says_and_negation_needs_the_key() {
    use crate::memory::filter::Filter;
    let board = board();
    let ask = |tree| {
        let query = asking_the_board(tree, Scope::Thing);
        handles(&resolved(&board, &[], &query).expect("an expression is a selection"))
            .into_iter()
            .map(str::to_string)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        ask(Filter::not_equals("status", "done")),
        ["work:delta", "work:gamma"],
        "has another status: the done one and the one with none are both absent"
    );
    assert_eq!(
        ask(Filter::negated(Filter::equals("status", "done"))),
        ["work:delta", "work:gamma", "work:zeta"],
        "the complement keeps the one holding no status"
    );
    assert_eq!(
        ask(Filter::Any(vec![
            Filter::equals("status", "now"),
            Filter::equals("size", "2")
        ])),
        ["work:delta", "work:gamma"]
    );
}

/// **One expression asked of records is answered by one record, and the page
/// narrows to the records that answered.**
#[test]
fn an_expression_asked_of_a_record_narrows_the_page() {
    use crate::memory::filter::Filter;
    let said = |id: &str, status: &str| {
        fact("work:gamma", id, "where it stands").with_fields(kv(&[("status", status)]))
    };
    let scanned = vec![doc_holding(
        entity("work:gamma", "gamma"),
        "",
        vec![said("f1", "now"), said("f2", "done")],
        kv(&[("status", "done")]),
    )];
    let ask = |scope| {
        resolved(
            &scanned,
            &[],
            &asking_the_board(Filter::equals("status", "now"), scope),
        )
        .expect("an expression is a selection")
    };
    assert!(
        ask(Scope::Thing).is_empty(),
        "the thing now holds done, so the old value selects nothing"
    );
    let by_record = ask(Scope::Record);
    assert_eq!(handles(&by_record), ["work:gamma"]);
    assert_eq!(by_record[0].facts.len(), 1, "only the record that answered");
}

/// **An ordering is applied to the whole selection, by what a key was declared
/// to hold**: declared a number, ten is above two; undeclared, it is text, ten
/// sorts below two and the answer says it read the key as text.
#[test]
fn an_ordering_reads_the_key_the_way_it_was_declared() {
    use crate::memory::filter::{Direction as Way, Order};
    let board = board();
    let by_size = selecting(Selection {
        kind: Some(EntityKind::WORK),
        order: Some(Order::new("size", Way::Descending)),
        ..Selection::default()
    });
    let numeric = types::DeclaredType::new(
        "work",
        vec![types::Field::new("size", types::ValueType::Number)],
    );
    let as_number = resolve(&board, &[numeric], &by_size).expect("an order is a selection");
    assert_eq!(
        handles(&as_number.objects),
        ["work:gamma", "work:delta", "work:epsilon", "work:zeta"],
        "ten above two; the two holding no size come last, in the order they came"
    );
    assert!(
        as_number
            .picked
            .ordered
            .is_some_and(|o| !o.read_as_text_though_it_looks_otherwise)
    );
    let as_text = resolve(&board, &[], &by_size).expect("an order is a selection");
    assert_eq!(
        handles(&as_text.objects),
        ["work:delta", "work:gamma", "work:epsilon", "work:zeta"],
        "as text, two sorts above ten when the order runs down"
    );
    assert!(
        as_text
            .picked
            .ordered
            .is_some_and(|o| o.read_as_text_though_it_looks_otherwise),
        "and the answer owes the caller the line saying so"
    );
}

/// **A declaration named like a kind belongs to that kind; a type under any
/// other name is vocabulary and licenses any object that carries its key.** When
/// the two disagree about what one key holds on an object, the kind's
/// declaration wins. A call naming no kind is refused when no declaration
/// anywhere licenses the ordering, and is judged per object otherwise: see
/// [`a_call_naming_no_kind_asks_each_objects_own_kind`].
#[test]
fn a_kinds_declaration_belongs_to_it_and_any_other_type_is_vocabulary() {
    use crate::memory::filter::{Filter, Op};
    let soon = Filter::ordering("due", Op::Less, types::ValueType::Date, "2026-11-01");
    let declaring = |name: &str, holds: types::ValueType| {
        types::DeclaredType::new(name, vec![types::Field::new("due", holds)])
    };
    let about_work = asking_the_board(soon.clone(), Scope::Thing);
    // A type under a name that is no kind licenses a call about work.
    let vocabulary = resolved(
        &board(),
        &[declaring("tracked", types::ValueType::Date)],
        &about_work,
    )
    .expect("vocabulary licenses any object carrying its key");
    assert_eq!(handles(&vocabulary), ["work:gamma"]);
    // A declaration named for ANOTHER kind belongs to that kind.
    let refused = resolve(
        &board(),
        &[declaring("thing", types::ValueType::Date)],
        &about_work,
    )
    .expect_err("thing's declaration is not work's");
    assert!(
        matches!(&refused, MemoryError::InvalidQuery(words) if words.contains("due") && words.contains("date")),
        "{refused:?}"
    );
    // Work's own declaration licenses it.
    let own = resolved(
        &board(),
        &[declaring("work", types::ValueType::Date)],
        &about_work,
    )
    .expect("work's own declaration licenses it");
    assert_eq!(handles(&own), ["work:gamma"]);
    // **Where the kind and a vocabulary type disagree, the kind wins**, in both
    // directions: a type licensing a date does not rescue a kind that declared a
    // number, and a kind that declared a date is not undone by a number.
    let kind_says_number = resolve(
        &board(),
        &[
            declaring("work", types::ValueType::Number),
            declaring("tracked", types::ValueType::Date),
        ],
        &about_work,
    )
    .expect_err("work declared due a number, and that is work's word");
    assert!(
        matches!(&kind_says_number, MemoryError::InvalidQuery(_)),
        "{kind_says_number:?}"
    );
    let kind_says_date = resolved(
        &board(),
        &[
            declaring("work", types::ValueType::Date),
            declaring("tracked", types::ValueType::Number),
        ],
        &about_work,
    )
    .expect("work declared due a date, and a number elsewhere does not undo it");
    assert_eq!(handles(&kind_says_date), ["work:gamma"]);
    let no_kind = selecting(Selection {
        fields: vec![FieldFilter::expression(soon, Scope::Thing)],
        ..Selection::default()
    });
    assert!(
        matches!(
            resolve(&board(), &[], &no_kind),
            Err(MemoryError::InvalidQuery(_))
        ),
        "with no kind named, an ordering no declaration licenses is still refused"
    );
}

/// **A call naming no kind asks each object's own kind.** `work` declares `due` a
/// date, so an ordering by date reads it. `thing` declares a `due` of its own as a
/// number, which is another key; `place` declares none. Neither matches an
/// ordering by date, and the answer counts them by kind and names why, so a
/// shrunk list is never mistaken for a short one. An object that would not have
/// matched either way (work due next year) is not counted as left out.
#[test]
fn a_call_naming_no_kind_asks_each_objects_own_kind() {
    use crate::memory::filter::{Filter, Op};
    let declared = [
        types::DeclaredType::new(
            "work",
            vec![types::Field::new("due", types::ValueType::Date)],
        ),
        types::DeclaredType::new(
            "thing",
            vec![types::Field::new("due", types::ValueType::Number)],
        ),
    ];
    let soon = Filter::ordering("due", Op::Less, types::ValueType::Date, "2026-11-01");
    let query = selecting(Selection {
        fields: vec![FieldFilter::expression(soon, Scope::Thing)],
        ..Selection::default()
    });
    let answer = resolve(&due_on_three_kinds(), &declared, &query).expect("work licenses it");
    assert_eq!(
        handles(&answer.objects),
        ["work:gamma"],
        "the thing's number-valued due and the place's undeclared one do not match"
    );
    let left_out = |found: &Selected| -> Vec<(String, usize)> {
        let kinds = found.picked.unlicensed.iter();
        kinds
            .map(|(kind, (things, _))| (kind.as_token().to_string(), things.len()))
            .collect()
    };
    assert_eq!(
        left_out(&answer),
        [("place".into(), 1), ("thing".into(), 1)]
    );
    assert!(
        answer
            .picked
            .unlicensed
            .values()
            .all(|(_, because)| because.contains("due")),
        "each says which key its kind does not license: {:?}",
        answer.picked.unlicensed
    );
    // **A type under no kind's name is vocabulary**: the place's kind is silent
    // about `due`, so the vocabulary type licenses it. The thing's kind spoke
    // (a number), so the vocabulary type does not override it.
    let mut with_vocabulary = declared.to_vec();
    with_vocabulary.push(types::DeclaredType::new(
        "tracked",
        vec![types::Field::new("due", types::ValueType::Date)],
    ));
    let widened = resolve(&due_on_three_kinds(), &with_vocabulary, &query).expect("licensed");
    assert_eq!(handles(&widened.objects), ["place:gamma", "work:gamma"]);
    assert_eq!(
        left_out(&widened),
        [("thing".into(), 1)],
        "the kind's own declaration wins over the vocabulary type"
    );
    // The same call naming the kind that licenses it has nothing to leave out.
    let named = selecting(Selection {
        kind: Some(EntityKind::WORK),
        ..query.select.clone()
    });
    let work = resolve(&due_on_three_kinds(), &declared, &named).expect("work licenses it");
    assert_eq!(handles(&work.objects), ["work:gamma"]);
    assert!(work.picked.unlicensed.is_empty());
}

/// **A term on a key that nothing holds is refused**, naming the key and the
/// keys that are held, because an empty answer would read as *there is none*. A
/// key some type declares is a real question and answers empty. A key filter
/// that is not an expression keeps answering empty, as it always did.
#[test]
fn a_term_on_a_key_nothing_holds_says_so() {
    use crate::memory::filter::Filter;
    let refused = resolved(
        &board(),
        &[],
        &asking_the_board(Filter::equals("sttaus", "done"), Scope::Thing),
    )
    .expect_err("nothing holds sttaus");
    assert!(
        matches!(&refused, MemoryError::InvalidQuery(words)
            if words.contains("sttaus") && words.contains("status")),
        "{refused:?}"
    );
    // The same typo inside one branch of an OR is still a term on nothing.
    assert!(
        resolved(
            &board(),
            &[],
            &asking_the_board(
                Filter::Any(vec![
                    Filter::equals("status", "now"),
                    Filter::equals("sttaus", "done")
                ]),
                Scope::Thing
            ),
        )
        .is_err()
    );
    let declared = types::DeclaredType::new(
        "work",
        vec![types::Field::new("owner", types::ValueType::Text)],
    );
    let none = resolved(
        &board(),
        &[declared],
        &asking_the_board(Filter::equals("owner", "bot:gamma"), Scope::Thing),
    )
    .expect("a declared key is a real question");
    assert!(none.is_empty());
    let old_way = selecting(Selection {
        kind: Some(EntityKind::WORK),
        fields: vec![FieldFilter::holding("sttaus", "done")],
        ..Selection::default()
    });
    assert!(
        resolved(&board(), &[], &old_way)
            .expect("a key filter that is no expression is unchanged")
            .is_empty()
    );
}

/// **A selection that holds nothing answers with nothing**, whatever key it is
/// asked about: with no thing to read, no key can be misspelt against it. The
/// same order key on a selection that holds things is still refused.
#[test]
fn an_order_or_a_term_on_an_empty_selection_answers_empty_and_a_full_one_is_still_refused() {
    use crate::memory::filter::{Direction as Way, Filter, Order};
    let ordered_by = |kind: EntityKind| {
        selecting(Selection {
            kind: Some(kind),
            order: Some(Order::new("sttaus", Way::Ascending)),
            ..Selection::default()
        })
    };
    // The board holds work and no place.
    let empty = resolved(&board(), &[], &ordered_by(EntityKind::PLACE))
        .expect("nothing is selected, so no order key is misspelt");
    assert!(empty.is_empty());
    let refused = resolved(&board(), &[], &ordered_by(EntityKind::WORK))
        .expect_err("work exists and none of it holds sttaus");
    assert!(
        matches!(&refused, MemoryError::InvalidQuery(words)
            if words.contains("sttaus") && words.contains("status")),
        "{refused:?}"
    );
    // A term on a key nothing holds, asked of a kind with nothing in it.
    let term = selecting(Selection {
        kind: Some(EntityKind::PLACE),
        fields: vec![FieldFilter::expression(
            Filter::equals("sttaus", "done"),
            Scope::Thing,
        )],
        ..Selection::default()
    });
    assert!(
        resolved(&board(), &[], &term)
            .expect("an empty selection has no key to misspell")
            .is_empty()
    );
}

// ---------------------------------------------------------------------------
// E. A walk: edges, mentions, refs, field links, relations, depth, cycles, filters on what it reaches
// ---------------------------------------------------------------------------

/// **A walk says when the claim behind a link was taken back.**
///
/// A fact read can already tell a retracted claim from one that never
/// existed: the claim comes back carrying its status, marked rather than
/// hidden. A walk could not, so the retracted attendance and the live one
/// arrived by the same edge, indistinguishable.
///
/// **Marked, never filtered.** Dropping the link would make a claim
/// somebody took back and a claim nobody ever made identical on a walk,
/// which is the failure this exists to remove rather than a tidier version
/// of it.
///
/// **All three reads in one case.** The live link unmarked is what stops
/// the marker being on everything; the retracted one marked is the
/// capability; and the person nobody ever linked is absent from both, which
/// is what stops the pair passing on a store where the walk reaches
/// everybody.
#[test]
fn a_walk_marks_a_link_whose_claim_was_taken_back() {
    let mut scanned = store();
    let barney = scanned
        .iter_mut()
        .find(|d| d.doc_id == "person:barney-gumble")
        .expect("the store holds Barney");
    barney.facts[0].status = FactStatus::Archived;

    let guests = resolved(
        &scanned,
        &[],
        &about("event:birthday-party")
            .walk(Along::Edge(EdgeShape::Attendance))
            .going(Direction::In),
    )
    .expect("a subject with a walk");
    let reached = &guests[0].connected;

    assert_eq!(
        handles(reached),
        vec!["person:barney-gumble", "person:ralph"],
        "both are still reached, because a retracted claim is marked and not hidden: \
             {reached:?}",
    );
    let via = |at: usize| {
        reached[at]
            .via
            .as_ref()
            .expect("a reached object says how the walk got to it")
    };
    assert!(
        via(0).retracted,
        "Barney's attendance was taken back, so the link says so: {reached:?}",
    );
    assert!(
        !via(1).retracted,
        "Ralph's still stands, so nothing marks hers — without this the marker could be on \
             every link: {reached:?}",
    );
    assert_eq!(
        via(0).link,
        via(1).link,
        "and both arrived by the same edge, so the marker is the only difference: {reached:?}",
    );
    assert!(
        !handles(reached).contains(&"person:ned-flanders"),
        "somebody no claim ever linked is not reached at all, so the pair above is about the \
             claims rather than about a walk that returns everybody: {reached:?}",
    );

    // **The other end of the same edge**, because a walk outbound reads the
    // object's own records while inbound reads a map of who points here.
    // They are different code, so a marker on one says nothing about the
    // other — and the caller asking *what was this person at* is walking
    // outbound.
    let out_from = |who: &str| {
        resolved(
            &scanned,
            &[],
            &about(who)
                .walk(Along::Edge(EdgeShape::Attendance))
                .going(Direction::Out),
        )
        .expect("a subject with a walk")[0]
            .connected
            .clone()
    };
    let withdrawn = out_from("person:barney-gumble");
    let stands = out_from("person:ralph");
    assert_eq!(
        handles(&withdrawn),
        vec!["event:birthday-party"],
        "the party is still reached from the guest whose claim went: {withdrawn:?}",
    );
    assert!(
        withdrawn[0].via.as_ref().is_some_and(|v| v.retracted),
        "and walking out says the claim behind it was taken back: {withdrawn:?}",
    );
    assert!(
        stands[0].via.as_ref().is_some_and(|v| !v.retracted),
        "while the guest whose claim stands reaches it unmarked: {stands:?}",
    );
}

/// **Two claims can draw one link, and a claim that stands keeps it.**
///
/// The marker says *nothing stands behind this*, so it must not fire
/// because one of several records happened to be taken back. Barney is
/// recorded twice, once withdrawn and once not, and arrives ONCE by an
/// unmarked link — the same answer as if the withdrawn record had never
/// been written, which is correct: it is not what the link rests on.
#[test]
fn a_claim_that_stands_keeps_a_link_another_claim_gave_up() {
    let mut scanned = store();
    let barney = scanned
        .iter_mut()
        .find(|d| d.doc_id == "person:barney-gumble")
        .expect("the store holds Barney");
    barney.facts[0].status = FactStatus::Archived;
    barney.facts.push(
        fact("person:barney-gumble", "f2", "came after all").with_edge(Some(Edge {
            shape: EdgeShape::Attendance,
            object: EntityId("event:birthday-party".into()),
        })),
    );

    let reached = resolved(
        &scanned,
        &[],
        &about("event:birthday-party")
            .walk(Along::Edge(EdgeShape::Attendance))
            .going(Direction::In),
    )
    .expect("a subject with a walk")[0]
        .connected
        .clone();

    assert_eq!(
        handles(&reached),
        vec!["person:barney-gumble", "person:ralph"],
        "one link each, not one per claim: {reached:?}",
    );
    assert!(
        !reached[0]
            .via
            .as_ref()
            .expect("a reached object says how the walk got to it")
            .retracted,
        "a claim that stands draws the link, so the withdrawn one does not mark it: \
             {reached:?}",
    );
}

/// From the party inbound reaches its guests; from a guest outbound reaches
/// the party. One edge, two questions, and a walk that could only go one
/// way would answer one of them.
#[test]
fn a_walk_leaves_by_either_end_of_an_edge() {
    let scanned = store();
    let from_party = |direction: Direction| {
        resolved(
            &scanned,
            &[],
            &about("event:birthday-party")
                .bare()
                .walk(Along::Edge(EdgeShape::Attendance))
                .going(direction),
        )
        .expect("a subject with a walk")
    };

    let inbound = from_party(Direction::In);
    assert_eq!(
        handles(&inbound[0].connected),
        vec!["person:barney-gumble", "person:ralph"],
        "the guests hang off the party: {:?}",
        inbound[0],
    );
    assert_eq!(
        inbound[0].connected[0].via,
        Some(Via {
            link: Link::Edge(EdgeShape::Attendance),
            direction: Direction::In,
            retracted: false,
        }),
        "a reached object says how the walk got to it",
    );
    assert_eq!(inbound[0].via, None, "a root was reached by nothing");

    assert!(
        from_party(Direction::Out)[0].connected.is_empty(),
        "the party's own record draws no edge, so outbound reaches nobody",
    );

    let from_guest =
        resolved(&scanned, &[], &about("person:ralph").walking()).expect("a subject with a walk");
    assert_eq!(
        handles(&from_guest[0].connected),
        vec!["event:birthday-party"],
        "and outbound from the guest reaches the party",
    );
}

/// **The question a flat list cannot answer, in one call**: what do my
/// guests eat. One hop from the party reaches the guests, and each of them
/// arrives carrying their own page.
///
/// The load-bearing half is that a reached object brings ITS facts, not
/// the root's — a walk that returned bare handles would leave the caller
/// asking again per guest, which is two calls for one question.
#[test]
fn a_reached_object_brings_its_own_facts() {
    let found = resolved(
        &store(),
        &[],
        &about("event:birthday-party")
            .walk(Along::Edge(EdgeShape::Attendance))
            .going(Direction::In),
    )
    .expect("a walk of one hop");

    let guests = &found[0].connected;
    assert_eq!(
        handles(guests),
        vec!["person:barney-gumble", "person:ralph"],
    );
    let ralph = guests
        .iter()
        .find(|o| o.entity.id.as_str() == "person:ralph")
        .expect("the guest who is coming");
    assert!(
        ralph.facts.iter().any(|f| f.content == "vegetarian"),
        "the guest arrives with her own page: {ralph:?}",
    );
    assert!(
        found[0]
            .facts
            .iter()
            .any(|f| f.content == "starts at eight"),
        "and the root still carries its own: {:?}",
        found[0],
    );
}

/// **A second hop is a second hop.** From a guest, to the party the guest is
/// attending, to the place it is held — three objects nested two deep, in
/// one call.
///
/// Paired with the same walk one hop shallower, which reaches the party
/// and stops. Without that negative the case passes on a build that walks
/// forever and on one that ignores `depth` entirely.
#[test]
fn a_two_hop_walk_returns_the_shape_and_not_a_list() {
    let scanned = store();
    let from_ralph = |depth: usize| {
        resolved(
            &scanned,
            &[],
            &about("person:ralph")
                .bare()
                .walk(Along::AnyEdge)
                .going(Direction::Out)
                .deep(depth),
        )
        .expect("a walk out of a subject")
    };

    let two = from_ralph(2);
    assert_eq!(handles(&two[0].connected), vec!["event:birthday-party"]);
    assert_eq!(
        handles(&two[0].connected[0].connected),
        vec!["place:moes"],
        "the second hop reaches where the party is held: {two:?}",
    );
    assert_eq!(
        two[0].connected[0].connected[0].via,
        Some(Via {
            link: Link::Edge(EdgeShape::Location),
            direction: Direction::Out,
            retracted: false,
        }),
        "and it says which edge it came along",
    );

    assert!(
        from_ralph(1)[0].connected[0].connected.is_empty(),
        "one hop stops at the party: {:?}",
        from_ralph(1),
    );
}

/// **A walk that stopped says so, and one that ran out of graph does
/// not.** An empty `connected` otherwise means two different things —
/// the hops ran out, or there is nothing there — and a reader who has to
/// infer which will eventually infer wrong.
///
/// Three states in one case, because the flag is only worth anything if it
/// is off when it should be: cut short at the ceiling, cut short by a
/// neighbour already in the answer, and genuinely at the end of the graph.
#[test]
fn an_object_says_when_it_has_edges_nobody_followed() {
    let scanned = store();
    let from_ralph = |depth: usize| {
        resolved(
            &scanned,
            &[],
            &about("person:ralph")
                .bare()
                .walk(Along::AnyEdge)
                .going(Direction::Out)
                .deep(depth),
        )
        .expect("a walk out of a subject")
    };

    let one = from_ralph(1);
    let party = &one[0].connected[0];
    assert!(
        party.connected.is_empty() && party.unwalked,
        "the party was reached on the last hop and its own edges were not followed: {party:?}",
    );
    assert!(
        !one[0].unwalked,
        "and the root's one edge WAS followed, so nothing was left out there: {:?}",
        one[0],
    );

    let two = from_ralph(2);
    let party = &two[0].connected[0];
    assert!(
        party.unwalked,
        "at two hops the party still points back at Ralph, who is already in the answer: \
             {party:?}",
    );
    assert!(
        !party.connected[0].unwalked,
        "and the tavern draws no edge at all, so nothing was left out there: {party:?}",
    );
}

/// **A cycle stops.** Ralph attends the party and the party points back
/// at Ralph, so an outbound walk at the ceiling would loop forever if
/// nothing held what it had already reached.
///
/// It asserts where the walk actually ends rather than only that it
/// returned: a build that stopped after one hop for the wrong reason would
/// satisfy "it terminated".
#[test]
fn a_walk_over_a_cycle_terminates() {
    let found = resolved(
        &store(),
        &[],
        &about("person:ralph")
            .bare()
            .walk(Along::AnyEdge)
            .going(Direction::Out)
            .deep(MAX_DEPTH),
    )
    .expect("a walk at the ceiling");

    let party = &found[0].connected;
    assert_eq!(handles(party), vec!["event:birthday-party"]);
    assert_eq!(
        handles(&party[0].connected),
        vec!["place:moes"],
        "the party points back at Ralph and at the tavern; only the tavern is new: {found:?}",
    );
    assert!(
        party[0].connected[0].connected.is_empty(),
        "and the tavern draws no edge, so the walk ends there: {found:?}",
    );
}

/// **An unscoped walk reaches a mention and a ref beside an edge, each
/// labelled with how it got there** — the shape `Along::AnyEdge` exists
/// for, once a mention or a ref can answer it too.
#[test]
fn an_unscoped_walk_in_reaches_the_edge_the_mention_and_the_ref() {
    let scanned = three_routes_to_one_target();
    let found = resolved(
        &scanned,
        &[],
        &about("topic:all-rules")
            .walk(Along::AnyEdge)
            .going(Direction::In),
    )
    .expect("a subject with a walk");
    let reached = &found[0].connected;

    assert_eq!(
        handles(reached),
        vec!["person:gayle", "person:homer", "person:hugo"],
        "all three routes are reached, and nothing else is: {reached:?}",
    );
    let via_of = |handle: &str| {
        reached
            .iter()
            .find(|o| o.entity.id.as_str() == handle)
            .expect("the handle is among the reached")
            .via
            .as_ref()
            .expect("a reached object says how the walk got to it")
    };
    assert_eq!(
        via_of("person:homer").link,
        Link::Edge(EdgeShape::Connection),
        "the edge writer is labelled as an edge: {reached:?}",
    );
    assert_eq!(
        via_of("person:gayle").link,
        Link::Mention,
        "the mention writer is labelled as a mention, never as an edge: {reached:?}",
    );
    assert_eq!(
        via_of("person:hugo").link,
        Link::Ref,
        "the ref writer is labelled as a ref: {reached:?}",
    );
}

/// **A shaped walk answers exactly as it always has** — a mention and a
/// ref have no shape, so they never answer one, and a walk that names an
/// edge shape must not start returning them as an accidental side effect
/// of the map that now exists beside `inbound`.
#[test]
fn a_walk_scoped_to_one_edge_shape_never_returns_a_mention_or_a_ref() {
    let scanned = three_routes_to_one_target();
    let found = resolved(
        &scanned,
        &[],
        &about("topic:all-rules")
            .walk(Along::Edge(EdgeShape::Connection))
            .going(Direction::In),
    )
    .expect("a subject with a walk");
    let reached = &found[0].connected;

    assert_eq!(
        handles(reached),
        vec!["person:homer"],
        "only the edge claim answers a walk scoped to its own shape: {reached:?}",
    );
}

/// **The outbound mirror**: from the subject whose claim mentions the
/// target, an unscoped walk out reaches it, labelled as a mention.
#[test]
fn an_unscoped_walk_out_reaches_the_target_of_its_own_mention() {
    let scanned = three_routes_to_one_target();
    let found = resolved(
        &scanned,
        &[],
        &about("person:gayle")
            .walk(Along::AnyEdge)
            .going(Direction::Out),
    )
    .expect("a subject with a walk");
    let reached = &found[0].connected;

    assert_eq!(
        handles(reached),
        vec!["topic:all-rules"],
        "the mentioned target is reached going out: {reached:?}",
    );
    assert_eq!(
        reached[0]
            .via
            .as_ref()
            .expect("a reached object says how the walk got to it")
            .link,
        Link::Mention,
        "labelled as a mention: {reached:?}",
    );
}

/// **A field holding a handle is a link whatever its key, and so is a list of
/// handles** (decision log 374: a link is any field that names another thing).
/// An unscoped walk in reaches the record whose value IS the handle and the one
/// whose value is a list of handles, under keys no type declared, labelled as
/// field links, and so does the list that mixes a handle with a loose item (rule
/// 646). The values beside them that only look like links are not reached — the
/// positives keep the negatives from passing over an empty answer.
#[test]
fn an_unscoped_walk_in_reaches_a_handle_held_under_an_undeclared_key() {
    let scanned = field_holders();
    let found = resolved(
        &scanned,
        &[],
        &about("topic:all-rules")
            .walk(Along::AnyEdge)
            .going(Direction::In),
    )
    .expect("a subject with a walk");
    let reached = &found[0].connected;

    assert_eq!(
        handles(reached).join(" "),
        "person:barney-gumble person:homer person:ned-flanders",
        "a handle, a list of handles and a list with a loose item are links: {reached:?}",
    );
    for one in reached {
        assert_eq!(
            one.via
                .as_ref()
                .expect("a reached object says how the walk got to it")
                .link,
            Link::Field,
            "labelled as a field link, never as an edge: {reached:?}",
        );
    }

    // The second handle of the list is reached too, not only the first.
    let widgets = resolved(
        &scanned,
        &[],
        &about("topic:widgets")
            .walk(Along::AnyEdge)
            .going(Direction::In),
    )
    .expect("a subject with a walk");
    assert_eq!(
        handles(&widgets[0].connected),
        vec!["person:ned-flanders"],
        "{:?}",
        widgets[0].connected,
    );
}

/// **The outbound mirror**: from the record holding the handle, an unscoped
/// walk out reaches the thing it names, and a handle nothing answers to is
/// dropped by the existence retain like every other branch.
#[test]
fn an_unscoped_walk_out_reaches_a_handle_held_under_an_undeclared_key() {
    let scanned = field_holders();
    let out_of = |who: &str| {
        resolved(
            &scanned,
            &[],
            &about(who).walk(Along::AnyEdge).going(Direction::Out),
        )
        .expect("a subject with a walk")[0]
            .connected
            .clone()
    };
    let homer = out_of("person:homer");
    assert_eq!(handles(&homer), vec!["topic:all-rules"], "{homer:?}");
    assert_eq!(
        homer[0].via.as_ref().expect("a via").link,
        Link::Field,
        "{homer:?}",
    );
    let gayle = out_of("person:gayle");
    assert!(
        gayle.is_empty(),
        "a handle that resolves to nothing is not a link: {gayle:?}"
    );
    let ned = out_of("person:ned-flanders");
    assert_eq!(
        handles(&ned),
        vec!["topic:all-rules", "topic:widgets"],
        "every handle in a list of handles is reached: {ned:?}"
    );
    let barney = out_of("person:barney-gumble");
    assert_eq!(handles(&barney), ["topic:all-rules"], "{barney:?}");
}

/// **A walk scoped to an edge shape or a relation never returns a field
/// link** — naming a shape asks for that shape, as it does for a mention.
#[test]
fn a_walk_scoped_to_one_edge_shape_never_returns_a_field_link() {
    let scanned = field_holders();
    let found = resolved(
        &scanned,
        &[],
        &about("topic:all-rules")
            .walk(Along::Edge(EdgeShape::Connection))
            .going(Direction::In),
    )
    .expect("a subject with a walk");
    assert!(
        found[0].connected.is_empty(),
        "a shaped walk reaches only its shape: {:?}",
        found[0].connected,
    );
}

/// **A key declared to hold a LIST of references walks to every one of
/// them, both ways, whether the walk names the key or follows every edge.**
///
/// A list cell holds its items separated by commas, and the declaration is
/// what says the cell is a list — the same declaration the write guard
/// screens each item through. Read as one handle, a two-item cell is a
/// handle nobody has: the outbound walk reaches nothing and the inbound
/// walk matches nothing, with no error and no flag on either.
///
/// **A one-item list is indistinguishable from an ordinary reference**, so
/// nothing shows until a second handle is recorded — which is the case a
/// list exists for (rule 217).
///
/// Both directions and both ends of the list, because they read the cell in
/// different ways and either can be right while the other is wrong, and the
/// first item can be reached while the rest are not. The walk that names the
/// key is the positive the unscoped walk is held to agree with.
#[test]
fn a_list_of_references_walks_to_every_handle_in_it() {
    let declarations = vec![types::DeclaredType::new(
        "outing",
        vec![types::Field::listing(
            "came_along",
            types::ValueType::Reference,
        )],
    )];
    let scanned = vec![
        doc(entity("person:bart", "Bart"), "Bart's page.", Vec::new()),
        doc(
            entity("person:milhouse", "Milhouse"),
            "The other one.",
            Vec::new(),
        ),
        doc(
            entity("event:krusty-fest", "Krusty Fest"),
            "The outing's page.",
            vec![
                fact("event:krusty-fest", "f1", "who came along")
                    .with_fields(kv(&[("came_along", "person:bart, person:milhouse")])),
            ],
        ),
    ];
    let reached = |from: &str, along: Along, direction: Direction| {
        let found = resolved(
            &scanned,
            &declarations,
            &about(from).bare().walk(along).going(direction),
        )
        .expect("a declared relation is followable");
        handles(&found[0].connected)
            .into_iter()
            .map(str::to_string)
            .collect::<Vec<String>>()
    };

    for (what, along) in [
        (
            "the walk that names the key",
            Along::Relation("came_along".into()),
        ),
        ("the unscoped walk", Along::AnyEdge),
    ] {
        for (from, direction, expected) in [
            (
                "event:krusty-fest",
                Direction::Out,
                vec!["person:bart", "person:milhouse"],
            ),
            ("person:bart", Direction::In, vec!["event:krusty-fest"]),
            ("person:milhouse", Direction::In, vec!["event:krusty-fest"]),
        ] {
            assert_eq!(
                reached(from, along.clone(), direction),
                expected.into_iter().map(str::to_string).collect::<Vec<_>>(),
                "{what} {direction:?} from {from} misses a handle in the list: a list cell read \
                 as one handle reaches nobody, and an equality on the whole cell finds nothing",
            );
        }
    }
}

/// **A declared reference key IS a walkable link, both ways.**
///
/// One name and two directions: out of the pet, `owner` reaches the person;
/// in to the person, `owner` reaches the records naming them. Nobody
/// declares an inverse, because there is nothing to declare — the same key
/// walked the other way is the other question.
#[test]
fn a_declared_reference_key_is_a_walkable_link_both_ways() {
    let scanned = kennel();
    let declarations = vec![pet()];
    let walk = |from: &str, relation: &str, direction: Direction| {
        resolved(
            &scanned,
            &declarations,
            &about(from)
                .bare()
                .walk(Along::Relation(relation.into()))
                .going(direction),
        )
        .expect("a declared relation is followable")
    };

    let forward = walk("pet:santas-little-helper", "owner", Direction::Out);
    assert_eq!(
        handles(&forward[0].connected),
        vec!["person:bart"],
        "the key reaches what it points at: {forward:?}",
    );
    assert_eq!(
        forward[0].connected[0].via,
        Some(Via {
            link: Link::Relation("owner".into()),
            direction: Direction::Out,
            retracted: false,
        }),
        "and the reached object says it came along the relation, outbound",
    );

    let reverse = walk("person:bart", "owner", Direction::In);
    assert_eq!(
        handles(&reverse[0].connected),
        vec!["pet:santas-little-helper", "pet:snowball", "thing:red-bike"],
        "and the same key walked inbound reaches every record pointing here: {reverse:?}",
    );
    assert_eq!(
        reverse[0].connected[0].via.as_ref().map(|v| v.direction),
        Some(Direction::In),
        "which the walk went inbound to reach",
    );
}

/// **A relation name is walkable because a declaration says so.** The same
/// store, the same records, the same key — and with nothing declared, the
/// name reaches nothing and says so rather than answering empty.
///
/// This is the case that keeps a key's name from being walked unless a
/// declaration backs it. The value is still a link to an unscoped walk.
#[test]
fn nothing_is_a_relation_until_a_declaration_says_it_is() {
    let query = about("pet:santas-little-helper")
        .bare()
        .walk(Along::Relation("owner".into()));
    resolved(&kennel(), &[], &query)
        .expect_err("with nothing declared, the key's name is no relation to walk by");

    // The same name, declared as ordinary text rather than a reference: the
    // value is identical and it is still not a link.
    let as_text = types::DeclaredType::new(
        "pet",
        vec![types::Field::required("owner", types::ValueType::Text)],
    );
    resolved(&kennel(), std::slice::from_ref(&as_text), &query)
        .expect_err("a key declared to hold text is not a relation");

    // …and the positive in the same case, so the two refusals are about the
    // declaration and not about relations.
    resolved(&kennel(), &[pet()], &query).expect("declared as a reference, it is one");
}

/// **One key name, two types, and the text one does not bury the
/// reference.** Two types may name one key and mean their own thing by it,
/// so a type calling `owner` text says nothing about the type calling it a
/// reference — the relation stays walkable either way.
///
/// **Both declaration orders, because the store hands them over sorted by
/// type name.** A lookup that stopped at the first declaration owning the
/// name would make walkability depend on alphabetical spelling, and a test
/// fixing one order would pass on it half the time.
#[test]
fn a_text_key_of_another_type_does_not_hide_a_declared_relation() {
    let shelf = types::DeclaredType::new(
        "book",
        vec![types::Field::required("owner", types::ValueType::Text)],
    );
    let walk = |declarations: &[types::DeclaredType]| {
        resolved(
            &kennel(),
            declarations,
            &about("pet:santas-little-helper")
                .bare()
                .walk(Along::Relation("owner".into()))
                .going(Direction::Out),
        )
        .expect("some type declares 'owner' a reference, so it is one")
    };

    for declarations in [vec![shelf.clone(), pet()], vec![pet(), shelf.clone()]] {
        let found = walk(&declarations);
        assert_eq!(
            handles(&found[0].connected),
            vec!["person:bart"],
            "the reference declaration is the one that counts, whichever came first: \
                 {found:?}",
        );
    }
}

/// **Two reference keys of one type stay apart, because they are two
/// KEYS.** A trip's `from` and its `to` both point at places, and each name
/// reaches its own end — inbound as well as outbound.
#[test]
fn two_reference_keys_of_one_type_do_not_collide() {
    let trip = types::DeclaredType::new(
        "trip",
        vec![
            types::Field::required("from", types::ValueType::Reference),
            types::Field::required("to", types::ValueType::Reference),
        ],
    );
    let travelling = fact("person:bart", "f1", "went over for the day").with_fields(kv(&[
        ("from", "place:springfield"),
        ("to", "place:shelbyville"),
    ]));
    let scanned = vec![
        doc(entity("person:bart", "Bart"), "", vec![travelling]),
        doc(entity("place:springfield", "Springfield"), "", Vec::new()),
        doc(entity("place:shelbyville", "Shelbyville"), "", Vec::new()),
    ];

    let reached = |from: &str, relation: &str, direction: Direction| {
        let found = resolved(
            &scanned,
            std::slice::from_ref(&trip),
            &about(from)
                .bare()
                .walk(Along::Relation(relation.into()))
                .going(direction),
        )
        .expect("both keys are declared references");
        handles(&found[0].connected)
            .into_iter()
            .map(str::to_string)
            .collect::<Vec<_>>()
    };

    assert_eq!(
        reached("person:bart", "from", Direction::Out),
        vec!["place:springfield"],
    );
    assert_eq!(
        reached("person:bart", "to", Direction::Out),
        vec!["place:shelbyville"],
    );
    assert_eq!(
        reached("place:springfield", "from", Direction::In),
        vec!["person:bart"],
        "walked inbound, one key reaches the traveller",
    );
    assert!(
        reached("place:springfield", "to", Direction::In).is_empty(),
        "and the OTHER key does not — the two keys are what keeps the ends apart",
    );
}

/// **A relation is scoped by its KEY, and the direction chooses the way.**
///
/// The inbound walk reaches every record pointing here through that key,
/// whatever else each record is. The bike's repair record carries `owner`
/// and is reached — which is what the walk was asked for, and is why the
/// name claims nothing about pets.
///
/// **A reverse walk that also required the record to answer the declared
/// type, under a name like `pet.owner`, could not fail this case.** That
/// check excludes nothing: the walked key is one of the type's keys, and
/// holding one key is what answering a type means. So there is no such
/// check, and no name advertising one.
#[test]
fn a_relation_is_scoped_by_its_key_and_the_direction_chooses_the_way() {
    let scanned = kennel();
    let declarations = vec![pet()];
    let walk = |from: &str, relation: &str, direction: Direction| {
        resolved(
            &scanned,
            &declarations,
            &about(from)
                .bare()
                .walk(Along::Relation(relation.into()))
                .going(direction),
        )
    };

    let pointing_here =
        walk("person:bart", "owner", Direction::In).expect("a declared key is followable inbound");
    assert_eq!(
        handles(&pointing_here[0].connected),
        vec!["pet:santas-little-helper", "pet:snowball", "thing:red-bike"],
        "everything pointing here through `owner`, and the bike is no pet: {pointing_here:?}",
    );
    assert_eq!(
        pointing_here[0].connected[2].via,
        Some(Via {
            link: Link::Relation("owner".into()),
            direction: Direction::In,
            retracted: false,
        }),
        "and it says it arrived along the key, inbound",
    );

    // The same key the other way, off the record that is not a pet: one
    // name, and the direction is what picks the question.
    let points_at = walk("thing:red-bike", "owner", Direction::Out)
        .expect("a declared key is followable outbound");
    assert_eq!(handles(&points_at[0].connected), vec!["person:bart"]);

    // …and the object with no record at all is reached by neither, so the
    // hits above are about the key rather than about every object.
    assert!(
        walk("thing:floor-pump", "owner", Direction::Out).expect("served")[0]
            .connected
            .is_empty(),
    );

    // A qualified name is no relation, and the refusal offers the key
    // instead.
    let refused = walk("person:bart", "pet.owner", Direction::In)
        .expect_err("`type.key` is no relation name");
    match refused {
        MemoryError::InvalidQuery(why) => assert!(
            why.contains("owner"),
            "the refusal names the relation that does exist: {why}",
        ),
        other => panic!("a name no declaration backs is a malformed query: {other:?}"),
    }
}

/// **A key may be spelled like an edge shape, and the two do not cross.**
///
/// Bare key names make this reachable: nothing stops a type declaring a key
/// called `location`, and there is an edge shape of that name. They are
/// different vocabularies and `follow` says which one it means by which
/// argument it carries, so the same word reaches two different places.
///
/// Both halves in one case, because either alone passes on a build that
/// collapses the two into one lookup.
#[test]
fn a_key_named_like_an_edge_shape_is_still_a_key() {
    let declared = types::DeclaredType::new(
        "posting",
        vec![types::Field::required(
            "location",
            types::ValueType::Reference,
        )],
    );
    let by_key = fact("person:bart", "f1", "posted from over there")
        .with_fields(kv(&[("location", "place:shelbyville")]));
    let by_edge = edged(
        "person:bart",
        "f2",
        "actually lives here",
        EdgeShape::Location,
        "place:springfield",
    );
    let scanned = vec![
        doc(entity("person:bart", "Bart"), "", vec![by_key, by_edge]),
        doc(entity("place:springfield", "Springfield"), "", Vec::new()),
        doc(entity("place:shelbyville", "Shelbyville"), "", Vec::new()),
    ];

    let along = |along: Along| {
        let found = resolved(
            &scanned,
            std::slice::from_ref(&declared),
            &about("person:bart").bare().walk(along),
        )
        .expect("both vocabularies are followable");
        handles(&found[0].connected)
            .into_iter()
            .map(str::to_string)
            .collect::<Vec<_>>()
    };

    assert_eq!(
        along(Along::Relation("location".into())),
        vec!["place:shelbyville"],
        "the KEY reaches what the record's value names",
    );
    assert_eq!(
        along(Along::Edge(EdgeShape::Location)),
        vec!["place:springfield"],
        "and the SHAPE reaches what the edge points at — same word, two vocabularies",
    );
}

/// **A walk narrows to the things that FIT a type, which is not the same
/// as the things that answer it.**
///
/// The bike's repair record carries `owner`, and `owner` is one of `pet`'s
/// keys — so the bike ANSWERS `pet`, partially, and a narrowing that
/// admitted partial answers would keep it. Worse, it could never exclude
/// anything: the walk travels `owner`, so everything it reaches answers the
/// type by construction. Fitting — every key the type names — is what makes
/// the narrowing mean something.
#[test]
fn a_walk_keeps_what_fits_a_type_and_not_what_merely_answers_it() {
    let reached = |fits: Option<types::DeclaredType>| {
        let found = resolved(
            &kennel(),
            &[pet()],
            &about("person:bart")
                .bare()
                .walk(Along::Relation("owner".into()))
                .going(Direction::In)
                .fitting(fits),
        )
        .expect("a declared relation is followable");
        let mut handles: Vec<String> = found[0]
            .connected
            .iter()
            .map(|o| o.entity.id.to_string())
            .collect();
        handles.sort();
        (handles, found[0].unwalked)
    };

    // Unnarrowed, the walk reaches the bike, and that is the right answer
    // to what it was asked.
    let (everything, _) = reached(None);
    assert_eq!(
        everything,
        vec![
            "pet:santas-little-helper".to_string(),
            "pet:snowball".to_string(),
            "thing:red-bike".to_string(),
        ],
    );

    // Narrowed to what fits, the bike drops out — and the pets, which hold
    // every key, stay. The pair is the point: a negative on its own would
    // pass on a walk that reached nothing at all.
    let (fitting, unwalked) = reached(Some(pet()));
    assert_eq!(
        fitting,
        vec![
            "pet:santas-little-helper".to_string(),
            "pet:snowball".to_string(),
        ],
    );
    // …and the bike is not silently gone: the walk reached it and did not
    // keep it, which is an edge nobody followed.
    assert!(
        unwalked,
        "a thing the narrowing dropped is an unfollowed edge, not an absence"
    );
}

/// **A walk can filter what it reaches**, which is what the record filters
/// could not do: they describe the roots.
///
/// The acceptance case, end to end: from the owner, walk the has-many, and
/// keep only the pets born before a date. Paired with the same walk
/// unfiltered, so the filter is doing the work rather than the graph being
/// that shape anyway.
#[test]
fn a_walk_keeps_only_what_answers_its_filters() {
    let scanned = kennel();
    let declarations = vec![pet()];
    let from_bart = |keeping: Vec<FieldFilter>| {
        resolved(
            &scanned,
            &declarations,
            &about("person:bart")
                .walk(Along::Relation("owner".into()))
                .going(Direction::In)
                .keeping(keeping),
        )
        .expect("a walk with filters on what it reaches")
    };

    let all = from_bart(Vec::new());
    assert_eq!(
        handles(&all[0].connected),
        vec!["pet:santas-little-helper", "pet:snowball", "thing:red-bike"],
        "unfiltered, the walk reaches everything pointing here through the key: {all:?}",
    );

    let older = from_bart(vec![FieldFilter::comparing(
        "born",
        types::Compare::Before,
        "2020-01-01",
    )]);
    assert_eq!(
        handles(&older[0].connected),
        vec!["pet:santas-little-helper"],
        "and filtered, it reaches only the pet born before the date: {older:?}",
    );
    assert!(
        older[0].unwalked,
        "the pet it did not keep is an edge nobody followed, and the object says so: {:?}",
        older[0],
    );
    assert!(
        older[0].connected[0]
            .facts
            .iter()
            .all(|f| f.content == "the greyhound"),
        "a kept object arrives with the records that answered: {:?}",
        older[0].connected[0],
    );
}

/// **A walk's filters ask each reached object's own kind**, because a walk
/// reaches objects of any kind. The bike holds a `born` that matches, and its
/// kind declares none, so the walk does not keep it and says an edge went
/// unfollowed; a declaration for the bike's own kind keeps it. Both halves in one
/// case, because either alone passes on a build that asks any declaration.
#[test]
fn a_walk_keeps_what_its_own_kind_licenses_the_comparison_on() {
    let mut scanned = kennel();
    let bike = scanned
        .iter_mut()
        .find(|d| d.doc_id == "thing:red-bike")
        .expect("the kennel holds the bike");
    bike.fields.insert("born".into(), "2018-01-01".into());
    let born_before = |declarations: &[types::DeclaredType]| {
        resolved(
            &scanned,
            declarations,
            &about("person:bart")
                .walk(Along::Relation("owner".into()))
                .going(Direction::In)
                .keeping(vec![FieldFilter::comparing(
                    "born",
                    types::Compare::Before,
                    "2020-01-01",
                )]),
        )
        .expect("the pet's declaration licenses the comparison somewhere")
    };
    let only_pets = born_before(&[pet()]);
    assert_eq!(
        handles(&only_pets[0].connected),
        vec!["pet:santas-little-helper"],
        "the bike's kind declares nothing, so its born is not compared: {only_pets:?}",
    );
    assert!(
        only_pets[0].unwalked,
        "and the edge to it is marked unfollowed"
    );
    let bike_declared = types::DeclaredType::new(
        "thing",
        vec![types::Field::new("born", types::ValueType::Date)],
    );
    let both = born_before(&[pet(), bike_declared]);
    assert_eq!(
        handles(&both[0].connected),
        vec!["pet:santas-little-helper", "thing:red-bike"],
        "declared for its own kind, the bike is kept: {both:?}",
    );
}

/// **A walk's filters are asked the same two ways a selection's are**, and
/// which way decides both what the walk reaches and what each object brings.
///
/// The greyhound is described over two records: one carries `born` and one
/// does not. Asked of the THING, `born` is answered by the fold and the
/// object arrives whole. Asked of a RECORD, it is answered by the one row
/// carrying the key, and only that row rides along. Both in one case,
/// because either alone passes on a build where every filter is the other
/// scope.
#[test]
fn a_walks_filter_is_asked_of_the_thing_or_of_one_record() {
    let mut scanned = kennel();
    let greyhound = scanned
        .iter_mut()
        .find(|d| d.doc_id == "pet:santas-little-helper")
        .expect("the kennel holds the greyhound");
    greyhound
        .facts
        .push(fact("pet:santas-little-helper", "f2", "went to the vet"));
    let declarations = vec![pet()];
    let from_bart = |keeping: Vec<FieldFilter>| {
        resolved(
            &scanned,
            &declarations,
            &about("person:bart")
                .walk(Along::Relation("owner".into()))
                .going(Direction::In)
                .keeping(keeping),
        )
        .expect("a walk with filters on what it reaches")
    };

    let of_the_thing = from_bart(vec![FieldFilter::comparing(
        "born",
        types::Compare::Before,
        "2020-01-01",
    )]);
    assert_eq!(
        handles(&of_the_thing[0].connected),
        vec!["pet:santas-little-helper"],
        "the fold answers `born`, so the walk reaches the greyhound: {of_the_thing:?}",
    );
    assert_eq!(
        of_the_thing[0].connected[0].facts.len(),
        2,
        "and a filter about the thing does not narrow the thing's page: {:?}",
        of_the_thing[0].connected[0],
    );

    let of_a_record = from_bart(vec![
        FieldFilter::comparing("born", types::Compare::Before, "2020-01-01").on_a_record(),
    ]);
    assert_eq!(
        handles(&of_a_record[0].connected),
        vec!["pet:santas-little-helper"],
        "the same object, reached because one record of its answers: {of_a_record:?}",
    );
    assert_eq!(
        of_a_record[0].connected[0]
            .facts
            .iter()
            .map(|f| f.content.as_str())
            .collect::<Vec<_>>(),
        vec!["the greyhound"],
        "and it brings the record that answered, not the vet trip: {:?}",
        of_a_record[0].connected[0],
    );
}

// ---------------------------------------------------------------------------
// H. The order a container's decisions read in
// ---------------------------------------------------------------------------

/// **A container reads its decisions by the number they hold under the key it
/// numbers by, then by handle.** A thread that numbers its decisions puts 2 before
/// 10, where their handles sort the other way. Paired: a container that numbers
/// nothing, and a decision holding no number, read in handle order.
#[test]
fn decisions_read_by_number_when_the_container_numbers_them_and_by_handle_otherwise() {
    let held = |number: &str| BTreeMap::from([("number".to_string(), number.to_string())]);
    let mut numbered = [
        (
            decision_order(Some("number"), &held("10"), "decision:cabinets-oak"),
            "cabinets-oak",
        ),
        (
            decision_order(Some("number"), &held("2"), "decision:floor-tile"),
            "floor-tile",
        ),
        (
            decision_order(Some("number"), &BTreeMap::new(), "decision:paint-cream"),
            "paint-cream",
        ),
    ];
    numbered.sort();
    let order: Vec<&str> = numbered.iter().map(|(_, name)| *name).collect();
    assert_eq!(
        order,
        ["paint-cream", "floor-tile", "cabinets-oak"],
        "the unnumbered one leads, then 2 before 10"
    );

    let mut plain = [
        (
            decision_order(None, &held("2"), "decision:floor-tile"),
            "floor-tile",
        ),
        (
            decision_order(None, &held("10"), "decision:cabinets-oak"),
            "cabinets-oak",
        ),
    ];
    plain.sort();
    let order: Vec<&str> = plain.iter().map(|(_, name)| *name).collect();
    assert_eq!(
        order,
        ["cabinets-oak", "floor-tile"],
        "a container that numbers nothing reads by handle"
    );
}

/// A follow reads every entity's records, but returns only the linked entities in order.
#[tokio::test]
async fn a_walk_reading_everyone_keeps_the_linked_entities_in_order() {
    use crate::memory::NewEntity;

    let (writes, reads, _log) = crate::memory::testing::state_log::state_log();
    for (handle, name) in [
        ("thing:omega", "Omega"),
        ("thing:gamma", "Gamma"),
        ("thing:beta", "Beta"),
        ("thing:alpha", "Alpha"),
    ] {
        writes
            .add_entity(NewEntity::new(EntityId(handle.into()), name, "fixture"))
            .await
            .unwrap()
            .written()
            .unwrap();
    }
    for from in ["thing:gamma", "thing:beta"] {
        writes
            .capture(
                build_new_fact(
                    EntityId(from.into()),
                    "points at Alpha",
                    civil("2026-08-10"),
                )
                .with_edge(Some(Edge::new(
                    EdgeShape::Connection,
                    EntityId("thing:alpha".into()),
                ))),
            )
            .await
            .unwrap()
            .written()
            .unwrap();
    }
    let found = crate::memory::testing::walked::walk(
        &reads,
        &about("thing:alpha").bare().walking().going(Direction::In),
    )
    .await
    .unwrap();
    assert_eq!(handles(&found.objects), ["thing:alpha"]);
    assert_eq!(
        handles(&found.objects[0].connected),
        ["thing:beta", "thing:gamma"]
    );
}

/// **A walk over the State marks a link whose claim was taken back, whether it
/// was taken back by the retract verb or archived by an ordinary edit.** The
/// status is written by the writer, kept by the State and read by the walk, so
/// this holds the round trip the hand-built scans above start in the middle of.
/// Marked, never filtered; a claim that stands is unmarked; somebody no claim
/// linked is not reached. The edge is read from the guest's end as well, and an
/// event with no guests comes back as itself.
#[tokio::test]
async fn a_walk_over_the_state_marks_a_link_taken_back_by_either_verb() {
    use crate::memory::{FactStatus, NewEntity};

    let (writes, reads, _log) = crate::memory::testing::state_log::state_log();
    let party = EntityId("event:birthday-party".into());
    for (handle, name) in [
        ("event:birthday-party", "Birthday Party"),
        ("person:ralph", "Ralph"),
        ("person:barney-gumble", "Barney Gumble"),
        ("person:ned-flanders", "Ned Flanders"),
        ("person:marge", "Marge"),
        ("event:omega", "Omega"),
    ] {
        writes
            .add_entity(NewEntity::new(EntityId(handle.into()), name, "fixture"))
            .await
            .unwrap()
            .written()
            .unwrap();
    }
    let mut claims = std::collections::BTreeMap::new();
    for who in [
        "person:ralph",
        "person:barney-gumble",
        "person:ned-flanders",
    ] {
        let claim = writes
            .capture(
                build_new_fact(EntityId(who.into()), "was there", civil("2026-08-10"))
                    .with_edge(Some(Edge::new(EdgeShape::Attendance, party.clone()))),
            )
            .await
            .unwrap()
            .written()
            .unwrap();
        claims.insert(who, claim);
    }
    let caller = EntityId("bot:sigma".into());
    writes
        .retract(
            &claims["person:barney-gumble"].address(),
            Some("a different evening"),
            civil("2026-08-12"),
            &caller,
            None,
        )
        .await
        .unwrap();
    writes
        .update_fact(
            &claims["person:ned-flanders"].address(),
            build_fact_patch().with_status(Some(FactStatus::Archived)),
            &caller,
        )
        .await
        .unwrap()
        .written()
        .unwrap();

    let found = crate::memory::testing::walked::walk(
        &reads,
        &about("event:birthday-party")
            .walk(Along::Edge(EdgeShape::Attendance))
            .going(Direction::In),
    )
    .await
    .unwrap();
    let reached = &found.objects[0].connected;
    let marked = |who: &str| {
        reached
            .iter()
            .find(|object| object.entity.id.as_str() == who)
            .unwrap_or_else(|| panic!("{who} was not reached: {reached:?}"))
            .via
            .as_ref()
            .expect("a reached object says how the walk got to it")
            .retracted
    };
    assert!(!marked("person:ralph"), "a claim that stands: {reached:?}");
    assert!(marked("person:barney-gumble"), "retracted: {reached:?}");
    assert!(
        marked("person:ned-flanders"),
        "archived by an edit: {reached:?}"
    );
    assert!(
        !handles(reached).contains(&"person:marge"),
        "nobody linked her: {reached:?}"
    );

    // The same edge read from the guest's end.
    let went = crate::memory::testing::walked::walk(
        &reads,
        &about("person:ralph")
            .walk(Along::Edge(EdgeShape::Attendance))
            .going(Direction::Out),
    )
    .await
    .unwrap();
    assert_eq!(
        handles(&went.objects[0].connected),
        ["event:birthday-party"],
        "the party is reached from the guest who was there"
    );

    // An event nobody came to reads back as itself and reaches nobody.
    let lone = crate::memory::testing::walked::walk(
        &reads,
        &about("event:omega")
            .walk(Along::Edge(EdgeShape::Attendance))
            .going(Direction::In),
    )
    .await
    .unwrap();
    assert_eq!(handles(&lone.objects), ["event:omega"]);
    assert!(
        lone.objects[0].connected.is_empty(),
        "nobody is reached from it: {:?}",
        lone.objects[0]
    );
}
