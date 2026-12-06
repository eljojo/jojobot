use super::base::{claim_at, read_back};
use super::support::{add, capture, edit, ensure, other_caller, state, state_patch};
use super::*;
use crate::memory::{RULE_SEATS, THOUGHT_BODY_CAP, THOUGHT_CAPACITY};

/// **A rhythm is a noun of its own, and it is refused without a parent.**
///
/// The parent answers whose job the loop is: a maintenance loop sits under
/// the thing maintained, a review loop under the bot that carries it. A
/// rhythm nobody owns is a modelling failure rather than a valid shape, so
/// the store never holds one.
///
/// Both halves, because either alone passes on the wrong build. Without the
/// refusal, nothing enforces the rule; without the write that succeeds, the
/// case passes identically on a build that refuses every rhythm there is.
pub async fn a_rhythm_is_refused_without_a_parent(store: &LogMemory) {
    let owner = EntityId("thing:contract-kettle".into());
    let orphan = EntityId("rhythm:contract-descale".into());
    add(
        store,
        NewEntity::new(owner.clone(), "Contract Kettle", "contract-fixture"),
    )
    .await;

    let refused = store
        .add_entity(NewEntity::new(
            orphan.clone(),
            "Descale The Kettle",
            "contract-fixture",
        ))
        .await
        .expect_err("a rhythm under nothing is refused");
    assert!(
        matches!(refused, MemoryError::InvalidEntity(_)),
        "the shape is wrong, so it is the entity that is invalid: {refused:?}",
    );
    assert!(
        !store
            .list_entities(Some(EntityKind::RHYTHM))
            .await
            .expect("a listing of rhythms")
            .iter()
            .any(|e| e.id == orphan),
        "a refused rhythm is not in the store",
    );

    // The positive the verdict rests on: the same write with a parent
    // lands, so the refusal above is about the parent and not about the
    // kind being unwritable.
    let held = add(
        store,
        NewEntity {
            parent: Some(owner.clone()),
            ..NewEntity::new(orphan.clone(), "Descale The Kettle", "contract-fixture")
        },
    )
    .await;
    assert_eq!(held.parent.as_ref(), Some(&owner));
    assert_eq!(held.kind, EntityKind::RHYTHM);
}

/// **A rhythm holding a policy and no cadence is refused when it is written, and
/// a cadence alone is a whole schedule.**
///
/// `advances_from` says which date a cycle counts from; with neither a number of
/// days nor a calendar rule there is no cycle, and the refusal names the key
/// that is missing. A cadence with no `advances_from` lands, because the policy
/// defaults beside the cadence (rule 559). A rhythm repeats one way, so a number
/// of days and a rule together are refused, and so is a rule no rhythm can
/// carry. Each refusal leaves nothing behind, and the same cadence with a
/// policy lands too, so the refusals cannot pass on a store that refuses every
/// loop.
pub async fn a_rhythm_holding_advances_from_and_no_cadence_is_refused(store: &LogMemory) {
    let polish = EntityId("rhythm:polish".into());
    ensure(store, &polish).await;
    let mirror = store
        .capture(state(NewFact {
            fields: [("advances_from".to_string(), "due_date".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(polish.clone(), "count from the due date", date(2026, 8, 1))
        }))
        .await;
    let Err(MemoryError::BreaksSchedule { missing, .. }) = &mirror else {
        panic!("an advances_from with no cadence must be refused, got {mirror:?}");
    };
    assert_eq!(missing, "cadence_days", "the refusal names the missing key");

    let both = store
        .capture(state(NewFact {
            fields: [
                ("cadence_days".to_string(), "30".to_string()),
                ("rrule".to_string(), "FREQ=MONTHLY;BYMONTHDAY=1".to_string()),
            ]
            .into_iter()
            .collect(),
            ..NewFact::about(
                polish.clone(),
                "polish it monthly two ways",
                date(2026, 8, 1),
            )
        }))
        .await;
    // **The reason, not the variant**: a refusal for another cause is also an
    // `InvalidFact`, and would pass a check of the variant alone. This one names
    // both keys, which is what makes it the two-cadences refusal.
    let Err(MemoryError::InvalidFact(two_ways)) = &both else {
        panic!("a number of days and a rule together must be refused, got {both:?}");
    };
    assert!(
        two_ways.contains("cadence_days") && two_ways.contains("rrule"),
        "the refusal names both keys it found: {two_ways}",
    );

    let bad_rule = store
        .capture(state(NewFact {
            fields: [("rrule".to_string(), "FREQ=HOURLY".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(polish.clone(), "polish it every hour", date(2026, 8, 1))
        }))
        .await;
    // **And a different reason from the one above**: it names the frequency it
    // refused and not the cadence, so the two cannot stand in for each other.
    let Err(MemoryError::InvalidFact(too_fine)) = &bad_rule else {
        panic!("a rule finer than a day must be refused, got {bad_rule:?}");
    };
    assert!(
        too_fine.contains("HOURLY") && !too_fine.contains("cadence_days"),
        "the refusal names the frequency, not a second cadence: {too_fine}",
    );
    assert!(
        store
            .recall(&polish)
            .await
            .expect("a recall of a refused loop")
            .is_empty(),
        "a refused write leaves nothing behind",
    );

    // A cadence alone is a whole schedule, and so is a rule alone.
    let wax = EntityId("rhythm:wax".into());
    ensure(store, &wax).await;
    capture(
        store,
        state(NewFact {
            fields: [("cadence_days".to_string(), "30".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(wax.clone(), "wax it monthly", date(2026, 8, 1))
        }),
    )
    .await;
    capture(
        store,
        state(NewFact {
            fields: [("rrule".to_string(), "FREQ=MONTHLY;BYMONTHDAY=1".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(
                EntityId("rhythm:rent".into()),
                "pay it on the first",
                date(2026, 8, 1),
            )
        }),
    )
    .await;

    // A loop that carries no cadence has no schedule to be incomplete.
    capture(
        store,
        state(NewFact {
            fields: [("last_check_in".to_string(), "2026-08-01".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(
                EntityId("rhythm:abseiling".into()),
                "go when the weather turns",
                date(2026, 8, 1),
            )
        }),
    )
    .await;

    // The edit verb: taking the policy off a whole loop leaves a schedule that
    // reads, so it lands; taking the cadence off while the policy stays is refused
    // and leaves the record as it was.
    let whole = capture(
        store,
        state(NewFact {
            fields: [
                ("cadence_days".to_string(), "30".to_string()),
                ("advances_from".to_string(), "due_date".to_string()),
            ]
            .into_iter()
            .collect(),
            ..NewFact::about(
                EntityId("rhythm:sand".into()),
                "sand it monthly",
                date(2026, 8, 1),
            )
        }),
    )
    .await;
    let cleared = store
        .update_fact(
            &whole.address(),
            FactPatch {
                clear_fields: vec!["cadence_days".to_string()],
                ..Default::default()
            },
            &other_caller(),
        )
        .await;
    assert!(
        matches!(cleared, Err(MemoryError::BreaksSchedule { .. })),
        "taking the cadence off while advances_from stays must be refused, got {cleared:?}",
    );
    assert_eq!(
        read_back(store, &EntityId("rhythm:sand".into()), &whole.id)
            .await
            .fields
            .get("cadence_days")
            .map(String::as_str),
        Some("30"),
        "a refused edit leaves the record exactly as it was",
    );
}

/// **A calendar rule is checked against the day the loop counts from when it is
/// written.** Every other 29 February recurs from an even year and never from an
/// odd one, so the same rule is refused with the odd basis, naming it, and leaves
/// nothing behind, and lands with the even one.
pub async fn a_rule_that_cannot_recur_from_the_loops_own_day_is_refused(store: &LogMemory) {
    let rule = "FREQ=YEARLY;INTERVAL=2;BYMONTH=2;BYMONTHDAY=29";
    let odd = EntityId("rhythm:contract-leap-odd".into());
    let even = EntityId("rhythm:contract-leap-even".into());
    ensure(store, &odd).await;
    ensure(store, &even).await;
    let write = |id: &EntityId, basis: &str| {
        state(NewFact {
            fields: [
                ("rrule".to_string(), rule.to_string()),
                ("counts_from".to_string(), basis.to_string()),
            ]
            .into_iter()
            .collect(),
            ..NewFact::about(id.clone(), "every other leap day", date(2026, 8, 1))
        })
    };

    let refused = store.capture(write(&odd, "2027-03-01")).await;
    assert!(
        matches!(&refused, Err(MemoryError::InvalidFact(why)) if why.contains("2027-03-01")),
        "a rule no day on or after the basis satisfies must be refused naming the basis, got {refused:?}",
    );
    // **And the key it reads that day from**: the loop has no `anchored_on` yet,
    // so the day is its `counts_from`. A caller told only "the day it counts
    // from" cannot tell which key to change.
    assert!(
        matches!(&refused, Err(MemoryError::InvalidFact(why)) if why.contains("counts_from")),
        "the refusal names the key the loop runs the rule from, got {refused:?}",
    );
    assert!(
        store
            .recall(&odd)
            .await
            .expect("a recall of a refused loop")
            .is_empty(),
        "a refused write leaves nothing behind",
    );
    // The positive the refusal rests on: the same rule from an even year lands.
    capture(store, write(&even, "2028-03-01")).await;
}

/// **A calendar rule is checked again when a write moves only the day it runs
/// from.** The rule is stored first, with a basis it recurs from. A later write
/// that sends the rule's day alone is judged against the stored rule: a basis
/// the rule never recurs from is refused naming it and leaves the loop as it
/// was; one it recurs from lands. `anchored_on` decides over `counts_from`
/// once the loop has one, so then a basis moved alone asks nothing.
pub async fn a_write_that_moves_only_the_day_a_rule_runs_from_is_judged_against_the_stored_rule(
    store: &LogMemory,
) {
    let rule = "FREQ=YEARLY;INTERVAL=2;BYMONTH=2;BYMONTHDAY=29";
    let id = EntityId("rhythm:contract-leap-moved".into());
    ensure(store, &id).await;
    let only = |key: &str, day: &str, when: Date| {
        state(NewFact {
            fields: [(key.to_string(), day.to_string())].into_iter().collect(),
            ..NewFact::about(id.clone(), "move the day", when)
        })
    };
    let held = |key: &'static str| {
        let id = id.clone();
        async move {
            store
                .fields(&id)
                .await
                .expect("the fold reads")
                .get(key)
                .cloned()
        }
    };

    let stored = capture(
        store,
        state(NewFact {
            fields: [
                ("rrule".to_string(), rule.to_string()),
                ("counts_from".to_string(), "2028-03-01".to_string()),
            ]
            .into_iter()
            .collect(),
            ..NewFact::about(id.clone(), "every other leap day", date(2026, 8, 1))
        }),
    )
    .await;

    // The basis moves alone to an odd year: refused, naming it and the key.
    let odd_basis = store
        .capture(only("counts_from", "2029-03-01", date(2026, 8, 2)))
        .await;
    assert!(
        matches!(&odd_basis, Err(MemoryError::InvalidFact(why))
            if why.contains("2029-03-01") && why.contains("counts_from")),
        "a basis the stored rule never recurs from must be refused, got {odd_basis:?}",
    );
    // The anchor arrives alone and decides over the basis: refused the same way.
    let odd_anchor = store
        .capture(only("anchored_on", "2029-03-01", date(2026, 8, 2)))
        .await;
    assert!(
        matches!(&odd_anchor, Err(MemoryError::InvalidFact(why))
            if why.contains("2029-03-01") && why.contains("anchored_on")),
        "an anchor the stored rule never recurs from must be refused, got {odd_anchor:?}",
    );
    // The edit verb is asked the same way.
    let odd_edit = store
        .update_fact(
            &stored.address(),
            state_patch(FactPatch {
                fields: [("counts_from".to_string(), "2029-03-01".to_string())]
                    .into_iter()
                    .collect(),
                ..Default::default()
            }),
            &other_caller(),
        )
        .await;
    assert!(
        matches!(&odd_edit, Err(MemoryError::InvalidFact(why)) if why.contains("2029-03-01")),
        "an edit moving only the basis to an odd year must be refused, got {odd_edit:?}",
    );
    assert_eq!(
        held("counts_from").await.as_deref(),
        Some("2028-03-01"),
        "a refused write leaves the basis where it was",
    );
    assert_eq!(
        held("anchored_on").await,
        None,
        "a refused write leaves no anchor behind",
    );

    // The controls: an even year lands, for the basis and then for the anchor.
    capture(store, only("counts_from", "2030-03-01", date(2026, 8, 3))).await;
    assert_eq!(held("counts_from").await.as_deref(), Some("2030-03-01"));
    capture(store, only("anchored_on", "2030-03-01", date(2026, 8, 4))).await;
    assert_eq!(held("anchored_on").await.as_deref(), Some("2030-03-01"));
    // Once anchored, the basis is not the day the rule runs from: moved alone,
    // it asks nothing.
    capture(store, only("counts_from", "2031-03-01", date(2026, 8, 5))).await;
    assert_eq!(held("counts_from").await.as_deref(), Some("2031-03-01"));
}

/// **A snooze day holds a loop back only while the last check-in was the snooze
/// that named it, and it stays in the record after — in either store.**
///
/// A ran or skipped check-in ends a snooze by changing the outcome. No write
/// can take the key off a loop, and the real store refuses a blank on a key its
/// kind declares a date, so the day is left where it was and read through the
/// outcome. A store that dropped the key, or refused the write that follows a
/// snooze, would break that and nothing above it could tell.
///
/// **The held day rides in the same case**, so a store that ignored the key
/// would pass the second half alone.
pub async fn a_snooze_day_holds_the_loop_back_only_while_the_snooze_is_the_last_check_in(
    store: &LogMemory,
) {
    use crate::attention::{Carrier, Due, Rhythms};
    let swim = EntityId("rhythm:swim".into());
    ensure(store, &swim).await;
    let write = |fields: &[(&str, &str)], when: Date| {
        capture(
            store,
            state(NewFact {
                fields: fields
                    .iter()
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect(),
                ..NewFact::about(swim.clone(), "swim at the pool", when)
            }),
        )
    };
    write(
        &[
            ("cadence_days", "7"),
            ("advances_from", "check_in_date"),
            ("counts_from", "2026-08-01"),
            ("outcome", "snoozed"),
            ("snoozed_until", "2026-08-20"),
        ],
        date(2026, 8, 10),
    )
    .await;
    let held = store.fields(&swim).await.expect("the fold reads");
    assert_eq!(
        held.get("snoozed_until").map(String::as_str),
        Some("2026-08-20"),
        "the day is held: {held:?}"
    );
    assert_eq!(Rhythms.due(&held), Due::On(date(2026, 8, 20)));

    // Back early, and it runs: the loop's own next day, the 18th, is before the
    // day the snooze named, so a store that went on counting the day would
    // answer the 20th.
    write(
        &[("outcome", "ran"), ("counts_from", "2026-08-11")],
        date(2026, 8, 11),
    )
    .await;
    let ended = store.fields(&swim).await.expect("the fold reads");
    assert_eq!(
        ended.get("snoozed_until").map(String::as_str),
        Some("2026-08-20"),
        "the old day stays in the fold as history: {ended:?}"
    );
    assert_eq!(
        Rhythms.due(&ended),
        Due::On(date(2026, 8, 18)),
        "the last check-in was a run, so nothing is held back"
    );
}

/// **A promise is refused without a parent and, once it holds its day, may not
/// lose it.** The parent says whose job it is to keep; the day is the one key
/// the owed read needs, so a write that took it off would quietly stop the
/// promise being owed.
///
/// Both halves, paired with the write that lands: the same promise with a
/// parent is written, and the same edit that is refused for the day lands for
/// a key that is not required.
pub async fn a_promise_is_refused_without_a_parent_and_keeps_its_day(store: &LogMemory) {
    // The promise kind's required day is a key the store holds once the kinds
    // are seeded, which a store's boot does and this case may not assume.
    let owner = EntityId("thing:contract-kettle".into());
    ensure(store, &owner).await;
    let promise = EntityId("promise:contract-borrowed-wrench".into());

    let refused = store
        .add_entity(NewEntity::new(
            promise.clone(),
            "Return The Wrench",
            "contract-fixture",
        ))
        .await
        .expect_err("a promise under nobody is refused");
    assert!(
        matches!(refused, MemoryError::InvalidEntity(_)),
        "the shape is wrong, so it is the entity that is invalid: {refused:?}",
    );
    let held = add(
        store,
        NewEntity {
            parent: Some(owner.clone()),
            ..NewEntity::new(promise.clone(), "Return The Wrench", "contract-fixture")
        },
    )
    .await;
    assert_eq!(held.parent.as_ref(), Some(&owner));
    assert_eq!(held.kind, EntityKind::PROMISE);

    let dated = capture(
        store,
        state(NewFact {
            fields: [
                ("promised_by".to_string(), "2026-07-01".to_string()),
                ("note".to_string(), "borrowed it".to_string()),
            ]
            .into_iter()
            .collect(),
            ..NewFact::about(promise.clone(), "has to go back", date(2026, 6, 1))
        }),
    )
    .await;
    let day_taken_off = store
        .update_fact(
            &dated.address(),
            FactPatch {
                clear_fields: vec!["promised_by".to_string()],
                ..Default::default()
            },
            &other_caller(),
        )
        .await;
    assert!(
        matches!(day_taken_off, Err(MemoryError::BreaksFit { .. })),
        "a promise that holds its day may not lose it: {day_taken_off:?}",
    );
    store
        .update_fact(
            &dated.address(),
            FactPatch {
                clear_fields: vec!["note".to_string()],
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect("a key the kind does not require goes freely");
}

/// 🚨 **A duplicate that got past the guard is repairable, and the repair
/// is legible afterwards.**
///
/// One thing split across two handles answers half of every question and
/// reports the half as whole — and it is invisible from every entry in it,
/// because each handle looks like a complete record of itself. **With a
/// repair the guard only has to be good; without one it has to be
/// perfect.**
///
/// ⭐ **The half-answer is asserted BEFORE the fold**, so the whole answer
/// afterwards is the fold's doing and not the fixture's.
///
/// ⛔️ **The store does not ask whether the two really were duplicates.**
/// That is the operator's judgement. What the store owes is that the act is
/// recorded and readable from the thing it happened to.
pub async fn folding_a_duplicate_makes_the_split_answer_whole(store: &LogMemory) {
    let kept = EntityId::person("person:contract-folded-kept");
    let spare = EntityId::person("person:contract-folded-spare");
    add(
        store,
        NewEntity::new(kept.clone(), "Kept", "contract-fixture"),
    )
    .await;
    add(
        store,
        NewEntity::new(spare.clone(), "Spare", "contract-fixture"),
    )
    .await;

    capture(
        store,
        NewFact::about(kept.clone(), "plays the bass", date(2026, 5, 1)),
    )
    .await;
    capture(
        store,
        NewFact::about(spare.clone(), "reads the sleeve notes", date(2026, 5, 2)),
    )
    .await;

    // **The fault, stated as an assertion.** Each handle answers with its
    // own half and nothing on either says the other half exists.
    let before = store.recall(&kept).await.expect("the kept side reads");
    assert_eq!(
        before.len(),
        1,
        "the fixture did not split the thing, so the fold below proves nothing: {before:?}",
    );
    assert!(
        !before.iter().any(|f| f.content == "reads the sleeve notes"),
        "the halves were not apart to begin with: {before:?}",
    );

    let folded = store
        .merge(
            &spare,
            &kept,
            Some("one person, filed twice"),
            date(2026, 5, 3),
            &other_caller(),
            None,
        )
        .await
        .expect("the fold lands");

    // **Whole from the survivor.** Both halves, in one read.
    let after = store.recall(&kept).await.expect("the survivor reads");
    assert!(
        after.iter().any(|f| f.content == "plays the bass")
            && after.iter().any(|f| f.content == "reads the sleeve notes"),
        "the fold did not bring the other half across: {after:?}",
    );
    assert_eq!(folded.rehomed, 1, "the fold miscounted what it moved");

    // **The account is on the survivor and names what was folded.** A merge
    // nobody can read afterwards is the one outcome this verb must not
    // leave behind.
    assert_eq!(folded.record.subject, kept);
    // 🚨 **The literal, not the constant.** Asserting through `MERGED_FROM`
    // compares the code with itself: rename the constant and both sides
    // move together, so a stored key could be changed under everybody with
    // the suite still green. **A key is DATA** — every record already
    // written carries the old spelling — so the spelling is the thing to
    // pin.
    assert_eq!(
        MERGED_FROM, "merged_from",
        "the stored key changed spelling; every record already written carries the old one",
    );
    assert_eq!(
        folded.record.fields.get(MERGED_FROM).map(String::as_str),
        Some(spare.as_str()),
        "the account did not name the handle it folded away: {:?}",
        folded.record,
    );
    assert!(
        after.iter().any(|f| f.content == "one person, filed twice"),
        "the reason is not readable from the thing it happened to: {after:?}",
    );

    // **The folded handle still resolves and says where it went.** It is
    // not deleted, and it is not a live second thing either.
    let held = store
        .list_entities(None)
        .await
        .expect("the roster reads")
        .into_iter()
        .find(|e| e.id == spare)
        .expect("the folded row is still there — nothing here is deleted");
    assert_eq!(
        held.merged_into.as_ref(),
        Some(&kept),
        "the folded row does not forward, so it is a husk that answers half",
    );

    // **Neither side may be folded twice.** A chain stops answering in one
    // hop, so it is refused rather than followed.
    let again = store
        .merge(&spare, &kept, None, date(2026, 5, 4), &other_caller(), None)
        .await
        .expect_err("a folded row is not a side to fold");
    assert!(
        matches!(again, MemoryError::AlreadyMerged { .. }),
        "refolding a forwarding row was not refused as such: {again:?}",
    );

    // And nothing folds into itself.
    let itself = store
        .merge(&kept, &kept, None, date(2026, 5, 4), &other_caller(), None)
        .await
        .expect_err("a fold has two sides");
    assert!(
        matches!(itself, MemoryError::NothingToMerge { .. }),
        "folding a thing into itself was not refused as such: {itself:?}",
    );
}

/// **A walk from a folded handle says it was folded, and into what**, and a
/// walk from the survivor is unchanged: it holds the claim that moved and says
/// nothing about being folded.
///
/// The folded handle goes on answering, but an answer that is only an empty
/// thing reads as a thing nobody ever wrote about. The object the walk returns
/// for it names the survivor (`Entity::merged_into`) and holds nothing of its
/// own, so a caller can tell a folded thing from a bare one and knows where to
/// read.
pub async fn a_walk_from_a_folded_handle_says_where_it_went(store: &LogMemory) {
    let kept = EntityId::person("person:contract-walk-survivor");
    let spare = EntityId::person("person:contract-walk-folded");
    add(
        store,
        NewEntity::new(kept.clone(), "Walk Survivor", "contract-fixture"),
    )
    .await;
    add(
        store,
        NewEntity::new(spare.clone(), "Walk Folded", "contract-fixture"),
    )
    .await;
    capture(
        store,
        NewFact::about(spare.clone(), "plays the bass", date(2026, 5, 1)),
    )
    .await;
    store
        .merge(
            &spare,
            &kept,
            Some("one person, filed twice"),
            date(2026, 5, 4),
            &other_caller(),
            None,
        )
        .await
        .expect("the fold lands");

    let walk_from = |subject: &EntityId| {
        let subject = subject.clone();
        async move {
            graph::walk(
                &crate::memory::testing::reads_of(store),
                &[],
                &graph::GraphQuery {
                    select: graph::Selection {
                        subject: Some(subject),
                        ..graph::Selection::default()
                    },
                    include: graph::Include {
                        facts: true,
                        prose: false,
                        stood_for: false,
                        counted: false,
                        status: None,
                    },
                    follow: None,
                    history: None,
                    masked: Default::default(),
                },
            )
            .await
            .expect("a handle is a selection")
            .objects
            .into_iter()
            .next()
            .expect("the handle still answers")
        }
    };

    let folded = walk_from(&spare).await;
    assert_eq!(
        folded.entity.merged_into.as_ref(),
        Some(&kept),
        "a folded handle's own answer does not say where it went: {folded:?}",
    );
    assert!(
        folded.facts.is_empty(),
        "nothing of its own remains on a folded handle: {folded:?}",
    );

    // The paired positive: the survivor holds what moved, and is not folded.
    let survivor = walk_from(&kept).await;
    assert_eq!(survivor.entity.merged_into, None, "{survivor:?}");
    assert!(
        survivor.facts.iter().any(|f| f.content == "plays the bass"),
        "the claim that moved is not on the survivor: {survivor:?}",
    );
}

/// **A fold names the duplicate's names on the survivor, moves none of them,
/// and leaves the pages where they are.**
///
/// The survivor answers to every name the duplicate was known by, so anything
/// that finds a thing by a name it was known by finds the survivor after the
/// fold. They are NOT among its `aliases`, which hold what a caller wrote: the
/// survivor's read names them as `folded_names`, and the duplicate keeps its own
/// aliases on the row that forwards. The survivor keeps its own name and its own
/// page; the duplicate's page stays readable on the row that forwards.
///
/// **Paired in one read**: the survivor still carries its own alias, apart from
/// the folded ones, so a fold that REPLACED the survivor's names with the
/// duplicate's cannot pass, and one that moved the aliases cannot either.
pub async fn a_fold_names_the_duplicates_names_on_the_survivor_and_moves_none(store: &LogMemory) {
    let kept = EntityId::person("person:contract-names-kept");
    let spare = EntityId::person("person:contract-names-spare");
    add(
        store,
        NewEntity {
            aliases: vec!["Kept Alias".into()],
            ..NewEntity::new(kept.clone(), "Kept Name", "contract-fixture")
        },
    )
    .await;
    add(
        store,
        NewEntity {
            aliases: vec!["Spare Alias".into()],
            ..NewEntity::new(spare.clone(), "Spare Name", "contract-fixture")
        },
    )
    .await;
    store
        .set_prose(&kept, "The survivor's own page.", None)
        .await
        .expect("the survivor takes prose");
    store
        .set_prose(&spare, "The duplicate's own page.", None)
        .await
        .expect("the duplicate takes prose");

    store
        .merge(
            &spare,
            &kept,
            None,
            date(2026, 5, 20),
            &other_caller(),
            None,
        )
        .await
        .expect("the fold lands");

    let listed = store
        .list_entities(None)
        .await
        .expect("list_entities should succeed");
    let survivor = listed
        .iter()
        .find(|e| e.id == kept)
        .expect("the survivor is listed");
    assert_eq!(
        survivor.name, "Kept Name",
        "the survivor was renamed: {survivor:?}"
    );
    assert_eq!(
        survivor.aliases,
        ["Kept Alias"],
        "the fold moved a name into the survivor's aliases: {survivor:?}"
    );
    assert_eq!(
        survivor.folded_names,
        ["Spare Name", "Spare Alias"],
        "the survivor's read does not name what was folded in: {survivor:?}"
    );
    for wanted in ["Kept Alias", "Spare Alias", "Spare Name"] {
        assert!(
            survivor.labels().contains(&wanted),
            "the survivor does not answer to {wanted:?} after the fold: {:?}",
            survivor.labels(),
        );
    }
    let duplicate = store
        .scan_entity(&spare)
        .await
        .expect("scan_entity should succeed")
        .and_then(|doc| doc.entity)
        .expect("the duplicate's row is there");
    assert_eq!(
        duplicate.aliases,
        ["Spare Alias"],
        "the duplicate lost an alias to the fold: {duplicate:?}"
    );

    let page = |id: &EntityId| {
        let id = id.clone();
        async move {
            store
                .scan_entity(&id)
                .await
                .expect("scan_entity should succeed")
                .map(|doc| doc.prose)
                .unwrap_or_default()
        }
    };
    assert_eq!(
        page(&kept).await,
        "The survivor's own page.",
        "the survivor's page changed",
    );
    assert_eq!(
        page(&spare).await,
        "The duplicate's own page.",
        "the duplicate's page is no longer readable on the row that forwards",
    );
}

/// **A fact address minted before a fold still names its claim, and an address
/// that never was a claim says where the thing went.**
///
/// The fold moves every claim off the folded row and renumbers it landing on
/// the survivor, and the merge event keeps the map from the old number to the
/// new one, so the address a caller was holding acts on the claim where it is
/// now: read, edited and taken back. The folded row is still real —
/// `Entity::merged_into` says so — so an address that is NOT in the map,
/// including every address into a merge made before events were kept, gets the
/// honest refusal `AlreadyMerged`, naming the survivor, on every verb that
/// resolves a `FactAddress` down to one claim.
///
/// **Paired with a genuinely unknown address**, so this case cannot be told
/// apart from a miss that was never anything else — those must read
/// differently, or the sentence is really the old one wearing new prose.
pub async fn a_stale_address_after_a_fold_says_where_it_went(store: &LogMemory) {
    let kept = EntityId::person("person:contract-relic-survivor");
    let spare = EntityId::person("person:contract-relic-forwarded");
    add(
        store,
        NewEntity::new(kept.clone(), "Relic Survivor", "contract-fixture"),
    )
    .await;
    add(
        store,
        NewEntity::new(spare.clone(), "Relic Forwarded", "contract-fixture"),
    )
    .await;

    let written = capture(
        store,
        NewFact::about(spare.clone(), "minted before the fold", date(2026, 5, 10)),
    )
    .await;
    let stale = written.address();

    store
        .merge(
            &spare,
            &kept,
            None,
            date(2026, 5, 11),
            &other_caller(),
            None,
        )
        .await
        .expect("the fold lands");

    // The address the caller was holding names its claim, now under the survivor.
    let edit = store
        .update_fact(&stale, FactPatch::default(), &other_caller())
        .await
        .expect("a stale address resolves through the merge event")
        .written()
        .expect("not blocked");
    assert_eq!(
        edit.home, kept,
        "the edit landed on the claim under the survivor: {edit:?}"
    );
    assert_eq!(
        edit.content, "minted before the fold",
        "and it is the claim the address named"
    );
    assert!(
        store.claim_history(&stale).await.is_ok(),
        "claim_history reads the claim through the old address"
    );
    store
        .retract(&stale, None, date(2026, 5, 11), &other_caller(), None)
        .await
        .expect("the old address retracts the claim");

    // **Paired: an address on the folded row that never was a claim** is still
    // refused as merged, naming the survivor, on every verb.
    let never_a_claim = FactAddress::new(spare.clone(), FactId("f999".into()));
    let edit = store
        .update_fact(&never_a_claim, FactPatch::default(), &other_caller())
        .await
        .expect_err("an address that was never a claim must not silently succeed");
    assert!(
        matches!(&edit, MemoryError::AlreadyMerged { attempted, into }
            if attempted == &spare.to_string() && into == &kept.to_string()),
        "update_fact's refusal must name the survivor: {edit:?}",
    );
    let history = store
        .claim_history(&never_a_claim)
        .await
        .expect_err("claim_history must answer the same way update_fact does");
    assert!(
        matches!(&history, MemoryError::AlreadyMerged { .. }),
        "claim_history did not recognise the same fold: {history:?}",
    );
    let retracted = store
        .retract(
            &never_a_claim,
            None,
            date(2026, 5, 11),
            &other_caller(),
            None,
        )
        .await
        .expect_err("retract must answer the same way");
    assert!(
        matches!(&retracted, MemoryError::AlreadyMerged { .. }),
        "retract did not recognise the same fold: {retracted:?}",
    );

    // **Paired: a genuinely unknown address still misses, and misses
    // differently** — an address under a live entity that never held
    // this local id.
    let never = FactAddress::new(kept.clone(), FactId("f999".into()));
    let miss = store
        .update_fact(&never, FactPatch::default(), &other_caller())
        .await
        .expect_err("an address nobody ever wrote must still miss");
    assert!(
        matches!(&miss, MemoryError::UnknownFact { .. }),
        "a genuinely unknown address must not read as a fold: {miss:?}",
    );
}

/// 🚨 **A fold moves claims, so every lineage pointer at one moves with
/// it — everywhere a reader can see it, not just where the fold happens to
/// look.**
///
/// A claim's address is its home and its number, and a fold changes both.
/// Anything that said "I was worked out from THAT" is now naming an address
/// nobody can reach: the reader gets a pointer, follows it, and finds
/// nothing — a claim that has stopped being able to say where it came from,
/// which is worse than one that never said, because it reads as if it did.
///
/// ⭐ **The pointer is FOLLOWED rather than compared.** The case never works
/// out where the claim ought to have landed; it takes the address the store
/// hands back and asks the store for the claim at it. A fold that renumbered
/// differently is still correct here, and a fix that pointed every claim at
/// the survivor's newest row is not.
///
/// **The pair is in the same read**: a pointer that was already right stays
/// exactly where it was, and a claim that rests on nothing still rests on
/// nothing. Without them, rewriting every pointer to the survivor would pass.
pub async fn a_fold_carries_the_lineage_that_points_at_what_it_moved(store: &LogMemory) {
    let folded = EntityId::person("person:contract-quagmire");
    let survivor = EntityId::person("person:contract-towelie");
    let onlooker = EntityId::person("person:contract-gene");
    for (id, name) in [
        (&folded, "Contract Quagmire"),
        (&survivor, "Contract Towelie"),
        (&onlooker, "Contract Gene"),
    ] {
        add(store, NewEntity::new(id.clone(), name, "contract-fixture")).await;
    }

    // The claim the fold will move, and one on the survivor that it will
    // not: the second is what makes the pair possible.
    let moves = capture(
        store,
        NewFact::about(
            folded.clone(),
            "the ferry left from the north pier",
            date(2026, 6, 1),
        ),
    )
    .await;
    let stays = capture(
        store,
        NewFact::about(
            survivor.clone(),
            "the bridge is shut on Sundays",
            date(2026, 6, 1),
        ),
    )
    .await;

    // Three claims on a third thing, which the fold does not touch at all:
    // one resting on the claim that moves, one on the claim that stays, one
    // resting on nothing.
    let built = capture(
        store,
        NewFact {
            derived_from: Some(moves.address()),
            ..NewFact::about(
                onlooker.clone(),
                "so the crossing got longer",
                date(2026, 6, 2),
            )
        },
    )
    .await;
    let steady = capture(
        store,
        NewFact {
            derived_from: Some(stays.address()),
            ..NewFact::about(
                onlooker.clone(),
                "so Sunday is the slow day",
                date(2026, 6, 2),
            )
        },
    )
    .await;
    let alone = capture(
        store,
        NewFact::about(
            onlooker.clone(),
            "the timetable is on the wall",
            date(2026, 6, 2),
        ),
    )
    .await;

    // **Stated as an assertion before the fold**, so a red below is the
    // fold's doing and not a fixture that never resolved in the first place.
    let source_was = stays.address();
    assert!(
        claim_at(store, &moves.address()).await.is_some(),
        "the lineage did not resolve before the fold, so this case is about the fixture",
    );

    store
        .merge(
            &folded,
            &survivor,
            Some("one person, filed twice"),
            date(2026, 6, 3),
            &other_caller(),
            None,
        )
        .await
        .expect("the fold lands");

    let after = store
        .recall(&onlooker)
        .await
        .expect("the onlooker still reads");
    let held = |id: &FactId| {
        after
            .iter()
            .find(|f| &f.id == id)
            .unwrap_or_else(|| panic!("the fold lost a claim it never touched (id {id})"))
            .clone()
    };

    // 🚨 **The pointer at the moved claim resolves.**
    let carried = held(&built.id)
        .derived_from
        .expect("the fold dropped the lineage instead of moving it");
    let source = claim_at(store, &carried).await.unwrap_or_else(|| {
        panic!(
            "a claim's lineage names {carried}, where no claim is: the fold moved what it \
             pointed at and left the pointer behind",
        )
    });
    assert_eq!(
        source.content, moves.content,
        "the lineage resolves, but to some other claim than the one it was built on",
    );

    // **The pair, in the same read.** A pointer that was already right is
    // left alone, and a claim resting on nothing still rests on nothing —
    // so a fold that aimed every pointer at the survivor fails here.
    let untouched = held(&steady.id)
        .derived_from
        .expect("a lineage the fold had no business touching was dropped");
    assert_eq!(
        untouched, source_was,
        "a lineage that already resolved was rewritten by a fold that did not move it",
    );
    assert_eq!(
        claim_at(store, &untouched).await.map(|f| f.content),
        Some(stays.content.clone()),
        "…and it no longer resolves to the claim it always named",
    );
    assert_eq!(
        held(&alone.id).derived_from,
        None,
        "a claim that rests on nothing was given a lineage by a fold",
    );

    // **And the same pointer read through the chain**, which is the other
    // reader that can see one. A store that fixed the served claim and not
    // its writes would answer these two differently.
    let chain = store
        .claim_history(&built.address())
        .await
        .expect("the chain reads");
    let newest = chain.last().expect("a claim has at least one write");
    let written = newest
        .derived_from
        .clone()
        .expect("the newest write dropped the lineage the claim still carries");
    assert!(
        claim_at(store, &written).await.is_some(),
        "the chain says a claim was built on {written}, where no claim is",
    );
}

/// **A survivor renamed after a fold is renamed without an override, and the
/// folded thing goes on saying where it went.** The folded side's name is carried
/// onto the survivor, so the survivor's own earlier selves are not other things:
/// the rename is screened against everything else only. And the forwarding row
/// names the survivor by the handle it wears now, however often it was renamed.
///
/// The pair of the first half is a rename that nears a thing that really is
/// another's, which is blocked still.
pub async fn a_survivor_renamed_after_a_fold_is_not_a_near_miss_of_its_folded_side(
    store: &LogMemory,
) {
    let folded = EntityId::person("person:contract-survives-first");
    let survivor = EntityId::person("person:contract-survives-second");
    let other = EntityId::person("person:contract-survives-other");
    let renamed = EntityId::person("person:contract-survives-first-heir");
    let renamed_again = EntityId::person("person:contract-survives-ordinal");
    for (id, name) in [
        (&folded, "Survives First"),
        (&survivor, "Survives Second"),
        (&other, "Survives Other"),
    ] {
        add(store, NewEntity::new(id.clone(), name, "contract-fixture")).await;
    }
    store
        .merge(&folded, &survivor, None, date(2026, 9, 2), &survivor, None)
        .await
        .expect("the fold lands");

    // **Without an override.** The survivor now carries the folded side's name,
    // and the forwarding row still wears it.
    let landed = store
        .rename_entity(
            &survivor,
            &renamed,
            None,
            date(2026, 9, 3),
            crate::memory::Override::none(),
            None,
        )
        .await
        .expect("the rename answers");
    assert!(
        matches!(landed, Guarded::Written(_)),
        "a survivor's own earlier self is not a near miss: {landed:?}",
    );

    // **The forwarding row names the survivor as it is called now**, after one
    // rename and after another.
    let said = |handle: &EntityId| {
        let handle = handle.clone();
        async move {
            store
                .list_entities(None)
                .await
                .expect("the listing answers")
                .into_iter()
                .find(|e| e.id == handle)
                .and_then(|e| e.merged_into)
        }
    };
    assert_eq!(said(&folded).await, Some(renamed.clone()));
    let refused = store
        .rename_entity(
            &folded,
            &folded,
            None,
            date(2026, 9, 5),
            crate::memory::Override::none(),
            None,
        )
        .await
        .expect_err("a forwarding row is not renamed");
    let MemoryError::AlreadyMerged { into, .. } = &refused else {
        panic!("expected AlreadyMerged, got {refused:?}");
    };
    assert_eq!(
        into,
        renamed.as_str(),
        "the refusal serves the current handle"
    );
    // **The paired negative**: a rename that nears another thing is blocked.
    let near = EntityId::person("person:contract-survives-other-later");
    let blocked = store
        .rename_entity(
            &renamed,
            &near,
            None,
            date(2026, 9, 4),
            crate::memory::Override::none(),
            None,
        )
        .await
        .expect("the rename answers");
    let Guarded::Blocked { candidates, .. } = &blocked else {
        panic!("a near miss of another thing is still blocked: {blocked:?}");
    };
    assert!(
        candidates.iter().any(|c| c.handle == other),
        "the candidate is the other thing: {candidates:?}",
    );
    assert!(
        candidates.iter().all(|c| c.handle != folded),
        "the survivor's own earlier self is no candidate: {candidates:?}",
    );

    let again = store
        .rename_entity(
            &renamed,
            &renamed_again,
            None,
            date(2026, 9, 6),
            crate::memory::Override::none(),
            None,
        )
        .await
        .expect("the rename answers");
    assert!(matches!(again, Guarded::Written(_)), "{again:?}");
    assert_eq!(said(&folded).await, Some(renamed_again.clone()));
}

/// 🚨 **A fold's raw-handle sweep matches the folded side's CURRENT handle
/// only — it never chases a handle the folded side answered to before a
/// rename — so a pointer written under an earlier spelling stays one hop
/// short of the survivor.**
///
/// A rename rewrites nothing (rule 243): a child's `parent`, an edge's
/// `object` and a record's `refs` entry keep whatever handle was current
/// when they were written. `merge` already repoints these for the handle
/// it was given — this proves it also repoints a pointer wearing a FORMER
/// handle of the folded side.
///
/// **Paired, and not optional**: the same three pointers, drawn again
/// after the rename so they already wear the current handle. A fix that
/// only chased former handles and stopped sweeping the direct case would
/// pass the first half of this case and fail the second.
pub async fn a_fold_repoints_a_pointer_wearing_a_former_handle_of_the_folded_side(
    store: &LogMemory,
) {
    let before = EntityId::person("person:contract-fold-rename-before");
    let after = EntityId::person("person:contract-fold-rename-after");
    let survivor = EntityId::person("person:contract-fold-rename-survivor");
    let onlooker = EntityId::person("person:contract-fold-rename-onlooker");
    add(
        store,
        NewEntity::new(before.clone(), "Fold Rename Before", "contract-fixture"),
    )
    .await;
    add(
        store,
        NewEntity::new(survivor.clone(), "Fold Rename Survivor", "contract-fixture"),
    )
    .await;
    add(
        store,
        NewEntity::new(onlooker.clone(), "Fold Rename Onlooker", "contract-fixture"),
    )
    .await;

    // A child parented, and an edge and a ref drawn, all at the folded
    // side's handle BEFORE it is renamed — the pointer this case is about.
    let child_former = EntityId("thing:contract-fold-rename-child-former".into());
    add(
        store,
        NewEntity {
            parent: Some(before.clone()),
            ..NewEntity::new(
                child_former.clone(),
                "Fold Rename Child Former",
                "contract-fixture",
            )
        },
    )
    .await;
    let edge_former = capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, before.clone())),
            refs: vec![before.clone()],
            ..NewFact::about(
                onlooker.clone(),
                "drawn before the rename",
                date(2026, 7, 1),
            )
        },
    )
    .await;

    store
        .rename_entity(
            &before,
            &after,
            None,
            date(2026, 7, 2),
            crate::memory::Override::none(),
            None,
        )
        .await
        .expect("the rename lands")
        .written()
        .expect("nothing collides with the destination");

    // The paired half: the same three pointers, drawn AFTER the rename,
    // already wearing the current handle.
    let child_current = EntityId("thing:contract-fold-rename-child-current".into());
    add(
        store,
        NewEntity {
            parent: Some(after.clone()),
            ..NewEntity::new(
                child_current.clone(),
                "Fold Rename Child Current",
                "contract-fixture",
            )
        },
    )
    .await;
    let edge_current = capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, after.clone())),
            refs: vec![after.clone()],
            ..NewFact::about(onlooker.clone(), "drawn after the rename", date(2026, 7, 3))
        },
    )
    .await;

    store
        .merge(
            &after,
            &survivor,
            None,
            date(2026, 7, 4),
            &other_caller(),
            None,
        )
        .await
        .expect("the fold lands");

    // **`parent`**: both children are under the survivor, whichever
    // handle their pointer was written under.
    let kids = store
        .children(&survivor)
        .await
        .expect("children reads under the survivor");
    assert!(
        kids.contains(&child_former),
        "a child parented on a FORMER handle of the folded side did not follow the \
         fold: {kids:?}",
    );
    assert!(
        kids.contains(&child_current),
        "a child parented on the folded side's CURRENT handle did not follow the \
         fold: {kids:?}",
    );

    // **`edge.object` and `refs`**: read back off the onlooker, both must
    // now name the survivor directly.
    let held = store
        .recall(&onlooker)
        .await
        .expect("the onlooker still reads");
    let fact = |id: &FactId| {
        held.iter()
            .find(|f| &f.id == id)
            .unwrap_or_else(|| panic!("the fold lost a claim it never touched (id {id})"))
    };
    let former_fact = fact(&edge_former.id);
    assert_eq!(
        former_fact.edge.as_ref().map(|e| &e.object),
        Some(&survivor),
        "an edge drawn at a FORMER handle of the folded side did not follow the fold: \
         {former_fact:?}",
    );
    assert!(
        former_fact.refs.contains(&survivor),
        "a ref naming a FORMER handle of the folded side did not follow the fold: \
         {former_fact:?}",
    );
    let current_fact = fact(&edge_current.id);
    assert_eq!(
        current_fact.edge.as_ref().map(|e| &e.object),
        Some(&survivor),
        "an edge drawn at the folded side's CURRENT handle did not follow the fold: \
         {current_fact:?}",
    );
    assert!(
        current_fact.refs.contains(&survivor),
        "a ref naming the folded side's CURRENT handle did not follow the fold: \
         {current_fact:?}",
    );
}

/// What a thing HOLDS under one key, read the way a caller reads it: the
/// folded value off a walk's own object, and the entities that same key
/// reaches when it is walked by its name from the thing.
async fn held_and_walked(
    store: &LogMemory,
    holder: &EntityId,
    key: &str,
) -> (Option<String>, Vec<EntityId>) {
    let walked = graph::walk(
        &crate::memory::testing::reads_of(store),
        &[],
        &graph::GraphQuery {
            select: graph::Selection {
                subject: Some(holder.clone()),
                ..graph::Selection::default()
            },
            include: graph::Include {
                facts: false,
                prose: false,
                stood_for: false,
                counted: false,
                status: None,
            },
            follow: Some(graph::Follow {
                along: graph::Along::Relation(key.to_string()),
                direction: Some(graph::Direction::Out),
                ..graph::Follow::hop()
            }),
            history: None,
            masked: Default::default(),
        },
    )
    .await
    .expect("the holder walks by its reference key")
    .objects;
    let root = walked.first().expect("the holder is the root of the walk");
    (
        root.fields.get(key).cloned(),
        root.connected.iter().map(|c| c.entity.id.clone()).collect(),
    )
}

/// 🚨 **A field that names the folded side follows the fold to the survivor.**
///
/// A field whose value is a handle is a link (rule 374), stored as the
/// target's permanent id. `merge` repoints edges, refs and parents; a third
/// thing's reference key that named the duplicate must now name the survivor,
/// both in the value a read folds and in the walk by the key's name. A
/// reference that names the duplicate afterwards is a link to a husk.
///
/// **Paired**: a holder pointing at an unrelated thing keeps its value, and
/// a merge where nothing points at the duplicate changes no holder.
pub async fn a_fold_repoints_a_reference_field_naming_the_folded_side(store: &LogMemory) {
    store
        .declare_type(
            DeclaredType::new(
                "contract-fieldlink-pointing",
                vec![Field::required(
                    "contract_fieldlink_points_at",
                    ValueType::Reference,
                )],
            ),
            None,
        )
        .await
        .expect("the declaration lands");
    let key = "contract_fieldlink_points_at";
    let survivor = EntityId("thing:contract-fieldlink-survivor".into());
    let duplicate = EntityId("thing:contract-fieldlink-duplicate".into());
    let other = EntityId("thing:contract-fieldlink-other".into());
    let holder = EntityId::person("person:contract-fieldlink-holder");
    let bystander = EntityId::person("person:contract-fieldlink-bystander");
    for (id, name) in [
        (&survivor, "Fieldlink Survivor"),
        (&duplicate, "Fieldlink Duplicate"),
        (&other, "Fieldlink Other"),
        (&holder, "Fieldlink Holder"),
        (&bystander, "Fieldlink Bystander"),
    ] {
        add(store, NewEntity::new(id.clone(), name, "contract-fixture")).await;
    }
    let pointing_at = |target: &EntityId| -> std::collections::BTreeMap<String, String> {
        [(key.to_string(), target.to_string())]
            .into_iter()
            .collect()
    };
    capture(
        store,
        state(NewFact {
            fields: pointing_at(&duplicate),
            ..NewFact::about(holder.clone(), "points at the duplicate", date(2026, 9, 1))
        }),
    )
    .await;
    capture(
        store,
        state(NewFact {
            fields: pointing_at(&other),
            ..NewFact::about(bystander.clone(), "points at another", date(2026, 9, 1))
        }),
    )
    .await;

    // **Before the fold the link is on the duplicate**, so the survivor
    // below is the fold's doing and not the fixture's.
    let (before, walked) = held_and_walked(store, &holder, key).await;
    assert_eq!(
        before.as_deref(),
        Some(duplicate.as_str()),
        "the fixture did not point at the duplicate, so the fold proves nothing",
    );
    assert_eq!(walked, vec![duplicate.clone()]);

    store
        .merge(
            &duplicate,
            &survivor,
            None,
            date(2026, 9, 2),
            &other_caller(),
            None,
        )
        .await
        .expect("the fold lands");

    let (held, walked) = held_and_walked(store, &holder, key).await;
    assert_eq!(
        held.as_deref(),
        Some(survivor.as_str()),
        "a field naming the folded side still names it after the fold",
    );
    assert_eq!(
        walked,
        vec![survivor.clone()],
        "walking the key by name from the holder does not reach the survivor",
    );
    let pointing_here = |target: EntityId| async move {
        store
            .referring_to(&target)
            .await
            .expect("a store answers who points here")
            .iter()
            .map(|fact| fact.subject.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(pointing_here(survivor.clone()).await, vec![holder.clone()]);
    // The merge's own account names what it folded, so the folded side is
    // still pointed at by the survivor's account — and by nothing the holder
    // wrote.
    assert!(
        !pointing_here(duplicate.clone()).await.contains(&holder),
        "the holder's record still points at the folded side",
    );

    // **The pair**: a link at some other thing did not move.
    let (kept, walked) = held_and_walked(store, &bystander, key).await;
    assert_eq!(kept.as_deref(), Some(other.as_str()));
    assert_eq!(walked, vec![other.clone()]);
}

/// 🚨 **A list of references keeps its order through a fold, and names the
/// survivor once.**
///
/// A list that held the folded side in the middle holds the survivor in the
/// same place. A list that held BOTH sides holds the survivor once, at the place
/// the first of them had. **Paired** with a list that names neither, which comes
/// through unchanged.
pub async fn a_fold_repoints_a_list_of_references_and_names_the_survivor_once(store: &LogMemory) {
    store
        .declare_type(
            DeclaredType::new(
                "contract-fieldlink-listing",
                vec![Field::listing(
                    "contract_fieldlink_list_points_at",
                    ValueType::Reference,
                )],
            ),
            None,
        )
        .await
        .expect("the declaration lands");
    let key = "contract_fieldlink_list_points_at";
    let survivor = EntityId("thing:contract-relinked-keeper".into());
    let duplicate = EntityId("thing:contract-relinked-spare".into());
    let first = EntityId("thing:contract-relinked-first".into());
    let last = EntityId("thing:contract-relinked-last".into());
    let middle = EntityId::person("person:contract-relinked-middle");
    let both = EntityId::person("person:contract-relinked-both");
    let neither = EntityId::person("person:contract-relinked-neither");
    for (id, name) in [
        (&survivor, "Relinked Survivor"),
        (&duplicate, "Relinked Duplicate"),
        (&first, "Relinked First"),
        (&last, "Relinked Last"),
        (&middle, "Relinked Middle"),
        (&both, "Relinked Both"),
        (&neither, "Relinked Neither"),
    ] {
        add(store, NewEntity::new(id.clone(), name, "contract-fixture")).await;
    }
    let listing = |targets: &[&EntityId]| -> std::collections::BTreeMap<String, String> {
        [(
            key.to_string(),
            targets
                .iter()
                .map(|target| target.to_string())
                .collect::<Vec<_>>()
                .join(", "),
        )]
        .into_iter()
        .collect()
    };
    for (holder, targets) in [
        (&middle, vec![&first, &duplicate, &last]),
        (&both, vec![&duplicate, &first, &survivor]),
        (&neither, vec![&first, &last]),
    ] {
        capture(
            store,
            state(NewFact {
                fields: listing(&targets),
                ..NewFact::about(holder.clone(), "lists some of them", date(2026, 9, 1))
            }),
        )
        .await;
    }

    store
        .merge(
            &duplicate,
            &survivor,
            None,
            date(2026, 9, 2),
            &other_caller(),
            None,
        )
        .await
        .expect("the fold lands");

    let expected = |targets: &[&EntityId]| {
        targets
            .iter()
            .map(|target| target.to_string())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let (held, walked) = held_and_walked(store, &middle, key).await;
    assert_eq!(
        held.as_deref(),
        Some(expected(&[&first, &survivor, &last]).as_str()),
        "the survivor does not stand where the folded side stood",
    );
    assert_eq!(walked.len(), 3, "the walk reaches {walked:?}");
    assert!(walked.contains(&survivor) && !walked.contains(&duplicate));
    let (held, walked) = held_and_walked(store, &both, key).await;
    assert_eq!(
        held.as_deref(),
        Some(expected(&[&survivor, &first]).as_str()),
        "a list naming both sides names the survivor once, where the first of them stood",
    );
    assert_eq!(walked.len(), 2, "the walk reaches {walked:?}");
    let (held, _) = held_and_walked(store, &neither, key).await;
    assert_eq!(
        held.as_deref(),
        Some(expected(&[&first, &last]).as_str()),
        "a list naming neither side changed",
    );
}

/// **A session-kind handle is refused by `add_entity`, never written.**
///
/// `validate_write_subject` already refuses a memory write onto a session's
/// handle at six other call sites — this is the seventh, and the one that
/// stops the row from existing in the first place. Without it, a session-kind
/// entity `add_entity` creates is permanently inert the moment it lands: every
/// gated verb refuses to touch it again, and it is indistinguishable in the
/// store from a genuine session except by trying to write to it.
pub async fn add_entity_refuses_a_session_kind_handle(store: &LogMemory) {
    let attempted = EntityId("session:contract-add-entity-session-gap".into());
    let err = store
        .add_entity(NewEntity::new(
            attempted.clone(),
            "Contract Session Gap",
            "contract-fixture",
        ))
        .await
        .expect_err("a session-kind handle must be refused by add_entity, not written");
    assert!(
        matches!(&err, MemoryError::InvalidSubject(message) if message.contains("session")),
        "expected InvalidSubject naming the session, got {err:?}",
    );
}

/// **A usage handle is refused by `add_entity`, never written.**
///
/// A week of usage is computed from run history at the read and held in no
/// store, so a stored row at its handle would shadow nothing and could never be
/// changed. The refusal names the read.
pub async fn add_entity_refuses_a_usage_kind_handle(store: &LogMemory) {
    let attempted = EntityId("usage:contract-add-entity-usage-gap".into());
    let err = store
        .add_entity(NewEntity::new(
            attempted.clone(),
            "Contract Usage Gap",
            "contract-fixture",
        ))
        .await
        .expect_err("a usage handle must be refused by add_entity, not written");
    assert!(
        matches!(&err, MemoryError::WeekOfUsageWritten(_)) && err.to_string().contains("recall"),
        "expected WeekOfUsageWritten naming the read, got {err:?}",
    );
}

/// **A session-kind handle is refused on either side of a merge.**
///
/// `merge` moves rows directly rather than through `capture`, so it never
/// passed through the gate the other six call sites share. The check runs
/// before either side's existence is resolved — a fold naming a session is
/// wrong by its kind alone, whether or not a row for that handle exists.
pub async fn merge_refuses_a_session_kind_handle_on_either_side(store: &LogMemory) {
    let ordinary = add(
        store,
        NewEntity::new(
            EntityId::person("person:contract-merge-session-gap-ordinary"),
            "Contract Merge Session Gap Ordinary",
            "contract-fixture",
        ),
    )
    .await;
    let session = EntityId("session:contract-merge-session-gap".into());

    let folded_err = store
        .merge(
            &session,
            &ordinary.id,
            None,
            date(2026, 5, 3),
            &other_caller(),
            None,
        )
        .await
        .expect_err("a session named as the folded side must be refused, not merged away");
    assert!(
        matches!(&folded_err, MemoryError::InvalidSubject(message) if message.contains("session")),
        "expected InvalidSubject naming the session on the folded side, got {folded_err:?}",
    );

    let survivor_err = store
        .merge(
            &ordinary.id,
            &session,
            None,
            date(2026, 5, 3),
            &other_caller(),
            None,
        )
        .await
        .expect_err("a session named as the survivor must be refused, not written into");
    assert!(
        matches!(&survivor_err, MemoryError::InvalidSubject(message) if message.contains("session")),
        "expected InvalidSubject naming the session on the survivor side, got {survivor_err:?}",
    );
}

/// **A merge brings the duplicate's thoughts into the survivor's room, and
/// the room and the body cap hold against them as they hold against a
/// capture.** A refusal moves nothing, the room rides on it, and a thought
/// that arrives is judged against the survivor's own cap. The positive halves
/// sit beside each: a room with space and a thought exactly at the cap land.
pub async fn a_merge_that_would_overfill_a_room_or_a_body_cap_is_refused(store: &LogMemory) {
    let bot = EntityId("bot:contract-merge-room".into());
    let gutter = EntityId("thing:the-gutter".into());
    let needle = EntityId("thing:the-air-filter".into());
    let jukebox = EntityId("thing:contract-merge-room-dup".into());
    let kettle = EntityId("thing:contract-merge-cap-dup".into());
    for handle in [&bot, &gutter, &needle, &jukebox, &kettle] {
        ensure(store, handle).await;
    }
    let thought = |home: &EntityId, content: &str, object: &EntityId| NewFact {
        edge: Some(Edge::new(EdgeShape::Connection, object.clone())),
        ..NewFact::about(home.clone(), content, date(2026, 10, 1))
    };
    capture(
        store,
        state(NewFact {
            fields: [(THOUGHT_CAPACITY.to_string(), "1".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(bot.clone(), "capacity is one", date(2026, 10, 1))
        }),
    )
    .await;
    let held = capture(store, thought(&bot, "the gutter wants clearing", &gutter)).await;
    capture(
        store,
        thought(&jukebox, "the jukebox needs a needle", &needle),
    )
    .await;

    let refused = store
        .merge(
            &jukebox,
            &bot,
            None,
            date(2026, 10, 2),
            &other_caller(),
            None,
        )
        .await
        .expect_err("a merge that overfills the room must be refused, not landed");
    match refused {
        MemoryError::MergeOverfillsRoom {
            subject,
            live,
            capacity,
            incoming,
            room,
        } => {
            assert_eq!(
                (subject, live, capacity, incoming),
                (bot.to_string(), 1, 1, 1),
                "the refusal must say what the room holds and what arrives"
            );
            assert_eq!(
                room.iter().map(Fact::address).collect::<Vec<_>>(),
                [held.address()],
                "the room rides on the refusal, under the handle the caller used"
            );
        }
        other => panic!("expected MergeOverfillsRoom, got {other:?}"),
    }
    // **Nothing moved**, and the duplicate is still a thing of its own.
    let on_bot = store.recall(&bot).await.expect("the survivor reads");
    assert!(
        !on_bot.iter().any(|f| f.content.contains("jukebox")),
        "the refused merge moved a thought onto the survivor: {on_bot:?}"
    );
    let on_duplicate = store.recall(&jukebox).await.expect("the duplicate reads");
    assert!(
        on_duplicate.iter().any(|f| f.content.contains("jukebox")),
        "the refused merge took the thought off the duplicate: {on_duplicate:?}"
    );

    // A room with space takes the same merge.
    edit(
        store,
        &held.address(),
        FactPatch {
            status: Some(FactStatus::Archived),
            details: Some("no longer earns its slot".into()),
            ..FactPatch::default()
        },
    )
    .await;
    store
        .merge(
            &jukebox,
            &bot,
            None,
            date(2026, 10, 3),
            &other_caller(),
            None,
        )
        .await
        .expect("with one slot free the same merge lands");

    // **The body cap, at its own boundary.** The survivor's cap is five, so a
    // thought of six is refused and names where it is now; one of five lands.
    let narrow = EntityId("bot:contract-merge-cap".into());
    ensure(store, &narrow).await;
    capture(
        store,
        state(NewFact {
            fields: [(THOUGHT_BODY_CAP.to_string(), "5".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(narrow.clone(), "cap is five", date(2026, 10, 4))
        }),
    )
    .await;
    let long = capture(store, thought(&kettle, "abcdef", &needle)).await;
    let refused = store
        .merge(
            &kettle,
            &narrow,
            None,
            date(2026, 10, 5),
            &other_caller(),
            None,
        )
        .await
        .expect_err("a merge that lands a thought over the cap must be refused");
    match refused {
        MemoryError::MergeThoughtTooLong {
            subject,
            thought,
            len,
            cap,
        } => {
            assert_eq!(
                (subject, thought, len, cap),
                (narrow.to_string(), long.address().to_string(), 6, 5),
                "the refusal must name the thought where it is now"
            );
        }
        other => panic!("expected MergeThoughtTooLong, got {other:?}"),
    }
    let fits = EntityId("thing:contract-merge-cap-fits".into());
    ensure(store, &fits).await;
    capture(store, thought(&fits, "abcde", &needle)).await;
    store
        .merge(
            &fits,
            &narrow,
            None,
            date(2026, 10, 6),
            &other_caller(),
            None,
        )
        .await
        .expect("a thought exactly at the cap lands");
}

/// **Testimony is rewritten in place only by the session that wrote it.**
///
/// A rewrite of testimony by any other session, or of testimony with no
/// recorded session, is refused with the route: the words are the operator's and
/// a run that restated the word `testimony` must not rewrite them. The
/// session that brought the claim in is the one of its FIRST write, so another
/// session's field edit does not make it the owner. Only testimony is
/// protected: an inference is rewritten by any session, and still has to say how
/// the new words are known, while the session that wrote a claim keeps its
/// provenance without saying it. Promotion to testimony stays gated.
pub async fn a_rewrite_of_testimony_belongs_to_the_session_that_wrote_it(store: &LogMemory) {
    let subject = EntityId::person("person:contract-session-rewrite");
    add(
        store,
        NewEntity::new(subject.clone(), "Session Rewrite", "contract-fixture"),
    )
    .await;
    // A key that only describes its record, which any session may set.
    store
        .declare_type(
            crate::memory::types::DeclaredType::shipped(
                "contract-session-label",
                vec![crate::memory::types::Field::describing("label")],
            ),
            None,
        )
        .await
        .expect("a describing key is declared");
    let written_in = |session: &str, provenance: Provenance, words: &str| NewFact {
        provenance,
        session: Some(session.to_string()),
        ..NewFact::about(subject.clone(), words, date(2026, 7, 1))
    };
    let said = capture(
        store,
        written_in("session-a", Provenance::Testimony, "prefers tea"),
    )
    .await;
    let guessed = capture(
        store,
        written_in("session-a", Provenance::Inference, "rides a bicycle"),
    )
    .await;
    let unrecorded = capture(
        store,
        NewFact {
            provenance: Provenance::Testimony,
            ..NewFact::about(subject.clone(), "owns a ferret", date(2026, 7, 1))
        },
    )
    .await;
    let rewrite = |session: Option<&str>, words: &str, provenance: Option<Provenance>| FactPatch {
        content: Some(words.to_string()),
        provenance,
        session: session.map(str::to_string),
        ..Default::default()
    };
    let refused = |outcome: Result<Guarded<Fact>, MemoryError>| {
        assert!(
            matches!(outcome, Err(MemoryError::TestimonyRewritten { .. })),
            "the rewrite is refused with the route: {:?}",
            outcome.map(|_| ()),
        );
    };

    // Another session's rewrite is refused, whatever provenance it restates.
    refused(
        store
            .update_fact(
                &said.address(),
                rewrite(
                    Some("session-b"),
                    "prefers coffee",
                    Some(Provenance::Testimony),
                ),
                &other_caller(),
            )
            .await,
    );
    refused(
        store
            .update_fact(
                &said.address(),
                rewrite(
                    Some("session-b"),
                    "prefers coffee",
                    Some(Provenance::Inference),
                ),
                &other_caller(),
            )
            .await,
    );
    // A session no run is in, and a claim no session wrote, are refused too.
    refused(
        store
            .update_fact(
                &said.address(),
                rewrite(None, "prefers coffee", Some(Provenance::Testimony)),
                &other_caller(),
            )
            .await,
    );
    refused(
        store
            .update_fact(
                &unrecorded.address(),
                rewrite(Some("session-a"), "owns a cat", Some(Provenance::Testimony)),
                &other_caller(),
            )
            .await,
    );
    assert_eq!(
        read_back(store, &subject, &said.id).await.content,
        "prefers tea",
        "a refused rewrite leaves the words as they were",
    );

    // **Another session's edit does not make it the owner.** What it may edit is
    // what describes the record: a value field is the operator's, and is held
    // in the case beneath this one.
    store
        .update_fact(
            &said.address(),
            FactPatch {
                fields: [("label".to_string(), "a note on the drink".to_string())]
                    .into_iter()
                    .collect(),
                session: Some("session-b".to_string()),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect("a describing key is not a rewrite of the operator's words")
        .written()
        .expect("nothing blocks it");
    refused(
        store
            .update_fact(
                &said.address(),
                rewrite(
                    Some("session-b"),
                    "prefers coffee",
                    Some(Provenance::Testimony),
                ),
                &other_caller(),
            )
            .await,
    );

    // The session that wrote it rewrites it, and keeps what it is without
    // saying so.
    let kept = store
        .update_fact(
            &said.address(),
            rewrite(Some("session-a"), "prefers green tea", None),
            &other_caller(),
        )
        .await
        .expect("the writing session may rewrite its own claim")
        .written()
        .expect("nothing blocks it");
    assert_eq!(kept.provenance, Provenance::Testimony, "kept, not demoted");
    assert_eq!(
        read_back(store, &subject, &said.id).await.content,
        "prefers green tea",
    );

    // **An inference is not protected**: any session rewrites it, and it stays an
    // inference when the session that did not write it names no provenance.
    let unsaid = store
        .update_fact(
            &guessed.address(),
            rewrite(Some("session-b"), "rides a tricycle", None),
            &other_caller(),
        )
        .await
        .expect("a session that did not write it keeps it an inference")
        .written()
        .expect("nothing blocks it");
    assert_eq!(unsaid.provenance, Provenance::Inference, "{unsaid:?}");
    store
        .update_fact(
            &guessed.address(),
            rewrite(
                Some("session-b"),
                "rides a tricycle",
                Some(Provenance::Inference),
            ),
            &other_caller(),
        )
        .await
        .expect("another session rewrites an inference")
        .written()
        .expect("nothing blocks it");
    let own_inference = store
        .update_fact(
            &guessed.address(),
            rewrite(Some("session-a"), "rides a unicycle", None),
            &other_caller(),
        )
        .await
        .expect("the writing session keeps an inference's provenance too")
        .written()
        .expect("nothing blocks it");
    assert_eq!(own_inference.provenance, Provenance::Inference);

    // **Promotion to testimony is still gated**, for the session that wrote it.
    let promote = store
        .update_fact(
            &guessed.address(),
            rewrite(
                Some("session-a"),
                "rides a bicycle",
                Some(Provenance::Testimony),
            ),
            &other_caller(),
        )
        .await
        .expect_err("a promotion needs the operator's word");
    assert!(
        matches!(promote, MemoryError::UnconfirmedPromotion),
        "{promote:?}",
    );
}

/// **A resend of a field that holds a handle is a resend too.** A store keeps the
/// permanent id of what a field points at, and a session sends the handle. The
/// rule that another session's resend of unchanged values is not a rewrite has to
/// compare the two as the same value, or it holds for text and fails for every
/// field that links to a thing.
pub async fn a_resend_of_a_handle_valued_field_on_another_sessions_testimony_is_not_a_rewrite(
    store: &LogMemory,
) {
    let subject = EntityId::person("person:contract-resent-link");
    let target = EntityId::person("person:contract-resent-target");
    for (id, name) in [(&subject, "Resent Link"), (&target, "Resent Target")] {
        add(store, NewEntity::new(id.clone(), name, "contract-fixture")).await;
    }
    let said = capture(
        store,
        NewFact {
            provenance: Provenance::Testimony,
            session: Some("session-a".to_string()),
            fields: [("keeps_with".to_string(), target.to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(subject.clone(), "keeps with a friend", date(2026, 7, 1))
        },
    )
    .await;
    store
        .update_fact(
            &said.address(),
            FactPatch {
                fields: [("keeps_with".to_string(), target.to_string())]
                    .into_iter()
                    .collect(),
                session: Some("session-b".to_string()),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect("a resend of the handle a field holds is not a rewrite")
        .written()
        .expect("nothing blocks it");
}

/// **A testimony claim's value fields are the session's that wrote it, as its
/// words are.**
///
/// Another session cannot set a key, change one or take one off a testimony
/// claim, in the claim's own fields or in its setting bag, and a claim no
/// session wrote is refused the same way. The session that wrote it does all
/// three. **What only describes the record is anybody's**: a describing key
/// lands from any session, and so does archiving. Only testimony is protected: an
/// inference's fields are edited by any session. Every refusal sits beside the
/// same edit made where it is allowed.
pub async fn a_testimony_claims_value_fields_belong_to_the_session_that_wrote_it(
    store: &LogMemory,
) {
    let subject = EntityId::person("person:contract-testified-values");
    add(
        store,
        NewEntity::new(subject.clone(), "Testified Values", "contract-fixture"),
    )
    .await;
    // A key that only describes its record, which any session may set.
    store
        .declare_type(
            crate::memory::types::DeclaredType::shipped(
                "contract-testified-label",
                vec![crate::memory::types::Field::describing("label")],
            ),
            None,
        )
        .await
        .expect("a describing key is declared");
    let map = |pairs: &[(&str, &str)]| -> std::collections::BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect()
    };
    let claim = |session: Option<&str>, provenance: Provenance, words: &str| NewFact {
        provenance,
        session: session.map(str::to_string),
        fields: map(&[("mug", "blue")]),
        ..NewFact::about(subject.clone(), words, date(2026, 7, 1))
    };
    let said = capture(
        store,
        claim(Some("session-a"), Provenance::Testimony, "prefers tea"),
    )
    .await;
    let setting = capture(
        store,
        NewFact {
            provenance: Provenance::Testimony,
            session: Some("session-a".to_string()),
            fields: map(&[("weight", "90")]),
            sets: ["weight".to_string()].into_iter().collect(),
            ..NewFact::about(subject.clone(), "weighs ninety", date(2026, 7, 1))
        },
    )
    .await;
    let unrecorded = capture(store, claim(None, Provenance::Testimony, "owns a ferret")).await;
    let guessed = capture(
        store,
        claim(Some("session-a"), Provenance::Inference, "rides a bicycle"),
    )
    .await;
    let edit = |session: Option<&str>, fields: &[(&str, &str)], clear: &[&str]| FactPatch {
        fields: map(fields),
        clear_fields: clear.iter().map(|key| key.to_string()).collect(),
        session: session.map(str::to_string),
        ..Default::default()
    };
    let refused = |outcome: Result<Guarded<Fact>, MemoryError>, what: &str| {
        assert!(
            matches!(outcome, Err(MemoryError::TestimonyRewritten { .. })),
            "{what}: refused with the route: {:?}",
            outcome.map(|_| ()),
        );
    };

    // ── a resend of what the claim already says is not a rewrite ────────────
    //
    // The words sent back as they stand and the fields with the values they hold,
    // beside a key that only describes the record, change nothing the operator
    // said, so another session's call lands. The same call with one value
    // different is the refusal below.
    store
        .update_fact(
            &said.address(),
            FactPatch {
                content: Some("prefers tea".to_string()),
                fields: map(&[("mug", "blue"), ("label", "resent")]),
                session: Some("session-b".to_string()),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect("a resend of the claim's own words and values is not a rewrite")
        .written()
        .expect("nothing blocks it");

    // ── another session: change, set and clear are all refused ──────────────
    refused(
        store
            .update_fact(
                &said.address(),
                edit(Some("session-b"), &[("mug", "red")], &[]),
                &other_caller(),
            )
            .await,
        "changing a field",
    );
    refused(
        store
            .update_fact(
                &said.address(),
                edit(Some("session-b"), &[("handle", "wooden")], &[]),
                &other_caller(),
            )
            .await,
        "setting a new field",
    );
    refused(
        store
            .update_fact(
                &said.address(),
                edit(Some("session-b"), &[], &["mug"]),
                &other_caller(),
            )
            .await,
        "taking a field off",
    );
    refused(
        store
            .update_fact(
                &setting.address(),
                FactPatch {
                    sets: ["weight".to_string()].into_iter().collect(),
                    ..edit(Some("session-b"), &[("weight", "95")], &[])
                },
                &other_caller(),
            )
            .await,
        "changing a setting",
    );
    refused(
        store
            .update_fact(
                &unrecorded.address(),
                edit(Some("session-a"), &[("mug", "red")], &[]),
                &other_caller(),
            )
            .await,
        "a claim no session wrote",
    );
    assert_eq!(
        read_back(store, &subject, &said.id).await.fields,
        map(&[("mug", "blue"), ("label", "resent")]),
        "a refused edit leaves the fields as they were",
    );

    // ── the session that wrote it does all three ────────────────────────────
    for patch in [
        edit(Some("session-a"), &[("mug", "red")], &[]),
        edit(Some("session-a"), &[("handle", "wooden")], &[]),
        edit(Some("session-a"), &[], &["handle"]),
    ] {
        store
            .update_fact(&said.address(), patch, &other_caller())
            .await
            .expect("the writing session edits its own claim's fields")
            .written()
            .expect("nothing blocks it");
    }
    assert_eq!(
        read_back(store, &subject, &said.id).await.fields,
        map(&[("mug", "red"), ("label", "resent")]),
    );

    // ── what only describes the record, and archiving, are anybody's ────────
    store
        .update_fact(
            &said.address(),
            edit(Some("session-b"), &[("label", "a note on the drink")], &[]),
            &other_caller(),
        )
        .await
        .expect("a describing key lands from another session")
        .written()
        .expect("nothing blocks it");
    store
        .update_fact(
            &said.address(),
            FactPatch {
                status: Some(FactStatus::Archived),
                session: Some("session-b".to_string()),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect("archiving is the route itself, and lands from another session")
        .written()
        .expect("nothing blocks it");

    // ── the due moment jojobot works out is not the operator's words ────────
    //
    // Finishing work takes it off with the status, from whatever session does.
    store
        .update_fact(
            &setting.address(),
            edit(Some("session-b"), &[], &["due_on"]),
            &other_caller(),
        )
        .await
        .expect("taking the computed due moment off is not a rewrite of the words")
        .written()
        .expect("nothing blocks it");

    // ── an inference is not protected ───────────────────────────────────────
    store
        .update_fact(
            &guessed.address(),
            edit(Some("session-b"), &[("mug", "green")], &[]),
            &other_caller(),
        )
        .await
        .expect("another session edits an inference's fields")
        .written()
        .expect("nothing blocks it");
}

/// **A caller who may not write a ceiling key is told so before it is told to
/// archive and capture.** The route a testimony refusal names ends at the key's
/// own refusal for such a caller, so the key answers first. A caller who may
/// write the key still meets the testimony refusal, and so does a caller who
/// edits a value key: each refusal sits beside the one it is not.
pub async fn a_ceiling_key_on_another_sessions_testimony_gets_the_key_refusal(store: &LogMemory) {
    let subject = EntityId("bot:contract-ceiling-order".into());
    add(
        store,
        NewEntity::new(subject.clone(), "Order Of Refusals", "contract-fixture"),
    )
    .await;
    let said = capture(
        store,
        NewFact {
            provenance: Provenance::Testimony,
            session: Some("session-a".to_string()),
            fields: [("mug".to_string(), "blue".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(subject.clone(), "keeps a mug", date(2026, 7, 1))
        },
    )
    .await;
    let edit = |key: &str, value: &str| FactPatch {
        fields: [(key.to_string(), value.to_string())].into_iter().collect(),
        session: Some("session-b".to_string()),
        ..Default::default()
    };

    // The bot a ceiling binds writes it on another session's testimony: the
    // key's refusal, which says who may write it.
    let outcome = store
        .update_fact(&said.address(), edit(RULE_SEATS, "9"), &subject)
        .await;
    assert!(
        matches!(&outcome, Err(MemoryError::KeyNotYours { key, .. }) if key == RULE_SEATS),
        "the key's refusal answers first: {:?}",
        outcome.map(|_| ()),
    );
    // A different identity may write the key, so the testimony rule is what is left.
    let outcome = store
        .update_fact(&said.address(), edit(RULE_SEATS, "9"), &other_caller())
        .await;
    assert!(
        matches!(&outcome, Err(MemoryError::TestimonyRewritten { .. })),
        "a caller the key licenses meets the testimony refusal: {:?}",
        outcome.map(|_| ()),
    );
    // A value key is no ceiling, so it is the testimony refusal for anybody.
    let outcome = store
        .update_fact(&said.address(), edit("mug", "red"), &subject)
        .await;
    assert!(
        matches!(&outcome, Err(MemoryError::TestimonyRewritten { .. })),
        "a value key meets the testimony refusal: {:?}",
        outcome.map(|_| ()),
    );
}

/// **A thing created with its first claim is made whole or not at all.**
///
/// Three halves, each against the others. The call that is allowed makes the
/// thing and writes the claim with its fields. A first claim whose field breaks
/// the kind's own rule refuses the whole call and leaves no thing behind. A
/// first claim whose field links to a handle nobody holds is blocked and leaves
/// no thing behind either. Without the last two this case passes on a store
/// that creates first and captures after, and leaves an empty thing whenever
/// the second step refuses.
pub async fn an_entity_created_with_a_first_claim_is_made_whole_or_not_at_all(store: &LogMemory) {
    // The kinds' keys, or a reference key holding no handle is a key nobody declared.
    let id = |handle: &str| EntityId(handle.to_string());
    let first_claim = |subject: &EntityId, fields: &[(&str, &str)]| {
        let mut fact = NewFact::about(subject.clone(), "the first claim", date(2026, 10, 7));
        fact.fields = fields
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect();
        fact.sets = fact.fields.keys().cloned().collect();
        fact
    };
    let listed = |handle: EntityId| async move {
        store
            .list_entities(None)
            .await
            .expect("the roster reads")
            .iter()
            .any(|entity| entity.id == handle)
    };

    // The call that is allowed makes the thing and its claim together.
    let whole = id("work:phi");
    let Guarded::Written((entity, fact)) = store
        .add_entity_with_first_claim(
            NewEntity::new(whole.clone(), "Phi", "contract-fixture"),
            first_claim(&whole, &[("status", "next")]),
        )
        .await
        .expect("creating a thing with its first claim is allowed")
    else {
        panic!("{whole} was expected to be written");
    };
    assert_eq!(entity.id, whole);
    assert_eq!(fact.subject, whole);
    assert_eq!(
        store.fields(&whole).await.expect("the fields read")["status"],
        "next",
        "the first claim's field is what the new thing holds",
    );
    assert_eq!(
        read_back(store, &whole, &fact.id).await.fields["status"],
        "next",
        "the first claim reads back with its field",
    );
    assert!(listed(whole).await, "the thing was made");

    // A field the kind refuses: the whole call is refused, nothing is made.
    let refused = id("work:sigma");
    store
        .add_entity_with_first_claim(
            NewEntity::new(refused.clone(), "Sigma", "contract-fixture"),
            first_claim(&refused, &[("waiting_on", "not a handle")]),
        )
        .await
        .expect_err("a reference key holding no handle refuses the whole call");
    assert!(
        !listed(refused).await,
        "a refused first claim left a thing behind",
    );

    // A link to a handle nobody holds: blocked, nothing is made.
    let linked = id("work:first-mix");
    let outcome = store
        .add_entity_with_first_claim(
            NewEntity::new(linked.clone(), "First mix", "contract-fixture"),
            first_claim(&linked, &[("owner", "person:contract-nobody")]),
        )
        .await
        .expect("a link to nothing is an answer, not an error");
    assert!(
        matches!(outcome, Guarded::Blocked { .. }),
        "a link to a handle nobody holds is blocked: {outcome:?}",
    );
    assert!(
        !listed(linked).await,
        "a blocked first claim left a thing behind",
    );
}

/// **Once own fields stay, a key sent as one stays on its record, and a setting
/// and a key jojobot computed reach the thing.** Not part of the contract list,
/// which runs on a store as it is: this is run on a store built so own fields
/// stay, in the fake and in the real store, until the change is the default.
pub async fn own_fields_stay_while_settings_and_computed_keys_reach(store: &LogMemory) {
    let thing = EntityId("thing:contract-stays".into());
    add(
        store,
        NewEntity::new(thing.clone(), "Contract Stays", "contract-fixture"),
    )
    .await;
    let pairs = |pairs: &[(&str, &str)]| -> std::collections::BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    };
    let named = |keys: &[&str]| -> std::collections::BTreeSet<String> {
        keys.iter().map(|k| k.to_string()).collect()
    };
    let claim = capture(
        store,
        NewFact {
            fields: pairs(&[("own_key", "o"), ("set_key", "s"), ("computed_key", "c")]),
            sets: named(&["set_key"]),
            derived: named(&["computed_key"]),
            session: Some("session-stays".to_string()),
            ..NewFact::about(thing.clone(), "three keys, three ways", date(2026, 9, 1))
        },
    )
    .await;
    let held = store.fields(&thing).await.expect("fields read");
    assert!(
        !held.contains_key("own_key"),
        "an own field stays on its record: {held:?}"
    );
    assert_eq!(held["set_key"], "s", "a setting reaches the thing");
    assert_eq!(
        held["computed_key"], "c",
        "a key jojobot computed reaches the thing"
    );
    assert_eq!(
        read_back(store, &thing, &claim.id).await.fields,
        pairs(&[("own_key", "o"), ("set_key", "s"), ("computed_key", "c")]),
        "the claim carries all three",
    );

    // **A computed key written again, on the same record, goes on reaching**,
    // and an own field written again goes on staying.
    store
        .update_fact(
            &claim.address(),
            FactPatch {
                fields: pairs(&[("own_key", "o2"), ("computed_key", "c2")]),
                derived: named(&["computed_key"]),
                session: Some("session-stays".to_string()),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect("the patch lands")
        .written()
        .expect("nothing blocks it");
    let held = store.fields(&thing).await.expect("fields read");
    assert_eq!(held["computed_key"], "c2", "the rewritten key reached");
    assert!(!held.contains_key("own_key"), "{held:?}");

    // **The store says which keys of the record it holds off the thing**, from the
    // class it kept: the own field, and neither the setting nor the computed key.
    // Every decorator over a store forwards this read or answers the empty default.
    assert_eq!(
        store
            .keys_kept_off_the_thing(&claim.address())
            .await
            .expect("the record's classes read"),
        named(&["own_key"]),
        "the keys held off the thing",
    );
}

/// **A record sets keys on its thing from a bag of its own, and a key stays in
/// the bag it was first written under, except that an own field may be moved to
/// the setting bag in one call.**
///
/// One capture records a claim and sets the thing: the claim carries both bags
/// and only the settings are on the thing. A setting named as an own field is
/// refused until it is taken off; then it may be written as an own field. An own
/// field named as a setting moves, in one call, and reaches the thing from that
/// write on. A key named in both bags of one call is refused, and so is a key
/// that only describes the claim in the setting bag.
pub async fn a_setting_bag_reaches_the_thing_and_a_key_stays_in_its_bag(store: &LogMemory) {
    let thing = EntityId("thing:contract-bags".into());
    add(
        store,
        NewEntity::new(thing.clone(), "Contract Bags", "contract-fixture"),
    )
    .await;
    store
        .declare_type(
            crate::memory::types::DeclaredType::shipped(
                "contract-bags-label",
                vec![crate::memory::types::Field::describing("label")],
            ),
            None,
        )
        .await
        .expect("a describing key is declared");
    let pairs = |pairs: &[(&str, &str)]| -> std::collections::BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    };
    let named = |keys: &[&str]| -> std::collections::BTreeSet<String> {
        keys.iter().map(|k| k.to_string()).collect()
    };
    let claim = capture(
        store,
        NewFact {
            fields: pairs(&[("own_key", "o"), ("set_key", "s")]),
            sets: named(&["set_key"]),
            session: Some("session-bags".to_string()),
            ..NewFact::about(thing.clone(), "one call, two bags", date(2026, 9, 1))
        },
    )
    .await;
    let held = store.fields(&thing).await.expect("fields read");
    assert!(
        !held.contains_key("own_key"),
        "an own field stays on the claim: {held:?}"
    );
    assert_eq!(held["set_key"], "s", "a setting reaches the thing");
    assert_eq!(
        read_back(store, &thing, &claim.id).await.fields,
        pairs(&[("own_key", "o"), ("set_key", "s")]),
        "the claim carries both bags",
    );

    let patch = |fields: &[(&str, &str)], sets: &[&str], clear: &[&str]| FactPatch {
        fields: pairs(fields),
        sets: named(sets),
        clear_fields: clear.iter().map(|k| k.to_string()).collect(),
        session: Some("session-bags".to_string()),
        ..Default::default()
    };
    let refused = |outcome: Result<Guarded<Fact>, MemoryError>, key: &str| {
        let err = outcome.expect_err("a key does not change bag");
        assert!(
            matches!(&err, MemoryError::KeyInOtherBag { key: named, .. } if named == key),
            "{key} is refused by name: {err:?}",
        );
    };
    // **A setting named as an own field is refused**: that direction still takes
    // a clear and a second write.
    refused(
        store
            .update_fact(
                &claim.address(),
                patch(&[("set_key", "t")], &[], &[]),
                &other_caller(),
            )
            .await,
        "set_key",
    );
    // **An own field named as a setting MOVES, in the one call.** It stayed on the
    // claim; from this write it is set on the thing, with the value sent, and the
    // claim reads it as a setting.
    assert!(
        !store
            .fields(&thing)
            .await
            .expect("fields")
            .contains_key("own_key"),
        "before the move the thing does not hold it",
    );
    store
        .update_fact(
            &claim.address(),
            patch(&[("own_key", "p")], &["own_key"], &[]),
            &other_caller(),
        )
        .await
        .expect("an own field named as a setting is moved")
        .written()
        .expect("nothing blocks it");
    assert_eq!(
        store.fields(&thing).await.expect("fields")["own_key"],
        "p",
        "after the move the thing holds it",
    );
    let moved = read_back(store, &thing, &claim.id).await;
    assert_eq!(
        moved.sets,
        named(&["own_key", "set_key"]),
        "the claim reads both as settings now"
    );
    // **Each bag may still patch its own keys.**
    store
        .update_fact(
            &claim.address(),
            patch(
                &[("own_key", "o2"), ("set_key", "s2")],
                &["own_key", "set_key"],
                &[],
            ),
            &other_caller(),
        )
        .await
        .expect("each key stays in its bag")
        .written()
        .expect("nothing blocks it");
    assert_eq!(store.fields(&thing).await.expect("fields")["set_key"], "s2");
    assert_eq!(
        store
            .history(&thing, "set_key")
            .await
            .expect("history reads")
            .len(),
        2,
        "the history of a key on the thing is every write that reaches it",
    );

    // **The other direction is still two calls**: a setting named as an own field
    // is refused, even after the move above.
    refused(
        store
            .update_fact(
                &claim.address(),
                patch(&[("own_key", "back")], &[], &[]),
                &other_caller(),
            )
            .await,
        "own_key",
    );
    // **The route the other way**: a setting taken off leaves the thing, and the
    // same key written as an own field afterwards stays on the claim.
    store
        .update_fact(
            &claim.address(),
            patch(&[], &[], &["set_key"]),
            &other_caller(),
        )
        .await
        .expect("a clear takes a setting off")
        .written()
        .expect("nothing blocks it");
    assert!(
        !store
            .fields(&thing)
            .await
            .expect("fields")
            .contains_key("set_key"),
        "the clear took the setting off the thing",
    );
    store
        .update_fact(
            &claim.address(),
            patch(&[("set_key", "now an own field")], &[], &[]),
            &other_caller(),
        )
        .await
        .expect("once taken off it is written under the other bag")
        .written()
        .expect("nothing blocks it");
    assert!(
        !store
            .fields(&thing)
            .await
            .expect("fields")
            .contains_key("set_key"),
        "an own field stays on the claim",
    );
    assert_eq!(
        read_back(store, &thing, &claim.id).await.fields["set_key"],
        "now an own field",
        "and the claim carries it",
    );

    // **A key that only labels the claim is never set on the thing.**
    let labelled = store
        .update_fact(
            &claim.address(),
            patch(&[("label", "x")], &["label"], &[]),
            &other_caller(),
        )
        .await
        .expect_err("a describing key cannot be a setting");
    assert!(
        matches!(&labelled, MemoryError::InvalidFact(said) if said.contains("label")),
        "refused by name: {labelled:?}",
    );
    // The same key, as one of the claim's own fields, is fine.
    store
        .update_fact(
            &claim.address(),
            patch(&[("label", "x")], &[], &[]),
            &other_caller(),
        )
        .await
        .expect("a label is an own field")
        .written()
        .expect("nothing blocks it");
}

/// 🚨 **A write answers with the claim as a read of it will serve it**, bags and
/// all.
///
/// An edit that cleared a setting answered with the claim's `fields` as they
/// stood after the write and its `sets` as they stood before it, so `sets` named
/// a key `fields` no longer held. A receipt that counts the two apart took one
/// from the other and the server panicked. The invariants are checked after every
/// kind of edit that changes a bag: a setting cleared, written again, an own field
/// moved to the settings, and an own field cleared. Each answer is compared with a
/// read of the same claim, and `sets` is never a key the claim does not hold.
pub async fn a_write_answers_with_the_bags_a_read_of_the_claim_serves(store: &LogMemory) {
    let subject = EntityId::person("person:contract-answer-bags");
    let mut new = NewFact::about(subject.clone(), "two bags", date(2026, 9, 1));
    new.fields = [
        ("own_key".to_string(), "o".to_string()),
        ("set_key".to_string(), "s".to_string()),
    ]
    .into_iter()
    .collect();
    new.sets = ["set_key".to_string()].into_iter().collect();
    let captured = capture(store, new).await;
    let address = captured.address();
    let keys = |fact: &Fact| {
        fact.fields
            .keys()
            .cloned()
            .collect::<std::collections::BTreeSet<_>>()
    };
    let consistent = |what: &str, answered: &Fact, read: &Fact| {
        assert!(
            answered.sets.is_subset(&keys(answered)),
            "{what}: the answer's sets names a key its fields lack: {answered:?}"
        );
        assert_eq!(answered.fields, read.fields, "{what}: fields");
        assert_eq!(answered.sets, read.sets, "{what}: sets");
    };
    let edit_with = |fields: &[(&str, &str)], sets: &[&str], clear: &[&str]| FactPatch {
        fields: fields
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        sets: sets.iter().map(|k| k.to_string()).collect(),
        clear_fields: clear.iter().map(|k| k.to_string()).collect(),
        session: Some("session-answer-bags".to_string()),
        ..Default::default()
    };
    consistent(
        "the capture",
        &captured,
        &read_back(store, &subject, &captured.id).await,
    );

    // A setting cleared: it leaves `fields` and `sets` together.
    let cleared = edit(store, &address, edit_with(&[], &[], &["set_key"])).await;
    assert!(cleared.sets.is_empty(), "{cleared:?}");
    consistent(
        "a setting cleared",
        &cleared,
        &read_back(store, &subject, &captured.id).await,
    );

    // The same key set again.
    let again = edit(
        store,
        &address,
        edit_with(&[("set_key", "t")], &["set_key"], &[]),
    )
    .await;
    assert!(again.sets.contains("set_key"), "{again:?}");
    consistent(
        "a setting written again",
        &again,
        &read_back(store, &subject, &captured.id).await,
    );

    // An own field moved to the settings: the answer already says so.
    let moved = edit(
        store,
        &address,
        edit_with(&[("own_key", "p")], &["own_key"], &[]),
    )
    .await;
    assert!(moved.sets.contains("own_key"), "{moved:?}");
    consistent(
        "an own field moved",
        &moved,
        &read_back(store, &subject, &captured.id).await,
    );

    // A setting cleared in the same call that sets another.
    let swapped = edit(
        store,
        &address,
        edit_with(&[("third", "x")], &["third"], &["own_key"]),
    )
    .await;
    assert!(
        swapped.sets.contains("third") && !swapped.sets.contains("own_key"),
        "{swapped:?}"
    );
    consistent(
        "one setting cleared and another set",
        &swapped,
        &read_back(store, &subject, &captured.id).await,
    );
}

/// **An entity is edited and a claim sets keys on it in one act, made whole or
/// not at all.**
///
/// Three halves, each against the others. The call that is allowed edits the
/// thing and writes the claim, whose keys are the thing's settings. An edit that
/// the entity screen blocks writes no claim. A claim that a guard blocks takes
/// the edit back with it, so a name is never changed under a refused claim; that
/// is the half a store that edits first and captures after fails.
pub async fn an_entity_edited_with_a_claim_is_made_whole_or_not_at_all(store: &LogMemory) {
    let thing = EntityId("thing:contract-claimed-edit".into());
    let rival = EntityId("thing:contract-claimed-rival".into());
    add(
        store,
        NewEntity::new(thing.clone(), "Edit Subject", "contract-fixture"),
    )
    .await;
    add(
        store,
        NewEntity::new(rival.clone(), "Edit Rival", "contract-fixture"),
    )
    .await;
    let claim = |fields: &[(&str, &str)]| NewFact {
        fields: fields
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        sets: fields.iter().map(|(k, _)| k.to_string()).collect(),
        session: Some("session-claimed".to_string()),
        ..NewFact::about(thing.clone(), "set along with an edit", date(2026, 9, 2))
    };
    let named = |name: &str| EntityPatch {
        name: Some(name.to_string()),
        ..Default::default()
    };
    let listed_name = |id: &EntityId| {
        let id = id.clone();
        async move {
            store
                .list_entities(None)
                .await
                .expect("the roster reads")
                .into_iter()
                .find(|e| e.id == id)
                .map(|e| e.name)
        }
    };

    // The allowed call edits the thing and sets it.
    let (edited, written) = store
        .update_entity_with_claim(
            &thing,
            named("Edit Subject Renamed"),
            claim(&[("colour", "red")]),
        )
        .await
        .expect("the call answers")
        .written()
        .expect("nothing blocks it");
    assert_eq!(edited.name, "Edit Subject Renamed");
    assert_eq!(
        listed_name(&thing).await.as_deref(),
        Some("Edit Subject Renamed")
    );
    assert_eq!(
        store.fields(&thing).await.expect("fields")["colour"],
        "red",
        "the claim's key is set on the thing",
    );
    assert_eq!(written.subject, thing);

    // A name the screen blocks writes no claim.
    let blocked = store
        .update_entity_with_claim(&thing, named("Edit Rival"), claim(&[("size", "large")]))
        .await
        .expect("the call answers");
    assert!(
        matches!(blocked, Guarded::Blocked { .. }),
        "a colliding name is blocked: {blocked:?}",
    );
    assert!(
        !store
            .fields(&thing)
            .await
            .expect("fields")
            .contains_key("size"),
        "a blocked edit wrote no claim",
    );

    // **A claim a guard blocks takes the edit back.** Its key names a handle
    // nobody holds, so the claim is blocked after the edit has been applied
    // inside the one act.
    let taken_back = store
        .update_entity_with_claim(
            &thing,
            named("Edit Subject Second Name"),
            claim(&[("blocks", "work:contract-claimed-nobody")]),
        )
        .await
        .expect("the call answers");
    assert!(
        matches!(taken_back, Guarded::Blocked { .. }),
        "a link to a handle nobody holds is blocked: {taken_back:?}",
    );
    assert_eq!(
        listed_name(&thing).await.as_deref(),
        Some("Edit Subject Renamed"),
        "the edit was taken back with the refused claim",
    );
}

/// **A move of a document section is layout, not anybody's words.** The order
/// key is minted by the server, so another session may change it on a testimony
/// section (the positive), while the section's words and every other field stay
/// under the rule (the negatives): the words, and the order together with any
/// other field. The exemption is the document's alone: an `order` on a claim of
/// any other kind is the writer's value like any other.
pub async fn a_move_of_a_document_section_is_layout_and_its_words_stay_protected(
    store: &LogMemory,
) {
    use crate::memory::document;
    let fields = |pairs: &[(&str, &str)]| -> std::collections::BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    };
    let section = capture(
        store,
        NewFact {
            provenance: Provenance::Testimony,
            session: Some("session-a".to_string()),
            fields: fields(&[(document::LEVEL, "1"), (document::ORDER, "V")]),
            ..NewFact::about(
                EntityId("document:contract-move".into()),
                "# Said by the operator",
                date(2026, 10, 12),
            )
        },
    )
    .await;
    let by_b = |patch: FactPatch| FactPatch {
        session: Some("session-b".to_string()),
        ..patch
    };
    let refused = |outcome: Result<Guarded<Fact>, MemoryError>, what: &str| {
        assert!(
            matches!(outcome, Err(MemoryError::TestimonyRewritten { .. })),
            "{what} is refused with the route: {:?}",
            outcome.map(|_| ()),
        );
    };

    // The positive: another session moves the section.
    store
        .update_fact(
            &section.address(),
            by_b(FactPatch {
                fields: fields(&[(document::ORDER, "W")]),
                ..Default::default()
            }),
            &other_caller(),
        )
        .await
        .expect("the move lands")
        .written()
        .expect("nothing blocks a move");
    assert_eq!(
        read_back(store, &section.subject, &section.id).await.fields[document::ORDER],
        "W",
        "the section moved"
    );

    // The negatives: its words, and a move that also changes another field.
    refused(
        store
            .update_fact(
                &section.address(),
                by_b(FactPatch {
                    content: Some("# Said by somebody else".into()),
                    ..Default::default()
                }),
                &other_caller(),
            )
            .await,
        "a rewrite of the words",
    );
    refused(
        store
            .update_fact(
                &section.address(),
                by_b(FactPatch {
                    fields: fields(&[(document::ORDER, "X"), (document::LEVEL, "2")]),
                    ..Default::default()
                }),
                &other_caller(),
            )
            .await,
        "a move that also changes the level",
    );

    // The exemption is the document's alone.
    let ordinary = capture(
        store,
        NewFact {
            provenance: Provenance::Testimony,
            session: Some("session-a".to_string()),
            fields: fields(&[("order", "1")]),
            ..NewFact::about(
                EntityId::person("person:contract-order-key"),
                "keeps an order",
                date(2026, 10, 12),
            )
        },
    )
    .await;
    refused(
        store
            .update_fact(
                &ordinary.address(),
                by_b(FactPatch {
                    fields: fields(&[("order", "2")]),
                    ..Default::default()
                }),
                &other_caller(),
            )
            .await,
        "an order key on a claim that is no section",
    );
}

/// **A markdown file split into sections, stored a section per claim, joins back
/// to the file byte for byte.** A claim is one trimmed line and trimmed details,
/// and the real store keeps its rows in a table, so what a fake keeping bytes
/// verbatim answers says nothing about the shapes below: a pipe and a backslash
/// in a heading, a Windows line break, tabs, trailing spaces, lines of spaces,
/// indented code, non-ASCII text, a frontmatter block, and no final newline.
pub async fn a_document_split_into_sections_joins_back_to_the_bytes_put(store: &LogMemory) {
    use crate::memory::document;
    let subject = EntityId("document:contract-notes".into());
    let text = "---\ntitle: a | b\n---\n\n# Heading with | a pipe and \\ a backslash  \n\n\
                first line\r\nsecond line\r\n\r\n\tindented by a tab  \n   \n    code\n\n\
                ## Caf\u{e9} \u{4e16}\u{754c}\t\ntext\n\n\n```\n# not a heading\n```\n\n\
                ### Last\nno final newline";
    let sections = document::split(text).expect("the text splits");
    let orders = crate::memory::order::spread(None, None, sections.len()).expect("room");
    for (section, order) in sections.iter().zip(&orders) {
        capture(
            store,
            NewFact {
                details: (!section.body.is_empty()).then(|| section.body.clone()),
                fields: document::record_fields(section, order),
                session: Some("session-document".to_string()),
                ..NewFact::about(
                    subject.clone(),
                    section.first_line.clone(),
                    date(2026, 10, 11),
                )
            },
        )
        .await;
    }
    let mut read: Vec<(String, document::Section)> = store
        .recall(&subject)
        .await
        .expect("recall should succeed")
        .iter()
        .filter_map(|fact| {
            document::from_record(&fact.content, fact.details.as_deref(), &fact.fields)
        })
        .collect();
    read.sort_by(|a, b| a.0.cmp(&b.0));
    let back: Vec<document::Section> = read.into_iter().map(|(_, section)| section).collect();
    assert_eq!(back, sections, "each section comes back as it went in");
    assert_eq!(document::join(&back), text, "and they join to the file");
}

/// **What a testimony claim says includes its details**, and they belong to the
/// session that wrote the claim as the claim's words do. Another session's
/// rewrite of the details is refused with the route; the same details sent back
/// are not a rewrite; the session that wrote the claim rewrites its own details
/// and keeps its provenance; archiving a claim, which carries its reason in the
/// details, is the route itself and open to any session; and an inference is
/// rewritten as it always was.
pub async fn a_rewrite_of_testimony_details_belongs_to_the_session_that_wrote_it(
    store: &LogMemory,
) {
    let subject = EntityId::person("person:contract-details-rewrite");
    add(
        store,
        NewEntity::new(subject.clone(), "Details Rewrite", "contract-fixture"),
    )
    .await;
    let written_in = |session: Option<&str>, provenance: Provenance, words: &str| NewFact {
        provenance,
        details: Some("brews it for four minutes".to_string()),
        session: session.map(str::to_string),
        ..NewFact::about(subject.clone(), words, date(2026, 10, 12))
    };
    let said = capture(
        store,
        written_in(Some("session-a"), Provenance::Testimony, "prefers tea"),
    )
    .await;
    let guessed = capture(
        store,
        written_in(Some("session-a"), Provenance::Inference, "rides a bicycle"),
    )
    .await;
    let unrecorded = capture(
        store,
        written_in(None, Provenance::Testimony, "owns a ferret"),
    )
    .await;
    let details = |session: Option<&str>, words: Option<&str>| FactPatch {
        details: words.map(str::to_string),
        session: session.map(str::to_string),
        ..Default::default()
    };
    let refused = |outcome: Result<Guarded<Fact>, MemoryError>, what: &str| {
        assert!(
            matches!(outcome, Err(MemoryError::TestimonyRewritten { .. })),
            "{what} is refused with the route: {:?}",
            outcome.map(|_| ()),
        );
    };
    let held = |fact: Fact| fact.details;

    // Another session's rewrite, and a clear of the details, are refused.
    refused(
        store
            .update_fact(
                &said.address(),
                details(Some("session-b"), Some("brews it for ten minutes")),
                &other_caller(),
            )
            .await,
        "another session's rewrite of the details",
    );
    refused(
        store
            .update_fact(
                &said.address(),
                details(Some("session-b"), Some("")),
                &other_caller(),
            )
            .await,
        "another session's clear of the details",
    ); // **Stating a provenance does not open the door**, as it does not for the
    // words: the route is to archive and capture the correction.
    for stated in [
        Provenance::Testimony,
        Provenance::Inference,
        Provenance::Observation,
    ] {
        refused(
            store
                .update_fact(
                    &said.address(),
                    FactPatch {
                        provenance: Some(stated),
                        ..details(Some("session-b"), Some("brews it for ten minutes"))
                    },
                    &other_caller(),
                )
                .await,
            "another session's rewrite of the details, stating a provenance",
        );
    }
    refused(
        store
            .update_fact(
                &unrecorded.address(),
                details(Some("session-a"), Some("brews it for ten minutes")),
                &other_caller(),
            )
            .await,
        "a rewrite of the details of a claim with no recorded session",
    );
    assert_eq!(
        held(read_back(store, &subject, &said.id).await).as_deref(),
        Some("brews it for four minutes"),
        "a refused rewrite leaves the details as they were",
    );

    // The same details sent back, with the spacing the store trims, are no
    // rewrite and land for any session.
    store
        .update_fact(
            &said.address(),
            details(Some("session-b"), Some("  brews it for four minutes\n")),
            &other_caller(),
        )
        .await
        .expect("details sent back unchanged are not a rewrite")
        .written()
        .expect("nothing blocks it");

    // The session that wrote the claim rewrites its own details and keeps its
    // provenance.
    let kept = store
        .update_fact(
            &said.address(),
            details(Some("session-a"), Some("brews it for five minutes")),
            &other_caller(),
        )
        .await
        .expect("the writing session may rewrite its own details")
        .written()
        .expect("nothing blocks it");
    assert_eq!(kept.provenance, Provenance::Testimony, "kept, not demoted");
    assert_eq!(
        held(read_back(store, &subject, &said.id).await).as_deref(),
        Some("brews it for five minutes"),
    );

    // An inference is rewritten as it always was.
    store
        .update_fact(
            &guessed.address(),
            details(Some("session-b"), Some("brews it for ten minutes")),
            &other_caller(),
        )
        .await
        .expect("another session rewrites the details of an inference")
        .written()
        .expect("nothing blocks it");

    // The route itself: archiving carries its reason in the details, and any
    // session may archive.
    let archived = store
        .update_fact(
            &said.address(),
            FactPatch {
                status: Some(FactStatus::Archived),
                details: Some("the operator corrected this".to_string()),
                session: Some("session-b".to_string()),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect("archiving is the route and is open to any session")
        .written()
        .expect("nothing blocks it");
    assert_eq!(archived.status, FactStatus::Archived);
}
